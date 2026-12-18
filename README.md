# Rebuild

**Learn how an app works by rebuilding it, step by step.**

Point Rebuild at a git repository. It reads the code, filters out secrets, sends the
filtered source to [SubQ Savant](https://subq.ai), and writes a self-contained website
that teaches you how to build that app yourself: environment setup, project structure,
core features in dependency order, and a checkpoint for every step.

![A generated Rebuild guide for micrograd](assets/screenshots/micrograd.png)

## Try it

```bash
./learn.sh
```

Paste a repository URL. Rebuild clones it, analyzes it, and opens your guide in the
browser.

That's it. No config file to edit, no server to start.

```
Paste a git repository URL: https://github.com/someone/small-cool-app
Cloning ...
Repository: 214 files, 3.1M
Generating your guide. This can take a few minutes ...
Done. Guide: projects/small-cool-app-guide/index.html
```

Works on Linux, macOS, WSL and Git Bash. You need [Rust](https://rustup.rs) and a
[SubQ API key](https://console.subq.ai/api-keys); `learn.sh` asks for the key the first
time and builds Rebuild for you.

## Why

Vibe coding is great at producing apps and bad at teaching you how they work.

Rebuild turns a finished app into a course. It is for the moment after "it works" when
you want to know *why* it works, or when you want to see what you are working towards:
learn how a window manager works by rebuilding one, how a password manager works by
rebuilding one, how a neural-net library works by rebuilding one.

You do not need to start with the Linux kernel. Start with something small, real and
finicky, and let the guide walk you through it in the order it was built.

Good first targets:

| Project | What it teaches |
| --- | --- |
| [dwm](https://git.suckless.org/dwm) | A real X11 window manager in ~2k lines of C |
| [pass](https://www.passwordstore.org) | Unix, GPG and shell in a genuinely useful tool |
| [micrograd](https://github.com/karpathy/micrograd) | Autograd and neural nets from scratch in ~100 lines of Python |
| [llama2.c](https://github.com/karpathy/llama2.c) | Running a tiny language model in plain C |
| [jq](https://github.com/jqlang/jq) | A JSON processor: parsing, filters, streaming |
| [fd](https://github.com/sharkdp/fd) | A modern Rust CLI: walking, matching, threading |

## How Rebuild uses Savant

Rebuild is built around **SubQ Savant** (`subq-savant-1.4`) through the
OpenAI-compatible endpoint at `https://api.subq.ai/v1`. Savant does the whole analysis:
per-file summaries, architecture, the learning outline, every step chapter, and the
glossary. Rebuild was built for the SubQ hackathon.

The work is deliberately long-context:

- **Whole chunks, not retrieval.** Files are packed into chunks up to
  `scan.chunk_chars` (120k characters by default) and sent as one request. The model
  sees a file next to its neighbours, imports, config and tests, instead of a handful of
  top-k snippets.
- **A global view.** The architecture and outline passes receive the complete set of
  file summaries, so the learning path is ordered by build dependency across the whole
  repository rather than by similarity search.
- **Rich step context.** Each step gets its related summaries plus up to
  `guide.excerpt_chars` (30k characters) of the actual source, so the code it teaches is
  the real code.
- **Long-running requests.** Savant streams its reply, reasons at
  `reasoning_effort = "low"` by default, has a 64k output cap and a 30-minute request
  timeout, with retries and a prompt-hash cache so interrupted runs resume for free.

A short-context model with retrieval can summarize individual files, but it cannot hold
a chunk of an unfamiliar codebase together long enough to infer build order, data flow
and the "why" of each step. That global synthesis is the core of the product.

## Features

- **Any codebase**: Rust, C, Python, Go, JavaScript, shell, whatever is on disk.
- **Teaches, not just documents**: dependency-ordered steps with setup commands,
  annotated code, checkpoints, pitfalls and a short quiz each.
- **Private by default**: source is filtered locally before it is sent; see
  [Secret filtering](#secret-filtering).
- **Self-contained output**: one `index.html` with inline CSS/JS. Works offline, no CDN
  and no server.
- **Made for learning**: tabs per step, checkboxes, progress saved in the browser,
  export/import of progress, glossary, architecture map, print/PDF.
- **Cheap reruns**: responses are cached by prompt hash, so an interrupted run resumes
  where it stopped and `rebuild update` re-renders a guide without any AI calls.
- **Bring your own model**: Savant by default, plus any OpenAI-compatible endpoint,
  Anthropic, Gemini, or a local Ollama/LM Studio/vLLM server.

## More example guides

**dwm** - a real X11 window manager in ~2k lines of C:

![dwm guide](assets/screenshots/dwm.png)

**pass** - the Unix password manager, a great tour of GPG, git and shell:

![pass guide](assets/screenshots/pass.png)

## What you get

```
projects/my-app-guide/
  index.html        # the guide: tabs, steps, checkboxes, progress (localStorage)
  steps/01-....md   # the same content as Markdown
  architecture.md
  glossary.md
  analysis.json     # everything needed to re-render with `rebuild update`
  report.json       # what was included, excluded and redacted
```

The site works offline. Tabs switch between Guide / Glossary / Architecture / Codebase /
Report, each step has Why / Setup / Code / Checkpoint / Pitfalls tabs plus a self-check
quiz, code blocks are highlighted by a small built-in tokenizer, and completed steps are
remembered in the browser.

## Manual setup

If you would rather drive it yourself:

```bash
cargo build --release

cp config.example.toml config.toml   # Savant defaults; add your key
export SUBQ_API_KEY=...

# 1. See what would be sent (no AI call, no key needed)
./target/release/rebuild scan ./my-app

# 2. Generate the guide
./target/release/rebuild ./my-app

# 3. Re-render later, for free
./target/release/rebuild update rebuild-output
```

`rebuild init` writes the same commented template. The first run asks for confirmation
before sending anything: `--yes` skips it, `--dry-run` stops after the scan report.

## CLI

```
rebuild [PATH] [OPTIONS]      generate a guide (default path: .)
rebuild scan <PATH>          secret-filtering report only
rebuild update [GUIDE_DIR]   re-render a guide from analysis.json (no AI calls)
rebuild init [--force]       write a config.toml template

Options:
  --out <DIR>         output directory
  --config <FILE>     config file
  --provider <NAME>   protocol or preset (openai, anthropic, gemini, ollama,
                      openrouter, groq, deepseek, together, mistral, xai,
                      lmstudio, vllm)
  --model <NAME>
  --base-url <URL>    OpenAI-compatible endpoint
  --focus <PATH>      only analyze these paths or presets (repeatable)
  --max-steps <N>
  --yes               don't ask for confirmation
  --dry-run           scan only, no AI
  --no-browser
  --verbose
```

## Configuration

`config.toml` is looked up in this order:

1. `--config <path>`
2. `./config.toml`
3. the folder containing the `rebuild` executable
4. the user config dir: `~/.config/rebuild/config.toml` (Linux) or
   `%APPDATA%\rebuild\config.toml` (Windows)

Savant is the default. `provider` also accepts a protocol (`openai`, `anthropic`,
`gemini`, `ollama`) or a preset with a built-in endpoint and key variable:
`openrouter`, `groq`, `deepseek`, `together`, `mistral`, `xai`, `lmstudio`, `vllm`.
Local servers (`ollama`, `lmstudio`, `vllm`) need no key, so the whole analysis can run
locally if your model is big enough.

The key is resolved from, in order: `ai.api_key`, `ai.api_key_env`, then the provider's
standard environment variable. The confirmation prompt shows a rough cost estimate, and
the run ends with actual token usage and cost.

`--focus` (and `scan.focus`) takes paths or preset names: `backend`, `frontend`, `ui`,
`tests`, `docs`, `data`. A value that looks like a path is used literally. Add your own
presets with `[scan.focus_presets]`.

## Secret filtering

Nothing is sent until the text has been filtered locally. The report printed before the
confirmation (and saved as `report.json`) lists exactly what happened.

- **Sensitive paths are never read into the prompt:** `.env` values, `*.pem`, `*.key`,
  `*.p12`, `*.jks`, `id_rsa*`, `.ssh/`, `.aws/`, `.npmrc`, `.netrc`, `credentials*.json`,
  service-account JSON, `secrets.*` and similar.
- **`.env` files:** keys and comments are kept, values become `<redacted>` unless the key
  is in `secrets.env_allowlist`. `.env.example` / `.env.sample` are treated as normal
  files and still content-scanned.
- **Every other file** is content-scanned for private-key blocks, JWTs and known token
  formats (OpenAI/Anthropic, GitHub, AWS, Google, Slack, Stripe, GitLab, SendGrid, npm,
  Hugging Face, Discord/Slack webhooks), plus generic `password = "..."` assignments and
  high-entropy values near suspicious key names.
- Matches are replaced with `<redacted>`; the surrounding code stays useful. The report
  never stores file contents.

Add your own patterns with `secrets.extra_patterns = ["..."]` (regex) and exempt files
with `secrets.allow_paths = ["fixtures/**"]`.

## How it works

1. **Inventory** - file tree, manifests and README.
2. **Chunked summaries** - files are grouped to a token budget; the model returns a
   structured summary per file (purpose, key items, concepts).
3. **Architecture** - modules, data flow, external services, tech stack.
4. **Outline** - a learning path ordered by build dependency, not file order.
5. **Step chapters** - concepts, setup commands, annotated code, a checkpoint, pitfalls
   and a short quiz.
6. **Glossary** - the concepts collected from the summaries and steps are defined in
   plain language.
7. **Rendering** - Markdown to HTML with syntax highlighting, assembled into the static
   site.

Responses are cached in the user cache dir keyed by a prompt hash, so reruns are free and
an interrupted run resumes where it stopped.

## Development

```bash
cargo test
cargo run --example sample_guide   # generate a demo guide with fake data
./control.sh build                # release build
./control.sh test
```

`control.sh` wraps the common tasks: `build`, `test`, `run`, `start`/`stop`/`restart`
(background run with logs), `status`, `logs`, `monitor`, `install`, and
`set <KEY> <VALUE>` for storing API keys used by background runs.

## Limitations

- Very large repositories are capped (`scan.max_total_chars`) and summarized in chunks;
  the guide is only as good as those summaries.
- The AI can make mistakes. The original code is included as reference in each step, so
  you can always compare.
- Syntax highlighting is approximate: a small built-in tokenizer, not a full parser.
- Generated guides are static HTML; there is no interactive shell or embedded editor.

## License

MIT. See [LICENSE](LICENSE).

Third-party crates keep their own licenses; see `Cargo.lock` and each crate's repository.
