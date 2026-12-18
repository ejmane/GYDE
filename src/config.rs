use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const CONFIG_FILE: &str = "config.toml";
pub const CONFIG_TEMPLATE: &str = include_str!("../config.example.toml");

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub ai: AiConfig,
    pub scan: ScanConfig,
    pub output: OutputConfig,
    pub guide: GuideConfig,
    pub secrets: SecretsConfig,
}

impl Config {
    pub fn load(explicit: Option<&Path>) -> Result<(Self, Option<PathBuf>)> {
        match locate(explicit) {
            Some(path) => {
                let text = std::fs::read_to_string(&path)
                    .with_context(|| format!("reading {}", path.display()))?;
                let cfg: Config =
                    toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
                Ok((cfg, Some(path)))
            }
            None => Ok((Config::default(), None)),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AiConfig {
    pub provider: String,
    pub base_url: Option<String>,
    pub model: String,
    pub api_key: Option<String>,
    pub api_key_env: Option<String>,
    pub temperature: f32,
    /// Optional reasoning effort for models that support it (`low`, `high`,
    /// `max`). Sent as `reasoning_effort` on OpenAI-compatible endpoints.
    pub reasoning_effort: Option<String>,
    /// Stream the reply token by token. Keeps long requests alive and shows
    /// progress while the model is still generating.
    pub stream: bool,
    pub max_output_tokens: u32,
    pub request_timeout_secs: u64,
    pub retries: u32,
    /// Optional price overrides in USD per million tokens (used when the
    /// model is not in the built-in price table).
    pub input_price_per_mtok: Option<f64>,
    pub output_price_per_mtok: Option<f64>,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            provider: "openai".into(),
            base_url: None,
            model: "gpt-4o-mini".into(),
            api_key: None,
            api_key_env: None,
            temperature: 0.2,
            reasoning_effort: None,
            stream: false,
            max_output_tokens: 8000,
            request_timeout_secs: 180,
            retries: 3,
            input_price_per_mtok: None,
            output_price_per_mtok: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ScanConfig {
    pub exclude: Vec<String>,
    pub focus: Vec<String>,
    /// Named groups of paths for `--focus` / `scan.focus`.
    #[serde(
        default = "default_focus_presets",
        deserialize_with = "merge_focus_presets"
    )]
    pub focus_presets: BTreeMap<String, Vec<String>>,
    pub max_file_bytes: u64,
    pub max_total_chars: usize,
    pub chunk_chars: usize,
}

fn default_focus_presets() -> BTreeMap<String, Vec<String>> {
    let list = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let frontend = list(&[
        "frontend",
        "client",
        "web",
        "src/components",
        "src/pages",
        "src/views",
        "src/hooks",
        "src/styles",
        "public",
        "static",
        "templates",
        "index.html",
    ]);
    let mut presets = BTreeMap::new();
    presets.insert(
        "backend".to_string(),
        list(&[
            "server",
            "api",
            "backend",
            "src/api",
            "src/server",
            "src/routes",
            "src/models",
            "src/db",
            "src/services",
            "src/handlers",
            "src/controllers",
            "cmd",
            "internal",
            "pkg",
            "migrations",
        ]),
    );
    presets.insert("frontend".to_string(), frontend.clone());
    presets.insert("ui".to_string(), frontend);
    presets.insert(
        "tests".to_string(),
        list(&["tests", "test", "__tests__", "spec", "e2e", "src/test"]),
    );
    presets.insert(
        "docs".to_string(),
        list(&["docs", "README", "CHANGELOG", "CONTRIBUTING"]),
    );
    presets.insert(
        "data".to_string(),
        list(&["migrations", "schema", "db", "models", "prisma", "sql"]),
    );
    presets
}

/// Custom presets extend the built-in ones instead of replacing them.
fn merge_focus_presets<'de, D>(deserializer: D) -> Result<BTreeMap<String, Vec<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let custom = BTreeMap::<String, Vec<String>>::deserialize(deserializer)?;
    let mut merged = default_focus_presets();
    merged.extend(custom);
    Ok(merged)
}

impl Default for ScanConfig {
    fn default() -> Self {
        Self {
            exclude: [
                ".git",
                "node_modules",
                "target",
                "dist",
                "build",
                "vendor",
                ".venv",
                "venv",
                "__pycache__",
                ".next",
                ".nuxt",
                "coverage",
                ".idea",
                ".vscode",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect(),
            focus: Vec::new(),
            focus_presets: default_focus_presets(),
            max_file_bytes: 200_000,
            max_total_chars: 1_500_000,
            chunk_chars: 120_000,
        }
    }
}

impl ScanConfig {
    /// Expand preset names in `values` into their paths. A value that looks
    /// like a path (contains a separator, starts with `.`, or exists in the
    /// project) is always kept literally.
    pub fn expand_focus(&self, root: &Path, values: &[String]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for value in values {
            let literal = value.starts_with('.')
                || value.contains('/')
                || value.contains('\\')
                || root.join(value).exists();
            let preset = if literal {
                None
            } else {
                self.focus_presets.get(value)
            };
            let expanded: Vec<String> = match preset {
                Some(paths) => paths.clone(),
                None => vec![value.clone()],
            };
            for path in expanded {
                if !out.contains(&path) {
                    out.push(path);
                }
            }
        }
        out
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct OutputConfig {
    pub dir: PathBuf,
    pub open_browser: bool,
    pub write_markdown: bool,
}

impl Default for OutputConfig {
    fn default() -> Self {
        Self {
            dir: PathBuf::from("./rebuild-output"),
            open_browser: true,
            write_markdown: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GuideConfig {
    pub max_steps: usize,
    pub excerpt_chars: usize,
}

impl Default for GuideConfig {
    fn default() -> Self {
        Self {
            max_steps: 10,
            excerpt_chars: 30_000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SecretsConfig {
    pub env_allowlist: Vec<String>,
    pub allow_paths: Vec<String>,
    pub extra_patterns: Vec<String>,
}

impl Default for SecretsConfig {
    fn default() -> Self {
        Self {
            env_allowlist: vec![
                "NODE_ENV".into(),
                "PORT".into(),
                "HOST".into(),
                "DEBUG".into(),
            ],
            allow_paths: Vec::new(),
            extra_patterns: Vec::new(),
        }
    }
}

/// Find the config file: explicit path, then cwd, then next to the
/// executable, then the user config directory.
pub fn locate(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = explicit {
        return Some(path.to_path_buf());
    }
    let cwd = PathBuf::from(CONFIG_FILE);
    if cwd.exists() {
        return Some(cwd);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join(CONFIG_FILE);
            if candidate.exists() {
                return Some(candidate);
            }
        }
    }
    if let Some(dir) = dirs::config_dir() {
        let candidate = dir.join("rebuild").join(CONFIG_FILE);
        if candidate.exists() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_parses() {
        let cfg: Config = toml::from_str(CONFIG_TEMPLATE).unwrap();
        assert_eq!(cfg.ai.model, "subq-savant-1.4");
        assert!(!cfg.scan.exclude.is_empty());
    }

    #[test]
    fn partial_config_uses_defaults() {
        let cfg: Config = toml::from_str("[ai]\nmodel = \"x\"\n").unwrap();
        assert_eq!(cfg.ai.model, "x");
        assert_eq!(cfg.ai.provider, "openai");
        assert_eq!(cfg.scan.max_file_bytes, 200_000);
    }

    #[test]
    fn focus_presets_expand() {
        let cfg = Config::default();
        let root = Path::new("/definitely/not/a/real/path");
        let expanded = cfg
            .scan
            .expand_focus(root, &["frontend".to_string(), "src/extra".to_string()]);
        assert!(expanded.iter().any(|p| p == "src/components"));
        assert!(expanded.iter().any(|p| p == "src/extra"));
    }

    #[test]
    fn a_real_path_wins_over_a_preset() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("frontend")).unwrap();
        let cfg = Config::default();
        let expanded = cfg.scan.expand_focus(dir.path(), &["frontend".to_string()]);
        assert_eq!(expanded, vec!["frontend".to_string()]);
    }

    #[test]
    fn custom_presets_are_merged() {
        let cfg: Config = toml::from_str("[scan.focus_presets]\nmine = [\"a\", \"b\"]\n").unwrap();
        assert!(cfg.scan.focus_presets.contains_key("mine"));
        assert!(cfg.scan.focus_presets.contains_key("backend"));
    }
}
