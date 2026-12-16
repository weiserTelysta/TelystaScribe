import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { FolderInput, Pause, Play, RefreshCw, RotateCcw } from "lucide-react";
import { api } from "../lib/api";
import { Select } from "./ui/Select";
import type { ChunkStatus, OcrProgressEvent, ProjectDetail } from "../lib/types";

interface Props {
  project: ProjectDetail;
  ocrProgress: OcrProgressEvent | null;
  onRefreshProject: () => void;
  onGoProofread: (page?: number) => void;
  onNotify: (msg: string, isError?: boolean) => void;
}

const STATE_LABEL: Record<string, { text: string; cls: string }> = {
  completed: { text: "已完成", cls: "bg-[#e3f2eb] text-[#1c5e4b]" },
  downloaded: { text: "已下载待入库", cls: "bg-[#e6f0f8] text-[#24557a]" },
  submitted: { text: "云端处理中 / 已提交", cls: "bg-[#fef4dd] text-[#8a5d17]" },
  unconfirmed: { text: "提交状态未确认", cls: "bg-[#fbe9e4] text-[#9e3f27]" },
  split: { text: "已按体积拆分", cls: "bg-[#efe9f8] text-[#553885]" },
  pending: { text: "待提交", cls: "bg-[#eef2ef] text-[#547063]" },
};

export function OcrStage({
  project,
  ocrProgress,
  onRefreshProject,
  onGoProofread,
  onNotify,
}: Props) {
  const [chunks, setChunks] = useState<ChunkStatus[]>([]);
  const [limit, setLimit] = useState(4);
  const [engineChoice, setEngineChoice] = useState<
    "default" | "ai_vision" | "custom_http" | "paddle_ocr"
  >("default");
  const [pausing, setPausing] = useState(false);
  const running = ocrProgress !== null && !ocrProgress.finished;

  useEffect(() => {
    if (!running) {
      setPausing(false);
    }
  }, [running]);

  // Periodically refresh chunk cards while OCR is active so statuses update live
  useEffect(() => {
    if (!running) return;
    const id = window.setInterval(() => {
      void loadChunks();
    }, 2500);
    return () => window.clearInterval(id);
  }, [running, project.root]);

  const loadChunks = async () => {
    try {
      const list = await api.getChunkStatuses(project.root);
      setChunks(list);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  useEffect(() => {
    loadChunks();
  }, [project.root, project.completed_pages, ocrProgress?.finished]);

  const startOcr = async () => {
    try {
      await api.startProjectOcr(
        project.root,
        limit,
        engineChoice === "default" ? undefined : engineChoice
      );
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const pauseOcr = async () => {
    setPausing(true);
    try {
      await api.pauseProjectOcr(project.root);
      onNotify("已发送停止信号：轮询将立即中止，正在上传的批次收尾后自动停下。");
    } catch (e) {
      setPausing(false);
      onNotify(String(e), true);
    }
  };

  const resetAllPending = async () => {
    try {
      const updated = await api.resetAllUnfinishedChunks(project.root);
      setChunks(updated);
      onNotify("已终止并清空所有未完成批次的云端回执（已完成页均保留），可重新提交或切换 OCR 引擎。");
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
      loadChunks();
      onNotify("已导入本地 OCR 结果。");
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const resetChunk = async (idx: number) => {
    try {
      const updated = await api.resetOcrChunk(project.root, idx);
      setChunks(updated);
      onNotify(`已重置第 ${idx + 1} 批的云端回执，可点击开始/继续识别重新提交。`);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  if (project.source_kind === "standalone") {
    return (
      <div className="flex h-full items-center justify-center p-8 text-sm text-[#547063]">
        该项目为独立 EPUB 排版项目，无需 PDF OCR 识别。请直接切换到「排版与出书」或「校对」视图。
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
          <div>
            <h2 className="text-base font-semibold text-[#173c30]">
              OCR 引擎选择与批次调度恢复
            </h2>
            <p className="mt-0.5 text-xs text-[#547063]">
              源文件：{project.source} · 选页 {project.pages.length} / {project.page_count} 页
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <label className="flex items-center gap-1.5 text-xs text-[#264d3e]">
              识别引擎
              <Select
                disabled={running}
                value={engineChoice}
                onChange={(v) => setEngineChoice(v as typeof engineChoice)}
                options={[
                  { value: "default", label: "跟随全局设置" },
                  { value: "ai_vision", label: "AI 视觉模型 OCR" },
                  { value: "custom_http", label: "自定义 HTTP OCR" },
                  { value: "paddle_ocr", label: "PaddleOCR 版面协议" },
                ]}
              />
            </label>
            <label className="flex items-center gap-1.5 text-xs text-[#264d3e]">
              并发上限
              <Select
                disabled={running}
                value={String(limit)}
                onChange={(v) => setLimit(Number(v))}
                options={[1, 2, 3, 4, 5, 6, 7, 8].map((n) => ({
                  value: String(n),
                  label: String(n),
                }))}
              />
            </label>
            <button
              disabled={running}
              onClick={importExistingJob}
              className="inline-flex items-center gap-1 rounded-md border border-[#c6d4cb] bg-white px-3 py-1.5 text-xs text-[#173c30] hover:bg-[#edf3ee] disabled:opacity-50"
            >
              <FolderInput className="h-3.5 w-3.5" />
              载入已有 job.json
            </button>
            {running ? (
              <button
                disabled={pausing}
                onClick={pauseOcr}
                className="inline-flex items-center gap-1 rounded-md bg-[#9e4029] px-3.5 py-1.5 text-xs font-medium text-white hover:bg-[#823320] disabled:opacity-60"
              >
                <Pause className="h-3.5 w-3.5" />
                {pausing ? "正在停止…" : "暂停 / 终止识别"}
              </button>
            ) : (
              <button
                disabled={project.completed_pages >= project.pages.length}
                onClick={startOcr}
                className="inline-flex items-center gap-1 rounded-md bg-[#1f5d4b] px-3.5 py-1.5 text-xs font-medium text-white hover:bg-[#184b3c] disabled:opacity-40"
              >
                <Play className="h-3.5 w-3.5" />
                {project.completed_pages >= project.pages.length
                  ? "全部已完成"
                  : project.has_ocr_history
                    ? "继续未完成批次"
                    : "送选页识别"}
              </button>
            )}
            <button
              onClick={loadChunks}
              className="rounded-md border border-[#c6d4cb] p-1.5 text-[#456056] hover:bg-[#edf3ee]"
            >
              <RefreshCw className="h-3.5 w-3.5" />
            </button>
          </div>
        </div>

        <div className="mt-4">
          <div className="flex justify-between text-xs text-[#456056]">
            <span>
              已保存 {project.completed_pages} / {project.pages.length} 页（{pct}%）
            </span>
            <span>{ocrProgress?.message ?? ""}</span>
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
          <span>分批明细（每批最多 24 页，遇云端失败或未确认提交可单批/批量重置，不会丢失已完成页）</span>
          <div className="flex items-center gap-2">
            {!running &&
              chunks.some((c) => c.state !== "completed" && c.state !== "pending") && (
                <button
                  onClick={() => void resetAllPending()}
                  className="inline-flex items-center gap-1 rounded border border-[#e3c7be] bg-white px-2 py-0.5 text-[11px] text-[#9e3f27] hover:bg-[#fdf2ef]"
                >
                  <RotateCcw className="h-3 w-3" />
                  重置所有未完成批次
                </button>
              )}
            <span>共 {chunks.length} 批</span>
          </div>
        </div>
        <div className="grid grid-cols-1 gap-3 md:grid-cols-2 lg:grid-cols-3">
          {chunks.map((c) => {
            const badge = STATE_LABEL[c.state] ?? STATE_LABEL.pending;
            const canReset =
              !running &&
              c.state !== "completed" &&
              c.state !== "pending";
            return (
              <div
                key={c.index}
                className="flex flex-col justify-between rounded-lg border border-[#d6e0d9] bg-white p-3.5"
              >
                <div className="flex items-start justify-between gap-2">
                  <div>
                    <div className="text-sm font-medium text-[#173c30]">
                      第 {c.index + 1} 批 · 原第 {c.start_page}–{c.end_page} 页
                    </div>
                    <div className="mt-0.5 text-xs text-[#547063]">
                      已完成 {c.completed_pages} / {c.page_count} 页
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
                      去校对本批
                    </button>
                  )}
                  {canReset && (
                    <button
                      onClick={() => resetChunk(c.index)}
                      className="inline-flex items-center gap-1 rounded border border-[#e3c7be] px-2 py-0.5 text-xs text-[#9e3f27] hover:bg-[#fdf2ef]"
                    >
                      <RotateCcw className="h-3 w-3" />
                      重置此批次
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
