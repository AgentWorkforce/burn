//! Turn counts are model-request counts: a Codex task record counts each
//! request it made, every other turn counts one.

use super::summary::match_summary_relationships_to_turns;
use super::*;
use crate::analyze::pricing::load_builtin_pricing;
use crate::reader::{RelationshipSourceKind, Usage};
use tempfile::TempDir;

const CODEX: &str = "codex-s";
const CLAUDE: &str = "claude-s";

fn turn(
    source: SourceKind,
    session: &str,
    message: &str,
    model: &str,
    request_count: Option<u64>,
) -> TurnRecord {
    let input = 1000 + message.len() as u64;
    serde_json::from_value(serde_json::json!({
        "v": 1, "source": source, "sessionId": session, "messageId": message,
        "turnIndex": 0, "requestCount": request_count,
        "ts": format!("2026-04-23T00:00:0{}.000Z", message.len()),
        "model": model, "project": "/tmp/proj",
        "usage": {"input": input, "output": 50, "reasoning": 0, "cacheRead": 0,
                  "cacheCreate5m": 0, "cacheCreate1h": 0},
        "toolCalls": [{"id": format!("tu-{message}"), "name": "Read", "argsHash": message}],
    }))
    .unwrap()
}

/// Two Codex tasks of three and two requests, and one Claude turn: six
/// requests in three records.
fn turns() -> Vec<TurnRecord> {
    vec![
        turn(SourceKind::Codex, CODEX, "t1", "gpt-5.4", Some(3)),
        turn(SourceKind::Codex, CODEX, "t22", "gpt-5.4", Some(2)),
        turn(
            SourceKind::ClaudeCode,
            CLAUDE,
            "m333",
            "claude-sonnet-4-6",
            None,
        ),
    ]
}

fn handle() -> (TempDir, LedgerHandle) {
    let dir = tempfile::tempdir().unwrap();
    let mut handle = Ledger::open(LedgerOpenOptions::with_home(dir.path())).unwrap();
    handle.raw_mut().append_turns(&turns()).unwrap();
    (dir, handle)
}

fn grouped(handle: &LedgerHandle, opts: SummaryReportOptions) -> SummaryGroupedReport {
    match handle.summary_report(opts).unwrap() {
        SummaryReport::Grouped(grouped) => grouped,
        _ => panic!("expected a grouped report"),
    }
}

#[test]
fn summary_counts_requests() {
    let (_dir, handle) = handle();
    let s = handle.summary(SummaryOptions::default()).unwrap();
    assert_eq!(s.turn_count, 6);
    let by_tag = handle
        .summary(SummaryOptions {
            group_by_tag: Some("team".into()),
            ..SummaryOptions::default()
        })
        .unwrap()
        .by_tag
        .unwrap();
    assert_eq!(by_tag.iter().map(|r| r.turn_count).sum::<u64>(), 6);
    let tagged_cost: f64 = by_tag.iter().map(|r| r.cost).sum();
    assert!(s.total_cost > 0.0);
    assert!((tagged_cost - s.total_cost).abs() < 1e-9);
}

#[test]
fn grouped_reports_count_requests_per_row() {
    let (_dir, handle) = handle();
    let by_model = grouped(&handle, SummaryReportOptions::default());
    assert_eq!(by_model.turn_count, 6);
    let rows: Vec<(&str, u64)> = by_model
        .rows
        .iter()
        .map(|r| (r.label.as_str(), r.turns))
        .collect();
    assert_eq!(rows, [("gpt-5.4", 5), ("claude-sonnet-4-6", 1)]);

    let by_provider = grouped(
        &handle,
        SummaryReportOptions {
            mode: SummaryReportMode::Grouped { by_provider: true },
            ..SummaryReportOptions::default()
        },
    );
    assert_eq!(by_provider.rows.iter().map(|r| r.turns).sum::<u64>(), 6);

    let by_tag = grouped(
        &handle,
        SummaryReportOptions {
            group_by_tag: Some("team".into()),
            ..SummaryReportOptions::default()
        },
    );
    assert_eq!(by_tag.turn_count, 6);
    assert_eq!(by_tag.rows.iter().map(|r| r.turns).sum::<u64>(), 6);
}

#[test]
fn the_by_tool_report_counts_requests() {
    let (_dir, handle) = handle();
    let SummaryReport::ByTool(report) = handle
        .summary_report(SummaryReportOptions {
            mode: SummaryReportMode::ByTool,
            ..SummaryReportOptions::default()
        })
        .unwrap()
    else {
        panic!("expected the by-tool report");
    };
    assert_eq!(report.turn_count, 6);
}

#[test]
fn timeseries_buckets_count_requests() {
    let (_dir, handle) = handle();
    let series = handle
        .summary_timeseries(
            SummaryReportOptions {
                since: Some("2026-04-23T00:00:00Z".into()),
                until: Some("2026-04-23T00:00:30Z".into()),
                ..SummaryReportOptions::default()
            },
            60,
        )
        .unwrap();
    assert_eq!(series.buckets.len(), 1);
    assert_eq!(series.buckets[0].turn_count, 6);
}

#[test]
fn relationship_matches_count_requests() {
    let root = SessionRelationshipRecord {
        v: 1,
        source: RelationshipSourceKind::Codex,
        session_id: CODEX.into(),
        related_session_id: None,
        relationship_type: RelationshipType::Root,
        ts: None,
        source_session_id: None,
        source_version: None,
        parent_tool_use_id: None,
        agent_id: None,
        subagent_type: None,
        description: None,
    };
    let matches = match_summary_relationships_to_turns(
        std::slice::from_ref(&root),
        &turns(),
        &load_builtin_pricing(),
    );
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].turn_count, 5);

    let child = SessionRelationshipRecord {
        session_id: CLAUDE.into(),
        agent_id: Some(CLAUDE.into()),
        related_session_id: Some(CODEX.into()),
        relationship_type: RelationshipType::Subagent,
        subagent_type: Some("reviewer".into()),
        ..root.clone()
    };
    let (_dir, mut handle) = handle();
    handle
        .raw_mut()
        .append_relationships(&[root, child])
        .unwrap();
    for subagent in [false, true] {
        let SummaryReport::Relationship(report) = handle
            .summary_report(SummaryReportOptions {
                mode: SummaryReportMode::ByRelationship { subagent },
                ..Default::default()
            })
            .unwrap()
        else {
            panic!("expected relationship breakdown")
        };
        if subagent {
            assert_eq!(report.relationships.len(), 1);
            assert_eq!(report.subagent_types[0].subagent_type, "reviewer");
            assert_eq!(report.subagent_types[0].turns, 1);
        } else {
            assert_eq!(report.relationships.len(), 2);
            assert_eq!(
                report
                    .relationships
                    .iter()
                    .map(|r| r.turn_count)
                    .sum::<u64>(),
                6
            );
        }
    }
    let SummaryReport::SubagentTree(report) = handle
        .summary_report(SummaryReportOptions {
            session: Some(CODEX.into()),
            mode: SummaryReportMode::SubagentTree { session_id: None },
            ..Default::default()
        })
        .unwrap()
    else {
        panic!("expected subagent tree")
    };
    let root = report.root.unwrap();
    assert_eq!(root.self_tokens, 2105);
    // The four-byte message id m333 contributes 1,004 input and 50 output.
    assert_eq!(root.cumulative_tokens, 2105 + 1004 + 50);
}

#[test]
fn sessions_count_requests() {
    let (_dir, handle) = handle();
    let cost = handle
        .session_cost(SessionCostOptions {
            session: Some(CODEX.into()),
            ..SessionCostOptions::default()
        })
        .unwrap();
    assert_eq!(cost.turn_count, 5);
    let listed = handle
        .sessions_list(SessionsListOptions::default())
        .unwrap();
    let mut counts: Vec<(&str, u64)> = listed
        .sessions
        .iter()
        .map(|s| (s.session_id.as_str(), s.turn_count))
        .collect();
    counts.sort();
    assert_eq!(counts, [(CLAUDE, 1), (CODEX, 5)]);
}

#[test]
fn compare_analyzes_requests() {
    let (_dir, handle) = handle();
    let opts = || CompareOptions {
        models: vec!["gpt-5.4".into(), "claude-sonnet-4-6".into()],
        since: Some("2026-04-23T00:00:00Z".into()),
        ..CompareOptions::default()
    };
    assert_eq!(handle.compare(opts()).unwrap().analyzed_turns, 6);
    let series = handle.compare_timeseries(opts(), 30 * 86_400).unwrap();
    assert_eq!(
        series
            .buckets
            .iter()
            .map(|b| b.result.analyzed_turns)
            .sum::<u64>(),
        6
    );
}

#[test]
fn a_zero_request_task_adds_no_request() {
    let dir = tempfile::tempdir().unwrap();
    let mut handle = Ledger::open(LedgerOpenOptions::with_home(dir.path())).unwrap();
    let mut idle = turn(SourceKind::Codex, CODEX, "t1", "gpt-5.4", Some(0));
    idle.usage = Usage::default();
    idle.has_edits = Some(true);
    idle.retries = Some(2);
    idle.tool_calls[0].name = "Edit".into();
    handle.raw_mut().append_turns(&[idle]).unwrap();
    assert_eq!(
        handle
            .summary(SummaryOptions::default())
            .unwrap()
            .turn_count,
        0
    );
    let report = grouped(
        &handle,
        SummaryReportOptions {
            per: CountUnit::Turn,
            ..Default::default()
        },
    );
    assert_eq!((report.turn_count, report.turn_records), (0, 1));
    let comparison = handle
        .compare(CompareOptions {
            models: vec!["gpt-5.4".into(), "gpt-5".into()],
            per: CountUnit::Turn,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(comparison.analyzed_turns, 0);
    assert_eq!(comparison.totals["gpt-5.4"].turns, 0);
    let cell = comparison
        .cells
        .iter()
        .find(|c| c.model == "gpt-5.4")
        .unwrap();
    assert_eq!((cell.edit_turns, cell.median_retries), (1, Some(2.0)));
}

#[test]
fn a_zero_request_segment_cannot_claim_a_resumed_tasks_count_or_bucket() {
    use crate::reader::ActivityCategory;
    let dir = tempfile::tempdir().unwrap();
    let mut handle = Ledger::open(LedgerOpenOptions::with_home(dir.path())).unwrap();
    let mut idle = turn(SourceKind::Codex, CODEX, "t@1", "gpt-5", Some(0));
    idle.usage = Usage::default();
    idle.activity = Some(ActivityCategory::Exploration);
    idle.tool_calls[0].name = "Edit".into();
    idle.has_edits = Some(true);
    let mut active = turn(SourceKind::Codex, CODEX, "t", "gpt-5.4", Some(2));
    active.ts = "2026-04-24T00:00:00.000Z".into();
    active.activity = Some(ActivityCategory::Coding);
    active.has_edits = Some(true);
    active.tool_calls[0].name = "Bash".into();
    let mut retry = idle.tool_calls[0].clone();
    retry.id = "retry".into();
    active.tool_calls.push(retry);
    handle.raw_mut().append_turns(&[idle, active]).unwrap();
    let summary = grouped(
        &handle,
        SummaryReportOptions {
            per: CountUnit::Turn,
            ..Default::default()
        },
    );
    assert_eq!((summary.turn_count, summary.requests), (1, 2));
    assert_eq!(
        summary.rows.iter().find(|r| r.turns == 1).unwrap().label,
        "gpt-5.4"
    );
    let opts = || CompareOptions {
        models: vec!["gpt-5.4".into(), "gpt-5".into()],
        per: CountUnit::Turn,
        since: Some("2026-04-23T00:00:00Z".into()),
        ..Default::default()
    };
    let result = handle.compare(opts()).unwrap();
    assert_eq!(result.analyzed_turns, 1);
    assert_eq!(result.totals["gpt-5"].turns, 0);
    assert_eq!(result.totals["gpt-5.4"].turns, 1);
    assert_eq!(
        result.cells.iter().find(|c| c.turns == 1).unwrap().category,
        "coding"
    );
    let series = handle.compare_timeseries(opts(), 86_400).unwrap();
    assert_eq!(series.buckets[0].result.analyzed_turns, 0);
    let bucket = &series.buckets[1].result;
    assert_eq!(bucket.analyzed_turns, 1);
    assert_eq!(bucket.categories, ["coding"]);
    let cell = bucket.cells.iter().find(|c| c.turns == 1).unwrap();
    assert_eq!((cell.one_shot_turns, cell.median_retries), (0, Some(1.0)));
    assert_eq!(bucket.cells.iter().map(|c| c.edit_turns).sum::<u64>(), 1);
}

#[test]
fn codex_denominators_change_counts_and_unit_price_but_not_spend() {
    let (_dir, handle) = handle();
    let grouped_opts = |per| SummaryReportOptions {
        per,
        session: Some(CODEX.into()),
        include_quality: true,
        ..Default::default()
    };
    let requests = grouped(&handle, grouped_opts(CountUnit::Request));
    let tasks = grouped(&handle, grouped_opts(CountUnit::Turn));
    assert_eq!(requests.turn_count, 5);
    assert_eq!(tasks.turn_count, 2);
    assert_eq!(tasks.rows[0].turns, 2);
    assert_eq!(tasks.requests, 5);
    assert_eq!(tasks.turn_records, 2);
    assert_eq!(tasks.total_cost, requests.total_cost);
    assert_eq!(tasks.cost_per_request, Some(tasks.total_cost.total / 5.0));
    assert_eq!(tasks.cost_per_request, requests.cost_per_request);
    assert_eq!(tasks.quality, requests.quality);

    let opts = |per| CompareOptions {
        per,
        session: Some(CODEX.into()),
        models: vec!["gpt-5.4".into(), "claude-sonnet-4-6".into()],
        min_sample: Some(1),
        ..Default::default()
    };
    let per_turn = handle.compare(opts(CountUnit::Turn)).unwrap();
    let per_request = handle.compare(opts(CountUnit::Request)).unwrap();
    let first = |result: &CompareResult| {
        result
            .cells
            .iter()
            .find(|c| c.model == "gpt-5.4" && c.turns > 0)
            .unwrap()
            .cost_per_turn
            .unwrap()
    };
    assert_eq!(per_turn.analyzed_turns, 2);
    assert_eq!(per_request.analyzed_turns, 5);
    // The comparison API rounds unit rates to six decimal places.
    assert_eq!(
        first(&per_turn),
        format!("{:.6}", tasks.total_cost.total / 2.0)
            .parse::<f64>()
            .unwrap()
    );
    assert_eq!(
        first(&per_request),
        format!("{:.6}", tasks.total_cost.total / 5.0)
            .parse::<f64>()
            .unwrap()
    );
}

#[test]
fn project_rollup_uses_canonical_identity_then_path_and_counts_reasoning_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut handle = Ledger::open(LedgerOpenOptions::with_home(dir.path())).unwrap();
    let mut data = turns();
    data[0].project_key = Some("github.com/org/repo".into());
    data[1].project_key = data[0].project_key.clone();
    data[1].project = Some("/another/checkout".into());
    for t in &mut data {
        t.usage.reasoning = 25;
    }
    handle.raw_mut().append_turns(&data).unwrap();
    let report = grouped(
        &handle,
        SummaryReportOptions {
            mode: SummaryReportMode::ByProject,
            ..Default::default()
        },
    );
    let project = |key: &str| {
        report
            .rows
            .iter()
            .find(|r| r.label == key)
            .unwrap()
            .total_tokens
    };
    assert_eq!(report.rows.len(), 2);
    assert_eq!(project("github.com/org/repo"), 2105);
    assert_eq!(project("/tmp/proj"), 1079);
    let summary = handle
        .summary(SummaryOptions {
            group_by_tag: Some("team".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(summary.total_tokens, 3184);
    assert_eq!(summary.by_tag.unwrap()[0].tokens, 3184);
    assert_eq!(
        handle
            .session_cost(SessionCostOptions {
                session: Some(CODEX.into()),
                ..Default::default()
            })
            .unwrap()
            .total_tokens,
        2105
    );
    let listed = handle
        .sessions_list(SessionsListOptions::default())
        .unwrap();
    assert_eq!(
        listed
            .sessions
            .iter()
            .find(|s| s.session_id == CODEX)
            .unwrap()
            .total_tokens,
        2105
    );
    let series = handle
        .summary_timeseries(
            SummaryReportOptions {
                since: Some("2026-04-23T00:00:00Z".into()),
                until: Some("2026-04-23T00:00:30Z".into()),
                mode: SummaryReportMode::ByHarness,
                ..Default::default()
            },
            60,
        )
        .unwrap();
    let bucket = &series.buckets[0];
    assert_eq!(bucket.group_by, SummaryGroupBy::Harness);
    assert_eq!(bucket.total_tokens, 3184);
    assert_eq!(bucket.rows.len(), 2);
    assert_eq!(
        bucket
            .rows
            .iter()
            .find(|r| r.label == "codex")
            .unwrap()
            .total_tokens,
        2105
    );
    for patterns in [None, Some(vec!["context-output-ratio".into()])] {
        let HotspotsResult::Project { rows } = handle
            .hotspots(HotspotsOptions {
                group_by: Some(HotspotsGroupBy::Project),
                patterns: patterns.clone(),
                context_output_min_tokens: Some(0),
                context_output_ratio_threshold: Some(1.0),
                ..Default::default()
            })
            .unwrap()
        else {
            panic!("expected project groups")
        };
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].project, "github.com/org/repo");
        assert_eq!(rows[0].total_tokens, 2105);
        assert_eq!(rows[1].project, "/tmp/proj");
        match &rows[0].report {
            HotspotsResult::Findings { findings, .. } => {
                assert!(patterns.is_some());
                assert_eq!(findings.len(), 1);
                assert_eq!(findings[0].session_id, CODEX);
            }
            HotspotsResult::Attribution(_) => assert!(patterns.is_none()),
            _ => panic!("unexpected project report"),
        }
    }
}

#[test]
fn resumed_task_segments_count_once_across_summary_compare_and_buckets() {
    let (_dir, mut handle) = handle();
    let mut segments = [
        turn(SourceKind::Codex, CODEX, "t1@10", "gpt-5.4", Some(4)),
        turn(SourceKind::Codex, CODEX, "t1@200", "gpt-5.4", Some(5)),
    ];
    for t in &mut segments {
        t.activity = Some(crate::reader::ActivityCategory::Coding);
        t.has_edits = Some(true);
        t.retries = Some(0);
    }
    assert_eq!(handle.raw_mut().append_turns(&segments).unwrap(), 2);
    let opts = || SummaryReportOptions {
        per: CountUnit::Turn,
        session: Some(CODEX.into()),
        since: Some("2026-04-23T00:00:00Z".into()),
        until: Some("2026-04-23T00:00:08Z".into()),
        ..Default::default()
    };
    let report = grouped(&handle, opts());
    assert_eq!(
        (report.turn_count, report.requests, report.turn_records),
        (2, 14, 4)
    );
    assert_eq!(report.rows[0].turns, 2);
    let series = handle.summary_timeseries(opts(), 1).unwrap();
    assert_eq!(series.buckets.iter().map(|b| b.turn_count).sum::<u64>(), 2);
    let compare = || CompareOptions {
        per: CountUnit::Turn,
        session: Some(CODEX.into()),
        min_sample: Some(1),
        models: vec!["gpt-5.4".into(), "claude-sonnet-4-6".into()],
        since: Some("2026-04-23T00:00:00Z".into()),
        ..Default::default()
    };
    let result = handle.compare(compare()).unwrap();
    assert_eq!(result.analyzed_turns, 2);
    let cell = result.cells.iter().find(|c| c.turns > 0).unwrap();
    assert_eq!(result.cells.iter().filter(|c| !c.no_data).count(), 1);
    assert_eq!((cell.edit_turns, cell.one_shot_turns), (1, 1));
    assert!((cell.cost_per_turn.unwrap() - report.total_cost.total / 2.0).abs() < 0.000001);
    let buckets = handle.compare_timeseries(compare(), 30 * 86_400).unwrap();
    assert_eq!(
        buckets
            .buckets
            .iter()
            .map(|b| b.result.analyzed_turns)
            .sum::<u64>(),
        2
    );
    // A window or a session boundary resets the task identity.
    let mut separate = segments;
    separate[1].session_id = "different-session".into();
    CountUnit::Turn.apply(separate.iter_mut());
    assert_eq!(TurnRecord::total_requests(&separate), 2);
}

#[test]
fn non_grouped_reports_reject_a_task_denominator() {
    let (_dir, handle) = handle();
    for mode in [
        SummaryReportMode::ByTool,
        SummaryReportMode::BySubagentType,
        SummaryReportMode::ByRelationship { subagent: false },
        SummaryReportMode::SubagentTree {
            session_id: Some(CODEX.into()),
        },
    ] {
        let err = handle
            .summary_report(SummaryReportOptions {
                mode,
                per: CountUnit::Turn,
                ..Default::default()
            })
            .unwrap_err();
        assert!(err
            .to_string()
            .contains("per turn requires a grouped summary"));
    }
}

#[test]
fn resumed_task_outcomes_stay_together_but_each_model_keeps_its_tariff() {
    use crate::reader::ActivityCategory;
    let dir = tempfile::tempdir().unwrap();
    let mut handle = Ledger::open(LedgerOpenOptions::with_home(dir.path())).unwrap();
    let mut start = turn(SourceKind::Codex, CODEX, "t@1", "gpt-5.4", Some(1));
    start.activity = Some(ActivityCategory::Exploration);
    start.has_edits = Some(true);
    let mut resume = turn(SourceKind::Codex, CODEX, "t@20", "gpt-5.4", Some(3));
    resume.ts = "2026-04-24T00:00:00.000Z".into();
    resume.activity = Some(ActivityCategory::Coding);
    resume.has_edits = Some(true);
    resume.retries = Some(2);
    let mut finish = turn(SourceKind::Codex, CODEX, "t", "gpt-5", Some(1));
    finish.ts = "2026-04-24T00:00:01.000Z".into();
    finish.activity = Some(ActivityCategory::Review);
    handle
        .raw_mut()
        .append_turns(&[start, resume, finish])
        .unwrap();
    let opts = |per| CompareOptions {
        per,
        models: vec!["gpt-5.4".into(), "gpt-5".into()],
        since: Some("2026-04-23T00:00:00Z".into()),
        min_sample: Some(2),
        ..Default::default()
    };
    let requests = handle.compare(opts(CountUnit::Request)).unwrap();
    let tasks = handle.compare(opts(CountUnit::Turn)).unwrap();
    assert_eq!(requests.analyzed_turns, 5);
    assert_eq!(tasks.analyzed_turns, 1);
    assert_eq!(tasks.categories, ["exploration"]);
    for cell in &tasks.cells {
        assert_eq!(cell.turns, 1);
        assert_eq!(
            tasks.totals[&cell.model].total_cost,
            requests.totals[&cell.model].total_cost
        );
        assert!((cell.total_cost - requests.totals[&cell.model].total_cost).abs() < 0.000001);
        assert_eq!(cell.cost_per_turn, Some(cell.total_cost));
        assert_eq!(cell.insufficient_sample, cell.model == "gpt-5");
    }
    let edits = tasks.cells.iter().find(|c| c.model == "gpt-5.4").unwrap();
    assert_eq!(
        (edits.edit_turns, edits.one_shot_turns, edits.median_retries),
        (1, 0, Some(2.0))
    );
    let series = handle
        .compare_timeseries(opts(CountUnit::Turn), 86_400)
        .unwrap();
    assert_eq!(series.buckets[0].result.analyzed_turns, 1);
    assert_eq!(series.buckets[0].result.categories, tasks.categories);
    for cell in &series.buckets[0].result.cells {
        assert!(
            (cell.cost_per_turn.unwrap() - tasks.totals[&cell.model].total_cost).abs() < 0.000001
        );
    }
    assert_eq!(series.buckets[1].result.analyzed_turns, 0);
}

#[test]
fn edit_retry_spanning_a_settlement_is_not_a_one_shot() {
    let dir = tempfile::tempdir().unwrap();
    let mut ledger = Ledger::open(LedgerOpenOptions::with_home(dir.path())).unwrap();
    let mut open = turn(SourceKind::Codex, CODEX, "t@1", "gpt-5.4", Some(1));
    open.has_edits = Some(true);
    open.tool_calls[0].name = "Edit".into();
    let mut resumed = turn(SourceKind::Codex, CODEX, "t", "gpt-5.4", Some(2));
    resumed.has_edits = Some(true);
    resumed.tool_calls[0].name = "Bash".into();
    let mut next_edit = open.tool_calls[0].clone();
    next_edit.id = "second-edit".into();
    resumed.tool_calls.push(next_edit);
    ledger.raw_mut().append_turns(&[open, resumed]).unwrap();
    let report = ledger
        .compare(CompareOptions {
            models: vec!["gpt-5.4".into(), "gpt-5".into()],
            per: CountUnit::Turn,
            min_sample: Some(1),
            ..Default::default()
        })
        .unwrap();
    let cell = report.cells.iter().find(|c| !c.no_data).unwrap();
    assert_eq!(
        (
            cell.turns,
            cell.edit_turns,
            cell.one_shot_turns,
            cell.median_retries
        ),
        (1, 1, 0, Some(1.0))
    );
}

#[test]
fn a_different_model_can_run_the_check_between_edits() {
    let dir = tempfile::tempdir().unwrap();
    let mut ledger = Ledger::open(LedgerOpenOptions::with_home(dir.path())).unwrap();
    let mut segments = [
        turn(SourceKind::Codex, CODEX, "t@1", "gpt-5.4", Some(1)),
        turn(SourceKind::Codex, CODEX, "t@2", "gpt-5", Some(1)),
        turn(SourceKind::Codex, CODEX, "t", "gpt-5.4", Some(2)),
    ];
    for (index, t) in segments.iter_mut().enumerate() {
        t.ts = format!("2026-04-23T00:00:0{index}.000Z");
        t.tool_calls[0].name = if index == 1 { "Bash" } else { "Edit" }.into();
        t.has_edits = Some(index != 1);
        t.retries = Some(0);
    }
    assert_eq!(ledger.raw_mut().append_turns(&segments).unwrap(), 3);
    let opts = |per| CompareOptions {
        models: vec!["gpt-5.4".into(), "gpt-5".into()],
        per,
        min_sample: Some(1),
        ..Default::default()
    };
    let requests = ledger.compare(opts(CountUnit::Request)).unwrap();
    let tasks = ledger.compare(opts(CountUnit::Turn)).unwrap();
    assert_eq!((requests.analyzed_turns, tasks.analyzed_turns), (4, 1));
    for cell in &tasks.cells {
        assert_eq!(cell.turns, 1);
        assert_eq!(
            tasks.totals[&cell.model].total_cost,
            requests.totals[&cell.model].total_cost
        );
        let outcome = (cell.edit_turns, cell.one_shot_turns, cell.median_retries);
        if cell.model == "gpt-5.4" {
            assert_eq!(outcome, (1, 0, Some(1.0)));
        } else {
            assert_eq!(outcome, (0, 0, None));
        }
    }
}

#[test]
fn resumed_unpriced_segments_warn_in_each_bucket_without_counting_new_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let mut handle = Ledger::open(LedgerOpenOptions::with_home(dir.path())).unwrap();
    let start = turn(SourceKind::Codex, CODEX, "t@1", "gpt-5.4", Some(2));
    let mut data = vec![start];
    for (id, day, requests) in [("t@20", 24, 3), ("t@30", 24, 2), ("t", 25, 1)] {
        let mut t = turn(
            SourceKind::Codex,
            CODEX,
            id,
            "unpriced-resume",
            Some(requests),
        );
        t.ts = format!("2026-04-{day}T00:00:00.000Z");
        data.push(t);
    }
    handle.raw_mut().append_turns(&data).unwrap();
    let opts = |per| SummaryReportOptions {
        per,
        since: Some("2026-04-23T00:00:00Z".into()),
        until: Some("2026-04-25T00:00:01Z".into()),
        ..Default::default()
    };
    let series = |per| {
        handle
            .summary_timeseries(opts(per), 86_400)
            .unwrap()
            .buckets
            .iter()
            .map(|b| (b.turn_count, b.unpriced_turns))
            .collect::<Vec<_>>()
    };
    assert_eq!(series(CountUnit::Request), [(2, 0), (5, 5), (1, 1)]);
    assert_eq!(series(CountUnit::Turn), [(1, 0), (0, 1), (0, 1)]);
    let report = grouped(&handle, opts(CountUnit::Turn));
    assert_eq!((report.turn_count, report.unpriced_turns), (1, 1));
    assert_eq!(report.unpriced_models, ["unpriced-resume"]);
    assert_eq!(report.cost_per_request, None);
}

#[test]
fn idle_codex_rows_do_not_hide_the_price_of_actual_requests() {
    let dir = tempfile::tempdir().unwrap();
    let mut handle = Ledger::open(LedgerOpenOptions::with_home(dir.path())).unwrap();
    let mut idle = turn(SourceKind::Codex, CODEX, "idle", "unknown-idle", Some(0));
    idle.usage = Usage::default();
    let paid = turn(SourceKind::Codex, CODEX, "paid", "gpt-5.4", Some(1));
    handle.raw_mut().append_turns(&[idle, paid]).unwrap();
    for per in [CountUnit::Turn, CountUnit::Request] {
        let report = grouped(
            &handle,
            SummaryReportOptions {
                per,
                ..Default::default()
            },
        );
        assert_eq!(report.turn_count, 1);
        assert_eq!(report.unpriced_turns, 0);
        assert!(report.unpriced_models.is_empty());
        assert!(report.total_cost.total > 0.0);
        assert_eq!(report.cost_per_request, Some(report.total_cost.total));
    }
}

fn tiered_task(count: u64, usage: Usage) -> TurnRecord {
    let mut task = turn(SourceKind::Codex, CODEX, "task", "gpt-5.4", Some(count));
    task.usage = usage;
    task.reasoning = Some(crate::ReasoningConfig {
        effort: Some("high".into()),
        summary: None,
    });
    task
}

fn request(task: &TurnRecord, id: &str, usage: Usage) -> crate::Inference {
    let mut row =
        crate::build_inferences(std::slice::from_ref(task), &Default::default()).remove(0);
    row.request_id = id.to_owned();
    row.usage = usage;
    // Requests can end outside the reporting window of their parent task.
    row.start_ts = "2026-04-23T01:01:00Z".into();
    row
}

fn reopened(task: &TurnRecord, requests: &[crate::Inference]) -> (TempDir, LedgerHandle) {
    let dir = tempfile::tempdir().unwrap();
    let options = || LedgerOpenOptions::with_home(dir.path());
    let mut handle = Ledger::open(options()).unwrap();
    handle
        .raw_mut()
        .append_turns(std::slice::from_ref(task))
        .unwrap();
    handle.raw_mut().append_inferences(requests).unwrap();
    drop(handle);
    let handle = Ledger::open(options()).unwrap();
    (dir, handle)
}

#[test]
fn codex_tiers_charge_four_short_requests_at_base_rates() {
    let task = tiered_task(
        4,
        Usage {
            input: 400_000,
            ..Default::default()
        },
    );
    let rows = ["a", "b", "c", "d"].map(|id| {
        request(
            &task,
            id,
            Usage {
                input: 100_000,
                ..Default::default()
            },
        )
    });
    let (_dir, handle) = reopened(&task, &rows);
    let summary = handle.summary(Default::default()).unwrap();
    assert_eq!((summary.turn_count, summary.total_cost), (4, 1.0));
    let cost = handle
        .session_cost(SessionCostOptions {
            session: Some(CODEX.into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(cost.total_usd, 1.0);
    let sessions = handle.sessions_list(Default::default()).unwrap();
    assert_eq!(sessions.sessions[0].total_cost_usd, 1.0);
    let report = handle.hotspots(Default::default()).unwrap();
    let HotspotsResult::Attribution(report) = report else {
        panic!("expected attribution")
    };
    assert_eq!(report.grand_total, 1.0);
}

#[test]
fn codex_tiers_price_cached_input_and_reasoning_at_each_requests_rate() {
    let usage = |input, output, reasoning| Usage {
        input,
        cache_read: input,
        output,
        reasoning,
        ..Default::default()
    };
    let task = tiered_task(2, usage(250_000, 3_000, 500));
    let rows = [
        request(&task, "a", usage(100_000, 1_000, 100)),
        request(&task, "b", usage(150_000, 2_000, 400)),
    ];
    let (_dir, handle) = reopened(&task, &rows);
    // 200k context costs $0.29 and 300k context costs $0.87.
    for per in [CountUnit::Request, CountUnit::Turn] {
        let opts = || SummaryReportOptions {
            per,
            since: Some("2026-04-23T00:00:00Z".into()),
            until: Some("2026-04-23T00:00:30Z".into()),
            ..Default::default()
        };
        let report = grouped(&handle, opts());
        assert!((report.total_cost.input - 1.0).abs() < 1e-9);
        assert!((report.total_cost.cache_read - 0.1).abs() < 1e-9);
        assert!((report.total_cost.output - 0.06).abs() < 1e-9);
        assert_eq!(report.total_cost.reasoning, 0.0);
        assert!((report.reasoning_efforts[0].reasoning_cost_usd.unwrap() - 0.0105).abs() < 1e-9);
        let series = handle.summary_timeseries(opts(), 60).unwrap();
        assert!((series.buckets[0].total_cost.total - 1.16).abs() < 1e-9);
        let cmp = handle
            .compare(CompareOptions {
                models: vec!["gpt-5.4".into(), "gpt-5".into()],
                per,
                ..Default::default()
            })
            .unwrap();
        assert!((cmp.totals["gpt-5.4"].total_cost - 1.16).abs() < 1e-9);
    }
}

#[test]
fn codex_tiers_skip_session_totals_and_reject_foreign_request_rows() {
    use crate::reader::{Coverage, Fidelity, UsageGranularity};
    let input = |input| Usage {
        input,
        ..Default::default()
    };
    let mut pricing = load_builtin_pricing();
    let mut task = tiered_task(2, input(400_000));
    task.fidelity = Some(Fidelity::new(
        UsageGranularity::PerSessionAggregate,
        Coverage::EMPTY,
    ));
    assert!(!pricing.needs_requests(&task));
    task.fidelity = Some(Fidelity::new(UsageGranularity::PerTurn, Coverage::EMPTY));
    assert!(pricing.needs_requests(&task));
    let large = request(&task, "a", input(300_000));
    let small = request(&task, "b", input(100_000));
    let mut other_source = small.clone();
    other_source.source = SourceKind::ClaudeCode;
    let mut other_session = small.clone();
    other_session.session_id.push_str("-other");
    let mut other_task = small.clone();
    other_task.turn_id.push_str("-other");
    for foreign in [other_source, other_session, other_task] {
        pricing.price_task(&task, [&large, &foreign]);
        assert_eq!(pricing.codex_bill(&task).unwrap().cost.total, 1.0);
    }
    pricing.price_task(&task, [&large, &small]);
    assert_eq!(pricing.codex_bill(&task).unwrap().cost.total, 1.75);
}

#[test]
fn codex_tiers_require_correlated_request_evidence_for_a_multi_request_task() {
    let input = |input| Usage {
        input,
        ..Default::default()
    };
    let task = tiered_task(2, input(400_000));
    let large = request(&task, "a", input(300_000));
    let small = request(&task, "b", input(100_000));
    let mut wrong_model = small.clone();
    wrong_model.model = "gpt-5".into();
    let mut wrong_session = small.clone();
    wrong_session.session_id = "unrelated".into();
    for rows in [
        vec![],
        vec![request(&task, "a", input(400_000))],
        vec![large.clone(), request(&task, "b", input(90_000))],
        vec![large.clone(), request(&task, "b", input(110_000))],
        vec![large.clone(), wrong_model],
        vec![large.clone(), wrong_session],
    ] {
        let (_dir, handle) = reopened(&task, &rows);
        let report = grouped(
            &handle,
            SummaryReportOptions {
                per: CountUnit::Turn,
                ..Default::default()
            },
        );
        assert_eq!(report.total_cost.total, 1.0);
    }
    let (_dir, handle) = reopened(&task, &[large, small]);
    assert_eq!(handle.summary(Default::default()).unwrap().total_cost, 1.75);
    let (_dir, handle) = reopened(&tiered_task(1, input(400_000)), &[]);
    assert_eq!(handle.summary(Default::default()).unwrap().total_cost, 2.0);
}
