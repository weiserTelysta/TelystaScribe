import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  BookOpen,
  FileEdit,
  Globe,
  Layers,
  LayoutGrid,
  ScanText,
  Settings,
  Sparkles,
} from "lucide-react";
import { api } from "./lib/api";
import { LocaleContext, loadLocale, saveLocale, t, type Locale } from "./lib/i18n";
import type {
  AiProofreadProgressEvent,
  OcrProgressEvent,
  ProjectDetail,
  ProjectSummary,
  QueueSnapshot,
} from "./lib/types";
import { LibraryView } from "./components/LibraryView";
import { OcrStage } from "./components/OcrStage";
import { ProofreadStage } from "./components/ProofreadStage";
import { EpubStudioStage } from "./components/EpubStudioStage";
import { QueueDrawer } from "./components/QueueDrawer";
import { AiAssistantDrawer } from "./components/AiAssistantDrawer";
import { SettingsModal } from "./components/SettingsModal";
import { ToastContainer, type ToastItem } from "./components/ui/Toast";

type Stage = "ocr" | "proofread" | "studio";

export default function App() {
  const [library, setLibrary] = useState<ProjectSummary[]>([]);
  const [loadingLib, setLoadingLib] = useState(false);
  const [project, setProject] = useState<ProjectDetail | null>(null);
  const [stage, setStage] = useState<Stage>("proofread");
  const [jumpTarget, setJumpTarget] = useState<{
    page: number;
    text?: string;
    seq: number;
  } | null>(null);
  const [studioSyncTarget, setStudioSyncTarget] = useState<{
    page: number;
    seq: number;
  } | null>(null);
  const [activePage, setActivePage] = useState<number>(1);
  const studioFocusRef = useRef<{ page: number; text?: string } | null>(null);
  const [dataReloadNonce, setDataReloadNonce] = useState(0);
  const [aiSpotlight, setAiSpotlight] = useState<{
    page: number;
    original: string;
    replacement: string;
    reason: string;
    seq: number;
  } | null>(null);

  const [queue, setQueue] = useState<QueueSnapshot | null>(null);
  const [queueOpen, setQueueOpen] = useState(false);
  const [aiDrawerOpen, setAiDrawerOpen] = useState(false);
  const [aiPrefillRange, setAiPrefillRange] = useState<{ range: string; seq: number } | null>(
    null
  );
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [locale, setLocale] = useState<Locale>(() => loadLocale());
  useEffect(() => { document.documentElement.lang = locale === "en" ? "en" : "zh-CN"; }, [locale]);
  const [ocrEvents, setOcrEvents] = useState<Record<string, OcrProgressEvent>>({});
  const [aiBookEvents, setAiBookEvents] = useState<
    Record<string, AiProofreadProgressEvent>
  >({});
  const [statusLog, setStatusLog] = useState<{ msg: string; error: boolean } | null>(null);
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const toastSeqRef = useRef(1);

  const removeToast = useCallback((id: number) => {
    setToasts((prev) => prev.filter((item) => item.id !== id));
  }, []);

  const notify = useCallback((msg: string, isError = false) => {
    setStatusLog({ msg, error: isError });
    const id = toastSeqRef.current++;
    const kind = isError
      ? "error"
      : msg.includes("完成") || msg.includes("已保存") || msg.includes("已存入") || msg.includes("已采纳") || msg.includes("已应用")
        ? "success"
        : "info";
    setToasts((prev) => {
      const deduped = prev.filter((tItem) => tItem.message !== msg);
      return [
        ...deduped.slice(-3),
        { id, message: msg, kind, durationMs: isError ? 5200 : 3400 },
      ];
    });
  }, []);

  const refreshLibrary = useCallback(async () => {
    setLoadingLib(true);
    try {
      setLibrary(await api.listLibrary());
    } catch (e) {
      notify(String(e), true);
    } finally {
      setLoadingLib(false);
    }
  }, [notify]);

  const refreshQueue = useCallback(async () => {
    try {
      setQueue(await api.getQueueState());
    } catch {
      // Ignore if queue unavailable
    }
  }, []);

  const refreshCurrentProject = useCallback(async () => {
    if (!project) return;
    try {
      const updated = await api.openProject(project.root);
      setProject(updated);
    } catch (e) {
      notify(String(e), true);
    }
  }, [project, notify]);

  useEffect(() => {
    void refreshLibrary();
    void refreshQueue();
  }, [refreshLibrary, refreshQueue]);

  // Listen to backend Tauri events for OCR progress & background batch queue updates
  useEffect(() => {
    const unlistenOcr = listen<OcrProgressEvent>("ocr-progress", (ev) => {
      const payload = ev.payload;
      setOcrEvents((prev) => ({ ...prev, [payload.root]: payload }));
      if (payload.finished) {
        if (payload.error) {
          notify(payload.error, true);
        } else {
          notify(payload.message, false);
        }
        void refreshLibrary();
        setProject((curr) => {
          if (curr && curr.root === payload.root) {
            void api.openProject(curr.root).then(setProject);
          }
          return curr;
        });
      }
    });
    const unlistenQueue = listen<QueueSnapshot>("queue-updated", (ev) => {
      setQueue(ev.payload);
    });
    const unlistenAiBook = listen<AiProofreadProgressEvent>(
      "ai-proofread-progress",
      (ev) => {
        const p = ev.payload;
        setAiBookEvents((prev) => ({ ...prev, [p.root]: p }));
        setProject((curr) => {
          if (curr && curr.root === p.root) {
            void api.openProject(curr.root).then(setProject);
          }
          return curr;
        });
        if (p.finished) {
          notify(p.error ?? p.message, Boolean(p.error));
        }
      }
    );
    return () => {
      void unlistenOcr.then((f) => f());
      void unlistenQueue.then((f) => f());
      void unlistenAiBook.then((f) => f());
    };
  }, [notify, refreshLibrary]);

  const openProjectByRoot = async (root: string) => {
    try {
      const detail = await api.openProject(root);
      setProject(detail);
      setActivePage(detail.view.page || detail.pages[0] || 1);
      setJumpTarget(null);
      setStudioSyncTarget(null);
      studioFocusRef.current = null;
      setStage(detail.source_kind === "standalone" ? "studio" : "proofread");
    } catch (e) {
      notify(String(e), true);
    }
  };

  const switchStage = useCallback(
    (nextStage: Stage) => {
      if (nextStage === stage) return;
      if (nextStage === "proofread") {
        const focus = studioFocusRef.current;
        const targetPage = focus?.page ?? activePage;
        setActivePage(targetPage);
        setJumpTarget({
          page: targetPage,
          text: focus?.text,
          seq: Date.now(),
        });
      } else if (nextStage === "studio") {
        setStudioSyncTarget({
          page: activePage,
          seq: Date.now(),
        });
      }
      setStage(nextStage);
    },
    [stage, activePage]
  );

  const activeOcr = project ? ocrEvents[project.root] ?? null : null;
  const activeBookAi = project ? aiBookEvents[project.root] ?? null : null;
  const bookAiRunning = activeBookAi !== null && !activeBookAi.finished;
  const totalAiSuggestions = useMemo(() => {
    if (!project) return 0;
    return Object.values(project.review_state.ai_suggestions ?? {}).reduce(
      (sum, arr) => sum + arr.length,
      0
    );
  }, [project]);

  return (
    <LocaleContext.Provider value={locale}>
    <div className="flex h-screen flex-col overflow-hidden bg-[#f4f6f2]">
      {/* Global Top Bar */}
      <header className="flex h-13 shrink-0 items-center justify-between gap-3 border-b border-[#d5dfd8] bg-[#fafbf8] px-4">
        <div className="flex min-w-0 items-center gap-3">
          <button
            onClick={() => {
              setProject(null);
              setAiDrawerOpen(false);
              void refreshLibrary();
            }}
            className="flex items-center text-lg font-bold tracking-tight text-[#173c30] hover:text-[#1f5d4b]"
          >
            TelystaScribe
          </button>

          {project && (
            <>
              <span className="text-[#c6d4cb]">/</span>
              <button
                onClick={() => {
                  setProject(null);
                  void refreshLibrary();
                }}
                className="inline-flex items-center gap-1 rounded px-2 py-1 text-xs text-[#547063] hover:bg-[#edf3ee]"
              >
                <LayoutGrid className="h-3.5 w-3.5" />
                {t(locale, "library")}
              </button>
              <span className="max-w-[200px] truncate text-sm font-semibold text-[#173c30]">
                {project.meta.title || project.title}
              </span>

              {/* 3-Stage Pipeline Tabs */}
              <nav className="ml-2 flex items-center rounded-lg border border-[#d5dfd8] bg-[#eff4f0] p-0.5 text-xs">
                {project.source_kind !== "standalone" && (
                  <button
                    onClick={() => switchStage("ocr")}
                    className={`inline-flex items-center gap-1 rounded-md px-2.5 py-1 font-medium ${
                      stage === "ocr"
                        ? "bg-white text-[#173c30] shadow-xs"
                        : "text-[#547063] hover:text-[#173c30]"
                    }`}
                  >
                    <ScanText className="h-3.5 w-3.5" />
                    {t(locale, "stageOcr")}
                  </button>
                )}
                <button
                  onClick={() => switchStage("proofread")}
                  className={`inline-flex items-center gap-1 rounded-md px-2.5 py-1 font-medium ${
                    stage === "proofread"
                      ? "bg-white text-[#173c30] shadow-xs"
                      : "text-[#547063] hover:text-[#173c30]"
                  }`}
                >
                  <FileEdit className="h-3.5 w-3.5" />
                  {project.source_kind === "standalone"
                    ? t(locale, "stageProofreadStandalone")
                    : t(locale, "stageProofread")}
                </button>
                <button
                  onClick={() => switchStage("studio")}
                  className={`inline-flex items-center gap-1 rounded-md px-2.5 py-1 font-medium ${
                    stage === "studio"
                      ? "bg-white text-[#173c30] shadow-xs"
                      : "text-[#547063] hover:text-[#173c30]"
                  }`}
                >
                  <BookOpen className="h-3.5 w-3.5" />
                  {project.source_kind === "standalone"
                    ? t(locale, "stageStudioStandalone")
                    : t(locale, "stageStudio")}
                </button>
              </nav>
            </>
          )}
        </div>

        {/* Right Global Controls: Unified AI Assistant + Background Queue + Language + Settings */}
        <div className="flex shrink-0 items-center gap-2 text-xs">
          {project && (
            <button
              onClick={() => setAiDrawerOpen((v) => !v)}
              className={`inline-flex items-center gap-1.5 rounded-full border px-3 py-1 font-medium transition ${
                bookAiRunning
                  ? "border-[#1f5d4b] bg-[#1f5d4b] text-white"
                  : aiDrawerOpen
                    ? "border-[#1f5d4b] bg-[#e3f2eb] text-[#173c30]"
                    : "border-[#b8cec2] bg-white text-[#1f5d4b] hover:bg-[#edf5f1]"
              }`}
            >
              <Sparkles className={`h-3.5 w-3.5 ${bookAiRunning ? "animate-spin" : ""}`} />
              {bookAiRunning
                ? `${t(locale, "aiAssistant")} (${activeBookAi.done}/${activeBookAi.total})`
                : totalAiSuggestions > 0
                  ? `${t(locale, "aiAssistant")} (${totalAiSuggestions})`
                  : t(locale, "aiAssistant")}
            </button>
          )}

          <button
            onClick={() => setQueueOpen(true)}
            className={`inline-flex items-center gap-1.5 rounded-full border px-3 py-1 font-medium ${
              queue?.running
                ? "border-[#246f5a] bg-[#e3f2eb] text-[#1c5e4b]"
                : "border-[#c6d4cb] bg-white text-[#264d3e] hover:bg-[#edf3ee]"
            }`}
          >
            <Layers className="h-3.5 w-3.5" />
            {queue?.running
              ? `${t(locale, "queueRunning")} (${queue.tasks.length})`
              : `${t(locale, "queueIdle")} (${queue?.tasks.length ?? 0})`}
          </button>

          <button
            onClick={() => {
              const next: Locale = locale === "zh" ? "en" : "zh";
              setLocale(next);
              saveLocale(next);
            }}
            className="inline-flex items-center gap-1 rounded-md border border-[#c6d4cb] bg-white px-2 py-1 text-[#264d3e] hover:bg-[#edf3ee]"
            title="切换语言 / Switch Language"
          >
            <Globe className="h-3.5 w-3.5" />
            {locale === "zh" ? "EN" : "中文"}
          </button>

          <button
            onClick={() => setSettingsOpen(true)}
            className="inline-flex items-center gap-1 rounded-md border border-[#c6d4cb] bg-white px-2.5 py-1 text-[#264d3e] hover:bg-[#edf3ee]"
          >
            <Settings className="h-3.5 w-3.5" />
            {t(locale, "settingsAi")}
          </button>
        </div>
      </header>

      {/* Main Content Area — Keep stages mounted via CSS hidden so tab switching is 0ms instant! */}
      <main className="relative flex-1 overflow-hidden">
        {!project ? (
          <LibraryView
            projects={library}
            loading={loadingLib}
            onRefresh={refreshLibrary}
            onOpenProject={(detail, initial) => {
              setProject(detail);
              setActivePage(detail.view.page || detail.pages[0] || 1);
              setJumpTarget(null);
              setStudioSyncTarget(null);
              studioFocusRef.current = null;
              setStage(initial ?? (detail.source_kind === "standalone" ? "studio" : "proofread"));
            }}
            onOpenQueue={() => setQueueOpen(true)}
            onNotify={notify}
          />
        ) : (
          <div key={project.root} className="relative h-full w-full">
            {project.source_kind !== "standalone" && (
              <div className={stage === "ocr" ? "h-full w-full" : "hidden"}>
                <OcrStage
                  project={project}
                  ocrProgress={activeOcr}
                  onRefreshProject={refreshCurrentProject}
                  onGoProofread={(page) => {
                    if (page !== undefined) {
                      setActivePage(page);
                      setJumpTarget({ page, seq: Date.now() });
                    }
                    setStage("proofread");
                  }}
                  onNotify={notify}
                />
              </div>
            )}
            <div className={stage === "proofread" ? "h-full w-full" : "hidden"}>
              <ProofreadStage key={project.root}
                project={project}
                active={stage === "proofread"}
                jumpTarget={jumpTarget}
                reloadNonce={dataReloadNonce}
                spotlight={aiSpotlight}
                onClearSpotlight={() => setAiSpotlight(null)}
                onActivePageChange={(page) => {
                  setActivePage(page);
                  studioFocusRef.current = { page };
                }}
                onContentEdited={() => setDataReloadNonce((n) => n + 1)}
                onOpenAiDrawer={() => setAiDrawerOpen(true)}
                onReviewStateChange={(review_state) =>
                  setProject((p) => (p ? { ...p, review_state } : p))
                }
                onNotify={notify}
              />
            </div>
            <div className={stage === "studio" ? "h-full w-full" : "hidden"}>
              <EpubStudioStage key={project.root}
                project={project}
                active={stage === "studio"}
                syncPageTarget={studioSyncTarget}
                reloadNonce={dataReloadNonce}
                onActivePageChange={(page, text) => {
                  setActivePage(page);
                  studioFocusRef.current = { page, text };
                }}
                onContentEdited={() => setDataReloadNonce((n) => n + 1)}
                onJumpToProofread={(page, text) => {
                  setActivePage(page);
                  studioFocusRef.current = { page, text };
                  setJumpTarget({ page, text, seq: Date.now() });
                  setStage("proofread");
                }}
                onTargetedAiCheck={(pages) => {
                  const unique = Array.from(new Set(pages)).sort((a, b) => a - b);
                  if (unique.length === 0) return;
                  setAiPrefillRange({ range: unique.join(", "), seq: Date.now() });
                  setAiDrawerOpen(true);
                  notify(`已为你定位 ${unique.length} 页体检歧义页（P${unique.slice(0, 6).join(", ")}），可在右侧 AI 助手定向核查。`);
                }}
                onNotify={notify}
                onProjectUpdated={refreshCurrentProject}
              />
            </div>
          </div>
        )}
      </main>

      {/* Bottom Status Bar */}
      <footer className="flex h-7 shrink-0 items-center justify-between border-t border-[#d5dfd8] bg-[#edf1eb] px-4 text-xs">
        <span className={`truncate ${statusLog?.error ? "text-[#932e26]" : "text-[#456056]"}`}>
          {statusLog?.msg ?? t(locale, "ready")}
        </span>
        <span className="shrink-0 text-[#547063]">{t(locale, "footerTagline")}</span>
      </footer>

      {/* Unified Non-Blocking AI Assistant Side Drawer */}
      {project && (
        <AiAssistantDrawer
          open={aiDrawerOpen}
          onClose={() => setAiDrawerOpen(false)}
          project={project}
          stage={stage}
          currentPage={activePage}
          prefillRange={aiPrefillRange}
          bookAiProgress={activeBookAi}
          onReviewStateChange={(review_state) =>
            setProject((p) => (p ? { ...p, review_state } : p))
          }
          onJumpToPage={(page) => {
            setActivePage(page);
            setJumpTarget({ page, seq: Date.now() });
            setStage("proofread");
          }}
          onJumpToStudio={(page) => {
            setActivePage(page);
            setStudioSyncTarget({ page, seq: Date.now() });
            setStage("studio");
          }}
          onLocateSuggestion={(page, suggestion) => {
            setActivePage(page);
            setJumpTarget({ page, text: suggestion.original, seq: Date.now() });
            setStage("proofread");
            setAiSpotlight({
              page,
              original: suggestion.original,
              replacement: suggestion.replacement,
              reason: suggestion.reason,
              seq: Date.now(),
            });
          }}
          onProjectDataChanged={() => {
            setDataReloadNonce((n) => n + 1);
            void refreshCurrentProject();
          }}
          onNotify={notify}
          onOpenSettings={() => setSettingsOpen(true)}
        />
      )}

      {/* Non-blocking Background Queue Drawer */}
      <QueueDrawer
        openDrawer={queueOpen}
        queue={queue}
        currentProject={project}
        onClose={() => setQueueOpen(false)}
        onOpenProject={openProjectByRoot}
        onNotify={notify}
        onRefreshQueue={refreshQueue}
      />

      {/* Settings, Multi-Provider AI & Auto-Updater Modal */}
      <SettingsModal key={locale}
        project={project}
        openBook={(root)=>{setSettingsOpen(false);void openProjectByRoot(root);}}
        openModal={settingsOpen}
        onClose={() => setSettingsOpen(false)}
        onNotify={notify}
      />

      {/* Floating Auto-Dismissing Toast Popups */}
      <ToastContainer toasts={toasts} onRemove={removeToast} />
    </div>
    </LocaleContext.Provider>
  );
}
