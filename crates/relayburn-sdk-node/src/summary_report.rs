//! SDK-owned summary report contract: capability handshake plus the
//! versioned summary report and time-series envelopes.

use napi::{bindgen_prelude::BigInt, Error as NapiError};
use napi_derive::napi;
use serde::Deserialize;
use serde_json::Value as JsonValue;

use relayburn_sdk as sdk;

use crate::{invalid_arg, sdk_err, u64_to_bigint, BigIntPromoting, BurnError, SDK_ERROR_CODE};

/// Assistant turn outcomes in a compact summary.
#[derive(Debug)]
#[napi(object)]
pub struct StopReasonCounts {
    /// Completed turns.
    pub end_turn: BigInt,
    /// Turns that reached the output token limit.
    pub max_tokens: BigInt,
    /// Paused turns.
    pub pause_turn: BigInt,
    /// Turns stopped by a configured sequence.
    pub stop_sequence: BigInt,
    /// Turns requesting a tool call.
    pub tool_use: BigInt,
    /// Turns ending in a refusal.
    pub refusal: BigInt,
    /// Turns aborted by the harness.
    pub aborted: BigInt,
    /// Turns with an unrecognized stop reason.
    pub silent: BigInt,
    /// Turns without a recorded stop reason.
    pub none: BigInt,
}

impl From<sdk::StopReasonCounts> for StopReasonCounts {
    fn from(counts: sdk::StopReasonCounts) -> Self {
        Self {
            end_turn: u64_to_bigint(counts.end_turn),
            max_tokens: u64_to_bigint(counts.max_tokens),
            pause_turn: u64_to_bigint(counts.pause_turn),
            stop_sequence: u64_to_bigint(counts.stop_sequence),
            tool_use: u64_to_bigint(counts.tool_use),
            refusal: u64_to_bigint(counts.refusal),
            aborted: u64_to_bigint(counts.aborted),
            silent: u64_to_bigint(counts.silent),
            none: u64_to_bigint(counts.none),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SummaryTimeseriesEnvelopeOptions {
    bucket_seconds: u64,
    #[serde(flatten)]
    report: sdk::SummaryReportOptions,
}

fn summary_report_options_from_value(
    opts: Option<JsonValue>,
) -> Result<sdk::SummaryReportOptions, BurnError> {
    let parsed = opts.map(serde_json::from_value).transpose();
    let parsed = parsed.map_err(|e| invalid_arg(format!("invalid summaryReport options: {e}")))?;
    Ok(parsed.unwrap_or_default())
}

/// Bucket width (required) plus the report options. A zero width is
/// rejected by the SDK partitioner.
fn summary_timeseries_options_from_value(
    opts: JsonValue,
) -> Result<SummaryTimeseriesEnvelopeOptions, BurnError> {
    serde_json::from_value(opts)
        .map_err(|e| invalid_arg(format!("invalid summaryTimeseries options: {e}")))
}

/// Version/capability handshake for SDK-owned report contracts.
#[napi(ts_return_type = "import('./index').ReportCapabilities")]
pub fn capabilities() -> Result<BigIntPromoting, BurnError> {
    let value = serde_json::to_value(sdk::report_capabilities())
        .map_err(|e| NapiError::new(SDK_ERROR_CODE, format!("serialize capabilities: {e}")))?;
    Ok(BigIntPromoting(value))
}

/// SDK-owned summary report envelope. The result shape is documented as
/// `SummaryReportEnvelope` in the Node facade types.
#[napi(
    js_name = "summaryReport",
    ts_return_type = "import('./index').SummaryReportEnvelope"
)]
pub fn summary_report(opts: Option<JsonValue>) -> Result<BigIntPromoting, BurnError> {
    let raw = summary_report_options_from_value(opts)?;
    let result = sdk::summary_report_envelope(raw).map_err(sdk_err)?;
    let value = serde_json::to_value(&result)
        .map_err(|e| NapiError::new(SDK_ERROR_CODE, format!("serialize summary_report: {e}")))?;
    Ok(BigIntPromoting(value))
}

/// SDK-owned bucketed summary time-series envelope.
#[napi(
    js_name = "summaryTimeseries",
    ts_return_type = "import('./index').SummaryTimeseriesEnvelope"
)]
pub fn summary_timeseries(opts: JsonValue) -> Result<BigIntPromoting, BurnError> {
    let parsed = summary_timeseries_options_from_value(opts)?;
    let result =
        sdk::summary_timeseries_envelope(parsed.report, parsed.bucket_seconds).map_err(sdk_err)?;
    let value = serde_json::to_value(&result).map_err(|e| {
        NapiError::new(SDK_ERROR_CODE, format!("serialize summary_timeseries: {e}"))
    })?;
    Ok(BigIntPromoting(value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn compact_summary_only_omits_an_empty_unpriced_model_list() {
        let mut raw = sdk::Summary {
            total_tokens: 42,
            total_cost: 0.0,
            turn_count: 1,
            context_efficiency: Default::default(),
            by_tool: Vec::new(),
            by_model: Vec::new(),
            by_tag: None,
            replacement_savings: None,
            stop_reasons: Default::default(),
            unpriced_turns: 1,
            unpriced_models: vec!["unknown".into()],
        };
        raw.stop_reasons.end_turn = 1;
        let mapped = crate::Summary::from(raw.clone());
        assert_eq!(mapped.unpriced_models.unwrap(), ["unknown"]);
        assert_eq!(crate::bigint_to_u64(mapped.unpriced_turns).unwrap(), 1);
        assert_eq!(
            crate::bigint_to_u64(mapped.stop_reasons.end_turn).unwrap(),
            1
        );
        raw.unpriced_turns = 0;
        raw.unpriced_models.clear();
        assert!(crate::Summary::from(raw).unpriced_models.is_none());
    }

    #[test]
    fn report_options_parse_camel_case_fields() {
        let opts = summary_report_options_from_value(Some(json!({
            "since": "7d",
            "until": "2026-04-23T00:00:30Z",
            "includeQuality": true,
        })))
        .unwrap();
        assert_eq!(opts.since.as_deref(), Some("7d"));
        assert_eq!(opts.until.as_deref(), Some("2026-04-23T00:00:30Z"));
        assert!(opts.include_quality);
        assert!(summary_report_options_from_value(None)
            .unwrap()
            .since
            .is_none());
        assert!(summary_report_options_from_value(Some(json!({ "since": 7 }))).is_err());
    }

    #[test]
    fn timeseries_options_require_bucket_seconds() {
        let parsed =
            summary_timeseries_options_from_value(json!({ "bucketSeconds": 60, "since": "1h" }))
                .unwrap();
        assert_eq!(parsed.bucket_seconds, 60);
        assert_eq!(parsed.report.since.as_deref(), Some("1h"));
        let err = summary_timeseries_options_from_value(json!({ "since": "1h" })).unwrap_err();
        assert!(err.reason.contains("bucketSeconds"), "{}", err.reason);
    }
}
