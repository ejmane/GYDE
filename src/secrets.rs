//! Secret detection and redaction.
//!
//! Everything here runs locally before any text is sent to an AI. The goal is
//! to keep enough context for the model to understand the app while making
//! sure credentials never leave the machine.

use anyhow::{Context, Result};
use globset::{Glob, GlobSet, GlobSetBuilder};
use regex::Regex;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use crate::config::SecretsConfig;

#[derive(Debug, Clone)]
pub struct Redaction {
    pub kind: String,
    /// Kept for debugging and future per-line reporting.
    #[allow(dead_code)]
    pub line: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Filtered {
    pub text: String,
    pub redactions: Vec<Redaction>,
}

impl Filtered {
    pub fn counts(&self) -> BTreeMap<String, usize> {
        let mut map = BTreeMap::new();
        for r in &self.redactions {
            *map.entry(r.kind.clone()).or_insert(0) += 1;
        }
        map
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathClass {
    Normal,
    EnvFile,
    Exclude(&'static str),
}

struct TokenRule {
    kind: &'static str,
    re: Regex,
}

pub struct SecretFilter {
    token_rules: Vec<TokenRule>,
    extra_rules: Vec<TokenRule>,
    private_key: Regex,
    quoted_assignment: Regex,
    bare_assignment: Regex,
    suspicious_key: Regex,
    entropy_candidate: Regex,
    env_allowlist: HashSet<String>,
    allow_paths: GlobSet,
}

/// Well-known credential formats.
const TOKEN_PATTERNS: &[(&str, &str)] = &[
    ("openai/anthropic key", r"sk-(?:ant-)?[A-Za-z0-9_-]{20,}"),
    (
        "github token",
        r"gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}",
    ),
    ("aws access key", r"AKIA[0-9A-Z]{16}"),
    ("google api key", r"AIza[0-9A-Za-z_-]{35}"),
    ("slack token", r"xox[baprs]-[A-Za-z0-9-]{10,}"),
    ("stripe key", r"[sr]k_live_[A-Za-z0-9]{20,}"),
    (
        "jwt",
        r"eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}",
    ),
    ("gitlab token", r"glpat-[A-Za-z0-9_-]{20,}"),
    ("sendgrid key", r"SG\.[A-Za-z0-9_-]{22}\.[A-Za-z0-9_-]{43}"),
    ("npm token", r"npm_[A-Za-z0-9]{36}"),
    ("huggingface token", r"hf_[A-Za-z0-9]{30,}"),
    ("google oauth secret", r"GOCSPX-[A-Za-z0-9_-]{20,}"),
    (
        "slack webhook",
        r"https://hooks\.slack\.com/services/[A-Za-z0-9/]+",
    ),
    (
        "discord webhook",
        r"https://(?:canary\.|ptb\.)?discord(?:app)?\.com/api/webhooks/[0-9]+/[A-Za-z0-9_-]+",
    ),
];

const ASSIGNMENT_KEY: &str = r"(?:api[_-]?key|secret|token|passwd|password|pwd|credential|private[_-]?key|access[_-]?key|client[_-]?secret|auth[_-]?key)";

impl SecretFilter {
    pub fn new(cfg: &SecretsConfig) -> Result<Self> {
        let mut token_rules = Vec::new();
        for (kind, pattern) in TOKEN_PATTERNS {
            token_rules.push(TokenRule {
                kind,
                re: Regex::new(pattern)
                    .with_context(|| format!("invalid builtin pattern {kind}"))?,
            });
        }

        let mut extra_rules = Vec::new();
        for pattern in &cfg.extra_patterns {
            extra_rules.push(TokenRule {
                kind: "custom pattern",
                re: Regex::new(pattern)
                    .with_context(|| format!("invalid extra secret pattern: {pattern}"))?,
            });
        }

        let quoted_assignment = Regex::new(&format!(
            r#"(?i)([A-Za-z0-9_.-]*{ASSIGNMENT_KEY}[A-Za-z0-9_.-]*)\s*[:=]\s*["']([^"'\n]{{4,}})["']"#
        ))?;
        let bare_assignment = Regex::new(&format!(
            r#"(?i)([A-Za-z0-9_.-]*{ASSIGNMENT_KEY}[A-Za-z0-9_.-]*)\s*[:=]\s*([^\s,;#}}\]\)"']{{6,}})"#
        ))?;

        let mut builder = GlobSetBuilder::new();
        for pattern in &cfg.allow_paths {
            builder.add(
                Glob::new(pattern)
                    .with_context(|| format!("invalid allow_paths glob: {pattern}"))?,
            );
        }

        Ok(Self {
            token_rules,
            extra_rules,
            private_key: Regex::new(
                r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?-----END [A-Z0-9 ]*PRIVATE KEY-----",
            )?,
            quoted_assignment,
            bare_assignment,
            suspicious_key: Regex::new(
                r"(?i)(api[_-]?key|secret|token|passw|credential|private[_-]?key|auth[_-]?key)",
            )?,
            entropy_candidate: Regex::new(r"[A-Za-z0-9+/=_-]{24,}")?,
            env_allowlist: cfg.env_allowlist.iter().cloned().collect(),
            allow_paths: builder.build()?,
        })
    }

    /// Decide how a path should be treated before its contents are read.
    pub fn classify_path(&self, rel: &Path) -> PathClass {
        if self.allow_paths.is_match(rel) {
            return PathClass::Normal;
        }

        let name = rel
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let components: Vec<String> = rel
            .components()
            .filter_map(|c| c.as_os_str().to_str().map(|s| s.to_ascii_lowercase()))
            .collect();
        let ext = rel
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        if name == ".env" || name.starts_with(".env.") {
            if is_env_example(&name) {
                return PathClass::Normal;
            }
            return PathClass::EnvFile;
        }

        if components
            .iter()
            .any(|c| matches!(c.as_str(), ".ssh" | ".aws" | ".gnupg"))
        {
            return PathClass::Exclude("sensitive directory");
        }
        if matches!(
            name.as_str(),
            ".git-credentials" | ".netrc" | ".npmrc" | ".pypirc" | ".htpasswd"
        ) {
            return PathClass::Exclude("credential file");
        }
        if name.starts_with("id_rsa")
            || name.starts_with("id_ed25519")
            || name.starts_with("id_ecdsa")
            || name.starts_with("id_dsa")
        {
            return PathClass::Exclude("private key");
        }
        if matches!(
            ext.as_str(),
            "pem" | "key" | "p12" | "pfx" | "jks" | "keystore" | "ppk" | "der"
        ) {
            return PathClass::Exclude("key material");
        }
        if name.contains("service-account") && ext == "json" {
            return PathClass::Exclude("service account credentials");
        }
        if name.contains("credential") && matches!(ext.as_str(), "json" | "yml" | "yaml" | "toml") {
            return PathClass::Exclude("credentials file");
        }
        if name.starts_with("secrets.")
            || matches!(
                name.as_str(),
                "secrets.json" | "secrets.yml" | "secrets.yaml"
            )
        {
            return PathClass::Exclude("secrets file");
        }

        PathClass::Normal
    }

    /// Redact the values in a .env file, keeping keys and comments.
    pub fn redact_env(&self, text: &str) -> Filtered {
        let mut out = String::with_capacity(text.len());
        let mut redactions = Vec::new();
        let mut first = true;
        for (i, line) in text.lines().enumerate() {
            if !first {
                out.push('\n');
            }
            first = false;
            let trimmed = line.trim_start();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                out.push_str(line);
            } else if let Some((key_part, _value)) = line.split_once('=') {
                let key = key_part.trim().trim_start_matches("export ").trim();
                if self.env_allowlist.contains(key) {
                    out.push_str(line);
                } else {
                    out.push_str(key_part.trim_end());
                    out.push_str("=<redacted>");
                    redactions.push(Redaction {
                        kind: "env value".into(),
                        line: i + 1,
                    });
                }
            } else {
                out.push_str(line);
            }
        }
        if text.ends_with('\n') {
            out.push('\n');
        }

        // Comments and odd lines can still contain credentials.
        let mut second = self.filter_text(Path::new(".env"), &out);
        redactions.append(&mut second.redactions);
        Filtered {
            text: second.text,
            redactions,
        }
    }

    /// Redact secrets from an ordinary text file.
    pub fn filter_text(&self, rel: &Path, text: &str) -> Filtered {
        let mut redactions = Vec::new();
        let mut current = text.to_string();

        current = replace_group(
            &self.private_key,
            0,
            &current,
            "private key",
            &mut redactions,
        );
        for rule in self.token_rules.iter().chain(self.extra_rules.iter()) {
            current = replace_group(&rule.re, 0, &current, rule.kind, &mut redactions);
        }
        current = redact_assignments(&self.quoted_assignment, &current, rel, &mut redactions);
        current = redact_assignments(&self.bare_assignment, &current, rel, &mut redactions);
        current = self.redact_entropy(&current, &mut redactions);

        Filtered {
            text: current,
            redactions,
        }
    }

    fn redact_entropy(&self, text: &str, redactions: &mut Vec<Redaction>) -> String {
        let mut out = String::with_capacity(text.len());
        for (i, line) in text.lines().enumerate() {
            if !self.suspicious_key.is_match(line) {
                out.push_str(line);
            } else {
                let mut last = 0;
                for m in self.entropy_candidate.find_iter(line) {
                    let token = m.as_str();
                    if token.chars().count() < 24
                        || shannon_entropy(token) < 4.0
                        || !token.chars().any(|c| c.is_ascii_digit())
                        || !token.chars().any(|c| c.is_ascii_alphabetic())
                        || looks_placeholder(token)
                    {
                        continue;
                    }
                    out.push_str(&line[last..m.start()]);
                    out.push_str("<redacted>");
                    last = m.end();
                    redactions.push(Redaction {
                        kind: "high-entropy value".into(),
                        line: i + 1,
                    });
                }
                out.push_str(&line[last..]);
            }
            out.push('\n');
        }
        if !text.ends_with('\n') {
            out.pop();
        }
        out
    }
}

fn is_env_example(name: &str) -> bool {
    [".example", ".sample", ".template", ".dist", ".defaults"]
        .iter()
        .any(|suffix| name.ends_with(suffix))
}

fn replace_group(
    re: &Regex,
    group: usize,
    text: &str,
    kind: &str,
    redactions: &mut Vec<Redaction>,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for caps in re.captures_iter(text) {
        let Some(m) = caps.get(group) else { continue };
        out.push_str(&text[last..m.start()]);
        out.push_str("<redacted>");
        last = m.end();
        redactions.push(Redaction {
            kind: kind.into(),
            line: line_of(text, m.start()),
        });
    }
    out.push_str(&text[last..]);
    out
}

fn redact_assignments(
    re: &Regex,
    text: &str,
    rel: &Path,
    redactions: &mut Vec<Redaction>,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for caps in re.captures_iter(text) {
        let key = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        let Some(value) = caps.get(2) else { continue };
        if !should_redact_value(rel, key, value.as_str()) {
            continue;
        }
        out.push_str(&text[last..value.start()]);
        out.push_str("<redacted>");
        last = value.end();
        redactions.push(Redaction {
            kind: "assigned value".into(),
            line: line_of(text, value.start()),
        });
    }
    out.push_str(&text[last..]);
    out
}

fn should_redact_value(rel: &Path, key: &str, value: &str) -> bool {
    let v = value.trim();
    if v.is_empty() || looks_placeholder(v) {
        return false;
    }
    let key = key.to_ascii_lowercase();
    if is_config_like(rel) {
        return true;
    }
    let has_digit = v.chars().any(|c| c.is_ascii_digit());
    let has_alpha = v.chars().any(|c| c.is_ascii_alphabetic());
    if key.contains("pass") && v.chars().count() >= 4 {
        return true;
    }
    (has_digit && has_alpha && v.len() >= 10) || (shannon_entropy(v) >= 3.5 && v.len() >= 20)
}

fn is_config_like(rel: &Path) -> bool {
    let ext = rel
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let name = rel
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    name.starts_with(".env")
        || name.starts_with("config")
        || matches!(
            ext.as_str(),
            "env"
                | "toml"
                | "yaml"
                | "yml"
                | "json"
                | "jsonc"
                | "json5"
                | "ini"
                | "cfg"
                | "conf"
                | "properties"
                | "xml"
        )
}

fn looks_placeholder(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    if lower.is_empty() {
        return true;
    }
    const FRAGMENTS: &[&str] = &[
        "your_",
        "your-",
        "yourkey",
        "xxx",
        "changeme",
        "placeholder",
        "example",
        "dummy",
        "redacted",
        "todo",
        "insert_",
        "process.env",
        "os.environ",
        "getenv",
        "env::var",
        "std::env",
        "none",
        "null",
        "true",
        "false",
    ];
    if FRAGMENTS.iter().any(|f| lower.contains(f)) {
        return true;
    }
    if value.starts_with('<')
        || value.starts_with('$')
        || value.starts_with("{{")
        || value.starts_with("%(")
    {
        return true;
    }
    if lower.parse::<f64>().is_ok() {
        return true;
    }
    // A bare CamelCase identifier is usually a type, not a secret.
    if value.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && value
            .chars()
            .next()
            .map(|c| c.is_ascii_uppercase())
            .unwrap_or(false)
        && !value.chars().any(|c| c.is_ascii_digit())
    {
        return true;
    }
    false
}

fn shannon_entropy(s: &str) -> f64 {
    if s.is_empty() {
        return 0.0;
    }
    let mut counts: HashMap<char, usize> = HashMap::new();
    let len = s.chars().count() as f64;
    for c in s.chars() {
        *counts.entry(c).or_insert(0) += 1;
    }
    -counts
        .values()
        .map(|&c| {
            let p = c as f64 / len;
            p * p.log2()
        })
        .sum::<f64>()
}

fn line_of(text: &str, byte: usize) -> usize {
    text[..byte].matches('\n').count() + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter() -> SecretFilter {
        SecretFilter::new(&SecretsConfig::default()).unwrap()
    }

    #[test]
    fn env_values_are_redacted() {
        let f = filter()
            .redact_env("API_KEY=sk-abc123\nNODE_ENV=development\n# hello\nDB_PASSWORD=hunter2\n");
        assert!(f.text.contains("API_KEY=<redacted>"), "{}", f.text);
        assert!(f.text.contains("NODE_ENV=development"), "{}", f.text);
        assert!(f.text.contains("DB_PASSWORD=<redacted>"), "{}", f.text);
        assert!(f.text.contains("# hello"));
        assert_eq!(f.redactions.len(), 2);
    }

    #[test]
    fn env_allowlist_keeps_values() {
        let cfg = SecretsConfig {
            env_allowlist: vec!["PORT".into()],
            ..Default::default()
        };
        let f = SecretFilter::new(&cfg)
            .unwrap()
            .redact_env("PORT=8080\nSECRET=abc\n");
        assert!(f.text.contains("PORT=8080"));
        assert!(f.text.contains("SECRET=<redacted>"));
    }

    #[test]
    fn known_tokens_are_redacted() {
        let f = filter().filter_text(
            Path::new("src/main.rs"),
            "let aws = \"AKIAABCDEFGHIJKLMNOP\";\nlet gh = \"ghp_abcdefghijklmnopqrstuvwxyz0123456789\";",
        );
        assert!(!f.text.contains("AKIA"), "{}", f.text);
        assert!(!f.text.contains("ghp_"), "{}", f.text);
        assert_eq!(f.redactions.len(), 2);
    }

    #[test]
    fn private_key_blocks_are_redacted() {
        let text = "-----BEGIN RSA PRIVATE KEY-----\nMIIEow...\n-----END RSA PRIVATE KEY-----";
        let f = filter().filter_text(Path::new("x.txt"), text);
        assert_eq!(f.text, "<redacted>");
    }

    #[test]
    fn assignment_in_config_is_redacted() {
        let f = filter().filter_text(
            Path::new("settings.toml"),
            "database_password = \"hunter2\"\nname = \"my app\"\n",
        );
        assert!(
            f.text.contains("database_password = \"<redacted>\"")
                || f.text.contains("database_password = <redacted>"),
            "{}",
            f.text
        );
        assert!(f.text.contains("name = \"my app\""), "{}", f.text);
    }

    #[test]
    fn placeholders_are_kept() {
        let f = filter().filter_text(
            Path::new("config.yaml"),
            "api_key: your_api_key_here\nsecret: ${SECRET}\ntoken: process.env.TOKEN\n",
        );
        assert_eq!(f.redactions.len(), 0, "{}", f.text);
    }

    #[test]
    fn env_references_in_code_are_kept() {
        let f = filter().filter_text(
            Path::new("src/app.ts"),
            "const apiKey = process.env.API_KEY;\n",
        );
        assert_eq!(f.redactions.len(), 0, "{}", f.text);
    }

    #[test]
    fn path_classification() {
        let f = filter();
        assert_eq!(f.classify_path(Path::new(".env")), PathClass::EnvFile);
        assert_eq!(
            f.classify_path(Path::new("app/.env.local")),
            PathClass::EnvFile
        );
        assert_eq!(
            f.classify_path(Path::new(".env.example")),
            PathClass::Normal
        );
        assert!(matches!(
            f.classify_path(Path::new("id_rsa")),
            PathClass::Exclude(_)
        ));
        assert!(matches!(
            f.classify_path(Path::new("certs/server.pem")),
            PathClass::Exclude(_)
        ));
        assert!(matches!(
            f.classify_path(Path::new(".ssh/config")),
            PathClass::Exclude(_)
        ));
        assert_eq!(f.classify_path(Path::new("src/main.rs")), PathClass::Normal);
    }
}
