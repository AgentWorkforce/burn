//! Map relayhistory [`SessionEvidence`] onto burn's [`SessionRecords`].
//!
//! relayhistory captures what the harness wrote; burn decides what it
//! means. Most counters come from raw usage. Grok's normalized requests
//! already account for overlap between its turn and inference streams.

use std::collections::{BTreeSet, HashMap, HashSet};

use ai_hist::{BlockKind, Message, Role, SessionEvidence, SessionRequest, Source};
use serde_json::Value;

use self::tools::{apply_edit_hashes, extract_files_touched, pick_target};
use super::usage::usage_from_raw;
use super::{Billing, SessionRecords};
use crate::reader::classifier::{classify_activity, ClassificationInput};
use crate::reader::hash::args_hash;
use crate::reader::types::{
    Coverage, Fidelity, RelationshipSourceKind, RelationshipType, SessionRelationshipRecord,
    SourceKind, StopReason, ToolCall, ToolResultEventRecord, ToolResultEventSource,
    ToolResultStatus, TurnRecord, UsageGranularity,
};
use crate::reader::{resolve_project, RequestIdLookup, TurnKey};
use crate::util::time::format_iso_ms;

mod claude;
mod codex;
mod content;
mod copilot;
mod opencode;
mod tools;

pub(crate) fn source_kind(source: Source) -> Option<SourceKind> {
    match source {
        Source::Claude => Some(SourceKind::ClaudeCode),
        Source::Codex => Some(SourceKind::Codex),
        Source::OpenCode => Some(SourceKind::Opencode),
        Source::Copilot => Some(SourceKind::CopilotCli),
        Source::Cursor => Some(SourceKind::Cursor),
        Source::Grok => Some(SourceKind::Grok),
        _ => None,
    }
}

/// Burn's record set for one session, read against `billing`. Sources burn
/// does not account for yield empty records.
pub(crate) fn records_from_evidence(ev: &SessionEvidence, billing: &Billing) -> SessionRecords {
    let mut records = records_for_source(ev, billing);
    if let Some(key) = canonical_project(&ev.session) {
        let inherited = ev.session.project_key_method.as_deref() == Some("inherited");
        for turn in &mut records.turns {
            // A delegated session belongs to its parent. A captured remote
            // describes the starting checkout, but a task may switch repos.
            let changed_cwd = matches!(
                (&turn.project, &ev.session.cwd),
                (Some(project), Some(cwd)) if std::path::Path::new(project) != std::path::Path::new(cwd)
            );
            if inherited || !changed_cwd || turn.project_key.is_none() {
                turn.project_key = Some(key.to_owned());
            }
        }
    }
    records
}

pub(crate) fn canonical_project(session: &ai_hist::CatalogSession) -> Option<&str> {
    session.project_key.as_deref().filter(|_| {
        matches!(
            session.project_key_method.as_deref(),
            Some("inherited" | "remote")
        )
    })
}

fn records_for_source(ev: &SessionEvidence, billing: &Billing) -> SessionRecords {
    let Some(source) = source_kind(ev.session.source) else {
        return SessionRecords::default();
    };
    if source == SourceKind::Codex {
        return codex::records(ev, billing);
    }
    let session_id = ev.session.session_id.clone();
    let ctx = Context::new(ev, source);

    let mut records = SessionRecords {
        turns: ctx.turns(),
        ..Default::default()
    };
    records.content = ctx.content(&records.turns);
    records.tool_result_events = ctx.tool_result_events();
    records.relationships = vec![SessionRelationshipRecord {
        v: 1,
        source: relationship_source(source),
        session_id: session_id.clone(),
        related_session_id: None,
        relationship_type: RelationshipType::Root,
        ts: ev.session.first_activity_ms.map(format_iso_ms),
        source_session_id: None,
        source_version: ev
            .messages
            .iter()
            .find_map(|m| m.agent_version.clone())
            .or_else(|| ev.session.agent_version.clone()),
        parent_tool_use_id: None,
        agent_id: None,
        subagent_type: None,
        description: None,
    }];
    records.request_id_lookup = ctx.request_ids(&records.turns);
    match source {
        SourceKind::Opencode => opencode::refine(&ctx, &mut records),
        SourceKind::CopilotCli => copilot::refine(&ctx, &mut records),
        SourceKind::Grok => {
            records.relationships.extend(grok_relationships(ev));
            reconcile_grok_requests(&ctx, &mut records);
        }
        SourceKind::Cursor => {}
        _ => claude::refine(&ctx, &mut records),
    }
    records
}

/// Relayhistory demotes a superseded breakdown to `turn_usage`. A context
/// snapshot has no breakdown to demote, so check its recorded turn window
/// against the session's measured unified events. Keep chat and tools in both
/// cases, but count only the log's inferences as requests.
fn reconcile_grok_requests(ctx: &Context<'_>, records: &mut SessionRecords) {
    let measured: BTreeSet<_> = ctx
        .ev
        .messages
        .iter()
        .filter(|m| {
            m.usage
                .as_ref()
                .is_some_and(|u| u.accounting == ai_hist::UsageAccounting::PerRequest)
        })
        .flat_map(|m| &m.blocks)
        .filter(|block| block.raw_kind.as_deref() == Some("unified_log_usage"))
        .map(|block| block.ts_ms)
        .collect();
    let superseded: HashSet<_> = ctx
        .ev
        .messages
        .iter()
        .filter_map(|message| {
            let raw = serde_json::from_str::<Value>(message.raw_usage()?).ok()?;
            if !covered_grok_turn(&raw, &measured) {
                return None;
            }
            ctx.turn_id_of.get(message.message_id.as_deref()?)
        })
        .collect();
    if superseded.is_empty() {
        return;
    }
    for turn in &mut records.turns {
        if superseded.contains(&turn.message_id) {
            turn.request_count = Some(0);
        }
    }
    let mut inferences = records.inferences();
    inferences.retain(|i| !superseded.contains(&i.turn_id));
    records.inferences = Some(inferences);
}

fn covered_grok_turn(raw: &Value, measured: &BTreeSet<i64>) -> bool {
    if measured.is_empty() || raw["source"] != "updates.jsonl" || raw.get("usage").is_some() {
        return false;
    }
    if let Some(previous) = raw.get("turn_usage") {
        // A demoted breakdown must itself contain valid Grok counters.
        let prior = serde_json::json!({ "usage": previous });
        return matches!(ai_hist::normalize_usage("grok", &prior), Ok(Some(_)));
    }
    if raw.get("context_total_tokens").is_none() {
        return false;
    }
    let (Some(start), Some(end)) = (raw["turn_start_ms"].as_i64(), raw["turn_end_ms"].as_i64())
    else {
        return false;
    };
    start <= end && measured.range(start..=end).next().is_some()
}

fn relationship_source(source: SourceKind) -> RelationshipSourceKind {
    match source {
        SourceKind::Opencode => RelationshipSourceKind::Opencode,
        SourceKind::CopilotCli => RelationshipSourceKind::CopilotCli,
        SourceKind::Cursor => RelationshipSourceKind::Cursor,
        SourceKind::Grok => RelationshipSourceKind::Grok,
        _ => RelationshipSourceKind::ClaudeCode,
    }
}

/// Only a resolved delegation identifies another session. An unlinked
/// Task remains a tool call, never a synthetic child.
fn grok_relationships(
    ev: &SessionEvidence,
) -> impl Iterator<Item = SessionRelationshipRecord> + '_ {
    ev.relationships.iter().filter_map(|edge| {
        let child = edge.child_session_id.as_ref()?;
        if edge.relationship != "delegated" || edge.parent_session_id == *child {
            return None;
        }
        Some(SessionRelationshipRecord {
            v: 1,
            source: RelationshipSourceKind::NativeGrok,
            session_id: child.clone(),
            related_session_id: Some(edge.parent_session_id.clone()),
            relationship_type: RelationshipType::Subagent,
            ts: edge.spawned_at_ms.map(format_iso_ms),
            source_session_id: None,
            source_version: None,
            parent_tool_use_id: None,
            agent_id: None,
            subagent_type: edge.child_agent_type.clone(),
            description: edge.child_agent_name.clone(),
        })
    })
}

/// Indexes over one session's evidence.
pub(super) struct Context<'a> {
    ev: &'a SessionEvidence,
    source: SourceKind,
    by_id: HashMap<&'a str, &'a Message>,
    /// Burn turns in order, one per request.
    units: Vec<Unit<'a>>,
    /// relayhistory message id → burn turn message id.
    turn_id_of: HashMap<&'a str, String>,
    errored: HashSet<&'a str>,
}

impl<'a> Context<'a> {
    fn new(ev: &'a SessionEvidence, source: SourceKind) -> Self {
        let by_id: HashMap<&str, &Message> = ev
            .messages
            .iter()
            .filter_map(|m| Some((m.message_id.as_deref()?, m)))
            .collect();
        let units = units(ev, &by_id);
        let mut turn_id_of = HashMap::new();
        for unit in &units {
            for id in &unit.request.message_ids {
                turn_id_of.insert(id.as_str(), unit.id.clone());
            }
        }
        let errored = ev
            .tool_results
            .iter()
            .filter(|r| r.result_status.as_deref() == Some("errored"))
            .filter_map(|r| r.tool_use_id.as_deref())
            .collect();
        Self {
            ev,
            source,
            by_id,
            units,
            turn_id_of,
            errored,
        }
    }

    fn session_id(&self) -> &str {
        &self.ev.session.session_id
    }

    fn turns(&self) -> Vec<TurnRecord> {
        let mut turns = Vec::new();
        for (index, unit) in self.units.iter().enumerate() {
            let message_ids = &unit.request.message_ids;
            let messages: Vec<&Message> = message_ids
                .iter()
                .filter_map(|id| self.by_id.get(id.as_str()).copied())
                .collect();
            let Some(first) = messages.first() else {
                continue;
            };
            let raw = messages.iter().rev().find_map(|m| m.raw_usage());
            let (usage, coverage) = match self.source {
                SourceKind::Grok => super::usage::grok_request(unit.request.usage.as_ref()),
                _ => usage_from_raw(self.source, raw),
            };
            let tool_calls = self.tool_calls(message_ids);
            let files_touched = extract_files_touched(&tool_calls);
            let mut turn = TurnRecord {
                v: 1,
                source: self.source,
                session_id: self.session_id().to_string(),
                session_path: self
                    .ev
                    .session
                    .raw_path
                    .as_ref()
                    .map(|p| p.to_string_lossy().into_owned()),
                message_id: unit.id.clone(),
                turn_index: index as u64,
                request_count: None,
                ts: format_iso_ms(first.ts_ms),
                model: unit.request.model.clone().unwrap_or_default(),
                project: None,
                project_key: None,
                usage,
                tool_calls,
                files_touched: (!files_touched.is_empty()).then_some(files_touched),
                subagent: None,
                stop_reason: messages
                    .iter()
                    .rev()
                    .find_map(|m| m.stop_reason.as_deref())
                    .map(|s| StopReason::from_wire(s).unwrap_or(StopReason::Silent)),
                activity: None,
                retries: None,
                has_edits: None,
                fidelity: Some(Fidelity::new(
                    UsageGranularity::PerTurn,
                    self.coverage(coverage),
                )),
                reasoning: None,
            };
            if let Some(cwd) = first.cwd.as_deref().or(self.ev.session.cwd.as_deref()) {
                let resolved = resolve_project(cwd);
                turn.project = Some(resolved.project);
                turn.project_key = resolved.project_key;
            }
            self.classify(&mut turn, &messages);
            turns.push(turn);
        }
        turns
    }

    fn coverage(&self, counters: Coverage) -> Coverage {
        if matches!(self.source, SourceKind::Grok | SourceKind::Cursor) {
            return Coverage {
                has_tool_calls: self.ev.loaded.contains(&ai_hist::EvidenceKind::ToolCall),
                has_tool_result_events: !self.ev.tool_results.is_empty(),
                has_session_relationships: self
                    .ev
                    .loaded
                    .contains(&ai_hist::EvidenceKind::Relationship),
                has_raw_content: self.ev.include_text,
                ..counters
            };
        }
        Coverage {
            has_tool_calls: true,
            has_tool_result_events: true,
            has_session_relationships: true,
            has_raw_content: true,
            ..counters
        }
    }

    fn tool_calls(&self, message_ids: &[String]) -> Vec<ToolCall> {
        let ids: HashSet<&str> = message_ids.iter().map(String::as_str).collect();
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for call in &self.ev.tool_calls {
            if !call.message_id.as_deref().is_some_and(|m| ids.contains(m)) {
                continue;
            }
            if !seen.insert(call.tool_use_id.as_str()) {
                continue;
            }
            let input = call
                .args
                .clone()
                .unwrap_or(Value::Object(Default::default()));
            let (name, target) = match self.source {
                SourceKind::Cursor | SourceKind::Grok => {
                    tools::canonical_target(&call.name, &input)
                }
                _ => (call.name.clone(), pick_target(&call.name, &input)),
            };
            let mut tool_call = ToolCall {
                id: call.tool_use_id.clone(),
                name,
                target,
                args_hash: args_hash(&input),
                is_error: self
                    .errored
                    .contains(call.tool_use_id.as_str())
                    .then_some(true),
                edit_pre_hash: None,
                edit_post_hash: None,
                skill_name: None,
                replaced_tools: None,
                collapsed_calls: None,
            };
            apply_edit_hashes(&mut tool_call, &input);
            out.push(tool_call);
        }
        out
    }

    /// Activity, retries, and edit flag from the turn's own text plus the
    /// user prompt that rooted it.
    fn classify(&self, turn: &mut TurnRecord, messages: &[&Message]) {
        let mut parts = Vec::new();
        if let Some(prompt) = messages.first().and_then(|m| self.root_prompt_text(m)) {
            parts.push(prompt);
        }
        let assistant = text_of(messages.iter().copied(), BlockKind::Text);
        if !assistant.is_empty() {
            parts.push(assistant);
        }
        let text = parts.join("\n");
        let has_failed_tool = turn
            .tool_calls
            .iter()
            .any(|tc| self.errored.contains(tc.id.as_str()));
        let result = classify_activity(ClassificationInput {
            tool_calls: &turn.tool_calls,
            text: &text,
            has_failed_tool,
            reasoning_tokens: turn.usage.reasoning,
        });
        turn.activity = Some(result.activity);
        turn.retries = Some(result.retries);
        turn.has_edits = Some(result.has_edits);
    }

    /// Text of the nearest ancestor user message that carries prompt text.
    fn root_prompt_text(&self, start: &Message) -> Option<String> {
        let mut seen = HashSet::new();
        let mut cursor = start.parent_id.as_deref();
        while let Some(id) = cursor {
            if !seen.insert(id) {
                return None;
            }
            let message = self.by_id.get(id)?;
            if message.role == Role::User {
                let text = text_of(std::iter::once(*message), BlockKind::Text);
                if !text.is_empty() {
                    return Some(text);
                }
            }
            cursor = message.parent_id.as_deref();
        }
        None
    }

    fn tool_result_events(&self) -> Vec<ToolResultEventRecord> {
        self.ev
            .tool_results
            .iter()
            .map(|r| ToolResultEventRecord {
                v: 1,
                source: self.source,
                session_id: self.session_id().to_string(),
                message_id: r.message_id.clone(),
                tool_use_id: r.tool_use_id.clone().unwrap_or_default(),
                call_index: r.call_index.map(|i| i as u64),
                event_index: r.event_index.unwrap_or_default() as u64,
                ts: Some(format_iso_ms(r.ts_ms)),
                status: result_status(r.result_status.as_deref()),
                event_source: result_source(r.event_source.as_deref()),
                content_length: r.text_bytes.map(|b| b as u64),
                output_bytes: r.payload_bytes.map(|b| b as u64),
                output_truncated: r.payload_truncated,
                content_hash: r.payload_hash.clone(),
                is_error: (r.result_status.as_deref() == Some("errored")).then_some(true),
                usage: None,
                usage_attribution: None,
                subagent_session_id: r.subagent_session_id.clone(),
                agent_id: r.agent_id.clone(),
                replaced_tools: None,
                collapsed_calls: None,
            })
            .collect()
    }

    fn request_ids(&self, turns: &[TurnRecord]) -> RequestIdLookup {
        let mut lookup = RequestIdLookup::new();
        for turn in turns {
            let request_id = self
                .ev
                .messages
                .iter()
                .filter(|m| {
                    m.message_id
                        .as_deref()
                        .and_then(|id| self.turn_id_of.get(id))
                        == Some(&turn.message_id)
                })
                .find_map(|m| m.request_id.clone());
            if let Some(request_id) = request_id.filter(|r| !r.is_empty()) {
                lookup.insert(TurnKey::for_turn(turn), request_id);
            }
        }
        lookup
    }
}

struct Unit<'a> {
    id: String,
    request: &'a SessionRequest,
}

fn units<'a>(ev: &'a SessionEvidence, by_id: &HashMap<&str, &'a Message>) -> Vec<Unit<'a>> {
    ev.requests
        .iter()
        .map(|request| Unit {
            id: turn_message_id(&request.message_ids, by_id),
            request,
        })
        .collect()
}

/// Burn's turn id for a request: the provider message id when the harness
/// writes one, else relayhistory's first message id.
fn turn_message_id(message_ids: &[String], by_id: &HashMap<&str, &Message>) -> String {
    let first = message_ids.first().and_then(|id| by_id.get(id.as_str()));
    first
        .and_then(|m| m.provider_message_id.clone())
        .or_else(|| first.and_then(|m| m.message_id.clone()))
        .unwrap_or_default()
}

fn text_of<'m>(messages: impl Iterator<Item = &'m Message>, kind: BlockKind) -> String {
    let mut parts = Vec::new();
    for message in messages {
        for block in &message.blocks {
            if block.kind == kind {
                if let Some(text) = block.text.as_deref().filter(|t| !t.is_empty()) {
                    parts.push(text.to_string());
                }
            }
        }
    }
    parts.join("\n")
}

/// A tool result's status as relayhistory recorded it.
fn result_status(raw: Option<&str>) -> ToolResultStatus {
    match raw {
        Some("errored") => ToolResultStatus::Errored,
        Some("completed") => ToolResultStatus::Completed,
        Some("running") => ToolResultStatus::Running,
        Some("cancelled") => ToolResultStatus::Cancelled,
        _ => ToolResultStatus::Unknown,
    }
}

/// The record a tool result event came from.
fn result_source(raw: Option<&str>) -> ToolResultEventSource {
    match raw {
        Some("subagent_notification") => ToolResultEventSource::SubagentNotification,
        Some("function_call_output") => ToolResultEventSource::FunctionCallOutput,
        _ => ToolResultEventSource::ToolResult,
    }
}

#[cfg(test)]
mod result_tests {
    use super::*;

    #[test]
    fn malformed_grok_breakdowns_do_not_suppress_a_request() {
        use serde_json::json;
        let measured = BTreeSet::from([1000]);
        for previous in [
            Value::Null,
            json!({}),
            json!("bad"),
            json!({"unrecognized": 3}),
            json!({"inputTokens": -1}),
            json!({"outputTokens": "bad"}),
        ] {
            let raw = json!({
                "source": "updates.jsonl", "turn_usage": previous,
                "context_total_tokens": 500, "turn_start_ms": 900, "turn_end_ms": 1100,
            });
            assert!(!covered_grok_turn(&raw, &measured), "{raw}");
        }
    }

    #[test]
    fn result_statuses_and_sources_read_as_recorded() {
        let statuses = [
            (Some("errored"), ToolResultStatus::Errored),
            (Some("completed"), ToolResultStatus::Completed),
            (Some("running"), ToolResultStatus::Running),
            (Some("cancelled"), ToolResultStatus::Cancelled),
            (Some("weird"), ToolResultStatus::Unknown),
            (None, ToolResultStatus::Unknown),
        ];
        for (raw, status) in statuses {
            assert_eq!(result_status(raw), status, "{raw:?}");
        }
        let sources = [
            (
                Some("subagent_notification"),
                ToolResultEventSource::SubagentNotification,
            ),
            (
                Some("function_call_output"),
                ToolResultEventSource::FunctionCallOutput,
            ),
            (Some("tool_result"), ToolResultEventSource::ToolResult),
            (None, ToolResultEventSource::ToolResult),
        ];
        for (raw, source) in sources {
            assert_eq!(result_source(raw), source, "{raw:?}");
        }
    }
}
