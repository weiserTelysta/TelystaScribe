import { invoke } from "@tauri-apps/api/core";
import type {
  AiConfig,
  Registry,
  Change,
  AiConfigSnapshot,
  BookMeta,
  BookProfile,
  BookStudioState,
  Boundary,
  ChunkStatus,
  CompiledPreview,
  ConnectionCheck,
  Direction,
  PagePayload,
  PageProofreadResponse,
  PreflightReport,
  ProjectDetail,
  ProjectSummary,
  ProviderConfig,
  ProviderPreset,
  PublishOutput,
  QueueSnapshot,
  ReviewState,
  SearchMatch,
  StandaloneChapter,
  StructureConfig,
  StructureSuggestion,
  Suggestion,
} from "./types";

export const api = {
  backupBook: (root: string, parent: string) => invoke<string>("backup_book", { root, parent }),
  pluginSettings: (
    opts: {
      localOnly?: boolean;
      plugin?: string;
      preferred?: string;
      toggle?: [string, string];
    } = {},
  ) => invoke<Registry>("plugin_settings", opts),
  testPlugin: (key: string) => invoke<string>("test_plugin", { key }),
  installModel: (model: string, cache?: string) =>
    invoke<Registry>("install_model", { model, cache }),
  finishTrial: (root: string, page: number, before: string, accept: boolean) =>
    invoke<void>("finish_trial", { root, page, before, accept }),
  history: (root: string, page: number) => invoke<Change[]>("text_history", { root, page }),
  restoreText: (root: string, id: string, action: string, page?: number) =>
    invoke<ReviewState>("restore_text", { root, id, action, page }),
  rebuildIndex: (root: string) => invoke<number>("rebuild_index", { root }),
  listLibrary: () => invoke<ProjectSummary[]>("list_library"),
  getPdfPageCount: (path: string) => invoke<number>("get_pdf_page_count", { path }),
  openProject: (root: string) => invoke<ProjectDetail>("open_project", { root }),
  getLastProject: () => invoke<string | null>("get_last_project"),

  createOcrProject: (sourcePath: string, title: string, pageRange: string, profile: BookProfile) =>
    invoke<ProjectDetail>("create_ocr_project", {
      sourcePath,
      title,
      pageRange,
      profile,
    }),

  createStandaloneMarkdownProject: (markdownPath: string, title?: string) =>
    invoke<ProjectDetail>("create_standalone_markdown_project", {
      markdownPath,
      title: title ?? null,
    }),

  createBlankEpubProject: (title: string, author: string, profile: BookProfile) =>
    invoke<ProjectDetail>("create_blank_epub_project", { title, author, profile }),

  importEpubProject: (epubPath: string) =>
    invoke<ProjectDetail>("import_epub_project", { epubPath }),
  deleteProject: (root: string) => invoke<void>("delete_project", { root }),

  getChunkStatuses: (root: string) => invoke<ChunkStatus[]>("get_chunk_statuses", { root }),
  resetOcrChunk: (root: string, chunkIndex: number) =>
    invoke<ChunkStatus[]>("reset_ocr_chunk", { root, chunkIndex }),
  resetAllUnfinishedChunks: (root: string) =>
    invoke<ChunkStatus[]>("reset_all_unfinished_chunks", { root }),
  importOcrJobDir: (root: string, jobJsonPath: string) =>
    invoke<ProjectDetail>("import_ocr_job_dir", { root, jobJsonPath }),
  startProjectOcr: (root: string, limit?: number, engineOverride?: string) =>
    invoke<void>("start_project_ocr", {
      root,
      limit: limit ?? null,
      engineOverride: engineOverride ?? null,
    }),
  pauseProjectOcr: (root: string) => invoke<void>("pause_project_ocr", { root }),
  abortProjectOcr: (root: string, resetUnfinished = true) =>
    invoke<void>("abort_project_ocr", { root, resetUnfinished }),
  reOcrSinglePage: (root: string, page: number, engineOverride?: string) =>
    invoke<[string, string]>("re_ocr_single_page", {
      root,
      page,
      engineOverride: engineOverride ?? null,
    }),

  loadPageData: (root: string, page: number) =>
    invoke<PagePayload>("load_page_data", { root, page }),
  savePageText: (root: string, page: number, text: string) =>
    invoke<void>("save_page_text", { root, page, text }),
  revertPageToOcr: (root: string, page: number) =>
    invoke<string | null>("revert_page_to_ocr", { root, page }),
  savePageBoundary: (root: string, page: number, boundary: Boundary) =>
    invoke<void>("save_page_boundary", { root, page, boundary }),
  togglePageReviewed: (root: string, page: number, reviewed: boolean) =>
    invoke<ReviewState>("toggle_page_reviewed", { root, page, reviewed }),
  renderPdfPagePng: (root: string, page: number) =>
    invoke<string>("render_pdf_page_png", { root, page }),
  runStaticReview: (root: string) => invoke<ReviewState>("run_static_review", { root }),
  searchBook: (root: string, query: string, caseSensitive: boolean) =>
    invoke<SearchMatch[]>("search_book", { root, query, caseSensitive }),
  replaceBookAll: (root: string, query: string, replacement: string, caseSensitive: boolean) =>
    invoke<[number, number]>("replace_book_all", {
      root,
      query,
      replacement,
      caseSensitive,
    }),

  getBookStudioState: (root: string) => invoke<BookStudioState>("get_book_studio_state", { root }),
  saveBookMeta: (root: string, meta: BookMeta) => invoke<void>("save_book_meta", { root, meta }),
  saveStructureConfig: (root: string, config: StructureConfig) =>
    invoke<void>("save_structure_config", { root, config }),
  saveThemeCss: (root: string, css: string) => invoke<void>("save_theme_css", { root, css }),
  layoutHistory: (root: string, restore?: string) =>
    invoke<{ id: string; label: string; title: string; overrides: number }[]>("layout_history", {
      root,
      restore,
    }),
  scanCover: (root: string, page: number, margins: number[], turns: number) =>
    invoke<void>("scan_cover", { root, page, margins, turns }),
  setBookCover: (root: string, imagePath: string) =>
    invoke<string>("set_book_cover", { root, imagePath }),
  compilePagePreview: (root: string, page: number, draftText?: string) =>
    invoke<CompiledPreview>("compile_page_preview", {
      root,
      page,
      draftText: draftText ?? null,
    }),
  compileChapterPreview: (root: string, chapterIndex: number) =>
    invoke<CompiledPreview>("compile_chapter_preview", { root, chapterIndex }),
  updateBlockText: (root: string, page: number, blockIndex: number, newText: string) =>
    invoke<void>("update_block_text", { root, page, blockIndex, newText }),
  mergeBlockWithNext: (root: string, page: number, blockIndex: number, separator: string) =>
    invoke<void>("merge_block_with_next", { root, page, blockIndex, separator }),
  mergeBlockRange: (
    root: string,
    page: number,
    startIndex: number,
    endIndex: number,
    separator: string,
  ) =>
    invoke<void>("merge_block_range", {
      root,
      page,
      startIndex,
      endIndex,
      separator,
    }),
  splitBlock: (root: string, page: number, blockIndex: number, charOffset: number) =>
    invoke<void>("split_block", { root, page, blockIndex, charOffset }),
  insertBlockAfter: (root: string, page: number, blockIndex: number, text: string) =>
    invoke<void>("insert_block_after", { root, page, blockIndex, text }),
  deleteBlock: (root: string, page: number, blockIndex: number) =>
    invoke<void>("delete_block", { root, page, blockIndex }),
  unwrapBrokenParagraphs: (root: string, page?: number | null) =>
    invoke<[number, number]>("unwrap_broken_paragraphs", {
      root,
      page: page ?? null,
    }),
  runEpubPreflight: (root: string) => invoke<PreflightReport>("run_epub_preflight", { root }),
  saveStandaloneChapters: (root: string, chapters: StandaloneChapter[]) =>
    invoke<StructureConfig>("save_standalone_chapters", { root, chapters }),

  publishProjectPackage: (root: string, outputDir: string | null, direction: Direction) =>
    invoke<PublishOutput>("publish_project_package", { root, outputDir, direction }),
  exportSingleFile: (
    root: string,
    destination: string,
    format: "epub" | "markdown" | "pdf",
    vertical: boolean,
  ) => invoke<void>("export_single_file", { root, destination, format, vertical }),
  revealPath: (path: string) => invoke<void>("reveal_path", { path }),
  openInExternalEditor: (filePath: string, editor: "sigil" | "calibre" | "system") =>
    invoke<void>("open_in_external_editor", { filePath, editor }),

  getQueueState: () => invoke<QueueSnapshot>("get_queue_state"),
  queueAddPdfs: (paths: string[], direction: Direction) =>
    invoke<[number, number, string[]]>("queue_add_pdfs", { paths, direction }),
  queueAddProject: (root: string, direction: Direction) =>
    invoke<boolean>("queue_add_project", { root, direction }),
  queueConfigure: (destination: string | null, limit: number | null) =>
    invoke<QueueSnapshot>("queue_configure", { destination, limit }),
  queueStart: () => invoke<QueueSnapshot>("queue_start"),
  queuePause: () => invoke<QueueSnapshot>("queue_pause"),
  queueTaskAction: (index: number, action: "retry" | "remove") =>
    invoke<QueueSnapshot>("queue_task_action", { index, action }),

  getAiPresets: () => invoke<ProviderPreset[]>("get_ai_presets"),
  getAiConfig: () => invoke<AiConfigSnapshot>("get_ai_config"),
  saveAiConfig: (config: AiConfig) => invoke<void>("save_ai_config", { config }),
  saveProviderKey: (providerId: string, key: string) =>
    invoke<void>("save_provider_key", { providerId, key }),
  deleteProviderKey: (providerId: string) => invoke<void>("delete_provider_key", { providerId }),
  savePaddleKey: (token: string) => invoke<void>("save_paddle_key", { token }),
  saveCustomOcrKey: (key: string) => invoke<void>("save_custom_ocr_key", { key }),
  testAiProvider: (provider: ProviderConfig) =>
    invoke<ConnectionCheck>("test_ai_provider", { provider }),
  aiProofreadPage: (root: string, page: number, reasons: string[], useVision: boolean) =>
    invoke<PageProofreadResponse>("ai_proofread_page", { root, page, reasons, useVision }),
  startBookAiProofread: (
    root: string,
    scope: "all" | "suspect" | "range",
    pageRange: string | null,
    useVision: boolean,
  ) =>
    invoke<number>("start_book_ai_proofread", {
      root,
      scope,
      pageRange,
      useVision,
    }),
  pauseBookAiProofread: (root: string) => invoke<void>("pause_book_ai_proofread", { root }),
  savePageAiSuggestions: (root: string, page: number, suggestions: Suggestion[]) =>
    invoke<ReviewState>("save_page_ai_suggestions", { root, page, suggestions }),
  applyAiSuggestionsBatch: (root: string, items: [number, Suggestion][]) =>
    invoke<[number, number, ReviewState]>("apply_ai_suggestions_batch", { root, items }),
  aiSuggestStructure: (root: string) =>
    invoke<StructureSuggestion[]>("ai_suggest_structure", { root }),
};
