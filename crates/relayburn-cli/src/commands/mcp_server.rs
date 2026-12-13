//! `burn mcp-server` — stdio MCP server exposing read-only ledger
//! queries for in-session self-query (closes #210).
//!
//! Read newline-delimited JSON-RPC requests synchronously over stdio.
//! The seven ledger queries share one handle. Session analysis reads a
//! transcript or a relayhistory session directly. The SDK owns query
//! behavior and this module owns input validation and response framing.

use std::io::{BufRead, Write};

use serde::Serialize;
use serde_json::{json, Value};

use relayburn_sdk::{
    CompareOptions, HotspotsOptions, Ledger, LedgerHandle, LedgerOpenOptions, OverheadOptions,
    OverheadTrimOptions, SessionCostOptions, SessionCostResult, SummaryOptions,
};

use crate::cli::{GlobalArgs, McpServerArgs};

mod analyze;
mod input;

use crate::render::error::report_error;
use input::*;

/// Latest MCP protocol revision we know how to speak. Clients negotiate;
/// we echo the client's declared version when present (treating it as a
/// superset declaration), else fall back to this baseline. Mirrors
/// `packages/mcp/src/server.ts`.
const PROTOCOL_VERSION: &str = "2025-03-26";
/// Server name surfaced in the `initialize` reply. Kept distinct from
/// the binary name so MCP clients can disambiguate the Rust port from
/// the TS one in their server inventories.
const SERVER_NAME: &str = "relayburn-mcp";
/// Server version surfaced in the `initialize` reply. Bumped manually
/// when the tool surface changes; `cargo` doesn't let us read the
/// package version at runtime without `env!`.
const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

pub(crate) fn run(globals: &GlobalArgs, args: McpServerArgs) -> i32 {
    // Reserve stdout for JSON-RPC frames even when invoked with --json.
    let mut diagnostics = globals.clone();
    diagnostics.json = false;
    let opts = globals
        .ledger_path
        .as_deref()
        .map(LedgerOpenOptions::with_home)
        .unwrap_or_default();
    let handle = match Ledger::open(opts) {
        Ok(h) => h,
        Err(err) => return report_error(&err, &diagnostics),
    };

    let server = Server {
        handle,
        default_session_id: args.session_id,
        debug: args.debug,
    };

    match server.run() {
        Ok(()) => 0,
        Err(err) => report_error(&err, &diagnostics),
    }
}

// ---------------------------------------------------------------------------
// JSON-RPC envelopes
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
struct JsonRpcSuccess<'a> {
    jsonrpc: &'static str,
    id: &'a Value,
    result: Value,
}

#[derive(Debug, Serialize)]
struct JsonRpcError<'a> {
    jsonrpc: &'static str,
    id: &'a Value,
    error: JsonRpcErrorBody,
}

#[derive(Debug, Serialize)]
struct JsonRpcErrorBody {
    code: i32,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<Value>,
}

// ---------------------------------------------------------------------------
// Server
// ---------------------------------------------------------------------------

struct Server {
    handle: LedgerHandle,
    default_session_id: Option<String>,
    debug: bool,
}

impl Server {
    fn run(self) -> std::io::Result<()> {
        // All tool handlers use the synchronous SDK. Finish each response
        // before reading the next frame, reusing the same input buffer.
        let mut stdin = std::io::stdin().lock();
        let mut frame = String::new();
        while stdin.read_line(&mut frame)? != 0 {
            if !frame.trim().is_empty() {
                self.handle_frame(&frame);
            }
            frame.clear();
        }
        Ok(())
    }

    fn handle_frame(&self, frame: &str) {
        let request = match serde_json::from_str::<Value>(frame) {
            Ok(value) => value,
            Err(err) => {
                if self.debug {
                    eprintln!("[burn mcp] parse error: {err}");
                }
                write_response(&error_envelope(&Value::Null, -32700, "parse error", None));
                return;
            }
        };
        let Some(request) = request.as_object() else {
            write_response(&error_envelope(
                &Value::Null,
                -32600,
                "invalid request",
                None,
            ));
            return;
        };

        // Borrow from the parsed frame so an explicit null id is echoed
        // and only a missing id denotes a notification.
        let Some(id) = request.get("id") else {
            return;
        };
        let Some(method) = request.get("method").and_then(Value::as_str) else {
            if self.debug {
                eprintln!("[burn mcp] bad request shape: expected a method string");
            }
            write_response(&error_envelope(id, -32600, "invalid request", None));
            return;
        };
        let params = request.get("params").unwrap_or(&Value::Null);
        match method {
            "initialize" => self.handle_initialize(id, params),
            "ping" => write_success(id, json!({})),
            "tools/list" => self.handle_tools_list(id),
            "tools/call" => self.handle_tools_call(id, params),
            other => {
                write_response(&error_envelope(
                    id,
                    -32601,
                    &format!("method not found: {other}"),
                    None,
                ));
            }
        }
    }

    fn handle_initialize(&self, id: &Value, params: &Value) {
        let client_version = params
            .get("protocolVersion")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let protocol_version = client_version.unwrap_or_else(|| PROTOCOL_VERSION.to_string());
        let result = json!({
            "protocolVersion": protocol_version,
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": { "name": SERVER_NAME, "version": SERVER_VERSION },
        });
        write_success(id, result);
    }

    fn handle_tools_list(&self, id: &Value) {
        write_success(id, json!({ "tools": tool_catalog() }));
    }

    fn handle_tools_call(&self, id: &Value, params: &Value) {
        let name = params.get("name").and_then(|v| v.as_str());
        let Some(name) = name else {
            write_response(&error_envelope(
                id,
                -32602,
                "tools/call requires a name",
                None,
            ));
            return;
        };
        let empty = json!({});
        let args = params.get("arguments").unwrap_or(&empty);
        match self.call_tool(name, args) {
            Some(result) => write_success(id, result),
            None => write_response(&error_envelope(
                id,
                -32601,
                &format!("unknown tool: {name}"),
                None,
            )),
        }
    }

    fn call_tool(&self, name: &str, args: &Value) -> Option<Value> {
        let result = match name {
            // Ledger-less: no ledgerFreshness rides on its result.
            "burn__analyzeSession" => {
                return Some(analyze::call(args, self.default_session_id.as_deref()))
            }
            "burn__sessionCost" => self.tool_session_cost(args),
            "burn__fingerprint" => self.tool_fingerprint(args),
            "burn__summary" => self.tool_summary(args),
            "burn__hotspots" => self.tool_hotspots(args),
            "burn__overhead" => self.tool_overhead(args),
            "burn__overheadTrim" => self.tool_overhead_trim(args),
            "burn__compare" => self.tool_compare(args),
            _ => return None,
        };
        if result.get("isError") == Some(&Value::Bool(true)) {
            return Some(result);
        }
        let freshness = match self.handle.ledger_freshness() {
            Ok(freshness) => freshness,
            // Freshness is advisory; keep an already successful read intact.
            Err(_) => return Some(result),
        };
        let mut payload = result["structuredContent"].clone();
        if let Some(object) = payload.as_object_mut() {
            object.insert("ledgerFreshness".to_string(), json!(freshness));
        }
        Some(tool_output(&payload))
    }

    fn tool_fingerprint(&self, args: &Value) -> Value {
        let scope = match fingerprint_scope(args) {
            Ok(scope) => scope,
            Err(err) => return tool_error(err),
        };

        match self.handle.fingerprint(scope) {
            Ok(fp) => tool_output(&json!({ "fingerprint": fp.as_str() })),
            Err(err) => tool_error(err),
        }
    }

    fn tool_session_cost(&self, args: &Value) -> Value {
        let session = match object_input(args, "sessionCost", &["sessionId"])
            .and_then(|input| optional_string(input, "sessionId", "sessionCost"))
        {
            Ok(id) => id.or_else(|| self.default_session_id.clone()),
            Err(err) => return tool_error(err),
        };

        let opts = SessionCostOptions {
            session,
            ledger_home: None,
        };
        let result = self.handle.session_cost(opts);

        let mut payload: SessionCostResult = match result {
            Ok(r) => r,
            Err(err) => return tool_error(err),
        };

        // Mirror TS: when no override and no registered default, surface
        // a more descriptive note than the SDK's generic one.
        if payload.session_id.is_none() {
            payload.note =
                Some("no session id provided and server was not registered with one".to_string());
        }
        tool_output(&payload)
    }

    fn tool_summary(&self, args: &Value) -> Value {
        let input = match object_input(
            args,
            "summary",
            &["session", "project", "since", "tags", "groupByTag"],
        ) {
            Ok(input) => input,
            Err(err) => return tool_error(err),
        };
        let opts = match (|| -> Result<SummaryOptions, String> {
            Ok(SummaryOptions {
                session: optional_string(input, "session", "summary")?
                    .or_else(|| self.default_session_id.clone()),
                project: optional_string(input, "project", "summary")?,
                since: optional_string(input, "since", "summary")?,
                tags: optional_string_record(input, "tags", "summary")?,
                group_by_tag: optional_string(input, "groupByTag", "summary")?,
                // Ledger selection belongs to the server's pre-opened handle.
                ledger_home: None,
            })
        })() {
            Ok(opts) => opts,
            Err(err) => return tool_error(err),
        };
        match self.handle.summary(opts) {
            Ok(result) => tool_output(&result),
            Err(err) => tool_error(err),
        }
    }

    fn tool_hotspots(&self, args: &Value) -> Value {
        let input = match object_input(
            args,
            "hotspots",
            &[
                "session", "project", "since", "groupBy", "patterns", "workflow", "provider",
            ],
        ) {
            Ok(input) => input,
            Err(err) => return tool_error(err),
        };
        let opts = match (|| -> Result<HotspotsOptions, String> {
            Ok(HotspotsOptions {
                session: optional_string(input, "session", "hotspots")?
                    .or_else(|| self.default_session_id.clone()),
                project: optional_string(input, "project", "hotspots")?,
                since: optional_string(input, "since", "hotspots")?,
                group_by: optional_enum(
                    input,
                    "groupBy",
                    "hotspots",
                    &[
                        "attribution",
                        "bash",
                        "bash-verb",
                        "file",
                        "subagent",
                        "project",
                        "findings",
                    ],
                )?,
                patterns: optional_string_array(input, "patterns", "hotspots")?,
                workflow: optional_string(input, "workflow", "hotspots")?,
                provider: optional_string_array(input, "provider", "hotspots")?,
                ..HotspotsOptions::default()
            })
        })() {
            Ok(opts) => opts,
            Err(err) => return tool_error(err),
        };
        match self.handle.hotspots(opts) {
            Ok(result) => tool_output(&result),
            Err(err) => tool_error(err),
        }
    }

    fn tool_overhead(&self, args: &Value) -> Value {
        let input = match object_input(args, "overhead", &["project", "since", "kind"]) {
            Ok(input) => input,
            Err(err) => return tool_error(err),
        };
        let opts = match (|| -> Result<OverheadOptions, String> {
            Ok(OverheadOptions {
                project: optional_string(input, "project", "overhead")?.map(Into::into),
                since: optional_string(input, "since", "overhead")?,
                kind: optional_enum(input, "kind", "overhead", &["claude-md", "agents-md"])?,
                ..Default::default()
            })
        })() {
            Ok(opts) => opts,
            Err(err) => return tool_error(err),
        };
        match self.handle.overhead(opts) {
            Ok(result) => tool_output(&result),
            Err(err) => tool_error(err),
        }
    }

    fn tool_overhead_trim(&self, args: &Value) -> Value {
        let input = match object_input(
            args,
            "overhead trim",
            &["project", "since", "kind", "top", "includeDiff"],
        ) {
            Ok(input) => input,
            Err(err) => return tool_error(err),
        };
        let opts = match (|| -> Result<OverheadTrimOptions, String> {
            let top = optional_u32(input, "top", "overhead trim")?;
            if top == Some(0) {
                return Err("overhead trim: top must be a positive safe integer".to_string());
            }
            Ok(OverheadTrimOptions {
                project: optional_string(input, "project", "overhead trim")?.map(Into::into),
                since: optional_string(input, "since", "overhead trim")?,
                kind: optional_enum(input, "kind", "overhead trim", &["claude-md", "agents-md"])?,
                top: top.map(u64::from),
                include_diff: optional_boolean(input, "includeDiff", "overhead trim")?,
                ..Default::default()
            })
        })() {
            Ok(opts) => opts,
            Err(err) => return tool_error(err),
        };
        match self.handle.overhead_trim(opts) {
            Ok(result) => tool_output(&result),
            Err(err) => tool_error(err),
        }
    }

    fn tool_compare(&self, args: &Value) -> Value {
        let input = match object_input(
            args,
            "compare",
            &[
                "models",
                "session",
                "project",
                "since",
                "workflow",
                "agent",
                "provider",
                "per",
                "minSample",
                "minFidelity",
            ],
        ) {
            Ok(input) => input,
            Err(err) => return tool_error(err),
        };
        let opts = match (|| -> Result<CompareOptions, String> {
            let models = required_string_array(input, "models", "compare", 2)?;
            Ok(CompareOptions {
                models,
                session: optional_string(input, "session", "compare")?,
                project: optional_string(input, "project", "compare")?,
                since: optional_string(input, "since", "compare")?,
                workflow: optional_string(input, "workflow", "compare")?,
                agent: optional_string(input, "agent", "compare")?,
                provider: optional_string_array(input, "provider", "compare")?,
                per: optional_enum(input, "per", "compare", &["request", "turn"])?
                    .unwrap_or_default(),
                min_sample: optional_u32(input, "minSample", "compare")?.map(u64::from),
                min_fidelity: optional_enum(
                    input,
                    "minFidelity",
                    "compare",
                    &[
                        "full",
                        "usage-only",
                        "aggregate-only",
                        "cost-only",
                        "partial",
                    ],
                )?,
                ledger_home: None,
            })
        })() {
            Ok(opts) => opts,
            Err(err) => return tool_error(err),
        };
        match self.handle.compare(opts) {
            Ok(result) => tool_output(&result),
            Err(err) => tool_error(err),
        }
    }
}

fn tool_catalog() -> Value {
    json!([
        {
            "name": "burn__sessionCost",
            "description":
                "Return the total cost (USD), token count, and turn count for a session. \
                 Defaults to the server's registered sessionId (the running agent's own \
                 session). Read-only.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "sessionId": {
                        "type": "string",
                        "description":
                            "Override the registered session id. Omit to query the running \
                             agent's own session.",
                    },
                },
                "required": [],
                "additionalProperties": false,
            },
        },
        {
            "name": "burn__fingerprint",
            "description":
                "Cheap polling primitive over the burn ledger. Returns \
                 `{count}:{maxMtimeUnix}:{totalBytes}` — three integers \
                 joined by colons. Clients keep the last-seen value and \
                 skip re-querying when it's unchanged. The response also \
                 includes ledgerFreshness; check ledgerFreshness.stale \
                 before relying on ledger reads. Optionally scoped to a \
                 session id or a project path. Read-only.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "sessionId": {
                        "type": "string",
                        "description":
                            "Restrict to a single session_id. Mutually exclusive with project.",
                    },
                    "project": {
                        "type": "string",
                        "description":
                            "Restrict to rows whose project path matches. Mutually exclusive \
                             with sessionId.",
                    },
                },
                "required": [],
                "additionalProperties": false,
            },
        },
        {
            "name": "burn__summary",
            "description": "Summarize token use and cost by tool and model, optionally filtered by session, project, time window, or enrichment tags. When the server has a registered default session, omitting session restricts the query to it. Read-only.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session": { "type": "string", "description": "Restrict to one session id. Omit to use the server registered session when present." },
                    "project": { "type": "string", "description": "Restrict to one project path or key." },
                    "since": { "type": "string", "description": "ISO timestamp or relative range such as 24h or 7d." },
                    "tags": { "type": "object", "additionalProperties": { "type": "string" }, "description": "Folded enrichment tags; every key/value pair must match." },
                    "groupByTag": { "type": "string", "description": "Group totals by this folded enrichment tag key." }
                },
                "required": [], "additionalProperties": false
            }
        },
        {
            "name": "burn__hotspots",
            "description": "Find expensive tool-output persistence and repeated workflow patterns, with attribution or grouped findings views. When the server has a registered default session, omitting session restricts the query to it. Read-only.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session": { "type": "string", "description": "Restrict to one session id. Omit to use the server registered session when present." },
                    "project": { "type": "string", "description": "Restrict to one project path or key." },
                    "since": { "type": "string", "description": "ISO timestamp or relative range such as 24h or 7d." },
                    "groupBy": { "type": "string", "enum": ["attribution", "bash", "bash-verb", "file", "subagent", "project", "findings"], "description": "Select the hotspot result view." },
                    "patterns": { "type": "array", "items": { "type": "string" }, "description": "Only include matching finding patterns. A non-empty list selects findings mode." },
                    "workflow": { "type": "string", "description": "Restrict to a folded workflowId enrichment stamp." },
                    "provider": { "type": "array", "items": { "type": "string" }, "description": "Case-insensitive provider allow-list." }
                },
                "required": [], "additionalProperties": false
            }
        },
        {
            "name": "burn__overhead",
            "description": "Attribute CLAUDE.md and AGENTS.md instruction-file token overhead and cost by file and section. Read-only.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "project": { "type": "string", "description": "Project filesystem path. The Rust SDK defaults to the current directory; project keys are not accepted." },
                    "since": { "type": "string", "description": "ISO timestamp or relative range such as 24h or 7d." },
                    "kind": { "type": "string", "enum": ["claude-md", "agents-md"], "description": "Restrict to one instruction-file kind." }
                },
                "required": [], "additionalProperties": false
            }
        },
        {
            "name": "burn__overheadTrim",
            "description": "Recommend high-cost instruction-file sections to trim and estimate their savings, optionally with suggested diffs. Read-only.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "project": { "type": "string", "description": "Project filesystem path. The Rust SDK defaults to the current directory; project keys are not accepted." },
                    "since": { "type": "string", "description": "ISO timestamp or relative range such as 24h or 7d." },
                    "kind": { "type": "string", "enum": ["claude-md", "agents-md"], "description": "Restrict to one instruction-file kind." },
                    "top": { "type": "integer", "minimum": 1, "maximum": 4294967295_u64, "description": "Maximum number of recommendations." },
                    "includeDiff": { "type": "boolean", "description": "Include a suggested edit diff for each recommendation." }
                },
                "required": [], "additionalProperties": false
            }
        },
        {
            "name": "burn__compare",
            "description": "Compare cost and outcome metrics across at least two models, grouped by activity category. Read-only.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "models": { "type": "array", "items": { "type": "string" }, "minItems": 2, "description": "Model names to compare." },
                    "session": { "type": "string", "description": "Restrict to one session id." },
                    "project": { "type": "string", "description": "Restrict to one project path or key." },
                    "since": { "type": "string", "description": "ISO timestamp or relative range such as 24h or 7d." },
                    "workflow": { "type": "string", "description": "Restrict to a folded workflowId enrichment stamp." },
                    "agent": { "type": "string", "description": "Restrict to a folded agentId enrichment stamp." },
                    "provider": { "type": "array", "items": { "type": "string" }, "description": "Case-insensitive provider allow-list." },
                    "per": { "type": "string", "enum": ["request", "turn"], "description": "Count Codex requests or task turns." },
                    "minSample": { "type": "integer", "minimum": 0, "maximum": 4294967295_u64, "description": "Minimum observations before a comparison cell is sufficient." },
                    "minFidelity": { "type": "string", "enum": ["full", "usage-only", "aggregate-only", "cost-only", "partial"], "description": "Minimum accepted telemetry fidelity." }
                },
                "required": ["models"], "additionalProperties": false
            }
        },
        analyze::catalog_entry()
    ])
}

// ---------------------------------------------------------------------------
// Wire I/O
// ---------------------------------------------------------------------------

fn write_success(id: &Value, result: Value) {
    let env = JsonRpcSuccess {
        jsonrpc: "2.0",
        id,
        result,
    };
    write_response(&serde_json::to_value(&env).unwrap_or(Value::Null));
}

fn error_envelope(id: &Value, code: i32, message: &str, data: Option<Value>) -> Value {
    let env = JsonRpcError {
        jsonrpc: "2.0",
        id,
        error: JsonRpcErrorBody {
            code,
            message: message.to_string(),
            data,
        },
    };
    serde_json::to_value(&env).unwrap_or(Value::Null)
}

fn write_response(value: &Value) {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    if let Ok(mut s) = serde_json::to_string(value) {
        s.push('\n');
        let _ = out.write_all(s.as_bytes());
        let _ = out.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use relayburn_sdk::{SourceKind, ToolCall, TurnRecord, Usage};

    fn fixture_turn(index: u64, session: &str, model: &str, project: &str) -> TurnRecord {
        TurnRecord {
            v: 1,
            source: SourceKind::ClaudeCode,
            session_id: session.to_string(),
            session_path: None,
            message_id: format!("message-{index}"),
            turn_index: index,
            request_count: None,
            ts: format!("2026-08-03T12:00:0{index}.000Z"),
            model: model.to_string(),
            project: Some(project.to_string()),
            project_key: None,
            usage: Usage {
                input: 100,
                output: 20,
                ..Default::default()
            },
            tool_calls: vec![ToolCall {
                id: format!("tool-{index}"),
                name: "Read".to_string(),
                target: Some("AGENTS.md".to_string()),
                args_hash: "fixture".to_string(),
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

    fn fixture_server() -> (Server, tempfile::TempDir, std::path::PathBuf) {
        let home = tempfile::tempdir().expect("temp ledger home");
        let project = home.path().join("project");
        std::fs::create_dir(&project).expect("create fixture project");
        std::fs::write(
            project.join("AGENTS.md"),
            "# Fixture instructions\n\nKeep tests deterministic.\n\n## Testing\n\nUse fakes for runtimes.\n\n## Style\n\nPrefer small functions.\n",
        )
        .expect("write fixture instruction file");
        std::fs::write(
            project.join("CLAUDE.md"),
            "# Claude fixture\n\n## Notes\n\nClaude-only guidance.\n\n## More\n\nExtra notes.\n",
        )
        .expect("write fixture Claude instruction file");
        let mut handle =
            Ledger::open(LedgerOpenOptions::with_home(home.path())).expect("open fixture ledger");
        let project_string = project.to_string_lossy().into_owned();
        handle
            .raw_mut()
            .append_turns(&[
                fixture_turn(1, "fixture-session", "claude-sonnet-4-6", &project_string),
                fixture_turn(2, "fixture-session", "gpt-5.4", &project_string),
                fixture_turn(3, "other-session", "gpt-5.4", &project_string),
            ])
            .expect("append fixture turns");
        (
            Server {
                handle,
                default_session_id: Some("fixture-session".to_string()),
                debug: false,
            },
            home,
            project,
        )
    }

    fn assert_tool_success(result: &Value) -> &Value {
        assert_ne!(result.get("isError"), Some(&Value::Bool(true)), "{result}");
        let structured = result
            .get("structuredContent")
            .unwrap_or_else(|| panic!("missing structuredContent: {result}"));
        let text = result["content"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("missing text content: {result}"));
        let text_value: Value = serde_json::from_str(text).expect("tool text is JSON");
        assert_eq!(
            &text_value, structured,
            "text and structured result diverged"
        );
        assert!(structured["ledgerFreshness"]["stale"].is_boolean());
        assert!(structured["ledgerFreshness"].get("lastWriteAtMs").is_some());
        assert!(structured["ledgerFreshness"].get("staleAfterMs").is_some());
        structured
    }

    /// The wire protocol is small enough to unit-test the framing
    /// helpers without spinning up a full server.
    #[test]
    fn error_envelope_carries_code_and_message() {
        let v = error_envelope(&json!(7), -32601, "method not found: foo", None);
        assert_eq!(v.get("jsonrpc"), Some(&Value::String("2.0".into())));
        assert_eq!(v.get("id"), Some(&json!(7)));
        let err = v.get("error").unwrap();
        assert_eq!(err.get("code"), Some(&json!(-32601)));
        assert_eq!(
            err.get("message"),
            Some(&Value::String("method not found: foo".into())),
        );
    }

    #[test]
    fn tools_list_catalog_contains_every_tool_and_mirrors_numeric_caps() {
        let tools = tool_catalog();
        let names: Vec<&str> = tools
            .as_array()
            .expect("catalog array")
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
        assert_eq!(
            tools[5]["inputSchema"]["properties"]["top"]["maximum"],
            json!(u32::MAX)
        );
        assert_eq!(
            tools[6]["inputSchema"]["properties"]["minSample"]["maximum"],
            json!(u32::MAX)
        );
    }

    #[test]
    fn new_tools_invoke_sdk_verbs_against_fixture_ledger() {
        let (server, _home, project) = fixture_server();
        let project = project.to_string_lossy();

        for name in ["burn__sessionCost", "burn__fingerprint"] {
            let result = server.call_tool(name, &json!({})).expect("known tool");
            let payload = assert_tool_success(&result);
            assert!(payload["ledgerFreshness"]["lastWriteAtMs"].is_number());
            assert_eq!(payload["ledgerFreshness"]["stale"], json!(false));
        }

        let summary = server
            .call_tool("burn__summary", &json!({}))
            .expect("known summary tool");
        assert_eq!(assert_tool_success(&summary)["turnCount"], json!(2));
        let other_summary = server
            .call_tool("burn__summary", &json!({ "session": "other-session" }))
            .expect("known summary tool");
        assert_eq!(assert_tool_success(&other_summary)["turnCount"], json!(1));

        let scoped_hotspots = server
            .call_tool("burn__hotspots", &json!({}))
            .expect("known hotspots tool");
        assert_eq!(
            assert_tool_success(&scoped_hotspots)["turnsAnalyzed"],
            json!(2)
        );
        let provider_hotspots = server
            .call_tool("burn__hotspots", &json!({ "provider": ["openai"] }))
            .expect("known hotspots tool");
        assert_eq!(
            assert_tool_success(&provider_hotspots)["turnsAnalyzed"],
            json!(0)
        );

        let hotspots = server
            .call_tool(
                "burn__hotspots",
                &json!({ "groupBy": "findings", "patterns": ["unpriced-usage"] }),
            )
            .expect("known hotspots tool");
        assert_eq!(assert_tool_success(&hotspots)["kind"], json!("findings"));

        let overhead = server
            .call_tool(
                "burn__overhead",
                &json!({ "project": project, "kind": "agents-md" }),
            )
            .expect("known overhead tool");
        assert_eq!(
            assert_tool_success(&overhead)["files"]
                .as_array()
                .map(Vec::len),
            Some(1)
        );

        let trim = server
            .call_tool(
                "burn__overheadTrim",
                &json!({ "project": project, "kind": "agents-md", "top": 1, "includeDiff": false }),
            )
            .expect("known overhead trim tool");
        let trim = assert_tool_success(&trim);
        assert!(trim["summary"].is_object());
        // `kind` and `top` reach the SDK: only AGENTS.md sections, and one
        // recommendation for the project file despite its several sections.
        let recs = trim["recommendations"].as_array().expect("recommendations");
        assert!(
            recs.iter().all(|r| r["kind"] == json!("agents-md")),
            "{recs:?}"
        );
        let project_recs = recs
            .iter()
            .filter(|r| r["scope"] == json!("project"))
            .count();
        assert_eq!(project_recs, 1, "{recs:?}");

        let compare = server
            .call_tool(
                "burn__compare",
                &json!({
                    "models": ["claude-sonnet-4-6", "gpt-5.4"],
                    "minFidelity": "partial"
                }),
            )
            .expect("known compare tool");
        assert_eq!(assert_tool_success(&compare)["analyzedTurns"], json!(3));
    }

    #[test]
    fn session_cost_and_fingerprint_apply_only_the_requested_scope() {
        let (server, _home, _project) = fixture_server();
        for (args, session, turns) in [
            (json!({}), "fixture-session", 2),
            (json!({ "sessionId": "other-session" }), "other-session", 1),
        ] {
            let result = server.call_tool("burn__sessionCost", &args).unwrap();
            let payload = assert_tool_success(&result);
            assert_eq!(payload["sessionId"], session);
            assert_eq!(payload["turnCount"], turns);
            assert!(payload.get("note").is_none());
        }
        for (args, prefix) in [
            (json!({}), "3:"),
            (json!({ "sessionId": "other-session" }), "1:"),
            (json!({ "project": "/unrelated" }), "0:"),
        ] {
            let result = server.call_tool("burn__fingerprint", &args).unwrap();
            let fingerprint = &assert_tool_success(&result)["fingerprint"];
            assert!(
                fingerprint.as_str().unwrap().starts_with(prefix),
                "{result}"
            );
        }
    }

    #[test]
    fn invalid_inputs_are_tool_errors_without_structured_content_and_server_continues() {
        let (server, _home, _project) = fixture_server();
        let cases = [
            ("burn__sessionCost", json!({ "session": "other-session" })),
            ("burn__sessionCost", json!({ "sessionId": 222 })),
            ("burn__sessionCost", Value::Null),
            ("burn__fingerprint", json!({ "session": "other-session" })),
            ("burn__fingerprint", json!({ "sessionId": null })),
            ("burn__fingerprint", json!({ "project": false })),
            ("burn__fingerprint", json!([])),
            (
                "burn__fingerprint",
                json!({ "sessionId": "s", "project": "p" }),
            ),
            ("burn__summary", json!([])),
            ("burn__summary", json!("x")),
            ("burn__summary", Value::Null),
            ("burn__summary", json!({ "unknown": true })),
            ("burn__summary", json!({ "tags": { "bad": 1 } })),
            ("burn__hotspots", json!({ "groupBy": "unknown" })),
            ("burn__overhead", json!({ "kind": "readme" })),
            ("burn__overheadTrim", json!({ "top": 0 })),
            ("burn__overheadTrim", json!({ "top": 1.5 })),
            ("burn__overheadTrim", json!({ "top": 4294967296_u64 })),
            ("burn__compare", json!({ "models": ["one"] })),
            (
                "burn__compare",
                json!({ "models": ["one", "two"], "minSample": -1 }),
            ),
        ];

        for (name, args) in cases {
            let result = server.call_tool(name, &args).expect("known tool");
            assert_eq!(result.get("isError"), Some(&Value::Bool(true)), "{result}");
            assert!(result.get("structuredContent").is_none(), "{result}");
        }

        let enum_error = server
            .call_tool("burn__hotspots", &json!({ "groupBy": "bogus" }))
            .expect("known tool");
        assert_eq!(
            enum_error["content"][0]["text"],
            json!("hotspots: groupBy must be one of attribution, bash, bash-verb, file, subagent, project, findings")
        );

        assert!(server.call_tool("burn__doesNotExist", &json!({})).is_none());
        let recovered = server
            .call_tool("burn__summary", &json!({}))
            .expect("known tool after errors");
        assert_eq!(assert_tool_success(&recovered)["turnCount"], json!(2));
    }

    #[test]
    fn integral_json_floats_match_integer_schema_and_npm_validation() {
        let (server, _home, project) = fixture_server();
        let trim = server
            .call_tool(
                "burn__overheadTrim",
                &json!({
                    "project": project.to_string_lossy(),
                    "top": 2.0,
                    "includeDiff": false
                }),
            )
            .expect("known overhead trim tool");
        assert_tool_success(&trim);

        let compare = server
            .call_tool(
                "burn__compare",
                &json!({ "models": ["one", "two"], "minSample": 3.0 }),
            )
            .expect("known compare tool");
        assert_eq!(assert_tool_success(&compare)["minSample"], json!(3));
    }

    #[test]
    fn new_tools_return_valid_shapes_on_an_empty_ledger() {
        let home = tempfile::tempdir().expect("temp ledger home");
        let handle = Ledger::open(LedgerOpenOptions::with_home(home.path()))
            .expect("open empty fixture ledger");
        let server = Server {
            handle,
            default_session_id: None,
            debug: false,
        };
        let project = home.path().join("empty-project");
        std::fs::create_dir(&project).expect("create empty project");
        let project = project.to_string_lossy();
        let calls = [
            ("burn__sessionCost", json!({})),
            ("burn__fingerprint", json!({})),
            ("burn__summary", json!({})),
            ("burn__hotspots", json!({})),
            ("burn__overhead", json!({ "project": project })),
            (
                "burn__overheadTrim",
                json!({ "project": project, "includeDiff": false }),
            ),
            ("burn__compare", json!({ "models": ["one", "two"] })),
        ];
        for (name, args) in calls {
            let result = server.call_tool(name, &args).expect("known tool");
            let payload = assert_tool_success(&result);
            if name == "burn__sessionCost" {
                assert_eq!(
                    payload["note"],
                    "no session id provided and server was not registered with one"
                );
            }
            assert_eq!(payload["ledgerFreshness"]["lastWriteAtMs"], Value::Null);
            assert_eq!(payload["ledgerFreshness"]["stale"], json!(true));
        }
    }

    #[test]
    fn freshness_errors_preserve_successful_tool_results() {
        let (server, home, _project) = fixture_server();
        let tools = ["burn__sessionCost", "burn__fingerprint", "burn__summary"];
        let mut expected = Vec::new();
        for name in tools {
            let result = server.call_tool(name, &json!({})).unwrap();
            let mut payload = assert_tool_success(&result).clone();
            payload.as_object_mut().unwrap().remove("ledgerFreshness");
            expected.push(tool_output(&payload));
        }
        let conn = rusqlite::Connection::open(home.path().join("burn.sqlite")).unwrap();
        conn.execute("ALTER TABLE archive_state DROP COLUMN last_write_at_ms", [])
            .unwrap();
        assert!(server.handle.ledger_freshness().is_err());
        for (name, expected) in tools.into_iter().zip(expected) {
            let result = server.call_tool(name, &json!({})).unwrap();
            assert_eq!(result, expected, "primary response changed for {name}");
        }
    }
}
