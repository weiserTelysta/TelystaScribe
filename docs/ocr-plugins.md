# 本地 OCR 与插件开发

## 使用已有书稿

在设置里选择「打开项目文件夹」，选含有 `project.json` 的目录。已识别稿可以直接校对并导出 EPUB 和分章 Markdown。导出重排 PDF 需要本机安装 Chrome、Chromium 或 Edge。在 macOS 上会查找「应用程序」目录中的 Chrome 和 Edge。

## 识别新书

1. 在「设置 → 本地识别与插件」中安装模型，首次安装需 Python 3.12。可联网下载或选择包含 `weights/` 和 `whl/` 的本机离线包。离线包中的 Python wheel 应匹配处理器、系统和 Python 版本。安装器验证模型 SHA-256。
2. 点击「检测」，选择「新任务默认引擎」。建议先用 v6-small，选取疑难页对比 v6-medium。单本书可在识别页选择引擎，已识别页不会被批量覆盖。
3. 需要断网使用时可打开「本地保护」。它阻止新启动的桌面网络 OCR、AI 校对、结构建议、连接测试以及统一识别路径的网络任务。已开始的任务需另外暂停。第三方插件、单独发起的下载、软件更新及旧版显式云端命令不受这个开关约束。
4. 点击「重识比对」只处理一页。确认候选文字后才作为校对稿保存。若已有未处理候选，先使用原引擎取回，确认或归档后再换引擎。云端回执不确定时请核实原任务，避免重复计费。

可通过不同版本号并行安装插件。切换默认插件仅影响新任务。旧任务需要对应的版本、模型与相同的服务配置。无法匹配时任务暂停。停用插件保留已有的 OCR 和人工修改。

## 本地进程协议 1

只安装可信清单。插件以当前用户的权限运行，宿主会清理环境变量并保留基本路径、用户目录、临时目录和语言等运行所需的信息。插件本身没有操作系统沙箱。不要在清单、参数、日志或项目里放密钥。

以下为清单示例。请改为实际程序路径。清单可用相对于清单目录的程序路径，脚本参数建议使用绝对路径。

```json
{
  "protocol": 1, "id": "sample", "name": "Example OCR", "version": "1.0",
  "executable": "/usr/local/bin/python3",
  "args": ["-I", "/absolute/path/worker.py"],
  "models": ["print"], "regions": true, "enabled": true
}
```

标识、版本和模型名使用 ASCII 字母、数字、点、连字符和下划线，长度 1–90。引擎键为 `local:sample:1.0:print`。协议 1 固定使用本地常驻子进程，单次一页，按次序同步响应。网络服务使用内置适配器。异步回执由 Paddle 适配器管理。

标准输入和标准输出均为 UTF-8 JSONL。每个请求须返回一行 JSON 并刷新输出。日志不要写入标准输出。页码按原 PDF 从 1 开始。图片为纯 Base64 编码的 PNG。示例中省略了完整图片字节。

```json
{"protocol":1,"page":7,"model":"print","png":"iVBORw0KGgo…"}
{"protocol":1,"page":7,"text":"春日","regions":[{"text":"春日","bounds":[0.1,0.12,0.5,0.18],"confidence":0.97,"kind":"title"}],"warnings":[]}
```

- `text` 可为 Markdown。空白页返回空串。空白检测图也应返回有效应答。识别失败请以非零状态退出，避免把错误保存成正文。
- `regions` 可省略。按阅读顺序返回，坐标从原图左上角起算，依次为左、上、右、下，范围 0 到 1。置信度也是 0 到 1。宿主只在能可靠定位时画框。
- 每行响应含换行至多 8 MiB，单页等待上限 180 秒。超限、错误页码或异常退出保留已完成页。插件没有文件写入协议，当前内置本地模型输出文字和坐标，不提取独立插图。

## 本地开发与验证

```sh
cargo build --release --locked --offline
bin=target/release/telysta-scribe
python3.12 plugins/rapidocr/install.py "$HOME/ScribeOCR" --model v6-small
"$bin" plugin-install "$HOME/ScribeOCR/plugin.json"
"$bin" plugin-check local:rapidocr:3.10.1:v6-small
"$bin" scan sample.pdf ./my-book '1-24' local:rapidocr:3.10.1:v6-small
"$bin" recognize ./my-book
"$bin" structure ./my-book
"$bin" export-epub ./my-book ./book.epub --horizontal
"$bin" export-markdown ./my-book ./book.zip
"$bin" export-pdf ./my-book ./book.pdf
"$bin" backup ./my-book ./backups
python3 scripts/test-ocr-plugin.py "$bin" sample.pdf
```

扫描需要配置 PDFium，macOS 源码构建可将 `TELYSTA_PDFIUM_PATH` 设为 `$PWD/src-tauri/resources/libpdfium.dylib`。备份的父目录要已存在。兼容性测试需要至少 24 页的 PDF，使用临时数据目录。它检查第 24 页故障、插件缺失、换模型仅补缺页、保留人工修改与无模型导出。可将 `scripts/test-ocr-plugin.py` 中的 `worker()` 作为最小示例。实际 ONNX 实现在 `plugins/rapidocr/worker.py`。
