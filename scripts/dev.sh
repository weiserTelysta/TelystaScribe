#!/bin/sh
set -eu

cd "$(dirname "$0")/.."
export PATH="/opt/homebrew/bin:$HOME/.cargo/bin:$PATH"

if [ ! -f src-tauri/target/debug/libpdfium.dylib ] && [ -f target/debug/libpdfium.dylib ]; then
    mkdir -p src-tauri/target/debug
    cp target/debug/libpdfium.dylib src-tauri/target/debug/libpdfium.dylib
fi

npm --prefix web run dev &
VITE_PID=$!
trap 'kill "$VITE_PID" 2>/dev/null || true' EXIT INT TERM

# Wait briefly for Vite on port 5173
for _ in 1 2 3 4 5 6 7 8 9 10; do
    if curl -sSf http://localhost:5173 >/dev/null 2>&1; then
        break
    fi
    sleep 0.4
done

cargo run --manifest-path src-tauri/Cargo.toml
