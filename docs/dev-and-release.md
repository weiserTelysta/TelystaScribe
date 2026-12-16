# Development, Testing & Release Guide

## 1. Prerequisites

- **Rust**: 1.85+ (edition 2024; workspace tested on 1.100.1)
- **Node.js**: 20+ (LTS) + `npm`
- **Python 3**: For PDFium setup (`scripts/setup-pdfium.py`) and offline stress test (`scripts/stress-export.py`)
- **Platform build tools**:
  - macOS: Xcode Command Line Tools
  - Windows: Visual Studio Build Tools (MSVC) + WebView2 Runtime (built into Windows 11)

## 2. Local Setup & Development

```sh
# 1. Install pinned PDFium runtime next to Cargo outputs
python3 scripts/setup-pdfium.py target/debug

# 2. Run Rust core unit tests (strictly offline)
cargo test --offline

# 3. Install frontend dependencies & run typecheck/build
cd web && npm install && npm run typecheck && npm run build && cd ..

# 4. Run Tauri desktop app in dev mode
cd src-tauri && cargo tauri dev
```

## 3. CLI Usage (Preserved & Backward Compatible)

```sh
cargo build --release --bin telysta-scribe
target/release/telysta-scribe export-epub <project-dir> <out.epub> [--horizontal | --vertical]
target/release/telysta-scribe export-markdown <project-dir> <out.zip>
target/release/telysta-scribe batch-export <output-dir> <project1> [<project2> ...]
```

## 4. Verification & Stress Testing

```sh
# Core + Tauri Rust tests
cargo test
cargo test --manifest-path src-tauri/Cargo.toml

# Frontend checks
cd web && npm run typecheck && npm run build

# Offline export stress test (synthetic multi-book EPUB + Markdown validation)
python3 scripts/stress-export.py target/release/telysta-scribe --books 20 --pages 500
```

## 5. Automated Releases & Remote Auto-Update (GitHub Actions)

The release workflow `.github/workflows/release.yml` triggers on tags `v*` (e.g. `v0.3.0`):
1. Downloads and verifies the pinned PDFium shared library for each target (`mac-arm64`, `mac-x64`, `win-x64`) and bundles it as a Tauri resource/framework.
2. Builds signed release bundles using `tauri-apps/tauri-action`.
3. Signs update artifacts with **Tauri Minisign** (`TAURI_SIGNING_PRIVATE_KEY` & `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` in GitHub Secrets).
4. Publishes platform installers + `latest.json` update manifest to GitHub Releases.
5. Optional official OS signing hooks (empty in Phase 1, fill secrets when ready for public distribution):
   - macOS: `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`, `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID`.
   - Windows: `WINDOWS_CERTIFICATE`, `WINDOWS_CERTIFICATE_PASSWORD`.

### Generating Tauri Updater Minisign Keys (One-Time)
```sh
npx @tauri-apps/cli signer generate -w ~/.tauri/telysta-scribe.key
# Put the public key string into src-tauri/tauri.conf.json -> plugins.updater.pubkey
# Put the private key contents + password into GitHub Repository Secrets
```
