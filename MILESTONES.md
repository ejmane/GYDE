# Milestones

Progress log for Rebuild. Never delete completed milestones.

## Milestone 1: Foundation
- [x] Cargo project and module layout
- [x] CLI with `run`, `scan` and `init` modes (clap)
- [x] Config loading from `--config`, cwd, executable folder, then user config dir
- [x] Config template with commented defaults

## Milestone 2: Scanner and secret filtering
- [x] Gitignore-aware tree walk with configurable excludes and focus paths
- [x] File size, binary and UTF-8 handling, total text budget
- [x] Sensitive path classification (`.env`, keys, credentials, SSH/AWS/GPG dirs)
- [x] `.env` value redaction with key allowlist
- [x] Content redaction: private keys, known token formats, assignments, entropy
- [x] Pre-flight report + `report.json`, unit tests with fake secrets

## Milestone 3: AI layer
- [x] OpenAI-compatible, Anthropic, Gemini and Ollama support
- [x] API key resolution (config, env var, provider default)
- [x] Retries with backoff and readable errors
- [x] Prompt-hash response cache for cheap reruns and resume
- [x] Robust JSON extraction and automatic repair pass

## Milestone 4: Analysis pipeline
- [x] Inventory: tree, manifests, README
- [x] Chunked per-file summaries
- [x] Architecture synthesis
- [x] Dependency-ordered learning outline
- [x] Per-step chapter generation with relevant code excerpts

## Milestone 5: Guide output
- [x] Markdown step files and `architecture.md`
- [x] `report.json` without file contents
- [x] Sanitized Markdown to HTML rendering

## Milestone 6: Static site
- [x] Self-contained `index.html` (inline CSS/JS, works offline)
- [x] Guide / Architecture / Codebase / Report tabs
- [x] Per-step Why / Setup / Code / Checkpoint / Pitfalls tabs
- [x] Checkboxes with localStorage progress bar
- [x] Copy buttons, dark/light theme, sidebar search, print styles
- [x] Responsive layout for narrow screens

## Milestone 7: Polish and packaging
- [x] Token estimate and confirmation prompt
- [x] `--dry-run`, `--verbose`, `--yes`, `--no-browser`
- [x] End-to-end run against a mock AI server with a secret leak check
- [x] Sample guide generator (`cargo run --example sample_guide`)
- [x] README, control script, config docs
- [x] Cross-platform CI build matrix (Linux musl + Windows)
- [ ] Cut a tagged release and test the Windows binary on a real machine

## Milestone 8: Dogfooding
- [ ] Generate a guide for one of the existing vibe-coded apps
- [ ] Read through it as a learner and fix what is confusing
- [ ] Tune prompts based on the result

## Milestone 9: Learning depth and polish
- [x] Syntax highlighting for code blocks (built-in tokenizer, offline)
- [x] Cost estimate before a run, plus actual token usage and cost after
- [x] Focus presets (`backend`, `frontend`/`ui`, `tests`, `docs`, `data`) and custom presets
- [x] Provider presets (OpenRouter, Groq, DeepSeek, Together, Mistral, xAI, LM Studio, vLLM)
- [x] Per-step self-check quizzes
- [x] Glossary chapter (HTML tab and `glossary.md`)
- [x] Progress export/import and print/PDF export
- [x] `rebuild update`: re-render a guide from `analysis.json` without AI calls
