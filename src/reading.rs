use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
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

#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct Region {
    pub text:String,
    /// Relative left, top, right, bottom. Never guess coordinates from text length.
    pub bounds:[f32;4],
    #[serde(default)] pub confidence:Option<f32>,
    #[serde(default)] pub kind:String,
}
impl Region{
    pub fn valid(&self)->bool{
        let [x,y,r,b]=self.bounds;
        x>=0. && y>=0. && r<=1. && b<=1. && x<r && y<b && self.confidence.is_none_or(|c|(0.0..=1.0).contains(&c))
    }
}

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Layout {
    #[serde(default)] pub regions:Vec<Region>,
    pub footnotes: Vec<String>,
    pub starts_with_structure: bool,
    pub ends_with_structure: bool,
    /// Additive (v0.3.4+): all PaddleOCR `"footnote"` block contents (including those already present
    /// in `ocr.md`), used to accurately identify unnumbered cross-page footnote continuations.
    #[serde(default)]
    pub footnote_hints: Vec<String>,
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
            if let (Some(w),Some(h),Some(bounds),Some(text))=(result["width"].as_f64(),result["height"].as_f64(),block["block_bbox"].as_array(),block["block_content"].as_str())
                && w>0. && h>0. && bounds.len()==4 && !text.trim().is_empty(){
                let region=Region{text:text.into(),bounds:std::array::from_fn(|i|(bounds[i].as_f64().unwrap_or(-1.)/if i%2==0{w}else{h})as f32),confidence:None,kind:label.to_string()};
                if region.valid(){layout.regions.push(region);}
            }
            match label {
                "header" | "header_image" | "footer" | "footer_image" | "number" => continue,
                "footnote" => {
                    let text = block["block_content"].as_str().unwrap_or("").trim();
                    if !text.is_empty() {
                        layout.footnote_hints.push(text.to_owned());
                        if !markdown.contains(text) {
                            layout.footnotes.push(text.to_owned());
                        }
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
    #[serde(default)] pub toc_rank: Option<usize>,
    #[serde(default)] pub toc_level: Option<u8>,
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
    pub hoisted_footnote: bool,
    pub align: Option<TextAlign>,
    pub no_indent: bool,
    pub page_break_before: bool,
}

pub struct Section<'a> {
    pub title: String,
    pub level: u8,
    pub is_contents: bool,
    pub blocks: Vec<Block<'a>>,
}

/// Collapses ASCII and full-width spaces between CJK characters (e.g. "第 一 章" -> "第一章", "目 录" -> "目录").
pub(crate) fn compact_cjk_spaces(text: &str) -> String {
    let chars: Vec<char> = text.trim().chars().collect();
    let mut out = String::with_capacity(text.len());
    let is_cjk = |c: char| matches!(c, '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}');
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_whitespace() {
            let prev_cjk = i > 0 && is_cjk(chars[i - 1]);
            let mut j = i;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            let next_cjk = j < chars.len() && is_cjk(chars[j]);
            if !(prev_cjk && next_cjk) {
                out.push(' ');
            }
            i = j;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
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
    let cjk_digits = body
        .chars()
        .take(5)
        .take_while(|ch| "一二三四五六七八九十百〇零".contains(*ch))
        .map(char::len_utf8)
        .sum::<usize>();
    if cjk_digits > 0 && body[cjk_digits..].starts_with(closing) {
        let end = first.len_utf8() + cjk_digits + closing.len_utf8();
        if closing == ']' && text[end..].starts_with('(') {
            return None;
        }
        return Some(&text[..end]);
    }
    // Also recognize numeric markers like [1], [23], 〔1〕 (excluding Markdown links like [1](url))
    if matches!(first, '[' | '〔') {
        let ascii_digits = body
            .chars()
            .take(4)
            .take_while(|ch| ch.is_ascii_digit())
            .map(char::len_utf8)
            .sum::<usize>();
        if ascii_digits > 0 && body[ascii_digits..].starts_with(closing) {
            let end = first.len_utf8() + ascii_digits + closing.len_utf8();
            if closing == ']' && text[end..].starts_with('(') {
                return None;
            }
            return Some(&text[..end]);
        }
    }
    None
}

/// Recognizes a Markdown footnote definition line such as `[^1]: text` or `[^1]：text`.
pub(crate) fn markdown_footnote_def(text: &str) -> Option<(&str, &str)> {
    let rest = text.strip_prefix("[^")?;
    let close = rest.find(']')?;
    let label = &rest[..close];
    if label.is_empty()
        || label.len() > 12
        || !label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    let after = &rest[close + 1..];
    let body = after
        .strip_prefix(':')
        .or_else(|| after.strip_prefix('：'))?
        .trim_start();
    Some((label, body))
}

/// Converts a Unicode superscript digit (`⁰`..`⁹`) to its ASCII digit `'0'`..`'9'`.
pub(crate) fn unicode_superscript_digit(ch: char) -> Option<char> {
    match ch {
        '⁰' => Some('0'),
        '¹' => Some('1'),
        '²' => Some('2'),
        '³' => Some('3'),
        '⁴' => Some('4'),
        '⁵' => Some('5'),
        '⁶' => Some('6'),
        '⁷' => Some('7'),
        '⁸' => Some('8'),
        '⁹' => Some('9'),
        _ => None,
    }
}

/// Converts a circled numeral character (`①`..`㊿`) to its numeric value `1..=50`.
pub(crate) fn circled_number(ch: char) -> Option<u32> {
    match ch {
        '①'..='⑳' => Some(ch as u32 - '①' as u32 + 1),
        '㉑'..='㉟' => Some(ch as u32 - '㉑' as u32 + 21),
        '㊱'..='㊿' => Some(ch as u32 - '㊱' as u32 + 36),
        _ => None,
    }
}

/// Extracts all inline footnote reference keys occurring in `text`:
/// - `num:{n}` for `$^{n}$`, `<sup>n</sup>`, `[^n]`, `[n]`, `〔n〕`, and circled `①`..`㊿`
/// - `circ:{n}` for circled `①`..`㊿`
/// - `cjk:{mark}` for `〔一〕` / `[一]` / `「一」`
pub(crate) fn extract_inline_ref_keys(text: &str) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    // 1. PaddleOCR LaTeX superscripts $^{n}$
    let mut pos = 0;
    while let Some(rel) = text[pos..].find('$') {
        let start = pos + rel;
        let rest = &text[start + 1..];
        if let Some(after) = rest.trim_start_matches([' ', '\t']).strip_prefix("^{") {
            let digits = after.bytes().take_while(u8::is_ascii_digit).count();
            if digits > 0
                && after[digits..]
                    .strip_prefix('}')
                    .and_then(|t| t.trim_start_matches([' ', '\t']).strip_prefix('$'))
                    .is_some()
            {
                keys.insert(format!("num:{}", &after[..digits]));
            }
        }
        pos = start + 1;
    }
    // 2. HTML <sup>n</sup>
    let lower = text.to_ascii_lowercase();
    let mut spos = 0;
    while let Some(rel) = lower[spos..].find("<sup>") {
        let after = &lower[spos + rel + 5..];
        if let Some(end) = after.find("</sup>") {
            let inner = after[..end].trim();
            if !inner.is_empty() && inner.len() <= 6 && inner.bytes().all(|b| b.is_ascii_digit()) {
                keys.insert(format!("num:{inner}"));
            }
            spos += rel + 5 + end + 6;
        } else {
            break;
        }
    }
    // 3. Markdown [^label] (excluding definitions `[^label]:`)
    let mut mpos = 0;
    while let Some(rel) = text[mpos..].find("[^") {
        let start = mpos + rel;
        let after = &text[start + 2..];
        if let Some(close) = after.find(']') {
            let label = &after[..close];
            let tail = &after[close + 1..];
            if !label.is_empty()
                && label.len() <= 12
                && label
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
                && !tail.starts_with([':', '：'])
            {
                keys.insert(format!("num:{label}"));
            }
        }
        mpos = start + 2;
    }
    // 4. Unicode superscript digits (e.g. `即位¹，`, `第12注¹²`)
    let mut sup_run = String::new();
    for ch in text.chars() {
        if let Some(d) = unicode_superscript_digit(ch) {
            sup_run.push(d);
        } else {
            if !sup_run.is_empty() && sup_run.len() <= 4 {
                keys.insert(format!("num:{sup_run}"));
            }
            sup_run.clear();
        }
    }
    if !sup_run.is_empty() && sup_run.len() <= 4 {
        keys.insert(format!("num:{sup_run}"));
    }
    // 5. Circled numerals and bracketed markers
    for (idx, ch) in text.char_indices() {
        if let Some(n) = circled_number(ch) {
            keys.insert(format!("circ:{n}"));
            keys.insert(format!("num:{n}"));
            continue;
        }
        if matches!(ch, '[' | '〔' | '「')
            && let Some(mark) = note_marker(&text[idx..])
        {
            let inner = &mark[ch.len_utf8()..mark.len() - mark.chars().last().unwrap().len_utf8()];
            if inner.bytes().all(|b| b.is_ascii_digit()) {
                keys.insert(format!("num:{inner}"));
            } else {
                keys.insert(format!("cjk:{mark}"));
            }
        }
    }
    keys
}

/// Identifies the footnote definition key at the start of a note block, returning
/// `(canonical_key, matched_prefix)` if the block begins with a footnote marker.
pub(crate) fn footnote_def_key(text: &str) -> Option<(String, &str)> {
    let trimmed = text.trim_start();
    if let Some((label, _)) = markdown_footnote_def(trimmed) {
        return Some((format!("num:{label}"), label));
    }
    if let Some(first) = trimmed.chars().next()
        && let Some(n) = circled_number(first)
    {
        return Some((format!("circ:{n}"), &trimmed[..first.len_utf8()]));
    }
    if let Some(mark) = note_marker(trimmed) {
        let first = mark.chars().next()?;
        let last = mark.chars().last()?;
        let inner = &mark[first.len_utf8()..mark.len() - last.len_utf8()];
        if inner.bytes().all(|b| b.is_ascii_digit()) {
            return Some((format!("num:{inner}"), mark));
        }
        return Some((format!("cjk:{mark}"), mark));
    }
    // Parenthesized ASCII number: `(1) ...` or `（1）...`
    if let Some(first) = trimmed.chars().next()
        && matches!(first, '(' | '（')
    {
        let closing = if first == '(' { ')' } else { '）' };
        let rest = &trimmed[first.len_utf8()..];
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if (1..=3).contains(&digits) && rest[digits..].starts_with(closing) {
            let after_close = &rest[digits + closing.len_utf8()..];
            if !after_close.trim().is_empty() {
                return Some((
                    format!("num:{}", &rest[..digits]),
                    &trimmed[..first.len_utf8() + digits + closing.len_utf8()],
                ));
            }
        }
    }
    // Plain leading ASCII number followed by delimiter: `1 译注...`, `1. 译注...`, `1、译注...`, `1：...`
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=3).contains(&digits) {
        let num = &trimmed[..digits];
        let after = &trimmed[digits..];
        if (after.starts_with(' ')
            || after.starts_with('\u{3000}')
            || after.starts_with(". ")
            || after.starts_with("．")
            || after.starts_with('、')
            || after.starts_with('：')
            || after.starts_with(": "))
            && !after.trim_start_matches([' ', '\u{3000}', '.', '．', '、', '：', ':']).is_empty()
        {
            return Some((format!("num:{num}"), num));
        }
    }
    None
}

fn looks_like_note_continuation(prev: &str, curr: &str) -> bool {
    if footnote_def_key(curr).is_some() {
        return false;
    }
    if curr.starts_with(['#', '<', '|', '!', '>', '【']) {
        return false;
    }
    let tail = prev
        .trim_end()
        .trim_end_matches(['」', '』', '”', '’', '》', '）', ')', '】', '〕', '"']);
    !tail.is_empty() && !tail.ends_with(['。', '！', '？', '!', '?', '.', '…'])
}

/// Computes an adaptive minimum line length for same-page OCR broken-wrap merging.
/// Standard editions use 20 non-whitespace chars; narrow-column / pocket editions
/// (4+ unpunctuated lines clustered in 14..=19 chars) lower the threshold safely to 14..19.
fn adaptive_wrap_min_chars(texts: &[&str], profile: BookProfile) -> usize {
    if profile.enables_poetry_heuristics() || texts.len() < 5 {
        return 20;
    }
    let mut narrow_lens: Vec<usize> = Vec::new();
    for (idx, &t) in texts.iter().enumerate() {
        if classify(texts, idx, profile) != Kind::Text {
            continue;
        }
        if t.contains("  ") || t.contains('\u{3000}') {
            continue;
        }
        let raw = t.trim_end();
        let tail = raw.trim_end_matches(['」', '』', '”', '’', '》', '）', ')', '】', '〕', '"']);
        if tail.is_empty() || tail.ends_with(['。', '！', '？', '!', '?', '.', '…', '：', ':']) {
            continue;
        }
        let len = raw.chars().filter(|c| !c.is_whitespace()).count();
        if (14..=22).contains(&len) {
            narrow_lens.push(len);
        }
    }
    if narrow_lens.len() >= 4 {
        narrow_lens.sort_unstable();
        let median = narrow_lens[narrow_lens.len() / 2];
        if median < 20 {
            return ((median * 4) / 5).clamp(14, 19);
        }
    }
    20
}

/// Decides whether two adjacent prose blocks on the *same* page were artificially split
/// by OCR physical line wraps (`\n\n` after every visual line).
fn same_page_continues_text(prev: &str, curr: &str, min_chars: usize) -> bool {
    if prev.is_empty() || curr.is_empty() {
        return false;
    }
    if curr.starts_with(['#', '<', '>', '|', '!', '-', '*', '+', '【', '~', '$', '\u{60}'])
        || note_marker(curr).is_some()
        || markdown_footnote_def(curr).is_some()
    {
        return false;
    }
    // Never merge into a numbered/enumerated list or sub-item
    let curr_digits = curr.bytes().take_while(u8::is_ascii_digit).count();
    if curr_digits > 0
        && (curr[curr_digits..].starts_with(". ")
            || curr[curr_digits..].starts_with('、')
            || curr[curr_digits..].starts_with('．'))
    {
        return false;
    }
    if curr.starts_with(['（', '(']) && curr.chars().take(5).any(|c| matches!(c, '）' | ')')) {
        return false;
    }
    if curr
        .chars()
        .next()
        .is_some_and(|c| "一二三四五六七八九十".contains(c))
        && curr
            .chars()
            .nth(1)
            .is_some_and(|c| matches!(c, '、' | '．' | '.'))
    {
        return false;
    }
    // Title-page / author-line protection: lines with multi-space column alignment
    // (e.g. "吴舒屏 吕丽蓉 译    陈志强 审校注释") are layout lines, never wrapped prose.
    if prev.contains("  ") || prev.contains('\u{3000}') {
        return false;
    }
    let raw = prev.trim_end();
    let non_ws_chars = raw.chars().filter(|c| !c.is_whitespace()).count();
    let ends_with_mid_cue = raw.ends_with(['，', '、', '；', ',', '（', '(', '“', '「', '『', '《', '—', '-']);
    if !ends_with_mid_cue && non_ws_chars < min_chars {
        return false;
    }
    let tail = raw.trim_end_matches(['」', '』', '”', '’', '》', '）', ')', '】', '〕', '"']);
    if tail.is_empty() || tail.ends_with(['。', '！', '？', '!', '?', '.', '…', '：', ':']) {
        return false;
    }
    // Guard against title-page authorship/imprint lines followed by a short publisher name
    let curr_no_punct = !curr
        .chars()
        .any(|c| "，。！？；：、（）()《》“”‘’,.!?;:".contains(c));
    if curr_no_punct && curr.chars().count() <= 10 {
        if raw.ends_with(['著', '译', '譯', '编', '編', '注', '校', '店', '社', '馆', '館']) {
            return false;
        }
    }
    true
}

/// Parses a standalone running page number such as `"21"`, `"- 21 -"`, `"· 21 ·"`, `"第 21 页"`.
fn parse_running_page_number(text: &str) -> Option<u32> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 12 || trimmed.contains('\n') {
        return None;
    }
    let stripped = trimmed
        .trim_matches(|c: char| {
            c.is_whitespace()
                || matches!(c, '-' | '—' | '─' | '·' | '•' | '|' | '[' | ']' | '(' | ')' | '（' | '）')
        })
        .trim_start_matches('第')
        .trim_end_matches(['页', '頁'])
        .trim();
    if stripped.is_empty()
        || stripped.len() > 4
        || !stripped.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    stripped.parse::<u32>().ok().filter(|&n| n > 0)
}

fn normalize_running_header_key(text: &str) -> Option<String> {
    let trimmed = text.trim().trim_start_matches('#').trim();
    if trimmed.is_empty()
        || trimmed.contains('\n')
        || trimmed.chars().count() > 32
        || trimmed.contains(['。', '！', '？', '!', '?', '<', '>'])
        || note_heading(trimmed)
        || is_contents_heading(trimmed)
    {
        return None;
    }
    // Strip leading/trailing page numbers attached to running headers (e.g. "20 秘史" or "秘史 21")
    let stripped = trimmed
        .trim_start_matches(|c: char| c.is_ascii_digit() || c.is_whitespace() || matches!(c, '·' | '-' | '—' | '|'))
        .trim_end_matches(|c: char| c.is_ascii_digit() || c.is_whitespace() || matches!(c, '·' | '-' | '—' | '|'));
    let compact = compact_cjk_spaces(stripped);
    let char_count = compact.chars().count();
    if !(2..=28).contains(&char_count) {
        return None;
    }
    Some(compact)
}

/// Detects residual running headers and standalone sequential page numbers embedded at the
/// top or bottom of pages across a multi-page book (`pages.len() >= 4`).
/// Always preserves the very first occurrence of a repeated header (in case it is the real
/// book/chapter heading) and returns `(page_number, block_index)` pairs safe to ignore.
pub(crate) fn detect_running_artifacts(pages: &[Page], book_title: &str) -> BTreeSet<(u32, usize)> {
    let mut ignored = BTreeSet::new();
    if pages.len() < 4 {
        return ignored;
    }

    // 1. Standalone sequential page numbers at top (index 0) or bottom (last index)
    let mut top_nums: Vec<(u32, usize, u32)> = Vec::new();
    let mut bot_nums: Vec<(u32, usize, u32)> = Vec::new();
    let mut page_texts: Vec<(u32, Vec<&str>)> = Vec::with_capacity(pages.len());

    for page in pages {
        let texts = page_blocks(page);
        if texts.len() >= 2 {
            if let Some(n) = parse_running_page_number(texts[0]) {
                top_nums.push((page.number, 0, n));
            }
            let last = texts.len() - 1;
            if let Some(n) = parse_running_page_number(texts[last]) {
                bot_nums.push((page.number, last, n));
            }
        }
        page_texts.push((page.number, texts));
    }

    for candidates in [&top_nums, &bot_nums] {
        if candidates.len() < 3 {
            continue;
        }
        for &(p, idx, n) in candidates {
            let delta = n as i64 - p as i64;
            let consistent = candidates
                .iter()
                .filter(|&&(op, _, on)| (on as i64 - op as i64 - delta).abs() <= 3)
                .count();
            if consistent >= 3 {
                ignored.insert((p, idx));
            }
        }
    }

    // 2. Repeated running headers/footers appearing on >= 4 distinct pages at top or bottom
    let mut top_counts: BTreeMap<String, Vec<(u32, usize)>> = BTreeMap::new();
    let mut bot_counts: BTreeMap<String, Vec<(u32, usize)>> = BTreeMap::new();
    for (p, texts) in &page_texts {
        if texts.len() < 2 {
            continue;
        }
        // Top candidate: index 0, or index 1 if index 0 was already a running page number
        let top_idx = if ignored.contains(&(*p, 0)) && texts.len() >= 3 {
            1
        } else {
            0
        };
        if !ignored.contains(&(*p, top_idx))
            && let Some(key) = normalize_running_header_key(texts[top_idx])
        {
            top_counts.entry(key).or_default().push((*p, top_idx));
        }
        let last = texts.len() - 1;
        let bot_idx = if ignored.contains(&(*p, last)) && texts.len() >= 3 {
            last - 1
        } else {
            last
        };
        if bot_idx != top_idx
            && !ignored.contains(&(*p, bot_idx))
            && let Some(key) = normalize_running_header_key(texts[bot_idx])
        {
            bot_counts.entry(key).or_default().push((*p, bot_idx));
        }
    }

    let compact_book_title = compact_cjk_spaces(book_title);
    for map in [top_counts, bot_counts] {
        for (key, occurrences) in map {
            if occurrences.len() >= 4 {
                // Keep the very first occurrence if it could be the real chapter heading or title page,
                // UNLESS it matches the book title on a page that already has its own chapter heading.
                let skip_first = occurrences.first().is_some_and(|&(first_p, _)| {
                    if !compact_book_title.is_empty() && key == compact_book_title {
                        let first_has_heading = page_texts
                            .iter()
                            .find(|(p, _)| *p == first_p)
                            .is_some_and(|(_, ts)| {
                                ts.iter().skip(1).any(|t| {
                                    let h = t.trim_start_matches('#').trim();
                                    markdown_heading_level(t).is_some()
                                        || chapter_heading_level(h).is_some()
                                })
                            });
                        !first_has_heading
                    } else {
                        true
                    }
                });
                let iter_start = usize::from(skip_first);
                for &(p, idx) in occurrences.iter().skip(iter_start) {
                    ignored.insert((p, idx));
                }
            }
        }
    }

    ignored
}

fn matches_layout_footnote_hint(text: &str, hints: &[String]) -> bool {
    if hints.is_empty() {
        return false;
    }
    let clean_text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if clean_text.chars().count() < 4 {
        return false;
    }
    hints.iter().any(|h| {
        let clean_h: String = h.chars().filter(|c| !c.is_whitespace()).collect();
        !clean_h.is_empty() && (clean_h == clean_text || clean_h.contains(&clean_text) || clean_text.contains(&clean_h))
    })
}

fn block_ends_unfinished(text: &str) -> bool {
    let tail = text
        .trim_end()
        .trim_end_matches(['」', '』', '”', '’', '》', '）', ')', '】', '〕', '"']);
    !tail.is_empty() && !tail.ends_with(['。', '！', '？', '!', '?', '.', '…'])
}

/// Joins two adjacent text lines without inserting spaces between CJK characters,
/// while preserving a single space between ASCII word characters.
pub(crate) fn join_line_pair(left: &str, right: &str) -> String {
    let left_ascii = left
        .chars()
        .last()
        .is_some_and(|c| c.is_ascii_alphanumeric());
    let right_ascii = right
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric());
    if left_ascii && right_ascii {
        format!("{left} {right}")
    } else {
        format!("{left}{right}")
    }
}

/// Deterministically merges OCR physical line-wraps separated by blank lines (`\n\n`)
/// within a single page's Markdown while preserving headings, lists, quotes, tables,
/// title-page lines, and footnotes.
/// Returns `(new_markdown, merges_performed, old_to_new_index_map)`.
pub fn unwrap_broken_lines_with_map(
    markdown: &str,
    profile: BookProfile,
) -> (String, usize, Vec<usize>) {
    if profile.enables_poetry_heuristics() {
        return (markdown.to_owned(), 0, Vec::new());
    }
    let normalized = markdown.replace("\r\n", "\n").replace('\r', "\n");
    let raw_blocks: Vec<&str> = normalized
        .split("\n\n")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if raw_blocks.len() < 2 {
        return (markdown.to_owned(), 0, (0..raw_blocks.len()).collect());
    }
    // Skip TOC pages
    if raw_blocks
        .first()
        .is_some_and(|b| is_contents_heading(b.trim_start_matches('#').trim()))
    {
        return (markdown.to_owned(), 0, (0..raw_blocks.len()).collect());
    }

    let min_chars = adaptive_wrap_min_chars(&raw_blocks, profile);
    let mut out: Vec<String> = Vec::with_capacity(raw_blocks.len());
    let mut index_map: Vec<usize> = Vec::with_capacity(raw_blocks.len());
    let mut merges = 0usize;
    for (idx, &blk) in raw_blocks.iter().enumerate() {
        let kind = classify(&raw_blocks, idx, profile);
        let can_merge = if let Some(prev) = out.last() {
            let prev_kind = classify(&raw_blocks, idx.saturating_sub(1), profile);
            kind == Kind::Text
                && prev_kind == Kind::Text
                && same_page_continues_text(prev, blk, min_chars)
        } else {
            false
        };
        if can_merge {
            if let Some(prev) = out.last_mut() {
                *prev = join_line_pair(prev, blk);
                merges += 1;
                index_map.push(out.len() - 1);
                continue;
            }
        }
        out.push(blk.to_owned());
        index_map.push(out.len() - 1);
    }
    if merges == 0 {
        (markdown.to_owned(), 0, index_map)
    } else {
        (out.join("\n\n"), merges, index_map)
    }
}

pub fn unwrap_broken_lines_in_markdown(markdown: &str, profile: BookProfile) -> (String, usize) {
    let (text, merges, _) = unwrap_broken_lines_with_map(markdown, profile);
    (text, merges)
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
    let compact = compact_cjk_spaces(heading);
    matches!(
        compact.as_str(),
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
            | "尾注"
            | "尾註"
    )
}

fn is_contents_heading(heading: &str) -> bool {
    let compact = compact_cjk_spaces(heading);
    matches!(
        compact.as_str(),
        "目录" | "目錄" | "目録" | "總目" | "总目" | "目次" | "Contents" | "CONTENTS"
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
    let compact = compact_cjk_spaces(text);
    // Split on whitespace, CJK/ASCII colon, or enumeration comma to inspect the leading chapter token.
    let raw_prefix = compact
        .split(|c: char| c.is_whitespace() || matches!(c, '：' | ':' | '、'))
        .next()
        .unwrap_or("");
    let prefix = raw_prefix.trim_end_matches(['.', '．']);
    if let Some(body) = prefix.strip_prefix('第') {
        if body
            .strip_suffix(['卷', '编', '編', '部'])
            .is_some_and(numerals)
        {
            return Some(1);
        }
        if body.strip_suffix(['章', '篇', '回']).is_some_and(numerals) {
            return Some(2);
        }
        if body.strip_suffix(['節', '节']).is_some_and(numerals) {
            return Some(3);
        }
    }
    if prefix.strip_prefix('卷').is_some_and(numerals) {
        return Some(1);
    }
    if let Some(rest) = prefix
        .strip_prefix("附录")
        .or_else(|| prefix.strip_prefix("附錄"))
        .or_else(|| prefix.strip_prefix("附録"))
        && (rest.is_empty() || numerals(rest))
    {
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
            | "自序"
            | "代序"
            | "譯者序"
            | "译者序"
            | "译序"
            | "譯序"
            | "中译本序"
            | "中譯本序"
            | "译者前言"
            | "譯者前言"
            | "導言"
            | "导言"
            | "引言"
            | "緒論"
            | "绪论"
            | "後記"
            | "后记"
            | "译后记"
            | "譯後記"
            | "跋"
            | "參考文獻"
            | "参考文献"
            | "大事年表"
            | "年表"
            | "凡例"
            | "出版说明"
            | "出版說明"
            | "索引"
            | "人名索引"
            | "译名对照表"
            | "譯名對照表"
            | "目錄"
            | "目録"
            | "目录"
            | "目次"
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
                && (!title.contains(['：', ':'])
                    || chapter_heading_level(title).is_some()
                    || (title.chars().count() <= 48 && !title.ends_with(['。', '，', '；'])))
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
    let running_artifacts = detect_running_artifacts(pages, title);
    let mut sections: Vec<Section<'a>> = Vec::new();
    let mut in_note_section = false;
    let mut prev_was_inline_note = false;
    let mut in_contents = false;
    let mut resume_verse = false;
    let mut prev_page_refs: BTreeSet<String> = BTreeSet::new();
    let mut prev_page_unfinished_footnote = false;
    for (page_index, page) in pages.iter().enumerate() {
        let texts = page_blocks(page);
        let last = texts.len() - 1;
        let min_wrap_chars = adaptive_wrap_min_chars(&texts, profile);
        let split_verse = pages.get(page_index + 1).is_some_and(|next| {
            page.number.checked_add(1) == Some(next.number)
                && split_across_pages(texts[last], next, profile)
        });

        // Reset page-level note/contents state BEFORE running the page-bottom footnote pre-pass
        // whenever there is a page gap or the new page starts a non-contents chapter heading!
        let prev_page_num = sections
            .last()
            .and_then(|s| s.blocks.last())
            .map(|b| b.page.number);
        let page_has_gap = prev_page_num.is_some_and(|n| n.checked_add(1) != Some(page.number));
        if page_has_gap {
            in_note_section = false;
            prev_was_inline_note = false;
            in_contents = false;
            prev_page_unfinished_footnote = false;
        }
        let first_non_artifact_idx = (0..texts.len())
            .find(|&idx| !running_artifacts.contains(&(page.number, idx)))
            .unwrap_or(0);
        let page_leaves_contents = in_contents
            && !texts.is_empty()
            && !is_contents_heading(texts[first_non_artifact_idx].trim_start_matches('#').trim())
            && !texts
                .iter()
                .any(|s| s.contains("……") || s.matches("  \n").count() >= 3)
            && matches!(
                classify(&texts, first_non_artifact_idx, profile),
                Kind::Heading(_) | Kind::PoemTitle
            );

        // Pre-identify hoisted page-bottom footnotes & Markdown `[^n]: ...` footnote definitions
        // BEFORE computing cross-page paragraph continuation so a page-bottom footnote never
        // severs a split paragraph across pages or dumps notes in the middle of an article.
        let mut hoisted_flags = vec![false; texts.len()];
        let mut hoisted_join_flags = vec![false; texts.len()];
        let mut current_page_refs: BTreeSet<String> = BTreeSet::new();
        if !in_note_section && (!in_contents || page_leaves_contents) {
            // Collect inline footnote refs appearing on this page (per-prefix for accurate matching)
            let mut prefix_refs: Vec<BTreeSet<String>> = Vec::with_capacity(texts.len());
            let mut running_refs = BTreeSet::new();
            for (idx, &t) in texts.iter().enumerate() {
                prefix_refs.push(running_refs.clone());
                if !running_artifacts.contains(&(page.number, idx))
                    && markdown_footnote_def(t).is_none()
                {
                    running_refs.extend(extract_inline_ref_keys(t));
                }
            }
            current_page_refs = running_refs;

            // Pass 1: Standard Markdown footnote definitions `[^n]: ...` anywhere on the page
            for (idx, &t) in texts.iter().enumerate() {
                let key = block_key(page.number, idx);
                let ov = overrides.and_then(|map| map.get(&key));
                if ov.and_then(|o| o.role) == Some(BlockRoleOverride::Paragraph) {
                    continue;
                }
                if markdown_footnote_def(t).is_some() {
                    hoisted_flags[idx] = true;
                }
            }

            // Pass 2: Trailing page-bottom footnotes whose number/marker matches an inline ref
            // on this page (or on the previous page for spillover notes), plus layout-confirmed
            // unnumbered cross-page footnote continuations.
            // Never hoist if this page enters a classical apparatus (`NoteHeading`).
            let has_note_heading = texts
                .iter()
                .any(|t| note_heading(t.trim_start_matches('#').trim()));
            if !has_note_heading {
                let mut i = texts.len();
                while i > 0 {
                    i -= 1;
                    if hoisted_flags[i] || running_artifacts.contains(&(page.number, i)) {
                        continue;
                    }
                    let key = block_key(page.number, i);
                    let ov = overrides.and_then(|map| map.get(&key));
                    let forced_para = ov.and_then(|o| o.role) == Some(BlockRoleOverride::Paragraph);
                    let forced_note = ov.and_then(|o| o.role) == Some(BlockRoleOverride::Note);
                    if forced_para {
                        break;
                    }
                    let inferred = classify(&texts, i, profile);
                    if !forced_note && inferred != Kind::Text {
                        break;
                    }
                    let is_layout_fn_hint =
                        matches_layout_footnote_hint(texts[i], &page.layout.footnote_hints);
                    let def_matches = |idx: usize| -> bool {
                        let Some((ref k, _)) = footnote_def_key(texts[idx]) else {
                            return false;
                        };
                        let alt_num = k.strip_prefix("circ:").map(|n| format!("num:{n}"));
                        let check_set = |set: &BTreeSet<String>| {
                            set.contains(k) || alt_num.as_ref().is_some_and(|a| set.contains(a))
                        };
                        let trailing_prose_circled = !profile.enables_poetry_heuristics()
                            && idx > 0
                            && k.starts_with("circ:");
                        check_set(&prefix_refs[idx])
                            || check_set(&prev_page_refs)
                            || trailing_prose_circled
                            || matches_layout_footnote_hint(texts[idx], &page.layout.footnote_hints)
                    };
                    if forced_note || def_matches(i) {
                        hoisted_flags[i] = true;
                        // Unnumbered continuation of previous page's unfinished footnote (forced Note or layout hint)
                        if footnote_def_key(texts[i]).is_none() && prev_page_unfinished_footnote {
                            hoisted_join_flags[i] = true;
                        }
                        continue;
                    }
                    // Layout-confirmed unnumbered continuation of previous page's unfinished footnote
                    if is_layout_fn_hint && footnote_def_key(texts[i]).is_none() {
                        hoisted_flags[i] = true;
                        if prev_page_unfinished_footnote {
                            hoisted_join_flags[i] = true;
                        }
                        continue;
                    }
                    // Check if `texts[i]` is a continuation line of a multi-line page-bottom footnote
                    let mut anchor_idx = None;
                    let mut back = i;
                    let mut steps = 0usize;
                    while back > 0 && steps < 3 {
                        back -= 1;
                        steps += 1;
                        if !looks_like_note_continuation(texts[back], texts[back + 1]) {
                            break;
                        }
                        if def_matches(back) {
                            anchor_idx = Some(back);
                            break;
                        }
                    }
                    if let Some(start_fn) = anchor_idx {
                        hoisted_flags[start_fn] = true;
                        for j in (start_fn + 1)..=i {
                            hoisted_flags[j] = true;
                            hoisted_join_flags[j] = true;
                        }
                        i = start_fn;
                    } else {
                        break;
                    }
                }
            }
        }

        let mut seen_body_on_page = false;
        let mut last_hoisted_text_on_page: Option<&str> = None;
        for (index, &text) in texts.iter().enumerate() {
            let key = block_key(page.number, index);
            let ov = overrides.and_then(|map| map.get(&key));
            let heading = text.trim_start_matches('#').trim();
            let first_line_continues = resume_verse && index == 0;
            let is_running_artifact = running_artifacts.contains(&(page.number, index))
                && ov.and_then(|o| o.role).is_none_or(|r| r == BlockRoleOverride::Auto);
            let inferred_kind = if is_running_artifact {
                Kind::Ignored
            } else if first_line_continues || (split_verse && index == last) {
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
            let is_hoisted = !in_note_section && !in_contents && hoisted_flags[index] && kind == Kind::Text;
            if is_hoisted {
                last_hoisted_text_on_page = Some(text);
            }

            // Find the last block for page-gap checks, and the last non-hoisted body block
            // for cross-page / same-page paragraph continuation!
            let previous_any = sections.last().and_then(|s| s.blocks.last());
            let previous_body = sections.last().and_then(|s| {
                s.blocks
                    .iter()
                    .rev()
                    .find(|b| !b.hoisted_footnote && b.kind != Kind::Ignored)
            });
            let starts_page = index == 0;
            let gap = starts_page
                && previous_any.is_some_and(|b| b.page.number.checked_add(1) != Some(page.number));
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
                join: first_line_continues || (is_hoisted && hoisted_join_flags[index]),
                in_notes: in_note_section || prev_was_inline_note || is_hoisted,
                hoisted_footnote: is_hoisted,
                align: ov.and_then(|o| o.align),
                no_indent: ov.is_some_and(|o| o.no_indent),
                page_break_before: ov.is_some_and(|o| o.page_break_before),
            };
            let mut chapter = if is_hoisted {
                None
            } else {
                section_title(&block, title)
            };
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
            let is_contents = is_contents_heading(heading);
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
            let has_explicit_layout_override = ov.is_some_and(|o| {
                o.role.is_some_and(|r| r != BlockRoleOverride::Auto)
                    || o.align.is_some()
                    || o.no_indent
                    || o.page_break_before
                    || o.split_chapter_before
            });
            let is_first_body_of_page = !seen_body_on_page && !is_hoisted && block.kind != Kind::Ignored;
            if is_first_body_of_page {
                seen_body_on_page = true;
            }
            if is_first_body_of_page
                && (!in_contents || page.boundary == Boundary::Join)
                && !first_line_continues
                && let Some(previous) = previous_body
            {
                block.join = continues(previous, &block);
            } else if !is_first_body_of_page
                && !in_contents
                && !is_hoisted
                && !in_note_section
                && !profile.enables_poetry_heuristics()
                && !has_explicit_layout_override
                && block.kind == Kind::Text
                && let Some(previous) = previous_body
                && previous.page.number == page.number
                && previous.kind == Kind::Text
                && !previous.in_notes
                && previous.align.is_none()
                && !previous.no_indent
            {
                block.join = same_page_continues_text(previous.text, block.text, min_wrap_chars);
            }

            // Carefully manage note scope so prose books never get permanently trapped in notes.
            let is_marker_note = (profile.enables_note_markers() && note_marker(text).is_some())
                || markdown_footnote_def(text).is_some();
            if forced_paragraph {
                in_note_section = false;
                prev_was_inline_note = false;
            } else if is_hoisted {
                // Hoisted page-bottom footnotes do NOT taint the following body paragraph!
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
                is_hoisted || forced_note || in_note_section || prev_was_inline_note
            };

            let force_split = ov.is_some_and(|o| o.split_chapter_before);
            let force_merge = ov.is_some_and(|o| o.merge_with_previous_chapter);

            if force_merge && !sections.is_empty() {
                // Keep in current section even if heading/gap
            } else if !gap
                && !force_split
                && chapter.is_some()
                && sections
                    .last()
                    .is_some_and(|s| !s.blocks.is_empty() && s.blocks.iter().all(|b| b.kind == Kind::Ignored))
            {
                // Avoid emitting an empty ghost chapter when a page starts with an ignored
                // running header / page number right above the first real chapter heading.
                let (label, level) = chapter.unwrap();
                let section = sections.last_mut().unwrap();
                section.title = label;
                section.level = level;
                section.is_contents = is_contents;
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
            } else if force_split || gap || chapter.is_some() || sections.is_empty() {
                let (label, level) = chapter.unwrap_or_else(|| {
                    if sections.is_empty() {
                        (title.to_owned(), 1)
                    } else {
                        (format!("{title} · 续篇 {}", sections.len()+1), 2)
                    }
                });
                sections.push(Section {
                    title: label,
                    level,
                    is_contents,
                    blocks: Vec::new(),
                });
            }
            sections.last_mut().unwrap().blocks.push(block);
        }
        prev_page_refs = current_page_refs;
        prev_page_unfinished_footnote =
            last_hoisted_text_on_page.is_some_and(block_ends_unfinished);
        resume_verse = split_verse;
    }
    for section in &mut sections{
        if let Some(b)=section.blocks.first()
            && let Some(ov)=overrides.and_then(|o|o.get(&block_key(b.page.number,b.block_index))){
            if let Some(level)=ov.toc_level{section.level=level.clamp(1,3);}
        }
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
