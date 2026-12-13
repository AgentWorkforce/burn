//! Reconcile chat turns with relayhistory's measured Grok requests.

use super::*;
use ai_hist::{HydrateReport, HydrateStatus};
use std::collections::BTreeSet;

impl Billing {
    /// A timeless unified row covers every chat turn. Relayhistory assigns
    /// such a row the first activity time, indistinguishable from a real
    /// early inference on a direct evidence read. Only ask for the store's
    /// coverage verdict when this ambiguity can change a request count.
    pub(crate) fn grok_coverage(
        ev: &SessionEvidence,
        load: impl FnOnce() -> Option<HydrateReport>,
    ) -> bool {
        if ev.session.source != Source::Grok {
            return false;
        }
        let measured = measured_times(ev);
        if !ev
            .session
            .first_activity_ms
            .is_some_and(|t| measured.contains(&t))
        {
            return false;
        }
        let ambiguous = ev
            .messages
            .iter()
            .filter_map(|m| serde_json::from_str::<Value>(m.raw_usage()?).ok())
            .any(|raw| {
                raw["context_total_tokens"].as_u64().is_some() && !in_window(&raw, &measured)
            });
        if !ambiguous {
            return false;
        }
        // Both cached and fresh hydration report GROK_USAGE_PARTIAL if
        // any turn has only context. For unavailable local artifacts
        // keep conservative window matching on the stored evidence.
        let Some(report) = load() else {
            return false;
        };
        matches!(
            report.status,
            HydrateStatus::Hydrated | HydrateStatus::Unchanged | HydrateStatus::Updated
        ) && !report
            .diagnostics
            .iter()
            .any(|d| d.code == "GROK_USAGE_PARTIAL")
    }
}

/// Relayhistory demotes a superseded breakdown to `turn_usage`. A context
/// snapshot has no breakdown to demote, so check its recorded turn window
/// against the session's measured unified events. Keep chat and tools in both
/// cases, but count only the log's inferences as requests.
pub(super) fn reconcile(ctx: &Context<'_>, records: &mut SessionRecords, billing: &Billing) {
    let measured = measured_times(ctx.ev);
    let superseded: HashSet<_> = ctx
        .ev
        .messages
        .iter()
        .filter_map(|message| {
            let raw = serde_json::from_str::<Value>(message.raw_usage()?).ok()?;
            if !covered_grok_turn(&raw, &measured, billing) {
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

fn measured_times(ev: &SessionEvidence) -> BTreeSet<i64> {
    ev.messages
        .iter()
        .filter(|m| {
            m.usage
                .as_ref()
                .is_some_and(|u| u.accounting == ai_hist::UsageAccounting::PerRequest)
        })
        .flat_map(|m| &m.blocks)
        .filter(|block| block.raw_kind.as_deref() == Some("unified_log_usage"))
        .map(|block| block.ts_ms)
        .collect()
}

fn covered_grok_turn(raw: &Value, measured: &BTreeSet<i64>, billing: &Billing) -> bool {
    if measured.is_empty() || raw["source"] != "updates.jsonl" || raw.get("usage").is_some() {
        return false;
    }
    if let Some(previous) = raw.get("turn_usage") {
        // A demoted breakdown must itself contain valid Grok counters.
        let prior = serde_json::json!({ "usage": previous });
        return matches!(ai_hist::normalize_usage("grok", &prior), Ok(Some(_)));
    }
    if raw["context_total_tokens"].as_u64().is_none() {
        return false;
    }
    if billing.grok_covered {
        return true;
    }
    in_window(raw, measured)
}

fn in_window(raw: &Value, measured: &BTreeSet<i64>) -> bool {
    let (Some(start), Some(end)) = (raw["turn_start_ms"].as_i64(), raw["turn_end_ms"].as_i64())
    else {
        return false;
    };
    start <= end && measured.range(start..=end).next().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_measured_context_counters_can_reconcile() {
        use serde_json::json;
        let measured = BTreeSet::from([1000]);
        for counter in [
            Value::Null,
            json!(-1),
            json!("100"),
            json!(true),
            json!(1.5),
            json!({}),
            json!(0),
            json!(90000),
        ] {
            let raw = json!({
                "source": "updates.jsonl", "context_total_tokens": counter,
                "turn_start_ms": 900, "turn_end_ms": 1100,
            });
            for grok_covered in [false, true] {
                let billing = Billing {
                    grok_covered,
                    ..Default::default()
                };
                assert_eq!(
                    covered_grok_turn(&raw, &measured, &billing),
                    counter == 0 || counter == 90000,
                    "{raw}"
                );
            }
        }
    }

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
            assert!(
                !covered_grok_turn(
                    &raw,
                    &measured,
                    &Billing {
                        grok_covered: true,
                        ..Default::default()
                    }
                ),
                "{raw}"
            );
        }
    }
}
