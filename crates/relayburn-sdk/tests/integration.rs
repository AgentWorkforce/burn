//! End-to-end test for the SDK verbs.
//!
//! Opens a fixture ledger in a `TempDir`, appends a small set of records
//! (one turn, one content blob with a known FTS token, one stamp), and
//! checks the seeded data through both ledger methods and free functions.

// Seal this test process away from the user's real stores before any test runs.
use relayburn_test_seal as _;

use std::path::Path;

use tempfile::TempDir;

use relayburn_sdk::{
    compare, export_ledger, export_stamps, hotspots, ingest, overhead, overhead_trim, search,
    session_cost, summary, summary_report, CompareOptions, ContentKind, ContentRecord, ContentRole,
    Enrichment, ExportLedgerOptions, ExportStampsOptions, HistoryStoreOptions, HotspotsOptions,
    HotspotsResult, IngestOptions, Ledger, LedgerOpenOptions, OverheadOptions, OverheadTrimOptions,
    SearchQueryOptions, SessionCostOptions, SourceKind, Stamp, StampSelector, SummaryOptions,
    SummaryReport, SummaryReportOptions, ToolCall, TurnRecord, Usage,
};

const SESSION_ID: &str = "ses_integration_001";
const FTS_TOKEN: &str = "burnsearchneedle";

fn make_turn(model: &str) -> TurnRecord {
    TurnRecord {
        v: 1,
        source: SourceKind::ClaudeCode,
        session_id: SESSION_ID.into(),
        session_path: None,
        message_id: "msg_1".into(),
        turn_index: 0,
        request_count: None,
        ts: "2026-04-23T00:00:00.000Z".into(),
        model: model.into(),
        project: None,
        project_key: None,
        usage: Usage {
            input: 100,
            output: 50,
            reasoning: 0,
            cache_read: 0,
            cache_create_5m: 0,
            cache_create_1h: 0,
        },
        tool_calls: vec![ToolCall {
            id: "toolu_1".into(),
            name: "Read".into(),
            target: None,
            args_hash: "abc123".into(),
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

fn make_content() -> ContentRecord {
    ContentRecord {
        v: 1,
        source: SourceKind::ClaudeCode,
        session_id: SESSION_ID.into(),
        message_id: "msg_1".into(),
        ts: "2026-04-23T00:00:00.000Z".into(),
        role: ContentRole::Assistant,
        kind: ContentKind::Text,
        text: Some(format!("hello world {FTS_TOKEN}")),
        tool_use: None,
        tool_result: None,
    }
}

fn make_stamp() -> Stamp {
    let mut enrichment = Enrichment::new();
    enrichment.insert("role".into(), "integration-test".into());
    Stamp::new(
        "2026-04-23T00:00:00.000Z",
        StampSelector {
            session_id: Some(SESSION_ID.into()),
            ..Default::default()
        },
        enrichment,
    )
    .expect("stamp")
}

fn populate(home: &Path) {
    let mut handle = Ledger::open(LedgerOpenOptions::with_home(home)).expect("open");
    let raw = handle.raw_mut();
    raw.append_turns(&[make_turn("claude-sonnet-4-6")])
        .expect("append turn");
    raw.append_content(&[make_content()])
        .expect("append content");
    raw.append_stamp(&make_stamp()).expect("append stamp");
}

#[test]
fn sdk_verbs_round_trip_against_a_fixture_ledger() {
    let home = TempDir::new().expect("home tmp");
    populate(home.path());

    let handle = Ledger::open(LedgerOpenOptions::with_home(home.path())).expect("open");

    // summary — handle + free
    let s = handle
        .summary(SummaryOptions::default())
        .expect("handle summary");
    assert_eq!(s.turn_count, 1);
    assert_eq!(s.by_model.len(), 1);
    assert_eq!(s.by_model[0].model, "claude-sonnet-4-6");
    assert_eq!(s.total_tokens, 150);
    let s2 = summary(SummaryOptions {
        ledger_home: Some(home.path().to_path_buf()),
        ..Default::default()
    })
    .expect("free summary");
    assert_eq!(s2.total_tokens, s.total_tokens);
    assert_eq!(s2.turn_count, s.turn_count);
    let sr = handle
        .summary_report(SummaryReportOptions::default())
        .expect("handle summary_report");
    let sr2 = summary_report(SummaryReportOptions {
        ledger_home: Some(home.path().to_path_buf()),
        ..Default::default()
    })
    .expect("free summary_report");
    for report in [sr, sr2] {
        let SummaryReport::Grouped(grouped) = report else {
            panic!("expected a grouped report");
        };
        assert_eq!(grouped.turn_count, 1);
        assert_eq!(grouped.rows.len(), 1);
        assert_eq!(grouped.rows[0].total_tokens, 150);
    }
    let tagged = handle
        .summary(SummaryOptions {
            tags: Some(Enrichment::from([(
                "role".to_string(),
                "integration-test".to_string(),
            )])),
            group_by_tag: Some("role".to_string()),
            ..Default::default()
        })
        .expect("tagged summary");
    assert_eq!(tagged.turn_count, 1);
    let by_tag = tagged.by_tag.expect("byTag rows");
    assert_eq!(by_tag.len(), 1);
    assert_eq!(by_tag[0].tag, "role");
    assert_eq!(by_tag[0].value.as_deref(), Some("integration-test"));
    assert_eq!(by_tag[0].turn_count, 1);
    let tagged_report = handle
        .summary_report(SummaryReportOptions {
            tags: Some(Enrichment::from([(
                "role".to_string(),
                "integration-test".to_string(),
            )])),
            group_by_tag: Some("role".to_string()),
            ..Default::default()
        })
        .expect("tagged summary_report");
    let SummaryReport::Grouped(tagged_report) = tagged_report else {
        panic!("expected grouped tagged summary report");
    };
    assert_eq!(tagged_report.group_by, relayburn_sdk::SummaryGroupBy::Tag);
    assert_eq!(tagged_report.tag_key.as_deref(), Some("role"));
    assert_eq!(
        tagged_report.tag_values,
        vec![Some("integration-test".into())]
    );
    assert_eq!(tagged_report.rows.len(), 1);
    assert_eq!(tagged_report.rows[0].turns, 1);

    // session_cost — handle + free
    let sc = handle
        .session_cost(SessionCostOptions {
            session: Some(SESSION_ID.into()),
            ..Default::default()
        })
        .expect("handle session_cost");
    assert_eq!(sc.session_id.as_deref(), Some(SESSION_ID));
    assert_eq!(sc.turn_count, 1);
    let sc2 = session_cost(SessionCostOptions {
        session: Some(SESSION_ID.into()),
        ledger_home: Some(home.path().to_path_buf()),
    })
    .expect("free session_cost");
    assert_eq!(sc2.session_id, sc.session_id);
    assert_eq!(sc2.turn_count, sc.turn_count);
    assert_eq!(sc2.total_tokens, 150);

    // Put one instruction file inside the project. Ancestor files may also
    // be discovered, so only assert on the file this test controls.
    let project = TempDir::new().expect("project tmp");
    let root = project.path().canonicalize().unwrap();
    let instructions = root.join("CLAUDE.md");
    std::fs::write(&instructions, "# Project\nRun the tests.\n").unwrap();
    let options = OverheadOptions {
        project: Some(root.clone()),
        harness_home: Some(root.join("empty-home")),
        ..Default::default()
    };
    let oh = handle.overhead(options.clone()).expect("handle overhead");
    let oh2 = overhead(OverheadOptions {
        ledger_home: Some(home.path().to_path_buf()),
        ..options
    })
    .expect("free overhead");
    for report in [oh, oh2] {
        assert_eq!(report.grand_total, 0.0);
        assert!(report
            .files
            .iter()
            .any(|file| Path::new(&file.path) == instructions));
    }

    let trim_options = OverheadTrimOptions {
        project: Some(root.clone()),
        harness_home: Some(root.join("empty-home")),
        ..Default::default()
    };
    let trim = handle
        .overhead_trim(trim_options.clone())
        .expect("handle overhead_trim");
    let trim2 = overhead_trim(OverheadTrimOptions {
        ledger_home: Some(home.path().to_path_buf()),
        ..trim_options
    })
    .expect("free overhead_trim");
    for report in [trim, trim2] {
        let recommendation = report
            .recommendations
            .iter()
            .find(|r| r.file == "CLAUDE.md")
            .expect("recommendation for the project file");
        assert_eq!(recommendation.section.heading, "# Project");
        assert_eq!(recommendation.projected_savings.across_window_usd, 0.0);
    }

    // Legacy turns with no fidelity metadata remain eligible for attribution.
    let h = handle
        .hotspots(HotspotsOptions::default())
        .expect("handle hotspots");
    let h2 = hotspots(HotspotsOptions {
        ledger_home: Some(home.path().to_path_buf()),
        ..Default::default()
    })
    .expect("free hotspots");
    for result in [h, h2] {
        let HotspotsResult::Attribution(report) = result else {
            panic!("expected attribution");
        };
        assert_eq!(report.refused, None);
        assert_eq!(report.turns_analyzed, 1);
        assert_eq!(report.sessions[0].session_id, SESSION_ID);
    }

    // compare — handle + free. The fixture has one populated model and
    // one explicitly requested absent model.
    let cmp = handle
        .compare(CompareOptions {
            models: vec!["claude-sonnet-4-6".into(), "claude-haiku-4-5".into()],
            min_fidelity: Some(relayburn_sdk::FidelityClass::Partial),
            ..Default::default()
        })
        .expect("handle compare");
    assert_eq!(cmp.analyzed_turns, 1);
    assert!(cmp.models.contains(&"claude-sonnet-4-6".to_string()));
    let cmp2 = compare(CompareOptions {
        models: vec!["claude-sonnet-4-6".into(), "claude-haiku-4-5".into()],
        ledger_home: Some(home.path().to_path_buf()),
        min_fidelity: Some(relayburn_sdk::FidelityClass::Partial),
        ..Default::default()
    })
    .expect("free compare");
    assert_eq!(cmp2.analyzed_turns, 1);

    // search — handle + free. The content body contains the unique
    // token, so an FTS query must find at least one hit.
    let sr = handle
        .search(SearchQueryOptions::new(FTS_TOKEN))
        .expect("handle search");
    assert_eq!(sr.hits.len(), 1);
    assert_eq!(sr.hits[0].message_id, "msg_1");
    assert_eq!(sr.hits[0].session_id, SESSION_ID);
    let sr2 = search(SearchQueryOptions {
        query: FTS_TOKEN.into(),
        ledger_home: Some(home.path().to_path_buf()),
        ..Default::default()
    })
    .expect("free search");
    assert_eq!(sr2.hits, sr.hits);

    // Both export paths must return the same records.
    let ledger_rows: Vec<_> = handle
        .export_ledger(ExportLedgerOptions::default())
        .expect("handle export_ledger")
        .collect();
    let turns: Vec<_> = ledger_rows
        .iter()
        .filter(|row| row["kind"] == "turn")
        .collect();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0]["record"]["messageId"], "msg_1");
    assert_eq!(turns[0]["record"]["sessionId"], SESSION_ID);
    let ledger_rows2: Vec<_> = export_ledger(ExportLedgerOptions {
        ledger_home: Some(home.path().to_path_buf()),
    })
    .expect("free export_ledger")
    .collect();
    assert_eq!(ledger_rows2, ledger_rows);

    // export_stamps — handle + free. The seeded stamp must round-trip.
    let stamp_rows: Vec<_> = handle
        .export_stamps(ExportStampsOptions::default())
        .expect("handle export_stamps")
        .collect();
    assert_eq!(stamp_rows.len(), 1);
    assert_eq!(stamp_rows[0]["kind"], "stamp");
    assert_eq!(stamp_rows[0]["selector"]["sessionId"], SESSION_ID);
    assert_eq!(stamp_rows[0]["enrichment"]["role"], "integration-test");
    let stamp_rows2: Vec<_> = export_stamps(ExportStampsOptions {
        ledger_home: Some(home.path().to_path_buf()),
    })
    .expect("free export_stamps")
    .collect();
    assert_eq!(stamp_rows2, stamp_rows);
}

#[test]
fn ingest_with_empty_history_returns_zero_report_via_handle_and_free_fn() {
    // ingest — handle + free. Both forms bootstrap a relayhistory store
    // under an empty provider home and return an all-zero report without
    // scanning the developer's HOME.
    let home = TempDir::new().expect("home tmp");
    let providers = TempDir::new().expect("provider home tmp");
    let store = || HistoryStoreOptions {
        db_path: Some(providers.path().join("ai-history.db")),
        home: Some(providers.path().to_path_buf()),
    };

    let mut handle = Ledger::open(LedgerOpenOptions::with_home(home.path())).expect("open");
    let report = handle
        .ingest(IngestOptions {
            ledger_home: Some(home.path().to_path_buf()),
            store: store(),
            ..Default::default()
        })
        .expect("handle ingest");
    assert_eq!(report.scanned_sessions, 0);
    assert_eq!(report.appended_turns, 0);
    assert!(providers.path().join("ai-history.db").exists());

    let report2 = ingest(IngestOptions {
        ledger_home: Some(home.path().to_path_buf()),
        store: store(),
        ..Default::default()
    })
    .expect("free ingest");
    assert_eq!(report2.scanned_sessions, 0);
    assert_eq!(report2.appended_turns, 0);
}
