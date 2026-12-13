use super::*;

mod compute;
mod finding_kinds;
mod projects;
pub(crate) use compute::{
    detect_hotspots, hotspots_attribution, HotspotDetections, HotspotEnvironment,
    HotspotSideRecords, SessionDetail,
};
pub(crate) use finding_kinds::default_hotspots_finding_kinds;

// ---------------------------------------------------------------------------
// hotspots — discriminated union
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HotspotsGroupBy {
    Attribution,
    /// Partition attribution or findings by project.
    Project,
    Bash,
    BashVerb,
    File,
    Subagent,
    Findings,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HotspotsOptions {
    pub session: Option<String>,
    pub project: Option<String>,
    pub since: Option<String>,
    pub group_by: Option<HotspotsGroupBy>,
    pub patterns: Option<Vec<String>>,
    /// Restrict to turns whose `enrichment.workflowId` matches.
    pub workflow: Option<String>,
    /// Restrict to turns whose derived provider is in the given set
    /// (case-insensitive). `None` / empty = no provider filter.
    pub provider: Option<Vec<String>>,
    /// Session context-to-output ratio that triggers the independent
    /// `context-output-ratio` finding. Defaults to 382:1 (inclusive).
    pub context_output_ratio_threshold: Option<f64>,
    /// Minimum context tokens a session must consume before ratio findings
    /// apply. Defaults to 1,000,000; zero disables the volume floor.
    pub context_output_min_tokens: Option<u64>,
    pub ledger_home: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HotspotsSessionTotal {
    pub session_id: String,
    pub grand_cost: f64,
    pub attributed_cost: f64,
    pub unattributed_cost: f64,
    pub attribution_method: AttributionMethod,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HotspotsFidelityBlock {
    pub analyzed: u64,
    pub excluded: u64,
    /// Aggregate fidelity summary for the matched-window turns. Stored as a
    /// `serde_json::Value` because older hotspot result shapes already exposed
    /// this JSON block directly.
    pub summary: serde_json::Value,
    pub refused: bool,
    /// Per-source coverage-gap breakdown. Computed in the same pass as the
    /// eligible/excluded split so CLI/MCP renderers don't need to re-walk the
    /// ledger to recover *which* sources contributed excluded turns. Not
    /// serialized — the JSON contract owns the aggregate counts above; this
    /// is an in-process renderer aid.
    #[serde(skip)]
    pub excluded_by_source: HotspotsExcludedBreakdown,
}

/// Per-source breakdown of turns that failed the hotspots coverage gate.
/// Sources are keyed by their wire string (e.g. `claude`, `codex`,
/// `opencode`) so the renderer can produce stable ordering without a second
/// ledger walk. See `HotspotsFidelityBlock::excluded_by_source`.
#[derive(Debug, Clone, Default)]
pub struct HotspotsExcludedBreakdown {
    pub sources: BTreeMap<String, HotspotsExcludedSourceRow>,
}

#[derive(Debug, Clone, Default)]
pub struct HotspotsExcludedSourceRow {
    pub count: u64,
    /// Distinct missing-coverage labels (e.g. `tool-call records`,
    /// `tool-result events`).
    pub missing: BTreeSet<String>,
    /// Distinct granularity buckets observed on excluded turns from this
    /// source.
    pub granularities: BTreeSet<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum HotspotsResult {
    /// Separate project reports for the selected window.
    #[serde(rename = "project")]
    Project {
        /// Projects ordered by decreasing token usage.
        rows: Vec<HotspotsProject>,
    },
    #[serde(rename = "attribution")]
    Attribution(Box<HotspotsAttributionResult>),
    #[serde(rename = "bash")]
    Bash {
        rows: Vec<BashAggregation>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refused: Option<bool>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            rename = "refusalReason"
        )]
        refusal_reason: Option<String>,
    },
    #[serde(rename = "bash-verb")]
    BashVerb {
        rows: Vec<BashVerbAggregation>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refused: Option<bool>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            rename = "refusalReason"
        )]
        refusal_reason: Option<String>,
    },
    #[serde(rename = "file")]
    File {
        rows: Vec<FileAggregation>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refused: Option<bool>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            rename = "refusalReason"
        )]
        refusal_reason: Option<String>,
    },
    #[serde(rename = "subagent")]
    Subagent {
        rows: Vec<SubagentAggregation>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refused: Option<bool>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            rename = "refusalReason"
        )]
        refusal_reason: Option<String>,
    },
    #[serde(rename = "findings")]
    Findings {
        findings: Vec<WasteFinding>,
        summary: serde_json::Value,
    },
}

/// A separate attribution or findings report within each project.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HotspotsProject {
    /// Canonical project key or fallback project path.
    pub project: String,
    /// Token usage summed over all matched turns in this project.
    pub total_tokens: u64,
    /// Unknown if any contributing turn lacks a price.
    pub total_cost: Option<f64>,
    /// Project-specific attribution or findings with independent coverage checks.
    pub report: HotspotsResult,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HotspotsAttributionResult {
    pub turns_analyzed: u64,
    pub grand_total: f64,
    pub attributed_total: f64,
    pub unattributed_total: f64,
    pub attribution_degraded: bool,
    pub sessions: Vec<HotspotsSessionTotal>,
    pub files: Vec<FileAggregation>,
    pub bash_verbs: Vec<BashVerbAggregation>,
    pub bash: Vec<BashAggregation>,
    pub subagents: Vec<SubagentAggregation>,
    pub mcp_servers: Vec<McpServerAggregation>,
    pub fidelity: HotspotsFidelityBlock,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal_reason: Option<String>,
}

impl LedgerHandle {
    pub fn hotspots(&self, opts: HotspotsOptions) -> Result<HotspotsResult> {
        let context_ratio = ContextOutputRatioConfig::from_hotspots_options(&opts)?;
        let mut q = build_query(
            opts.session.as_deref(),
            opts.project.as_deref(),
            opts.since.as_deref(),
        )?;
        if let Some(workflow) = opts.workflow.as_ref() {
            let mut enrichment = q.enrichment.unwrap_or_default();
            enrichment.insert("workflowId".to_string(), workflow.clone());
            q.enrichment = Some(enrichment);
        }
        let mut turns = collect_turns(self, &q)?;
        if let Some(filter) = normalize_provider_filter(opts.provider.clone()) {
            turns.retain(|t| {
                let provider = crate::analyze::provider_for(t).provider;
                filter.contains(&provider.to_ascii_lowercase())
            });
        }
        let pricing = pricing_for_turns(self, &turns)?;
        if opts.group_by == Some(HotspotsGroupBy::Project) {
            let mut charges = if opts.patterns.as_ref().is_none_or(Vec::is_empty) {
                projects::shared_session_charges(self, &turns, &q, &pricing)?
            } else {
                HashMap::new()
            };
            let mut groups = BTreeMap::<String, Vec<TurnRecord>>::new();
            for turn in turns {
                groups
                    .entry(project_label(&turn).to_owned())
                    .or_default()
                    .push(turn);
            }
            let mut rows = Vec::with_capacity(groups.len());
            for (project, group) in groups {
                let total_cost: Option<f64> = group
                    .iter()
                    .map(|t| cost_for_turn(t, &pricing).map(|c| c.total))
                    .sum();
                let report = match charges.remove(&project) {
                    Some(result) => compute::attribution_report(&group, None, || result),
                    None => self.hotspots_slice(&group, &q, &pricing, context_ratio, &opts)?,
                };
                rows.push(HotspotsProject {
                    project,
                    total_tokens: group
                        .iter()
                        .map(crate::session_metrics::turn_total_tokens)
                        .sum(),
                    total_cost,
                    report,
                });
            }
            rows.sort_by_key(|r| std::cmp::Reverse(r.total_tokens));
            return Ok(HotspotsResult::Project { rows });
        }
        self.hotspots_slice(&turns, &q, &pricing, context_ratio, &opts)
    }

    fn hotspots_slice(
        &self,
        turns: &[TurnRecord],
        q: &Query,
        pricing: &PricingTable,
        context_ratio: ContextOutputRatioConfig,
        opts: &HotspotsOptions,
    ) -> Result<HotspotsResult> {
        let group_by = opts.group_by;
        let patterns = opts.patterns.clone();
        let (mut user_turns, mut tool_result_events) =
            slice_side_records(self, turns, q.since.as_deref())?;
        let project_scoped = group_by == Some(HotspotsGroupBy::Project) || q.project.is_some();
        if project_scoped {
            compute::retain_project_records(turns, &mut user_turns, &mut tool_result_events);
        }
        let side = HotspotSideRecords {
            user_turns: &user_turns,
            tool_result_events: &tool_result_events,
            session_detail: None,
        };

        let wanted = match (group_by, patterns) {
            (Some(HotspotsGroupBy::Findings), Some(p)) if !p.is_empty() => p,
            (Some(HotspotsGroupBy::Findings), _) => default_hotspots_finding_kinds(),
            (_, Some(p)) if !p.is_empty() => p,
            _ => {
                let axis = group_by.filter(|g| *g != HotspotsGroupBy::Project);
                return Ok(hotspots_attribution(turns, &side, pricing, axis));
            }
        };
        let wanted: HashSet<String> = wanted.into_iter().collect();
        let ghost_surface = if wanted.contains("ghost-surface") {
            Some(prompted_ghost_surface_inputs(self, turns, pricing)?)
        } else {
            None
        };
        let settings =
            if !wanted.contains("tool-output-bloat") || !uses_claude_settings(turns, opts) {
                Vec::new()
            } else if project_scoped {
                project_settings(turns)
            } else {
                claude_settings(
                    &crate::util::home_dir(),
                    &std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
                )
            };
        let detections = detect_hotspots(
            turns,
            &side,
            pricing,
            &HotspotEnvironment {
                settings: &settings,
                ghost_surface,
                cache_history: &if wanted.contains("cache-expiry") {
                    cache_state_before_window(self, turns, q)?
                } else {
                    Vec::new()
                },
                context_ratio: Some(context_ratio),
                wanted: &wanted,
            },
        );
        Ok(HotspotsResult::Findings {
            findings: detections.waste_findings(turns, pricing, &wanted),
            summary: fidelity_summary_to_value(&summarize_fidelity(turns)),
        })
    }
}

pub fn hotspots(opts: HotspotsOptions) -> Result<HotspotsResult> {
    let handle = open_with(opts.ledger_home.as_deref())?;
    handle.hotspots(HotspotsOptions {
        ledger_home: None,
        ..opts
    })
}

/// The user turns and tool-result events of the sessions `turns` belong to,
/// within `since`. Side records carry no stamp enrichment and no provider, so
/// the selected turns' sessions are what scope them to the requested slice.
fn slice_side_records(
    handle: &LedgerHandle,
    turns: &[TurnRecord],
    since: Option<&str>,
) -> Result<(
    Vec<UserTurnRecord>,
    Vec<crate::reader::ToolResultEventRecord>,
)> {
    let mut seen: HashSet<(SourceKind, &str)> = HashSet::new();
    let sessions: Vec<(SourceKind, &str)> = turns
        .iter()
        .map(|t| (t.source, t.session_id.as_str()))
        .filter(|key| seen.insert(*key))
        .collect();
    let mut user_turns = Vec::new();
    let mut tool_result_events = Vec::new();
    for (source, session_id) in sessions {
        let q = Query {
            session_id: Some(session_id.to_string()),
            source: Some(source),
            since: since.map(str::to_string),
            ..Default::default()
        };
        user_turns.extend(handle.inner.query_user_turns(&q)?);
        tool_result_events.extend(handle.inner.query_tool_result_events(&q)?);
    }
    Ok((user_turns, tool_result_events))
}

/// Retain the standalone configuration check on an empty ledger.
/// A scoped report needs evidence from the harness using the settings.
fn uses_claude_settings(turns: &[TurnRecord], opts: &HotspotsOptions) -> bool {
    if !turns.is_empty() {
        return turns.iter().any(|t| t.source == SourceKind::ClaudeCode);
    }
    opts.session.is_none()
        && opts.since.as_deref().is_none_or(str::is_empty)
        && opts.project.is_none()
        && normalize_provider_filter(opts.provider.clone()).is_none()
        && opts.workflow.is_none()
}

/// One project key may group multiple checkouts with different settings.
/// Resolve each distinct working directory once. A linked worktree has
/// its own settings, even when it shares the main checkout's Git config.
fn project_settings(turns: &[TurnRecord]) -> Vec<LoadedClaudeSettings> {
    let paths: Option<BTreeSet<_>> = turns
        .iter()
        .filter(|t| t.source == SourceKind::ClaudeCode)
        .map(|t| {
            t.project
                .as_deref()
                .map(Path::new)
                .filter(|p| p.is_absolute())
        })
        .collect();
    let Some(paths) = paths else {
        return Vec::new();
    };
    let mut roots = paths.into_iter().map(|path| {
        let cwd = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        crate::analyze::overhead::nearest_git_root(&cwd).unwrap_or(cwd)
    });
    let Some(root) = roots.next() else {
        return Vec::new();
    };
    if roots.any(|other| other != root) {
        return Vec::new();
    }
    claude_settings(&crate::util::home_dir(), &root)
}

/// Load user settings first, followed by the project override. A project
/// report uses the checkout root, an unscoped report the invoking directory.
pub(super) fn claude_settings(home: &Path, project_dir: &Path) -> Vec<LoadedClaudeSettings> {
    [
        load_claude_settings(home.join(".claude").join("settings.json")),
        load_claude_settings(project_claude_settings_path(project_dir)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Folds the coverage gap on `t` into the per-source breakdown. Mirrors
/// the CLI-side `describeExcluded` from `packages/cli/src/commands/hotspots.ts`
/// so callers can render the inline source clause without a second ledger
/// walk. Turns without `fidelity` are treated as best-effort full upstream
/// (`turn_passes_hotspots_coverage`) and never reach this function.
pub(crate) fn record_excluded_source(out: &mut HotspotsExcludedBreakdown, t: &TurnRecord) {
    let entry = out
        .sources
        .entry(t.source.wire_str().to_string())
        .or_default();
    entry.count += 1;
    if let Some(f) = t.fidelity.as_ref() {
        if !f.coverage.has_tool_calls {
            entry.missing.insert("tool-call records".to_string());
        }
        if !f.coverage.has_tool_result_events {
            entry.missing.insert("tool-result events".to_string());
        }
        entry
            .granularities
            .insert(f.granularity.wire_str().to_string());
    }
}

pub(crate) fn refused_for_group(
    group: HotspotsGroupBy,
    refusal: String,
    excluded_total: u64,
    summary_value: serde_json::Value,
    excluded_by_source: HotspotsExcludedBreakdown,
) -> HotspotsResult {
    match group {
        HotspotsGroupBy::Bash => HotspotsResult::Bash {
            rows: Vec::new(),
            refused: Some(true),
            refusal_reason: Some(refusal),
        },
        HotspotsGroupBy::BashVerb => HotspotsResult::BashVerb {
            rows: Vec::new(),
            refused: Some(true),
            refusal_reason: Some(refusal),
        },
        HotspotsGroupBy::File => HotspotsResult::File {
            rows: Vec::new(),
            refused: Some(true),
            refusal_reason: Some(refusal),
        },
        HotspotsGroupBy::Subagent => HotspotsResult::Subagent {
            rows: Vec::new(),
            refused: Some(true),
            refusal_reason: Some(refusal),
        },
        HotspotsGroupBy::Project => HotspotsResult::Project { rows: Vec::new() },
        HotspotsGroupBy::Findings => HotspotsResult::Findings {
            findings: Vec::new(),
            summary: summary_value,
        },
        HotspotsGroupBy::Attribution => {
            HotspotsResult::Attribution(Box::new(HotspotsAttributionResult {
                turns_analyzed: 0,
                grand_total: 0.0,
                attributed_total: 0.0,
                unattributed_total: 0.0,
                attribution_degraded: false,
                sessions: Vec::new(),
                files: Vec::new(),
                bash_verbs: Vec::new(),
                bash: Vec::new(),
                subagents: Vec::new(),
                mcp_servers: Vec::new(),
                fidelity: HotspotsFidelityBlock {
                    analyzed: 0,
                    excluded: excluded_total,
                    summary: summary_value,
                    refused: true,
                    excluded_by_source,
                },
                refused: Some(true),
                refusal_reason: Some(refusal),
            }))
        }
    }
}

pub(crate) fn parse_bash_verb(command: &str) -> Option<BashParse> {
    parse_bash_command(command)
}

pub(crate) fn fidelity_summary_to_value(s: &FidelitySummary) -> serde_json::Value {
    // Mirror the TS shape: { total, byClass, byGranularity, missingCoverage,
    // unknown }. The analyze type doesn't derive Serialize so build it here.
    let by_class: serde_json::Map<String, serde_json::Value> = s
        .by_class
        .iter()
        .map(|(k, v)| {
            let key = serde_json::to_value(k)
                .ok()
                .and_then(|x| x.as_str().map(str::to_string))
                .unwrap_or_default();
            (key, serde_json::Value::from(*v))
        })
        .collect();
    let by_granularity: serde_json::Map<String, serde_json::Value> = s
        .by_granularity
        .iter()
        .map(|(k, v)| {
            let key = serde_json::to_value(k)
                .ok()
                .and_then(|x| x.as_str().map(str::to_string))
                .unwrap_or_default();
            (key, serde_json::Value::from(*v))
        })
        .collect();
    let missing: serde_json::Map<String, serde_json::Value> = s
        .missing_coverage
        .iter()
        .map(|(k, v)| ((*k).to_string(), serde_json::Value::from(*v)))
        .collect();
    serde_json::json!({
        "total": s.total,
        "byClass": serde_json::Value::Object(by_class),
        "byGranularity": serde_json::Value::Object(by_granularity),
        "missingCoverage": serde_json::Value::Object(missing),
        "unknown": s.unknown,
    })
}

#[cfg(test)]
#[path = "hotspots_tests.rs"]
mod tests;
