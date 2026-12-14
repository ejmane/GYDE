use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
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
    pub max_output_tokens: u32,
    pub request_timeout_secs: u64,
    pub retries: u32,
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
            max_output_tokens: 8000,
            request_timeout_secs: 180,
            retries: 3,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ScanConfig {
    pub exclude: Vec<String>,
    pub focus: Vec<String>,
    pub max_file_bytes: u64,
    pub max_total_chars: usize,
    pub chunk_chars: usize,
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
            max_file_bytes: 200_000,
            max_total_chars: 1_500_000,
            chunk_chars: 120_000,
        }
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
            dir: PathBuf::from("./guide"),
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
        assert_eq!(cfg.ai.model, "gpt-4o-mini");
        assert!(!cfg.scan.exclude.is_empty());
    }

    #[test]
    fn partial_config_uses_defaults() {
        let cfg: Config = toml::from_str("[ai]\nmodel = \"x\"\n").unwrap();
        assert_eq!(cfg.ai.model, "x");
        assert_eq!(cfg.ai.provider, "openai");
        assert_eq!(cfg.scan.max_file_bytes, 200_000);
    }
}
