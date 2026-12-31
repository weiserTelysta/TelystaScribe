import { useLocale } from "../lib/i18n";
import { Fragment, useEffect, useRef, useState, type WheelEvent } from "react";
import { api } from "../lib/api";
import type { Change, ReviewState, Suggestion } from "../lib/types";
import { useEngines } from "./EngineSettings";

export interface Mark {
  page: number;
  s: Suggestion;
  key: string;
  start: number;
  end: number;
  old: string;
  next: string;
  continued: boolean;
}
export function pageMarks(state: ReviewState, n: number, text: string): Mark[] {
  const marks: Mark[] = [];
  for (const page of [n - 1, n]) {
    for (const s of state.ai_suggestions?.[String(page)] ?? []) {
      const a = s.anchor,
        continued = page !== n;
      if (continued && !a?.second) continue;
      const old = continued ? a!.second : a?.first || s.original;
      if (!old) continue;
      const start = continued
        ? text.length - text.trimStart().length
        : a?.second
          ? text.trimEnd().length - old.length
          : text.indexOf(old);
      if (
        start < 0 ||
        !text.startsWith(old, start) ||
        (!a?.second && text.lastIndexOf(old) !== start)
      )
        continue;
      const split = Array.from(a?.first || s.original).length;
      const next = a?.second
        ? Array.from(s.replacement)
            .slice(continued ? split : 0, continued ? undefined : split)
            .join("")
        : s.replacement;
      marks.push({
        page,
        s,
        continued,
        old,
        next,
        key: JSON.stringify([page, s.original, s.replacement]),
        start,
        end: start + old.length,
      });
    }
  }
  return marks.sort((a, b) => a.start - b.start);
}
type Props = {
  text: string;
  marks: Mark[];
  focus: boolean;
  selected?: string;
  pick: (v: string) => void;
  decide: (m: Mark, yes: boolean) => void;
  edit: () => void;
  wheel: (e: WheelEvent<HTMLDivElement>) => void;
};
export function InlineReview({
  text,
  marks,
  focus,
  selected,
  pick,
  decide,
  edit,
  wheel,
}: Props) {
  const { tr } = useLocale();
  const ref = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    ref.current?.scrollIntoView({ block: "center", inline: "nearest" });
  }, [selected, focus, text]);
  let pos = 0;
  const manual = marks.map((m) => {
    if (m.start < pos) return null;
    const pre = text.slice(pos, m.start);
    pos = m.end;
    const chosen = m.key === selected,
      show = chosen || focus;
    const canApply =
      (m.s.category ?? "ocr_error") === "ocr_error" &&
      m.s.confidence !== "low" &&
      m.s.original !== m.s.replacement;
    return (
      <Fragment key={m.key}>
        {pre}
        <span
          ref={chosen ? ref : null}
          title={m.s.reason}
          className={chosen ? "rounded bg-[#fff3ce] ring-2 ring-[#e2ad52]" : ""}
        >
          {show ? (
            <>
              <button
                title={tr("保留原文 · ", "Keep original · ") + m.s.reason}
                className={
                  canApply
                    ? "rounded bg-[#ffe5df] px-0.5 text-[#a2382d] line-through"
                    : "rounded bg-amber-100"
                }
                onClick={() => decide(m, false)}
              >
                {m.old}
              </button>
              {canApply && (
                <button
                  title={tr("采纳 · ", "Accept · ") + m.s.reason}
                  className="rounded bg-[#d8f3de] px-0.5 font-semibold text-[#12613c]"
                  onClick={() => decide(m, true)}
                >
                  {m.next || tr("删除", "Delete")}
                </button>
              )}
              {m.s.anchor?.second && (
                <sup title={m.s.original + " → " + m.s.replacement}>
                  {tr("跨页", "Across pages")}
                </sup>
              )}
            </>
          ) : (
            <button
              className="decoration-amber-600 underline decoration-dotted underline-offset-4 hover:bg-amber-50"
              onClick={() => pick(m.key)}
            >
              {m.old}
            </button>
          )}
        </span>
      </Fragment>
    );
  });
  return (
    <div
      tabIndex={0}
      onWheel={wheel}
      onDoubleClick={edit}
      className="scribe-proof-text min-w-0 flex-1 overflow-auto whitespace-pre-wrap break-words bg-white px-5 py-4 font-serif text-[16px] leading-[2.05] text-[#20342b] outline-none"
      title={tr("双击进入文字编辑", "Double-click to edit")}
    >
      {manual}
      {text.slice(pos)}
    </div>
  );
}
const button =
  "rounded-md border border-[#c6d8ce] bg-white px-2 py-1 text-xs text-[#174833] hover:bg-[#f2f9f2] disabled:opacity-40";
type ToolsProps = {
  root: string;
  page: number;
  reload: (r?: ReviewState) => void;
  notify: (s: string, err?: boolean) => void;
  trial?: boolean;
  engine?: string;
  disabled: boolean;
};
export function PageTools({
  root,
  page,
  reload,
  notify,
  trial,
  engine,
  disabled,
}: ToolsProps) {
  const { tr } = useLocale();
  const choices = useEngines();
  const [selected, set] = useState("");
  const [busy, working] = useState(false);
  const [history, show] = useState<Change[] | null>(null);
  const [index, choose] = useState(0);
  const [candidate, compare] = useState<[string, string] | null>(null);
  const dialog = useRef<HTMLDialogElement>(null);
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
  const open = async () => {
    if (!trial) {
      const items = await api.history(root, page);
      if (!items.length) {
        notify(tr("本页暂无修改历史", "No edits on this page"));
        return;
      }
      show(items);
      choose(0);
    } else {
      const key = selected || engine || choices.defaultKey;
      if (
        !key?.startsWith("local:") &&
        !window.confirm(
          tr("将仅向所选服务提交原第 ", "Send only page ") +
            page +
            tr(" 页。继续？", " to the selected service?"),
        )
      )
        return;
      compare(await api.reOcrSinglePage(root, page, selected || undefined));
    }
    dialog.current?.showModal();
  };
  const close = () => {
    dialog.current?.close();
    show(null);
    compare(null);
  };
  const finish = async (accept: boolean) => {
    if (candidate) await api.finishTrial(root, page, candidate[0], accept);
    if (history && accept)
      reload(await api.restoreText(root, history[index].id, "restore"));
    if (candidate && accept) reload();
    close();
  };
  const pair = history?.[index]?.pages.find((c) => c[0] === page);
  return (
    <>
      {trial && (
        <select
          aria-label={tr("本页重识引擎", "OCR engine for this page")}
          className="max-w-32 truncate text-xs"
          disabled={busy}
          value={selected}
          onChange={(e) => set(e.target.value)}
        >
          <option value="">{tr("沿用本书引擎", "Current book engine")}</option>
          {choices.options.map((o) => (
            <option key={o.value} value={o.value}>
              {o.label}
            </option>
          ))}
          <option value="paddle_ocr">
            {tr("PaddleOCR 云端", "PaddleOCR cloud")}
          </option>
          <option value="ai_vision">{tr("AI 视觉", "AI vision")}</option>
          <option value="custom_http">HTTP</option>
        </select>
      )}
      <button
        className={button}
        disabled={busy || disabled}
        onClick={() => void run(open)}
      >
        {busy
          ? tr("处理中…", "Working…")
          : trial
            ? tr("重识比对", "Compare OCR")
            : tr("版本", "History")}
      </button>
      <dialog
        ref={dialog}
        className="m-auto w-[76vw] rounded-xl border border-[#c6d8ce] p-5 shadow-xl backdrop:bg-black/30"
      >
        <div className="mb-3 flex flex-wrap items-center justify-between gap-2 text-sm">
          <b>
            {tr("原第", "Page ")}
            {page} {tr("页 ·", " · ")}
            {trial
              ? tr("重识比对", "Compare OCR")
              : tr("校对版本", "Review history")}
          </b>
          {history && (
            <select
              value={index}
              onChange={(e) => choose(Number(e.target.value))}
            >
              {history.map((v, i) => (
                <option key={v.id} value={i}>
                  {new Date(Number(v.id) / 1e6).toLocaleString()} · {v.label} ·{" "}
                  {v.pages.length} {tr("页", " pages")}
                </option>
              ))}
            </select>
          )}
          <button className={button} onClick={close}>
            {tr("关闭", "Close")}
          </button>
        </div>
        <div className="grid grid-cols-2 gap-4 text-sm leading-7">
          {[candidate?.[0] ?? pair?.[1], candidate?.[1] ?? pair?.[2]].map(
            (t, i) => (
              <div key={i}>
                <b>
                  {i
                    ? trial
                      ? tr("候选稿", "Candidate")
                      : tr("修改后", "After")
                    : trial
                      ? tr("现有校对稿", "Current draft")
                      : tr("修改前", "Before")}
                </b>
                <div className="mt-1 h-[52vh] overflow-y-auto whitespace-pre-wrap rounded bg-[#f4f6f2] p-3 text-left">
                  {t}
                </div>
              </div>
            ),
          )}
        </div>
        <div className="mt-4 flex items-center justify-end gap-2">
          {trial && (
            <button
              disabled={busy}
              className={button}
              onClick={() => void run(() => finish(false))}
            >
              {tr("保留原稿并归档候选", "Keep original and archive candidate")}
            </button>
          )}
          <button
            disabled={busy}
            className={button}
            onClick={() => void run(() => finish(true))}
          >
            {trial
              ? tr("采纳为校对稿", "Accept draft")
              : tr("恢复此版本涉及的所有页", "Restore all affected pages")}
          </button>
        </div>
      </dialog>
    </>
  );
}
