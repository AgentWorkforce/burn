//! JSON serialization for `burn summary` reports.

use std::path::Path;

use relayburn_sdk::{
    summary_fidelity_summary_to_value, summary_replacement_savings_to_value, CostBreakdown,
    StopReasonCounts, SummaryBucket, SummaryGroupBy, SummaryGroupedReport,
};
use serde_json::{json, Map, Value};

use crate::cli::GlobalArgs;
use crate::render::format::{coerce_whole_f64_to_int, format_uint, format_usd};
use crate::render::json::render_json;
use crate::render::pricing::warn_unpriced_usage;

use super::*;

pub(super) fn emit_json(
    report: &SummaryGroupedReport,
    ingest_report: &relayburn_sdk::IngestReport,
) -> std::io::Result<()> {
    let value = grouped_json_value(report, ingest_report);
    render_json(&value)
}

/// Render a `--bucket` time-series. JSON emits `{ bucketSeconds, buckets: [...] }`
/// (the consumer); human output is one line per bucket.
pub(super) fn emit_summary_timeseries(
    globals: &GlobalArgs,
    series: &relayburn_sdk::SummaryTimeseries,
    ingest_report: &relayburn_sdk::IngestReport,
    pricing_override: &Path,
) -> anyhow::Result<i32> {
    if globals.json {
        render_json(series)?;
        return Ok(0);
    }
    emit_human_ingest_prelude(ingest_report)?;
    if series.buckets.is_empty() {
        crate::render::stdout::writeln_stdout("(no data in range)")?;
        return Ok(0);
    }
    let mut unpriced_turns = 0u64;
    for bucket in &series.buckets {
        unpriced_turns += bucket.unpriced_turns;
        crate::render::stdout::writeln_stdout(&format_timeseries_bucket_line(bucket))?;
        if matches!(
            bucket.group_by,
            SummaryGroupBy::Project | SummaryGroupBy::Harness
        ) {
            for row in &bucket.rows {
                crate::render::stdout::writeln_stdout(&format!(
                    "  {}  {} turns  {} tok  {}",
                    row.label,
                    format_uint(row.turns),
                    format_uint(row.total_tokens),
                    format_usd(row.cost.total),
                ))?;
            }
        }
    }
    warn_unpriced_usage(unpriced_turns, &[], pricing_override);
    Ok(0)
}

/// One human `--bucket` line. Nonzero `unpricedTurns` is called out so a
/// priced-only subtotal cannot look like a complete `$0.00` window.
pub(super) fn format_timeseries_bucket_line(bucket: &SummaryBucket) -> String {
    format!(
        "{}  {:>5} turns  {:>14} tok  {}",
        bucket.start,
        bucket.turn_count,
        format_uint(bucket.total_tokens),
        format_bucket_cost(bucket),
    )
}

pub(super) fn format_bucket_cost(bucket: &SummaryBucket) -> String {
    if bucket.unpriced_turns > 0
        && bucket.unpriced_turns >= bucket.turn_count
        && bucket.total_cost.total == 0.0
    {
        "unpriced".to_string()
    } else if bucket.unpriced_turns > 0 {
        format!(
            "{} ({} unpriced)",
            format_usd(bucket.total_cost.total),
            format_uint(bucket.unpriced_turns),
        )
    } else {
        format_usd(bucket.total_cost.total)
    }
}

pub(super) fn grouped_json_value(
    report: &SummaryGroupedReport,
    ingest_report: &relayburn_sdk::IngestReport,
) -> Value {
    let key = report.group_by.json_key();
    let label_key = report.group_by.wire_str();

    let group_rows: Vec<Value> = report
        .rows
        .iter()
        .enumerate()
        .map(|(idx, r)| {
            let mut row = if report.group_by == SummaryGroupBy::Tag {
                json!({
                    "tag": report.tag_key.as_deref().unwrap_or(""),
                    "value": report.tag_values.get(idx).cloned().flatten(),
                })
            } else {
                json!({
                    label_key: r.label,
                })
            };
            let obj = row.as_object_mut().unwrap();
            obj.insert("turns".into(), json!(r.turns));
            obj.insert("totalTokens".into(), json!(r.total_tokens));
            obj.insert(
                "usage".into(),
                json!({
                    "input": r.usage.input,
                    "output": r.usage.output,
                    "reasoning": r.usage.reasoning,
                    "cacheRead": r.usage.cache_read,
                    "cacheCreate5m": r.usage.cache_create_5m,
                    "cacheCreate1h": r.usage.cache_create_1h,
                }),
            );
            obj.insert("cost".into(), cost_breakdown_to_json(&r.cost));
            row
        })
        .collect();

    let mut payload = Map::new();
    payload.insert(
        "ingest".into(),
        json!({
            "ingestedSessions": ingest_report.ingested_sessions,
            "appendedTurns": ingest_report.appended_turns,
        }),
    );
    payload.insert("turns".into(), json!(report.turn_count));
    payload.insert("turnRecords".into(), json!(report.turn_records));
    payload.insert("requests".into(), json!(report.requests));
    payload.insert("costPerRequest".into(), json!(report.cost_per_request));
    payload.insert("contextEfficiency".into(), json!(report.context_efficiency));
    payload.insert(
        "totalCost".into(),
        cost_breakdown_to_json(&report.total_cost),
    );
    payload.insert(key.into(), Value::Array(group_rows));
    payload.insert(
        "fidelity".into(),
        json!({
            "summary": summary_fidelity_summary_to_value(&report.fidelity),
            "perCell": report.per_cell_fidelity.clone(),
        }),
    );
    if report.replacement_savings.calls > 0 {
        payload.insert(
            "replacementSavings".into(),
            summary_replacement_savings_to_value(&report.replacement_savings),
        );
    }
    payload.insert(
        "stopReasons".into(),
        stop_reasons_to_json(&report.stop_reasons),
    );
    payload.insert("unpricedTurns".into(), json!(report.unpriced_turns));
    if !report.unpriced_models.is_empty() {
        payload.insert("unpricedModels".into(), json!(report.unpriced_models));
    }
    if !report.reasoning_efforts.is_empty() {
        payload.insert("reasoningEfforts".into(), json!(report.reasoning_efforts));
    }
    if !report.subagents.is_empty() {
        // `subagents: {paired, orphan, total}` (issue #435). Skipped
        // when both buckets are zero so the JSON shape stays compact
        // for sessions that never spawned a subagent.
        payload.insert(
            "subagents".into(),
            json!({
                "paired": report.subagents.paired,
                "orphan": report.subagents.orphan,
                "total": report.subagents.total(),
            }),
        );
    }
    if let Some(quality) = report.quality.as_ref() {
        payload.insert("quality".into(), json!(quality));
    }

    let mut value = Value::Object(payload);
    coerce_whole_f64_to_int(&mut value);
    value
}

pub(super) fn cost_breakdown_to_json(c: &CostBreakdown) -> Value {
    json!({
        "model": c.model.as_ref(),
        "total": c.total,
        "input": c.input,
        "output": c.output,
        "reasoning": c.reasoning,
        "cacheRead": c.cache_read,
        "cacheCreate": c.cache_create,
    })
}

/// JSON shape for the outcome breakdown. Keys are camelCase to match the
/// rest of the summary surface; every bucket is emitted unconditionally so
/// downstream consumers can index keys without `?` plumbing.
pub(super) fn stop_reasons_to_json(s: &StopReasonCounts) -> Value {
    json!({
        "endTurn": s.end_turn,
        "maxTokens": s.max_tokens,
        "pauseTurn": s.pause_turn,
        "stopSequence": s.stop_sequence,
        "toolUse": s.tool_use,
        "refusal": s.refusal,
        "aborted": s.aborted,
        "silent": s.silent,
        "none": s.none,
    })
}
