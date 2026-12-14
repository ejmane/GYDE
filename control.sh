#!/usr/bin/env bash
# Control script for the Rebuild CLI.
#
#   ./control.sh build              build the release binary
#   ./control.sh run <args...>      run in the foreground
#   ./control.sh start <args...>    run in the background (logs to .control/rebuild.log)
#   ./control.sh stop               stop the background run
#   ./control.sh restart <args...>
#   ./control.sh status
#   ./control.sh logs               last 200 log lines
#   ./control.sh monitor            follow the log
#   ./control.sh set KEY VALUE      store an env var for background runs (e.g. OPENAI_API_KEY)
#   ./control.sh test
#   ./control.sh install
#   ./control.sh clean

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN="$ROOT/target/release/rebuild"
CTL="$ROOT/.control"
PID_FILE="$CTL/rebuild.pid"
LOG_FILE="$CTL/rebuild.log"
ENV_FILE="$CTL/env"

cmd="${1:-help}"
shift || true

usage() {
    sed -n '2,18p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
}

case "$cmd" in
    build)
        cd "$ROOT" && cargo build --release
        ;;
    run)
        cd "$ROOT" && cargo run --release -- "$@"
        ;;
    start)
        mkdir -p "$CTL"
        if [ -f "$PID_FILE" ] && kill -0 "$(cat "$PID_FILE")" 2>/dev/null; then
            echo "already running (pid $(cat "$PID_FILE"))"
            exit 0
        fi
        (cd "$ROOT" && cargo build --release >/dev/null)
        if [ -f "$ENV_FILE" ]; then
            set -a
            # shellcheck disable=SC1090
            . "$ENV_FILE"
            set +a
        fi
        nohup "$BIN" "$@" >>"$LOG_FILE" 2>&1 &
        echo $! >"$PID_FILE"
        echo "started rebuild (pid $(cat "$PID_FILE")) with args: $*"
        ;;
    stop)
        if [ -f "$PID_FILE" ]; then
            kill "$(cat "$PID_FILE")" 2>/dev/null || true
            rm -f "$PID_FILE"
            echo "stopped"
        else
            echo "not running"
        fi
        ;;
    restart)
        "$0" stop
        "$0" start "$@"
        ;;
    status)
        if [ -f "$PID_FILE" ] && kill -0 "$(cat "$PID_FILE")" 2>/dev/null; then
            echo "running (pid $(cat "$PID_FILE"))"
        else
            echo "not running"
        fi
        ;;
    logs)
        if [ -f "$LOG_FILE" ]; then tail -n 200 "$LOG_FILE"; else echo "no logs yet"; fi
        ;;
    monitor)
        mkdir -p "$CTL"
        touch "$LOG_FILE"
        tail -f "$LOG_FILE"
        ;;
    set)
        if [ $# -ne 2 ]; then
            echo "usage: $0 set KEY VALUE" >&2
            exit 1
        fi
        mkdir -p "$CTL"
        touch "$ENV_FILE"
        chmod 600 "$ENV_FILE"
        grep -v "^export $1=" "$ENV_FILE" >"$ENV_FILE.tmp" || true
        printf 'export %s=%q\n' "$1" "$2" >>"$ENV_FILE.tmp"
        mv "$ENV_FILE.tmp" "$ENV_FILE"
        echo "set $1 (stored in $ENV_FILE)"
        ;;
    test)
        cd "$ROOT" && cargo test
        ;;
    install)
        cd "$ROOT" && cargo install --path .
        ;;
    clean)
        cd "$ROOT" && cargo clean && rm -rf "$CTL"
        ;;
    help | *)
        usage
        ;;
esac
