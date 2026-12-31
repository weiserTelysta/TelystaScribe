# AI Provider & Human-in-the-Loop Specification

## 1. Guiding Principles

1. **Strict Role Separation**: *"校勘负责忠实还原原文，结构分析负责理解原文，排版负责呈现原文。"*
   - Text Proofreading (`proofread`) fixes only clear OCR misrecognitions, omissions, garbled text, broken wraps, and pseudo-LaTeX text blocks — never polishing prose, stripping Markdown `#` headings, or mutating spaces/kerning for personal aesthetic preferences. Returns `[]` when no clear OCR error exists.
   - Semantic Structure Analysis (`structure`) classifies front matter, foreign titles, prefaces, TOC pages, multi-level chapters, notes, and running headers/page numbers into reversible `structure.json` overrides without modifying raw text.
2. **Never Silently Modify Source Text**: AI suggestions are advisory only. Neither `pages/*/ocr.md` nor `edits/*.md` may be mutated without explicit user approval (single accept or explicit batch accept).
3. **Grounded & Categorized Suggestions with Deterministic Rust Anti-Hallucination Guards**: Every suggestion carries `{ original, replacement, reason, category, confidence }` where `category` is `ocr_error | structure | formatting | uncertain` and `confidence` is `high | medium | low`. The Rust backend (`filter_grounded_suggestions_with_context`) enforces 5 deterministic guards:
   - Discards ungrounded/non-unique edits;
   - Downgrades `#`-stripping edits to non-mutating `structure` advisories and whitespace-only aesthetic tweaks to `formatting` advisories;
   - Cross-validates any newly added footnote superscript/marker against real footnotes on the current & adjacent pages (blocking phantom footnote hallucinations);
   - Caps edit-distance & net character additions (blocking rewrite/fabrication hallucinations);
   - Gates text-only numeric/date mutations into `uncertain` until verified against the scanned page image.
   - Bulk accept applies only `ocr_error` fixes (high-confidence only in "全部" view) and never mutates text for `structure`, `formatting`, or `uncertain` cards.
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
