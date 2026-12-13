//! Task-level comparison keeps the cost of each recorded segment at its
//! original tariff. Only query-local activity, bucket and edit outcomes
//! are grouped. The record count still drives the minimum-sample gate.

use super::*;
use crate::reader::classifier::RetryTracker;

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
    let mut segments = Vec::new();
    for t in turns.filter(|t| t.source == SourceKind::Codex) {
        let key = (t.session_id.as_str(), task_id(&t.message_id));
        if t.request_count() > 0 {
            first
                .entry(key)
                .or_insert_with(|| (t.ts.clone(), t.activity));
        }
        segments.push((key, &mut t.ts, &mut t.activity));
    }
    // A tool-only segment can even precede the first request. Keep all
    // evidence together before partitioning the comparison into buckets.
    for (key, ts, activity) in segments {
        if let Some((start, category)) = first.get(&key) {
            ts.clone_from(start);
            *activity = *category;
        }
    }
}

/// A task that used two models participates in both model averages, but
/// contributes once to the overall count. The caller has applied all
/// scope and fidelity filters already.
pub(super) fn count(per: CountUnit, turns: &mut [EnrichedTurn]) -> u64 {
    if per == CountUnit::Request {
        return turns.iter().map(|t| t.turn.request_count()).sum();
    }
    // Capture model participation before applying the overall denominator.
    // Afterwards an idle segment and a counted task's continuation both
    // have a zero count.
    let outcomes = model_tasks(turns);
    per.apply(turns.iter_mut().map(|t| &mut t.turn));
    let total = turns.iter().map(|t| t.turn.request_count()).sum();
    for outcome in outcomes {
        // A task with no measured requests can still have a recorded
        // outcome. Keep the outcome without inventing a request.
        let index = outcome.first.unwrap_or(outcome.first_seen);
        let representative = &mut turns[index].turn;
        representative.request_count = Some(u64::from(outcome.first.is_some()));
        representative.has_edits = Some(outcome.edits);
        representative.retries = Some(outcome.retries);
    }
    total
}

#[derive(Default)]
struct ModelTask {
    first_seen: usize,
    first: Option<usize>,
    edits: bool,
    retries: u64,
}

fn model_tasks(turns: &mut [EnrichedTurn]) -> Vec<ModelTask> {
    let mut groups = HashMap::<_, ModelTask>::new();
    let mut trackers = HashMap::<_, RetryTracker>::new();
    let mut active = std::collections::HashSet::new();
    for (index, row) in turns.iter_mut().enumerate() {
        let t = &mut row.turn;
        if t.source != SourceKind::Codex {
            continue;
        }
        // A different model can run the check between two edits. Observe
        // the whole task in ledger order and credit the model that re-edits.
        let task = (t.session_id.as_str(), task_id(&t.message_id));
        let retries = trackers.entry(task).or_default().count(&t.tool_calls);
        let outcome = groups.entry((task, &t.model)).or_insert_with(|| ModelTask {
            first_seen: index,
            ..Default::default()
        });
        if t.request_count() > 0 {
            active.insert(task);
            outcome.first.get_or_insert(index);
        }
        if t.has_edits.take() == Some(true) {
            // Older records can report retries despite incomplete tool lists.
            outcome.edits = true;
            outcome.retries = outcome
                .retries
                .saturating_add(retries.max(t.retries.unwrap_or_default()));
        }
    }
    // For a resumed task keep the outcomes of participating models.
    // A purely tool-only task has no such model to represent it.
    groups
        .into_iter()
        .filter_map(|((task, _), outcome)| {
            (outcome.first.is_some() || !active.contains(&task)).then_some(outcome)
        })
        .collect()
}
