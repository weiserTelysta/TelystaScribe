# TelystaScribe

**English** | [简体中文](README.zh-CN.md) | [Project Website](https://weisertelysta.github.io/TelystaScribe/)

**Turn scanned PDFs into searchable Chinese ebooks.** TelystaScribe pairs OCR with side-by-side proofreading and EPUB 3 typesetting. You can also start from an existing Markdown or EPUB manuscript.

[Download desktop app](https://github.com/weiserTelysta/TelystaScribe/releases) · [See the desktop interface](https://weisertelysta.github.io/TelystaScribe/#mockReader) · [中文产品页](https://weisertelysta.github.io/TelystaScribe/zh/)

## Proofread your first book

1. Test a few pages containing a heading, a sentence split across scans and a poem with notes. Network OCR sends pages to the selected provider. Only upload material you have permission to share.
2. Compare names, rare characters and notes against the scan. Read both sides of a page break before joining paragraphs. Review individual AI suggestions before applying them.
3. Preview by chapter. Check the contents, footnotes and verse breaks in horizontal or vertical layout. Export EPUB 3 or Markdown by chapter.

**v0.4.2 for macOS** adds local OCR plugins, normal and focused review, customizable shortcuts, project backups, and text PDF export. Download the Apple Silicon or Intel DMG from [the release page](https://github.com/weiserTelysta/TelystaScribe/releases/tag/v0.4.2). Windows remains on v0.3.3 while testing is pending.

## Key Features

- **Unified Library & Non-Blocking Background Queue**
  - Automatically scans local projects with real titles, authors, OCR progress, and proofreading status.
  - Background batch queue runs multi-book OCR and publishing without blocking foreground proofreading on other books.
- **Selectable OCR Engines & Crash-Safe Recovery**
  - Switch freely between **PaddleOCR-VL-1.8** (asynchronous layout parsing, adaptive parallel chunk scheduling, figure extraction, receipt-backed resume & explicit chunk reset) and **AI Multimodal Vision OCR** (using any configured vision model such as Gemini, Claude, GPT-4o, Qwen-VL, GLM-4V, or local Ollama).
- **Side-by-Side Proofreading with Live Reader Preview**
  - Resizable split workspace with latest-request-wins PDFium rendering, scan caching & next-page prefetch, drag-to-pan zoom, keyboard shortcuts (`⌘/Ctrl + ←/→`, `⌘/Ctrl + F`, `⌘/Ctrl + J`, `⌘/Ctrl + S`), debounced auto-save, global find & replace, original OCR diff/revert, explicit cross-page join preview, and one-click text hygiene tools (including PaddleOCR pseudo-LaTeX cleanup).
  - Switch the right pane between **Source Editor**, **Side-by-Side Edit + E-Reader Preview**, or **Full E-Reader Preview** (horizontal/vertical, paper/sepia/dark themes, font scaling, inline figures).
- **3-Pane Professional EPUB 3 Editor**
  - **Left Pane**: Multi-level TOC (H1–H3), standalone chapter management, full OPF metadata & cover image, typography controls, custom `theme.css`, and built-in **EPUB Preflight Inspector**.
  - **Center Pane**: Live inline block & text editor with formatting bar (heading levels, text alignment, no-indent toggle, page-break-before, bold/italic/superscript, split at cursor `⌘/Ctrl + Enter`, multi-select batch formatting & merging, undo stack, and quick original-scan peek).
  - **Right Pane**: Interactive horizontal/vertical e-reader preview with true 2-way click/scroll sync, XHTML source inspection, round-trip validation, and one-click handoff to **Sigil** or **Calibre**.
- **Human-in-the-Loop Multi-Provider AI Assistant**
  - Built-in presets for 12 mainstream & local providers (OpenAI, Anthropic, Gemini, DeepSeek, Qwen, Zhipu GLM, Moonshot, SiliconFlow, OpenRouter, Ollama, LM Studio, and Custom OpenAI-compatible) across 3 wire protocols.
  - API keys are stored exclusively in the OS keyring (macOS Keychain / Windows Credential Manager) with optional environment-variable fallback — never stored in plaintext config files.
  - Supports single-page and **whole-book batch proofreading & formatting repair**, AI-decided automatic visual escalation on corrupted pages, and structural layout suggestions. Suggestions are strictly grounded and applied only on explicit user approval.
- **Remote Auto-Updates & CLI Compatibility**
  - Built-in `tauri-plugin-updater` wired to GitHub Releases (`latest.json` + Minisign verification) via `.github/workflows/release.yml` for macOS (`arm64` / `x64`) and Windows (`x64`).
  - 100% backward compatible with v0.2 project directories, chaptered Markdown ZIP export, and all CLI subcommands.

## Quick Start (Development)

### Prerequisites
- **Rust** 1.85+ (edition 2024)
- **Node.js** 20+ & `npm`
- **Python 3** (for PDFium setup and offline export stress testing)

### Run Locally
```sh
# 1. Download and verify pinned PDFium runtime
python3 scripts/setup-pdfium.py target/debug

# 2. Run Rust core offline unit tests
cargo test --offline

# 3. Install frontend dependencies & verify build
cd web && npm install && npm run typecheck && npm run build && cd ..

# 4. Launch the desktop app in dev mode (macOS)
sh scripts/dev.sh
```

## CLI Usage

```sh
cargo build --release --bin telysta-scribe
target/release/telysta-scribe export-epub <project-dir> <out.epub> [--horizontal | --vertical]
target/release/telysta-scribe export-markdown <project-dir> <out.zip>
target/release/telysta-scribe batch-export <output-dir> <project1> [<project2> ...]

# Offline throughput & round-trip validation test (synthetic books, no API keys needed)
python3 scripts/stress-export.py target/release/telysta-scribe --books 20 --pages 500
```

## Documentation

- Multi-Agent Collaboration & Engineering Invariants: [AGENTS.md](AGENTS.md)
- System Architecture: [docs/architecture.md](docs/architecture.md)
- On-Disk Data Model & v0.2 Compatibility: [docs/data-model.md](docs/data-model.md)
- EPUB 3 Studio Specification: [docs/epub-studio-spec.md](docs/epub-studio-spec.md)
- AI Provider & Safety Specification: [docs/ai-provider-spec.md](docs/ai-provider-spec.md)
- Build, Verification & Release Guide: [docs/dev-and-release.md](docs/dev-and-release.md)
