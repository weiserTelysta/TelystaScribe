import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  BookOpen,
  FileEdit,
  Globe,
  Layers,
  LayoutGrid,
  ScanText,
  Settings,
} from "lucide-react";
import { api } from "./lib/api";
import { loadLocale, saveLocale, t, type Locale } from "./lib/i18n";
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
import { SettingsModal } from "./components/SettingsModal";

type Stage = "ocr" | "proofread" | "studio";

export default function App() {
  const [library, setLibrary] = useState<ProjectSummary[]>([]);
  const [loadingLib, setLoadingLib] = useState(false);
  const [project, setProject] = useState<ProjectDetail | null>(null);
  const [stage, setStage] = useState<Stage>("proofread");
  const [jumpPage, setJumpPage] = useState<number | undefined>(undefined);

  const [queue, setQueue] = useState<QueueSnapshot | null>(null);
  const [queueOpen, setQueueOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [locale, setLocale] = useState<Locale>(() => loadLocale());
  const [ocrEvents, setOcrEvents] = useState<Record<string, OcrProgressEvent>>({});
  const [aiBookEvents, setAiBookEvents] = useState<
    Record<string, AiProofreadProgressEvent>
  >({});
  const [toast, setToast] = useState<{ msg: string; error: boolean } | null>(null);

  const notify = useCallback((msg: string, isError = false) => {
    setToast({ msg, error: isError });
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
      setStage(detail.source_kind === "standalone" ? "studio" : "proofread");
    } catch (e) {
      notify(String(e), true);
    }
  };

  const activeOcr = project ? ocrEvents[project.root] ?? null : null;

  return (
    <div className="flex h-screen flex-col overflow-hidden bg-[#f4f6f2]">
      {/* Global Top Bar */}
      <header className="flex h-13 shrink-0 items-center justify-between gap-3 border-b border-[#d5dfd8] bg-[#fafbf8] px-4">
        <div className="flex min-w-0 items-center gap-3">
          <button
            onClick={() => {
              setProject(null);
              void refreshLibrary();
            }}
            className="flex items-center gap-2 text-lg font-bold tracking-tight text-[#173c30] hover:text-[#1f5d4b]"
          >
            <img
              src="/app-icon.png"
              alt="TelystaScribe"
              className="h-7 w-7 rounded-md shadow-2xs"
            />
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
                    onClick={() => setStage("ocr")}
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
                  onClick={() => setStage("proofread")}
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
                  onClick={() => setStage("studio")}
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

        {/* Right Global Controls: Background Queue Capsule + Language + Settings */}
        <div className="flex shrink-0 items-center gap-2 text-xs">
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
              setJumpPage(undefined);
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
                    setJumpPage(page);
                    setStage("proofread");
                  }}
                  onNotify={notify}
                />
              </div>
            )}
            <div className={stage === "proofread" ? "h-full w-full" : "hidden"}>
              <ProofreadStage
                project={project}
                initialPage={jumpPage}
                bookAiProgress={aiBookEvents[project.root] ?? null}
                onReviewStateChange={(review_state) =>
                  setProject((p) => (p ? { ...p, review_state } : p))
                }
                onNotify={notify}
              />
            </div>
            <div className={stage === "studio" ? "h-full w-full" : "hidden"}>
              <EpubStudioStage
                project={project}
                active={stage === "studio"}
                onJumpToProofread={(page) => {
                  setJumpPage(page);
                  setStage("proofread");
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
        <span className={toast?.error ? "text-[#932e26]" : "text-[#456056]"}>
          {toast?.msg ?? t(locale, "ready")}
        </span>
        <span className="text-[#547063]">{t(locale, "footerTagline")}</span>
      </footer>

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
      <SettingsModal
        openModal={settingsOpen}
        onClose={() => setSettingsOpen(false)}
        onNotify={notify}
      />
    </div>
  );
}
