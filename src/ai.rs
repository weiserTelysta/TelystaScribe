//! Multi-provider AI adapter with built-in mainstream presets, task-role model routing,
//! OS keyring credential storage, and strictly grounded human-in-the-loop suggestions.
use crate::project::write_atomic;
use crate::reading::BlockRoleOverride;
use crate::review::{Request, ReviewProvider, Suggestion};
use reqwest::blocking::Client;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const CONFIG_FILE: &str = "ai-config.json";
const KEYRING_SERVICE: &str = "TelystaScribe";
const VAULT_ACCOUNT: &str = "vault-v1";
const PADDLE_ACCOUNT: &str = "PaddleOCR AI Studio";
const CUSTOM_OCR_ACCOUNT: &str = "Custom OCR API";
const MAX_RESPONSE_BYTES: u64 = 4 * 1024 * 1024;
const AI_TIMEOUT: Duration = Duration::from_secs(90);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    OpenAiCompatible,
    Anthropic,
    Gemini,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProviderPreset {
    pub id: String,
    pub name: String,
    pub protocol: Protocol,
    pub default_base_url: String,
    pub suggested_models: Vec<String>,
    pub requires_key: bool,
    pub default_env_var: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProviderConfig {
    pub id: String,
    pub name: String,
    pub preset_id: String,
    pub protocol: Protocol,
    pub base_url: String,
    #[serde(default)]
    pub default_model: String,
    #[serde(default)]
    pub api_key_env: Option<String>,
    #[serde(default = "default_true")]
    pub requires_key: bool,
    /// Non-secret metadata flag tracking whether a credential was saved in OS keyring
    /// so UI status queries never trigger macOS Keychain password prompts.
    #[serde(default)]
    pub key_saved: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoleTarget {
    pub provider_id: String,
    pub model: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RoleBindings {
    pub proofread: Option<RoleTarget>,
    pub structure: Option<RoleTarget>,
    pub vision: Option<RoleTarget>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OcrEngineKind {
    PaddleOcr,
    AiVision,
    CustomHttp,
}

impl Default for OcrEngineKind {
    fn default() -> Self {
        Self::PaddleOcr
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OcrConfig {
    #[serde(default)]
    pub engine: OcrEngineKind,
    #[serde(default = "default_paddle_url")]
    pub paddle_url: String,
    #[serde(default = "default_paddle_model")]
    pub paddle_model: String,
    #[serde(default)]
    pub vision_provider_id: Option<String>,
    #[serde(default)]
    pub vision_model: Option<String>,
    #[serde(default = "default_custom_ocr_url")]
    pub custom_url: String,
    #[serde(default = "default_custom_ocr_model")]
    pub custom_model: String,
    #[serde(default = "default_custom_auth_header")]
    pub custom_auth_header: String,
    #[serde(default)]
    pub paddle_key_saved: bool,
    #[serde(default)]
    pub custom_ocr_key_saved: bool,
}

fn default_paddle_url() -> String {
    "https://paddleocr.aistudio-app.com/api/v2/ocr/jobs".into()
}

fn default_paddle_model() -> String {
    "PaddleOCR-VL-1.8".into()
}

fn default_custom_ocr_url() -> String {
    "https://api.mistral.ai/v1/ocr".into()
}

fn default_custom_ocr_model() -> String {
    "mistral-ocr-latest".into()
}

fn default_custom_auth_header() -> String {
    "bearer".into()
}

impl Default for OcrConfig {
    fn default() -> Self {
        Self {
            engine: OcrEngineKind::PaddleOcr,
            paddle_url: default_paddle_url(),
            paddle_model: default_paddle_model(),
            vision_provider_id: None,
            vision_model: None,
            custom_url: default_custom_ocr_url(),
            custom_model: default_custom_ocr_model(),
            custom_auth_header: default_custom_auth_header(),
            paddle_key_saved: false,
            custom_ocr_key_saved: false,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AiConfig {
    #[serde(default)]
    pub providers: Vec<ProviderConfig>,
    #[serde(default)]
    pub roles: RoleBindings,
    #[serde(default)]
    pub ocr: OcrConfig,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StructureSuggestion {
    pub block_key: String,
    pub role: BlockRoleOverride,
    #[serde(default)]
    pub align: Option<crate::reading::TextAlign>,
    #[serde(default)]
    pub no_indent: bool,
    #[serde(default)]
    pub page_break_before: bool,
    #[serde(default)]
    pub split_chapter_before: bool,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProofreadOutcome {
    pub suggestions: Vec<Suggestion>,
    #[serde(default)]
    pub needs_vision: bool,
    #[serde(default)]
    pub vision_reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConnectionCheck {
    pub ok: bool,
    pub latency_ms: u64,
    pub message: String,
    pub models: Vec<String>,
}

pub fn builtin_presets() -> Vec<ProviderPreset> {
    vec![
        ProviderPreset {
            id: "openai".into(),
            name: "OpenAI".into(),
            protocol: Protocol::OpenAiCompatible,
            default_base_url: "https://api.openai.com/v1".into(),
            suggested_models: vec!["gpt-4.1-mini".into(), "gpt-4.1".into(), "gpt-4o-mini".into()],
            requires_key: true,
            default_env_var: Some("OPENAI_API_KEY".into()),
        },
        ProviderPreset {
            id: "anthropic".into(),
            name: "Anthropic Claude".into(),
            protocol: Protocol::Anthropic,
            default_base_url: "https://api.anthropic.com".into(),
            suggested_models: vec![
                "claude-sonnet-4-20250514".into(),
                "claude-3-5-haiku-latest".into(),
            ],
            requires_key: true,
            default_env_var: Some("ANTHROPIC_API_KEY".into()),
        },
        ProviderPreset {
            id: "gemini".into(),
            name: "Google Gemini".into(),
            protocol: Protocol::Gemini,
            default_base_url: "https://generativelanguage.googleapis.com".into(),
            suggested_models: vec!["gemini-2.5-flash".into(), "gemini-2.5-pro".into()],
            requires_key: true,
            default_env_var: Some("GEMINI_API_KEY".into()),
        },
        ProviderPreset {
            id: "deepseek".into(),
            name: "DeepSeek".into(),
            protocol: Protocol::OpenAiCompatible,
            default_base_url: "https://api.deepseek.com/v1".into(),
            suggested_models: vec!["deepseek-chat".into(), "deepseek-reasoner".into()],
            requires_key: true,
            default_env_var: Some("DEEPSEEK_API_KEY".into()),
        },
        ProviderPreset {
            id: "qwen".into(),
            name: "通义千问 (DashScope)".into(),
            protocol: Protocol::OpenAiCompatible,
            default_base_url: "https://dashscope.aliyuncs.com/compatible-mode/v1".into(),
            suggested_models: vec![
                "qwen-plus".into(),
                "qwen-max".into(),
                "qwen-vl-max".into(),
            ],
            requires_key: true,
            default_env_var: Some("DASHSCOPE_API_KEY".into()),
        },
        ProviderPreset {
            id: "zhipu".into(),
            name: "智谱 GLM".into(),
            protocol: Protocol::OpenAiCompatible,
            default_base_url: "https://open.bigmodel.cn/api/paas/v4".into(),
            suggested_models: vec!["glm-4-plus".into(), "glm-4v-plus".into()],
            requires_key: true,
            default_env_var: Some("ZHIPU_API_KEY".into()),
        },
        ProviderPreset {
            id: "moonshot".into(),
            name: "Moonshot (Kimi)".into(),
            protocol: Protocol::OpenAiCompatible,
            default_base_url: "https://api.moonshot.cn/v1".into(),
            suggested_models: vec!["moonshot-v1-32k".into(), "kimi-k2-0711-preview".into()],
            requires_key: true,
            default_env_var: Some("MOONSHOT_API_KEY".into()),
        },
        ProviderPreset {
            id: "siliconflow".into(),
            name: "硅基流动 SiliconFlow".into(),
            protocol: Protocol::OpenAiCompatible,
            default_base_url: "https://api.siliconflow.cn/v1".into(),
            suggested_models: vec![
                "Qwen/Qwen2.5-72B-Instruct".into(),
                "deepseek-ai/DeepSeek-V3".into(),
            ],
            requires_key: true,
            default_env_var: Some("SILICONFLOW_API_KEY".into()),
        },
        ProviderPreset {
            id: "openrouter".into(),
            name: "OpenRouter".into(),
            protocol: Protocol::OpenAiCompatible,
            default_base_url: "https://openrouter.ai/api/v1".into(),
            suggested_models: vec![
                "google/gemini-2.5-flash".into(),
                "anthropic/claude-sonnet-4".into(),
            ],
            requires_key: true,
            default_env_var: Some("OPENROUTER_API_KEY".into()),
        },
        ProviderPreset {
            id: "ollama".into(),
            name: "本地 Ollama".into(),
            protocol: Protocol::OpenAiCompatible,
            default_base_url: "http://127.0.0.1:11434/v1".into(),
            suggested_models: vec!["qwen2.5:14b".into(), "qwen2.5vl:7b".into()],
            requires_key: false,
            default_env_var: None,
        },
        ProviderPreset {
            id: "lmstudio".into(),
            name: "本地 LM Studio".into(),
            protocol: Protocol::OpenAiCompatible,
            default_base_url: "http://127.0.0.1:1234/v1".into(),
            suggested_models: vec!["local-model".into()],
            requires_key: false,
            default_env_var: None,
        },
        ProviderPreset {
            id: "custom".into(),
            name: "自定义 OpenAI 兼容".into(),
            protocol: Protocol::OpenAiCompatible,
            default_base_url: String::new(),
            suggested_models: Vec::new(),
            requires_key: false,
            default_env_var: None,
        },
    ]
}

pub fn load_config(data_dir: &Path) -> AiConfig {
    fs::read(data_dir.join(CONFIG_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn save_config(data_dir: &Path, config: &AiConfig) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(config).map_err(|e| e.to_string())?;
    write_atomic(&data_dir.join(CONFIG_FILE), &bytes, true)
}

fn keyring_entry(account: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(KEYRING_SERVICE, account)
        .map_err(|e| format!("无法访问系统凭据库。{e}"))
}

pub fn sanitize_secret(raw: &str) -> String {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_prefix("Bearer ")
        .or_else(|| trimmed.strip_prefix("bearer "))
        .unwrap_or(trimmed);
    stripped
        .chars()
        .filter(|ch| !matches!(ch, '\r' | '\n' | '\t' | '\u{200b}' | '\u{feff}'))
        .collect::<String>()
        .trim()
        .to_owned()
}

#[derive(Default)]
struct VaultState {
    vault_loaded: bool,
    secrets: HashMap<String, String>,
    legacy_checked: std::collections::HashSet<String>,
}

fn vault_state() -> &'static Mutex<VaultState> {
    static STATE: OnceLock<Mutex<VaultState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(VaultState::default()))
}

fn ensure_vault_loaded(state: &mut VaultState) {
    if state.vault_loaded {
        return;
    }
    let Ok(entry) = keyring_entry(VAULT_ACCOUNT) else {
        return;
    };
    match entry.get_password() {
        Ok(raw) => {
            state.vault_loaded = true;
            if let Ok(map) = serde_json::from_str::<HashMap<String, String>>(&raw) {
                for (k, v) in map {
                    if !v.trim().is_empty() {
                        state.secrets.insert(k, v);
                    }
                }
            }
        }
        Err(keyring::Error::NoEntry) => {
            state.vault_loaded = true;
        }
        Err(_) => {
            // Do not cache transient/cancelled Keychain access failures so explicit retries can re-prompt.
        }
    }
}

fn persist_vault(state: &VaultState) -> Result<(), String> {
    let serialized = serde_json::to_string(&state.secrets).map_err(|e| e.to_string())?;
    keyring_entry(VAULT_ACCOUNT)?
        .set_password(&serialized)
        .map_err(|e| format!("写入系统凭据库失败。{e}"))
}

fn get_vault_secret(vault_key: &str, legacy_account: Option<&str>) -> Result<Option<String>, String> {
    let mut state = vault_state().lock().unwrap();
    ensure_vault_loaded(&mut state);
    if let Some(val) = state.secrets.get(vault_key) {
        return Ok(Some(val.clone()));
    }
    // Transparent one-time fallback migration from pre-v0.3.3 per-account keyring entries
    if let Some(legacy) = legacy_account
        && !state.legacy_checked.contains(legacy)
        && let Ok(entry) = keyring_entry(legacy)
    {
        match entry.get_password() {
            Ok(secret) if !secret.trim().is_empty() => {
                state.legacy_checked.insert(legacy.to_owned());
                state.secrets.insert(vault_key.to_owned(), secret.clone());
                // Best-effort migrate into single vault-v1 entry so future runs only unlock 1 item
                let _ = persist_vault(&state);
                return Ok(Some(secret));
            }
            Ok(_) | Err(keyring::Error::NoEntry) => {
                state.legacy_checked.insert(legacy.to_owned());
            }
            Err(_) => {}
        }
    }
    Ok(None)
}

fn set_vault_secret(vault_key: &str, secret: String) -> Result<(), String> {
    let mut state = vault_state().lock().unwrap();
    ensure_vault_loaded(&mut state);
    state.secrets.insert(vault_key.to_owned(), secret);
    persist_vault(&state)
}

fn delete_vault_secret(vault_key: &str, legacy_account: Option<&str>) -> Result<(), String> {
    let mut state = vault_state().lock().unwrap();
    ensure_vault_loaded(&mut state);
    state.secrets.remove(vault_key);
    let _ = persist_vault(&state);
    if let Some(legacy) = legacy_account
        && let Ok(entry) = keyring_entry(legacy)
    {
        let _ = entry.delete_credential();
    }
    Ok(())
}

pub fn save_paddle_key(token: &str) -> Result<(), String> {
    let clean = sanitize_secret(token);
    crate::paddle::authorization(&clean)?;
    set_vault_secret("paddle", clean)
}

pub fn read_paddle_key() -> Result<String, String> {
    for env_name in ["TELYSTA_PADDLE_TOKEN", "PADDLE_OCR_TOKEN"] {
        if let Ok(val) = std::env::var(env_name)
            && !val.trim().is_empty()
        {
            return Ok(sanitize_secret(&val));
        }
    }
    match get_vault_secret("paddle", Some(PADDLE_ACCOUNT))? {
        Some(secret) => Ok(secret),
        None => Err("请在设置中保存 OCR Access Token。".into()),
    }
}

pub fn has_paddle_key_cached(config: &AiConfig) -> bool {
    if ["TELYSTA_PADDLE_TOKEN", "PADDLE_OCR_TOKEN"]
        .iter()
        .any(|k| std::env::var(k).is_ok_and(|v| !v.trim().is_empty()))
    {
        return true;
    }
    if config.ocr.paddle_key_saved {
        return true;
    }
    vault_state().lock().unwrap().secrets.contains_key("paddle")
}

pub fn save_custom_ocr_key(key: &str) -> Result<(), String> {
    let clean = sanitize_secret(key);
    if clean.is_empty() || clean.len() > 8192 || !clean.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("自定义 OCR API Key 格式无效。".into());
    }
    set_vault_secret("custom_ocr", clean)
}

pub fn read_custom_ocr_key() -> Option<String> {
    if let Ok(val) = std::env::var("TELYSTA_CUSTOM_OCR_KEY")
        && !val.trim().is_empty()
    {
        return Some(sanitize_secret(&val));
    }
    get_vault_secret("custom_ocr", Some(CUSTOM_OCR_ACCOUNT))
        .ok()
        .flatten()
}

pub fn has_custom_ocr_key_cached(config: &AiConfig) -> bool {
    if std::env::var("TELYSTA_CUSTOM_OCR_KEY").is_ok_and(|v| !v.trim().is_empty()) {
        return true;
    }
    if config.ocr.custom_ocr_key_saved {
        return true;
    }
    vault_state()
        .lock()
        .unwrap()
        .secrets
        .contains_key("custom_ocr")
}

fn provider_account(provider_id: &str) -> String {
    format!("ai-provider:{provider_id}")
}

pub fn save_provider_key(provider_id: &str, key: &str) -> Result<(), String> {
    let clean = sanitize_secret(key);
    if clean.is_empty() || clean.len() > 8192 || !clean.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("API Key 格式无效（仅允许可见 ASCII 字符，请检查是否误粘了中文或空格）。".into());
    }
    let account = provider_account(provider_id);
    set_vault_secret(&account, clean)
}

pub fn delete_provider_key(provider_id: &str) -> Result<(), String> {
    let account = provider_account(provider_id);
    delete_vault_secret(&account, Some(&account))
}

pub fn resolve_provider_key(provider: &ProviderConfig) -> Option<String> {
    // Check environment variable first (zero OS Keychain prompts!)
    if let Some(env_name) = provider.api_key_env.as_deref()
        && !env_name.trim().is_empty()
        && let Ok(val) = std::env::var(env_name.trim())
        && !val.trim().is_empty()
    {
        return Some(val);
    }
    let account = provider_account(&provider.id);
    get_vault_secret(&account, Some(&account)).ok().flatten()
}

/// Non-prompting key status check for UI rendering (NEVER triggers OS Keychain dialogs).
pub fn key_source(provider: &ProviderConfig) -> &'static str {
    if provider
        .api_key_env
        .as_deref()
        .is_some_and(|env| std::env::var(env.trim()).is_ok_and(|v| !v.trim().is_empty()))
    {
        return "env";
    }
    if provider.key_saved
        || vault_state()
            .lock()
            .unwrap()
            .secrets
            .contains_key(&provider_account(&provider.id))
    {
        return "keyring";
    }
    "none"
}

fn http_client(base_url: &str) -> Result<Client, String> {
    let is_local = base_url.starts_with("http://127.0.0.1")
        || base_url.starts_with("http://localhost")
        || base_url.starts_with("http://[::1]");
    if !base_url.starts_with("https://") && !is_local {
        return Err("远端 AI 接口必须使用 HTTPS 协议（仅本机地址允许 HTTP）。".into());
    }
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .referer(false)
        .connect_timeout(Duration::from_secs(15))
        .timeout(AI_TIMEOUT)
        .build()
        .map_err(|_| "无法初始化 HTTP 客户端。".into())
}

fn read_limited(response: reqwest::blocking::Response) -> Result<Vec<u8>, String> {
    let status = response.status();
    let mut bytes = Vec::new();
    response
        .take(MAX_RESPONSE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "无法读取 AI 服务响应。".to_owned())?;
    if bytes.len() as u64 > MAX_RESPONSE_BYTES {
        return Err("AI 服务响应超出大小限制。".into());
    }
    if !status.is_success() {
        return Err(format!("AI 服务返回 HTTP {}。", status.as_u16()));
    }
    Ok(bytes)
}

pub fn list_models(provider: &ProviderConfig) -> Result<Vec<String>, String> {
    let base = provider.base_url.trim_end_matches('/');
    let client = http_client(base)?;
    let key = resolve_provider_key(provider);
    if provider.requires_key && key.is_none() {
        return Err(format!("尚未配置 {} 的 API Key。", provider.name));
    }
    match provider.protocol {
        Protocol::OpenAiCompatible => {
            let mut req = client.get(format!("{base}/models"));
            if let Some(k) = key {
                let mut hv = HeaderValue::from_str(&format!("Bearer {k}"))
                    .map_err(|_| "API Key 包含无效字符。")?;
                hv.set_sensitive(true);
                req = req.header(AUTHORIZATION, hv);
            }
            let bytes = read_limited(req.send().map_err(|e| format!("连接失败：{e}"))?)?;
            let val: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|_| "模型列表响应格式无效。")?;
            let mut models: Vec<String> = val["data"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|item| item["id"].as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            models.sort();
            Ok(models)
        }
        Protocol::Gemini => {
            let k = key.ok_or("缺少 Gemini API Key。")?;
            let mut hv = HeaderValue::from_str(&k).map_err(|_| "API Key 包含无效字符。")?;
            hv.set_sensitive(true);
            let bytes = read_limited(
                client
                    .get(format!("{base}/v1beta/models"))
                    .header("x-goog-api-key", hv)
                    .send()
                    .map_err(|e| format!("连接失败：{e}"))?,
            )?;
            let val: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|_| "Gemini 模型列表响应无效。")?;
            let mut models: Vec<String> = val["models"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|item| {
                            item["name"]
                                .as_str()
                                .map(|s| s.trim_start_matches("models/").to_owned())
                        })
                        .collect()
                })
                .unwrap_or_default();
            models.sort();
            Ok(models)
        }
        Protocol::Anthropic => {
            // Return preset list when testing Anthropic (Anthropic supports /v1/models too).
            let k = key.ok_or("缺少 Anthropic API Key。")?;
            let mut hv = HeaderValue::from_str(&k).map_err(|_| "API Key 包含无效字符。")?;
            hv.set_sensitive(true);
            let resp = client
                .get(format!("{base}/v1/models"))
                .header("x-api-key", hv)
                .header("anthropic-version", "2023-06-01")
                .send()
                .map_err(|e| format!("连接失败：{e}"))?;
            let bytes = read_limited(resp)?;
            let val: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|_| "Anthropic 模型列表响应无效。")?;
            let mut models: Vec<String> = val["data"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|item| item["id"].as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            models.sort();
            Ok(models)
        }
    }
}

pub fn test_connection(provider: &ProviderConfig) -> ConnectionCheck {
    let start = Instant::now();
    match list_models(provider) {
        Ok(models) => ConnectionCheck {
            ok: true,
            latency_ms: start.elapsed().as_millis() as u64,
            message: format!("连接成功，获取到 {} 个模型。", models.len()),
            models,
        },
        Err(error) => ConnectionCheck {
            ok: false,
            latency_ms: start.elapsed().as_millis() as u64,
            message: error,
            models: Vec::new(),
        },
    }
}

fn chat_complete(
    provider: &ProviderConfig,
    model: &str,
    system_prompt: &str,
    user_prompt: &str,
    image_png: Option<&[u8]>,
) -> Result<String, String> {
    if model.trim().is_empty() {
        return Err("请先为该角色选择模型名称。".into());
    }
    let base = provider.base_url.trim_end_matches('/');
    let client = http_client(base)?;
    let key = resolve_provider_key(provider);
    if provider.requires_key && key.is_none() {
        return Err(format!("尚未配置 {} 的 API Key。", provider.name));
    }

    match provider.protocol {
        Protocol::OpenAiCompatible => {
            let mut headers = HeaderMap::new();
            headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
            if let Some(k) = key {
                let mut hv = HeaderValue::from_str(&format!("Bearer {k}"))
                    .map_err(|_| "API Key 包含无效字符。")?;
                hv.set_sensitive(true);
                headers.insert(AUTHORIZATION, hv);
            }
            let user_content = if let Some(png) = image_png {
                let b64 = base64_encode(png);
                serde_json::json!([
                    {"type": "text", "text": user_prompt},
                    {"type": "image_url", "image_url": {"url": format!("data:image/png;base64,{b64}")}}
                ])
            } else {
                serde_json::Value::String(user_prompt.to_owned())
            };
            let payload = serde_json::json!({
                "model": model,
                "temperature": 0.1,
                "messages": [
                    {"role": "system", "content": system_prompt},
                    {"role": "user", "content": user_content}
                ]
            });
            let body = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
            let bytes = read_limited(
                client
                    .post(format!("{base}/chat/completions"))
                    .headers(headers)
                    .body(body)
                    .send()
                    .map_err(|e| format!("AI 请求失败：{e}"))?,
            )?;
            let val: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|_| "AI 响应 JSON 无效。")?;
            val["choices"][0]["message"]["content"]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| "AI 响应缺少文本内容。".into())
        }
        Protocol::Anthropic => {
            let k = key.ok_or("缺少 Anthropic API Key。")?;
            let mut hv = HeaderValue::from_str(&k).map_err(|_| "API Key 包含无效字符。")?;
            hv.set_sensitive(true);
            let content = if let Some(png) = image_png {
                let b64 = base64_encode(png);
                serde_json::json!([
                    {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": b64}},
                    {"type": "text", "text": user_prompt}
                ])
            } else {
                serde_json::Value::String(user_prompt.to_owned())
            };
            let payload = serde_json::json!({
                "model": model,
                "max_tokens": 4096,
                "temperature": 0.1,
                "system": system_prompt,
                "messages": [{"role": "user", "content": content}]
            });
            let body = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
            let bytes = read_limited(
                client
                    .post(format!("{base}/v1/messages"))
                    .header("x-api-key", hv)
                    .header("anthropic-version", "2023-06-01")
                    .header(CONTENT_TYPE, "application/json")
                    .body(body)
                    .send()
                    .map_err(|e| format!("Anthropic 请求失败：{e}"))?,
            )?;
            let val: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|_| "Anthropic 响应无效。")?;
            val["content"]
                .as_array()
                .and_then(|arr| arr.iter().find_map(|item| item["text"].as_str()))
                .map(str::to_owned)
                .ok_or_else(|| "Anthropic 响应缺少文本内容。".into())
        }
        Protocol::Gemini => {
            let k = key.ok_or("缺少 Gemini API Key。")?;
            let mut hv = HeaderValue::from_str(&k).map_err(|_| "API Key 包含无效字符。")?;
            hv.set_sensitive(true);
            let mut parts = vec![serde_json::json!({"text": user_prompt})];
            if let Some(png) = image_png {
                parts.push(serde_json::json!({
                    "inline_data": {
                        "mime_type": "image/png",
                        "data": base64_encode(png)
                    }
                }));
            }
            let payload = serde_json::json!({
                "system_instruction": {"parts": [{"text": system_prompt}]},
                "contents": [{"role": "user", "parts": parts}],
                "generationConfig": {"temperature": 0.1}
            });
            let body = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
            let bytes = read_limited(
                client
                    .post(format!("{base}/v1beta/models/{model}:generateContent"))
                    .header("x-goog-api-key", hv)
                    .header(CONTENT_TYPE, "application/json")
                    .body(body)
                    .send()
                    .map_err(|e| format!("Gemini 请求失败：{e}"))?,
            )?;
            let val: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|_| "Gemini 响应无效。")?;
            val["candidates"][0]["content"]["parts"][0]["text"]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| "Gemini 响应缺少文本内容。".into())
        }
    }
}

/// Extracts a JSON array or object from raw model output (handling markdown code fences).
pub fn extract_json_block(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if let Some(start) = trimmed.find("```json") {
        let rest = &trimmed[start + 7..];
        if let Some(end) = rest.find("```") {
            return Some(rest[..end].trim());
        }
    }
    if let Some(start) = trimmed.find("```") {
        let rest = &trimmed[start + 3..];
        if let Some(end) = rest.find("```") {
            return Some(rest[..end].trim());
        }
    }
    let arr_start = trimmed.find('[');
    let obj_start = trimmed.find('{');
    match (arr_start, obj_start) {
        (Some(a), Some(o)) if a < o => trimmed.rfind(']').map(|end| &trimmed[a..=end]),
        (Some(a), None) => trimmed.rfind(']').map(|end| &trimmed[a..=end]),
        (_, Some(o)) => trimmed.rfind('}').map(|end| &trimmed[o..=end]),
        _ => None,
    }
}

pub fn filter_grounded_suggestions(text: &str, suggestions: Vec<Suggestion>) -> Vec<Suggestion> {
    suggestions
        .into_iter()
        .filter(|s| {
            !s.original.is_empty()
                && s.replacement != s.original
                && !s.reason.trim().is_empty()
                && text.matches(&s.original).count() == 1
        })
        .take(32)
        .collect()
}

pub struct ConfiguredReviewProvider<'a> {
    pub provider: &'a ProviderConfig,
    pub model: &'a str,
}

impl ReviewProvider for ConfiguredReviewProvider<'_> {
    fn suggest(&self, request: Request<'_>) -> Result<Vec<Suggestion>, String> {
        proofread_page(
            self.provider,
            self.model,
            request.page,
            request.text,
            request.reasons,
            None,
        )
    }
}

pub fn ocr_page_with_vision(
    provider: &ProviderConfig,
    model: &str,
    page: u32,
    image_png: &[u8],
) -> Result<String, String> {
    let system = "你是专业的扫描图书 OCR 转录引擎（擅长历史文献、古籍与中英混排书稿）。\
请严格忠实于原图逐字转录本页正文，保留原始繁简字体与标点，不要翻译、不要润色、不要删改，不要输出任何解释或代码块标记。\
标题使用 Markdown #/##/###，段落间空一行，页眉和页码忽略，表格使用标准 Markdown 表格或精简 HTML table。";
    let user = format!("请准确识别并转录原第 {page} 页扫描图的文字内容，直接输出正文 Markdown：");
    let raw = chat_complete(provider, model, system, &user, Some(image_png))?;
    let trimmed = raw.trim();
    // Strip accidental outer ```markdown ... ``` fence if model added one
    if let Some(rest) = trimmed.strip_prefix("```markdown").or_else(|| trimmed.strip_prefix("```"))
        && let Some(inner) = rest.strip_suffix("```")
    {
        return Ok(inner.trim().to_owned());
    }
    Ok(trimmed.to_owned())
}

/// Calls a generic third-party or self-hosted HTTP OCR API (supports Mistral OCR `/v1/ocr`
/// as well as custom JSON OCR servers returning `markdown`, `text`, `pages[].markdown`, etc.).
pub fn ocr_page_with_custom_http(
    cfg: &OcrConfig,
    page: u32,
    image_png: &[u8],
) -> Result<String, String> {
    let url = cfg.custom_url.trim();
    if url.is_empty() {
        return Err("请先在「设置 → OCR 接口」中填写自定义 OCR 的 Endpoint URL。".into());
    }
    let client = http_client(url)?;
    let b64 = base64_encode(image_png);
    let data_url = format!("data:image/png;base64,{b64}");
    let model = cfg.custom_model.trim();
    let is_mistral = url.contains("mistral.ai") || model.starts_with("mistral-ocr");
    let payload = if is_mistral {
        serde_json::json!({
            "model": if model.is_empty() { "mistral-ocr-latest" } else { model },
            "document": {
                "type": "image_url",
                "image_url": data_url
            }
        })
    } else {
        serde_json::json!({
            "model": model,
            "page": page,
            "image": data_url,
            "image_base64": b64,
            "document": {
                "type": "image_url",
                "image_url": data_url
            }
        })
    };

    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    if let Some(key) = read_custom_ocr_key() {
        match cfg.custom_auth_header.as_str() {
            "none" => {}
            "x-api-key" => {
                let mut hv = HeaderValue::from_str(&key).map_err(|_| "OCR Key 含非法字符。")?;
                hv.set_sensitive(true);
                headers.insert("x-api-key", hv);
            }
            _ => {
                let mut hv = HeaderValue::from_str(&format!("Bearer {key}"))
                    .map_err(|_| "OCR Key 含非法字符。")?;
                hv.set_sensitive(true);
                headers.insert(AUTHORIZATION, hv);
            }
        }
    }

    let body = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
    let bytes = read_limited(
        client
            .post(url)
            .headers(headers)
            .body(body)
            .send()
            .map_err(|e| format!("自定义 OCR 请求失败：{e}"))?,
    )?;
    if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) {
        if let Some(pages) = val["pages"].as_array() {
            let joined: Vec<&str> = pages
                .iter()
                .filter_map(|p| p["markdown"].as_str().or_else(|| p["text"].as_str()))
                .collect();
            if !joined.is_empty() {
                return Ok(joined.join("\n\n").trim().to_owned());
            }
        }
        for candidate in [
            val["markdown"].as_str(),
            val["text"].as_str(),
            val["content"].as_str(),
            val["data"]["markdown"].as_str(),
            val["data"]["text"].as_str(),
            val["result"]["markdown"].as_str(),
            val["result"]["text"].as_str(),
            val["choices"][0]["message"]["content"].as_str(),
        ] {
            if let Some(s) = candidate {
                return Ok(s.trim().to_owned());
            }
        }
        return Err("自定义 OCR 接口返回了 JSON，但未找到 markdown/text/pages 字段。".into());
    }
    String::from_utf8(bytes)
        .map(|s| s.trim().to_owned())
        .map_err(|_| "自定义 OCR 响应不是有效的 UTF-8 文本。".into())
}

pub fn page_visually_suspect(text: &str, reasons: &[String]) -> Option<String> {
    if text.trim().is_empty() {
        return Some("识别稿为空".into());
    }
    if text.contains('\u{FFFD}') {
        return Some("包含无法解码字符".into());
    }
    if text.contains("\\begin{array}") || text.contains("\\begin {array}") {
        return Some("存在复杂伪 LaTeX 数组块，建议对照原图".into());
    }
    if reasons.iter().any(|r| {
        r.contains("黑带") || r.contains("缺损") || r.contains("为空") || r.contains("插图")
    }) {
        return Some("静态质检标记了扫描缺损或版面异常".into());
    }
    None
}

pub fn proofread_page_smart(
    provider: &ProviderConfig,
    model: &str,
    page: u32,
    text: &str,
    reasons: &[String],
    image_png: Option<&[u8]>,
) -> Result<ProofreadOutcome, String> {
    let vision_rule = if image_png.is_some() {
        "3. 当前已附带本页扫描原图，请结合原图逐字核对疑难处、缺字或误识字，此时 needs_vision 设为 false；"
    } else {
        "3. 当前仅提供 OCR 文本（未附带原图）。请先基于文字完成校勘与排版修复；仅当你发现严重乱码、缺字、疑难符号或仅凭上下文无法确认、必须查看扫描原图才能判断的地方时，才将 needs_vision 设为 true，并在 vision_reason 中简明写明需要看图核对的具体位置或原因；"
    };
    let system = format!(
        "你是严谨的历史文献 OCR 校勘与排版修复助手。原则：\
1. 绝不改写文风，绝不擅自转换繁简体，绝不凭空增删史料内容；\
2. 同时处理两类问题：\
   (a) 校勘纠错：确有把握的 OCR 误识字、专有名词误字、标点错误、注号误识；\
   (b) 排版修复：清理 PaddleOCR 误输出为 LaTeX 公式的普通文字（如 $$ \\mathrm{{...}} $$、$$ \\begin{{array}}...\\end{{array}} $$、\\text{{...}} 还原为干净正文）、修复段内错乱断行与明显格式错误；\
{vision_rule}\
4. 只输出单个 JSON 对象：{{\"needs_vision\":false,\"vision_reason\":null,\"suggestions\":[{{\"original\":\"原文中唯一出现的精确片段\",\"replacement\":\"建议替换为\",\"reason\":\"简明理由\"}}]}}。"
    );
    let hints = if reasons.is_empty() {
        "全面检查错字、标点与 OCR 排版/伪公式问题".to_owned()
    } else {
        reasons.join("；")
    };
    let user = format!(
        "原第 {page} 页（提示：{hints}）。\n\n请只返回 JSON 对象：\n\n{text}"
    );
    let raw = chat_complete(provider, model, &system, &user, image_png)?;
    let json_str = extract_json_block(&raw).ok_or("AI 返回结果不是有效的 JSON 格式。")?;
    if let Ok(mut outcome) = serde_json::from_str::<ProofreadOutcome>(json_str) {
        outcome.suggestions = filter_grounded_suggestions(text, outcome.suggestions);
        return Ok(outcome);
    }
    // Fallback if model returned a bare array of suggestions
    let parsed: Vec<Suggestion> =
        serde_json::from_str(json_str).map_err(|_| "AI 返回的校勘建议字段不完整。")?;
    Ok(ProofreadOutcome {
        suggestions: filter_grounded_suggestions(text, parsed),
        needs_vision: false,
        vision_reason: None,
    })
}

pub fn proofread_page(
    provider: &ProviderConfig,
    model: &str,
    page: u32,
    text: &str,
    reasons: &[String],
    image_png: Option<&[u8]>,
) -> Result<Vec<Suggestion>, String> {
    Ok(proofread_page_smart(provider, model, page, text, reasons, image_png)?.suggestions)
}

pub fn suggest_structure(
    provider: &ProviderConfig,
    model: &str,
    blocks: &[(String, String)],
) -> Result<Vec<StructureSuggestion>, String> {
    let system = "你是专业 EPUB 3 历史文献排版设计师。根据输入的段落块列表，识别需要调整的标题层级、块级语义角色、对齐方式、缩进或分页。\
role 允许值：heading1, heading2, heading3, paragraph, quote, verse, note, caption, ignore。\
align 允许值：null, \"left\", \"center\", \"right\"（扉页/书名/居中咒语或铭文用 center）。\
no_indent：扉页/引文/署名/外文行可设为 true；page_break_before：扉页后或大章前可设为 true；split_chapter_before：应在块前拆新章时设为 true。\
仅输出确实需要调整的块，只返回 JSON 数组：\
[{\"block_key\":\"原样key\",\"role\":\"...\",\"align\":null,\"no_indent\":false,\"page_break_before\":false,\"split_chapter_before\":false,\"reason\":\"简明理由\"}]。";
    let mut listing = String::new();
    for (key, preview) in blocks.iter().take(120) {
        listing.push_str(&format!("[{key}] {preview}\n"));
    }
    let user = format!("请分析以下段落块并仅返回 JSON 数组：\n\n{listing}");
    let raw = chat_complete(provider, model, system, &user, None)?;
    let json_str = extract_json_block(&raw).ok_or("AI 返回的结构建议不是有效 JSON。")?;
    let parsed: Vec<StructureSuggestion> =
        serde_json::from_str(json_str).map_err(|_| "AI 返回的结构建议字段格式有误。")?;
    let valid_keys: std::collections::HashSet<&str> =
        blocks.iter().map(|(k, _)| k.as_str()).collect();
    Ok(parsed
        .into_iter()
        .filter(|s| valid_keys.contains(s.block_key.as_str()) && !s.reason.trim().is_empty())
        .take(64)
        .collect())
}

pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Encodes an RGBA8 image into a valid PNG byte buffer using zero external dependencies
/// (downsampling if wider than `max_width` to keep multimodal payloads compact).
pub fn encode_rgba_png(width: u32, height: u32, rgba: &[u8], max_width: u32) -> Vec<u8> {
    let (w, h, rgb) = if width > max_width && max_width > 0 {
        let scale = width as f32 / max_width as f32;
        let new_w = max_width;
        let new_h = ((height as f32 / scale).round() as u32).max(1);
        let mut out = Vec::with_capacity((new_w * new_h * 3) as usize);
        for y in 0..new_h {
            let sy = ((y as f32 * scale) as u32).min(height - 1);
            for x in 0..new_w {
                let sx = ((x as f32 * scale) as u32).min(width - 1);
                let idx = ((sy * width + sx) * 4) as usize;
                out.extend_from_slice(&rgba[idx..idx + 3]);
            }
        }
        (new_w, new_h, out)
    } else {
        let mut out = Vec::with_capacity((width * height * 3) as usize);
        for px in rgba.chunks_exact(4) {
            out.extend_from_slice(&px[..3]);
        }
        (width, height, out)
    };

    // Build scanlines with PNG Sub filter (filter byte 1) + fast zlib compression
    // Shrinks scanned page PNG payloads ~20-40x vs uncompressed blocks for instant IPC rendering.
    let row_bytes = (w as usize) * 3;
    let mut raw = Vec::with_capacity((h as usize) * (row_bytes + 1));
    for row in rgb.chunks_exact(row_bytes) {
        raw.push(1u8); // PNG Sub filter
        for i in 0..row_bytes {
            let left = if i >= 3 { row[i - 3] } else { 0 };
            raw.push(row[i].wrapping_sub(left));
        }
    }

    let mut encoder =
        flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    let _ = encoder.write_all(&raw);
    let zlib = encoder.finish().unwrap_or_default();

    let mut png = Vec::with_capacity(zlib.len() + 64);
    png.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8-bit RGB
    write_png_chunk(&mut png, b"IHDR", &ihdr);
    write_png_chunk(&mut png, b"IDAT", &zlib);
    write_png_chunk(&mut png, b"IEND", &[]);
    png
}

fn write_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_include_mainstream_and_local_providers() {
        let presets = builtin_presets();
        let ids: Vec<_> = presets.iter().map(|p| p.id.as_str()).collect();
        for expected in ["openai", "anthropic", "gemini", "deepseek", "qwen", "ollama", "custom"] {
            assert!(ids.contains(&expected), "missing preset {expected}");
        }
    }

    #[test]
    fn extracts_json_from_fenced_and_raw_ai_outputs() {
        let fenced = "以下是建议：\n```json\n[{\"original\":\"繁注\",\"replacement\":\"集注\",\"reason\":\"误识\"}]\n```";
        let extracted = extract_json_block(fenced).unwrap();
        let parsed: Vec<Suggestion> = serde_json::from_str(extracted).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].replacement, "集注");
    }

    #[test]
    fn filters_only_grounded_unique_suggestions() {
        let text = "繁注：史记云，史记亦载。";
        let input = vec![
            Suggestion {
                original: "繁注".into(),
                replacement: "集注".into(),
                reason: "误识".into(),
            },
            Suggestion {
                original: "史记".into(), // appears twice -> ambiguous -> rejected
                replacement: "史記".into(),
                reason: "繁体".into(),
            },
            Suggestion {
                original: "不存在".into(),
                replacement: "有".into(),
                reason: "幻觉".into(),
            },
        ];
        let kept = filter_grounded_suggestions(text, input);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].original, "繁注");
    }

    #[test]
    fn encodes_base64_and_valid_png_signature() {
        assert_eq!(base64_encode(b"Telysta"), "VGVseXN0YQ==");
        let rgba = vec![255u8; 4 * 4 * 4];
        let png = encode_rgba_png(4, 4, &rgba, 4);
        assert!(png.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]));
        assert!(png.ends_with(b"IEND\xAE\x42\x60\x82"));
    }
}
