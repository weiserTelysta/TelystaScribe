import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  FolderOpen,
  Pause,
  Play,
  Plus,
  RotateCcw,
  Trash2,
  X,
} from "lucide-react";
import { api } from "../lib/api";
import { useLocale } from "../lib/i18n";
import { Select } from "./ui/Select";
import type { Direction, ProjectDetail, QueueSnapshot } from "../lib/types";

interface Props {
  openDrawer: boolean;
  queue: QueueSnapshot | null;
  currentProject: ProjectDetail | null;
  onClose: () => void;
  onOpenProject: (root: string) => void;
  onNotify: (msg: string, isError?: boolean) => void;
  onRefreshQueue: () => void;
}

export function QueueDrawer({
  openDrawer,
  queue,
  currentProject,
  onClose,
  onOpenProject,
  onNotify,
  onRefreshQueue,
}: Props) {
  const { tr } = useLocale();
  const [newDirection, setNewDirection] = useState<Direction>("Horizontal");

  useEffect(() => {
    if (!openDrawer) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [openDrawer, onClose]);

  if (!openDrawer) return null;

  const pickBooks = async () => {
    try {
      const files = await open({
        multiple: true,
        filters: [{ name: "PDF", extensions: ["pdf"] }],
      });
      if (!files || !Array.isArray(files) || files.length === 0) return;
      const [added, dup, errs] = await api.queueAddPdfs(files, newDirection);
      onNotify(
        `已加入 ${added} 本，跳过重复 ${dup} 本${errs.length ? `，失败 ${errs.length} 本` : ""}。`,
        errs.length > 0
      );
      onRefreshQueue();
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const addCurrent = async () => {
    if (!currentProject) return;
    try {
      const added = await api.queueAddProject(currentProject.root, newDirection);
      onNotify(added ? "已将当前项目加入后台队列。" : "同一项目已在队列中。");
      onRefreshQueue();
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const pickDest = async () => {
    try {
      const folder = await open({ directory: true, multiple: false });
      if (!folder || Array.isArray(folder)) return;
      await api.queueConfigure(folder, null);
      onRefreshQueue();
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const toggleRun = async () => {
    if (!queue) return;
    try {
      if (queue.running) {
        await api.queuePause();
        onNotify("已请求暂停，当前批次落盘后停止。");
      } else {
        await api.queueStart();
      }
      onRefreshQueue();
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  return (
    <div
      className="fixed inset-0 z-40 flex justify-end bg-black/25"
      onClick={onClose}
    >
      <div
        className="flex h-full w-full max-w-2xl flex-col bg-[#f4f6f2] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-[#d5dfd8] bg-[#fafbf8] px-5 py-3.5">
          <div>
            <h2 className="text-base font-semibold text-[#173c30]">
              {tr("后台批量队列（不阻塞前台校对）", "Background Batch Queue (Non-Blocking)")}
            </h2>
            <p className="text-xs text-[#547063]">
              {tr(
                "单本失败自动隔离，关闭应用后下次启动自动续跑",
                "Failures are isolated per book; queue auto-resumes on relaunch."
              )}
            </p>
          </div>
          <button
            onClick={onClose}
            className="rounded p-1.5 text-[#547063] hover:bg-[#e8efe9]"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {!queue || !queue.available ? (
          <div className="p-6 text-sm text-[#932e26]">
            任务队列不可用（可能被另一客户端实例占用）。
          </div>
        ) : (
          <>
            <div className="space-y-3 border-b border-[#d5dfd8] bg-white px-5 py-3.5 text-xs">
              <div className="flex flex-wrap items-center gap-2">
                <span className="text-[#264d3e]">新任务排向</span>
                <Select
                  value={newDirection}
                  onChange={(v) => setNewDirection(v as Direction)}
                  options={[
                    { value: "Horizontal", label: "横排 EPUB" },
                    { value: "Vertical", label: "竖排 EPUB" },
                    { value: "Both", label: "横排 + 竖排" },
                  ]}
                />
                <span className="ml-2 text-[#264d3e]">并发上限</span>
                <Select
                  value={String(queue.limit)}
                  onChange={(v) =>
                    void api.queueConfigure(null, Number(v)).then(onRefreshQueue)
                  }
                  options={[1, 2, 3, 4, 5, 6, 7, 8].map((n) => ({
                    value: String(n),
                    label: String(n),
                  }))}
                />
                <div className="flex-1" />
                <button
                  onClick={pickBooks}
                  className="inline-flex items-center gap-1 rounded border border-[#c6d4cb] px-2.5 py-1 hover:bg-[#edf3ee]"
                >
                  <Plus className="h-3.5 w-3.5" />
                  多本 PDF
                </button>
                {currentProject && (
                  <button
                    onClick={addCurrent}
                    className="rounded border border-[#c6d4cb] px-2.5 py-1 hover:bg-[#edf3ee]"
                  >
                    加入当前书
                  </button>
                )}
                <button
                  onClick={toggleRun}
                  disabled={!queue.running && !queue.tasks.some((t) => t.status === "Waiting")}
                  className="inline-flex items-center gap-1 rounded bg-[#1f5d4b] px-3 py-1 font-medium text-white hover:bg-[#184b3c] disabled:opacity-40"
                >
                  {queue.running ? (
                    <>
                      <Pause className="h-3.5 w-3.5" />
                      暂停队列
                    </>
                  ) : (
                    <>
                      <Play className="h-3.5 w-3.5" />
                      {queue.processing ? "收尾中" : "开始队列"}
                    </>
                  )}
                </button>
              </div>
              <div className="flex items-center gap-2 text-[#547063]">
                <span className="shrink-0 text-[#264d3e]">输出目录</span>
                <span className="flex-1 truncate font-mono text-[11px]">
                  {queue.destination}
                </span>
                <button
                  onClick={pickDest}
                  className="rounded border border-[#c6d4cb] px-2 py-0.5 hover:bg-[#edf3ee]"
                >
                  更改
                </button>
                <button
                  onClick={() => api.revealPath(queue.destination)}
                  className="rounded border border-[#c6d4cb] px-2 py-0.5 hover:bg-[#edf3ee]"
                >
                  打开
                </button>
              </div>
            </div>

            <div className="flex-1 space-y-2.5 overflow-y-auto p-4">
              {queue.tasks.length === 0 ? (
                <div className="py-12 text-center text-sm text-[#547063]">
                  队列为空。可添加多本 PDF 或将当前校对项目加入批量发布。
                </div>
              ) : (
                queue.tasks.map((task, idx) => {
                  const isActive = queue.active_index === idx;
                  const failedMsg =
                    typeof task.status === "object" && "Failed" in task.status
                      ? task.status.Failed
                      : null;
                  const published =
                    typeof task.status === "object" && "Published" in task.status
                      ? task.status.Published
                      : null;
                  const pct =
                    task.total > 0 ? Math.round((task.done / task.total) * 100) : 0;

                  return (
                    <div
                      key={`${task.root}-${idx}`}
                      className={`rounded-lg border bg-white p-3.5 ${
                        isActive ? "border-[#2a7560]" : "border-[#dce6df]"
                      }`}
                    >
                      <div className="flex items-center justify-between gap-2">
                        <span className="truncate font-medium text-[#173c30]">
                          {task.title}
                        </span>
                        <span className="shrink-0 text-xs text-[#547063]">
                          {task.done} / {task.total} 页
                        </span>
                      </div>
                      <div className="mt-2 h-1.5 overflow-hidden rounded-full bg-[#e4eee7]">
                        <div
                          className={`h-full rounded-full ${
                            failedMsg ? "bg-[#ba613a]" : "bg-[#246f5a]"
                          }`}
                          style={{ width: `${pct}%` }}
                        />
                      </div>
                      <div className="mt-2 flex items-center justify-between gap-2">
                        <span
                          className={`truncate text-xs ${
                            failedMsg ? "text-[#9e4029]" : "text-[#547063]"
                          }`}
                        >
                          {isActive
                            ? queue.active_detail
                            : failedMsg
                              ? failedMsg
                              : published
                                ? `已导出 · ${published.review_pages.length} 页待复核`
                                : "等待处理"}
                        </span>
                        <div className="flex shrink-0 items-center gap-1.5 text-xs">
                          <button
                            onClick={() => {
                              onOpenProject(task.root);
                              onClose();
                            }}
                            className="rounded border border-[#c6d4cb] px-2 py-0.5 hover:bg-[#edf3ee]"
                          >
                            打开
                          </button>
                          {published && (
                            <button
                              onClick={() => api.revealPath(published.directory)}
                              className="inline-flex items-center gap-0.5 rounded border border-[#c6d4cb] px-2 py-0.5 hover:bg-[#edf3ee]"
                            >
                              <FolderOpen className="h-3 w-3" />
                              成品
                            </button>
                          )}
                          {(failedMsg || published) && !isActive && (
                            <button
                              onClick={() =>
                                api
                                  .queueTaskAction(idx, "retry")
                                  .then(onRefreshQueue)
                                  .catch((e) => onNotify(String(e), true))
                              }
                              className="inline-flex items-center gap-0.5 rounded border border-[#c6d4cb] px-2 py-0.5 hover:bg-[#edf3ee]"
                            >
                              <RotateCcw className="h-3 w-3" />
                              {failedMsg ? "重试" : "重排"}
                            </button>
                          )}
                          {!isActive && (
                            <button
                              onClick={() =>
                                api
                                  .queueTaskAction(idx, "remove")
                                  .then(onRefreshQueue)
                                  .catch((e) => onNotify(String(e), true))
                              }
                              className="rounded border border-[#e3ccc6] p-1 text-[#9e4029] hover:bg-[#fdf2ef]"
                              title="移出队列（保留项目文件）"
                            >
                              <Trash2 className="h-3 w-3" />
                            </button>
                          )}
                        </div>
                      </div>
                    </div>
                  );
                })
              )}
            </div>
          </>
        )}
      </div>
    </div>
  );
}
