//! Grouping axes and denominators for the ledger-backed reports.

use super::*;

/// Resolve task bills once, before grouping or projecting the count unit.
pub(super) fn priced_turns(
    handle: &LedgerHandle,
    enriched: &[EnrichedTurn],
) -> Result<(Vec<TurnRecord>, PricingTable)> {
    let turns = summary_turns_from_enriched(enriched);
    let pricing = pricing_for_turns(handle, &turns)?;
    Ok((turns, pricing))
}

/// Count one Codex task per turn, or its individual model calls (default).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CountUnit {
    /// Count each model request in a Codex task.
    #[default]
    Request,
    /// Count a Codex task once, even if it made several requests.
    Turn,
}

impl std::str::FromStr for CountUnit {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "request" => Ok(Self::Request),
            "turn" => Ok(Self::Turn),
            _ => Err("expected request or turn"),
        }
    }
}

fn task_id(message: &str) -> &str {
    crate::source::codex_segment(message).map_or(message, |(id, _)| id)
}

impl CountUnit {
    /// Count each task with unpriced spend once in this slice, even if its
    /// first request was priced or belongs to an earlier time bucket.
    fn unpriced(self, turns: &[TurnRecord], pricing: &PricingTable) -> (u64, Vec<String>) {
        let mut seen = HashSet::new();
        crate::analyze::cost::tally_unpriced_by(turns, pricing, |t| {
            if self != Self::Turn || t.source != SourceKind::Codex {
                return t.request_count();
            }
            u64::from(
                t.request_count() > 0
                    && seen.insert((t.session_id.as_str(), task_id(&t.message_id))),
            )
        })
    }

    /// Pricing gaps belong to each affected bucket. Count task starts across
    /// the whole window only after measuring each bucket's gaps.
    pub(super) fn apply_buckets(
        self,
        mut buckets: Vec<Vec<TurnRecord>>,
        pricing: &PricingTable,
    ) -> impl Iterator<Item = (Vec<TurnRecord>, u64)> {
        let unpriced: Vec<_> = buckets
            .iter()
            .map(|turns| self.unpriced(turns, pricing).0)
            .collect();
        self.apply(buckets.iter_mut().flatten());
        buckets.into_iter().zip(unpriced)
    }

    /// Project the denominator onto query-local records. A Copilot shutdown
    /// is still a settlement row, never a separate model call or task.
    pub(crate) fn apply<'a>(self, turns: impl Iterator<Item = &'a mut TurnRecord>) {
        if self == Self::Turn {
            // An idle Codex task can be billed in segments. Give its first
            // visible request-bearing segment the count. A repeated snapshot
            // with zero requests cannot claim it from a later segment.
            let mut seen = HashSet::new();
            for t in turns.filter(|t| t.source == SourceKind::Codex && t.request_count() > 0) {
                let task = task_id(&t.message_id);
                t.request_count = Some(u64::from(seen.insert((t.session_id.as_str(), task))));
            }
        }
    }
}

impl SummaryReportMode {
    pub(super) fn axis(&self) -> Option<SummaryGroupBy> {
        match self {
            Self::Grouped { by_provider: true } => Some(SummaryGroupBy::Provider),
            Self::Grouped { by_provider: false } => Some(SummaryGroupBy::Model),
            Self::ByProject => Some(SummaryGroupBy::Project),
            Self::ByHarness => Some(SummaryGroupBy::Harness),
            _ => None,
        }
    }
}

pub(super) fn rows_for_axis(
    turns: &[TurnRecord],
    pricing: &PricingTable,
    group_by: SummaryGroupBy,
) -> Result<Vec<UsageCostAggregateRow>> {
    Ok(match group_by {
        SummaryGroupBy::Provider => {
            aggregate_by_provider(turns, AggregateByProviderOptions::new(pricing))
                .into_iter()
                .map(summary_provider_to_aggregate_row)
                .collect()
        }
        SummaryGroupBy::Project => summary_aggregate_by_key(turns, pricing, project_label),
        SummaryGroupBy::Harness => {
            summary_aggregate_by_key(turns, pricing, |t| t.source.wire_str())
        }
        SummaryGroupBy::Model => summary_aggregate_by_key(turns, pricing, |t| {
            if t.model.is_empty() {
                "unknown"
            } else {
                &t.model
            }
        }),
        SummaryGroupBy::Tag => anyhow::bail!("tags require the enriched turn slice"),
    })
}

fn grouped_rows(
    enriched: &[EnrichedTurn],
    turns: &[TurnRecord],
    pricing: &PricingTable,
    opts: &SummaryReportOptions,
) -> Result<(
    SummaryGroupBy,
    Vec<Option<String>>,
    Vec<UsageCostAggregateRow>,
)> {
    if let Some(tag_key) = opts.group_by_tag.as_deref() {
        if !matches!(opts.mode, SummaryReportMode::Grouped { .. }) {
            anyhow::bail!("groupByTag cannot be combined with project or harness grouping");
        }
        let (rows, values) = summary_aggregate_by_tag(enriched, turns, tag_key, pricing);
        return Ok((SummaryGroupBy::Tag, values, rows));
    }
    let group_by = opts
        .mode
        .axis()
        .ok_or_else(|| anyhow::anyhow!("expected a grouped summary mode"))?;
    Ok((
        group_by,
        Vec::new(),
        rows_for_axis(turns, pricing, group_by)?,
    ))
}

pub(super) fn grouped_report(
    ledger: &crate::ledger::Ledger,
    opts: SummaryReportOptions,
    enriched: &[EnrichedTurn],
    mut turns: Vec<TurnRecord>,
    pricing: &PricingTable,
) -> Result<SummaryReport> {
    let requests = TurnRecord::total_requests(&turns);
    let (unpriced_turns, unpriced_models) = opts.per.unpriced(&turns, pricing);
    opts.per.apply(turns.iter_mut());
    let (group_by, tag_values, rows) = grouped_rows(enriched, &turns, pricing, &opts)?;
    let total_cost = sum_costs(rows.iter().map(|r| &r.cost));
    let fidelity = summarize_fidelity(&turns);
    let per_cell_fidelity = summary_per_cell_fidelity_to_value(&rows, group_by);
    let replacement_savings = summarize_replacement_savings(&turns, None);
    let quality = if opts.include_quality {
        Some(compute_summary_quality_for_turns(ledger, &turns)?)
    } else {
        None
    };
    let stop_reasons = StopReasonCounts::from_turns(&turns);
    let subagents = crate::source::summary_subagent_counts(&turns, ledger);
    Ok(SummaryReport::Grouped(SummaryGroupedReport {
        group_by,
        tag_key: opts.group_by_tag,
        tag_values,
        requests,
        turn_records: u64::try_from(turns.len())?,
        cost_per_request: crate::analyze::compare::cost_per_request(
            unpriced_models.is_empty().then_some(total_cost.total),
            requests,
        ),
        turn_count: TurnRecord::total_requests(&turns),
        context_efficiency: compute_context_efficiency_for_summary(&turns),
        rows,
        total_cost,
        fidelity,
        per_cell_fidelity,
        replacement_savings,
        stop_reasons,
        subagents,
        quality,
        unpriced_turns,
        unpriced_models,
        reasoning_efforts: crate::reasoning_effort_rows(&turns, pricing),
    }))
}
