//! Task-level comparison keeps the cost of each recorded segment at its
//! original tariff. Only query-local activity, bucket and edit outcomes
//! are grouped. The record count still drives the minimum-sample gate.

use super::*;

fn task_id(message: &str) -> &str {
    crate::source::codex_segment(message).map_or(message, |(id, _)| id)
}

/// Keep the task in one activity and one comparison bucket, even if it
/// resumed after the first visible segment. Ledger order breaks ties.
pub(super) fn align<'a>(per: CountUnit, turns: impl Iterator<Item = &'a mut TurnRecord>) {
    if per == CountUnit::Request {
        return;
    }
    let mut first = HashMap::new();
    for t in turns.filter(|t| t.source == SourceKind::Codex) {
        let key = (t.session_id.as_str(), task_id(&t.message_id));
        let (ts, activity) = first
            .entry(key)
            .or_insert_with(|| (t.ts.clone(), t.activity));
        t.ts.clone_from(ts);
        t.activity = *activity;
    }
}

/// A task that used two models participates in both model averages, but
/// contributes once to the overall count. The caller has applied all
/// scope and fidelity filters already.
pub(super) fn count(per: CountUnit, turns: &mut [EnrichedTurn]) -> u64 {
    per.apply(turns.iter_mut().map(|t| &mut t.turn));
    let total = turns.iter().map(|t| t.turn.request_count()).sum();
    if per == CountUnit::Turn {
        for indices in model_tasks(turns) {
            combine_edits(turns, &indices);
        }
    }
    total
}

fn model_tasks(turns: &[EnrichedTurn]) -> Vec<Vec<usize>> {
    let mut groups = HashMap::new();
    for (index, row) in turns.iter().enumerate() {
        let t = &row.turn;
        if t.source == SourceKind::Codex {
            let key = (&t.session_id, task_id(&t.message_id), &t.model);
            groups.entry(key).or_insert_with(Vec::new).push(index);
        }
    }
    groups.into_values().collect()
}

fn combine_edits(turns: &mut [EnrichedTurn], indices: &[usize]) {
    let Some((&first, rest)) = indices.split_first() else {
        return;
    };
    let mut edits = false;
    let mut retries = 0u64;
    for &index in indices {
        let t = &mut turns[index].turn;
        if t.has_edits.take() == Some(true) {
            edits = true;
            retries = retries.saturating_add(t.retries.unwrap_or_default());
        }
    }
    for &index in rest {
        turns[index].turn.request_count = Some(0);
    }
    if edits && !rest.is_empty() {
        // A retry can straddle two individually successful segments. Retain
        // recorded retries when older records have incomplete tool lists.
        let calls = indices
            .iter()
            .flat_map(|&index| &turns[index].turn.tool_calls);
        retries = retries.max(crate::reader::classifier::retries_across(calls));
    }
    let task = &mut turns[first].turn;
    task.request_count = Some(1);
    task.has_edits = Some(edits);
    task.retries = Some(retries);
}
