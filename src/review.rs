//! Optional review boundary. Production currently supplies no external provider.
//! A provider gets a single suspect page, never file paths, credentials or PDF data.
use crate::{pdf, reading::Page};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Serialize)]
pub struct Request<'a> {
    pub page: u32,
    pub text: &'a str,
    pub reasons: &'a [String],
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuggestionCategory {
    #[default]
    OcrError,
    Structure,
    Formatting,
    Uncertain,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuggestionConfidence {
    High,
    #[default]
    Medium,
    Low,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Suggestion {
    #[serde(default)] pub anchor: Option<crate::edition::Anchor>,
    pub original: String,
    pub replacement: String,
    pub reason: String,
    #[serde(default)]
    pub category: SuggestionCategory,
    #[serde(default)]
    pub confidence: SuggestionConfidence,
}

pub trait ReviewProvider {
    fn suggest(&self, request: Request<'_>) -> Result<Vec<Suggestion>, String>;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Finding {
    pub page: u32,
    pub reasons: Vec<String>,
    pub suggestions: Vec<Suggestion>,
}

fn note_sequence(text: &str) -> bool {
    let mut last = None;
    for block in text.split("\n\n") {
        let Some(ch) = block.trim().chars().next() else {
            continue;
        };
        let n = match ch {
            '①'..='⑳' => ch as u32 - '①' as u32 + 1,
            '㉑'..='㉟' => ch as u32 - '㉑' as u32 + 21,
            '㊱'..='㊿' => ch as u32 - '㊱' as u32 + 36,
            _ => continue,
        };
        if n != 1 && last.is_some_and(|prev| prev + 1 != n) {
            return false;
        }
        last = Some(n);
    }
    true
}

pub fn inspect(
    pages: &[Page],
    source: &Path,
    provider: Option<&dyn ReviewProvider>,
) -> (Vec<Finding>, Option<String>) {
    let sparse = pages
        .iter()
        .filter(|p| {
            p.markdown
                .chars()
                .filter(|ch| ch.is_alphanumeric())
                .take(201)
                .count()
                <= 200
        })
        .map(|p| p.number)
        .collect::<Vec<_>>();
    let (striped, warning) = if source.as_os_str().is_empty() {
        (Vec::new(), None)
    } else {
        match pdf::scan_stripes(source, &sparse) {
            Ok(v) => (v, None),
            Err(_) => (
                Vec::new(),
                Some("部分原页无法预览，未完成黑带检测。".to_owned()),
            ),
        }
    };
    let mut issues = Vec::new();
    for p in pages {
        let text = p.markdown.trim();
        let mut reasons = Vec::<String>::new();
        if text.is_empty() {
            reasons.push("识别稿为空，请确认原页是否留白".into());
        }
        if striped.contains(&p.number)
            || text.contains("掃描圖像損壞")
            || text.contains("扫描图像损坏")
        {
            reasons.push("大面积深色区域或扫描缺损，请区分插图与黑带".into());
        }
        if text.contains('�') {
            reasons.push("含有无法解码的字符".into());
        }
        if !note_sequence(text) {
            reasons.push("页内圈号不连续或重复，请核对注文".into());
        }
        if text
            .lines()
            .any(|line| line.trim_start_matches(['#', ' ']).trim_end() == "繁注")
        {
            reasons.push("疑似误识别的集注标题".into());
        }
        // Only check local image references; never fetch an external link during review.
        if text.match_indices("imgs/").any(|(i, _)| {
            let name = text[i..]
                .split(['"', '\'', ')', ' ', '<', '>', '\n'])
                .next()
                .unwrap_or("");
            !crate::epub::valid_image(p, name)
        }) {
            reasons.push("存在无法嵌入的本地插图".into());
        }
        if reasons.is_empty() {
            continue;
        }
        let mut suggestions = Vec::new();
        if let Some(service) = provider {
            match service.suggest(Request {
                page: p.number,
                text,
                reasons: &reasons,
            }) {
                Ok(output) => suggestions.extend(
                    output
                        .into_iter()
                        .filter(|s| {
                            !s.original.is_empty()
                                && text.matches(&s.original).count() == 1
                                && !s.reason.trim().is_empty()
                                && s.replacement != s.original
                        })
                        .take(32),
                ),
                Err(_) => reasons.push("外部校勘失败，保留原稿".into()),
            }
        }
        issues.push(Finding {
            page: p.number,
            reasons,
            suggestions,
        });
    }
    (issues, warning)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_and_skipped_note_numbers_are_flagged() {
        assert!(note_sequence("⑲注文\n\n⑳另一条\n\n㉑新注\n\n①新篇"));
        assert!(!note_sequence("④【朱注】\n\n⑤【姚注】\n\n⑱【程注】"));
        assert!(!note_sequence("⑱【程注】\n\n⑱【馮注】"));
    }
    #[test]
    fn ungrounded_edits_are_discarded_and_source_is_immutable() {
        struct Fake;
        impl ReviewProvider for Fake {
            fn suggest(&self, _: Request<'_>) -> Result<Vec<Suggestion>, String> {
                Ok(["繁注", "虚构", "文"]
                    .into_iter()
                    .map(|word| Suggestion {
                        anchor:None,
                        original: word.into(),
                        replacement: "集注".into(),
                        reason: "标题".into(),
                        category: SuggestionCategory::OcrError,
                        confidence: SuggestionConfidence::High,
                    })
                    .collect())
            }
        }
        let pages = [Page {
            number: 4,
            markdown: format!("繁注\n\n{}", "文".repeat(220)),
            assets_dir: None,
            boundary: Default::default(),
            layout: Default::default(),
        }];
        let (findings, _) = inspect(&pages, Path::new(""), Some(&Fake));
        assert_eq!(findings[0].suggestions.len(), 1);
        assert!(pages[0].markdown.starts_with("繁注"));
        assert!(
            inspect(&pages, Path::new(""), None).0[0]
                .suggestions
                .is_empty()
        );
    }
}
