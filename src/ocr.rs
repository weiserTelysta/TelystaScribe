//! Versioned OCR providers. Project files contain only opaque choices, never commands.
use crate::{
    ai::{self, AiConfig, OcrEngineKind, ProviderConfig},
    paddle, pdf,
    project::{self, Progress, Project, write_atomic},
    reading::{Layout, Region},
    scheduler::Outcome,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

fn digest(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn enabled() -> bool {
    true
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plugin {
    pub protocol: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub executable: PathBuf,
    #[serde(default)]
    pub args: Vec<String>,
    pub models: Vec<String>,
    #[serde(default)]
    pub regions: bool,
    #[serde(default = "enabled")]
    pub enabled: bool,
}
fn valid(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 90
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}
impl Plugin {
    fn validate(&self) -> Result<(), String> {
        if self.protocol != 1
            || !valid(&self.id)
            || !valid(&self.version)
            || self.name.trim().is_empty()
            || self.models.is_empty()
            || !self.models.iter().all(|s| valid(s))
            || !self.executable.is_absolute()
        {
            return Err("插件清单无效，需要协议 1、绝对程序路径和有效的模型列表。".into());
        }
        Ok(())
    }
    pub fn key(&self, model: &str) -> String {
        format!("local:{}:{}:{model}", self.id, self.version)
    }
}
#[derive(Default, Serialize, Deserialize, Clone)]
pub struct Registry {
    #[serde(default)]
    pub plugins: Vec<Plugin>,
    #[serde(default)]
    pub preferred: Option<String>,
    #[serde(default)]
    pub local_only: bool,
}
pub fn require_online(base: &Path) -> Result<(), String> {
    if Registry::load(base)?.local_only {
        return Err("已开启本地保护，网络 OCR 和 AI 服务已禁用。".into());
    }
    Ok(())
}
impl Registry {
    pub fn load(base: &Path) -> Result<Self, String> {
        match fs::read(base.join("ocr-plugins.json")) {
            Ok(b) => serde_json::from_slice(&b).map_err(|_| "OCR 插件设置损坏，已暂停。".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
        }
    }
    pub fn save(&self, base: &Path) -> Result<(), String> {
        for p in &self.plugins {
            p.validate()?;
        }
        write_atomic(
            &base.join("ocr-plugins.json"),
            &serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?,
            true,
        )
    }
    pub fn install(&mut self, path: &Path) -> Result<(), String> {
        let mut p: Plugin = serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|_| "插件 JSON 文件无效")?;
        if p.executable.is_relative() {
            p.executable = path.parent().ok_or("插件目录无效")?.join(&p.executable);
        }
        p.validate()?;
        if !p.executable.is_file() {
            return Err("找不到插件程序，请先安装运行环境。".into());
        }
        self.plugins
            .retain(|old| old.id != p.id || old.version != p.version);
        self.plugins.push(p);
        Ok(())
    }
    fn resolve(&self, key: &str) -> Result<(&Plugin, &str), String> {
        for p in &self.plugins {
            if !p.enabled {
                continue;
            }
            for m in &p.models {
                if p.key(m) == key {
                    p.validate()?;
                    return Ok((p, m));
                }
            }
        }
        Err("原 OCR 插件或模型缺失或已停用，请安装、启用或明确改选其他引擎。".into())
    }
}
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct Selection {
    pub key: String,
    pub model: String,
    pub service: String,
}
fn selection_file(book: &Project) -> PathBuf {
    book.root.join("ocr-engine.json")
}
pub fn pinned(book: &Project) -> Result<Option<Selection>, String> {
    match fs::read(selection_file(book)) {
        Ok(b) => serde_json::from_slice(&b)
            .map(Some)
            .map_err(|_| "原任务配置损坏，已暂停。".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}
pub fn choose(base: &Path, book: &Project, key: Option<&str>) -> Result<Selection, String> {
    if key.is_none()
        && let Some(old) = pinned(book)?
    {
        return Ok(old);
    }
    let cfg = ai::load_config(base);
    let reg = Registry::load(base)?;
    let key = key
        .filter(|v| *v != "default")
        .or(reg.preferred.as_deref())
        .unwrap_or(match cfg.ocr.engine {
            OcrEngineKind::PaddleOcr => "paddle_ocr",
            OcrEngineKind::CustomHttp => "custom_http",
            OcrEngineKind::AiVision => "ai_vision",
        });
    if reg.local_only && !key.starts_with("local:") {
        return Err("已开启本地保护，请选择本地识别插件。".into());
    }
    let (model, service) = match key {
        "paddle_ocr" => (
            cfg.ocr.paddle_model.clone(),
            digest(cfg.ocr.paddle_url.trim_end_matches('/')),
        ),
        "custom_http" => (cfg.ocr.custom_model.clone(), digest(&cfg.ocr.custom_url)),
        "ai_vision" => {
            let (p, m) = resolve_vision_ocr_target(&cfg)?;
            (m, digest(format!("{}:{}", p.id, p.base_url)))
        }
        _ => {
            let (p, m) = reg.resolve(key)?;
            (
                m.to_string(),
                digest(
                    serde_json::to_vec(&(&p.executable, &p.args, p.protocol))
                        .map_err(|e| e.to_string())?,
                ),
            )
        }
    };
    Ok(Selection {
        key: key.into(),
        model,
        service,
    })
}

#[derive(Deserialize)]
struct Response {
    protocol: u32,
    page: u32,
    text: String,
    #[serde(default)]
    regions: Vec<Region>,
    #[serde(default)]
    warnings: Vec<String>,
}
struct Worker {
    child: Child,
    requests: mpsc::SyncSender<Vec<u8>>,
    rx: mpsc::Receiver<Vec<u8>>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Worker {
    fn new(p: &Plugin) -> Result<Self, String> {
        let mut cmd = Command::new(&p.executable);
        cmd.args(&p.args)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        for k in [
            "PATH",
            "HOME",
            "TMPDIR",
            "TEMP",
            "TMP",
            "SYSTEMROOT",
            "USERPROFILE",
            "LOCALAPPDATA",
            "LANG",
        ] {
            if let Some(v) = std::env::var_os(k) {
                cmd.env(k, v);
            }
        }
        let mut child = cmd
            .spawn()
            .map_err(|_| "本地插件启动失败，请检查程序和运行环境。")?;
        let out = child.stdout.take().ok_or("无法读取本地插件结果")?;
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let mut r = BufReader::new(out);
            loop {
                let mut line = Vec::new();
                match (&mut r).take(8 * 1024 * 1024).read_until(b'\n', &mut line) {
                    Ok(n) if n > 0 && line.last() == Some(&b'\n') => {
                        if tx.send(line).is_err() {
                            break;
                        }
                    }
                    _ => break,
                }
            }
        });
        // A hung model may never read stdin. Keep the response deadline effective
        // even when the PNG is larger than the pipe buffer.
        let mut input = child.stdin.take().ok_or("插件通道已关闭")?;
        let (requests, inbox) = mpsc::sync_channel::<Vec<u8>>(1);
        std::thread::spawn(move || {
            while let Ok(bytes) = inbox.recv() {
                if input.write_all(&bytes).and_then(|_| input.flush()).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            requests,
            rx,
        })
    }
    fn recognize(&mut self, page: u32, png: &[u8], model: &str) -> Result<Response, String> {
        let req = serde_json::json!({"protocol":1,"page":page,"model":model,"png":ai::base64_encode(png)});
        let mut bytes = serde_json::to_vec(&req).map_err(|_| "编码插件请求失败")?;
        bytes.push(10);
        self.requests
            .try_send(bytes)
            .map_err(|_| "发送页面到本地插件失败")?;
        let line = self
            .rx
            .recv_timeout(Duration::from_secs(180))
            .map_err(|_| "插件退出、超时或响应超限。请检查模型是否完整。")?;
        let r: Response = serde_json::from_slice(&line).map_err(|_| "插件结果格式无效。")?;
        if r.protocol != 1 || r.page != page || r.regions.iter().any(|b| !b.valid()) {
            return Err("插件页码、协议或扫描区域不匹配。".into());
        }
        Ok(r)
    }
}
pub fn check(base: &Path, key: &str) -> Result<String, String> {
    let reg = Registry::load(base)?;
    let (p, m) = reg.resolve(key)?;
    let mut w = Worker::new(p)?;
    let blank = ai::encode_rgba_png(128, 128, &vec![255; 128 * 128 * 4], 128);
    w.recognize(1, &blank, m)?;
    Ok(format!("{} · {} 测试通过", p.name, m))
}
pub fn run(
    book: &Project,
    base: &Path,
    choice: &Selection,
    limit: usize,
    pause: &AtomicBool,
    token: impl FnOnce() -> Result<String, String>,
    report: impl Fn(Progress) + Sync,
) -> Result<Outcome, String> {
    if book.completed_pages() as usize == book.pages.len() {
        return Ok(Outcome::Complete);
    }
    if choose(base, book, Some(&choice.key))? != *choice {
        return Err("原任务的模型或服务发生变化。请恢复配置，或在识别页明确改选引擎。".into());
    }
    if choice.key != "paddle_ocr"
        && book.chunk_statuses().iter().any(|s| {
            matches!(
                s.state.as_str(),
                "submitted" | "unconfirmed" | "split" | "downloaded"
            )
        })
    {
        return Err("请先用原服务恢复未完成的回执，或核实后显式重置对应批次。".into());
    }
    let cfg = ai::load_config(base);
    let result = match choice.key.as_str() {
        "paddle_ocr" => {
            let ep = paddle::Endpoint {
                jobs_url: cfg.ocr.paddle_url,
                model: choice.model.clone(),
            }
            .normalized();
            book.run_selected_paddle(
                token().ok().as_deref(),
                &ep,
                limit,
                pause,
                &report,
                Some(choice),
            )
        }
        _ => {
            let _guard = book.lock()?;
            if project::file_hash(&book.source)? != book.fingerprint {
                return Err("原 PDF 已变化，无法继续。".into());
            }
            let reg = Registry::load(base)?;
            let mut worker = if choice.key.starts_with("local:") {
                Some(Worker::new(reg.resolve(&choice.key)?.0)?)
            } else {
                None
            };
            let vision = if choice.key == "ai_vision" {
                Some(resolve_vision_ocr_target(&cfg)?.0)
            } else {
                None
            };
            pin(book, choice)?;
            let mut done = book.completed_pages();
            for &page in &book.pages {
                if book.original_markdown(page)?.is_some() {
                    continue;
                }
                if pause.load(Ordering::Acquire) {
                    return Ok(Outcome::Paused);
                }
                let img = pdf::render_page(&book.source, page)?;
                let png = ai::encode_rgba_png(img.width, img.height, &img.rgba, 1800);
                let r = if let Some(w) = worker.as_mut() {
                    w.recognize(page, &png, &choice.model)?
                } else {
                    let text = if let Some(p) = vision.as_ref() {
                        ai::ocr_page_with_vision(p, &choice.model, page, &png)?
                    } else {
                        ai::ocr_page_with_custom_http(&cfg.ocr, page, &png)?
                    };
                    Response {
                        page,
                        text,
                        protocol: 1,
                        regions: vec![],
                        warnings: vec![],
                    }
                };
                let layout = Layout {
                    regions: r.regions,
                    ..Default::default()
                };
                let dir = book.page_path(page);
                write_atomic(
                    &dir.join("layout.json"),
                    &serde_json::to_vec(&layout).map_err(|e| e.to_string())?,
                    true,
                )?;
                write_atomic(
                    &dir.join("source.json"),
                    serde_json::json!({"selection":choice,"page":page,"warnings":r.warnings})
                        .to_string()
                        .as_bytes(),
                    true,
                )?;
                write_atomic(&dir.join("ocr.md"), r.text.as_bytes(), false)?;
                done += 1;
                report(Progress {
                    done,
                    total: book.pages.len() as u32,
                    message: format!("{} · 已识别原第 {page} 页", choice.model),
                });
            }
            Ok(Outcome::Complete)
        }
    }?;
    if result == Outcome::Complete {
        book.build_reading_index()?;
    }
    Ok(result)
}
pub(crate) fn pin(book: &Project, s: &Selection) -> Result<(), String> {
    write_atomic(
        &selection_file(book),
        &serde_json::to_vec(s).map_err(|e| e.to_string())?,
        true,
    )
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

/// Keep re-recognition isolated until an editor accepts a specific draft.
pub fn trial(
    book: &Project,
    base: &Path,
    page: u32,
    key: Option<&str>,
    report: impl Fn(Progress) + Sync,
) -> Result<(String, String), String> {
    let _guard = book.lock()?;
    let before = book.read_page(page)?.ok_or("请先完成本页识别")?;
    if project::file_hash(&book.source)? != book.fingerprint {
        return Err("原 PDF 已变化。".into());
    }
    let dir = book.root.join(format!("ocr/trial-{page:05}"));
    let draft = if dir.join("project.json").exists() {
        Project::open(&dir)?
    } else {
        Project::create(
            &dir,
            &book.source,
            book.page_count,
            vec![page],
            book.title.clone(),
        )?
    };
    if draft.fingerprint != book.fingerprint || draft.pages != [page] || draft.source != book.source
    {
        return Err("重识任务与原页不符。".into());
    }
    let choice = choose(base, book, key)?;
    if let Some(prev) = pinned(&draft)?
        && prev != choice
    {
        return Err("有未处理的重识任务，请先使用原引擎取回结果或归档该任务。".into());
    }
    run(
        &draft,
        base,
        &choice,
        1,
        &AtomicBool::new(false),
        ai::read_paddle_key,
        report,
    )?;
    Ok((
        before,
        draft.original_markdown(page)?.ok_or("未取得候选稿")?,
    ))
}
pub fn finish_trial(book: &Project, page: u32, before: String, accept: bool) -> Result<(), String> {
    let _lock = book.lock()?;
    let dir = book.root.join(format!("ocr/trial-{page:05}"));
    if accept {
        let trial = Project::open(&dir)?;
        if trial.pages != [page]
            || trial.fingerprint != book.fingerprint
            || book.read_page(page)?.as_ref() != Some(&before)
        {
            return Err("原稿或重识任务已变化，请重新比对。".into());
        }
        let text = trial.original_markdown(page)?.ok_or("无候选稿")?;
        let candidate = import_figures(book, &trial, page, &text)?;
        if before != candidate {
            book.transact_locked(crate::edition::Change {
                id: String::new(),
                label: "采纳重识稿".into(),
                pages: vec![(page, before, candidate)],
                accepted: vec![],
                inverse: false,
            })?;
        }
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    fs::rename(&dir, dir.with_file_name(format!("trial-{page:05}-{stamp}")))
        .map_err(|e| e.to_string())
}

pub fn install_bundled(base: &Path, model: &str, cache: Option<&Path>) -> Result<Registry, String> {
    if !matches!(model, "v6-small" | "v6-medium" | "v5-mobile") {
        return Err("未知模型".into());
    }
    let dir = base.join("plugins/rapidocr-3.10.1");
    let setup = dir.join("install.py");
    write_atomic(
        &setup,
        include_bytes!("../plugins/rapidocr/install.py"),
        true,
    )?;
    write_atomic(
        &dir.join("worker.py"),
        include_bytes!("../plugins/rapidocr/worker.py"),
        true,
    )?;
    let python = dir.join(if cfg!(windows) {
        "env/Scripts/python.exe"
    } else {
        "env/bin/python"
    });
    let mut command = if python.exists() {
        Command::new(python)
    } else {
        Command::new(if cfg!(windows) { "python" } else { "python3" })
    };
    command
        .arg("-I")
        .arg(setup)
        .arg(&dir)
        .arg("--model")
        .arg(model);
    if let Some(c) = cache {
        command.arg("--cache").arg(c);
    }
    if !command.status().is_ok_and(|s| s.success()) {
        return Err(
            "安装失败。请检查 Python 3.12 环境、网络或离线安装包。已有模型未被禁用。".into(),
        );
    }
    let mut reg = Registry::load(base)?;
    reg.install(&dir.join("plugin.json"))?;
    reg.save(base)?;
    Ok(reg)
}

// Never overwrite the original OCR assets. A candidate may reuse the very same
// filenames for different figures. Stage immutable copies before committing text.
fn import_figures(
    book: &Project,
    trial: &Project,
    page: u32,
    text: &str,
) -> Result<String, String> {
    use pulldown_cmark::{Event, Parser, Tag};
    let mut edits = Vec::new();
    for (event, range) in Parser::new(text).into_offset_iter() {
        let name = match &event {
            Event::Start(Tag::Image { dest_url, .. }) => dest_url.as_ref(),
            Event::Html(_) | Event::InlineHtml(_) => {
                let Some((_, tail)) = text[range.clone()].split_once(r#"<img src=""#) else {
                    continue;
                };
                let Some((src, _)) = tail.split_once('"') else {
                    continue;
                };
                src
            }
            _ => continue,
        };
        if !name.starts_with("imgs/") {
            continue;
        }
        let path = Path::new(name);
        if !project::supported_asset_path(path) {
            return Err("候选插图路径无效，请检查候选稿。".into());
        }
        let src = trial.page_path(page).join("resources").join(path);
        let (ext, _, data) =
            crate::epub::load_verified_image(&src).ok_or("候选插图缺失或无效，已保留现有稿。")?;
        let target = format!("imgs/trial-{}.{}", digest(&data), ext);
        let dst = book.page_path(page).join("resources").join(&target);
        if !dst.exists() {
            write_atomic(&dst, &data, false)?;
        } else if fs::read(&dst).ok().as_ref() != Some(&data) {
            return Err("插图冲突，已保留现有稿。".into());
        }
        let index = text[range.clone()]
            .rfind(name)
            .ok_or("请将插图改为行内链接。")?
            + range.start;
        edits.push((index..index + name.len(), target));
    }
    let mut result = text.to_owned();
    for (range, target) in edits.into_iter().rev() {
        result.replace_range(range, &target);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_only_prevents_pinned_remote_resume_before_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        let src = base.join("book.pdf");
        fs::write(&src, b"test").unwrap();
        let book = Project::create(&base.join("book"), &src, 1, vec![1], "测试".into()).unwrap();
        let selection = choose(base, &book, Some("paddle_ocr")).unwrap();
        pin(&book, &selection).unwrap();
        Registry {
            local_only: true,
            ..Default::default()
        }
        .save(base)
        .unwrap();
        assert!(require_online(base).is_err());
        assert!(
            run(
                &book,
                base,
                &selection,
                1,
                &AtomicBool::new(false),
                || panic!("key accessed"),
                |_| {}
            )
            .is_err()
        );
        assert!(!book.has_ocr_history());
    }
    #[test]
    fn trial_keeps_previous_assets_and_allows_reverting_twice() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("source.pdf");
        fs::write(&src, b"test").unwrap();
        let book = Project::create(&d.path().join("p"), &src, 1, vec![1], "测试".into()).unwrap();
        let trial = Project::create(
            &book.root.join("ocr/trial-00001"),
            &src,
            1,
            vec![1],
            "测试".into(),
        )
        .unwrap();
        for (b, text, data) in [
            (&book, "![原图](imgs/a.png)", b"\x89PNG1"),
            (
                &trial,
                "![新图](imgs/a.png)\n\n<div><img src=\"imgs/a.png\"/></div>",
                b"\x89PNG2",
            ),
        ] {
            write_atomic(&b.page_path(1).join("ocr.md"), text.as_bytes(), true).unwrap();
            write_atomic(&b.page_path(1).join("resources/imgs/a.png"), data, false).unwrap();
        }
        book.save_page(1, "人工稿").unwrap();
        assert!(finish_trial(&book, 1, "过期稿".into(), true).is_err());
        finish_trial(&book, 1, "人工稿".into(), true).unwrap();
        let accepted = book.read_page(1).unwrap().unwrap();
        assert!(accepted.starts_with("![新图](imgs/trial-"));
        assert_eq!(accepted.matches("imgs/trial-").count(), 2);
        assert_eq!(
            fs::read(book.assets_dir(1).unwrap().join("imgs/a.png")).unwrap(),
            b"\x89PNG1"
        );
        book.revert_page_to_ocr(1).unwrap();
        assert!(!book.is_edited(1));
        book.walk_history(1, false).unwrap();
        assert_eq!(book.read_page(1).unwrap().unwrap(), accepted);
        book.walk_history(1, false).unwrap();
        assert_eq!(book.read_page(1).unwrap().unwrap(), "人工稿");
    }
}
