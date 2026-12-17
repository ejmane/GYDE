//! Multi-pass analysis: summarize the files, understand the architecture,
//! plan a learning path, then write each step.

use anyhow::{Context, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::ai::AiClient;
use crate::cache::Cache;
use crate::config::Config;
use crate::scan::{FileDoc, ScanReport};
use crate::util::{estimate_tokens, extract_json, human_bytes, short_hash, truncate_chars};

const PROMPT_VERSION: &str = "rebuild-v2";

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct FileSummary {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub purpose: String,
    #[serde(default)]
    pub key_items: Vec<String>,
    #[serde(default)]
    pub concepts: Vec<String>,
    #[serde(default)]
    pub importance: String,
}

#[derive(Debug, Default, Deserialize)]
struct ChunkSummary {
    #[serde(default)]
    files: Vec<FileSummary>,
    #[serde(default)]
    notes: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct Architecture {
    #[serde(default)]
    pub app_name: String,
    #[serde(default)]
    pub one_liner: String,
    #[serde(default)]
    pub tech_stack: Vec<String>,
    #[serde(default)]
    pub overview_md: String,
    #[serde(default)]
    pub architecture_md: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct StepSpec {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub phase: String,
    #[serde(default)]
    pub goal: String,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub concepts: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
struct Outline {
    #[serde(default)]
    steps: Vec<StepSpec>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct QuizItem {
    #[serde(default)]
    pub question: String,
    #[serde(default)]
    pub answer_md: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct GlossaryEntry {
    #[serde(default)]
    pub term: String,
    #[serde(default)]
    pub definition_md: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct StepContent {
    #[serde(default)]
    pub goal_md: String,
    #[serde(default)]
    pub concepts_md: String,
    #[serde(default)]
    pub setup_md: String,
    #[serde(default)]
    pub code_md: String,
    #[serde(default)]
    pub checkpoint_md: String,
    #[serde(default)]
    pub pitfalls_md: String,
    #[serde(default)]
    pub quiz: Vec<QuizItem>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GeneratedStep {
    pub spec: StepSpec,
    pub content: StepContent,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct Analysis {
    #[serde(default)]
    pub architecture: Architecture,
    #[serde(default)]
    pub steps: Vec<GeneratedStep>,
    #[serde(default)]
    pub glossary: Vec<GlossaryEntry>,
}

pub struct Pipeline<'a> {
    ai: &'a AiClient,
    cache: &'a Cache,
    cfg: &'a Config,
    root: &'a Path,
    scan: &'a ScanReport,
}

impl<'a> Pipeline<'a> {
    pub fn new(
        ai: &'a AiClient,
        cache: &'a Cache,
        cfg: &'a Config,
        root: &'a Path,
        scan: &'a ScanReport,
    ) -> Self {
        Self {
            ai,
            cache,
            cfg,
            root,
            scan,
        }
    }

    pub fn run(&self) -> Result<Analysis> {
        let summaries = self.summarize()?;
        let started = Instant::now();
        eprintln!("[*] Understanding the architecture...");
        let architecture = self.architecture(&summaries)?;
        eprintln!("    done in {}", format_elapsed(started.elapsed()));
        let started = Instant::now();
        eprintln!("[*] Planning the learning path...");
        let specs = self.outline(&architecture, &summaries)?;
        eprintln!(
            "    done in {} · {} step(s)",
            format_elapsed(started.elapsed()),
            specs.len()
        );
        let mut steps = Vec::new();
        for (index, spec) in specs.iter().enumerate() {
            eprintln!(
                "[{}/{}] Writing step {}: {}",
                index + 1,
                specs.len(),
                spec.id,
                spec.title
            );
            let started = Instant::now();
            let content = self.step_content(&architecture, &summaries, spec, &specs[..index])?;
            eprintln!(
                "    done in {} · {} section(s), {} quiz question(s)",
                format_elapsed(started.elapsed()),
                [
                    &content.goal_md,
                    &content.concepts_md,
                    &content.setup_md,
                    &content.code_md,
                    &content.checkpoint_md,
                    &content.pitfalls_md
                ]
                .iter()
                .filter(|s| !s.trim().is_empty())
                .count(),
                content.quiz.len()
            );
            steps.push(GeneratedStep {
                spec: spec.clone(),
                content,
            });
        }
        let started = Instant::now();
        eprintln!("[*] Writing the glossary...");
        let glossary = match self.glossary(&architecture, &summaries, &specs) {
            Ok(glossary) => glossary,
            Err(err) => {
                eprintln!("  ! glossary skipped: {err:#}");
                Vec::new()
            }
        };
        eprintln!(
            "    done in {} · {} entries",
            format_elapsed(started.elapsed()),
            glossary.len()
        );
        Ok(Analysis {
            architecture,
            steps,
            glossary,
        })
    }

    // ---------------------------------------------------------------- setting

    fn inventory_compact(&self) -> String {
        let mut out = String::new();
        let name = self
            .root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("app");
        out.push_str(&format!("Project folder: {name}\n\nFiles:\n"));
        for file in self.scan.files.iter().take(150) {
            out.push_str(&format!("- {}\n", file.rel_path));
        }
        if self.scan.files.len() > 150 {
            out.push_str(&format!("- ... and {} more\n", self.scan.files.len() - 150));
        }
        out
    }

    // -------------------------------------------------------------- summarize

    fn summarize(&self) -> Result<Vec<FileSummary>> {
        let chunks = self.chunks();
        eprintln!(
            "[*] Summarizing {} files in {} chunk(s)...",
            self.scan.files.len(),
            chunks.len()
        );

        let system = "You are a senior software engineer and teacher. You analyze source files \
            from an existing application so that its author can learn to rebuild it from scratch. \
            Be concrete and accurate. Reply with JSON only.";

        let schema = r#"{"files":[{"path":"relative/path","purpose":"one sentence","key_items":["important function, class, route or config"],"concepts":["concept worth learning"],"importance":"high|medium|low"}],"notes":["cross-cutting observations"]}"#;

        let mut all = Vec::new();
        let mut notes = Vec::new();
        for (index, chunk) in chunks.iter().enumerate() {
            let chunk_chars: usize = chunk.iter().map(|f| f.chars).sum();
            eprintln!(
                "[{}/{}] chunk: {} file(s), {} · {} summaries so far",
                index + 1,
                chunks.len(),
                chunk.len(),
                human_bytes(chunk_chars as u64),
                all.len()
            );
            let mut body = String::new();
            for file in chunk {
                body.push_str(&format!(
                    "\n=== FILE: {} ({} chars) ===\n{}\n",
                    file.rel_path,
                    file.chars,
                    truncate_chars(&file.text, self.cfg.scan.chunk_chars)
                ));
            }
            let user = format!(
                "{}\n\n## Files to analyze\n{}\n\n## Task\nFor every file above, explain what it does \
                 and what a learner should notice. Mention the concepts it demonstrates. If a file is \
                 boilerplate, say so and set importance to low. Return JSON exactly like:\n{}",
                self.inventory_compact(),
                truncate_chars(&body, self.cfg.scan.chunk_chars + 20_000),
                schema
            );
            let started = Instant::now();
            let parsed: ChunkSummary = self.ask_json(
                &format!("summarize chunk {}/{}", index + 1, chunks.len()),
                system,
                &user,
            )?;
            eprintln!(
                "    done in {} · {} summaries, {} notes",
                format_elapsed(started.elapsed()),
                parsed.files.len(),
                parsed.notes.len()
            );
            all.extend(parsed.files);
            notes.extend(parsed.notes);
        }

        // Anything the model skipped still deserves a line.
        let known: HashSet<String> = all.iter().map(|s| s.path.clone()).collect();
        for file in &self.scan.files {
            if !known.contains(&file.rel_path) {
                all.push(FileSummary {
                    path: file.rel_path.clone(),
                    purpose: String::new(),
                    key_items: Vec::new(),
                    concepts: Vec::new(),
                    importance: "low".into(),
                });
            }
        }

        if !notes.is_empty() {
            all.push(FileSummary {
                path: "(project notes)".into(),
                purpose: truncate_chars(&notes.join(" "), 2000),
                ..Default::default()
            });
        }
        Ok(all)
    }

    fn chunks(&self) -> Vec<Vec<&FileDoc>> {
        let mut files: Vec<&FileDoc> = self.scan.files.iter().collect();
        files.sort_by_key(|f| (priority(&f.rel_path), f.rel_path.clone()));

        let mut chunks: Vec<Vec<&FileDoc>> = Vec::new();
        let mut current: Vec<&FileDoc> = Vec::new();
        let mut size = 0usize;
        for file in files {
            if !current.is_empty() && size + file.text.len() > self.cfg.scan.chunk_chars {
                chunks.push(std::mem::take(&mut current));
                size = 0;
            }
            size += file.text.len();
            current.push(file);
        }
        if !current.is_empty() {
            chunks.push(current);
        }
        chunks
    }

    fn summaries_text(&self, summaries: &[FileSummary]) -> String {
        let mut out = String::new();
        for summary in summaries {
            out.push_str(&format!(
                "- {} [{}]: {}",
                summary.path, summary.importance, summary.purpose
            ));
            if !summary.key_items.is_empty() {
                out.push_str(&format!(" | key: {}", summary.key_items.join(", ")));
            }
            if !summary.concepts.is_empty() {
                out.push_str(&format!(" | concepts: {}", summary.concepts.join(", ")));
            }
            out.push('\n');
        }
        truncate_chars(&out, 24_000)
    }

    // ------------------------------------------------------------ architecture

    fn architecture(&self, summaries: &[FileSummary]) -> Result<Architecture> {
        let system = "You are a staff engineer explaining an existing application to its author, \
            who wants to understand and rebuild it. Be concrete. Reply with JSON only.";
        let user = format!(
            "{}\n\n## File summaries\n{}\n\n## Task\nExplain the app as a whole. Cover what it does, \
             who uses it, the main modules and how they talk to each other, the data model, external \
             services, and the tech stack. Write for someone who will rebuild it by hand.\n\n\
             Return JSON exactly like:\n\
             {{\"app_name\":\"short name\",\"one_liner\":\"what it does in one sentence\",\
             \"tech_stack\":[\"language/framework/database\"],\
             \"overview_md\":\"markdown: what the app is, main features, user flow\",\
             \"architecture_md\":\"markdown: folder map, modules, data flow, external services, \
             and how the pieces fit together\"}}",
            self.inventory_compact(),
            self.summaries_text(summaries)
        );
        let mut arch: Architecture = self.ask_json("describe architecture", system, &user)?;
        if arch.app_name.trim().is_empty() {
            arch.app_name = self
                .root
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("app")
                .to_string();
        }
        if arch.overview_md.trim().is_empty() {
            arch.overview_md = format!("Analysis of `{}`.", self.root.display());
        }
        if arch.architecture_md.trim().is_empty() {
            arch.architecture_md = "The architecture summary could not be generated.".into();
        }
        Ok(arch)
    }

    // ----------------------------------------------------------------- outline

    fn outline(&self, arch: &Architecture, summaries: &[FileSummary]) -> Result<Vec<StepSpec>> {
        let system = "You are a senior engineer designing a hands-on course. The student will \
            rebuild the described app from an empty folder. Reply with JSON only.";
        let user = format!(
            "## The app\n{}\n\n{}\n\n## Tech stack\n{}\n\n## File summaries\n{}\n\n\
             ## Task\nDesign a learning path of at most {} steps. Order it by build dependency, like a \
             real project: environment setup first, then a first working slice, then the core features, \
             then polish and shipping. Each step should be doable in 30-90 minutes and should end with \
             something the student can verify. Do NOT include steps like \"read the code\" or \
             \"explore the repo\". Teach the student to write the app, using the original code only as \
             reference. Step 1 must cover installing the toolchain and creating the project.\n\n\
             Return JSON exactly like:\n\
             {{\"steps\":[{{\"id\":\"01\",\"title\":\"imperative title\",\"phase\":\"Setup|Foundations|\
             Core features|Data|Interface|Polish|Ship it\",\"goal\":\"one or two sentences\",\
             \"files\":[\"paths from the file list that are relevant\"],\
             \"concepts\":[\"things to explain in this step\"]}}]}}",
            arch.app_name,
            arch.overview_md,
            arch.tech_stack.join(", "),
            self.summaries_text(summaries),
            self.cfg.guide.max_steps.max(3)
        );

        let outline: Outline = self.ask_json("plan the guide", system, &user)?;
        let mut steps = outline.steps;
        if steps.is_empty() {
            anyhow::bail!("the AI did not produce an outline");
        }
        steps.truncate(self.cfg.guide.max_steps.max(3));
        for (index, step) in steps.iter_mut().enumerate() {
            step.id = format!("{:02}", index + 1);
            if step.title.trim().is_empty() {
                step.title = format!("Step {}", index + 1);
            }
            if step.phase.trim().is_empty() {
                step.phase = "Build".into();
            }
        }
        Ok(steps)
    }

    // -------------------------------------------------------------- step detail

    fn step_content(
        &self,
        arch: &Architecture,
        summaries: &[FileSummary],
        spec: &StepSpec,
        previous: &[StepSpec],
    ) -> Result<StepContent> {
        let relevant: HashSet<&str> = spec.files.iter().map(|f| f.as_str()).collect();
        let mut related_summaries = String::new();
        for summary in summaries {
            if relevant.contains(summary.path.as_str())
                || spec
                    .files
                    .iter()
                    .any(|p| summary.path.starts_with(p.as_str()))
            {
                related_summaries.push_str(&format!("- {}: {}\n", summary.path, summary.purpose));
            }
        }

        let previous_titles = if previous.is_empty() {
            "This is the first step.".to_string()
        } else {
            format!(
                "Previous steps (do not repeat their content):\n{}",
                previous
                    .iter()
                    .map(|s| format!("- {} {}", s.id, s.title))
                    .collect::<Vec<_>>()
                    .join("\n")
            )
        };

        let excerpts = self.excerpts(&spec.files, self.cfg.guide.excerpt_chars);

        let system = "You are writing one chapter of a hands-on, build-it-yourself guide. The \
            reader knows how to program but has never seen this app. Explain concepts before using \
            them, keep code snippets small and runnable, and always give a way to check progress. \
            Never include real API keys, passwords or other secrets from the original app; use \
            obvious placeholders. Reply with JSON only.";
        let user = format!(
            "## The app\n{}\n\n{}\n\n## This step\nTitle: {}\nPhase: {}\nGoal: {}\nConcepts to cover: {}\n\n\
             ## Relevant file summaries\n{}\n\n## Excerpts from the original implementation (reference only)\n{}\n\n\
             {}\n\n## Task\nWrite the chapter. Return JSON exactly like:\n\
             {{\"goal_md\":\"markdown: what we build and why now\",\
             \"concepts_md\":\"markdown: the ideas needed before coding, with tiny examples\",\
             \"setup_md\":\"markdown: commands to run, packages to install, files to create, config with placeholders\",\
             \"code_md\":\"markdown: the code to write, in small pieces, each with a file path and an explanation. Use the original only as a reference and simplify where teaching benefits\",\
             \"checkpoint_md\":\"markdown: how to verify this step works, expected output, tests to run\",\
             \"pitfalls_md\":\"markdown: common mistakes and how to fix them\",\
             \"quiz\":[{{\"question\":\"a short self-check question\",\"answer_md\":\"markdown: the answer, with a brief explanation\"}}]}}\n\n\
             Add 2-3 quiz questions that check real understanding, not trivia.",
            arch.app_name,
            truncate_chars(&arch.overview_md, 4000),
            spec.title,
            spec.phase,
            spec.goal,
            spec.concepts.join(", "),
            truncate_chars(&related_summaries, 8000),
            excerpts,
            previous_titles
        );

        let mut content: StepContent =
            self.ask_json(&format!("write step {}", spec.id), system, &user)?;
        let empty = "_Nothing was generated for this section._";
        for field in [
            &mut content.goal_md,
            &mut content.concepts_md,
            &mut content.setup_md,
            &mut content.code_md,
            &mut content.checkpoint_md,
            &mut content.pitfalls_md,
        ] {
            if field.trim().is_empty() {
                *field = empty.to_string();
            }
        }
        content
            .quiz
            .retain(|q| !q.question.trim().is_empty() && !q.answer_md.trim().is_empty());
        Ok(content)
    }

    // ---------------------------------------------------------------- glossary

    fn glossary(
        &self,
        arch: &Architecture,
        summaries: &[FileSummary],
        specs: &[StepSpec],
    ) -> Result<Vec<GlossaryEntry>> {
        let mut seen = HashSet::new();
        let mut concepts: Vec<String> = Vec::new();
        let all_concepts = specs
            .iter()
            .flat_map(|s| s.concepts.iter())
            .chain(summaries.iter().flat_map(|s| s.concepts.iter()));
        for concept in all_concepts {
            let concept = concept.trim();
            if !concept.is_empty() && seen.insert(concept.to_ascii_lowercase()) {
                concepts.push(concept.to_string());
            }
        }
        if concepts.is_empty() {
            return Ok(Vec::new());
        }

        let system = "You are a teacher writing the glossary of a hands-on programming course. \
            Define each term plainly, as if the reader has never seen it, and add a tiny example \
            when it helps. Reply with JSON only.";
        let user = format!(
            "## The app\n{}\n\n{}\n\n## Concepts used in the guide\n{}\n\n## Task\nWrite a short \
             glossary of the terms a beginner needs for this app: one or two sentences each, a tiny \
             example when useful. Keep it under 25 entries and skip trivial terms.\n\n\
             Return JSON exactly like:\n\
             {{\"entries\":[{{\"term\":\"the term\",\"definition_md\":\"markdown definition\"}}]}}",
            arch.app_name,
            truncate_chars(&arch.overview_md, 3000),
            concepts.join(", ")
        );

        #[derive(Deserialize)]
        struct Glossary {
            #[serde(default)]
            entries: Vec<GlossaryEntry>,
        }
        let parsed: Glossary = self.ask_json("write the glossary", system, &user)?;
        let mut entries = parsed.entries;
        entries.retain(|e| !e.term.trim().is_empty() && !e.definition_md.trim().is_empty());
        Ok(entries)
    }

    fn excerpts(&self, paths: &[String], budget: usize) -> String {
        if paths.is_empty() {
            return "(no specific files were selected for this step)".into();
        }
        let mut out = String::new();
        let mut used = 0usize;
        let mut seen = HashSet::new();
        for path in paths {
            for file in self.scan.files_under(path) {
                if !seen.insert(file.rel_path.clone()) {
                    continue;
                }
                if used >= budget {
                    return out;
                }
                let remaining = budget - used;
                let per_file = remaining.min(8000);
                let excerpt = truncate_chars(&file.text, per_file);
                out.push_str(&format!("\n=== FILE: {} ===\n{}\n", file.rel_path, excerpt));
                used += excerpt.len();
            }
        }
        if out.is_empty() {
            out.push_str("(the selected paths were not found in the scanned files)");
        }
        out
    }

    // -------------------------------------------------------------------- ask

    fn ask(&self, label: &str, system: &str, user: &str) -> Result<String> {
        let key = short_hash(&format!(
            "{PROMPT_VERSION}|{}|{}|{}",
            self.ai.model(),
            system,
            user
        ));
        if let Some(cached) = self.cache.get(&key) {
            eprintln!("    [cache] {label}");
            return Ok(cached);
        }
        eprintln!(
            "    [ai] {label} (~{} input tokens)",
            estimate_tokens(system) + estimate_tokens(user)
        );
        let response = self.ai.complete(system, user)?;
        self.cache.put(&key, &response);
        Ok(response)
    }

    fn ask_json<T: DeserializeOwned>(&self, label: &str, system: &str, user: &str) -> Result<T> {
        let raw = self.ask(label, system, user)?;
        match extract_json(&raw).and_then(|json| {
            serde_json::from_str::<T>(&json)
                .with_context(|| format!("the JSON did not match the expected shape: {json}"))
        }) {
            Ok(value) => Ok(value),
            Err(err) => {
                eprintln!("  ! {label}: {err:#}; asking the model to repair the JSON");
                let repair_user = format!(
                    "This was supposed to be valid JSON matching the requested schema but failed to \
                     parse: {err}\nReturn ONLY the corrected JSON, no prose and no code fences.\n\n{}",
                    truncate_chars(&raw, 30_000)
                );
                let fixed = self
                    .ai
                    .complete("You repair JSON. Reply with valid JSON only.", &repair_user)?;
                let json = extract_json(&fixed)?;
                serde_json::from_str::<T>(&json).context("parsing repaired JSON")
            }
        }
    }
}

fn format_elapsed(elapsed: Duration) -> String {
    let secs = elapsed.as_secs();
    if secs < 60 {
        format!("{secs}s")
    } else {
        format!("{}m {:02}s", secs / 60, secs % 60)
    }
}

fn priority(path: &str) -> i32 {
    let p = path.to_ascii_lowercase();
    let mut score = 0;
    if p.contains("readme") {
        score -= 50;
    }
    if p.ends_with("main.rs")
        || p.ends_with("lib.rs")
        || p.ends_with("main.py")
        || p.ends_with("app.py")
        || p.ends_with("index.js")
        || p.ends_with("index.ts")
        || p.ends_with("main.go")
        || p.ends_with("main.ts")
    {
        score -= 40;
    }
    if p.contains("route") || p.contains("api") || p.contains("model") || p.contains("schema") {
        score -= 10;
    }
    if p.contains("test") || p.ends_with(".lock") || p.contains("snapshot") {
        score += 20;
    }
    score
}
