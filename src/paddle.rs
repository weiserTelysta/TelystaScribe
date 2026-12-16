use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Seek, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use reqwest::blocking::{Client, RequestBuilder, Response, multipart};
use reqwest::header::{AUTHORIZATION, HeaderValue};
use reqwest::{Url, redirect};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tempfile::{Builder, NamedTempFile};

pub const DEFAULT_JOBS_URL: &str = "https://paddleocr.aistudio-app.com/api/v2/ocr/jobs";
pub const DEFAULT_MODEL: &str = "PaddleOCR-VL-1.8";
pub const PAUSED_ERR: &str = "OCR_PAUSED_BY_USER";
const JOBS_URL: &str = DEFAULT_JOBS_URL;

#[derive(Clone, Debug)]
pub struct Endpoint {
    pub jobs_url: String,
    pub model: String,
}

impl Default for Endpoint {
    fn default() -> Self {
        Self {
            jobs_url: DEFAULT_JOBS_URL.to_owned(),
            model: DEFAULT_MODEL.to_owned(),
        }
    }
}

impl Endpoint {
    pub fn normalized(&self) -> Self {
        let jobs_url = self.jobs_url.trim().trim_end_matches('/');
        let model = self.model.trim();
        Self {
            jobs_url: if jobs_url.is_empty() {
                DEFAULT_JOBS_URL.to_owned()
            } else {
                jobs_url.to_owned()
            },
            model: if model.is_empty() {
                DEFAULT_MODEL.to_owned()
            } else {
                model.to_owned()
            },
        }
    }
}
const OPTIONS: &str =
    r#"{"useDocOrientationClassify":false,"useDocUnwarping":false,"useChartRecognition":false}"#;
const JOB_FILE: &str = "job.json";
const RESULT_DIR: &str = "result";
const RESULT_FILE: &str = "result.jsonl";
pub const MAX_SAMPLE_BYTES: u64 = 50_000_000;
const MAX_API_BYTES: u64 = 1024 * 1024;
const MAX_RESULT_BYTES: u64 = 64 * 1024 * 1024;
const MAX_PAGES: usize = 1000;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(60);
const POLL_BUDGET: Duration = Duration::from_secs(180);
const POLL_INTERVAL: Duration = Duration::from_secs(5);

type Result<T> = std::result::Result<T, String>;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    schema_version: u8,
    model: String,
    job_id: String,
    pub original_pages: Vec<u32>,
}

impl Job {
    pub fn job_id(&self) -> &str {
        &self.job_id
    }
}

#[derive(Deserialize)]
struct Envelope {
    code: Option<i64>,
    data: Option<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Submission {
    job_id: String,
}

#[derive(Deserialize)]
#[serde(tag = "state", rename_all = "lowercase")]
enum JobStatus {
    Pending,
    Running {
        #[serde(rename = "extractProgress")]
        progress: Option<ExtractProgress>,
    },
    Failed,
    Done {
        #[serde(rename = "resultUrl")]
        result_url: ResultUrl,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExtractProgress {
    extracted_pages: Option<serde_json::Value>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    Queued,
    Running(Option<u32>),
    Downloading,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BatchResults {
    extract_result: Option<Vec<Submission>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResultUrl {
    json_url: String,
}

#[derive(Deserialize)]
struct JsonlRecord {
    result: LayoutResult,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LayoutResult {
    layout_parsing_results: Vec<LayoutPage>,
}

#[derive(Deserialize)]
struct LayoutPage {
    markdown: Markdown,
    #[serde(default, rename = "prunedResult")]
    layout: serde_json::Value,
}

#[derive(Deserialize)]
struct Markdown {
    text: String,
    #[serde(default)]
    images: BTreeMap<String, String>,
}

pub fn parse_page_map(input: &str) -> Result<Vec<u32>> {
    let pages = input
        .split(',')
        .map(|value| value.trim().parse::<u32>())
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| "Enter original page numbers separated by commas.")?;
    validate_page_map(&pages)?;
    Ok(pages)
}

fn validate_page_map(pages: &[u32]) -> Result<()> {
    let distinct: HashSet<_> = pages.iter().copied().collect();
    if pages.is_empty()
        || pages.len() > MAX_PAGES
        || distinct.contains(&0)
        || distinct.len() != pages.len()
    {
        return Err(
            "The map must contain 1 to 1000 distinct positive original page numbers.".into(),
        );
    }
    Ok(())
}

pub fn submit(
    sample_path: &Path,
    job_dir: &Path,
    original_pages: Vec<u32>,
    authorization: HeaderValue,
) -> Result<()> {
    submit_grouped(sample_path, job_dir, original_pages, authorization, None)
}

pub fn authorization(token: &str) -> Result<HeaderValue> {
    let token = token.trim();
    if token.is_empty() || token.len() > 8192 || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("请输入有效的 AI Studio Access Token。".into());
    }
    let mut value =
        HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| "Token 格式无效。")?;
    value.set_sensitive(true);
    Ok(value)
}

pub fn submit_grouped(
    sample_path: &Path,
    job_dir: &Path,
    original_pages: Vec<u32>,
    authorization: HeaderValue,
    batch: Option<&str>,
) -> Result<()> {
    submit_grouped_with_endpoint(
        sample_path,
        job_dir,
        original_pages,
        Some(authorization),
        batch,
        &Endpoint::default(),
    )
}

pub fn submit_grouped_with_endpoint(
    sample_path: &Path,
    job_dir: &Path,
    original_pages: Vec<u32>,
    authorization: Option<HeaderValue>,
    batch: Option<&str>,
    endpoint: &Endpoint,
) -> Result<()> {
    let ep = endpoint.normalized();
    validate_page_map(&original_pages)?;
    let file = pdf_part(sample_path)?;
    let api = client_for_url(&ep.jobs_url, redirect::Policy::none())?;
    let mut form = multipart::Form::new()
        .text("model", ep.model.clone())
        .text("optionalPayload", OPTIONS)
        .part("file", file);
    if let Some(batch) = batch {
        form = form.text("batchId", batch.to_owned());
    }
    let mut request = api
        .post(&ep.jobs_url)
        .timeout(TRANSFER_TIMEOUT)
        .multipart(form);
    if let Some(auth) = authorization {
        request = request.header(AUTHORIZATION, auth);
    }

    fs::create_dir_all(job_dir)
        .map_err(|error| format!("Could not create job directory. {error}"))?;
    if job_dir.join(JOB_FILE).exists() {
        return Err("This directory already has a saved job. Use resume.".into());
    }
    let staged = NamedTempFile::new_in(job_dir)
        .map_err(|error| format!("Could not prepare job state. {error}"))?;
    reserve_submission(job_dir)?;

    let submission: Submission = match api_data(request, "Submit") {
        Ok(submission) => submission,
        Err(error) => {
            // These explicit rejections cannot have enqueued an OCR job.
            if [
                "HTTP 400.",
                "HTTP 401.",
                "HTTP 403.",
                "HTTP 413.",
                "HTTP 422.",
                "HTTP 429.",
                "connection not established.",
                "service error 401.",
                "service error 10010.",
                "service error 12001.",
                "service error 12002.",
            ]
            .iter()
            .any(|suffix| error.ends_with(suffix))
            {
                fs::remove_file(job_dir.join("submission-started")).map_err(|e| e.to_string())?;
                return Err(error);
            }
            return Err(format!(
                "{error} The directory records the submission attempt."
            ));
        }
    };
    persist_job_model(job_dir, staged, submission.job_id, original_pages, ep.model)
}

fn persist_job_model(
    job_dir: &Path,
    mut staged: NamedTempFile,
    id: String,
    pages: Vec<u32>,
    model: String,
) -> Result<()> {
    if !valid_job_id(&id) {
        return Err("The service returned an invalid job ID.".into());
    }
    let job = Job {
        schema_version: 1,
        model,
        job_id: id,
        original_pages: pages,
    };
    let failure = || {
        format!(
            "The service accepted job {}, but job.json could not be saved.",
            job.job_id
        )
    };
    serde_json::to_writer_pretty(&mut staged, &job).map_err(|_| failure())?;
    staged.write_all(b"\n").map_err(|_| failure())?;
    staged.as_file().sync_all().map_err(|_| failure())?;
    staged
        .persist_noclobber(job_dir.join(JOB_FILE))
        .map_err(|_| failure())?;
    Ok(())
}

pub fn recover_submission(
    job_dir: &Path,
    pages: Vec<u32>,
    batch: &str,
    authorization: HeaderValue,
) -> Result<()> {
    recover_submission_with_endpoint(
        job_dir,
        pages,
        batch,
        Some(authorization),
        &Endpoint::default(),
    )
}

pub fn recover_submission_with_endpoint(
    job_dir: &Path,
    pages: Vec<u32>,
    batch: &str,
    authorization: Option<HeaderValue>,
    endpoint: &Endpoint,
) -> Result<()> {
    let ep = endpoint.normalized();
    if !valid_job_id(batch) {
        return Err("OCR 批次编号无效。".into());
    }
    let api = client_for_url(&ep.jobs_url, redirect::Policy::none())?;
    let mut req = api.get(format!("{}/batch/{batch}", ep.jobs_url));
    if let Some(auth) = authorization {
        req = req.header(AUTHORIZATION, auth);
    }
    let listing: BatchResults = api_data(req, "Recover submission")
        .map_err(|error| format!("查询之前的 OCR 提交失败，可稍后继续原批次。{error}"))?;
    let mut matches = listing.extract_result.unwrap_or_default();
    if matches.len() != 1 {
        return Err("暂时无法确认上一笔提交，请稍后再点继续 OCR。".into());
    }
    let staged = NamedTempFile::new_in(job_dir).map_err(|error| error.to_string())?;
    persist_job_model(job_dir, staged, matches.remove(0).job_id, pages, ep.model)
}

pub fn read_job(job_dir: &Path) -> Result<Job> {
    let state = fs::read(job_dir.join(JOB_FILE))
        .map_err(|error| format!("Could not read job.json. {error}"))?;
    let job: Job = serde_json::from_slice(&state).map_err(|_| "job.json has invalid contents.")?;
    if job.schema_version != 1 || job.model.trim().is_empty() || !valid_job_id(&job.job_id) {
        return Err("job.json is incompatible or has an invalid job ID.".into());
    }
    validate_page_map(&job.original_pages)?;
    Ok(job)
}

pub fn resume(job_dir: &Path, authorization: HeaderValue) -> Result<usize> {
    finish(
        job_dir,
        Some(authorization),
        &Endpoint::default(),
        POLL_BUDGET,
        None,
        |progress| match progress {
            Progress::Queued => eprintln!("OCR job pending."),
            Progress::Running(_) => eprintln!("OCR job running."),
            Progress::Downloading => {}
        },
    )
}

pub fn resume_reporting(
    job_dir: &Path,
    authorization: HeaderValue,
    progress: impl FnMut(Progress),
) -> Result<usize> {
    finish(
        job_dir,
        Some(authorization),
        &Endpoint::default(),
        Duration::from_secs(900),
        None,
        progress,
    )
}

pub fn resume_reporting_with_endpoint(
    job_dir: &Path,
    authorization: Option<HeaderValue>,
    endpoint: &Endpoint,
    pause: Option<&AtomicBool>,
    progress: impl FnMut(Progress),
) -> Result<usize> {
    finish(
        job_dir,
        authorization,
        endpoint,
        Duration::from_secs(900),
        pause,
        progress,
    )
}

fn finish(
    job_dir: &Path,
    authorization: Option<HeaderValue>,
    endpoint: &Endpoint,
    budget: Duration,
    pause: Option<&AtomicBool>,
    mut progress: impl FnMut(Progress),
) -> Result<usize> {
    let ep = endpoint.normalized();
    let job = read_job(job_dir)?;
    let result_dir = job_dir.join(RESULT_DIR);
    if result_dir.exists() {
        let bytes = fs::read(result_dir.join(RESULT_FILE))
            .map_err(|_| "Existing result/ is incomplete.")?;
        let pages = parse_result(&bytes, job.original_pages.len())?;
        if job
            .original_pages
            .iter()
            .any(|page| !result_dir.join(page_name(*page)).is_file())
        {
            return Err("Existing result/ is missing page Markdown.".into());
        }
        return Ok(pages.len());
    }
    let api = client_for_url(&ep.jobs_url, redirect::Policy::none())?;
    let url = poll(&api, &ep.jobs_url, &job, authorization, budget, pause, &mut progress)?;
    if pause.is_some_and(|p| p.load(Ordering::Acquire)) {
        return Err(PAUSED_ERR.into());
    }
    progress(Progress::Downloading);
    let download = client_for_url(&url, redirect::Policy::limited(5))?;
    let bytes = download_file(&download, &url, MAX_RESULT_BYTES, "Result download")?;
    let pages = parse_result(&bytes, job.original_pages.len())?;
    write_result(job_dir, &bytes, &job.original_pages, &pages)?;
    Ok(pages.len())
}

fn download_file(download: &Client, url: &str, limit: u64, action: &str) -> Result<Vec<u8>> {
    let url = Url::parse(url).map_err(|_| "The service returned an invalid download URL.")?;
    let is_local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "::1"));
    if !(url.scheme() == "https" || (url.scheme() == "http" && is_local))
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("The service returned an invalid download URL.".into());
    }
    let response = send(download.get(url).timeout(TRANSFER_TIMEOUT), action)?;
    read_body(response, limit, action)
}

pub fn read_layout(job_dir: &Path, expected: usize) -> Result<Vec<RecognizedPage>> {
    let bytes =
        fs::read(job_dir.join(RESULT_DIR).join(RESULT_FILE)).map_err(|error| error.to_string())?;
    Ok(parse_layout(&bytes, expected)?
        .into_iter()
        .map(|page| RecognizedPage {
            layout: crate::reading::Layout::from_result(&page.layout, &page.markdown.text),
            text: page.markdown.text,
            images: page.markdown.images,
        })
        .collect())
}

pub struct RecognizedPage {
    pub text: String,
    pub images: BTreeMap<String, String>,
    pub layout: crate::reading::Layout,
}

pub fn download_figure(url: &str) -> Result<Vec<u8>> {
    let download = client(redirect::Policy::limited(2))?;
    download_file(&download, url, 8_000_000, "Figure download")
}

fn pdf_part(path: &Path) -> Result<multipart::Part> {
    let file_error = |error: io::Error| format!("Could not open the sample PDF. {error}");
    let mut file = File::open(path).map_err(file_error)?;
    let metadata = file.metadata().map_err(file_error)?;
    let size = metadata.len();
    if !metadata.is_file() || size > MAX_SAMPLE_BYTES {
        return Err("Use a regular sample PDF no larger than 50 MB.".into());
    }
    let mut signature = [0; 5];
    if file.read_exact(&mut signature).is_err() || &signature != b"%PDF-" {
        return Err("The sample file does not have a PDF header.".into());
    }
    file.rewind().map_err(file_error)?;
    multipart::Part::reader_with_length(BufReader::new(file), size)
        .file_name("sample.pdf")
        .mime_str("application/pdf")
        .map_err(|_| "Could not build the PDF upload.".into())
}

fn reserve_submission(job_dir: &Path) -> Result<()> {
    // Keep the reservation if the server may have accepted a POST whose reply was lost.
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(job_dir.join("submission-started"))
        .map_err(|error| match error.kind() {
            io::ErrorKind::AlreadyExists => {
                "This directory already records a submission attempt. Use resume if job.json exists.".into()
            }
            _ => format!("Could not reserve this job directory. {error}"),
        })?;
    file.sync_all()
        .map_err(|error| format!("Could not save the submission reservation. {error}"))
}

fn client_for_url(url: &str, redirects: redirect::Policy) -> Result<Client> {
    let is_local = url.starts_with("http://127.0.0.1")
        || url.starts_with("http://localhost")
        || url.starts_with("http://[::1]");
    let mut builder = Client::builder()
        .redirect(redirects)
        .referer(false)
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(10))
        .timeout(REQUEST_TIMEOUT);
    if !is_local {
        builder = builder.https_only(true);
    }
    builder
        .build()
        .map_err(|_| "Could not initialize the HTTP client.".into())
}

fn client(redirects: redirect::Policy) -> Result<Client> {
    client_for_url(JOBS_URL, redirects)
}

fn send(request: RequestBuilder, action: &str) -> Result<Response> {
    let response = request.send().map_err(|error| {
        if error.is_connect() {
            format!("{action} connection not established.")
        } else if error.is_timeout() {
            format!("{action} timed out.")
        } else {
            format!("{action} could not reach the service.")
        }
    })?;
    if !response.status().is_success() {
        let retry = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok()?.parse::<u64>().ok())
            .map(|seconds| format!("Retry-After={seconds} "))
            .unwrap_or_default();
        return Err(format!(
            "{retry}{action} returned HTTP {}.",
            response.status().as_u16()
        ));
    }
    Ok(response)
}

// Match only diagnostics generated locally by this adapter. The provider's
// response body, credentials and signed URLs never enter retry messages.
pub fn retry_delay(error: &str) -> Option<u64> {
    if ![
        "connection not established.",
        "timed out.",
        "could not reach the service.",
        "response could not be read.",
        "HTTP 408.",
        "HTTP 429.",
        "HTTP 500.",
        "HTTP 502.",
        "HTTP 503.",
        "HTTP 504.",
        "The wait limit elapsed.",
        "暂时无法确认上一笔提交",
    ]
    .iter()
    .any(|marker| error.contains(marker))
    {
        return None;
    }
    let wait = error
        .split_once("Retry-After=")
        .and_then(|(_, s)| s.split_whitespace().next()?.parse::<u64>().ok())
        .unwrap_or(0);
    // A very long server cooldown needs operator attention.
    (wait <= 900).then_some(wait)
}

fn read_body(response: Response, limit: u64, action: &str) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    response
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| format!("{action} response could not be read."))?;
    if bytes.len() as u64 > limit {
        return Err(format!("{action} response exceeded the size limit."));
    }
    Ok(bytes)
}

fn api_data<T: DeserializeOwned>(request: RequestBuilder, action: &str) -> Result<T> {
    let response = send(request, action)?;
    let bytes = read_body(response, MAX_API_BYTES, action)?;
    let invalid_response = || format!("{action} returned an invalid service response.");
    let envelope: Envelope = serde_json::from_slice(&bytes).map_err(|_| invalid_response())?;
    if let Some(code) = envelope.code.filter(|code| *code != 0) {
        return Err(format!("{action} returned service error {code}."));
    }
    serde_json::from_value(envelope.data.ok_or_else(invalid_response)?)
        .map_err(|_| invalid_response())
}

fn valid_job_id(job_id: &str) -> bool {
    !job_id.is_empty()
        && job_id.len() <= 128
        && job_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn poll(
    api: &Client,
    jobs_url: &str,
    job: &Job,
    authorization: Option<HeaderValue>,
    budget: Duration,
    pause: Option<&AtomicBool>,
    progress: &mut impl FnMut(Progress),
) -> Result<String> {
    let endpoint = format!("{}/{}", jobs_url.trim_end_matches('/'), job.job_id);
    let deadline = Instant::now() + budget;
    let mut previous_state = None;
    loop {
        if pause.is_some_and(|p| p.load(Ordering::Acquire)) {
            return Err(PAUSED_ERR.into());
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err("The wait limit elapsed. Run resume to continue the saved job.".into());
        }
        let mut req = api
            .get(&endpoint)
            .timeout(remaining.min(REQUEST_TIMEOUT));
        if let Some(ref auth) = authorization {
            req = req.header(AUTHORIZATION, auth.clone());
        }
        let status: JobStatus = api_data(req, "Status check")?;
        let state = match status {
            JobStatus::Pending => Progress::Queued,
            JobStatus::Running { progress } => {
                Progress::Running(progress.and_then(|value| value.extracted_pages).and_then(
                    |value| {
                        value
                            .as_u64()
                            .and_then(|n| u32::try_from(n).ok())
                            .or_else(|| value.as_str()?.parse().ok())
                    },
                ))
            }
            JobStatus::Done { result_url } => return Ok(result_url.json_url),
            JobStatus::Failed => {
                return Err("The service marked the saved OCR job as failed.".into());
            }
        };
        if previous_state != Some(state) {
            progress(state);
            previous_state = Some(state);
        }
        // Sleep in short 200ms slices so clicking Pause cancels immediately without waiting 5s+
        let wait_until = Instant::now() + POLL_INTERVAL.min(deadline.saturating_duration_since(Instant::now()));
        while Instant::now() < wait_until {
            if pause.is_some_and(|p| p.load(Ordering::Acquire)) {
                return Err(PAUSED_ERR.into());
            }
            thread::sleep(Duration::from_millis(200).min(wait_until.saturating_duration_since(Instant::now())));
        }
    }
}

fn parse_result(bytes: &[u8], expected: usize) -> Result<Vec<String>> {
    Ok(parse_layout(bytes, expected)?
        .into_iter()
        .map(|page| page.markdown.text)
        .collect())
}

fn parse_layout(bytes: &[u8], expected: usize) -> Result<Vec<LayoutPage>> {
    let text = std::str::from_utf8(bytes).map_err(|_| "Result JSONL is not UTF-8.")?;
    let mut pages = Vec::with_capacity(expected);
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let record: JsonlRecord = serde_json::from_str(line)
            .map_err(|_| format!("Invalid layout record on result JSONL line {}.", index + 1))?;
        pages.extend(record.result.layout_parsing_results);
    }
    if pages.len() != expected {
        return Err(format!(
            "The result has {} pages but the original page map has {expected}.",
            pages.len()
        ));
    }
    Ok(pages)
}

fn write_result(
    job_dir: &Path,
    bytes: &[u8],
    original_pages: &[u32],
    pages: &[String],
) -> Result<()> {
    let save_error = |error: io::Error| format!("Could not save the OCR result. {error}");
    let staging = Builder::new()
        .prefix(".result-")
        .tempdir_in(job_dir)
        .map_err(save_error)?;
    fs::write(staging.path().join(RESULT_FILE), bytes).map_err(save_error)?;
    for (number, page) in original_pages.iter().zip(pages) {
        fs::write(staging.path().join(page_name(*number)), page.as_bytes()).map_err(save_error)?;
    }
    fs::rename(staging.path(), job_dir.join(RESULT_DIR)).map_err(save_error)
}

fn page_name(original_page: u32) -> String {
    format!("page-{original_page:05}.md")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_sample_order_and_checks_page_numbers() {
        assert_eq!(parse_page_map("21, 3, 40002").unwrap(), [21, 3, 40002]);
        for invalid in ["", "4,0", "4,4", "1,3-4", "18,"] {
            assert!(parse_page_map(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn groups_result_lines_and_writes_original_pages() {
        let bytes = concat!(
            "{\"result\":{\"layoutParsingResults\":[{\"markdown\":{\"text\":\"繁體\"}},",
            "{\"markdown\":{\"text\":\"\"}}]}}\n",
            "\n",
            "{\"result\":{\"layoutParsingResults\":[{\"markdown\":{\"text\":\"简体\\n\"}}]}}"
        )
        .as_bytes();
        let pages = parse_result(bytes, 3).unwrap();
        assert_eq!(pages, ["繁體", "", "简体\n"]);
        let dir = tempfile::tempdir().unwrap();
        write_result(dir.path(), bytes, &[21, 3, 40002], &pages).unwrap();
        let result = dir.path().join(RESULT_DIR);
        assert_eq!(fs::read(result.join(RESULT_FILE)).unwrap(), bytes);
        assert_eq!(
            fs::read_to_string(result.join("page-00021.md")).unwrap(),
            "繁體"
        );
        assert_eq!(
            fs::read_to_string(result.join("page-00003.md")).unwrap(),
            ""
        );
        assert_eq!(
            fs::read_to_string(result.join("page-40002.md")).unwrap(),
            "简体\n"
        );
    }

    #[test]
    fn rejects_invalid_results_without_exposing_response_text() {
        let wrong_count = br#"{"result":{"layoutParsingResults":[]}}"#;
        assert!(
            parse_result(wrong_count, 1)
                .unwrap_err()
                .contains("0 pages")
        );
        let bad_line =
            br#"{"result":{"layoutParsingResults":[{"markdown":{"secret":"signed-url"}}]}}"#;
        let error = parse_result(bad_line, 1).unwrap_err();
        assert_eq!(error, "Invalid layout record on result JSONL line 1.");
        let status: JobStatus =
            serde_json::from_str(r#"{"state":"failed","errorMsg":"secret"}"#).unwrap();
        assert!(matches!(status, JobStatus::Failed));
    }

    #[test]
    fn preserves_submission_attempt_and_validates_job_ids() {
        let dir = tempfile::tempdir().unwrap();
        reserve_submission(dir.path()).unwrap();
        assert!(reserve_submission(dir.path()).is_err());
        assert!(valid_job_id("ocrjob-f4377241b695"));
        assert!(!valid_job_id("../jobs"));
        assert!(!valid_job_id("abc?value=secret"));
    }
}
