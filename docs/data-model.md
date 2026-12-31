# Data Model & On-Disk Directory Specification

All persistent state is stored under the local application data directory (overridable via `TELYSTA_DATA_DIR`):
- **macOS**: `~/Library/Application Support/TelystaScribe/`
- **Windows**: `%LOCALAPPDATA%\TelystaScribe\`

## 1. Root Data Directory Layout

```text
<DATA_DIR>/
├── last-project.json        # Last opened project root path (v0.2 compatible)
├── queue.json               # Persistent batch queue plan (v0.2 compatible)
├── queue.lock               # Single-writer advisory lock for queue.json
├── ai-config.json           # Non-secret AI provider configs & task-role bindings (NO API keys)
├── exports/                 # Default batch output directory
└── projects/
    └── book-<id>/           # Individual book project directory
```

## 2. Project Directory Layout (v0.2 Compatible + v0.3 Extensions)

```text
<PROJECT_ROOT>/
├── project.json             # [v0.2] Project metadata (format=1, kind="ocr"|"standalone", source, pages, title, identity, fingerprint)
├── view.json                # [v0.2] Last viewed page & writing mode
├── ocr.lock                 # [v0.2] Advisory lock during OCR or publish
├── pages/                   # [v0.2] Immutable OCR recognition outputs
│   └── 00001/
│       ├── ocr.md           # Raw OCR Markdown
│       ├── layout.json      # Extracted structural hints & footnotes
│       └── resources/imgs/  # Extracted page figures
├── edits/                   # [v0.2] User proofreading outputs (never overwritten by OCR)
│   ├── 00001.md             # Edited Markdown for page 1
│   └── 00001.boundary.json  # "Auto" | "Join" | "Separate"
├── ocr/                     # [v0.2] Crash-safe OCR batch receipts
│   └── chunk-00000/
│       ├── submission-started
│       ├── job.json
│       ├── sample.pdf       # Removed once adopted
│       └── result/result.jsonl
├── book.json                # [v0.3+] EPUB Studio metadata (author, translator, publisher, language, description, cover, profile, typography)
├── structure.json           # [v0.3+] Manual semantic overrides (block kind overrides, heading levels, forced chapter splits/merges, TOC edits, custom chapters for standalone projects)
├── theme.css                # [v0.3+] Optional user custom CSS appended to EPUB stylesheet
├── assets/                  # [v0.3+] Standalone project images & cover image
└── review-state.json        # [v0.3+] Proofreading status per page (reviewed/flagged), last static audit findings, pending AI suggestions
```

## 3. Compatibility Rules

- **v0.2 OCR projects** lack `book.json`, `structure.json`, `theme.css`, and `review-state.json`. All readers treat missing extension files as sensible defaults.
- **Standalone EPUB projects** (created from Markdown or an existing EPUB without a PDF) still write a valid `project.json` with `source_kind: "standalone"` (optional serde field defaulting to `"ocr"` so v0.2 JSON deserializes identically) and store chapter content in `book.json` + `structure.json` + `assets/`.
- **Atomic writes**: Every JSON/Markdown/CSS write uses `write_atomic` (write temp file in parent dir -> `sync_all()` -> atomic `persist()`).

## 4. Credential Storage (OS Keyring)

API keys are NEVER stored in `ai-config.json` or any project file:
- **PaddleOCR**: service `"TelystaScribe"`, account `"PaddleOCR AI Studio"` (unchanged from v0.2).
- **AI Providers**: service `"TelystaScribe"`, account `"ai-provider:<provider_id>"`.
- **Optional Env Var**: A provider config may specify `api_key_env` (e.g. `DEEPSEEK_API_KEY`) as a fallback when no keyring entry is saved.

## Additional files in 0.4.0

The project format remains 1. Old projects need no migration. Missing optional records use defaults.

| Location | Contents and recovery |
| --- | --- |
| Application data · `ocr-plugins.json` | Installed program paths, versions, arguments, available models, enabled flags, preferred key and local-only preference. A project cannot install an executable. |
| Project · `ocr-engine.json` | Key, model and digest of service configuration. Changing the default leaves a pinned task intact. The queue can also store this selection. |
| `ocr/chunk-*/request.json` | Ordered source page subset and service identity for a submission. Keep it with the job receipt until adoption or an explicit reset. |
| `ocr/trial-00001/` | Isolated single-page candidate for page 1. Archived trials have a timestamp suffix. Accepted text is recorded as an edit. Candidate images use content-derived names. |
| `pages/00001/source.json` | Optional provider, source page and warnings. The optional regions in `layout.json` use fractional image coordinates. A page becomes complete when `ocr.md` is written. |
| `reading-index.json` | Rebuildable ordered chapters with page and block references, joins and text hashes. The publication pipeline resolves the current manuscript and explicit overrides. |
| `history/pending.json` | Durable transaction with before and after text and affected suggestions. Opening the book completes interrupted writes under the book lock. An unexpected external edit stops replay. |
| `history/<timestamp>.json` | Text changes including reversible cross-page operations. Undo, redo and restore create records. The UI lists up to 50 recent changes per page. |
| `history/layout/` | Named points reference deduplicated snapshots of metadata, structure and CSS. Restoration saves the current state before replay. |

A portable backup is a fresh folder for a completed project. It contains its own `source.pdf` for scanned books. The reader resolves this relative name against the backup folder and the original SHA-256 value is checked during backup. It materializes effective layouts from older batches, so notes and boxes survive without copying temporary remote URLs. The standalone manuscript has no source PDF. The backup does not include global preferences, API keys, models, queue state or pending trials. Store the backup privately because it includes the manuscript, edit history and original scans.
