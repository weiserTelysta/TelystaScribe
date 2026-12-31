import { useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  BookOpen,
  FileText,
  FolderOpen,
  Layers,
  Plus,
  RefreshCw,
  Trash2,
  Upload,
} from "lucide-react";
import { api } from "../lib/api";
import { useLocale } from "../lib/i18n";
import { BOOK_PROFILE_PRESETS, PROFILE_SHORT_LABELS } from "../lib/profiles";
import { Select } from "./ui/Select";
import type { BookProfile, Direction, ProjectDetail, ProjectSummary } from "../lib/types";

interface Props {
  projects: ProjectSummary[];
  loading: boolean;
  onRefresh: () => void;
  onOpenProject: (detail: ProjectDetail, initialStage?: "ocr" | "proofread" | "studio") => void;
  onOpenQueue: () => void;
  onNotify: (msg: string, isError?: boolean) => void;
}

export function LibraryView({
  projects,
  loading,
  onRefresh,
  onOpenProject,
  onOpenQueue,
  onNotify,
}: Props) {
  const { tr } = useLocale();
  const [pdfDraft, setPdfDraft] = useState<{
    path: string;
    pageCount: number;
    title: string;
    range: string;
    profile: BookProfile;
  } | null>(null);
  const [blankDraft, setBlankDraft] = useState<{
    title: string;
    author: string;
    profile: BookProfile;
  } | null>(null);
  const [busy, setBusy] = useState(false);
  const [confirmDeleteRoot, setConfirmDeleteRoot] = useState<string | null>(null);
  const [deletingRoot, setDeletingRoot] = useState<string | null>(null);

  const handleDeleteProject = async (item: ProjectSummary) => {
    setDeletingRoot(item.root);
    try {
      await api.deleteProject(item.root);
      setConfirmDeleteRoot(null);
      onRefresh();
      onNotify(`已删除项目「${item.title}」（原 PDF 文件未受影响）。`);
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setDeletingRoot(null);
    }
  };

  const pickPdf = async () => {
    try {
      const selected = await open({
        multiple: false,
        filters: [{ name: "PDF", extensions: ["pdf"] }],
      });
      if (!selected || Array.isArray(selected)) return;
      setBusy(true);
      const count = await api.getPdfPageCount(selected);
      const stem = selected.split(/[\\/]/).pop()?.replace(/\.pdf$/i, "") ?? tr("未命名书稿", "Untitled");
      setPdfDraft({
        path: selected,
        pageCount: count,
        title: stem,
        range: "",
        profile: "historical",
      });
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(false);
    }
  };

  const confirmCreatePdf = async () => {
    if (!pdfDraft) return;
    try {
      setBusy(true);
      const detail = await api.createOcrProject(
        pdfDraft.path,
        pdfDraft.title,
        pdfDraft.range,
        pdfDraft.profile
      );
      setPdfDraft(null);
      onRefresh();
      onOpenProject(detail, "ocr");
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(false);
    }
  };

  const importMarkdown = async () => {
    try {
      const selected = await open({
        multiple: false,
        filters: [{ name: "Markdown", extensions: ["md", "markdown", "txt"] }],
      });
      if (!selected || Array.isArray(selected)) return;
      setBusy(true);
      const detail = await api.createStandaloneMarkdownProject(selected);
      onRefresh();
      onOpenProject(detail, "studio");
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(false);
    }
  };

  const importEpub = async () => {
    try {
      const selected = await open({
        multiple: false,
        filters: [{ name: "EPUB", extensions: ["epub"] }],
      });
      if (!selected || Array.isArray(selected)) return;
      setBusy(true);
      const detail = await api.importEpubProject(selected);
      onRefresh();
      onOpenProject(detail, "studio");
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(false);
    }
  };

  const pickProjectFolder = async () => {
    try {
      const selected = await open({ directory: true, multiple: false });
      if (!selected || Array.isArray(selected)) return;
      setBusy(true);
      const detail = await api.openProject(selected);
      onOpenProject(detail, detail.source_kind === "standalone" ? "studio" : "proofread");
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(false);
    }
  };

  const addMultipleToQueue = async () => {
    try {
      const selected = await open({
        multiple: true,
        filters: [{ name: "PDF", extensions: ["pdf"] }],
      });
      if (!selected || !Array.isArray(selected) || selected.length === 0) return;
      setBusy(true);
      const [added, dup, errs] = await api.queueAddPdfs(selected, "Horizontal" as Direction);
      onNotify(
        `已加入队列 ${added} 本，跳过重复 ${dup} 本${errs.length ? `，失败 ${errs.length} 本` : ""}。`,
        errs.length > 0
      );
      onRefresh();
      onOpenQueue();
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(false);
    }
  };

  const confirmBlankEpub = async () => {
    if (!blankDraft || !blankDraft.title.trim()) return;
    try {
      setBusy(true);
      const detail = await api.createBlankEpubProject(
        blankDraft.title,
        blankDraft.author,
        blankDraft.profile
      );
      setBlankDraft(null);
      onRefresh();
      onOpenProject(detail, "studio");
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex h-full flex-col overflow-hidden bg-[#f4f6f2]">
      {/* Header actions */}
      <div className="border-b border-[#d7ded8] bg-[#fafbf8] px-6 py-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h1 className="text-xl font-semibold text-[#173c30]">
              {tr("书库与项目", "Library & Projects")}
            </h1>
            <p className="text-xs text-[#547063]">
              {tr(
                "统一管理扫描 OCR 书稿与独立专业 EPUB 排版项目",
                "Manage scanned OCR books and standalone EPUB 3 studio projects"
              )}
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <button
              disabled={busy}
              onClick={pickPdf}
              className="inline-flex items-center gap-1.5 rounded-md bg-[#1f5d4b] px-3 py-1.5 text-sm font-medium text-white hover:bg-[#184b3c] disabled:opacity-50"
            >
              <Upload className="h-4 w-4" />
              {tr("导入扫描 PDF", "Import PDF")}
            </button>
            <button
              disabled={busy}
              onClick={importMarkdown}
              className="inline-flex items-center gap-1.5 rounded-md border border-[#c6d4cb] bg-white px-3 py-1.5 text-sm text-[#173c30] hover:bg-[#edf3ee]"
            >
              <FileText className="h-4 w-4" />
              {tr("导入 Markdown 排版", "Import Markdown")}
            </button>
            <button
              disabled={busy}
              onClick={importEpub}
              className="inline-flex items-center gap-1.5 rounded-md border border-[#c6d4cb] bg-white px-3 py-1.5 text-sm text-[#173c30] hover:bg-[#edf3ee]"
            >
              <BookOpen className="h-4 w-4" />
              {tr("导入已有 EPUB", "Import EPUB")}
            </button>
            <button
              disabled={busy}
              onClick={() =>
                setBlankDraft({ title: "", author: "", profile: "historical" })
              }
              className="inline-flex items-center gap-1.5 rounded-md border border-[#c6d4cb] bg-white px-3 py-1.5 text-sm text-[#173c30] hover:bg-[#edf3ee]"
            >
              <Plus className="h-4 w-4" />
              {tr("新建空白 EPUB", "New Blank EPUB")}
            </button>
            <button
              disabled={busy}
              onClick={addMultipleToQueue}
              className="inline-flex items-center gap-1.5 rounded-md border border-[#c6d4cb] bg-white px-3 py-1.5 text-sm text-[#173c30] hover:bg-[#edf3ee]"
            >
              <Layers className="h-4 w-4" />
              {tr("批量入队多本 PDF", "Batch Queue PDFs")}
            </button>
            <button
              disabled={busy}
              onClick={pickProjectFolder}
              className="inline-flex items-center gap-1.5 rounded-md border border-[#c6d4cb] bg-white px-3 py-1.5 text-sm text-[#456056] hover:bg-[#edf3ee]"
            >
              <FolderOpen className="h-4 w-4" />
              {tr("打开外部目录", "Open Folder")}
            </button>
            <button
              onClick={onRefresh}
              className="rounded-md border border-[#c6d4cb] bg-white p-1.5 text-[#456056] hover:bg-[#edf3ee]"
              title={tr("刷新书库", "Refresh library")}
            >
              <RefreshCw className={`h-4 w-4 ${loading ? "animate-spin" : ""}`} />
            </button>
          </div>
        </div>

        {/* Inline PDF creation panel */}
        {pdfDraft && (
          <div className="mt-4 rounded-lg border border-[#c4d5ca] bg-[#edf3ee] p-4">
            <div className="mb-2 flex items-center justify-between">
              <span className="text-sm font-semibold text-[#173c30]">
                {tr("新建扫描 PDF 项目 · 共", "New PDF project · ")}{pdfDraft.pageCount} {tr("页", " pages")}</span>
              <span className="truncate text-xs text-[#547063] max-w-md">{pdfDraft.path}</span>
            </div>
            <div className="grid grid-cols-1 gap-3 md:grid-cols-4">
              <label className="flex flex-col gap-1 text-xs text-[#264d3e]">
                {tr("书名", "Title")}<input
                  value={pdfDraft.title}
                  onChange={(e) => setPdfDraft({ ...pdfDraft, title: e.target.value })}
                  className="rounded border border-[#bfd0c5] bg-white px-2.5 py-1.5 text-sm"
                />
              </label>
              <label className="flex flex-col gap-1 text-xs text-[#264d3e]">
                {tr("原 PDF 页码（留空处理整本）", "PDF pages (leave empty for the whole book)")}<input
                  placeholder={tr("如 1-50, 88", "e.g. 1-50, 88")}
                  value={pdfDraft.range}
                  onChange={(e) => setPdfDraft({ ...pdfDraft, range: e.target.value })}
                  className="rounded border border-[#bfd0c5] bg-white px-2.5 py-1.5 text-sm"
                />
              </label>
              <label className="flex flex-col gap-1 text-xs text-[#264d3e]">
                {tr("排版预设模板", "Layout preset")}<Select
                  value={pdfDraft.profile}
                  onChange={(v) =>
                    setPdfDraft({ ...pdfDraft, profile: v as BookProfile })
                  }
                  className="w-full py-1.5"
                  options={BOOK_PROFILE_PRESETS.map((p) => ({
                    value: p.value,
                    label: p.label,
                  }))}
                />
              </label>
              <div className="flex items-end justify-end gap-2">
                <button
                  onClick={() => setPdfDraft(null)}
                  className="rounded border border-[#bfd0c5] bg-white px-3 py-1.5 text-sm text-[#456056]"
                >
                  {tr("取消", "Cancel")}</button>
                <button
                  disabled={busy}
                  onClick={confirmCreatePdf}
                  className="rounded bg-[#1f5d4b] px-4 py-1.5 text-sm font-medium text-white hover:bg-[#184b3c]"
                >
                  {tr("创建项目", "Create project")}</button>
              </div>
            </div>
          </div>
        )}

        {/* Inline Blank EPUB creation panel */}
        {blankDraft && (
          <div className="mt-4 rounded-lg border border-[#c4d5ca] bg-[#edf3ee] p-4">
            <div className="mb-2 text-sm font-semibold text-[#173c30]">
              {tr("新建独立 EPUB 排版项目", "New EPUB project")}</div>
            <div className="grid grid-cols-1 gap-3 md:grid-cols-4">
              <label className="flex flex-col gap-1 text-xs text-[#264d3e]">
                {tr("书名", "Title")}<input
                  value={blankDraft.title}
                  onChange={(e) => setBlankDraft({ ...blankDraft, title: e.target.value })}
                  placeholder={tr("输入书名", "Enter a title")}
                  className="rounded border border-[#bfd0c5] bg-white px-2.5 py-1.5 text-sm"
                />
              </label>
              <label className="flex flex-col gap-1 text-xs text-[#264d3e]">
                {tr("作者（可选）", "Author (optional)")}<input
                  value={blankDraft.author}
                  onChange={(e) => setBlankDraft({ ...blankDraft, author: e.target.value })}
                  placeholder={tr("作者 / 译者", "Author / translator")}
                  className="rounded border border-[#bfd0c5] bg-white px-2.5 py-1.5 text-sm"
                />
              </label>
              <label className="flex flex-col gap-1 text-xs text-[#264d3e]">
                {tr("排版预设模板", "Layout preset")}<Select
                  value={blankDraft.profile}
                  onChange={(v) =>
                    setBlankDraft({ ...blankDraft, profile: v as BookProfile })
                  }
                  className="w-full py-1.5"
                  options={BOOK_PROFILE_PRESETS.map((p) => ({
                    value: p.value,
                    label: p.label,
                  }))}
                />
              </label>
              <div className="flex items-end justify-end gap-2">
                <button
                  onClick={() => setBlankDraft(null)}
                  className="rounded border border-[#bfd0c5] bg-white px-3 py-1.5 text-sm text-[#456056]"
                >
                  {tr("取消", "Cancel")}</button>
                <button
                  disabled={busy || !blankDraft.title.trim()}
                  onClick={confirmBlankEpub}
                  className="rounded bg-[#1f5d4b] px-4 py-1.5 text-sm font-medium text-white hover:bg-[#184b3c] disabled:opacity-50"
                >
                  {tr("创建并进入排版", "Open in Studio")}</button>
              </div>
            </div>
          </div>
        )}
      </div>

      {/* Project Grid */}
      <div className="flex-1 overflow-y-auto p-6">
        {projects.length === 0 ? (
          <div className="flex h-full flex-col items-center justify-center text-center">
            <BookOpen className="mb-3 h-12 w-12 text-[#8ba498]" />
            <h2 className="text-lg font-medium text-[#173c30]">{tr("书库中尚无项目", "Your library is empty")}</h2>
            <p className="mt-1 max-w-md text-sm text-[#547063]">
              {tr("可点击上方「导入扫描 PDF」开始识别与校对，或直接导入 Markdown / 已有 EPUB 进入专业排版工作台。", "Import a scanned PDF to start OCR, or open Markdown or an EPUB in Studio.")}</p>
          </div>
        ) : (
          <div className="grid grid-cols-1 gap-4 md:grid-cols-2 lg:grid-cols-3">
            {projects.map((item) => {
              const pct =
                item.total_pages > 0
                  ? Math.round((item.completed_pages / item.total_pages) * 100)
                  : 0;
              return (
                <div
                  key={item.root}
                  onClick={async () => {
                    try {
                      const detail = await api.openProject(item.root);
                      const target =
                        detail.source_kind === "standalone"
                          ? "studio"
                          : detail.completed_pages === 0
                            ? "ocr"
                            : "proofread";
                      onOpenProject(detail, target);
                    } catch (e) {
                      onNotify(String(e), true);
                    }
                  }}
                  className="group cursor-pointer rounded-xl border border-[#d6e0d9] bg-white p-4 shadow-xs transition hover:border-[#2a7560] hover:shadow-sm"
                >
                  <div className="flex items-start justify-between gap-2">
                    <div className="min-w-0">
                      <h3 className="truncate text-base font-semibold text-[#173c30] group-hover:text-[#1f5d4b]">
                        {item.title}
                      </h3>
                      <p className="mt-0.5 truncate text-xs text-[#547063]">
                        {item.author || tr("未填作者", "Unknown author")} · {PROFILE_SHORT_LABELS[item.profile] ?? item.profile}
                      </p>
                    </div>
                    <div className="flex shrink-0 items-center gap-1.5">
                      <span
                        className={`rounded-full px-2 py-0.5 text-[11px] font-medium ${
                          item.source_kind === "standalone"
                            ? "bg-[#e7eef5] text-[#264b70]"
                            : "bg-[#e6f1ec] text-[#1f5d4b]"
                        }`}
                      >
                        {item.source_kind === "standalone"
                          ? tr("独立 EPUB", "EPUB")
                          : tr("扫描 OCR", "OCR")}
                      </span>
                      <button
                        type="button"
                        onClick={(e) => {
                          e.stopPropagation();
                          setConfirmDeleteRoot(
                            confirmDeleteRoot === item.root ? null : item.root
                          );
                        }}
                        className="rounded p-1 text-[#8ba095] opacity-75 transition hover:bg-[#fceee9] hover:text-[#a63420] hover:opacity-100"
                        title={tr("删除项目（不删除原 PDF 文件）", "Delete project and keep the source PDF")}
                      >
                        <Trash2 className="h-3.5 w-3.5" />
                      </button>
                    </div>
                  </div>

                  {confirmDeleteRoot === item.root && (
                    <div
                      onClick={(e) => e.stopPropagation()}
                      className="mt-2.5 flex items-center justify-between gap-2 rounded-md border border-[#e5c2b8] bg-[#fdf2ef] px-2.5 py-1.5 text-[11px] text-[#8f2e1c]"
                    >
                      <span>{tr("仅删除项目目录，保留原 PDF？", "Delete the project but keep the source PDF?")}</span>
                      <div className="flex shrink-0 gap-1">
                        <button
                          type="button"
                          disabled={deletingRoot === item.root}
                          onClick={() => void handleDeleteProject(item)}
                          className="rounded bg-[#a63420] px-2 py-0.5 font-medium text-white hover:bg-[#8a2918] disabled:opacity-50"
                        >
                          {deletingRoot === item.root ? tr("删除中…", "Deleting…") : tr("确认删除", "Delete")}
                        </button>
                        <button
                          type="button"
                          onClick={() => setConfirmDeleteRoot(null)}
                          className="rounded border border-[#dfb8ad] bg-white px-2 py-0.5 text-[#547063] hover:bg-[#f7f7f7]"
                        >
                          {tr("取消", "Cancel")}</button>
                      </div>
                    </div>
                  )}

                  <div className="mt-4">
                    <div className="flex justify-between text-xs text-[#547063]">
                      <span>
                        {item.source_kind === "standalone"
                          ? tr(`${item.total_pages} 章`, `${item.total_pages} chapters`)
                          : tr(
                              `识别 ${item.completed_pages} / ${item.total_pages} 页`,
                              `OCR ${item.completed_pages} / ${item.total_pages}`
                            )}
                      </span>
                      <span>
                        {item.source_kind === "standalone"
                          ? item.vertical
                            ? tr("竖排", "Vertical")
                            : tr("横排", "Horizontal")
                          : tr(`已校 ${item.reviewed_pages} 页`, `Reviewed ${item.reviewed_pages}`)}
                      </span>
                    </div>
                    {item.source_kind !== "standalone" && (
                      <div className="mt-1.5 h-1.5 overflow-hidden rounded-full bg-[#e4eee7]">
                        <div
                          className="h-full rounded-full bg-[#246f5a]"
                          style={{ width: `${pct}%` }}
                        />
                      </div>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}
