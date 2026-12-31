use crate::production::Direction;
use crate::project::{Project, write_atomic};
use crate::reading::{self, BlockOverrideMap, BookProfile};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

const BOOK_META_FILE: &str = "book.json";
const STRUCTURE_FILE: &str = "structure.json";
const THEME_CSS_FILE: &str = "theme.css";
const REVIEW_STATE_FILE: &str = "review-state.json";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Typography {
    #[serde(default = "default_font_preset")]
    pub font_preset: String,
    #[serde(default = "default_line_height")]
    pub line_height: f32,
    #[serde(default = "default_indent_em")]
    pub indent_em: f32,
    #[serde(default = "default_true")]
    pub vertical_tcy: bool,
}

fn default_font_preset() -> String {
    "songti".into()
}
fn default_line_height() -> f32 {
    1.85
}
fn default_indent_em() -> f32 {
    2.0
}
fn default_true() -> bool {
    true
}

impl Default for Typography {
    fn default() -> Self {
        Self {
            font_preset: default_font_preset(),
            line_height: default_line_height(),
            indent_em: default_indent_em(),
            vertical_tcy: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BookMeta {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub translator: String,
    #[serde(default)]
    pub publisher: String,
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub cover: Option<String>,
    #[serde(default)]
    pub profile: BookProfile,
    #[serde(default)]
    pub writing_mode: Direction,
    #[serde(default)]
    pub typography: Typography,
}

fn default_language() -> String {
    "zh-Hans".into()
}

impl BookMeta {
    /// Applies recommended typography and writing mode defaults for a chosen typesetting preset.
    pub fn apply_profile_defaults(&mut self, profile: BookProfile) {
        self.profile = profile;
        match profile {
            BookProfile::Historical => {
                self.writing_mode = Direction::Horizontal;
                self.typography = Typography {
                    font_preset: "songti".into(),
                    line_height: 1.82,
                    indent_em: 2.0,
                    vertical_tcy: true,
                };
            }
            BookProfile::AcademicMonograph => {
                self.writing_mode = Direction::Horizontal;
                self.typography = Typography {
                    font_preset: "songti".into(),
                    line_height: 1.75,
                    indent_em: 2.0,
                    vertical_tcy: true,
                };
            }
            BookProfile::ClassicalPoetry => {
                self.writing_mode = Direction::Horizontal;
                self.typography = Typography {
                    font_preset: "kaiti".into(),
                    line_height: 1.9,
                    indent_em: 2.0,
                    vertical_tcy: true,
                };
            }
            BookProfile::ClassicalVertical => {
                self.writing_mode = Direction::Vertical;
                self.typography = Typography {
                    font_preset: "fangsong".into(),
                    line_height: 1.95,
                    indent_em: 2.0,
                    vertical_tcy: true,
                };
            }
            BookProfile::LiteraryFiction => {
                self.writing_mode = Direction::Horizontal;
                self.typography = Typography {
                    font_preset: "songti".into(),
                    line_height: 1.8,
                    indent_em: 2.0,
                    vertical_tcy: true,
                };
            }
            BookProfile::BilingualEdition => {
                self.writing_mode = Direction::Horizontal;
                self.typography = Typography {
                    font_preset: "songti".into(),
                    line_height: 1.82,
                    indent_em: 0.0,
                    vertical_tcy: true,
                };
            }
            BookProfile::ModernProse => {
                self.writing_mode = Direction::Horizontal;
                self.typography = Typography {
                    font_preset: "heiti".into(),
                    line_height: 1.72,
                    indent_em: 0.0,
                    vertical_tcy: true,
                };
            }
        }
    }
}

impl Default for BookMeta {
    fn default() -> Self {
        Self {
            title: String::new(),
            subtitle: String::new(),
            author: String::new(),
            translator: String::new(),
            publisher: String::new(),
            language: default_language(),
            description: String::new(),
            cover: None,
            profile: BookProfile::Historical,
            writing_mode: Direction::Horizontal,
            typography: Typography::default(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StandaloneChapter {
    pub id: String,
    pub title: String,
    #[serde(default = "default_level")]
    pub level: u8,
    pub markdown: String,
}

fn default_level() -> u8 {
    2
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StructureConfig {
    #[serde(default)]
    pub block_overrides: BlockOverrideMap,
    #[serde(default)]
    pub standalone_chapters: Vec<StandaloneChapter>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ReviewState {
    #[serde(default)]
    pub reviewed_pages: BTreeSet<u32>,
    #[serde(default)]
    pub findings: Vec<crate::review::Finding>,
    #[serde(default)]
    pub warning: Option<String>,
    #[serde(default)]
    pub ai_suggestions: BTreeMap<u32, Vec<crate::review::Suggestion>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChapterSummary {
    pub index: usize,
    pub id: String,
    pub title: String,
    pub level: u8,
    pub start_page: Option<u32>,
    pub end_page: Option<u32>,
    pub block_count: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BlockSummary {
    pub key: String,
    pub page: u32,
    pub block_index: usize,
    pub kind: String,
    pub in_notes: bool,
    pub join: bool,
    pub text: String,
    pub preview: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PreflightIssue {
    pub severity: String, // "error" | "warning" | "info"
    pub category: String,
    pub message: String,
    pub chapter_index: Option<usize>,
    pub page: Option<u32>,
    pub block_key: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PreflightReport {
    pub chapters: usize,
    pub pages: usize,
    pub issues: Vec<PreflightIssue>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CompiledPreview {
    pub chapter_index: usize,
    pub title: String,
    pub level: u8,
    pub css: String,
    pub body_html: String,
    pub toc: Vec<ChapterSummary>,
}

impl Project {
    pub fn book_meta(&self) -> BookMeta {
        let mut meta: BookMeta = fs::read(self.root.join(BOOK_META_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_else(|| BookMeta {
                title: self.title.clone(),
                // v0.2 always exported with the classical verse and annotation rules.
                profile: if self.is_standalone(){BookProfile::Historical}else{BookProfile::ClassicalPoetry},
                writing_mode: if self.view_state().vertical {
                    Direction::Vertical
                } else {
                    Direction::Horizontal
                },
                ..Default::default()
            });
        if meta.title.trim().is_empty() {
            meta.title = self.title.clone();
        }
        meta
    }

    pub fn save_book_meta(&self, meta: &BookMeta) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(meta).map_err(|e| e.to_string())?;
        if fs::read(self.root.join(BOOK_META_FILE)).ok().is_some_and(|old|old.as_slice()==&bytes){return Ok(());}
        self.checkpoint("书目调整前")?;
        write_atomic(&self.root.join(BOOK_META_FILE), &bytes, true)
    }

    pub fn structure_config(&self) -> StructureConfig {
        fs::read(self.root.join(STRUCTURE_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save_structure_config(&self, config: &StructureConfig) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(config).map_err(|e| e.to_string())?;
        if fs::read(self.root.join(STRUCTURE_FILE)).ok().is_some_and(|old|old.as_slice()==&bytes){return Ok(());}
        self.checkpoint("章节调整前")?;
        write_atomic(&self.root.join(STRUCTURE_FILE), &bytes, true)
    }

    pub fn theme_css(&self) -> String {
        fs::read_to_string(self.root.join(THEME_CSS_FILE)).unwrap_or_default()
    }

    pub fn save_theme_css(&self, css: &str) -> Result<(), String> {
        if fs::read(self.root.join(THEME_CSS_FILE)).ok().is_some_and(|old|old.as_slice()==css.as_bytes()){return Ok(());}
        self.checkpoint("样式调整前")?;
        write_atomic(&self.root.join(THEME_CSS_FILE), css.as_bytes(), true)
    }

    pub fn review_state(&self) -> ReviewState {
        fs::read(self.root.join(REVIEW_STATE_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save_review_state(&self, state: &ReviewState) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(state).map_err(|e| e.to_string())?;
        write_atomic(&self.root.join(REVIEW_STATE_FILE), &bytes, true)
    }

    pub fn set_cover_image(&self, source_image: &Path) -> Result<String, String> {
        let ext = source_image
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .ok_or("封面图片缺少扩展名。")?;
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif") {
            return Err("封面仅支持 PNG、JPG、JPEG 或 GIF 图片。".into());
        }
        let bytes = fs::read(source_image).map_err(|e| format!("无法读取封面图片。{e}"))?;
        if bytes.len() > 8_000_000 {
            return Err("封面图片不能超过 8 MB。".into());
        }
        let rel = format!("assets/cover-{}.{ext}", &crate::edition::digest_bytes(&bytes)[..16]);
        write_atomic(&self.root.join(&rel), &bytes, true)?;
        let mut meta = self.book_meta();
        meta.cover = Some(rel.clone());
        self.save_book_meta(&meta)?;
        Ok(rel)
    }

    pub fn is_standalone(&self) -> bool {
        self.source_kind == "standalone"
    }

    fn read_page_blocks_owned(&self, page: u32) -> Result<Vec<String>, String> {
        let raw = if self.is_standalone() {
            let structure = self.structure_config();
            let idx = (page as usize).saturating_sub(1);
            let ch = structure
                .standalone_chapters
                .get(idx)
                .ok_or("章节不存在。")?;
            let prefix = "#".repeat(ch.level.clamp(1, 3) as usize);
            let trimmed = ch.markdown.trim();
            if trimmed.starts_with('#') {
                trimmed.to_owned()
            } else {
                format!("{prefix} {}\n\n{trimmed}", ch.title)
            }
        } else {
            self.read_page(page)?
                .ok_or_else(|| format!("原第 {page} 页尚未识别。"))?
        };
        let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
        let page_obj = reading::Page {
            number: page,
            markdown: normalized,
            assets_dir: None,
            boundary: reading::Boundary::Auto,
            layout: reading::Layout::default(),
        };
        Ok(reading::page_blocks(&page_obj)
            .into_iter()
            .map(str::to_owned)
            .collect())
    }

    fn write_page_blocks_owned(&self, page: u32, blocks: &[String]) -> Result<(), String> {
        let joined = blocks
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        if self.is_standalone() {
            let mut structure = self.structure_config();
            let idx = (page as usize).saturating_sub(1);
            let ch = structure
                .standalone_chapters
                .get_mut(idx)
                .ok_or("章节不存在。")?;
            ch.markdown = joined;
            self.save_structure_config(&structure)
        } else {
            self.save_page(page, &joined)
        }
    }

    fn shift_overrides_for_page(&self, page: u32, from_idx: usize, delta: isize) -> Result<(), String> {
        let mut structure = self.structure_config();
        let mut next_map = BTreeMap::new();
        for (k, v) in structure.block_overrides {
            if let Some((p_str, i_str)) = k.split_once(':')
                && let (Ok(p), Ok(idx)) = (p_str.parse::<u32>(), i_str.parse::<usize>())
                && p == page
            {
                if delta < 0 && idx == from_idx {
                    continue;
                }
                if idx >= from_idx {
                    let shifted = (idx as isize + delta).max(0) as usize;
                    next_map.insert(reading::block_key(p, shifted), v);
                    continue;
                }
            }
            next_map.insert(k, v);
        }
        structure.block_overrides = next_map;
        self.save_structure_config(&structure)
    }

    /// Updates the text of a single block directly from the EPUB Studio editor.
    pub fn update_block_text(
        &self,
        page: u32,
        block_index: usize,
        new_text: &str,
    ) -> Result<(), String> {
        let mut blocks = self.read_page_blocks_owned(page)?;
        if block_index >= blocks.len() {
            return Err("段落索引超出本页范围。".into());
        }
        blocks[block_index] = new_text.trim().to_owned();
        self.write_page_blocks_owned(page, &blocks)
    }

    /// Merges block `block_index` with `block_index + 1` on the same page.
    pub fn merge_block_with_next(
        &self,
        page: u32,
        block_index: usize,
        separator: &str,
    ) -> Result<(), String> {
        let mut blocks = self.read_page_blocks_owned(page)?;
        if block_index + 1 >= blocks.len() {
            return Err("当前块已是本页最后一块，无法与下段合并。".into());
        }
        let next = blocks.remove(block_index + 1);
        blocks[block_index] = format!("{}{separator}{}", blocks[block_index], next);
        self.write_page_blocks_owned(page, &blocks)?;
        self.shift_overrides_for_page(page, block_index + 1, -1)
    }

    /// Inserts a new block immediately after `block_index`.
    pub fn insert_block_after(
        &self,
        page: u32,
        block_index: usize,
        text: &str,
    ) -> Result<(), String> {
        let mut blocks = self.read_page_blocks_owned(page)?;
        let pos = (block_index + 1).min(blocks.len());
        blocks.insert(pos, text.trim().to_owned());
        self.write_page_blocks_owned(page, &blocks)?;
        self.shift_overrides_for_page(page, pos, 1)
    }

    /// Deletes a block from the page (preserving at least one empty block if last).
    pub fn delete_block(&self, page: u32, block_index: usize) -> Result<(), String> {
        let mut blocks = self.read_page_blocks_owned(page)?;
        if block_index >= blocks.len() {
            return Err("段落索引超出本页范围。".into());
        }
        blocks.remove(block_index);
        self.write_page_blocks_owned(page, &blocks)?;
        self.shift_overrides_for_page(page, block_index, -1)
    }

    /// Splits a single block at UTF-8 byte offset (clamped to char boundary) into two adjacent blocks.
    pub fn split_block(
        &self,
        page: u32,
        block_index: usize,
        char_offset: usize,
    ) -> Result<(), String> {
        let mut blocks = self.read_page_blocks_owned(page)?;
        if block_index >= blocks.len() {
            return Err("段落索引超出本页范围。".into());
        }
        let original = &blocks[block_index];
        let byte_idx = original
            .char_indices()
            .nth(char_offset)
            .map(|(idx, _)| idx)
            .unwrap_or(original.len());
        let left = original[..byte_idx].trim().to_owned();
        let right = original[byte_idx..].trim().to_owned();
        if left.is_empty() || right.is_empty() {
            return Err("请将光标放在段落文字中间位置再拆分。".into());
        }
        blocks[block_index] = left;
        blocks.insert(block_index + 1, right);
        self.write_page_blocks_owned(page, &blocks)?;
        self.shift_overrides_for_page(page, block_index + 1, 1)
    }

    /// Merges a contiguous range of blocks `[start_index..=end_index]` on the same page into one block.
    pub fn merge_block_range(
        &self,
        page: u32,
        start_index: usize,
        end_index: usize,
        separator: &str,
    ) -> Result<(), String> {
        let mut blocks = self.read_page_blocks_owned(page)?;
        if start_index >= end_index || end_index >= blocks.len() {
            return Err("请选择同一页内至少两个连续段落进行合并。".into());
        }
        let merged = blocks[start_index..=end_index].join(separator);
        let removed = end_index - start_index;
        blocks.splice(start_index..=end_index, std::iter::once(merged));
        self.write_page_blocks_owned(page, &blocks)?;
        // Shift overrides for indices after start_index down by `removed`
        let mut structure = self.structure_config();
        let mut next_map = BTreeMap::new();
        for (k, v) in structure.block_overrides {
            if let Some((p_str, i_str)) = k.split_once(':')
                && let (Ok(p), Ok(idx)) = (p_str.parse::<u32>(), i_str.parse::<usize>())
                && p == page
            {
                if idx > start_index && idx <= end_index {
                    continue;
                }
                if idx > end_index {
                    next_map.insert(reading::block_key(p, idx - removed), v);
                    continue;
                }
            }
            next_map.insert(k, v);
        }
        structure.block_overrides = next_map;
        self.save_structure_config(&structure)
    }

    fn remap_overrides_for_page(
        overrides: &mut BlockOverrideMap,
        page: u32,
        index_map: &[usize],
    ) {
        if index_map.is_empty() {
            return;
        }
        let mut next_map = BTreeMap::new();
        for (k, v) in std::mem::take(overrides) {
            if let Some((p_str, i_str)) = k.split_once(':')
                && let (Ok(p), Ok(old_idx)) = (p_str.parse::<u32>(), i_str.parse::<usize>())
                && p == page
            {
                if let Some(&new_idx) = index_map.get(old_idx) {
                    let new_key = reading::block_key(p, new_idx);
                    next_map.entry(new_key).or_insert(v);
                }
                continue;
            }
            next_map.insert(k, v);
        }
        *overrides = next_map;
    }

    /// Deterministically merges OCR physical line-wraps (`\n\n` splitting mid-sentence lines)
    /// in a single page or across all recognized pages, remapping `structure.json` block
    /// overrides cleanly. Returns `(pages_updated, total_merges)`.
    pub fn unwrap_broken_paragraphs(&self, target_page: Option<u32>) -> Result<(usize, usize), String> {
        let profile = self.book_meta().profile;
        let mut structure = self.structure_config();
        let mut overrides_dirty = false;
        if self.is_standalone() {
            let mut pages_updated = 0usize;
            let mut total_merges = 0usize;
            for (idx, ch) in structure.standalone_chapters.iter_mut().enumerate() {
                let p = (idx + 1) as u32;
                if target_page.is_some_and(|tp| tp != p) {
                    continue;
                }
                let (next, merges, map) = reading::unwrap_broken_lines_with_map(&ch.markdown, profile);
                if merges > 0 {
                    ch.markdown = next;
                    Self::remap_overrides_for_page(&mut structure.block_overrides, p, &map);
                    pages_updated += 1;
                    total_merges += merges;
                }
            }
            if pages_updated > 0 {
                self.save_structure_config(&structure)?;
            }
            return Ok((pages_updated, total_merges));
        }

        let pages: Vec<u32> = match target_page {
            Some(p) => vec![p],
            None => self.pages.clone(),
        };
        let mut pages_updated = 0usize;
        let mut total_merges = 0usize;
        for p in pages {
            let Some(raw) = self.read_page(p)? else {
                continue;
            };
            let (next, merges, map) = reading::unwrap_broken_lines_with_map(&raw, profile);
            if merges > 0 {
                self.save_page(p, &next)?;
                Self::remap_overrides_for_page(&mut structure.block_overrides, p, &map);
                overrides_dirty = true;
                pages_updated += 1;
                total_merges += merges;
            }
        }
        if overrides_dirty {
            self.save_structure_config(&structure)?;
        }
        Ok((pages_updated, total_merges))
    }

    /// Runs an in-studio EPUB 3 preflight audit (metadata, cover, structure, images, notes, chapter length).
    pub fn run_preflight(&self) -> Result<PreflightReport, String> {
        let meta = self.book_meta();
        let structure = self.structure_config();
        let pages = self.studio_pages()?;
        let sections = reading::sections_with_options(
            &pages,
            &meta.title,
            meta.profile,
            Some(&structure.block_overrides),
        )?;
        let mut issues = Vec::new();

        if meta.title.trim().is_empty() {
            issues.push(PreflightIssue {
                severity: "error".into(),
                category: "元数据".into(),
                message: "缺少书名（dc:title）。".into(),
                chapter_index: None,
                page: None,
                block_key: None,
            });
        }
        if meta.author.trim().is_empty() {
            issues.push(PreflightIssue {
                severity: "warning".into(),
                category: "元数据".into(),
                message: "未填写作者（dc:creator），建议在「书目样式」中补充。".into(),
                chapter_index: None,
                page: None,
                block_key: None,
            });
        }
        if meta.cover.is_none() {
            issues.push(PreflightIssue {
                severity: "info".into(),
                category: "封面".into(),
                message: "将用书名和作者自动生成封面，也可在书目中替换。".into(),
                chapter_index: None,
                page: None,
                block_key: None,
            });
        }

        let running_artifacts = reading::detect_running_artifacts(&pages, &meta.title);
        if !running_artifacts.is_empty() {
            let affected_pages: BTreeSet<u32> = running_artifacts.iter().map(|(p, _)| *p).collect();
            issues.push(PreflightIssue {
                severity: "info".into(),
                category: "页眉页码".into(),
                message: format!(
                    "已自动识别并隐藏 {} 处残留页眉/页码（涉及 {} 页），不再阻断跨页接段。",
                    running_artifacts.len(),
                    affected_pages.len()
                ),
                chapter_index: None,
                page: affected_pages.first().copied(),
                block_key: None,
            });
        }

        // Precompute inline footnote refs per page so we can flag unpaired footnotes accurately.
        let mut page_inline_refs: BTreeMap<u32, BTreeSet<String>> = BTreeMap::new();
        for section in &sections {
            for block in &section.blocks {
                if !block.in_notes && !block.hoisted_footnote && block.kind != reading::Kind::Ignored
                {
                    page_inline_refs
                        .entry(block.page.number)
                        .or_default()
                        .extend(reading::extract_inline_ref_keys(block.text));
                }
            }
        }
        let mut checked_layout_fn_pages: BTreeSet<u32> = BTreeSet::new();

        for (sec_idx, section) in sections.iter().enumerate() {
            let visible_blocks = section
                .blocks
                .iter()
                .filter(|b| b.kind != reading::Kind::Ignored && !b.text.trim().is_empty())
                .count();
            if visible_blocks == 0 {
                issues.push(PreflightIssue {
                    severity: "warning".into(),
                    category: "章节结构".into(),
                    message: format!("第 {} 章《{}》没有可见正文内容。", sec_idx + 1, section.title),
                    chapter_index: Some(sec_idx),
                    page: section.blocks.first().map(|b| b.page.number),
                    block_key: None,
                });
            }
            if let (Some(first), Some(last)) = (section.blocks.first(), section.blocks.last()) {
                let span = last.page.number.saturating_sub(first.page.number) + 1;
                if span >= 35 {
                    issues.push(PreflightIssue {
                        severity: "info".into(),
                        category: "章节长度".into(),
                        message: format!(
                            "《{}》跨越 {span} 页（P{}–P{}），请确认是否遗漏了子章标题。",
                            section.title, first.page.number, last.page.number
                        ),
                        chapter_index: Some(sec_idx),
                        page: Some(first.page.number),
                        block_key: None,
                    });
                }
            }
            for block in &section.blocks {
                if block.kind == reading::Kind::Ignored {
                    continue;
                }
                let key = reading::block_key(block.page.number, block.block_index);
                if block.text.contains('\u{FFFD}') {
                    issues.push(PreflightIssue {
                        severity: "error".into(),
                        category: "编码异常".into(),
                        message: format!("原第 {} 页包含无法解码的乱码字符 \u{FFFD}。", block.page.number),
                        chapter_index: Some(sec_idx),
                        page: Some(block.page.number),
                        block_key: Some(key.clone()),
                    });
                }
                if block.text.match_indices("imgs/").any(|(i, _)| {
                    let name = block.text[i..]
                        .split(['"', '\'', ')', ' ', '<', '>', '\n'])
                        .next()
                        .unwrap_or("");
                    !crate::epub::valid_image(block.page, name)
                }) {
                    issues.push(PreflightIssue {
                        severity: "error".into(),
                        category: "缺失插图".into(),
                        message: format!(
                            "原第 {} 页引用的本地插图文件不存在或损坏。",
                            block.page.number
                        ),
                        chapter_index: Some(sec_idx),
                        page: Some(block.page.number),
                        block_key: Some(key.clone()),
                    });
                }

                // Check unpaired hoisted footnote definitions (hints that OCR flattened superscript into bare digit)
                if block.hoisted_footnote
                    && !block.join
                    && let Some((fn_key, marker)) = reading::footnote_def_key(block.text)
                {
                    let alt_num = fn_key.strip_prefix("circ:").map(|n| format!("num:{n}"));
                    let has_ref = |p: u32| {
                        page_inline_refs.get(&p).is_some_and(|set| {
                            set.contains(&fn_key)
                                || alt_num.as_ref().is_some_and(|a| set.contains(a))
                        })
                    };
                    if !has_ref(block.page.number)
                        && !block
                            .page
                            .number
                            .checked_sub(1)
                            .is_some_and(has_ref)
                    {
                        issues.push(PreflightIssue {
                            severity: "warning".into(),
                            category: "注释核对".into(),
                            message: format!(
                                "原第 {} 页底部存在注释「{}」，但正文未检出对应上标注号（疑似 OCR 将上标识成了普通数字或漏识）。",
                                block.page.number, marker
                            ),
                            chapter_index: Some(sec_idx),
                            page: Some(block.page.number),
                            block_key: Some(key.clone()),
                        });
                    }
                    // Flag unfinished hoisted footnote when next page doesn't have an automatic continuation
                    let tail = block
                        .text
                        .trim_end()
                        .trim_end_matches(['」', '』', '”', '’', '》', '）', ')', '】', '〕', '"']);
                    if !tail.is_empty()
                        && !tail.ends_with(['。', '！', '？', '!', '?', '.', '…'])
                        && !section.blocks.iter().any(|b| {
                            b.page.number == block.page.number.saturating_add(1)
                                && b.hoisted_footnote
                                && b.join
                        })
                    {
                        issues.push(PreflightIssue {
                            severity: "info".into(),
                            category: "跨页长注".into(),
                            message: format!(
                                "原第 {} 页末尾注释未以句末标点结束，请核对第 {} 页底部是否存在无编号续注。",
                                block.page.number,
                                block.page.number + 1
                            ),
                            chapter_index: Some(sec_idx),
                            page: Some(block.page.number),
                            block_key: Some(key.clone()),
                        });
                    }
                }
                if checked_layout_fn_pages.insert(block.page.number) {
                    for note in &block.page.layout.footnotes {
                        if block.page.markdown.contains(note) {
                            continue;
                        }
                        if let Some((fn_key, marker)) = reading::footnote_def_key(note) {
                            let alt_num = fn_key.strip_prefix("circ:").map(|n| format!("num:{n}"));
                            let has_ref = page_inline_refs
                                .get(&block.page.number)
                                .is_some_and(|set| {
                                    set.contains(&fn_key)
                                        || alt_num.as_ref().is_some_and(|a| set.contains(a))
                                });
                            if !has_ref {
                                issues.push(PreflightIssue {
                                    severity: "warning".into(),
                                    category: "注释核对".into(),
                                    message: format!(
                                        "原第 {} 页版面脚注「{}」未在正文检出对应注号，请核对正文是否漏标上标。",
                                        block.page.number, marker
                                    ),
                                    chapter_index: Some(sec_idx),
                                    page: Some(block.page.number),
                                    block_key: Some(key.clone()),
                                });
                            }
                        }
                    }
                }
            }
        }

        Ok(PreflightReport {
            chapters: sections.len(),
            pages: pages.len(),
            issues,
        })
    }

    /// Converts standalone chapters into synthetic `reading::Page` records so the unified
    /// EPUB / Markdown / preview pipeline handles both OCR and standalone projects cleanly.
    pub fn studio_pages(&self) -> Result<Vec<reading::Page>, String> {
        if !self.is_standalone() {
            return self.reading_pages();
        }
        let config = self.structure_config();
        let assets_root = self.root.join("assets");
        let assets_dir = assets_root.is_dir().then_some(assets_root);
        let mut pages = Vec::new();
        for (i, chapter) in config.standalone_chapters.iter().enumerate() {
            let prefix = "#".repeat(chapter.level.clamp(1, 3) as usize);
            let trimmed = chapter.markdown.trim();
            let markdown = if trimmed.starts_with('#') {
                trimmed.to_owned()
            } else {
                format!("{prefix} {}\n\n{trimmed}", chapter.title)
            };
            pages.push(reading::Page {
                number: (i + 1) as u32,
                markdown: markdown.replace("\r\n", "\n").replace('\r', "\n"),
                assets_dir: assets_dir.clone(),
                boundary: reading::Boundary::Separate,
                layout: reading::Layout::default(),
            });
        }
        if pages.is_empty() {
            pages.push(reading::Page {
                number: 1,
                markdown: format!("# {}\n\n", self.title),
                assets_dir,
                boundary: reading::Boundary::Separate,
                layout: reading::Layout::default(),
            });
        }
        Ok(pages)
    }
}

pub fn build_css(meta: &BookMeta, custom_css: &str) -> String {
    let font_family = match meta.typography.font_preset.as_str() {
        "kaiti" => r#""Kaiti SC", "STKaiti", "LXGW WenKai", "Noto Serif CJK SC", serif"#,
        "heiti" => r#""PingFang SC", "Noto Sans CJK SC", "Microsoft YaHei", sans-serif"#,
        "fangsong" => r#""FangSong", "STFangsong", "Noto Serif CJK SC", serif"#,
        _ => r#""Songti SC", "Noto Serif CJK SC", "Noto Serif CJK TC", "SimSun", serif"#,
    };
    let line_height = meta.typography.line_height.clamp(1.2, 2.8);
    let indent = meta.typography.indent_em.clamp(0.0, 4.0);
    let tcy = if meta.typography.vertical_tcy {
        "html.vertical .tcy { text-combine-upright: all; -webkit-text-combine: horizontal; }\nhtml.vertical sup { text-combine-upright: all; }"
    } else {
        ""
    };
    let profile_css = match meta.profile {
        BookProfile::AcademicMonograph => {
            "h1, h2 { border-bottom: 1px solid #d4dcd6; padding-bottom: 0.25em; }\nblockquote { font-family: \"Kaiti SC\", \"STKaiti\", serif; font-size: 0.95em; }\n.notes { font-size: 0.87em; line-height: 1.65; border-top: 1px solid #d4dcd6; padding-top: 0.6em; margin-top: 1.4em; }"
        }
        BookProfile::ClassicalVertical => {
            "h1, h2 { letter-spacing: 0.12em; }\nblockquote { border-inline-start-width: 1px; }\n.notes { font-size: 0.88em; }"
        }
        BookProfile::LiteraryFiction => {
            "h1, h2 { text-align: center; margin-block: 1.8em 1.2em; letter-spacing: 0.08em; }\np { margin-block: 0.42em; }"
        }
        BookProfile::BilingualEdition => {
            "p { margin-block: 0.68em; }\nblockquote { font-style: italic; }"
        }
        BookProfile::ModernProse => {
            "h1, h2, h3 { font-weight: 700; }\np { margin-block: 0.72em; }"
        }
        BookProfile::Historical | BookProfile::ClassicalPoetry => "",
    };
    let mut css = format!(
        r#"html {{ background-color: transparent; }}
html.vertical {{ -epub-writing-mode: vertical-rl; writing-mode: vertical-rl; text-orientation: mixed; }}
html.horizontal {{ writing-mode: horizontal-tb; }}
body {{ margin: 5%; font-family: {font_family}; line-height: {line_height:.2}; line-break: strict; }}
h1, h2, h3, h4 {{ line-height: 1.45; margin-block: 1.35em 0.7em; break-after: avoid; }}
h1 {{ font-size: 1.55em; }}
h2 {{ font-size: 1.28em; }}
h3 {{ font-size: 1.06em; }}
p {{ margin-block: 0.48em; orphans: 2; widows: 2; overflow-wrap: break-word; word-wrap: break-word; }}
main > p, main > .ts-block > p {{ text-indent: {indent:.2}em; }}
main > p.caption, main > p:only-child, main > .ts-block > p.caption {{ text-indent: 0; }}
blockquote {{ margin-block: 0.9em; margin-inline: 1.6em; padding-inline-start: 0.9em; border-inline-start: 2px solid #9aa8a0; color: #36453f; }}
.poem {{ margin-block: 1em 1.3em; margin-inline-start: 1.4em; line-height: {line_height:.2}; }}
.verse-line {{ display: block; break-inside: avoid; }}
.notes, .footnotes {{ font-size: 0.91em; line-height: 1.75; }}
.notes p, aside.footnote p {{ margin-block: 0.55em; text-indent: 0; }}
section.footnotes {{ margin-top: 2em; padding-top: 0.8em; border-top: 1px solid #c9d4cd; }}
section.footnotes > h3 {{ font-size: 1.02em; margin-block: 0 0.6em; }}
aside.footnote {{ margin-block: 0.45em; }}
.fn-num {{ font-weight: 600; margin-inline-end: 0.25em; }}
.noteref {{ text-decoration: none; }}
.footnote-backref {{ text-decoration: none; font-size: 0.85em; opacity: 0.72; margin-inline-start: 0.35em; }}
p.toc-entry {{ text-indent: 0; line-height: 1.9; }}
a.toc-link {{ text-decoration: none; border-bottom: 1px dotted currentColor; }}
sup {{ font-size: 0.74em; line-height: 0; }}
a {{ color: inherit; text-decoration: underline; text-decoration-thickness: .05em; text-underline-offset: .14em; }}
.poem a, h2 a {{ font-size: .8em; line-height: 0; font-weight: normal; }}
figure {{ margin: 1em 0; text-align: center; break-inside: avoid; }}
figure img, img {{ max-width: 100%; max-height: 65vh; }}
figcaption, .caption {{ text-align: center; font-size: 0.9em; }}
.ocr-table {{ border-collapse: collapse; margin-block: 1em; font-size: 0.92em; }}
.ocr-table th, .ocr-table td {{ border: 1px solid currentColor; padding: 0.35em; overflow-wrap: anywhere; }}
.align-left, .align-left p, .align-left h1, .align-left h2, .align-left h3 {{ text-align: left; }}
.align-center, .align-center p, .align-center h1, .align-center h2, .align-center h3 {{ text-align: center; text-indent: 0; }}
.align-right, .align-right p, .align-right h1, .align-right h2, .align-right h3 {{ text-align: right; text-indent: 0; }}
.no-indent, .no-indent p {{ text-indent: 0; }}
.page-break-before {{ break-before: page; page-break-before: always; }}
{profile_css}
{tcy}
"#
    );
    if !custom_css.trim().is_empty() {
        css.push_str("\n/* Custom theme.css */\n");
        css.push_str(custom_css);
        css.push('\n');
    }
    css
}

/// Imports a standalone Markdown file (splitting into chapters by `#` / `##` headings)
/// into a standalone project directory editable in the EPUB Studio.
pub fn import_markdown_file(
    root: &Path,
    markdown_path: &Path,
    title: Option<String>,
) -> Result<Project, String> {
    let raw = fs::read_to_string(markdown_path).map_err(|e| format!("无法读取 Markdown 文件。{e}"))?;
    let fallback_title = markdown_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "未命名书稿".into());
    let title = title
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty())
        .unwrap_or(fallback_title);
    import_markdown_text(root, &title, &raw, markdown_path.parent())
}

pub fn import_markdown_text(
    root: &Path,
    title: &str,
    raw: &str,
    relative_base: Option<&Path>,
) -> Result<Project, String> {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut chapters = Vec::new();
    let mut current_title = title.to_owned();
    let mut current_level = 1u8;
    let mut current_lines: Vec<String> = Vec::new();
    let mut img_counter = 0usize;
    let assets_imgs = root.join("assets").join("imgs");

    let flush = |chapters: &mut Vec<StandaloneChapter>,
                 title: &str,
                 level: u8,
                 lines: &mut Vec<String>| {
        let body = lines.join("\n").trim().to_owned();
        if !body.is_empty() || chapters.is_empty() {
            let id = format!("ch-{:04}", chapters.len() + 1);
            chapters.push(StandaloneChapter {
                id,
                title: title.to_owned(),
                level,
                markdown: body,
            });
        }
        lines.clear();
    };

    for line in normalized.lines() {
        let trimmed = line.trim();
        if (trimmed.starts_with("# ") || trimmed.starts_with("## "))
            && !trimmed.starts_with("###")
        {
            if !current_lines.iter().all(|l| l.trim().is_empty()) {
                flush(&mut chapters, &current_title, current_level, &mut current_lines);
            }
            let level = if trimmed.starts_with("## ") { 2 } else { 1 };
            current_title = trimmed.trim_start_matches('#').trim().to_owned();
            current_level = level;
            continue;
        }
        // Copy relative local images into assets/imgs/ when present.
        let mut rewritten = line.to_owned();
        if let Some(base) = relative_base
            && let Some(start) = line.find("](")
            && let Some(end) = line[start + 2..].find(')')
        {
            let target = &line[start + 2..start + 2 + end];
            if !target.contains("://") && !target.starts_with('#') {
                let candidate = base.join(target);
                if candidate.is_file()
                    && let Some(ext) = candidate.extension().and_then(|e| e.to_str())
                    && matches!(ext.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "gif")
                    && let Ok(bytes) = fs::read(&candidate)
                    && bytes.len() <= 8_000_000
                {
                    img_counter += 1;
                    let name = format!("img-{img_counter:04}.{}", ext.to_ascii_lowercase());
                    let _ = write_atomic(&assets_imgs.join(&name), &bytes, true);
                    rewritten = format!(
                        "{}](imgs/{name}){}",
                        &line[..start],
                        &line[start + 2 + end + 1..]
                    );
                }
            }
        }
        current_lines.push(rewritten);
    }
    if !current_lines.is_empty() || chapters.is_empty() {
        flush(&mut chapters, &current_title, current_level, &mut current_lines);
    }

    let project = Project::create_standalone(root, title.to_owned(), chapters.len() as u32)?;
    let meta = BookMeta {
        title: title.to_owned(),
        profile: BookProfile::ModernProse,
        ..Default::default()
    };
    project.save_book_meta(&meta)?;
    project.save_structure_config(&StructureConfig {
        block_overrides: BTreeMap::new(),
        standalone_chapters: chapters,
    })?;
    Ok(project)
}

/// Imports an existing EPUB 3 file into a standalone TelystaScribe project for visual editing & re-export.
pub fn import_epub_file(root: &Path, epub_path: &Path) -> Result<Project, String> {
    let file = fs::File::open(epub_path).map_err(|e| format!("无法打开 EPUB 文件。{e}"))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("EPUB 压缩包无效。{e}"))?;

    let container_xml = read_zip_string(&mut zip, "META-INF/container.xml")?;
    let container_doc =
        roxmltree::Document::parse(&container_xml).map_err(|e| format!("container.xml 无效。{e}"))?;
    let opf_path = container_doc
        .descendants()
        .find(|n| n.has_tag_name("rootfile"))
        .and_then(|n| n.attribute("full-path"))
        .ok_or("EPUB 缺少 OPF 入口文件。")?
        .to_owned();
    let opf_dir = Path::new(&opf_path)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();

    let opf_xml = read_zip_string(&mut zip, &opf_path)?;
    let opf_doc = roxmltree::Document::parse(&opf_xml).map_err(|e| format!("OPF 文件无效。{e}"))?;

    let mut meta = BookMeta {
        profile: BookProfile::Historical,
        ..Default::default()
    };
    for node in opf_doc.descendants().filter(|n| n.is_element()) {
        let name = node.tag_name().name();
        let text = node.text().unwrap_or("").trim();
        if text.is_empty() {
            continue;
        }
        match name {
            "title" if meta.title.is_empty() => meta.title = text.to_owned(),
            "creator" if meta.author.is_empty() => meta.author = text.to_owned(),
            "publisher" if meta.publisher.is_empty() => meta.publisher = text.to_owned(),
            "language" => meta.language = text.to_owned(),
            "description" if meta.description.is_empty() => meta.description = text.to_owned(),
            _ => {}
        }
    }
    if meta.title.is_empty() {
        meta.title = epub_path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "导入的电子书".into());
    }
    if let Some(spine) = opf_doc.descendants().find(|n| n.has_tag_name("spine"))
        && spine.attribute("page-progression-direction") == Some("rtl")
    {
        meta.writing_mode = Direction::Vertical;
    }

    let mut manifest: BTreeMap<String, (String, String, String)> = BTreeMap::new();
    for item in opf_doc
        .descendants()
        .filter(|n| n.is_element() && n.has_tag_name("item"))
    {
        if let (Some(id), Some(href), Some(media_type)) = (
            item.attribute("id"),
            item.attribute("href"),
            item.attribute("media-type"),
        ) {
            let props = item.attribute("properties").unwrap_or("").to_owned();
            manifest.insert(
                id.to_owned(),
                (href.to_owned(), media_type.to_owned(), props),
            );
        }
    }

    fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let mut image_map: BTreeMap<String, String> = BTreeMap::new();
    let mut img_seq = 0usize;
    let mut imported_css = String::new();

    for (href, media_type, props) in manifest.values() {
        let full = join_zip_path(&opf_dir, href);
        if media_type.starts_with("image/") {
            let ext = Path::new(href)
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_else(|| "png".into());
            if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif") {
                continue;
            }
            if let Ok(bytes) = read_zip_bytes(&mut zip, &full)
                && bytes.len() <= 8_000_000
            {
                if props.split_whitespace().any(|p| p == "cover-image") {
                    let cover_rel = format!("assets/cover.{ext}");
                    write_atomic(&root.join(&cover_rel), &bytes, true)?;
                    meta.cover = Some(cover_rel);
                } else {
                    img_seq += 1;
                    let local_rel = format!("imgs/epub-{img_seq:04}.{ext}");
                    write_atomic(&root.join("assets").join(&local_rel), &bytes, true)?;
                    image_map.insert(full, local_rel);
                }
            }
        } else if media_type == "text/css"
            && let Ok(css) = read_zip_string(&mut zip, &full)
        {
            imported_css.push_str(&css);
            imported_css.push('\n');
        }
    }

    let spine_ids: Vec<String> = opf_doc
        .descendants()
        .filter(|n| n.is_element() && n.has_tag_name("itemref"))
        .filter_map(|n| n.attribute("idref").map(str::to_owned))
        .collect();

    let mut chapters = Vec::new();
    for idref in spine_ids {
        let Some((href, media_type, props)) = manifest.get(&idref) else {
            continue;
        };
        if !media_type.contains("html") || props.split_whitespace().any(|p| p == "nav") {
            continue;
        }
        let full = join_zip_path(&opf_dir, href);
        let Ok(xhtml) = read_zip_string(&mut zip, &full) else {
            continue;
        };
        let chapter_dir = Path::new(&full)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (chap_title, chap_level, md) = extract_xhtml_to_markdown(&xhtml, &chapter_dir, &image_map);
        if md.trim().is_empty() {
            continue;
        }
        chapters.push(StandaloneChapter {
            id: format!("ch-{:04}", chapters.len() + 1),
            title: if chap_title.is_empty() {
                format!("第 {} 章", chapters.len() + 1)
            } else {
                chap_title
            },
            level: chap_level,
            markdown: md,
        });
    }

    let project = Project::create_standalone(root, meta.title.clone(), chapters.len().max(1) as u32)?;
    project.save_book_meta(&meta)?;
    project.save_structure_config(&StructureConfig {
        block_overrides: BTreeMap::new(),
        standalone_chapters: chapters,
    })?;
    if !imported_css.trim().is_empty() {
        project.save_theme_css(&imported_css)?;
    }
    Ok(project)
}

fn read_zip_bytes(zip: &mut zip::ZipArchive<fs::File>, name: &str) -> Result<Vec<u8>, String> {
    let entry = zip
        .by_name(name)
        .map_err(|e| format!("EPUB 缺少文件 {name}。{e}"))?;
    let mut buf = Vec::new();
    entry
        .take(32_000_000)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    Ok(buf)
}

fn read_zip_string(zip: &mut zip::ZipArchive<fs::File>, name: &str) -> Result<String, String> {
    let bytes = read_zip_bytes(zip, name)?;
    String::from_utf8(bytes).map_err(|_| format!("文件 {name} 不是有效的 UTF-8。"))
}

fn join_zip_path(dir: &str, href: &str) -> String {
    let combined = if dir.is_empty() {
        PathBuf::from(href)
    } else {
        Path::new(dir).join(href)
    };
    let mut parts: Vec<String> = Vec::new();
    for comp in combined.components() {
        match comp {
            Component::Normal(s) => parts.push(s.to_string_lossy().into_owned()),
            Component::ParentDir => {
                parts.pop();
            }
            _ => {}
        }
    }
    parts.join("/")
}

fn extract_xhtml_to_markdown(
    xhtml: &str,
    chapter_dir: &str,
    image_map: &BTreeMap<String, String>,
) -> (String, u8, String) {
    let cleaned = xhtml.replacen("<!DOCTYPE html>", "", 1);
    let Ok(doc) = roxmltree::Document::parse(&cleaned) else {
        return (String::new(), 2, String::new());
    };
    let doc_title = doc
        .descendants()
        .find(|n| n.has_tag_name("title"))
        .and_then(|n| n.text())
        .unwrap_or("")
        .trim()
        .to_owned();
    let Some(body) = doc
        .descendants()
        .find(|n| n.has_tag_name("main"))
        .or_else(|| doc.descendants().find(|n| n.has_tag_name("body")))
    else {
        return (doc_title, 2, String::new());
    };

    let mut heading_title = String::new();
    let mut heading_level = 2u8;
    let mut blocks = Vec::new();

    for node in body.children().filter(|n| n.is_element()) {
        let tag = node.tag_name().name();
        match tag {
            "h1" | "h2" | "h3" | "h4" => {
                let text = collect_text(node).trim().to_owned();
                if !text.is_empty() {
                    let level = (tag.as_bytes()[1] - b'0').clamp(1, 3);
                    if heading_title.is_empty() {
                        heading_title = text.clone();
                        heading_level = level;
                    }
                    blocks.push(format!("{} {text}", "#".repeat(level as usize)));
                }
            }
            "p" => {
                let text = collect_inline_md(node, chapter_dir, image_map).trim().to_owned();
                if !text.is_empty() {
                    blocks.push(text);
                }
            }
            "blockquote" => {
                let text = collect_text(node).trim().to_owned();
                if !text.is_empty() {
                    let quoted = text
                        .lines()
                        .map(|l| format!("> {l}"))
                        .collect::<Vec<_>>()
                        .join("\n");
                    blocks.push(quoted);
                }
            }
            "figure" => {
                if let Some(img) = node.descendants().find(|n| n.has_tag_name("img"))
                    && let Some(src) = img.attribute("src")
                {
                    let resolved = join_zip_path(chapter_dir, src);
                    if let Some(local) = image_map.get(&resolved) {
                        let alt = img.attribute("alt").unwrap_or("插图");
                        blocks.push(format!("![{alt}]({local})"));
                    }
                }
                if let Some(cap) = node.descendants().find(|n| n.has_tag_name("figcaption")) {
                    let text = collect_text(cap).trim().to_owned();
                    if !text.is_empty() {
                        blocks.push(format!("<div style=\"text-align: center;\">{text}</div>"));
                    }
                }
            }
            "table" => {
                blocks.push(cleaned[node.range()].to_owned());
            }
            "div" => {
                let mut inner = Vec::new();
                for child in node.children().filter(|n| n.is_element()) {
                    let text = collect_inline_md(child, chapter_dir, image_map).trim().to_owned();
                    if !text.is_empty() {
                        inner.push(text);
                    }
                }
                if !inner.is_empty() {
                    blocks.push(inner.join("\n"));
                } else {
                    let text = collect_text(node).trim().to_owned();
                    if !text.is_empty() {
                        blocks.push(text);
                    }
                }
            }
            _ => {
                let text = collect_text(node).trim().to_owned();
                if !text.is_empty() {
                    blocks.push(text);
                }
            }
        }
    }

    let title = if heading_title.is_empty() {
        doc_title
    } else {
        heading_title
    };
    (title, heading_level, blocks.join("\n\n"))
}

fn collect_text(node: roxmltree::Node<'_, '_>) -> String {
    let mut out = String::new();
    for child in node.children() {
        if child.is_text() {
            out.push_str(child.text().unwrap_or(""));
        } else if child.has_tag_name("br") {
            out.push('\n');
        } else if child.is_element() {
            out.push_str(&collect_text(child));
        }
    }
    out
}

fn collect_inline_md(
    node: roxmltree::Node<'_, '_>,
    chapter_dir: &str,
    image_map: &BTreeMap<String, String>,
) -> String {
    let mut out = String::new();
    for child in node.children() {
        if child.is_text() {
            out.push_str(child.text().unwrap_or(""));
        } else if child.has_tag_name("br") {
            out.push('\n');
        } else if child.has_tag_name("sup") {
            let t = collect_text(child);
            let t = t.trim();
            if !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()) {
                out.push_str(&format!("$^{{{t}}}$"));
            } else {
                out.push_str(t);
            }
        } else if child.has_tag_name("img") {
            if let Some(src) = child.attribute("src") {
                let resolved = join_zip_path(chapter_dir, src);
                if let Some(local) = image_map.get(&resolved) {
                    let alt = child.attribute("alt").unwrap_or("插图");
                    out.push_str(&format!("![{alt}]({local})"));
                }
            }
        } else if child.is_element() {
            out.push_str(&collect_inline_md(child, chapter_dir, image_map));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reading::{BlockOverride, BlockRoleOverride};

    #[test]
    fn standalone_markdown_export_and_epub_reimport_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let md_root = dir.path().join("md-proj");
        let md = "# 导言\n\n这是史料导言。\n\n## 第一章 建国\n\n公元一〇八一年，阿莱克修斯即位。";
        let proj = import_markdown_text(&md_root, "阿莱克修斯传", md, None).unwrap();
        assert!(proj.is_standalone());
        let mut meta = proj.book_meta();
        meta.author = "安娜·科穆宁娜".into();
        meta.language = "zh-Hans".into();
        proj.save_book_meta(&meta).unwrap();

        let epub_out = dir.path().join("alexiad.epub");
        proj.export(&epub_out, false).unwrap();
        assert!(epub_out.is_file());

        // Re-import the generated EPUB as a new standalone project
        let epub_root = dir.path().join("epub-proj");
        let reimported = import_epub_file(&epub_root, &epub_out).unwrap();
        assert_eq!(reimported.book_meta().title, "阿莱克修斯传");
        assert_eq!(reimported.book_meta().author, "安娜·科穆宁娜");
        let chapters = reimported.structure_config().standalone_chapters;
        assert_eq!(chapters.len(), 2);
        assert!(chapters[1].markdown.contains("阿莱克修斯即位"));
    }

    #[test]
    fn structure_overrides_and_global_search_replace_work() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("hist.pdf");
        fs::write(&source, b"%PDF-1.4 sample").unwrap();
        let proj_dir = dir.path().join("book");
        let proj = Project::create(&proj_dir, &source, 2, vec![1, 2], "史稿".into()).unwrap();
        write_atomic(
            &proj_dir.join("pages/00001/ocr.md"),
            "序言\n\n君士坦丁保之围。".as_bytes(),
            false,
        )
        .unwrap();
        write_atomic(
            &proj_dir.join("pages/00002/ocr.md"),
            "无用页眉\n\n君士坦丁保陷落。".as_bytes(),
            false,
        )
        .unwrap();

        // Global search and replace
        let matches = proj.search_text("君士坦丁保", true).unwrap();
        assert_eq!(matches.len(), 2);
        let (pages_changed, total) = proj.replace_all("君士坦丁保", "君士坦丁堡", true).unwrap();
        assert_eq!((pages_changed, total), (2, 2));
        assert!(proj.read_page(1).unwrap().unwrap().contains("君士坦丁堡"));

        // Ignore header block on page 2 via structure override & compile preview
        let mut structure = proj.structure_config();
        structure.block_overrides.insert(
            reading::block_key(2, 0),
            BlockOverride {
                role: Some(BlockRoleOverride::Ignore),
                ..Default::default()
            },
        );
        proj.save_structure_config(&structure).unwrap();

        let preview = crate::epub::compile_preview(
            &proj.book_meta(),
            "",
            Some(&structure.block_overrides),
            &proj.studio_pages().unwrap(),
            0,
        )
        .unwrap();
        assert!(!preview.body_html.contains("无用页眉"));
        assert!(preview.body_html.contains("君士坦丁堡陷落"));
        assert!(preview.body_html.contains("id=\"p2\""));

        // Resetting a stuck OCR chunk clears only ocr/chunk-00000 without touching pages/edits
        let stuck = proj_dir.join("ocr/chunk-00000");
        write_atomic(&stuck.join("submission-started"), b"", false).unwrap();
        assert_eq!(proj.chunk_statuses()[0].state, "completed");
        proj.reset_chunk(0).unwrap();
        assert!(!stuck.exists());
        assert!(proj.read_page(1).unwrap().unwrap().contains("君士坦丁堡"));

        // Direct inline block editing, merging, inserting, and block-level alignment
        proj.update_block_text(1, 1, "君士坦丁堡之围（修订）。").unwrap();
        proj.insert_block_after(1, 1, "补记一句。").unwrap();
        proj.merge_block_with_next(1, 1, "").unwrap();
        assert!(
            proj.read_page(1)
                .unwrap()
                .unwrap()
                .contains("君士坦丁堡之围（修订）。补记一句。")
        );
        let mut st2 = proj.structure_config();
        st2.block_overrides.insert(
            reading::block_key(1, 0),
            BlockOverride {
                role: Some(BlockRoleOverride::Heading1),
                align: Some(reading::TextAlign::Center),
                no_indent: true,
                page_break_before: true,
                ..Default::default()
            },
        );
        proj.save_structure_config(&st2).unwrap();
        let preview2 = crate::epub::compile_preview(
            &proj.book_meta(),
            "",
            Some(&st2.block_overrides),
            &proj.studio_pages().unwrap(),
            0,
        )
        .unwrap();
        assert!(preview2.body_html.contains("align-center"));
        assert!(preview2.body_html.contains("page-break-before"));

        // Split block at char offset and merge range back
        proj.split_block(1, 1, 7).unwrap();
        let after_split = proj.read_page(1).unwrap().unwrap();
        assert!(after_split.contains("君士坦丁堡之围\n\n（修订）。补记一句。"), "{after_split}");
        proj.merge_block_range(1, 1, 2, "").unwrap();
        assert!(proj.read_page(1).unwrap().unwrap().contains("君士坦丁堡之围（修订）。补记一句。"));

        // Preflight audit flags missing author & cover cleanly
        let report = proj.run_preflight().unwrap();
        assert!(report.chapters >= 1);
        assert!(report.issues.iter().any(|i| i.category == "元数据"));
        assert!(report.issues.iter().any(|i| i.category == "封面"));
    }
}

impl Project {
    /// Crop margins are percentages of the unrotated scan. The PDF itself is never modified.
    pub fn cover_from_scan(&self,page:u32,margins:[u32;4],turns:u8)->Result<(),String>{
        if self.is_standalone()||margins.iter().any(|&v|v>45)||turns>3{return Err("原页或裁剪范围无效".into());}
        let _lock=self.lock()?;
        let p=crate::pdf::render_page(&self.source,page)?;
        let [l,t,r,b]=margins;
        let (x,y)=(p.width*l/100,p.height*t/100);
        let (w,h)=(p.width-x-p.width*r/100,p.height-y-p.height*b/100);
        let (nw,nh)=if turns%2==1{(h,w)}else{(w,h)};
        let mut out=vec![0;(w*h*4)as usize];
        for j in 0..h{for i in 0..w{
            let(u,v)=match turns{1=>(h-j-1,i),2=>(w-i-1,h-j-1),3=>(j,w-i-1),_=>(i,j)};
            let from=(((j+y)*p.width+i+x)*4)as usize;
            let to=((v*nw+u)*4)as usize;
            out[to..to+4].copy_from_slice(&p.rgba[from..from+4]);
        }}
        let png=crate::ai::encode_rgba_png(nw,nh,&out,1400);
        let rel=format!("assets/cover-{}.png",&crate::edition::digest_bytes(&png)[..16]);
        write_atomic(&self.root.join(&rel),&png,true)?;
        let mut meta=self.book_meta();meta.cover=Some(rel);
        self.save_book_meta(&meta)
    }
}
