//! `relayburn-ledger` — Rust port of `@relayburn/ledger`.
//!
//! Supersedes #243's literal port. The 2.0 design is two SQLite databases
//! (events + stamps; content + FTS5) with no JSONL files, no hash
//! sidecars, and no user-space file locks. See AgentWorkforce/burn#259
//! for the full rationale.
//!
//! ```no_run
//! use relayburn_sdk::RawLedger;
//! let ledger = RawLedger::open_default().unwrap();
//! // append turns / compactions / stamps / content via Ledger methods.
//! ```

mod bootstrap;
mod config;
mod content;
mod db;
mod error;
mod fingerprint;
mod paths;
mod query;
mod reader;
mod schema;
mod stamp;
mod writer;

use std::collections::HashSet;
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;

use rusqlite::params;

#[cfg(test)]
pub(crate) use crate::ledger::config::CONFIG_ENV_LOCK;
pub use crate::ledger::config::{
    config_path, config_path_at_home, load_config, load_config_at, load_config_with_home,
    load_staleness_config, load_staleness_config_at, load_staleness_config_with_home, BurnConfig,
    ContentConfig, Retention, StalenessConfig, DEFAULT_RETENTION_DAYS, DEFAULT_STALE_AFTER_HOURS,
};
pub use crate::ledger::content::{PruneStats, SearchHit, SearchOptions, DEFAULT_SEARCH_LIMIT};
pub use crate::ledger::error::{LedgerError, Result};
pub use crate::ledger::paths::{
    burn_sqlite_path, content_sqlite_path, is_valid_session_id, ledger_home,
};
pub use crate::ledger::query::Query;
pub use crate::ledger::reader::EnrichedTurn;
pub use crate::ledger::stamp::{Enrichment, MessageRange, Stamp, StampError, StampSelector};

use crate::ledger::schema::DERIVABLE_TABLES;

use crate::ledger::db::Connections;

/// Owning handle on the two SQLite databases. Holds open connections,
/// applies DDL on first open, and exposes append / query / search / state
/// verbs.
///
/// Not `Sync`. Wrap in a `Mutex` if you want to share across threads;
/// the WAL gives you concurrent reads from separate `Ledger` instances
/// pointing at the same files.
pub struct Ledger {
    conns: Connections,
}

impl Ledger {
    /// Open with default paths from `RELAYBURN_HOME`.
    pub fn open_default() -> Result<Self> {
        Self::open(&burn_sqlite_path(), &content_sqlite_path())
    }

    /// Open at the given paths. Creates parent directories if missing
    /// and applies the DDL idempotently.
    pub fn open(burn_path: &Path, content_path: &Path) -> Result<Self> {
        Ok(Self {
            conns: Connections::open(burn_path, content_path)?,
        })
    }

    pub fn burn_path(&self) -> &Path {
        &self.conns.burn_path
    }

    pub fn content_path(&self) -> &Path {
        &self.conns.content_path
    }

    /// Wall-clock time of the most recent event/derived-row mutation in
    /// `burn.sqlite`, in Unix milliseconds. Content-sidecar-only writes are
    /// excluded because report freshness tracks ingested activity rather than
    /// blob persistence. Legacy migration and JSONL bootstrap use historical
    /// event timestamps when no write clock is available. `None` means there
    /// is no known activity timestamp.
    pub fn last_write_at_ms(&self) -> Result<Option<u64>> {
        let value: Option<i64> = self.conns.burn.query_row(
            "SELECT last_write_at_ms FROM archive_state WHERE id = 1",
            [],
            |row| row.get(0),
        )?;
        Ok(value.and_then(|v| u64::try_from(v).ok()))
    }

    // --- append paths -------------------------------------------------

    pub fn append_turns(&mut self, turns: &[crate::reader::TurnRecord]) -> Result<usize> {
        writer::live(&mut self.conns.burn, turns, writer::append_turns)
    }

    pub fn append_compactions(
        &mut self,
        events: &[crate::reader::CompactionEvent],
    ) -> Result<usize> {
        writer::live(&mut self.conns.burn, events, writer::append_compactions)
    }

    pub fn append_relationships(
        &mut self,
        records: &[crate::reader::SessionRelationshipRecord],
    ) -> Result<usize> {
        writer::live(&mut self.conns.burn, records, writer::append_relationships)
    }

    pub fn append_tool_result_events(
        &mut self,
        records: &[crate::reader::ToolResultEventRecord],
    ) -> Result<usize> {
        writer::live(
            &mut self.conns.burn,
            records,
            writer::append_tool_result_events,
        )
    }

    pub fn append_user_turns(
        &mut self,
        records: &[crate::reader::UserTurnRecord],
    ) -> Result<usize> {
        writer::live(&mut self.conns.burn, records, writer::append_user_turns)
    }

    /// Append per-API-call inferences (see issue #434). Re-ingest of the
    /// same `(source, session_id, request_id)` triple updates the row only
    /// when persisted values change, such as `end_ts` or merged `usage`.
    /// Returns the number of inserted or materially updated rows; identical
    /// re-parses do not advance the freshness clock.
    pub fn append_inferences(&mut self, records: &[crate::reader::Inference]) -> Result<usize> {
        writer::live(&mut self.conns.burn, records, writer::upsert_inferences)
    }

    pub fn append_stamp(&mut self, stamp: &Stamp) -> Result<()> {
        writer::append_stamp(&mut self.conns.burn, stamp)
    }

    pub fn append_content(&mut self, records: &[crate::reader::ContentRecord]) -> Result<usize> {
        writer::append_content(&mut self.conns.content, records)
    }

    // --- query paths --------------------------------------------------

    pub fn query_turns(&self, q: &Query) -> Result<Vec<EnrichedTurn>> {
        // A concurrent rebuild can reuse rowids. Resolve stamp endpoints
        // and read their turns from the same deferred read transaction.
        let tx = self.conns.burn.unchecked_transaction()?;
        let turns = reader::query_turns(&tx, q)?;
        tx.commit()?;
        Ok(turns)
    }

    /// Like [`Self::query_turns`], but fetches all turns for any of
    /// `session_ids` in a single batched SQL query, loading the stamps
    /// table exactly once regardless of how many sessions are requested.
    /// `base` supplies the non-session filters (source, since, until,
    /// project); its own `session_id` field is ignored.
    ///
    /// Intentionally `pub(crate)`: callers outside the crate that need
    /// multi-session filtering should design the `Query` shape at the
    /// cross-language level rather than using this internal shortcut.
    pub(crate) fn query_turns_in_sessions(
        &self,
        base: &Query,
        session_ids: &[String],
    ) -> Result<Vec<EnrichedTurn>> {
        let tx = self.conns.burn.unchecked_transaction()?;
        let turns = reader::query_turns_in_sessions(&tx, base, session_ids)?;
        tx.commit()?;
        Ok(turns)
    }

    pub fn query_compactions(&self, q: &Query) -> Result<Vec<crate::reader::CompactionEvent>> {
        reader::query_compactions(&self.conns.burn, q)
    }

    pub fn query_relationships(
        &self,
        q: &Query,
    ) -> Result<Vec<crate::reader::SessionRelationshipRecord>> {
        reader::query_relationships(&self.conns.burn, q)
    }

    pub fn query_tool_result_events(
        &self,
        q: &Query,
    ) -> Result<Vec<crate::reader::ToolResultEventRecord>> {
        reader::query_tool_result_events(&self.conns.burn, q)
    }

    pub fn query_user_turns(&self, q: &Query) -> Result<Vec<crate::reader::UserTurnRecord>> {
        reader::query_user_turns(&self.conns.burn, q)
    }

    /// Read per-API-call inferences for the given query window. See
    /// [`Self::append_inferences`] for the underlying table semantics
    /// (issue #434).
    pub fn query_inferences(&self, q: &Query) -> Result<Vec<crate::reader::Inference>> {
        reader::query_inferences(&self.conns.burn, q)
    }

    pub fn list_stamps(&self) -> Result<Vec<Stamp>> {
        reader::list_stamps(&self.conns.burn)
    }

    pub fn count_table(&self, table: &str) -> Result<i64> {
        reader::count_table(&self.conns.burn, table)
    }

    pub fn count_content(&self) -> Result<i64> {
        content::count_content(&self.conns.content)
    }

    // --- ledger fingerprint -----------------------------------------------
    //
    // Cheap polling primitive: a `{count}:{max_ts}:{total_bytes}` triple
    // computed over `turns` in a single SQL roundtrip. Clients store the
    // last-seen value and skip work when the new fingerprint matches.
    //
    // Implementation notes:
    //
    // - `turns` is the right table to fingerprint. It captures every new
    //   turn (count up), every re-ingest of a session that updates a row
    //   (`ts` up — the upstream session log's monotonic timestamp), and
    //   every content shape change (sum of `LENGTH(CAST(record_json AS
    //   BLOB))` up — the BLOB cast forces byte counting, since SQLite's
    //   `LENGTH(TEXT)` would count UTF-8 codepoints and miss byte-shape
    //   rewrites that swap ASCII for non-ASCII at equal codepoint count).
    //   The other derivable tables (`compactions`, `tool_result_events`,
    //   …) change in lockstep with `turns` during ingest, so
    //   fingerprinting `turns` is sufficient for the "did anything
    //   change" question without a multi-table aggregate.
    //
    // - We use `ts` (the upstream message timestamp string) rather than
    //   an `updated_at` row clock because there isn't one — the 2.0
    //   schema stamps each turn with the externally-visible message
    //   timestamp, not a write-time clock. For re-ingest-in-place edge
    //   cases (count unchanged, `ts` unchanged) the `total_bytes` leg
    //   catches content-shape rewrites; for the strict "did anything
    //   change since X" check that's the contract callers actually
    //   want, so we accept the marginal aliasing risk noted in #440.
    //
    // - The query runs as a single `SELECT COUNT(*), MAX(ts),
    //   COALESCE(SUM(LENGTH(CAST(record_json AS BLOB))), 0) FROM turns
    //   WHERE …` — on the canonical `turns` schema, the `COUNT` walks
    //   the primary key, the `MAX(ts)` rides the `idx_turns_ts` index,
    //   and the `SUM` is the only full-row scan. The BLOB cast keeps
    //   the same scan cost (still has to read each `record_json` cell)
    //   but switches `LENGTH` from codepoint to byte counting, which
    //   is what the fingerprint actually wants. Empirically
    //   sub-millisecond on the benches in `LedgerHandle::fingerprint`.

    /// Compute the ledger fingerprint `{count}:{max_mtime_unix}:{total_bytes}`
    /// for the given scope. See [`LedgerFingerprintScope`] for the
    /// filter shapes.
    ///
    /// `max_mtime_unix` is `MAX(ts)` translated to Unix-epoch seconds
    /// via SQLite's `strftime('%s', ts)`. We render epoch seconds
    /// rather than the raw ISO string so the `:` separator stays
    /// unambiguous (the stored `ts` is `YYYY-MM-DDTHH:MM:SS.mmmZ`,
    /// which carries its own colons). Empty ledgers stamp `""` for
    /// the middle field so the triple still round-trips through
    /// equality checks.
    pub fn ledger_fingerprint(&self, scope: &LedgerFingerprintScope) -> Result<String> {
        let (where_sql, bound): (&str, Vec<String>) = match scope {
            LedgerFingerprintScope::AllSessions => ("", Vec::new()),
            LedgerFingerprintScope::Session(s) => ("WHERE session_id = ?", vec![s.clone()]),
            LedgerFingerprintScope::Project(p) => (
                "WHERE project = ? OR project_key = ?",
                vec![p.clone(), p.clone()],
            ),
        };
        let sql = format!(
            "SELECT COUNT(*), \
             COALESCE(CAST(strftime('%s', MAX(ts)) AS TEXT), ''), \
             COALESCE(SUM(LENGTH(CAST(record_json AS BLOB))), 0) \
             FROM turns {where_sql}"
        );
        // rusqlite's `params_from_iter` adapter handles the dynamic
        // binding count — both arms above bind 0, 1, or 2 strings.
        let params = rusqlite::params_from_iter(bound.iter());
        let (count, max_mtime, total_bytes): (i64, String, i64) =
            self.conns
                .burn
                .query_row(&sql, params, |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(format!("{count}:{max_mtime}:{total_bytes}"))
    }

    pub fn query_content(&self, q: &Query) -> Result<Vec<crate::reader::ContentRecord>> {
        content::query(&self.conns.content, q)
    }

    /// Message ids of the turns held for one session.
    pub(crate) fn turn_message_ids(
        &self,
        source: crate::reader::SourceKind,
        session_id: &str,
    ) -> Result<HashSet<String>> {
        reader::turn_message_ids(&self.conns.burn, source.wire_str(), session_id)
    }

    /// Sessions with a request whose turn was skipped by a previous writer.
    pub(crate) fn sessions_missing_turns(&self) -> Result<Vec<(String, String)>> {
        let mut stmt = self.conns.burn.prepare(
            "SELECT DISTINCT i.source, i.session_id FROM inferences AS i
             WHERE NOT EXISTS (
                 SELECT 1 FROM turns AS t WHERE t.source = i.source
                 AND t.session_id = i.session_id AND t.message_id = i.turn_id
             )",
        )?;
        let sessions = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(sessions.collect::<rusqlite::Result<_>>()?)
    }

    /// Codex sessions holding turns that predate request accounting:
    /// ingest re-accounts each from the store.
    pub(crate) fn sessions_awaiting_request_accounting(&self) -> Result<Vec<String>> {
        reader::sessions_awaiting_request_accounting(&self.conns.burn)
    }

    /// Whether Codex session `session_id` holds turns that predate request
    /// accounting.
    pub(crate) fn awaits_request_accounting(&self, session_id: &str) -> Result<bool> {
        reader::awaits_request_accounting(&self.conns.burn, session_id)
    }

    /// Rewrite the held turns among `turns` that predate request
    /// accounting, in place, and replace each rewritten turn's inferences
    /// with its rows in `inferences`. Returns the turns rewritten; every
    /// other turn is untouched.
    pub(crate) fn rewrite_turns(
        &mut self,
        turns: &[crate::reader::TurnRecord],
        inferences: &[crate::reader::Inference],
    ) -> Result<usize> {
        writer::rewrite_turns(&mut self.conns.burn, turns, inferences)
    }

    /// Sessions `session_id` descends from by fork or spawn: the parents
    /// its edges name, their parents, and so on, each once.
    pub(crate) fn ancestor_sessions(
        &self,
        source: crate::reader::SourceKind,
        session_id: &str,
    ) -> Result<Vec<String>> {
        reader::ancestor_sessions(&self.conns.burn, source.wire_str(), session_id)
    }

    /// Codex sessions holding a turn a session they descend from holds
    /// too: the forks and subagents that may hold a copy of it.
    pub(crate) fn sessions_holding_ancestor_turns(&self) -> Result<Vec<String>> {
        reader::sessions_holding_ancestor_turns(&self.conns.burn)
    }

    /// Drop one session's turns `message_ids` with every row derived from
    /// them, content first: a failure between the two leaves the turns
    /// that select them again.
    pub(crate) fn retire_turns(
        &mut self,
        source: crate::reader::SourceKind,
        session_id: &str,
        message_ids: &HashSet<String>,
    ) -> Result<()> {
        let source = source.wire_str();
        content::retire_messages(&mut self.conns.content, source, session_id, message_ids)?;
        writer::retire_turns(&mut self.conns.burn, source, session_id, message_ids)
    }

    // --- content + FTS5 ----------------------------------------------

    pub fn search_content(&self, opts: SearchOptions<'_>) -> Result<Vec<SearchHit>> {
        content::search(&self.conns.content, opts)
    }

    pub fn prune_content_older_than(&mut self, cutoff: &str) -> Result<PruneStats> {
        content::prune_older_than(&mut self.conns.content, cutoff)
    }

    // --- export ------------------------------------------------------

    /// Stream every event row as one JSONL line in the form
    /// `{"v":1,"kind":"turn","record":…}`. The output is byte-equivalent
    /// to what a 1.x JSONL ledger would have written for the same set of
    /// records, sufficient for `jq`/`grep` debugging.
    pub fn export_ledger_jsonl<W: std::io::Write>(&self, w: &mut W) -> Result<()> {
        for kind in [
            "turn",
            "compaction",
            "relationship",
            "tool_result_event",
            "user_turn",
        ] {
            let table = match kind {
                "turn" => "turns",
                "compaction" => "compactions",
                "relationship" => "relationships",
                "tool_result_event" => "tool_result_events",
                "user_turn" => "user_turns",
                _ => unreachable!(),
            };
            let rows = reader::raw_record_jsons(&self.conns.burn, table)?;
            for json in rows {
                writeln!(w, r#"{{"v":1,"kind":"{kind}","record":{json}}}"#)?;
            }
        }
        Ok(())
    }

    /// Stream every stamp row as a JSONL line. `burn stamps export`
    /// uses this for backup / version-control workflows.
    pub fn export_stamps_jsonl<W: std::io::Write>(&self, w: &mut W) -> Result<()> {
        for stamp in self.list_stamps()? {
            let line = serde_json::json!({
                "v": 1,
                "kind": "stamp",
                "ts": stamp.ts,
                "selector": stamp.selector,
                "enrichment": stamp.enrichment,
            });
            writeln!(w, "{}", line)?;
        }
        Ok(())
    }

    // --- state rebuild -----------------------------------------------

    /// Drop the derivable tables in `burn.sqlite` and the entire
    /// `content.sqlite`, then re-create them empty. Stamps are preserved;
    /// the ingest cursors and `last_write_at_ms` are cleared, so the next
    /// ingest rebuilds every session from the relayhistory store. Re-ingest
    /// is the caller's responsibility.
    pub fn rebuild_derivable(&mut self) -> Result<RebuildSummary> {
        let tx = self
            .conns
            .burn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut rows_dropped = 0i64;
        for table in DERIVABLE_TABLES {
            let count: i64 =
                tx.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))?;
            rows_dropped += count;
            tx.execute(&format!("DELETE FROM {table}"), [])?;
        }
        // Replay stamp-synthesized relationships. `relationships` is a
        // derivable table (the relayhistory store is the source of
        // truth) and was dropped above, but stamp-synthesized rows
        // live and die with the stamp itself — `append_stamp` produced
        // them by reading the stamp's `parentAgentId` enrichment, and
        // since stamps are first-party data that survives rebuild we
        // need to re-emit those edges here. Without this replay,
        // subagent parent/child queries would see incomplete graphs
        // until callers happened to re-write each stamp.
        let stamps = reader::list_stamps(&tx)?;
        let synthesized: Vec<_> = stamps
            .iter()
            .filter_map(writer::synthesize_relationship)
            .collect();
        writer::append_relationships(&tx, &synthesized)?;

        let now = writer::debug_now();
        // Blank the ingest cursors: the derived rows they described are
        // gone, so the next ingest resyncs every session from the store.
        tx.execute(
            "UPDATE archive_state SET last_rebuild_at = ?, upstream_cursors_json = '{}', \
             last_write_at_ms = NULL WHERE id = 1",
            params![now],
        )?;
        tx.commit()?;

        // Wipe content + the FTS index. The straightforward
        // `DELETE FROM content` would fire `content_fts_ad` once per
        // row and pay tokenization-heavy work for an index we're about
        // to rebuild anyway, so we drop the sync triggers, bulk-delete,
        // recreate the triggers, then issue a single FTS5 `rebuild`.
        let content_count = content::count_content(&self.conns.content)?;
        self.conns.content.execute_batch(
            "DROP TRIGGER IF EXISTS content_fts_ad;
             DROP TRIGGER IF EXISTS content_fts_au;
             DELETE FROM content;
             CREATE TRIGGER content_fts_ad AFTER DELETE ON content BEGIN
                 INSERT INTO content_fts(content_fts, rowid, body) VALUES('delete', old.rowid, old.body);
             END;
             CREATE TRIGGER content_fts_au AFTER UPDATE ON content BEGIN
                 INSERT INTO content_fts(content_fts, rowid, body) VALUES('delete', old.rowid, old.body);
                 INSERT INTO content_fts(rowid, body) VALUES (new.rowid, new.body);
             END;
             INSERT INTO content_fts(content_fts) VALUES('rebuild');",
        )?;

        Ok(RebuildSummary {
            rows_dropped: rows_dropped as usize,
            content_rows_dropped: content_count as usize,
        })
    }

    /// Snapshot the single-row `archive_state` table as a JSON object —
    /// `{ schema_version, upstream_cursors_json, last_built_at,
    /// last_rebuild_at, last_write_at_ms }`. Powers `state_status`'s `archive` block; kept
    /// here rather than at the SDK verb so callers don't have to bind
    /// to rusqlite directly to read first-party rows.
    pub fn read_archive_state_json(&self) -> Result<String> {
        let row: (i64, String, Option<String>, Option<String>, Option<i64>) = self.conns.burn.query_row(
            "SELECT schema_version, upstream_cursors_json, last_built_at, last_rebuild_at, last_write_at_ms \
             FROM archive_state WHERE id = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )?;
        let value = serde_json::json!({
            "schema_version": row.0,
            "upstream_cursors_json": row.1,
            "last_built_at": row.2,
            "last_rebuild_at": row.3,
            "last_write_at_ms": row.4,
        });
        Ok(value.to_string())
    }

    /// Directly access the `archive_state.upstream_cursors_json` blob.
    /// Cursors are caller-defined JSON; we just round-trip the string.
    pub fn read_cursors(&self) -> Result<String> {
        let cursors: String = self.conns.burn.query_row(
            "SELECT upstream_cursors_json FROM archive_state WHERE id = 1",
            [],
            |r| r.get(0),
        )?;
        Ok(cursors)
    }

    pub fn write_cursors(&mut self, cursors_json: &str) -> Result<()> {
        let now = writer::debug_now();
        self.conns.burn.execute(
            "UPDATE archive_state
             SET upstream_cursors_json = ?,
                 last_built_at = ?
             WHERE id = 1",
            params![cursors_json, now],
        )?;
        Ok(())
    }

    /// Vacuum both databases. Useful after a large prune.
    pub fn vacuum(&mut self) -> Result<()> {
        self.conns.burn.execute_batch("VACUUM")?;
        self.conns.content.execute_batch("VACUUM")?;
        Ok(())
    }

    // --- state reset --------------------------------------------------

    /// Count what a `reset()` would delete without mutating either DB.
    /// Powers the dry-run path of `burn state reset` (no `--force`).
    ///
    /// SQL errors propagate via `Result`. A swallowed `unwrap_or(0)` here
    /// would silently report a healthy zero-count dry-run on a corrupt
    /// ledger and mislead operators into treating reset as a safe no-op.
    pub fn count_reset_targets(&self) -> Result<ResetSummary> {
        let mut rows_dropped = 0i64;
        for table in DERIVABLE_TABLES {
            let count: i64 =
                self.conns
                    .burn
                    .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))?;
            rows_dropped += count;
        }
        let stamps_dropped: i64 =
            self.conns
                .burn
                .query_row("SELECT COUNT(*) FROM stamps", [], |r| r.get(0))?;
        let content_rows_dropped = content::count_content(&self.conns.content)?;
        Ok(ResetSummary {
            rows_dropped: rows_dropped as usize,
            stamps_dropped: stamps_dropped as usize,
            content_rows_dropped: content_rows_dropped as usize,
        })
    }

    /// Wipe **all** derived ledger state, including first-party stamps
    /// and ingest cursors. Stronger than [`Self::rebuild_derivable`],
    /// which preserves stamps.
    ///
    /// After `reset()` runs, both DBs are byte-equivalent to a fresh
    /// `Ledger::open` against an empty `$RELAYBURN_HOME`: every
    /// derivable table is empty, `stamps` is empty, `content.sqlite`
    /// is empty (FTS index included), and `archive_state` is reset to
    /// the bootstrap row (`schema_version` preserved, cursors blanked,
    /// `last_built_at` / `last_rebuild_at` cleared).
    ///
    /// Re-ingest is the caller's responsibility; the CLI offers
    /// `burn state reset --force --reingest` as a convenience that
    /// drives `burn ingest` afterwards.
    pub fn reset(&mut self) -> Result<ResetSummary> {
        // Snapshot counts BEFORE we mutate so the returned summary
        // describes what the call deleted, not what's left.
        let summary = self.count_reset_targets()?;

        // Wipe derivable + stamps in a single transaction so an early
        // failure can't leave the events DB half-emptied.
        let tx = self.conns.burn.transaction()?;
        for table in DERIVABLE_TABLES {
            tx.execute(&format!("DELETE FROM {table}"), [])?;
        }
        tx.execute("DELETE FROM stamps", [])?;
        // Reset archive_state to the bootstrap shape: keep the row
        // (the CHECK constraint pins id=1) and the schema_version, but
        // blank the cursors + build timestamps so the next ingest resyncs
        // every session from the relayhistory store.
        tx.execute(
            "UPDATE archive_state \
             SET upstream_cursors_json = '{}', \
                 last_built_at = NULL, \
                 last_rebuild_at = NULL, \
                 last_write_at_ms = NULL \
             WHERE id = 1",
            [],
        )?;
        tx.commit()?;

        // Wipe content + the FTS index using the same drop-trigger /
        // bulk-delete / rebuild dance as `rebuild_derivable`, so the
        // FTS sync triggers don't pay tokenization cost per row.
        self.conns.content.execute_batch(
            "DROP TRIGGER IF EXISTS content_fts_ad;
             DROP TRIGGER IF EXISTS content_fts_au;
             DELETE FROM content;
             CREATE TRIGGER content_fts_ad AFTER DELETE ON content BEGIN
                 INSERT INTO content_fts(content_fts, rowid, body) VALUES('delete', old.rowid, old.body);
             END;
             CREATE TRIGGER content_fts_au AFTER UPDATE ON content BEGIN
                 INSERT INTO content_fts(content_fts, rowid, body) VALUES('delete', old.rowid, old.body);
                 INSERT INTO content_fts(rowid, body) VALUES (new.rowid, new.body);
             END;
             INSERT INTO content_fts(content_fts) VALUES('rebuild');",
        )?;

        Ok(summary)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RebuildSummary {
    pub rows_dropped: usize,
    pub content_rows_dropped: usize,
}

/// Scope filter for [`Ledger::ledger_fingerprint`]. Surfaced separately
/// from the SDK-level [`crate::FingerprintScope`] so the raw ledger
/// stays decoupled from the path-type-heavy public verb shape.
#[derive(Debug, Clone)]
pub enum LedgerFingerprintScope {
    /// Fingerprint every row in `turns`.
    AllSessions,
    /// Fingerprint only rows matching `session_id = ?`.
    Session(String),
    /// Fingerprint only rows matching `project = ?` or
    /// `project_key = ?`. The two columns hold the human-readable path
    /// and the normalized key respectively; matching either lets
    /// callers pass whichever they have in hand.
    Project(String),
}

/// Counts returned by [`Ledger::reset`] (and by the dry-run sibling
/// [`Ledger::count_reset_targets`]). `rows_dropped` covers the
/// derivable events tables; `stamps_dropped` is split out because
/// stamps are first-party data and the CLI surfaces them separately
/// so callers can see what they're about to lose.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResetSummary {
    pub rows_dropped: usize,
    pub stamps_dropped: usize,
    pub content_rows_dropped: usize,
}

/// Convenience: layout describing where a `Ledger` will land. Callers
/// that want test isolation construct one with `under()` and pass the
/// paths to [`Ledger::open`].
#[cfg(test)]
pub struct LedgerLayout {
    pub home: PathBuf,
    pub burn: PathBuf,
    pub content: PathBuf,
}

#[cfg(test)]
impl LedgerLayout {
    pub fn under(home: impl Into<PathBuf>) -> Self {
        let home = home.into();
        let burn = home.join("burn.sqlite");
        let content = home.join("content.sqlite");
        Self {
            home,
            burn,
            content,
        }
    }
}

#[cfg(test)]
mod request_accounting_tests;
mod requests;
#[cfg(test)]
mod tests;
