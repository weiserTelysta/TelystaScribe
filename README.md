# TelystaScribe

**中文** | [English](README.en.md)

TelystaScribe 是面向扫描版历史文献的桌面端校对与**独立专业 EPUB 3 排版工作台**（v0.3，基于 Rust 核心引擎 + Tauri v2 + React/TypeScript），同时保留完整的 CLI 批量命令与 v0.2 项目向后兼容。

- 多 Agent 协作规范与安全红线：见 [AGENTS.md](AGENTS.md)
- 系统架构、数据目录、EPUB 排版规范、AI 服务商协议及发布指南：见 `docs/` 目录（[architecture.md](docs/architecture.md)、[data-model.md](docs/data-model.md)、[epub-studio-spec.md](docs/epub-studio-spec.md)、[ai-provider-spec.md](docs/ai-provider-spec.md)、[dev-and-release.md](docs/dev-and-release.md)）

## 核心工作流（v0.3）

1. **书库与双入口**：打开应用自动扫描本地 `projects/` 书库；支持导入扫描 PDF 走 OCR 流程，也支持直接导入 Markdown、已有 EPUB 或新建空白书稿进入独立 EPUB 排版工作台。
2. **后台非阻塞队列**：批量出书队列改为右上角全局抽屉，后台运行 OCR 与发布时不会阻塞前台校对其他书稿。
3. **三阶段单书工作台**：
   - **① 识别管理**：分批查看 PaddleOCR-VL-1.8 进度与回执，支持单批暂停/重置与单页重识。
   - **② 图文校对**：可拖拽分栏、最新请求 PDF 渲染、防抖保存、全书查找替换、原始 OCR 对照还原、接段自动判定可视化、随时运行全书疑页检查与快捷键导航；支持审阅式 AI 校勘 diff（含多模态看图复核）。
   - **③ EPUB 排版**：多级目录大纲（H1–H3）、段落语义覆盖（标题/正文/引文/诗行/注文/图注/忽略）、封面与完整 OPF 元数据、横竖排实时双向预览（点击预览段落回跳编辑/原页）、自定义 `theme.css`、一键校验发布与联动 Sigil / Calibre。
4. **多平台 AI 凭据与远端自动更新**：内置 12 家主流 AI 厂商与本地 Ollama/LM Studio 预设，API Key 分槽存入系统凭据库（支持环境变量回退），可按校勘/排版/看图分别绑定模型；通过 GitHub Releases + `tauri-plugin-updater`（Minisign 验签）支持应用内一键检查与安装更新。

---

## v0.2 既有说明（向后兼容）

打开 macOS 应用包后，选择「导入 PDF」，填写书名和原 PDF 页码，再创建项目。留空表示选中整本。点击「送选页识别」会将所选页面按批次送往 PaddleOCR-VL-1.8。

首次识别前，从 Bitwarden 复制 Access Token 到「OCR 凭据」。客户端将凭据存入系统凭据库。重开时会恢复最近项目、当前页和已保存的校对稿，然后续查该项目中尚未收回的 OCR 任务。请保留原 PDF 路径，原页预览从该文件读取。已完成识别的书可离线校对和导出。

## 批量出书（v0.2）

1. 打开「任务中心」，选择新任务的排向。可以只导出横排、只导出竖排或两者都导出。每本书还会生成分章 Markdown ZIP、校对清单和 `report.json`。
2. 点击「添加多本 PDF」一次选取多份原稿。新 PDF 默认处理整本，书名取文件名。需要自定书名、选取部分原页或复用校对稿时，在校对窗口先创建或打开项目，然后在任务中心点「加入当前项目」。同一队列按 PDF 的内容指纹和选页组合去重。
3. 点击「更改目录」选定成品位置，再点「开始队列」。默认位置是应用数据目录下的 `exports/`，点「打开目录」即可查看。加入操作本身不会启动新书识别。运行时会把未完成批次需要识别的选页发送给 PaddleOCR，完整的本地项目无需凭据即可离线排版。
4. 查看各行状态。队列依次处理各书，一本失败后继续下一本。「暂停队列」会等待已发出的批次或正在生成的成品完成。运行中关闭应用，下次启动自动续跑。主动暂停后会保持暂停。失败的书可先修复原文件、网络或凭据，再点「重试」和「开始队列」。
5. 「成品」打开对应文件夹。「校对」打开项目，可用「上一疑页」「下一疑页」循环定位上次检查标记的页面。手工校对后点「重新排版」和「开始队列」生成新版本。重新排版沿用原排向并保留旧文件夹。「移出」仅删除队列记录。如果要更换排向，移出后从校对窗口重新加入同一项目。

**并发与恢复**　按每批最多 24 页拆分，同书不同批次并行，默认并发上限为 4，可调为 1 到 8。成功后从一批逐轮翻倍，限流或暂时断网会降低并发并等待，恢复后逐步增加。临时错误最多自动重试三次，默认分别等待 2、4、8 秒，服务端要求更久时遵从其秒数，超过 900 秒则提示人工处理。已接受的任务沿用原编号，提交结果不明确时通过批次编号查找云端任务。若云端无法确认，软件会保留现场并停止该书，不会盲目重传。服务端明确标记失败的任务可能需要在服务平台排查。系统凭据库独立保管 OCR 密钥。

**校对清单**　自动比对导出的原页锚点和选页顺序，检查章节结构、EPUB 书内注号和插图引用。提示空稿、圈号不连续、疑似标题错误、插图缺失等。在文字较少的页上做缩略图黑带检测。插画、封面、刻意跳号均可能触发提示。清单不表示逐字准确率。当前仅预留 `src/review.rs` 中的 `ReviewProvider` 接口，未启用任何外部 LLM。后续提供商只能为疑页返回原文、建议和理由，现有流程不会自动改稿。


## 校对与重排

在左侧缩放并对照原页，在右侧修改 OCR 文字。修改会自动保存。校对区顶部显示上一页末尾，接段选项作用于本页开头，跟随项目保存。

- 「自动接段」根据标点、标题、版面和注号判断是否延续上一页。漏选的页面、空页、图表和新章节会隔开正文。
- 「接上一段」用于把相邻两页的普通正文或注文接回同一段。「另起一段」可阻止自动合并。原 PDF、OCR 稿和逐页校对稿保留原页边界。
- 五言、七言诗按诗句分行，保留手动换行和注文。识别不准时可直接在校对稿分行，用空行分段。导出时会从本地识别结果补入遗漏的页脚注文，放在相应章节末尾。能唯一匹配的诗注及明确的数字上标可跳转。

从书名旁选择「横排 EPUB」或「竖排 EPUB」，再点「导出 EPUB」。排向按书保存，保留繁简原字。阅读器可通过书内目录按章阅读，通过支持原书页码列表的阅读器定位到原页。

「导出 Markdown」生成 ZIP 包。解压后从 `index.md` 打开目录，章节在 `chapters/`，插图在 `images/`。网站导入时保留相对路径和诗行末尾的两个空格。渲染器需支持 Markdown 硬换行及经过清理的 HTML 页码锚点、上标、合并单元格表格。网站的横竖排、字号、行距由样式表控制。

## 命令行

在项目根目录运行以下示例。将 `book` 替换为含有 `project.json` 的项目目录。省略排向参数时沿用项目保存的设置。

```sh
target/debug/telysta-scribe open book
target/debug/telysta-scribe export-epub book horizontal.epub --horizontal
target/debug/telysta-scribe export-epub book vertical.epub --vertical
target/debug/telysta-scribe export-markdown book chapters.zip
# 仅离线导出已有识别稿的项目，同时生成横竖两版
target/debug/telysta-scribe batch-export output book1 book2
```

## 本地构建

- macOS 运行 `sh scripts/bundle-macos.sh`，应用位于 `dist/TelystaScribe.app`。
- Windows 11 x64 在 Rust MSVC 环境运行 `cargo build --locked`，再运行 `python scripts/setup-pdfium.py`，随后打开 `target\debug\telysta-scribe.exe`。
- 使用 `cargo test --locked` 检查选页、恢复、校对稿、接段、诗行、注文及导出规则。

## 离线验收

在 macOS 项目根目录执行。常规测试覆盖队列落盘、暂停、失败隔离、限流退避、并发恢复、候选校勘建议与排版规则。压力脚本创建并清理临时项目，默认导出 20 本各 500 页的合成书，不调用 OCR。

```sh
cargo test --offline --locked
python3 scripts/stress-export.py dist/TelystaScribe.app/Contents/MacOS/TelystaScribe
```

可选的真实样书回放测试需要指定已有项目父目录，至少包含两份不同的整书项目、可访问的原 PDF、分批任务回执和本地 JSONL，测试数据需为未二次拆分的完整批次。测试在临时目录重建项目，禁用网络凭据，只核对原始 OCR 文字，不会改写原校对稿。将示例路径替换为实际目录。

```sh
TELYSTA_PDFIUM_PATH="$PWD/target/debug/libpdfium.dylib" \
TELYSTA_REPLAY_ROOT="/path/to/projects" \
cargo test --offline --locked real_pdfs_multi_import -- --ignored --nocapture
```

