//! Codex stores a task as one turn even when it spans many context windows.
//! Reconcile its request rows before a report projects the request count
//! onto a task denominator. The tariff and the resulting bills are local
//! to that report, so a pricing override applies without a ledger rebuild.

use super::{HashMap, PricingTable, SourceKind};
use crate::analyze::cost::{context_tier_for_usage, lookup_model_rate};
use crate::analyze::{
    cost_for_usage, sum_costs, CostBreakdown, CostForUsageOptions, ReasoningMode,
};
use crate::reader::{Inference, TurnRecord, Usage, UsageGranularity};
use crate::source::SessionRecords;

const REQUEST: CostForUsageOptions = CostForUsageOptions {
    source: Some(SourceKind::Codex),
    reasoning_mode: Some(ReasoningMode::IncludedInOutput),
    base_tier: false,
};

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TaskBill {
    pub(crate) cost: CostBreakdown,
    /// Already included in output. Used for the reasoning report only.
    pub(crate) reasoning_usd: f64,
}

impl PricingTable {
    pub(crate) fn codex_bill(&self, turn: &TurnRecord) -> Option<&TaskBill> {
        if turn.source != SourceKind::Codex {
            return None;
        }
        self.codex.get(&turn.session_id)?.get(&turn.message_id)
    }

    /// Linear rates need no request lookup. Small tasks cannot contain a
    /// request large enough to enter a higher tier.
    pub(crate) fn needs_requests(&self, turn: &TurnRecord) -> bool {
        turn.source == SourceKind::Codex
            && turn.request_count() > 1
            && !turn
                .fidelity
                .as_ref()
                .is_some_and(|f| f.granularity == UsageGranularity::PerSessionAggregate)
            && lookup_model_rate(&turn.model, Some(turn.source), self)
                .and_then(|rate| context_tier_for_usage(&turn.usage, rate))
                .is_some()
    }

    /// Direct session analysis uses the same evidence as a ledger read.
    pub(crate) fn with_requests(mut self, records: &SessionRecords) -> Self {
        let Some(requests) = &records.inferences else {
            return self;
        };
        let mut by_task = HashMap::<_, Vec<_>>::new();
        for row in requests {
            by_task
                .entry((&row.session_id, &row.turn_id))
                .or_default()
                .push(row);
        }
        for turn in &records.turns {
            if self.needs_requests(turn) {
                let rows = by_task
                    .remove(&(&turn.session_id, &turn.message_id))
                    .unwrap_or_default();
                self.price_task(turn, rows);
            }
        }
        self
    }

    pub(crate) fn price_task<'a>(
        &mut self,
        turn: &TurnRecord,
        rows: impl IntoIterator<Item = &'a Inference>,
    ) {
        // A stale or partial inference set cannot replace the canonical
        // token totals. Apply base tariffs to the unsplit aggregate.
        let bill = self.request_bill(turn, rows).or_else(|| {
            self.charge(
                &turn.model,
                &turn.usage,
                CostForUsageOptions {
                    base_tier: true,
                    ..REQUEST
                },
            )
        });
        if let Some(bill) = bill {
            self.codex
                .entry(turn.session_id.clone())
                .or_default()
                .insert(turn.message_id.clone(), bill);
        }
    }

    fn request_bill<'a>(
        &self,
        turn: &TurnRecord,
        rows: impl IntoIterator<Item = &'a Inference>,
    ) -> Option<TaskBill> {
        let mut remaining = turn.usage.clone();
        let mut costs = Vec::new();
        let mut reasoning_usd = 0.0;
        for row in rows {
            if row.source != turn.source
                || row.session_id != turn.session_id
                || row.turn_id != turn.message_id
                || row.model != turn.model
            {
                return None;
            }
            deduct(&mut remaining, &row.usage)?;
            let bill = self.charge(&row.model, &row.usage, REQUEST)?;
            reasoning_usd += bill.reasoning_usd;
            costs.push(bill.cost);
        }
        if u64::try_from(costs.len()).ok()? != turn.request_count() || remaining != Usage::default()
        {
            return None;
        }
        let mut cost = sum_costs(costs);
        cost.model = turn.model.clone().into();
        Some(TaskBill {
            cost,
            reasoning_usd,
        })
    }

    fn charge(&self, model: &str, usage: &Usage, options: CostForUsageOptions) -> Option<TaskBill> {
        let cost = cost_for_usage(usage, model, self, options)?;
        let reasoning_usd = if usage.reasoning == 0 {
            0.0
        } else {
            // Keep the same input context, but isolate the output tokens
            // spent on reasoning at this request's own output tariff.
            let reasoning = Usage {
                output: usage.reasoning.min(usage.output),
                ..usage.clone()
            };
            cost_for_usage(&reasoning, model, self, options)?.output
        };
        Some(TaskBill {
            cost,
            reasoning_usd,
        })
    }
}

fn deduct(remaining: &mut Usage, used: &Usage) -> Option<()> {
    remaining.input = remaining.input.checked_sub(used.input)?;
    remaining.output = remaining.output.checked_sub(used.output)?;
    remaining.reasoning = remaining.reasoning.checked_sub(used.reasoning)?;
    remaining.cache_read = remaining.cache_read.checked_sub(used.cache_read)?;
    remaining.cache_create_5m = remaining
        .cache_create_5m
        .checked_sub(used.cache_create_5m)?;
    remaining.cache_create_1h = remaining
        .cache_create_1h
        .checked_sub(used.cache_create_1h)?;
    Some(())
}
