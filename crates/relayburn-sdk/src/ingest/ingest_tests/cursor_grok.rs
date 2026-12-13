//! End-to-end consumer checks against the pinned SessionStore parsers.

use super::*;
use crate::analyze::{cost_for_turn, load_pricing, provider_for};
use crate::reader::{FidelityClass, RelationshipSourceKind, SourceKind, TurnRecord, Usage};
use crate::{measure_session, Harness, MeasureSessionOptions};

fn cursor(sandbox: &Sandbox) -> std::io::Result<PathBuf> {
    let dir = sandbox
        .home()
        .join(".cursor/projects/tmp-project/agent-transcripts/cursor-1");
    fs::create_dir_all(&dir)?;
    let path = dir.join("cursor-1.jsonl");
    fs::write(
        &path,
        r#"{"role":"user","message":{"content":"check files"}}
{"role":"assistant","message":{"model":"gpt-5","content":[{"type":"tool_use","id":"shell-1","name":"run_terminal_cmd","input":{"command":"git status"}}]}}
{"role":"user","message":{"content":[{"type":"tool_result","tool_use_id":"shell-1","content":"clean"}]}}
{"role":"assistant","message":{"model":"gpt-5","usage":{"input_tokens":120,"output_tokens":40},"content":[{"type":"tool_use","name":"edit_file","input":{"target_file":"src/lib.rs"}}]}}
{"role":"assistant","message":{"content":"first"}}
{"role":"assistant","message":{"content":"second"}}
"#,
    )?;
    Ok(path)
}

fn grok(sandbox: &Sandbox, counters: &str) -> std::io::Result<PathBuf> {
    let dir = sandbox
        .home()
        .join(".grok/sessions/%2Ftmp%2Fproject/grok-1");
    fs::create_dir_all(dir.join("subagents"))?;
    fs::write(
        dir.join("summary.json"),
        r#"{"info":{"id":"grok-1","cwd":"/tmp/project"},"current_model_id":"grok-4.5","created_at":"2026-09-20T10:00:00.000Z","updated_at":"2026-09-20T10:00:04.000Z"}"#,
    )?;
    fs::write(
        dir.join("subagents/agent-review.json"),
        r#"{"id":"child","session_id":"child","agent_type":"reviewer","name":"review","created_at":"2026-09-20T10:00:02.000Z"}"#,
    )?;
    let path = dir.join("chat_history.jsonl");
    fs::write(
        &path,
        r#"{"type":"user","content":"<user_query>check files</user_query>"}
{"type":"assistant","content":"","model_id":"grok-4.5","tool_calls":[{"id":"call_shell","name":"Shell","arguments":{"command":"git status"}}]}
{"type":"tool_result","tool_use_id":"call_shell","content":"clean"}
{"type":"assistant","model_id":"grok-4.5","content":"done"}
"#,
    )?;
    let updates = r#"{"timestamp":1789898400,"method":"session/update","params":{"sessionId":"grok-1","update":{"sessionUpdate":"user_message_chunk","content":{"type":"text","text":"check files"}},"_meta":{"eventId":"ev_u","agentTimestampMs":1789898400000,"turnStartMs":1789898400000}}}
{"timestamp":1789898402,"method":"session/update","params":{"sessionId":"grok-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"done"},"_meta":{"modelId":"grok-4.5"}},"_meta":{"eventId":"ev_a","agentTimestampMs":1789898402000,"turnStartMs":1789898400000}}}
{"timestamp":1789898403,"method":"_x.ai/session/update","params":{"sessionId":"grok-1","update":{"sessionUpdate":"turn_completed","totalTokens":90000COUNTERS},"_meta":{"eventId":"ev_t","agentTimestampMs":1789898403000,"turnStartMs":1789898400000}}}
"#;
    fs::write(
        dir.join("updates.jsonl"),
        updates.replace("COUNTERS", counters),
    )?;
    Ok(path)
}

fn turns(ledger: &Ledger, sid: &str) -> anyhow::Result<Vec<TurnRecord>> {
    let mut rows: Vec<_> = ledger
        .query_turns(&Query::for_session(sid))?
        .into_iter()
        .map(|t| t.turn)
        .collect();
    rows.sort_by_key(|t| t.turn_index);
    Ok(rows)
}

#[test]
fn cursor_and_grok_report_coverage_for_empty_loaded_results() {
    for (source, id) in [
        (ai_hist::Source::Cursor, "cursor-1"),
        (ai_hist::Source::Grok, "grok-1"),
    ] {
        let sandbox = Sandbox::new();
        let path = match source {
            ai_hist::Source::Cursor => cursor(&sandbox).unwrap(),
            _ => grok(&sandbox, MEASURED).unwrap(),
        };
        let chat = fs::read_to_string(&path).unwrap();
        let without_results: Vec<_> = chat
            .lines()
            .filter(|l| !l.contains("tool_result"))
            .collect();
        fs::write(path, without_results.join("\n") + "\n").unwrap();
        let mut ledger = sandbox.ledger();
        sandbox.ingest(&mut ledger);
        let store = crate::source::locate::open_store(&sandbox.options().store).unwrap();
        let reference = ai_hist::SessionRef::id(source, id);
        let mut evidence = store
            .session(&reference, crate::source::records_query())
            .unwrap()
            .unwrap();
        assert!(evidence.tool_results.is_empty());
        for expected in [true, false] {
            let records =
                crate::source::records_from_evidence(&evidence, &crate::source::Billing::settled());
            let coverage = &records.turns[0].fidelity.as_ref().unwrap().coverage;
            assert_eq!(coverage.has_tool_result_events, expected);
            evidence
                .loaded
                .retain(|k| *k != ai_hist::EvidenceKind::SessionEvent);
        }
    }
}

#[test]
fn cursor_preserves_untimed_messages_and_only_prices_actual_usage() {
    let sandbox = Sandbox::new();
    let path = cursor(&sandbox).unwrap();
    let mut ledger = sandbox.ledger();
    assert_eq!(sandbox.ingest(&mut ledger).appended_turns, 4);
    assert_eq!(sandbox.ingest(&mut ledger).appended_turns, 0);
    let rows = turns(&ledger, "cursor-1").unwrap();
    let pricing = load_pricing(None);
    let shell = &rows[0];
    assert_eq!(shell.source, SourceKind::Cursor);
    assert_eq!(provider_for(shell).provider, "cursor");
    assert_eq!(shell.tool_calls[0].name, "Bash");
    assert_eq!(shell.tool_calls[0].target.as_deref(), Some("git status"));
    assert_eq!(
        shell.fidelity.as_ref().unwrap().class,
        FidelityClass::Partial
    );
    assert!(cost_for_turn(shell, &pricing).is_none());
    let edit = &rows[1];
    assert_eq!(edit.tool_calls[0].name, "Edit");
    assert_eq!(edit.files_touched.as_ref().unwrap(), &["src/lib.rs"]);
    assert_eq!(
        edit.fidelity.as_ref().unwrap().class,
        FidelityClass::UsageOnly
    );
    assert!(
        !edit
            .fidelity
            .as_ref()
            .unwrap()
            .coverage
            .has_session_relationships
    );
    assert_eq!((edit.usage.input, edit.usage.output), (120, 40));
    assert!(cost_for_turn(edit, &pricing).unwrap().total > 0.0);
    let metrics = measure_session(MeasureSessionOptions {
        harness: Harness::Cursor,
        input_path: path,
        pricing_path: None,
    })
    .unwrap();
    assert_eq!(metrics.usage.total_tokens, 160);
    assert_eq!(metrics.unpriced_turns, 3);
    assert_eq!(metrics.cost_usd_micros, None);
}

const MEASURED: &str = r#","usage":{"inputTokens":1200,"outputTokens":150,"cachedReadTokens":400,"reasoningTokens":30}"#;

#[test]
fn grok_context_is_never_billed_and_linked_children_keep_their_parent() {
    let sandbox = Sandbox::new();
    grok(&sandbox, "").unwrap();
    let mut ledger = sandbox.ledger();
    sandbox.ingest(&mut ledger);
    let rows = turns(&ledger, "grok-1").unwrap();
    let pricing = load_pricing(None);
    assert!(!rows.is_empty());
    for row in &rows {
        assert_eq!(row.source, SourceKind::Grok);
        assert_eq!(row.request_count(), 1);
        assert_eq!(provider_for(row).provider, "xai");
        assert_eq!(row.usage, Usage::default());
        assert_eq!(row.fidelity.as_ref().unwrap().class, FidelityClass::Partial);
        assert!(cost_for_turn(row, &pricing).is_none());
    }
    let shell = rows.iter().flat_map(|r| &r.tool_calls).next().unwrap();
    assert_eq!(shell.name, "Bash");
    assert_eq!(shell.target.as_deref(), Some("git status"));
    let links = ledger
        .query_relationships(&Query::for_session("child"))
        .unwrap();
    assert!(
        links
            .iter()
            .any(|r| r.source == RelationshipSourceKind::NativeGrok
                && r.related_session_id.as_deref() == Some("grok-1")
                && r.subagent_type.as_deref() == Some("reviewer")),
        "{links:?}"
    );
}

#[test]
fn grok_late_inferences_only_cover_context_in_their_turn_window() {
    // The chat's turn spans 10:00:00 through 10:00:03 inclusive.
    for (shell, reply, covered) in [
        ("01.500", "03.000", true),
        ("03.001", "03.500", false),
        ("timeless", "03.500", true),
        ("00.000", "03.500", false),
    ] {
        let sandbox = Sandbox::new();
        grok(&sandbox, "").unwrap();
        if matches!(shell, "timeless" | "00.000") {
            // The chat begins later than the fallback time used for
            // unified events which carry no timestamp.
            let path = sandbox
                .home()
                .join(".grok/sessions/%2Ftmp%2Fproject/grok-1/updates.jsonl");
            let raw = fs::read_to_string(&path).unwrap().replace(
                "\"turnStartMs\":1789898400000",
                "\"turnStartMs\":1789898401000",
            );
            fs::write(path, raw).unwrap();
        }
        let mut handle =
            crate::Ledger::open(crate::LedgerOpenOptions::with_home(sandbox.ledger_home()))
                .unwrap();
        sandbox.ingest(handle.raw_mut());
        let log = sandbox.home().join(".grok/logs");
        fs::create_dir_all(&log).unwrap();
        let entries = r#"{"ts":"2026-09-20T10:00:SHELLZ","pid":4242,"session_id":"grok-1","eventId":"inf1","model_id":"grok-4.5","usage":{"inputTokens":300,"outputTokens":10}}
{"ts":"2026-09-20T10:00:REPLYZ","pid":4242,"session_id":"grok-1","eventId":"inf2","model_id":"grok-4.5","usage":{"inputTokens":400,"outputTokens":70}}
"#;
        fs::write(
            log.join("unified.jsonl"),
            entries
                .replace("SHELL", shell)
                .replace("REPLY", reply)
                .replace("\"ts\":\"2026-09-20T10:00:timelessZ\",", ""),
        )
        .unwrap();
        sandbox.ingest(handle.raw_mut());
        assert_eq!(sandbox.ingest(handle.raw_mut()).appended_turns, 0);
        assert_eq!(sandbox.ingest(handle.raw_mut()).scanned_sessions, 0);
        let rows = turns(handle.raw(), "grok-1").unwrap();
        let chat = rows.iter().find(|t| !t.tool_calls.is_empty()).unwrap();
        assert_eq!(chat.tool_calls[0].name, "Bash");
        assert_eq!(chat.request_count(), u64::from(!covered));
        let inferences = handle
            .raw()
            .query_inferences(&Query::for_session("grok-1"))
            .unwrap();
        assert_eq!(inferences.len(), if covered { 2 } else { 3 });
        let crate::SummaryReport::Grouped(report) =
            handle.summary_report(Default::default()).unwrap()
        else {
            panic!("expected a grouped summary");
        };
        assert_eq!(report.requests, if covered { 2 } else { 3 });
        assert_eq!(report.unpriced_turns, u64::from(!covered));
        assert_eq!(
            report.cost_per_request,
            covered.then_some(report.total_cost.total / 2.0)
        );
    }
}

#[test]
fn grok_measured_usage_excludes_cache_and_does_not_double_bill_reasoning() {
    let sandbox = Sandbox::new();
    let path = grok(&sandbox, MEASURED).unwrap();
    let metrics = measure_session(MeasureSessionOptions {
        harness: Harness::Grok,
        input_path: path,
        pricing_path: None,
    })
    .unwrap();
    assert_eq!(metrics.usage.input_tokens, 800);
    assert_eq!(metrics.usage.cache_read_tokens, 400);
    assert_eq!(metrics.usage.output_tokens, 150);
    assert_eq!(metrics.usage.reasoning_tokens, 30);
    assert_eq!(metrics.usage.total_tokens, 1350);
    assert_eq!(metrics.priced_turns, 1);
    let mut ledger = sandbox.ledger();
    sandbox.ingest(&mut ledger);
    let rows = turns(&ledger, "grok-1").unwrap();
    let turn = rows.iter().find(|r| r.usage.output == 150).unwrap();
    let cost = cost_for_turn(turn, &load_pricing(None)).unwrap();
    assert!(cost.total > 0.0);
    assert_eq!(cost.reasoning, 0.0);

    // A later unified log supersedes that turn's earlier breakdown.
    let log = sandbox.home().join(".grok/logs");
    fs::create_dir_all(&log).unwrap();
    fs::write(log.join("unified.jsonl"),r#"{"ts":"2026-09-20T10:00:01.500Z","pid":4242,"session_id":"grok-1","eventId":"inf","model_id":"grok-4.5","usage":{"inputTokens":700,"outputTokens":80,"cachedReadTokens":200}}
"#).unwrap();
    sandbox.ingest(&mut ledger);
    let rows = turns(&ledger, "grok-1").unwrap();
    assert_eq!(
        rows.iter().map(|t| t.usage.output).sum::<u64>(),
        80,
        "{rows:?}"
    );
    assert_eq!(rows.iter().map(|t| t.usage.input).sum::<u64>(), 500);
    assert!(rows
        .iter()
        .any(|t| t.request_count == Some(0) && !t.tool_calls.is_empty()));
}

#[test]
fn grok_one_prose_reply_counts_once_when_its_inference_arrives_late() {
    let sandbox = Sandbox::new();
    let chat = grok(&sandbox, MEASURED).unwrap();
    // One assistant response, no tool loop, one usage record.
    fs::write(
        chat,
        r#"{"type":"user","content":"<user_query>check files</user_query>"}
{"type":"assistant","model_id":"grok-4.5","content":"done"}
"#,
    )
    .unwrap();
    let mut ledger = sandbox.ledger();
    sandbox.ingest(&mut ledger);
    let query = Query::for_session("grok-1");
    assert_eq!(ledger.query_inferences(&query).unwrap().len(), 1);

    let log = sandbox.home().join(".grok/logs");
    fs::create_dir_all(&log).unwrap();
    fs::write(
        log.join("unified.jsonl"),
        r#"{"ts":"2026-09-20T10:00:01.500Z","pid":4242,"session_id":"grok-1","eventId":"inf","model_id":"grok-4.5","usage":{"inputTokens":1200,"outputTokens":150,"cachedReadTokens":400,"reasoningTokens":30}}
"#,
    )
    .unwrap();
    sandbox.ingest(&mut ledger);
    let rows = turns(&ledger, "grok-1").unwrap();
    let inferences = ledger.query_inferences(&query).unwrap();
    assert_eq!(TurnRecord::total_requests(&rows), 1);
    assert_eq!(inferences.len(), 1);
    assert_eq!(inferences[0].usage.output, 150);
}

#[test]
fn grok_reconciles_inferences_independently_of_the_turn_record() {
    let sandbox = Sandbox::new();
    grok(&sandbox, MEASURED).unwrap();
    let mut ledger = sandbox.ledger();
    sandbox.ingest(&mut ledger);
    let rows = turns(&ledger, "grok-1").unwrap();
    let query = Query::for_session("grok-1");
    let expected = ledger.query_inferences(&query).unwrap();
    assert_eq!(expected.len(), 1);

    let mut stale = expected[0].clone();
    stale.request_id.push_str("-obsolete");
    ledger.append_inferences(&[stale]).unwrap();
    assert_eq!(ledger.rewrite_turns(&rows, &expected).unwrap(), 1);
    assert_eq!(ledger.query_inferences(&query).unwrap(), expected);

    let mut changed = expected.clone();
    changed[0].usage.output += 1;
    assert_eq!(ledger.rewrite_turns(&rows, &changed).unwrap(), 1);
    assert_eq!(ledger.query_inferences(&query).unwrap(), changed);
    assert_eq!(ledger.rewrite_turns(&rows, &[]).unwrap(), 1);
    assert!(ledger.query_inferences(&query).unwrap().is_empty());
    assert_eq!(ledger.rewrite_turns(&rows, &expected).unwrap(), 1);
    assert_eq!(ledger.query_inferences(&query).unwrap(), expected);

    let conn = rusqlite::Connection::open(LedgerLayout::under(sandbox.ledger_home()).burn).unwrap();
    conn.execute("UPDATE archive_state SET last_write_at_ms = 1", [])
        .unwrap();
    assert_eq!(ledger.rewrite_turns(&rows, &expected).unwrap(), 0);
    assert_eq!(ledger.last_write_at_ms().unwrap(), Some(1));
}

#[test]
fn old_watermark_reconciles_dormant_sources_once_and_honors_launcher_stamps() {
    let sandbox = Sandbox::new();
    for harness in [PendingStampHarness::Cursor, PendingStampHarness::Grok] {
        let mut enrichment = Enrichment::new();
        enrichment.insert("persona".into(), "review".into());
        write_pending_stamp(WriteOptions {
            harness,
            ledger_home: Some(sandbox.ledger_home()),
            cwd: "/tmp/project".into(),
            enrichment,
            ..Default::default()
        })
        .unwrap();
    }
    cursor(&sandbox).unwrap();
    grok(&sandbox, MEASURED).unwrap();
    let claude = sandbox
        .claude_project()
        .join(format!("{SIMPLE_SESSION}.jsonl"));
    fs::write(
        &claude,
        claude_transcript(SIMPLE_SESSION, "/tmp/project", &["hello"]),
    )
    .unwrap();

    // A previous Burn consumed the entire feed but skipped both sources.
    let store = crate::source::locate::open_store(&sandbox.options().store).unwrap();
    store.sync(Default::default()).unwrap();
    let mut ledger = sandbox.ledger();
    ledger
        .write_cursors(
            &serde_json::json!({
                "relayhistory": store.head_revision().unwrap(),
                "copiedHistoryChecked": true
            })
            .to_string(),
        )
        .unwrap();

    let report = sandbox.ingest(&mut ledger);
    assert_eq!(report.scanned_sessions, 2);
    assert_eq!(report.applied_pending_stamps, 2);
    assert_eq!(turns(&ledger, "cursor-1").unwrap().len(), 4);
    assert!(!turns(&ledger, "grok-1").unwrap().is_empty());
    assert!(turns(&ledger, SIMPLE_SESSION).unwrap().is_empty());
    let next = sandbox.ingest(&mut ledger);
    assert_eq!(next.scanned_sessions, 0);
    assert_eq!(next.appended_turns, 0);
}

#[test]
fn both_shell_dialects_reach_the_bash_verb_report() {
    let sandbox = Sandbox::new();
    cursor(&sandbox).unwrap();
    grok(&sandbox, MEASURED).unwrap();
    let mut handle =
        crate::Ledger::open(crate::LedgerOpenOptions::with_home(sandbox.ledger_home())).unwrap();
    sandbox.ingest(handle.raw_mut());
    for sid in ["grok-1", "cursor-1"] {
        let result = handle
            .hotspots(crate::HotspotsOptions {
                group_by: Some(crate::HotspotsGroupBy::BashVerb),
                session: Some(sid.to_owned()),
                ..Default::default()
            })
            .unwrap();
        let crate::HotspotsResult::BashVerb { rows, refused, .. } = result else {
            panic!("expected bash-verb report");
        };
        assert_ne!(refused, Some(true), "{sid}");
        assert_eq!(rows.len(), 1, "{sid}");
        assert_eq!(rows[0].verb, "git status");
        assert_eq!(rows[0].call_count, 1);
    }
}
