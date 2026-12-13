//! Identify explicit router prefixes without changing stored model IDs.
//! Synthetic accepts accounts/fireworks/models/, synthetic/ and hf:.
//! OpenRouter, Together, Replicate and Groq require their own prefix.
//! A bare owner/model pair never establishes which router was used.

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProviderResolution {
    /// Resolved provider label (e.g. `"synthetic"`). `None` when no rule
    /// matched — callers fall back to whatever provider their data source
    /// already implies.
    pub provider: Option<String>,
    /// Model identifier with the routing prefix stripped, suitable for
    /// pricing lookup. Equal to the input string when no rule matched.
    pub normalized_model: String,
    /// Name of the rule that fired, or `None` if none did.
    pub matched_rule: Option<String>,
}

#[derive(Debug)]
pub(crate) struct ProviderRule {
    name: &'static str,
    provider: &'static str,
    prefix: &'static str,
    normalize: fn(&str) -> Option<&str>,
}

fn bare(id: &str) -> Option<&str> {
    (!id.is_empty() && !id.contains('/')).then_some(id)
}

fn qualified(id: &str) -> Option<&str> {
    let (owner, model) = id.split_once('/')?;
    bare(owner)?;
    bare(model)
}

fn bare_or_qualified(id: &str) -> Option<&str> {
    qualified(id).or_else(|| bare(id))
}

fn replicate(id: &str) -> Option<&str> {
    let model = qualified(id)?;
    match model.split_once(':') {
        None => Some(model),
        Some((name, hash)) if !hash.is_empty() && hash.bytes().all(|b| b.is_ascii_hexdigit()) => {
            bare(name)
        }
        _ => None,
    }
}

fn nonempty(id: &str) -> Option<&str> {
    (!id.is_empty()).then_some(id)
}

/// First matching prefix and valid model shape wins. Only explicit router
/// names may consume an owner segment. Ordinary owner/model IDs stay intact.
pub(crate) fn default_rules() -> &'static [ProviderRule] {
    static RULES: &[ProviderRule] = &[
        ProviderRule {
            name: "synthetic-fireworks",
            provider: "synthetic",
            prefix: "accounts/fireworks/models/",
            normalize: nonempty,
        },
        ProviderRule {
            name: "synthetic-explicit",
            provider: "synthetic",
            prefix: "synthetic/",
            normalize: nonempty,
        },
        ProviderRule {
            name: "synthetic-huggingface",
            provider: "synthetic",
            prefix: "hf:",
            normalize: |id| nonempty(strip_provider_prefix(id)),
        },
        ProviderRule {
            name: "openrouter-prefixed",
            provider: "openrouter",
            prefix: "openrouter/",
            normalize: bare_or_qualified,
        },
        ProviderRule {
            name: "together-prefixed",
            provider: "together",
            prefix: "together/",
            normalize: qualified,
        },
        ProviderRule {
            name: "replicate-prefixed",
            provider: "replicate",
            prefix: "replicate/",
            normalize: replicate,
        },
        ProviderRule {
            name: "groq-prefixed",
            provider: "groq",
            prefix: "groq/",
            normalize: bare_or_qualified,
        },
    ];
    RULES
}

/// Resolve a provider + normalized model id from a raw model string against
/// the default rule set. Pure / deterministic; safe to call per-turn at
/// query time.
pub(crate) fn resolve_provider(model: &str) -> ProviderResolution {
    resolve_provider_with_rules(model, default_rules())
}

/// Strip a leading `provider/` prefix from a model id, returning the bare
/// model name. `anthropic/claude-x` → `claude-x`; an id with no `/` is
/// returned unchanged. Shared by the cost lookup and provider aggregation
/// paths so both strip prefixes identically.
pub(crate) fn strip_provider_prefix(model: &str) -> &str {
    match model.find('/') {
        Some(i) => &model[i + 1..],
        None => model,
    }
}

/// Like [`resolve_provider`] but uses an explicit rule set — used by the
/// public analyzer surface to thread `AggregateByProviderOptions::rules`
/// through, and by tests to exercise extension scenarios.
pub(crate) fn resolve_provider_with_rules(
    model: &str,
    rules: &[ProviderRule],
) -> ProviderResolution {
    for rule in rules {
        if let Some(normalized) = model.strip_prefix(rule.prefix).and_then(rule.normalize) {
            return ProviderResolution {
                provider: Some(rule.provider.to_string()),
                normalized_model: normalized.to_string(),
                matched_rule: Some(rule.name.to_string()),
            };
        }
    }
    ProviderResolution {
        provider: None,
        normalized_model: model.to_string(),
        matched_rule: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fireworks_prefix_strips_to_bare_model() {
        let r = resolve_provider("accounts/fireworks/models/llama-3.1-405b");
        assert_eq!(r.provider.as_deref(), Some("synthetic"));
        assert_eq!(r.normalized_model, "llama-3.1-405b");
        assert_eq!(r.matched_rule.as_deref(), Some("synthetic-fireworks"));
    }

    #[test]
    fn synthetic_explicit_prefix_strips() {
        let r = resolve_provider("synthetic/qwen3-coder");
        assert_eq!(r.provider.as_deref(), Some("synthetic"));
        assert_eq!(r.normalized_model, "qwen3-coder");
        assert_eq!(r.matched_rule.as_deref(), Some("synthetic-explicit"));
    }

    #[test]
    fn hf_prefix_strips_org_segment() {
        let r = resolve_provider("hf:deepseek-ai/deepseek-r1-distill");
        assert_eq!(r.provider.as_deref(), Some("synthetic"));
        assert_eq!(r.normalized_model, "deepseek-r1-distill");
        assert_eq!(r.matched_rule.as_deref(), Some("synthetic-huggingface"));
    }

    #[test]
    fn hf_with_no_org_segment_routes_to_synthetic() {
        let r = resolve_provider("hf:llama-3-70b");
        assert_eq!(r.provider.as_deref(), Some("synthetic"));
        assert_eq!(r.normalized_model, "llama-3-70b");
    }

    #[test]
    fn no_match_returns_input_unchanged() {
        let r = resolve_provider("claude-sonnet-4-6");
        assert_eq!(r.provider, None);
        assert_eq!(r.normalized_model, "claude-sonnet-4-6");
        assert_eq!(r.matched_rule, None);
    }

    #[test]
    fn anthropic_provider_prefix_is_left_to_cost_fallback() {
        // The reattribution layer is intentionally narrow: it does not own
        // the generic `provider/model` strip — that's still cost.rs's job.
        let r = resolve_provider("anthropic/claude-sonnet-4-6");
        assert_eq!(r.provider, None);
        assert_eq!(r.normalized_model, "anthropic/claude-sonnet-4-6");
    }

    #[test]
    fn first_matching_rule_wins() {
        // Sanity check: explicit `synthetic/` should not also accidentally
        // match `hf:`, and the fireworks rule should win over any later rule
        // that could swallow it.
        let r = resolve_provider("accounts/fireworks/models/synthetic/foo");
        assert_eq!(r.matched_rule.as_deref(), Some("synthetic-fireworks"));
        assert_eq!(r.normalized_model, "synthetic/foo");
    }

    #[test]
    fn accepts_a_custom_rule_set() {
        let rules = [
            ProviderRule {
                name: "first",
                provider: "custom",
                prefix: "openrouter/",
                normalize: nonempty,
            },
            ProviderRule {
                name: "second",
                provider: "other",
                prefix: "openrouter/",
                normalize: qualified,
            },
        ];
        let r = resolve_provider_with_rules("openrouter/anthropic/claude-sonnet-4-6", &rules);
        assert_eq!(r.provider.as_deref(), Some("custom"));
        assert_eq!(r.normalized_model, "anthropic/claude-sonnet-4-6");
    }

    #[test]
    fn explicit_routes_strip_only_recognized_prefixes_and_versions() {
        for (id, provider, model) in [
            (
                "openrouter/anthropic/claude-sonnet-4.5",
                "openrouter",
                "claude-sonnet-4.5",
            ),
            ("openrouter/auto", "openrouter", "auto"),
            ("together/meta-llama/Llama-3", "together", "Llama-3"),
            ("replicate/owner/model:0afB", "replicate", "model"),
            ("replicate/owner/model", "replicate", "model"),
            ("groq/mixtral", "groq", "mixtral"),
            ("groq/qwen/qwen3.6-27b", "groq", "qwen3.6-27b"),
        ] {
            let r = resolve_provider(id);
            assert_eq!(r.provider.as_deref(), Some(provider));
            assert_eq!(r.normalized_model, model);
            assert_eq!(r.matched_rule, Some(format!("{provider}-prefixed")));
            assert_eq!(resolve_provider(model).provider, None);
        }
        for id in [
            "openrouter/",
            "openrouter//model",
            "replicate/org/model:preview",
            "groq/x/y/z",
        ] {
            assert_eq!(resolve_provider(id).provider, None);
        }
    }
}
