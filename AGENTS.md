# AGENTS.md — TelystaScribe Multi-Agent Collaboration Guide

This document is the single source of truth for human developers and AI agents working on **TelystaScribe**. Read this file before modifying code or adding modules.

## 1. Project Identity & Mission

TelystaScribe is a desktop + CLI application for:
1. **Scanned Book OCR & Proofreading** (focused on historical literature: multi-level chapters, scholarly footnotes/endnotes, tables/chronologies, mixed classical/modern text, horizontal and vertical CJK layouts).
2. **Standalone-Capable Professional EPUB 3 Studio** (accepts OCR projects, external Markdown, or existing EPUB 3 files; provides visual structure/typography/metadata/cover editing, real-time horizontal/vertical preview, and advanced CSS/source overrides).
3. **Human-in-the-Loop AI Assistance** (grounded diff proofreading suggestions, structural layout suggestions, optional multimodal review on damaged pages — **never silently overwriting user or OCR text**).

## 2. Repository Layout & Module Ownership

```text
TelystaScribe/
├── AGENTS.md                  # Collaboration rules, safety invariants, handoff contract
├── docs/                      # Architecture, data model, specs, build & release guides
│   ├── architecture.md
│   ├── data-model.md
│   ├── epub-studio-spec.md
│   ├── ai-provider-spec.md
│   └── dev-and-release.md
├── Cargo.toml                 # Workspace root & core library + CLI crate (`telysta-scribe`)
├── src/                       # Core Rust library (`lib.rs`) + CLI entry (`main.rs`)
│   ├── lib.rs                 # Public core API shared by CLI and Tauri backend
│   ├── main.rs                # CLI entry (`open`, `submit`, `resume`, `import-job`, `export-*`, `batch-export`)
│   ├── project.rs             # v0.2-compatible project persistence, atomic I/O, OCR chunk execution & reset
│   ├── book.rs                # Book IR (chapters, semantic blocks, TOC, metadata, cover, theme, importers)
│   ├── reading.rs             # Heuristics from OCR pages -> structured sections & blocks (profile-aware)
│   ├── epub.rs                # EPUB 3 & Markdown ZIP rendering from Book IR / Pages
│   ├── markdown.rs            # Sanitized XHTML -> Markdown converter
│   ├── production.rs          # Atomic publishing, ZIP/EPUB round-trip validation, report generation
│   ├── review.rs              # Static quality checks + grounded AI review contract (`ReviewProvider`)
│   ├── ai.rs                  # Multi-provider AI adapters (OpenAI-compat, Anthropic, Gemini), presets, keyring
│   ├── paddle.rs              # PaddleOCR-VL-1.8 async API client & crash-safe receipt state machine
│   ├── scheduler.rs           # Adaptive parallel chunk scheduler with retry & backoff
│   ├── queue.rs               # Persistent batch queue with deduplication & failure isolation
│   └── pdf.rs                 # PDFium wrapper (page count, render, extract, stripe scan)
├── src-tauri/                 # Tauri v2 desktop shell (thin IPC adapter over `telysta_scribe` crate)
│   ├── Cargo.toml
│   ├── tauri.conf.json
│   ├── capabilities/
│   └── src/                   # Tauri commands, background workers, updater wiring
├── web/                       # React + TypeScript + Tailwind CSS frontend (Vite)
│   ├── package.json
│   └── src/
├── scripts/                   # PDFium setup, macOS bundle, offline stress-export verification
└── .github/workflows/         # CI/CD build & release pipeline (macOS + Windows + `latest.json`)
```

## 3. Non-Negotiable Engineering Invariants

Any agent touching the codebase MUST preserve these invariants:

1. **Backward Compatibility (v0.2 Projects & CLI)**:
   - Existing `project.json` (format 1), `pages/{page:05}/ocr.md`, `pages/{page:05}/layout.json`, `pages/{page:05}/resources/`, `edits/{page:05}.md`, `edits/{page:05}.boundary.json`, `ocr/chunk-{idx:05}/` MUST remain readable and writable without destructive migration.
   - New EPUB studio data (metadata, cover, structure overrides, custom CSS, review state) MUST live in additive extension files (`book.json`, `structure.json`, `theme.css`, `review-state.json`).
   - All existing CLI commands in `src/main.rs` and `scripts/stress-export.py` MUST keep working.
2. **Atomic Persistence & File Locking**:
   - All state writes MUST go through `project::write_atomic` (temp file in same directory -> `sync_all` -> atomic `persist` / `persist_noclobber`).
   - Mutating OCR or publishing a project MUST hold `project.lock()` (`ocr.lock`); mutating the batch queue MUST hold `queue.lock`.
3. **OCR Idempotency & No Blind Re-Submission**:
   - Never auto-delete `submission-started` or `job.json` silently on ambiguous network errors.
   - Resetting a failed or unconfirmed chunk MUST be an explicit user action (`Project::reset_chunk`), never automatic.
4. **Credential Security**:
   - API keys (PaddleOCR & AI providers) MUST be stored in OS keyring (`keyring` crate) or read from opt-in environment variables — **never** written in plaintext to `project.json`, `book.json`, `queue.json`, `ai-config.json`, error strings, or logs.
   - `reqwest` auth headers MUST call `set_sensitive(true)`.
5. **Human-in-the-Loop AI Safety**:
   - AI outputs MUST NEVER silently overwrite `pages/*/ocr.md` or `edits/*.md`.
   - Every AI text suggestion MUST be grounded (`original` occurs uniquely in target text, `replacement != original`, non-empty `reason`) and applied only upon explicit user acceptance.
6. **Zero-Network Offline Tests**:
   - `cargo test --offline --locked` (or `cargo test` in core crate) MUST pass completely offline without API keys, live network calls, or PDFium binaries unless marked `#[ignore]`.

## 4. Boundary Rules Between Layers

- **Core Rust (`src/`)**: Pure domain logic. MUST NOT import `tauri`, `slint`, or UI types.
- **Tauri Backend (`src-tauri/`)**: Thin IPC layer translating frontend JSON calls into `telysta_scribe::*` calls, managing async worker threads (`std::thread` / `tokio::task::spawn_blocking`), and emitting progress events. Keep business logic in `src/`, not in `src-tauri/`.
- **Web Frontend (`web/`)**: Pure presentation & interaction state. Never reads/writes the filesystem directly; all persistence, PDF rendering, OCR, EPUB compilation, and AI API requests go through typed Tauri IPC commands (`web/src/lib/api.ts`).

## 5. Agent Handoff Checklist

Before concluding any task or handing work to another agent:
1. Run core tests: `cargo test` (and `cargo test --manifest-path src-tauri/Cargo.toml` if Tauri changed).
2. Run frontend checks (when `web/` changed): `npm run typecheck && npm run build`.
3. Run offline throughput validation when export logic changed: `python3 scripts/stress-export.py <binary> --books 4 --pages 100`.
4. Update the relevant document in `docs/` if any data format, IPC command, or architectural boundary changed.
5. Report exact commands run, pass/fail counts, and any remaining known limitations objectively.
