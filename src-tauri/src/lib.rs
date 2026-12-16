use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};
use telysta_scribe::{
    ai::{
        self, AiConfig, ConnectionCheck, OcrEngineKind, ProviderConfig, ProviderPreset, RoleTarget,
        StructureSuggestion,
    },
    book::{
        self, BlockSummary, BookMeta, ChapterSummary, CompiledPreview, PreflightReport,
        ReviewState, StandaloneChapter, StructureConfig,
    },
    epub, paddle, pdf,
    production::{self, Direction, Output},
    project::{self, ChunkStatus, Progress, Project, ProjectSummary, SearchMatch, ViewState},
    queue::{self, Plan, Queue, Status, Task},
    reading::{self, Boundary},
    review::{self, Finding, Suggestion},
    scheduler,
};

struct PdfSlot {
    pending: Option<(PathBuf, u32, u64, std::sync::mpsc::Sender<Result<String, String>>)>,
    latest_seq: u64,
}

/// Dedicated single-thread PDF preview renderer using a latest-request-wins slot
/// so rapid page flipping never spawns unbounded OS threads or piles up PDFium locks.
struct PdfRenderWorker {
    slot: Arc<(Mutex<PdfSlot>, Condvar)>,
}

impl PdfRenderWorker {
    fn new() -> Self {
        let slot = Arc::new((
            Mutex::new(PdfSlot {
                pending: None,
                latest_seq: 0,
            }),
            Condvar::new(),
        ));
        let worker_slot = slot.clone();
        std::thread::spawn(move || {
            let mut renderer = pdf::CachedRenderer::default();
            loop {
                let task = {
                    let (lock, cv) = &*worker_slot;
                    let mut guard = lock.lock().unwrap();
                    while guard.pending.is_none() {
                        guard = cv.wait(guard).unwrap();
                    }
                    guard.pending.take().unwrap()
                };
                let (source, page, _seq, tx) = task;
                let result = renderer.render(&source, page).map(|rendered| {
                    let png =
                        ai::encode_rgba_png(rendered.width, rendered.height, &rendered.rgba, 1400);
                    format!("data:image/png;base64,{}", ai::base64_encode(&png))
                });
                let _ = tx.send(result);
            }
        });
        Self { slot }
    }

    fn render(&self, source: PathBuf, page: u32) -> Result<String, String> {
        let (tx, rx) = std::sync::mpsc::channel();
        {
            let (lock, cv) = &*self.slot;
            let mut guard = lock.lock().unwrap();
            guard.latest_seq = guard.latest_seq.wrapping_add(1);
            let seq = guard.latest_seq;
            if let Some((_, _, _, prev_tx)) = guard.pending.replace((source, page, seq, tx)) {
                let _ = prev_tx.send(Err("SUPERSEDED".into()));
            }
            cv.notify_one();
        }
        rx.recv().map_err(|_| "原页渲染线程已退出。".to_owned())?
    }
}

struct ActiveWorker {
    index: usize,
    pause: Arc<AtomicBool>,
    detail: String,
}

async fn blocking<T, F>(f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| format!("后台任务执行失败：{e}"))?
}

struct OcrRunControl {
    pause: Arc<AtomicBool>,
    abort: Arc<AtomicBool>,
}

struct AppState {
    data_dir: PathBuf,
    queue: Mutex<Option<Queue>>,
    queue_worker: Mutex<Option<ActiveWorker>>,
    project_ocr_pauses: Mutex<HashMap<PathBuf, OcrRunControl>>,
    ai_proofread_pauses: Mutex<HashMap<PathBuf, Arc<AtomicBool>>>,
    pdf_worker: Arc<PdfRenderWorker>,
}

impl AppState {
    fn new() -> Result<Self, String> {
        let data_dir = project::default_data_dir()?;
        fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
        let queue = Queue::open(&data_dir).ok();
        Ok(Self {
            data_dir,
            queue: Mutex::new(queue),
            queue_worker: Mutex::new(None),
            project_ocr_pauses: Mutex::new(HashMap::new()),
            ai_proofread_pauses: Mutex::new(HashMap::new()),
            pdf_worker: Arc::new(PdfRenderWorker::new()),
        })
    }
}

#[derive(Serialize)]
struct ProjectDetail {
    root: String,
    title: String,
    source: String,
    source_kind: String,
    page_count: u32,
    pages: Vec<u32>,
    completed_pages: u32,
    has_ocr_history: bool,
    view: ViewState,
    meta: BookMeta,
    review_state: ReviewState,
}

#[derive(Serialize)]
struct PagePayload {
    page: u32,
    text: Option<String>,
    original_ocr: Option<String>,
    is_edited: bool,
    boundary: Boundary,
    auto_join: Option<bool>,
    has_adjacent_previous: bool,
    previous_tail: String,
    is_reviewed: bool,
    blocks: Vec<BlockSummary>,
}

#[derive(Serialize)]
struct BookStudioState {
    meta: BookMeta,
    structure: StructureConfig,
    theme_css: String,
    cover_data_url: Option<String>,
    toc: Vec<ChapterSummary>,
    blocks: Vec<BlockSummary>,
}

#[derive(Clone, Serialize)]
struct QueueSnapshot {
    available: bool,
    running: bool,
    processing: bool,
    active_index: Option<usize>,
    active_detail: String,
    destination: String,
    limit: usize,
    tasks: Vec<Task>,
}

#[derive(Serialize)]
struct ProviderWithStatus {
    config: ProviderConfig,
    key_source: String,
}

#[derive(Serialize)]
struct AiConfigSnapshot {
    providers: Vec<ProviderWithStatus>,
    roles: ai::RoleBindings,
    ocr: ai::OcrConfig,
    paddle_saved: bool,
    custom_ocr_saved: bool,
}

#[derive(Clone, Serialize)]
struct AiProofreadProgressEvent {
    root: String,
    done: usize,
    total: usize,
    current_page: u32,
    suggestions_found: usize,
    message: String,
    finished: bool,
    error: Option<String>,
}

#[derive(Clone, Serialize)]
struct OcrProgressEvent {
    root: String,
    done: u32,
    total: u32,
    message: String,
    finished: bool,
    error: Option<String>,
}

#[derive(Clone, Serialize)]
struct QueueEvent {
    message: String,
    error: bool,
}

fn project_detail(book: &Project) -> ProjectDetail {
    ProjectDetail {
        root: book.root.to_string_lossy().into_owned(),
        title: book.title.clone(),
        source: book.source.to_string_lossy().into_owned(),
        source_kind: book.source_kind.clone(),
        page_count: book.page_count,
        pages: book.pages.clone(),
        completed_pages: if book.is_standalone() {
            book.structure_config().standalone_chapters.len().max(1) as u32
        } else {
            book.completed_pages()
        },
        has_ocr_history: book.has_ocr_history(),
        view: book.view_state(),
        meta: book.book_meta(),
        review_state: book.review_state(),
    }
}

fn summarize_blocks(book: &Project) -> Result<(Vec<ChapterSummary>, Vec<BlockSummary>), String> {
    let pages = book.studio_pages()?;
    let meta = book.book_meta();
    let structure = book.structure_config();
    let sections = reading::sections_with_options(
        &pages,
        &meta.title,
        meta.profile,
        Some(&structure.block_overrides),
    )?;
    let mut toc = Vec::new();
    let mut blocks = Vec::new();
    for (index, section) in sections.iter().enumerate() {
        toc.push(ChapterSummary {
            index,
            id: format!("c{index:05}"),
            title: section.title.clone(),
            level: section.level,
            start_page: section.blocks.first().map(|b| b.page.number),
            end_page: section.blocks.last().map(|b| b.page.number),
            block_count: section.blocks.len(),
        });
        for block in &section.blocks {
            let kind = match &block.kind {
                reading::Kind::Heading(1) => "heading1",
                reading::Kind::Heading(2) => "heading2",
                reading::Kind::Heading(_) => "heading3",
                reading::Kind::PoemTitle => "poem_title",
                reading::Kind::Verse(_) => "verse",
                reading::Kind::NoteHeading => "note_heading",
                reading::Kind::Quote => "quote",
                reading::Kind::Caption => "caption",
                reading::Kind::Ignored => "ignore",
                reading::Kind::Structure => "structure",
                reading::Kind::Text if block.in_notes => "note",
                reading::Kind::Text => "paragraph",
            };
            blocks.push(BlockSummary {
                key: reading::block_key(block.page.number, block.block_index),
                page: block.page.number,
                block_index: block.block_index,
                kind: kind.into(),
                in_notes: block.in_notes,
                join: block.join,
                text: block.text.to_owned(),
                preview: block.text.replace('\n', " ").chars().take(72).collect(),
            });
        }
    }
    Ok((toc, blocks))
}

#[tauri::command]
async fn list_library(state: State<'_, AppState>) -> Result<Vec<ProjectSummary>, String> {
    let dir = state.data_dir.clone();
    blocking(move || Ok(project::list_projects(&dir))).await
}

#[tauri::command]
async fn get_pdf_page_count(path: String) -> Result<u32, String> {
    blocking(move || pdf::page_count(Path::new(&path))).await
}

#[tauri::command]
async fn open_project(root: String, state: State<'_, AppState>) -> Result<ProjectDetail, String> {
    let data_dir = state.data_dir.clone();
    blocking(move || {
        let book = Project::open(Path::new(&root))?;
        if let Ok(bytes) = serde_json::to_vec(&book.root) {
            let _ = project::write_atomic(&data_dir.join("last-project.json"), &bytes, true);
        }
        Ok(project_detail(&book))
    })
    .await
}

#[tauri::command]
fn get_last_project(state: State<'_, AppState>) -> Option<String> {
    let bytes = fs::read(state.data_dir.join("last-project.json")).ok()?;
    let path: PathBuf = serde_json::from_slice(&bytes).ok()?;
    if path.join("project.json").is_file() {
        Some(path.to_string_lossy().into_owned())
    } else {
        None
    }
}

#[tauri::command]
async fn create_ocr_project(
    source_path: String,
    title: String,
    page_range: String,
    profile: reading::BookProfile,
    state: State<'_, AppState>,
) -> Result<ProjectDetail, String> {
    let dir = state.data_dir.join("projects");
    blocking(move || {
        let source = Path::new(&source_path);
        let count = pdf::page_count(source)?;
        let pages = project::page_ranges(&page_range, count)?;
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let folder = tempfile::Builder::new()
            .prefix("book-")
            .tempdir_in(&dir)
            .map_err(|e| e.to_string())?;
        let book = Project::create(folder.path(), source, count, pages, title.clone())?;
        let mut meta = book.book_meta();
        meta.apply_profile_defaults(profile);
        meta.title = title.trim().to_owned();
        book.save_book_meta(&meta)?;
        let mut view = book.view_state();
        view.vertical = meta.writing_mode == Direction::Vertical;
        let _ = book.save_view_state(&view);
        let _ = folder.keep();
        Ok(project_detail(&book))
    })
    .await
}

#[tauri::command]
async fn create_standalone_markdown_project(
    markdown_path: String,
    title: Option<String>,
    state: State<'_, AppState>,
) -> Result<ProjectDetail, String> {
    let dir = state.data_dir.join("projects");
    blocking(move || {
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let folder = tempfile::Builder::new()
            .prefix("book-")
            .tempdir_in(&dir)
            .map_err(|e| e.to_string())?;
        let book = book::import_markdown_file(folder.path(), Path::new(&markdown_path), title)?;
        let _ = folder.keep();
        Ok(project_detail(&book))
    })
    .await
}

#[tauri::command]
async fn create_blank_epub_project(
    title: String,
    author: String,
    profile: reading::BookProfile,
    state: State<'_, AppState>,
) -> Result<ProjectDetail, String> {
    let dir = state.data_dir.join("projects");
    blocking(move || {
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let folder = tempfile::Builder::new()
            .prefix("book-")
            .tempdir_in(&dir)
            .map_err(|e| e.to_string())?;
        let book = book::import_markdown_text(
            folder.path(),
            title.trim(),
            "# 第一章\n\n在此输入正文内容。",
            None,
        )?;
        let mut meta = book.book_meta();
        meta.apply_profile_defaults(profile);
        meta.author = author.trim().to_owned();
        book.save_book_meta(&meta)?;
        let mut view = book.view_state();
        view.vertical = meta.writing_mode == Direction::Vertical;
        let _ = book.save_view_state(&view);
        let _ = folder.keep();
        Ok(project_detail(&book))
    })
    .await
}

#[tauri::command]
async fn import_epub_project(
    epub_path: String,
    state: State<'_, AppState>,
) -> Result<ProjectDetail, String> {
    let dir = state.data_dir.join("projects");
    blocking(move || {
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let folder = tempfile::Builder::new()
            .prefix("book-")
            .tempdir_in(&dir)
            .map_err(|e| e.to_string())?;
        let book = book::import_epub_file(folder.path(), Path::new(&epub_path))?;
        let _ = folder.keep();
        Ok(project_detail(&book))
    })
    .await
}

#[tauri::command]
fn delete_project(root: String, state: State<'_, AppState>) -> Result<(), String> {
    let target = Path::new(&root)
        .canonicalize()
        .map_err(|_| "找不到该项目目录。".to_owned())?;
    let projects_root = state
        .data_dir
        .join("projects")
        .canonicalize()
        .map_err(|_| "找不到本地书库目录。".to_owned())?;
    if target.parent() != Some(projects_root.as_path()) || !target.is_dir() {
        return Err("为保证安全，仅允许删除位于本地书库目录中的项目。".into());
    }
    if state.project_ocr_pauses.lock().unwrap().contains_key(&target) {
        return Err("该项目正在执行 OCR 识别，请先点击「暂停识别」再删除。".into());
    }
    if state.ai_proofread_pauses.lock().unwrap().contains_key(&target) {
        return Err("该项目正在执行 AI 校勘，请先停止校勘再删除。".into());
    }
    if let Ok(mut q_guard) = state.queue.lock()
        && let Some(q) = q_guard.as_mut()
    {
        let _ = q.update(|plan| {
            plan.tasks.retain(|t| t.root != target);
        });
    }
    let last_file = state.data_dir.join("last-project");
    if let Ok(raw) = fs::read_to_string(&last_file)
        && Path::new(raw.trim())
            .canonicalize()
            .ok()
            .as_deref()
            == Some(target.as_path())
    {
        let _ = fs::remove_file(&last_file);
    }
    fs::remove_dir_all(&target).map_err(|e| format!("删除项目目录失败：{e}"))
}

#[tauri::command]
async fn get_chunk_statuses(root: String) -> Result<Vec<ChunkStatus>, String> {
    blocking(move || Ok(Project::open(Path::new(&root))?.chunk_statuses())).await
}

#[tauri::command]
fn reset_ocr_chunk(root: String, chunk_index: usize) -> Result<Vec<ChunkStatus>, String> {
    let book = Project::open(Path::new(&root))?;
    book.reset_chunk(chunk_index)?;
    Ok(book.chunk_statuses())
}

#[tauri::command]
fn reset_all_unfinished_chunks(root: String) -> Result<Vec<ChunkStatus>, String> {
    let book = Project::open(Path::new(&root))?;
    let statuses = book.chunk_statuses();
    for c in statuses {
        if c.state != "completed" && c.state != "pending" {
            book.reset_chunk(c.index)?;
        }
    }
    Ok(book.chunk_statuses())
}

#[tauri::command]
fn import_ocr_job_dir(root: String, job_json_path: String) -> Result<ProjectDetail, String> {
    let book = Project::open(Path::new(&root))?;
    let path = Path::new(&job_json_path);
    let dir = if path.is_file() {
        path.parent().ok_or("找不到任务目录。")?
    } else {
        path
    };
    book.import_result(dir)?;
    Ok(project_detail(&book))
}

#[tauri::command]
fn start_project_ocr(
    root: String,
    limit: Option<usize>,
    engine_override: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let book = Project::open(Path::new(&root))?;
    let canonical = book.root.clone();
    let pause = Arc::new(AtomicBool::new(false));
    let abort = Arc::new(AtomicBool::new(false));
    {
        let mut map = state.project_ocr_pauses.lock().unwrap();
        if map.contains_key(&canonical) {
            return Err("该项目已在识别中。".into());
        }
        map.insert(
            canonical.clone(),
            OcrRunControl {
                pause: pause.clone(),
                abort: abort.clone(),
            },
        );
    }
    let ai_cfg = ai::load_config(&state.data_dir);
    let engine = match engine_override.as_deref() {
        Some("ai_vision") => OcrEngineKind::AiVision,
        Some("custom_http") => OcrEngineKind::CustomHttp,
        Some("paddle_ocr") => OcrEngineKind::PaddleOcr,
        _ => ai_cfg.ocr.engine.clone(),
    };

    if matches!(engine, OcrEngineKind::AiVision) {
        let (provider, model) = resolve_vision_ocr_target(&ai_cfg).inspect_err(|_| {
            state.project_ocr_pauses.lock().unwrap().remove(&canonical);
        })?;
        let root_str = canonical.to_string_lossy().into_owned();
        let app_clone = app.clone();
        std::thread::spawn(move || {
            let total = book.pages.len() as u32;
            let result = book.run_vision_ocr(&provider, &model, &pause, |progress: Progress| {
                if abort.load(Ordering::Acquire) {
                    return;
                }
                let _ = app_clone.emit(
                    "ocr-progress",
                    OcrProgressEvent {
                        root: root_str.clone(),
                        done: progress.done,
                        total: progress.total,
                        message: progress.message,
                        finished: false,
                        error: None,
                    },
                );
            });
            if abort.load(Ordering::Acquire) {
                return;
            }
            if let Some(st) = app_clone.try_state::<AppState>() {
                st.project_ocr_pauses.lock().unwrap().remove(&canonical);
            }
            let (msg, err) = match result {
                Ok(scheduler::Outcome::Complete) => ("AI 视觉 OCR 识别已完成".into(), None),
                Ok(scheduler::Outcome::Paused) => ("AI 视觉 OCR 已暂停并保存已完成页".into(), None),
                Err(e) => ("AI 视觉 OCR 识别中断".into(), Some(e)),
            };
            let _ = app_clone.emit(
                "ocr-progress",
                OcrProgressEvent {
                    root: root_str,
                    done: book.completed_pages(),
                    total,
                    message: msg,
                    finished: true,
                    error: err,
                },
            );
        });
        return Ok(());
    }

    if matches!(engine, OcrEngineKind::CustomHttp) {
        if ai_cfg.ocr.custom_url.trim().is_empty() {
            state.project_ocr_pauses.lock().unwrap().remove(&canonical);
            return Err("请先在「设置 → OCR 接口」中填写自定义 HTTP OCR 的 Endpoint URL。".into());
        }
        let ocr_cfg = ai_cfg.ocr.clone();
        let root_str = canonical.to_string_lossy().into_owned();
        let app_clone = app.clone();
        std::thread::spawn(move || {
            let total = book.pages.len() as u32;
            let result = book.run_custom_http_ocr(&ocr_cfg, &pause, |progress: Progress| {
                if abort.load(Ordering::Acquire) {
                    return;
                }
                let _ = app_clone.emit(
                    "ocr-progress",
                    OcrProgressEvent {
                        root: root_str.clone(),
                        done: progress.done,
                        total: progress.total,
                        message: progress.message,
                        finished: false,
                        error: None,
                    },
                );
            });
            if abort.load(Ordering::Acquire) {
                return;
            }
            if let Some(st) = app_clone.try_state::<AppState>() {
                st.project_ocr_pauses.lock().unwrap().remove(&canonical);
            }
            let (msg, err) = match result {
                Ok(scheduler::Outcome::Complete) => ("自定义 OCR 识别已完成".into(), None),
                Ok(scheduler::Outcome::Paused) => ("自定义 OCR 已暂停并保存已完成页".into(), None),
                Err(e) => ("自定义 OCR 识别中断".into(), Some(e)),
            };
            let _ = app_clone.emit(
                "ocr-progress",
                OcrProgressEvent {
                    root: root_str,
                    done: book.completed_pages(),
                    total,
                    message: msg,
                    finished: true,
                    error: err,
                },
            );
        });
        return Ok(());
    }

    let endpoint = paddle::Endpoint {
        jobs_url: ai_cfg.ocr.paddle_url.clone(),
        model: ai_cfg.ocr.paddle_model.clone(),
    }
    .normalized();
    let is_local_paddle = endpoint.jobs_url.starts_with("http://127.0.0.1")
        || endpoint.jobs_url.starts_with("http://localhost")
        || endpoint.jobs_url.starts_with("http://[::1]");
    let token = ai::read_paddle_key().ok();
    if token.is_none() && !is_local_paddle && !book.has_ocr_history() {
        state.project_ocr_pauses.lock().unwrap().remove(&canonical);
        return Err("请先在「设置 → OCR 接口」中保存 OCR Access Token，或切换到 AI 视觉 OCR / 自定义 HTTP OCR。".into());
    }
    let limit = limit.unwrap_or(scheduler::DEFAULT_LIMIT).clamp(1, scheduler::MAX_LIMIT);
    let root_str = canonical.to_string_lossy().into_owned();
    let app_clone = app.clone();
    std::thread::spawn(move || {
        let total = book.pages.len() as u32;
        let result = book.run_ocr_with_endpoint(
            token.as_deref(),
            &endpoint,
            limit,
            &pause,
            |progress: Progress| {
                if abort.load(Ordering::Acquire) {
                    return;
                }
                let _ = app_clone.emit(
                    "ocr-progress",
                    OcrProgressEvent {
                        root: root_str.clone(),
                        done: progress.done,
                        total: progress.total,
                        message: progress.message,
                        finished: false,
                        error: None,
                    },
                );
            },
        );
        if abort.load(Ordering::Acquire) {
            return;
        }
        if let Some(st) = app_clone.try_state::<AppState>() {
            st.project_ocr_pauses.lock().unwrap().remove(&canonical);
        }
        let (msg, err) = match result {
            Ok(scheduler::Outcome::Complete) => ("OCR 识别已完成".into(), None),
            Ok(scheduler::Outcome::Paused) => ("OCR 已暂停并保存已完成批次".into(), None),
            Err(e) => ("OCR 识别中断".into(), Some(e)),
        };
        let _ = app_clone.emit(
            "ocr-progress",
            OcrProgressEvent {
                root: root_str,
                done: book.completed_pages(),
                total,
                message: msg,
                finished: true,
                error: err,
            },
        );
    });
    Ok(())
}

fn resolve_vision_ocr_target(cfg: &AiConfig) -> Result<(ProviderConfig, String), String> {
    let provider_id = cfg
        .ocr
        .vision_provider_id
        .as_deref()
        .filter(|s| !s.is_empty())
        .or_else(|| cfg.roles.vision.as_ref().map(|r| r.provider_id.as_str()))
        .ok_or("请先在「设置 → OCR 引擎」中为 AI 多模态视觉 OCR 选择服务商与模型。")?;
    let provider = cfg
        .providers
        .iter()
        .find(|p| p.id == provider_id)
        .cloned()
        .ok_or("找不到选定的 AI 视觉 OCR 服务商配置。")?;
    let model = cfg
        .ocr
        .vision_model
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| cfg.roles.vision.as_ref().map(|r| r.model.as_str()))
        .unwrap_or(&provider.default_model)
        .trim()
        .to_owned();
    if model.is_empty() {
        return Err("请先为 AI 视觉 OCR 指定多模态模型名称。".into());
    }
    Ok((provider, model))
}

#[tauri::command]
fn pause_project_ocr(root: String, app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let canonical = Path::new(&root)
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from(&root));
    if let Some(ctrl) = state.project_ocr_pauses.lock().unwrap().get(&canonical) {
        ctrl.pause.store(true, Ordering::Release);
        if let Ok(book) = Project::open(&canonical) {
            let _ = app.emit(
                "ocr-progress",
                OcrProgressEvent {
                    root: canonical.to_string_lossy().into_owned(),
                    done: book.completed_pages(),
                    total: book.pages.len() as u32,
                    message: "正在暂停识别（云端回执已保留，下次可续接）…".into(),
                    finished: false,
                    error: None,
                },
            );
        }
    }
    Ok(())
}

/// Hard-aborts an active OCR run immediately (releases UI/state lock at once, suppresses
/// further events from any in-flight HTTP socket, and clears unfinished chunk receipts
/// while preserving all already-saved pages).
#[tauri::command]
fn abort_project_ocr(
    root: String,
    reset_unfinished: bool,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let canonical = Path::new(&root)
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from(&root));
    if let Some(ctrl) = state.project_ocr_pauses.lock().unwrap().remove(&canonical) {
        ctrl.abort.store(true, Ordering::Release);
        ctrl.pause.store(true, Ordering::Release);
    }
    let book = Project::open(&canonical)?;
    let done = book.completed_pages();
    let total = book.pages.len() as u32;
    let root_str = canonical.to_string_lossy().into_owned();
    let _ = app.emit(
        "ocr-progress",
        OcrProgressEvent {
            root: root_str,
            done,
            total,
            message: if reset_unfinished {
                "已彻底终止识别并清理未完成批次（已保存页均保留）".into()
            } else {
                "已彻底终止本次识别（已保存页均保留）".into()
            },
            finished: true,
            error: None,
        },
    );
    if reset_unfinished {
        // Attempt reset cleanly once any detached worker releases ocr.lock
        std::thread::spawn(move || {
            for _ in 0..20 {
                if let Ok(b) = Project::open(&canonical) {
                    let mut all_ok = true;
                    for c in b.chunk_statuses() {
                        if c.state != "completed" && c.state != "pending" {
                            if b.reset_chunk(c.index).is_err() {
                                all_ok = false;
                            }
                        }
                    }
                    if all_ok {
                        break;
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
        });
    }
    Ok(())
}

#[tauri::command]
fn re_ocr_single_page(
    root: String,
    page: u32,
    engine_override: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let book = Project::open(Path::new(&root))?;
    let ai_cfg = ai::load_config(&state.data_dir);
    let engine = match engine_override.as_deref() {
        Some("ai_vision") => OcrEngineKind::AiVision,
        Some("custom_http") => OcrEngineKind::CustomHttp,
        Some("paddle_ocr") => OcrEngineKind::PaddleOcr,
        _ => ai_cfg.ocr.engine.clone(),
    };
    let root_str = book.root.to_string_lossy().into_owned();
    if matches!(engine, OcrEngineKind::AiVision) {
        let (provider, model) = resolve_vision_ocr_target(&ai_cfg)?;
        std::thread::spawn(move || {
            let total = book.pages.len() as u32;
            let result = book.re_ocr_page_with_vision(page, &provider, &model, |progress| {
                let _ = app.emit(
                    "ocr-progress",
                    OcrProgressEvent {
                        root: root_str.clone(),
                        done: progress.done,
                        total: progress.total,
                        message: progress.message,
                        finished: false,
                        error: None,
                    },
                );
            });
            let (msg, err) = match result {
                Ok(()) => (format!("原第 {page} 页 AI 视觉重识完成"), None),
                Err(e) => (format!("原第 {page} 页 AI 视觉重识失败"), Some(e)),
            };
            let _ = app.emit(
                "ocr-progress",
                OcrProgressEvent {
                    root: root_str,
                    done: book.completed_pages(),
                    total,
                    message: msg,
                    finished: true,
                    error: err,
                },
            );
        });
        return Ok(());
    }
    if matches!(engine, OcrEngineKind::CustomHttp) {
        let ocr_cfg = ai_cfg.ocr.clone();
        std::thread::spawn(move || {
            let total = book.pages.len() as u32;
            let result = book.re_ocr_page_with_custom_http(page, &ocr_cfg, |progress| {
                let _ = app.emit(
                    "ocr-progress",
                    OcrProgressEvent {
                        root: root_str.clone(),
                        done: progress.done,
                        total: progress.total,
                        message: progress.message,
                        finished: false,
                        error: None,
                    },
                );
            });
            let (msg, err) = match result {
                Ok(()) => (format!("原第 {page} 页自定义 OCR 重识完成"), None),
                Err(e) => (format!("原第 {page} 页自定义 OCR 重识失败"), Some(e)),
            };
            let _ = app.emit(
                "ocr-progress",
                OcrProgressEvent {
                    root: root_str,
                    done: book.completed_pages(),
                    total,
                    message: msg,
                    finished: true,
                    error: err,
                },
            );
        });
        return Ok(());
    }
    let endpoint = paddle::Endpoint {
        jobs_url: ai_cfg.ocr.paddle_url.clone(),
        model: ai_cfg.ocr.paddle_model.clone(),
    }
    .normalized();
    let is_local = endpoint.jobs_url.starts_with("http://127.0.0.1")
        || endpoint.jobs_url.starts_with("http://localhost")
        || endpoint.jobs_url.starts_with("http://[::1]");
    let token = ai::read_paddle_key().ok();
    if token.is_none() && !is_local {
        return Err("请先在「设置 → OCR 接口」中保存 OCR Access Token。".into());
    }
    std::thread::spawn(move || {
        let total = book.pages.len() as u32;
        let result = book.re_ocr_page_with_endpoint(page, token.as_deref(), &endpoint, |progress| {
            let _ = app.emit(
                "ocr-progress",
                OcrProgressEvent {
                    root: root_str.clone(),
                    done: progress.done,
                    total: progress.total,
                    message: progress.message,
                    finished: false,
                    error: None,
                },
            );
        });
        let (msg, err) = match result {
            Ok(()) => (format!("原第 {page} 页重识完成"), None),
            Err(e) => (format!("原第 {page} 页重识失败"), Some(e)),
        };
        let _ = app.emit(
            "ocr-progress",
            OcrProgressEvent {
                root: root_str,
                done: book.completed_pages(),
                total,
                message: msg,
                finished: true,
                error: err,
            },
        );
    });
    Ok(())
}

fn read_single_reading_page(book: &Project, number: u32) -> Option<reading::Page> {
    let markdown = book.read_page(number).ok()??;
    let layout_path = book
        .root
        .join("pages")
        .join(format!("{number:05}"))
        .join("layout.json");
    let layout = fs::read(layout_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    Some(reading::Page {
        number,
        markdown: markdown.replace("\r\n", "\n").replace('\r', "\n"),
        assets_dir: book.assets_dir(number),
        boundary: book.boundary(number).unwrap_or_default(),
        layout,
    })
}

#[tauri::command]
async fn load_page_data(root: String, page: u32) -> Result<PagePayload, String> {
    blocking(move || {
        let book = Project::open(Path::new(&root))?;
        let mut view = book.view_state();
        if view.page != page {
            view.page = page;
            let _ = book.save_view_state(&view);
        }

        let review_state = book.review_state();
        let is_reviewed = review_state.reviewed_pages.contains(&page);

        if book.is_standalone() {
            let structure = book.structure_config();
            let idx = (page as usize).saturating_sub(1);
            let text = structure
                .standalone_chapters
                .get(idx)
                .map(|c| c.markdown.clone());
            let (_, all_blocks) = summarize_blocks(&book).unwrap_or_default();
            let blocks = all_blocks.into_iter().filter(|b| b.page == page).collect();
            return Ok(PagePayload {
                page,
                text,
                original_ocr: None,
                is_edited: false,
                boundary: Boundary::Separate,
                auto_join: None,
                has_adjacent_previous: false,
                previous_tail: String::new(),
                is_reviewed,
                blocks,
            });
        }

        let text = book.read_page(page)?;
        let original_ocr = book.original_markdown(page)?;
        let is_edited = book.is_edited(page);
        let boundary = book.boundary(page)?;
        let pos = book.pages.binary_search(&page).ok();
        let has_adjacent_previous = pos
            .filter(|&i| i > 0)
            .is_some_and(|i| book.pages[i - 1].checked_add(1) == Some(page));
        let previous_tail = if has_adjacent_previous {
            let prev = book.read_page(page - 1).ok().flatten().unwrap_or_default();
            let trimmed = prev.trim_end();
            let start = trimmed.char_indices().rev().nth(27).map_or(0, |(p, _)| p);
            trimmed[start..].replace(['\n', '\r'], " ")
        } else {
            String::new()
        };

        // O(1) disk read: load only [page - 1, page] instead of the whole book!
        let auto_join = if has_adjacent_previous {
            let mut pair = Vec::with_capacity(2);
            if let Some(p_prev) = read_single_reading_page(&book, page - 1) {
                pair.push(p_prev);
            }
            if let Some(p_curr) = read_single_reading_page(&book, page) {
                pair.push(p_curr);
            }
            if pair.len() == 2 {
                let meta = book.book_meta();
                let structure = book.structure_config();
                reading::auto_join_decision(
                    &pair,
                    page,
                    meta.profile,
                    Some(&structure.block_overrides),
                )
            } else {
                None
            }
        } else {
            None
        };

        let blocks = if let Some(ref current_text) = text {
            let page_obj = reading::Page {
                number: page,
                markdown: current_text.replace("\r\n", "\n").replace('\r', "\n"),
                assets_dir: book.assets_dir(page),
                boundary,
                layout: reading::Layout::default(),
            };
            let meta = book.book_meta();
            let structure = book.structure_config();
            reading::sections_with_options(
                &[page_obj],
                &meta.title,
                meta.profile,
                Some(&structure.block_overrides),
            )
            .map(|secs| {
                secs.into_iter()
                    .flat_map(|s| {
                        s.blocks
                            .into_iter()
                            .map(|b| BlockSummary {
                                key: reading::block_key(page, b.block_index),
                                page,
                                block_index: b.block_index,
                                kind: match &b.kind {
                                    reading::Kind::Heading(1) => "heading1",
                                    reading::Kind::Heading(2) => "heading2",
                                    reading::Kind::Heading(_) => "heading3",
                                    reading::Kind::PoemTitle => "poem_title",
                                    reading::Kind::Verse(_) => "verse",
                                    reading::Kind::NoteHeading => "note_heading",
                                    reading::Kind::Quote => "quote",
                                    reading::Kind::Caption => "caption",
                                    reading::Kind::Ignored => "ignore",
                                    reading::Kind::Structure => "structure",
                                    reading::Kind::Text if b.in_notes => "note",
                                    reading::Kind::Text => "paragraph",
                                }
                                .into(),
                                in_notes: b.in_notes,
                                join: b.join,
                                text: b.text.to_owned(),
                                preview: b.text.replace('\n', " ").chars().take(64).collect(),
                            })
                            .collect::<Vec<_>>()
                    })
                    .collect()
            })
            .unwrap_or_default()
        } else {
            Vec::new()
        };

        Ok(PagePayload {
            page,
            text,
            original_ocr,
            is_edited,
            boundary,
            auto_join,
            has_adjacent_previous,
            previous_tail,
            is_reviewed,
            blocks,
        })
    })
    .await
}

#[tauri::command]
fn save_page_text(root: String, page: u32, text: String) -> Result<(), String> {
    let book = Project::open(Path::new(&root))?;
    if book.is_standalone() {
        let mut structure = book.structure_config();
        let idx = (page as usize).saturating_sub(1);
        let ch = structure
            .standalone_chapters
            .get_mut(idx)
            .ok_or("章节索引无效。")?;
        ch.markdown = text;
        return book.save_structure_config(&structure);
    }
    book.save_page(page, &text)
}

#[tauri::command]
fn revert_page_to_ocr(root: String, page: u32) -> Result<Option<String>, String> {
    let book = Project::open(Path::new(&root))?;
    book.revert_page_to_ocr(page)?;
    book.read_page(page)
}

#[tauri::command]
fn save_page_boundary(root: String, page: u32, boundary: Boundary) -> Result<(), String> {
    Project::open(Path::new(&root))?.save_boundary(page, boundary)
}

#[tauri::command]
fn toggle_page_reviewed(root: String, page: u32, reviewed: bool) -> Result<ReviewState, String> {
    let book = Project::open(Path::new(&root))?;
    let mut state = book.review_state();
    if reviewed {
        state.reviewed_pages.insert(page);
    } else {
        state.reviewed_pages.remove(&page);
    }
    book.save_review_state(&state)?;
    Ok(state)
}

#[tauri::command]
async fn render_pdf_page_png(
    root: String,
    page: u32,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let worker = state.pdf_worker.clone();
    blocking(move || {
        let book = Project::open(Path::new(&root))?;
        if book.is_standalone() {
            return Err("独立 EPUB 项目没有原稿 PDF 页面。".into());
        }
        worker.render(book.source, page)
    })
    .await
}

#[tauri::command]
async fn run_static_review(root: String) -> Result<ReviewState, String> {
    blocking(move || {
        let book = Project::open(Path::new(&root))?;
        let pages = book.studio_pages()?;
        let source = if book.is_standalone() {
            Path::new("")
        } else {
            book.source.as_path()
        };
        let (findings, warning) = review::inspect(&pages, source, None);
        let mut state = book.review_state();
        state.findings = findings;
        state.warning = warning;
        book.save_review_state(&state)?;
        Ok(state)
    })
    .await
}

#[tauri::command]
async fn search_book(
    root: String,
    query: String,
    case_sensitive: bool,
) -> Result<Vec<SearchMatch>, String> {
    blocking(move || Project::open(Path::new(&root))?.search_text(&query, case_sensitive)).await
}

#[tauri::command]
async fn replace_book_all(
    root: String,
    query: String,
    replacement: String,
    case_sensitive: bool,
) -> Result<(usize, usize), String> {
    blocking(move || {
        Project::open(Path::new(&root))?.replace_all(&query, &replacement, case_sensitive)
    })
    .await
}

#[tauri::command]
async fn get_book_studio_state(root: String) -> Result<BookStudioState, String> {
    blocking(move || {
        let book = Project::open(Path::new(&root))?;
        let meta = book.book_meta();
        let structure = book.structure_config();
        let theme_css = book.theme_css();
        let cover_data_url = meta.cover.as_deref().and_then(|rel| {
            let full = book.root.join(rel);
            let bytes = fs::read(&full).ok()?;
            let ext = full.extension()?.to_str()?.to_ascii_lowercase();
            let mime = match ext.as_str() {
                "png" => "image/png",
                "gif" => "image/gif",
                _ => "image/jpeg",
            };
            Some(format!("data:{mime};base64,{}", ai::base64_encode(&bytes)))
        });
        let (toc, blocks) = summarize_blocks(&book).unwrap_or_default();
        Ok(BookStudioState {
            meta,
            structure,
            theme_css,
            cover_data_url,
            toc,
            blocks,
        })
    })
    .await
}

#[tauri::command]
fn save_book_meta(root: String, meta: BookMeta) -> Result<(), String> {
    let book = Project::open(Path::new(&root))?;
    book.save_book_meta(&meta)?;
    let mut view = book.view_state();
    view.vertical = meta.writing_mode == Direction::Vertical;
    let _ = book.save_view_state(&view);
    Ok(())
}

#[tauri::command]
fn save_structure_config(root: String, config: StructureConfig) -> Result<(), String> {
    Project::open(Path::new(&root))?.save_structure_config(&config)
}

#[tauri::command]
fn save_theme_css(root: String, css: String) -> Result<(), String> {
    Project::open(Path::new(&root))?.save_theme_css(&css)
}

#[tauri::command]
fn set_book_cover(root: String, image_path: String) -> Result<String, String> {
    Project::open(Path::new(&root))?.set_cover_image(Path::new(&image_path))
}

#[tauri::command]
async fn compile_page_preview(
    root: String,
    page: u32,
    draft_text: Option<String>,
) -> Result<CompiledPreview, String> {
    blocking(move || {
        let book = Project::open(Path::new(&root))?;
        let meta = book.book_meta();
        let structure = book.structure_config();
        let css = book.theme_css();

        let (markdown, assets_dir, boundary, layout) = if book.is_standalone() {
            let idx = (page as usize).saturating_sub(1);
            let text = draft_text.unwrap_or_else(|| {
                structure
                    .standalone_chapters
                    .get(idx)
                    .map(|c| c.markdown.clone())
                    .unwrap_or_default()
            });
            let assets_root = book.root.join("assets");
            (
                text,
                assets_root.is_dir().then_some(assets_root),
                Boundary::Separate,
                reading::Layout::default(),
            )
        } else {
            let text = match draft_text {
                Some(t) => t,
                None => book.read_page(page)?.unwrap_or_default(),
            };
            let boundary = book.boundary(page).unwrap_or_default();
            let layout_path = book
                .root
                .join("pages")
                .join(format!("{page:05}"))
                .join("layout.json");
            let layout = fs::read(layout_path)
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default();
            (text, book.assets_dir(page), boundary, layout)
        };

        let page_obj = reading::Page {
            number: page,
            markdown: markdown.replace("\r\n", "\n").replace('\r', "\n"),
            assets_dir,
            boundary,
            layout,
        };
        epub::compile_single_page_preview(
            &meta,
            &css,
            Some(&structure.block_overrides),
            page_obj,
        )
    })
    .await
}

#[tauri::command]
async fn compile_chapter_preview(
    root: String,
    chapter_index: usize,
) -> Result<CompiledPreview, String> {
    blocking(move || {
        let book = Project::open(Path::new(&root))?;
        let pages = book.studio_pages()?;
        let meta = book.book_meta();
        let structure = book.structure_config();
        let css = book.theme_css();
        epub::compile_preview(
            &meta,
            &css,
            Some(&structure.block_overrides),
            &pages,
            chapter_index,
        )
    })
    .await
}

#[tauri::command]
fn update_block_text(
    root: String,
    page: u32,
    block_index: usize,
    new_text: String,
) -> Result<(), String> {
    Project::open(Path::new(&root))?.update_block_text(page, block_index, &new_text)
}

#[tauri::command]
fn merge_block_with_next(
    root: String,
    page: u32,
    block_index: usize,
    separator: String,
) -> Result<(), String> {
    Project::open(Path::new(&root))?.merge_block_with_next(page, block_index, &separator)
}

#[tauri::command]
fn insert_block_after(
    root: String,
    page: u32,
    block_index: usize,
    text: String,
) -> Result<(), String> {
    Project::open(Path::new(&root))?.insert_block_after(page, block_index, &text)
}

#[tauri::command]
fn delete_block(root: String, page: u32, block_index: usize) -> Result<(), String> {
    Project::open(Path::new(&root))?.delete_block(page, block_index)
}

#[tauri::command]
fn split_block(
    root: String,
    page: u32,
    block_index: usize,
    char_offset: usize,
) -> Result<(), String> {
    Project::open(Path::new(&root))?.split_block(page, block_index, char_offset)
}

#[tauri::command]
fn merge_block_range(
    root: String,
    page: u32,
    start_index: usize,
    end_index: usize,
    separator: String,
) -> Result<(), String> {
    Project::open(Path::new(&root))?.merge_block_range(page, start_index, end_index, &separator)
}

#[tauri::command]
async fn run_epub_preflight(root: String) -> Result<PreflightReport, String> {
    blocking(move || Project::open(Path::new(&root))?.run_preflight()).await
}

#[tauri::command]
fn save_standalone_chapters(
    root: String,
    chapters: Vec<StandaloneChapter>,
) -> Result<StructureConfig, String> {
    let book = Project::open(Path::new(&root))?;
    let mut structure = book.structure_config();
    structure.standalone_chapters = chapters;
    book.save_structure_config(&structure)?;
    Ok(structure)
}

#[tauri::command]
async fn publish_project_package(
    root: String,
    output_dir: Option<String>,
    direction: Direction,
    state: State<'_, AppState>,
) -> Result<Output, String> {
    let default_base = state.data_dir.join("exports");
    blocking(move || {
        let book = Project::open(Path::new(&root))?;
        let base = output_dir
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or(default_base);
        production::publish(&book, &base, direction)
    })
    .await
}

#[tauri::command]
async fn export_single_file(
    root: String,
    destination: String,
    format: String,
    vertical: bool,
) -> Result<(), String> {
    blocking(move || {
        let book = Project::open(Path::new(&root))?;
        if format == "markdown" {
            book.export_markdown(Path::new(&destination))
        } else {
            book.export(Path::new(&destination), vertical)
        }
    })
    .await
}

#[tauri::command]
fn reveal_path(path: String) -> Result<(), String> {
    let target = Path::new(&path);
    let canonical = target.canonicalize().unwrap_or_else(|_| target.to_path_buf());
    let cmd = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    let mut child = std::process::Command::new(cmd)
        .arg(canonical)
        .spawn()
        .map_err(|e| format!("无法打开目录或文件。{e}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[tauri::command]
fn open_in_external_editor(file_path: String, editor: String) -> Result<(), String> {
    let target = Path::new(&file_path);
    if !target.is_file() {
        return Err("找不到要打开的 EPUB 文件。".into());
    }
    let status = if cfg!(target_os = "macos") {
        let app_name = match editor.as_str() {
            "sigil" => Some("Sigil"),
            "calibre" => Some("calibre"),
            _ => None,
        };
        let mut cmd = std::process::Command::new("open");
        if let Some(app) = app_name {
            cmd.arg("-a").arg(app);
        }
        cmd.arg(target).spawn()
    } else if cfg!(windows) {
        let exe = match editor.as_str() {
            "sigil" => "Sigil.exe",
            "calibre" => "ebook-edit.exe",
            _ => "explorer.exe",
        };
        std::process::Command::new(exe).arg(target).spawn()
    } else {
        let exe = match editor.as_str() {
            "sigil" => "sigil",
            "calibre" => "ebook-edit",
            _ => "xdg-open",
        };
        std::process::Command::new(exe).arg(target).spawn()
    };
    let mut child = status.map_err(|e| format!("无法启动外部编辑器（{editor}）。请确认已安装。{e}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

// === Background Batch Queue Commands ===

fn snapshot_queue(state: &AppState) -> QueueSnapshot {
    let q_guard = state.queue.lock().unwrap();
    let w_guard = state.queue_worker.lock().unwrap();
    match q_guard.as_ref() {
        Some(q) => QueueSnapshot {
            available: true,
            running: q.plan.running && w_guard.is_some(),
            processing: w_guard.is_some(),
            active_index: w_guard.as_ref().map(|w| w.index),
            active_detail: w_guard
                .as_ref()
                .map(|w| w.detail.clone())
                .unwrap_or_default(),
            destination: q.plan.destination.to_string_lossy().into_owned(),
            limit: q.plan.limit,
            tasks: q.plan.tasks.clone(),
        },
        None => QueueSnapshot {
            available: false,
            running: false,
            processing: false,
            active_index: None,
            active_detail: String::new(),
            destination: String::new(),
            limit: scheduler::DEFAULT_LIMIT,
            tasks: Vec::new(),
        },
    }
}

fn spawn_next_queue_task(app: AppHandle) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let next_job = {
        let q_guard = state.queue.lock().unwrap();
        let mut w_guard = state.queue_worker.lock().unwrap();
        let Some(q) = q_guard.as_ref() else {
            return;
        };
        if !q.plan.running || w_guard.is_some() {
            return;
        }
        let Some(index) = q.plan.next() else {
            return;
        };
        let pause = Arc::new(AtomicBool::new(false));
        let task = q.plan.tasks[index].clone();
        let limit = q.plan.limit;
        let base = q.plan.destination.clone();
        *w_guard = Some(ActiveWorker {
            index,
            pause: pause.clone(),
            detail: "正在检查项目".into(),
        });
        (index, task, limit, base, pause)
    };
    let _ = app.emit("queue-updated", snapshot_queue(&state));
    let (index, task, limit, base, pause) = next_job;
    let app_clone = app.clone();
    std::thread::spawn(move || {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            task.execute(&base, limit, &pause, ai::read_paddle_key, |progress| {
                if let Some(st) = app_clone.try_state::<AppState>() {
                    if let Some(w) = st.queue_worker.lock().unwrap().as_mut() {
                        w.detail = progress.message;
                    }
                    if let Some(q) = st.queue.lock().unwrap().as_mut()
                        && let Some(t) = q.plan.tasks.get_mut(index)
                    {
                        t.done = t.done.max(progress.done.min(t.total));
                    }
                    let _ = app_clone.emit("queue-updated", snapshot_queue(&st));
                }
            })
        }))
        .unwrap_or_else(|_| Err("该书处理异常，已保留批次。".into()));

        let mut should_continue = false;
        if let Some(st) = app_clone.try_state::<AppState>() {
            st.queue_worker.lock().unwrap().take();
            if let Some(q) = st.queue.lock().unwrap().as_mut() {
                let _ = q.update(|plan: &mut Plan| {
                    plan.finish(index, outcome);
                    should_continue = plan.running;
                });
            }
            let _ = app_clone.emit("queue-updated", snapshot_queue(&st));
            let _ = app_clone.emit(
                "queue-notice",
                QueueEvent {
                    message: format!("《{}》队列阶段已结束。", task.title),
                    error: false,
                },
            );
        }
        if should_continue {
            spawn_next_queue_task(app_clone);
        }
    });
}

#[tauri::command]
fn get_queue_state(state: State<'_, AppState>) -> QueueSnapshot {
    snapshot_queue(&state)
}

#[tauri::command]
fn queue_add_pdfs(
    paths: Vec<String>,
    direction: Direction,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(usize, usize, Vec<String>), String> {
    let seen = {
        let guard = state.queue.lock().unwrap();
        guard
            .as_ref()
            .ok_or("任务队列不可用。")?
            .plan
            .tasks
            .clone()
    };
    let dir = state.data_dir.join("projects");
    let path_bufs: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    let imported = queue::import(path_bufs, &dir, direction, seen);
    let added = {
        let mut guard = state.queue.lock().unwrap();
        let q = guard.as_mut().ok_or("任务队列不可用。")?;
        q.update(|plan| {
            imported
                .tasks
                .into_iter()
                .map(|t| usize::from(plan.add(t)))
                .sum::<usize>()
        })?
    };
    let _ = app.emit("queue-updated", snapshot_queue(&state));
    Ok((added, imported.duplicates, imported.errors))
}

#[tauri::command]
fn queue_add_project(
    root: String,
    direction: Direction,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<bool, String> {
    let book = Project::open(Path::new(&root))?;
    let task = Task::new(&book, direction);
    let added = {
        let mut guard = state.queue.lock().unwrap();
        let q = guard.as_mut().ok_or("任务队列不可用。")?;
        q.update(|plan| plan.add(task))?
    };
    let _ = app.emit("queue-updated", snapshot_queue(&state));
    Ok(added)
}

#[tauri::command]
fn queue_configure(
    destination: Option<String>,
    limit: Option<usize>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<QueueSnapshot, String> {
    {
        let mut guard = state.queue.lock().unwrap();
        let q = guard.as_mut().ok_or("任务队列不可用。")?;
        q.update(|plan| {
            if let Some(dest) = destination {
                plan.destination = PathBuf::from(dest);
            }
            if let Some(lim) = limit {
                plan.limit = lim.clamp(1, scheduler::MAX_LIMIT);
            }
        })?;
    }
    let snap = snapshot_queue(&state);
    let _ = app.emit("queue-updated", &snap);
    Ok(snap)
}

#[tauri::command]
fn queue_start(app: AppHandle, state: State<'_, AppState>) -> Result<QueueSnapshot, String> {
    {
        let mut guard = state.queue.lock().unwrap();
        let q = guard.as_mut().ok_or("任务队列不可用。")?;
        q.update(|plan| {
            plan.running = plan.next().is_some();
        })?;
    }
    spawn_next_queue_task(app.clone());
    Ok(snapshot_queue(&state))
}

#[tauri::command]
fn queue_pause(app: AppHandle, state: State<'_, AppState>) -> Result<QueueSnapshot, String> {
    {
        let mut guard = state.queue.lock().unwrap();
        let q = guard.as_mut().ok_or("任务队列不可用。")?;
        q.update(|plan| plan.running = false)?;
    }
    if let Some(w) = state.queue_worker.lock().unwrap().as_ref() {
        w.pause.store(true, Ordering::Release);
    }
    let snap = snapshot_queue(&state);
    let _ = app.emit("queue-updated", &snap);
    Ok(snap)
}

#[tauri::command]
fn queue_task_action(
    index: usize,
    action: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<QueueSnapshot, String> {
    if state.queue_worker.lock().unwrap().as_ref().is_some_and(|w| w.index == index) {
        return Err("该任务正在处理中，请先暂停队列。".into());
    }
    {
        let mut guard = state.queue.lock().unwrap();
        let q = guard.as_mut().ok_or("任务队列不可用。")?;
        q.update(|plan| {
            if index < plan.tasks.len() {
                match action.as_str() {
                    "retry" => plan.tasks[index].status = Status::Waiting,
                    "remove" => {
                        plan.tasks.remove(index);
                    }
                    _ => {}
                }
            }
        })?;
    }
    let snap = snapshot_queue(&state);
    let _ = app.emit("queue-updated", &snap);
    Ok(snap)
}

// === AI Provider & Review Commands ===

#[tauri::command]
fn get_ai_presets() -> Vec<ProviderPreset> {
    ai::builtin_presets()
}

#[tauri::command]
fn get_ai_config(state: State<'_, AppState>) -> AiConfigSnapshot {
    let config = ai::load_config(&state.data_dir);
    let paddle_saved = ai::has_paddle_key_cached(&config);
    let custom_ocr_saved = ai::has_custom_ocr_key_cached(&config);
    let providers = config
        .providers
        .into_iter()
        .map(|p| {
            let source = ai::key_source(&p).to_owned();
            ProviderWithStatus {
                config: p,
                key_source: source,
            }
        })
        .collect();
    AiConfigSnapshot {
        providers,
        roles: config.roles,
        ocr: config.ocr,
        paddle_saved,
        custom_ocr_saved,
    }
}

#[tauri::command]
fn save_ai_config(mut config: AiConfig, state: State<'_, AppState>) -> Result<(), String> {
    // Preserve non-secret key_saved flags from existing config so UI edits never clear them
    let existing = ai::load_config(&state.data_dir);
    for p in &mut config.providers {
        if !p.key_saved
            && existing
                .providers
                .iter()
                .any(|old| old.id == p.id && old.key_saved)
        {
            p.key_saved = true;
        }
    }
    if !config.ocr.paddle_key_saved && existing.ocr.paddle_key_saved {
        config.ocr.paddle_key_saved = true;
    }
    if !config.ocr.custom_ocr_key_saved && existing.ocr.custom_ocr_key_saved {
        config.ocr.custom_ocr_key_saved = true;
    }
    ai::save_config(&state.data_dir, &config)
}

#[tauri::command]
fn save_provider_key(
    provider_id: String,
    key: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    ai::save_provider_key(&provider_id, &key)?;
    let mut cfg = ai::load_config(&state.data_dir);
    if let Some(p) = cfg.providers.iter_mut().find(|p| p.id == provider_id) {
        p.key_saved = true;
        let _ = ai::save_config(&state.data_dir, &cfg);
    }
    Ok(())
}

#[tauri::command]
fn delete_provider_key(provider_id: String, state: State<'_, AppState>) -> Result<(), String> {
    ai::delete_provider_key(&provider_id)?;
    let mut cfg = ai::load_config(&state.data_dir);
    if let Some(p) = cfg.providers.iter_mut().find(|p| p.id == provider_id) {
        p.key_saved = false;
        let _ = ai::save_config(&state.data_dir, &cfg);
    }
    Ok(())
}

#[tauri::command]
fn save_paddle_key(token: String, state: State<'_, AppState>) -> Result<(), String> {
    ai::save_paddle_key(&token)?;
    let mut cfg = ai::load_config(&state.data_dir);
    cfg.ocr.paddle_key_saved = true;
    let _ = ai::save_config(&state.data_dir, &cfg);
    Ok(())
}

#[tauri::command]
fn save_custom_ocr_key(key: String, state: State<'_, AppState>) -> Result<(), String> {
    ai::save_custom_ocr_key(&key)?;
    let mut cfg = ai::load_config(&state.data_dir);
    cfg.ocr.custom_ocr_key_saved = true;
    let _ = ai::save_config(&state.data_dir, &cfg);
    Ok(())
}

#[tauri::command]
async fn test_ai_provider(
    provider: ProviderConfig,
    state: State<'_, AppState>,
) -> Result<ConnectionCheck, String> {
    let data_dir = state.data_dir.clone();
    let provider_id = provider.id.clone();
    blocking(move || {
        let res = ai::test_connection(&provider);
        if res.ok {
            let mut cfg = ai::load_config(&data_dir);
            if let Some(p) = cfg.providers.iter_mut().find(|p| p.id == provider_id)
                && !p.key_saved
            {
                p.key_saved = true;
                let _ = ai::save_config(&data_dir, &cfg);
            }
        }
        Ok(res)
    })
    .await
}

#[derive(Serialize)]
struct PageProofreadResponse {
    suggestions: Vec<Suggestion>,
    used_vision: bool,
    vision_request: Option<String>,
    review_state: ReviewState,
}

struct SmartProofreadOutcome {
    suggestions: Vec<Suggestion>,
    used_vision: bool,
    pending_vision_reason: Option<String>,
}

/// Resolves a text-capable AI provider+model for a role, automatically falling back to
/// any configured provider so users who added a provider + API key don't get blocked by
/// an unbound role dropdown.
fn resolve_text_role_target(
    config: &AiConfig,
    primary: Option<&RoleTarget>,
    secondary: Option<&RoleTarget>,
) -> Result<(ProviderConfig, String), String> {
    for target in [primary, secondary].into_iter().flatten() {
        if !target.model.trim().is_empty()
            && let Some(p) = config.providers.iter().find(|p| p.id == target.provider_id)
        {
            return Ok((p.clone(), target.model.clone()));
        }
    }
    // Auto-fallback: prefer a provider that already has credentials configured (non-prompting!)
    if let Some(p) = config.providers.iter().find(|p| {
        !p.default_model.trim().is_empty() && (!p.requires_key || ai::key_source(p) != "none")
    }) {
        return Ok((p.clone(), p.default_model.clone()));
    }
    if let Some(p) = config
        .providers
        .iter()
        .find(|p| !p.default_model.trim().is_empty())
    {
        return Ok((p.clone(), p.default_model.clone()));
    }
    Err("请先在「设置 → AI 服务」中添加至少一个 AI 服务商并保存 API Key。".into())
}

fn resolve_explicit_vision_target(config: &AiConfig) -> Option<(ProviderConfig, String)> {
    config.roles.vision.as_ref().and_then(|v| {
        if v.model.trim().is_empty() {
            return None;
        }
        config
            .providers
            .iter()
            .find(|p| p.id == v.provider_id)
            .map(|p| (p.clone(), v.model.clone()))
    })
}

fn record_vision_request_finding(rev: &mut ReviewState, page: u32, reason: &str) {
    let note = format!("AI 请求查看原图：{reason}");
    if let Some(existing) = rev.findings.iter_mut().find(|f| f.page == page) {
        existing
            .reasons
            .retain(|r| !r.starts_with("AI 请求查看原图："));
        existing.reasons.push(note);
    } else {
        rev.findings.push(Finding {
            page,
            reasons: vec![note],
            suggestions: Vec::new(),
        });
        rev.findings.sort_by_key(|f| f.page);
    }
}

fn clear_vision_request_finding(rev: &mut ReviewState, page: u32) {
    if let Some(existing) = rev.findings.iter_mut().find(|f| f.page == page) {
        existing
            .reasons
            .retain(|r| !r.starts_with("AI 请求查看原图："));
    }
    rev.findings.retain(|f| !f.reasons.is_empty());
}

fn run_smart_page_proofread(
    book: &Project,
    config: &AiConfig,
    page: u32,
    text: &str,
    reasons: &[String],
    force_vision: bool,
) -> Result<SmartProofreadOutcome, String> {
    let (proof_provider, proof_model) = resolve_text_role_target(
        config,
        config.roles.proofread.as_ref(),
        config.roles.vision.as_ref(),
    )?;

    let vision_pair = resolve_explicit_vision_target(config);

    if force_vision && !book.is_standalone() {
        let (vp, vm) = vision_pair
            .as_ref()
            .cloned()
            .unwrap_or_else(|| (proof_provider.clone(), proof_model.clone()));
        let rendered = pdf::render_page(&book.source, page)?;
        let png = ai::encode_rgba_png(rendered.width, rendered.height, &rendered.rgba, 1200);
        let outcome = ai::proofread_page_smart(&vp, &vm, page, text, reasons, Some(&png))?;
        return Ok(SmartProofreadOutcome {
            suggestions: outcome.suggestions,
            used_vision: true,
            pending_vision_reason: None,
        });
    }

    // Pass 1: ALWAYS send text only first; let AI decide if it needs the scanned page image
    let mut outcome =
        ai::proofread_page_smart(&proof_provider, &proof_model, page, text, reasons, None)?;
    let mut used_vision = false;
    let mut pending_vision_reason: Option<String> = None;

    if outcome.needs_vision && !book.is_standalone() {
        let ask_reason = outcome
            .vision_reason
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "文本存在疑似缺字、乱码或歧义，AI 建议对照原书扫描图确认".into());

        // Pass 2: If a dedicated multimodal vision model is configured, fulfill the image request automatically
        if let Some((vp, vm)) = vision_pair {
            if let Ok(rendered) = pdf::render_page(&book.source, page) {
                let png =
                    ai::encode_rgba_png(rendered.width, rendered.height, &rendered.rgba, 1200);
                let mut vis_reasons = reasons.to_vec();
                vis_reasons.push(format!("文本初审 AI 请求重点核对原图：{ask_reason}"));
                match ai::proofread_page_smart(&vp, &vm, page, text, &vis_reasons, Some(&png)) {
                    Ok(vis) => {
                        used_vision = true;
                        for s in vis.suggestions {
                            if !outcome.suggestions.iter().any(|e| e.original == s.original) {
                                outcome.suggestions.push(s);
                            }
                        }
                    }
                    Err(_) => {
                        // Vision call failed (e.g. text-only model); keep Pass 1 suggestions and surface request
                        pending_vision_reason = Some(ask_reason);
                    }
                }
            } else {
                pending_vision_reason = Some(ask_reason);
            }
        } else {
            // No multimodal model bound yet — surface the AI's image request cleanly instead of failing
            pending_vision_reason = Some(ask_reason);
        }
    }

    Ok(SmartProofreadOutcome {
        suggestions: outcome.suggestions,
        used_vision,
        pending_vision_reason,
    })
}

#[tauri::command]
async fn ai_proofread_page(
    root: String,
    page: u32,
    reasons: Vec<String>,
    use_vision: bool,
    state: State<'_, AppState>,
) -> Result<PageProofreadResponse, String> {
    let data_dir = state.data_dir.clone();
    blocking(move || {
        let book = Project::open(Path::new(&root))?;
        let text = if book.is_standalone() {
            book.structure_config()
                .standalone_chapters
                .get((page as usize).saturating_sub(1))
                .map(|c| c.markdown.clone())
                .ok_or("章节不存在。")?
        } else {
            book.read_page(page)?.ok_or("本页尚未完成 OCR 识别。")?
        };
        let config = ai::load_config(&data_dir);
        let outcome =
            run_smart_page_proofread(&book, &config, page, &text, &reasons, use_vision)?;
        let mut rev = book.review_state();
        if outcome.suggestions.is_empty() {
            rev.ai_suggestions.remove(&page);
        } else {
            rev.ai_suggestions.insert(page, outcome.suggestions.clone());
        }
        if let Some(ref vr) = outcome.pending_vision_reason {
            record_vision_request_finding(&mut rev, page, vr);
        } else {
            clear_vision_request_finding(&mut rev, page);
        }
        let _ = book.save_review_state(&rev);
        Ok(PageProofreadResponse {
            suggestions: outcome.suggestions,
            used_vision: outcome.used_vision,
            vision_request: outcome.pending_vision_reason,
            review_state: rev,
        })
    })
    .await
}

#[tauri::command]
fn start_book_ai_proofread(
    root: String,
    scope: String,
    page_range: Option<String>,
    use_vision: bool,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<usize, String> {
    let book = Project::open(Path::new(&root))?;
    let canonical = book.root.clone();
    let config = ai::load_config(&state.data_dir);
    let _check_target = resolve_text_role_target(
        &config,
        config.roles.proofread.as_ref(),
        config.roles.vision.as_ref(),
    )?;

    let review_state = book.review_state();
    let target_pages: Vec<u32> = match scope.as_str() {
        "suspect" => {
            let mut list: Vec<u32> = review_state.findings.iter().map(|f| f.page).collect();
            list.sort();
            list.dedup();
            list
        }
        "range" => {
            let raw = page_range.unwrap_or_default();
            let max_p = book.pages.iter().copied().max().unwrap_or(1);
            let parsed = project::page_ranges(&raw, max_p)?;
            parsed
                .into_iter()
                .filter(|p| book.pages.binary_search(p).is_ok())
                .collect()
        }
        _ => book.pages.clone(),
    };
    if target_pages.is_empty() {
        return Err("当前范围内没有可校勘的页面。".into());
    }

    let pause = Arc::new(AtomicBool::new(false));
    {
        let mut map = state.ai_proofread_pauses.lock().unwrap();
        if map.contains_key(&canonical) {
            return Err("该项目正在执行 AI 全文校勘，请稍候或先停止当前任务。".into());
        }
        map.insert(canonical.clone(), pause.clone());
    }

    let total = target_pages.len();
    let root_str = canonical.to_string_lossy().into_owned();
    let app_clone = app.clone();
    std::thread::spawn(move || {
        let mut done = 0usize;
        let mut total_suggestions = 0usize;
        let mut vision_pages = 0usize;
        let mut vision_requested_pages = 0usize;
        let mut last_error: Option<String> = None;

        for page in target_pages {
            if pause.load(Ordering::Acquire) {
                break;
            }
            let text_opt = if book.is_standalone() {
                book.structure_config()
                    .standalone_chapters
                    .get((page as usize).saturating_sub(1))
                    .map(|c| c.markdown.clone())
            } else {
                book.read_page(page).ok().flatten()
            };
            let Some(text) = text_opt else {
                done += 1;
                continue;
            };
            if text.trim().is_empty() {
                done += 1;
                continue;
            }
            let _ = app_clone.emit(
                "ai-proofread-progress",
                AiProofreadProgressEvent {
                    root: root_str.clone(),
                    done,
                    total,
                    current_page: page,
                    suggestions_found: total_suggestions,
                    message: format!("正在文字初审第 {page} 页（{}/{total}）…", done + 1),
                    finished: false,
                    error: None,
                },
            );
            let reasons: Vec<String> = book
                .review_state()
                .findings
                .into_iter()
                .find(|f| f.page == page)
                .map(|f| f.reasons)
                .unwrap_or_default();
            match run_smart_page_proofread(&book, &config, page, &text, &reasons, use_vision) {
                Ok(res) => {
                    if res.used_vision {
                        vision_pages += 1;
                    }
                    total_suggestions += res.suggestions.len();
                    let mut st = book.review_state();
                    if res.suggestions.is_empty() {
                        st.ai_suggestions.remove(&page);
                    } else {
                        st.ai_suggestions.insert(page, res.suggestions);
                    }
                    if let Some(ref vr) = res.pending_vision_reason {
                        vision_requested_pages += 1;
                        record_vision_request_finding(&mut st, page, vr);
                    } else {
                        clear_vision_request_finding(&mut st, page);
                    }
                    let _ = book.save_review_state(&st);
                }
                Err(err) => {
                    last_error = Some(format!("第 {page} 页校勘失败：{err}"));
                    break;
                }
            }
            done += 1;
        }

        if let Some(st) = app_clone.try_state::<AppState>() {
            st.ai_proofread_pauses.lock().unwrap().remove(&canonical);
        }
        let stopped = pause.load(Ordering::Acquire);
        let mut notes = Vec::new();
        if vision_pages > 0 {
            notes.push(format!("{vision_pages} 页按 AI 请求自动看图复核"));
        }
        if vision_requested_pages > 0 {
            notes.push(format!(
                "{vision_requested_pages} 页 AI 请求查看原图（已标入疑页）"
            ));
        }
        let vis_note = if notes.is_empty() {
            String::new()
        } else {
            format!("（{}）", notes.join("；"))
        };
        let msg = if last_error.is_some() {
            format!("AI 校勘中断（已完成 {done}/{total} 页，已保存 {total_suggestions} 条建议）")
        } else if stopped {
            format!("AI 校勘已停止（已完成 {done}/{total} 页，已保存 {total_suggestions} 条建议）")
        } else {
            format!("AI 校勘完成：共处理 {done} 页{vis_note}，生成 {total_suggestions} 条待审阅建议")
        };
        let _ = app_clone.emit(
            "ai-proofread-progress",
            AiProofreadProgressEvent {
                root: root_str,
                done,
                total,
                current_page: 0,
                suggestions_found: total_suggestions,
                message: msg,
                finished: true,
                error: last_error,
            },
        );
    });

    Ok(total)
}

#[tauri::command]
fn pause_book_ai_proofread(root: String, state: State<'_, AppState>) -> Result<(), String> {
    let canonical = Path::new(&root)
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from(&root));
    if let Some(flag) = state.ai_proofread_pauses.lock().unwrap().get(&canonical) {
        flag.store(true, Ordering::Release);
    }
    Ok(())
}

#[tauri::command]
fn save_page_ai_suggestions(
    root: String,
    page: u32,
    suggestions: Vec<Suggestion>,
) -> Result<ReviewState, String> {
    let book = Project::open(Path::new(&root))?;
    let mut rev = book.review_state();
    if suggestions.is_empty() {
        rev.ai_suggestions.remove(&page);
    } else {
        rev.ai_suggestions.insert(page, suggestions);
    }
    book.save_review_state(&rev)?;
    Ok(rev)
}

#[tauri::command]
fn apply_ai_suggestions_batch(
    root: String,
    items: Vec<(u32, Suggestion)>,
) -> Result<(usize, usize, ReviewState), String> {
    let book = Project::open(Path::new(&root))?;
    let mut grouped: std::collections::BTreeMap<u32, Vec<Suggestion>> =
        std::collections::BTreeMap::new();
    for (page, sug) in items {
        grouped.entry(page).or_default().push(sug);
    }
    let mut pages_updated = 0usize;
    let mut applied_total = 0usize;
    let mut rev = book.review_state();

    for (page, list) in grouped {
        let current_opt = if book.is_standalone() {
            book.structure_config()
                .standalone_chapters
                .get((page as usize).saturating_sub(1))
                .map(|c| c.markdown.clone())
        } else {
            book.read_page(page)?
        };
        let Some(mut text) = current_opt else {
            continue;
        };
        let mut applied_on_page = 0usize;
        let mut applied_originals: Vec<String> = Vec::new();
        for s in list {
            if text.matches(&s.original).count() == 1 {
                text = text.replacen(&s.original, &s.replacement, 1);
                applied_on_page += 1;
                applied_originals.push(s.original);
            }
        }
        if applied_on_page > 0 {
            if book.is_standalone() {
                let mut structure = book.structure_config();
                if let Some(ch) = structure
                    .standalone_chapters
                    .get_mut((page as usize).saturating_sub(1))
                {
                    ch.markdown = text;
                    book.save_structure_config(&structure)?;
                }
            } else {
                book.save_page(page, &text)?;
            }
            pages_updated += 1;
            applied_total += applied_on_page;
            if let Some(existing) = rev.ai_suggestions.get_mut(&page) {
                existing.retain(|s| !applied_originals.contains(&s.original));
                if existing.is_empty() {
                    rev.ai_suggestions.remove(&page);
                }
            }
        }
    }
    book.save_review_state(&rev)?;
    Ok((pages_updated, applied_total, rev))
}

#[tauri::command]
async fn ai_suggest_structure(
    root: String,
    state: State<'_, AppState>,
) -> Result<Vec<StructureSuggestion>, String> {
    let data_dir = state.data_dir.clone();
    blocking(move || {
        let book = Project::open(Path::new(&root))?;
        let (_, blocks) = summarize_blocks(&book)?;
        let config = ai::load_config(&data_dir);
        let (provider, model) = resolve_text_role_target(
            &config,
            config.roles.structure.as_ref(),
            config.roles.proofread.as_ref(),
        )?;
        let inputs: Vec<(String, String)> = blocks
            .into_iter()
            .map(|b| (b.key, format!("({}) {}", b.kind, b.preview)))
            .collect();
        ai::suggest_structure(&provider, &model, &inputs)
    })
    .await
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let state = AppState::new().expect("failed to initialize TelystaScribe state");
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(state)
        .setup(|app| {
            // Auto-resume background queue if it was running when closed previously.
            let should_resume = app
                .state::<AppState>()
                .queue
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|q| q.plan.running);
            if should_resume {
                spawn_next_queue_task(app.handle().clone());
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_library,
            get_pdf_page_count,
            open_project,
            get_last_project,
            create_ocr_project,
            create_standalone_markdown_project,
            create_blank_epub_project,
            import_epub_project,
            delete_project,
            get_chunk_statuses,
            reset_ocr_chunk,
            reset_all_unfinished_chunks,
            import_ocr_job_dir,
            start_project_ocr,
            pause_project_ocr,
            abort_project_ocr,
            re_ocr_single_page,
            load_page_data,
            save_page_text,
            revert_page_to_ocr,
            save_page_boundary,
            toggle_page_reviewed,
            render_pdf_page_png,
            run_static_review,
            search_book,
            replace_book_all,
            get_book_studio_state,
            save_book_meta,
            save_structure_config,
            save_theme_css,
            set_book_cover,
            compile_page_preview,
            compile_chapter_preview,
            update_block_text,
            merge_block_with_next,
            merge_block_range,
            split_block,
            insert_block_after,
            delete_block,
            run_epub_preflight,
            save_standalone_chapters,
            publish_project_package,
            export_single_file,
            reveal_path,
            open_in_external_editor,
            get_queue_state,
            queue_add_pdfs,
            queue_add_project,
            queue_configure,
            queue_start,
            queue_pause,
            queue_task_action,
            get_ai_presets,
            get_ai_config,
            save_ai_config,
            save_provider_key,
            delete_provider_key,
            save_paddle_key,
            save_custom_ocr_key,
            test_ai_provider,
            ai_proofread_page,
            start_book_ai_proofread,
            pause_book_ai_proofread,
            save_page_ai_suggestions,
            apply_ai_suggestions_batch,
            ai_suggest_structure,
        ])
        .run(tauri::generate_context!())
        .expect("error while running TelystaScribe");
}
