//! Integration tests for the SQLite-only ledger redesign.
//!
//! Each acceptance bullet from #259 has a test below; the comment on
//! each `#[test]` cites the bullet it covers.

use std::collections::BTreeMap;
use std::sync::{Arc, Barrier, Mutex};
use std::thread;

use crate::reader::{
    ContentKind, ContentRecord, ContentRole, RelationshipSourceKind, RelationshipType,
    SessionRelationshipRecord, SourceKind, ToolCall, TurnRecord, Usage,
};
use tempfile::TempDir;

use super::*;

fn open_in(tmp: &TempDir) -> Ledger {
    let layout = LedgerLayout::under(tmp.path());
    Ledger::open(&layout.burn, &layout.content).unwrap()
}

fn make_turn(session: &str, message: &str, ts: &str, input: u64) -> TurnRecord {
    TurnRecord {
        v: 1,
        source: SourceKind::ClaudeCode,
        session_id: session.into(),
        session_path: None,
        message_id: message.into(),
        turn_index: 0,
        request_count: None,
        ts: ts.into(),
        model: "claude-sonnet-4-6".into(),
        project: Some("burn".into()),
        project_key: Some("burn".into()),
        usage: Usage {
            input,
            output: 5,
            reasoning: 0,
            cache_read: 100,
            cache_create_5m: 0,
            cache_create_1h: 0,
        },
        tool_calls: vec![ToolCall {
            id: "t1".into(),
            name: "bash".into(),
            target: None,
            args_hash: "abcd".into(),
            is_error: None,
            edit_pre_hash: None,
            edit_post_hash: None,
            skill_name: None,
            replaced_tools: None,
            collapsed_calls: None,
        }],
        files_touched: None,
        subagent: None,
        stop_reason: None,
        activity: None,
        retries: None,
        has_edits: None,
        fidelity: None,
        reasoning: None,
    }
}

fn make_content(session: &str, message: &str, text: &str) -> ContentRecord {
    ContentRecord {
        v: 1,
        source: SourceKind::ClaudeCode,
        session_id: session.into(),
        message_id: message.into(),
        ts: "2025-01-01T00:00:00Z".into(),
        role: ContentRole::Assistant,
        kind: ContentKind::Text,
        text: Some(text.into()),
        tool_use: None,
        tool_result: None,
    }
}

#[test]
fn open_creates_both_dbs_and_no_extras() {
    // Acceptance: steady-state layout is `burn.sqlite` + `content.sqlite`.
    // Nothing else: no JSONL, no .idx, no .lock, no archive.sqlite.
    let tmp = TempDir::new().unwrap();
    let _l = open_in(&tmp);

    let entries: Vec<_> = std::fs::read_dir(tmp.path())
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.file_name().into_string().unwrap()))
        .collect();
    let names: std::collections::HashSet<_> = entries.iter().cloned().collect();
    // burn.sqlite + content.sqlite, plus the WAL/shm sidecars SQLite
    // creates in WAL mode. Anything *else* — `ledger.jsonl`, `*.idx`,
    // `*.lock`, `archive.sqlite`, a `content/` directory — would mean
    // we regressed back to the 1.x layout.
    let allowed_prefixes = ["burn.sqlite", "content.sqlite"];
    for name in &names {
        let ok = allowed_prefixes
            .iter()
            .any(|p| name == p || name.starts_with(&format!("{p}-")));
        assert!(ok, "unexpected file in layout: {name}");
    }
    assert!(names.iter().any(|n| n == "burn.sqlite"));
    assert!(names.iter().any(|n| n == "content.sqlite"));
}

#[test]
fn no_lock_files_after_concurrent_writers() {
    // Acceptance: no file-lock module. After 100 concurrent appends from
    // separate Ledger handles, the only files on disk are the two DBs +
    // WAL/shm sidecars.
    let tmp = TempDir::new().unwrap();
    let layout = LedgerLayout::under(tmp.path());
    // Pre-create the schema once so the threads don't race the DDL.
    {
        let _ = Ledger::open(&layout.burn, &layout.content).unwrap();
    }

    let burn = layout.burn.clone();
    let content = layout.content.clone();
    let barrier = Arc::new(Barrier::new(8));
    let mut handles = Vec::new();
    for tid in 0..8 {
        let burn = burn.clone();
        let content = content.clone();
        let barrier = barrier.clone();
        handles.push(thread::spawn(move || {
            let mut ledger = Ledger::open(&burn, &content).unwrap();
            barrier.wait();
            for i in 0..25 {
                // Independent writers may bill the same usage at the
                // same instant, even when the model and tools match.
                let t = make_turn(
                    &format!("sess-{tid}-{i}"),
                    &format!("m-{tid}-{i}"),
                    "2025-01-01T00:00:00Z",
                    10,
                );
                ledger.append_turns(&[t]).unwrap();
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }

    let ledger = Ledger::open(&layout.burn, &layout.content).unwrap();
    assert_eq!(ledger.count_table("turns").unwrap(), 200);

    let names: Vec<_> = std::fs::read_dir(tmp.path())
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.file_name().into_string().unwrap()))
        .collect();
    for name in &names {
        assert!(!name.ends_with(".lock"), "lockfile leaked: {name}");
        assert!(!name.ends_with(".idx"), "index sidecar leaked: {name}");
        assert!(name != "ledger.jsonl", "JSONL ledger leaked");
        assert!(name != "archive.sqlite", "archive.sqlite leaked");
    }
}

#[test]
fn a_shape_match_alone_cannot_suppress_an_independent_turn() {
    let tmp = TempDir::new().unwrap();
    let mut ledger = open_in(&tmp);
    let make = |id| make_turn("s", id, "2025-01-01T00:00:00Z", 10);
    let mut split = make("split");
    split.usage.input = 5;
    split.usage.output = 10;
    let mut other_source = make("other-harness");
    other_source.source = SourceKind::Opencode;
    let mut later = make("later");
    later.turn_index = 1;
    let mut tool = make("tool");
    tool.tool_calls[0].args_hash.push_str("different");
    let distinct = [make("original"), split, other_source, later, tool];
    assert_eq!(ledger.append_turns(&distinct).unwrap(), distinct.len());
    assert_eq!(ledger.append_turns(&distinct).unwrap(), 0);
    assert_eq!(ledger.append_turns(&[make("renamed")]).unwrap(), 0);
}

#[test]
fn layer_one_dedup_by_unique_constraint() {
    // Acceptance: re-ingesting the same (source, session_id, message_id)
    // is a UNIQUE-collision no-op.
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);

    let t = make_turn("s1", "m1", "2025-01-01T00:00:00Z", 10);
    assert_eq!(l.append_turns(std::slice::from_ref(&t)).unwrap(), 1);
    // Identical ingest: ignored.
    assert_eq!(l.append_turns(std::slice::from_ref(&t)).unwrap(), 0);
    assert_eq!(l.count_table("turns").unwrap(), 1);
}

#[test]
fn layer_two_dedup_by_content_fingerprint() {
    // Acceptance: same shape under a fresh messageId produces no row.
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);

    let original = make_turn("s1", "m1", "2025-01-01T00:00:00Z", 10);
    let renamed = make_turn("s1", "m2-different", "2025-01-01T00:00:00Z", 10);
    assert_eq!(l.append_turns(&[original]).unwrap(), 1);
    // Fingerprint matches the first turn's shape — collapsed.
    assert_eq!(l.append_turns(&[renamed]).unwrap(), 0);
    assert_eq!(l.count_table("turns").unwrap(), 1);
}

#[test]
fn layer_two_distinguishes_different_shapes() {
    // Sanity: two turns with the same id key but genuinely different
    // shape should both land. (Layer-1 already prevents the id from
    // colliding, so we vary the messageId here.)
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);

    let a = make_turn("s1", "m1", "2025-01-01T00:00:00Z", 10);
    let mut b = make_turn("s1", "m2", "2025-01-01T00:00:01Z", 10);
    b.usage.input = 999; // genuinely different cost shape
    assert_eq!(l.append_turns(&[a]).unwrap(), 1);
    assert_eq!(l.append_turns(&[b]).unwrap(), 1);
    assert_eq!(l.count_table("turns").unwrap(), 2);
}

#[test]
fn stamps_survive_state_rebuild() {
    // Acceptance: stamps written via `burn stamp` survive
    // `burn state rebuild` unchanged.
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);

    let mut enrichment = BTreeMap::new();
    enrichment.insert("role".into(), "fix-bug".into());
    let stamp = Stamp::new(
        "2025-01-01T00:00:00Z",
        StampSelector {
            session_id: Some("s1".into()),
            ..Default::default()
        },
        enrichment.clone(),
    )
    .unwrap();
    l.append_stamp(&stamp).unwrap();

    // Add some derivable rows so we can confirm rebuild drops them.
    l.append_turns(&[make_turn("s1", "m1", "2025-01-01T00:00:00Z", 10)])
        .unwrap();
    assert_eq!(l.count_table("turns").unwrap(), 1);
    assert_eq!(l.count_table("stamps").unwrap(), 1);

    let summary = l.rebuild_derivable().unwrap();
    assert_eq!(summary.rows_dropped, 1);

    assert_eq!(l.count_table("turns").unwrap(), 0);
    assert_eq!(l.count_table("stamps").unwrap(), 1);

    let stamps = l.list_stamps().unwrap();
    assert_eq!(stamps.len(), 1);
    assert_eq!(
        stamps[0].enrichment.get("role").map(String::as_str),
        Some("fix-bug")
    );
}

#[test]
fn state_rebuild_clears_the_ingest_cursors() {
    // The derived rows the cursors described are gone, so the next ingest
    // must resync every session.
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);

    l.write_cursors(r#"{"claude-code": "2025-01-01T00:00:00Z"}"#)
        .unwrap();
    l.append_turns(&[make_turn("s1", "m1", "2025-01-01T00:00:00Z", 10)])
        .unwrap();
    l.rebuild_derivable().unwrap();

    assert_eq!(l.read_cursors().unwrap(), "{}");
}

#[test]
fn reset_wipes_derivable_stamps_content_and_cursors() {
    // `reset()` is the harder-hitting sibling of `rebuild_derivable`:
    // unlike rebuild, it MUST drop stamps and blank ingest cursors so
    // a follow-up `burn ingest` walks every upstream file from offset
    // 0. This test pins all three behaviours.
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);

    l.write_cursors(r#"{"claude-code": "2025-01-01T00:00:00Z"}"#)
        .unwrap();

    let mut enrichment = BTreeMap::new();
    enrichment.insert("role".into(), "fix-bug".into());
    let stamp = Stamp::new(
        "2025-01-01T00:00:00Z",
        StampSelector {
            session_id: Some("s1".into()),
            ..Default::default()
        },
        enrichment,
    )
    .unwrap();
    l.append_stamp(&stamp).unwrap();

    l.append_turns(&[make_turn("s1", "m1", "2025-01-01T00:00:00Z", 10)])
        .unwrap();
    l.append_content(&[make_content("s1", "m1", "out of memory error")])
        .unwrap();

    assert_eq!(l.count_table("turns").unwrap(), 1);
    assert_eq!(l.count_table("stamps").unwrap(), 1);
    assert_eq!(l.count_content().unwrap(), 1);

    let summary = l.reset().unwrap();
    assert_eq!(summary.rows_dropped, 1, "1 derivable row dropped (turns)");
    assert_eq!(summary.stamps_dropped, 1);
    assert_eq!(summary.content_rows_dropped, 1);

    assert_eq!(l.count_table("turns").unwrap(), 0);
    assert_eq!(l.count_table("stamps").unwrap(), 0);
    assert_eq!(l.count_content().unwrap(), 0);
    assert_eq!(
        l.read_cursors().unwrap(),
        "{}",
        "reset blanks ingest cursors"
    );

    // FTS must also be empty so post-reset search returns nothing.
    let post = l.search_content(SearchOptions::new("memory")).unwrap();
    assert!(post.is_empty(), "FTS5 should be empty after reset");
}

#[test]
fn count_reset_targets_does_not_mutate() {
    // The dry-run path of `burn state reset` calls
    // `count_reset_targets()` and prints the would-drop counts. The
    // call MUST be read-only — a stray DELETE here would silently turn
    // every dry-run into a destructive op.
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);

    let mut enrichment = BTreeMap::new();
    enrichment.insert("role".into(), "fix-bug".into());
    let stamp = Stamp::new(
        "2025-01-01T00:00:00Z",
        StampSelector {
            session_id: Some("s1".into()),
            ..Default::default()
        },
        enrichment,
    )
    .unwrap();
    l.append_stamp(&stamp).unwrap();
    l.append_turns(&[make_turn("s1", "m1", "2025-01-01T00:00:00Z", 10)])
        .unwrap();
    l.append_content(&[make_content("s1", "m1", "hello")])
        .unwrap();

    let preview = l.count_reset_targets().unwrap();
    assert_eq!(preview.rows_dropped, 1);
    assert_eq!(preview.stamps_dropped, 1);
    assert_eq!(preview.content_rows_dropped, 1);

    // Nothing changed on disk.
    assert_eq!(l.count_table("turns").unwrap(), 1);
    assert_eq!(l.count_table("stamps").unwrap(), 1);
    assert_eq!(l.count_content().unwrap(), 1);

    // A second call returns the same numbers — idempotent dry-run.
    let preview2 = l.count_reset_targets().unwrap();
    assert_eq!(preview, preview2);
}

#[test]
fn count_reset_targets_propagates_sql_errors() {
    // Regression: before #341 review, this method swallowed
    // `query_row` failures via `unwrap_or(0)` and reported a clean
    // zero-count summary on a corrupt ledger. Drop the `turns` table
    // out from under the open connection (a stand-in for any
    // schema/corruption fault that would normally surface a
    // `LedgerError::Sqlite`) and confirm the call now errors instead
    // of silently returning `Ok(ResetSummary::default())`.
    let tmp = TempDir::new().unwrap();
    let l = open_in(&tmp);
    l.conns.burn.execute("DROP TABLE turns", []).unwrap();

    let result = l.count_reset_targets();
    assert!(
        result.is_err(),
        "expected SQL failure to propagate, got {:?}",
        result
    );
}

#[test]
fn reset_is_idempotent_on_empty_ledger() {
    // Running reset on a fresh ledger should be a no-op: zero counts,
    // both DBs still openable, archive_state row still present (the
    // CHECK constraint pins id=1, so "delete + reinsert" would have
    // tripped the constraint).
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);

    let summary = l.reset().unwrap();
    assert_eq!(summary, ResetSummary::default());

    // archive_state row survives — read_cursors() reads `id = 1` and
    // would error on a missing row.
    assert_eq!(l.read_cursors().unwrap(), "{}");

    // A second reset still works (re-checks transaction path).
    let again = l.reset().unwrap();
    assert_eq!(again, ResetSummary::default());
}

#[test]
fn rebuild_clears_content_and_fts_index() {
    // Acceptance: `burn state rebuild` regenerates the entire
    // content.sqlite (including the FTS index).
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);

    l.append_content(&[make_content("ses_a", "m1", "out of memory error")])
        .unwrap();
    let pre = l.search_content(SearchOptions::new("memory")).unwrap();
    assert_eq!(pre.len(), 1, "FTS5 should match before rebuild");

    l.rebuild_derivable().unwrap();
    assert_eq!(l.count_content().unwrap(), 0);
    let post = l.search_content(SearchOptions::new("memory")).unwrap();
    assert!(post.is_empty(), "FTS5 should match nothing after rebuild");
}

#[test]
fn fts5_search_returns_ranked_snippets() {
    // Acceptance: FTS5 search returns ranked hits with snippets across
    // content bodies; tested against a populated content.sqlite with
    // multi-word queries, phrase queries, and boolean operators.
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);
    l.append_content(&[
        make_content(
            "ses_a",
            "m1",
            "the build failed with an out of memory error",
        ),
        make_content("ses_a", "m2", "permission denied while reading file"),
        make_content("ses_b", "m1", "out of memory: killed by oom-killer"),
    ])
    .unwrap();

    // Multi-word AND.
    let hits = l
        .search_content(SearchOptions::new("build memory"))
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert!(hits[0].snippet.contains("<b>"));

    // Phrase query.
    let phrase = l
        .search_content(SearchOptions::new(r#""out of memory""#))
        .unwrap();
    assert_eq!(phrase.len(), 2);
    assert!(phrase[0].rank <= phrase[1].rank, "ranks ordered low→high");

    // Boolean OR. Quote `oom-killer` so the FTS5 parser treats `-` as
    // a token separator instead of a column-restrict operator.
    let bool_q = l
        .search_content(SearchOptions::new(r#"permission OR "oom killer""#))
        .unwrap();
    assert_eq!(bool_q.len(), 2);

    // Session filter.
    let scoped = l
        .search_content(SearchOptions {
            query: "memory",
            limit: 25,
            session_id: Some("ses_a"),
        })
        .unwrap();
    assert_eq!(scoped.len(), 1);
    assert_eq!(scoped[0].session_id, "ses_a");
}

#[test]
fn fts5_index_stays_consistent_across_insert_delete() {
    // Acceptance: FTS5 index stays consistent across content
    // insert/delete via the sync triggers.
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);
    l.append_content(&[make_content("ses_a", "m1", "needle in haystack")])
        .unwrap();
    assert_eq!(
        l.search_content(SearchOptions::new("needle"))
            .unwrap()
            .len(),
        1
    );

    // Bypass: prune everything older than the future.
    l.prune_content_older_than("zzzz").unwrap();
    assert_eq!(l.count_content().unwrap(), 0);
    // Trigger should have removed the FTS row too.
    assert_eq!(
        l.search_content(SearchOptions::new("needle"))
            .unwrap()
            .len(),
        0
    );

    // Re-add: trigger should restore the FTS row.
    l.append_content(&[make_content("ses_a", "m1", "needle in haystack")])
        .unwrap();
    assert_eq!(
        l.search_content(SearchOptions::new("needle"))
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn stamp_synthesizes_spawn_env_relationship() {
    // Sanity: a stamp with parentAgentId injects the implied subagent
    // relationship row, mirroring the TS adapter so analytics see the
    // edge even if the source log didn't carry it.
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);

    let mut enrichment = BTreeMap::new();
    enrichment.insert("parentAgentId".into(), "parent-1".into());
    enrichment.insert("agentId".into(), "child-1".into());
    let stamp = Stamp::new(
        "2025-01-01T00:00:00Z",
        StampSelector {
            session_id: Some("child-session".into()),
            ..Default::default()
        },
        enrichment,
    )
    .unwrap();
    l.append_stamp(&stamp).unwrap();

    let rels = l.query_relationships(&Query::default()).unwrap();
    assert_eq!(rels.len(), 1);
    assert_eq!(rels[0].source, RelationshipSourceKind::SpawnEnv);
    assert_eq!(rels[0].relationship_type, RelationshipType::Subagent);
    assert_eq!(rels[0].related_session_id.as_deref(), Some("parent-1"));
    assert_eq!(rels[0].agent_id.as_deref(), Some("child-1"));
    assert!(
        l.last_write_at_ms().unwrap().is_some(),
        "a newly synthesized derived relationship should refresh ledger freshness"
    );
}

#[test]
fn annotation_only_stamp_does_not_refresh_ledger_freshness() {
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);
    let mut enrichment = BTreeMap::new();
    enrichment.insert("role".into(), "fix-bug".into());
    let stamp = Stamp::new(
        "2025-01-01T00:00:00Z",
        StampSelector {
            session_id: Some("s1".into()),
            ..Default::default()
        },
        enrichment,
    )
    .unwrap();

    l.append_stamp(&stamp).unwrap();

    assert_eq!(l.last_write_at_ms().unwrap(), None);
}

#[test]
fn count_table_rejects_arbitrary_sql() {
    // Devin review (#260): public `count_table(&str)` interpolated the
    // table name straight into SQL. Validate against an allowlist so
    // downstream callers can't smuggle a subquery.
    let tmp = TempDir::new().unwrap();
    let l = open_in(&tmp);
    assert!(l.count_table("turns").is_ok());
    let injected =
        l.count_table("turns WHERE 1=0 UNION SELECT upstream_cursors_json FROM archive_state");
    match injected {
        Err(LedgerError::Other(msg)) => assert!(msg.contains("unknown ledger table")),
        Err(other) => panic!("expected Other, got {other:?}"),
        Ok(_) => panic!("injection accepted; allowlist not enforced"),
    }
}

#[test]
fn rebuild_replays_stamp_synthesized_relationships() {
    // P1 review feedback (#260): `relationships` is in
    // DERIVABLE_TABLES, but stamp-synthesized spawn-env edges are not
    // recoverable from upstream session files — they live and die
    // with the stamp. Rebuild must re-emit them so subagent
    // parent/child queries don't go silently incomplete.
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);

    let mut enrichment = BTreeMap::new();
    enrichment.insert("parentAgentId".into(), "parent-1".into());
    enrichment.insert("agentId".into(), "child-1".into());
    let stamp = Stamp::new(
        "2025-01-01T00:00:00Z",
        StampSelector {
            session_id: Some("child-session".into()),
            ..Default::default()
        },
        enrichment,
    )
    .unwrap();
    l.append_stamp(&stamp).unwrap();
    assert_eq!(l.count_table("relationships").unwrap(), 1);

    // Reject even a transient refresh: another connection could observe it
    // before rebuild's final reset, or the process could exit before reset.
    l.conns
        .burn
        .execute_batch(
            "UPDATE archive_state SET last_write_at_ms = 1 WHERE id = 1;
         CREATE TRIGGER reject_rebuild_freshness_refresh
         BEFORE UPDATE OF last_write_at_ms ON archive_state
         WHEN NEW.last_write_at_ms > OLD.last_write_at_ms
         BEGIN SELECT RAISE(ABORT, 'rebuild refreshed freshness'); END;",
        )
        .unwrap();

    l.rebuild_derivable().unwrap();
    assert_eq!(l.last_write_at_ms().unwrap(), None);

    let rels = l.query_relationships(&Query::default()).unwrap();
    assert_eq!(rels.len(), 1, "stamp-synthesized edge should survive");
    assert_eq!(rels[0].source, RelationshipSourceKind::SpawnEnv);
    assert_eq!(rels[0].related_session_id.as_deref(), Some("parent-1"));
}

#[test]
fn relationship_query_filters_by_source() {
    // P2 review feedback (#260): `q.source` must filter relationship
    // rows. Since `RelationshipSourceKind` is a superset of
    // `SourceKind`, comparison is by serialized kebab-case, matching
    // the TS adapter — `source = "claude-code"` matches the
    // claude-code variant on either enum but not `spawn-env`.
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);

    let claude_rel = SessionRelationshipRecord {
        v: 1,
        source: RelationshipSourceKind::ClaudeCode,
        session_id: "child".into(),
        related_session_id: Some("parent".into()),
        relationship_type: RelationshipType::Continuation,
        ts: Some("2025-01-01T00:00:00Z".into()),
        source_session_id: None,
        source_version: None,
        parent_tool_use_id: None,
        agent_id: None,
        subagent_type: None,
        description: None,
    };
    l.append_relationships(&[claude_rel]).unwrap();

    // Stamp-synthesized spawn-env edge for the same session.
    let mut enrichment = BTreeMap::new();
    enrichment.insert("parentAgentId".into(), "parent-1".into());
    let stamp = Stamp::new(
        "2025-01-01T00:00:00Z",
        StampSelector {
            session_id: Some("child".into()),
            ..Default::default()
        },
        enrichment,
    )
    .unwrap();
    l.append_stamp(&stamp).unwrap();

    let all = l.query_relationships(&Query::default()).unwrap();
    assert_eq!(all.len(), 2, "no filter ⇒ both rows");

    let claude_only = l
        .query_relationships(&Query {
            source: Some(SourceKind::ClaudeCode),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(claude_only.len(), 1);
    assert_eq!(
        claude_only[0].source,
        RelationshipSourceKind::ClaudeCode,
        "spawn-env edge must be excluded"
    );
}

#[test]
fn export_ledger_round_trips_to_jsonl() {
    // Acceptance: `burn export ledger --format jsonl` round-trips a
    // populated DB to JSONL byte-equivalent to the events ingested.
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);
    l.append_turns(&[
        make_turn("s1", "m1", "2025-01-01T00:00:00Z", 10),
        make_turn("s1", "m2", "2025-01-02T00:00:00Z", 20),
    ])
    .unwrap();

    let mut buf = Vec::new();
    l.export_ledger_jsonl(&mut buf).unwrap();
    let text = String::from_utf8(buf).unwrap();
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines.len(), 2);
    for line in &lines {
        let v: serde_json::Value = serde_json::from_str(line).unwrap();
        assert_eq!(v["v"], 1);
        assert_eq!(v["kind"], "turn");
        assert!(v["record"].is_object());
    }
}

#[test]
fn export_stamps_round_trips_to_jsonl() {
    // Acceptance: `burn stamps export` round-trips the stamps table to
    // JSONL.
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);

    let mut enrichment = BTreeMap::new();
    enrichment.insert("role".into(), "fix-bug".into());
    let stamp = Stamp::new(
        "2025-01-01T00:00:00Z",
        StampSelector {
            session_id: Some("s1".into()),
            ..Default::default()
        },
        enrichment,
    )
    .unwrap();
    l.append_stamp(&stamp).unwrap();

    let mut buf = Vec::new();
    l.export_stamps_jsonl(&mut buf).unwrap();
    let line = String::from_utf8(buf).unwrap();
    let v: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
    assert_eq!(v["kind"], "stamp");
    assert_eq!(v["selector"]["sessionId"], "s1");
    assert_eq!(v["enrichment"]["role"], "fix-bug");
}

#[test]
fn enriched_turn_query_folds_stamps() {
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);

    l.append_turns(&[make_turn("s1", "m1", "2025-01-01T00:00:00Z", 10)])
        .unwrap();
    let mut enrichment = BTreeMap::new();
    enrichment.insert("phase".into(), "post-mortem".into());
    let stamp = Stamp::new(
        "2025-01-01T00:00:00Z",
        StampSelector {
            session_id: Some("s1".into()),
            ..Default::default()
        },
        enrichment,
    )
    .unwrap();
    l.append_stamp(&stamp).unwrap();

    let turns = l.query_turns(&Query::default()).unwrap();
    assert_eq!(turns.len(), 1);
    assert_eq!(
        turns[0].enrichment.get("phase").map(String::as_str),
        Some("post-mortem")
    );
}

#[test]
fn invalid_session_id_in_content_rejected() {
    // The content writer guards against path-escape session ids — even
    // though 2.0's content store is a SQLite blob, the same id flows
    // into stamps and exports; failing fast keeps that downstream
    // surface honest.
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);
    let bad = make_content("../escape", "m1", "hi");
    let err = l.append_content(&[bad]).unwrap_err();
    assert!(matches!(err, LedgerError::InvalidSessionId(_)));
}

/// Acceptance for issue #437: a v1 `burn.sqlite` (no `stop_reason`
/// column on `turns`, `archive_state.schema_version = 1`) opens cleanly
/// against the 3.0 SDK, the column is back-added by the in-place
/// migration, and the stored version bumps forward to the current
/// `SCHEMA_VERSION` (9 after #436 + #435 + #434 + #468 + #507, the
/// relayhistory cutover and Codex request accounting chained on top of
/// #437).
/// Existing rows stay `NULL` for every back-added column until rewritten.
#[test]
fn legacy_v1_ledger_migrates_to_v2_on_open_and_adds_stop_reason_column() {
    let tmp = TempDir::new().unwrap();
    let layout = LedgerLayout::under(tmp.path());
    // Step 1: write a synthetic v1 schema by hand. We bypass
    // `Ledger::open` so the migration doesn't pre-emptively bump us
    // past v1.
    {
        let conn = rusqlite::Connection::open(&layout.burn).unwrap();
        conn.execute_batch(
            "CREATE TABLE turns (
                source              TEXT NOT NULL,
                session_id          TEXT NOT NULL,
                message_id          TEXT NOT NULL,
                ts                  TEXT NOT NULL,
                project             TEXT,
                project_key         TEXT,
                record_json         TEXT NOT NULL,
                content_fingerprint TEXT NOT NULL,
                PRIMARY KEY (source, session_id, message_id)
            ) STRICT;
            CREATE TABLE archive_state (
                id                    INTEGER PRIMARY KEY CHECK (id = 1),
                schema_version        INTEGER NOT NULL,
                upstream_cursors_json TEXT NOT NULL DEFAULT '{}',
                last_built_at         TEXT,
                last_rebuild_at       TEXT
            );
            INSERT INTO archive_state (id, schema_version) VALUES (1, 1);
            -- A single legacy row. The record_json carries no stopReason
            -- key so the reader's lenient deserializer reproduces None.
            INSERT INTO turns (source, session_id, message_id, ts,
                project, project_key, record_json, content_fingerprint)
            VALUES ('claude-code', 'legacy-sess', 'legacy-msg',
                '2025-01-01T00:00:00.123Z', NULL, NULL,
                '{\"v\":1,\"source\":\"claude-code\",\"sessionId\":\"legacy-sess\",\"messageId\":\"legacy-msg\",\"turnIndex\":0,\"ts\":\"2025-01-01T00:00:00.123Z\",\"model\":\"claude-sonnet-4-6\",\"usage\":{\"input\":0,\"output\":0,\"reasoning\":0,\"cacheRead\":0,\"cacheCreate5m\":0,\"cacheCreate1h\":0},\"toolCalls\":[]}',
                'legacy-fp');
            ",
        )
        .unwrap();
    }

    // Step 2: open through the SDK. The migration must:
    //   a) add `turns.stop_reason TEXT`,
    //   b) bump archive_state.schema_version forward to the current
    //      `SCHEMA_VERSION` (chained v1 → v2 → … → v9),
    //   c) leave the legacy row's stop_reason as NULL.
    let l = Ledger::open(&layout.burn, &layout.content).unwrap();
    let version: i64 = l
        .conns
        .burn
        .query_row(
            "SELECT schema_version FROM archive_state WHERE id = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    // The migration must walk every step to the current `SCHEMA_VERSION`
    // in one open() call.
    assert_eq!(
        version,
        i64::from(schema::SCHEMA_VERSION),
        "open must bump v1 forward to the current schema version"
    );

    // v5 → v6 must have added the `source_fingerprint` column to the
    // legacy archive_state table (which predated it).
    let archive_cols: Vec<String> = l
        .conns
        .burn
        .prepare("PRAGMA table_info(archive_state)")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(1))
        .unwrap()
        .collect::<std::result::Result<_, _>>()
        .unwrap();
    assert!(
        archive_cols.iter().any(|c| c == "source_fingerprint"),
        "v6 migration must add archive_state.source_fingerprint"
    );
    assert!(
        archive_cols.iter().any(|c| c == "last_write_at_ms"),
        "v7 migration must add archive_state.last_write_at_ms"
    );
    assert_eq!(
        l.last_write_at_ms().unwrap(),
        Some(1_735_689_600_123),
        "v7 migration must preserve event timestamp milliseconds"
    );

    let column_names: Vec<String> = l
        .conns
        .burn
        .prepare("PRAGMA table_info(turns)")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(1))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert!(
        column_names.iter().any(|c| c == "stop_reason"),
        "post-migration table must carry stop_reason; got: {column_names:?}"
    );
    assert!(
        column_names.iter().any(|c| c == "subagent_id"),
        "post-migration table must carry subagent_id (issue #435); got: {column_names:?}"
    );

    let legacy_stop_reason: Option<String> = l
        .conns
        .burn
        .query_row(
            "SELECT stop_reason FROM turns WHERE message_id = 'legacy-msg'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(legacy_stop_reason.is_none(), "legacy row stays NULL");
    let legacy_subagent_id: Option<String> = l
        .conns
        .burn
        .query_row(
            "SELECT subagent_id FROM turns WHERE message_id = 'legacy-msg'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        legacy_subagent_id.is_none(),
        "legacy row's subagent_id stays NULL post-migration"
    );

    // v5 step (issue #434): the `inferences` derived table must exist
    // post-migration; pre-v5 ledgers stay empty until `burn state
    // rebuild` repopulates it from upstream JSONL.
    let inferences_count: i64 = l
        .conns
        .burn
        .query_row("SELECT COUNT(*) FROM inferences", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        inferences_count, 0,
        "v5 migration must create the inferences table; legacy ledger starts empty"
    );

    // Re-opening is idempotent: the migration probe sees the column and
    // skips the ALTER, version stays at the current SCHEMA_VERSION.
    drop(l);
    let _ = Ledger::open(&layout.burn, &layout.content).unwrap();
}

#[test]
fn v7_migration_seeds_inference_only_activity() {
    let tmp = TempDir::new().unwrap();
    let layout = LedgerLayout::under(tmp.path());
    drop(Ledger::open(&layout.burn, &layout.content).unwrap());

    {
        let conn = rusqlite::Connection::open(&layout.burn).unwrap();
        conn.execute(
            "INSERT INTO inferences
                 (source, session_id, request_id, request_id_source, turn_id,
                  model, kind, start_ts, end_ts, record_json)
             VALUES ('codex', 's1', 'r1', 'explicit', 't1', 'gpt-5', 'text',
                     '2025-01-01T00:00:00.100Z', '2025-01-01T00:00:00.987Z', '{}')",
            [],
        )
        .unwrap();
        conn.execute(
            "UPDATE archive_state
             SET schema_version = 6, last_write_at_ms = NULL
             WHERE id = 1",
            [],
        )
        .unwrap();
    }

    let ledger = Ledger::open(&layout.burn, &layout.content).unwrap();
    assert_eq!(ledger.last_write_at_ms().unwrap(), Some(1_735_689_600_987));
}

#[test]
fn schema_too_new_is_rejected() {
    // Defensive: if a future build wrote a higher schema_version, this
    // build refuses to open rather than silently truncating.
    let tmp = TempDir::new().unwrap();
    let layout = LedgerLayout::under(tmp.path());
    {
        let l = Ledger::open(&layout.burn, &layout.content).unwrap();
        l.conns
            .burn
            .execute(
                "UPDATE archive_state SET schema_version = 999 WHERE id = 1",
                [],
            )
            .unwrap();
    }
    match Ledger::open(&layout.burn, &layout.content) {
        Err(LedgerError::SchemaTooNew { found: 999, .. }) => {}
        Err(other) => panic!("expected SchemaTooNew, got {other:?}"),
        Ok(_) => panic!("expected SchemaTooNew, got Ok(_)"),
    }
}

#[test]
fn relationship_records_round_trip() {
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);
    let rel = SessionRelationshipRecord {
        v: 1,
        source: RelationshipSourceKind::ClaudeCode,
        session_id: "child".into(),
        related_session_id: Some("parent".into()),
        relationship_type: RelationshipType::Continuation,
        ts: Some("2025-01-01T00:00:00Z".into()),
        source_session_id: None,
        source_version: None,
        parent_tool_use_id: None,
        agent_id: None,
        subagent_type: None,
        description: None,
    };
    assert_eq!(
        l.append_relationships(std::slice::from_ref(&rel)).unwrap(),
        1
    );
    // Re-append: dedup'd by primary-key fingerprint.
    assert_eq!(l.append_relationships(&[rel]).unwrap(), 0);
    assert_eq!(l.count_table("relationships").unwrap(), 1);
}

#[test]
fn concurrent_writers_serialize_via_wal() {
    // Acceptance: concurrent writers serialize via SQLite WAL on each
    // DB without any user-space lock; mirrors #243's 100-callers
    // property test (sized down for unit-test wall time).
    let tmp = TempDir::new().unwrap();
    let layout = LedgerLayout::under(tmp.path());
    {
        let _ = Ledger::open(&layout.burn, &layout.content).unwrap();
    }

    let writer_count = 16;
    let per_writer = 25;
    let total = writer_count * per_writer;

    let burn = layout.burn.clone();
    let content = layout.content.clone();
    let barrier = Arc::new(Barrier::new(writer_count));
    let mut handles = Vec::new();
    for tid in 0..writer_count {
        let burn = burn.clone();
        let content = content.clone();
        let barrier = barrier.clone();
        handles.push(thread::spawn(move || {
            let mut ledger = Ledger::open(&burn, &content).unwrap();
            barrier.wait();
            for i in 0..per_writer {
                let t = make_turn(
                    &format!("wal-{tid}"),
                    &format!("m-{tid}-{i}"),
                    "2025-01-01T00:00:00Z",
                    (tid * per_writer + i) as u64,
                );
                ledger.append_turns(&[t]).unwrap();
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }

    let ledger = Ledger::open(&layout.burn, &layout.content).unwrap();
    assert_eq!(ledger.count_table("turns").unwrap(), total as i64);
}

#[test]
fn turn_message_ids_are_one_sessions_held_turns() {
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);
    l.append_turns(&[
        make_turn("s1", "m1", "2025-01-01T00:00:00Z", 10),
        make_turn("s1", "m2", "2025-01-01T00:00:01Z", 11),
        make_turn("s2", "m3", "2025-01-01T00:00:02Z", 12),
    ])
    .unwrap();
    let ids = l.turn_message_ids(SourceKind::ClaudeCode, "s1").unwrap();
    assert_eq!(ids, ["m1", "m2"].map(String::from).into_iter().collect());
    assert!(l
        .turn_message_ids(SourceKind::Codex, "s1")
        .unwrap()
        .is_empty());
}

#[test]
fn pruning_content_does_not_lock_events_db() {
    // Acceptance: pruning content (TTL or explicit) does not lock the
    // events DB; analytic queries on burn.sqlite keep running.
    let tmp = TempDir::new().unwrap();
    let layout = LedgerLayout::under(tmp.path());
    let ledger = Arc::new(Mutex::new(
        Ledger::open(&layout.burn, &layout.content).unwrap(),
    ));

    {
        let mut l = ledger.lock().unwrap();
        l.append_turns(&[make_turn("s1", "m1", "2025-01-01T00:00:00Z", 10)])
            .unwrap();
        for i in 0..50 {
            l.append_content(&[make_content("ses_x", &format!("m{i}"), "lots of body text")])
                .unwrap();
        }
    }

    // Spawn a long-running prune task on a fresh handle (so it competes
    // with the events-DB read on a different connection).
    let burn = layout.burn.clone();
    let content = layout.content.clone();
    let prune_thread = thread::spawn(move || {
        let mut other = Ledger::open(&burn, &content).unwrap();
        let _ = other.prune_content_older_than("zzzz").unwrap();
    });

    // Concurrent analytic query on burn.sqlite: should succeed.
    {
        let l = ledger.lock().unwrap();
        let turns = l.query_turns(&Query::default()).unwrap();
        assert_eq!(turns.len(), 1);
    }
    prune_thread.join().unwrap();
}

#[test]
fn query_turns_filters_pushed_to_sql_match_legacy_semantics() {
    // Regression: #324 pushed `since` / `until` / `session_id` /
    // `source` / `project` from a Rust post-filter into the SQL
    // `WHERE` clause. Pin the result-set parity against a hand-built
    // matrix so a future SQL change can't silently regress.
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);

    // Asymmetric project / project_key seeding so the regression
    // catches a SQL change that only checks one of the two columns.
    let mut t_a = make_turn("s1", "m1", "2025-01-01T00:00:00Z", 10);
    t_a.project = Some("burn".into());
    t_a.project_key = None;
    let mut t_b = make_turn("s1", "m2", "2025-01-02T00:00:00Z", 20);
    t_b.project = None;
    t_b.project_key = Some("burn".into());
    let mut t_c = make_turn("s2", "m3", "2025-01-03T00:00:00Z", 30);
    t_c.source = SourceKind::Codex;
    t_c.project = Some("other".into());
    t_c.project_key = Some("other".into());
    l.append_turns(&[t_a, t_b, t_c]).unwrap();

    // since: drops 2025-01-01, keeps later two.
    let r = l
        .query_turns(&Query {
            since: Some("2025-01-02T00:00:00Z".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(r.len(), 2);

    // until: drops 2025-01-03, keeps earlier two.
    let r = l
        .query_turns(&Query {
            until: Some("2025-01-02T00:00:00Z".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(r.len(), 2);

    // session_id: only s1's two turns.
    let r = l.query_turns(&Query::for_session("s1")).unwrap();
    assert_eq!(r.len(), 2);
    assert!(r.iter().all(|et| et.turn.session_id == "s1"));

    // source: only the codex row.
    let r = l
        .query_turns(&Query {
            source: Some(SourceKind::Codex),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].turn.source, SourceKind::Codex);

    // project: matches against project OR project_key.
    let r = l
        .query_turns(&Query {
            project: Some("burn".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(r.len(), 2);

    // Combined since+source: AND-composed.
    let r = l
        .query_turns(&Query {
            since: Some("2025-01-02T00:00:00Z".into()),
            source: Some(SourceKind::ClaudeCode),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].turn.message_id, "m2");
}

#[test]
fn query_inferences_filters_by_project_via_turns_table() {
    // `inferences` doesn't carry project columns directly — they live on
    // `turns`. Query semantics should still match by project (issue:
    // `q.project` was previously dropped). Two sessions, one with
    // project=project-A, the other project=project-B; project-scoped
    // query returns only the project-A inference.
    use crate::reader::{build_inferences, RequestIdLookup, TurnKey};

    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);

    let mut t_a = make_turn("sess-a", "msg-a", "2026-05-01T00:00:00Z", 100);
    t_a.project = Some("project-A".into());
    t_a.project_key = Some("project-A".into());
    let mut t_b = make_turn("sess-b", "msg-b", "2026-05-02T00:00:00Z", 200);
    t_b.project = Some("project-B".into());
    t_b.project_key = Some("project-B".into());

    let mut lookup = RequestIdLookup::new();
    lookup.insert(TurnKey::for_turn(&t_a), "req-a".into());
    lookup.insert(TurnKey::for_turn(&t_b), "req-b".into());

    let turns = vec![t_a, t_b];
    let infs = build_inferences(&turns, &lookup);
    assert_eq!(infs.len(), 2);

    l.append_turns(&turns).unwrap();
    l.append_inferences(&infs).unwrap();

    // No project filter: both inferences come back.
    let all = l.query_inferences(&Query::default()).unwrap();
    assert_eq!(all.len(), 2);

    // project-A filter: only the project-A inference.
    let only_a = l
        .query_inferences(&Query {
            project: Some("project-A".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(only_a.len(), 1);
    assert_eq!(only_a[0].session_id, "sess-a");
    assert_eq!(only_a[0].request_id, "req-a");
}

#[test]
fn query_relationships_session_filter_matches_either_endpoint() {
    // The `session_id` filter on relationships must match either
    // `session_id` or `related_session_id` — same semantics the Rust
    // post-filter implemented and the SQL clause now upholds.
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);

    let parent_edge = SessionRelationshipRecord {
        v: 1,
        source: RelationshipSourceKind::ClaudeCode,
        session_id: "child".into(),
        related_session_id: Some("parent".into()),
        relationship_type: RelationshipType::Continuation,
        ts: Some("2025-01-01T00:00:00Z".into()),
        source_session_id: None,
        source_version: None,
        parent_tool_use_id: None,
        agent_id: None,
        subagent_type: None,
        description: None,
    };
    let unrelated = SessionRelationshipRecord {
        v: 1,
        source: RelationshipSourceKind::ClaudeCode,
        session_id: "other".into(),
        related_session_id: Some("third".into()),
        relationship_type: RelationshipType::Continuation,
        ts: Some("2025-01-02T00:00:00Z".into()),
        source_session_id: None,
        source_version: None,
        parent_tool_use_id: None,
        agent_id: None,
        subagent_type: None,
        description: None,
    };
    l.append_relationships(&[parent_edge, unrelated]).unwrap();

    let by_child = l.query_relationships(&Query::for_session("child")).unwrap();
    assert_eq!(by_child.len(), 1);

    let by_parent = l
        .query_relationships(&Query::for_session("parent"))
        .unwrap();
    assert_eq!(by_parent.len(), 1, "filter matches related_session_id too");
}

#[test]
fn query_tool_result_events_keeps_null_ts_rows_under_since_filter() {
    // tool_result_events.ts is nullable, and the legacy Rust filter
    // skipped the since/until check entirely when ts was None. The
    // SQL pushdown mirrors that with `(ts IS NULL OR ts >= ?)` so a
    // null-ts row still surfaces under a filtered query.
    use crate::reader::{ToolResultEventRecord, ToolResultEventSource, ToolResultStatus};

    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);

    let make = |tool_use_id: &str, event_index: u64, ts: Option<&str>| ToolResultEventRecord {
        v: 1,
        source: SourceKind::ClaudeCode,
        session_id: "s1".into(),
        message_id: None,
        tool_use_id: tool_use_id.into(),
        call_index: None,
        event_index,
        ts: ts.map(Into::into),
        status: ToolResultStatus::Completed,
        event_source: ToolResultEventSource::ToolResult,
        content_length: None,
        output_bytes: None,
        output_truncated: None,
        content_hash: None,
        is_error: None,
        usage: None,
        usage_attribution: None,
        subagent_session_id: None,
        agent_id: None,
        replaced_tools: None,
        collapsed_calls: None,
    };
    let with_ts = make("tu1", 0, Some("2025-01-01T00:00:00Z"));
    let null_ts = make("tu2", 1, None);
    l.append_tool_result_events(&[with_ts, null_ts]).unwrap();

    let r = l
        .query_tool_result_events(&Query {
            since: Some("2030-01-01T00:00:00Z".into()),
            ..Default::default()
        })
        .unwrap();
    // The dated row is excluded by the `since` bound; the null-ts row
    // survives because it carries no timestamp to compare against.
    assert_eq!(r.len(), 1);
    assert!(r[0].ts.is_none());
}

// ---------- query_turns_in_sessions tests ----------

#[test]
fn query_turns_in_sessions_empty_slice_returns_empty_without_db_access() {
    let tmp = TempDir::new().unwrap();
    let l = open_in(&tmp);
    // No turns written — but even with an open ledger the empty-ID path
    // must short-circuit and return an empty vec.
    let result = l.query_turns_in_sessions(&Query::default(), &[]).unwrap();
    assert!(result.is_empty());
}

#[test]
fn query_turns_in_sessions_matches_union_of_per_session_queries() {
    // Seed turns across 4 sessions; request s1, s2, s3 — s4 must NOT appear.
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);

    let turns = vec![
        make_turn("s1", "m1a", "2025-01-01T00:00:00Z", 10),
        make_turn("s1", "m1b", "2025-01-01T01:00:00Z", 20),
        make_turn("s2", "m2a", "2025-01-02T00:00:00Z", 30),
        make_turn("s3", "m3a", "2025-01-03T00:00:00Z", 40),
        make_turn("s4", "m4a", "2025-01-04T00:00:00Z", 50), // must not appear
    ];
    l.append_turns(&turns).unwrap();

    let requested: Vec<String> = vec!["s1".into(), "s2".into(), "s3".into()];
    let batched = l
        .query_turns_in_sessions(&Query::default(), &requested)
        .unwrap();

    // Must return exactly the 4 turns belonging to s1, s2, s3.
    let mut batched_ids: Vec<String> = batched.iter().map(|e| e.turn.message_id.clone()).collect();
    batched_ids.sort();
    assert_eq!(batched_ids, vec!["m1a", "m1b", "m2a", "m3a"]);

    // Verify equivalence with individual per-session queries (union).
    let mut individual: Vec<_> = ["s1", "s2", "s3"]
        .iter()
        .flat_map(|&sid| l.query_turns(&Query::for_session(sid)).unwrap().into_iter())
        .collect::<Vec<_>>();
    individual.sort_by_key(|e| e.turn.message_id.clone());

    let mut batched_sorted = batched;
    batched_sorted.sort_by_key(|e| e.turn.message_id.clone());

    assert_eq!(batched_sorted.len(), individual.len());
    for (b, i) in batched_sorted.iter().zip(individual.iter()) {
        assert_eq!(b.turn.message_id, i.turn.message_id);
        assert_eq!(b.turn.session_id, i.turn.session_id);
        assert_eq!(b.enrichment, i.enrichment);
    }
}

#[test]
fn query_turns_in_sessions_folds_stamps() {
    // Stamps must still be folded correctly in the batched path.
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);

    l.append_turns(&[
        make_turn("s1", "m1", "2025-01-01T00:00:00Z", 10),
        make_turn("s2", "m2", "2025-01-02T00:00:00Z", 20),
    ])
    .unwrap();

    let mut enrichment = BTreeMap::new();
    enrichment.insert("phase".into(), "review".into());
    let stamp = Stamp::new(
        "2025-01-01T00:00:00Z",
        StampSelector {
            session_id: Some("s1".into()),
            ..Default::default()
        },
        enrichment,
    )
    .unwrap();
    l.append_stamp(&stamp).unwrap();

    let session_ids: Vec<String> = vec!["s1".into(), "s2".into()];
    let turns = l
        .query_turns_in_sessions(&Query::default(), &session_ids)
        .unwrap();

    let t1 = turns
        .iter()
        .find(|e| e.turn.session_id == "s1")
        .expect("s1 turn");
    let t2 = turns
        .iter()
        .find(|e| e.turn.session_id == "s2")
        .expect("s2 turn");

    assert_eq!(
        t1.enrichment.get("phase").map(String::as_str),
        Some("review")
    );
    assert!(!t2.enrichment.contains_key("phase"));
}

#[test]
fn query_turns_in_sessions_source_filter_excludes_mismatched_turns() {
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);

    let mut t_cc = make_turn("s1", "m1", "2025-01-01T00:00:00Z", 10);
    t_cc.source = SourceKind::ClaudeCode;
    let mut t_cx = make_turn("s2", "m2", "2025-01-02T00:00:00Z", 20);
    t_cx.source = SourceKind::Codex;
    l.append_turns(&[t_cc, t_cx]).unwrap();

    let base = Query {
        source: Some(SourceKind::ClaudeCode),
        ..Default::default()
    };
    let session_ids: Vec<String> = vec!["s1".into(), "s2".into()];
    let turns = l.query_turns_in_sessions(&base, &session_ids).unwrap();

    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].turn.source, SourceKind::ClaudeCode);
    assert_eq!(turns[0].turn.session_id, "s1");
}

#[test]
fn query_turns_in_sessions_chunking_handles_large_id_list() {
    // Pass >500 session IDs (mostly nonexistent) to exercise the chunking
    // path; confirm it doesn't error and still returns the seeded turns.
    let tmp = TempDir::new().unwrap();
    let mut l = open_in(&tmp);

    l.append_turns(&[
        make_turn("real-s1", "m1", "2025-01-01T00:00:00Z", 10),
        make_turn("real-s2", "m2", "2025-01-02T00:00:00Z", 20),
    ])
    .unwrap();

    let mut session_ids: Vec<String> = (0..600).map(|i| format!("ghost-{i}")).collect();
    session_ids.push("real-s1".into());
    session_ids.push("real-s2".into());

    let turns = l
        .query_turns_in_sessions(&Query::default(), &session_ids)
        .unwrap();

    let mut msg_ids: Vec<String> = turns.iter().map(|e| e.turn.message_id.clone()).collect();
    msg_ids.sort();
    assert_eq!(msg_ids, vec!["m1", "m2"]);
}

#[test]
fn migration_freshness_ignores_invalid_timestamps_and_orders_offsets() {
    for include_invalid in [false, true] {
        let tmp = TempDir::new().unwrap();
        let layout = LedgerLayout::under(tmp.path());
        let conn = rusqlite::Connection::open(&layout.burn).unwrap();
        // Build the v6 archive table before applying the unchanged event DDL.
        // Do not open through the SDK until the actual migration is tested.
        conn.execute_batch(
            "CREATE TABLE archive_state (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                schema_version INTEGER NOT NULL,
                upstream_cursors_json TEXT NOT NULL DEFAULT '{}',
                last_built_at TEXT,
                last_rebuild_at TEXT,
                source_fingerprint TEXT NOT NULL DEFAULT ''
             );
             INSERT INTO archive_state (id, schema_version) VALUES (1, 6);",
        )
        .unwrap();
        conn.execute_batch(schema::BURN_DDL).unwrap();
        let freshness_columns: i64 = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('archive_state') WHERE name = 'last_write_at_ms'",
            [], |row| row.get(0),
        ).unwrap();
        assert_eq!(freshness_columns, 0, "fixture must lack the v7 column");
        let mut turns = vec![
            make_turn("s", "offset", "2025-01-02T01:00:00.123+09:00", 1),
            make_turn("s", "latest", "2025-01-01T20:00:00.987Z", 2),
        ];
        if include_invalid {
            turns.push(make_turn("s", "invalid", "zz-invalid", 3));
        }
        for turn in &turns {
            conn.execute(
                "INSERT INTO turns (source, session_id, message_id, ts, record_json, content_fingerprint)
                 VALUES (?, ?, ?, ?, ?, ?)",
                params![turn.source.wire_str(), turn.session_id, turn.message_id,
                    turn.ts, serde_json::to_string(turn).unwrap(), turn.message_id],
            ).unwrap();
        }
        drop(conn);
        let ledger = open_in(&tmp);
        assert_eq!(ledger.last_write_at_ms().unwrap(), Some(1_735_761_600_987));
        let version: u32 = ledger
            .conns
            .burn
            .query_row(
                "SELECT schema_version FROM archive_state WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(version, schema::SCHEMA_VERSION);
        assert_eq!(ledger.count_table("turns").unwrap(), turns.len() as i64);
    }
}

#[test]
fn inference_freshness_changes_only_on_insert_or_material_update() {
    use crate::reader::build_inferences;
    let tmp = TempDir::new().unwrap();
    let mut ledger = open_in(&tmp);
    let turns = [make_turn("s", "m", "2025-01-01T00:00:00Z", 10)];
    let mut inferences = build_inferences(&turns, &Default::default());
    assert_eq!(inferences.len(), 1);
    assert_eq!(ledger.append_inferences(&inferences).unwrap(), 1);
    assert!(ledger.last_write_at_ms().unwrap().is_some());
    ledger
        .conns
        .burn
        .execute("UPDATE archive_state SET last_write_at_ms = 1", [])
        .unwrap();
    assert_eq!(ledger.append_inferences(&inferences).unwrap(), 0);
    assert_eq!(ledger.last_write_at_ms().unwrap(), Some(1));

    // Usage lives only inside record_json; end_ts is also denormalized.
    inferences[0].usage.output += 10;
    inferences[0].end_ts = "2025-01-01T00:00:01.234Z".into();
    inferences[0].end_ms += 1_234;
    assert_eq!(ledger.append_inferences(&inferences).unwrap(), 1);
    assert!(ledger.last_write_at_ms().unwrap().unwrap() > 1);
    let stored = ledger.query_inferences(&Query::default()).unwrap();
    assert_eq!(
        serde_json::to_value(&stored).unwrap(),
        serde_json::to_value(&inferences).unwrap()
    );
    assert_eq!(ledger.count_table("inferences").unwrap(), 1);
    assert_eq!(ledger.append_inferences(&inferences).unwrap(), 0);
}

/// A 4.x ledger's per-file reader cursors are dropped on open: sessions come
/// from relayhistory now, and the blob would ride along with every write
/// clock update to the same row.
#[test]
fn legacy_reader_cursors_are_dropped_on_open() {
    let tmp = TempDir::new().unwrap();
    {
        let mut ledger = open_in(&tmp);
        ledger
            .write_cursors(r#"{"files":{"/x.jsonl":{"kind":"claude","offsetBytes":1}}}"#)
            .unwrap();
        ledger
            .conns
            .burn
            .execute("UPDATE archive_state SET schema_version = 7", [])
            .unwrap();
    }
    let ledger = open_in(&tmp);
    assert_eq!(ledger.read_cursors().unwrap(), "{}");
}

/// The write clock is seeded from event time only when a ledger first gains
/// it (v6 → v7); a v7 ledger's own clock survives the v8 step even when an
/// event is newer.
#[test]
fn v7_write_clock_survives_the_v8_migration() {
    let tmp = TempDir::new().unwrap();
    {
        let mut ledger = open_in(&tmp);
        ledger
            .append_turns(&[make_turn("s1", "m1", "2025-01-01T00:00:00.000Z", 1)])
            .unwrap();
        ledger
            .conns
            .burn
            .execute(
                "UPDATE archive_state SET schema_version = 7, last_write_at_ms = 1000",
                [],
            )
            .unwrap();
    }
    assert_eq!(open_in(&tmp).last_write_at_ms().unwrap(), Some(1000));
}

/// A current ledger keeps its ingest cursors across opens.
#[test]
fn current_cursors_survive_reopening() {
    let tmp = TempDir::new().unwrap();
    let cursors = r#"{"relayhistory":{"revision":3,"epoch":1}}"#;
    open_in(&tmp).write_cursors(cursors).unwrap();
    assert_eq!(open_in(&tmp).read_cursors().unwrap(), cursors);
}

#[test]
fn adding_an_existing_column_is_a_no_op_and_other_failures_propagate() {
    let tmp = TempDir::new().unwrap();
    let ledger = open_in(&tmp);
    let conn = &ledger.conns.burn;
    db::add_column(conn, "ALTER TABLE turns ADD COLUMN stop_reason TEXT").unwrap();
    assert!(db::add_column(conn, "ALTER TABLE no_such_table ADD COLUMN x TEXT").is_err());
}
