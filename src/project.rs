use crate::reading::{Boundary, Layout, Page};
use crate::{epub, paddle, pdf, scheduler};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const FORMAT: u32 = 1;
const CHUNK_PAGES: usize = 24;
const METADATA: &str = "project.json";

#[derive(Clone, Serialize, Deserialize)]
pub struct Project {
    #[serde(skip)]
    pub root: PathBuf,
    pub source: PathBuf,
    pub page_count: u32,
    pub pages: Vec<u32>,
    pub title: String,
    format: u32,
    identity: String,
    pub(crate) fingerprint: String,
    #[serde(default = "default_source_kind")]
    pub source_kind: String,
}

fn default_source_kind() -> String {
    "ocr".into()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectSummary {
    pub root: PathBuf,
    pub title: String,
    pub author: String,
    pub source_kind: String,
    pub total_pages: u32,
    pub completed_pages: u32,
    pub reviewed_pages: u32,
    pub vertical: bool,
    pub profile: crate::reading::BookProfile,
    pub has_cover: bool,
    pub has_ocr_history: bool,
    pub modified_epoch: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChunkStatus {
    pub index: usize,
    pub start_page: u32,
    pub end_page: u32,
    pub page_count: usize,
    pub completed_pages: usize,
    pub state: String,
    pub job_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchMatch {
    pub page: u32,
    pub chapter_title: Option<String>,
    pub count: usize,
    pub snippet: String,
}

#[derive(Clone)]
pub struct Progress {
    pub done: u32,
    pub total: u32,
    pub message: String,
}

#[derive(Default, Serialize, Deserialize)]
pub struct ViewState {
    pub page: u32,
    pub vertical: bool,
}

impl Project {
    pub fn create(
        root: &Path,
        source: &Path,
        page_count: u32,
        pages: Vec<u32>,
        title: String,
    ) -> Result<Self, String> {
        validate_pages(&pages, page_count)?;
        if title.trim().is_empty() {
            return Err("请填写书名。".into());
        }
        let source = source
            .canonicalize()
            .map_err(|error| format!("找不到原 PDF。{error}"))?;
        fs::create_dir_all(root).map_err(|error| error.to_string())?;
        let root = root.canonicalize().map_err(|error| error.to_string())?;
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|error| error.to_string())?;
        let identity = format!(
            "{:x}",
            Sha256::digest(format!("{}:{}", root.display(), timestamp.as_nanos()))
        );
        let project = Self {
            root,
            fingerprint: file_hash(&source)?,
            source,
            pages,
            page_count,
            title: title.trim().to_owned(),
            identity,
            format: FORMAT,
            source_kind: "ocr".into(),
        };
        let bytes = serde_json::to_vec_pretty(&project).map_err(|error| error.to_string())?;
        write_atomic(&project.root.join(METADATA), &bytes, false)?;
        Ok(project)
    }

    pub fn create_standalone(root: &Path, title: String, chapter_count: u32) -> Result<Self, String> {
        if title.trim().is_empty() {
            return Err("请填写书名。".into());
        }
        fs::create_dir_all(root).map_err(|error| error.to_string())?;
        let root = root.canonicalize().map_err(|error| error.to_string())?;
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|error| error.to_string())?;
        let identity = format!(
            "{:x}",
            Sha256::digest(format!("standalone:{}:{}", root.display(), timestamp.as_nanos()))
        );
        let count = chapter_count.max(1);
        let project = Self {
            root: root.clone(),
            fingerprint: identity.clone(),
            source: root.join("standalone"),
            pages: (1..=count).collect(),
            page_count: count,
            title: title.trim().to_owned(),
            identity,
            format: FORMAT,
            source_kind: "standalone".into(),
        };
        let bytes = serde_json::to_vec_pretty(&project).map_err(|error| error.to_string())?;
        write_atomic(&project.root.join(METADATA), &bytes, false)?;
        Ok(project)
    }

    pub fn open(root: &Path) -> Result<Self, String> {
        let root = root
            .canonicalize()
            .map_err(|error| format!("无法打开项目目录。{error}"))?;
        let bytes =
            fs::read(root.join(METADATA)).map_err(|error| format!("找不到项目文件。{error}"))?;
        let mut project: Self =
            serde_json::from_slice(&bytes).map_err(|error| format!("项目文件无效。{error}"))?;
        if project.format != FORMAT
            || project.identity.len() != 64
            || !project
                .identity
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
        {
            return Err("项目版本无效或暂不支持。".into());
        }
        validate_pages(&project.pages, project.page_count)?;
        if project.source == Path::new("source.pdf") || project.source == Path::new("standalone") {
            project.source = root.join(&project.source);
        }
        project.root = root;
        project.recover_layout_snapshot()?;
        project.recover_edit()?;
        Ok(project)
    }

    pub fn view_state(&self) -> ViewState {
        fs::read(self.root.join("view.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save_view_state(&self, view: &ViewState) -> Result<(), String> {
        let bytes = serde_json::to_vec(view).map_err(|error| error.to_string())?;
        write_atomic(&self.root.join("view.json"), &bytes, true)
    }

    pub fn read_page(&self, page: u32) -> Result<Option<String>, String> {
        self.require_page(page)?;
        let edited = self.edited_path(page);
        match fs::read_to_string(edited) {
            Ok(text) => Ok(Some(text)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => self.original_markdown(page),
            Err(error) => Err(format!("无法读取校对稿。{error}")),
        }
    }

    pub fn original_markdown(&self, page: u32) -> Result<Option<String>, String> {
        match fs::read_to_string(self.page_path(page).join("ocr.md")) {
            Ok(text) => Ok(Some(text)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("无法读取识别稿。{error}")),
        }
    }

    pub fn revert_page_to_ocr(&self, page: u32) -> Result<(), String> {
        self.require_page(page)?;
        let raw=self.original_markdown(page)?.ok_or("本页没有原始识别稿。")?;
        let before=self.read_page(page)?.ok_or("无法读取校对稿。")?;
        self.commit_text("还原原始 OCR",vec![(page,before,raw)])
    }

    pub fn save_page(&self, page: u32, text: &str) -> Result<(), String> {
        self.require_page(page)?;
        if !self.page_path(page).join("ocr.md").is_file() {
            return Err("本页识别结果尚未返回。".into());
        }
        self.commit_text("人工校对",vec![(page,self.read_page(page)?.unwrap_or_default(),text.to_string())])
    }

    pub fn is_edited(&self, page: u32) -> bool {
        self.edited_path(page).is_file()
            && self.read_page(page).ok() != self.original_markdown(page).ok()
    }

    pub fn assets_dir(&self, page: u32) -> Option<PathBuf> {
        let path = self.page_path(page).join("resources");
        path.is_dir().then_some(path)
    }

    pub fn completed_pages(&self) -> u32 {
        self.pages
            .iter()
            .filter(|page| self.page_path(**page).join("ocr.md").is_file())
            .count() as u32
    }

    pub fn has_ocr_history(&self) -> bool {
        self.root.join("ocr").is_dir()
    }

    pub fn export(&self, destination: &Path, vertical: bool) -> Result<(), String> {
        let pages = self.studio_pages()?;
        let meta = self.book_meta();
        let structure = self.structure_config();
        let css = self.theme_css();
        epub::export_epub_full(
            destination,
            &meta,
            &css,
            Some(&structure.block_overrides),
            vertical,
            &pages,
            Some(&self.root),
        )
    }

    pub fn export_markdown(&self, destination: &Path) -> Result<(), String> {
        let pages = self.studio_pages()?;
        let meta = self.book_meta();
        let structure = self.structure_config();
        epub::export_markdown_full(destination, &meta, Some(&structure.block_overrides), &pages)
    }

    pub fn chunk_statuses(&self) -> Vec<ChunkStatus> {
        if self.is_standalone() {
            return Vec::new();
        }
        self.pages
            .chunks(CHUNK_PAGES)
            .enumerate()
            .map(|(index, chunk)| {
                let dir = self.root.join("ocr").join(format!("chunk-{index:05}"));
                let completed = chunk
                    .iter()
                    .filter(|p| self.page_path(**p).join("ocr.md").is_file())
                    .count();
                let job_id = paddle::read_job(&dir).ok().map(|j| j.job_id().to_owned());
                let state = if completed == chunk.len() {
                    "completed"
                } else if dir.join("result").is_dir() {
                    "downloaded"
                } else if dir.join("job.json").is_file() {
                    "submitted"
                } else if dir.join("submission-started").is_file() {
                    "unconfirmed"
                } else if dir.join("split").is_file() {
                    "split"
                } else {
                    "pending"
                };
                ChunkStatus {
                    index,
                    start_page: chunk[0],
                    end_page: chunk[chunk.len() - 1],
                    page_count: chunk.len(),
                    completed_pages: completed,
                    state: state.into(),
                    job_id,
                }
            })
            .collect()
    }

    /// Explicitly resets a stuck/failed OCR chunk directory so the next OCR run can cleanly resubmit it.
    /// Already adopted `pages/*/ocr.md` and `edits/*` are never modified.
    pub fn reset_chunk(&self, chunk_index: usize) -> Result<(), String> {
        let _lock = self.lock()?;
        let total_chunks = self.pages.len().div_ceil(CHUNK_PAGES);
        if chunk_index >= total_chunks {
            return Err("批次编号超出范围。".into());
        }
        let dir = self.root.join("ocr").join(format!("chunk-{chunk_index:05}"));
        if dir.exists() {
            fs::remove_dir_all(&dir).map_err(|e| format!("无法重置该批次状态。{e}"))?;
        }
        Ok(())
    }

    /// Runs OCR page-by-page using a configured multimodal AI Vision provider instead of PaddleOCR.
    /// Already recognized pages are skipped; supports pausing between pages cleanly.
    pub fn run_vision_ocr(
        &self,
        provider: &crate::ai::ProviderConfig,
        model: &str,
        pause: &AtomicBool,
        report: impl Fn(Progress),
    ) -> Result<scheduler::Outcome, String> {
        let _lock = self.lock()?;
        if file_hash(&self.source)? != self.fingerprint {
            return Err("原 PDF 的内容已变化。请用这份文件创建新项目。".into());
        }
        let pending: Vec<u32> = self
            .pages
            .iter()
            .copied()
            .filter(|p| !self.page_path(*p).join("ocr.md").is_file())
            .collect();
        for page in pending {
            if pause.load(Ordering::Acquire) {
                return Ok(scheduler::Outcome::Paused);
            }
            self.report(format!("AI 视觉 OCR · 正在渲染原第 {page} 页"), &report);
            let rendered = pdf::render_page(&self.source, page)?;
            let png = crate::ai::encode_rgba_png(rendered.width, rendered.height, &rendered.rgba, 1600);
            if pause.load(Ordering::Acquire) {
                return Ok(scheduler::Outcome::Paused);
            }
            self.report(
                format!("AI 视觉 OCR ({model}) · 正在识别原第 {page} 页"),
                &report,
            );
            let text = crate::ai::ocr_page_with_vision(provider, model, page, &png)?;
            self.save_raw_ocr_page(page, &text)?;
            self.report(format!("AI 视觉 OCR · 原第 {page} 页已保存"), &report);
        }
        Ok(if pause.load(Ordering::Acquire) {
            scheduler::Outcome::Paused
        } else {
            scheduler::Outcome::Complete
        })
    }

    /// Re-runs single-page OCR via a configured multimodal AI Vision model, replacing raw ocr.md
    /// while keeping any user edits in `edits/{page}.md` untouched.
    pub fn run_custom_http_ocr(
        &self,
        ocr_cfg: &crate::ai::OcrConfig,
        pause: &AtomicBool,
        report: impl Fn(Progress),
    ) -> Result<scheduler::Outcome, String> {
        let _lock = self.lock()?;
        self.report("正在检查原 PDF", &report);
        if file_hash(&self.source)? != self.fingerprint {
            return Err("原 PDF 的内容已变化。请用这份文件创建新项目。".into());
        }
        let pending: Vec<u32> = self
            .pages
            .iter()
            .copied()
            .filter(|page| !self.page_path(*page).join("ocr.md").is_file())
            .collect();
        for (idx, page) in pending.iter().enumerate() {
            if pause.load(Ordering::Acquire) {
                return Ok(scheduler::Outcome::Paused);
            }
            self.report(
                format!(
                    "自定义 OCR · 正在渲染原第 {page} 页（{}/{}）",
                    idx + 1,
                    pending.len()
                ),
                &report,
            );
            let rendered = pdf::render_page(&self.source, *page)?;
            let png =
                crate::ai::encode_rgba_png(rendered.width, rendered.height, &rendered.rgba, 1600);
            if pause.load(Ordering::Acquire) {
                return Ok(scheduler::Outcome::Paused);
            }
            self.report(
                format!(
                    "自定义 OCR · 正在识别原第 {page} 页（{}/{}）",
                    idx + 1,
                    pending.len()
                ),
                &report,
            );
            let text = crate::ai::ocr_page_with_custom_http(ocr_cfg, *page, &png)?;
            self.save_raw_ocr_page(*page, &text)?;
            self.report(format!("原第 {page} 页 · 已保存"), &report);
        }
        Ok(scheduler::Outcome::Complete)
    }

    pub fn re_ocr_page_with_custom_http(
        &self,
        page: u32,
        ocr_cfg: &crate::ai::OcrConfig,
        report: impl Fn(Progress),
    ) -> Result<(), String> {
        let _lock = self.lock()?;
        self.require_page(page)?;
        if file_hash(&self.source)? != self.fingerprint {
            return Err("原 PDF 的内容已变化。请用这份文件创建新项目。".into());
        }
        self.report(format!("自定义 OCR · 正在渲染原第 {page} 页"), &report);
        let rendered = pdf::render_page(&self.source, page)?;
        let png = crate::ai::encode_rgba_png(rendered.width, rendered.height, &rendered.rgba, 1600);
        self.report(format!("自定义 OCR · 正在识别原第 {page} 页"), &report);
        let text = crate::ai::ocr_page_with_custom_http(ocr_cfg, page, &png)?;
        self.save_raw_ocr_page(page, &text)?;
        self.report(format!("原第 {page} 页 · 自定义 OCR 重识已完成"), &report);
        Ok(())
    }

    pub fn re_ocr_page_with_vision(
        &self,
        page: u32,
        provider: &crate::ai::ProviderConfig,
        model: &str,
        report: impl Fn(Progress),
    ) -> Result<(), String> {
        let _lock = self.lock()?;
        self.require_page(page)?;
        if file_hash(&self.source)? != self.fingerprint {
            return Err("原 PDF 的内容已变化。请用这份文件创建新项目。".into());
        }
        self.report(format!("AI 视觉重识 · 正在渲染原第 {page} 页"), &report);
        let rendered = pdf::render_page(&self.source, page)?;
        let png = crate::ai::encode_rgba_png(rendered.width, rendered.height, &rendered.rgba, 1600);
        self.report(
            format!("AI 视觉重识 ({model}) · 正在识别原第 {page} 页"),
            &report,
        );
        let text = crate::ai::ocr_page_with_vision(provider, model, page, &png)?;
        self.save_raw_ocr_page(page, &text)?;
        self.report(format!("原第 {page} 页 · AI 视觉重识已完成"), &report);
        Ok(())
    }

    fn save_raw_ocr_page(&self, page: u32, text: &str) -> Result<(), String> {
        let pages_dir = self.root.join("pages");
        fs::create_dir_all(&pages_dir).map_err(|e| e.to_string())?;
        let staging = tempfile::Builder::new()
            .prefix(".vocr-")
            .tempdir_in(&pages_dir)
            .map_err(|e| e.to_string())?;
        let layout = serde_json::to_vec(&Layout::default()).map_err(|e| e.to_string())?;
        write_atomic(&staging.path().join("layout.json"), &layout, false)?;
        write_atomic(&staging.path().join("ocr.md"), text.as_bytes(), false)?;
        let target = self.page_path(page);
        if target.exists() {
            let ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let backup = pages_dir.join(format!(".old-{page:05}-{ts}"));
            fs::rename(&target, &backup).map_err(|e| e.to_string())?;
            if let Err(err) = fs::rename(staging.path(), &target) {
                let _ = fs::rename(&backup, &target);
                return Err(format!("无法替换原第 {page} 页识别稿。{err}"));
            }
            let _ = fs::remove_dir_all(&backup);
        } else {
            fs::rename(staging.path(), &target).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Re-runs OCR for a single page into a fresh isolated job directory and updates `pages/{page}/ocr.md`.
    /// Existing user edits in `edits/{page}.md` are preserved unless the user reverts them.
    pub fn re_ocr_page(
        &self,
        page: u32,
        token: &str,
        report: impl Fn(Progress) + Sync,
    ) -> Result<(), String> {
        self.re_ocr_page_with_endpoint(page, Some(token), &paddle::Endpoint::default(), report)
    }

    pub fn re_ocr_page_with_endpoint(
        &self,
        page: u32,
        token: Option<&str>,
        endpoint: &paddle::Endpoint,
        report: impl Fn(Progress) + Sync,
    ) -> Result<(), String> {
        let _lock = self.lock()?;
        self.require_page(page)?;
        if file_hash(&self.source)? != self.fingerprint {
            return Err("原 PDF 的内容已变化。请用这份文件创建新项目。".into());
        }
        let authorization = token.map(paddle::authorization).transpose()?;
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_secs();
        let dir = self
            .root
            .join("ocr")
            .join(format!("reocr-{page:05}-{ts}"));
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let sample = dir.join("sample.pdf");
        self.report(format!("原第 {page} 页 · 正在提取单页"), &report);
        pdf::extract_pages(&self.source, &[page], &sample)?;
        let batch = format!(
            "telysta-{}",
            &format!("{:x}", Sha256::digest(format!("{}:reocr:{page}:{ts}", self.identity)))[..40]
        );
        self.report(format!("原第 {page} 页 · 正在提交单页重识"), &report);
        paddle::submit_grouped_with_endpoint(
            &sample,
            &dir,
            vec![page],
            authorization.clone(),
            Some(&batch),
            endpoint,
        )?;
        paddle::resume_reporting_with_endpoint(&dir, authorization, endpoint, None, |progress| {
            let stage = match progress {
                paddle::Progress::Queued => "云端排队中",
                paddle::Progress::Running(_) => "云端识别中",
                paddle::Progress::Downloading => "正在下载结果",
            };
            self.report(format!("原第 {page} 页 · {stage}"), &report);
        })?;
        // Overwrite only raw OCR page directory atomically; keep edits/ intact.
        let results = paddle::read_layout(&dir, 1)?;
        let result = results.into_iter().next().ok_or("单页识别结果为空。")?;
        let pages_dir = self.root.join("pages");
        fs::create_dir_all(&pages_dir).map_err(|e| e.to_string())?;
        let staging = tempfile::Builder::new()
            .prefix(".reocr-")
            .tempdir_in(&pages_dir)
            .map_err(|e| e.to_string())?;
        for (name, url) in result.images {
            if !supported_asset_path(Path::new(&name)) {
                continue;
            }
            if let Ok(bytes) = paddle::download_figure(&url) {
                write_atomic(&staging.path().join("resources").join(name), &bytes, false)?;
            }
        }
        let layout = serde_json::to_vec(&result.layout).map_err(|e| e.to_string())?;
        write_atomic(&staging.path().join("layout.json"), &layout, false)?;
        write_atomic(&staging.path().join("ocr.md"), result.text.as_bytes(), false)?;
        let target = self.page_path(page);
        if target.exists() {
            let backup = self.root.join("pages").join(format!(".old-{page:05}-{ts}"));
            fs::rename(&target, &backup).map_err(|e| e.to_string())?;
            if let Err(err) = fs::rename(staging.path(), &target) {
                let _ = fs::rename(&backup, &target);
                return Err(format!("无法替换原第 {page} 页识别稿。{err}"));
            }
            let _ = fs::remove_dir_all(&backup);
        } else {
            fs::rename(staging.path(), &target).map_err(|e| e.to_string())?;
        }
        let _ = fs::remove_file(sample);
        self.report(format!("原第 {page} 页 · 单页重识已完成"), &report);
        Ok(())
    }

    pub fn search_text(&self, query: &str, case_sensitive: bool) -> Result<Vec<SearchMatch>, String> {
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let needle = if case_sensitive {
            query.to_owned()
        } else {
            query.to_lowercase()
        };
        let mut results = Vec::new();
        if self.is_standalone() {
            let config = self.structure_config();
            for (i, ch) in config.standalone_chapters.iter().enumerate() {
                let hay = if case_sensitive {
                    ch.markdown.clone()
                } else {
                    ch.markdown.to_lowercase()
                };
                let count = hay.matches(&needle).count();
                if count > 0 {
                    results.push(SearchMatch {
                        page: (i + 1) as u32,
                        chapter_title: Some(ch.title.clone()),
                        count,
                        snippet: make_snippet(&ch.markdown, &hay, &needle),
                    });
                }
            }
        } else {
            for &page in &self.pages {
                let Some(text) = self.read_page(page)? else {
                    continue;
                };
                let hay = if case_sensitive {
                    text.clone()
                } else {
                    text.to_lowercase()
                };
                let count = hay.matches(&needle).count();
                if count > 0 {
                    results.push(SearchMatch {
                        page,
                        chapter_title: None,
                        count,
                        snippet: make_snippet(&text, &hay, &needle),
                    });
                }
            }
        }
        Ok(results)
    }

    pub fn replace_all(
        &self,
        query: &str,
        replacement: &str,
        case_sensitive: bool,
    ) -> Result<(usize, usize), String> {
        if query.is_empty() {
            return Ok((0, 0));
        }
        let mut pages_changed = 0usize;
        let mut total_replacements = 0usize;
        if self.is_standalone() {
            let mut config = self.structure_config();
            for ch in &mut config.standalone_chapters {
                let (updated, count) = replace_str(&ch.markdown, query, replacement, case_sensitive);
                if count > 0 {
                    ch.markdown = updated;
                    pages_changed += 1;
                    total_replacements += count;
                }
            }
            if pages_changed > 0 {
                self.save_structure_config(&config)?;
            }
        } else {
            for &page in &self.pages {
                let Some(text) = self.read_page(page)? else {
                    continue;
                };
                let (updated, count) = replace_str(&text, query, replacement, case_sensitive);
                if count > 0 {
                    self.save_page(page, &updated)?;
                    pages_changed += 1;
                    total_replacements += count;
                }
            }
        }
        Ok((pages_changed, total_replacements))
    }

    fn boundary_path(&self, page: u32) -> PathBuf {
        self.root
            .join("edits")
            .join(format!("{page:05}.boundary.json"))
    }

    pub fn boundary(&self, page: u32) -> Result<Boundary, String> {
        self.require_page(page)?;
        match fs::read(self.boundary_path(page)) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|error| format!("第 {page} 页接段设置无效。{error}")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Boundary::Auto),
            Err(error) => Err(error.to_string()),
        }
    }

    pub fn save_boundary(&self, page: u32, boundary: Boundary) -> Result<(), String> {
        self.require_page(page)?;
        if page <= 1 || self.pages.binary_search(&(page - 1)).is_err() {
            return Err("本页没有相邻的上一页。".into());
        }
        let bytes = serde_json::to_vec(&boundary).map_err(|e| e.to_string())?;
        write_atomic(&self.boundary_path(page), &bytes, true)
    }

    pub(crate) fn reading_pages(&self) -> Result<Vec<Page>, String> {
        let mut pages = self
            .pages
            .iter()
            .map(|number| {
                let markdown = self
                    .read_page(*number)?
                    .ok_or_else(|| format!("原第 {number} 页尚未识别。"))?;
                let extra = self.page_path(*number).join("layout.json");
                let layout = match fs::read(extra) {
                    Ok(bytes) => serde_json::from_slice(&bytes)
                        .map_err(|e| format!("原第 {number} 页布局无效。{e}"))?,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => Layout::default(),
                    Err(error) => return Err(error.to_string()),
                };
                Ok(Page {
                    number: *number,
                    markdown: markdown.replace("\r\n", "\n").replace('\r', "\n"),
                    assets_dir: self.assets_dir(*number),
                    boundary: self.boundary(*number)?,
                    layout,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        for (index, chunk) in pages.chunks_mut(CHUNK_PAGES).enumerate() {
            let directory = self.root.join("ocr").join(format!("chunk-{index:05}"));
            self.recover_layout(&directory, chunk)?;
        }
        Ok(pages)
    }

    // Earlier projects kept the layout only in the original batch response.
    fn recover_layout(&self, dir: &Path, pages: &mut [Page]) -> Result<(), String> {
        if pages.len() > 1 && dir.join("split").is_file() {
            let (a, b) = pages.split_at_mut(pages.len() / 2);
            self.recover_layout(&dir.join("a"), a)?;
            return self.recover_layout(&dir.join("b"), b);
        }
        if !dir.join("result/result.jsonl").is_file()
            || !dir.join("job.json").is_file()
            || pages
                .iter()
                .all(|p| self.page_path(p.number).join("layout.json").is_file())
        {
            return Ok(());
        }
        let job = paddle::read_job(dir)?;
        if !job
            .original_pages
            .iter()
            .copied()
            .eq(pages.iter().map(|p| p.number))
        {
            return Ok(());
        }
        let originals = paddle::read_layout(dir, pages.len())?;
        for (page, original) in pages.iter_mut().zip(originals) {
            if !self.page_path(page.number).join("layout.json").exists()
                && self.original_markdown(page.number)?.as_ref() == Some(&original.text)
            {
                page.layout = original.layout;
            }
        }
        Ok(())
    }

    fn require_page(&self, page: u32) -> Result<(), String> {
        self.pages
            .binary_search(&page)
            .map(|_| ())
            .map_err(|_| format!("原第 {page} 页不在项目选页内。"))
    }

    pub(crate) fn page_path(&self, page: u32) -> PathBuf {
        self.root.join("pages").join(format!("{page:05}"))
    }

    pub(crate) fn edited_path(&self, page: u32) -> PathBuf {
        self.root.join("edits").join(format!("{page:05}.md"))
    }

    pub(crate) fn lock(&self) -> Result<File, String> {
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.root.join("ocr.lock"))
            .map_err(|error| error.to_string())?;
        lock.try_lock()
            .map_err(|_| "项目正在另一个窗口或进程中处理。".to_string())?;
        Ok(lock)
    }

    pub fn import_result(&self, job_dir: &Path) -> Result<(), String> {
        let _lock = self.lock()?;
        let job = paddle::read_job(job_dir)?;
        for page in &job.original_pages {
            self.require_page(*page)?;
        }
        self.adopt_results(job_dir, &job.original_pages, false)
    }

    pub fn run_ocr(
        &self,
        token: Option<&str>,
        limit: usize,
        pause: &AtomicBool,
        report: impl Fn(Progress) + Sync,
    ) -> Result<scheduler::Outcome, String> {
        self.run_ocr_with_endpoint(token, &paddle::Endpoint::default(), limit, pause, report)
    }

    pub fn run_ocr_with_endpoint(
        &self,
        token: Option<&str>,
        endpoint: &paddle::Endpoint,
        limit: usize,
        pause: &AtomicBool,
        report: impl Fn(Progress) + Sync,
    ) -> Result<scheduler::Outcome, String> {
        self.run_selected_paddle(token,endpoint,limit,pause,report,None)
    }

    pub(crate) fn run_selected_paddle(&self,token:Option<&str>,endpoint:&paddle::Endpoint,limit:usize,pause:&AtomicBool,report:impl Fn(Progress)+Sync, choice:Option<&crate::ocr::Selection>)->Result<scheduler::Outcome,String>{
        let _lock = self.lock()?;
        self.report("正在检查原 PDF", &report);
        if file_hash(&self.source)? != self.fingerprint {
            return Err("原 PDF 的内容已变化。请用这份文件创建新项目。".into());
        }
        let authorization = token.map(paddle::authorization).transpose()?;
        if let Some(selected)=choice {crate::ocr::pin(self,selected)?;}
        let ocr = self.root.join("ocr");
        let chunks: Vec<_> = self.pages.chunks(CHUNK_PAGES).collect();
        let pending = (0..chunks.len()).filter(|&i| {
            chunks[i]
                .iter()
                .any(|page| !self.page_path(*page).join("ocr.md").is_file())
        });
        scheduler::run(
            pending,
            limit,
            pause,
            |index, width| {
                self.run_chunk(
                    &ocr.join(format!("chunk-{index:05}")),
                    chunks[index],
                    authorization.as_ref(),
                    endpoint,
                    pause,
                    &|mut progress| {
                        progress.message = format!("并发 {width} · {}", progress.message);
                        report(progress);
                    },
                )
            },
            |message| self.report(message, &report),
        )
    }

    fn report(&self, message: impl Into<String>, report: &impl Fn(Progress)) {
        report(Progress {
            done: self.completed_pages(),
            total: self.pages.len() as u32,
            message: message.into(),
        });
    }

    fn submission_pages(&self, dir:&Path, selected:&[u32], endpoint:&paddle::Endpoint) -> Result<Vec<u32>,String> {
        let path=dir.join("request.json");
        let ep=endpoint.normalized();
        let provider=format!("{:x}",Sha256::digest(ep.jobs_url.as_bytes()));
        let received=dir.join("result").is_dir();
        let split=dir.join("split").is_file();
        if received || split || dir.join("job.json").exists() || dir.join("submission-started").exists() {
            if !path.exists() {
                if received || split { return Ok(selected.to_vec()); }
                return Err("旧任务缺少服务标识，已保留回执。请核实服务后导入结果或显式重置该批次。".into());
            }
            let previous:serde_json::Value=serde_json::from_slice(&fs::read(&path).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
            let pages:Vec<u32>=serde_json::from_value(previous["pages"].clone()).map_err(|e|e.to_string())?;
            if pages.is_empty() || !pages.windows(2).all(|w|w[0]<w[1]) || pages.iter().any(|n|!selected.contains(n))
                || selected.iter().any(|n|!pages.contains(n)&& !self.page_path(*n).join("ocr.md").is_file())
                || previous["source"]!=self.fingerprint || (!received && (previous["service"]!=provider || previous["model"]!=ep.model)) {
                return Err("原批次的服务、模型或选页已变化。请恢复原配置；已保留回执，未重复提交。".into());
            }
            return Ok(pages);
        }
        let pages:Vec<u32>=selected.iter().copied().filter(|n|!self.page_path(*n).join("ocr.md").is_file()).collect();
        let request=serde_json::json!({"version":1,"source":self.fingerprint,"service":provider,"model":ep.model,"pages":pages});
        write_atomic(&path,&serde_json::to_vec(&request).map_err(|e|e.to_string())?,true)?;
        Ok(pages)
    }

    fn run_chunk(
        &self,
        directory: &Path,
        pages: &[u32],
        authorization: Option<&reqwest::header::HeaderValue>,
        endpoint: &paddle::Endpoint,
        pause: &AtomicBool,
        report: &impl Fn(Progress),
    ) -> Result<(), String> {
        if pause.load(Ordering::Acquire)
            || pages
                .iter()
                .all(|page| self.page_path(*page).join("ocr.md").is_file())
        {
            return Ok(());
        }
        // A fresh submission contains only missing pages. From submission onward the
        // persisted map is authoritative, including during partial result adoption.
        let map = self.submission_pages(directory, pages, endpoint)?;
        let pages = map.as_slice();
        if pages.is_empty() { return Ok(()); }
        let range = if pages.len() == 1 {
            format!("原第 {} 页", pages[0])
        } else {
            format!("原第 {}–{} 页选页", pages[0], pages[pages.len() - 1])
        };
        let split = directory.join("split");
        let sample = directory.join("sample.pdf");
        let job_path = directory.join("job.json");
        if directory.join("result").is_dir() {
            self.check_job_pages(directory, pages)?;
            self.report(format!("{range} · 正在恢复已下载的结果"), report);
            self.adopt_results(directory, pages, authorization.is_some())?;
            let _ = fs::remove_file(sample);
            self.report(format!("{range} · 已保存"), report);
            return Ok(());
        }
        if split.exists() {
            return self.run_split(directory, pages, authorization, endpoint, pause, report);
        }
        let ep = endpoint.normalized();
        let is_local = ep.jobs_url.starts_with("http://127.0.0.1")
            || ep.jobs_url.starts_with("http://localhost")
            || ep.jobs_url.starts_with("http://[::1]");
        if authorization.is_none() && !is_local {
            return Err("请先在设置中保存 OCR API Token，或改用本地/多模态 OCR 接口。".into());
        }
        fs::create_dir_all(directory).map_err(|error| error.to_string())?;
        let batch = format!(
            "telysta-{}",
            &format!(
                "{:x}",
                Sha256::digest(format!("{}:{pages:?}", self.identity))
            )[..40]
        );

        if !job_path.exists() && !directory.join("submission-started").exists() {
            self.report(format!("{range} · 正在准备选页"), report);
            // An interrupted pre-submit may have left a PDF for a different set of pages.
            if sample.exists() { fs::remove_file(&sample).map_err(|e| e.to_string())?; }
            pdf::extract_pages(&self.source, pages, &sample)?;
            if sample.metadata().map_err(|error| error.to_string())?.len()
                > paddle::MAX_SAMPLE_BYTES
            {
                if pages.len() == 1 {
                    return Err(format!("{range}单页超过 PaddleOCR 的 50 MB 上限。"));
                }
                write_atomic(&split, b"", false)?;
                let _ = fs::remove_file(&sample);
                return self.run_split(directory, pages, authorization, endpoint, pause, report);
            } else {
                if pause.load(Ordering::Acquire) {
                    return Ok(());
                }
                self.report(format!("{range} · 正在提交"), report);
                paddle::submit_grouped_with_endpoint(
                    &sample,
                    directory,
                    pages.to_vec(),
                    authorization.cloned(),
                    Some(&batch),
                    &ep,
                )?;
            }
        }

        if pause.load(Ordering::Acquire) {
            return Ok(());
        }
        if !job_path.exists() {
            self.report(format!("{range} · 正在找回云端任务"), report);
            paddle::recover_submission_with_endpoint(
                directory,
                pages.to_vec(),
                &batch,
                authorization.cloned(),
                &ep,
            )?;
        }
        self.check_job_pages(directory, pages)?;
        match paddle::resume_reporting_with_endpoint(
            directory,
            authorization.cloned(),
            &ep,
            Some(pause),
            |progress| {
                let stage = match progress {
                    paddle::Progress::Queued => "云端排队中".into(),
                    paddle::Progress::Running(Some(count)) => {
                        format!("云端已识别 {count}/{} 页", pages.len())
                    }
                    paddle::Progress::Running(None) => "云端识别中".into(),
                    paddle::Progress::Downloading => "正在下载结果".into(),
                };
                self.report(format!("{range} · {stage}"), report);
            },
        ) {
            Ok(_) => {}
            Err(err) if err == paddle::PAUSED_ERR => {
                self.report(format!("{range} · 已暂停（云端任务编号已保留，下次可续接）"), report);
                return Ok(());
            }
            Err(err) => return Err(err),
        }
        self.adopt_results(directory, pages, true)?;
        let _ = fs::remove_file(sample);
        self.report(format!("{range} · 已保存"), report);
        Ok(())
    }

    fn run_split(
        &self,
        directory: &Path,
        pages: &[u32],
        authorization: Option<&reqwest::header::HeaderValue>,
        endpoint: &paddle::Endpoint,
        pause: &AtomicBool,
        report: &impl Fn(Progress),
    ) -> Result<(), String> {
        if pages.len() < 2 {
            return Err("保存的 OCR 拆分信息无效。".into());
        }
        let (first, second) = pages.split_at(pages.len() / 2);
        self.run_chunk(&directory.join("a"), first, authorization, endpoint, pause, report)?;
        self.run_chunk(&directory.join("b"), second, authorization, endpoint, pause, report)
    }

    fn check_job_pages(&self, directory: &Path, pages: &[u32]) -> Result<(), String> {
        if paddle::read_job(directory)?.original_pages != pages {
            return Err("已保存的 OCR 任务与项目选页不符。".into());
        }
        Ok(())
    }

    fn adopt_results(
        &self,
        directory: &Path,
        pages: &[u32],
        remote_assets: bool,
    ) -> Result<(), String> {
        let results = paddle::read_layout(directory, pages.len())?;
        let pages_dir = self.root.join("pages");
        fs::create_dir_all(&pages_dir).map_err(|error| error.to_string())?;
        for (&page, result) in pages.iter().zip(results) {
            let target = self.page_path(page);
            if target.join("ocr.md").is_file() {
                continue;
            }
            let staging = tempfile::Builder::new()
                .prefix(".page-")
                .tempdir_in(&pages_dir)
                .map_err(|error| error.to_string())?;
            for (name, url) in result.images {
                if !supported_asset_path(Path::new(&name)) {
                    continue;
                }
                let local = directory.join("result").join(&name);
                let bytes = if local
                    .metadata()
                    .is_ok_and(|info| info.is_file() && info.len() <= 8_000_000)
                {
                    fs::read(local).ok()
                } else if remote_assets {
                    paddle::download_figure(&url).ok()
                } else {
                    None
                };
                if let Some(bytes) = bytes {
                    write_atomic(&staging.path().join("resources").join(name), &bytes, false)?;
                }
            }
            let layout = serde_json::to_vec(&result.layout).map_err(|error| error.to_string())?;
            write_atomic(&staging.path().join("layout.json"), &layout, false)?;
            write_atomic(
                &staging.path().join("ocr.md"),
                result.text.as_bytes(),
                false,
            )?;
            fs::rename(staging.path(), target)
                .map_err(|error| format!("无法保存原第 {page} 页。{error}"))?;
        }
        Ok(())
    }
}

pub(crate) fn supported_asset_path(path: &Path) -> bool {
    path.components()
        .all(|part| matches!(part, Component::Normal(_)))
        && path.components().count() == 2
        && path.starts_with("imgs")
        && matches!(
            path.extension().and_then(|ext| ext.to_str()),
            Some("png" | "jpg" | "jpeg" | "gif")
        )
}

pub fn page_ranges(input: &str, total: u32) -> Result<Vec<u32>, String> {
    let input = input.trim();
    if input.is_empty() {
        return Ok((1..=total).collect());
    }
    let number = |value: &str| {
        value
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|n| *n > 0 && *n <= total)
            .ok_or_else(|| format!("页码必须在 1 到 {total} 之间。"))
    };
    let mut selected = BTreeSet::new();
    for piece in input.split([',', '，', '、']) {
        let (start, end) = match piece.split_once(['-', '–', '—']) {
            Some((start, end)) => (number(start)?, number(end)?),
            None => {
                let page = number(piece)?;
                (page, page)
            }
        };
        if start > end {
            return Err("页码范围应从小到大。".into());
        }
        selected.extend(start..=end);
    }
    Ok(selected.into_iter().collect())
}

fn validate_pages(pages: &[u32], total: u32) -> Result<(), String> {
    if pages.is_empty()
        || pages[0] == 0
        || pages[pages.len() - 1] > total
        || pages.windows(2).any(|pair| pair[0] >= pair[1])
    {
        return Err("项目页码应按原书顺序排列且不能重复。".into());
    }
    Ok(())
}

pub(crate) fn file_hash(source: &Path) -> Result<String, String> {
    let mut file = File::open(source).map_err(|error| format!("无法读取原 PDF。{error}"))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 128 * 1024];
    loop {
        let count = file.read(&mut buffer).map_err(|error| error.to_string())?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

pub fn default_data_dir() -> Result<PathBuf, String> {
    std::env::var_os("TELYSTA_DATA_DIR")
        .map(PathBuf::from)
        .or_else(|| dirs::data_local_dir().map(|directory| directory.join("TelystaScribe")))
        .ok_or_else(|| "找不到本地应用数据目录。".into())
}

pub fn list_projects(data_dir: &Path) -> Vec<ProjectSummary> {
    let dir = data_dir.join("projects");
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut list = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Ok(project) = Project::open(&path) else {
            continue;
        };
        let meta = project.book_meta();
        let view = project.view_state();
        let review = project.review_state();
        let modified_epoch = fs::metadata(path.join(METADATA))
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let (total_pages, completed_pages) = if project.is_standalone() {
            let count = project.structure_config().standalone_chapters.len().max(1) as u32;
            (count, count)
        } else {
            (project.pages.len() as u32, project.completed_pages())
        };
        list.push(ProjectSummary {
            root: project.root.clone(),
            title: meta.title,
            author: meta.author,
            source_kind: project.source_kind.clone(),
            total_pages,
            completed_pages,
            reviewed_pages: review.reviewed_pages.len() as u32,
            vertical: view.vertical,
            profile: meta.profile,
            has_cover: meta.cover.is_some(),
            has_ocr_history: project.has_ocr_history(),
            modified_epoch,
        });
    }
    list.sort_by(|a, b| b.modified_epoch.cmp(&a.modified_epoch));
    list
}

fn make_snippet(original: &str, lower_or_orig: &str, needle: &str) -> String {
    let Some(byte_pos) = lower_or_orig.find(needle) else {
        return original.chars().take(60).collect();
    };
    let char_pos = lower_or_orig[..byte_pos].chars().count();
    let chars: Vec<char> = original.chars().collect();
    let start = char_pos.saturating_sub(18);
    let end = (char_pos + needle.chars().count() + 26).min(chars.len());
    let mut s: String = chars[start..end].iter().collect();
    s = s.replace(['\n', '\r'], " ");
    if start > 0 {
        s.insert(0, '…');
    }
    if end < chars.len() {
        s.push('…');
    }
    s
}

fn replace_str(text: &str, query: &str, replacement: &str, case_sensitive: bool) -> (String, usize) {
    if case_sensitive {
        let count = text.matches(query).count();
        if count == 0 {
            return (text.to_owned(), 0);
        }
        return (text.replace(query, replacement), count);
    }
    let query_lower = query.to_lowercase();
    if query_lower.is_empty() {
        return (text.to_owned(), 0);
    }
    let mut out = String::with_capacity(text.len());
    let mut count = 0usize;
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let q_chars: Vec<char> = query_lower.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if i + q_chars.len() <= chars.len() {
            let matched = (0..q_chars.len()).all(|j| {
                chars[i + j]
                    .1
                    .to_lowercase()
                    .eq(q_chars[j].to_lowercase())
            });
            if matched {
                out.push_str(replacement);
                count += 1;
                i += q_chars.len();
                continue;
            }
        }
        out.push(chars[i].1);
        i += 1;
    }
    (out, count)
}

pub fn write_atomic(destination: &Path, bytes: &[u8], replace: bool) -> Result<(), String> {
    let parent = destination.parent().ok_or("找不到保存目录。")?;
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let mut staged = tempfile::NamedTempFile::new_in(parent).map_err(|error| error.to_string())?;
    staged
        .write_all(bytes)
        .and_then(|_| staged.as_file().sync_all())
        .map_err(|error| error.to_string())?;
    if replace {
        staged.persist(destination)
    } else {
        staged.persist_noclobber(destination)
    }
    .map(|_| ())
    .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn submit_only_missing_and_pin_map_until_adopted() {
        let tmp=tempfile::tempdir().unwrap();
        let pdf=tmp.path().join("source.pdf");
        fs::write(&pdf,b"fixture").unwrap();
        let book=Project::create(&tmp.path().join("book"),&pdf,24,(1..=24).collect(),"sample".into()).unwrap();
        for n in 1..=23 {write_atomic(&book.page_path(n).join("ocr.md"),b"local",false).unwrap();}
        let d=book.root.join("ocr/chunk-00000");
        let ep=paddle::Endpoint::default();
        assert_eq!(book.submission_pages(&d,&book.pages,&ep).unwrap(),vec![24]);
        fs::write(d.join("submission-started"),"").unwrap();
        let other=paddle::Endpoint{jobs_url:"https://other.invalid".into(),..ep.clone()};
        assert!(book.submission_pages(&d,&book.pages,&other).is_err());
        assert!(d.join("submission-started").exists());
        assert_eq!(book.submission_pages(&d,&book.pages,&ep).unwrap(),vec![24]);
    }

    #[test]
    fn parallel_replay_resumes_on_original_pages_after_pause() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source.pdf");
        fs::write(&source, "本地样本").unwrap();
        let root = temp.path().join("book");
        let project =
            Project::create(&root, &source, 201, (1..=201).collect(), "样本".to_owned()).unwrap();
        for (index, pages) in project.pages.chunks(CHUNK_PAGES).enumerate() {
            let dir = root.join(format!("ocr/chunk-{index:05}"));
            let job = serde_json::json!({"schemaVersion":1,"model":"PaddleOCR-VL-1.8","jobId":format!("saved-{index}"),"originalPages":pages});
            let lines: Vec<_> = pages
                .iter()
                .map(|n| serde_json::json!({"markdown":{"text":format!("原第 {n} 页")}}))
                .collect();
            let raw = serde_json::json!({"result":{"layoutParsingResults":lines}});
            write_atomic(
                &dir.join("job.json"),
                &serde_json::to_vec(&job).unwrap(),
                false,
            )
            .unwrap();
            write_atomic(
                &dir.join("result/result.jsonl"),
                &serde_json::to_vec(&raw).unwrap(),
                false,
            )
            .unwrap();
        }
        let pause = AtomicBool::new(false);
        let status = project
            .run_ocr(None, 4, &pause, |progress| {
                if progress.done == 24 {
                    pause.store(true, Ordering::Release)
                }
            })
            .unwrap();
        assert_eq!(status, scheduler::Outcome::Paused);
        assert_eq!(project.completed_pages(), 24);
        project.save_page(3, "校对稿").unwrap();
        let restarted = Project::open(&root).unwrap();
        pause.store(false, Ordering::Release);
        let reached_four = AtomicBool::new(false);
        assert_eq!(
            restarted
                .run_ocr(None, 4, &pause, |p| if p.message.contains("并发 4") {
                    reached_four.store(true, Ordering::Relaxed)
                })
                .unwrap(),
            scheduler::Outcome::Complete
        );
        assert!(reached_four.load(Ordering::Relaxed));
        assert_eq!(restarted.completed_pages(), 201);
        for n in 1..=201 {
            assert_eq!(
                restarted.original_markdown(n).unwrap().unwrap(),
                format!("原第 {n} 页")
            );
        }
        assert_eq!(restarted.read_page(3).unwrap().as_deref(), Some("校对稿"));
    }

    #[test]
    fn parses_public_page_numbers_in_book_order() {
        assert_eq!(page_ranges("6、2-4, 2", 9).unwrap(), [2, 3, 4, 6]);
        assert!(page_ranges("4-2", 9).is_err());
        assert!(page_ranges("0,10", 9).is_err());
    }

    #[test]
    fn reopens_corrections_independently_of_raw_ocr() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("test.pdf");
        fs::write(&source, b"test source").unwrap();
        let root = directory.path().join("book");
        let project = Project::create(&root, &source, 3, vec![2, 3], "詩".into()).unwrap();
        write_atomic(
            &project.page_path(2).join("ocr.md"),
            "原文".as_bytes(),
            false,
        )
        .unwrap();
        project.save_page(2, "詩行\n詩行").unwrap();
        assert_eq!(project.boundary(3).unwrap(), Boundary::Auto);
        assert!(project.save_boundary(2, Boundary::Join).is_err());
        project.save_boundary(3, Boundary::Separate).unwrap();
        project
            .save_view_state(&ViewState {
                page: 2,
                vertical: true,
            })
            .unwrap();
        let reopened = Project::open(&root).unwrap();
        assert_eq!(reopened.completed_pages(), 1);
        assert_eq!(reopened.read_page(2).unwrap().unwrap(), "詩行\n詩行");
        assert_eq!(reopened.original_markdown(2).unwrap().unwrap(), "原文");
        assert_eq!(reopened.view_state().page, 2);
        assert!(reopened.view_state().vertical);
        assert_eq!(reopened.boundary(3).unwrap(), Boundary::Separate);
        reopened.save_boundary(3, Boundary::Auto).unwrap();
        assert_eq!(reopened.boundary(3).unwrap(), Boundary::Auto);
    }
}
