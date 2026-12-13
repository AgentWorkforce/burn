//! Bootstrap `burn.sqlite` from a `ledger.jsonl` sibling on `Ledger::open`.
//!
//! ## Why this exists
//!
//! The 2.0 SQLite-only design (see #259) treats `burn.sqlite` /
//! `content.sqlite` as the steady-state storage. But the TS 1.x ledger
//! is JSONL-of-record, and during the #240 cutover both write paths can
//! coexist on disk:
//!
//!   * a 1.x writer ingesting on the side, leaving `ledger.jsonl` ahead
//!     of any sqlite mirror;
//!   * a freshly built fixture (the cli-golden corpus is JSONL-only —
//!     the sqlite binaries are `.gitignore`d because they're rebuilt on
//!     demand);
//!   * a user upgrading and pointing the new SDK at their old
//!     `~/.relayburn/` home.
//!
//! In all three cases the Rust SDK was returning empty rows because it
//! reads exclusively from sqlite. The TS SDK didn't have this problem
//! because it treats sqlite as a derived view rebuilt on demand. This
//! module lifts that bootstrap algorithm into the Rust SDK so reads
//! always see the latest data.
//!
//! ## Algorithm — Option A (eager, on `Ledger::open`)
//!
//! Compare mtimes: if `ledger.jsonl` is newer than `burn.sqlite` (or
//! `burn.sqlite` is missing entirely), validate the snapshot and replace
//! the mirror in one transaction using the regular insert paths. If
//! `burn.sqlite` is at-or-newer than the JSONL, do nothing and let the
//! existing connection serve queries. If there is no `ledger.jsonl` at
//! all, do nothing — the SDK is in pure-sqlite mode and the caller is
//! responsible for any prior ingest.
//!
//! We picked Option A (eager on open) over Option B (lazy on first
//! read) because:
//!
//!   * Open is a rare event. Embedded callers usually open once per
//!     process; CLI invocations open once per `burn …` command. The
//!     bootstrap cost lands on the caller already paying for cold
//!     start.
//!   * Open has clean read-modify-write semantics — we already hold
//!     the only `&mut Connection` for `burn.sqlite`. A lazy bootstrap
//!     on first read would have to reach into every read verb and
//!     acquire a mutable handle just to maybe-rebuild, complicating
//!     `&self`-only read paths.
//!   * Bootstrap is idempotent and cheap when the mtime check is a
//!     no-op (the steady state). The only loss is an extra `stat()`
//!     pair per open.
//!
//! ## Concurrency
//!
//! Replay is a read-modify-write on `burn.sqlite`. SQLite's WAL mode
//! (configured in `db.rs`) plus the `busy_timeout` we set there
//! serialize peer writers without a user-space lockfile — the same
//! design choice that let us drop the 1.x `lock.ts` module from the
//! Rust port (see #259). Two openers can both observe a stale mirror.
//! Acquire the writer before reading the file so the waiting opener
//! cannot replace the first opener's work with an older snapshot.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rusqlite::{Connection, Transaction, TransactionBehavior};

use crate::ledger::error::{LedgerError, Result};
use crate::ledger::schema::DERIVABLE_TABLES;
use crate::ledger::stamp::Stamp;
use crate::ledger::writer;
use crate::reader::{
    CompactionEvent, SessionRelationshipRecord, ToolResultEventRecord, TurnRecord, UserTurnRecord,
};

/// Result of the staleness check, captured BEFORE `Connection::open`
/// creates `burn.sqlite` as a side effect (which would otherwise make
/// every fresh sqlite look "current" relative to the JSONL).
pub(crate) enum BootstrapDecision {
    /// No JSONL on disk OR sqlite already at-or-newer than JSONL — do
    /// nothing on open.
    Skip,
    /// JSONL is newer (or sqlite was missing). Replay this file once
    /// the sqlite handle is open + DDL'd.
    Rebuild { jsonl_path: PathBuf },
}

/// Path to the `ledger.jsonl` sibling of `burn.sqlite`. Returns `None`
/// when the burn path has no parent (e.g. a bare filename in cwd, in
/// which case the JSONL would also be in cwd — but we're conservative
/// and skip).
fn jsonl_sibling(burn_path: &Path) -> Option<PathBuf> {
    burn_path.parent().map(|p| p.join("ledger.jsonl"))
}

fn mtime(path: &Path) -> io::Result<SystemTime> {
    fs::metadata(path)?.modified()
}

/// Snapshot the JSONL-vs-sqlite staleness state. Must be called BEFORE
/// `Connection::open(burn_path)`, since that call creates the sqlite
/// file as a side effect.
///
///   * No JSONL → `Skip` (pure-sqlite ledger).
///   * JSONL exists but no `burn.sqlite` → `Rebuild`.
///   * JSONL mtime > sqlite mtime → `Rebuild`.
///   * Otherwise → `Skip`.
pub(crate) fn decide_bootstrap(burn_path: &Path) -> BootstrapDecision {
    let Some(jsonl_path) = jsonl_sibling(burn_path) else {
        return BootstrapDecision::Skip;
    };
    if !jsonl_path.is_file() {
        return BootstrapDecision::Skip;
    }
    let Ok(jsonl_mtime) = mtime(&jsonl_path) else {
        return BootstrapDecision::Skip;
    };
    match mtime(burn_path) {
        Ok(burn_mtime) if burn_mtime >= jsonl_mtime => BootstrapDecision::Skip,
        // burn.sqlite missing OR older than JSONL.
        _ => BootstrapDecision::Rebuild { jsonl_path },
    }
}

/// Apply the decision captured by [`decide_bootstrap`]. A no-op for
/// `BootstrapDecision::Skip`; for `Rebuild`, wipes derivable tables
/// and replays the JSONL via `writer::append_*`.
pub(crate) fn apply_bootstrap(burn: &mut Connection, decision: BootstrapDecision) -> Result<()> {
    match decision {
        BootstrapDecision::Skip => Ok(()),
        BootstrapDecision::Rebuild { jsonl_path } => rebuild_from_jsonl(burn, &jsonl_path),
    }
}

#[derive(Default)]
struct Snapshot {
    turns: Vec<TurnRecord>,
    user_turns: Vec<UserTurnRecord>,
    tool_results: Vec<ToolResultEventRecord>,
    relationships: Vec<SessionRelationshipRecord>,
    compactions: Vec<CompactionEvent>,
    stamps: Vec<Stamp>,
}

impl Snapshot {
    fn push(&mut self, line: &str) -> Result<()> {
        let mut envelope: serde_json::Value = serde_json::from_str(line)?;
        let mut record = envelope
            .get_mut("record")
            .map(serde_json::Value::take)
            .unwrap_or_default();
        match envelope.get("kind").and_then(serde_json::Value::as_str) {
            Some("turn") => self.turns.push(serde_json::from_value(record)?),
            Some("user_turn") => self.user_turns.push(serde_json::from_value(record)?),
            Some("tool_result_event") => {
                normalize_tool_result_event(&mut record);
                self.tool_results.push(serde_json::from_value(record)?);
            }
            Some("relationship") => self.relationships.push(serde_json::from_value(record)?),
            Some("compaction") => self.compactions.push(serde_json::from_value(record)?),
            Some("stamp") => {
                let stamp: Stamp = serde_json::from_value(envelope)?;
                if stamp.selector.is_empty() {
                    return Err(LedgerError::Other("empty legacy stamp selector".into()));
                }
                self.stamps.push(stamp);
            }
            // Older writers mixed content-sidecar records into the event log.
            Some("text" | "tool_result") => {}
            _ => return Err(LedgerError::Other("unrecognized legacy record".into())),
        }
        Ok(())
    }

    fn replay(mut self, tx: &Transaction<'_>) -> Result<()> {
        // Only a turn snapshot can replace the existing mirror. In particular,
        // a stamps export or a blank/truncated file cannot discard live turns.
        if !self.turns.is_empty() {
            for table in DERIVABLE_TABLES {
                tx.execute(&format!("DELETE FROM {table}"), [])?;
            }
            // The relayhistory watermark describes the deleted rows, including
            // per-request inferences that the 1.x format cannot represent.
            tx.execute(
                "UPDATE archive_state SET upstream_cursors_json = '{}' WHERE id = 1",
                [],
            )?;
        }
        writer::append_turns(tx, &self.turns)?;
        // Range selectors must resolve against the replacement turn order.
        self.restore_stamps(tx)?;
        writer::append_user_turns(tx, &self.user_turns)?;
        writer::append_tool_result_events(tx, &self.tool_results)?;
        writer::append_relationships(tx, &self.relationships)?;
        writer::append_compactions(tx, &self.compactions)?;
        crate::ledger::db::seed_last_write_from_events(tx)
    }

    fn restore_stamps(&mut self, tx: &Transaction<'_>) -> Result<()> {
        // Keep every saved position. Interleaved sessions in a snapshot
        // can legitimately put two equal rows next to each other on disk.
        let existing = crate::ledger::reader::list_stamps(tx)?;
        if !self.turns.is_empty() {
            self.relationships
                .extend(existing.iter().filter_map(writer::synthesize_relationship));
        }
        self.stamps.dedup();
        for stamp in missing_stamps(tx, &existing, &self.stamps)? {
            writer::insert_stamp(tx, stamp)?;
            self.relationships
                .extend(writer::synthesize_relationship(stamp));
        }
        Ok(())
    }
}

/// Reuse saved occurrences in fold order. Once a stamp is appended, any
/// subsequent override of the same tag must follow it, even when an older
/// copy exists. Independent sessions and tags can still reuse their rows.
fn missing_stamps<'a>(
    tx: &Transaction<'_>,
    existing: &[Stamp],
    incoming: &'a [Stamp],
) -> Result<Vec<&'a Stamp>> {
    let mut saved = HashMap::<&Stamp, Vec<usize>>::new();
    for (index, stamp) in existing.iter().enumerate().rev() {
        saved.entry(stamp).or_default().push(index);
    }
    let mut ordered = HashMap::<&str, Vec<(&Stamp, usize)>>::new();
    let mut missing = Vec::new();
    for stamp in incoming {
        let prior = ordered.entry(&stamp.ts).or_default();
        let matched = match saved.get_mut(stamp) {
            Some(positions) => saved_position(tx, stamp, positions, prior)?,
            None => None,
        };
        if matched.is_none() {
            missing.push(stamp);
        }
        // A new row follows every saved row.
        prior.push((stamp, matched.unwrap_or(existing.len())));
    }
    Ok(missing)
}

/// Each saved position can be consumed once. Only a write that would
/// move past a conflicting tag needs a selector intersection check.
fn saved_position(
    tx: &Transaction<'_>,
    stamp: &Stamp,
    positions: &mut Vec<usize>,
    prior: &[(&Stamp, usize)],
) -> Result<Option<usize>> {
    'candidate: while let Some(index) = positions.pop() {
        for &(earlier, bound) in prior {
            if (bound..).contains(&index) {
                continue;
            }
            if earlier
                .enrichment
                .keys()
                .any(|k| stamp.enrichment.contains_key(k))
                && crate::ledger::stamp::share_turn(tx, earlier, stamp)?
            {
                continue 'candidate;
            }
        }
        return Ok(Some(index));
    }
    Ok(None)
}

fn rebuild_from_jsonl(burn: &mut Connection, jsonl_path: &Path) -> Result<()> {
    let tx = burn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let raw = fs::read_to_string(jsonl_path)?;
    let mut snapshot = Snapshot::default();
    let mut malformed = false;
    for line in raw.lines().map(str::trim).filter(|s| !s.is_empty()) {
        if snapshot.push(line).is_err() {
            malformed = true;
        }
    }

    // A fresh legacy import has always salvaged well-formed lines. Never
    // replace an existing ledger with a partial or malformed snapshot.
    if malformed {
        for table in DERIVABLE_TABLES {
            if tx.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {table})"), [], |r| {
                r.get::<_, bool>(0)
            })? {
                return Ok(());
            }
        }
    }
    snapshot.replay(&tx)?;
    tx.commit()?;
    Ok(())
}

/// 1.x fixtures (and some early-port test corpora) wrote
/// `eventSource: "transcript"` for Claude `tool_result` events; the
/// canonical schema dropped that variant in favor of the more specific
/// `"tool_result"` value. The TS reader was lenient and stored the JSON
/// verbatim; the Rust SDK is strict. Normalize here so a stray legacy
/// row in upstream JSONL replays cleanly. Also fills in `eventIndex` if
/// the row omits it (required by the SDK schema; the TS reader defaults
/// missing values to `0`).
fn normalize_tool_result_event(record: &mut serde_json::Value) {
    let Some(obj) = record.as_object_mut() else {
        return;
    };
    if let Some(src) = obj.get_mut("eventSource") {
        if src.as_str() == Some("transcript") {
            *src = serde_json::Value::String("tool_result".to_string());
        }
    }
    obj.entry("eventIndex").or_insert(serde_json::json!(0));
}

#[cfg(test)]
mod replay_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::TempDir;

    use crate::ledger::Ledger;

    /// Smallest possible turn JSONL envelope. `input` is parameterized
    /// because turns whose content fields exactly match collapse under
    /// the writer's `content_fingerprint` dedup — tests need distinct
    /// `input` counts to keep two synthetic turns from merging.
    pub(super) fn turn_envelope_line(session: &str, message: &str, input: u64) -> String {
        let record = serde_json::json!({
            "v": 1,
            "source": "claude-code",
            "sessionId": session,
            "messageId": message,
            "turnIndex": 0,
            "ts": "2025-01-01T00:00:00Z",
            "model": "claude-sonnet-4-6",
            "usage": {
                "input": input,
                "output": 5,
                "reasoning": 0,
                "cacheRead": 0,
                "cacheCreate5m": 0,
                "cacheCreate1h": 0
            },
            "toolCalls": []
        });
        format!(
            r#"{{"v":1,"kind":"turn","record":{}}}"#,
            serde_json::to_string(&record).unwrap()
        )
    }

    #[test]
    fn no_jsonl_no_bootstrap() {
        // Pure-sqlite ledger — no JSONL on disk. Open should be a no-op
        // and turns table stays empty.
        let tmp = TempDir::new().unwrap();
        let burn = tmp.path().join("burn.sqlite");
        let content = tmp.path().join("content.sqlite");
        let l = Ledger::open(&burn, &content).unwrap();
        assert_eq!(l.count_table("turns").unwrap(), 0);
        assert!(!tmp.path().join("ledger.jsonl").exists());
    }

    #[test]
    fn jsonl_only_bootstraps_on_open() {
        // The "freshly-cloned cli-golden fixture" scenario: ledger.jsonl
        // exists, burn.sqlite does not. Open should populate the events
        // DB.
        let tmp = TempDir::new().unwrap();
        let jsonl = tmp.path().join("ledger.jsonl");
        let burn = tmp.path().join("burn.sqlite");
        let content = tmp.path().join("content.sqlite");

        let mut f = fs::File::create(&jsonl).unwrap();
        writeln!(f, "{}", turn_envelope_line("sess-a", "msg-1", 10)).unwrap();
        writeln!(f, "{}", turn_envelope_line("sess-a", "msg-2", 20)).unwrap();
        f.flush().unwrap();
        drop(f);

        let l = Ledger::open(&burn, &content).unwrap();
        assert_eq!(l.count_table("turns").unwrap(), 2);
    }

    /// Force a file's mtime via `File::set_modified` — stable since
    /// 1.75 and works on all OSes the workspace supports without an
    /// extra crate.
    pub(super) fn set_mtime(path: &Path, when: SystemTime) {
        let f = fs::OpenOptions::new().write(true).open(path).unwrap();
        f.set_modified(when).unwrap();
    }

    #[test]
    fn fresh_sqlite_skips_bootstrap() {
        // burn.sqlite mtime ≥ ledger.jsonl mtime → no rebuild.
        let tmp = TempDir::new().unwrap();
        let jsonl = tmp.path().join("ledger.jsonl");
        let burn = tmp.path().join("burn.sqlite");
        let content = tmp.path().join("content.sqlite");

        // First write the JSONL, then build the sqlite. The sqlite's
        // mtime will be newer.
        fs::write(&jsonl, turn_envelope_line("sess-a", "msg-1", 10) + "\n").unwrap();
        // Build sqlite once (this rebuilds from JSONL — 1 row).
        {
            let _ = Ledger::open(&burn, &content).unwrap();
        }
        // Bump the sqlite's mtime explicitly so we don't depend on
        // filesystem resolution.
        set_mtime(
            &burn,
            SystemTime::now() + std::time::Duration::from_secs(60),
        );

        // Append a second turn to the JSONL — but *force* its mtime to
        // be older than sqlite's. The reopen should NOT rebuild and the
        // count should stay at 1.
        let mut f = fs::OpenOptions::new().append(true).open(&jsonl).unwrap();
        writeln!(f, "{}", turn_envelope_line("sess-a", "msg-2", 20)).unwrap();
        drop(f);
        set_mtime(
            &jsonl,
            SystemTime::now() - std::time::Duration::from_secs(60),
        );

        let l = Ledger::open(&burn, &content).unwrap();
        assert_eq!(l.count_table("turns").unwrap(), 1);
    }

    #[test]
    fn stale_sqlite_rebuilds_on_open() {
        // burn.sqlite is older than ledger.jsonl — rebuild and pick up
        // the newer JSONL contents.
        let tmp = TempDir::new().unwrap();
        let jsonl = tmp.path().join("ledger.jsonl");
        let burn = tmp.path().join("burn.sqlite");
        let content = tmp.path().join("content.sqlite");

        // Initial state: 1-line JSONL, sqlite built from it.
        fs::write(&jsonl, turn_envelope_line("sess-a", "msg-1", 10) + "\n").unwrap();
        {
            let l = Ledger::open(&burn, &content).unwrap();
            assert_eq!(l.count_table("turns").unwrap(), 1);
        }

        // Force sqlite's mtime well into the past.
        set_mtime(
            &burn,
            SystemTime::now() - std::time::Duration::from_secs(3600),
        );

        // Append to JSONL — its mtime is now newer than sqlite's.
        let mut f = fs::OpenOptions::new().append(true).open(&jsonl).unwrap();
        writeln!(f, "{}", turn_envelope_line("sess-a", "msg-2", 20)).unwrap();
        drop(f);
        set_mtime(&jsonl, SystemTime::now());

        let l = Ledger::open(&burn, &content).unwrap();
        assert_eq!(l.count_table("turns").unwrap(), 2);
    }

    #[test]
    fn historical_bootstrap_uses_event_time_then_live_writes_refresh_it() {
        let tmp = TempDir::new().unwrap();
        let jsonl = tmp.path().join("ledger.jsonl");
        let turn = turn_envelope_line("sess-a", "msg-1", 10);
        // A replayed stamp also synthesizes a derived relationship. It must
        // use historical time just like the replayed turn does.
        let stamp = serde_json::json!({
            "kind": "stamp",
            "ts": "2025-01-02T00:00:00.123Z",
            "selector": {"sessionId": "sess-a"},
            "enrichment": {"agentId": "child", "parentAgentId": "parent"}
        });
        fs::write(&jsonl, format!("{turn}\n{stamp}\n")).unwrap();
        let mut handle =
            crate::Ledger::open(crate::LedgerOpenOptions::with_home(tmp.path())).unwrap();
        let historical_ms = 1_735_776_000_123;
        assert_eq!(
            handle.raw().last_write_at_ms().unwrap(),
            Some(historical_ms)
        );
        assert_eq!(handle.raw().count_table("relationships").unwrap(), 1);
        let envelope: serde_json::Value =
            serde_json::from_str(&turn_envelope_line("sess-a", "msg-live", 30)).unwrap();
        let live_turn: TurnRecord = serde_json::from_value(envelope["record"].clone()).unwrap();
        let before = SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis();
        handle.raw_mut().append_turns(&[live_turn]).unwrap();
        assert!(u128::from(handle.raw().last_write_at_ms().unwrap().unwrap()) >= before);
    }

    #[test]
    fn bootstrap_preserves_v7_migration_seed() {
        let tmp = TempDir::new().unwrap();
        let burn = tmp.path().join("burn.sqlite");
        let content = tmp.path().join("content.sqlite");
        {
            let mut ledger = Ledger::open(&burn, &content).unwrap();
            let line = turn_envelope_line("sess-a", "existing", 10)
                .replace("2025-01-01T00:00:00Z", "2025-01-02T00:00:00.987Z");
            let envelope: serde_json::Value = serde_json::from_str(&line).unwrap();
            ledger
                .append_turns(&[serde_json::from_value(envelope["record"].clone()).unwrap()])
                .unwrap();
            ledger
                .conns
                .burn
                .execute(
                    "UPDATE archive_state SET schema_version = 6, last_write_at_ms = NULL",
                    [],
                )
                .unwrap();
        }
        fs::write(
            tmp.path().join("ledger.jsonl"),
            turn_envelope_line("sess-a", "replay", 20),
        )
        .unwrap();
        set_mtime(&burn, std::time::UNIX_EPOCH);
        let ledger = Ledger::open(&burn, &content).unwrap();
        assert_eq!(ledger.last_write_at_ms().unwrap(), Some(1_735_776_000_987));
        assert_eq!(ledger.count_table("turns").unwrap(), 1);
    }

    #[test]
    fn bootstrap_preserves_existing_live_write_clock() {
        let tmp = TempDir::new().unwrap();
        let burn = tmp.path().join("burn.sqlite");
        let content = tmp.path().join("content.sqlite");
        let previous;
        {
            let mut ledger = Ledger::open(&burn, &content).unwrap();
            let envelope: serde_json::Value =
                serde_json::from_str(&turn_envelope_line("sess-a", "existing", 10)).unwrap();
            ledger
                .append_turns(&[serde_json::from_value(envelope["record"].clone()).unwrap()])
                .unwrap();
            previous = ledger.last_write_at_ms().unwrap();
        }
        fs::write(
            tmp.path().join("ledger.jsonl"),
            turn_envelope_line("sess-a", "replay", 20),
        )
        .unwrap();
        set_mtime(&burn, std::time::UNIX_EPOCH);
        let ledger = Ledger::open(&burn, &content).unwrap();
        assert_eq!(ledger.last_write_at_ms().unwrap(), previous);
    }

    #[test]
    fn bootstrap_without_event_timestamps_keeps_freshness_unknown() {
        for source in [
            String::new(),
            "bad JSON\n".to_string(),
            turn_envelope_line("sess-a", "msg-1", 10).replace("2025-01-01T00:00:00Z", "invalid"),
        ] {
            let tmp = TempDir::new().unwrap();
            fs::write(tmp.path().join("ledger.jsonl"), source).unwrap();
            let ledger = Ledger::open(
                &tmp.path().join("burn.sqlite"),
                &tmp.path().join("content.sqlite"),
            )
            .unwrap();
            assert_eq!(ledger.last_write_at_ms().unwrap(), None);
        }
    }
}
