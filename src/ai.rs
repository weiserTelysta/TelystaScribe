//! Multi-provider AI adapter with built-in mainstream presets, task-role model routing,
//! OS keyring credential storage, and strictly grounded human-in-the-loop suggestions.
use crate::project::write_atomic;
use crate::reading::BlockRoleOverride;
use crate::review::{
    Request, ReviewProvider, Suggestion, SuggestionCategory, SuggestionConfidence,
};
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

fn strips_markdown_heading_prefix(original: &str, replacement: &str) -> bool {
    let orig_trim = original.trim_start();
    if !orig_trim.starts_with('#') {
        return false;
    }
    let rep_trim = replacement.trim_start();
    if rep_trim.starts_with('#') {
        return false;
    }
    let orig_body: String = orig_trim
        .trim_start_matches('#')
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let rep_body: String = rep_trim.chars().filter(|c| !c.is_whitespace()).collect();
    !orig_body.is_empty() && orig_body == rep_body
}

fn is_whitespace_only_preference_edit(original: &str, replacement: &str) -> bool {
    // Allow genuine line-break repairs (where `\n` is removed or added).
    if original.contains('\n') != replacement.contains('\n') {
        return false;
    }
    let orig_no_ws: String = original.chars().filter(|c| !c.is_whitespace()).collect();
    let rep_no_ws: String = replacement.chars().filter(|c| !c.is_whitespace()).collect();
    !orig_no_ws.is_empty() && orig_no_ws == rep_no_ws
}

#[derive(Clone, Debug, Default)]
pub struct ProofreadGuardContext {
    /// Known footnote definition keys on this page and adjacent pages (`num:1`, `circ:1`, `cjk:〔一〕`),
    /// used to cross-validate any AI-suggested footnote superscripts/markers.
    pub known_footnote_keys: std::collections::BTreeSet<String>,
    /// True when the AI inspected the scanned page PNG image directly.
    pub has_vision_image: bool,
    pub previous_tail: String,
    pub next_head: String,
    pub next_revision: Option<String>,
    pub joins_previous: bool,
    pub joins_next: bool,
}

impl ProofreadGuardContext {
    pub fn from_page_text(text: &str, has_vision_image: bool) -> Self {
        let mut keys = std::collections::BTreeSet::new();
        for block in text.split("\n\n").map(str::trim).filter(|s| !s.is_empty()) {
            if let Some((k, _)) = crate::reading::footnote_def_key(block) {
                if let Some(n) = k.strip_prefix("circ:") {
                    keys.insert(format!("num:{n}"));
                }
                keys.insert(k);
            }
        }
        Self {
            known_footnote_keys: keys,
            has_vision_image,
            ..Default::default()
        }
    }

    pub fn add_footnote_text(&mut self, note: &str) {
        if let Some((k, _)) = crate::reading::footnote_def_key(note) {
            if let Some(n) = k.strip_prefix("circ:") {
                self.known_footnote_keys.insert(format!("num:{n}"));
            }
            self.known_footnote_keys.insert(k);
        }
    }

    fn has_footnote_key(&self, key: &str) -> bool {
        if self.known_footnote_keys.contains(key) {
            return true;
        }
        if let Some(n) = key.strip_prefix("circ:") {
            return self.known_footnote_keys.contains(&format!("num:{n}"));
        }
        if let Some(n) = key.strip_prefix("num:") {
            return self.known_footnote_keys.contains(&format!("circ:{n}"));
        }
        false
    }
}

fn char_edit_distance(a: &[char], b: &[char]) -> usize {
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    if a.len() > 400 || b.len() > 400 {
        return a.len().abs_diff(b.len());
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut curr = vec![0usize; b.len() + 1];
    for (i, &ac) in a.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &bc) in b.iter().enumerate() {
            let cost = usize::from(ac != bc);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b.len()]
}

fn is_pseudo_latex_repair(original: &str, replacement: &str) -> bool {
    (original.contains("$$")
        || original.contains("\\mathrm")
        || original.contains("\\text")
        || original.contains("\\begin{array}")
        || original.contains("\\begin {array}"))
        && !replacement.contains("\\mathrm")
        && !replacement.contains("\\begin")
}

fn is_pure_line_unwrap(original: &str, replacement: &str) -> bool {
    if !original.contains('\n') {
        return false;
    }
    let a: String = original.chars().filter(|c| !c.is_whitespace()).collect();
    let b: String = replacement.chars().filter(|c| !c.is_whitespace()).collect();
    !a.is_empty() && a == b
}

fn strip_sup_markup(s: &str) -> String {
    s.replace("<sup>", "")
        .replace("</sup>", "")
        .replace("<SUP>", "")
        .replace("</SUP>", "")
}

fn ascii_digit_runs(s: &str) -> Vec<String> {
    let mut runs = Vec::new();
    let mut cur = String::new();
    for ch in s.chars() {
        if ch.is_ascii_digit() {
            cur.push(ch);
        } else if !cur.is_empty() {
            runs.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        runs.push(cur);
    }
    runs
}

pub fn filter_grounded_suggestions(text: &str, suggestions: Vec<Suggestion>) -> Vec<Suggestion> {
    let ctx = ProofreadGuardContext::from_page_text(text, false);
    filter_grounded_suggestions_with_context(text, suggestions, &ctx)
}

pub fn filter_grounded_suggestions_with_context(
    text: &str,
    suggestions: Vec<Suggestion>,
    ctx: &ProofreadGuardContext,
) -> Vec<Suggestion> {
    let mut seen=std::collections::HashSet::new();
    let hash=crate::edition::revision(text);
    let joined=if ctx.joins_next{format!("{}{}",text.trim_end(),ctx.next_head)}else{String::new()};
    suggestions.into_iter().filter_map(|mut s|{
            if s.original.trim().is_empty() || s.reason.trim().is_empty() || !seen.insert(s.original.clone()) {return None;}
            // Never use anchors supplied by a provider. Bind results to the exact input revisions.
            let mut a=crate::edition::Anchor{revision:hash.clone(),first:s.original.clone(),..Default::default()};
            if text.matches(&s.original).count()!=1{
                let at=joined.find(&s.original)?;
                let split=text.trim_end().len();
                if at>=split || at+s.original.len()<=split || joined.matches(&s.original).count()!=1
                    || s.original.chars().count()!=s.replacement.chars().count(){return None;}
                let(left,right)=s.original.split_at(split-at);
                a.first=left.to_owned(); a.second=right.to_owned();a.next_revision=Some(ctx.next_revision.clone()?);
            }
            s.anchor=Some(a);
            if s.category==SuggestionCategory::OcrError && crate::edition::style_change(&s) && s.replacement.chars().count() <= s.original.chars().count()+4 {return None;}
            // Deterministic Rust safety & anti-hallucination guards:
            if s.category == SuggestionCategory::OcrError {
                if s.replacement == s.original {
                    return None;
                }
                // Guard 1: Preserve Markdown `#` heading semantics
                if strips_markdown_heading_prefix(&s.original, &s.replacement) {
                    s.category = SuggestionCategory::Structure;
                    s.confidence = SuggestionConfidence::Low;
                    s.replacement = s.original.clone();
                    if !s.reason.contains("结构") {
                        s.reason = format!(
                            "{}（保留原始 Markdown 标题标记；若需调整层级请在 EPUB 结构中设置）",
                            s.reason.trim()
                        );
                    }
                    return Some(s);
                }
                // Guard 2: Block whitespace/full-width-space aesthetic edits
                if is_whitespace_only_preference_edit(&s.original, &s.replacement) {
                    s.category = SuggestionCategory::Formatting;
                    s.confidence = SuggestionConfidence::Low;
                    s.replacement = s.original.clone();
                    if !s.reason.contains("样式") {
                        s.reason = format!(
                            "{}（字距与空格交由 EPUB 样式表控制，不修改原始文字）",
                            s.reason.trim()
                        );
                    }
                    return Some(s);
                }
                // Guard 3: Cross-validate any newly introduced footnote reference against real page footnotes
                let orig_refs = crate::reading::extract_inline_ref_keys(&s.original);
                let rep_refs = crate::reading::extract_inline_ref_keys(&s.replacement);
                let added_refs: Vec<&String> = rep_refs.difference(&orig_refs).collect();
                let mut verified_fn_restore = false;
                if !added_refs.is_empty() {
                    let unverified: Vec<&str> = added_refs
                        .iter()
                        .filter(|k| !ctx.has_footnote_key(k))
                        .map(|k| {
                            k.strip_prefix("num:")
                                .or_else(|| k.strip_prefix("circ:"))
                                .or_else(|| k.strip_prefix("cjk:"))
                                .unwrap_or(k.as_str())
                        })
                        .collect();
                    if !unverified.is_empty() {
                        s.category = SuggestionCategory::Uncertain;
                        s.confidence = SuggestionConfidence::Low;
                        s.reason = format!(
                            "【防幻觉拦截】本页及相邻页未发现编号为 {} 的对应注释，疑似捏造注号，请核对原图。原理由：{}",
                            unverified.join("/"),
                            s.reason.trim()
                        );
                        return Some(s);
                    }
                    verified_fn_restore = true;
                }
                // Guard 4: Anti-rewrite / anti-fabrication edit-distance & length cap
                let exempt_structural_repair = is_pseudo_latex_repair(&s.original, &s.replacement)
                    || is_pure_line_unwrap(&s.original, &s.replacement)
                    || s.original.contains('\u{FFFD}');
                if !exempt_structural_repair {
                    let orig_plain: Vec<char> = strip_sup_markup(&s.original).chars().collect();
                    let rep_plain: Vec<char> = strip_sup_markup(&s.replacement).chars().collect();
                    let dist = char_edit_distance(&orig_plain, &rep_plain);
                    let net_added = rep_plain.len().saturating_sub(orig_plain.len());
                    let too_wide_rewrite =
                        dist > 6 && dist * 100 > orig_plain.len().max(1) * 40;
                    if too_wide_rewrite || net_added > 4 {
                        s.category = SuggestionCategory::Uncertain;
                        s.confidence = SuggestionConfidence::Low;
                        s.reason = format!(
                            "【防幻觉降级】改动幅度较大或新增字数过多（编辑距离 {dist}），疑似润色或脑补，请对照扫描原图确认。原理由：{}",
                            s.reason.trim()
                        );
                        return Some(s);
                    }
                }
                // Guard 5: Text-only numeric/date mutation gate (prevent guessing years/counts without scan)
                if !ctx.has_vision_image
                    && !exempt_structural_repair
                    && !verified_fn_restore
                    && ascii_digit_runs(&s.original) != ascii_digit_runs(&s.replacement)
                {
                    s.category = SuggestionCategory::Uncertain;
                    s.confidence = SuggestionConfidence::Low;
                    s.reason = format!(
                        "【防幻觉降级】无原图依据时修改数字/年份风险较高，请对照扫描原图或送图复核。原理由：{}",
                        s.reason.trim()
                    );
                    return Some(s);
                }
                return Some(s);
            }
            // Structure & Formatting suggestions are strictly advisory and never overwrite raw text.
            if matches!(
                s.category,
                SuggestionCategory::Structure | SuggestionCategory::Formatting
            ) {
                s.replacement = s.original.clone();
                return Some(s);
            }
            // Uncertain suggestions may carry a tentative replacement or stay advisory (`replacement == original`).
            if s.replacement.is_empty() {
                s.replacement = s.original.clone();
            }
            Some(s)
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
    if cfg.custom_auth_header != "none" && let Some(key) = read_custom_ocr_key() {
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
    let ctx = ProofreadGuardContext::from_page_text(text, image_png.is_some());
    proofread_page_smart_with_context(provider, model, page, text, reasons, image_png, &ctx)
}

pub fn proofread_page_smart_with_context(
    provider: &ProviderConfig,
    model: &str,
    page: u32,
    text: &str,
    reasons: &[String],
    image_png: Option<&[u8]>,
    guard_ctx: &ProofreadGuardContext,
) -> Result<ProofreadOutcome, String> {
    let vision_rule = if image_png.is_some() {
        "当前已附带本页扫描原图，请结合原图逐字核对疑难处、缺字或误识字，此时 needs_vision 设为 false。"
    } else {
        "当前仅提供 OCR 文本（未附带原图）。无法仅凭现有文本确定原文时，将对应建议的 category 设为 \"uncertain\" 并将 needs_vision 设为 true，在 vision_reason 中简明写明需要对照扫描原图核对的位置。"
    };
    let system = format!(
        "你是一名专业的古籍与现代出版物 OCR 文本校勘人员，而非文章润色人员或排版设计人员。\n\
核心原则：校勘负责忠实还原原文，结构分析负责理解原文，排版负责呈现原文。\n\
你的目标是忠实恢复原始出版物的文字内容，严格遵守以下约束：\n\
1. 仅修复明确的 OCR 错字、漏字、多字、乱码、异常断行，以及 OCR 误输出为伪 LaTeX 公式的普通文字（如 $$ \\mathrm{{...}} $$）。\n\
2. 绝不擅自润色、改写、删减或补充原文。\n\
3. 严格保留 Markdown 标题（# / ## / ###）、列表、脚注标记（① / $^{{1}}$ / [^1]）等语义结构标记，绝不删除标题前的 # 符号。\n\
4. 绝不依据个人排版偏好修改空格、全角/半角空格、字距和标点；书名字距、署名间距等排版样式交由 EPUB 样式表控制，不修改原始文字。\n\
5. {vision_rule}\n\
6. 若发现文档结构问题（如扉页外文书名被标成一级章节标题、页眉页码混入正文、脚注混在正文中），仅作为 category=\"structure\" 的独立建议返回，replacement 必须与 original 完全相同，不直接修改正文。\n\
7. 没有明确 OCR 错误时，直接返回空数组 \"suggestions\":[]。宁缺毋滥，不要为了表现自己在工作而刻意寻找可改之处。\n\
8. 严格保留繁简字、异体字、专名旧译及原书使用的历史语言习惯；未对照原图时切勿臆改年份、数字或专有名词。\n\
只输出单个 JSON 对象：\n\
{{\"needs_vision\":false,\"vision_reason\":null,\"suggestions\":[{{\"original\":\"原文中唯一出现的精确片段\",\"replacement\":\"建议替换为（structure/formatting 仅作提示时与 original 相同）\",\"reason\":\"简明理由\",\"category\":\"ocr_error|structure|formatting|uncertain\",\"confidence\":\"high|medium|low\"}}]}}"
    );
    let hints = if reasons.is_empty() {
        "仅检查明确的 OCR 错字、漏字、乱码与异常断行；无明确错误请返回空列表".to_owned()
    } else {
        reasons.join("；")
    };
    let start=if guard_ctx.joins_previous {text.trim_start().chars().take(160).collect::<String>()}else{String::new()};
    let end=if guard_ctx.joins_next{text.trim_end().chars().rev().take(160).collect::<String>().chars().rev().collect::<String>()}else{String::new()};
    let before=if guard_ctx.joins_previous{format!("{}{}",guard_ctx.previous_tail,start)}else{guard_ctx.previous_tail.clone()};
    let after=if guard_ctx.joins_next{format!("{}{}",end,guard_ctx.next_head)}else{guard_ctx.next_head.clone()};
    let user = format!(
        "原第 {page} 页（提示：{hints}）。上文及接续句：{before}\n下文及接续句：{after}\n上下文只用于消歧。仅检查起始于本页的错误。跨页错字仅在下页与本页相接时使用拼接后的连续原文，禁止把跨页断词判成缺字。不要缩短作者的用语，例如不得将注意力改为注意。只返回 JSON。\n本页：\n{text}"
    );
    let raw = chat_complete(provider, model, &system, &user, image_png)?;
    let json_str = extract_json_block(&raw).ok_or("AI 返回结果不是有效的 JSON 格式。")?;
    let mut outcome = if let Ok(parsed) = serde_json::from_str::<ProofreadOutcome>(json_str) {
        parsed
    } else {
        let parsed: Vec<Suggestion> =
            serde_json::from_str(json_str).map_err(|_| "AI 返回的校勘建议字段不完整。")?;
        ProofreadOutcome {
            suggestions: parsed,
            needs_vision: false,
            vision_reason: None,
        }
    };
    outcome.suggestions =
        filter_grounded_suggestions_with_context(text, outcome.suggestions, guard_ctx);
    // If any suggestion triggered a text-only anti-hallucination downgrade, request vision verification.
    if !guard_ctx.has_vision_image
        && !outcome.needs_vision
        && outcome
            .suggestions
            .iter()
            .any(|s| s.reason.starts_with("【防幻觉"))
    {
        outcome.needs_vision = true;
        outcome.vision_reason = Some("存在高风险改动（数字/大幅改写/疑似注号），建议对照扫描原图复核".into());
    }
    Ok(outcome)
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
    let system = "你是专业的图书语义结构分析专家（不修改原文文字，仅标注文档语义结构与 EPUB 角色）。\n\
根据输入的候选段落块列表，识别封面、扉页、丛书名、外文书名、序言、目录、多级章节（H1/H2/H3）、正文、引文、诗行、脚注/译注、图注，以及残留页眉与页码。\n\
规则：\n\
1. 扉页中的外文书名、主书名、丛书名、作者/译者/出版社行，不应作为正文一级章节进入主目录：可设为 paragraph + align:\"center\" + no_indent:true。\n\
2. 明确的页眉、单行页码（如纯数字或每页重复的书名/章名页眉）设为 role:\"ignore\"。\n\
3. 明确的卷/编/部/序言/附录/目录设为 heading1，章/篇设为 heading2，节设为 heading3，必要时设 split_chapter_before:true。\n\
4. 混入正文中的脚注/译注段落设为 role:\"note\"。\n\
5. role 允许值：heading1, heading2, heading3, paragraph, quote, verse, note, caption, ignore。\n\
6. align 允许值：null, \"left\", \"center\", \"right\"。\n\
7. 仅输出确实需要调整的块；若结构已合理则返回空数组 []。\n\
只返回 JSON 数组：[{\"block_key\":\"原样key\",\"role\":\"...\",\"align\":null,\"no_indent\":false,\"page_break_before\":false,\"split_chapter_before\":false,\"reason\":\"简明理由\"}]。";
    let mut listing = String::new();
    for (key, preview) in blocks.iter().take(180) {
        listing.push_str(&format!("[{key}] {preview}\n"));
    }
    let user = format!("请分析以下书稿候选段落块的语义结构并仅返回 JSON 数组：\n\n{listing}");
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
                anchor:None,
                original: "繁注".into(),
                replacement: "集注".into(),
                reason: "误识".into(),
                category: SuggestionCategory::OcrError,
                confidence: SuggestionConfidence::High,
            },
            Suggestion {
                anchor:None,
                original: "史记".into(), // appears twice -> ambiguous -> rejected
                replacement: "史記".into(),
                reason: "繁体".into(),
                category: SuggestionCategory::OcrError,
                confidence: SuggestionConfidence::Medium,
            },
            Suggestion {
                anchor:None,
                original: "不存在".into(),
                replacement: "有".into(),
                reason: "幻觉".into(),
                category: SuggestionCategory::OcrError,
                confidence: SuggestionConfidence::High,
            },
        ];
        let kept = filter_grounded_suggestions(text, input);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].original, "繁注");
    }

    #[test]
    fn guards_block_heading_stripping_and_spacing_preferences_as_advisory() {
        let text = "# SECRET HISTORY\n\n# 秘 史\n\n〔东罗马〕普罗柯此 著\n\n吴舒屏 吕丽蓉 译";
        let input = vec![
            Suggestion {
                anchor:None,
                original: "# SECRET HISTORY".into(),
                replacement: "SECRET HISTORY".into(),
                reason: "去除标题符号".into(),
                category: SuggestionCategory::OcrError,
                confidence: SuggestionConfidence::High,
            },
            Suggestion {
                anchor:None,
                original: "吴舒屏 吕丽蓉 译".into(),
                replacement: "吴舒屏　吕丽蓉　译".into(),
                reason: "统一全角空格".into(),
                category: SuggestionCategory::OcrError,
                confidence: SuggestionConfidence::Medium,
            },
            Suggestion {
                anchor:None,
                original: "普罗柯此 著".into(),
                replacement: "普罗柯比 著".into(),
                reason: "OCR 错字：此->比".into(),
                category: SuggestionCategory::OcrError,
                confidence: SuggestionConfidence::High,
            },
        ];
        let kept = filter_grounded_suggestions(text, input);
        assert_eq!(kept.len(), 3);
        // Heading stripping downgraded to non-mutating Structure advisory
        assert_eq!(kept[0].category, SuggestionCategory::Structure);
        assert_eq!(kept[0].replacement, kept[0].original);
        // Spacing preference downgraded to non-mutating Formatting advisory
        assert_eq!(kept[1].category, SuggestionCategory::Formatting);
        assert_eq!(kept[1].replacement, kept[1].original);
        // Genuine OCR typo preserved as High-confidence OcrError
        assert_eq!(kept[2].category, SuggestionCategory::OcrError);
        assert_eq!(kept[2].confidence, SuggestionConfidence::High);
        assert_eq!(kept[2].replacement, "普罗柯比 著");
    }

    #[test]
    fn anti_hallucination_guards_block_rewrites_and_phantom_footnotes() {
        let text = "查士丁尼于公元527年即位1，随即展开了漫长战争。他于544年发动攻势。\n\n1 查士丁尼一世（483—565）。";
        let ctx = ProofreadGuardContext::from_page_text(text, false);
        let input = vec![
            // 1. Valid restoration of bare digit `1` -> `<sup>1</sup>` backed by real footnote `1`
            Suggestion {
                anchor:None,
                original: "即位1，".into(),
                replacement: "即位<sup>1</sup>，".into(),
                reason: "正文注号 1 漏标上标".into(),
                category: SuggestionCategory::OcrError,
                confidence: SuggestionConfidence::High,
            },
            // 2. Phantom hallucinated footnote `<sup>9</sup>` (no footnote 9 exists!)
            Suggestion {
                anchor:None,
                original: "漫长战争。".into(),
                replacement: "漫长战争<sup>9</sup>。".into(),
                reason: "补充注释9".into(),
                category: SuggestionCategory::OcrError,
                confidence: SuggestionConfidence::High,
            },
            // 3. Hallucinated rewrite / fabrication adding many words
            Suggestion {
                anchor:None,
                original: "随即展开了漫长战争".into(),
                replacement: "随后便迅速组织精锐部队全面展开了极其艰苦的漫长收复战争".into(),
                reason: "使语句更通顺完整".into(),
                category: SuggestionCategory::OcrError,
                confidence: SuggestionConfidence::High,
            },
            // 4. Text-only unsupported year mutation (544 -> 548 without scan image)
            Suggestion {
                anchor:None,
                original: "他于544年发动攻势".into(),
                replacement: "他于548年发动攻势".into(),
                reason: "史实应为548年".into(),
                category: SuggestionCategory::OcrError,
                confidence: SuggestionConfidence::High,
            },
        ];

        let kept = filter_grounded_suggestions_with_context(text, input, &ctx);
        assert_eq!(kept.len(), 4);

        // Verified footnote 1 restoration stays High-confidence OcrError
        assert_eq!(kept[0].category, SuggestionCategory::OcrError);
        assert_eq!(kept[0].confidence, SuggestionConfidence::High);

        // Phantom footnote 9 blocked -> Uncertain + Low
        assert_eq!(kept[1].category, SuggestionCategory::Uncertain);
        assert_eq!(kept[1].confidence, SuggestionConfidence::Low);
        assert!(kept[1].reason.contains("防幻觉拦截"), "{}", kept[1].reason);

        // Wide rewrite / fabrication blocked -> Uncertain + Low
        assert_eq!(kept[2].category, SuggestionCategory::Uncertain);
        assert_eq!(kept[2].confidence, SuggestionConfidence::Low);
        assert!(kept[2].reason.contains("防幻觉降级"), "{}", kept[2].reason);

        // Text-only numeric mutation blocked -> Uncertain + Low
        assert_eq!(kept[3].category, SuggestionCategory::Uncertain);
        assert_eq!(kept[3].confidence, SuggestionConfidence::Low);
        assert!(kept[3].reason.contains("防幻觉降级"), "{}", kept[3].reason);

        // With scanned vision image provided, numeric correction is permitted
        let mut vis_ctx = ctx.clone();
        vis_ctx.has_vision_image = true;
        let vis_kept = filter_grounded_suggestions_with_context(
            text,
            vec![Suggestion {
                anchor:None,
                original: "他于544年发动攻势".into(),
                replacement: "他于548年发动攻势".into(),
                reason: "原图清晰印刷为548年".into(),
                category: SuggestionCategory::OcrError,
                confidence: SuggestionConfidence::High,
            }],
            &vis_ctx,
        );
        assert_eq!(vis_kept[0].category, SuggestionCategory::OcrError);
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
