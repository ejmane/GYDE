//! Rough price estimates for the models Rebuild knows about.
//!
//! Prices are US dollars per million tokens and are only a convenience: they
//! go stale, so they can be overridden in the config with
//! `ai.input_price_per_mtok` / `ai.output_price_per_mtok`.

use crate::config::AiConfig;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Price {
    pub input_per_mtok: f64,
    pub output_per_mtok: f64,
}

impl Price {
    pub fn cost(self, input_tokens: u64, output_tokens: u64) -> f64 {
        (input_tokens as f64 * self.input_per_mtok + output_tokens as f64 * self.output_per_mtok)
            / 1_000_000.0
    }
}

/// Match by substring, most specific first: `gpt-4o-mini` must come before
/// `gpt-4o`.
const TABLE: &[(&str, f64, f64)] = &[
    ("gpt-4o-mini", 0.15, 0.60),
    ("gpt-4o", 2.50, 10.00),
    ("gpt-4.1-mini", 0.40, 1.60),
    ("gpt-4.1-nano", 0.10, 0.40),
    ("gpt-4.1", 2.00, 8.00),
    ("gpt-4-turbo", 10.00, 30.00),
    ("gpt-3.5-turbo", 0.50, 1.50),
    ("o4-mini", 1.10, 4.40),
    ("o3-mini", 1.10, 4.40),
    ("o3", 2.00, 8.00),
    ("claude-3-5-haiku", 0.80, 4.00),
    ("claude-3-5-sonnet", 3.00, 15.00),
    ("claude-3-haiku", 0.25, 1.25),
    ("claude-sonnet-4", 3.00, 15.00),
    ("claude-opus-4", 15.00, 75.00),
    ("gemini-2.0-flash-lite", 0.075, 0.30),
    ("gemini-2.0-flash", 0.10, 0.40),
    ("gemini-1.5-flash", 0.075, 0.30),
    ("gemini-1.5-pro", 1.25, 5.00),
    ("deepseek", 0.27, 1.10),
    ("mistral", 0.20, 0.60),
    ("llama", 0.05, 0.08),
];

fn is_local_provider(provider: &str) -> bool {
    matches!(
        provider.to_ascii_lowercase().as_str(),
        "ollama" | "local" | "lmstudio" | "lm-studio" | "vllm"
    )
}

/// The price for a provider/model pair, or `None` when the model is unknown.
pub fn price(provider: &str, model: &str, cfg: Option<&AiConfig>) -> Option<Price> {
    if let Some(cfg) = cfg {
        if let (Some(input), Some(output)) = (cfg.input_price_per_mtok, cfg.output_price_per_mtok) {
            return Some(Price {
                input_per_mtok: input,
                output_per_mtok: output,
            });
        }
    }
    if is_local_provider(provider) {
        return Some(Price {
            input_per_mtok: 0.0,
            output_per_mtok: 0.0,
        });
    }
    let needle = model.to_ascii_lowercase();
    TABLE
        .iter()
        .find(|(name, _, _)| needle.contains(name))
        .map(|(_, input, output)| Price {
            input_per_mtok: *input,
            output_per_mtok: *output,
        })
}

/// A rough guess at how many input and output tokens a full run will use.
///
/// The scanned text is sent once while summarizing; every later pass re-sends
/// a compact context. Output grows with the number of steps.
pub fn estimate_run_tokens(scan_tokens: u64, max_steps: u64) -> (u64, u64) {
    let input = scan_tokens + 15_000 + max_steps * 10_000;
    let output = 2_000 + max_steps * 2_500;
    (input, output)
}

pub fn format_usd(amount: f64) -> String {
    if amount == 0.0 {
        "free".to_string()
    } else if amount < 0.01 {
        format!("~${:.4}", amount)
    } else {
        format!("~${:.2}", amount)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_specific_model() {
        let p = price("openai", "gpt-4o-mini", None).unwrap();
        assert_eq!(p.input_per_mtok, 0.15);
        let p = price("openai", "gpt-4o", None).unwrap();
        assert_eq!(p.input_per_mtok, 2.50);
    }

    #[test]
    fn local_is_free() {
        let p = price("ollama", "llama3", None).unwrap();
        assert_eq!(p.cost(1_000_000, 1_000_000), 0.0);
    }

    #[test]
    fn config_overrides_the_table() {
        let cfg = AiConfig {
            input_price_per_mtok: Some(1.0),
            output_price_per_mtok: Some(2.0),
            ..AiConfig::default()
        };
        let p = price("openai", "gpt-4o", Some(&cfg)).unwrap();
        assert_eq!(p.input_per_mtok, 1.0);
    }

    #[test]
    fn unknowns_are_none() {
        assert!(price("openai", "some-new-model", None).is_none());
    }

    #[test]
    fn formats_small_amounts() {
        assert_eq!(format_usd(0.0), "free");
        assert_eq!(format_usd(0.00123), "~$0.0012");
        assert_eq!(format_usd(1.5), "~$1.50");
    }
}
