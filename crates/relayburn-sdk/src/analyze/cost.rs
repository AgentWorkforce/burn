//! Per-record cost derivation — Rust port of `packages/analyze/src/cost.ts`.
//!
//! The math (per-token rate × token count, with cache-read / cache-create /
//! reasoning splits) is the precision-sensitive core of analyze. We use `f64`
//! to mirror the TS `number` type and keep accumulation order identical so
//! drift stays bounded by the documented 1e-9 USD precision contract that the
//! later overhead sub-issue depends on.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::reader::{SourceKind, TurnRecord, Usage, UsageGranularity};

use crate::analyze::pricing::{
    billing_provider, ModelCost, ModelCostTier, PricingTable, ReasoningMode,
};
use crate::analyze::provider_reattribution::{resolve_provider, strip_provider_prefix};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CostBreakdown {
    /// Model identifier this breakdown is attributed to. Uses
    /// `Cow<'static, str>` so common labels like `"aggregate"` (from
    /// `sum_costs`) can be carried as a `'static` borrow with no allocation,
    /// while per-turn breakdowns can still own a `String`.
    pub model: Cow<'static, str>,
    pub total: f64,
    pub input: f64,
    pub output: f64,
    pub reasoning: f64,
    pub cache_read: f64,
    pub cache_create: f64,
}

/// Override the reasoning-billing semantics for a `cost_for_usage` call. When
/// `reasoning_mode` is `None`, the mode is taken from the resolved
/// `ModelCost`; when `Some`, it wins — used by `cost_for_turn` to force
/// `IncludedInOutput` for sources whose transcripts already fold reasoning
/// into `output_tokens` (Codex).
#[derive(Debug, Clone, Copy, Default)]
pub struct CostForUsageOptions {
    pub reasoning_mode: Option<ReasoningMode>,
    /// The usage sums requests whose sizes are unknown (a per-session
    /// aggregate), so no request is known to cross a context tier: the
    /// model's base rates apply.
    pub base_tier: bool,
    /// Harness the usage was read from; selects the tariff of a provider
    /// that bills that harness's sessions (see [`billing_provider`]).
    pub source: Option<SourceKind>,
}

/// Tokens-per-million divisor shared by every per-token cost calc in the
/// analyze module. Prices in the pricing table are quoted per million tokens.
pub(crate) const PER_MILLION: f64 = 1_000_000.0;

#[derive(Debug, Clone, Copy)]
pub(crate) struct EffectiveModelRate {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,
    pub cache_write_1h: f64,
    pub reasoning: Option<f64>,
}

impl EffectiveModelRate {
    /// USD for the usage's cache creation, each TTL bucket at its own tariff.
    pub(crate) fn cache_create_cost(&self, usage: &Usage) -> f64 {
        (usage.cache_create_5m as f64 / PER_MILLION) * self.cache_write
            + (usage.cache_create_1h as f64 / PER_MILLION) * self.cache_write_1h
    }
}

pub(crate) fn cost_for_usage(
    usage: &Usage,
    model: &str,
    pricing: &PricingTable,
    options: CostForUsageOptions,
) -> Option<CostBreakdown> {
    let rate = lookup_model_rate(model, options.source, pricing)?;
    let tier = if options.base_tier {
        None
    } else {
        context_tier_for_usage(usage, rate)
    };
    let effective = rate_at_tier(rate, tier);
    let mode = options.reasoning_mode.unwrap_or(rate.reasoning_mode);
    let input = (usage.input as f64 / PER_MILLION) * effective.input;
    let output = (usage.output as f64 / PER_MILLION) * effective.output;
    let reasoning = reasoning_cost(usage.reasoning, effective.output, effective.reasoning, mode);
    let cache_read = (usage.cache_read as f64 / PER_MILLION) * effective.cache_read;
    let cache_create = effective.cache_create_cost(usage);
    Some(CostBreakdown {
        model: Cow::Owned(model.to_string()),
        total: input + output + reasoning + cache_read + cache_create,
        input,
        output,
        reasoning,
        cache_read,
        cache_create,
    })
}

pub fn cost_for_turn(turn: &TurnRecord, pricing: &PricingTable) -> Option<CostBreakdown> {
    // A superseded Grok chat row retains its tools and content. Its
    // measured spend lives on the separate unified inference.
    let superseded = turn.source == SourceKind::Grok && turn.request_count == Some(0);
    // Cursor transcripts and Grok context snapshots often name a priced
    // model without reporting the usage needed for a bill.
    if !superseded
        && matches!(turn.source, SourceKind::Cursor | SourceKind::Grok)
        && turn
            .fidelity
            .as_ref()
            .is_some_and(|f| !f.coverage.has_per_turn_usage())
    {
        return None;
    }
    if superseded || has_known_zero_usage(turn) {
        // Measured zero tokens cost $0 under any tariff, so the cost is known
        // even for models without one (e.g. Claude Code's `<synthetic>`
        // messages). Zero usage the reader did not measure stays unknown.
        return Some(CostBreakdown {
            model: Cow::Owned(turn.model.clone()),
            total: 0.0,
            input: 0.0,
            output: 0.0,
            reasoning: 0.0,
            cache_read: 0.0,
            cache_create: 0.0,
        });
    }
    if let Some(bill) = pricing.codex_bill(turn) {
        return Some(bill.cost.clone());
    }
    let opts = CostForUsageOptions {
        reasoning_mode: reasoning_mode_for_source(turn.source),
        base_tier: aggregate_usage(turn),
        source: Some(turn.source),
    };
    cost_for_usage(&turn.usage, &turn.model, pricing, opts)
}

fn has_known_zero_usage(turn: &TurnRecord) -> bool {
    // An idle Codex segment has no bill. A resumed segment whose count
    // was projected to zero can still carry tokens that must be priced.
    let idle = turn.source == SourceKind::Codex && turn.request_count == Some(0);
    turn.usage == Usage::default()
        && (idle
            || turn
                .fidelity
                .as_ref()
                .is_some_and(|f| f.coverage.has_per_turn_usage()))
}

/// Total USD cost of a single turn, treating an unpriced turn as `$0`.
/// Shorthand for the `cost_for_turn(...).map(|c| c.total).unwrap_or(0.0)`
/// idiom used wherever a caller needs only the scalar total, not the breakdown.
pub fn total_cost_for_turn(turn: &TurnRecord, pricing: &PricingTable) -> f64 {
    cost_for_turn(turn, pricing).map_or(0.0, |c| c.total)
}

/// Sum [`total_cost_for_turn`] over a set of turns; unpriced turns contribute
/// `$0`. Accumulates in iteration order so callers that care about
/// floating-point reproducibility get the same result as the equivalent loop.
pub fn sum_turn_costs<'a, I>(turns: I, pricing: &PricingTable) -> f64
where
    I: IntoIterator<Item = &'a TurnRecord>,
{
    let mut sum = 0.0;
    for t in turns {
        sum += total_cost_for_turn(t, pricing);
    }
    sum
}

pub(super) fn context_tier_for_usage<'a>(
    usage: &Usage,
    rate: &'a ModelCost,
) -> Option<&'a ModelCostTier> {
    let context_tokens = usage
        .input
        .saturating_add(usage.cache_read)
        .saturating_add(usage.cache_create_5m)
        .saturating_add(usage.cache_create_1h);
    rate.context_tiers
        .iter()
        .rev()
        .find(|tier| context_tokens > tier.context_tokens)
}

pub(crate) fn effective_model_rate(usage: &Usage, rate: &ModelCost) -> EffectiveModelRate {
    rate_at_tier(rate, context_tier_for_usage(usage, rate))
}

fn rate_at_tier(rate: &ModelCost, tier: Option<&ModelCostTier>) -> EffectiveModelRate {
    EffectiveModelRate {
        input: tier.map_or(rate.input, |tier| tier.input),
        output: tier.map_or(rate.output, |tier| tier.output),
        cache_read: tier.map_or(rate.cache_read, |tier| tier.cache_read),
        cache_write: tier.map_or(rate.cache_write, |tier| tier.cache_write),
        cache_write_1h: tier.map_or(rate.cache_write_1h, |tier| tier.cache_write_1h),
        reasoning: tier.and_then(|tier| tier.reasoning).or(rate.reasoning),
    }
}

fn reasoning_cost(
    reasoning_tokens: u64,
    output_rate: f64,
    reasoning_rate: Option<f64>,
    mode: ReasoningMode,
) -> f64 {
    match mode {
        // Already billed inside `usage.output` — informational only.
        ReasoningMode::IncludedInOutput => 0.0,
        // Use the model's distinct reasoning tariff. If the override forced
        // this mode but the model has no `rate.reasoning`, fall back to the
        // output rate so we never silently drop reasoning tokens.
        ReasoningMode::Separate => {
            (reasoning_tokens as f64 / PER_MILLION) * reasoning_rate.unwrap_or(output_rate)
        }
        ReasoningMode::SameAsOutput => (reasoning_tokens as f64 / PER_MILLION) * output_rate,
    }
}

/// Per-source reasoning-billing semantics override. Returning `None` means
/// "defer to the model's `reasoning_mode`".
///
/// - Codex, Grok and Copilot CLI: `output_tokens` / `outputTokens` already include
///   reasoning; never bill it on top.
/// - Everyone else: defer to the model.
pub(crate) fn reasoning_mode_for_source(source: SourceKind) -> Option<ReasoningMode> {
    match source {
        SourceKind::Codex | SourceKind::CopilotCli | SourceKind::Grok => {
            Some(ReasoningMode::IncludedInOutput)
        }
        _ => None,
    }
}

/// Whether `source`'s reasoning tokens are already counted inside its
/// output tokens.
pub(crate) fn reasoning_in_output(source: SourceKind) -> bool {
    reasoning_mode_for_source(source) == Some(ReasoningMode::IncludedInOutput)
}

/// Shared lookup: direct match → alias → router pricing and generic
/// `provider/model` strip, each step preferring the tariff of the provider
/// that bills `source`'s sessions. Every cost view prices through here so a
/// turn costs the same in all of them.
pub fn lookup_model_rate<'a>(
    model: &str,
    source: Option<SourceKind>,
    pricing: &'a PricingTable,
) -> Option<&'a ModelCost> {
    let billed_by = source.and_then(billing_provider);
    let rate = |id: &str| pricing.rate(id, billed_by);
    if let Some(direct) = rate(model) {
        return Some(direct);
    }
    if let Some(via) = pricing_model_alias(model).and_then(rate) {
        return Some(via);
    }
    let routed = resolve_provider(model);
    let router = match routed.provider.as_deref() {
        Some("together") => Some("togetherai"),
        other => other,
    };
    let stripped = strip_provider_prefix(model);
    let bare = Some(routed.normalized_model.as_str());
    let unversioned = || stripped.rsplit_once(':').map(|(id, _)| id);
    let candidates = match router {
        Some("synthetic") | None => [bare, Some(stripped), None],
        Some("replicate") => [Some(stripped), unversioned(), bare],
        _ => [Some(stripped), bare, None],
    };
    pricing.routed_rate(model, candidates, billed_by.or(router))
}

fn pricing_model_alias(model: &str) -> Option<&'static str> {
    match model {
        // Codex logs auto-approval LLM judge calls under an internal model id.
        // Price those turns with the public GPT-5.2 Codex tariff while keeping
        // report labels as `codex-auto-review` for attribution.
        "codex-auto-review" => Some("gpt-5.2-codex"),
        _ => None,
    }
}

/// Count unpriced requests and list their distinct models in first-seen order.
pub fn tally_unpriced(turns: &[TurnRecord], pricing: &PricingTable) -> (u64, Vec<String>) {
    tally_unpriced_by(turns, pricing, TurnRecord::request_count)
}

pub(crate) fn tally_unpriced_by<'a>(
    turns: &'a [TurnRecord],
    pricing: &PricingTable,
    mut weight: impl FnMut(&'a TurnRecord) -> u64,
) -> (u64, Vec<String>) {
    let mut count = 0;
    let mut models = indexmap::IndexSet::new();
    for t in turns.iter().filter(|t| cost_for_turn(t, pricing).is_none()) {
        count += weight(t);
        models.insert(t.model.as_str());
    }
    (count, models.into_iter().map(str::to_owned).collect())
}

pub(crate) fn sum_costs<I, B>(costs: I) -> CostBreakdown
where
    I: IntoIterator<Item = B>,
    B: std::borrow::Borrow<CostBreakdown>,
{
    let mut acc = CostBreakdown {
        model: Cow::Borrowed("aggregate"),
        total: 0.0,
        input: 0.0,
        output: 0.0,
        reasoning: 0.0,
        cache_read: 0.0,
        cache_create: 0.0,
    };
    for c in costs {
        let c = c.borrow();
        acc.total += c.total;
        acc.input += c.input;
        acc.output += c.output;
        acc.reasoning += c.reasoning;
        acc.cache_read += c.cache_read;
        acc.cache_create += c.cache_create;
    }
    acc
}

// A task total alone does not establish that any one request was large.
fn aggregate_usage(turn: &TurnRecord) -> bool {
    (turn.source == SourceKind::Codex && turn.request_count() > 1)
        || turn
            .fidelity
            .as_ref()
            .is_some_and(|f| f.granularity == UsageGranularity::PerSessionAggregate)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyze::pricing::{load_builtin_pricing, ModelCost, ModelCostTier, ReasoningMode};
    use crate::reader::{
        Coverage, Fidelity, FidelityClass, SourceKind, ToolCall, TurnRecord, Usage,
        UsageGranularity,
    };

    fn turn(model: &str, usage: Usage, source: SourceKind) -> TurnRecord {
        TurnRecord {
            v: 1,
            source,
            session_id: "s".into(),
            session_path: None,
            message_id: "m".into(),
            turn_index: 0,
            request_count: None,
            ts: "2026-04-20T00:00:00.000Z".into(),
            model: model.into(),
            project: None,
            project_key: None,
            usage,
            tool_calls: Vec::<ToolCall>::new(),
            files_touched: None,
            subagent: None,
            stop_reason: None,
            activity: None,
            retries: None,
            has_edits: None,
            fidelity: None,
            reasoning: None,
        }
    }

    fn usage_with(input: u64, output: u64, reasoning: u64) -> Usage {
        Usage {
            input,
            output,
            reasoning,
            cache_read: 0,
            cache_create_5m: 0,
            cache_create_1h: 0,
        }
    }

    #[test]
    fn loads_builtin_pricing_and_finds_claude_models() {
        let p = load_builtin_pricing();
        assert!(p.contains_key("claude-opus-4-7"), "opus-4-7 present");
        assert!(p.contains_key("claude-sonnet-4-6"), "sonnet-4-6 present");
        assert!(p.contains_key("claude-haiku-4-5"), "haiku-4-5 present");
        assert!(p.contains_key("claude-fable-5"), "fable-5 present");
    }

    #[test]
    fn computes_dollars_for_a_simple_sonnet_turn() {
        let p = load_builtin_pricing();
        let c = cost_for_turn(
            &turn(
                "claude-sonnet-4-6",
                usage_with(1_000_000, 1_000_000, 0),
                SourceKind::ClaudeCode,
            ),
            &p,
        )
        .expect("priced");
        let rate = p.get("claude-sonnet-4-6").unwrap();
        assert_eq!(c.input, rate.input);
        assert_eq!(c.output, rate.output);
        assert_eq!(c.total, rate.input + rate.output);
    }

    fn cache_create_usage(create_5m: u64, create_1h: u64) -> Usage {
        Usage {
            cache_create_5m: create_5m,
            cache_create_1h: create_1h,
            ..Usage::default()
        }
    }

    #[test]
    fn bills_each_cache_creation_ttl_at_its_own_tariff() {
        let mut p = PricingTable::new();
        p.insert(
            "ttl-model".into(),
            ModelCost {
                input: 4.0,
                output: 20.0,
                cache_read: 0.4,
                cache_write: 5.0,
                cache_write_1h: 8.0,
                reasoning: None,
                reasoning_mode: ReasoningMode::SameAsOutput,
                context_tiers: Vec::new(),
            },
        );
        let c = cost_for_usage(
            &cache_create_usage(500_000, 250_000),
            "ttl-model",
            &p,
            CostForUsageOptions::default(),
        )
        .expect("priced");
        assert_eq!(c.cache_create, 0.5 * 5.0 + 0.25 * 8.0);
        assert_eq!(c.total, c.cache_create);
    }

    #[test]
    fn bills_claude_1h_cache_creation_at_twice_input() {
        let p = load_builtin_pricing();
        let rate = p.get("claude-opus-4-7").unwrap();
        let c = cost_for_usage(
            &cache_create_usage(1_000_000, 1_000_000),
            "claude-opus-4-7",
            &p,
            CostForUsageOptions::default(),
        )
        .expect("priced");
        assert_eq!(c.cache_create, rate.cache_write + 2.0 * rate.input);
    }

    #[test]
    fn long_context_tier_supplies_its_own_1h_cache_write_tariff() {
        let mut p = PricingTable::new();
        p.insert(
            "tiered-ttl-model".into(),
            ModelCost {
                input: 3.0,
                output: 15.0,
                cache_read: 0.3,
                cache_write: 3.75,
                cache_write_1h: 6.0,
                reasoning: None,
                reasoning_mode: ReasoningMode::SameAsOutput,
                context_tiers: vec![ModelCostTier {
                    context_tokens: 200_000,
                    input: 6.0,
                    output: 22.5,
                    cache_read: 0.6,
                    cache_write: 7.5,
                    cache_write_1h: 12.0,
                    reasoning: None,
                }],
            },
        );
        let c = cost_for_usage(
            &cache_create_usage(0, 1_000_000),
            "tiered-ttl-model",
            &p,
            CostForUsageOptions::default(),
        )
        .expect("priced");
        assert_eq!(c.cache_create, 12.0);
    }

    #[test]
    fn bills_reasoning_at_output_rate_for_claude_same_as_output() {
        let p = load_builtin_pricing();
        let c = cost_for_turn(
            &turn(
                "claude-sonnet-4-6",
                usage_with(0, 1_000_000, 1_000_000),
                SourceKind::ClaudeCode,
            ),
            &p,
        )
        .expect("priced");
        let rate = p.get("claude-sonnet-4-6").unwrap();
        assert_eq!(rate.reasoning_mode, ReasoningMode::SameAsOutput);
        assert_eq!(c.output, rate.output);
        assert_eq!(c.reasoning, rate.output);
        assert_eq!(c.total, rate.output * 2.0);
    }

    #[test]
    fn applies_context_tier_to_long_context_turns() {
        // Tier selection is logic, not upstream data: assert it against a
        // synthetic table so third-party repricings can't break the test.
        let mut p = PricingTable::new();
        p.insert(
            "tiered-model".into(),
            ModelCost {
                input: 5.0,
                output: 30.0,
                cache_read: 0.5,
                cache_write: 6.25,
                cache_write_1h: 6.25,
                reasoning: None,
                reasoning_mode: ReasoningMode::SameAsOutput,
                context_tiers: vec![ModelCostTier {
                    context_tokens: 272_000,
                    input: 10.0,
                    output: 45.0,
                    cache_read: 1.0,
                    cache_write: 12.5,
                    cache_write_1h: 12.5,
                    reasoning: None,
                }],
            },
        );
        let below = cost_for_turn(
            &turn(
                "tiered-model",
                Usage {
                    input: 272_000,
                    output: 1_000_000,
                    ..Usage::default()
                },
                SourceKind::Codex,
            ),
            &p,
        )
        .unwrap();
        let above = cost_for_turn(
            &turn(
                "tiered-model",
                Usage {
                    input: 272_001,
                    output: 1_000_000,
                    ..Usage::default()
                },
                SourceKind::Codex,
            ),
            &p,
        )
        .unwrap();

        assert_eq!(below.output, 30.0);
        assert_eq!(above.output, 45.0);
        assert!((above.input - 2.72001).abs() < 1e-9);
    }

    #[test]
    fn does_not_double_bill_reasoning_for_codex_turns() {
        // Acceptance criterion from issue #32: a Codex turn with
        //   input = 1_000_000, output = 500_000, reasoning = 200_000
        // and a model priced input=2.5/output=15 should bill 10.0, not 13.0.
        let mut p = PricingTable::new();
        p.insert(
            "gpt-5-codex".into(),
            ModelCost {
                input: 2.5,
                output: 15.0,
                cache_read: 0.0,
                cache_write: 2.5,
                cache_write_1h: 2.5,
                reasoning: None,
                reasoning_mode: ReasoningMode::SameAsOutput,
                context_tiers: Vec::new(),
            },
        );
        let c = cost_for_turn(
            &turn(
                "gpt-5-codex",
                usage_with(1_000_000, 500_000, 200_000),
                SourceKind::Codex,
            ),
            &p,
        )
        .expect("priced");
        assert_eq!(c.input, 2.5);
        assert_eq!(c.output, 7.5);
        assert_eq!(
            c.reasoning, 0.0,
            "reasoning is informational for Codex, not billed",
        );
        assert_eq!(c.total, 10.0);
    }

    #[test]
    fn codex_regression_11_3_percent_overstatement_scenario() {
        // 10 Codex turns aggregated: input 660_698, output 52_676,
        // reasoning 29_070, cacheRead 5_618_688. The issue documents
        // $4.282607 (current/wrong) vs $3.846557 (corrected) at gpt-5-codex
        // pricing (input=1.25, output=10, cacheRead=0.125). We assert the
        // corrected number to within 1e-9.
        let mut p = PricingTable::new();
        p.insert(
            "gpt-5-codex".into(),
            ModelCost {
                input: 1.25,
                output: 10.0,
                cache_read: 0.125,
                cache_write: 1.25,
                cache_write_1h: 1.25,
                reasoning: None,
                reasoning_mode: ReasoningMode::SameAsOutput,
                context_tiers: Vec::new(),
            },
        );
        let c = cost_for_turn(
            &turn(
                "gpt-5-codex",
                Usage {
                    input: 660_698,
                    output: 52_676,
                    reasoning: 29_070,
                    cache_read: 5_618_688,
                    cache_create_5m: 0,
                    cache_create_1h: 0,
                },
                SourceKind::Codex,
            ),
            &p,
        )
        .expect("priced");

        let expected = (660_698.0_f64 / 1_000_000.0) * 1.25
            + (52_676.0_f64 / 1_000_000.0) * 10.0
            + (5_618_688.0_f64 / 1_000_000.0) * 0.125;
        assert!(
            (c.total - expected).abs() < 1e-9,
            "expected {expected}, got {}",
            c.total
        );
        assert_eq!(c.reasoning, 0.0);
    }

    #[test]
    fn honors_a_separate_reasoning_tariff_when_models_dev_provides_one() {
        // Acceptance criterion from issue #32: a model with input=1, output=4,
        // reasoning=8 and 1M tokens of each should bill 13.
        let mut p = PricingTable::new();
        p.insert(
            "synthetic-reasoner".into(),
            ModelCost {
                input: 1.0,
                output: 4.0,
                cache_read: 0.0,
                cache_write: 1.0,
                cache_write_1h: 1.0,
                reasoning: Some(8.0),
                reasoning_mode: ReasoningMode::Separate,
                context_tiers: Vec::new(),
            },
        );
        let c = cost_for_usage(
            &usage_with(1_000_000, 1_000_000, 1_000_000),
            "synthetic-reasoner",
            &p,
            CostForUsageOptions::default(),
        )
        .expect("priced");
        assert_eq!(c.input, 1.0);
        assert_eq!(c.output, 4.0);
        assert_eq!(c.reasoning, 8.0);
        assert_eq!(c.total, 13.0);
    }

    #[test]
    fn explicit_reasoning_mode_option_overrides_the_model_default() {
        let mut p = PricingTable::new();
        p.insert(
            "override-test".into(),
            ModelCost {
                input: 1.0,
                output: 10.0,
                cache_read: 0.0,
                cache_write: 1.0,
                cache_write_1h: 1.0,
                reasoning: None,
                reasoning_mode: ReasoningMode::SameAsOutput,
                context_tiers: Vec::new(),
            },
        );
        let usage = usage_with(0, 0, 1_000_000);
        let billed = cost_for_usage(&usage, "override-test", &p, CostForUsageOptions::default())
            .expect("billed priced");
        let skipped = cost_for_usage(
            &usage,
            "override-test",
            &p,
            CostForUsageOptions {
                reasoning_mode: Some(ReasoningMode::IncludedInOutput),
                ..Default::default()
            },
        )
        .expect("skipped priced");
        assert_eq!(billed.reasoning, 10.0);
        assert_eq!(skipped.reasoning, 0.0);
    }

    #[test]
    fn copilot_turns_price_at_copilots_tariff() {
        // A cache-read-heavy kimi-k3 Copilot turn bills its cache reads at
        // Copilot's cache-read tariff, well under its input tariff.
        let p = load_builtin_pricing();
        let usage = Usage {
            input: 20_000,
            output: 5_000,
            reasoning: 0,
            cache_read: 2_000_000,
            cache_create_5m: 0,
            cache_create_1h: 0,
        };
        let copilot = p.rate("kimi-k3", Some("github-copilot")).unwrap();
        assert!(copilot.cache_read < copilot.input);
        let expected = (20_000.0 * copilot.input
            + 5_000.0 * copilot.output
            + 2_000_000.0 * copilot.cache_read)
            / PER_MILLION;
        let c = cost_for_turn(&turn("kimi-k3", usage, SourceKind::CopilotCli), &p).unwrap();
        assert!(
            (c.total - expected).abs() < 1e-12,
            "{} vs {expected}",
            c.total
        );
    }

    #[test]
    fn returns_none_for_unknown_model() {
        let p = load_builtin_pricing();
        let c = cost_for_turn(
            &turn(
                "definitely-not-a-model",
                usage_with(100, 0, 0),
                SourceKind::ClaudeCode,
            ),
            &p,
        );
        assert!(c.is_none());
    }

    #[test]
    fn cache_read_is_much_cheaper_than_input() {
        let p = load_builtin_pricing();
        let rate = p.get("claude-opus-4-7").unwrap();
        assert!(rate.cache_read < rate.input);
    }

    #[test]
    fn lookup_model_rate_falls_back_to_synthetic_normalization() {
        // If the bundled snapshot lists e.g. `qwen3-coder` but a session logs
        // `synthetic/qwen3-coder`, the synthetic normalization branch should
        // route the lookup to the bare id without forcing callers to
        // pre-strip.
        let mut p = PricingTable::new();
        p.insert(
            "qwen3-coder".into(),
            ModelCost {
                input: 1.0,
                output: 2.0,
                cache_read: 0.0,
                cache_write: 1.0,
                cache_write_1h: 1.0,
                reasoning: None,
                reasoning_mode: ReasoningMode::SameAsOutput,
                context_tiers: Vec::new(),
            },
        );
        let rate =
            lookup_model_rate("synthetic/qwen3-coder", None, &p).expect("synthetic prefix routes");
        assert_eq!(rate.input, 1.0);
        assert_eq!(rate.output, 2.0);
    }

    #[test]
    fn lookup_model_rate_strips_a_provider_prefix_at_the_billing_providers_tariff() {
        let p = crate::analyze::pricing::parse_pricing(
            r#"{
                "acme": { "models": { "foo": { "cost": { "input": 1, "output": 2 } } } },
                "github-copilot": { "models": { "foo": { "cost": { "input": 3, "output": 4 } } } }
            }"#,
        )
        .unwrap();
        let rate = |source| lookup_model_rate("router/foo", source, &p).unwrap().input;
        assert_eq!(rate(None), 1.0);
        assert_eq!(rate(Some(SourceKind::CopilotCli)), 3.0);
    }

    #[test]
    fn lookup_model_rate_maps_codex_auto_review_to_gpt_5_2_codex() {
        let mut p = PricingTable::new();
        p.insert(
            "gpt-5.2-codex".into(),
            ModelCost {
                input: 1.75,
                output: 14.0,
                cache_read: 0.175,
                cache_write: 1.75,
                cache_write_1h: 1.75,
                reasoning: None,
                reasoning_mode: ReasoningMode::SameAsOutput,
                context_tiers: Vec::new(),
            },
        );
        let rate =
            lookup_model_rate("codex-auto-review", None, &p).expect("auto-review alias routes");
        assert_eq!(rate.input, 1.75);
        assert_eq!(rate.output, 14.0);
        assert_eq!(rate.cache_read, 0.175);
    }

    #[test]
    fn direct_codex_auto_review_pricing_overrides_alias() {
        let mut p = PricingTable::new();
        p.insert(
            "codex-auto-review".into(),
            ModelCost {
                input: 9.0,
                output: 10.0,
                cache_read: 1.0,
                cache_write: 9.0,
                cache_write_1h: 9.0,
                reasoning: None,
                reasoning_mode: ReasoningMode::SameAsOutput,
                context_tiers: Vec::new(),
            },
        );
        p.insert(
            "gpt-5.2-codex".into(),
            ModelCost {
                input: 1.75,
                output: 14.0,
                cache_read: 0.175,
                cache_write: 1.75,
                cache_write_1h: 1.75,
                reasoning: None,
                reasoning_mode: ReasoningMode::SameAsOutput,
                context_tiers: Vec::new(),
            },
        );
        let rate = lookup_model_rate("codex-auto-review", None, &p)
            .expect("direct auto-review price wins");
        assert_eq!(rate.input, 9.0);
        assert_eq!(rate.output, 10.0);
        assert_eq!(rate.cache_read, 1.0);
    }

    #[test]
    fn codex_auto_review_uses_gpt_5_2_codex_rates_without_double_billing_reasoning() {
        let mut p = PricingTable::new();
        p.insert(
            "gpt-5.2-codex".into(),
            ModelCost {
                input: 1.75,
                output: 14.0,
                cache_read: 0.175,
                cache_write: 1.75,
                cache_write_1h: 1.75,
                reasoning: None,
                reasoning_mode: ReasoningMode::SameAsOutput,
                context_tiers: Vec::new(),
            },
        );
        let c = cost_for_turn(
            &turn(
                "codex-auto-review",
                Usage {
                    input: 1_000_000,
                    output: 500_000,
                    reasoning: 250_000,
                    cache_read: 2_000_000,
                    cache_create_5m: 0,
                    cache_create_1h: 0,
                },
                SourceKind::Codex,
            ),
            &p,
        )
        .expect("auto-review turn is priced");
        assert_eq!(c.model, "codex-auto-review");
        assert_eq!(c.input, 1.75);
        assert_eq!(c.output, 7.0);
        assert_eq!(c.cache_read, 0.35);
        assert_eq!(c.reasoning, 0.0);
        assert_eq!(c.total, 9.1);
    }

    #[test]
    fn sum_costs_aggregates_each_field_and_labels_aggregate() {
        let a = CostBreakdown {
            model: "x".into(),
            total: 1.0,
            input: 0.5,
            output: 0.5,
            reasoning: 0.0,
            cache_read: 0.0,
            cache_create: 0.0,
        };
        let b = CostBreakdown {
            model: "y".into(),
            total: 2.0,
            input: 1.0,
            output: 1.0,
            reasoning: 0.0,
            cache_read: 0.0,
            cache_create: 0.0,
        };
        let s = sum_costs([&a, &b]);
        assert_eq!(s.model, "aggregate");
        assert_eq!(s.total, 3.0);
        assert_eq!(s.input, 1.5);
        assert_eq!(s.output, 1.5);
    }

    #[test]
    fn tally_unpriced_returns_zero_when_all_models_priced() {
        let p = load_builtin_pricing();
        let turns = vec![
            turn(
                "claude-sonnet-4-6",
                usage_with(100, 50, 0),
                SourceKind::ClaudeCode,
            ),
            turn(
                "claude-opus-4-7",
                usage_with(200, 100, 0),
                SourceKind::ClaudeCode,
            ),
        ];
        let (count, models) = tally_unpriced(&turns, &p);
        assert_eq!(count, 0);
        assert!(models.is_empty());
    }

    #[test]
    fn tally_unpriced_counts_turns_and_deduplicates_models() {
        let p = load_builtin_pricing();
        // "made-up-model-xyz" is not in the pricing table; appears in two turns.
        let turns = vec![
            turn(
                "made-up-model-xyz",
                usage_with(100, 50, 0),
                SourceKind::ClaudeCode,
            ),
            turn(
                "made-up-model-xyz",
                usage_with(200, 100, 0),
                SourceKind::ClaudeCode,
            ),
            turn(
                "claude-sonnet-4-6",
                usage_with(300, 150, 0),
                SourceKind::ClaudeCode,
            ),
        ];
        let (count, models) = tally_unpriced(&turns, &p);
        assert_eq!(count, 2, "two turns used the unknown model");
        assert_eq!(
            models,
            vec!["made-up-model-xyz"],
            "model listed exactly once"
        );
    }

    fn with_coverage(mut t: TurnRecord, has_input: bool, has_output: bool) -> TurnRecord {
        t.fidelity = Some(Fidelity {
            granularity: UsageGranularity::PerTurn,
            coverage: Coverage {
                has_input_tokens: has_input,
                has_output_tokens: has_output,
                ..Coverage::EMPTY
            },
            class: FidelityClass::UsageOnly,
        });
        t
    }

    #[test]
    fn codex_tiers_without_request_evidence_only_discount_multi_request_tasks() {
        let p = load_builtin_pricing();
        let usage = Usage {
            input: 400_000,
            ..Usage::default()
        };
        let mut task = turn("gpt-5.4", usage, SourceKind::Codex);
        task.request_count = Some(2);
        assert_eq!(cost_for_turn(&task, &p).unwrap().total, 1.0);
        task.request_count = Some(1);
        assert_eq!(cost_for_turn(&task, &p).unwrap().total, 2.0);
        task.source = SourceKind::CopilotCli;
        task.request_count = Some(2);
        assert_eq!(cost_for_turn(&task, &p).unwrap().total, 2.0);
    }

    /// A per-session aggregate sums requests whose sizes are unknown: three
    /// 100k-token gpt-5.4 calls total 300k, past the 272k tier, yet none of
    /// them crossed it, so the aggregate prices at the base rates.
    #[test]
    fn a_session_aggregate_prices_at_the_base_tier() {
        let p = load_builtin_pricing();
        let usage = Usage {
            input: 300_000,
            ..Usage::default()
        };
        let mut aggregate = turn("gpt-5.4", usage.clone(), SourceKind::CopilotCli);
        aggregate.fidelity = Some(Fidelity::new(
            UsageGranularity::PerSessionAggregate,
            Coverage::EMPTY,
        ));
        let per_turn = with_coverage(turn("gpt-5.4", usage, SourceKind::CopilotCli), true, true);
        let base = cost_for_turn(&aggregate, &p).expect("priced").input;
        let tiered = cost_for_turn(&per_turn, &p).expect("priced").input;
        assert!((base - 0.75).abs() < 1e-9, "{base}");
        assert!((tiered - 1.50).abs() < 1e-9, "{tiered}");
    }

    #[test]
    fn measured_zero_token_turns_cost_nothing_even_without_a_tariff() {
        let p = load_builtin_pricing();
        let synthetic = with_coverage(
            turn("<synthetic>", Usage::default(), SourceKind::ClaudeCode),
            true,
            true,
        );
        let c = cost_for_turn(&synthetic, &p).expect("measured zero tokens have a known cost");
        assert_eq!(c.model, "<synthetic>");
        assert_eq!(c.total, 0.0);
        assert_eq!(
            (c.input, c.output, c.reasoning, c.cache_read, c.cache_create),
            (0.0, 0.0, 0.0, 0.0, 0.0)
        );
        let (count, models) = tally_unpriced(
            &[
                synthetic,
                turn(
                    "made-up-model-xyz",
                    usage_with(0, 1, 0),
                    SourceKind::ClaudeCode,
                ),
            ],
            &p,
        );
        assert_eq!(count, 1);
        assert_eq!(models, vec!["made-up-model-xyz"]);
    }

    #[test]
    fn unmeasured_zero_usage_stays_unpriced_without_a_tariff() {
        let p = load_builtin_pricing();
        let zero = || turn("made-up-model-xyz", Usage::default(), SourceKind::Codex);
        assert!(cost_for_turn(&zero(), &p).is_none(), "no fidelity record");
        assert!(cost_for_turn(&with_coverage(zero(), true, false), &p).is_none());
        assert!(cost_for_turn(&with_coverage(zero(), false, true), &p).is_none());
        let some_tokens = with_coverage(
            turn(
                "made-up-model-xyz",
                usage_with(0, 1, 0),
                SourceKind::ClaudeCode,
            ),
            true,
            true,
        );
        assert!(cost_for_turn(&some_tokens, &p).is_none());
    }

    #[test]
    fn tally_unpriced_counts_every_model_request() {
        let p = load_builtin_pricing();
        let mut multi = turn(
            "made-up-model-xyz",
            usage_with(100, 50, 0),
            SourceKind::Codex,
        );
        multi.request_count = Some(7);
        let single = turn("made-up-model-xyz", usage_with(10, 5, 0), SourceKind::Codex);
        let priced = turn(
            "claude-sonnet-4-6",
            usage_with(300, 150, 0),
            SourceKind::ClaudeCode,
        );
        let (count, models) = tally_unpriced(&[multi, single, priced], &p);
        assert_eq!(count, 8, "unpriced count shares turnCount's request unit");
        assert_eq!(models, vec!["made-up-model-xyz"]);
    }

    #[test]
    fn sum_costs_on_empty_input_returns_zero_aggregate() {
        let empty: Vec<CostBreakdown> = vec![];
        let s = sum_costs(empty.iter());
        assert_eq!(s.model, "aggregate");
        assert_eq!(s.total, 0.0);
    }

    #[test]
    fn replicate_checks_the_version_then_owner_then_bare_model() {
        let table = crate::analyze::pricing::parse_pricing(
            r#"{"replicate":{"models":{
                "owner/model:012a":{"cost":{"input":4,"output":5}},
                "owner/model":{"cost":{"input":2,"output":3}},
                "model":{"cost":{"input":1,"output":2}}
            }}}"#,
        )
        .unwrap();
        let input = |id: &str| lookup_model_rate(id, None, &table).unwrap().input;
        assert_eq!(input("replicate/owner/model:012a"), 4.0);
        assert_eq!(input("replicate/owner/model:abcd"), 2.0);
        assert_eq!(input("replicate/owner/model"), 2.0);
        assert_eq!(input("replicate/other/model:abcd"), 1.0);
        assert!(lookup_model_rate("replicate/owner/model:preview", None, &table).is_none());
    }

    #[test]
    fn a_superseded_chat_record_adds_no_spend_or_missing_price() {
        let mut row = with_coverage(
            turn("unknown", Usage::default(), SourceKind::Grok),
            false,
            false,
        );
        let pricing = PricingTable::default();
        assert!(cost_for_turn(&row, &pricing).is_none());
        row.request_count = Some(0);
        assert_eq!(cost_for_turn(&row, &pricing).unwrap().total, 0.0);
        assert_eq!(tally_unpriced(&[row], &pricing), (0, vec![]));
    }
}
