# Project TODO

## 2026-12-14 - First release

- [ ] Add an AI key: `cp config.example.toml config.toml`, then set `ai.api_key` (or `api_key_env = "OPENAI_API_KEY"` and export it).
- [ ] Before the first real run, do `rebuild scan <your-app>` and review the redaction report.
- [ ] Dogfood it: generate a guide for one of your existing vibe-coded apps and read it as a learner.
- [ ] Open the generated `guide/index.html` and check tabs, step checkboxes, progress persistence and copy buttons.
- [ ] Test the Windows build (`cargo build --release` on Windows) and opening the guide there.
- [ ] Decide whether to default `provider` to `ollama` for fully local analysis on large-context models.
- [x] Optional: syntax highlighting for code blocks (a small tokenizer or vendored highlighter).
- [x] Optional: dollar-cost estimate per model before running.
- [x] Optional: presets for `--focus` (e.g. `--focus backend`, `--focus ui`).

## 2026-12-14 - Learning polish

- [ ] Open a freshly generated guide and verify the new UI by hand: syntax highlighting, the Glossary tab, the per-step Quiz tab, progress Export/Import, and the PDF button.
- [ ] Run a real guide, then `rebuild update rebuild-output --no-browser`, and confirm the re-rendered page matches.
- [ ] Test one provider preset end to end (e.g. export `OPENROUTER_API_KEY` and run with `--provider openrouter`).

## 2026-12-16 - SubQ Savant 1.4

- [ ] Add the key: `cp dist/subq-rebuild/env.example dist/subq-rebuild/env`, paste the key from https://console.subq.ai/api-keys into `SUBQ_API_KEY`, then confirm the first request with `dist/subq-rebuild/run.sh examples --yes --no-browser`.
- [ ] Copy the updated bundle over your project copy (new binary: per-chunk/per-step progress, `rebuild-output/` default): `cp -r dist/subq-rebuild/. /path/to/new_test_note_app/note_app/subq-rebuild/` (your `env` file is not in the bundle and stays untouched).
- [ ] Copy the bundle again after the streaming build (`ai.stream = true`, keeps long requests alive past the ~5m40s cutoff, shows receiving progress).
- [ ] Rerun the guide after copying; the 14 cached chunk summaries resume for free, and the raised output cap + `reasoning_effort = "low"` should get past step 01.
- [ ] Copy `dist/subq-rebuild/` into a real project and generate a guide with it: `./subq-rebuild/run.sh .`
- [ ] Optional: `./control.sh set SUBQ_API_KEY <key>` if background runs (`./control.sh start ...`) should use SubQ too.
