# TelystaScribe

[中文说明](README.md) | **English**

TelystaScribe is a desktop and CLI workspace for **scanned historical book OCR, side-by-side proofreading, and standalone-capable professional EPUB 3 typesetting** (v0.3, built with a shared Rust core, Tauri v2, and React + TypeScript + Tailwind CSS).

- Multi-Agent Collaboration Rules & Engineering Invariants: [AGENTS.md](AGENTS.md)
- Architecture & Technical Specs: [architecture.md](docs/architecture.md) · [data-model.md](docs/data-model.md) · [epub-studio-spec.md](docs/epub-studio-spec.md) · [ai-provider-spec.md](docs/ai-provider-spec.md) · [dev-and-release.md](docs/dev-and-release.md)

## Key Features

1. **Unified Library & Dual Entry Points**
   - Automatically indexes local projects with titles, authors, OCR progress, and review counts.
   - Supports **Scanned PDF OCR projects** as well as **standalone EPUB 3 projects** created from external Markdown, existing `.epub` files, or a blank book.
2. **Selectable OCR Engines & Crash-Safe Recovery**
   - Switch between **PaddleOCR-VL-1.8** (asynchronous layout parsing with adaptive parallel chunk scheduling, figure extraction, and receipt-backed resume/chunk reset) and **AI Multimodal Vision OCR** (using any configured vision model such as Gemini, Claude, GPT-4o, Qwen-VL, GLM-4V, or local Ollama).
   - Non-blocking background batch queue drawer lets you run multi-book OCR and publishing while proofreading another book in the foreground.
3. **Side-by-Side Proofreading with Real-Time Reader Preview**
   - Resizable split workspace with latest-request-wins PDFium page rendering, keyboard shortcuts (`⌘/Ctrl + ←/→`, `⌘/Ctrl + F`, `⌘/Ctrl + J`, `⌘/Ctrl + S`), debounced auto-save, global find & replace, original OCR diff/revert, explicit auto-join indicators, and single-page re-OCR.
   - Switch the right pane between **Source Editor**, **Live E-Reader Preview** (horizontal/vertical, paper/sepia/dark themes, font scaling, inline local figures), or **Side-by-Side Edit + Preview**.
4. **3-Pane Professional EPUB 3 Studio**
   - **Left Pane**: Multi-level TOC (H1–H3), standalone chapter management, full OPF metadata & cover image, typography controls, and custom `theme.css`.
   - **Center Pane**: Live inline block & text editor with formatting toolbar (heading levels, text alignment, no-indent toggle, page-break-before, bold/italic/superscript, merge/insert/delete blocks, chapter split/merge, and quick scan-page peek).
   - **Right Pane**: Interactive horizontal/vertical EPUB 3 reader preview with click-to-focus bidirectional sync, compiled XHTML inspection, round-trip validation, and one-click handoff to Sigil or Calibre.
5. **Human-in-the-Loop Multi-Provider AI Assistance**
   - Built-in presets for 12 mainstream & local providers (OpenAI, Anthropic, Gemini, DeepSeek, Qwen, Zhipu GLM, Moonshot, SiliconFlow, OpenRouter, Ollama, LM Studio, Custom OpenAI-compatible) across 3 wire protocols.
   - API keys are stored securely in the OS keyring (macOS Keychain / Windows Credential Manager) with optional environment-variable fallback — never written to plaintext configs.
   - Supports single-page proofreading, **whole-book / range batch AI proofreading** with a persistent cross-page review queue, AI structural suggestions, and optional multimodal vision review. Suggestions are strictly grounded and applied only on explicit user confirmation.
6. **Remote Auto-Updates & CLI Compatibility**
   - Built-in `tauri-plugin-updater` wired to GitHub Releases (`latest.json` + Minisign signature verification) via `.github/workflows/release.yml` for macOS (arm64/x64) and Windows (x64).
   - 100% backward compatible with v0.2 project directories, chaptered Markdown ZIP export, and all CLI commands (`submit`, `resume`, `import-job`, `export-epub`, `export-markdown`, `batch-export`).

## Quick Start (Development)

```sh
# 1. Install pinned PDFium runtime
python3 scripts/setup-pdfium.py target/debug

# 2. Run Rust core offline tests
cargo test --offline

# 3. Install frontend dependencies & verify build
cd web && npm install && npm run typecheck && npm run build && cd ..

# 4. Launch desktop app in dev mode (macOS)
sh scripts/dev.sh
```

## CLI Usage

```sh
cargo build --release --bin telysta-scribe
target/release/telysta-scribe export-epub <project-dir> <out.epub> [--horizontal | --vertical]
target/release/telysta-scribe export-markdown <project-dir> <out.zip>
target/release/telysta-scribe batch-export <output-dir> <project1> [<project2> ...]
```
