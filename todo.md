# Project TODO

## 2026-12-14 - First release

- [ ] Add an AI key: `cp config.example.toml config.toml`, then set `ai.api_key` (or `api_key_env = "OPENAI_API_KEY"` and export it).
- [ ] Before the first real run, do `rebuild scan <your-app>` and review the redaction report.
- [ ] Dogfood it: generate a guide for one of your existing vibe-coded apps and read it as a learner.
- [ ] Open the generated `guide/index.html` and check tabs, step checkboxes, progress persistence and copy buttons.
- [ ] Test the Windows build (`cargo build --release` on Windows) and opening the guide there.
- [ ] Decide whether to default `provider` to `ollama` for fully local analysis on large-context models.
- [ ] Optional: syntax highlighting for code blocks (a small tokenizer or vendored highlighter).
- [ ] Optional: dollar-cost estimate per model before running.
- [ ] Optional: presets for `--focus` (e.g. `--focus backend`, `--focus ui`).
