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

        // Shared book-wide asset registry prevents cross-chapter filename collisions.
        let mut assets = Assets::new();
        let mut written_assets: BTreeSet<String> = BTreeSet::new();
        let mut toc_entries: Vec<(String, String, u8)> = Vec::new();

        let empty_fn = BTreeSet::new();
        for (index, section) in sections.iter().enumerate() {
            let filename = format!("chapters/c{index:05}.xhtml");
            let owned_fn = footnote_owners.get(&index).unwrap_or(&empty_fn);
            let body = section_body_opts(section, &mut assets, Some(owned_fn), false);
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
            toc_entries.push((filename.clone(), section.title.clone(), section.level));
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

        let toc_html = build_toc_ol(&toc_entries);
        let nav_body = format!(
            r#"<nav epub:type="toc" id="toc"><h1>目录</h1>{toc_html}</nav>
<nav epub:type="page-list" id="source-pages"><h2>原 PDF 页码</h2><ol>{page_list}</ol></nav>"#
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
  <item id="css" href="book.css" media-type="text/css"/>{manifest}</manifest>
  <spine page-progression-direction="{direction}">{spine}</spine>
</package>"#
        );
        add_file(archive, "EPUB/book.opf", package.as_bytes(), compressed)
    })
}

fn build_toc_ol(entries: &[(String, String, u8)]) -> String {
    let mut out = String::from("<ol>");
    for (href, title, level) in entries {
        let indent = match level {
            3 => "　　",
            2 => "　",
            _ => "",
        };
        out.push_str(&format!(
            r#"<li><a href="{href}">{indent}{}</a></li>"#,
            xml(title)
        ));
    }
    out.push_str("</ol>");
    out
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
        let mut assets = Assets::new();
        let mut written_assets: BTreeSet<String> = BTreeSet::new();

        let empty_fn = BTreeSet::new();
        for (index, section) in sections.iter().enumerate() {
            let filename = format!("chapters/c{index:05}.md");
            let owned_fn = footnote_owners.get(&index).unwrap_or(&empty_fn);
            let body = section_body_opts(section, &mut assets, Some(owned_fn), false);
            let text = markdown::chapter(&body)?;
            let indent = "  ".repeat(section.level.saturating_sub(1) as usize);
            toc.push_str(&format!(
                "{indent}- [{}]({filename})\n",
                markdown::escape(&section.title)
            ));
            add_file(archive, &filename, text.as_bytes(), compressed)?;
        }
        for asset in assets.values() {
            if written_assets.insert(asset.name.clone()) {
                add_file(archive, &asset.name, &asset.bytes, compressed)?;
            }
        }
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
    let mut body_html = section_body_opts(
        section,
        &mut assets,
        Some(footnote_owners.get(&idx).unwrap_or(&empty_fn)),
        true,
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
                        let num = note
                            .split_whitespace()
                            .next()
                            .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
                            .map(str::to_owned);
                        entries.push((i, num));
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
        for (fn_idx, maybe_num) in entries {
            let mut assigned = None;
            if let Some(ref num) = maybe_num {
                let needle_a = format!("^{{{num}}}");
                let needle_b = format!("<sup>{num}</sup>");
                'search: for (sec_idx, section) in sections.iter().enumerate() {
                    for block in &section.blocks {
                        if block.page.number == page_num
                            && (block.text.contains(&needle_a) || block.text.contains(&needle_b))
                        {
                            assigned = Some(sec_idx);
                            break 'search;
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

fn note_links(text: &str, targets: &BTreeMap<&str, Option<usize>>) -> String {
    let mut output = String::new();
    let mut start = 0;
    for (index, _) in text.char_indices() {
        if index >= start
            && let Some(mark) = reading::note_marker(&text[index..])
            && let Some(Some(target)) = targets.get(mark)
        {
            output.push_str(&xml(&text[start..index]));
            output.push_str(&format!(r##"<a href="#note-{target}">{mark}</a>"##));
            start = index + mark.len();
        }
    }
    output.push_str(&xml(&text[start..]));
    output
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
    section_body_opts(section, assets, Some(&owned), false)
}

fn section_body_opts(
    section: &Section<'_>,
    assets: &mut Assets,
    owned_footnotes: Option<&BTreeSet<(u32, usize)>>,
    preview_attrs: bool,
) -> String {
    let mut targets = BTreeMap::new();
    let mut footnotes = String::new();
    let mut emitted_fn: BTreeSet<(u32, usize)> = BTreeSet::new();

    for (index, block) in section.blocks.iter().enumerate() {
        if block.in_notes
            && !block.join
            && block.kind == Kind::Text
            && let Some(mark) = reading::note_marker(block.text)
        {
            // A repeated number cannot identify a unique destination.
            targets
                .entry(mark)
                .and_modify(|value| *value = None)
                .or_insert(Some(index));
        }
        let page = block.page;
        for (i, note) in page.layout.footnotes.iter().enumerate() {
            let key = (page.number, i);
            let allowed = owned_footnotes.is_none_or(|set| set.contains(&key));
            if allowed && !page.markdown.contains(note) && emitted_fn.insert(key) {
                footnotes.push_str(&format!(
                    r#"<div class="notes" id="fn-{}-{i}"><p>{}</p></div>"#,
                    page.number,
                    xml(note)
                ));
            }
        }
    }

    let mut content = String::new();
    let mut consumed_caption = false;
    for (index, block) in section.blocks.iter().enumerate() {
        if std::mem::take(&mut consumed_caption) {
            continue;
        }
        let page = block.page;
        let text = block.text;
        let mut anchor = if block.starts_page {
            page_anchor(page.number)
        } else {
            String::new()
        };
        if block.kind == Kind::Ignored {
            // Preserve the page anchor so page-list order validation stays intact.
            content.push_str(&anchor);
            continue;
        }
        let heading = text.trim_start_matches('#').trim();
        let mut html = match &block.kind {
            Kind::Heading(level) => {
                let tag = format!("h{}", (*level).clamp(1, 3));
                format!("<{tag}>{}</{tag}>", xml(heading))
            }
            Kind::PoemTitle => format!("<h2>{}</h2>", note_links(heading, &targets)),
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
                        verse.push_str(&note_links(first, &targets));
                    }
                    verse.push_str("</span>\n");
                } else {
                    verse.push_str(r#"<div class="poem">"#);
                }
                for line in lines {
                    verse.push_str(&format!(
                        "<span class=\"verse-line\">{}</span>\n",
                        note_links(line, &targets)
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
                if let Some(caption) = centered_caption(text) {
                    format!("<p class=\"caption\">{}</p>", xml(caption))
                } else if let Some(cleaned_latex) = clean_ocr_pseudo_latex(text) {
                    let lines_html = cleaned_latex
                        .lines()
                        .map(xml)
                        .collect::<Vec<_>>()
                        .join("<br />");
                    format!("<p>{lines_html}</p>")
                } else {
                    ocr_table_html(text).unwrap_or_else(|| markdown_html(page, text, assets))
                }
            }
        };
        if html.contains("<sup>") {
            for (i, note) in page.layout.footnotes.iter().enumerate() {
                let Some(number) = note
                    .split_whitespace()
                    .next()
                    .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
                else {
                    continue;
                };
                let id = format!("fn-{}-{i}", page.number);
                if footnotes.contains(&format!("id=\"{id}\"")) {
                    html = html.replace(
                        &format!("<sup>{number}</sup>"),
                        &format!(r##"<sup><a href="#{id}">{number}</a></sup>"##),
                    );
                }
            }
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
                content.push_str(&anchor);
                content.push_str(next);
                content.push_str(closing);
                continue;
            }
        }
        content.push_str(&anchor);
        let mut rendered = if block.in_notes && block.kind == Kind::Text {
            let id = if reading::note_marker(text).is_some() {
                format!(" id=\"note-{index}\"")
            } else {
                String::new()
            };
            format!("<div class=\"notes\"{id}>{html}</div>")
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
    if !footnotes.is_empty() {
        content.push_str("<h3>注释</h3>");
        content.push_str(&footnotes);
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
    let mut emitted_image = false;
    let events = Parser::new_ext(block, Options::ENABLE_TABLES).filter_map(|event| match event {
        Event::Start(Tag::Image {
            link_type,
            dest_url,
            title,
            id,
        }) => {
            let resolved = register_asset(page, assets, &dest_url);
            emitted_image = resolved.is_some();
            resolved.map(|url| {
                Event::Start(Tag::Image {
                    link_type,
                    dest_url: url.into(),
                    title,
                    id,
                })
            })
        }
        Event::End(TagEnd::Image) => std::mem::take(&mut emitted_image).then_some(event),
        Event::Start(Tag::Link { .. }) | Event::End(TagEnd::Link) => None,
        Event::Html(text) | Event::InlineHtml(text) => Some(Event::Text(text)),
        Event::Text(text) if !emitted_image => Some(match footnote_superscripts(&text) {
            Some(html) => Event::InlineHtml(html.into()),
            None => Event::Text(text),
        }),
        Event::SoftBreak => Some(Event::HardBreak),
        other => Some(other),
    });
    let mut content = String::new();
    html::push_html(&mut content, events);
    content.retain(xml_char);
    content
}

fn footnote_superscripts(text: &str) -> Option<String> {
    let mut output = String::new();
    let mut start = 0;
    for (position, _) in text.match_indices('$') {
        if position < start {
            continue;
        }
        let Some(content) = text[position + 1..]
            .trim_start_matches([' ', '\t'])
            .strip_prefix("^{")
        else {
            continue;
        };
        let digit_count = content.bytes().take_while(u8::is_ascii_digit).count();
        if digit_count == 0 {
            continue;
        }
        let (number, tail) = content.split_at(digit_count);
        let Some(rest) = tail
            .strip_prefix('}')
            .and_then(|tail| tail.trim_start_matches([' ', '\t']).strip_prefix('$'))
        else {
            continue;
        };
        output.push_str(&xml(text[start..position].trim_end_matches([' ', '\t'])));
        output.push_str(&format!("<sup>{number}</sup>"));
        start = text.len() - rest.len();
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

fn load_verified_image(path: &Path) -> Option<(String, &'static str, Vec<u8>)> {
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
}
