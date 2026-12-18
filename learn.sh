#!/usr/bin/env bash
# learn.sh - paste a git repository URL and get a step-by-step guide that
# teaches you how to build that app yourself.
#
#   ./learn.sh                      prompt for a repository URL
#   ./learn.sh <git-url>            clone it directly
#   ./learn.sh <git-url> --focus ui  pass extra flags to rebuild
#
# The repository is cloned into ./projects/ (gitignored), the guide is written
# to ./projects/<name>-guide/, and the guide opens in your browser.

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECTS="$ROOT/projects"
BIN="$ROOT/target/release/rebuild"

say() { printf '%s\n' "$*"; }
warn() { printf 'warning: %s\n' "$*" >&2; }
die() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}

url="${1:-}"
if [ -n "$url" ] && [ $# -gt 1 ]; then
    shift
    extra=("$@")
else
    extra=()
fi

if [ -z "$url" ]; then
    printf 'Paste a git repository URL: '
    read -r url
fi
[ -n "$url" ] || die "no repository URL given"

name="$(basename "${url%/}")"
name="${name%.git}"
[ -n "$name" ] || die "could not work out a folder name from $url"

mkdir -p "$PROJECTS"
dest="$PROJECTS/$name"
guide="$PROJECTS/${name}-guide"

if [ -d "$dest/.git" ]; then
    say "Using existing clone: $dest"
    git -C "$dest" pull --ff-only || warn "could not update $dest; using it as-is"
elif [ -e "$dest" ]; then
    die "$dest already exists and is not a git clone"
else
    say "Cloning $url ..."
    git clone --depth 1 "$url" "$dest"
fi

files="$(find "$dest" -type f -not -path '*/.git/*' | wc -l)"
size="$(du -sh "$dest" 2>/dev/null | cut -f1)"
say "Repository: $files files, $size"

if [ "$files" -gt 5000 ]; then
    printf 'That is a big repository and the guide may take a long time. Continue? [y/N] '
    read -r answer
    case "$answer" in
        y | Y | yes | YES) ;;
        *) die "stopped. Try a smaller repository, or pass --focus <path> later" ;;
    esac
fi

if [ ! -x "$BIN" ]; then
    command -v cargo >/dev/null 2>&1 ||
        die "Rust is required. Install it from https://rustup.rs and run this again."
    say "Building Rebuild (first run only) ..."
    (cd "$ROOT" && cargo build --release)
fi

if [ ! -f "$ROOT/config.toml" ]; then
    cp "$ROOT/config.example.toml" "$ROOT/config.toml"
    say "Created config.toml from config.example.toml"
fi

if [ -z "${SUBQ_API_KEY:-}" ]; then
    if [ -t 0 ]; then
        printf 'Paste your SubQ API key (hidden, from https://console.subq.ai/api-keys): '
        read -rs key
        printf '\n'
        [ -n "$key" ] || die "no API key given"
        export SUBQ_API_KEY="$key"
    else
        die "SUBQ_API_KEY is not set. Export it and run this again."
    fi
fi

say "Generating your guide. This can take a few minutes ..."
say ""
(cd "$ROOT" && "$BIN" "$dest" --yes --out "$guide" "${extra[@]}")

say ""
if [[ " ${extra[*]} " == *" --dry-run "* ]]; then
    say "Dry run finished. Remove --dry-run to generate the guide."
else
    say "Done."
    say "Guide:  $guide/index.html"
fi
say "Source: $dest"
say "Learn to build $name, one step at a time."
