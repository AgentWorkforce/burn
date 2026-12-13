//! Exercise the MCP server over its line-delimited stdio transport.

// Seal this test process away from the user's real stores before any test runs.
use relayburn_test_seal as _;

use std::time::Duration;

use serde_json::{json, Value};

fn serve(input: &str) -> Vec<Value> {
    let home = tempfile::tempdir().expect("temp ledger home");
    let output = assert_cmd::Command::new(env!("CARGO_BIN_EXE_burn"))
        .arg("--ledger-path")
        .arg(home.path())
        .arg("mcp-server")
        .write_stdin(input)
        .timeout(Duration::from_secs(10))
        .assert()
        .success()
        .get_output()
        .clone();
    String::from_utf8(output.stdout)
        .expect("stdout is utf-8")
        .lines()
        .map(|line| serde_json::from_str(line).expect("response is JSON"))
        .collect()
}

#[test]
fn stdio_distinguishes_missing_and_null_ids_and_recovers_from_bad_frames() {
    let responses = serve(concat!(
        " \t\r\n",
        "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
        "{\n",
        "[]\n",
        "{\"jsonrpc\":\"2.0\",\"method\":42,\"id\":\"bad-method\"}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":3}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":null,\"method\":\"ping\"}\r\n",
        "{\"jsonrpc\":\"2.0\",\"id\":\"last\",\"method\":\"ping\"}",
    ));
    assert_eq!(responses.len(), 6);
    for (response, (id, code)) in responses.iter().zip([
        (Value::Null, -32700),
        (Value::Null, -32600),
        (json!("bad-method"), -32600),
        (json!(3), -32600),
    ]) {
        assert_eq!(response.get("id"), Some(&id));
        assert_eq!(response["error"]["code"], code);
    }
    assert_eq!(
        responses[4],
        json!({"jsonrpc":"2.0", "id":null, "result":{}})
    );
    assert_eq!(
        responses[5],
        json!({"jsonrpc":"2.0", "id":"last", "result":{}})
    );
}

#[test]
fn json_flag_keeps_stdio_failures_off_the_protocol_stream() {
    let home = tempfile::tempdir().expect("temp ledger home");
    let output = assert_cmd::Command::new(env!("CARGO_BIN_EXE_burn"))
        .args(["--json", "--ledger-path"])
        .arg(home.path())
        .arg("mcp-server")
        .write_stdin(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n\xff\n".to_vec())
        .timeout(Duration::from_secs(10))
        .assert()
        .code(2)
        .get_output()
        .clone();
    let response: Value = serde_json::from_slice(&output.stdout).expect("only the ping response");
    assert_eq!(response, json!({"jsonrpc":"2.0","id":1,"result":{}}));
    assert!(!output.stderr.is_empty(), "expected a transport diagnostic");
}

#[test]
fn json_flag_keeps_startup_failures_off_the_protocol_stream() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let output = assert_cmd::Command::new(env!("CARGO_BIN_EXE_burn"))
        .args(["--json", "--ledger-path"])
        .arg(file.path())
        .arg("mcp-server")
        .timeout(Duration::from_secs(10))
        .assert()
        .code(2)
        .stdout("")
        .get_output()
        .clone();
    assert!(!output.stderr.is_empty(), "expected a startup diagnostic");
}

#[test]
fn stdio_negotiates_protocol_and_defaults_omitted_tool_arguments() {
    let responses = serve(concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2026-01-01"}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"unexpected"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"burn__summary"}}"#,
        "\n",
    ));
    assert_eq!(responses.len(), 3);
    assert_eq!(responses[0]["result"]["protocolVersion"], "2026-01-01");
    assert_eq!(responses[1]["error"]["code"], -32601);
    assert_eq!(
        responses[1]["error"]["message"],
        "method not found: unexpected"
    );
    assert_eq!(responses[2]["result"]["structuredContent"]["turnCount"], 0);
}

#[test]
fn stdio_catalog_rejects_bad_input_and_keeps_serving() {
    let requests = [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} }),
        json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": { "name": "burn__summary", "arguments": [] }
        }),
        json!({
            "jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": { "name": "burn__summary", "arguments": {} }
        }),
        json!({
            "jsonrpc": "2.0", "id": 4, "method": "tools/call",
            "params": { "name": "burn__unknown", "arguments": {} }
        }),
    ];
    let input = requests
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let responses = serve(&input);
    assert_eq!(responses.len(), 4, "one response per request");
    for (index, response) in responses.iter().enumerate() {
        assert_eq!(response["id"], json!(index + 1), "response {index}");
    }

    let tools = responses[0]["result"]["tools"]
        .as_array()
        .expect("tools array");
    let names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().expect("tool name"))
        .collect();
    assert_eq!(
        names,
        [
            "burn__sessionCost",
            "burn__fingerprint",
            "burn__summary",
            "burn__hotspots",
            "burn__overhead",
            "burn__overheadTrim",
            "burn__compare",
            "burn__analyzeSession",
        ]
    );
    let property_names = |tool: &Value| {
        tool["inputSchema"]["properties"]
            .as_object()
            .expect("schema properties")
            .keys()
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(
        property_names(&tools[2]),
        ["session", "project", "since", "tags", "groupByTag"]
    );
    assert_eq!(
        tools[3]["inputSchema"]["properties"]["groupBy"]["enum"],
        json!([
            "attribution",
            "bash",
            "bash-verb",
            "file",
            "subagent",
            "project",
            "findings"
        ])
    );
    assert_eq!(
        tools[4]["inputSchema"]["properties"]["kind"]["enum"],
        json!(["claude-md", "agents-md"])
    );
    assert_eq!(
        tools[5]["inputSchema"]["properties"]["top"],
        json!({
            "type": "integer",
            "minimum": 1,
            "maximum": u32::MAX,
            "description": "Maximum number of recommendations."
        })
    );
    assert_eq!(tools[6]["inputSchema"]["required"], json!(["models"]));
    assert_eq!(
        tools[7]["inputSchema"]["properties"]["harness"]["enum"],
        json!([
            "claude-code",
            "claude",
            "codex",
            "opencode",
            "cursor",
            "grok"
        ])
    );
    let path_help = tools[7]["inputSchema"]["properties"]["path"]["description"]
        .as_str()
        .unwrap();
    assert!(path_help.contains("Cursor agent-transcripts/"));
    assert!(path_help.contains("Grok CLI chat_history.jsonl"));
    assert_eq!(
        tools[6]["inputSchema"]["properties"]["models"]["minItems"],
        json!(2)
    );
    for tool in tools {
        assert_eq!(tool["inputSchema"]["additionalProperties"], json!(false));
    }
    assert_eq!(responses[1]["result"]["isError"], json!(true));
    assert!(responses[1]["result"].get("structuredContent").is_none());
    assert!(responses[2]["result"]["structuredContent"].is_object());
    assert_eq!(responses[3]["error"]["code"], json!(-32601));
}

#[test]
fn stdio_analyze_session_reads_a_transcript_without_the_ledger() {
    let home = tempfile::tempdir().expect("temp home");
    let transcript = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/claude/simple-turn.jsonl");
    let request = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {
            "name": "burn__analyzeSession",
            "arguments": {
                "harness": "claude",
                "path": transcript.to_str().expect("fixture path is utf-8"),
                "storeDbPath": home.path().join("ai-history.db").to_str().unwrap(),
                "home": home.path().to_str().unwrap(),
            }
        }
    });
    let output = assert_cmd::Command::new(env!("CARGO_BIN_EXE_burn"))
        .args([
            "--ledger-path",
            home.path()
                .join("ledger")
                .to_str()
                .expect("temp path is utf-8"),
            "mcp-server",
        ])
        .env("HOME", home.path())
        .write_stdin(format!("{request}\n"))
        .timeout(Duration::from_secs(30))
        .assert()
        .success()
        .get_output()
        .clone();
    let response: Value = serde_json::from_slice(&output.stdout).expect("one JSON response");
    let analysis = &response["result"]["structuredContent"];
    assert_eq!(
        analysis["schema"],
        json!("burn.session-analysis.v1"),
        "{response}"
    );
    assert_eq!(
        analysis["session"]["sessionId"],
        json!("11111111-1111-1111-1111-111111111111")
    );
    assert!(
        analysis.get("ledgerFreshness").is_none(),
        "a ledger-less analysis carries no ledger freshness"
    );
}
