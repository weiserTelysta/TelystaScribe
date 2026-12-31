import { useLocale } from "../lib/i18n";
import { useState, useRef, useEffect } from "react";
import { api } from "../lib/api";
import type { BookMeta, BookStudioState, ProjectDetail } from "../lib/types";
type Layout = Pick<BookMeta, "profile" | "writing_mode" | "typography"> & {
  css: string;
};
type Props = {
  studio: BookStudioState;
  project: ProjectDetail;
  refresh: () => Promise<void>;
  notify: (message: string, error?: boolean) => void;
};
const button =
  "border rounded border-[#c6d4cb] bg-white hover:bg-[#e8f0eb] px-2 py-1 disabled:opacity-50";
const storageKey = "scribe.studio-presets";
function presets(): Record<string, Layout> {
  try {
    return JSON.parse(localStorage.getItem(storageKey) ?? "{}") ?? {};
  } catch {
    return {};
  }
}
export function StudioTools({ studio, project, refresh, notify }: Props) {
  const { tr } = useLocale();
  const [name, setName] = useState("");
  const [templates, setTemplates] = useState(presets);
  const dialog = useRef<HTMLDialogElement>(null);
  const [scan, url] = useState("");
  const [pg, page] = useState(1);
  const [turns, rotate] = useState(0);
  const [margins, crop] = useState([0, 0, 0, 0]);
  const [busy, working] = useState(false);
  const [history, list] = useState<
    Awaited<ReturnType<typeof api.layoutHistory>>
  >([]);
  const [id, setId] = useState("");
  const root = project.root;
  const run = async (fn: () => Promise<void>) => {
    working(true);
    try {
      await fn();
    } catch (e) {
      notify(String(e), true);
    } finally {
      working(false);
    }
  };
  useEffect(() => {
    setId("");
    list([]);
    page(1);
  }, [root]);
  const apply = async (t: Layout) => {
    await api.saveBookMeta(root, {
      ...studio.meta,
      profile: t.profile,
      writing_mode: t.writing_mode,
      typography: t.typography,
    });
    await api.saveThemeCss(root, t.css);
    await refresh();
  };
  const load = async (n: number) => {
    if (!Number.isInteger(n) || n < 1 || n > project.page_count)
      throw Error(tr("原页超出范围", "Page out of range"));
    url("");
    const img = await api.renderPdfPagePng(root, n);
    url(img);
    page(n);
    if (!dialog.current?.open) dialog.current?.showModal();
  };
  const [l, t, r, b] = margins;
  return (
    <div className="space-y-2 rounded-md border border-[#d7e5db] bg-[#f7faf7] p-2 text-[11px] text-[#234735]">
      {project.source_kind !== "standalone" && (
        <button
          className={button}
          disabled={busy}
          onClick={() => void run(() => load(pg))}
        >
          {tr("选取原页作封面", "Use a scan as cover")}
        </button>
      )}
      <dialog
        ref={dialog}
        className="m-auto rounded-xl p-5 shadow-xl backdrop:bg-black/40"
      >
        <div className="mb-4 flex items-center justify-between">
          <b className="text-sm">
            {tr("编辑封面 · 保留原 PDF", "Edit cover · Original PDF preserved")}
          </b>
          <button className={button} onClick={() => dialog.current?.close()}>
            {tr("关闭", "Close")}
          </button>
        </div>
        <div className="flex items-center gap-7">
          <div className="grid h-[52vh] w-[52vh] place-items-center overflow-hidden bg-[#ecf0ec]">
            {scan && (
              <img
                src={scan}
                className="max-h-[51vh] max-w-[51vh]"
                style={{
                  transform: "rotate(" + turns * 90 + "deg)",
                  clipPath:
                    "inset(" + [t, r, b, l].map((v) => v + "%").join(" ") + ")",
                }}
              />
            )}
          </div>
          <div className="space-y-4">
            <label className="flex items-center gap-2">
              {tr("原页", "Page")}
              <input
                className={button + " w-20"}
                type="number"
                defaultValue={pg}
                min={1}
                max={project.page_count}
                onBlur={(e) => {
                  if (Number(e.currentTarget.value) !== pg)
                    void run(() => load(Number(e.target.value)));
                }}
              />
            </label>
            {[
              tr("左", "Left"),
              tr("上", "Top"),
              tr("右", "Right"),
              tr("下", "Bottom"),
            ].map((title, i) => (
              <label key={title} className="block">
                {title}
                {tr("侧裁去", " crop ")}
                {margins[i]}%
                <input
                  className="block"
                  type="range"
                  min="0"
                  max="45"
                  value={margins[i]}
                  onChange={(e) =>
                    crop(
                      margins.map((v, k) =>
                        i === k ? Number(e.target.value) : v,
                      ),
                    )
                  }
                />
              </label>
            ))}
            <button className={button} onClick={() => rotate((turns + 1) % 4)}>
              {tr("旋转 90°", "Rotate 90°")}
            </button>
            <button
              disabled={busy || !scan}
              className="block rounded bg-[#20543e] px-3 py-2 text-white"
              onClick={() =>
                void run(async () => {
                  await api.scanCover(root, pg, margins, turns);
                  await refresh();
                  dialog.current?.close();
                })
              }
            >
              {tr("使用封面", "Apply cover")}
            </button>
          </div>
        </div>
      </dialog>
      <details>
        <summary className="cursor-pointer">
          {tr("复用排版与恢复历史", "Styles and history")}
        </summary>
        <div className="mt-2 flex gap-1">
          <input
            className="min-w-0 flex-1 border p-1"
            value={name}
            placeholder={tr("我的样式名称", "Style name")}
            onChange={(e) => setName(e.target.value)}
          />
          <button
            className={button}
            disabled={!name.trim()}
            onClick={() => {
              const { profile, writing_mode, typography } = studio.meta;
              const next = {
                ...templates,
                [name.trim()]: {
                  profile,
                  writing_mode,
                  typography,
                  css: studio.theme_css,
                },
              };
              localStorage.setItem(storageKey, JSON.stringify(next));
              setTemplates(next);
              setName("");
            }}
          >
            {tr("保存样式", "Save style")}
          </button>
        </div>
        <div className="my-2 flex flex-wrap gap-1">
          {Object.entries(templates).map(([key, t]) => (
            <button
              disabled={busy}
              className={button}
              key={key}
              onClick={() => void run(() => apply(t))}
            >
              {tr("应用 ·", "Apply · ")}
              {key}
            </button>
          ))}
        </div>
        <button
          className={button}
          disabled={busy}
          onClick={() =>
            void run(async () => {
              const h = await api.layoutHistory(root);
              list(h);
              setId(h[0]?.id ?? "");
              if (!h.length) notify(tr("暂无排版历史", "No layout history"));
            })
          }
        >
          {tr("查看排版历史", "View history")}
        </button>
        {history.length > 0 && (
          <>
            <select
              className="my-2 w-full border p-1"
              value={id}
              onChange={(e) => setId(e.target.value)}
            >
              {history.map((h) => (
                <option key={h.id} value={h.id}>
                  {new Date(Number(h.id) / 1e6).toLocaleString()} {h.label} ·{" "}
                  {h.overrides} {tr("项调整", " changes")}
                </option>
              ))}
            </select>
            <button
              className={button}
              disabled={!id || busy}
              onClick={() =>
                void run(async () => {
                  if (
                    !window.confirm(
                      tr(
                        "恢复书目、封面、目录结构、样式和独立书稿章节？当前排版将保存为新快照。",
                        "Restore metadata, cover, contents, styles and standalone chapters? The current layout will be saved as a snapshot.",
                      ),
                    )
                  )
                    return;
                  list(await api.layoutHistory(root, id));
                  await refresh();
                })
              }
            >
              {tr("恢复所选排版", "Restore layout")}
            </button>
          </>
        )}
      </details>
    </div>
  );
}
