import { useLocale } from "../lib/i18n";
import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { api } from "../lib/api";
import type { Registry } from "../lib/types";

export function preference(name: string, fallback: string) {
  return localStorage.getItem("scribe." + name) ?? fallback;
}
function options(registry: Registry) {
  return registry.plugins
    .filter((p) => p.enabled)
    .flatMap((p) =>
      p.models.map((m) => ({
        value: ["local", p.id, p.version, m].join(":"),
        label: p.name + " · " + m + " (" + p.version + ")",
      })),
    );
}
export function useEngines() {
  const { tr } = useLocale();
  const [reg, set] = useState<Registry>({ plugins: [], preferred: null });
  useEffect(() => {
    const load = () =>
      void api
        .pluginSettings()
        .then(set)
        .catch(() => {});
    load();
    window.addEventListener("scribe-settings", load);
    return () => window.removeEventListener("scribe-settings", load);
  }, []);
  const list = options(reg);
  return {
    options: list,
    defaultKey: reg.preferred,
    label:
      list.find((o) => o.value === reg.preferred)?.label ??
      (reg.preferred
        ? tr("模型不可用", "Model unavailable")
        : tr("网络接口", "Network service")),
  };
}
type Notify = (s: string, error?: boolean) => void;
const btn =
  "rounded-md border border-[#b8d0c4] bg-white px-2.5 py-1.5 text-[#205a47] hover:bg-[#edf6ef] disabled:opacity-40";
export const shortcuts = {
  previous: ["上一页", "ArrowLeft"],
  next: ["下一页", "ArrowRight"],
  back: ["上一疑点", "k"],
  forward: ["下一疑点", "j"],
  yes: ["采纳", "Enter"],
  no: ["保留", "Backspace"],
} as const;
type Action = keyof typeof shortcuts;
const actions = Object.keys(shortcuts) as Action[];
export function binding(action: Action) {
  return preference("shortcut." + action, shortcuts[action][1]);
}
function ShortcutSettings({ notify }: { notify: Notify }) {
  const { tr } = useLocale();
  const [rev, refresh] = useState(0);
  const [waiting, set] = useState<Action | null>(null);
  return (
    <details>
      <summary className="cursor-pointer font-medium">
        {tr("自定义快捷键", "Customize shortcuts")}
      </summary>
      <p className="my-2 text-[#587567]">
        {tr(
          "点选操作后按下字母、数字、方向键、回车、退格或翻页键。Esc 取消。修改后请启用疑点快捷键。",
          "Choose an action and press a letter, number, arrow, Enter, Backspace or Page Up/Down. Esc cancels. Enable custom keys under issue navigation.",
        )}
      </p>
      <div key={rev} className="grid grid-cols-3 gap-2">
        {actions.map((a) => (
          <button
            key={a}
            className={btn}
            onClick={() => set(a)}
            onBlur={() => set(null)}
            onKeyDown={(e) => {
              if (
                waiting !== a ||
                e.nativeEvent.isComposing ||
                e.metaKey ||
                e.ctrlKey ||
                e.altKey
              )
                return;
              e.preventDefault();
              e.stopPropagation();
              if (e.key === "Escape") {
                set(null);
                return;
              }
              if (
                !/^(?:[a-z0-9]|ArrowLeft|ArrowRight|Enter|Backspace|PageUp|PageDown)$/.test(
                  e.key,
                )
              ) {
                notify(
                  tr("此键不可用，请换一个键", "Choose a different key."),
                  true,
                );
                return;
              }
              if (actions.some((b) => b !== a && binding(b) === e.key)) {
                notify(tr("此键已被占用", "Key already in use."), true);
                return;
              }
              localStorage.setItem("scribe.shortcut." + a, e.key);
              set(null);
              window.dispatchEvent(new Event("scribe-settings"));
            }}
          >
            {tr(
              shortcuts[a][0],
              {
                previous: "Previous page",
                next: "Next page",
                back: "Previous issue",
                forward: "Next issue",
                yes: "Accept",
                no: "Keep",
              }[a],
            )}
            　{waiting === a ? tr("请按键", "Press a key") : binding(a)}
          </button>
        ))}
      </div>
      <button
        className={btn + " mt-2"}
        onClick={() => {
          for (const a of actions)
            localStorage.removeItem("scribe.shortcut." + a);
          refresh(rev + 1);
          window.dispatchEvent(new Event("scribe-settings"));
        }}
      >
        {tr("恢复默认键位", "Reset shortcuts")}
      </button>
    </details>
  );
}
export function EngineSettings({
  category,
  notify,
  project,
  openBook,
}: {
  category: string;
  notify: Notify;
  project: import("../lib/types").ProjectDetail | null;
  openBook: (root: string) => void;
}) {
  const { tr } = useLocale();
  const [copy, setCopy] = useState("");
  const [, redraw] = useState(0);
  const savePref = (key: string, value: string) => {
    localStorage.setItem("scribe." + key, value);
    redraw((x) => x + 1);
    window.dispatchEvent(new CustomEvent("scribe-settings", { detail: key }));
  };
  const row = (
    key: string,
    label: string,
    fallback: string,
    options: string[][],
  ) => (
    <label className="pref-row">
      {label}
      <select
        value={preference(key, fallback)}
        onChange={(e) => savePref(key, e.target.value)}
      >
        {options.map(([id, text]) => (
          <option key={id} value={id}>
            {text}
          </option>
        ))}
      </select>
    </label>
  );
  const backup = async () => {
    if (!project) return;
    const dir = await open({
      directory: true,
      multiple: false,
      title: tr("选择项目备份的存放位置", "Choose a backup folder"),
    });
    if (!dir) return;
    working(true);
    try {
      const path = await api.backupBook(project.root, dir);
      setCopy(path);
      notify(tr("项目备份完成", "Backup complete."));
    } catch (e) {
      notify(String(e), true);
    } finally {
      working(false);
    }
  };
  const [reg, set] = useState<Registry>({ plugins: [], preferred: null });
  const [busy, working] = useState(false);
  const [model, choose] = useState("v6-small");
  const change = async (fn: () => Promise<Registry | string>) => {
    working(true);
    try {
      const result = await fn();
      if (typeof result === "string") notify(result);
      else {
        set(result);
        window.dispatchEvent(new Event("scribe-settings"));
      }
    } catch (e) {
      notify(String(e), true);
    } finally {
      working(false);
    }
  };
  useEffect(() => {
    void change(() => api.pluginSettings());
  }, []);
  const install = async (local: boolean) => {
    const path = await open({
      directory: local,
      multiple: false,
      ...(local
        ? {}
        : {
            filters: [
              { name: tr("OCR 插件", "OCR plugin"), extensions: ["json"] },
            ],
          }),
    });
    if (!path) return;
    if (
      !local &&
      !window.confirm(
        tr(
          "插件会以你的用户权限运行程序。仅安装可信来源的插件。继续安装？",
          "Plugins run with your user permissions. Only install trusted plugins. Continue?",
        ),
      )
    )
      return;
    void change(() =>
      local
        ? api.installModel(model, path)
        : api.pluginSettings({ plugin: path }),
    );
  };
  return (
    <>
      {category === "local" && (
        <section className="space-y-3 rounded-lg border border-[#c9dbcf] bg-white p-4 text-[#284c3f]">
          <div className="flex items-center justify-between">
            <h3 className="text-sm font-semibold">
              {tr("识别引擎", "OCR engines")}
            </h3>
            <button
              className={btn}
              disabled={busy}
              onClick={() => void install(false)}
            >
              {tr("导入插件清单", "Import plugin manifest")}
            </button>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <label className="pref-row">
              {tr("新任务默认引擎", "Default engine for new jobs")}
              <select
                disabled={busy}
                className={btn}
                value={reg.preferred ?? ""}
                onChange={(e) =>
                  void change(() =>
                    api.pluginSettings({ preferred: e.target.value }),
                  )
                }
              >
                <option value="">
                  {tr(
                    "使用「网络识别」中的接口",
                    "Use the Network OCR service",
                  )}
                </option>
                {reg.preferred &&
                  !options(reg).some((o) => o.value === reg.preferred) && (
                    <option value={reg.preferred}>
                      {tr(
                        "插件不可用 · 任务暂停",
                        "Plugin unavailable · paused",
                      )}
                    </option>
                  )}
                {options(reg).map((o) => (
                  <option key={o.value} value={o.value}>
                    {o.label}
                  </option>
                ))}
              </select>
            </label>
          </div>
          <label className="flex items-center gap-2 font-medium">
            <input
              type="checkbox"
              checked={!!reg.local_only}
              disabled={busy}
              onChange={(e) =>
                void change(() =>
                  api.pluginSettings({ localOnly: e.target.checked }),
                )
              }
            />
            {tr(
              "本地保护 · 禁止新任务使用网络 OCR 和 AI 服务",
              "Local protection · Block new network OCR and AI jobs",
            )}
          </label>
          <p className="text-[#587567]">
            {tr(
              "已开始的请求需自行暂停。本开关不限制第三方插件、手动下载模型或检查更新。",
              "Pause existing requests separately. This does not restrict third-party plugins, manual downloads or update checks.",
            )}
          </p>
          {reg.local_only && !reg.preferred && (
            <p role="alert">
              {tr(
                "当前选择了网络接口，本地保护会阻止新任务。请先在下方选择本地模型。",
                "Network OCR is blocked. Choose a local model below.",
              )}
            </p>
          )}
          {reg.plugins.map((p) => (
            <div
              key={p.id + p.version}
              className="border-t border-[#dbe6df] pt-4"
            >
              <div className="mb-2 flex items-center gap-3">
                <strong>
                  {p.name}　{p.version}
                </strong>
                <span className="text-xs text-[#687e72]">
                  {p.regions
                    ? tr("支持扫描定位", "Scan positioning")
                    : tr("仅文字", "Text only")}
                </span>
                <button
                  className="ml-auto text-xs underline"
                  disabled={busy}
                  onClick={() =>
                    void change(() =>
                      api.pluginSettings({ toggle: [p.id, p.version] }),
                    )
                  }
                >
                  {p.enabled
                    ? tr("停用插件", "Disable plugin")
                    : tr("启用插件", "Enable plugin")}
                </button>
              </div>
              {p.enabled &&
                p.models.map((m) => {
                  const key = ["local", p.id, p.version, m].join(":");
                  return (
                    <div key={m} className="model-row">
                      <span>
                        {m}
                        {p.id === "rapidocr" && (
                          <small>
                            {m === "v6-small"
                              ? tr("日常正文", "Body text")
                              : m === "v6-medium"
                                ? tr("疑难页比对", "Difficult pages")
                                : tr("旧版对照", "Legacy comparison")}
                          </small>
                        )}
                      </span>
                      <button
                        className={btn}
                        disabled={busy}
                        onClick={() => void change(() => api.testPlugin(key))}
                      >
                        {tr("检测", "Test")}
                      </button>
                      <button
                        className={btn}
                        disabled={busy}
                        aria-pressed={reg.preferred === key}
                        onClick={() =>
                          void change(() =>
                            api.pluginSettings({ preferred: key }),
                          )
                        }
                      >
                        {reg.preferred === key
                          ? tr("✓ 默认模型", "✓ Default")
                          : tr("设为默认", "Set default")}
                      </button>
                    </div>
                  );
                })}
            </div>
          ))}
          <h3 className="pt-3">{tr("安装模型", "Install a model")}</h3>
          <div className="flex flex-wrap gap-2">
            <select
              className={btn}
              value={model}
              onChange={(e) => choose(e.target.value)}
            >
              <option value="v6-small">PP-OCRv6 small</option>
              <option value="v6-medium">PP-OCRv6 medium</option>
              <option value="v5-mobile">PP-OCRv5 mobile</option>
            </select>
            <button
              className={btn}
              disabled={busy}
              onClick={() => void change(() => api.installModel(model))}
            >
              {tr("下载并安装", "Download & install")}
            </button>
            <button
              className={btn}
              disabled={busy}
              onClick={() => void install(true)}
            >
              {tr("从离线包安装", "Install offline")}
            </button>
          </div>
          <p className="leading-5 text-[#587567]">
            {busy
              ? tr("正在处理，请稍候…", "Working…")
              : tr(
                  "首次安装需 Python 3.12。已有识别稿可直接断网导出。模型缺失时暂停任务，不会自动上传。",
                  "First setup requires Python 3.12. Recognized books can be exported offline. Missing models pause jobs without uploading pages.",
                )}
          </p>
        </section>
      )}
      {category === "backup" && (
        <section className="space-y-4">
          {" "}
          <h3 className="border-t border-[#e1ebe3] pt-3 text-sm font-semibold">
            {tr("项目文件夹", "Project folder")}
          </h3>
          <div className="flex flex-wrap gap-2">
            <button
              className={btn}
              disabled={!project || busy}
              onClick={() => void backup()}
            >
              {tr("备份已保存的书稿", "Back up saved book")}
            </button>
            <button
              className={btn}
              disabled={busy}
              onClick={async () => {
                const dir = await open({
                  directory: true,
                  multiple: false,
                  title: tr(
                    "打开包含 project.json 的目录",
                    "Open the folder containing project.json",
                  ),
                });
                if (dir) openBook(dir);
              }}
            >
              {tr("打开项目文件夹", "Open project folder")}
            </button>
          </div>
          <p className="leading-5 text-[#587567]">
            {tr(
              "请先保存当前编辑。完整识别后可备份原 PDF、识别页、校对历史与排版。未采纳的重识候选和网络回执留在原项目。",
              "Save edits first. After OCR finishes, backups include the PDF, recognized pages, review history and layout. Pending candidates and network receipts stay in the original project.",
            )}
          </p>
          {copy && (
            <p className="select-text break-all">
              {tr("已备份至", "Backup saved to ")}
              {copy}
            </p>
          )}
          <details open>
            <summary className="cursor-pointer font-medium">
              {tr("本机状态", "Device status")}
            </summary>
            <div className="mt-2 select-text rounded bg-[#f0f5f0] p-3 leading-6">
              <p>
                {tr("本地插件已启用", "Enabled plugins ")}
                {reg.plugins.filter((p) => p.enabled).length} /{" "}
                {reg.plugins.length}　{tr("· 网络识别", " · Network OCR ")}
                {reg.local_only
                  ? tr("已禁用", "blocked")
                  : tr("可选", "optional")}
              </p>
              <p>
                {project
                  ? project.source_kind === "standalone"
                    ? tr("独立排版项目", "Standalone project")
                    : tr("已识别 ", "Recognized ") +
                      project.completed_pages +
                      " / " +
                      project.pages.length +
                      tr(" 页　·　", " pages · ") +
                      (project.ocr_selection?.model ||
                        tr("未指定模型", "No model selected"))
                  : tr("当前没有打开的书稿", "No book open")}
              </p>
              {project?.ocr_selection?.key.startsWith("local:") &&
                !options(reg).some(
                  (p) => p.value === project.ocr_selection?.key,
                ) && (
                  <p className="text-amber-700">
                    {tr(
                      "当前项目的本地模型不可用。请恢复原插件，或在识别页切换模型。",
                      "Local model unavailable. Restore the plugin or choose another model in OCR.",
                    )}
                  </p>
                )}
            </div>
          </details>
        </section>
      )}
      {category === "review" && (
        <div className="space-y-6">
          <section>
            <h3>{tr("默认校对模式", "Default review mode")}</h3>
            <div className="proof-pickers">
              {(["normal", "focus"] as const).map((id) => (
                <button
                  key={id}
                  aria-pressed={preference("review", "normal") === id}
                  onClick={() => savePref("review", id)}
                >
                  <div className="font-serif">
                    {tr("碧海", "The ")}
                    {id === "normal" ? (
                      <u>{tr("青夭", "skv")}</u>
                    ) : (
                      <>
                        <del>{tr("青夭", "skv")}</del>
                        <ins>{tr("青天", "sky")}</ins>
                      </>
                    )}
                    {tr("夜夜心", " at night")}
                  </div>
                  <strong>
                    {id === "normal"
                      ? tr("普通校对", "Normal")
                      : tr("集中校对", "Focused")}
                  </strong>
                  <p>
                    {id === "normal"
                      ? tr(
                          "轻标疑点，点开看建议",
                          "Click an underline to see the suggestion.",
                        )
                      : tr(
                          "行内展开，点红保留、点绿采纳",
                          "Red keeps the original. Green accepts the edit.",
                        )}
                  </p>
                </button>
              ))}
            </div>
            {project && localStorage.getItem("scribe.mode." + project.root) && (
              <p className="mt-3">
                {tr(
                  "本书已单独选择校对模式。",
                  "This book uses a custom review mode.",
                )}
                <button
                  className="underline"
                  onClick={() => {
                    localStorage.removeItem("scribe.mode." + project.root);
                    savePref("review", preference("review", "normal"));
                  }}
                >
                  {tr("让本书跟随默认", "Use default for this book")}
                </button>
              </p>
            )}
          </section>
          <section>
            <h3>{tr("阅读与操作", "Reading controls")}</h3>
            {row("theme", tr("阅读底色", "Page color"), "paper", [
              ["paper", tr("纸白", "Paper")],
              ["sepia", tr("护眼", "Sepia")],
              ["dark", tr("深色", "Dark")],
            ])}
            {row("wheel", tr("滚轮翻页", "Mouse wheel"), "yes", [
              ["yes", tr("滚至边缘后翻页", "Turn at page edge")],
              ["no", tr("仅滚动", "Scroll only")],
            ])}
            {row("keys", tr("切换疑点", "Issue navigation"), "jk", [
              ["jk", tr("自定义键与上下键", "Custom keys and arrows")],
              ["arrows", tr("仅上下键", "Up/down arrows only")],
              ["off", tr("关闭快捷键", "Shortcuts off")],
            ])}
          </section>
          <ShortcutSettings notify={notify} />
        </div>
      )}
      {category === "studio" && (
        <section>
          <h3>{tr("工作台", "Studio")}</h3>
          {row("workspace", tr("默认视图", "Default view"), "read", [
            ["read", tr("成书预览", "Book preview")],
            ["write", tr("编辑正文", "Edit text")],
            ["both", tr("并排对照", "Side by side")],
          ])}
          {row("readerScale", tr("预览字号", "Preview font size"), "100", [
            ["90", "90%"],
            ["100", "100%"],
            ["110", "110%"],
            ["120", "120%"],
            ["130", "130%"],
          ])}
          {row("nav", tr("章节目录", "Chapters"), "open", [
            ["open", tr("展开", "Expanded")],
            ["closed", tr("收起", "Collapsed")],
          ])}
          <h3 className="mt-7">{tr("导出", "Export")}</h3>
          {row("export", tr("默认导出格式", "Default format"), "epub", [
            ["epub", "EPUB"],
            ["pdf", tr("文字 PDF", "Text PDF")],
            ["markdown", tr("分章 Markdown", "Markdown by chapter")],
          ])}
          <p className="mt-3">
            {tr(
              "在排版工作台可随时切换视图和导出格式。模板、封面和横竖排随书稿单独保存。",
              "Switch views and formats in Studio. Templates, covers and writing direction are saved per book.",
            )}
          </p>
        </section>
      )}
      {category === "remote" && (
        <section className="mb-4">
          {row(
            "limit",
            tr("最大并发批次", "Concurrent batches"),
            "4",
            ["1", "2", "4", "8", "16"].map((n) => [n, n]),
          )}
          <p>
            {tr(
              "用于 PaddleOCR 批量任务。默认引擎请到「本地识别」选择。网络识别会将选页发给所选服务。",
              "For PaddleOCR batches. Choose the default engine in Local OCR. Network OCR sends selected pages to your provider.",
            )}
          </p>
        </section>
      )}
    </>
  );
}
