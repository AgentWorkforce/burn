//! Per-turn charging of tool results: the initial cost a turn pays for the
//! results it received, and the persistence cost of results still riding in
//! its cache read.

use super::ToolAttribution;
use crate::analyze::cost::CostBreakdown;
use crate::reader::TurnRecord;
use std::collections::{HashMap, HashSet};

pub(super) fn project(turn: &TurnRecord) -> &str {
    turn.project_key
        .as_deref()
        .or(turn.project.as_deref())
        .unwrap_or("(unknown project)")
}

/// A measured zero is still size evidence. A project with no measured
/// result keeps its own even split, regardless of who paid for the call.
pub(super) fn sized_projects<'a>(
    turns: &[&'a TurnRecord],
    sizes: &HashMap<String, u64>,
) -> HashSet<&'a str> {
    turns
        .iter()
        .filter(|t| t.tool_calls.iter().any(|c| sizes.contains_key(&c.id)))
        .map(|turn| project(turn))
        .collect()
}

/// Charge `pending` tool results to `turn`, which paid for them as new
/// content. Tokens are attributed whether or not the model is priced; cost
/// only when the paying turn itself is priced. Return its allocated USD.
pub(super) fn pay_initial(
    attributions: &mut [ToolAttribution],
    pending: &[usize],
    turn: &TurnRecord,
    bill: Option<&CostBreakdown>,
    sized: bool,
) -> f64 {
    let create = (turn.usage.cache_create_5m + turn.usage.cache_create_1h) as f64;
    let new_content = turn.usage.input as f64 + create;
    if pending.is_empty() || new_content <= 0.0 {
        return 0.0;
    }
    // USD this turn paid for new content, each cache-write TTL at its tariff.
    let new_content_cost = bill.map_or(0.0, |cost| cost.input + cost.cache_create);
    if !sized {
        // Even-split: with no per-result sizes, divide this turn's
        // (input + cacheCreate) evenly across the prior emit's tool calls.
        let k = pending.len() as f64;
        let cost = new_content_cost / k;
        for &i in pending {
            attributions[i].initial_tokens = new_content / k;
            attributions[i].initial_cost = cost;
            attributions[i].total_cost += cost;
        }
        return new_content_cost;
    }
    let sibling_total: f64 = pending
        .iter()
        .map(|&i| attributions[i].result_tokens as f64)
        .sum();
    if sibling_total <= 0.0 {
        return 0.0;
    }
    // Cap at what turn N+1 actually paid for new content — otherwise
    // multiple tool_results entering on the same turn could over-attribute
    // past the actual paid total.
    let cap = sibling_total.min(new_content);
    for &i in pending {
        let tokens = (attributions[i].result_tokens as f64 / sibling_total) * cap;
        let cost = (tokens / new_content) * new_content_cost;
        attributions[i].initial_cost = cost;
        attributions[i].initial_tokens = tokens;
        attributions[i].total_cost += cost;
    }
    (cap / new_content) * new_content_cost
}

/// Allocate `turn`'s cacheRead across the still-cached `riding` results by
/// size, so the sum never exceeds the actual cacheRead tokens. A result
/// drops out once the cacheRead falls below its size.
pub(super) fn pay_persistence(
    attributions: &mut [ToolAttribution],
    riding: &[usize],
    turn: &TurnRecord,
    bill: Option<&CostBreakdown>,
) -> f64 {
    let still_cached: Vec<usize> = riding
        .iter()
        .copied()
        .filter(|&i| {
            let rt = attributions[i].result_tokens;
            rt > 0 && turn.usage.cache_read >= rt
        })
        .collect();
    let active_total: f64 = still_cached
        .iter()
        .map(|&i| attributions[i].result_tokens as f64)
        .sum();
    if active_total <= 0.0 {
        return 0.0;
    }
    let cache_tokens = turn.usage.cache_read as f64;
    let allocatable = cache_tokens.min(active_total);
    let cache_cost = bill.map_or(0.0, |cost| cost.cache_read);
    for &i in &still_cached {
        let tokens = (attributions[i].result_tokens as f64 / active_total) * allocatable;
        let cost = (tokens / cache_tokens) * cache_cost;
        attributions[i].persistence_tokens += tokens;
        attributions[i].persistence_cost += cost;
        attributions[i].total_cost += cost;
        attributions[i].riding_turns += 1;
    }
    (allocatable / cache_tokens) * cache_cost
}
