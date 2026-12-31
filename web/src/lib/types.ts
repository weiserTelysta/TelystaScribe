export type BookProfile =
  | "historical"
  | "academic_monograph"
  | "classical_poetry"
  | "classical_vertical"
  | "literary_fiction"
  | "bilingual_edition"
  | "modern_prose";
export type Boundary = "Auto" | "Join" | "Separate";
export type Direction = "Horizontal" | "Vertical" | "Both";
export type Protocol = "open_ai_compatible" | "anthropic" | "gemini";

export type BlockRoleOverride =
  | "auto"
  | "heading1"
  | "heading2"
  | "heading3"
  | "paragraph"
  | "quote"
  | "verse"
  | "note"
  | "caption"
  | "ignore";

export interface ProjectSummary {
  root: string;
  title: string;
  author: string;
  source_kind: "ocr" | "standalone" | string;
  total_pages: number;
  completed_pages: number;
  reviewed_pages: number;
  vertical: boolean;
  profile: BookProfile;
  has_cover: boolean;
  has_ocr_history: boolean;
  modified_epoch: number;
}

export interface Typography {
  font_preset: "songti" | "kaiti" | "fangsong" | "heiti" | string;
  line_height: number;
  indent_em: number;
  vertical_tcy: boolean;
}

export interface BookMeta {
  title: string;
  subtitle: string;
  author: string;
  translator: string;
  publisher: string;
  language: string;
  description: string;
  cover: string | null;
  profile: BookProfile;
  writing_mode: Direction;
  typography: Typography;
}

export type SuggestionCategory = "ocr_error" | "structure" | "formatting" | "uncertain";

export type SuggestionConfidence = "high" | "medium" | "low";

export interface Suggestion {
  anchor?: { first: string; second: string; revision: string; next_revision?: string } | null;
  original: string;
  replacement: string;
  reason: string;
  category?: SuggestionCategory;
  confidence?: SuggestionConfidence;
}

export interface Finding {
  page: number;
  reasons: string[];
  suggestions: Suggestion[];
}

export interface ReviewState {
  reviewed_pages: number[];
  findings: Finding[];
  warning: string | null;
  ai_suggestions: Record<string, Suggestion[]>;
}

export interface ViewState {
  page: number;
  vertical: boolean;
}

export interface ProjectDetail {
  ocr_selection?: { key: string; model: string } | null;
  root: string;
  title: string;
  source: string;
  source_kind: "ocr" | "standalone" | string;
  page_count: number;
  pages: number[];
  completed_pages: number;
  has_ocr_history: boolean;
  view: ViewState;
  meta: BookMeta;
  review_state: ReviewState;
}

export interface ChunkStatus {
  index: number;
  start_page: number;
  end_page: number;
  page_count: number;
  completed_pages: number;
  state: "completed" | "downloaded" | "submitted" | "unconfirmed" | "split" | "pending" | string;
  job_id: string | null;
}

export type TextAlign = "left" | "center" | "right";

export interface BlockSummary {
  key: string;
  page: number;
  block_index: number;
  kind: string;
  in_notes: boolean;
  join: boolean;
  text: string;
  preview: string;
}

export interface PagePayload {
  regions?: { text: string; bounds: [number, number, number, number]; kind: string }[];
  page: number;
  text: string | null;
  original_ocr: string | null;
  is_edited: boolean;
  boundary: Boundary;
  auto_join: boolean | null;
  has_adjacent_previous: boolean;
  previous_tail: string;
  is_reviewed: boolean;
  blocks: BlockSummary[];
}

export interface BlockOverride {
  toc_rank?: number;
  toc_level?: number;
  role?: BlockRoleOverride | null;
  align?: TextAlign | null;
  no_indent?: boolean;
  page_break_before?: boolean;
  split_chapter_before: boolean;
  merge_with_previous_chapter: boolean;
  custom_title?: string | null;
}

export interface StandaloneChapter {
  id: string;
  title: string;
  level: number;
  markdown: string;
}

export interface StructureConfig {
  block_overrides: Record<string, BlockOverride>;
  standalone_chapters: StandaloneChapter[];
}

export interface ChapterSummary {
  index: number;
  id: string;
  title: string;
  level: number;
  start_page: number | null;
  end_page: number | null;
  block_count: number;
}

export interface BookStudioState {
  meta: BookMeta;
  structure: StructureConfig;
  theme_css: string;
  cover_data_url: string | null;
  toc: ChapterSummary[];
  blocks: BlockSummary[];
}

export interface PreflightIssue {
  severity: "error" | "warning" | "info" | string;
  category: string;
  message: string;
  chapter_index: number | null;
  page: number | null;
  block_key: string | null;
}

export interface PreflightReport {
  chapters: number;
  pages: number;
  issues: PreflightIssue[];
}

export interface CompiledPreview {
  chapter_index: number;
  title: string;
  level: number;
  css: string;
  body_html: string;
  toc: ChapterSummary[];
}

export interface SearchMatch {
  page: number;
  chapter_title: string | null;
  count: number;
  snippet: string;
}

export interface PublishOutput {
  directory: string;
  review_pages: number[];
  reasons: string[];
  warning: boolean;
}

export type TaskStatus = "Waiting" | { Failed: string } | { Published: PublishOutput };

export interface QueueTask {
  root: string;
  title: string;
  total: number;
  done: number;
  direction: Direction;
  status: TaskStatus;
}

export interface QueueSnapshot {
  available: boolean;
  running: boolean;
  processing: boolean;
  active_index: number | null;
  active_detail: string;
  destination: string;
  limit: number;
  tasks: QueueTask[];
}

export interface ProviderPreset {
  id: string;
  name: string;
  protocol: Protocol;
  default_base_url: string;
  suggested_models: string[];
  requires_key: boolean;
  default_env_var: string | null;
}

export interface ProviderConfig {
  id: string;
  name: string;
  preset_id: string;
  protocol: Protocol;
  base_url: string;
  default_model: string;
  api_key_env: string | null;
  requires_key: boolean;
}

export interface ProviderWithStatus {
  config: ProviderConfig;
  key_source: "keyring" | "env" | "none" | string;
}

export interface RoleTarget {
  provider_id: string;
  model: string;
}

export interface RoleBindings {
  proofread: RoleTarget | null;
  structure: RoleTarget | null;
  vision: RoleTarget | null;
}

export type OcrEngineKind = "paddle_ocr" | "ai_vision" | "custom_http";

export interface OcrConfig {
  engine: OcrEngineKind;
  paddle_url: string;
  paddle_model: string;
  vision_provider_id: string | null;
  vision_model: string | null;
  custom_url: string;
  custom_model: string;
  custom_auth_header: string;
}

export interface AiConfig {
  providers: ProviderConfig[];
  roles: RoleBindings;
  ocr: OcrConfig;
}

export interface AiConfigSnapshot {
  providers: ProviderWithStatus[];
  roles: RoleBindings;
  ocr: OcrConfig;
  paddle_saved: boolean;
  custom_ocr_saved: boolean;
}

export interface AiProofreadProgressEvent {
  root: string;
  done: number;
  total: number;
  current_page: number;
  suggestions_found: number;
  message: string;
  finished: boolean;
  error: string | null;
}

export interface PageProofreadResponse {
  suggestions: Suggestion[];
  used_vision: boolean;
  vision_request: string | null;
  review_state: ReviewState;
}

export interface ConnectionCheck {
  ok: boolean;
  latency_ms: number;
  message: string;
  models: string[];
}

export interface StructureSuggestion {
  block_key: string;
  role: BlockRoleOverride;
  align?: TextAlign | null;
  no_indent?: boolean;
  page_break_before?: boolean;
  split_chapter_before: boolean;
  reason: string;
}

export interface OcrProgressEvent {
  root: string;
  done: number;
  total: number;
  message: string;
  finished: boolean;
  error: string | null;
}

export interface OcrPlugin {
  id: string;
  version: string;
  enabled: boolean;
  name: string;
  models: string[];
  regions: boolean;
}
export interface Registry {
  local_only?: boolean;
  preferred: string | null;
  plugins: OcrPlugin[];
}
export interface Change {
  id: string;
  label: string;
  pages: [number, string, string][];
}
