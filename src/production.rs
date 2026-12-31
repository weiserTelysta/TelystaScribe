use crate::{epub, project::Project, review};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, Default, PartialEq, Eq)]
pub enum Direction {
    #[default]
    Horizontal,
    Vertical,
    Both,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Output {
    pub directory: PathBuf,
    pub review_pages: Vec<u32>,
    #[serde(default)]
    pub reasons: Vec<String>,
    pub warning: bool,
}

fn archive_text(zip: &mut zip::ZipArchive<File>, name: &str) -> Result<String, String> {
    let mut value = String::new();
    zip.by_name(name)
        .map_err(|e| e.to_string())?
        .read_to_string(&mut value)
        .map_err(|e| e.to_string())?;
    Ok(value)
}

fn validate(path: &Path, numbers: &[u32], is_md: bool) -> Result<usize, String> {
    let mut zip = zip::ZipArchive::new(File::open(path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let mut files: Vec<_> = zip
        .file_names()
        .filter(|n| {
            if is_md {
                n.starts_with("chapters/") && n.ends_with(".md")
            } else {
                n.starts_with("EPUB/chapters/") && n.ends_with(".xhtml")
            }
        })
        .map(str::to_owned)
        .collect();
    files.sort();
    let nav = archive_text(&mut zip, if is_md { "index.md" } else { "EPUB/nav.xhtml" })?;
    if !is_md {
        let nav_xml = nav.replacen("<!DOCTYPE html>", "", 1);
        roxmltree::Document::parse(&nav_xml).map_err(|e| format!("EPUB/nav.xhtml 结构错误。{e}"))?;
        let ncx = archive_text(&mut zip, "EPUB/toc.ncx")?;
        roxmltree::Document::parse(&ncx).map_err(|e| format!("EPUB/toc.ncx 结构错误。{e}"))?;
    }
    if files.is_empty() {
        return Err("导出文件没有章节。".into());
    }
    let mut pages = Vec::new();
    for file in &files {
        if !nav.contains(file.trim_start_matches("EPUB/")) {
            return Err(format!("目录缺少章节 {file}"));
        }
        let text = archive_text(&mut zip, file)?;
        if is_md {
            for rest in text.split("<span id=\"p").skip(1) {
                if let Some((number, _)) = rest.split_once("\"></span>")
                    && let Ok(number) = number.parse::<u32>()
                {
                    pages.push(number);
                }
            }
            continue;
        }
        let xml = text.replacen("<!DOCTYPE html>", "", 1);
        let doc = roxmltree::Document::parse(&xml).map_err(|e| format!("{file} 结构错误。{e}"))?;
        let ids: HashSet<_> = doc
            .descendants()
            .filter_map(|n| n.attribute("id"))
            .collect();
        for node in doc.descendants() {
            if node.attribute("role") == Some("doc-pagebreak") {
                let number = node
                    .attribute("id")
                    .and_then(|s| s.strip_prefix('p'))
                    .and_then(|s| s.parse().ok())
                    .ok_or("原页锚点缺少页码。")?;
                pages.push(number);
            }
            if let Some(href) = node.attribute("href") {
                if let Some(reference) = href.strip_prefix('#') {
                    if !ids.contains(reference) {
                        return Err(format!("章节 {file} 有无效注号。"));
                    }
                } else if href.ends_with(".xhtml")
                    && !href.contains("://")
                    && !href.starts_with('/')
                {
                    let target_name = format!("EPUB/chapters/{href}");
                    if zip.by_name(&target_name).is_err() {
                        return Err(format!("章节 {file} 包含无效目录跳转 {href}。"));
                    }
                }
            }
            if let Some(src) = node.attribute("src").and_then(|s| s.strip_prefix("../"))
                && zip.by_name(&format!("EPUB/{src}")).is_err()
            {
                return Err(format!("章节 {file} 缺少插图。"));
            }
        }
    }
    if pages != numbers {
        return Err("导出文件的原页顺序或数量有误。".into());
    }
    Ok(files.len())
}

fn safe_name(title: &str) -> String {
    let cleaned = title.replace(|c: char| c.is_control() || "/\\:*?\"<>|".contains(c), " ");
    let name: String = cleaned.trim_matches([' ', '.']).chars().take(48).collect();
    if name.is_empty() {
        "书稿".into()
    } else {
        name
    }
}

/// Publish a complete, validated set in a new folder. Neither a failed export
/// nor repeating a book can overwrite any previously delivered files.
pub fn publish(project: &Project, base: &Path, direction: Direction) -> Result<Output, String> {
    let _lock = project.lock()?;
    let pages = project.studio_pages()?;
    let expected_pages: Vec<u32> = pages.iter().map(|p| p.number).collect();
    let meta = project.book_meta();
    let structure = project.structure_config();
    let custom_css = project.theme_css();

    fs::create_dir_all(base).map_err(|e| e.to_string())?;
    let staging = tempfile::Builder::new()
        .prefix(".building-")
        .tempdir_in(base)
        .map_err(|e| e.to_string())?;
    let dir = staging.path();
    let title = if meta.title.trim().is_empty() {
        project.title.as_str()
    } else {
        meta.title.as_str()
    };
    let name = safe_name(title);
    let zip = dir.join(format!("{name}（分章 Markdown）.zip"));
    epub::export_markdown_full(&zip, &meta, Some(&structure.block_overrides), &pages)?;
    let chapters = validate(&zip, &expected_pages, true)?;
    for (vertical, label) in [(false, "横排"), (true, "竖排")] {
        if direction != Direction::Both && vertical != (direction == Direction::Vertical) {
            continue;
        }
        let path = dir.join(format!("{name}（{label}）.epub"));
        epub::export_epub_full(
            &path, &meta, &custom_css, Some(&structure.block_overrides),
            vertical, &pages, Some(&project.root),
        )?;
        if validate(&path, &expected_pages, false)? != chapters {
            return Err("导出格式之间的章节数量不一致。".into());
        }
    }
    let (findings, warning) = if project.is_standalone() {
        review::inspect(&pages, Path::new(""), None)
    } else {
        review::inspect(&pages, &project.source, None)
    };
    let mut report = format!(
        "# {} · 校对清单\n\n原 PDF 共选取 {} 页，导出 {} 个章节。已检查原页顺序、EPUB 章节结构、书内注号链接和插图引用。\n\n共 {} 页建议复核。黑带检测针对文字较少的原页，空白页和深色插图也可能被标记。此清单不代表原文已经逐字校勘。\n\n",
        crate::markdown::escape(title),
        pages.len(),
        chapters,
        findings.len()
    );
    if let Some(note) = &warning {
        report.push_str(&format!("**{note}**\n\n"));
    }
    for finding in &findings {
        report.push_str(&format!(
            "- 原第 {} 页　{}\n",
            finding.page,
            finding.reasons.join("、")
        ));
    }
    fs::write(dir.join("校对清单.md"), report).map_err(|e| e.to_string())?;
    let json = serde_json::json!({"title":title,"pages":pages.len(),"chapters":chapters,"direction":direction,"warning":warning,"findings":findings});
    fs::write(
        dir.join("report.json"),
        serde_json::to_vec_pretty(&json).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let suffix = dir.file_name().unwrap().to_string_lossy();
    let directory = base.join(format!(
        "{} · {}",
        name,
        suffix.trim_start_matches(".building-")
    ));
    if directory.exists() {
        return Err("输出目录已存在，请重试。".into());
    }
    project.checkpoint("校验发布")?;
    fs::rename(dir, &directory).map_err(|e| format!("无法发布导出文件。{e}"))?;
    Ok(Output {
        directory,
        review_pages: findings.iter().map(|f| f.page).collect(),
        reasons: findings.iter().map(|f| f.reasons.join(" · ")).collect(),
        warning: warning.is_some(),
    })
}
