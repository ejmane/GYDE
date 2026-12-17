//! Rendering the guide: Markdown to HTML and the static self-contained site.

use anyhow::{Context, Result};
use pulldown_cmark::{html, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::highlight::highlight;
use crate::pipeline::{Analysis, GeneratedStep};
use crate::scan::ScanReport;
use crate::util::{escape_html, human_bytes, short_hash, slugify, today_iso};

const CSS: &str = include_str!("../assets/app.css");
const JS: &str = include_str!("../assets/app.js");

pub fn md_to_html(md: &str) -> String {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    options.insert(Options::ENABLE_FOOTNOTES);

    // Raw HTML from the model is turned into text so the generated page
    // cannot execute anything unexpected. Code blocks are collected and
    // highlighted separately.
    let parser = Parser::new_ext(md, options);
    let mut out = String::new();
    let mut code: Option<(String, String)> = None;

    for event in parser {
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().unwrap_or("").to_string()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                code = Some((lang, String::new()));
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some((lang, text)) = code.take() {
                    out.push_str("<pre><code");
                    if !lang.is_empty() {
                        out.push_str(&format!(" class=\"language-{}\"", escape_html(&lang)));
                    }
                    out.push('>');
                    out.push_str(&highlight(&text, &lang));
                    out.push_str("</code></pre>\n");
                }
            }
            Event::Text(text) if code.is_some() => {
                if let Some((_, buffer)) = code.as_mut() {
                    buffer.push_str(&text);
                }
            }
            Event::Html(text) | Event::InlineHtml(text) => {
                html::push_html(&mut out, std::iter::once(Event::Text(text)));
            }
            other => {
                if code.is_none() {
                    html::push_html(&mut out, std::iter::once(other));
                }
            }
        }
    }
    out
}

/// The hero already shows the app name; avoid a duplicated H1 when the model
/// repeats it at the top of the overview.
fn strip_leading_h1(md: &str) -> &str {
    let trimmed = md.trim_start();
    if trimmed.starts_with("# ") {
        trimmed.split_once('\n').map(|(_, rest)| rest).unwrap_or("")
    } else {
        md
    }
}

struct QuizView {
    question: String,
    answer_html: String,
}

struct StepView {
    id: String,
    title: String,
    phase: String,
    goal: String,
    files: Vec<String>,
    goal_html: String,
    concepts_html: String,
    setup_html: String,
    code_html: String,
    checkpoint_html: String,
    pitfalls_html: String,
    quiz: Vec<QuizView>,
}

impl StepView {
    fn from_step(step: &GeneratedStep) -> Self {
        Self {
            id: step.spec.id.clone(),
            title: step.spec.title.clone(),
            phase: if step.spec.phase.trim().is_empty() {
                "Build".into()
            } else {
                step.spec.phase.clone()
            },
            goal: step.spec.goal.clone(),
            files: step.spec.files.clone(),
            goal_html: md_to_html(&step.content.goal_md),
            concepts_html: md_to_html(&step.content.concepts_md),
            setup_html: md_to_html(&step.content.setup_md),
            code_html: md_to_html(&step.content.code_md),
            checkpoint_html: md_to_html(&step.content.checkpoint_md),
            pitfalls_html: md_to_html(&step.content.pitfalls_md),
            quiz: step
                .content
                .quiz
                .iter()
                .filter(|q| !q.question.trim().is_empty() && !q.answer_md.trim().is_empty())
                .map(|q| QuizView {
                    question: q.question.clone(),
                    answer_html: md_to_html(&q.answer_md),
                })
                .collect(),
        }
    }
}

/// The analysis of one run, saved next to the guide so it can be re-rendered
/// later without calling the AI again (`rebuild update`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedGuide {
    pub root: String,
    pub model: String,
    #[serde(default)]
    pub analysis: Analysis,
    #[serde(default)]
    pub scan: ScanReport,
}

impl SavedGuide {
    pub fn load(dir: &Path) -> Result<Self> {
        let path = dir.join("analysis.json");
        let text = std::fs::read_to_string(&path).with_context(|| {
            format!(
                "reading {} (pass the output directory of an earlier run)",
                path.display()
            )
        })?;
        serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))
    }
}

pub fn write_guide(
    out_dir: &Path,
    root: &Path,
    model: &str,
    analysis: &Analysis,
    scan: &ScanReport,
    cfg: &Config,
) -> Result<PathBuf> {
    let generated = today_iso();
    let app_name = if analysis.architecture.app_name.trim().is_empty() {
        root.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("app")
            .to_string()
    } else {
        analysis.architecture.app_name.clone()
    };
    let guide_id = short_hash(&format!("{}|{}", root.display(), app_name));

    std::fs::create_dir_all(out_dir)
        .with_context(|| format!("creating output directory {}", out_dir.display()))?;
    // Make the output folder invisible to git in whatever project it runs in.
    std::fs::write(out_dir.join(".gitignore"), "*\n")
        .with_context(|| format!("writing {}/.gitignore", out_dir.display()))?;

    let steps: Vec<StepView> = analysis.steps.iter().map(StepView::from_step).collect();

    // Group steps by phase, keeping the order the model produced.
    let mut phases: Vec<(String, Vec<usize>)> = Vec::new();
    for (index, step) in steps.iter().enumerate() {
        if let Some(existing) = phases.iter_mut().find(|(name, _)| name == &step.phase) {
            existing.1.push(index);
        } else {
            phases.push((step.phase.clone(), vec![index]));
        }
    }

    if cfg.output.write_markdown {
        write_markdown(out_dir, analysis, &steps)?;
    }

    // Keep everything needed to re-render this guide without the AI.
    let saved = SavedGuide {
        root: root.display().to_string(),
        model: model.to_string(),
        analysis: analysis.clone(),
        scan: scan.clone(),
    };
    std::fs::write(
        out_dir.join("analysis.json"),
        serde_json::to_string_pretty(&saved)?,
    )
    .context("writing analysis.json")?;

    let report = serde_json::json!({
        "generated_at": generated,
        "root": root.display().to_string(),
        "model": model,
        "app_name": app_name,
        "steps": steps.len(),
        "scan": scan,
    });
    std::fs::write(
        out_dir.join("report.json"),
        serde_json::to_string_pretty(&report)?,
    )
    .context("writing report.json")?;

    let mut html = String::new();
    html.push_str("<!doctype html>\n<html lang=\"en\" data-theme=\"dark\">\n<head>\n");
    html.push_str("<meta charset=\"utf-8\">\n");
    html.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    html.push_str(&format!(
        "<title>Rebuild · {}</title>\n",
        escape_html(&app_name)
    ));
    html.push_str(&format!("<style>{CSS}</style>\n"));
    html.push_str("</head>\n");
    html.push_str(&format!(
        "<body data-guide-id=\"{}\">\n",
        escape_html(&guide_id)
    ));

    // Top bar ---------------------------------------------------------------
    html.push_str("<header class=\"topbar\">\n");
    html.push_str(&format!(
        "<div class=\"brand\"><span class=\"brand-mark\">◆</span> Rebuild<span class=\"app-name\">{}</span></div>\n",
        escape_html(&app_name)
    ));
    html.push_str("<nav class=\"main-tabs\">\n");
    let mut main_tabs: Vec<(&str, &str)> = vec![("guide", "Guide")];
    if !analysis.glossary.is_empty() {
        main_tabs.push(("glossary", "Glossary"));
    }
    main_tabs.push(("architecture", "Architecture"));
    main_tabs.push(("codebase", "Codebase"));
    main_tabs.push(("report", "Report"));
    for (index, (key, label)) in main_tabs.iter().enumerate() {
        html.push_str(&format!(
            "<button class=\"main-tab{}\" data-main-tab=\"{}\">{}</button>\n",
            if index == 0 { " active" } else { "" },
            key,
            label
        ));
    }
    html.push_str("</nav>\n");
    html.push_str("<div class=\"progress-wrap\">\n<div class=\"progress-track\"><div id=\"progress-bar\"></div></div>\n<span id=\"progress-label\">0%</span>\n</div>\n");
    html.push_str("<button id=\"export-progress\" class=\"icon-btn\" type=\"button\" title=\"Download your progress as JSON\">Export</button>\n");
    html.push_str("<button id=\"import-progress\" class=\"icon-btn\" type=\"button\" title=\"Load progress from a JSON file\">Import</button>\n");
    html.push_str(
        "<input id=\"import-file\" type=\"file\" accept=\"application/json,.json\" hidden>\n",
    );
    html.push_str("<button id=\"print-guide\" class=\"icon-btn\" type=\"button\" title=\"Print or save as PDF\">PDF</button>\n");
    html.push_str("<button id=\"theme-toggle\" class=\"icon-btn\" type=\"button\" title=\"Toggle theme\">Theme</button>\n");
    html.push_str("</header>\n");

    // Layout ----------------------------------------------------------------
    html.push_str("<div class=\"layout\">\n<nav class=\"sidebar\">\n");
    html.push_str("<input id=\"step-search\" class=\"search\" placeholder=\"Search steps…\" aria-label=\"Search steps\">\n");
    html.push_str("<a class=\"nav-link\" href=\"#overview\" data-goto=\"guide\">Overview</a>\n");
    for (phase, indexes) in &phases {
        html.push_str(&format!(
            "<div class=\"nav-phase\">{}</div>\n",
            escape_html(phase)
        ));
        for &index in indexes {
            let step = &steps[index];
            html.push_str(&format!(
                "<a class=\"nav-step\" href=\"#step-{}\" data-goto=\"guide\"><span class=\"num\">{}</span>{}</a>\n",
                escape_html(&step.id),
                escape_html(&step.id),
                escape_html(&step.title)
            ));
        }
    }
    html.push_str("<div class=\"nav-phase\">Reference</div>\n");
    if !analysis.glossary.is_empty() {
        html.push_str(
            "<a class=\"nav-link\" href=\"#glossary\" data-goto=\"glossary\">Glossary</a>\n",
        );
    }
    html.push_str("<a class=\"nav-link\" href=\"#architecture\" data-goto=\"architecture\">Architecture</a>\n");
    html.push_str(
        "<a class=\"nav-link\" href=\"#codebase\" data-goto=\"codebase\">Codebase map</a>\n",
    );
    html.push_str("<a class=\"nav-link\" href=\"#report\" data-goto=\"report\">Scan report</a>\n");
    html.push_str("</nav>\n<main>\n");

    // Guide panel -----------------------------------------------------------
    html.push_str("<section class=\"main-panel\" data-main-panel=\"guide\">\n");
    html.push_str(&format!(
        "<div class=\"card hero\" id=\"overview\">\n<h1>{}</h1>\n<p class=\"one-liner\">{}</p>\n",
        escape_html(&app_name),
        escape_html(&analysis.architecture.one_liner)
    ));
    html.push_str(&format!(
        "<div class=\"md\">{}</div>\n",
        md_to_html(strip_leading_h1(&analysis.architecture.overview_md))
    ));
    if !analysis.architecture.tech_stack.is_empty() {
        html.push_str("<div class=\"tech-stack\">");
        for item in &analysis.architecture.tech_stack {
            html.push_str(&format!(
                "<span class=\"chip\">{}</span>",
                escape_html(item)
            ));
        }
        html.push_str("</div>\n");
    }
    html.push_str("<div class=\"stats\">\n");
    for (value, label) in [
        (steps.len().to_string(), "steps".to_string()),
        (scan.files.len().to_string(), "files analyzed".to_string()),
        (
            human_bytes(scan.total_chars as u64),
            "text read".to_string(),
        ),
        (
            format!("~{}k", scan.estimated_tokens() / 1000),
            "input tokens".to_string(),
        ),
        (
            scan.redacted.len().to_string(),
            "files redacted".to_string(),
        ),
    ] {
        html.push_str(&format!(
            "<div class=\"stat\"><div class=\"value\">{}</div><div class=\"label\">{}</div></div>\n",
            escape_html(&value),
            escape_html(&label)
        ));
    }
    html.push_str("</div>\n</div>\n");

    for step in &steps {
        html.push_str(&render_step(step));
    }
    html.push_str("</section>\n");

    // Glossary panel -------------------------------------------------------
    if !analysis.glossary.is_empty() {
        html.push_str("<section class=\"main-panel\" data-main-panel=\"glossary\" hidden>\n");
        html.push_str("<div class=\"card\" id=\"glossary\">\n<h2>Glossary</h2>\n<p class=\"muted small\">Terms used across the guide, in plain language.</p>\n<dl class=\"glossary\">\n");
        for entry in &analysis.glossary {
            html.push_str(&format!(
                "<dt>{}</dt>\n<dd class=\"md\">{}</dd>\n",
                escape_html(&entry.term),
                md_to_html(&entry.definition_md)
            ));
        }
        html.push_str("</dl>\n</div>\n</section>\n");
    }

    // Architecture panel ----------------------------------------------------
    html.push_str("<section class=\"main-panel\" data-main-panel=\"architecture\" hidden>\n");
    html.push_str(&format!(
        "<div class=\"card\" id=\"architecture\">\n<h2>Architecture</h2>\n<div class=\"md\">{}</div>\n</div>\n",
        md_to_html(&analysis.architecture.architecture_md)
    ));
    html.push_str("</section>\n");

    // Codebase panel --------------------------------------------------------
    html.push_str("<section class=\"main-panel\" data-main-panel=\"codebase\" hidden>\n");
    html.push_str("<div class=\"card\" id=\"codebase\">\n<h2>Codebase map</h2>\n<p class=\"muted small\">The files that were read and sent for analysis.</p>\n");
    html.push_str("<table class=\"file-table\">\n<thead><tr><th>File</th><th class=\"num\">Size</th><th>Redactions</th></tr></thead>\n<tbody>\n");
    for file in &scan.files {
        let counts = scan
            .redacted
            .iter()
            .find(|r| r.path == file.rel_path)
            .map(|r| {
                r.counts
                    .iter()
                    .map(|(kind, count)| format!("{kind} ×{count}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        html.push_str(&format!(
            "<tr><td><code>{}</code></td><td class=\"num\">{}</td><td>{}</td></tr>\n",
            escape_html(&file.rel_path),
            escape_html(&human_bytes(file.chars as u64)),
            if counts.is_empty() {
                "<span class=\"muted\">–</span>".to_string()
            } else {
                format!("<span class=\"badge\">{}</span>", escape_html(&counts))
            }
        ));
    }
    html.push_str("</tbody>\n</table>\n</div>\n</section>\n");

    // Report panel ----------------------------------------------------------
    html.push_str("<section class=\"main-panel\" data-main-panel=\"report\" hidden>\n");
    html.push_str("<div class=\"card\" id=\"report\">\n<h2>Scan report</h2>\n");
    html.push_str("<p class=\"muted small\">Everything below was decided locally, before any text was sent to the AI. Secret values are never included.</p>\n");

    html.push_str("<h3>Redacted files</h3>\n");
    if scan.redacted.is_empty() {
        html.push_str("<p class=\"muted\">No secrets were detected.</p>\n");
    } else {
        html.push_str("<table class=\"file-table\">\n<thead><tr><th>File</th><th>What was redacted</th></tr></thead>\n<tbody>\n");
        for entry in &scan.redacted {
            let counts = entry
                .counts
                .iter()
                .map(|(kind, count)| format!("{kind} ×{count}"))
                .collect::<Vec<_>>()
                .join(", ");
            html.push_str(&format!(
                "<tr><td><code>{}</code></td><td><span class=\"badge danger\">{}</span></td></tr>\n",
                escape_html(&entry.path),
                escape_html(&counts)
            ));
        }
        html.push_str("</tbody>\n</table>\n");
    }

    html.push_str("<h3>Excluded files</h3>\n");
    if scan.excluded.is_empty() {
        html.push_str("<p class=\"muted\">Nothing was excluded.</p>\n");
    } else {
        html.push_str("<table class=\"file-table\">\n<thead><tr><th>File</th><th>Reason</th></tr></thead>\n<tbody>\n");
        for entry in scan.excluded.iter().take(300) {
            html.push_str(&format!(
                "<tr><td><code>{}</code></td><td>{}</td></tr>\n",
                escape_html(&entry.path),
                escape_html(&entry.reason)
            ));
        }
        html.push_str("</tbody>\n</table>\n");
        if scan.excluded.len() > 300 {
            html.push_str(&format!(
                "<p class=\"muted small\">… and {} more (see report.json).</p>\n",
                scan.excluded.len() - 300
            ));
        }
    }
    html.push_str("</div>\n</section>\n");

    html.push_str(&format!(
        "<footer>Generated by Rebuild · {} · {} · <code>{}</code></footer>\n",
        escape_html(model),
        escape_html(&generated),
        escape_html(&root.display().to_string())
    ));
    html.push_str("</main>\n</div>\n");
    html.push_str(&format!("<script>{JS}</script>\n"));
    html.push_str("</body>\n</html>\n");

    let index = out_dir.join("index.html");
    std::fs::write(&index, html).with_context(|| format!("writing {}", index.display()))?;
    Ok(index)
}

fn render_step(step: &StepView) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "<article class=\"step\" id=\"step-{}\">\n<div class=\"step-head\">\n<label class=\"check\"><input type=\"checkbox\" data-check=\"step-{}\" aria-label=\"Mark step {} done\"></label>\n<div>\n<div class=\"step-kicker\">Step {} · {}</div>\n<h2>{}</h2>\n",
        escape_html(&step.id),
        escape_html(&step.id),
        escape_html(&step.id),
        escape_html(&step.id),
        escape_html(&step.phase),
        escape_html(&step.title)
    ));
    if !step.goal.trim().is_empty() {
        out.push_str(&format!(
            "<p class=\"step-goal\">{}</p>\n",
            escape_html(&step.goal)
        ));
    }
    out.push_str("</div>\n</div>\n");

    let mut tabs = vec![
        ("why", "Why & concepts"),
        ("setup", "Setup"),
        ("code", "Code"),
        ("check", "Checkpoint"),
        ("pitfalls", "Pitfalls"),
    ];
    if !step.quiz.is_empty() {
        tabs.push(("quiz", "Quiz"));
    }
    out.push_str("<div class=\"step-tabs\">\n");
    for (index, (key, label)) in tabs.iter().enumerate() {
        out.push_str(&format!(
            "<button class=\"step-tab{}\" type=\"button\" data-tab=\"{}\">{}</button>\n",
            if index == 0 { " active" } else { "" },
            key,
            label
        ));
    }
    out.push_str("</div>\n<div class=\"step-panels\">\n");

    let mut panels = vec![
        ("why", format!("{}{}", step.goal_html, step.concepts_html)),
        ("setup", step.setup_html.clone()),
        ("code", step.code_html.clone()),
        ("check", step.checkpoint_html.clone()),
        ("pitfalls", step.pitfalls_html.clone()),
    ];
    if !step.quiz.is_empty() {
        let mut quiz = String::new();
        for (index, item) in step.quiz.iter().enumerate() {
            quiz.push_str(&format!(
                "<details class=\"quiz\"><summary><span class=\"quiz-num\">Q{}</span> {}</summary><div class=\"md quiz-answer\">{}</div></details>\n",
                index + 1,
                escape_html(&item.question),
                item.answer_html
            ));
        }
        panels.push(("quiz", quiz));
    }
    for (index, (key, content)) in panels.iter().enumerate() {
        out.push_str(&format!(
            "<div class=\"step-panel{}\" data-panel=\"{}\"><div class=\"md\">{}</div></div>\n",
            if index == 0 { " active" } else { "" },
            key,
            content
        ));
    }
    out.push_str("</div>\n");

    if !step.files.is_empty() {
        out.push_str("<div class=\"step-files\">Reference files: ");
        for file in &step.files {
            out.push_str(&format!("<code>{}</code>", escape_html(file)));
        }
        out.push_str("</div>\n");
    }
    out.push_str("</article>\n");
    out
}

fn write_markdown(out_dir: &Path, analysis: &Analysis, steps: &[StepView]) -> Result<()> {
    let steps_dir = out_dir.join("steps");
    std::fs::create_dir_all(&steps_dir).context("creating steps directory")?;
    for (step, view) in analysis.steps.iter().zip(steps.iter()) {
        let content = &step.content;
        let mut quiz = String::new();
        for (index, item) in content.quiz.iter().enumerate() {
            if item.question.trim().is_empty() || item.answer_md.trim().is_empty() {
                continue;
            }
            quiz.push_str(&format!(
                "{}. **{}**\n\n   {}\n\n",
                index + 1,
                item.question.trim(),
                item.answer_md.trim().replace('\n', "\n   ")
            ));
        }
        let quiz_section = if quiz.is_empty() {
            String::new()
        } else {
            format!("## Check yourself\n\n{quiz}")
        };
        let md = format!(
            "# {} · {}\n\n**Phase:** {}\n\n## Goal\n\n{}\n\n## Concepts\n\n{}\n\n## Setup\n\n{}\n\n## Build\n\n{}\n\n## Checkpoint\n\n{}\n\n## Pitfalls\n\n{}{}",
            step.spec.id,
            step.spec.title,
            view.phase,
            content.goal_md,
            content.concepts_md,
            content.setup_md,
            content.code_md,
            content.checkpoint_md,
            content.pitfalls_md,
            quiz_section
        );
        let path = steps_dir.join(format!("{}-{}.md", step.spec.id, slugify(&step.spec.title)));
        std::fs::write(&path, md).with_context(|| format!("writing {}", path.display()))?;
    }
    let architecture = format!(
        "# {}\n\n{}\n\n## Architecture\n\n{}\n",
        analysis.architecture.app_name,
        analysis.architecture.overview_md,
        analysis.architecture.architecture_md
    );
    std::fs::write(out_dir.join("architecture.md"), architecture)
        .context("writing architecture.md")?;

    if !analysis.glossary.is_empty() {
        let mut glossary = String::from("# Glossary\n\n");
        for entry in &analysis.glossary {
            glossary.push_str(&format!("## {}\n\n{}\n\n", entry.term, entry.definition_md));
        }
        std::fs::write(out_dir.join("glossary.md"), glossary).context("writing glossary.md")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::{Architecture, GeneratedStep, StepContent, StepSpec};
    use crate::scan::{ExcludedFile, FileDoc, RedactedFile};

    #[test]
    fn markdown_renders() {
        let html = md_to_html("# Hi\n\n```rust\nfn main() {}\n```\n");
        assert!(html.contains("<h1>Hi</h1>"));
        assert!(html.contains("<pre><code class=\"language-rust\">"));
    }

    #[test]
    fn raw_html_is_escaped() {
        let html = md_to_html("<script>alert(1)</script>");
        assert!(!html.contains("<script>"));
        assert!(html.contains("&lt;script&gt;"));
    }

    #[test]
    fn writes_a_complete_guide() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("guide");
        let scan = ScanReport {
            root: "/tmp/demo".into(),
            files: vec![FileDoc {
                rel_path: "src/main.rs".into(),
                chars: 120,
                text: "fn main() {}\n".repeat(10),
            }],
            excluded: vec![ExcludedFile {
                path: "id_rsa".into(),
                reason: "private key".into(),
            }],
            redacted: vec![RedactedFile {
                path: ".env".into(),
                counts: [("env value".to_string(), 2)].into_iter().collect(),
            }],
            total_chars: 120,
        };
        let analysis = Analysis {
            architecture: Architecture {
                app_name: "Demo".into(),
                one_liner: "A demo app".into(),
                tech_stack: vec!["Rust".into()],
                overview_md: "# Demo\n\nHello".into(),
                architecture_md: "```\nsrc/\n```".into(),
            },
            steps: vec![GeneratedStep {
                spec: StepSpec {
                    id: "01".into(),
                    title: "Set up".into(),
                    phase: "Setup".into(),
                    goal: "Install things".into(),
                    files: vec!["src/main.rs".into()],
                    concepts: vec!["cargo".into()],
                },
                content: StepContent {
                    goal_md: "Goal text".into(),
                    concepts_md: "Concept text".into(),
                    setup_md: "```bash\ncargo new demo\n```".into(),
                    code_md: "```rust\nfn main() {}\n```".into(),
                    checkpoint_md: "It runs".into(),
                    pitfalls_md: "None".into(),
                    quiz: vec![crate::pipeline::QuizItem {
                        question: "What does cargo do?".into(),
                        answer_md: "It builds and runs Rust projects.".into(),
                    }],
                },
            }],
            glossary: vec![crate::pipeline::GlossaryEntry {
                term: "Cargo".into(),
                definition_md: "Rust's build tool and package manager.".into(),
            }],
        };
        let cfg = Config::default();
        let index = write_guide(
            &out,
            Path::new("/tmp/demo"),
            "test-model",
            &analysis,
            &scan,
            &cfg,
        )
        .unwrap();
        let html = std::fs::read_to_string(&index).unwrap();

        assert!(html.contains("data-main-panel=\"guide\""));
        assert!(html.contains("id=\"step-01\""));
        assert!(html.contains("data-check=\"step-01\""));
        assert!(html.contains("<span class=\"chip\">Rust</span>"));
        assert!(html.contains("progress-bar"));
        assert!(html.contains("src/main.rs"));
        assert!(html.contains("env value ×2"));
        assert!(html.contains("private key"));
        assert!(!html.contains("<script>alert"));
        assert!(html.contains("data-panel=\"code\""));
        assert!(html.contains("data-panel=\"quiz\""));
        assert!(html.contains("What does cargo do?"));
        assert!(html.contains("data-main-panel=\"glossary\""));
        assert!(html.contains("Rust's build tool"));
        assert!(html.contains("id=\"export-progress\""));
        assert!(out.join("steps/01-set-up.md").exists());
        assert!(out.join("glossary.md").exists());
        assert!(out.join("report.json").exists());
        assert!(out.join("analysis.json").exists());
        assert!(out.join("index.html").exists());

        // The saved analysis can be loaded again for `rebuild update`.
        let saved = SavedGuide::load(&out).unwrap();
        assert_eq!(saved.model, "test-model");
        assert_eq!(saved.analysis.steps.len(), 1);
        assert_eq!(saved.scan.files.len(), 1);
    }

    #[test]
    fn code_blocks_are_highlighted() {
        let html = md_to_html("```rust\nlet x: u32 = 42;\n```\n");
        assert!(html.contains("class=\"language-rust\""));
        assert!(html.contains("tok-kw"));
        assert!(html.contains("tok-num"));
    }

    #[test]
    fn plain_code_blocks_stay_plain() {
        let html = md_to_html("```\nno language here\n```\n");
        assert!(html.contains("<pre><code>"));
        assert!(!html.contains("<span"));
    }
}
