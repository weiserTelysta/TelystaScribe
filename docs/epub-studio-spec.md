# Professional EPUB Studio Specification

## 1. Design Goal

The EPUB Studio is a first-class, standalone-capable EPUB 3 typesetting module built into TelystaScribe. It serves two workflows seamlessly:
1. **OCR-backed books**: Compiles proofread pages (`pages/` + `edits/`) through the profile-aware parser and overlays user structure overrides while preserving original PDF `page-list` anchors (`#p{n}`).
2. **Standalone EPUB projects**: Imports external Markdown (`.md` / `.zip`) or existing `.epub` files directly into the studio for visual typesetting, metadata/cover editing, validation, and export.

## 2. Book Profiles (Typesetting Presets)

Because historical literature differs sharply from classical poetry anthologies, `reading.rs` supports explicit book profiles (`BookProfile` stored in `book.json`):
- **`Historical` (Default for new books)**:
  - Recognizes multi-level headings (`第X卷/编/部` -> H1, `第X章` -> H2, `第X节` / `一、` / `1.1` / `Chapter N` -> H2/H3, plus standard Markdown `#`/`##`/`###` preserving real levels).
  - **Strict `in_notes` scoping**: Only enters note mode on explicit note headings (`注释`/`校记`/`集注`/`译注`/`参考文献`) or circled note numbers (`①`..`㊿`), NEVER permanently trapping prose paragraphs starting with `（一）` or `(一)`.
  - Preserves scholarly footnotes (`$^{n}$` & `layout.footnotes`), merged-cell chronology/genealogy tables (`<thead>`/`<tbody>`/unquoted attrs/inline formatting), blockquotes, and figures with captions.
- **`ClassicalPoetry`**:
  - Enables 5/7-character verse auto-line-breaking, cross-page split verse reassembly, poem-title TOC extraction, and circled/bracketed (`〔一〕`, `①`) classical apparatus note linking.
- **`ModernProse`**:
  - Disables classical verse heuristics and `in_notes` heuristics completely; relies on Markdown heading levels, standard footnotes, tables, and explicit user overrides.

## 3. Visual Assisted Typesetting Features

1. **Multi-Level TOC & Chapter Tree**:
   - Displays chapters (H1/H2/H3), source page spans, block counts, and suspect counts.
   - Supports renaming titles, changing heading levels (H1/H2/H3), splitting a chapter at any block, merging adjacent chapters, and reordering standalone chapters.
2. **3-Pane Inline Block & Typography Editor (`structure.json` + direct text editing)**:
   - Left pane: Multi-level TOC tree, standalone chapter add/reorder/delete, metadata/cover, global typography sliders, and custom `theme.css`.
   - Center pane: Every block in the active chapter is directly editable in place (debounced save directly to `edits/{page}.md` or `standalone_chapters`) with a formatting bar for block roles (`Auto`, `Heading(1|2|3)`, `Paragraph`, `Quote`, `Verse`, `Note`, `Caption`, `Ignore`), text alignment (`left`/`center`/`right`), `no_indent`, `page_break_before`, inline bold/italic/superscript, block merge/insert/delete, chapter split/merge, and quick original-scan peek.
   - Right pane: Live e-reader preview (horizontal/vertical, paper/sepia/dark themes, font scale, chapter prev/next, XHTML source toggle) with click-to-focus bidirectional sync back to the center editor.
   - Proofreading Stage also embeds a live single-page reader preview (`源码校对` / `编辑+阅读预览` / `阅读器预览`) so users can verify converted layout and embedded figures immediately while proofreading.
3. **Navigable Multi-Level TOC & Pop-Up Footnotes (Deterministic Rust Pipeline)**:
   - Emits standards-compliant nested `<ol>` in `EPUB/nav.xhtml` (`epub:type="toc"`, `epub:type="landmarks"`, `epub:type="page-list"`) alongside EPUB 2-compatible `EPUB/toc.ncx` (`<spine toc="ncx">`) and in-chapter subheading `#h-*` anchors.
   - Automatically links entries in OCR'd in-book table-of-contents (`目录`) pages to their target chapter `.xhtml` files.
   - Hoists page-bottom footnotes (`1 ...`, `① ...`, `[1] ...`, `[^1]: ...`, and `layout.footnotes`) out of the reading flow BEFORE cross-page paragraph continuation so split sentences across pages reconnect cleanly without inline footnote interruptions.
   - Links inline note references (`$^{n}$`, `<sup>n</sup>`, `[^n]`, `①`..`㊿`, `[n]`, `〔一〕`) across all prose, quote, heading, and verse blocks using per-page matching first (handling per-page renumbering) and chapter-unique fallback, emitting EPUB 3 `epub:type="noteref"` / `<aside epub:type="footnote">` / bidirectional `↩` backlinks.
   - Automatically detects and hides residual running headers (≥ 4 pages, preserving first occurrence) and sequential standalone page numbers at page boundaries without losing `#p{n}` page anchors, so cross-page paragraph continuation works cleanly.
   - Uses additive `Layout.footnote_hints` to rejoin unnumbered cross-page footnote continuations into the previous page's `<aside epub:type="footnote">`.
   - Automatically rejoins OCR physical line wraps (`\n\n`-split mid-sentence prose lines) with adaptive narrow-column detection while protecting title pages/imprints, plus exposes one-click deterministic Rust cleanup (`unwrap_broken_paragraphs`) with automatic `block_overrides` index remapping.
   - Preflight audit flags unpaired page-bottom footnotes, unfinished cross-page footnotes, and auto-filtered running headers, with one-click targeted AI review on ambiguous pages only.
4. **Typography, Metadata & Cover**:
   - Full EPUB 3 OPF metadata: `title`, `subtitle`, `author` (`dc:creator`), `translator`, `publisher`, `language` (`zh-Hans` / `zh-Hant` / `zh` / `en`), `description`, `identifier`, `cover` image (`properties="cover-image"`).
   - Theme controls: writing mode (`horizontal` / `vertical` / `both`), font family preset, line height, paragraph indent (`2em` / `0`), CJK vertical rules (`text-combine-upright` for 2-digit numbers, vertical punctuation alignment).
   - Advanced mode: live `theme.css` editor & inspected chapter XHTML preview.
4. **Live Bidirectional Preview**:
   - Renders the exact compiled chapter XHTML + `book.css` + `theme.css` in horizontal or vertical (`vertical-rl`) mode inside the studio pane (with Foliate-js / iframe sandbox).
   - Clicking any block in the preview emits its `block-id` / `source-page` back to the editor, immediately focusing the corresponding source page and block with quick-action buttons.
5. **External Tool Handoff & Validation**:
   - Export always runs `production::validate` (XML well-formedness, unique asset paths across chapters, valid `#note`/`#fn` links, valid `page-list` order, valid cover/manifest entries).
   - One-click reveal or open exported `.epub` in locally installed Sigil / Calibre / system reader.

## 0.4.1 desktop workspaces

The default view renders one continuous chapter. Clicking its text selects the source block and switches to editing. A separate comparison view pairs the chapter editor with the reader. A paragraph expands to its full height. Page navigation and formatting remain available without a permanent metadata bar on each paragraph. The styles tab contains typography, book details, cover and layout history. Reading preferences and the initial workspace, sidebar visibility, preview zoom and preferred export action are stored locally.

The contents panel can flag adjacent chapters that begin on consecutive source pages with a repeated heading. The comparison ignores whitespace. Explicit titles, chapter splits, role overrides and navigation ranks are protected. The review dialog starts with an empty selection. Confirming a selection adds ignore and merge overrides in one structure save. The existing undo and layout history controls restore prior settings. Original OCR, scans and manuscript text remain untouched.

Run `node scripts/proofread/studio.cjs` after the web build with Chrome installed and Playwright on the Node module search path. It exercises the built frontend with mocked Tauri requests and a synthetic book.
