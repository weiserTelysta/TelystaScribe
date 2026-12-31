use std::env;
use std::io::{self, IsTerminal, Read};
use std::path::Path;
use std::process::ExitCode;

use reqwest::header::HeaderValue;
use telysta_scribe::{ai, ocr, paddle, pdf, production, project};

const USAGE: &str = "Usage:
  telysta-scribe backup <project-directory> <destination-folder>
  telysta-scribe plugin-install <plugin.json>
  telysta-scribe plugin-check <local:id:version:model>
  telysta-scribe scan <pdf> <project-directory> <pages> <engine>
  telysta-scribe recognize <project-directory> [engine]
  telysta-scribe structure <project-directory>
  telysta-scribe [open <project-directory>]
  telysta-scribe submit <sample.pdf> <job-directory> <original-pages>
  telysta-scribe resume <job-directory>
  telysta-scribe import-job <original.pdf> <project-directory> <job-directory> <title>
  telysta-scribe export-pdf <project-directory> <destination.pdf>
  telysta-scribe export-epub <project-directory> <destination.epub> [--horizontal | --vertical]
  telysta-scribe export-markdown <project-directory> <destination.zip>
  telysta-scribe batch-export <output-directory> <finished-project> [<finished-project> ...]

Use a comma-separated original page number for each page in the sample PDF.
Pipe the AI Studio access token to stdin.";

fn main() -> ExitCode {
    if let Err(error) = run() {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn run() -> Result<(), String> {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    match arguments.as_slice() {
        [command, root, parent] if command == "backup" => println!(
            "{}",
            project::Project::open(Path::new(root))?
                .backup_book(Path::new(parent))?
                .display()
        ),
        [command, path] if command == "plugin-install" => {
            let base = project::default_data_dir()?;
            let mut reg = ocr::Registry::load(&base)?;
            reg.install(Path::new(path))?;
            reg.save(&base)?;
            for p in reg.plugins {
                for m in &p.models {
                    println!("{}", p.key(m));
                }
            }
        }
        [command, key] if command == "plugin-check" => println!(
            "{}",
            ocr::check(
                &project::default_data_dir()?,
                key.to_str().ok_or("invalid key")?
            )?
        ),
        [command, root] if command == "structure" => println!(
            "{} 章",
            project::Project::open(Path::new(root))?.build_reading_index()?
        ),
        [command, source, root, pages, key] if command == "scan" => {
            let path = Path::new(source);
            let count = pdf::page_count(path)?;
            let book = project::Project::create(
                Path::new(root),
                path,
                count,
                project::page_ranges(pages.to_str().ok_or("invalid pages")?, count)?,
                path.file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            )?;
            recognize(&book, Some(key.to_str().ok_or("invalid engine")?))?;
        }
        [command, root, keys @ ..] if command == "recognize" && keys.len() <= 1 => {
            recognize(
                &project::Project::open(Path::new(root))?,
                keys.first()
                    .map(|k| k.to_str().ok_or("invalid engine"))
                    .transpose()?,
            )?;
        }
        [] => launch_desktop(None)?,
        [command, root] if command == "open" => launch_desktop(Some(Path::new(root).to_owned()))?,
        [help] if help == "-h" || help == "--help" => {
            println!("{USAGE}");
        }
        [command, sample, job_dir, original_pages] if command == "submit" => {
            let original_pages = original_pages
                .to_str()
                .ok_or("Invalid original page map.")?;
            let original_pages = paddle::parse_page_map(original_pages)?;
            paddle::submit(
                Path::new(sample),
                Path::new(job_dir),
                original_pages,
                read_token()?,
            )?;
            println!("Submitted. Job ID and original page map saved to job.json.");
        }
        [command, source, root, job, title] if command == "import-job" => {
            let source = Path::new(source);
            let job = Path::new(job);
            let title = title.to_str().ok_or("Invalid title.")?.to_owned();
            let pages = paddle::read_job(job)?.original_pages;
            let project = project::Project::create(
                Path::new(root),
                source,
                pdf::page_count(source)?,
                pages,
                title,
            )?;
            project.import_result(job)?;
            println!("Imported {} OCR pages.", project.completed_pages());
        }
        [command, destination, roots @ ..] if command == "batch-export" && !roots.is_empty() => {
            let mut failed = 0;
            for root in roots {
                match project::Project::open(Path::new(root)).and_then(|book| {
                    production::publish(&book, Path::new(destination), production::Direction::Both)
                }) {
                    Ok(output) => println!(
                        "{} · {} 页待复核",
                        output.directory.display(),
                        output.review_pages.len()
                    ),
                    Err(error) => {
                        failed += 1;
                        eprintln!("{} · {error}", Path::new(root).display());
                    }
                }
            }
            if failed != 0 {
                return Err(format!("{failed} 本未完成。"));
            }
        }
        [command, root, path] if command == "export-pdf" => {
            telysta_scribe::epub::export_text_pdf(
                &project::Project::open(Path::new(root))?,
                Path::new(path),
                false,
            )?;
        }
        [command, root, destination] if command == "export-epub" => {
            let project = project::Project::open(Path::new(root))?;
            project.export(Path::new(destination), project.view_state().vertical)?;
        }
        [command, root, destination, flag]
            if command == "export-epub" && (flag == "--vertical" || flag == "--horizontal") =>
        {
            let project = project::Project::open(Path::new(root))?;
            project.export(Path::new(destination), flag == "--vertical")?;
        }
        [command, root, destination] if command == "export-markdown" => {
            project::Project::open(Path::new(root))?.export_markdown(Path::new(destination))?;
        }
        [command, job_dir] if command == "resume" => {
            let page_count = paddle::resume(Path::new(job_dir), read_token()?)?;
            println!("Saved {page_count} pages and the raw JSONL in result/.");
        }
        _ => return Err(USAGE.to_owned()),
    }
    Ok(())
}

#[cfg(feature = "legacy-slint")]
fn launch_desktop(root: Option<std::path::PathBuf>) -> Result<(), String> {
    telysta_scribe::desktop::run(root)
}

#[cfg(not(feature = "legacy-slint"))]
fn launch_desktop(_root: Option<std::path::PathBuf>) -> Result<(), String> {
    Err("CLI 模式请使用子命令（--help 查看），桌面端请启动 TelystaScribe Tauri 应用（或启用 legacy-slint 特性）。".into())
}

fn read_token() -> Result<HeaderValue, String> {
    const MAX_TOKEN_INPUT: u64 = 8192;
    let stdin = io::stdin();
    if stdin.is_terminal() {
        return Err("Pipe the AI Studio access token to stdin.".to_owned());
    }

    let mut input = String::new();
    stdin
        .lock()
        .take(MAX_TOKEN_INPUT + 1)
        .read_to_string(&mut input)
        .map_err(|_| "Could not read the AI Studio token from stdin.")?;
    if input.len() as u64 > MAX_TOKEN_INPUT {
        return Err("Expected one AI Studio access token on stdin.".into());
    }
    paddle::authorization(&input)
}

fn recognize(book: &project::Project, key: Option<&str>) -> Result<(), String> {
    let base = project::default_data_dir()?;
    let choice = ocr::choose(&base, book, key)?;
    if key.is_none() && ocr::pinned(book)?.is_none() && !choice.key.starts_with("local:") {
        return Err("首次网络识别需明确指定引擎".into());
    }
    ocr::run(
        book,
        &base,
        &choice,
        4,
        &std::sync::atomic::AtomicBool::new(false),
        ai::read_paddle_key,
        |p| println!("{} / {} {}", p.done, p.total, p.message),
    )?;
    Ok(())
}
