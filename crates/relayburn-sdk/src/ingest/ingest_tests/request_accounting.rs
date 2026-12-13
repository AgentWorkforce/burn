//! A ledger holding Codex turns from before request accounting: ingest
//! re-accounts them in place, without re-billing anything.

use rusqlite::Connection;

use super::*;
use crate::reader::{build_inferences, TurnRecord};

const MANY: &str = "sess_many_requests";

fn place_sessions(sandbox: &Sandbox) {
    sandbox.place(
        "codex/many-requests-one-turn.jsonl",
        &format!(".codex/sessions/2026/07/29/rollout-2026-07-29T15-28-59-{MANY}.jsonl"),
    );
    let file = sandbox
        .claude_project()
        .join(format!("{SIMPLE_SESSION}.jsonl"));
    fs::write(
        &file,
        claude_transcript(SIMPLE_SESSION, "/tmp/project", &["hi"]),
    )
    .unwrap();
}

fn connection(sandbox: &Sandbox) -> Connection {
    Connection::open(LedgerLayout::under(sandbox.ledger_home()).burn).unwrap()
}

/// Rewind the ledger's Codex rows to their pre-accounting shape: no
/// request count, and one inference per task keyed by its message id.
fn rewind_to_task_accounting(sandbox: &Sandbox, ledger: &mut Ledger) {
    let conn = connection(sandbox);
    conn.execute_batch(
        "UPDATE turns SET request_count = NULL,
             record_json = json_remove(record_json, '$.requestCount')
         WHERE source = 'codex';
         DELETE FROM inferences WHERE source = 'codex';",
    )
    .unwrap();
    let turns: Vec<TurnRecord> = ledger
        .query_turns(&Query::for_session(MANY))
        .unwrap()
        .into_iter()
        .map(|t| t.turn)
        .collect();
    assert!(turns.iter().all(|t| t.request_count.is_none()));
    let per_task = build_inferences(&turns, &Default::default());
    ledger.append_inferences(&per_task).unwrap();
}

/// Every turn row as `(source, session, message id, request count,
/// record)`.
fn rows(sandbox: &Sandbox) -> Vec<(String, String, String, Option<i64>, String)> {
    let conn = connection(sandbox);
    let mut stmt = conn
        .prepare(
            "SELECT source, session_id, message_id, request_count, record_json
             FROM turns ORDER BY source, session_id, message_id",
        )
        .unwrap();
    stmt.query_map([], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
    })
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

fn codex_tokens(ledger: &Ledger) -> u64 {
    ledger
        .query_turns(&Query::for_session(MANY))
        .unwrap()
        .iter()
        .map(|t| crate::session_metrics::turn_total_tokens(&t.turn))
        .sum()
}

fn inference_ids(ledger: &Ledger) -> Vec<String> {
    ledger
        .query_inferences(&Query::for_session(MANY))
        .unwrap()
        .into_iter()
        .map(|i| i.request_id)
        .collect()
}

#[test]
fn codex_turns_from_before_request_accounting_are_re_accounted_in_place() {
    let sandbox = Sandbox::new();
    place_sessions(&sandbox);
    let mut ledger = sandbox.ledger();
    sandbox.ingest(&mut ledger);
    let accounted = rows(&sandbox);
    let tokens = codex_tokens(&ledger);
    let requests = inference_ids(&ledger);
    assert_eq!(requests.len(), 4);

    rewind_to_task_accounting(&sandbox, &mut ledger);
    assert_eq!(inference_ids(&ledger), ["turn_many_requests"]);
    assert_eq!(
        ledger.sessions_awaiting_request_accounting().unwrap(),
        [MANY]
    );

    // Nothing changed upstream; the session is read for its accounting.
    let report = sandbox.ingest(&mut ledger);
    assert_eq!(report.appended_turns, 0, "nothing is billed again");
    assert_eq!(rows(&sandbox), accounted, "every turn row as if fresh");
    assert_eq!(codex_tokens(&ledger), tokens);
    assert_eq!(inference_ids(&ledger), requests);
    assert!(ledger
        .sessions_awaiting_request_accounting()
        .unwrap()
        .is_empty());

    assert_eq!(sandbox.ingest(&mut ledger), IngestReport::empty());
}

/// A session the store no longer holds keeps its rows as they are.
#[test]
fn a_session_missing_from_the_store_keeps_its_task_accounting() {
    let sandbox = Sandbox::new();
    place_sessions(&sandbox);
    let mut ledger = sandbox.ledger();
    sandbox.ingest(&mut ledger);
    rewind_to_task_accounting(&sandbox, &mut ledger);
    let before = rows(&sandbox);
    let fresh_store = sandbox.dir.path().join("other-ai-history.db");
    let options = IngestOptions {
        ledger_home: Some(sandbox.ledger_home()),
        store: HistoryStoreOptions {
            db_path: Some(fresh_store),
            home: Some(sandbox.dir.path().join("empty-home")),
        },
        ..Default::default()
    };
    ingest_all(&mut ledger, &options).unwrap();
    assert_eq!(rows(&sandbox), before);
    assert_eq!(inference_ids(&ledger), ["turn_many_requests"]);
}

#[test]
fn nested_subagents_and_codex_requests_roll_up_to_one_project() {
    let sandbox = Sandbox::new();
    let nested = "55555555-5555-5555-5555-555555555555";
    sandbox.place(
        "claude/nested-subagent.jsonl",
        &format!(".claude/projects/-tmp-project/{nested}.jsonl"),
    );
    sandbox.place(
        "codex/multi-turn.jsonl",
        ".codex/sessions/2026/04/20/rollout-2026-04-20T02-00-00-sess_multi_1.jsonl",
    );
    let mut ledger = sandbox.ledger();
    assert_eq!(sandbox.ingest(&mut ledger).ingested_sessions, 2);
    // Three token_count events, one repeated snapshot and two distinct deltas.
    let requests = ledger
        .query_inferences(&Query::for_session("sess_multi_1"))
        .unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].turn_id, "turn_multi_1");
    assert_eq!(requests[1].turn_id, "turn_multi_2");
    let by_project = |session| {
        let crate::SummaryReport::Grouped(report) =
            crate::summary_report(crate::SummaryReportOptions {
                ledger_home: Some(sandbox.ledger_home()),
                session,
                mode: crate::SummaryReportMode::ByProject,
                ..Default::default()
            })
            .unwrap()
        else {
            panic!("expected a project report")
        };
        assert_eq!(report.rows.len(), 1);
        report.rows[0].total_tokens
    };
    // Parent and its two levels of subagents, then both harnesses together.
    assert_eq!(by_project(Some(nested.into())), 25 + 38 + 52 + 54 + 28);
    assert_eq!(by_project(None), 197 + 8700);
}

#[test]
fn old_project_attribution_reaches_a_dormant_codex_child() {
    let sandbox = Sandbox::new();
    let day = ".codex/sessions/2026/04/23";
    let parent = sandbox.place(
        "codex/with-spawn-agent.jsonl",
        &format!("{day}/rollout-2026-04-23T00-00-00-parent.jsonl"),
    );
    let child = sandbox.place(
        "codex-delegated/subagent-child.jsonl",
        &format!("{day}/rollout-2026-04-23T00-00-01-child.jsonl"),
    );
    let parent_text = fs::read_to_string(&parent).unwrap();
    fs::write(
        parent,
        parent_text.replacen(
            r#""cli_version":"0.121.0""#,
            r#""git":{"repository_url":"git@github.com:acme/api.git"},"cli_version":"0.121.0""#,
            1,
        ),
    )
    .unwrap();
    let child_text = fs::read_to_string(&child).unwrap();
    fs::write(child, child_text.replace("/tmp/project", "/tmp/scratch")).unwrap();
    let mut ledger = sandbox.ledger();
    assert_eq!(sandbox.ingest(&mut ledger).appended_turns, 2);
    let expected = "github.com/acme/api";
    let count = |l: &Ledger| {
        l.query_turns(&Query {
            project: Some(expected.into()),
            ..Default::default()
        })
        .unwrap()
        .len()
    };
    assert_eq!(count(&ledger), 2);
    connection(&sandbox).execute_batch(
        "UPDATE turns SET project_key = NULL, record_json = json_remove(record_json, '$.projectKey')",
    ).unwrap();
    let mut cursors: serde_json::Value =
        serde_json::from_str(&ledger.read_cursors().unwrap()).unwrap();
    cursors
        .as_object_mut()
        .unwrap()
        .remove("sourcesAndProjectsImported");
    ledger.write_cursors(&cursors.to_string()).unwrap();
    assert_eq!(count(&ledger), 0);
    assert_eq!(sandbox.ingest(&mut ledger).appended_turns, 0);
    assert_eq!(count(&ledger), 2);
    assert_eq!(sandbox.ingest(&mut ledger).scanned_sessions, 0);
}

#[test]
fn project_refresh_keeps_the_effective_key_and_falls_back_to_the_session_key() {
    let sandbox = Sandbox::new();
    let nested = "55555555-5555-5555-5555-555555555555";
    sandbox.place(
        "claude/nested-subagent.jsonl",
        &format!(".claude/projects/-tmp-project/{nested}.jsonl"),
    );
    let mut ledger = sandbox.ledger();
    sandbox.ingest(&mut ledger);
    let mut turn = ledger
        .query_turns(&Query::for_session(nested))
        .unwrap()
        .into_iter()
        .find(|t| t.turn.subagent.is_some())
        .unwrap()
        .turn;
    let local = "github.com/local/work";
    let canonical = "github.com/example/root";
    for (effective, key, expected) in [
        (None, Some(canonical), canonical),
        (Some(local), Some(canonical), local),
        (Some(local), None, local),
    ] {
        turn.project_key = effective.map(str::to_owned);
        ledger
            .refresh_projects(std::slice::from_ref(&turn), key)
            .unwrap();
        let matched = ledger
            .query_turns(&Query {
                project: Some(expected.into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].turn.project_key.as_deref(), Some(expected));
        assert_eq!(matched[0].turn.project, turn.project);
        assert_eq!(matched[0].turn.usage, turn.usage);
    }
}

#[test]
fn codex_tasks_keep_their_own_repositories_on_import_and_replay() {
    let sandbox = Sandbox::new();
    let checkout = |name: &str| {
        let repo = sandbox.dir.path().join(name);
        let git = repo.join(".git");
        fs::create_dir_all(&git).unwrap();
        fs::write(
            git.join("config"),
            format!("[remote \"origin\"]\nurl = git@github.com:acme/{name}.git\n"),
        )
        .unwrap();
        repo
    };
    let alpha = checkout("alpha");
    let beta = checkout("beta");
    let rollout = sandbox.place(
        "codex/multi-turn.jsonl",
        ".codex/sessions/2026/04/20/rollout-2026-04-20T02-00-00-sess_multi_1.jsonl",
    );
    let mut lines = String::new();
    for line in fs::read_to_string(&rollout).unwrap().lines() {
        let mut row: serde_json::Value = serde_json::from_str(line).unwrap();
        if row["type"] == "session_meta" {
            row["payload"]["git"] =
                serde_json::json!({"repository_url": "git@github.com:acme/alpha.git"});
        }
        if row["payload"].get("cwd").is_some() {
            let repo = if row["payload"]["turn_id"] == "turn_multi_2" {
                &beta
            } else {
                &alpha
            };
            row["payload"]["cwd"] = serde_json::json!(repo);
        }
        lines.push_str(&row.to_string());
        lines.push('\n');
    }
    fs::write(rollout, lines).unwrap();

    let check = || {
        let crate::SummaryReport::Grouped(report) =
            crate::summary_report(crate::SummaryReportOptions {
                ledger_home: Some(sandbox.ledger_home()),
                mode: crate::SummaryReportMode::ByProject,
                ..Default::default()
            })
            .unwrap()
        else {
            panic!("expected a grouped project report")
        };
        let totals: std::collections::BTreeMap<_, _> = report
            .rows
            .into_iter()
            .map(|row| (row.label, row.total_tokens))
            .collect();
        assert_eq!(
            totals,
            std::collections::BTreeMap::from([
                ("github.com/acme/alpha".to_owned(), 3200),
                ("github.com/acme/beta".to_owned(), 5500),
            ])
        );
    };
    let mut ledger = sandbox.ledger();
    assert_eq!(sandbox.ingest(&mut ledger).appended_turns, 2);
    check();

    // Simulate a ledger that used the session remote for every task.
    connection(&sandbox)
        .execute_batch(
            "UPDATE turns SET project_key = 'github.com/acme/alpha',
            record_json = json_set(record_json, '$.projectKey', 'github.com/acme/alpha')",
        )
        .unwrap();
    let mut cursors: serde_json::Value =
        serde_json::from_str(&ledger.read_cursors().unwrap()).unwrap();
    cursors
        .as_object_mut()
        .unwrap()
        .remove("sourcesAndProjectsImported");
    ledger.write_cursors(&cursors.to_string()).unwrap();
    let replay = sandbox.ingest(&mut ledger);
    assert_eq!(replay.scanned_sessions, 1);
    assert_eq!(replay.appended_turns, 0);
    check();
}
