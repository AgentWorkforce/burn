//! End-to-end checks of the built CLI, including its output and exit codes.

// Seal this test process away from the user's real stores before any test runs.
use relayburn_test_seal as _;

use assert_cmd::Command;
use predicates::prelude::*;

const SUBCOMMANDS: &[&str] = &[
    "measure",
    "analyze",
    "summary",
    "hotspots",
    "overhead",
    "compare",
    "state",
    "sessions",
    "search",
    "stamps",
    "flow",
    "ingest",
    "mcp-server",
    "update",
];

#[test]
fn measure_emits_one_cloud_ready_session_document() {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/codex/simple-turn.jsonl");
    let output = burn()
        .args([
            "--json",
            "measure",
            "--harness",
            "codex",
            "--input",
            fixture.to_str().expect("fixture path"),
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let report: serde_json::Value = serde_json::from_slice(&output).expect("measure JSON");
    assert_eq!(report["schema"], "burn.session-metrics.v1");
    assert_eq!(report["sessionId"], "sess_simple_1");
    assert_eq!(report["turnCount"], 1);
    assert_eq!(report["usage"]["inputTokens"], 600);
    assert_eq!(report["models"][0]["provider"], "openai");
}

#[test]
fn analyze_resolves_a_session_id_through_a_sealed_store() {
    let home = tempfile::tempdir().expect("home");
    let project = home.path().join(".claude/projects/-tmp-project");
    std::fs::create_dir_all(&project).expect("claude project dir");
    std::fs::copy(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/claude/retry-loop.jsonl"),
        project.join("retry-loop.jsonl"),
    )
    .expect("stage fixture");
    let output = burn()
        .args(["--json", "analyze", "claude", "retry-session", "--home"])
        .arg(home.path())
        .arg("--store-db")
        .arg(home.path().join("ai-history.db"))
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let analysis: serde_json::Value = serde_json::from_slice(&output).expect("analysis JSON");
    assert_eq!(analysis["schema"], "burn.session-analysis.v1");
    assert_eq!(analysis["session"]["sessionId"], "retry-session");
    assert_eq!(analysis["findings"][0]["code"], "retry-loop");
    assert_eq!(analysis["skippedChecks"], serde_json::json!([]));
}

#[test]
fn analyze_without_a_session_is_a_usage_error() {
    burn().arg("analyze").assert().failure();
    burn()
        .args(["analyze", "codex"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("SESSION_ID"));
}

fn burn() -> Command {
    Command::cargo_bin("burn").expect("`burn` binary must build for the smoke test")
}

fn burn_without_stale_threshold_env() -> Command {
    let mut command = burn();
    command.env_remove("RELAYBURN_STALE_AFTER_HOURS");
    command
}

fn seed_one_turn(home: &std::path::Path) {
    let mut handle = relayburn_sdk::Ledger::open(relayburn_sdk::LedgerOpenOptions::with_home(home))
        .expect("open test ledger");
    let turn: relayburn_sdk::TurnRecord = serde_json::from_value(serde_json::json!({
        "v": 1,
        "source": "codex",
        "sessionId": "stale-session",
        "messageId": "stale-message",
        "turnIndex": 0,
        "ts": "2026-01-01T00:00:00.000Z",
        "model": "gpt-5.2-codex",
        "usage": {"input": 1, "output": 1, "reasoning": 0, "cacheRead": 0, "cacheCreate5m": 0, "cacheCreate1h": 0},
        "toolCalls": []
    }))
    .expect("deserialize test turn");
    handle.raw_mut().append_turns(&[turn]).expect("seed turn");
}

#[test]
fn stale_warning_is_uniform_across_requested_read_surface() {
    let home = tempfile::TempDir::new().expect("tmp RELAYBURN_HOME");
    seed_one_turn(home.path());
    std::fs::write(
        home.path().join("config.json"),
        r#"{"staleness":{"thresholdHours":0}}"#,
    )
    .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(2));

    for args in [
        vec!["summary"],
        vec!["hotspots"],
        vec!["hotspots", "--findings"],
        vec!["sessions", "list", "--since", "12m"],
    ] {
        burn_without_stale_threshold_env()
            .args(["--ledger-path", home.path().to_str().expect("utf-8 path")])
            .args(&args)
            .assert()
            .success()
            .stderr(predicate::str::contains("ledger data may be stale"));
    }
}

#[test]
fn historical_jsonl_bootstrap_warns_in_summary_and_mcp_reads() {
    // Give each presenter a JSONL-only home so its own first open must replay.
    for mcp in [false, true] {
        let home = tempfile::TempDir::new().unwrap();
        let record = serde_json::json!({
            "v": 1, "source": "codex", "sessionId": "old-session",
            "messageId": "old-message", "turnIndex": 0,
            "ts": "2025-01-01T00:00:00.123Z", "model": "gpt-5.2-codex",
            "usage": {"input": 1, "output": 1, "reasoning": 0, "cacheRead": 0, "cacheCreate5m": 0, "cacheCreate1h": 0}, "toolCalls": []
        });
        std::fs::write(
            home.path().join("ledger.jsonl"),
            serde_json::json!({"kind": "turn", "record": record}).to_string(),
        )
        .unwrap();
        let mut command = burn_without_stale_threshold_env();
        command.args(["--ledger-path", home.path().to_str().unwrap()]);
        if mcp {
            let tools = ["burn__sessionCost", "burn__fingerprint", "burn__summary"];
            let requests = tools
                .iter()
                .enumerate()
                .map(|(id, name)| {
                    serde_json::json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
                    "params": {"name": name, "arguments": {}}})
                    .to_string()
                })
                .collect::<Vec<_>>()
                .join("\n")
                + "\n";
            let output = command
                .args(["mcp-server", "--session-id", "old-session"])
                .write_stdin(requests)
                .timeout(std::time::Duration::from_secs(10))
                .assert()
                .success()
                .get_output()
                .clone();
            let responses: Vec<serde_json::Value> = String::from_utf8(output.stdout)
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            assert_eq!(responses.len(), tools.len());
            let mut seen = [false; 3];
            for response in responses {
                let id = usize::try_from(response["id"].as_u64().expect("numeric request id"))
                    .expect("id fits usize");
                let tool = tools.get(id).expect("known request id");
                assert!(!seen[id], "duplicate response id {id}");
                seen[id] = true;
                assert!(response.get("error").is_none(), "{response}");
                let payload = &response["result"]["structuredContent"];
                match *tool {
                    "burn__sessionCost" => {
                        assert_eq!(payload["sessionId"], "old-session");
                        assert_eq!(payload["turnCount"], 1);
                        assert_eq!(payload["totalTokens"], 2);
                        assert!(payload["totalUSD"].is_number());
                    }
                    "burn__fingerprint" => {
                        let fingerprint = payload["fingerprint"].as_str().expect("fingerprint");
                        let parts: Vec<_> = fingerprint.split(':').collect();
                        assert_eq!(parts.len(), 3);
                        assert!(parts.iter().all(|part| part.parse::<u64>().is_ok()));
                    }
                    "burn__summary" => {
                        assert_eq!(payload["turnCount"], 1);
                        assert!(payload["byModel"].is_array());
                        assert!(payload["totalCost"].is_number());
                    }
                    _ => unreachable!(),
                }
                assert_eq!(
                    payload["ledgerFreshness"]["lastWriteAtMs"],
                    1_735_689_600_123_u64
                );
                assert_eq!(payload["ledgerFreshness"]["stale"], true);
                let text: serde_json::Value = serde_json::from_str(
                    response["result"]["content"][0]["text"].as_str().unwrap(),
                )
                .unwrap();
                assert_eq!(&text, payload);
            }
        } else {
            command.arg("summary").assert().success().stderr(
                predicate::str::contains("ledger data may be stale")
                    .and(predicate::str::contains("2025-01-01")),
            );
        }
    }
}

#[test]
fn fresh_ledger_does_not_warn() {
    let home = tempfile::TempDir::new().expect("tmp RELAYBURN_HOME");
    seed_one_turn(home.path());
    burn_without_stale_threshold_env()
        .args([
            "--ledger-path",
            home.path().to_str().expect("utf-8 path"),
            "summary",
        ])
        .assert()
        .success()
        .stderr(predicate::str::contains("ledger data may be stale").not());
}

#[test]
fn never_written_ledger_warns() {
    let home = tempfile::TempDir::new().expect("tmp RELAYBURN_HOME");
    burn_without_stale_threshold_env()
        .args([
            "--ledger-path",
            home.path().to_str().expect("utf-8 path"),
            "summary",
        ])
        .assert()
        .success()
        .stderr(predicate::str::contains("ledger data may be stale"));
}

#[test]
fn top_level_help_lists_every_subcommand() {
    let output = burn().arg("--help").assert().success().get_output().clone();
    let stdout = String::from_utf8(output.stdout).expect("help should be valid UTF-8");
    for sub in SUBCOMMANDS {
        assert!(
            stdout
                .lines()
                .any(|line| line.split_whitespace().next() == Some(*sub)),
            "missing command `{sub}` in help:\n{stdout}",
        );
    }
    assert!(
        !stdout
            .lines()
            .any(|line| line.trim_start().starts_with("run ")),
        "`burn --help` must not advertise removed `run` command; got:\n{stdout}",
    );
}

#[test]
fn subcommand_help_identifies_the_requested_command() {
    for command in SUBCOMMANDS
        .iter()
        .copied()
        .chain(["overhead trim", "update toggle-auto-update"])
    {
        burn()
            .args(command.split_whitespace())
            .arg("--help")
            .assert()
            .success()
            .stdout(predicate::str::contains(format!("Usage: burn {command} ")));
    }
}

#[test]
fn overhead_deltas_help_only_advertises_supported_shared_flags() {
    let output = burn()
        .args(["overhead", "deltas", "--help"])
        .assert()
        .success()
        .get_output()
        .clone();
    let stdout = String::from_utf8(output.stdout).expect("help should be valid UTF-8");
    assert!(stdout.contains("--project <PATH>"), "{stdout}");
    assert!(stdout.contains("--since <RANGE>"), "{stdout}");
    assert!(!stdout.contains("--kind"), "{stdout}");
    assert!(stdout.contains("Defaults to all projects"), "{stdout}");
    assert!(
        stdout.contains("preceding baseline inference may be older"),
        "{stdout}"
    );
}

#[test]
fn overhead_trim_keeps_post_subcommand_shared_flags() {
    // Sealed HOME and a git-bounded project: the AGENTS.md chain is empty
    // regardless of the host's instruction files.
    let tmp = tempfile::TempDir::new().expect("temp dir");
    let project = tmp.path().join("project");
    std::fs::create_dir_all(project.join(".git")).expect("create project");
    burn()
        .env("HOME", tmp.path().join("home"))
        .env_remove("CODEX_HOME")
        .env_remove("XDG_CONFIG_HOME")
        .args([
            "--ledger-path",
            tmp.path().join("ledger").to_str().unwrap(),
            "overhead",
            "trim",
            "--project",
            project.to_str().unwrap(),
            "--since",
            "7d",
            "--kind",
            "agents-md",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "no agents-md overhead files found",
        ));
}

#[test]
fn overhead_deltas_invalid_since_errors_and_iso_works() {
    let invalid_ledger = tempfile::TempDir::new().expect("temp ledger");
    burn()
        .args([
            "--ledger-path",
            invalid_ledger.path().to_str().unwrap(),
            "overhead",
            "deltas",
            "--since",
            "not-a-range",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid since"));

    let iso_ledger = tempfile::TempDir::new().expect("temp ledger");
    burn()
        .args([
            "--ledger-path",
            iso_ledger.path().to_str().unwrap(),
            "overhead",
            "deltas",
            "--since",
            "2026-07-01T00:00:00Z",
        ])
        .assert()
        .success();
}

#[test]
fn overhead_deltas_rejects_kind_and_duplicate_since() {
    burn()
        .args(["overhead", "deltas", "--kind", "claude-md"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("unexpected argument '--kind'"));

    burn()
        .args(["overhead", "--kind", "claude-md", "deltas"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("--kind is not supported"));

    burn()
        .args(["overhead", "--since", "7d", "deltas", "--since", "1d"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("both before and after"));
}

#[test]
fn update_toggle_auto_update_json_writes_state_without_network() {
    let home = tempfile::TempDir::new().expect("tmp RELAYBURN_HOME");

    let output = burn()
        .args([
            "--json",
            "--ledger-path",
            home.path().to_str().expect("tmp path is utf-8"),
            "update",
            "toggle-auto-update",
            "--off",
        ])
        .env("NO_COLOR", "1")
        .assert()
        .success()
        .get_output()
        .clone();

    let stdout = String::from_utf8(output.stdout).expect("utf-8 stdout");
    let value: serde_json::Value =
        serde_json::from_str(stdout.trim()).expect("--json output is valid JSON");
    assert_eq!(value["autoUpdate"], serde_json::Value::Bool(false));

    let state_path = home.path().join("update.json");
    let state = std::fs::read_to_string(&state_path)
        .unwrap_or_else(|err| panic!("failed to read {}: {err}", state_path.display()));
    // Parse rather than substring-match so the assertion survives a switch
    // between pretty and compact serde output.
    let persisted: serde_json::Value =
        serde_json::from_str(&state).expect("update.json is valid JSON");
    assert_eq!(
        persisted["auto_update"],
        serde_json::Value::Bool(false),
        "expected persisted auto_update=false, got:\n{state}",
    );
}

#[test]
fn update_parent_flags_do_not_apply_to_toggle_subcommand() {
    burn()
        .args(["--json", "update", "--check", "toggle-auto-update"])
        .assert()
        .code(2)
        .stdout(predicate::str::contains(
            "cannot be combined with a subcommand",
        ));
}

#[test]
fn update_check_and_force_are_mutually_exclusive() {
    burn()
        .args(["update", "--check", "--force"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("cannot be used with"));
}

#[test]
fn compare_command_rejects_missing_models() {
    burn()
        .arg("compare")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("needs at least 2 models"));
}

#[test]
fn json_mode_emits_error_envelope_on_argument_failure() {
    let output = burn().args(["--json", "compare"]).assert().code(2);
    let envelope: serde_json::Value =
        serde_json::from_slice(&output.get_output().stdout).expect("one JSON document");
    assert!(envelope["error"]
        .as_str()
        .unwrap()
        .contains("needs at least 2 models"));
}

#[test]
fn version_flag_reports_the_package_version() {
    burn().arg("--version").assert().success().stdout(concat!(
        "burn ",
        env!("CARGO_PKG_VERSION"),
        "\n"
    ));
}

#[test]
fn run_subcommand_is_not_registered() {
    burn()
        .args(["run", "--help"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("unrecognized subcommand 'run'"));
}

#[test]
fn hotspots_session_without_id_is_an_explicit_stub() {
    // `--session` with no value is the per-session aggregate / gap report
    // mode in the TS surface. The Rust port doesn't expose a relationship
    // / chronology query verb yet, so we exit 2 with a directed message
    // pointing users at the supported `--session <id>` filter. Cover the
    // tripwire so a future PR that lands the per-session view is forced
    // to update this assertion alongside the wiring.
    burn()
        .args(["hotspots", "--session"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains(
            "per-session aggregate view (`--session` with no id)",
        ));
}

#[test]
fn hotspots_explain_drift_is_an_explicit_stub() {
    burn()
        .args(["hotspots", "--explain-drift"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("--explain-drift"));
}

#[test]
fn hotspots_unknown_pattern_value_is_rejected() {
    // `--patterns` accepts a CSV of detector kinds; an unknown kind is a
    // hard fail (exit 2) rather than a silent ignore.
    burn()
        .args(["hotspots", "--patterns", "definitely-not-a-detector"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("unknown --patterns value"));
}

#[test]
fn hotspots_group_by_and_patterns_are_mutually_exclusive() {
    burn()
        .args(["hotspots", "--group-by", "file", "--patterns", "retry-loop"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("mutually exclusive"));
}

fn seeded_ledger() -> tempfile::TempDir {
    use relayburn_sdk::{
        ContentKind, ContentRecord, ContentRole, Ledger, LedgerOpenOptions, SourceKind, Stamp,
        StampSelector,
    };
    let home = tempfile::tempdir().expect("temporary ledger home");
    seed_one_turn(home.path());
    let mut handle =
        Ledger::open(LedgerOpenOptions::with_home(home.path())).expect("open seeded ledger");
    let ledger = handle.raw_mut();
    let stamp = Stamp::new(
        "2026-01-01T00:00:00Z",
        StampSelector {
            session_id: Some("stale-session".into()),
            ..Default::default()
        },
        [("role".into(), "review".into())].into(),
    )
    .expect("build stamp");
    ledger.append_stamp(&stamp).expect("seed stamp");
    ledger
        .append_content(&[ContentRecord {
            v: 1,
            source: SourceKind::Codex,
            session_id: "stale-session".into(),
            message_id: "stale-message".into(),
            ts: "2026-01-01T00:00:00Z".into(),
            role: ContentRole::Assistant,
            kind: ContentKind::Text,
            text: Some("seeded".into()),
            tool_use: None,
            tool_result: None,
        }])
        .expect("seed content");
    home
}

fn assert_ledger_counts(home: &std::path::Path, turns: i64, stamps: i64, content: i64) {
    let handle = relayburn_sdk::Ledger::open(relayburn_sdk::LedgerOpenOptions::with_home(home))
        .expect("reopen ledger");
    let ledger = handle.raw();
    assert_eq!(ledger.count_table("turns").expect("count turns"), turns);
    assert_eq!(ledger.count_table("stamps").expect("count stamps"), stamps);
    assert_eq!(ledger.count_content().expect("count content"), content);
}

#[test]
fn state_reset_requires_force_to_drop_turns_stamps_and_content() {
    let home = seeded_ledger();
    burn()
        .args(["state", "reset"])
        .env("RELAYBURN_HOME", home.path())
        .env("HOME", home.path())
        .env("NO_COLOR", "1")
        .assert()
        .success()
        .stdout(predicate::str::contains("dry run"))
        .stdout(predicate::str::contains(
            "1 event row + 1 stamp + 1 content row",
        ))
        .stdout(predicate::str::contains("--force"));
    assert_ledger_counts(home.path(), 1, 1, 1);

    let output = burn()
        .args(["--json", "state", "reset", "--force"])
        .env("RELAYBURN_HOME", home.path())
        .env("HOME", home.path())
        .assert()
        .success();
    let value: serde_json::Value = serde_json::from_slice(&output.get_output().stdout).unwrap();
    assert_eq!(value["executed"], true);
    assert_eq!(value["rowsDropped"], 1);
    assert_eq!(value["stampsDropped"], 1);
    assert_eq!(value["contentRowsDropped"], 1);
    assert!(value.get("reingest").is_none());
    assert_ledger_counts(home.path(), 0, 0, 0);
}

/// `--reingest` requires `--force`. Clap should reject the lone flag at
/// parse time so a typo can't silently no-op.
#[test]
fn state_reset_reingest_requires_force() {
    burn()
        .args(["state", "reset", "--reingest"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("--force"));
}

/// `burn sessions` is a parent verb that requires a nested subcommand;
/// invoking it bare should fail (clap's required-subcommand check) so a
/// future PR adding a sibling verb can't accidentally regress to a
/// silent no-op default.
#[test]
fn sessions_without_subcommand_fails() {
    burn()
        .arg("sessions")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("Usage: burn sessions"));
}

/// `burn sessions list` against an empty isolated ledger should open
/// cleanly, scan zero turns, and report "no sessions found" with exit 0.
/// Pins the empty-ledger path so a future regression in the SDK verb
/// can't silently start erroring on a fresh install.
#[test]
fn sessions_list_against_empty_ledger_reports_no_sessions() {
    let home = tempfile::TempDir::new().expect("tmp RELAYBURN_HOME");

    burn()
        .args(["sessions", "list"])
        .env("RELAYBURN_HOME", home.path())
        .env("HOME", home.path())
        .env("NO_COLOR", "1")
        .assert()
        .success()
        .stdout(predicate::str::contains("no sessions found"));
}

/// `burn sessions list --json` against an empty isolated ledger should
/// emit a valid JSON envelope with an empty `sessions` array and the
/// resolved filters echoed back. Asserting on `--json` separately from
/// the human form keeps the structured contract under test even if the
/// human format gets stylistically tweaked later.
#[test]
fn sessions_list_json_envelope_shape() {
    let home = tempfile::TempDir::new().expect("tmp RELAYBURN_HOME");

    let output = burn()
        .args(["--json", "sessions", "list", "--limit", "5"])
        .env("RELAYBURN_HOME", home.path())
        .env("HOME", home.path())
        .env("NO_COLOR", "1")
        .assert()
        .success()
        .get_output()
        .clone();

    let stdout = String::from_utf8(output.stdout).expect("utf-8 stdout");
    let value: serde_json::Value =
        serde_json::from_str(stdout.trim()).expect("--json output is valid JSON");
    assert_eq!(value["limit"], serde_json::Value::from(5));
    assert_eq!(value["truncated"], serde_json::Value::Bool(false));
    assert_eq!(
        value["sessions"],
        serde_json::Value::Array(Vec::new()),
        "expected empty sessions array against fresh ledger"
    );
    assert_eq!(value["filters"]["since"], serde_json::Value::from("7d"));
}

#[test]
fn state_rebuild_drops_derived_rows_and_preserves_stamps() {
    let home = seeded_ledger();
    let output = burn()
        .args(["--json", "state", "rebuild", "classify"])
        .env("RELAYBURN_HOME", home.path())
        .env("HOME", home.path())
        .assert()
        .success();
    let value: serde_json::Value = serde_json::from_slice(&output.get_output().stdout).unwrap();
    assert_eq!(value["rowsDropped"], 1);
    assert_eq!(value["contentRowsDropped"], 1);
    assert_ledger_counts(home.path(), 0, 1, 0);
}

// ---------------------------------------------------------------------------
// `burn stamps` — stamps export tests
// ---------------------------------------------------------------------------

/// `burn stamps` is a parent verb that requires a nested subcommand;
/// invoking it bare should fail (clap's required-subcommand check) so a
/// future PR adding a sibling verb can't accidentally regress to a
/// silent no-op default.
#[test]
fn stamps_without_subcommand_fails() {
    burn()
        .arg("stamps")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("Usage: burn stamps"));
}

/// `burn stamps export` against an empty isolated ledger should open
/// cleanly, export zero stamps, and produce an empty output with exit 0.
#[test]
fn stamps_export_against_empty_ledger_produces_empty_output() {
    let home = tempfile::TempDir::new().expect("tmp RELAYBURN_HOME");

    burn()
        .args(["stamps", "export"])
        .env("RELAYBURN_HOME", home.path())
        .env("HOME", home.path())
        .env("NO_COLOR", "1")
        .assert()
        .success()
        .stdout("")
        .stderr("");
}

/// `burn stamps export --out <path>` against an empty isolated ledger should
/// write an empty file and report success. Pins the file output path separate
/// from the stdout default.
#[test]
fn stamps_export_to_file_against_empty_ledger() {
    let home = tempfile::TempDir::new().expect("tmp RELAYBURN_HOME");
    let out_path = home.path().join("stamps.jsonl");

    burn()
        .args(["stamps", "export", "--out", out_path.to_str().unwrap()])
        .env("RELAYBURN_HOME", home.path())
        .env("HOME", home.path())
        .env("NO_COLOR", "1")
        .assert()
        .success()
        .stdout("")
        .stderr(predicate::str::contains("Exported 0 stamp(s)"));

    assert!(
        out_path.is_file(),
        "expected output file to be created at {}",
        out_path.display()
    );
    let content = std::fs::read_to_string(&out_path).expect("read exported file");
    assert!(
        content.is_empty(),
        "expected empty JSONL for empty ledger, got {:?}",
        content
    );
}

#[test]
fn stamps_export_with_json_flag_still_streams_jsonl() {
    let home = seeded_ledger();
    let output = burn()
        .args(["--json", "stamps", "export"])
        .env("RELAYBURN_HOME", home.path())
        .env("HOME", home.path())
        .assert()
        .success()
        .stderr("");
    let stdout = std::str::from_utf8(&output.get_output().stdout).unwrap();
    assert!(stdout.ends_with('\n'));
    assert_eq!(stdout.lines().count(), 1);
    let row: serde_json::Value = serde_json::from_str(stdout).unwrap();
    assert_eq!(row["kind"], "stamp");
    assert_eq!(row["selector"]["sessionId"], "stale-session");
    assert_eq!(row["enrichment"]["role"], "review");
}

/// `burn ingest` (one-shot) must always emit the canonical summary
/// line on **stdout** so pipelines can capture it without redirecting
/// stderr. Pin the contract against an empty isolated ledger so a
/// regression in the presenter (e.g. accidentally routing the summary
/// through stderr) breaks here.
#[test]
fn ingest_one_shot_writes_summary_to_stdout() {
    let home = tempfile::TempDir::new().expect("tmp RELAYBURN_HOME");

    burn()
        .arg("ingest")
        .env("RELAYBURN_HOME", home.path())
        .env("HOME", home.path())
        .env("NO_COLOR", "1")
        .assert()
        .success()
        .stdout(predicate::str::contains("[burn] ingest: ingested"));
}

/// `burn ingest --quiet` must still emit the final summary on stdout
/// — `--quiet` only suppresses the stderr breadcrumbs (progress
/// spinner, gap warnings), not the structured summary pipelines
/// consume. Pre-2.x parity: 1.x accepted `--quiet` in default mode,
/// so the contract is restored here.
#[test]
fn ingest_one_shot_quiet_keeps_stdout_summary() {
    let home = tempfile::TempDir::new().expect("tmp RELAYBURN_HOME");

    burn()
        .args(["ingest", "--quiet"])
        .env("RELAYBURN_HOME", home.path())
        .env("HOME", home.path())
        .env("NO_COLOR", "1")
        .assert()
        .success()
        .stdout(predicate::str::contains("[burn] ingest: ingested"))
        .stderr(predicate::str::is_empty());
}

/// `burn ingest --hook` only accepts `claude` today; any other value
/// must hard-fail with exit 2 so a typo can't silently no-op the
/// surrounding Claude Code hook wiring.
#[test]
fn ingest_hook_rejects_unknown_harness() {
    let home = tempfile::TempDir::new().expect("tmp RELAYBURN_HOME");

    burn()
        .args(["ingest", "--hook", "definitely-not-a-harness"])
        .env("RELAYBURN_HOME", home.path())
        .env("HOME", home.path())
        .env("NO_COLOR", "1")
        .write_stdin("{}")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("unsupported hook harness"));
}

/// `burn ingest --hook claude` reads one JSON payload from stdin. A
/// well-formed payload with a non-existent `transcript_path` must
/// still exit 0 (hooks never fail the parent) and must NOT crash on
/// the missing file. Validates the new path-based fast-path
/// gracefully handles a rotated/deleted transcript.
#[test]
fn ingest_hook_claude_missing_transcript_is_a_no_op() {
    let home = tempfile::TempDir::new().expect("tmp RELAYBURN_HOME");
    let payload = serde_json::json!({
        "session_id": "00000000-0000-0000-0000-000000000000",
        "transcript_path": home.path().join("does-not-exist.jsonl").to_string_lossy(),
    })
    .to_string();

    burn()
        .args(["ingest", "--hook", "claude", "--quiet"])
        .env("RELAYBURN_HOME", home.path())
        .env("HOME", home.path())
        .env("NO_COLOR", "1")
        .write_stdin(payload)
        .assert()
        .success();
}

/// `burn ingest --hook claude` against a payload that's syntactically
/// JSON but missing `session_id` / `transcript_path` is ignored with
/// exit 0 — matching the TS hook policy of never breaking the parent.
#[test]
fn ingest_hook_claude_payload_missing_fields_is_ignored() {
    let home = tempfile::TempDir::new().expect("tmp RELAYBURN_HOME");

    burn()
        .args(["ingest", "--hook", "claude"])
        .env("RELAYBURN_HOME", home.path())
        .env("HOME", home.path())
        .env("NO_COLOR", "1")
        .write_stdin(r#"{"unrelated": true}"#)
        .assert()
        .success()
        .stderr(predicate::str::contains("payload missing"));
}

/// `burn ingest --hook claude --quiet` against the same
/// missing-fields payload must produce **no** stderr breadcrumb;
/// `--quiet` is the contract orchestrators rely on to keep the
/// Claude Code hook pipeline noise-free.
#[test]
fn ingest_hook_claude_quiet_suppresses_payload_warning() {
    let home = tempfile::TempDir::new().expect("tmp RELAYBURN_HOME");

    burn()
        .args(["ingest", "--hook", "claude", "--quiet"])
        .env("RELAYBURN_HOME", home.path())
        .env("HOME", home.path())
        .env("NO_COLOR", "1")
        .write_stdin(r#"{"unrelated": true}"#)
        .assert()
        .success()
        .stderr("");
}

/// Older Claude Code hook payloads carry `session_id` without
/// `transcript_path`; the hook must still make forward progress by
/// falling back to a full sweep (`ingest_all`) rather than ignoring
/// the payload. Pin the contract: well-formed JSON with session_id
/// but no transcript_path exits 0 quietly under `--quiet`.
#[test]
fn ingest_hook_claude_session_id_without_transcript_falls_back() {
    let home = tempfile::TempDir::new().expect("tmp RELAYBURN_HOME");

    burn()
        .args(["ingest", "--hook", "claude", "--quiet"])
        .env("RELAYBURN_HOME", home.path())
        .env("HOME", home.path())
        .env("NO_COLOR", "1")
        .write_stdin(r#"{"session_id": "00000000-0000-0000-0000-000000000000"}"#)
        .assert()
        .success()
        .stderr("");
}

/// `--watch` and `--hook` remain mutually exclusive at clap parse
/// time. Pin the exit code so a future refactor can't silently relax
/// the contract.
#[test]
fn ingest_watch_and_hook_are_mutually_exclusive() {
    burn()
        .args(["ingest", "--watch", "--hook", "claude"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("mutually exclusive"));
}

/// Resolve a checked-in fixture path relative to the repo root (this
/// crate's manifest dir is `crates/relayburn-cli`).
fn fixture_path(rel: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("repo root is two levels above the crate manifest")
        .join(rel)
}

/// `burn summary` is a read verb: by default it must NOT run a pre-query
/// ingest sweep (which re-stats every session file under every harness
/// store and costs seconds on a large ledger — see
/// `plans/009-summary-sub-100ms.md`). A Claude transcript sitting in
/// `$HOME/.claude/projects` must therefore be invisible to a default
/// `summary` against an empty ledger: the banner reports
/// `ingested 0 new sessions` and no turns are analyzed.
#[test]
fn summary_does_not_ingest_by_default() {
    let home = tempfile::TempDir::new().expect("tmp HOME");
    let project_dir = home.path().join(".claude/projects/proj");
    std::fs::create_dir_all(&project_dir).expect("create claude project dir");
    std::fs::copy(
        fixture_path("tests/fixtures/claude/multi-block-turn.jsonl"),
        project_dir.join("sess.jsonl"),
    )
    .expect("seed a Claude transcript that ingest *would* pick up");
    let ledger = home.path().join("ledger");

    burn()
        .arg("summary")
        .env("RELAYBURN_HOME", &ledger)
        .env("HOME", home.path())
        .env("NO_COLOR", "1")
        .assert()
        .success()
        .stdout(predicate::str::contains("ingested 0 new sessions"))
        .stdout(predicate::str::contains("turns analyzed: 0"));
}

/// `burn summary --ingest` opts back into the one-off sweep: the same
/// seeded transcript is now ingested (`ingested 1 new session`) and its
/// turn shows up in the report. Guards the flag so the read-verb default
/// can't silently swallow the explicit freshen path.
#[test]
fn summary_ingest_flag_runs_the_sweep() {
    let home = tempfile::TempDir::new().expect("tmp HOME");
    let project_dir = home.path().join(".claude/projects/proj");
    std::fs::create_dir_all(&project_dir).expect("create claude project dir");
    std::fs::copy(
        fixture_path("tests/fixtures/claude/multi-block-turn.jsonl"),
        project_dir.join("sess.jsonl"),
    )
    .expect("seed a Claude transcript");
    let ledger = home.path().join("ledger");

    burn()
        .args(["summary", "--ingest"])
        .env("RELAYBURN_HOME", &ledger)
        .env("HOME", home.path())
        .env("NO_COLOR", "1")
        .assert()
        .success()
        .stdout(predicate::str::contains("ingested 1 new session"))
        .stdout(predicate::str::contains("turns analyzed: 1"));
}

/// `burn hotspots` is a read verb with the same default as `summary`: no
/// pre-query ingest sweep. A seeded Claude transcript must be invisible to a
/// default `hotspots` against an empty ledger. See
/// `plans/009-summary-sub-100ms.md`.
#[test]
fn hotspots_does_not_ingest_by_default() {
    let home = tempfile::TempDir::new().expect("tmp HOME");
    let project_dir = home.path().join(".claude/projects/proj");
    std::fs::create_dir_all(&project_dir).expect("create claude project dir");
    std::fs::copy(
        fixture_path("tests/fixtures/claude/multi-block-turn.jsonl"),
        project_dir.join("sess.jsonl"),
    )
    .expect("seed a Claude transcript that ingest *would* pick up");
    let ledger = home.path().join("ledger");

    burn()
        .arg("hotspots")
        .env("RELAYBURN_HOME", &ledger)
        .env("HOME", home.path())
        .env("NO_COLOR", "1")
        .assert()
        .success()
        .stdout(predicate::str::contains("turns analyzed: 0"));
}

/// `burn hotspots --ingest` opts back into the one-off sweep, mirroring
/// `summary --ingest`.
#[test]
fn hotspots_ingest_flag_runs_the_sweep() {
    let home = tempfile::TempDir::new().expect("tmp HOME");
    let project_dir = home.path().join(".claude/projects/proj");
    std::fs::create_dir_all(&project_dir).expect("create claude project dir");
    std::fs::copy(
        fixture_path("tests/fixtures/claude/multi-block-turn.jsonl"),
        project_dir.join("sess.jsonl"),
    )
    .expect("seed a Claude transcript");
    let ledger = home.path().join("ledger");

    burn()
        .args(["hotspots", "--ingest"])
        .env("RELAYBURN_HOME", &ledger)
        .env("HOME", home.path())
        .env("NO_COLOR", "1")
        .assert()
        .success()
        .stdout(predicate::str::contains("turns analyzed: 1"));
}

#[test]
fn summary_renders_when_freshness_metadata_is_unavailable() {
    let home = tempfile::TempDir::new().unwrap();
    seed_one_turn(home.path());
    let conn = rusqlite::Connection::open(home.path().join("burn.sqlite")).unwrap();
    conn.execute("ALTER TABLE archive_state DROP COLUMN last_write_at_ms", [])
        .unwrap();
    drop(conn);
    for (bucket, debug) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut command = burn_without_stale_threshold_env();
        command.env_remove("RELAYBURN_LOG").env_remove("RUST_LOG");
        if debug {
            command.env("RELAYBURN_LOG", "debug");
        }
        command.args([
            "--ledger-path",
            home.path().to_str().unwrap(),
            "summary",
            "--json",
        ]);
        if bucket {
            command.args(["--bucket", "1h"]);
        }
        let output = command
            .assert()
            .success()
            .stderr(predicate::str::contains("ledger data may be stale").not())
            .get_output()
            .clone();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            stderr.contains("summary freshness metadata unavailable"),
            debug
        );
        let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        if bucket {
            assert_eq!(result["bucketSeconds"], 3_600);
            let turns: u64 = result["buckets"]
                .as_array()
                .unwrap()
                .iter()
                .map(|bucket| bucket["turnCount"].as_u64().unwrap())
                .sum();
            assert_eq!(turns, 1);
        } else {
            assert_eq!(result["turns"], 1);
        }
    }
}

/// `hotspots --findings` checks the user's and the working directory's
/// Claude settings for an oversized Bash output limit; project settings win.
#[test]
fn hotspots_findings_read_user_and_project_claude_settings() {
    let tmp = tempfile::TempDir::new().expect("temp dir");
    let home = tmp.path().join("home");
    let project = tmp.path().join("project");
    let settings = |dir: &std::path::Path, chars: &str| {
        std::fs::create_dir_all(dir.join(".claude")).expect("create .claude");
        std::fs::write(
            dir.join(".claude/settings.json"),
            format!(r#"{{"env": {{"BASH_MAX_OUTPUT_LENGTH": "{chars}"}}}}"#),
        )
        .expect("write settings");
    };
    settings(&home, "80000");
    std::fs::create_dir_all(&project).expect("create project");
    let static_bloat_title = |filters: &[&str]| -> String {
        let output = burn()
            .current_dir(&project)
            .env("HOME", &home)
            .env_remove("CLAUDE_CONFIG_DIR")
            .args([
                "--ledger-path",
                tmp.path().join("ledger").to_str().unwrap(),
                "hotspots",
                "--findings",
                "--json",
            ])
            .args(filters)
            .assert()
            .success()
            .get_output()
            .stdout
            .clone();
        let value: serde_json::Value = serde_json::from_slice(&output).expect("json");
        value["findings"]
            .as_array()
            .expect("findings array")
            .iter()
            .filter(|f| f["kind"] == "tool-output-bloat")
            .map(|f| f["title"].as_str().unwrap_or_default().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert!(static_bloat_title(&[]).contains("80,000 chars"));
    assert_eq!(
        static_bloat_title(&["--since", ""]),
        static_bloat_title(&[])
    );
    settings(&project, "120000");
    assert!(static_bloat_title(&[]).contains("120,000 chars"));

    // A selected non-Claude session has no reason to use these settings.
    seed_one_turn(&tmp.path().join("ledger"));
    for filters in [
        ["--session", "stale-session"],
        ["--provider", "openai"],
        ["--provider", "cursor"],
        ["--session", "nonexistent"],
        ["--since", "2099-12-12T10:00:00Z"],
    ] {
        assert!(static_bloat_title(&filters).is_empty(), "{filters:?}");
    }
}
