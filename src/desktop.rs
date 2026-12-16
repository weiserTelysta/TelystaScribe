use crate::pdf::{self, RenderedPage};
use crate::project::{self, Progress, Project, ViewState};
use crate::reading::Boundary;
use crate::{production, queue};
mod tasks;
use rfd::{AsyncFileDialog, FileHandle};
use slint::{
    CloseRequestResponse, ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode,
};
use std::cell::RefCell;
use std::fs;
use std::future::Future;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

slint::include_modules!();

struct Document {
    project: Project,
    index: usize,
    vertical: bool,
    unwritten: Option<String>,
}

#[derive(Default)]
struct State {
    draft: Option<(PathBuf, u32)>,
    document: Option<Document>,
    preview_request: u64,
}

enum Event {
    PdfPicked(PathBuf, Result<u32, String>),
    ProjectOpened(Result<Project, String>),
    Preview(u64, Result<RenderedPage, String>),
    Progress(Progress),
    Finished(Result<(), String>),
    Exported(PathBuf, Result<(), String>),
    Imported(queue::Import),
    BatchProgress(Progress),
    BatchFinished(Result<Option<production::Output>, String>),
}

struct Controller {
    ui: slint::Weak<Workspace>,
    state: RefCell<State>,
    data: PathBuf,
    send: Sender<Event>,
    queue: Option<RefCell<queue::Queue>>,
    worker: RefCell<Option<tasks::Worker>>,
}

pub fn run(project_root: Option<PathBuf>) -> Result<(), String> {
    let data = std::env::var_os("TELYSTA_DATA_DIR")
        .map(PathBuf::from)
        .or_else(|| dirs::data_local_dir().map(|directory| directory.join("TelystaScribe")))
        .ok_or("找不到本地应用数据目录。")?;
    run_with_data(project_root, data)
}

fn run_with_data(project_root: Option<PathBuf>, data: PathBuf) -> Result<(), String> {
    let ui = Workspace::new().map_err(|error| error.to_string())?;
    let font = if cfg!(target_os = "macos") {
        "PingFang SC"
    } else if cfg!(target_os = "windows") {
        "Microsoft YaHei UI"
    } else {
        "Noto Sans CJK SC"
    };
    ui.set_ui_font(font.into());
    let queue = match queue::Queue::open(&data) {
        Ok(q) => Some(RefCell::new(q)),
        Err(error) => {
            ui.set_status(format!("任务中心不可用。{error}").into());
            ui.set_status_error(true);
            None
        }
    };
    ui.set_queue_enabled(queue.is_some());
    let (send, receive) = mpsc::channel();
    let controller = Rc::new(Controller {
        ui: ui.as_weak(),
        state: RefCell::default(),
        queue,
        worker: RefCell::default(),
        data,
        send,
    });
    install_callbacks(&ui, &controller);

    let timer = Timer::default();
    let app = controller.clone();
    timer.start(TimerMode::Repeated, Duration::from_millis(30), move || {
        for event in receive.try_iter() {
            app.handle(event);
        }
    });
    let last = project_root.or_else(|| {
        let bytes = fs::read(controller.data.join("last-project.json")).ok()?;
        serde_json::from_slice(&bytes).ok()
    });
    if !controller.restore_queue(last.is_none())
        && let Some(root) = last
    {
        controller.open_project(root);
    }
    ui.run().map_err(|error| error.to_string())
}

macro_rules! bind {
    ($ui:expr, $controller:expr, $callback:ident, |$app:ident $(, $arg:ident)*| $body:expr) => {{
        let $app = $controller.clone();
        $ui.$callback(move |$($arg),*| $body);
    }};
}

fn install_callbacks(ui: &Workspace, controller: &Rc<Controller>) {
    bind!(ui, controller, on_pick_books, |app| app.pick_books());
    bind!(ui, controller, on_review_step, |app, forward| app
        .review_step(forward));
    bind!(ui, controller, on_add_current, |app| app.add_current());
    bind!(ui, controller, on_queue_toggle, |app| app.queue_toggle());
    bind!(ui, controller, on_pick_destination, |app| app
        .pick_destination());
    bind!(ui, controller, on_task_action, |app, index, action| app
        .task_action(index, action.as_str()));
    bind!(ui, controller, on_pick_pdf, |app| app.pick_pdf());
    bind!(ui, controller, on_pick_project, |app| app.pick_project());
    bind!(ui, controller, on_cancel_import, |app| app.cancel_import());
    bind!(ui, controller, on_create_project, |app, title, pages| app
        .create_project(title.as_str(), pages.as_str()));
    bind!(ui, controller, on_pick_ocr_result, |app| app
        .pick_ocr_result());
    bind!(ui, controller, on_run_ocr, |app| app.start_ocr());
    bind!(ui, controller, on_check_credential, |app| app
        .window()
        .set_token_saved(read_credential().is_ok()));
    bind!(ui, controller, on_save_token, |app, token| app
        .save_credential(token.as_str()));
    bind!(ui, controller, on_export_book, |app| app.export(false));
    bind!(ui, controller, on_export_markdown, |app| app.export(true));
    bind!(ui, controller, on_set_boundary, |app, index| app
        .set_boundary(index));
    bind!(ui, controller, on_step_page, |app, offset| app
        .step_page(offset));
    bind!(ui, controller, on_goto_page, |app, page| app
        .goto_page(page.as_str()));
    bind!(ui, controller, on_save_text, |app, text| app
        .save_text(text.to_string()));
    bind!(ui, controller, on_change_writing_mode, |app, vertical| app
        .set_writing_mode(vertical));
    let app = controller.clone();
    ui.window().on_close_requested(move || {
        if app.flush_text() {
            CloseRequestResponse::HideWindow
        } else {
            CloseRequestResponse::KeepWindowShown
        }
    });
}

impl Controller {
    fn window(&self) -> Workspace {
        self.ui.unwrap()
    }

    fn status(&self, text: impl Into<slint::SharedString>, error: bool) {
        let ui = self.window();
        ui.set_status(text.into());
        ui.set_status_error(error);
    }

    fn can_switch(&self) -> bool {
        let ui = self.window();
        !ui.get_busy() && !ui.get_ocr_active() && self.flush_text()
    }

    fn choose_file<F: Future<Output = Option<FileHandle>> + 'static>(
        self: &Rc<Self>,
        choose: impl FnOnce(AsyncFileDialog) -> F + 'static,
        selected: impl FnOnce(&Self, PathBuf) + 'static,
    ) {
        let ui = self.window();
        let parent = ui.window().window_handle();
        let controller = Rc::downgrade(self);
        ui.set_busy(true);
        let task = slint::spawn_local(async move {
            let path = choose(AsyncFileDialog::new().set_parent(&parent)).await;
            if let Some(controller) = controller.upgrade() {
                controller.window().set_busy(false);
                if let Some(path) = path {
                    selected(&controller, path.path().to_owned());
                }
            }
        });
        if let Err(error) = task {
            ui.set_busy(false);
            self.status(format!("无法打开文件对话框。{error}"), true);
        }
    }

    fn pick_pdf(self: &Rc<Self>) {
        if !self.can_switch() {
            return;
        }
        self.choose_file(
            |dialog| dialog.add_filter("PDF", &["pdf"]).pick_file(),
            |controller, path| {
                controller.window().set_busy(true);
                controller.status("正在读取 PDF 页数。", false);
                let send = controller.send.clone();
                std::thread::spawn(move || {
                    let count = pdf::page_count(&path);
                    let _ = send.send(Event::PdfPicked(path, count));
                });
            },
        );
    }

    fn pick_project(self: &Rc<Self>) {
        if !self.can_switch() {
            return;
        }
        let directory = self.data.join("projects");
        self.choose_file(
            move |dialog| dialog.set_directory(directory).pick_folder(),
            Self::open_project,
        );
    }

    fn open_project(&self, path: PathBuf) {
        self.window().set_busy(true);
        self.status("正在打开项目。", false);
        let send = self.send.clone();
        std::thread::spawn(move || {
            let _ = send.send(Event::ProjectOpened(Project::open(&path)));
        });
    }

    fn cancel_import(&self) {
        self.state.borrow_mut().draft = None;
        self.window().set_has_import(false);
        self.status("已取消导入。", false);
    }

    fn create_project(&self, title: &str, pages: &str) {
        let Some((source, count)) = self.state.borrow().draft.clone() else {
            return;
        };
        let pages = match project::page_ranges(pages, count) {
            Ok(pages) => pages,
            Err(error) => {
                self.status(error, true);
                return;
            }
        };
        let title = title.trim().to_owned();
        if title.is_empty() {
            self.status("请填写书名。", true);
            return;
        }
        let directory = self.data.join("projects");
        self.window().set_busy(true);
        self.status("正在创建项目。", false);
        let send = self.send.clone();
        std::thread::spawn(move || {
            let make_project = || {
                fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
                let folder = tempfile::Builder::new()
                    .prefix("book-")
                    .tempdir_in(&directory)
                    .map_err(|error| error.to_string())?;
                let project = Project::create(folder.path(), &source, count, pages, title)?;
                let _ = folder.keep();
                Ok(project)
            };
            let _ = send.send(Event::ProjectOpened(make_project()));
        });
    }

    fn set_project(&self, project: Project) {
        let view = project.view_state();
        let index = project.pages.binary_search(&view.page).unwrap_or(0);
        let auto_resume = self
            .queue
            .as_ref()
            .is_some_and(|q| !q.borrow().plan.tasks.iter().any(|t| t.root == project.root))
            && project.has_ocr_history()
            && project.completed_pages() < project.pages.len() as u32;
        let mut state = self.state.borrow_mut();
        state.draft = None;
        state.document = Some(Document {
            project: project.clone(),
            index,
            vertical: view.vertical,
            unwritten: None,
        });
        drop(state);
        let ui = self.window();
        ui.set_has_import(false);
        ui.set_project_title(project.title.clone().into());
        ui.set_has_project(true);
        ui.set_writing_mode(i32::from(view.vertical));
        if let Ok(bytes) = serde_json::to_vec(&project.root) {
            if let Err(error) =
                project::write_atomic(&self.data.join("last-project.json"), &bytes, true)
            {
                self.status(format!("已打开项目。无法记录上次打开的位置。{error}"), true);
            } else {
                self.status("项目已打开。", false);
            }
        }
        self.refresh_progress(None);
        self.display_page();
        if auto_resume {
            self.start_ocr();
        }
    }

    fn pick_ocr_result(self: &Rc<Self>) {
        let Some(project) = self.current_project() else {
            return;
        };
        self.choose_file(
            |dialog| dialog.add_filter("OCR 任务", &["json"]).pick_file(),
            move |controller, file| {
                if file.file_name().is_none_or(|name| name != "job.json") {
                    controller.status("请选择与原稿对应的 job.json。", true);
                    return;
                }
                let Some(directory) = file.parent().map(PathBuf::from) else {
                    controller.status("找不到 OCR 任务文件目录。", true);
                    return;
                };
                controller.window().set_busy(true);
                controller.status("正在载入现有 OCR 结果。", false);
                let send = controller.send.clone();
                std::thread::spawn(move || {
                    let _ = send.send(Event::Finished(project.import_result(&directory)));
                });
            },
        );
    }

    fn current_project(&self) -> Option<Project> {
        self.state
            .borrow()
            .document
            .as_ref()
            .map(|book| book.project.clone())
    }

    fn start_ocr(&self) {
        let ui = self.window();
        if ui.get_ocr_active() || ui.get_busy() {
            return;
        }
        let Some(project) = self.current_project() else {
            return;
        };
        let credential = read_credential();
        ui.set_token_saved(credential.is_ok());
        if credential.is_err() {
            ui.set_show_credentials(true);
        }
        let token = match credential {
            Ok(token) => Some(token),
            Err(error) if !project.has_ocr_history() => {
                self.status(error, true);
                return;
            }
            Err(_) => None,
        };
        ui.set_ocr_active(true);
        let send = self.send.clone();
        std::thread::spawn(move || {
            let result = project
                .run_ocr(
                    token.as_deref(),
                    crate::scheduler::DEFAULT_LIMIT,
                    &std::sync::atomic::AtomicBool::new(false),
                    |progress| {
                        let _ = send.send(Event::Progress(progress));
                    },
                )
                .map(|_| ());
            let _ = send.send(Event::Finished(result));
        });
    }

    fn save_credential(&self, token: &str) {
        if self.window().get_ocr_active() {
            return;
        }
        let result = crate::paddle::authorization(token).and_then(|_| {
            keyring_entry()?
                .set_password(token.trim())
                .map_err(|error| format!("系统凭据保存失败。{error}"))
        });
        match result {
            Ok(()) => {
                self.window().set_token_saved(true);
                self.status("PaddleOCR 凭据已存入系统凭据库。", false);
            }
            Err(error) => self.status(error, true),
        }
    }

    fn step_page(&self, offset: i32) {
        let index = self
            .state
            .borrow()
            .document
            .as_ref()
            .and_then(|book| book.index.checked_add_signed(offset as isize));
        if let Some(index) = index {
            self.show_page(index);
        }
    }

    fn goto_page(&self, raw: &str) {
        let index = raw.trim().parse::<u32>().ok().and_then(|number| {
            self.state
                .borrow()
                .document
                .as_ref()?
                .project
                .pages
                .binary_search(&number)
                .ok()
        });
        if let Some(index) = index {
            self.show_page(index);
        } else {
            self.status("请输入项目已选的原 PDF 页码。", true);
            if let Some(book) = self.state.borrow().document.as_ref() {
                self.window()
                    .set_page_number(book.project.pages[book.index].to_string().into());
            }
        }
    }

    fn show_page(&self, index: usize) {
        if !self.flush_text() {
            return;
        }
        {
            let mut state = self.state.borrow_mut();
            let Some(book) = state.document.as_mut() else {
                return;
            };
            if index >= book.project.pages.len() {
                return;
            }
            if book.index == index {
                self.window()
                    .set_page_number(book.project.pages[index].to_string().into());
                return;
            }
            book.index = index;
        }
        self.persist_view();
        self.display_page();
    }

    fn display_page(&self) {
        let (request, source, page, index, total) = {
            let mut state = self.state.borrow_mut();
            state.preview_request = state.preview_request.wrapping_add(1);
            let request = state.preview_request;
            let Some(book) = state.document.as_ref() else {
                return;
            };
            (
                request,
                book.project.source.clone(),
                book.project.pages[book.index],
                book.index,
                book.project.pages.len(),
            )
        };
        let ui = self.window();
        ui.set_page_number(page.to_string().into());
        self.refresh_review();
        ui.set_can_previous(index > 0);
        ui.set_can_next(index + 1 < total);
        ui.set_has_preview(false);
        ui.set_preview_status("正在载入原页。".into());
        self.refresh_editor();
        ui.set_page_label(format!("原第 {page} 页 · 选页 {}/{}", index + 1, total).into());
        let send = self.send.clone();
        std::thread::spawn(move || {
            let rendered = pdf::render_page(&source, page);
            let _ = send.send(Event::Preview(request, rendered));
        });
    }

    fn refresh_editor(&self) {
        let state = self.state.borrow();
        let Some(book) = state.document.as_ref() else {
            return;
        };
        let ui = self.window();
        let number = book.project.pages[book.index];
        let previous = number
            .checked_sub(1)
            .filter(|n| book.index > 0 && book.project.pages[book.index - 1] == *n)
            .and_then(|n| book.project.read_page(n).ok().flatten())
            .unwrap_or_default();
        let tail = previous.trim_end();
        let start = tail.char_indices().rev().nth(19).map_or(0, |(pos, _)| pos);
        ui.set_previous_tail(tail[start..].replace(['\n', '\r'], " ").into());
        match book.project.boundary(number) {
            Ok(value) => ui.set_boundary(value as i32),
            Err(error) => {
                ui.set_boundary(0);
                self.status(error, true);
            }
        }
        let result = book.project.read_page(number);
        match result {
            Ok(text) => {
                let has_text = text.is_some();
                ui.set_document_text(book.unwritten.clone().or(text).unwrap_or_default().into());
                ui.set_page_pending(!has_text);
                ui.set_page_editable(has_text);
                let status = if book.unwritten.is_some() {
                    "尚未保存"
                } else if book.project.is_edited(number) {
                    "校对稿已保存"
                } else if has_text {
                    "编辑自动保存"
                } else {
                    "等待本页识别"
                };
                ui.set_edit_status(status.into());
            }
            Err(error) => {
                ui.set_document_text("".into());
                ui.set_page_editable(false);
                ui.set_edit_status("校对稿读取失败".into());
                self.status(error, true);
            }
        }
    }

    fn save_text(&self, text: String) {
        if let Some(book) = self.state.borrow_mut().document.as_mut() {
            book.unwritten = Some(text);
        }
        self.flush_text();
    }

    fn flush_text(&self) -> bool {
        let mut state = self.state.borrow_mut();
        let Some(book) = state.document.as_mut() else {
            return true;
        };
        let Some(text) = &book.unwritten else {
            return true;
        };
        match book.project.save_page(book.project.pages[book.index], text) {
            Ok(()) => {
                book.unwritten = None;
                self.window().set_edit_status("校对稿已保存".into());
                true
            }
            Err(error) => {
                self.window().set_edit_status("尚未保存".into());
                self.status(format!("保存校对稿失败。{error}"), true);
                false
            }
        }
    }

    fn set_boundary(&self, index: i32) {
        let state = self.state.borrow();
        let Some(book) = state.document.as_ref() else {
            return;
        };
        let number = book.project.pages[book.index];
        let value = match index {
            1 => Boundary::Join,
            2 => Boundary::Separate,
            _ => Boundary::Auto,
        };
        if let Err(error) = book.project.save_boundary(number, value) {
            self.window()
                .set_boundary(book.project.boundary(number).unwrap_or_default() as i32);
            self.status(format!("无法保存接段设置。{error}"), true);
        } else {
            self.status("接段设置已保存，导出时应用于相邻正文或注文。", false);
        }
    }

    fn set_writing_mode(&self, vertical: bool) {
        self.window().set_writing_mode(i32::from(vertical));
        if let Some(book) = self.state.borrow_mut().document.as_mut() {
            book.vertical = vertical;
        }
        self.persist_view();
    }

    fn persist_view(&self) {
        if let Some(book) = self.state.borrow().document.as_ref()
            && let Err(error) = book.project.save_view_state(&ViewState {
                page: book.project.pages[book.index],
                vertical: book.vertical,
            })
        {
            self.status(format!("无法保存阅读位置。{error}"), true);
        }
    }

    fn refresh_progress(&self, progress: Option<Progress>) {
        let Some(project) = self.current_project() else {
            return;
        };
        let progress = progress.unwrap_or_else(|| Progress {
            done: project.completed_pages(),
            total: project.pages.len() as u32,
            message: String::new(),
        });
        let ui = self.window();
        ui.set_progress(progress.done as f32 / progress.total.max(1) as f32);
        let label = if progress.message.is_empty() {
            format!("{}/{} 页已保存", progress.done, progress.total)
        } else {
            format!(
                "{}/{} 页已保存 · {}",
                progress.done, progress.total, progress.message
            )
        };
        ui.set_progress_label(label.into());
        ui.set_can_export(progress.done == progress.total);
        ui.set_has_ocr_history(project.has_ocr_history());
        if ui.get_page_pending() {
            let ready = self.state.borrow().document.as_ref().is_some_and(|book| {
                matches!(
                    book.project.read_page(book.project.pages[book.index]),
                    Ok(Some(_))
                )
            });
            if ready {
                self.refresh_editor();
            }
        }
    }

    fn export(self: &Rc<Self>, markdown: bool) {
        if !self.can_switch() {
            return;
        }
        let Some(project) = self.current_project() else {
            return;
        };
        let vertical = self.window().get_writing_mode() == 1;
        let (format, extension, label) = if markdown {
            ("Markdown", "zip", "分章 Markdown")
        } else if vertical {
            ("EPUB", "epub", "竖排")
        } else {
            ("EPUB", "epub", "横排")
        };
        let title = project
            .title
            .replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], " ");
        self.choose_file(
            move |dialog| {
                dialog
                    .add_filter(format, &[extension])
                    .set_file_name(format!("{title}（{label}）.{extension}"))
                    .save_file()
            },
            move |controller, path| {
                let path = ensure_extension(path, extension);
                controller.window().set_busy(true);
                controller.status(format!("正在整理章节并导出 {format}。"), false);
                let send = controller.send.clone();
                std::thread::spawn(move || {
                    let result = if markdown {
                        project.export_markdown(&path)
                    } else {
                        project.export(&path, vertical)
                    };
                    let _ = send.send(Event::Exported(path, result));
                });
            },
        );
    }

    fn handle(&self, event: Event) {
        let ui = self.window();
        match event {
            Event::Imported(import) => self.imported(import),
            Event::BatchProgress(progress) => self.batch_progress(progress),
            Event::BatchFinished(outcome) => self.batch_finished(outcome),
            Event::PdfPicked(path, result) => {
                ui.set_busy(false);
                match result {
                    Ok(count) => {
                        let title = path
                            .file_stem()
                            .map(|value| value.to_string_lossy().to_string())
                            .unwrap_or_default();
                        ui.set_import_title(format!("{title} · {count} 页").into());
                        ui.set_import_book_title(title.into());
                        ui.set_import_range("".into());
                        ui.set_has_import(true);
                        self.state.borrow_mut().draft = Some((path, count));
                        self.status("选择需要识别和导出的原稿页。", false);
                    }
                    Err(error) => self.status(error, true),
                }
            }
            Event::ProjectOpened(result) => {
                ui.set_busy(false);
                match result {
                    Ok(project) => self.set_project(project),
                    Err(error) => self.status(error, true),
                }
            }
            Event::Preview(request, result) => {
                if self.state.borrow().preview_request != request {
                    return;
                }
                match result {
                    Ok(page) => {
                        let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
                            &page.rgba,
                            page.width,
                            page.height,
                        );
                        ui.set_aspect(page.width as f32 / page.height.max(1) as f32);
                        ui.set_page_preview(Image::from_rgba8(buffer));
                        ui.set_has_preview(true);
                    }
                    Err(error) => ui.set_preview_status(error.into()),
                }
            }
            Event::Progress(progress) => self.refresh_progress(Some(progress)),
            Event::Finished(result) => {
                ui.set_busy(false);
                ui.set_ocr_active(false);
                self.refresh_progress(None);
                match result {
                    Ok(()) => self.status("OCR 结果已保存，可以逐页校对。", false),
                    Err(error) => self.status(error, true),
                }
            }
            Event::Exported(path, result) => {
                ui.set_busy(false);
                match result {
                    Ok(()) => self.status(format!("已导出至 {}", path.display()), false),
                    Err(error) => self.status(format!("无法导出。{error}"), true),
                }
            }
        }
    }
}

fn ensure_extension(path: PathBuf, extension: &str) -> PathBuf {
    if path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
    {
        return path;
    }
    let mut filename = path.into_os_string();
    filename.push(format!(".{extension}"));
    filename.into()
}

fn keyring_entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new("TelystaScribe", "PaddleOCR AI Studio")
        .map_err(|error| format!("无法访问系统凭据库。{error}"))
}

fn read_credential() -> Result<String, String> {
    keyring_entry()?
        .get_password()
        .map_err(|error| match error {
            keyring::Error::NoEntry => "请在 OCR 凭据中粘贴 AI Studio 的 Access Token。".into(),
            other => format!("无法读取 OCR 凭据。{other}"),
        })
}
