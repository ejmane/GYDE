//! Project scanning: walk the tree, decide what is safe to read, and collect
//! the text that will later be sent to the AI.

use anyhow::{Context, Result};
use globset::{Glob, GlobSet, GlobSetBuilder};
use ignore::WalkBuilder;
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Component, Path};

use crate::config::Config;
use crate::secrets::{PathClass, SecretFilter};

#[derive(Debug, Clone, Serialize)]
pub struct FileDoc {
    pub rel_path: String,
    pub chars: usize,
    #[serde(skip)]
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExcludedFile {
    pub path: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RedactedFile {
    pub path: String,
    pub counts: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScanReport {
    pub root: String,
    pub files: Vec<FileDoc>,
    pub excluded: Vec<ExcludedFile>,
    pub redacted: Vec<RedactedFile>,
    pub total_chars: usize,
}

impl ScanReport {
    pub fn estimated_tokens(&self) -> usize {
        self.total_chars / 4
    }

    pub fn files_under(&self, prefix: &str) -> Vec<&FileDoc> {
        self.files
            .iter()
            .filter(|f| f.rel_path == prefix || f.rel_path.starts_with(&format!("{prefix}/")))
            .collect()
    }
}

struct Excludes {
    names: HashSet<String>,
    globs: GlobSet,
}

impl Excludes {
    fn new(patterns: &[String]) -> Result<Self> {
        let mut names = HashSet::new();
        let mut builder = GlobSetBuilder::new();
        for raw in patterns {
            let p = raw.trim().trim_end_matches('/');
            if p.is_empty() {
                continue;
            }
            if p.contains('*') || p.contains('?') || p.contains('/') {
                builder.add(Glob::new(p).with_context(|| format!("invalid exclude glob: {p}"))?);
            } else {
                names.insert(p.to_string());
            }
        }
        Ok(Self {
            names,
            globs: builder.build()?,
        })
    }

    fn matches(&self, rel: &Path) -> bool {
        if self.globs.is_match(rel) {
            return true;
        }
        rel.components().any(|c| match c {
            Component::Normal(s) => s.to_str().map(|s| self.names.contains(s)).unwrap_or(false),
            _ => false,
        })
    }
}

pub fn scan(root: &Path, cfg: &Config) -> Result<ScanReport> {
    let root = root
        .canonicalize()
        .with_context(|| format!("cannot access {}", root.display()))?;
    if !root.is_dir() {
        anyhow::bail!("{} is not a directory", root.display());
    }

    let excludes = Excludes::new(&cfg.scan.exclude)?;
    let filter = SecretFilter::new(&cfg.secrets)?;

    let mut report = ScanReport {
        root: root.display().to_string(),
        files: Vec::new(),
        excluded: Vec::new(),
        redacted: Vec::new(),
        total_chars: 0,
    };

    let walker = WalkBuilder::new(&root)
        .hidden(false)
        .git_ignore(true)
        .git_global(false)
        .git_exclude(true)
        .follow_links(false)
        .build();

    for entry in walker {
        let entry = match entry {
            Ok(e) => e,
            Err(err) => {
                eprintln!("warning: {err}");
                continue;
            }
        };
        if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }

        let path = entry.path();
        let rel = path.strip_prefix(&root).unwrap_or(path);
        let rel_str = rel.display().to_string();

        if excludes.matches(rel) {
            // Don't list every file inside an excluded folder.
            let parent_excluded = rel
                .ancestors()
                .skip(1)
                .any(|a| !a.as_os_str().is_empty() && excludes.matches(a));
            if !parent_excluded {
                report.excluded.push(ExcludedFile {
                    path: rel_str,
                    reason: "excluded by config".into(),
                });
            }
            continue;
        }

        if !cfg.scan.focus.is_empty()
            && !cfg
                .scan
                .focus
                .iter()
                .any(|f| rel_str.starts_with(f) || rel_str.contains(f))
        {
            report.excluded.push(ExcludedFile {
                path: rel_str,
                reason: "outside focus".into(),
            });
            continue;
        }

        let meta = match fs::metadata(path) {
            Ok(m) => m,
            Err(err) => {
                report.excluded.push(ExcludedFile {
                    path: rel_str,
                    reason: format!("unreadable: {err}"),
                });
                continue;
            }
        };
        if meta.len() > cfg.scan.max_file_bytes {
            report.excluded.push(ExcludedFile {
                path: rel_str,
                reason: format!("larger than {} bytes", cfg.scan.max_file_bytes),
            });
            continue;
        }
        if meta.len() == 0 {
            continue;
        }

        let bytes = match fs::read(path) {
            Ok(b) => b,
            Err(err) => {
                report.excluded.push(ExcludedFile {
                    path: rel_str,
                    reason: format!("unreadable: {err}"),
                });
                continue;
            }
        };
        if looks_binary(&bytes) {
            report.excluded.push(ExcludedFile {
                path: rel_str,
                reason: "binary file".into(),
            });
            continue;
        }
        let text = match String::from_utf8(bytes) {
            Ok(t) => t,
            Err(_) => {
                report.excluded.push(ExcludedFile {
                    path: rel_str,
                    reason: "not valid UTF-8".into(),
                });
                continue;
            }
        };

        let filtered = match filter.classify_path(rel) {
            PathClass::Exclude(reason) => {
                report.excluded.push(ExcludedFile {
                    path: rel_str,
                    reason: reason.into(),
                });
                continue;
            }
            PathClass::EnvFile => filter.redact_env(&text),
            PathClass::Normal => filter.filter_text(rel, &text),
        };

        if report.total_chars + filtered.text.len() > cfg.scan.max_total_chars {
            report.excluded.push(ExcludedFile {
                path: rel_str,
                reason: "text budget reached".into(),
            });
            continue;
        }

        if !filtered.redactions.is_empty() {
            report.redacted.push(RedactedFile {
                path: rel_str.clone(),
                counts: filtered.counts(),
            });
        }
        report.total_chars += filtered.text.len();
        report.files.push(FileDoc {
            rel_path: rel_str,
            chars: filtered.text.len(),
            text: filtered.text,
        });
    }

    report.files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    report.excluded.sort_by(|a, b| a.path.cmp(&b.path));
    report.redacted.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(report)
}

fn looks_binary(bytes: &[u8]) -> bool {
    let sample = &bytes[..bytes.len().min(8000)];
    if sample.contains(&0) {
        return true;
    }
    let controls = sample
        .iter()
        .filter(|b| **b < 0x09 || (**b > 0x0d && **b < 0x20))
        .count();
    !sample.is_empty() && controls * 100 / sample.len() > 5
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn scans_and_filters_a_small_tree() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
        fs::write(
            root.join("src/main.rs"),
            "fn main() { let k = \"AKIAABCDEFGHIJKLMNOP\"; }\n",
        )
        .unwrap();
        fs::write(root.join(".env"), "API_KEY=sk-supersecret\nPORT=8080\n").unwrap();
        fs::write(
            root.join("id_rsa"),
            "-----BEGIN RSA PRIVATE KEY-----\nabc\n-----END RSA PRIVATE KEY-----",
        )
        .unwrap();
        fs::write(root.join("node_modules/pkg/index.js"), "console.log(1)\n").unwrap();

        let cfg = Config::default();
        let report = scan(root, &cfg).unwrap();

        let paths: Vec<&str> = report.files.iter().map(|f| f.rel_path.as_str()).collect();
        assert!(paths.contains(&"src/main.rs"));
        assert!(paths.contains(&".env"));
        assert!(!paths.iter().any(|p| p.contains("node_modules")));
        assert!(!paths.contains(&"id_rsa"));

        let env = report.files.iter().find(|f| f.rel_path == ".env").unwrap();
        assert!(env.text.contains("API_KEY=<redacted>"));
        assert!(!env.text.contains("supersecret"));

        let main = report
            .files
            .iter()
            .find(|f| f.rel_path == "src/main.rs")
            .unwrap();
        assert!(!main.text.contains("AKIA"));

        assert!(report.redacted.iter().any(|r| r.path == ".env"));
        assert!(report.excluded.iter().any(|e| e.path == "id_rsa"));
    }
}
