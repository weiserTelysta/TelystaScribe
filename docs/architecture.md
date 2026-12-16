# System Architecture — TelystaScribe

## 1. High-Level Architecture

TelystaScribe uses a **shared Rust core + Tauri v2 desktop shell + React/TypeScript frontend**, while preserving a standalone **CLI binary** from the same Rust core crate.

```mermaid
flowchart TB
    subgraph UI["Frontend (web/ — React + TS + Tailwind)"]
        Lib["Library View (书库)"]
        Queue["Background Queue Drawer (全局后台队列)"]
        Stage1["Stage 1: OCR & Chunk Manager (识别管理)"]
        Stage2["Stage 2: Proofreading Workbench (图文校对)"]
        Stage3["Stage 3: EPUB Studio + Live Preview (独立专业排版)"]
        AISettings["AI Providers & Credentials (服务与凭据)"]
    end

    subgraph Tauri["Desktop Shell (src-tauri/)"]
        IPC["Typed Tauri Commands & Event Bus"]
        PdfWorker["Latest-Request PDF Render Worker"]
        Updater["tauri-plugin-updater (Minisign + GitHub Releases)"]
    end

    subgraph Core["Shared Core Library (src/ — telysta_scribe)"]
        Project["project.rs — Project / Edits / OCR Chunks"]
        BookIR["book.rs — Book IR / Overrides / Importers"]
        Reading["reading.rs — Profile-Aware Parser (Historical / Poetry / Modern)"]
        Epub["epub.rs & markdown.rs — EPUB 3 & Markdown Compiler"]
        Prod["production.rs & review.rs — Validation & Static Audit"]
        AI["ai.rs — Multi-Provider Adapters + Keyring"]
        OCR["paddle.rs & scheduler.rs & queue.rs — OCR Pipeline"]
        PDF["pdf.rs — PDFium Engine"]
    end

    CLI["CLI Binary (src/main.rs)"] --> Core
    UI <--> IPC
    IPC --> Core
    IPC --> PdfWorker
    PdfWorker --> PDF
    IPC --> Updater
```

## 2. Two-Layer Document Pipeline

To allow TelystaScribe to function both as a **scanned-book OCR workbench** and as a **standalone professional EPUB typesetting studio**, the pipeline is cleanly decoupled at the **Book IR (`book.rs`)** boundary:

1. **Upstream Sources**:
   - **OCR Project (`project.json`)**: Per-page scanned PDF + `ocr.md` + `edits/*.md` + `boundary.json` + `layout.json` -> parsed via `reading.rs` (using the selected `BookProfile`) -> merged with `structure.json` overrides -> produces `BookDocument`.
   - **Standalone Markdown Import**: Single `.md` or chaptered `.zip`/folder -> parsed into `BookDocument` (no PDF required).
   - **Standalone EPUB 3 Import**: Existing `.epub` -> OPF metadata, cover, CSS, spine XHTML, and images extracted into `BookDocument` + project assets.
2. **Book IR (`BookDocument`)**:
   - Structured `Metadata` (title, author, translator, publisher, language, description, cover asset, writing direction, typography profile).
   - Ordered `Vec<Chapter>` with explicit hierarchy `level` (1..=3), `id`, `title`, and typed `Vec<ContentBlock>` (Heading, Paragraph, Quote, Verse, Note, Table, Figure, RawHtml, Ignored).
   - Every block from an OCR source optionally carries `source_page: Option<u32>` and `starts_page: bool` so `page-list` anchors (`#p{n}`) and bidirectional preview-to-source jumping always work.
   - Optional `custom_css: String` appended after the generated theme stylesheet.
3. **Downstream Compilers & Validators**:
   - `epub.rs`: Compiles `BookDocument` to valid EPUB 3 (horizontal `ltr` or vertical `rtl` with CJK vertical typography rules) and chaptered Markdown ZIP.
   - `production.rs`: Publishes atomically into a versioned output folder, validates XML/OPF/page-list/footnotes/images, and generates `校对清单.md` + `report.json`.

## 3. Concurrency & Locking Model

- **Library-wide**: Opening the app scans `data_dir/projects/*/project.json` (read-only metadata scan).
- **Per-project isolation**: Each book has its own `ocr.lock`. Running OCR on Book B in the background batch queue **does not block** editing or previewing Book A in the foreground.
- **PDF preview worker**: A single dedicated worker thread processes preview requests using a "latest-request-wins" slot so rapid page flipping never spawns unbounded OS threads or starves PDFium.
- **Debounced auto-save**: Text edits debounce (600ms) in the frontend and immediately flush on page navigation, project switch, export, or window close.
