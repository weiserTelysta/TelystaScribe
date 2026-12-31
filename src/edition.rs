//! Rebuildable reading order and durable, reversible text operations.
use crate::{
    book::ReviewState,
    project::{Project, write_atomic},
    reading::{self, Kind, Region},
    review::{Suggestion, SuggestionCategory, SuggestionConfidence},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path};

pub fn digest_bytes(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
pub fn revision(s: &str) -> String {
    digest_bytes(s.as_bytes())
}
fn save(path: &Path, data: &impl Serialize) -> Result<(), String> {
    write_atomic(
        path,
        &serde_json::to_vec(data).map_err(|e| e.to_string())?,
        true,
    )
}
fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct Anchor {
    pub revision: String,
    pub next_revision: Option<String>,
    pub first: String,
    pub second: String,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Change {
    pub id: String,
    pub label: String,
    pub pages: Vec<(u32, String, String)>,
    #[serde(default)]
    pub accepted: Vec<(u32, Suggestion)>,
    #[serde(default)]
    pub inverse: bool,
}
#[derive(Serialize, Deserialize)]
struct Location {
    page: u32,
    block: usize,
    join: bool,
    revision: String,
}
impl Project {
    pub fn build_reading_index(&self) -> Result<usize, String> {
        let pages = self.studio_pages()?;
        let meta = self.book_meta();
        let structure = self.structure_config();
        let sections = reading::sections_with_options(
            &pages,
            &meta.title,
            meta.profile,
            Some(&structure.block_overrides),
        )?;
        let mut entries = Vec::new();
        for s in &sections {
            let spans = s
                .blocks
                .iter()
                .filter(|b| b.kind != Kind::Ignored)
                .map(|b| Location {
                    page: b.page.number,
                    block: b.block_index,
                    join: b.join,
                    revision: revision(b.text),
                })
                .collect::<Vec<_>>();
            entries.push(serde_json::json!({"title":s.title,"level":s.level,"spans":spans}));
        }
        save(&self.root.join("reading-index.json"), &entries)?;
        Ok(entries.len())
    }
    pub fn scan_regions(&self, n: u32) -> Vec<Region> {
        let path = self.page_path(n).join("layout.json");
        if let Ok(l) = read::<reading::Layout>(&path) {
            return l.regions;
        }
        // Legacy projects have only the original JSONL. Read that batch, never the whole book.
        if let Ok(i) = self.pages.binary_search(&n) {
            let dir = self.root.join("ocr").join(format!("chunk-{:05}", i / 24));
            if let Ok(j) = crate::paddle::read_job(&dir)
                && let Some(k) = j.original_pages.iter().position(|v| *v == n)
                && let Ok(mut parsed) = crate::paddle::read_layout(&dir, j.original_pages.len())
            {
                return parsed.swap_remove(k).layout.regions;
            }
        }
        vec![]
    }
    fn current(&self, n: u32) -> Result<String, String> {
        if self.is_standalone() {
            return self
                .structure_config()
                .standalone_chapters
                .get(n.saturating_sub(1) as usize)
                .map(|c| c.markdown.clone())
                .ok_or("无效章节".into());
        }
        self.read_page(n)?.ok_or("页面尚未识别".into())
    }
    fn journal(&self) -> std::path::PathBuf {
        self.root.join("history/pending.json")
    }
    pub(crate) fn recover_edit(&self) -> Result<(), String> {
        if !self.journal().exists() {
            return Ok(());
        }
        let _lock = self.lock()?;
        if self.journal().exists() {
            self.finish_edit(&read(&self.journal())?)?;
        }
        Ok(())
    }
    fn finish_edit(&self, c: &Change) -> Result<(), String> {
        if !valid_id(&c.id) {
            return Err("无效版本编号".into());
        }
        for (n, before, after) in &c.pages {
            let text = self.current(*n)?;
            if &text != before && &text != after {
                return Err("恢复时发现外部编辑，已保留待恢复记录。".into());
            }
        }
        if self.is_standalone() {
            let mut cfg = self.structure_config();
            for (n, _, s) in &c.pages {
                cfg.standalone_chapters[n.saturating_sub(1) as usize].markdown = s.clone();
            }
            self.save_structure_config(&cfg)?;
        } else {
            for (n, _, s) in &c.pages {
                write_atomic(&self.edited_path(*n), s.as_bytes(), true)?;
            }
        }
        if !c.accepted.is_empty() {
            let mut rev = self.review_state();
            for (n, s) in &c.accepted {
                let list = rev.ai_suggestions.entry(*n).or_default();
                list.retain(|o| o.original != s.original || o.replacement != s.replacement);
                if c.inverse {
                    list.push(s.clone());
                }
                if list.is_empty() {
                    rev.ai_suggestions.remove(n);
                }
            }
            // Rebase only independent suggestions made on the exact preceding revision.
            // A manual edit or an overlap still requires a fresh review.
            for (n, old, new) in &c.pages {
                let before = revision(old);
                let after = revision(new);
                for page in [n.saturating_sub(1), *n] {
                    if let Some(list) = rev.ai_suggestions.get_mut(&page) {
                        for item in list {
                            if let Some(a) = &mut item.anchor {
                                if page == *n
                                    && a.revision == before
                                    && (if a.second.is_empty() {
                                        new.matches(&item.original).count() == 1
                                            && old.matches(&item.original).count() == 1
                                    } else {
                                        new.trim_end().ends_with(&a.first)
                                    })
                                {
                                    a.revision = after.clone();
                                }
                                if page != *n
                                    && a.next_revision.as_deref() == Some(&before)
                                    && !a.second.is_empty()
                                    && new.trim_start().starts_with(&a.second)
                                {
                                    a.next_revision = Some(after.clone());
                                }
                            }
                        }
                    }
                }
            }
            self.save_review_state(&rev)?;
        }
        save(&self.root.join(format!("history/{}.json", c.id)), c)?;
        fs::remove_file(self.journal()).map_err(|e| e.to_string())
    }
    // The commit point is the durable journal. Open completes any interrupted replay.
    fn transact(&self, c: Change) -> Result<(), String> {
        let _guard = self.lock()?;
        self.transact_locked(c)
    }
    pub(crate) fn transact_locked(&self, mut c: Change) -> Result<(), String> {
        if self.journal().exists() {
            return Err("请先重新打开项目恢复未完成操作。".into());
        }
        for (n, before, _) in &c.pages {
            if self.current(*n)? != *before {
                return Err("页面已修改，请刷新后重新校对。".into());
            }
        }
        c.id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos()
            .to_string();
        save(&self.journal(), &c)?;
        self.finish_edit(&c)
    }
    pub fn commit_text(
        &self,
        label: &str,
        mut pages: Vec<(u32, String, String)>,
    ) -> Result<(), String> {
        pages.retain(|(_, a, b)| a != b);
        if pages.is_empty() {
            return Ok(());
        }
        self.transact(Change {
            id: String::new(),
            label: label.into(),
            pages,
            accepted: vec![],
            inverse: false,
        })
    }
    pub fn history(&self, page: u32) -> Result<Vec<Change>, String> {
        let dir = self.root.join("history");
        if !dir.exists() {
            return Ok(vec![]);
        }
        let mut ids: Vec<_> = fs::read_dir(&dir)
            .map_err(|e| e.to_string())?
            .flatten()
            .filter_map(|f| f.path().file_stem()?.to_str().map(str::to_owned))
            .filter(|s| valid_id(s))
            .collect();
        ids.sort_unstable();
        let mut changes = Vec::new();
        for id in ids.into_iter().rev() {
            let c: Change = read(&dir.join(format!("{id}.json")))?;
            if c.pages.iter().any(|v| v.0 == page) {
                changes.push(c);
            }
            if changes.len() >= 50 {
                break;
            }
        }
        Ok(changes)
    }
    pub fn walk_history(&self, page: u32, redo: bool) -> Result<ReviewState, String> {
        let history = self.history(page)?;
        let mut past = Vec::new();
        let mut future = Vec::new();
        for c in history.iter().rev() {
            match c.label.as_str() {
                "撤销" => {
                    past.pop();
                    future.push(c);
                }
                "重做" => {
                    future.pop();
                    past.push(c);
                }
                _ => {
                    past.push(c);
                    future.clear();
                }
            }
        }
        let target = if redo { future.pop() } else { past.pop() }
            .ok_or("本页没有可继续撤销或重做的版本。")?;
        self.restore_text(&target.id, if redo { "redo" } else { "undo" })
    }
    pub fn restore_text(&self, id: &str, action: &str) -> Result<ReviewState, String> {
        if !valid_id(id) {
            return Err("无效版本".into());
        }
        let mut c: Change = read(&self.root.join(format!("history/{id}.json")))?;
        if action == "restore" {
            c.label = "恢复版本".into();
            c.accepted.clear();
            for (n, before, _) in &mut c.pages {
                *before = self.current(*n)?;
            }
        } else if action == "undo" || action == "redo" {
            c.label = if action == "undo" { "撤销" } else { "重做" }.into();
            c.inverse = !c.inverse;
            for (_, a, b) in &mut c.pages {
                std::mem::swap(a, b);
            }
        } else {
            return Err("无效操作".into());
        }
        self.transact(c)?;
        Ok(self.review_state())
    }
    pub fn accept_text(
        &self,
        items: Vec<(u32, Suggestion)>,
    ) -> Result<(usize, usize, ReviewState), String> {
        let rev = self.review_state();
        let mut changes = BTreeMap::<u32, (String, String)>::new();
        let mut accepted = vec![];
        let bulk = items.len() > 1;
        for (page, requested) in items {
            let Some(s) = rev.ai_suggestions.get(&page).and_then(|v| {
                v.iter().find(|s| {
                    s.original == requested.original
                        && s.replacement == requested.replacement
                        && s.reason == requested.reason
                })
            }) else {
                return Err("建议已失效，请刷新。".into());
            };
            if s.category != SuggestionCategory::OcrError
                || s.confidence == SuggestionConfidence::Low
                || s.original.trim().is_empty()
                || s.reason.trim().is_empty()
                || s.original == s.replacement
                || style_change(s)
            {
                continue;
            }
            if bulk && s.confidence != SuggestionConfidence::High {
                continue;
            }
            let current = self.current(page)?;
            let mut next = None;
            if let Some(a) = &s.anchor {
                if revision(&current) != a.revision {
                    return Err("原文已变化，请重新校对。".into());
                }
                if !a.second.is_empty() {
                    let other = self.current(page + 1)?;
                    if Some(revision(&other)) != a.next_revision
                        || !current.trim_end().ends_with(&a.first)
                        || !other.trim_start().starts_with(&a.second)
                        || a.first.clone() + &a.second != s.original
                        || a.first.is_empty()
                    {
                        return Err("跨页原文已变化，未修改任何一页。".into());
                    }
                    next = Some((other, a));
                }
            }
            let entry = changes
                .entry(page)
                .or_insert_with(|| (current.clone(), current));
            if let Some((other, a)) = next {
                let left = entry.1.trim_end();
                if !left.ends_with(&a.first)
                    || s.replacement.chars().count() != s.original.chars().count()
                {
                    return Err("跨页文字边界不明，请手动校对。".into());
                }
                let split = a.first.chars().count();
                let idx = left.len() - a.first.len();
                entry.1.replace_range(
                    idx..left.len(),
                    &s.replacement.chars().take(split).collect::<String>(),
                );
                let r = changes
                    .entry(page + 1)
                    .or_insert_with(|| (other.clone(), other));
                let pos = r.1.len() - r.1.trim_start().len();
                if !r.1[pos..].starts_with(&a.second) {
                    return Err("跨页建议存在重叠。".into());
                }
                r.1.replace_range(
                    pos..pos + a.second.len(),
                    &s.replacement.chars().skip(split).collect::<String>(),
                );
            } else {
                if entry.1.matches(&s.original).count() != 1
                    || entry.0.matches(&s.original).count() != 1
                {
                    return Err("原文重复或已变更，未修改。".into());
                }
                entry.1 = entry.1.replacen(&s.original, &s.replacement, 1);
            }
            accepted.push((page, s.clone()));
        }
        if accepted.is_empty() {
            return Err("仅可应用有依据的 OCR 纠错，批量操作仅允许高置信度建议。".into());
        }
        let counts = (changes.len(), accepted.len());
        self.transact(Change {
            id: String::new(),
            label: "采纳校对".into(),
            pages: changes.into_iter().map(|(n, (a, b))| (n, a, b)).collect(),
            accepted,
            inverse: false,
        })?;
        Ok((counts.0, counts.1, self.review_state()))
    }
}
fn valid_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 30 && s.bytes().all(|b| b.is_ascii_digit())
}
pub fn style_change(s: &Suggestion) -> bool {
    [
        "更通顺",
        "用词不当",
        "更自然",
        "更简洁",
        "行文风格",
        "润色",
        "宜改为",
        "表达习惯",
        "文意更",
        "建议简化",
    ]
    .iter()
    .any(|p| s.reason.contains(p))
        || (s
            .original
            .chars()
            .all(|c| matches!(c, '\u{3400}'..='\u{9fff}'))
            && s.original.chars().count() <= 8
            && s.original.contains(&s.replacement)
            && s.original != s.replacement)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::{ProofreadGuardContext, filter_grounded_suggestions_with_context};
    fn make(text: &str, repl: &str) -> Suggestion {
        Suggestion {
            original: text.into(),
            replacement: repl.into(),
            confidence: SuggestionConfidence::High,
            reason: "扫描字形".into(),
            category: SuggestionCategory::OcrError,
            anchor: None,
        }
    }
    #[test]
    fn replay_interrupted_journal_and_walk_two_changes() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("source.pdf");
        fs::write(&src, b"test").unwrap();
        let book =
            Project::create(&d.path().join("p"), &src, 2, vec![1, 2], "测试".into()).unwrap();
        for page in 1..=2 {
            write_atomic(&book.page_path(page).join("ocr.md"), b"original", true).unwrap();
        }
        let change = Change {
            id: "1000000000000000000".into(),
            label: "fixture".into(),
            pages: vec![
                (1, "original".into(), "a".into()),
                (2, "original".into(), "b".into()),
            ],
            accepted: vec![],
            inverse: false,
        };
        save(&book.journal(), &change).unwrap();
        write_atomic(&book.edited_path(1), b"a", true).unwrap();
        let book = Project::open(&book.root).unwrap();
        assert_eq!(book.current(2).unwrap(), "b");
        book.save_page(1, "c").unwrap();
        book.walk_history(1, false).unwrap();
        book.walk_history(1, false).unwrap();
        assert_eq!(book.current(1).unwrap(), "original");
        book.walk_history(1, true).unwrap();
        book.walk_history(1, true).unwrap();
        assert_eq!(book.current(1).unwrap(), "c");
        assert_eq!(book.current(2).unwrap(), "b");
        let mut m = book.book_meta();
        m.title = "新标题".into();
        book.save_book_meta(&m).unwrap();
        let points = book.layout_points().unwrap();
        book.restore_layout(&points[0].id).unwrap();
        assert_eq!(book.book_meta().title, "测试");
    }
    #[test]
    fn two_independent_suggestions_remain_applicable() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("source.pdf");
        fs::write(&src, b"test").unwrap();
        let book = Project::create(&d.path().join("p"), &src, 1, vec![1], "测试".into()).unwrap();
        let text = "甲乙丙丁";
        write_atomic(&book.page_path(1).join("ocr.md"), text.as_bytes(), true).unwrap();
        let sugg = filter_grounded_suggestions_with_context(
            text,
            vec![make("乙", "二"), make("丁", "四")],
            &Default::default(),
        );
        let mut rev = book.review_state();
        rev.ai_suggestions.insert(1, sugg.clone());
        book.save_review_state(&rev).unwrap();
        for s in sugg {
            book.accept_text(vec![(1, s)]).unwrap();
        }
        assert_eq!(book.current(1).unwrap(), "甲二丙四");
    }

    #[test]
    fn reject_shortening_author_word() {
        assert!(
            filter_grounded_suggestions_with_context(
                "注意力",
                vec![make("注意力", "注意")],
                &Default::default()
            )
            .is_empty()
        );
    }
    #[test]
    fn crossing_requires_both_revisions_and_undo_redo_are_durable() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("fake.pdf");
        fs::write(&src, "test").unwrap();
        let book =
            Project::create(&d.path().join("b"), &src, 2, vec![1, 2], "测试".into()).unwrap();
        for (n, s) in [(1, "请注"), (2, "惫力。")] {
            write_atomic(&book.page_path(n).join("ocr.md"), s.as_bytes(), true).unwrap();
        }
        let ctx = ProofreadGuardContext {
            joins_next: true,
            next_head: "惫力。".into(),
            next_revision: Some(revision("惫力。")),
            ..Default::default()
        };
        let sugg =
            filter_grounded_suggestions_with_context("请注", vec![make("注惫力", "注意力")], &ctx);
        assert_eq!(sugg.len(), 1);
        let mut rev = book.review_state();
        rev.ai_suggestions.insert(1, sugg.clone());
        book.save_review_state(&rev).unwrap();
        book.save_page(2, "别处").unwrap();
        assert!(book.accept_text(vec![(1, sugg[0].clone())]).is_err());
        assert!(!book.is_edited(1));
        book.save_page(2, "惫力。").unwrap();
        book.accept_text(vec![(1, sugg[0].clone())]).unwrap();
        let book = Project::open(&book.root).unwrap();
        assert_eq!(book.current(2).unwrap(), "意力。");
        book.restore_text(&book.history(1).unwrap()[0].id, "undo")
            .unwrap();
        assert_eq!(book.current(2).unwrap(), "惫力。");
        assert_eq!(book.review_state().ai_suggestions[&1].len(), 1);
        book.restore_text(&book.history(1).unwrap()[0].id, "redo")
            .unwrap();
        assert_eq!(book.current(2).unwrap(), "意力。");
        assert_eq!(book.original_markdown(2).unwrap().unwrap(), "惫力。");
    }
}
