# TelystaScribe

[English](README.md) | **简体中文** | [项目介绍页](https://weisertelysta.github.io/TelystaScribe/zh/)

**把扫描 PDF 做成能检索、能跳转的中文电子书。** TelystaScribe 在同一个桌面工作台里提供 OCR、原页对照校对和 EPUB 3 排版。也可以从已有 Markdown 或 EPUB 开始。

[下载桌面版](https://github.com/weiserTelysta/TelystaScribe/releases) · [查看校对与横竖排界面](https://weisertelysta.github.io/TelystaScribe/zh/#mockReader) · [English website](https://weisertelysta.github.io/TelystaScribe/)

## 第一次校对一本书

1. 先选几页试识别，包含目录、跨页正文和带注释的诗。网络 OCR 会向所选服务发送页面，请确认有权上传。
2. 对照原图复核人名、异体字和注文。遇到断句时读完相邻两页，再决定是否接段。AI 建议可以逐条取舍。
3. 按章节预览，检查目录、脚注和诗行。根据阅读习惯选择横排或竖排，再导出 EPUB 3 或分章 Markdown。

**macOS v0.4.2** 新增本地 OCR 插件、普通与集中校对、可自定义快捷键、项目备份与文字 PDF 导出。Apple 芯片与 Intel 安装包见 [v0.4.2 发布页](https://github.com/weiserTelysta/TelystaScribe/releases/tag/v0.4.2)。Windows 实机验证待完成，目前提供 v0.3.3。

## 核心能力

1. **书库与双入口工作流**
   - 自动扫描本地 `projects/` 书库，直接展示真实书名、作者、识别进度与校对状态。
   - 同时支持**扫描 PDF 识别校对**，以及直接导入外部 **Markdown**、已有 **EPUB 3** 或新建空白书稿进入独立专业排版工作台。
   - 批量出书队列以全局非阻塞抽屉在后台运行，跑新书 OCR 与发布时不阻塞前台校对其他书稿。
2. **可选 OCR 引擎与断点恢复**
   - 支持在 **PaddleOCR-VL-1.8**（异步版面解析、自适应并发调度、插图与页脚注文提取、回执级断点续跑与显式单批重置）和 **AI 多模态视觉 OCR**（直接调用已配置的 Gemini / Claude / GPT-4o / Qwen-VL / GLM-4V / 本地 Ollama 视觉模型）之间自由切换。
3. **图文对照校对 + 实时阅读器预览**
   - 可拖拽分栏、最新请求覆盖式 PDFium 渲染、20 页扫描图缓存与下一页预取、放大拖拽平移、键盘快捷键（`⌘/Ctrl + ←/→`、`⌘/Ctrl + F`、`⌘/Ctrl + J`、`⌘/Ctrl + S`）、防抖自动保存、全书查找替换、原始 OCR 对照还原、跨页接段自动判定可视化、以及本页一键排版清洗（含清理 PaddleOCR 误输出的伪 LaTeX 公式）。
   - 右侧支持一键切换 **`源码校对` / `编辑+阅读预览` / `阅读器预览`**，实时查看转化后的电子书阅读器版面（横/竖排、纸白/护眼/深色主题、字号调节与内嵌插图）。
4. **三栏式专业 EPUB 3 排版编辑器**
   - **左栏**：多级目录大纲（H1–H3）、独立章节增删排序、完整 OPF 书目元数据与封面图、全局版式参数、自定义 `theme.css`、以及内置 **EPUB 出版前体检**（自动检查封面、作者、空章、超长未分章、乱码与断图）。
   - **中栏**：逐段所见即所得实时编辑画布，配备完整排版工具条（标题层级/正文/引文/诗行/注文/图注/隐藏、左/中/右对齐、取消缩进、段前分页、段前拆新章、加粗/斜体/上标注号、`光标拆段` `⌘/Ctrl+Enter`、多选块批量排版与合并、排版撤销栈、以及随时弹窗对照原扫描页）。
   - **右栏**：横/竖排实时电子书阅读器预览（中栏 ↔ 右栏真正双向点击滚动同步）、编译后 XHTML 源码查看、回读校验发布，以及一键联动 **Sigil / Calibre** 外部精排。
5. **审阅式多平台 AI 助手（绝不静默改原文）**
   - 内置 12 家主流厂商及本地 Ollama / LM Studio 预设，覆盖 OpenAI 兼容 / Anthropic / Gemini 三套协议；所有 API Key 分槽加密存入操作系统凭据库（macOS 钥匙串 / Windows 凭据管理器），可选环境变量回退。
   - 支持单页与**全书/自定义范围批量校勘与排版修复**、由 AI 自动判读疑难页并按需触发多模态看图复核、以及排版结构建议。所有修改建议均强制校验原文唯一锚点，仅在人工明确确认后才写入校对稿。
6. **远端自动更新与离线命令行**
   - 集成 `tauri-plugin-updater`（Minisign 签名验签）与 GitHub Actions 自动发布流水线（[.github/workflows/release.yml](.github/workflows/release.yml)），推送版本标签即可自动构建 macOS（arm64 / x64）与 Windows（x64）安装包及 `latest.json`。

## 本地开发与构建

```sh
# 1. 下载并校验固定版本的 PDFium 运行库
python3 scripts/setup-pdfium.py target/debug

# 2. 运行 Rust 核心离线单元测试
cargo test --offline

# 3. 安装前端依赖并验证编译
cd web && npm install && npm run typecheck && npm run build && cd ..

# 4. 一键启动桌面端开发模式（macOS）
sh scripts/dev.sh
```

## 命令行用法与离线压测

```sh
cargo build --release --bin telysta-scribe
target/release/telysta-scribe export-epub <project-dir> <out.epub> [--horizontal | --vertical]
target/release/telysta-scribe export-markdown <project-dir> <out.zip>
target/release/telysta-scribe batch-export <output-dir> <project1> [<project2> ...]

# 离线批量导出与回读校验压测（默认 20 本 × 500 页，无需网络或凭据）
python3 scripts/stress-export.py target/release/telysta-scribe --books 20 --pages 500
```

## 工程文档索引

- 多 Agent 协作规范与安全红线：[AGENTS.md](AGENTS.md)
- 系统架构说明：[docs/architecture.md](docs/architecture.md)
- 本地数据目录与 v0.2 兼容性：[docs/data-model.md](docs/data-model.md)
- 专业 EPUB 排版工作台规范：[docs/epub-studio-spec.md](docs/epub-studio-spec.md)
- 多平台 AI 服务商与安全规范：[docs/ai-provider-spec.md](docs/ai-provider-spec.md)
- 开发、测试与自动发布指南：[docs/dev-and-release.md](docs/dev-and-release.md)
