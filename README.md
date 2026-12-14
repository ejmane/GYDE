# Rebuild

Point Rebuild at the folder of an app you (or an AI) already built, and it produces a
step-by-step guide that teaches you how to build it yourself from scratch.

It reads the code locally, filters out secrets, sends the filtered text to an AI, and
writes a **self-contained static website** (one `index.html`, no server, no CDN) with
tabbed steps, checkpoints, and progress tracking.

```
rebuild ./my-app
```

## Why

Vibe coding is great at producing apps and bad at teaching you how they work.
Rebuild turns the finished app into a course: environment setup, project structure,
core features in dependency order, and a verification checkpoint for every step.

## Install

Requires Rust (stable).

```bash
cargo build --release
# binary: target/release/rebuild
```

Or install it into `~/.cargo/bin`:

```bash
cargo install --path .
```

Windows and Linux (Fedora/KDE included) are supported; there are no platform-specific
dependencies.

## Quick start

```bash
# 1. Create a config file and add your AI key
rebuild init
$EDITOR config.toml

# 2. Check what would be sent (no AI call, no key needed)
rebuild scan ./my-app

# 3. Generate the guide
rebuild ./my-app

# The guide opens in your browser. It is also at ./guide/index.html
```

The first run asks for confirmation before sending anything. `--yes` skips the prompt,
`--dry-run` stops after the scan report.

## Configuration

`config.toml` is looked up in this order:

1. `--config <path>`
2. `./config.toml`
3. the folder containing the `rebuild` executable
4. the user config dir: `~/.config/rebuild/config.toml` (Linux) or
   `%APPDATA%\rebuild\config.toml` (Windows)

The executable-folder lookup is what makes a "self-contained executable plus a config
file next to it" setup work. If that folder is read-only (e.g. Program Files), use the
user config dir instead.

```toml
[ai]
provider = "openai"        # openai | anthropic | gemini | ollama
model    = "gpt-4o-mini"
api_key_env = "OPENAI_API_KEY"
# base_url = "https://api.openai.com/v1"   # any OpenAI-compatible endpoint

[scan]
exclude = [".git", "node_modules", "target", "dist"]
max_file_bytes = 200000

[secrets]
env_allowlist = ["NODE_ENV", "PORT"]
```

`provider = "ollama"` points at `http://localhost:11434/v1` and needs no key, so the whole
analysis can run locally if your model is big enough.

### API keys

The key is resolved from, in order: `ai.api_key`, `ai.api_key_env`, then the provider's
standard environment variable (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`,
`GEMINI_API_KEY`/`GOOGLE_API_KEY`). Ollama needs none.

## Secret filtering

Nothing is sent until the text has been filtered locally. The report printed before the
confirmation (and saved as `guide/report.json`) lists exactly what happened.

- **Sensitive paths are never read into the prompt:** `.env` (values), `*.pem`, `*.key`,
  `*.p12`, `*.jks`, `id_rsa*`, `.ssh/`, `.aws/`, `.npmrc`, `.netrc`, `credentials*.json`,
  service-account JSON, `secrets.*` and similar.
- **`.env` files:** keys and comments are kept, values become `<redacted>` unless the
  key is in `secrets.env_allowlist`. `.env.example` / `.env.sample` are treated as normal
  files (and still content-scanned).
- **Every other file** is content-scanned for private-key blocks, JWTs, and known token
  formats (OpenAI/Anthropic, GitHub, AWS, Google, Slack, Stripe, GitLab, SendGrid, npm,
  Hugging Face, Discord/Slack webhooks), plus generic `password = "..."`-style
  assignments and high-entropy values near suspicious key names.
- Matches are replaced with `<redacted>`; the surrounding code stays useful.
- The generated Markdown/HTML is derived only from filtered text, and the report never
  stores file contents.

Add your own patterns with `secrets.extra_patterns = ["..."]` (regex) and exempt files
with `secrets.allow_paths = ["fixtures/**"]`.

## Output

```
guide/
  index.html        # self-contained site: tabs, steps, checkboxes, progress (localStorage)
  steps/01-....md   # the same content as Markdown
  architecture.md
  report.json       # what was included, excluded and redacted
```

The site works offline: inline CSS/JS, no fonts or scripts from the network. Tabs switch
between Guide / Architecture / Codebase / Report, each step has Why/Setup/Code/Checkpoint/
Pitfalls tabs, and completed steps are remembered in the browser.

## CLI

```
rebuild [PATH] [OPTIONS]      generate a guide (default path: .)
rebuild scan <PATH>          secret-filtering report only
rebuild init [--force]       write a config.toml template

Options:
  --out <DIR>         output directory
  --config <FILE>     config file
  --provider <NAME>   openai | anthropic | gemini | ollama
  --model <NAME>
  --base-url <URL>    OpenAI-compatible endpoint
  --focus <PATH>      only analyze these paths (repeatable)
  --max-steps <N>
  --yes               don't ask for confirmation
  --dry-run           scan only, no AI
  --no-browser
  --verbose
```

## How the analysis works

1. **Inventory** – file tree, manifests and README.
2. **Chunked summaries** – files are grouped to a token budget; the model returns a
   structured summary per file (purpose, key items, concepts).
3. **Architecture** – modules, data flow, external services, tech stack.
4. **Outline** – a learning path ordered by build dependency, not file order.
5. **Step chapters** – each step gets concepts, setup commands, annotated code,
   a checkpoint and pitfalls.
6. **Rendering** – Markdown to HTML, assembled into the static site.

Responses are cached in the user cache dir keyed by a prompt hash, so reruns are free
and an interrupted run resumes where it stopped.

## Development

```bash
cargo test
cargo run --example sample_guide   # generate a demo guide with fake data
./control.sh build
```

`control.sh` wraps the common tasks: `build`, `test`, `run`, `start`/`stop`/`restart`
(background run with logs), `status`, `logs`, `monitor`, `install`, and
`set <KEY> <VALUE>` for storing API keys used by background runs.

## Limitations

- Very large repositories are capped (`scan.max_total_chars`) and summarized in chunks;
  the guide is only as good as those summaries.
- The AI can make mistakes. The original code is included as reference in each step, so
  you can always compare.
- Code highlighting is basic (styled code blocks, no tokenizer).
- Generated guides are static HTML; there is no interactive shell or embedded editor.
