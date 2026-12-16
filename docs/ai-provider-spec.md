# AI Provider & Human-in-the-Loop Specification

## 1. Guiding Principles

1. **Never Silently Modify Source Text**: AI suggestions are advisory only. Neither `pages/*/ocr.md` nor `edits/*.md` may be mutated without explicit user approval (single accept or explicit batch accept).
2. **Grounded Suggestions**: Every text suggestion must specify `{ original, replacement, reason }`. The Rust backend discards any suggestion where `original` is empty, `replacement == original`, `reason` is blank, or `original` does not match uniquely in the target page text.
3. **Minimal Data Exposure**: Text proofreading sends only the target page text, static issue reasons, and optional brief surrounding context — never filesystem paths, credentials, or unrelated books. Multimodal image review only sends a rendered PNG of the explicitly requested suspect page.
4. **Zero Plaintext Secrets**: API keys are stored exclusively in OS keyring (`service="TelystaScribe"`, `account="ai-provider:<id>"`) or read from user-configured environment variables.

## 2. Protocol Adapters

The Rust core (`src/ai.rs`) implements **3 wire protocols** covering virtually all mainstream cloud and local AI services:
1. **`openai_compatible`**: `POST {base_url}/chat/completions` (`Authorization: Bearer <key>`), `GET {base_url}/models`. Supports OpenAI, DeepSeek, Qwen (DashScope), Zhipu GLM, Moonshot (Kimi), SiliconFlow, OpenRouter, Ollama (`/v1`), LM Studio (`/v1`), and any custom OpenAI-compatible gateway.
2. **`anthropic`**: `POST {base_url}/v1/messages` (`x-api-key`, `anthropic-version: 2023-06-01`).
3. **`gemini`**: `POST {base_url}/v1beta/models/{model}:generateContent` (`x-goog-api-key`).

## 3. Built-in Mainstream Provider Presets

| Preset ID | Display Name | Protocol | Default Base URL | Auth Required |
| :--- | :--- | :--- | :--- | :--- |
| `openai` | OpenAI | `openai_compatible` | `https://api.openai.com/v1` | Yes |
| `anthropic` | Anthropic Claude | `anthropic` | `https://api.anthropic.com` | Yes |
| `gemini` | Google Gemini | `gemini` | `https://generativelanguage.googleapis.com` | Yes |
| `deepseek` | DeepSeek | `openai_compatible` | `https://api.deepseek.com/v1` | Yes |
| `qwen` | 通义千问 (DashScope) | `openai_compatible` | `https://dashscope.aliyuncs.com/compatible-mode/v1` | Yes |
| `zhipu` | 智谱 GLM | `openai_compatible` | `https://open.bigmodel.cn/api/paas/v4` | Yes |
| `moonshot` | Moonshot (Kimi) | `openai_compatible` | `https://api.moonshot.cn/v1` | Yes |
| `siliconflow` | 硅基流动 SiliconFlow | `openai_compatible` | `https://api.siliconflow.cn/v1` | Yes |
| `openrouter` | OpenRouter | `openai_compatible` | `https://openrouter.ai/api/v1` | Yes |
| `ollama` | 本地 Ollama | `openai_compatible` | `http://127.0.0.1:11434/v1` | Optional |
| `lmstudio` | 本地 LM Studio | `openai_compatible` | `http://127.0.0.1:1234/v1` | Optional |
| `custom` | 自定义 OpenAI 兼容 | `openai_compatible` | *(user-defined)* | Optional |

## 4. Task-Role Model Routing & Selectable OCR Engine

Users can bind different `(provider_id, model)` pairs to three distinct AI roles in `ai-config.json`:
- **`proofread`** (Single-page and whole-book/range batch proofreading with persistent cross-page review queue in `review-state.json`).
- **`structure`** (Chapter heading levels, note classification, cross-page join suggestions -> mapped to reversible `structure.json` suggestions).
- **`vision`** (Multimodal verification of damaged / black-band / sparse scanned pages by sending rendered PNG + OCR text).

Additionally, `ai-config.json` includes an `ocr` section allowing users to switch the default OCR engine between:
- **`paddle_ocr`** (Default: PaddleOCR-VL-1.8 async API with layout parsing & figure extraction).
- **`ai_vision`** (Multimodal Vision OCR using any configured AI provider/model, rendering each PDF page via PDFium and transcribing directly to Markdown).
