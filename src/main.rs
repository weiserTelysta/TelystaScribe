use std::env;
use std::io::{self, IsTerminal, Read};
use std::path::Path;
use std::process::ExitCode;

use reqwest::header::HeaderValue;
use telysta_scribe::{paddle, pdf, production, project};

const USAGE: &str = "Usage:
  telysta-scribe [open <project-directory>]
  telysta-scribe submit <sample.pdf> <job-directory> <original-pages>
  telysta-scribe resume <job-directory>
  telysta-scribe import-job <original.pdf> <project-directory> <job-directory> <title>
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
        [] => launch_desktop(None)?,
        [command, root] if command == "open" => {
            launch_desktop(Some(Path::new(root).to_owned()))?
        }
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
