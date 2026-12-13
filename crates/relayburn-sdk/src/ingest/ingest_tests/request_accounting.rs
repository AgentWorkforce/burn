//! A ledger holding Codex turns from before request accounting: ingest
//! re-accounts them in place, without re-billing anything.

use rusqlite::Connection;

use super::*;
use crate::reader::{build_inferences, TurnRecord};

const MANY: &str = "sess_many_requests";

#[test]
fn codex_tool_only_settlements_preserve_the_task_retry() {
    use serde_json::json;
    let original = fs::read_to_string(fixtures_root().join("codex/multi-turn.jsonl")).unwrap();
    let lines: Vec<_> = original.lines().collect();
    let call = |ts, name, id, args: serde_json::Value| {
        rollout_line(
            ts,
            "response_item",
            json!({
                "type": "function_call", "name": name, "call_id": id, "arguments": args.to_string(),
            }),
        )
    };
    let parts = [
        lines[..3].join("\n") + "\n",
        call("2026-04-20T02:00:01Z", "apply_patch", "edit1", json!({})),
        token_count("2026-04-20T02:00:02Z", 1000, 400, 20),
        call(
            "2026-04-21T02:00:00Z",
            "exec_command",
            "check",
            json!({"cmd": "git status"}),
        ),
        call("2026-04-21T02:00:01Z", "apply_patch", "edit2", json!({})),
        token_count("2026-04-22T02:00:00Z", 2000, 600, 80),
        rollout_line(
            "2026-04-22T02:00:01Z",
            "event_msg",
            json!({
                "type": "task_complete", "turn_id": "turn_multi_1"
            }),
        ),
    ];
    // Settle either before or after the retry edit, without a new usage
    // snapshot. The outcome must match importing the completed task once.
    for cuts in [&[7][..], &[3, 7], &[4, 7], &[3, 4, 7], &[3, 5, 7]] {
        let sandbox = Sandbox::new();
        let file = sandbox.place(
            "codex/multi-turn.jsonl",
            ".codex/sessions/2026/04/20/rollout-2026-04-20T02-00-00-sess_multi_1.jsonl",
        );
        let mut ledger =
            crate::Ledger::open(crate::LedgerOpenOptions::with_home(sandbox.ledger_home()))
                .unwrap();
        let now = crate::util::time::parse_iso_ms("2026-04-23T02:00:00Z").unwrap();
        for &end in cuts {
            fs::write(&file, parts[..end].concat()).unwrap();
            let result = ingest_all_at(ledger.raw_mut(), &sandbox.options(), now).unwrap();
            assert_eq!(result.appended_turns, 1, "cuts {cuts:?} at {end}");
        }
        let opts = || crate::CompareOptions {
            per: crate::CountUnit::Turn,
            models: vec!["gpt-5.4".into(), "gpt-5".into()],
            since: Some("2026-04-20T00:00:00Z".into()),
            ..Default::default()
        };
        let check = |report: &crate::CompareResult| {
            assert_eq!(report.analyzed_turns, 1);
            assert_eq!(report.categories.len(), 1);
            let model = report.cells.iter().find(|c| c.turns > 0).unwrap();
            assert_eq!(
                (
                    model.turns,
                    model.edit_turns,
                    model.one_shot_turns,
                    model.median_retries
                ),
                (1, 1, 0, Some(1.0)),
                "cuts {cuts:?}"
            );
        };
        check(&ledger.compare(opts()).unwrap());
        let series = ledger.compare_timeseries(opts(), 86_400).unwrap();
        check(&series.buckets[0].result);
    }
}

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
fn project_refresh_keeps_the_effective_key_for_delegated_turns() {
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
    for expected in [canonical, local] {
        turn.project_key = Some(expected.to_owned());
        ledger.refresh_projects(std::iter::once(&turn)).unwrap();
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
    enum Destination {
        OtherRepo,
        Scratch,
        RemovedCheckout,
    }
    use Destination::*;
    for destination in [OtherRepo, Scratch, RemovedCheckout] {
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
        // The global project resolver caches local keys, so model a
        // fresh process by moving the checkout before the first resolution.
        let alpha = checkout("alpha");
        let (second, label) = match destination {
            OtherRepo => (checkout("beta"), "github.com/acme/beta".to_owned()),
            Scratch => {
                let scratch = sandbox.dir.path().join("scratch");
                fs::create_dir_all(&scratch).unwrap();
                let label = scratch.display().to_string();
                (scratch, label)
            }
            RemovedCheckout => {
                let src = alpha.join("src");
                fs::create_dir_all(&src).unwrap();
                fs::rename(&alpha, sandbox.dir.path().join("moved")).unwrap();
                (src, "github.com/acme/alpha".to_owned())
            }
        };
        let mut expected =
            std::collections::BTreeMap::from([("github.com/acme/alpha".to_owned(), 3200)]);
        *expected.entry(label).or_default() += 5500;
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
                    &second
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
            assert_eq!(totals, expected);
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
}
