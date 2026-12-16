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
