use crate::book::{self, BookMeta, ChapterSummary, CompiledPreview};
use crate::markdown;
use crate::reading::{self, BlockOverrideMap, BookProfile, Kind, Page, Section};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Seek, Write};
use std::path::{Component, Path};

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd, html};
use sha2::{Digest, Sha256};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

const CONTAINER: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="EPUB/book.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#;

struct Asset {
    name: String,
    mime: &'static str,
    bytes: Vec<u8>,
}

type Assets = BTreeMap<(u32, String), Asset>;

// Navigation order can be edited without reordering a single source page.
fn nav_rank(section:&Section<'_>, index:usize, rules:Option<&BlockOverrideMap>)->usize{
    section.blocks.first().and_then(|b|rules?.get(&reading::block_key(b.page.number,b.block_index)))
        .and_then(|o|o.toc_rank).unwrap_or(index)
}

pub fn export_epub(
    destination: &Path,
    title: &str,
    vertical: bool,
    pages: &[Page],
) -> Result<(), String> {
    let meta = BookMeta {
        title: title.to_owned(),
        profile: BookProfile::ClassicalPoetry,
        ..Default::default()
    };
    export_epub_full(destination, &meta, "", None, vertical, pages, None)
}

pub fn export_epub_full(
    destination: &Path,
    meta: &BookMeta,
    custom_css: &str,
    overrides: Option<&BlockOverrideMap>,
    vertical: bool,
    pages: &[Page],
    project_root: Option<&Path>,
) -> Result<(), String> {
    let title = meta.title.as_str();
    let sections = reading::sections_with_options(pages, title, meta.profile, overrides)?;
    let css = book::build_css(meta, custom_css);
    let footnote_owners = assign_footnote_owners(&sections);

    write_archive(destination, |archive| {
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        add_file(archive, "mimetype", b"application/epub+zip", stored)?;
        let compressed =
            SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        add_file(
            archive,
            "META-INF/container.xml",
            CONTAINER.as_bytes(),
            compressed,
        )?;
        add_file(archive, "EPUB/book.css", css.as_bytes(), compressed)?;

        let mut manifest = String::new();
        let mut spine = String::new();
        let mut page_list = String::new();
        let mut identifier = Sha256::new();
        identifier.update(title.as_bytes());
        let style = if vertical { "vertical" } else { "horizontal" };
        identifier.update(style);

        // Optional cover image
        if let (Some(root), Some(cover_rel)) = (project_root, meta.cover.as_deref()) {
            let cover_path = root.join(cover_rel);
            if let Some((ext, mime, bytes)) = load_verified_image(&cover_path) {
                let cover_href = format!("images/cover.{ext}");
                add_file(archive, &format!("EPUB/{cover_href}"), &bytes, compressed)?;
                manifest.push_str(&format!(
                    r#"<item id="cover-image" href="{cover_href}" media-type="{mime}" properties="cover-image"/>"#
                ));
                let cover_xhtml = xhtml(
                    title,
                    "horizontal",
                    "book.css",
                    &format!(
                        r#"<main><figure class="cover"><img src="{cover_href}" alt="{}"/></figure></main>"#,
                        xml(title)
                    ),
                );
                add_file(archive, "EPUB/cover.xhtml", cover_xhtml.as_bytes(), compressed)?;
                manifest.push_str(
                    r#"<item id="cover" href="cover.xhtml" media-type="application/xhtml+xml"/>"#,
                );
                spine.push_str(r#"<itemref idref="cover"/>"#);
            }
        }

        if spine.is_empty(){
            let cover=cover_svg(meta);
            add_file(archive,"EPUB/cover.svg",cover.as_bytes(),compressed)?;
            let body=format!(r#"<main><figure class="cover"><img src="cover.svg" alt="{}"/></figure></main>"#,xml(title));
            add_file(archive,"EPUB/cover.xhtml",xhtml(title,"horizontal","book.css",&body).as_bytes(),compressed)?;
            manifest.push_str(r#"<item id="cover-image" href="cover.svg" media-type="image/svg+xml" properties="cover-image"/><item id="cover" href="cover.xhtml" media-type="application/xhtml+xml"/>"#);
            spine.push_str(r#"<itemref idref="cover"/>"#);
        }
        spine.push_str(r#"<itemref idref="nav"/>"#);

        // Shared book-wide asset registry prevents cross-chapter filename collisions.
        let mut assets = Assets::new();
        let mut written_assets: BTreeSet<String> = BTreeSet::new();
        let mut groups:Vec<(usize,Vec<TocItem>)>=Vec::new();
        let mut has_cover = false;
        if manifest.contains(r#"id="cover""#) {
            has_cover = true;
        }

        // Precompute normalized chapter targets so in-book `目录` pages get clickable links.
        let chapter_targets: Vec<(String, String)> = sections
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.is_contents)
            .map(|(i, s)| (normalize_toc_key(&s.title), format!("c{i:05}.xhtml")))
            .filter(|(k, _)| k.chars().count() >= 2)
            .collect();

        let empty_fn = BTreeSet::new();
        for (index, section) in sections.iter().enumerate() {
            let filename = format!("chapters/c{index:05}.xhtml");
            let owned_fn = footnote_owners.get(&index).unwrap_or(&empty_fn);
            let subheadings = collect_subheadings(section, &filename);
            let body = section_body_opts(
                section,
                &mut assets,
                Some(owned_fn),
                false,
                section.is_contents.then_some(chapter_targets.as_slice()),
            );
            identifier.update(body.as_bytes());
            let doc = xhtml(
                &section.title,
                style,
                "../book.css",
                &format!("<main>{body}</main>"),
            );
            add_file(
                archive,
                &format!("EPUB/{filename}"),
                doc.as_bytes(),
                compressed,
            )?;
            manifest.push_str(&format!(
                r#"<item id="c{index}" href="{filename}" media-type="application/xhtml+xml"/>"#
            ));
            spine.push_str(&format!(r#"<itemref idref="c{index}"/>"#));
            let mut entries=vec![TocItem {
                href: filename.clone(),
                title: section.title.clone(),
                level: section.level,
            }];
            entries.extend(subheadings);
            groups.push((nav_rank(section,index,overrides),entries));
            for block in section.blocks.iter().filter(|b| b.starts_page) {
                let number = block.page.number;
                page_list.push_str(&format!(
                    r#"<li><a href="{filename}#p{number}">{number}</a></li>"#
                ));
            }
        }

        for (i, asset) in assets.values().enumerate() {
            if written_assets.insert(asset.name.clone()) {
                add_file(
                    archive,
                    &format!("EPUB/{}", asset.name),
                    &asset.bytes,
                    compressed,
                )?;
                manifest.push_str(&format!(
                    r#"<item id="img-{i}" href="{}" media-type="{}"/>"#,
                    asset.name, asset.mime
                ));
            }
        }

        groups.sort_by_key(|g|g.0);
        let toc_entries:Vec<_>=groups.into_iter().flat_map(|g|g.1).collect();
        let toc_tree = build_toc_tree(&toc_entries);
        let toc_html = render_toc_ol(&toc_tree);
        let first_body_idx = sections
            .iter()
            .position(|s| !s.is_contents)
            .unwrap_or(0);
        let first_body_href = format!("chapters/c{first_body_idx:05}.xhtml");
        let landmarks_html = build_landmarks_nav(has_cover, &first_body_href);
        let nav_body = format!(
            r#"<nav epub:type="toc" id="toc" role="doc-toc"><h1>目录</h1>{toc_html}</nav>
{landmarks_html}
<nav hidden="hidden" epub:type="page-list" id="source-pages" role="doc-pagelist"><h2>原 PDF 页码</h2><ol>{page_list}</ol></nav>"#
        );
        let nav = xhtml("目录", "horizontal", "book.css", &nav_body);
        add_file(archive, "EPUB/nav.xhtml", nav.as_bytes(), compressed)?;

        let title_xml = xml(title);
        let lang_xml = xml(if meta.language.trim().is_empty() {
            "zh"
        } else {
            meta.language.trim()
        });
        let id = format!("urn:sha256:{:x}", identifier.finalize());
        let ncx = build_toc_ncx(&id, title, &toc_tree);
        add_file(archive, "EPUB/toc.ncx", ncx.as_bytes(), compressed)?;
        let stamp = OffsetDateTime::now_utc()
            .replace_nanosecond(0)
            .map_err(|e| e.to_string())?
            .format(&Rfc3339)
            .map_err(|e| e.to_string())?;
        let direction = if vertical { "rtl" } else { "ltr" };

        let mut extra_meta = String::new();
        if !meta.author.trim().is_empty() {
            extra_meta.push_str(&format!(
                "<dc:creator>{}</dc:creator>",
                xml(meta.author.trim())
            ));
        }
        if !meta.translator.trim().is_empty() {
            extra_meta.push_str(&format!(
                "<dc:contributor>{}</dc:contributor>",
                xml(meta.translator.trim())
            ));
        }
        if !meta.publisher.trim().is_empty() {
            extra_meta.push_str(&format!(
                "<dc:publisher>{}</dc:publisher>",
                xml(meta.publisher.trim())
            ));
        }
        if !meta.description.trim().is_empty() {
            extra_meta.push_str(&format!(
                "<dc:description>{}</dc:description>",
                xml(meta.description.trim())
            ));
        }

        let package = format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<package version="3.0" unique-identifier="book-id" xmlns="http://www.idpf.org/2007/opf" xml:lang="{lang_xml}">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:identifier id="book-id">{id}</dc:identifier><dc:title>{title_xml}</dc:title><dc:language>{lang_xml}</dc:language>{extra_meta}
    <meta property="dcterms:modified">{stamp}</meta>
  </metadata>
  <manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
  <item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>
  <item id="css" href="book.css" media-type="text/css"/>{manifest}</manifest>
  <spine toc="ncx" page-progression-direction="{direction}">{spine}</spine>
</package>"#
        );
        add_file(archive, "EPUB/book.opf", package.as_bytes(), compressed)
    })
}

struct TocItem {
    href: String,
    title: String,
    level: u8,
}

struct TocNode {
    href: String,
    title: String,
    level: u8,
    children: Vec<TocNode>,
}

fn insert_toc_node(roots: &mut Vec<TocNode>, node: TocNode) {
    if let Some(last) = roots.last_mut()
        && last.level < node.level
    {
        insert_toc_node(&mut last.children, node);
        return;
    }
    roots.push(node);
}

fn build_toc_tree(entries: &[TocItem]) -> Vec<TocNode> {
    let mut roots = Vec::new();
    for item in entries {
        insert_toc_node(
            &mut roots,
            TocNode {
                href: item.href.clone(),
                title: item.title.clone(),
                level: item.level.clamp(1, 3),
                children: Vec::new(),
            },
        );
    }
    roots
}

fn render_toc_ol(nodes: &[TocNode]) -> String {
    let mut out = String::from("<ol>");
    for node in nodes {
        out.push_str(&format!(
            r#"<li><a href="{}">{}</a>"#,
            node.href,
            xml(&node.title)
        ));
        if !node.children.is_empty() {
            out.push_str(&render_toc_ol(&node.children));
        }
        out.push_str("</li>");
    }
    out.push_str("</ol>");
    out
}

fn toc_tree_depth(nodes: &[TocNode]) -> usize {
    nodes
        .iter()
        .map(|n| 1 + toc_tree_depth(&n.children))
        .max()
        .unwrap_or(1)
}

fn render_ncx_points(nodes: &[TocNode], order: &mut usize, out: &mut String) {
    for node in nodes {
        *order += 1;
        let idx = *order;
        out.push_str(&format!(
            r#"<navPoint id="navPoint-{idx}" playOrder="{idx}"><navLabel><text>{}</text></navLabel><content src="{}"/>"#,
            xml(&node.title),
            node.href
        ));
        if !node.children.is_empty() {
            render_ncx_points(&node.children, order, out);
        }
        out.push_str("</navPoint>");
    }
}

fn build_toc_ncx(uid: &str, title: &str, nodes: &[TocNode]) -> String {
    let depth = toc_tree_depth(nodes);
    let mut nav_map = String::new();
    let mut order = 0usize;
    render_ncx_points(nodes, &mut order, &mut nav_map);
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1">
  <head>
    <meta name="dtb:uid" content="{uid}"/>
    <meta name="dtb:depth" content="{depth}"/>
    <meta name="dtb:totalPageCount" content="0"/>
    <meta name="dtb:maxPageNumber" content="0"/>
  </head>
  <docTitle><text>{}</text></docTitle>
  <navMap>{nav_map}</navMap>
</ncx>"#,
        xml(title)
    )
}

fn build_landmarks_nav(has_cover: bool, first_body_href: &str) -> String {
    let cover_li = if has_cover {
        r#"<li><a epub:type="cover" href="cover.xhtml">封面</a></li>"#
    } else {
        ""
    };
    format!(
        r#"<nav epub:type="landmarks" id="landmarks" hidden="hidden"><h2>导览</h2><ol>{cover_li}<li><a epub:type="toc" href="nav.xhtml#toc">目录</a></li><li><a epub:type="bodymatter" href="{first_body_href}">正文</a></li></ol></nav>"#
    )
}

fn collect_subheadings(section: &Section<'_>, filename: &str) -> Vec<TocItem> {
    let mut out = Vec::new();
    for (idx, block) in section.blocks.iter().enumerate() {
        if idx == 0 {
            continue;
        }
        if let Kind::Heading(level) = block.kind {
            let heading = block.text.trim_start_matches('#').trim();
            if heading.is_empty() || heading.chars().count() >= 90 {
                continue;
            }
            // Avoid duplicating a consecutive opening heading already merged into `section.title`.
            if idx == 1
                && matches!(section.blocks[0].kind, Kind::Heading(_))
                && section.title.contains(heading)
            {
                continue;
            }
            out.push(TocItem {
                href: format!("{filename}#h-{idx}"),
                title: heading.to_owned(),
                level: level.max(section.level.saturating_add(1)).min(3),
            });
        }
    }
    out
}

fn normalize_toc_key(raw: &str) -> String {
    let mut trimmed = raw.trim().trim_start_matches('#').trim();
    // Strip trailing Roman page numbers ONLY when separated by whitespace or dot leaders
    // (never trimming 'x'/'i'/'v' from English words like "Appendix" or "Index").
    if let Some((prefix, last_tok)) = trimmed.rsplit_once(|c: char| {
        c.is_whitespace() || matches!(c, '…' | '.' | '·' | '—' | '-' | '─' | '．')
    }) && !last_tok.is_empty()
        && last_tok.len() <= 6
        && last_tok
            .chars()
            .all(|c| matches!(c, 'I' | 'V' | 'X' | 'L' | 'i' | 'v' | 'x' | 'l'))
    {
        trimmed = prefix;
    }
    // Strip trailing Arabic page numbers and dot leaders (e.g. "第一章 导论 …… 15" -> "第一章导论")
    let stripped = trimmed.trim_end_matches(|c: char| {
        c.is_whitespace()
            || c.is_ascii_digit()
            || matches!(c, '…' | '.' | '·' | '—' | '-' | '─' | '．')
    });
    stripped
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '…' | '.' | '·' | '：' | ':' | '、'))
        .collect::<String>()
        .to_lowercase()
}

fn match_toc_target<'a>(line: &str, targets: &'a [(String, String)]) -> Option<&'a str> {
    let key = normalize_toc_key(line);
    if key.chars().count() < 2 {
        return None;
    }
    if let Some((_, href)) = targets.iter().find(|(k, _)| k == &key) {
        return Some(href.as_str());
    }
    if key.chars().count() >= 3 {
        let mut best: Option<&'a str> = None;
        for (k, href) in targets {
            if k.starts_with(&key) || (k.chars().count() >= 3 && key.starts_with(k.as_str())) {
                if best.is_some() {
                    return None; // ambiguous
                }
                best = Some(href.as_str());
            }
        }
        return best;
    }
    None
}

pub fn export_markdown(destination: &Path, title: &str, pages: &[Page]) -> Result<(), String> {
    let meta = BookMeta {
        title: title.to_owned(),
        profile: BookProfile::ClassicalPoetry,
        ..Default::default()
    };
    export_markdown_full(destination, &meta, None, pages)
}

pub fn export_markdown_full(
    destination: &Path,
    meta: &BookMeta,
    overrides: Option<&BlockOverrideMap>,
    pages: &[Page],
) -> Result<(), String> {
    let title = meta.title.as_str();
    let sections = reading::sections_with_options(pages, title, meta.profile, overrides)?;
    let footnote_owners = assign_footnote_owners(&sections);
    write_archive(destination, |archive| {
        let compressed =
            SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let mut toc = format!("# {}\n\n", markdown::escape(title));
        let mut groups=Vec::new();
        let mut assets = Assets::new();
        let mut written_assets: BTreeSet<String> = BTreeSet::new();

        let empty_fn = BTreeSet::new();
        for (index, section) in sections.iter().enumerate() {
            let filename = format!("chapters/c{index:05}.md");
            let owned_fn = footnote_owners.get(&index).unwrap_or(&empty_fn);
            let body = section_body_opts(section, &mut assets, Some(owned_fn), false, None);
            let text = markdown::chapter(&body)?;
            let indent = "  ".repeat(section.level.saturating_sub(1) as usize);
            groups.push((nav_rank(section,index,overrides),format!(
                "{indent}- [{}]({filename})\n",
                markdown::escape(&section.title)
            )));
            add_file(archive, &filename, text.as_bytes(), compressed)?;
        }
        for asset in assets.values() {
            if written_assets.insert(asset.name.clone()) {
                add_file(archive, &asset.name, &asset.bytes, compressed)?;
            }
        }
        groups.sort_by_key(|g|g.0);
        for (_,entry) in groups {toc.push_str(&entry);}
        add_file(archive, "index.md", toc.as_bytes(), compressed)
    })
}

/// Renders a single page in EPUB reader format using live unsaved editor text so the
/// proofreading workbench can display real-time reader preview (with inline local images).
pub fn compile_single_page_preview(
    meta: &BookMeta,
    custom_css: &str,
    overrides: Option<&BlockOverrideMap>,
    page: Page,
) -> Result<CompiledPreview, String> {
    let pages = [page];
    let sections = reading::sections_with_options(&pages, &meta.title, meta.profile, overrides)?;
    let footnote_owners = assign_footnote_owners(&sections);
    let empty_fn = BTreeSet::new();
    let mut assets = Assets::new();
    let mut combined_html = String::new();
    let mut toc = Vec::new();

    for (index, section) in sections.iter().enumerate() {
        toc.push(ChapterSummary {
            index,
            id: format!("p-sec-{index}"),
            title: section.title.clone(),
            level: section.level,
            start_page: section.blocks.first().map(|b| b.page.number),
            end_page: section.blocks.last().map(|b| b.page.number),
            block_count: section.blocks.len(),
        });
        let html = section_body_opts(
            section,
            &mut assets,
            Some(footnote_owners.get(&index).unwrap_or(&empty_fn)),
            true,
            None,
        );
        combined_html.push_str(&html);
    }

    for asset in assets.values() {
        let data_uri = format!(
            "data:{};base64,{}",
            asset.mime,
            crate::ai::base64_encode(&asset.bytes)
        );
        combined_html = combined_html.replace(&format!("../{}", asset.name), &data_uri);
    }

    Ok(CompiledPreview {
        chapter_index: 0,
        title: format!("原第 {} 页", pages[0].number),
        level: 2,
        css: book::build_css(meta, custom_css),
        body_html: combined_html,
        toc,
    })
}

/// Renders a live preview payload for the EPUB Studio WebView, including data-block-key
/// attributes for bidirectional click-to-source navigation and inline data-URI images.
pub fn compile_preview(
    meta: &BookMeta,
    custom_css: &str,
    overrides: Option<&BlockOverrideMap>,
    pages: &[Page],
    chapter_index: usize,
) -> Result<CompiledPreview, String> {
    let sections = reading::sections_with_options(pages, &meta.title, meta.profile, overrides)?;
    let footnote_owners = assign_footnote_owners(&sections);
    let toc: Vec<ChapterSummary> = sections
        .iter()
        .enumerate()
        .map(|(index, section)| ChapterSummary {
            index,
            id: format!("c{index:05}"),
            title: section.title.clone(),
            level: section.level,
            start_page: section.blocks.first().map(|b| b.page.number),
            end_page: section.blocks.last().map(|b| b.page.number),
            block_count: section.blocks.len(),
        })
        .collect();
    let idx = chapter_index.min(sections.len().saturating_sub(1));
    let section = &sections[idx];
    let mut assets = Assets::new();
    let empty_fn = BTreeSet::new();
    let chapter_targets: Vec<(String, String)> = sections
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.is_contents)
        .map(|(i, s)| (normalize_toc_key(&s.title), format!("c{i:05}.xhtml")))
        .filter(|(k, _)| k.chars().count() >= 2)
        .collect();
    let mut body_html = section_body_opts(
        section,
        &mut assets,
        Some(footnote_owners.get(&idx).unwrap_or(&empty_fn)),
        true,
        section.is_contents.then_some(chapter_targets.as_slice()),
    );
    for asset in assets.values() {
        let data_uri = format!(
            "data:{};base64,{}",
            asset.mime,
            crate::ai::base64_encode(&asset.bytes)
        );
        body_html = body_html.replace(&format!("../{}", asset.name), &data_uri);
    }
    Ok(CompiledPreview {
        chapter_index: idx,
        title: section.title.clone(),
        level: section.level,
        css: book::build_css(meta, custom_css),
        body_html,
        toc,
    })
}

/// Maps each `(page_number, footnote_index)` to the section index that actually references it
/// (falling back to the section containing `starts_page` when unreferenced).
fn assign_footnote_owners(sections: &[Section<'_>]) -> BTreeMap<usize, BTreeSet<(u32, usize)>> {
    let mut owners: BTreeMap<usize, BTreeSet<(u32, usize)>> = BTreeMap::new();
    let mut seen_pages: BTreeSet<u32> = BTreeSet::new();
    let mut page_footnotes: BTreeMap<u32, Vec<(usize, Option<String>)>> = BTreeMap::new();
    let mut page_start_section: BTreeMap<u32, usize> = BTreeMap::new();

    for (sec_idx, section) in sections.iter().enumerate() {
        for block in &section.blocks {
            let page = block.page;
            if block.starts_page {
                page_start_section.insert(page.number, sec_idx);
            }
            if seen_pages.insert(page.number) {
                let mut entries = Vec::new();
                for (i, note) in page.layout.footnotes.iter().enumerate() {
                    if !page.markdown.contains(note) {
                        let key = reading::footnote_def_key(note).map(|(k, _)| k);
                        entries.push((i, key));
                    }
                }
                if !entries.is_empty() {
                    page_footnotes.insert(page.number, entries);
                }
            }
        }
    }

    for (page_num, entries) in page_footnotes {
        let fallback_sec = page_start_section.get(&page_num).copied().unwrap_or(0);
        for (fn_idx, maybe_key) in entries {
            let mut assigned = None;
            if let Some(ref key) = maybe_key {
                let alt = key.strip_prefix("circ:").map(|n| format!("num:{n}"));
                'search: for (sec_idx, section) in sections.iter().enumerate() {
                    for block in &section.blocks {
                        if block.page.number == page_num && !block.hoisted_footnote {
                            let refs = reading::extract_inline_ref_keys(block.text);
                            if refs.contains(key) || alt.as_ref().is_some_and(|a| refs.contains(a)) {
                                assigned = Some(sec_idx);
                                break 'search;
                            }
                        }
                    }
                }
            }
            owners
                .entry(assigned.unwrap_or(fallback_sec))
                .or_default()
                .insert((page_num, fn_idx));
        }
    }
    owners
}

fn write_archive(
    destination: &Path,
    write: impl FnOnce(&mut ZipWriter<&mut fs::File>) -> Result<(), String>,
) -> Result<(), String> {
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    let mut archive = ZipWriter::new(temporary.as_file_mut());
    write(&mut archive)?;
    archive.finish().map_err(|e| e.to_string())?;
    temporary.as_file().sync_all().map_err(|e| e.to_string())?;
    temporary.persist(destination).map_err(|e| e.to_string())?;
    Ok(())
}

fn add_file<W: Write + Seek>(
    zip: &mut ZipWriter<W>,
    path: &str,
    bytes: &[u8],
    options: SimpleFileOptions,
) -> Result<(), String> {
    zip.start_file(path, options).map_err(|e| e.to_string())?;
    zip.write_all(bytes).map_err(|e| e.to_string())
}

fn xhtml(title: &str, style: &str, css: &str, inner: &str) -> String {
    let title = xml(title);
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<!DOCTYPE html>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" xml:lang="zh" lang="zh" class="{style}">
<head><meta charset="utf-8"/><title>{title}</title><link rel="stylesheet" href="{css}"/></head>
<body>{inner}</body></html>"#
    )
}

fn page_anchor(number: u32) -> String {
    format!(
        r#"<span id="p{number}" epub:type="pagebreak" role="doc-pagebreak" aria-label="原第 {number} 页"></span>"#
    )
}

#[derive(Default)]
struct NoteRegistry {
    /// Per-page footnote target IDs: `(page_number, key) -> Some(id)` (or `None` if duplicate on that page).
    page_targets: BTreeMap<(u32, String), Option<String>>,
    /// Chapter-wide unique footnote target IDs: `key -> Some(id)` (or `None` if ambiguous across pages).
    chapter_targets: BTreeMap<String, Option<String>>,
    /// First reference anchor ID assigned to each footnote target (`target_id -> ref_id`), used for backlinks.
    used_refs: BTreeMap<String, String>,
}

impl NoteRegistry {
    fn register(&mut self, page: u32, key: &str, id: &str) {
        self.page_targets
            .entry((page, key.to_owned()))
            .and_modify(|v| {
                if v.as_deref() != Some(id) {
                    *v = None;
                }
            })
            .or_insert_with(|| Some(id.to_owned()));
        self.chapter_targets
            .entry(key.to_owned())
            .and_modify(|v| {
                if v.as_deref() != Some(id) {
                    *v = None;
                }
            })
            .or_insert_with(|| Some(id.to_owned()));
    }

    fn resolve(&self, page: u32, primary_key: &str, fallback_key: Option<&str>) -> Option<String> {
        // 1. Prefer exact match on the same page (handles per-page renumbering ① ② ③ or 1 2 3!)
        if let Some(entry) = self.page_targets.get(&(page, primary_key.to_owned())) {
            return entry.clone();
        }
        if let Some(fb) = fallback_key
            && let Some(entry) = self.page_targets.get(&(page, fb.to_owned()))
        {
            return entry.clone();
        }
        // 2. Fallback to chapter-unique match (handles chapter-wide endnotes or apparatus sections)
        if let Some(Some(id)) = self.chapter_targets.get(primary_key) {
            return Some(id.clone());
        }
        if let Some(fb) = fallback_key
            && let Some(Some(id)) = self.chapter_targets.get(fb)
        {
            return Some(id.clone());
        }
        None
    }

    /// Formats an EPUB 3 standard `noteref` anchor, assigning a unique `id="fnref-..."`
    /// on the first occurrence so the footnote can link back cleanly.
    fn make_noteref_anchor(&mut self, target_id: &str, label_html: &str) -> String {
        let id_attr = if self.used_refs.contains_key(target_id) {
            String::new()
        } else {
            let ref_id = format!("fnref-{target_id}");
            self.used_refs.insert(target_id.to_owned(), ref_id.clone());
            format!(r#" id="{ref_id}""#)
        };
        format!(
            r##"<a{id_attr} href="#{target_id}" class="noteref" epub:type="noteref" role="doc-noteref">{label_html}</a>"##
        )
    }
}

fn link_plain_text_markers(text: &str, page: u32, registry: &mut NoteRegistry) -> String {
    let mut output = String::new();
    let mut start = 0;
    for (index, ch) in text.char_indices() {
        if index < start {
            continue;
        }
        if let Some(n) = reading::circled_number(ch) {
            let primary = format!("circ:{n}");
            let fallback = format!("num:{n}");
            if let Some(target_id) = registry.resolve(page, &primary, Some(&fallback)) {
                output.push_str(&xml(&text[start..index]));
                let mark = &text[index..index + ch.len_utf8()];
                output.push_str(&registry.make_noteref_anchor(&target_id, mark));
                start = index + ch.len_utf8();
            }
            continue;
        }
        if matches!(ch, '[' | '〔' | '「')
            && let Some(mark) = reading::note_marker(&text[index..])
        {
            let first = mark.chars().next().unwrap();
            let last = mark.chars().last().unwrap();
            let inner = &mark[first.len_utf8()..mark.len() - last.len_utf8()];
            let (primary, fallback) = if inner.bytes().all(|b| b.is_ascii_digit()) {
                (format!("num:{inner}"), Some(format!("circ:{inner}")))
            } else {
                (format!("cjk:{mark}"), None)
            };
            if let Some(target_id) = registry.resolve(page, &primary, fallback.as_deref()) {
                output.push_str(&xml(&text[start..index]));
                output.push_str(&registry.make_noteref_anchor(&target_id, &xml(mark)));
                start = index + mark.len();
            }
        }
    }
    output.push_str(&xml(&text[start..]));
    output
}

/// Links `<sup>N</sup>` elements inside rendered HTML against the chapter `NoteRegistry`.
fn link_html_superscripts(html: &str, page: u32, registry: &mut NoteRegistry) -> String {
    if !html.contains("<sup>") {
        return html.to_owned();
    }
    let mut out = String::with_capacity(html.len() + 64);
    let mut rest = html;
    while let Some(pos) = rest.find("<sup>") {
        out.push_str(&rest[..pos]);
        let after_open = &rest[pos + 5..];
        if let Some(close) = after_open.find("</sup>") {
            let inner = &after_open[..close];
            let trimmed = inner.trim();
            if !trimmed.contains('<') && !trimmed.is_empty() && trimmed.len() <= 12 {
                let primary = format!("num:{trimmed}");
                let fallback = format!("circ:{trimmed}");
                if let Some(target_id) = registry.resolve(page, &primary, Some(&fallback)) {
                    let anchor = registry.make_noteref_anchor(&target_id, trimmed);
                    out.push_str(&format!("<sup>{anchor}</sup>"));
                    rest = &after_open[close + 6..];
                    continue;
                }
            }
            out.push_str("<sup>");
            out.push_str(inner);
            out.push_str("</sup>");
            rest = &after_open[close + 6..];
        } else {
            out.push_str("<sup>");
            rest = after_open;
        }
    }
    out.push_str(rest);
    out
}

/// Links circled (`①`..`㊿`) and bracketed (`〔一〕`, `[1]`, `〔1〕`) note markers inside
/// HTML text nodes while skipping tags and existing `<a>...</a>` elements.
fn link_html_inline_markers(html: &str, page: u32, registry: &mut NoteRegistry) -> String {
    let mut out = String::with_capacity(html.len() + 32);
    let mut i = 0;
    let bytes = html.as_bytes();
    let mut in_anchor = false;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let Some(rel_end) = html[i..].find('>') else {
                out.push_str(&html[i..]);
                break;
            };
            let tag = &html[i..=i + rel_end];
            if tag.starts_with("<a ") || tag == "<a>" {
                in_anchor = true;
            } else if tag.starts_with("</a") {
                in_anchor = false;
            }
            out.push_str(tag);
            i += rel_end + 1;
            continue;
        }
        let next_tag = html[i..].find('<').map(|rel| i + rel).unwrap_or(html.len());
        let segment = &html[i..next_tag];
        if in_anchor {
            out.push_str(segment);
        } else {
            // Segment is already XML-escaped text; scan raw markers without double-escaping.
            let mut seg_start = 0;
            for (idx, ch) in segment.char_indices() {
                if idx < seg_start {
                    continue;
                }
                if let Some(n) = reading::circled_number(ch) {
                    let primary = format!("circ:{n}");
                    let fallback = format!("num:{n}");
                    if let Some(target_id) = registry.resolve(page, &primary, Some(&fallback)) {
                        out.push_str(&segment[seg_start..idx]);
                        let mark = &segment[idx..idx + ch.len_utf8()];
                        out.push_str(&registry.make_noteref_anchor(&target_id, mark));
                        seg_start = idx + ch.len_utf8();
                        continue;
                    }
                }
                if matches!(ch, '[' | '〔' | '「')
                    && let Some(mark) = reading::note_marker(&segment[idx..])
                {
                    let first = mark.chars().next().unwrap();
                    let last = mark.chars().last().unwrap();
                    let inner = &mark[first.len_utf8()..mark.len() - last.len_utf8()];
                    let (primary, fallback) = if inner.bytes().all(|b| b.is_ascii_digit()) {
                        (format!("num:{inner}"), Some(format!("circ:{inner}")))
                    } else {
                        (format!("cjk:{mark}"), None)
                    };
                    if let Some(target_id) = registry.resolve(page, &primary, fallback.as_deref()) {
                        out.push_str(&segment[seg_start..idx]);
                        out.push_str(&registry.make_noteref_anchor(&target_id, mark));
                        seg_start = idx + mark.len();
                    }
                }
            }
            out.push_str(&segment[seg_start..]);
        }
        i = next_tag;
    }
    out
}

fn inject_backlink(note_html: &str, ref_id: &str) -> String {
    let backlink = format!(
        r##" <a href="#{ref_id}" class="footnote-backref" role="doc-backlink" aria-label="返回正文">↩</a>"##
    );
    if let Some(pos) = note_html.rfind("</p>") {
        let mut out = String::with_capacity(note_html.len() + backlink.len());
        out.push_str(&note_html[..pos]);
        out.push_str(&backlink);
        out.push_str(&note_html[pos..]);
        out
    } else {
        format!("{note_html}{backlink}")
    }
}

fn link_toc_table_html(table_html: &str, targets: &[(String, String)]) -> String {
    let mut out = String::with_capacity(table_html.len() + 64);
    let mut rest = table_html;
    while let Some(td_pos) = rest.find("<td") {
        out.push_str(&rest[..td_pos]);
        let after_td = &rest[td_pos..];
        let Some(gt_rel) = after_td.find('>') else {
            out.push_str(after_td);
            return out;
        };
        let open_tag = &after_td[..=gt_rel];
        let inner_start = &after_td[gt_rel + 1..];
        let Some(close_rel) = inner_start.find("</td>") else {
            out.push_str(after_td);
            return out;
        };
        let cell_html = &inner_start[..close_rel];
        out.push_str(open_tag);
        if !cell_html.contains('<')
            && let Some(href) = match_toc_target(cell_html, targets)
        {
            out.push_str(&format!(r#"<a class="toc-link" href="{href}">{cell_html}</a>"#));
        } else {
            out.push_str(cell_html);
        }
        out.push_str("</td>");
        rest = &inner_start[close_rel + 5..];
    }
    out.push_str(rest);
    out
}

fn link_contents_block_html(text: &str, targets: &[(String, String)]) -> String {
    let lines: Vec<String> = text
        .lines()
        .map(|raw_line| {
            let trimmed = raw_line.trim();
            if trimmed.is_empty() {
                return String::new();
            }
            if let Some(href) = match_toc_target(trimmed, targets) {
                format!(r#"<a class="toc-link" href="{href}">{}</a>"#, xml(trimmed))
            } else {
                xml(trimmed)
            }
        })
        .filter(|s| !s.is_empty())
        .collect();
    if lines.is_empty() {
        String::new()
    } else {
        format!("<p class=\"toc-entry\">{}</p>", lines.join("<br />"))
    }
}

#[cfg(test)]
fn section_body(section: &Section<'_>, assets: &mut Assets) -> String {
    let mut owned = BTreeSet::new();
    for block in &section.blocks {
        if block.starts_page {
            for (i, note) in block.page.layout.footnotes.iter().enumerate() {
                if !block.page.markdown.contains(note) {
                    owned.insert((block.page.number, i));
                }
            }
        }
    }
    section_body_opts(section, assets, Some(&owned), false, None)
}

fn section_body_opts(
    section: &Section<'_>,
    assets: &mut Assets,
    owned_footnotes: Option<&BTreeSet<(u32, usize)>>,
    preview_attrs: bool,
    contents_targets: Option<&[(String, String)]>,
) -> String {
    let mut registry = NoteRegistry::default();
    let mut layout_footnotes: Vec<(String, String)> = Vec::new();
    let mut emitted_fn: BTreeSet<(u32, usize)> = BTreeSet::new();

    // Pass 1: Pre-register all footnote destinations (in-place apparatus notes, hoisted page
    // footnotes, and layout.footnotes) so body blocks can link to them accurately.
    for (index, block) in section.blocks.iter().enumerate() {
        if block.hoisted_footnote && !block.join && block.kind == Kind::Text {
            let id = format!("fn-p{}-b{}", block.page.number, block.block_index);
            if let Some((key, _)) = reading::footnote_def_key(block.text) {
                registry.register(block.page.number, &key, &id);
            }
        } else if block.in_notes
            && !block.hoisted_footnote
            && !block.join
            && block.kind == Kind::Text
            && let Some((key, _)) = reading::footnote_def_key(block.text)
        {
            let id = format!("note-{index}");
            registry.register(block.page.number, &key, &id);
        }
        let page = block.page;
        for (i, note) in page.layout.footnotes.iter().enumerate() {
            let key = (page.number, i);
            let allowed = owned_footnotes.is_none_or(|set| set.contains(&key));
            if allowed && !page.markdown.contains(note) && emitted_fn.insert(key) {
                let id = format!("fn-{}-{i}", page.number);
                if let Some((fn_key, _)) = reading::footnote_def_key(note) {
                    registry.register(page.number, &fn_key, &id);
                }
                layout_footnotes.push((id, format!("<p>{}</p>", xml(note))));
            }
        }
    }

    let mut content = String::new();
    let mut pending_anchor = String::new();
    let mut hoisted_footnotes: Vec<(String, String)> = Vec::new();
    let mut consumed_caption = false;
    for (index, block) in section.blocks.iter().enumerate() {
        if std::mem::take(&mut consumed_caption) {
            continue;
        }
        let page = block.page;
        let text = block.text;
        let mut anchor = std::mem::take(&mut pending_anchor);
        if block.starts_page {
            anchor.push_str(&page_anchor(page.number));
        }
        if block.kind == Kind::Ignored {
            // Defer page anchor to the next non-ignored block so cross-page paragraph joining
            // still sees `</p>` cleanly while keeping exact page-list anchor order.
            pending_anchor = anchor;
            continue;
        }
        // Hoisted page-bottom & Markdown footnotes are moved to `<section class="footnotes">`
        // at the end of the chapter so they never interrupt body paragraphs or cross-page flow.
        if block.hoisted_footnote && block.kind == Kind::Text {
            content.push_str(&anchor);
            let note_html = if let Some((label, body)) = reading::markdown_footnote_def(text) {
                let inner = markdown_html(page, body, assets);
                let inner_trim = inner.trim();
                if let Some(p_inner) = inner_trim
                    .strip_prefix("<p>")
                    .and_then(|s| s.strip_suffix("</p>"))
                {
                    format!(r#"<p><span class="fn-num">{}.</span> {p_inner}</p>"#, xml(label))
                } else {
                    format!(r#"<p><span class="fn-num">{}.</span> {inner_trim}</p>"#, xml(label))
                }
            } else {
                markdown_html(page, text, assets).trim_end().to_owned()
            };
            if block.join
                && let Some((_, prev_html)) = hoisted_footnotes.last_mut()
                && let Some(next_inner) = note_html
                    .strip_prefix("<p>")
                    .and_then(|s| s.strip_suffix("</p>"))
                && let Some(prev_prefix) = prev_html.strip_suffix("</p>")
            {
                let needs_space = prev_prefix
                    .chars()
                    .last()
                    .is_some_and(|c| c.is_ascii_alphanumeric())
                    && next_inner
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_alphanumeric());
                let sep = if needs_space { " " } else { "" };
                *prev_html = format!("{prev_prefix}{sep}{next_inner}</p>");
            } else {
                let id = format!("fn-p{}-b{}", page.number, block.block_index);
                hoisted_footnotes.push((id, note_html));
            }
            continue;
        }
        let heading = text.trim_start_matches('#').trim();
        let mut html = match &block.kind {
            Kind::Heading(level) => {
                let tag = format!("h{}", (*level).clamp(1, 3));
                let id_attr = if index > 0 {
                    format!(r#" id="h-{index}""#)
                } else {
                    String::new()
                };
                format!("<{tag}{id_attr}>{}</{tag}>", xml(heading))
            }
            Kind::PoemTitle => format!(
                "<h2>{}</h2>",
                link_plain_text_markers(heading, page.number, &mut registry)
            ),
            Kind::NoteHeading => format!(r#"<h3 class="note-heading">{}</h3>"#, xml(heading)),
            Kind::Quote => format!(
                "<blockquote>{}</blockquote>",
                markdown_html(page, text.trim_start_matches('>').trim(), assets)
            ),
            Kind::Caption => format!("<p class=\"caption\">{}</p>", xml(text)),
            Kind::Ignored => String::new(),
            Kind::Verse(lines) => {
                let mut lines = lines.iter();
                let mut verse = String::new();
                const END_OF_VERSE: &str = "</span>\n</div>";
                if block.join && content.ends_with(END_OF_VERSE) {
                    content.truncate(content.len() - END_OF_VERSE.len());
                    verse.push_str(&std::mem::take(&mut anchor));
                    if let Some(first) = lines.next() {
                        verse.push_str(&link_plain_text_markers(
                            first,
                            page.number,
                            &mut registry,
                        ));
                    }
                    verse.push_str("</span>\n");
                } else {
                    verse.push_str(r#"<div class="poem">"#);
                }
                for line in lines {
                    verse.push_str(&format!(
                        "<span class=\"verse-line\">{}</span>\n",
                        link_plain_text_markers(line, page.number, &mut registry)
                    ));
                }
                verse.push_str("</div>");
                verse
            }
            Kind::Structure if text.starts_with("<div") && text.contains("<img src=\"") => {
                let name = text
                    .split_once("<img src=\"")
                    .and_then(|(_, tail)| tail.split_once('"'))
                    .map(|(name, _)| name);
                let mut figure = String::new();
                if let Some(mapped) = name.and_then(|name| register_asset(page, assets, name)) {
                    figure.push_str(&format!("<figure><img src=\"{mapped}\" alt=\"插图\"/>"));
                    if let Some(caption) = section
                        .blocks
                        .get(index + 1)
                        .filter(|next| !next.starts_page)
                        .and_then(|next| centered_caption(next.text))
                    {
                        figure.push_str(&format!("<figcaption>{}</figcaption>", xml(caption)));
                        consumed_caption = true;
                    }
                    figure.push_str("</figure>");
                }
                figure
            }
            Kind::Structure | Kind::Text => {
                if let Some(table_html) = ocr_table_html(text) {
                    if let Some(targets) = contents_targets {
                        link_toc_table_html(&table_html, targets)
                    } else {
                        table_html
                    }
                } else if let Some(targets) = contents_targets {
                    link_contents_block_html(text, targets)
                } else if let Some(caption) = centered_caption(text) {
                    format!("<p class=\"caption\">{}</p>", xml(caption))
                } else if let Some(cleaned_latex) = clean_ocr_pseudo_latex(text) {
                    let lines_html = cleaned_latex
                        .lines()
                        .map(xml)
                        .collect::<Vec<_>>()
                        .join("<br />");
                    format!("<p>{lines_html}</p>")
                } else {
                    markdown_html(page, text, assets)
                }
            }
        };
        // Link superscripts AND circled/bracketed note markers in all non-note body blocks!
        if !block.in_notes && !matches!(block.kind, Kind::NoteHeading | Kind::PoemTitle | Kind::Verse(_)) {
            html = link_html_superscripts(&html, page.number, &mut registry);
            html = link_html_inline_markers(&html, page.number, &mut registry);
        }
        let html = html.trim_end();
        if block.join
            && let Some(next) = html
                .strip_prefix("<p>")
                .and_then(|s| s.strip_suffix("</p>"))
        {
            // The page locator belongs exactly between the two text runs.
            let closing = if content.ends_with("</p></div>") {
                "</p></div>"
            } else {
                "</p>"
            };
            if content.ends_with(closing) {
                content.truncate(content.len() - closing.len());
                // A note may continue on the next scan. Keep its return link
                // after the complete note, including any further continuations.
                let backlink = if content.ends_with("↩</a>")
                    && let Some(pos) = content.rfind(r##" <a href="#"##)
                    && content[pos..].contains(r#"class="footnote-backref""#)
                {
                    content.split_off(pos)
                } else {
                    String::new()
                };
                let needs_space = anchor.is_empty()
                    && content
                        .chars()
                        .last()
                        .is_some_and(|c| c.is_ascii_alphanumeric())
                    && next
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_alphanumeric());
                if needs_space {
                    content.push(' ');
                }
                content.push_str(&anchor);
                if preview_attrs {
                    let key = reading::block_key(page.number, block.block_index);
                    content.push_str(&format!(
                        r#"<span class="ts-joined" data-block-key="{key}" data-page="{}">{next}</span>"#,
                        page.number
                    ));
                } else {
                    content.push_str(next);
                }
                content.push_str(&backlink);
                content.push_str(closing);
                continue;
            }
        }
        content.push_str(&anchor);
        let mut rendered = if block.in_notes && block.kind == Kind::Text {
            if reading::footnote_def_key(text).is_some() {
                let id = format!("note-{index}");
                let inner_html = if let Some(ref_id) = registry.used_refs.get(&id) {
                    inject_backlink(html, ref_id)
                } else {
                    html.to_owned()
                };
                format!(
                    r#"<div class="notes" id="{id}" epub:type="footnote" role="doc-footnote">{inner_html}</div>"#
                )
            } else {
                format!(r#"<div class="notes">{html}</div>"#)
            }
        } else {
            html.to_owned()
        };
        let mut style_classes = Vec::new();
        if let Some(align) = block.align {
            style_classes.push(match align {
                reading::TextAlign::Left => "align-left",
                reading::TextAlign::Center => "align-center",
                reading::TextAlign::Right => "align-right",
            });
        }
        if block.no_indent {
            style_classes.push("no-indent");
        }
        if block.page_break_before {
            style_classes.push("page-break-before");
        }
        if !style_classes.is_empty() && !rendered.is_empty() {
            rendered = format!(
                "<div class=\"{}\">{rendered}</div>",
                style_classes.join(" ")
            );
        }
        if preview_attrs && !rendered.is_empty() {
            let key = reading::block_key(page.number, block.block_index);
            content.push_str(&format!(
                r#"<div class="ts-block" data-block-key="{key}" data-page="{}">{rendered}</div>"#,
                page.number
            ));
        } else {
            content.push_str(&rendered);
        }
    }
    if !pending_anchor.is_empty() {
        content.push_str(&pending_anchor);
    }
    if !hoisted_footnotes.is_empty() || !layout_footnotes.is_empty() {
        content.push_str(
            r#"<section class="footnotes" epub:type="footnotes" role="doc-endnotes"><h3>注释</h3>"#,
        );
        for (id, note_html) in hoisted_footnotes.into_iter().chain(layout_footnotes) {
            let with_back = if let Some(ref_id) = registry.used_refs.get(&id) {
                inject_backlink(&note_html, ref_id)
            } else {
                note_html
            };
            content.push_str(&format!(
                r#"<aside class="footnote" id="{id}" epub:type="footnote" role="doc-footnote">{with_back}</aside>"#
            ));
        }
        content.push_str("</section>");
    }
    content
}

fn centered_caption(block: &str) -> Option<&str> {
    let caption = block.strip_prefix("<div style=\"text-align: center;\">")?;
    let text = caption.strip_suffix("</div>")?;
    (!text.contains('<')).then_some(text)
}

/// Cleans PaddleOCR pseudo-LaTeX blocks (e.g. `$$ \mathrm{Patris+et~Filii} $$` or
/// `$$ \begin{array}{l} \text{ COLEHON } \end{array} $$`) that OCR mistakenly wrapped as math.
pub fn clean_ocr_pseudo_latex(block: &str) -> Option<String> {
    let trimmed = block.trim();
    if !(trimmed.starts_with("$$") && trimmed.ends_with("$$") && trimmed.len() > 4) {
        return None;
    }
    let inner = trimmed[2..trimmed.len() - 2].trim();
    let looks_like_text_wrapper = inner.contains("\\mathrm")
        || inner.contains("\\text")
        || inner.contains("\\mathbf")
        || inner.contains("\\textit")
        || inner.contains("\\begin{array}")
        || inner.contains("\\begin {array}");
    let looks_like_real_math = inner.contains("\\frac")
        || inner.contains("\\sum")
        || inner.contains("\\int")
        || inner.contains("\\sqrt")
        || inner.contains("\\lim");
    if !looks_like_text_wrapper || looks_like_real_math {
        return None;
    }

    let mut s = inner.to_owned();
    // Remove \begin{array}{...} / \begin {array} {l} and \end{array}
    for pat in ["\\begin{array}", "\\begin {array}"] {
        while let Some(pos) = s.find(pat) {
            let after = &s[pos + pat.len()..];
            let trimmed_after = after.trim_start();
            let drop_col = if trimmed_after.starts_with('{') {
                trimmed_after
                    .find('}')
                    .map(|end| (after.len() - trimmed_after.len()) + end + 1)
                    .unwrap_or(0)
            } else {
                0
            };
            s.replace_range(pos..pos + pat.len() + drop_col, "");
        }
    }
    s = s
        .replace("\\end{array}", "")
        .replace("\\end {array}", "")
        .replace("\\\\", "\n")
        .replace('~', " ");

    // Unwrap \mathrm{...}, \text{...}, \text { ... }, \mathbf{...}, \textit{...}
    for cmd in ["\\mathrm", "\\text", "\\mathbf", "\\textit", "\\operatorname"] {
        loop {
            let Some(pos) = s.find(cmd) else { break };
            let rest = &s[pos + cmd.len()..];
            let ws_len = rest.len() - rest.trim_start().len();
            let after_ws = &rest[ws_len..];
            if !after_ws.starts_with('{') {
                s.replace_range(pos..pos + cmd.len(), "");
                continue;
            }
            let mut depth = 0usize;
            let mut close_rel = None;
            for (i, ch) in after_ws.char_indices() {
                match ch {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            close_rel = Some(i);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if let Some(close) = close_rel {
                let inside = after_ws[1..close].trim().to_owned();
                s.replace_range(pos..pos + cmd.len() + ws_len + close + 1, &inside);
            } else {
                s.replace_range(pos..pos + cmd.len(), "");
            }
        }
    }

    let cleaned_lines: Vec<String> = s
        .lines()
        .map(|line| {
            // Space out '+' separators when OCR wrapped Latin/ritual lines as pseudo-LaTeX
            // so long tokens like OSURMY+DELMUSAN+ATALSLOYM wrap naturally at spaces.
            let spaced = line.replace('+', " + ");
            spaced.split_whitespace().collect::<Vec<_>>().join(" ")
        })
        .filter(|l| !l.is_empty())
        .collect();
    if cleaned_lines.is_empty() {
        None
    } else {
        Some(cleaned_lines.join("\n"))
    }
}

/// Normalizes loose HTML table tags (unquoted attributes, `<br>`, etc.) so strict XML parsing succeeds.
fn normalize_html_table(raw: &str) -> Option<String> {
    let opening = raw.strip_prefix("<table")?;
    if !opening.starts_with(|ch: char| ch == '>' || ch.is_ascii_whitespace()) {
        return None;
    }
    let (_, table_body) = opening.split_once('>')?;
    let mut input = format!("<table>{table_body}");
    // Normalize bare <br> tags to self-closing <br/> for XML parsing
    input = input.replace("<br>", "<br/>").replace("<BR>", "<br/>");

    // Quote unquoted attributes inside tags (e.g., rowspan=2 -> rowspan="2")
    let mut out = String::with_capacity(input.len() + 32);
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let start = i;
            if let Some(rel_end) = input[start..].find('>') {
                let tag = &input[start..=start + rel_end];
                out.push_str(&quote_tag_attributes(tag));
                i = start + rel_end + 1;
                continue;
            }
        }
        let ch = input[i..].chars().next()?;
        out.push(ch);
        i += ch.len_utf8();
    }
    Some(out)
}

fn quote_tag_attributes(tag: &str) -> String {
    if tag.starts_with("</") || !tag.contains('=') {
        return tag.to_owned();
    }
    let self_closing = tag.ends_with("/>");
    let inner = if self_closing {
        &tag[1..tag.len() - 2]
    } else {
        &tag[1..tag.len() - 1]
    };
    let mut parts = inner.split_whitespace();
    let Some(name) = parts.next() else {
        return tag.to_owned();
    };
    let rest = inner[name.len()..].trim();
    if rest.is_empty() {
        return tag.to_owned();
    }
    let mut result = format!("<{name}");
    let mut chars = rest.char_indices().peekable();
    while let Some((start, ch)) = chars.next() {
        if ch.is_whitespace() {
            continue;
        }
        let mut key_end = start + ch.len_utf8();
        while let Some(&(pos, c)) = chars.peek() {
            if c == '=' || c.is_whitespace() {
                break;
            }
            key_end = pos + c.len_utf8();
            chars.next();
        }
        let key = &rest[start..key_end];
        // Skip whitespace before '='
        while let Some(&(_, c)) = chars.peek() {
            if c.is_whitespace() {
                chars.next();
            } else {
                break;
            }
        }
        if chars.peek().is_some_and(|&(_, c)| c == '=') {
            chars.next();
            while let Some(&(_, c)) = chars.peek() {
                if c.is_whitespace() {
                    chars.next();
                } else {
                    break;
                }
            }
            if let Some(&(v_start, quote @ ('"' | '\''))) = chars.peek() {
                chars.next();
                let mut v_end = v_start + 1;
                for (pos, c) in chars.by_ref() {
                    v_end = pos + c.len_utf8();
                    if c == quote {
                        break;
                    }
                }
                let val = &rest[v_start..v_end];
                result.push_str(&format!(" {key}={val}"));
            } else if let Some(&(v_start, _)) = chars.peek() {
                let mut v_end = v_start;
                while let Some(&(pos, c)) = chars.peek() {
                    if c.is_whitespace() {
                        break;
                    }
                    v_end = pos + c.len_utf8();
                    chars.next();
                }
                let val = &rest[v_start..v_end];
                result.push_str(&format!(" {key}=\"{val}\""));
            }
        }
    }
    if self_closing {
        result.push_str("/>");
    } else {
        result.push('>');
    }
    result
}

fn sanitize_table_cell(node: roxmltree::Node<'_, '_>, out: &mut String) -> Option<()> {
    for child in node.children() {
        if child.is_text() {
            out.push_str(&xml(child.text().unwrap_or("")));
        } else if child.is_element() {
            match child.tag_name().name() {
                "br" => out.push_str("<br/>"),
                "sup" | "sub" | "em" | "strong" => {
                    let t = child.tag_name().name();
                    out.push_str(&format!("<{t}>"));
                    sanitize_table_cell(child, out)?;
                    out.push_str(&format!("</{t}>"));
                }
                "b" => {
                    out.push_str("<strong>");
                    sanitize_table_cell(child, out)?;
                    out.push_str("</strong>");
                }
                "i" => {
                    out.push_str("<em>");
                    sanitize_table_cell(child, out)?;
                    out.push_str("</em>");
                }
                "p" | "span" => {
                    sanitize_table_cell(child, out)?;
                    out.push_str("<br/>");
                }
                _ => return None,
            }
        }
    }
    Some(())
}

fn ocr_table_html(block: &str) -> Option<String> {
    let normalized = normalize_html_table(block)?;
    let document = roxmltree::Document::parse(&normalized).ok()?;
    let has_content = |node: &roxmltree::Node<'_, '_>| {
        node.is_element() || node.text().is_some_and(|text| !text.trim().is_empty())
    };

    let mut rows = Vec::new();
    for child in document.root_element().children().filter(has_content) {
        if child.has_tag_name("tr") {
            rows.push(child);
        } else if matches!(child.tag_name().name(), "thead" | "tbody" | "tfoot") {
            for row in child.children().filter(has_content) {
                if !row.has_tag_name("tr") {
                    return None;
                }
                rows.push(row);
            }
        } else {
            return None;
        }
    }
    if rows.is_empty() {
        return None;
    }

    let mut html = String::from("<table class=\"ocr-table\"><tbody>");
    for row in rows {
        html.push_str("<tr>");
        for cell in row.children().filter(has_content) {
            let tag = match cell.tag_name().name() {
                "td" => "td",
                "th" => "th",
                _ => return None,
            };
            html.push_str(&format!("<{tag}"));
            for attribute in ["rowspan", "colspan"] {
                if let Some(span) = cell.attribute(attribute) {
                    let span = span.parse::<std::num::NonZeroU16>().ok()?;
                    html.push_str(&format!(" {attribute}=\"{span}\""));
                }
            }
            html.push('>');
            sanitize_table_cell(cell, &mut html)?;
            html.push_str(&format!("</{tag}>"));
        }
        html.push_str("</tr>");
    }
    html.push_str("</tbody></table>");
    Some(html)
}

fn markdown_html(page: &Page, block: &str, assets: &mut Assets) -> String {
    // A numbered paragraph can continue across pages. Treat its number as text.
    let digits = block.bytes().take_while(u8::is_ascii_digit).count();
    let escaped;
    let block = if digits > 0 && block[digits..].starts_with(". ") && !block.contains('\n') {
        escaped = format!("{}\\{}", &block[..digits], &block[digits..]);
        &escaped
    } else {
        block
    };
    let raw_events: Vec<Event<'_>> = Parser::new_ext(block, Options::ENABLE_TABLES).collect();
    let mut emitted_image = false;
    let mut events: Vec<Event<'_>> = Vec::with_capacity(raw_events.len());
    let mut idx = 0usize;
    while idx < raw_events.len() {
        // Safely preserve matched inline `<sup>...</sup>` and `<sub>...</sub>` tags without
        // allowing unclosed/arbitrary HTML into strict XHTML output.
        if idx + 2 < raw_events.len()
            && let (Event::InlineHtml(open), Event::Text(inner), Event::InlineHtml(close)) =
                (&raw_events[idx], &raw_events[idx + 1], &raw_events[idx + 2])
        {
            let o = open.trim();
            let c = close.trim();
            if (o.eq_ignore_ascii_case("<sup>") && c.eq_ignore_ascii_case("</sup>"))
                || (o.eq_ignore_ascii_case("<sub>") && c.eq_ignore_ascii_case("</sub>"))
            {
                let tag = if o.eq_ignore_ascii_case("<sup>") {
                    "sup"
                } else {
                    "sub"
                };
                events.push(Event::InlineHtml(
                    format!("<{tag}>{}</{tag}>", xml(inner.trim())).into(),
                ));
                idx += 3;
                continue;
            }
        }
        let event = raw_events[idx].clone();
        idx += 1;
        match event {
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            }) => {
                let resolved = register_asset(page, assets, &dest_url);
                emitted_image = resolved.is_some();
                if let Some(url) = resolved {
                    events.push(Event::Start(Tag::Image {
                        link_type,
                        dest_url: url.into(),
                        title,
                        id,
                    }));
                }
            }
            Event::End(TagEnd::Image) => {
                if std::mem::take(&mut emitted_image) {
                    events.push(Event::End(TagEnd::Image));
                }
            }
            Event::Start(Tag::Link { .. }) | Event::End(TagEnd::Link) => {}
            Event::Html(text) | Event::InlineHtml(text) => events.push(Event::Text(text)),
            Event::Text(text) if !emitted_image => match footnote_superscripts(&text) {
                Some(html) => events.push(Event::InlineHtml(html.into())),
                None => events.push(Event::Text(text)),
            },
            Event::SoftBreak => events.push(Event::HardBreak),
            other => events.push(other),
        }
    }
    let mut content = String::new();
    html::push_html(&mut content, events.into_iter());
    content.retain(xml_char);
    content
}

fn footnote_superscripts(text: &str) -> Option<String> {
    let mut output = String::new();
    let mut start = 0;
    let bytes = text.as_bytes();
    let mut pos = 0;
    while pos < bytes.len() {
        if bytes[pos] == b'$' {
            if let Some(content) = text[pos + 1..]
                .trim_start_matches([' ', '\t'])
                .strip_prefix("^{")
            {
                let digit_count = content.bytes().take_while(u8::is_ascii_digit).count();
                if digit_count > 0 {
                    let (number, tail) = content.split_at(digit_count);
                    if let Some(rest) = tail
                        .strip_prefix('}')
                        .and_then(|tail| tail.trim_start_matches([' ', '\t']).strip_prefix('$'))
                    {
                        output.push_str(&xml(text[start..pos].trim_end_matches([' ', '\t'])));
                        output.push_str(&format!("<sup>{number}</sup>"));
                        start = text.len() - rest.len();
                        pos = start;
                        continue;
                    }
                }
            }
        } else if text[pos..].starts_with("[^") {
            let after = &text[pos + 2..];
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
                    output.push_str(&xml(&text[start..pos]));
                    output.push_str(&format!("<sup>{}</sup>", xml(label)));
                    start = pos + 2 + close + 1;
                    pos = start;
                    continue;
                }
            }
        } else if let Some(ch) = text[pos..].chars().next()
            && reading::unicode_superscript_digit(ch).is_some()
        {
            let mut end = pos;
            let mut digits = String::new();
            for c in text[pos..].chars() {
                if let Some(d) = reading::unicode_superscript_digit(c) {
                    digits.push(d);
                    end += c.len_utf8();
                } else {
                    break;
                }
            }
            if !digits.is_empty() && digits.len() <= 4 {
                output.push_str(&xml(&text[start..pos]));
                output.push_str(&format!("<sup>{digits}</sup>"));
                start = end;
                pos = end;
                continue;
            }
        }
        pos += text[pos..].chars().next().map_or(1, char::len_utf8);
    }
    if start == 0 {
        return None;
    }
    output.push_str(&xml(&text[start..]));
    Some(output)
}

pub(crate) fn valid_image(page: &Page, name: &str) -> bool {
    register_asset(page, &mut Assets::new(), name).is_some()
}

pub(crate) fn load_verified_image(path: &Path) -> Option<(String, &'static str, Vec<u8>)> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    let (mime, signature): (_, &[u8]) = match extension.as_str() {
        "png" => ("image/png", &[0x89, b'P', b'N', b'G']),
        "jpg" | "jpeg" => ("image/jpeg", &[0xff, 0xd8, 0xff]),
        "gif" => ("image/gif", b"GIF8"),
        _ => return None,
    };
    if path.metadata().ok()?.len() > 8_000_000 {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    if !bytes.starts_with(signature) {
        return None;
    }
    Some((extension, mime, bytes))
}

fn register_asset(page: &Page, assets: &mut Assets, name: &str) -> Option<String> {
    let path = Path::new(name);
    if !path
        .components()
        .all(|component| matches!(component, Component::Normal(_)))
        || path.components().count() != 2
        || !path.starts_with("imgs")
    {
        return None;
    }
    let key = (page.number, name.to_owned());
    if let Some(asset) = assets.get(&key) {
        return Some(format!("../{}", asset.name));
    }
    let full = page.assets_dir.as_ref()?.join(path);
    let (extension, mime, bytes) = load_verified_image(&full)?;
    let asset_name = format!("images/p{:05}-{}.{extension}", page.number, assets.len());
    let url = format!("../{asset_name}");
    assets.insert(
        key,
        Asset {
            name: asset_name,
            mime,
            bytes,
        },
    );
    Some(url)
}

fn xml_char(ch: char) -> bool {
    matches!(ch, '\t' | '\n' | '\r' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}')
}

fn xml(text: &str) -> String {
    text.chars()
        .filter(|&ch| xml_char(ch))
        .fold(String::new(), |mut escaped, ch| {
            match ch {
                '&' => escaped.push_str("&amp;"),
                '<' => escaped.push_str("&lt;"),
                '>' => escaped.push_str("&gt;"),
                '"' => escaped.push_str("&quot;"),
                _ => escaped.push(ch),
            }
            escaped
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(pages: &[Page]) -> String {
        reading::sections(pages, "测试")
            .unwrap()
            .iter()
            .map(|s| section_body(s, &mut Assets::new()))
            .collect()
    }

    fn sample(number: u32, text: &str) -> Page {
        Page {
            number,
            markdown: text.into(),
            boundary: Default::default(),
            layout: Default::default(),
            assets_dir: None,
        }
    }

    #[test]
    fn flows_across_source_pages_with_overrides_and_preserves_gaps() {
        use reading::Boundary;
        let mut pages = [
            sample(99, "军队所需要的武器与粮草"),
            sample(100, "都是通过舰船运过来的。"),
        ];
        let expected = format!(
            "<p>军队所需要的武器与粮草{}都是通过舰船运过来的。</p>",
            page_anchor(100)
        );
        assert!(render(&pages).contains(&expected));
        pages[1].boundary = Boundary::Separate;
        assert!(!render(&pages).contains(&expected));
        pages[0].markdown.push('。');
        pages[1].boundary = Boundary::Join;
        assert!(render(&pages).contains(&format!("。{}都是", page_anchor(100))));
        pages[1].number = 102;
        assert_eq!(reading::sections(&pages, "测试").unwrap().len(), 2);
        assert!(render(&pages).contains(&format!("</p>{}<p>", page_anchor(102))));
    }

    #[test]
    fn forced_join_works_when_next_page_starts_with_superscript_note() {
        use reading::Boundary;
        let mut pages = [
            sample(10, "皇帝亲自率军渡过海峡"),
            sample(11, "$^{12}$并迅速占领了沿岸要塞。"),
        ];
        pages[1].boundary = Boundary::Join;
        let body = render(&pages);
        assert!(
            body.contains(&format!("海峡{}<sup>12</sup>并迅速", page_anchor(11))),
            "{body}"
        );
    }

    #[test]
    fn historical_prose_with_parenthesized_numerals_is_not_trapped_in_notes() {
        let pages = [sample(
            1,
            "## 第一章\n\n（一）战争起因与外交背景。\n\n皇帝在次年春天集结重兵于色雷斯。",
        )];
        let sections =
            reading::sections_with_options(&pages, "史书", BookProfile::Historical, None).unwrap();
        assert_eq!(sections.len(), 1);
        assert!(
            sections[0].blocks.iter().all(|b| !b.in_notes),
            "prose paragraphs must not enter note mode on （一）"
        );
    }

    #[test]
    fn single_circled_note_does_not_trap_following_prose_paragraphs() {
        let pages = [sample(
            1,
            "## 第一章\n\n① 译注：此处指君士坦丁堡。\n\n次年春天，皇帝率军出征。",
        )];
        let sections =
            reading::sections_with_options(&pages, "史书", BookProfile::Historical, None).unwrap();
        assert!(sections[0].blocks[1].in_notes);
        assert!(!sections[0].blocks[2].in_notes);
    }

    #[test]
    fn continued_note_backlink_follows_the_last_fragment() {
        let pages = [
            sample(45, "詩句①。\n\n集注\n\n①玉谿反其意而"),
            sample(46, "擬之，故曰無愁果有愁曲。"),
        ];
        let body = render(&pages);
        assert!(body.contains(&format!("其意而{}擬之", page_anchor(46))), "{body}");
        assert!(body.find("有愁曲。").unwrap() < body.find("footnote-backref").unwrap());
        assert_eq!(body.matches("footnote-backref").count(), 1);
    }

    #[test]
    fn continues_a_note_but_preserves_new_numbers_and_headings() {
        let pages = [
            sample(45, "集注\n\n①玉谿反其意而"),
            sample(46, "擬之，故曰無愁果有愁曲。\n\n⑧另有一條注文"),
            sample(47, "⑨【朱注】史記"),
            sample(48, "## 第九章\n\n章首"),
        ];
        let body = render(&pages);
        assert!(body.contains(&format!("其意而{}擬之", page_anchor(46))));
        assert!(body.contains(&format!("注文</p></div>{}", page_anchor(47))));
        assert!(body.contains(&format!("史記</p></div>{}<h2>第九章", page_anchor(48))));
        assert!(
            markdown::chapter(&body)
                .unwrap()
                .contains("其意而<span id=\"p46\"></span>擬之")
        );
    }

    #[test]
    fn reassembles_a_split_line_and_links_notes_in_both_formats() {
        let pages = [
            sample(
                821,
                "江上\n\n萬里風來地，清江北望樓。雲通梁苑路①，月帶楚城秋②。刺字從漫滅③，歸途尚阻修④。前",
            ),
            sample(822, "程更煙水，吾道豈淹留⑤！集注\n\n⑤原注"),
        ];
        let body = render(&pages);
        assert_eq!(body.matches("class=\"verse-line\"").count(), 8);
        assert!(body.contains(&format!("前{}程更煙水，</span>", page_anchor(822))));
        assert!(body.contains(">⑤</a>！"));
        let md = markdown::chapter(&body).unwrap();
        assert!(md.contains("萬里風來地，  \n清江北望樓。"));
        assert!(md.contains("[⑤](#note-"));
        assert!(md.contains("### 集注"));
    }

    #[test]
    fn preserves_assets_and_footnotes_from_multiple_pages_in_one_chapter() {
        let temp = tempfile::tempdir().unwrap();
        let mut pages = [
            sample(1, "![图](imgs/1.png)\n\n本文 $^{3}$"),
            sample(2, "![图](imgs/1.png)"),
        ];
        for page in &mut pages {
            let root = temp.path().join(page.number.to_string());
            fs::create_dir_all(root.join("imgs")).unwrap();
            fs::write(
                root.join("imgs/1.png"),
                [0x89, b'P', b'N', b'G', page.number as u8],
            )
            .unwrap();
            page.assets_dir = Some(root);
        }
        pages[0].layout.footnotes.push("3 注文".to_owned());
        let mut assets = Assets::new();
        let body = section_body(&reading::sections(&pages, "测试").unwrap()[0], &mut assets);
        assert_eq!(assets.len(), 2);
        assert!(body.contains("href=\"#fn-1-0\""));
        assert!(body.contains("id=\"fn-1-0\""));
        assert_eq!(body.matches("3 注文").count(), 1);
    }

    #[test]
    fn avoids_duplicate_asset_names_when_two_chapters_share_one_page() {
        let temp = tempfile::tempdir().unwrap();
        let assets_dir = temp.path().join("p5");
        fs::create_dir_all(assets_dir.join("imgs")).unwrap();
        fs::write(assets_dir.join("imgs/a.png"), [0x89, b'P', b'N', b'G', 1]).unwrap();
        fs::write(assets_dir.join("imgs/b.png"), [0x89, b'P', b'N', b'G', 2]).unwrap();
        let page = Page {
            number: 5,
            markdown: "## 第一章\n\n![图一](imgs/a.png)\n\n## 第二章\n\n![图二](imgs/b.png)".into(),
            assets_dir: Some(assets_dir),
            boundary: Default::default(),
            layout: Default::default(),
        };
        let epub_path = temp.path().join("out.epub");
        export_epub(&epub_path, "测试", false, &[page]).unwrap();
        let mut archive = zip::ZipArchive::new(fs::File::open(&epub_path).unwrap()).unwrap();
        let image_names: Vec<_> = archive
            .file_names()
            .filter(|n| n.starts_with("EPUB/images/"))
            .map(str::to_owned)
            .collect();
        assert_eq!(image_names.len(), 2);
        assert_ne!(image_names[0], image_names[1]);
        let mut opf = String::new();
        std::io::Read::read_to_string(&mut archive.by_name("EPUB/book.opf").unwrap(), &mut opf)
            .unwrap();
        assert!(opf.contains("images/p00005-0.png"));
        assert!(opf.contains("images/p00005-1.png"));
    }

    #[test]
    fn routes_footnotes_to_the_chapter_that_references_them_on_shared_page() {
        let mut page = sample(
            10,
            "## 第一章\n\n第一章正文。\n\n## 第二章\n\n第二章正文$^{1}$。",
        );
        page.layout.footnotes.push("1 第二章脚注".into());
        let temp = tempfile::tempdir().unwrap();
        let epub_path = temp.path().join("fn.epub");
        export_epub(&epub_path, "测试", false, &[page]).unwrap();
        let mut archive = zip::ZipArchive::new(fs::File::open(&epub_path).unwrap()).unwrap();
        let mut ch1 = String::new();
        let mut ch2 = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("EPUB/chapters/c00000.xhtml").unwrap(),
            &mut ch1,
        )
        .unwrap();
        std::io::Read::read_to_string(
            &mut archive.by_name("EPUB/chapters/c00001.xhtml").unwrap(),
            &mut ch2,
        )
        .unwrap();
        assert!(!ch1.contains("第二章脚注"));
        assert!(ch2.contains("href=\"#fn-10-0\""));
        assert!(ch2.contains("id=\"fn-10-0\""));
    }

    #[test]
    fn splits_metered_verse_and_keeps_both_notes_numbering_systems() {
        let lines = reading::verse_lines(
            "東有青龍西白虎②，中含福星包世度〔二〕③。玉壺渭水笑清潭，鑿天不到牽牛處④。",
        )
        .unwrap();
        assert_eq!(lines.len(), 4);
        assert!(lines[1].contains("〔二〕③。"));
        assert!(
            reading::verse_lines("這是一個普通段落，有幾個逗號，還有太多的字，保持成段。")
                .is_none()
        );
    }

    #[test]
    fn filters_control_characters_and_keeps_corrected_text() {
        let mut page = sample(1, "正\u{c}文\n\n3 译注");
        page.layout.footnotes.push("3 译注".into());
        let body = render(&[page]);
        let md = markdown::chapter(&body).unwrap();
        assert!(md.contains("正文"));
        assert_eq!(md.matches("3 译注").count(), 1);
    }

    #[test]
    fn keeps_references_in_poems_but_not_in_navigation() {
        let pages = [sample(
            45,
            "無愁果有愁曲北齊歌〔一〕①\n\n東有青龍西白虎②，中含福星包世度〔二〕③。玉壺渭水笑清潭，鑿天不到牽牛處④。\n\n校記\n\n〔一〕異文\n\n集注\n\n①題解\n\n②注一\n\n②重號",
        )];
        let sections = reading::sections(&pages, "测试").unwrap();
        assert_eq!(sections[0].title, "無愁果有愁曲北齊歌");
        let body = render(&pages);
        assert!(body.contains(">〔一〕</a>"));
        assert!(body.contains(">①</a>"));
        assert!(!body.contains(">②</a>"));
    }

    #[test]
    fn identifies_structure_without_treating_footers_as_body() {
        let data = serde_json::json!({"parsing_res_list": [
            {"block_label":"header"},
            {"block_label":"paragraph_title"},
            {"block_label":"text"},
            {"block_label":"footnote", "block_content":"1 原注"},
            {"block_label":"footnote", "block_content":"2 已收"},
            {"block_label":"number"}
        ]});
        let layout = reading::Layout::from_result(&data, "章名\n\n正文\n\n2 已收");
        assert!(layout.starts_with_structure);
        assert!(!layout.ends_with_structure);
        assert_eq!(layout.footnotes, ["1 原注"]);
    }

    #[test]
    fn preserves_manual_line_breaks_and_embeds_no_remote_images() {
        let page = Page {
            number: 45,
            markdown: "第一行\n第二行\n\n![圖](https://example.org/secret.jpg)".into(),
            assets_dir: None,
            boundary: Default::default(),
            layout: Default::default(),
        };
        let body = render(&[page]);
        assert!(body.contains("第一行<br />\n第二行"));
        assert!(!body.contains("example.org"));
    }

    #[test]
    fn renders_ocr_note_numbers_as_superscript() {
        let page = Page {
            number: 194,
            markdown: "第二年春季 $ ^{87} $與恰坎決戰。注$^{88}$及算式 $a < b$。".into(),
            assets_dir: None,
            boundary: Default::default(),
            layout: Default::default(),
        };
        let body = render(&[page]);
        assert!(body.contains("春季<sup>87</sup>與恰坎"), "{body}");
        assert!(body.contains("注<sup>88</sup>及算式 $a &lt; b$"), "{body}");
    }

    #[test]
    fn renders_ocr_tables_with_cell_spans_tbody_unquoted_attrs_and_safe_inline() {
        let page = Page {
            number: 2114,
            markdown: "<table border=1 style='margin: auto;'><thead><tr><th colspan=2>年表</th></tr></thead><tbody><tr><td rowspan=2 style='text-align: center;'>大中十一年<br>&lt; 八五七</td><td><b>丁丑</b><sup>1</sup></td></tr><tr><td>唐宣宗</td></tr></tbody></table>".into(),
            assets_dir: None,
            boundary: Default::default(),
            layout: Default::default(),
        };
        let body = render(&[page]);
        assert!(body.contains("<th colspan=\"2\">年表</th>"), "{body}");
        assert!(
            body.contains("<td rowspan=\"2\">大中十一年<br/>&lt; 八五七</td><td><strong>丁丑</strong><sup>1</sup></td>"),
            "{body}"
        );
        assert!(body.contains("<tr><td>唐宣宗</td></tr>"));
        assert!(!body.contains("style="));
        assert!(
            ocr_table_html("<table><tr><td><script>hello</script></td></tr></table>").is_none()
        );
    }

    #[test]
    fn unwraps_paddleocr_pseudo_latex_text_blocks_cleanly() {
        let p1 = sample(
            1,
            "$$ \\mathrm{Patris+et~Filii+et~Spiritus~Sancti+Amen} $$\n\n$$ \\begin {array} {l} \\text { COLEHON } + \\text { PARON } \\end{array} $$",
        );
        let body = render(&[p1]);
        assert!(body.contains("Patris + et Filii + et Spiritus Sancti + Amen"), "{body}");
        assert!(body.contains("COLEHON + PARON"), "{body}");
        assert!(!body.contains("\\mathrm"), "{body}");
        assert!(!body.contains("\\begin"), "{body}");
    }

    #[test]
    fn builds_nested_toc_ncx_landmarks_and_links_inbook_contents() {
        let pages = [
            sample(1, "# 目 录\n\n译者序 …… 1\n第一章：查士丁尼 …… 5\n第二章 贝利撒留 …… 12"),
            sample(2, "# 译者序\n\n这里是译者序正文。"),
            sample(5, "# 第一章：查士丁尼\n\n第一章开头正文。"),
            sample(6, "## 第一节 早期经历\n\n第一节正文内容。"),
            sample(12, "# 第二章 贝利撒留\n\n第二章正文内容。"),
        ];
        let temp = tempfile::tempdir().unwrap();
        let epub_path = temp.path().join("toc.epub");
        let meta = BookMeta {
            title: "秘史".into(),
            profile: BookProfile::Historical,
            ..Default::default()
        };
        export_epub_full(&epub_path, &meta, "", None, false, &pages, None).unwrap();

        let mut archive = zip::ZipArchive::new(fs::File::open(&epub_path).unwrap()).unwrap();
        let mut nav = String::new();
        std::io::Read::read_to_string(&mut archive.by_name("EPUB/nav.xhtml").unwrap(), &mut nav)
            .unwrap();
        let mut ncx = String::new();
        std::io::Read::read_to_string(&mut archive.by_name("EPUB/toc.ncx").unwrap(), &mut ncx)
            .unwrap();
        let mut opf = String::new();
        std::io::Read::read_to_string(&mut archive.by_name("EPUB/book.opf").unwrap(), &mut opf)
            .unwrap();
        let mut toc_ch = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("EPUB/chapters/c00000.xhtml").unwrap(),
            &mut toc_ch,
        )
        .unwrap();

        // Standard EPUB 3 nested <ol> + landmarks + EPUB 2 toc.ncx
        assert!(nav.contains("epub:type=\"landmarks\""), "{nav}");
        assert!(nav.contains("第一章：查士丁尼</a><ol><li><a href=\"chapters/c00003.xhtml\">第一节 早期经历</a></li></ol>"), "{nav}");
        assert!(!nav.contains("　第一节"), "should use nested <ol>, not full-width space indent: {nav}");
        assert!(opf.contains("id=\"ncx\" href=\"toc.ncx\""));
        assert!(opf.contains("<spine toc=\"ncx\""));
        assert!(ncx.contains("<navPoint") && ncx.contains("第一章：查士丁尼"), "{ncx}");
        roxmltree::Document::parse(&ncx).unwrap();
        roxmltree::Document::parse(&nav.replacen("<!DOCTYPE html>", "", 1)).unwrap();

        // In-book OCR TOC page entries are automatically linked to chapter files
        assert!(toc_ch.contains("class=\"toc-link\" href=\"c00001.xhtml\""), "{toc_ch}");
        assert!(toc_ch.contains("class=\"toc-link\" href=\"c00002.xhtml\""), "{toc_ch}");
        assert!(toc_ch.contains("class=\"toc-link\" href=\"c00004.xhtml\""), "{toc_ch}");
    }

    #[test]
    fn hoists_page_footnotes_merges_split_paragraph_and_links_per_page_numbers() {
        let pages = [
            sample(
                10,
                "# 第一章 查士丁尼\n\n查士丁尼大帝于公元527年即位$^{1}$，他迅速展开了收复西罗马帝国失地的\n\n1 查士丁尼一世（483—565），东罗马帝国皇帝。",
            ),
            sample(
                11,
                "漫长战争，并派遣贝利撒留①远征北非。\n\n① 贝利撒留（约505—565），拜占庭名将。",
            ),
            sample(
                12,
                "同年秋天，另一支军队也出发了①。\n\n① 此处指纳尔西斯率领的部队。",
            ),
        ];
        let sections =
            reading::sections_with_options(&pages, "秘史", BookProfile::Historical, None).unwrap();
        assert_eq!(sections.len(), 1);
        let body = section_body(&sections[0], &mut Assets::new());

        // Split sentence across page 10 -> 11 merged cleanly without inline footnote interruption!
        assert!(
            body.contains(&format!("失地的{}漫长战争", page_anchor(11))),
            "{body}"
        );
        // EPUB 3 pop-up footnote semantics + bidirectional backlinks + per-page ① disambiguation
        assert!(body.contains("epub:type=\"noteref\""), "{body}");
        assert!(body.contains("epub:type=\"footnotes\""), "{body}");
        assert!(body.contains("epub:type=\"footnote\""), "{body}");
        assert!(body.contains("href=\"#fn-p10-b2\""), "{body}");
        assert!(body.contains("href=\"#fn-p11-b1\""), "{body}");
        assert!(body.contains("href=\"#fn-p12-b1\""), "{body}");
        assert!(body.contains("class=\"footnote-backref\""), "{body}");
        // Markdown export also succeeds cleanly
        let md = markdown::chapter(&body).unwrap();
        assert!(md.contains("失地的<span id=\"p11\"></span>漫长战争"), "{md}");
        assert!(md.contains("查士丁尼一世"), "{md}");
    }

    #[test]
    fn merges_same_page_broken_ocr_lines_without_merging_title_page() {
        let title_page = "上海三联人文经典书库\n\n17\n\n# SECRET HISTORY\n\n# 秘 史\n\n〔东罗马〕普罗柯比 著\n\n吴舒屏 吕丽蓉 译    陈志强 审校注释\n\n上海三联书店";
        let (title_unwrapped, title_merges) =
            reading::unwrap_broken_lines_in_markdown(title_page, BookProfile::Historical);
        assert_eq!(title_merges, 0, "title page lines must never be merged: {title_unwrapped}");

        let prose_page = "统帅的拜占庭远征军被调遣回君士坦丁堡一度引发北非土著居民\n\n\
            的叛乱，其留在北非的继任者所罗门将军也在叛乱中被杀（544\n\n\
            年），但是查士丁尼发动哥特战争的决心没有动摇。他于548年派\n\n\
            遣约翰·特罗戈利塔将军主持北非事务，恢复了那里的局势，并将\n\n\
            北非大部、科西嘉岛、撒丁岛和巴利阿略（Balearic）群岛纳入拜占廷\n\n\
            疆界。普罗柯比认为这些战争全无必要。";
        let (merged, count) =
            reading::unwrap_broken_lines_in_markdown(prose_page, BookProfile::Historical);
        assert_eq!(count, 5, "{merged}");
        assert!(merged.contains("北非土著居民的叛乱"), "{merged}");
        assert!(merged.contains("被杀（544年）"), "{merged}");
        assert!(merged.contains("纳入拜占廷疆界。"), "{merged}");

        // Also verify automatic joining in EPUB rendering even before running manual unwrap!
        let pages = [sample(20, prose_page)];
        let sections =
            reading::sections_with_options(&pages, "秘史", BookProfile::Historical, None).unwrap();
        let body = section_body(&sections[0], &mut Assets::new());
        assert_eq!(body.matches("<p>").count(), 1, "should render as 1 continuous paragraph: {body}");
        assert!(body.contains("被杀（544年）"), "{body}");
    }

    #[test]
    fn links_table_toc_preserves_english_suffix_and_unicode_superscript_notes() {
        let pages = [
            sample(
                1,
                "# 目录\n\n<table><tr><td>Appendix</td><td>10</td></tr></table>",
            ),
            sample(
                10,
                "# Appendix\n\n查士丁尼于公元527年即位¹，并主持法典编纂。\n\n1 查士丁尼法典于529年颁布。",
            ),
        ];
        let temp = tempfile::tempdir().unwrap();
        let epub_path = temp.path().join("table-toc.epub");
        let meta = BookMeta {
            title: "秘史".into(),
            profile: BookProfile::Historical,
            ..Default::default()
        };
        export_epub_full(&epub_path, &meta, "", None, false, &pages, None).unwrap();

        let mut archive = zip::ZipArchive::new(fs::File::open(&epub_path).unwrap()).unwrap();
        let mut toc_ch = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("EPUB/chapters/c00000.xhtml").unwrap(),
            &mut toc_ch,
        )
        .unwrap();
        let mut body_ch = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("EPUB/chapters/c00001.xhtml").unwrap(),
            &mut body_ch,
        )
        .unwrap();

        // HTML table TOC preserved (not escaped!) and cell linked to Appendix
        assert!(toc_ch.contains("<table class=\"ocr-table\">"), "{toc_ch}");
        assert!(
            toc_ch.contains("<td><a class=\"toc-link\" href=\"c00001.xhtml\">Appendix</a></td>"),
            "{toc_ch}"
        );
        // Unicode superscript ¹ converted and linked to hoisted footnote 1
        assert!(
            body_ch.contains("epub:type=\"noteref\" role=\"doc-noteref\">1</a></sup>"),
            "{body_ch}"
        );
        assert!(body_ch.contains("查士丁尼法典于529年颁布"), "{body_ch}");
    }

    #[test]
    fn strips_running_headers_and_page_numbers_without_breaking_cross_page_join() {
        let pages = [
            sample(1, "秘 史\n\n# 第一章 查士丁尼\n\n第一页的正文开头已经完整结束。\n\n1"),
            sample(2, "秘 史\n\n查士丁尼大帝于公元527年即位后迅速展开了收复失地的\n\n2"),
            sample(3, "秘 史\n\n漫长战争，并派遣贝利撒留远征北非与意大利。\n\n3"),
            sample(4, "秘 史\n\n第四页继续叙述战争经过。\n\n4"),
            sample(5, "秘 史\n\n第五页总结战役结果。\n\n5"),
        ];
        let sections =
            reading::sections_with_options(&pages, "秘史", BookProfile::Historical, None).unwrap();
        assert_eq!(sections.len(), 1);
        let body = section_body(&sections[0], &mut Assets::new());

        // Cross-page sentence merges seamlessly across page 2 -> 3 despite running header "秘 史" & page numbers "2"/"3"!
        assert!(
            body.contains(&format!("收复失地的{}漫长战争", page_anchor(3))),
            "{body}"
        );
        // Repeated running headers on pages 1..5 and sequential page numbers 1..5 are stripped!
        assert!(!body.contains("秘 史"), "book-title running header stripped: {body}");
        assert!(!body.contains("<p>2</p>") && !body.contains("<p>3</p>"), "{body}");
        // Page anchors p1..p5 are all preserved in strict order!
        for n in 1..=5 {
            assert!(body.contains(&format!("id=\"p{n}\"")), "missing page anchor p{n}: {body}");
        }
    }

    #[test]
    fn joins_cross_page_unnumbered_footnote_continuation() {
        let mut p10 = sample(
            10,
            "# 第一章\n\n查士丁尼于公元527年即位①，随即改革税制。\n\n① 查士丁尼一世（483—565），在位期间曾主持编纂",
        );
        p10.layout.footnote_hints.push("① 查士丁尼一世（483—565），在位期间曾主持编纂".into());
        let mut p11 = sample(
            11,
            "这一改革引发了贵族阶层的强烈反对。\n\n《国法大全》并重建圣索菲亚大教堂。",
        );
        p11.layout.footnote_hints.push("《国法大全》并重建圣索菲亚大教堂。".into());
        let pages = [p10, p11];
        let sections =
            reading::sections_with_options(&pages, "秘史", BookProfile::Historical, None).unwrap();
        let body = section_body(&sections[0], &mut Assets::new());

        // Unnumbered footnote continuation on page 11 is hoisted & joined into page 10's footnote!
        assert!(
            body.contains("主持编纂《国法大全》并重建圣索菲亚大教堂。"),
            "{body}"
        );
        assert_eq!(body.matches("class=\"footnote\"").count(), 1, "{body}");
    }

    #[test]
    fn adaptive_narrow_column_unwraps_without_merging_title_page() {
        // Narrow 16-char column edition (below default 20-char threshold)
        let narrow = "拜占庭军队在贝利撒留统领下远征\n\n\
            北非汪达尔王国这场战争于次年取得\n\n\
            胜利汪达尔王国被彻底征服这个民族\n\n\
            从此消亡查士丁尼随即把兵锋指向了\n\n\
            意大利并开始策划征服东哥特王国。";
        let (merged, count) =
            reading::unwrap_broken_lines_in_markdown(narrow, BookProfile::Historical);
        assert_eq!(count, 4, "{merged}");
        assert!(merged.contains("远征北非汪达尔王国"), "{merged}");
        assert!(merged.contains("指向了意大利"), "{merged}");
    }
}

/// An editable metadata-driven cover. The original image always takes priority.
pub fn cover_svg(meta:&BookMeta)->String{
    let chars=meta.title.chars().collect::<Vec<_>>();
    let width=(chars.len().div_ceil(5)).max(7);
    let size=(760/width).min(100);
    let mut rows=String::new();
    for (i,line) in chars.chunks(width).enumerate(){
        rows.push_str(&format!(r#"<text x="500" y="{}" font-size="{size}" font-weight="600">{}</text>"#,495+i*(size+24),xml(&line.iter().collect::<String>())));
    }
    format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1500" width="1000" height="1500">
<title>{}</title><rect width="1000" height="1500" fill="#f6f0df"/>
<rect x="50" y="50" width="900" height="1400" stroke="#1a5044" stroke-width="4" fill="none"/>
<rect x="62" y="62" width="876" height="1376" stroke="#1a5044" stroke-width="1" fill="none"/>
<g fill="#193f38" text-anchor="middle" font-family="serif">
<path d="M280 280H720 M280 290H720 M350 1190H650" stroke="#698579" fill="none" stroke-width="2"/>
<path d="M500 179l34 34-34 34-34-34z" fill="#aa4733"/>
{rows}<text x="500" y="1075" font-size="40">{}</text><text x="500" y="1310" font-size="32" letter-spacing="5">{}</text></g></svg>"##,xml(&meta.title),xml(&meta.author),xml(&meta.publisher))
}

/// Reuse EPUB content and CSS. The print process has an empty, temporary profile;
/// CSP disallows scripts and network assets, even for imported documents.
pub fn export_text_pdf(project:&crate::project::Project,destination:&Path,vertical:bool)->Result<(),String>{
    use std::process::{Command,Stdio};
    let _lock=project.lock()?;
    let meta=project.book_meta();
    let pages=project.studio_pages()?;
    let config=project.structure_config();
    let sections=reading::sections_with_options(&pages,&meta.title,meta.profile,Some(&config.block_overrides))?;
    let owners=assign_footnote_owners(&sections);
    let empty=BTreeSet::new();
    let mut assets=Assets::new();
    let css=book::build_css(&meta,&project.theme_css()).replace('<',"");
    let class=if vertical{"vertical"}else{"horizontal"};
    let mut doc=format!(r#"<!doctype html><html class="{class}" lang="zh"><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:"><title>{}</title><style>{css}
@page {{size:A5;margin:16mm 15mm 18mm}}
body{{margin:0;max-width:none;font-size:11pt;}}
section,.print-toc{{break-before:page;}}
h1,h2,h3,h4{{break-after:avoid;}}p{{orphans:2;widows:2;}}
.print-toc a{{display:block;text-decoration:none;line-height:1.9;}}
.print-cover{{width:100%;height:170mm;object-fit:contain;}}
</style></head><body>"#,xml(&meta.title));
    let cover=meta.cover.as_deref().filter(|s|Path::new(s).components().all(|c|matches!(c,Component::Normal(_)))).and_then(|s|load_verified_image(&project.root.join(s))).map(|(_,mime,b)|(mime,b)).unwrap_or_else(||("image/svg+xml",cover_svg(&meta).into_bytes()));
    doc.push_str(&format!(r#"<img class="print-cover" alt="" src="data:{};base64,{}"><div class="print-toc"><h1>目录</h1>"#,cover.0,crate::ai::base64_encode(&cover.1)));
    let mut nav:Vec<_>=sections.iter().enumerate().collect();
    nav.sort_by_key(|(i,s)|nav_rank(s,*i,Some(&config.block_overrides)));
    for (i,s) in nav{doc.push_str(&format!(r##"<a href="#ch{i}" style="padding-inline-start:{}em">{}</a>"##,s.level.saturating_sub(1),xml(&s.title)));}
    doc.push_str("</div>");
    for (i,s) in sections.iter().enumerate(){
        let body=section_body_opts(s,&mut assets,Some(owners.get(&i).unwrap_or(&empty)),false,None);
        // The EPUB uses separate XHTML files. Scope local links before flattening
        // them into one print document to avoid colliding note numbers.
        let mut body=body.replace(" id=\"",&format!(" id=\"s{i}-")).replace(" href=\"#",&format!(" href=\"#s{i}-"));
        for a in assets.values(){
            let href=format!("../{}",a.name);
            if body.contains(&href){body=body.replace(&href,&format!("data:{};base64,{}",a.mime,crate::ai::base64_encode(&a.bytes)));}
        }
        assets.clear();
        let heading=if body.contains("<h1")||body.contains("<h2")||body.contains("<h3"){String::new()}else{format!("<h2>{}</h2>",xml(&s.title))};
        doc.push_str(&format!(r#"<section id="ch{i}">{heading}{body}</section>"#));
    }
    doc.push_str("</body></html>");
    let dir=tempfile::tempdir().map_err(|e|e.to_string())?;
    let source=dir.path().join("book.html");
    let result=dir.path().join("book.pdf");
    fs::write(&source,doc).map_err(|e|e.to_string())?;
    let url=reqwest::Url::from_file_path(&source).map_err(|_|"无法定位临时排版文件")?;
    let mut browsers=vec![];
    if cfg!(target_os="macos"){browsers.extend(["/Applications/Google Chrome.app/Contents/MacOS/Google Chrome","/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge"].map(std::path::PathBuf::from));}
    if cfg!(windows){for base in ["ProgramFiles","ProgramFiles(x86)","LOCALAPPDATA"]{
        if let Some(p)=std::env::var_os(base){for exe in ["Google/Chrome/Application/chrome.exe","Microsoft/Edge/Application/msedge.exe"]{browsers.push(std::path::PathBuf::from(&p).join(exe));}}
    }}else{browsers.extend(["/usr/bin/google-chrome","/usr/bin/chromium","/usr/bin/chromium-browser","/snap/bin/chromium"].map(std::path::PathBuf::from));}
    let browser=browsers.into_iter().find(|p|p.is_file()).ok_or("文字 PDF 导出需在此电脑安装 Chrome、Edge 或 Chromium。")?;
    let mut child=Command::new(browser).args(["--headless","--disable-background-networking","--disable-extensions","--disable-sync","--no-first-run","--no-default-browser-check","--no-pdf-header-footer","--generate-pdf-document-outline","--host-resolver-rules=MAP * ~NOTFOUND"])
        .arg(format!("--user-data-dir={}",dir.path().join("profile").display())).arg(format!("--print-to-pdf={}",result.display())).arg(url.as_str())
        .stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e|e.to_string())?;
    let start=std::time::Instant::now();
    while child.try_wait().map_err(|e|e.to_string())?.is_none(){
        if start.elapsed().as_secs()>300 {let _=child.kill();let _=child.wait();return Err("生成 PDF 超时，原有文件已保留。".into());}
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let bytes=fs::read(&result).map_err(|_|"打印引擎未能生成 PDF。")?;
    if !bytes.starts_with(b"%PDF-")||!bytes.ends_with(b"%%EOF\n")&&!bytes.ends_with(b"%%EOF"){return Err("PDF 不完整。".into());}
    crate::project::write_atomic(destination,&bytes,true)
}
