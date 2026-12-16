use pdfium_render::prelude::*;
use std::path::Path;
use std::sync::OnceLock;

pub struct RenderedPage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

fn engine() -> Result<&'static Pdfium, String> {
    static ENGINE: OnceLock<Result<Pdfium, String>> = OnceLock::new();
    ENGINE
        .get_or_init(|| {
            let executable = std::env::current_exe().map_err(|error| error.to_string())?;
            let directory = executable.parent().ok_or("找不到程序目录。")?;
            let filename = Pdfium::pdfium_platform_library_name();
            let paths = [
                std::env::var_os("TELYSTA_PDFIUM_PATH").map(Into::into),
                Some(directory.join(&filename)),
                Some(directory.join("resources").join(&filename)),
                directory
                    .parent()
                    .map(|parent| parent.join("Frameworks").join(&filename)),
                directory
                    .parent()
                    .map(|parent| parent.join("Resources").join(&filename)),
                directory
                    .parent()
                    .map(|parent| parent.join("Resources").join("resources").join(&filename)),
                // Cargo test executables live one level deeper, under deps/.
                directory
                    .parent()
                    .filter(|_| directory.ends_with("deps"))
                    .map(Pdfium::pdfium_platform_library_name_at_path),
            ];
            let mut errors = Vec::new();
            for path in paths.into_iter().flatten().filter(|path| path.is_file()) {
                match Pdfium::bind_to_library(path) {
                    Ok(binding) => return Ok(Pdfium::new(binding)),
                    Err(error) => errors.push(error.to_string()),
                }
            }
            if errors.is_empty() {
                Err("缺少 PDFium 运行库。请把运行库放在应用旁边。".into())
            } else {
                Err(format!("PDFium 运行库加载失败。{}", errors.join(" / ")))
            }
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn open<'a>(pdfium: &'a Pdfium, source: &Path) -> Result<PdfDocument<'a>, String> {
    pdfium
        .load_pdf_from_file(source, None)
        .map_err(|error| format!("无法读取 PDF。{error}"))
}

pub fn page_count(source: &Path) -> Result<u32, String> {
    let count = open(engine()?, source)?.pages().len() as u32;
    if count == 0 {
        return Err("PDF 没有可处理的页面。".into());
    }
    Ok(count)
}

pub fn render_page(source: &Path, page: u32) -> Result<RenderedPage, String> {
    let doc = open(engine()?, source)?;
    render_from_doc(&doc, page, 1400, 2000)
}

fn render_from_doc(
    doc: &PdfDocument<'_>,
    page: u32,
    target_width: i32,
    max_height: i32,
) -> Result<RenderedPage, String> {
    let index = page
        .checked_sub(1)
        .and_then(|n| i32::try_from(n).ok())
        .ok_or("PDF 页码无效。")?;
    let original = doc
        .pages()
        .get(index)
        .map_err(|error| format!("无法读取原页。{error}"))?;
    let bitmap = original
        .render_with_config(
            &PdfRenderConfig::new()
                .set_target_width(target_width)
                .set_maximum_height(max_height)
                .set_format(PdfBitmapFormat::BGRA),
        )
        .map_err(|error| format!("无法渲染原页。{error}"))?;
    Ok(RenderedPage {
        width: bitmap.width() as u32,
        height: bitmap.height() as u32,
        rgba: bitmap.as_rgba_bytes(),
    })
}

/// Keeps the last-opened PDF document alive on a dedicated render thread so
/// flipping pages across a large scanned book does not re-parse the PDF file from disk.
pub struct CachedRenderer {
    current_path: Option<std::path::PathBuf>,
    current_doc: Option<PdfDocument<'static>>,
}

impl Default for CachedRenderer {
    fn default() -> Self {
        Self {
            current_path: None,
            current_doc: None,
        }
    }
}

impl CachedRenderer {
    pub fn render(&mut self, source: &Path, page: u32) -> Result<RenderedPage, String> {
        if self.current_path.as_deref() != Some(source) || self.current_doc.is_none() {
            self.current_doc = None;
            self.current_path = None;
            let doc = open(engine()?, source)?;
            self.current_doc = Some(doc);
            self.current_path = Some(source.to_path_buf());
        }
        let doc = self.current_doc.as_ref().ok_or("PDF 未加载。")?;
        render_from_doc(doc, page, 1400, 2000)
    }
}

pub fn extract_pages(source: &Path, pages: &[u32], destination: &Path) -> Result<(), String> {
    let pdfium = engine()?;
    let original = open(pdfium, source)?;
    let total = original.pages().len() as u32;
    if pages.is_empty() || pages.iter().any(|page| *page == 0 || *page > total) {
        return Err("PDF 拆分页码超出原稿范围。".into());
    }

    let mut excerpt = pdfium.create_new_pdf().map_err(|error| error.to_string())?;
    let range = pages
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    excerpt
        .pages_mut()
        .copy_pages_from_document(&original, &range, 0)
        .map_err(|error| format!("无法拆分 PDF。{error}"))?;
    if (excerpt.pages().len() as usize) != pages.len() {
        return Err("拆分后的页数与选页不符。".into());
    }

    let parent = destination.parent().ok_or("缺少拆分文件目录。")?;
    let mut temporary =
        tempfile::NamedTempFile::new_in(parent).map_err(|error| error.to_string())?;
    excerpt
        .save_to_writer(temporary.as_file_mut())
        .map_err(|error| error.to_string())?;
    temporary
        .as_file()
        .sync_all()
        .map_err(|error| error.to_string())?;
    temporary
        .persist_noclobber(destination)
        .map_err(|error| error.to_string())?;
    Ok(())
}

// Check sparse pages at low resolution. Reuse the document rather than
// reopening a potentially large file for every thumbnail.
pub fn scan_stripes(source: &Path, numbers: &[u32]) -> Result<Vec<u32>, String> {
    if numbers.is_empty() {
        return Ok(Vec::new());
    }
    let doc = open(engine()?, source)?;
    let config = PdfRenderConfig::new()
        .set_target_width(272)
        .set_maximum_height(600)
        .set_format(PdfBitmapFormat::BGRA);
    let mut marked = Vec::new();
    for &number in numbers {
        let page = doc
            .pages()
            .get((number - 1) as i32)
            .map_err(|e| e.to_string())?;
        let bitmap = page
            .render_with_config(&config)
            .map_err(|e| e.to_string())?;
        let w = bitmap.width() as usize;
        let h = bitmap.height() as usize;
        if w < 20 || h < 20 {
            continue;
        }
        let pixels = bitmap.as_rgba_bytes();
        let count = pixels
            .chunks_exact(w * 4)
            .skip(h / 12)
            .take(h - h / 12 - h / 14)
            .filter(|row| {
                let crop = &row[(w / 20) * 4..(w - w / 20) * 4];
                let dark = crop
                    .chunks_exact(4)
                    .filter(|p| p[0] < 168 && p[1] < 168 && p[2] < 168)
                    .count();
                dark * 100 > 76 * (crop.len() / 4)
            })
            .take(6)
            .count();
        if count >= 6 {
            marked.push(number);
        }
    }
    Ok(marked)
}
