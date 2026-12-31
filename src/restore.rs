//! Copy-on-write snapshots of the book's structure, styles and publication settings.
//! Page text has a separate reversible transaction log (edition.rs).
use crate::{
    book::{BookMeta, StructureConfig},
    project::{Project, write_atomic},
};
use serde::{Deserialize, Serialize};
use std::fs;

#[derive(Serialize, Deserialize)]
struct Snapshot {
    meta: BookMeta,
    structure: StructureConfig,
    css: String,
}
#[derive(Serialize, Deserialize)]
pub struct Point {
    pub id: String,
    pub label: String,
    pub title: String,
    pub overrides: usize,
    pub profile: crate::reading::BookProfile,
}
impl Project {
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            meta: self.book_meta(),
            structure: self.structure_config(),
            css: self.theme_css(),
        }
    }
    pub(crate) fn checkpoint(&self, label: &str) -> Result<(), String> {
        let snapshot = self.snapshot();
        let json = serde_json::to_vec(&snapshot).map_err(|e| e.to_string())?;
        let key = crate::edition::digest_bytes(&json);
        let dir = self.root.join("history/layout");
        let data = dir.join(format!("{key}.json"));
        if !data.exists() {
            write_atomic(&data, &json, false)?;
        }
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos()
            .to_string();
        let point = Point {
            id: id.clone(),
            title: snapshot.meta.title,
            label: label.into(),
            overrides: snapshot.structure.block_overrides.len(),
            profile: snapshot.meta.profile,
        };
        write_atomic(
            &dir.join(format!("{id}.point")),
            &serde_json::to_vec(&(point, key)).map_err(|e| e.to_string())?,
            false,
        )
    }
    pub fn layout_points(&self) -> Result<Vec<Point>, String> {
        let dir = self.root.join("history/layout");
        if !dir.exists() {
            return Ok(vec![]);
        }
        let mut files: Vec<_> = fs::read_dir(&dir)
            .map_err(|e| e.to_string())?
            .flatten()
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|e| e == "point"))
            .collect();
        files.sort();
        files
            .into_iter()
            .rev()
            .take(100)
            .map(|f| {
                serde_json::from_slice::<(Point, String)>(&fs::read(f).map_err(|e| e.to_string())?)
                    .map(|v| v.0)
                    .map_err(|e| e.to_string())
            })
            .collect()
    }
    pub fn restore_layout(&self, id: &str) -> Result<(), String> {
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
            return Err("排版版本无效".into());
        }
        let _lock = self.lock()?;
        let dir = self.root.join("history/layout");
        let (_, key): (Point, String) = serde_json::from_slice(
            &fs::read(dir.join(format!("{id}.point"))).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("版本索引无效".into());
        }
        let bytes = fs::read(dir.join(format!("{key}.json"))).map_err(|e| e.to_string())?;
        if crate::edition::digest_bytes(&bytes) != key {
            return Err("排版快照已损坏".into());
        }
        let snap: Snapshot = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        self.checkpoint("恢复前")?;
        write_atomic(&dir.join("pending.json"), &bytes, true)?;
        self.install_snapshot(snap)
    }
    fn install_snapshot(&self, snap: Snapshot) -> Result<(), String> {
        for (name, data) in [
            ("book.json", serde_json::to_vec(&snap.meta)),
            ("structure.json", serde_json::to_vec(&snap.structure)),
        ] {
            write_atomic(
                &self.root.join(name),
                &data.map_err(|e| e.to_string())?,
                true,
            )?;
        }
        write_atomic(&self.root.join("theme.css"), snap.css.as_bytes(), true)?;
        let mut view = self.view_state();
        view.vertical = snap.meta.writing_mode == crate::production::Direction::Vertical;
        self.save_view_state(&view)?;
        self.checkpoint("恢复排版")?;
        fs::remove_file(self.root.join("history/layout/pending.json")).map_err(|e| e.to_string())
    }
    pub(crate) fn recover_layout_snapshot(&self) -> Result<(), String> {
        let path = self.root.join("history/layout/pending.json");
        if path.exists() {
            let _lock = self.lock()?;
            if path.exists() {
                self.install_snapshot(
                    serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
                        .map_err(|e| e.to_string())?,
                )?;
            }
        }
        Ok(())
    }
}

// A portable, completed book is independent of machine-specific profiles,
// provider credentials and pending jobs. Publish project.json last.
impl Project {
    pub fn backup_book(&self, parent: &std::path::Path) -> Result<std::path::PathBuf, String> {
        let _lock = self.lock()?;
        let parent = fs::canonicalize(parent).map_err(|e| e.to_string())?;
        if parent.starts_with(&self.root) {
            return Err("请将备份保存在项目目录之外。".into());
        }
        if !self.is_standalone() && self.completed_pages() as usize != self.pages.len() {
            return Err(
                "请等所选页面全部完成识别后再备份，未完成的回执须在原项目中继续处理。".into(),
            );
        }
        let dir = tempfile::Builder::new()
            .prefix("Scribe-")
            .tempdir_in(&parent)
            .map_err(|e| e.to_string())?;
        let mut snapshot = self.clone();
        if !self.is_standalone() {
            let pdf = dir.path().join("source.pdf");
            fs::copy(&self.source, &pdf).map_err(|e| format!("复制原书失败。{e}"))?;
            if crate::project::file_hash(&pdf)? != self.fingerprint {
                return Err("原书已发生变化，未生成备份。".into());
            }
            snapshot.source = "source.pdf".into();
        } else {
            snapshot.source = "standalone".into();
        }
        for item in [
            "pages",
            "edits",
            "assets",
            "history",
            "book.json",
            "theme.css",
            "structure.json",
            "view.json",
            "review-state.json",
            "reading-index.json",
            "ocr-engine.json",
        ] {
            let path = self.root.join(item);
            if path.try_exists().map_err(|e| e.to_string())? {
                copy_entry(&path, &dir.path().join(item))?;
            }
        }
        // Early projects stored footnotes and boxes only in the job result.
        // Materialize those layouts before dropping the remote response.
        if !self.is_standalone() {
            for page in self.reading_pages()? {
                let path = dir
                    .path()
                    .join(format!("pages/{:05}/layout.json", page.number));
                if !path.exists() {
                    write_atomic(
                        &path,
                        &serde_json::to_vec(&page.layout).map_err(|e| e.to_string())?,
                        false,
                    )?;
                }
            }
        }
        write_atomic(
            &dir.path().join("project.json"),
            &serde_json::to_vec_pretty(&snapshot).map_err(|e| e.to_string())?,
            false,
        )?;
        let copy = Self::open(dir.path())?;
        if !copy.is_standalone() && copy.completed_pages() as usize != self.pages.len() {
            return Err("备份缺少识别页。".into());
        }
        Ok(dir.keep())
    }
}
fn copy_entry(from: &std::path::Path, to: &std::path::Path) -> Result<(), String> {
    let meta = from.symlink_metadata().map_err(|e| e.to_string())?;
    if meta.is_file() {
        fs::copy(from, to).map_err(|e| e.to_string())?;
    } else if meta.is_dir() {
        fs::create_dir(to).map_err(|e| e.to_string())?;
        for item in fs::read_dir(from).map_err(|e| e.to_string())? {
            let item = item.map_err(|e| e.to_string())?;
            copy_entry(&item.path(), &to.join(item.file_name()))?;
        }
    } else {
        return Err("备份中含有符号链接或特殊文件。".into());
    }
    Ok(())
}

#[test]
fn backup_is_portable_and_does_not_copy_remote_receipts() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("book.pdf");
    fs::write(&src, b"pdf").unwrap();
    let book =
        Project::create(&d.path().join("original"), &src, 1, vec![1], "测试".into()).unwrap();
    assert!(book.backup_book(d.path()).is_err());
    write_atomic(&book.page_path(1).join("ocr.md"), b"raw", true).unwrap();
    let dir = book.root.join("ocr/chunk-00000");
    let job = serde_json::json!({"schemaVersion":1,"model":"PaddleOCR-VL-1.8","jobId":"old","originalPages":[1]});
    let result = serde_json::json!({"result":{"layoutParsingResults":[{"markdown":{"text":"raw"},"prunedResult":{"parsing_res_list":[{"block_label":"footnote","block_content":"note"}]}}]}});
    write_atomic(&dir.join("job.json"), job.to_string().as_bytes(), true).unwrap();
    write_atomic(
        &dir.join("result/result.jsonl"),
        result.to_string().as_bytes(),
        true,
    )
    .unwrap();
    book.save_page(1, "saved").unwrap();
    let backup = book.backup_book(d.path()).unwrap();
    let moved = d.path().join("moved");
    fs::rename(backup, &moved).unwrap();
    let copy = Project::open(&moved).unwrap();
    assert!(!copy.root.join("ocr").exists());
    assert_eq!(copy.source, copy.root.join("source.pdf"));
    assert_eq!(copy.reading_pages().unwrap()[0].layout.footnotes, ["note"]);
    assert_eq!(copy.read_page(1).unwrap().unwrap(), "saved");
    copy.walk_history(1, false).unwrap();
    assert_eq!(copy.read_page(1).unwrap().unwrap(), "raw");
    assert_eq!(book.read_page(1).unwrap().unwrap(), "saved");
}
