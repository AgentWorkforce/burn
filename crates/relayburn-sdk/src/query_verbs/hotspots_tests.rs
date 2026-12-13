use std::collections::{BTreeMap, BTreeSet};

use serde_json::json;

use super::*;

#[test]
fn grouped_hotspots_only_charge_a_shared_sessions_output_to_the_calling_project() {
    let dir = tempfile::tempdir().unwrap();
    let mut handle = Ledger::open(LedgerOpenOptions::with_home(dir.path())).unwrap();
    for (project, index) in [("a", 0), ("b", 1)] {
        let turn = serde_json::from_value(json!({
            "v": 1, "source": "codex", "sessionId": "shared", "messageId": project,
            "turnIndex": index, "ts": format!("2026-04-23T00:00:0{index}.000Z"),
            "model": "gpt-5.4", "projectKey": project,
            "usage": {"input": 10, "output": 1, "reasoning": 0, "cacheRead": 0,
                      "cacheCreate5m": 0, "cacheCreate1h": 0},
            "toolCalls": [{"id": format!("call-{project}"), "name": "Bash", "argsHash": project}],
        }))
        .unwrap();
        handle.raw_mut().append_turns(&[turn]).unwrap();
    }
    let event = serde_json::from_value(json!({
        "v": 1, "source": "codex", "sessionId": "shared", "toolUseId": "call-a",
        "eventIndex": 0, "status": "completed", "eventSource": "function_call_output",
        "contentLength": 400_000, "outputBytes": 400_000
    }))
    .unwrap();
    handle
        .raw_mut()
        .append_tool_result_events(&[event])
        .unwrap();
    let user = serde_json::from_value(json!({
        "v": 1, "source": "codex", "sessionId": "shared", "userUuid": "bridge",
        "ts": "2026-04-23T00:00:00.500Z", "precedingMessageId": "a", "followingMessageId": "b",
        "blocks": [
            {"kind":"tool_result", "toolUseId":"call-a", "byteLen":400_000, "approxTokens":100_000},
            {"kind":"text", "byteLen":20, "approxTokens":5}
        ]
    }))
    .unwrap();
    handle.raw_mut().append_user_turns(&[user]).unwrap();
    let HotspotsResult::Attribution(full) = handle.hotspots(Default::default()).unwrap() else {
        panic!("expected attribution");
    };
    assert!(full.attributed_total > 0.0);
    for patterns in [Some(vec!["tool-output-bloat".into()]), None] {
        let HotspotsResult::Project { rows } = handle
            .hotspots(HotspotsOptions {
                group_by: Some(HotspotsGroupBy::Project),
                patterns,
                ..Default::default()
            })
            .unwrap()
        else {
            panic!("expected projects")
        };
        assert_eq!(rows.len(), 2);
        for row in rows {
            let is_a = row.project == "a";
            match row.report {
                HotspotsResult::Findings { findings, .. } => {
                    assert_eq!(findings.len(), usize::from(is_a), "project {}", row.project);
                }
                HotspotsResult::Attribution(report) => {
                    assert_eq!(report.bash.len(), 1);
                    let call = &report.bash[0];
                    assert_eq!(call.args_hash, row.project);
                    assert_eq!(call.initial_tokens, if is_a { 10.0 } else { 0.0 });
                    assert_eq!(
                        report.attributed_total,
                        if is_a { full.attributed_total } else { 0.0 }
                    );
                    assert!(report.unattributed_total >= 0.0);
                    assert_eq!(
                        report.sessions[0].attribution_method == AttributionMethod::Sized,
                        is_a
                    );
                }
                _ => panic!("expected findings or attribution"),
            }
        }
    }
}

#[test]
fn grouped_hotspots_keep_the_next_projects_payment_without_double_counting() {
    let dir = tempfile::tempdir().unwrap();
    let mut handle = Ledger::open(LedgerOpenOptions::with_home(dir.path())).unwrap();
    for (project, index, input) in [("caller", 0, 0), ("payer", 1, 1000)] {
        let calls = if index == 0 {
            json!([{"id":"x", "name":"Bash", "argsHash":"cmd", "target":"git status"}])
        } else {
            json!([])
        };
        let row = serde_json::from_value(json!({
            "v": 1, "source": "codex", "sessionId": "s", "messageId": project,
            "turnIndex": index, "ts": format!("2026-04-23T00:00:0{index}.000Z"),
            "model": "gpt-5.4", "projectKey": project,
            "usage": {"input": input, "output": 1, "reasoning": 0, "cacheRead": 0,
                      "cacheCreate5m": 0, "cacheCreate1h": 0},
            "toolCalls": calls
        }))
        .unwrap();
        handle.raw_mut().append_turns(&[row]).unwrap();
    }
    let HotspotsResult::Attribution(full) = handle.hotspots(Default::default()).unwrap() else {
        panic!("expected attribution");
    };
    let HotspotsResult::Project { rows } = handle
        .hotspots(HotspotsOptions {
            group_by: Some(HotspotsGroupBy::Project),
            ..Default::default()
        })
        .unwrap()
    else {
        panic!("expected projects");
    };
    let mut grand = 0.0;
    let mut billed = 0.0;
    assert_eq!(rows.len(), 2);
    for row in rows {
        let HotspotsResult::Attribution(report) = row.report else {
            panic!("expected attribution");
        };
        if row.project == "caller" {
            assert_eq!(report.bash, full.bash);
            assert_eq!(report.bash[0].initial_tokens, 1000.0);
            assert!(report.attributed_total > 0.0);
        } else {
            assert_eq!(row.project, "payer");
            assert!(report.bash.is_empty());
            assert_eq!(report.attributed_total, 0.0);
            assert!(report.unattributed_total > 0.0);
            let remaining = row.total_cost.unwrap() - full.attributed_total;
            assert!((report.unattributed_total - remaining).abs() < 1e-9);
        }
        assert!(report.unattributed_total >= 0.0);
        assert_eq!(
            report.grand_total,
            report.attributed_total + report.unattributed_total
        );
        grand += report.grand_total;
        billed += row.total_cost.unwrap();
    }
    assert!((grand - full.grand_total).abs() < 1e-9);
    assert!((billed - full.grand_total).abs() < 1e-9);
}

#[test]
fn grouped_hotspots_choose_sizing_for_the_calling_project() {
    let dir = tempfile::tempdir().unwrap();
    let mut handle = Ledger::open(LedgerOpenOptions::with_home(dir.path())).unwrap();
    // A's two calls are paid by B. B has a measured output and C has
    // an explicitly empty output. Neither should change A's even split.
    for (index, project, input, calls) in [
        (0, "a", 0, vec!["a1", "a2"]),
        (1, "b", 1000, vec!["b1"]),
        (2, "c", 300, vec!["c1"]),
        (3, "a", 600, vec![]),
    ] {
        let calls: Vec<_> = calls
            .into_iter()
            .map(|id| json!({"id":id, "name":"Bash", "argsHash":id}))
            .collect();
        let row = serde_json::from_value(json!({
            "v":1, "source":"codex", "sessionId":"s", "messageId":format!("m{index}"),
            "turnIndex":index, "ts":format!("2026-04-23T00:00:0{index}.000Z"),
            "model":"gpt-5.4", "projectKey":project,
            "usage":{"input":input,"output":1,"reasoning":0,"cacheRead":0,
                     "cacheCreate5m":0,"cacheCreate1h":0},
            "toolCalls":calls
        }))
        .unwrap();
        handle.raw_mut().append_turns(&[row]).unwrap();
    }
    let user = serde_json::from_value(json!({
        "v":1, "source":"codex", "sessionId":"s", "userUuid":"b-output",
        "ts":"2026-04-23T00:00:01.500Z", "precedingMessageId":"m1", "followingMessageId":"m2",
        "blocks":[{"kind":"tool_result","toolUseId":"b1","byteLen":400,"approxTokens":100}]
    }))
    .unwrap();
    let empty = serde_json::from_value(json!({
        "v":1, "source":"codex", "sessionId":"s", "userUuid":"c-output",
        "ts":"2026-04-23T00:00:02.500Z", "precedingMessageId":"m2", "followingMessageId":"m3",
        "blocks":[{"kind":"tool_result","toolUseId":"c1","byteLen":0,"approxTokens":0}]
    }))
    .unwrap();
    handle.raw_mut().append_user_turns(&[user, empty]).unwrap();
    let HotspotsResult::Attribution(full) = handle.hotspots(Default::default()).unwrap() else {
        panic!("expected attribution");
    };
    let HotspotsResult::Project { rows } = handle
        .hotspots(HotspotsOptions {
            group_by: Some(HotspotsGroupBy::Project),
            ..Default::default()
        })
        .unwrap()
    else {
        panic!("expected projects");
    };
    assert_eq!(rows.len(), 3);
    let mut attributed = 0.0;
    let mut grand = 0.0;
    for row in rows {
        let HotspotsResult::Attribution(report) = row.report else {
            panic!("expected attribution");
        };
        let (method, count, tokens) = match row.project.as_str() {
            "a" => (AttributionMethod::EvenSplit, 2, 500.0),
            "b" => (AttributionMethod::Sized, 1, 100.0),
            "c" => (AttributionMethod::Sized, 1, 0.0),
            _ => panic!("unexpected project"),
        };
        assert_eq!(report.sessions[0].attribution_method, method);
        assert_eq!(report.bash.len(), count);
        attributed += report.attributed_total;
        grand += report.grand_total;
        for tool in report.bash {
            assert_eq!(tool.initial_tokens, tokens);
            assert_eq!(tool.total_cost > 0.0, tokens > 0.0);
            assert!(full.bash.contains(&tool));
        }
    }
    assert!((attributed - full.attributed_total).abs() < 1e-9);
    assert!((grand - full.grand_total).abs() < 1e-9);
}

#[test]
fn grouped_findings_only_apply_claude_settings_to_their_checkout() {
    let dir = tempfile::tempdir().unwrap();
    let mut handle = Ledger::open(LedgerOpenOptions::with_home(dir.path())).unwrap();
    let mut turns: Vec<TurnRecord> = Vec::new();
    for (checkout, project, source, limit) in [
        ("a", "a", "claude-code", "100000"),
        ("b", "b", "claude-code", "20000"),
        ("c", "c", "codex", "100000"),
        ("d1", "d", "claude-code", "100000"),
        ("d2", "d", "claude-code", "20000"),
    ] {
        let path = dir.path().join(checkout);
        std::fs::create_dir_all(path.join(".claude")).unwrap();
        std::fs::write(
            path.join(".claude/settings.json"),
            json!({"env":{"BASH_MAX_OUTPUT_LENGTH":limit}}).to_string(),
        )
        .unwrap();
        turns.push(
            serde_json::from_value(json!({
                "v": 1, "source": source, "sessionId": checkout, "messageId": checkout,
                "turnIndex": 0, "ts": "2026-04-23T00:00:00.000Z",
                "model": "claude-sonnet-4-6", "project": path, "projectKey": project,
                "usage": {"input": turns.len() + 1, "output": 1, "reasoning": 0, "cacheRead": 0,
                          "cacheCreate5m": 0, "cacheCreate1h": 0},
                "toolCalls": [],
            }))
            .unwrap(),
        );
    }
    // Burn records the cwd on each turn. A subdirectory belongs to the
    // same checkout, whereas a linked worktree has its own settings.
    std::fs::create_dir(dir.path().join("a/.git")).unwrap();
    let nested = dir.path().join("a/packages/nested");
    // A directory-local override must not mask a checkout-wide finding.
    std::fs::create_dir_all(nested.join(".claude")).unwrap();
    std::fs::write(
        nested.join(".claude/settings.json"),
        r#"{"env":{"BASH_MAX_OUTPUT_LENGTH":"20000"}}"#,
    )
    .unwrap();
    let mut subdir = turns[0].clone();
    subdir.project = Some(nested.to_string_lossy().into_owned());
    subdir.session_id = "a-subdir".into();
    turns.push(subdir);
    std::fs::create_dir(dir.path().join("d1/.git")).unwrap();
    std::fs::write(
        dir.path().join("d2/.git"),
        "gitdir: ../d1/.git/worktrees/d2",
    )
    .unwrap();
    handle.raw_mut().append_turns(&turns).unwrap();
    let settings = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("a/.claude/settings.json");
    // Selecting a project without grouping must use that checkout as
    // well. An ambiguous project key cannot pick one checkout's settings.
    for (project, expected) in [("a", 1), ("b", 0), ("c", 0), ("d", 0)] {
        let HotspotsResult::Findings { findings, .. } = handle
            .hotspots(HotspotsOptions {
                project: Some(project.into()),
                patterns: Some(vec!["tool-output-bloat".into()]),
                ..Default::default()
            })
            .unwrap()
        else {
            panic!("expected findings");
        };
        assert_eq!(findings.len(), expected, "project {project}");
        if let Some(finding) = findings.first() {
            assert_eq!(Path::new(&finding.session_id), settings);
        }
    }
    let HotspotsResult::Project { rows } = handle
        .hotspots(HotspotsOptions {
            group_by: Some(HotspotsGroupBy::Project),
            patterns: Some(vec!["tool-output-bloat".into()]),
            ..Default::default()
        })
        .unwrap()
    else {
        panic!("expected project groups");
    };
    assert_eq!(rows.len(), 4);
    for row in rows {
        let HotspotsResult::Findings { findings, .. } = row.report else {
            panic!("expected project findings");
        };
        if row.project == "a" {
            assert_eq!(findings.len(), 1);
            assert_eq!(Path::new(&findings[0].session_id), settings);
        } else {
            assert!(
                findings.is_empty(),
                "unexpected finding for {}",
                row.project
            );
        }
    }
}

fn breakdown() -> HotspotsExcludedBreakdown {
    HotspotsExcludedBreakdown {
        sources: BTreeMap::from([(
            "codex".to_string(),
            HotspotsExcludedSourceRow {
                count: 3,
                missing: BTreeSet::from(["tool-call records".to_string()]),
                granularities: BTreeSet::from(["per-turn".to_string()]),
            },
        )]),
    }
}

fn refuse(group: HotspotsGroupBy) -> HotspotsResult {
    refused_for_group(
        group,
        "too sparse".to_string(),
        7,
        json!({"total": 9}),
        breakdown(),
    )
}

fn assert_refused_rows(rows_empty: bool, refused: Option<bool>, reason: Option<String>) {
    assert!(rows_empty);
    assert_eq!(refused, Some(true));
    assert_eq!(reason.as_deref(), Some("too sparse"));
}

#[test]
fn refused_row_groups_carry_reason_and_no_rows() {
    match refuse(HotspotsGroupBy::Bash) {
        HotspotsResult::Bash {
            rows,
            refused,
            refusal_reason,
        } => assert_refused_rows(rows.is_empty(), refused, refusal_reason),
        other => panic!("expected bash, got {other:?}"),
    }
    match refuse(HotspotsGroupBy::BashVerb) {
        HotspotsResult::BashVerb {
            rows,
            refused,
            refusal_reason,
        } => assert_refused_rows(rows.is_empty(), refused, refusal_reason),
        other => panic!("expected bash-verb, got {other:?}"),
    }
    match refuse(HotspotsGroupBy::File) {
        HotspotsResult::File {
            rows,
            refused,
            refusal_reason,
        } => assert_refused_rows(rows.is_empty(), refused, refusal_reason),
        other => panic!("expected file, got {other:?}"),
    }
    match refuse(HotspotsGroupBy::Subagent) {
        HotspotsResult::Subagent {
            rows,
            refused,
            refusal_reason,
        } => assert_refused_rows(rows.is_empty(), refused, refusal_reason),
        other => panic!("expected subagent, got {other:?}"),
    }
}

#[test]
fn refused_findings_group_carries_summary_only() {
    match refuse(HotspotsGroupBy::Findings) {
        HotspotsResult::Findings { findings, summary } => {
            assert!(findings.is_empty());
            assert_eq!(summary, json!({"total": 9}));
        }
        other => panic!("expected findings, got {other:?}"),
    }
}

#[test]
fn refused_attribution_group_reports_zeroed_totals_and_fidelity() {
    let HotspotsResult::Attribution(r) = refuse(HotspotsGroupBy::Attribution) else {
        panic!("expected attribution");
    };
    assert_eq!(r.turns_analyzed, 0);
    assert_eq!(r.grand_total, 0.0);
    assert_eq!(r.attributed_total, 0.0);
    assert_eq!(r.unattributed_total, 0.0);
    assert!(!r.attribution_degraded);
    assert!(r.sessions.is_empty());
    assert!(r.files.is_empty());
    assert!(r.bash_verbs.is_empty());
    assert!(r.bash.is_empty());
    assert!(r.subagents.is_empty());
    assert!(r.mcp_servers.is_empty());
    assert_eq!(r.fidelity.analyzed, 0);
    assert_eq!(r.fidelity.excluded, 7);
    assert_eq!(r.fidelity.summary, json!({"total": 9}));
    assert!(r.fidelity.refused);
    let codex = &r.fidelity.excluded_by_source.sources["codex"];
    assert_eq!(codex.count, 3);
    assert!(codex.missing.contains("tool-call records"));
    assert_eq!(r.refused, Some(true));
    assert_eq!(r.refusal_reason.as_deref(), Some("too sparse"));
}

#[test]
fn empty_provider_lists_keep_standalone_settings_checks() {
    for provider in [None, Some(Vec::new()), Some(vec!["  ".to_owned()])] {
        let opts = HotspotsOptions {
            provider,
            ..Default::default()
        };
        assert!(uses_claude_settings(&[], &opts));
    }
    let scoped = HotspotsOptions {
        provider: Some(vec!["cursor".into()]),
        ..Default::default()
    };
    assert!(!uses_claude_settings(&[], &scoped));
}
