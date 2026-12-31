import { useEngines, preference } from "./EngineSettings";
import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { FolderInput, Pause, Play, RefreshCw, RotateCcw, Square } from "lucide-react";
import { api } from "../lib/api";
import { useLocale } from "../lib/i18n";
import { Select } from "./ui/Select";
import type { ChunkStatus, OcrProgressEvent, ProjectDetail } from "../lib/types";

interface Props {
  project: ProjectDetail;
  ocrProgress: OcrProgressEvent | null;
  onRefreshProject: () => void;
  onGoProofread: (page?: number) => void;
  onNotify: (msg: string, isError?: boolean) => void;
}

export function OcrStage({
  project,
  ocrProgress,
  onRefreshProject,
  onGoProofread,
  onNotify,
}: Props) {
  const { tr } = useLocale();
  const [chunks, setChunks] = useState<ChunkStatus[]>([]);
  const engines=useEngines();
  const [limit,setLimit]=useState(()=>Number(preference("limit","4")));
  const [engineChoice,setEngineChoice]=useState("");
  useEffect(()=>setEngineChoice(""),[project.root]);
  useEffect(()=>{
   const handle=(e:Event)=>{if((e as CustomEvent).detail==="limit")setLimit(Number(preference("limit","4")))};
   window.addEventListener("scribe-settings",handle);
   return ()=>window.removeEventListener("scribe-settings",handle);
  },[]);
  const [pausing, setPausing] = useState(false);
  const running = ocrProgress !== null && !ocrProgress.finished;

  const stateBadge = (state: string): { text: string; cls: string } => {
    switch (state) {
      case "completed":
        return { text: tr("已完成", "Completed"), cls: "bg-[#e3f2eb] text-[#1c5e4b]" };
      case "downloaded":
        return { text: tr("已下载待入库", "Downloaded"), cls: "bg-[#e6f0f8] text-[#24557a]" };
      case "submitted":
        return { text: tr("云端处理中 / 已提交", "Submitted"), cls: "bg-[#fef4dd] text-[#8a5d17]" };
      case "unconfirmed":
        return { text: tr("提交状态未确认", "Unconfirmed"), cls: "bg-[#fbe9e4] text-[#9e3f27]" };
      case "split":
        return { text: tr("已按体积拆分", "Split"), cls: "bg-[#efe9f8] text-[#553885]" };
      default:
        return { text: tr("待提交", "Pending"), cls: "bg-[#eef2ef] text-[#547063]" };
    }
  };

  useEffect(() => {
    if (!running) {
      setPausing(false);
    }
  }, [running]);

  const loadChunks = async () => {
    try {
      const list = await api.getChunkStatuses(project.root);
      setChunks(list);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  useEffect(() => {
    if (!running) return;
    const id = window.setInterval(() => {
      void loadChunks();
    }, 2500);
    return () => window.clearInterval(id);
  }, [running, project.root]);

  useEffect(() => {
    void loadChunks();
  }, [project.root, project.completed_pages, ocrProgress?.finished]);

  const startOcr = async () => {
    const safeLimit = Math.max(1, Math.min(64, Math.floor(limit) || 1));
    setLimit(safeLimit);
    try {
      const key=engineChoice || project.ocr_selection?.key || engines.defaultKey;
      if (!key?.startsWith("local:") && !window.confirm("将向所选服务提交本书未完成的选页，已提交的批次仅查询进度。继续？")) return;
      await api.startProjectOcr(
        project.root,
        safeLimit,
        engineChoice || undefined
      );
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const pauseOcr = async () => {
    setPausing(true);
    try {
      await api.pauseProjectOcr(project.root);
      onNotify(
        tr(
          "已发送暂停信号：轮询立即停止，已提交的云端任务回执将保留，稍后可续接。",
          "Pause requested: polling stopped immediately; remote job receipts are preserved for resume."
        )
      );
    } catch (e) {
      setPausing(false);
      onNotify(String(e), true);
    }
  };

  const abortOcr = async () => {
    try {
      await api.abortProjectOcr(project.root, true);
      setPausing(false);
      window.setTimeout(() => void loadChunks(), 450);
      onNotify(
        tr(
          "已彻底终止本次 OCR 识别并清理未完成批次（已保存页均保留）。",
          "OCR aborted immediately and unfinished chunk receipts cleared (saved pages preserved)."
        )
      );
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const resetAllPending = async () => {
    try {
      const updated = await api.resetAllUnfinishedChunks(project.root);
      setChunks(updated);
      onNotify(
        tr(
          "已清空所有未完成批次的云端回执（已完成页均保留），可重新提交或切换 OCR 引擎。",
          "Cleared all unfinished chunk receipts (completed pages preserved)."
        )
      );
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const importExistingJob = async () => {
    try {
      const selected = await open({
        multiple: false,
        filters: [{ name: "OCR Job", extensions: ["json"] }],
      });
      if (!selected || Array.isArray(selected)) return;
      await api.importOcrJobDir(project.root, selected);
      onRefreshProject();
      void loadChunks();
      onNotify(tr("已导入本地 OCR 结果。", "Imported local OCR job results."));
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const resetChunk = async (idx: number) => {
    try {
      const updated = await api.resetOcrChunk(project.root, idx);
      setChunks(updated);
      onNotify(
        tr(
          `已重置第 ${idx + 1} 批的云端回执，可点击开始/继续识别重新提交。`,
          `Reset chunk #${idx + 1} receipt; ready to resubmit.`
        )
      );
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  if (project.source_kind === "standalone") {
    return (
      <div className="flex h-full items-center justify-center p-8 text-sm text-[#547063]">
        {tr(
          "该项目为独立 EPUB 排版项目，无需 PDF OCR 识别。请直接切换到「EPUB 排版」或「文稿校对」视图。",
          "This is a standalone EPUB project (no PDF OCR required). Switch to Draft or EPUB Studio."
        )}
      </div>
    );
  }

  const pct =
    project.pages.length > 0
      ? Math.round((project.completed_pages / project.pages.length) * 100)
      : 0;

  return (
    <div className="flex h-full flex-col overflow-hidden bg-[#f4f6f2] p-6">
      <div className="rounded-xl border border-[#d6e0d9] bg-white p-5">
        <div className="flex flex-wrap items-center justify-between gap-4">
          <div className="min-w-0">
            <h2 className="text-base font-semibold text-[#173c30]">
              {tr("OCR 引擎选择与批次调度恢复", "OCR Engine & Chunk Scheduler")}
            </h2>
            <p className="mt-0.5 truncate text-xs text-[#547063]">
              {tr("源文件", "Source")}: {project.source} ·{" "}
              {tr(
                `选页 ${project.pages.length} / ${project.page_count} 页`,
                `Selected ${project.pages.length} / ${project.page_count} pages`
              )}
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <label className="flex items-center gap-1.5 text-xs text-[#264d3e]">
              {tr("识别引擎", "Engine")}
              <Select
                disabled={running}
                value={engineChoice}
                onChange={(v) => setEngineChoice(v as typeof engineChoice)}
                options={[
                  {value:"",label:project.ocr_selection ? "续跑 · "+project.ocr_selection.model : "跟随设置 · "+engines.label},
                  ...engines.options,
                  { value: "ai_vision", label: tr("AI 视觉模型 OCR", "AI Vision OCR") },
                  { value: "custom_http", label: tr("自定义 HTTP OCR", "Custom HTTP OCR") },
                  { value: "paddle_ocr", label: tr("PaddleOCR 版面协议", "PaddleOCR Protocol") },
                ]}
              />
            </label>
            <label
              className="flex items-center gap-1.5 text-xs text-[#264d3e]"
              title={tr("可自由输入并发批次数（1–64）", "Custom max concurrent chunks (1–64)")}
            >
              {tr("并发数", "Concurrency")}
              <input
                type="number"
                min={1}
                max={64}
                disabled={running}
                value={limit}
                onChange={(e) => setLimit(Math.max(1, Math.min(64, Number(e.target.value) || 1)))}
                className="w-16 rounded-md border border-[#c6d4cb] bg-white px-2 py-1 text-center text-xs text-[#173c30] outline-none focus:border-[#1f5d4b] disabled:opacity-50"
              />
            </label>
            <button
              disabled={running}
              onClick={importExistingJob}
              className="inline-flex items-center gap-1 rounded-md border border-[#c6d4cb] bg-white px-3 py-1.5 text-xs text-[#173c30] hover:bg-[#edf3ee] disabled:opacity-50"
            >
              <FolderInput className="h-3.5 w-3.5" />
              {tr("载入 job.json", "Import job.json")}
            </button>
            {running ? (
              <>
                <button
                  disabled={pausing}
                  onClick={pauseOcr}
                  className="inline-flex items-center gap-1 rounded-md border border-[#c79546] bg-[#fbf3e1] px-3 py-1.5 text-xs font-medium text-[#7d5111] hover:bg-[#f6e6c2] disabled:opacity-60"
                  title={tr(
                    "优雅暂停：停止拉取新批次，保留云端任务回执供下次续接",
                    "Graceful pause: stops polling and preserves remote job receipts for resume"
                  )}
                >
                  <Pause className="h-3.5 w-3.5" />
                  {pausing ? tr("正在暂停…", "Pausing…") : tr("暂停", "Pause")}
                </button>
                <button
                  onClick={abortOcr}
                  className="inline-flex items-center gap-1 rounded-md bg-[#9e4029] px-3 py-1.5 text-xs font-medium text-white hover:bg-[#823320]"
                  title={tr(
                    "彻底终止：立即结束本次识别并放弃未完成批次（已保存页均保留）",
                    "Hard abort: immediately terminates active OCR and clears unfinished chunks (saved pages preserved)"
                  )}
                >
                  <Square className="h-3.5 w-3.5 fill-current" />
                  {tr("彻底终止", "Abort")}
                </button>
              </>
            ) : (
              <button
                disabled={project.completed_pages >= project.pages.length}
                onClick={startOcr}
                className="inline-flex items-center gap-1 rounded-md bg-[#1f5d4b] px-3.5 py-1.5 text-xs font-medium text-white hover:bg-[#184b3c] disabled:opacity-40"
              >
                <Play className="h-3.5 w-3.5" />
                {project.completed_pages >= project.pages.length
                  ? tr("全部已完成", "All Done")
                  : project.has_ocr_history
                    ? tr("继续未完成批次", "Resume OCR")
                    : tr("开始识别", "Start OCR")}
              </button>
            )}
            <button
              onClick={loadChunks}
              className="rounded-md border border-[#c6d4cb] p-1.5 text-[#456056] hover:bg-[#edf3ee]"
              title={tr("刷新批次状态", "Refresh chunk status")}
            >
              <RefreshCw className="h-3.5 w-3.5" />
            </button>
          </div>
        </div>

        <div className="mt-4">
          <div className="flex justify-between text-xs text-[#456056]">
            <span>
              {tr(
                `已保存 ${project.completed_pages} / ${project.pages.length} 页（${pct}%）`,
                `Saved ${project.completed_pages} / ${project.pages.length} pages (${pct}%)`
              )}
            </span>
            <span className="truncate">{ocrProgress?.message ?? ""}</span>
          </div>
          <div className="mt-1.5 h-2 overflow-hidden rounded-full bg-[#e4eee7]">
            <div
              className="h-full rounded-full bg-[#246f5a] transition-all"
              style={{ width: `${pct}%` }}
            />
          </div>
        </div>
      </div>

      {/* Chunk Cards */}
      <div className="mt-4 flex-1 overflow-y-auto">
        <div className="mb-2 flex flex-wrap items-center justify-between gap-2 text-xs text-[#547063]">
          <span>
            {tr(
              "分批明细（每批最多 24 页；暂停会保留云端回执，彻底终止或重置仅清理未完成批次，绝不删除已完成页）",
              "Chunks (up to 24 pages each; Pause preserves remote receipts, Abort/Reset clears only unfinished chunks without deleting completed pages)"
            )}
          </span>
          <div className="flex items-center gap-2">
            {!running &&
              chunks.some((c) => c.state !== "completed" && c.state !== "pending") && (
                <button
                  onClick={() => void resetAllPending()}
                  className="inline-flex items-center gap-1 rounded border border-[#e3c7be] bg-white px-2 py-0.5 text-[11px] text-[#9e3f27] hover:bg-[#fdf2ef]"
                >
                  <RotateCcw className="h-3 w-3" />
                  {tr("重置所有未完成批次", "Reset Unfinished Chunks")}
                </button>
              )}
            <span>{tr(`共 ${chunks.length} 批`, `${chunks.length} chunks`)}</span>
          </div>
        </div>
        <div className="grid grid-cols-1 gap-3 md:grid-cols-2 lg:grid-cols-3">
          {chunks.map((c) => {
            const badge = stateBadge(c.state);
            const canReset = !running && c.state !== "completed" && c.state !== "pending";
            return (
              <div
                key={c.index}
                className="flex flex-col justify-between rounded-lg border border-[#d6e0d9] bg-white p-3.5"
              >
                <div className="flex items-start justify-between gap-2">
                  <div>
                    <div className="text-sm font-medium text-[#173c30]">
                      {tr(
                        `第 ${c.index + 1} 批 · 原第 ${c.start_page}–${c.end_page} 页`,
                        `Chunk ${c.index + 1} · Pages ${c.start_page}–${c.end_page}`
                      )}
                    </div>
                    <div className="mt-0.5 text-xs text-[#547063]">
                      {tr(
                        `已完成 ${c.completed_pages} / ${c.page_count} 页`,
                        `${c.completed_pages} / ${c.page_count} pages`
                      )}
                      {c.job_id ? ` · ${c.job_id}` : ""}
                    </div>
                  </div>
                  <span className={`rounded-full px-2 py-0.5 text-[11px] font-medium ${badge.cls}`}>
                    {badge.text}
                  </span>
                </div>
                <div className="mt-3 flex items-center justify-end gap-2">
                  {c.completed_pages > 0 && (
                    <button
                      onClick={() => onGoProofread(c.start_page)}
                      className="rounded border border-[#c6d4cb] px-2 py-0.5 text-xs text-[#173c30] hover:bg-[#edf3ee]"
                    >
                      {tr("去校对本批", "Proofread")}
                    </button>
                  )}
                  {canReset && (
                    <button
                      onClick={() => resetChunk(c.index)}
                      className="inline-flex items-center gap-1 rounded border border-[#e3c7be] px-2 py-0.5 text-xs text-[#9e3f27] hover:bg-[#fdf2ef]"
                    >
                      <RotateCcw className="h-3 w-3" />
                      {tr("重置此批", "Reset")}
                    </button>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}
