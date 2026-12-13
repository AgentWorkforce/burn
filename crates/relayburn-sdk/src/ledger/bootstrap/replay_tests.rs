//! A legacy file may land next to a live, already populated SQLite ledger.
use super::tests::{set_mtime, turn_envelope_line};
use super::*;
use crate::ledger::{Ledger, Query};
use crate::source::fixtures::fixtures_root;
use crate::{ingest_all, HistoryStoreOptions, IngestOptions};
use std::collections::HashSet;
use tempfile::TempDir;

fn open(home: &Path) -> Result<Ledger> {
    Ledger::open(&home.join("burn.sqlite"), &home.join("content.sqlite"))
}

fn newer_snapshot(home: &Path, body: impl AsRef<[u8]>) {
    fs::write(home.join("ledger.jsonl"), body).unwrap();
    set_mtime(&home.join("burn.sqlite"), SystemTime::UNIX_EPOCH);
}

#[test]
fn failed_snapshot_preserves_live_rows_and_replacement_resets_the_watermark() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    let source = home.join("provider/.codex/sessions/2026/04/20");
    fs::create_dir_all(&source).unwrap();
    fs::copy(
        fixtures_root().join("codex/multi-turn.jsonl"),
        source.join("rollout-2026-04-20T02-00-00-sess_multi_1.jsonl"),
    )
    .unwrap();
    let options = IngestOptions {
        ledger_home: Some(home.to_owned()),
        store: HistoryStoreOptions {
            db_path: Some(home.join("history.db")),
            home: Some(home.join("provider")),
        },
        ..Default::default()
    };
    let mut ledger = open(home).unwrap();
    assert_eq!(ingest_all(&mut ledger, &options).unwrap().appended_turns, 2);
    let before = ledger.query_turns(&Query::default()).unwrap();
    let requests = ledger.query_inferences(&Query::default()).unwrap();
    assert_eq!(requests.len(), 2);
    let state = ledger.read_archive_state_json().unwrap();
    let mut export = Vec::new();
    ledger.export_ledger_jsonl(&mut export).unwrap();
    drop(ledger);

    newer_snapshot(home, b"{\"kind\":\"turn\",\"text\":\"\xf0\x9f");
    assert!(matches!(open(home), Err(LedgerError::Io(_))));
    for bad in [
        "",
        "bad JSON",
        r#"{"kind":"turn","record":{}}"#,
        r#"{"kind":"text"}"#,
    ] {
        newer_snapshot(home, bad);
        let ledger = open(home).unwrap();
        assert_eq!(ledger.query_turns(&Query::default()).unwrap(), before);
        assert_eq!(
            ledger.query_inferences(&Query::default()).unwrap(),
            requests
        );
        assert_eq!(ledger.read_archive_state_json().unwrap(), state);
    }

    // Partial files must not replace the mirror even if the first rows parse.
    let prefix = turn_envelope_line("older", "prefix", 12);
    for suffix in [
        "{",
        r#"{"kind":"stamp","selector":{}}"#,
        r#"{"kind":"turn","record":{}}"#,
    ] {
        newer_snapshot(home, format!("{prefix}\n{suffix}"));
        let ledger = open(home).unwrap();
        assert_eq!(ledger.query_turns(&Query::default()).unwrap(), before);
        assert_eq!(
            ledger.query_inferences(&Query::default()).unwrap(),
            requests
        );
        assert_eq!(ledger.read_archive_state_json().unwrap(), state);
    }

    // Older ledgers mix sidecar records with valid event rows.
    export.extend_from_slice(b"{\"kind\":\"text\"}\n{\"kind\":\"tool_result\"}\n");
    newer_snapshot(home, export);
    let mut ledger = open(home).unwrap();
    assert_eq!(ledger.query_turns(&Query::default()).unwrap(), before);
    assert_eq!(ledger.count_table("inferences").unwrap(), 0);
    assert_eq!(ledger.read_cursors().unwrap(), "{}");
    ingest_all(&mut ledger, &options).unwrap();
    assert_eq!(
        ledger.query_inferences(&Query::default()).unwrap(),
        requests
    );
    assert_eq!(ledger.query_turns(&Query::default()).unwrap(), before);
    assert_eq!(
        ingest_all(&mut ledger, &options).unwrap().scanned_sessions,
        0
    );
}

const STAMP: &str = r#"{"kind":"stamp","ts":"2025-01-02T00:00:00Z","selector":{"sessionId":"a"},"enrichment":{"agentId":"child","parentAgentId":"parent"}}"#;
const COMPACTION: &str = r#"{"kind":"compaction","record":{"v":1,"source":"claude-code","sessionId":"a","ts":"2025-01-01T00:00:00Z"}}"#;

#[test]
fn waiting_importer_reads_the_snapshot_after_acquiring_the_write_lock() {
    use std::sync::{mpsc, OnceLock};
    use std::time::Duration;

    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    let mut ledger = open(home).unwrap();
    let mut second = Connection::open(home.join("burn.sqlite")).unwrap();
    let path = home.join("ledger.jsonl");
    fs::write(&path, turn_envelope_line("a", "old", 10)).unwrap();
    // SQLite's busy handler is a function pointer. Signal once the
    // second importer actually contends for the writer, without relying
    // on a sleep to put it in the right place.
    static BLOCKED: OnceLock<mpsc::Sender<()>> = OnceLock::new();
    let (send, recv) = mpsc::channel();
    BLOCKED.set(send).unwrap();
    second
        .busy_handler(Some(|attempt| {
            if attempt == 0 {
                let _ = BLOCKED.get().unwrap().send(());
            }
            std::thread::sleep(Duration::from_millis(1));
            attempt < 5000
        }))
        .unwrap();
    let tx = ledger
        .conns
        .burn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .unwrap();
    std::thread::scope(|scope| {
        let delayed = scope.spawn(|| rebuild_from_jsonl(&mut second, &path));
        recv.recv_timeout(Duration::from_secs(5)).unwrap();
        let newer = turn_envelope_line("a", "new", 42);
        fs::write(&path, &newer).unwrap();
        let mut snapshot = Snapshot::default();
        snapshot.push(&newer).unwrap();
        snapshot.replay(&tx).unwrap();
        tx.commit().unwrap();
        delayed.join().unwrap().unwrap();
    });
    let turns = ledger.query_turns(&Query::default()).unwrap();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].turn.message_id, "new");
}

#[test]
fn replay_rolls_back_every_table_and_the_cursor_on_a_late_sql_error() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    let path = home.join("ledger.jsonl");
    fs::write(&path, turn_envelope_line("orig", "held", 10)).unwrap();
    let mut ledger = open(home).unwrap();
    ledger.write_cursors(r#"{"watermark":123}"#).unwrap();
    let original = ledger.query_turns(&Query::default()).unwrap();
    let state = ledger.read_archive_state_json().unwrap();
    let turn = turn_envelope_line("a", "new", 42);
    fs::write(&path, format!("{turn}\n{STAMP}\n{COMPACTION}")).unwrap();
    ledger
        .conns
        .burn
        .execute_batch(
            "CREATE TRIGGER stop_replay BEFORE INSERT ON compactions
         BEGIN SELECT RAISE(ABORT, 'abort replay'); END;",
        )
        .unwrap();
    let err = rebuild_from_jsonl(&mut ledger.conns.burn, &path).unwrap_err();
    assert!(err.to_string().contains("abort replay"));
    assert_eq!(ledger.query_turns(&Query::default()).unwrap(), original);
    assert_eq!(ledger.read_archive_state_json().unwrap(), state);
    assert_eq!(ledger.count_table("relationships").unwrap(), 0);
    assert_eq!(ledger.count_table("stamps").unwrap(), 0);
    ledger
        .conns
        .burn
        .execute_batch("DROP TRIGGER stop_replay")
        .unwrap();
    rebuild_from_jsonl(&mut ledger.conns.burn, &path).unwrap();
    assert_eq!(ledger.count_table("compactions").unwrap(), 1);
    assert_eq!(ledger.count_table("relationships").unwrap(), 1);
    assert_eq!(ledger.count_table("stamps").unwrap(), 1);
    assert_eq!(
        ledger.query_turns(&Query::default()).unwrap()[0]
            .turn
            .message_id,
        "new"
    );
}

#[test]
fn repeated_legacy_replay_keeps_live_stamps_and_order_without_duplicating_imports() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    let first = turn_envelope_line("a", "one", 1);
    let second = turn_envelope_line("a", "two", 2);
    let other = turn_envelope_line("b", "foreign", 3);
    let same_time = STAMP.replace("child", "other-child");
    let range = r#"{"kind":"stamp","ts":"2025-01-02T00:00:00Z","selector":{"range":{"fromMessageId":"two","toMessageId":"two"}},"enrichment":{"workflowId":"only-second"}}"#;
    let snapshot = format!("{first}\n{STAMP}\n{same_time}\n{range}\n{range}\n");
    fs::write(home.join("ledger.jsonl"), &snapshot).unwrap();
    let mut ledger = open(home).unwrap();
    assert_eq!(ledger.count_table("stamps").unwrap(), 3);
    let mut live: Stamp = serde_json::from_str(STAMP).unwrap();
    // A new annotation with the same derived edge must not refresh usage.
    let before = ledger.last_write_at_ms().unwrap();
    live.enrichment.insert("project".into(), "demo".into());
    ledger.append_stamp(&live).unwrap();
    assert_eq!(ledger.last_write_at_ms().unwrap(), before);
    live.enrichment.insert("agentId".into(), "live".into());
    ledger.append_stamp(&live).unwrap();
    let expected = ledger.list_stamps().unwrap();
    assert_eq!(expected.len(), 5);
    drop(ledger);

    let mut body = snapshot;
    for turn in [second, other] {
        body.push_str(&format!("{turn}\n"));
        newer_snapshot(home, &body);
        let ledger = open(home).unwrap();
        assert_eq!(ledger.list_stamps().unwrap(), expected);
        assert_eq!(ledger.count_table("relationships").unwrap(), 3);
        let turns = ledger.query_turns(&Query::default()).unwrap();
        assert_eq!(turns[0].enrichment["agentId"], "live");
        let matches: Vec<_> = turns
            .iter()
            .filter(|t| t.enrichment.contains_key("workflowId"))
            .map(|t| t.turn.message_id.as_str())
            .collect();
        assert_eq!(matches, ["two"]);
    }

    // A stamps backup alone is additive, even without a turn envelope.
    newer_snapshot(home, STAMP.replace("child", "fourth-child"));
    let ledger = open(home).unwrap();
    assert_eq!(ledger.count_table("stamps").unwrap(), 6);
    assert_eq!(ledger.count_table("relationships").unwrap(), 4);
    assert_eq!(ledger.count_table("turns").unwrap(), 3);
}

#[test]
fn replay_keeps_the_last_same_time_override_and_appends_only_new_occurrences() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    let turn = turn_envelope_line("a", "one", 1);
    let a = STAMP.replace("child", "A");
    let b = STAMP.replace("child", "B");
    let mut snapshot = format!("{turn}\n{a}\n{b}\n{a}\n");
    let check = |ledger: &Ledger, expected: &[&str]| {
        let stamps = ledger.list_stamps().unwrap();
        let ids: Vec<_> = stamps
            .iter()
            .map(|s| s.enrichment["agentId"].as_str())
            .collect();
        assert_eq!(ids, expected);
        let turns = ledger.query_turns(&Query::default()).unwrap();
        assert_eq!(turns[0].enrichment["agentId"], *expected.last().unwrap());
    };

    fs::write(home.join("ledger.jsonl"), &snapshot).unwrap();
    let mut ledger = open(home).unwrap();
    check(&ledger, &["A", "B", "A"]);
    let live = serde_json::from_str(&STAMP.replace("child", "live")).unwrap();
    ledger.append_stamp(&live).unwrap();
    drop(ledger);

    newer_snapshot(home, &snapshot);
    check(&open(home).unwrap(), &["A", "B", "A", "live"]);
    snapshot.push_str(&format!("{b}\n"));
    for _ in 0..2 {
        newer_snapshot(home, &snapshot);
        let ledger = open(home).unwrap();
        check(&ledger, &["A", "B", "A", "live", "B"]);
        assert_eq!(ledger.count_table("relationships").unwrap(), 3);
    }
}

#[test]
fn old_duplicate_rows_do_not_consume_a_later_override() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    let mut ledger = open(home).unwrap();
    let a: Stamp = serde_json::from_str(STAMP).unwrap();
    ledger.append_stamp(&a).unwrap();
    ledger.append_stamp(&a).unwrap();
    drop(ledger);

    let turn = turn_envelope_line("a", "one", 1);
    let b = STAMP.replace("child", "other");
    for _ in 0..2 {
        newer_snapshot(home, format!("{turn}\n{STAMP}\n{b}\n{STAMP}"));
        let ledger = open(home).unwrap();
        assert_eq!(ledger.count_table("stamps").unwrap(), 4);
        let turns = ledger.query_turns(&Query::default()).unwrap();
        assert_eq!(turns[0].enrichment["agentId"], "child");
    }
}

#[test]
fn replay_with_a_saved_suffix_matches_a_fresh_import() {
    let turn = turn_envelope_line("a", "one", 1);
    let a = STAMP.replace("child", "A");
    let b = STAMP.replace("child", "B");
    for first in [
        a.clone(),
        a.replace(r#""sessionId":"a""#, r#""messageId":"one""#),
    ] {
        let snapshot = format!("{turn}\n{first}\n{b}");
        let fresh = TempDir::new().unwrap();
        fs::write(fresh.path().join("ledger.jsonl"), &snapshot).unwrap();
        let expected = open(fresh.path())
            .unwrap()
            .query_turns(&Query::default())
            .unwrap();
        assert_eq!(expected[0].enrichment["agentId"], "B");

        let upgraded = TempDir::new().unwrap();
        let home = upgraded.path();
        fs::write(home.join("ledger.jsonl"), format!("{turn}\n{b}")).unwrap();
        drop(open(home).unwrap());
        newer_snapshot(home, &snapshot);
        let ledger = open(home).unwrap();
        assert_eq!(ledger.query_turns(&Query::default()).unwrap(), expected);
        let stamps = ledger.list_stamps().unwrap();
        drop(ledger);
        newer_snapshot(home, &snapshot);
        let ledger = open(home).unwrap();
        assert_eq!(ledger.query_turns(&Query::default()).unwrap(), expected);
        assert_eq!(ledger.list_stamps().unwrap(), stamps);
    }
}

#[test]
fn interleaved_sessions_reuse_every_saved_occurrence() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    let b = STAMP.replace("\"a\"", "\"b\"");
    fs::write(home.join("ledger.jsonl"), &b).unwrap();
    drop(open(home).unwrap());
    // B is already on disk. The two A occurrences land adjacent to
    // each other, and must both be available on the next replay.
    for _ in 0..3 {
        newer_snapshot(home, format!("{STAMP}\n{b}\n{STAMP}"));
        assert_eq!(open(home).unwrap().count_table("stamps").unwrap(), 3);
    }
}

#[test]
fn new_stamp_in_another_session_preserves_a_live_override() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    let turn = turn_envelope_line("b", "one", 1);
    let a = STAMP.replace("child", "A");
    let b = STAMP.replace("child", "B").replace("\"a\"", "\"b\"");
    let c: Stamp = serde_json::from_str(&b.replace("\"B\"", "\"C\"")).unwrap();
    fs::write(home.join("ledger.jsonl"), format!("{turn}\n{b}")).unwrap();
    let mut ledger = open(home).unwrap();
    ledger.append_stamp(&c).unwrap();
    drop(ledger);
    for _ in 0..2 {
        newer_snapshot(home, format!("{turn}\n{a}\n{b}"));
        let ledger = open(home).unwrap();
        assert_eq!(ledger.count_table("stamps").unwrap(), 3);
        let turns = ledger.query_turns(&Query::default()).unwrap();
        assert_eq!(turns[0].enrichment["agentId"], "C");
    }
}

#[test]
fn a_stamps_only_restore_preserves_order_until_the_session_is_ingested() {
    let b = STAMP.replace("child", "B");
    let a = STAMP
        .replace("child", "A")
        .replace(r#""sessionId":"a""#, r#""messageId":"one""#);
    let envelope: serde_json::Value =
        serde_json::from_str(&turn_envelope_line("a", "one", 1)).unwrap();
    let turn = serde_json::from_value(envelope["record"].clone()).unwrap();
    for prefix in [String::new(), turn_envelope_line("a", "previous", 5)] {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path();
        fs::write(home.join("ledger.jsonl"), format!("{prefix}\n{b}")).unwrap();
        drop(open(home).unwrap());
        newer_snapshot(home, format!("{a}\n{b}"));
        let mut ledger = open(home).unwrap();
        ledger.append_turns(std::slice::from_ref(&turn)).unwrap();
        let rows = ledger.query_turns(&Query::default()).unwrap();
        let later = rows.iter().find(|r| r.turn.message_id == "one").unwrap();
        assert_eq!(later.enrichment["agentId"], "B");
    }
}

#[test]
fn a_corrected_turn_timestamp_does_not_reverse_saved_stamp_order() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    let turn = turn_envelope_line("a", "one", 1);
    let b = STAMP.replace("child", "B");
    let a = STAMP.replace("child", "A").replace(
        r#""sessionId":"a""#,
        r#""sessionId":"a","range":{"toMessageId":"one","fromTs":"2025-01-02T00:00:00Z"}"#,
    );
    fs::write(home.join("ledger.jsonl"), &b).unwrap();
    drop(open(home).unwrap());
    newer_snapshot(home, format!("{turn}\n{a}\n{b}"));
    drop(open(home).unwrap());
    newer_snapshot(home, turn.replace("2025-01-01", "2025-01-02"));
    let ledger = open(home).unwrap();
    let rows = ledger.query_turns(&Query::default()).unwrap();
    assert_eq!(rows[0].enrichment["agentId"], "B");
}

#[test]
fn snapshot_order_only_supersedes_live_tags_on_overlapping_message_ranges() {
    let turns = format!(
        "{}\n{}",
        turn_envelope_line("a", "one", 1),
        turn_envelope_line("a", "two", 2)
    );
    let stamp = |role: &str, from: &str, to: &str| {
        serde_json::json!({
            "kind": "stamp", "ts": "2025-01-02T00:00:00Z",
            "selector": {"sessionId":"a","range":{"fromMessageId":from,"toMessageId":to}},
            "enrichment":{"role":role}
        })
        .to_string()
    };
    for (end, expected) in [("one", "C"), ("two", "B")] {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path();
        let a = stamp("A", "one", end);
        let b = stamp("B", "two", "two");
        let c = serde_json::from_str(&stamp("C", "two", "two")).unwrap();
        fs::write(home.join("ledger.jsonl"), format!("{turns}\n{b}")).unwrap();
        let mut ledger = open(home).unwrap();
        ledger.append_stamp(&c).unwrap();
        drop(ledger);
        for _ in 0..2 {
            newer_snapshot(home, format!("{turns}\n{a}\n{b}"));
            let ledger = open(home).unwrap();
            let rows = ledger.query_turns(&Query::default()).unwrap();
            assert_eq!(rows[0].enrichment["role"], "A");
            assert_eq!(rows[1].enrichment["role"], expected);
        }
    }
}

#[test]
fn initial_legacy_import_salvages_valid_records_and_normalizes_old_tool_events() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    let legacy =
        fs::read_to_string(fixtures_root().join("cli-golden/ledger/ledger.jsonl")).unwrap();
    let bad_stamp = r#"{"kind":"stamp","ts":"t","selector":{},"enrichment":{"role":"bad"}}"#;
    fs::write(
        home.join("ledger.jsonl"),
        format!("{legacy}\n{bad_stamp}\ninvalid\n{COMPACTION}\n"),
    )
    .unwrap();
    let ledger = open(home).unwrap();
    for (table, count) in [
        ("turns", 7),
        ("user_turns", 3),
        ("stamps", 1),
        ("relationships", 4),
        ("compactions", 1),
    ] {
        assert_eq!(ledger.count_table(table).unwrap(), count, "{table}");
    }
    let events = ledger.query_tool_result_events(&Query::default()).unwrap();
    assert_eq!(events.len(), 3);
    assert_eq!(events[0].event_index, 0);
    assert_eq!(
        events[0].event_source,
        crate::reader::ToolResultEventSource::ToolResult
    );
}

#[test]
fn live_updates_after_replay_only_advance_freshness_when_rows_change() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    let path = home.join("ledger.jsonl");
    fs::write(&path, turn_envelope_line("a", "held", 10)).unwrap();
    let mut ledger = open(home).unwrap();
    let mut turn = ledger
        .query_turns(&Query::default())
        .unwrap()
        .remove(0)
        .turn;
    let initial = ledger.last_write_at_ms().unwrap();
    ledger.refresh_projects(std::iter::once(&turn)).unwrap();
    assert_eq!(ledger.last_write_at_ms().unwrap(), initial);
    turn.project = Some("/new".into());
    ledger.refresh_projects(std::iter::once(&turn)).unwrap();
    assert!(ledger.last_write_at_ms().unwrap() > initial);

    let envelope: serde_json::Value = serde_json::from_str(COMPACTION).unwrap();
    let records = [serde_json::from_value(envelope["record"].clone()).unwrap()];
    assert_eq!(ledger.append_compactions(&records).unwrap(), 1);
    assert_eq!(
        ledger.query_compactions(&Query::default()).unwrap(),
        records
    );
    ledger
        .conns
        .burn
        .execute("UPDATE archive_state SET last_write_at_ms = 1", [])
        .unwrap();
    assert_eq!(ledger.append_compactions(&records).unwrap(), 0);
    assert_eq!(ledger.last_write_at_ms().unwrap(), Some(1));

    let retire = |ledger: &mut Ledger| {
        ledger
            .retire_turns(turn.source, "a", &HashSet::from(["held".to_string()]))
            .unwrap();
    };
    retire(&mut ledger);
    assert!(ledger.last_write_at_ms().unwrap() > Some(1));
    ledger
        .conns
        .burn
        .execute("UPDATE archive_state SET last_write_at_ms = 1", [])
        .unwrap();
    retire(&mut ledger);
    assert_eq!(ledger.last_write_at_ms().unwrap(), Some(1));
}
