use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Default, Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BookProfile {
    #[default]
    Historical,
    AcademicMonograph,
    ClassicalPoetry,
    ClassicalVertical,
    LiteraryFiction,
    BilingualEdition,
    ModernProse,
}

impl BookProfile {
    pub fn uses_modern_markdown_only(self) -> bool {
        matches!(self, Self::ModernProse | Self::BilingualEdition)
    }

    pub fn enables_poetry_heuristics(self) -> bool {
        matches!(self, Self::ClassicalPoetry)
    }

    pub fn enables_strict_verse(self) -> bool {
        matches!(self, Self::Historical | Self::ClassicalVertical | Self::AcademicMonograph)
    }

    pub fn enables_note_markers(self) -> bool {
        matches!(
            self,
            Self::Historical
                | Self::AcademicMonograph
                | Self::ClassicalPoetry
                | Self::ClassicalVertical
        )
    }
}

#[derive(Default, Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Boundary {
    #[default]
    Auto,
    Join,
    Separate,
}

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Layout {
    pub footnotes: Vec<String>,
    pub starts_with_structure: bool,
    pub ends_with_structure: bool,
}

impl Layout {
    pub fn from_result(result: &serde_json::Value, markdown: &str) -> Self {
        let mut layout = Self::default();
        let Some(blocks) = result["parsing_res_list"].as_array() else {
            return layout;
        };
        let mut first = true;
        for block in blocks {
            let label = block["block_label"].as_str().unwrap_or("");
            match label {
                "header" | "header_image" | "footer" | "footer_image" | "number" => continue,
                "footnote" => {
                    let text = block["block_content"].as_str().unwrap_or("").trim();
                    if !text.is_empty() && !markdown.contains(text) {
                        layout.footnotes.push(text.to_owned());
                    }
                    continue;
                }
                _ => {}
            }
            let structural = matches!(
                label,
                "paragraph_title" | "doc_title" | "image" | "figure_title" | "table" | "content"
            );
            if first {
                layout.starts_with_structure = structural;
                first = false;
            }
            layout.ends_with_structure = structural;
        }
        layout
    }
}

#[derive(Clone)]
pub struct Page {
    pub number: u32,
    pub markdown: String,
    pub assets_dir: Option<PathBuf>,
    pub boundary: Boundary,
    pub layout: Layout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockRoleOverride {
    Auto,
    Heading1,
    Heading2,
    Heading3,
    Paragraph,
    Quote,
    Verse,
    Note,
    Caption,
    Ignore,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BlockOverride {
    #[serde(default)]
    pub role: Option<BlockRoleOverride>,
    #[serde(default)]
    pub align: Option<TextAlign>,
    #[serde(default)]
    pub no_indent: bool,
    #[serde(default)]
    pub page_break_before: bool,
    #[serde(default)]
    pub split_chapter_before: bool,
    #[serde(default)]
    pub merge_with_previous_chapter: bool,
    #[serde(default)]
    pub custom_title: Option<String>,
}

pub type BlockOverrideMap = BTreeMap<String, BlockOverride>;

pub fn block_key(page: u32, block_index: usize) -> String {
    format!("{page}:{block_index}")
}

#[derive(Debug, PartialEq, Eq)]
pub enum Kind<'a> {
    Text,
    Structure,
    Heading(u8),
    PoemTitle,
    Verse(Vec<&'a str>),
    NoteHeading,
    Quote,
    Caption,
    Ignored,
}

pub struct Block<'a> {
    pub page: &'a Page,
    pub block_index: usize,
    pub starts_page: bool,
    pub text: &'a str,
    pub kind: Kind<'a>,
    pub join: bool,
    pub in_notes: bool,
    pub align: Option<TextAlign>,
    pub no_indent: bool,
    pub page_break_before: bool,
}

pub struct Section<'a> {
    pub title: String,
    pub level: u8,
    pub blocks: Vec<Block<'a>>,
}

pub fn note_marker(text: &str) -> Option<&str> {
    let first = text.chars().next()?;
    if matches!(first, '①'..='⑳' | '㉑'..='㉟' | '㊱'..='㊿') {
        return Some(&text[..first.len_utf8()]);
    }
    let closing = match first {
        '〔' => '〕',
        '[' => ']',
        '「' => '」',
        _ => return None,
    };
    let body = &text[first.len_utf8()..];
    let digits = body
        .chars()
        .take(5)
        .take_while(|ch| "一二三四五六七八九十百〇零".contains(*ch))
        .map(char::len_utf8)
        .sum::<usize>();
    if digits == 0 || !body[digits..].starts_with(closing) {
        return None;
    }
    Some(&text[..first.len_utf8() + digits + closing.len_utf8()])
}

fn meter(mut line: &str) -> usize {
    let mut length = 0;
    while let Some(ch) = line.chars().next() {
        if let Some(marker) = note_marker(line) {
            line = &line[marker.len()..];
        } else {
            if matches!(ch, '\u{3400}'..='\u{9fff}' | '\u{20000}'..='\u{323af}') {
                length += 1;
            }
            line = &line[ch.len_utf8()..];
        }
    }
    length
}

const LINE_ENDS: [char; 6] = ['，', '。', '；', '？', '！', '\n'];

pub(crate) fn lines_of_verse(block: &str) -> Vec<&str> {
    block
        .split_inclusive(LINE_ENDS)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

pub(crate) fn verse_lines(block: &str) -> Option<Vec<&str>> {
    if block.starts_with(['<', '#', '【', '>', '!']) || note_marker(block).is_some() {
        return None;
    }
    let lines = lines_of_verse(block);
    if lines.len() < 2 {
        return None;
    }
    let meters: Vec<_> = lines.iter().map(|line| meter(line)).collect();
    let regular = meters.iter().all(|&n| n == 5 || n == 7);
    (regular
        && (meters.iter().all(|&n| n == meters[0])
            || (lines.len() >= 4 && meters.chunks_exact(2).all(|pair| pair[0] == pair[1]))))
    .then_some(lines)
}

fn note_heading(heading: &str) -> bool {
    matches!(
        heading,
        "校記"
            | "校记"
            | "集注"
            | "集註"
            | "彙注"
            | "彙評"
            | "汇注"
            | "汇评"
            | "輯評"
            | "辑评"
            | "箋評"
            | "笺评"
            | "注釋"
            | "注释"
            | "註釋"
            | "集評"
            | "译注"
            | "譯注"
            | "譯註"
    )
}

fn chapter_heading_level(text: &str) -> Option<u8> {
    let numerals = |s: &str| {
        !s.is_empty()
            && s.chars().all(|c| {
                c.is_ascii_digit()
                    || "一二三四五六七八九十百千〇零兩两上下中壹贰叁IVXivx".contains(c)
            })
    };
    let prefix = text.split_whitespace().next().unwrap_or("");
    if let Some(body) = prefix.strip_prefix('第') {
        if body
            .strip_suffix(['卷', '编', '編', '部'])
            .is_some_and(numerals)
        {
            return Some(1);
        }
        if body.strip_suffix(['章', '篇']).is_some_and(numerals) {
            return Some(2);
        }
        if body.strip_suffix(['節', '节']).is_some_and(numerals) {
            return Some(3);
        }
    }
    if prefix.strip_prefix('卷').is_some_and(numerals) {
        return Some(1);
    }
    let lower = prefix.to_ascii_lowercase();
    if matches!(lower.as_str(), "part" | "book" | "volume") {
        return Some(1);
    }
    if lower == "chapter" {
        return Some(2);
    }
    if matches!(
        prefix,
        "附錄"
            | "附録"
            | "附录"
            | "前言"
            | "序言"
            | "譯者序"
            | "译者序"
            | "導言"
            | "导言"
            | "引言"
            | "緒論"
            | "绪论"
            | "後記"
            | "后记"
            | "跋"
            | "參考文獻"
            | "参考文献"
            | "大事年表"
            | "年表"
            | "凡例"
            | "目錄"
            | "目録"
            | "目录"
            | "總目"
            | "总目"
            | "編年詩"
            | "不編年詩"
            | "附編詩"
            | "编年诗"
            | "不编年诗"
            | "附编诗"
    ) {
        return Some(1);
    }
    None
}

fn markdown_heading_level(text: &str) -> Option<u8> {
    if !text.starts_with('#') || text.contains('\n') {
        return None;
    }
    let hashes = text.bytes().take_while(|&b| b == b'#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    Some((hashes as u8).clamp(1, 3))
}

fn is_title_candidate(text: &str) -> bool {
    !text.is_empty()
        && text.chars().count() <= 48
        && !text.contains(['\n', '。', '！', '？', '；', '【', '】', '<', '>', '!'])
        && !text.starts_with(['〔', '（', '('])
        && note_marker(text).is_none()
}

fn classify<'a>(texts: &[&'a str], index: usize, profile: BookProfile) -> Kind<'a> {
    let text = texts[index];
    let heading = text.trim_start_matches('#').trim();
    if profile.enables_note_markers() && note_heading(heading) {
        return Kind::NoteHeading;
    }
    if !heading.contains('\n')
        && let Some(level) = chapter_heading_level(heading)
    {
        let level = markdown_heading_level(text).unwrap_or(level);
        return Kind::Heading(level);
    }
    if !profile.uses_modern_markdown_only()
        && profile != BookProfile::LiteraryFiction
        && let Some(lines) = verse_lines(text)
    {
        let next = texts.get(index + 1);
        let previous = index.checked_sub(1).and_then(|i| texts.get(i));
        let allow = if profile.enables_poetry_heuristics() {
            lines.len() >= 4
                || next.is_some_and(|s| {
                    verse_lines(s).is_some() || note_heading(s.trim_start_matches('#').trim())
                })
                || previous.is_some_and(|s| verse_lines(s).is_some())
        } else if profile.enables_strict_verse() {
            lines.len() >= 4
        } else {
            false
        };
        if allow {
            return Kind::Verse(lines);
        }
    }
    if profile.enables_poetry_heuristics()
        && is_title_candidate(heading)
        && let Some(next) = texts.get(index + 1)
        && let Some(verse) = verse_lines(next)
        && (verse.len() >= 4
            || texts.get(index + 2).is_some_and(|s| {
                verse_lines(s).is_some() || note_heading(s.trim_start_matches('#').trim())
            }))
    {
        return Kind::PoemTitle;
    }
    if let Some(level) = markdown_heading_level(text) {
        return Kind::Heading(level);
    }
    if text.is_empty()
        || text.starts_with(['<', '>', '|', '!', '-', '*', '+', '#', '~', '$', '\u{60}'])
        || text.contains("![")
        || text.contains("  \n")
    {
        return Kind::Structure;
    }
    Kind::Text
}

fn can_force_join_block(block: &Block<'_>) -> bool {
    match block.kind {
        Kind::Text => true,
        Kind::Structure => {
            let trimmed = block.text.trim();
            !trimmed.is_empty()
                && !trimmed.starts_with(['<', '#', '>', '|', '!'])
                && !trimmed.contains("![")
        }
        _ => false,
    }
}

fn continues(previous: &Block<'_>, block: &Block<'_>) -> bool {
    if previous.page.number.checked_add(1) != Some(block.page.number) {
        return false;
    }
    let head = block.text;
    match block.page.boundary {
        Boundary::Separate => return false,
        Boundary::Join => {
            return can_force_join_block(previous) && can_force_join_block(block);
        }
        Boundary::Auto => {}
    }
    if previous.kind != Kind::Text || block.kind != Kind::Text {
        return false;
    }
    if previous.page.layout.ends_with_structure
        || block.page.layout.starts_with_structure
        || note_marker(head).is_some()
        || head.starts_with('【')
        || head
            .trim_start_matches(|ch: char| ch.is_ascii_digit())
            .starts_with(". ")
        || head.starts_with(['（', '(']) && head.chars().take(5).any(|c| matches!(c, '）' | ')'))
    {
        return false;
    }
    let tail = previous
        .text
        .trim_end_matches(['」', '』', '”', '’', '》', '）', ')', '】', '〕', '"']);
    !tail.is_empty()
        && !tail.ends_with(['。', '！', '？', '!', '?', '.', '…', '：', ':'])
        && (previous.text.chars().count() >= 4
            || previous.in_notes
            || tail.ends_with(['，', '、', '；', ',']))
}

// The chapter heading keeps its links. Trailing references in navigation
// would look like part of the poem name, with no way to follow the note.
fn poem_label(title: &str) -> &str {
    let mut label = title;
    for (i, ch) in title.char_indices().rev() {
        if i >= label.len() || !matches!(ch, '①'..='⑳' | '㉑'..='㉟' | '㊱'..='㊿' | '〔' | '[')
        {
            continue;
        }
        if note_marker(&label[i..]) == Some(&label[i..]) {
            label = label[..i].trim_end();
        }
    }
    if label.is_empty() { title } else { label }
}

fn section_title(block: &Block<'_>, book_title: &str) -> Option<(String, u8)> {
    let title = block.text.trim_start_matches('#').trim();
    match block.kind {
        Kind::PoemTitle if !title.starts_with('其') || title.chars().count() > 3 => {
            Some((poem_label(title).to_owned(), 2))
        }
        Kind::Heading(level)
            if !title.is_empty()
                && title != book_title
                && title.chars().count() < 90
                && !title.contains(['：', ':'])
                && !(title.chars().count() <= 3
                    && (title.ends_with(['評', '评', '注', '記']) || title.starts_with('其')))
                && !title
                    .chars()
                    .all(|c| c.is_ascii_digit() || "一二三四五六七八九十〇".contains(c)) =>
        {
            Some((title.to_owned(), level))
        }
        _ => None,
    }
}

pub fn page_blocks(page: &Page) -> Vec<&str> {
    let mut texts = Vec::new();
    for block in page
        .markdown
        .split("\n\n")
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        // OCR occasionally appends an apparatus heading to the last line of a poem.
        let heading = ["集注", "集註", "校記", "校记", "箋評", "笺评"]
            .into_iter()
            .find(|label| {
                block.strip_suffix(label).is_some_and(|intro| {
                    intro.ends_with(['。', '？', '！', '」'])
                        || intro
                            .chars()
                            .last()
                            .is_some_and(|c| ('①'..='⑳').contains(&c))
                })
            });
        if let Some(heading) = heading {
            texts.push(&block[..block.len() - heading.len()]);
            texts.push(heading);
        } else {
            texts.push(block);
        }
    }
    if texts.is_empty() {
        texts.push("");
    }
    texts
}

fn split_across_pages(left: &str, next: &Page, profile: BookProfile) -> bool {
    if profile.uses_modern_markdown_only()
        || profile == BookProfile::LiteraryFiction
        || next.boundary == Boundary::Separate
        || left.ends_with(LINE_ENDS)
        || left.is_empty()
    {
        return false;
    }
    let right = page_blocks(next)[0];
    if right.is_empty() || right.starts_with(['#', '<', '【', '>']) || note_marker(right).is_some()
    {
        return false;
    }
    verse_lines(&format!("{left}{right}")).is_some_and(|lines| lines.len() >= 4)
}

fn apply_role_override<'a>(text: &'a str, role: BlockRoleOverride, fallback: Kind<'a>) -> Kind<'a> {
    match role {
        BlockRoleOverride::Auto => fallback,
        BlockRoleOverride::Heading1 => Kind::Heading(1),
        BlockRoleOverride::Heading2 => Kind::Heading(2),
        BlockRoleOverride::Heading3 => Kind::Heading(3),
        BlockRoleOverride::Paragraph => Kind::Text,
        BlockRoleOverride::Quote => Kind::Quote,
        BlockRoleOverride::Verse => Kind::Verse(lines_of_verse(text)),
        BlockRoleOverride::Note => Kind::Text,
        BlockRoleOverride::Caption => Kind::Caption,
        BlockRoleOverride::Ignore => Kind::Ignored,
    }
}

/// Default v0.2-compatible section builder (uses ClassicalPoetry heuristics for existing callers).
pub fn sections<'a>(pages: &'a [Page], title: &str) -> Result<Vec<Section<'a>>, String> {
    sections_with_options(pages, title, BookProfile::ClassicalPoetry, None)
}

pub fn sections_with_options<'a>(
    pages: &'a [Page],
    title: &str,
    profile: BookProfile,
    overrides: Option<&BlockOverrideMap>,
) -> Result<Vec<Section<'a>>, String> {
    if pages.is_empty()
        || pages
            .windows(2)
            .any(|pair| pair[0].number >= pair[1].number)
    {
        return Err("导出需要按原书顺序的页稿。".into());
    }
    let mut sections: Vec<Section<'a>> = Vec::new();
    let mut in_note_section = false;
    let mut prev_was_inline_note = false;
    let mut in_contents = false;
    let mut resume_verse = false;
    for (page_index, page) in pages.iter().enumerate() {
        let texts = page_blocks(page);
        let last = texts.len() - 1;
        let split_verse = pages.get(page_index + 1).is_some_and(|next| {
            page.number.checked_add(1) == Some(next.number)
                && split_across_pages(texts[last], next, profile)
        });
        for (index, &text) in texts.iter().enumerate() {
            let key = block_key(page.number, index);
            let ov = overrides.and_then(|map| map.get(&key));
            let heading = text.trim_start_matches('#').trim();
            let first_line_continues = resume_verse && index == 0;
            let inferred_kind = if first_line_continues || (split_verse && index == last) {
                Kind::Verse(lines_of_verse(text))
            } else if profile == BookProfile::ClassicalPoetry
                && split_verse
                && index + 1 == last
                && is_title_candidate(heading)
                && !note_heading(heading)
                && chapter_heading_level(heading).is_none()
            {
                Kind::PoemTitle
            } else {
                classify(&texts, index, profile)
            };
            let kind = match ov.and_then(|o| o.role) {
                Some(role) => apply_role_override(text, role, inferred_kind),
                None => inferred_kind,
            };
            let forced_note = ov.and_then(|o| o.role) == Some(BlockRoleOverride::Note);
            let forced_paragraph = ov.and_then(|o| o.role) == Some(BlockRoleOverride::Paragraph);

            let previous = sections.last().and_then(|s| s.blocks.last());
            let starts_page = index == 0;
            let gap = starts_page
                && previous.is_some_and(|b| b.page.number.checked_add(1) != Some(page.number));
            if gap {
                in_note_section = false;
                prev_was_inline_note = false;
                in_contents = false;
            }
            let mut block = Block {
                page,
                block_index: index,
                starts_page,
                text,
                kind,
                join: first_line_continues,
                in_notes: in_note_section || prev_was_inline_note,
                align: ov.and_then(|o| o.align),
                no_indent: ov.is_some_and(|o| o.no_indent),
                page_break_before: ov.is_some_and(|o| o.page_break_before),
            };
            let mut chapter = section_title(&block, title);
            if let Some(custom) = ov.and_then(|o| o.custom_title.as_ref()) {
                let trimmed = custom.trim();
                if !trimmed.is_empty() {
                    let level = match block.kind {
                        Kind::Heading(l) => l,
                        _ => 2,
                    };
                    chapter = Some((trimmed.to_owned(), level));
                }
            }
            let is_contents = matches!(heading, "目录" | "目錄" | "目録" | "總目" | "总目");
            if in_contents
                && ov.is_none_or(|o| !o.split_chapter_before)
                && (is_contents
                    || texts
                        .iter()
                        .any(|s| s.contains("……") || s.matches("  \n").count() >= 3))
            {
                chapter = None;
            } else if chapter.is_some() {
                in_contents = is_contents;
            }
            if starts_page
                && (!in_contents || page.boundary == Boundary::Join)
                && !first_line_continues
                && block.kind != Kind::Ignored
                && let Some(previous) = previous
            {
                block.join = continues(previous, &block);
            }

            // Carefully manage note scope so prose books never get permanently trapped in notes.
            let is_marker_note =
                profile.enables_note_markers() && note_marker(text).is_some();
            if forced_paragraph {
                in_note_section = false;
                prev_was_inline_note = false;
            } else if forced_note {
                prev_was_inline_note = true;
            } else {
                match block.kind {
                    Kind::NoteHeading => {
                        in_note_section = true;
                        prev_was_inline_note = false;
                    }
                    Kind::Verse(_) | Kind::PoemTitle => {
                        in_note_section = false;
                        prev_was_inline_note = false;
                    }
                    Kind::Heading(_) if chapter.is_some() => {
                        in_note_section = false;
                        prev_was_inline_note = false;
                    }
                    Kind::Text if is_marker_note => {
                        prev_was_inline_note = true;
                    }
                    Kind::Text if block.join && prev_was_inline_note => {
                        // Continuation of an inline note across page boundary
                    }
                    Kind::Text => {
                        prev_was_inline_note = false;
                    }
                    _ => {
                        prev_was_inline_note = false;
                    }
                }
            }
            block.in_notes = if forced_paragraph {
                false
            } else {
                forced_note || in_note_section || prev_was_inline_note
            };

            let force_split = ov.is_some_and(|o| o.split_chapter_before);
            let force_merge = ov.is_some_and(|o| o.merge_with_previous_chapter);

            let large = sections.last().is_some_and(|s| {
                page.number.saturating_sub(s.blocks[0].page.number) >= 40
                    && starts_page
                    && !block.join
                    && !block.in_notes
            });

            if force_merge && !sections.is_empty() {
                // Keep in current section even if heading/gap
            } else if !gap
                && !force_split
                && chapter.is_some()
                && sections
                    .last()
                    .is_some_and(|s| s.blocks.len() == 1 && matches!(s.blocks[0].kind, Kind::Heading(_)))
            {
                let section = sections.last_mut().unwrap();
                section.title.push_str(" · ");
                section.title.push_str(&chapter.as_ref().unwrap().0);
            } else if force_split || gap || large || chapter.is_some() || sections.is_empty() {
                let (label, level) = chapter.unwrap_or_else(|| {
                    if sections.is_empty() {
                        (title.to_owned(), 1)
                    } else {
                        (format!("{title} · 原第 {} 页", page.number), 2)
                    }
                });
                sections.push(Section {
                    title: label,
                    level,
                    blocks: Vec::new(),
                });
            }
            sections.last_mut().unwrap().blocks.push(block);
        }
        resume_verse = split_verse;
    }
    Ok(sections)
}

/// Computes what `Boundary::Auto` would decide for `target_page` so the UI can display it explicitly.
pub fn auto_join_decision(
    pages: &[Page],
    target_page: u32,
    profile: BookProfile,
    overrides: Option<&BlockOverrideMap>,
) -> Option<bool> {
    let idx = pages.iter().position(|p| p.number == target_page)?;
    if idx == 0 || pages[idx - 1].number.checked_add(1) != Some(target_page) {
        return None;
    }
    let mut temp_pages = pages[idx.saturating_sub(2)..=idx].to_vec();
    if let Some(last) = temp_pages.last_mut() {
        last.boundary = Boundary::Auto;
    }
    let sections = sections_with_options(&temp_pages, "", profile, overrides).ok()?;
    for section in sections {
        for block in section.blocks {
            if block.page.number == target_page && block.starts_page {
                return Some(block.join);
            }
        }
    }
    None
}
