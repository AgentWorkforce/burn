//! Tool-call attributes burn derives from a call's name and arguments: its
//! target, the content hashes an edit carries, and the files a turn touched.

use std::collections::HashSet;

use serde_json::Value;

use crate::reader::hash::content_hash;
use crate::reader::types::ToolCall;

/// Content hashes of the text an `Edit`/`NotebookEdit` replaces and writes,
/// or a `Write` writes.
pub(super) fn apply_edit_hashes(call: &mut ToolCall, input: &Value) {
    let Some(obj) = input.as_object() else {
        return;
    };
    let hash = |key: &str| obj.get(key).and_then(Value::as_str).map(content_hash);
    match call.name.as_str() {
        "Edit" | "NotebookEdit" => {
            call.edit_pre_hash = hash("old_string").or_else(|| hash("old_str"));
            call.edit_post_hash = hash("new_string").or_else(|| hash("new_str"));
        }
        "Write" => call.edit_post_hash = hash("content"),
        _ => {}
    }
}

fn mcp_tool_name(input: &Value) -> Option<String> {
    let field = |keys: &[&str]| {
        keys.iter()
            .filter_map(|key| input.get(key)?.as_str().map(str::trim))
            .find(|value| !value.is_empty())
    };
    let tool = field(&["toolName", "tool_name", "tool", "name"])?;
    if let Some((server, tool_name)) = tool.strip_prefix("mcp__").and_then(|s| s.split_once("__")) {
        if !server.is_empty() && !tool_name.is_empty() {
            return Some(tool.to_owned());
        }
    }
    let server = field(&["server", "serverName", "server_name"])?;
    Some(format!("mcp__{server}__{tool}"))
}

/// Cursor's namespaced tools and Grok's command and path arguments.
pub(super) fn canonical_target(name: &str, input: &Value) -> (String, Option<String>) {
    let name = name.strip_prefix("functions.").unwrap_or(name);
    if name == "CallMcpTool" {
        if let Some(qualified) = mcp_tool_name(input) {
            return (qualified, pick_target(name, input));
        }
    }
    let name = crate::reader::normalize_tool_name(name);
    let target = pick_target(name, input).or_else(|| {
        let keys: &[&str] = match name {
            "Read" | "Edit" | "Write" => &["path", "target_file", "relative_workspace_path"],
            "Bash" => &["cmd"],
            "Grep" | "WebFetch" => &["query"],
            _ => &[],
        };
        keys.iter()
            .find_map(|key| input.get(key)?.as_str().map(str::to_owned))
    });
    (name.to_owned(), target)
}

/// The argument that names what a call acts on.
pub(super) fn pick_target(name: &str, input: &Value) -> Option<String> {
    let obj = input.as_object()?;
    let s = |k: &str| obj.get(k).and_then(Value::as_str).map(str::to_string);
    match name {
        "Read" | "Edit" | "Write" | "NotebookEdit" => s("file_path"),
        "Bash" => s("command"),
        "Grep" | "Glob" => s("pattern"),
        "WebFetch" => s("url"),
        "Agent" | "Task" => s("subagent_type").or_else(|| s("description")),
        _ => s("file_path")
            .or_else(|| s("path"))
            .or_else(|| s("url"))
            .or_else(|| s("command")),
    }
}

/// Distinct file targets of the turn's file tools, in call order.
pub(super) fn extract_files_touched(tool_calls: &[ToolCall]) -> Vec<String> {
    let mut seen = HashSet::new();
    tool_calls
        .iter()
        .filter(|tc| matches!(tc.name.as_str(), "Read" | "Edit" | "Write" | "NotebookEdit"))
        .filter_map(|tc| tc.target.clone())
        .filter(|target| seen.insert(target.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(name: &str, target: Option<&str>) -> ToolCall {
        ToolCall {
            id: format!("{name}-id"),
            name: name.to_string(),
            target: target.map(str::to_string),
            args_hash: String::new(),
            is_error: None,
            edit_pre_hash: None,
            edit_post_hash: None,
            skill_name: None,
            replaced_tools: None,
            collapsed_calls: None,
        }
    }

    #[test]
    fn mcp_wrappers_keep_the_server_and_tool_when_known() {
        for input in [
            json!({"server": "docs", "toolName": "list_files"}),
            json!({"server_name": "docs", "tool_name": "list_files"}),
            json!({"server": "docs", "name": "list_files"}),
            json!({"tool": "mcp__docs__list_files"}),
        ] {
            assert_eq!(
                canonical_target("functions.CallMcpTool", &input).0,
                "mcp__docs__list_files"
            );
        }
        for input in [
            json!({"server": "docs"}),
            json!({"server": " ", "tool": "list_files"}),
        ] {
            assert_eq!(canonical_target("CallMcpTool", &input).0, "Mcp");
        }
    }

    #[test]
    fn targets_follow_the_tool_name() {
        let input = json!({"file_path": "/a", "command": "ls", "pattern": "p", "url": "u"});
        assert_eq!(pick_target("Read", &input).as_deref(), Some("/a"));
        assert_eq!(pick_target("Bash", &input).as_deref(), Some("ls"));
        assert_eq!(pick_target("Glob", &input).as_deref(), Some("p"));
        assert_eq!(pick_target("WebFetch", &input).as_deref(), Some("u"));
        let task = json!({"description": "d"});
        assert_eq!(pick_target("Task", &task).as_deref(), Some("d"));
        assert_eq!(
            pick_target("Other", &json!({"path": "/p"})).as_deref(),
            Some("/p")
        );
        assert_eq!(pick_target("Read", &json!("x")), None);
    }

    #[test]
    fn edits_carry_content_hashes() {
        let mut edit = call("Edit", None);
        apply_edit_hashes(&mut edit, &json!({"old_string": "a", "new_string": "b"}));
        assert_eq!(edit.edit_pre_hash, Some(content_hash("a")));
        assert_eq!(edit.edit_post_hash, Some(content_hash("b")));

        let mut write = call("Write", None);
        apply_edit_hashes(&mut write, &json!({"content": "c"}));
        assert_eq!(write.edit_pre_hash, None);
        assert_eq!(write.edit_post_hash, Some(content_hash("c")));

        let mut bash = call("Bash", None);
        apply_edit_hashes(&mut bash, &json!({"command": "ls"}));
        assert_eq!(bash.edit_post_hash, None);
    }

    #[test]
    fn files_touched_are_distinct_file_tool_targets() {
        let calls = [
            call("Read", Some("/a")),
            call("Edit", Some("/a")),
            call("Bash", Some("ls")),
            call("Write", Some("/b")),
            call("Read", None),
        ];
        assert_eq!(extract_files_touched(&calls), ["/a", "/b"]);
    }

    #[test]
    fn a_file_tool_targets_only_its_file_path() {
        for name in ["Read", "Edit", "Write", "NotebookEdit"] {
            let other_keys = json!({"path": "/elsewhere", "command": "ls"});
            assert_eq!(pick_target(name, &other_keys), None, "{name}");
            let named = json!({"file_path": "/src/lib.rs", "path": "/elsewhere"});
            assert_eq!(pick_target(name, &named).as_deref(), Some("/src/lib.rs"));
        }
    }
}
