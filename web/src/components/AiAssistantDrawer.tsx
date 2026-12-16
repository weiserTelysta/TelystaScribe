import { useEffect, useMemo, useRef, useState } from "react";
import {
  Check,
  Crosshair,
  Eye,
  LayoutList,
  Pause,
  Settings,
  Sparkles,
  X,
} from "lucide-react";
import { api } from "../lib/api";
import { useLocale } from "../lib/i18n";
import { Select } from "./ui/Select";
import type {
  AiConfigSnapshot,
  AiProofreadProgressEvent,
  BlockOverride,
  ProjectDetail,
  ReviewState,
  StructureSuggestion,
  Suggestion,
} from "../lib/types";

interface Props {
  open: boolean;
  onClose: () => void;
  project: ProjectDetail;
  stage: "ocr" | "proofread" | "studio";
  currentPage: number;
  bookAiProgress: AiProofreadProgressEvent | null;
  onReviewStateChange: (state: ReviewState) => void;
  onJumpToPage: (page: number) => void;
  onLocateSuggestion: (page: number, suggestion: Suggestion) => void;
  onProjectDataChanged: () => void;
  onNotify: (msg: string, isError?: boolean) => void;
  onOpenSettings: () => void;
}

export function AiAssistantDrawer({
  open,
  onClose,
  project,
  stage,
  currentPage,
  bookAiProgress,
  onReviewStateChange,
  onJumpToPage,
  onLocateSuggestion,
  onProjectDataChanged,
  onNotify,
  onOpenSettings,
}: Props) {
  const { tr } = useLocale();
  const [tab, setTab] = useState<"proofread" | "structure">("proofread");
  const [scope, setScope] = useState<"current" | "all" | "suspect" | "range">("current");
  const [pageRange, setPageRange] = useState("");
  const [busyPage, setBusyPage] = useState(false);
  const [startingBook, setStartingBook] = useState(false);
  const [listScope, setListScope] = useState<"page" | "book">("book");
  const [selectedKey, setSelectedKey] = useState<string | null>(null);
  const cardRefs = useRef<Record<string, HTMLDivElement | null>>({});

  const [structBusy, setStructBusy] = useState(false);
  const [structSuggestions, setStructSuggestions] = useState<StructureSuggestion[]>([]);
  const [aiSnapshot, setAiSnapshot] = useState<AiConfigSnapshot | null>(null);

  useEffect(() => {
    if (open) {
      setTab(stage === "studio" ? "structure" : "proofread");
      void api.getAiConfig().then(setAiSnapshot).catch(() => {});
    }
  }, [open, stage]);

  const switchActiveAiProvider = async (providerId: string) => {
    if (!aiSnapshot) return;
    const prov = aiSnapshot.providers.find((p) => p.config.id === providerId)?.config;
    if (!prov) return;
    const target = { provider_id: prov.id, model: prov.default_model };
    try {
      await api.saveAiConfig({
        providers: aiSnapshot.providers.map((p) => p.config),
        roles: {
          ...aiSnapshot.roles,
          proofread: target,
          structure: target,
        },
        ocr: aiSnapshot.ocr,
      });
      const fresh = await api.getAiConfig();
      setAiSnapshot(fresh);
      onNotify(`已切换当前 AI 为 ${prov.name}（${prov.default_model}）。`);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const reviewState = project.review_state;
  const bookAiRunning = bookAiProgress !== null && !bookAiProgress.finished;

  const currentFinding = useMemo(
    () => reviewState.findings.find((f) => f.page === currentPage),
    [reviewState.findings, currentPage]
  );

  const visionRequestedFindings = useMemo(() => {
    return reviewState.findings
      .map((f) => ({
        page: f.page,
        reasons: f.reasons.filter((r) => r.startsWith("AI 请求查看原图：")),
      }))
      .filter((x) => x.reasons.length > 0);
  }, [reviewState.findings]);

  const pageSuggestions = useMemo(
    () => reviewState.ai_suggestions?.[String(currentPage)] ?? [],
    [reviewState.ai_suggestions, currentPage]
  );

  const allBookSuggestions = useMemo(() => {
    const entries: { page: number; suggestions: Suggestion[] }[] = [];
    const map = reviewState.ai_suggestions ?? {};
    for (const [k, list] of Object.entries(map)) {
      if (list.length > 0) {
        entries.push({ page: Number(k), suggestions: list });
      }
    }
    entries.sort((a, b) => a.page - b.page);
    return entries;
  }, [reviewState.ai_suggestions]);

  const totalBookSuggestions = useMemo(
    () => allBookSuggestions.reduce((acc, item) => acc + item.suggestions.length, 0),
    [allBookSuggestions]
  );

  const displayedGroups = useMemo(
    () =>
      listScope === "page"
        ? pageSuggestions.length > 0
          ? [{ page: currentPage, suggestions: pageSuggestions }]
          : []
        : allBookSuggestions,
    [listScope, pageSuggestions, currentPage, allBookSuggestions]
  );

  const flatItems = useMemo(() => {
    const out: { key: string; page: number; idx: number; suggestion: Suggestion }[] = [];
    for (const group of displayedGroups) {
      group.suggestions.forEach((suggestion, idx) => {
        out.push({
          key: `${group.page}:${idx}:${suggestion.original.slice(0, 24)}`,
          page: group.page,
          idx,
          suggestion,
        });
      });
    }
    return out;
  }, [displayedGroups]);

  const selectAndLocate = (item: {
    key: string;
    page: number;
    idx: number;
    suggestion: Suggestion;
  }) => {
    setSelectedKey(item.key);
    onLocateSuggestion(item.page, item.suggestion);
    window.requestAnimationFrame(() => {
      cardRefs.current[item.key]?.scrollIntoView({
        block: "nearest",
        behavior: "smooth",
      });
    });
  };

  // Keyboard navigation while AI Drawer is open (ignored when typing inside inputs/textareas)
  useEffect(() => {
    if (!open || tab !== "proofread") return;
    const onKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const tag = target?.tagName?.toLowerCase();
      if (tag === "input" || tag === "textarea" || tag === "select" || target?.isContentEditable) {
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
        return;
      }
      if (flatItems.length === 0) return;
      const curIdx = selectedKey ? flatItems.findIndex((x) => x.key === selectedKey) : -1;

      if (e.key === "ArrowDown" || e.key === "j") {
        e.preventDefault();
        const next = flatItems[Math.min(flatItems.length - 1, curIdx + 1)];
        if (next) selectAndLocate(next);
      } else if (e.key === "ArrowUp" || e.key === "k") {
        e.preventDefault();
        const prev = flatItems[curIdx <= 0 ? 0 : curIdx - 1];
        if (prev) selectAndLocate(prev);
      } else if (e.key === "Enter" && curIdx >= 0) {
        e.preventDefault();
        const cur = flatItems[curIdx];
        const nextCandidate = flatItems[curIdx + 1] ?? flatItems[curIdx - 1] ?? null;
        void acceptItems([[cur.page, cur.suggestion]]).then(() => {
          if (nextCandidate) {
            selectAndLocate(nextCandidate);
          } else {
            setSelectedKey(null);
          }
        });
      } else if ((e.key === "Backspace" || e.key === "Delete") && curIdx >= 0) {
        e.preventDefault();
        const cur = flatItems[curIdx];
        const nextCandidate = flatItems[curIdx + 1] ?? flatItems[curIdx - 1] ?? null;
        void rejectSingle(cur.page, cur.idx).then(() => {
          if (nextCandidate) {
            selectAndLocate(nextCandidate);
          } else {
            setSelectedKey(null);
          }
        });
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, tab, flatItems, selectedKey]);

  if (!open) return null;

  const runSinglePageProofread = async (targetPage: number, forceVision: boolean) => {
    setBusyPage(true);
    try {
      const reasons =
        reviewState.findings.find((f) => f.page === targetPage)?.reasons ?? [];
      const res = await api.aiProofreadPage(
        project.root,
        targetPage,
        reasons,
        forceVision
      );
      onReviewStateChange(res.review_state);
      setListScope("page");
      if (res.vision_request) {
        onNotify(
          `原第 ${targetPage} 页生成 ${res.suggestions.length} 条建议；AI 请求查看原图（${res.vision_request}），已标入疑页提示。`
        );
      } else if (res.suggestions.length === 0) {
        onNotify(
          res.used_vision
            ? `原第 ${targetPage} 页已按原图复核完成，未发现需要修改的问题。`
            : `原第 ${targetPage} 页校勘完成，未发现需要修改的错字或排版异常。`
        );
      } else {
        onNotify(
          `原第 ${targetPage} 页生成 ${res.suggestions.length} 条校勘建议${
            res.used_vision ? "（已自动结合原图复核）" : ""
          }。`
        );
      }
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusyPage(false);
    }
  };

  const startProofread = async () => {
    if (scope === "current") {
      await runSinglePageProofread(currentPage, false);
      return;
    }
    setStartingBook(true);
    try {
      const count = await api.startBookAiProofread(
        project.root,
        scope,
        scope === "range" ? pageRange : null,
        false
      );
      setListScope("book");
      onNotify(`已启动 AI 批量校勘（共 ${count} 页，先传文字，AI 需要时再请求原图）。`);
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setStartingBook(false);
    }
  };

  const stopBookProofread = async () => {
    try {
      await api.pauseBookAiProofread(project.root);
      onNotify("正在停止 AI 批量校勘，已完成页的建议均已保留。");
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const acceptItems = async (items: [number, Suggestion][]) => {
    if (items.length === 0) return;
    try {
      const [pagesChanged, applied, updatedReview] =
        await api.applyAiSuggestionsBatch(project.root, items);
      onReviewStateChange(updatedReview);
      if (applied === 0) {
        onNotify("原文片段已变动或不再唯一，未能应用该建议。", true);
        return;
      }
      onProjectDataChanged();
      onNotify(`已采纳 ${applied} 条建议（共更新 ${pagesChanged} 页）。`);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const rejectSingle = async (pageNum: number, idx: number) => {
    const currentList = reviewState.ai_suggestions?.[String(pageNum)] ?? [];
    const remaining = currentList.filter((_, i) => i !== idx);
    try {
      const updated = await api.savePageAiSuggestions(
        project.root,
        pageNum,
        remaining
      );
      onReviewStateChange(updated);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const runStructureAnalysis = async () => {
    setStructBusy(true);
    try {
      const list = await api.aiSuggestStructure(project.root);
      setStructSuggestions(list);
      if (list.length === 0) {
        onNotify("AI 结构分析完成，当前章节与版式结构良好。");
      } else {
        onNotify(`AI 生成 ${list.length} 条 EPUB 结构与版式调整建议。`);
      }
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setStructBusy(false);
    }
  };

  const applyStructureItems = async (items: StructureSuggestion[]) => {
    if (items.length === 0) return;
    try {
      const studio = await api.getBookStudioState(project.root);
      const nextOverrides = { ...studio.structure.block_overrides };
      for (const s of items) {
        const prev: BlockOverride = nextOverrides[s.block_key] ?? {
          role: null,
          align: null,
          no_indent: false,
          page_break_before: false,
          split_chapter_before: false,
          merge_with_previous_chapter: false,
          custom_title: null,
        };
        nextOverrides[s.block_key] = {
          ...prev,
          role: s.role,
          align: s.align ?? prev.align,
          no_indent: s.no_indent || prev.no_indent,
          page_break_before: s.page_break_before || prev.page_break_before,
          split_chapter_before: s.split_chapter_before || prev.split_chapter_before,
        };
      }
      await api.saveStructureConfig(project.root, {
        ...studio.structure,
        block_overrides: nextOverrides,
      });
      const appliedKeys = new Set(items.map((i) => i.block_key));
      setStructSuggestions((prev) =>
        prev.filter((item) => !appliedKeys.has(item.block_key))
      );
      onProjectDataChanged();
      onNotify(`已应用 ${items.length} 条 EPUB 版式建议。`);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  return (
    <aside className="fixed top-13 right-0 bottom-7 z-40 flex w-[410px] max-w-[92vw] flex-col border-l border-[#cfdcd3] bg-[#fafbf8] shadow-xl">
      {/* Drawer Header */}
      <div className="flex items-center justify-between border-b border-[#d5dfd8] bg-[#f2f7f4] px-4 py-2.5">
        <div className="flex items-center gap-2">
          <Sparkles className="h-4 w-4 text-[#1f5d4b]" />
          <span className="text-sm font-semibold text-[#173c30]">
            {tr("AI 助手", "AI Assistant")}
          </span>
        </div>
        <div className="flex items-center gap-1">
          <button
            onClick={onOpenSettings}
            className="inline-flex items-center gap-1 rounded px-2 py-1 text-[11px] text-[#456056] hover:bg-[#e4eee8]"
            title={tr("配置 AI 服务商与 API Key", "Configure AI providers & keys")}
          >
            <Settings className="h-3.5 w-3.5" />
            {tr("模型设置", "Models")}
          </button>
          <button
            onClick={onClose}
            className="rounded p-1 text-[#547063] hover:bg-[#e4eee8]"
            title="收起 AI 助手"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
      </div>

      {/* Saved AI Quick Switcher */}
      {aiSnapshot && aiSnapshot.providers.length > 0 && (
        <div className="flex items-center justify-between gap-2 border-b border-[#d5dfd8] bg-[#f8fbf9] px-4 py-1.5 text-[11px]">
          <span className="shrink-0 text-[#547063]">当前 AI</span>
          <Select
            value={
              aiSnapshot.roles.proofread?.provider_id ??
              aiSnapshot.providers[0]?.config.id ??
              ""
            }
            onChange={(pid) => void switchActiveAiProvider(pid)}
            className="flex-1"
            options={aiSnapshot.providers.map((p) => ({
              value: p.config.id,
              label: `${p.config.name} · ${p.config.default_model || "未填模型"}`,
            }))}
          />
        </div>
      )}

      {/* Mode Switcher Tabs */}
      <div className="grid grid-cols-2 border-b border-[#d5dfd8] bg-white text-xs">
        <button
          onClick={() => setTab("proofread")}
          className={`flex items-center justify-center gap-1.5 border-b-2 py-2.5 font-medium ${
            tab === "proofread"
              ? "border-[#1f5d4b] text-[#173c30]"
              : "border-transparent text-[#5d766b] hover:text-[#173c30]"
          }`}
        >
          <Sparkles className="h-3.5 w-3.5" />
          {tr("校勘与排版修复", "Proofread & Repair")}
          {totalBookSuggestions > 0 && (
            <span className="rounded-full bg-[#e3f2eb] px-1.5 py-0.2 text-[10px] text-[#1c5e4b]">
              {totalBookSuggestions}
            </span>
          )}
        </button>
        <button
          onClick={() => setTab("structure")}
          className={`flex items-center justify-center gap-1.5 border-b-2 py-2.5 font-medium ${
            tab === "structure"
              ? "border-[#1f5d4b] text-[#173c30]"
              : "border-transparent text-[#5d766b] hover:text-[#173c30]"
          }`}
        >
          <LayoutList className="h-3.5 w-3.5" />
          {tr("EPUB 结构分析", "EPUB Structure")}
          {structSuggestions.length > 0 && (
            <span className="rounded-full bg-[#e3f2eb] px-1.5 py-0.2 text-[10px] text-[#1c5e4b]">
              {structSuggestions.length}
            </span>
          )}
        </button>
      </div>

      {/* Tab Body */}
      {tab === "proofread" ? (
        <div className="flex flex-1 flex-col overflow-hidden">
          {/* Unified Proofread Control Card */}
          <div className="space-y-2.5 border-b border-[#d5dfd8] bg-[#f4f8f5] p-3.5 text-xs">
            <div className="flex items-center gap-2">
              <div className="flex-1">
                <Select
                  disabled={bookAiRunning || busyPage || startingBook}
                  value={scope}
                  onChange={(v) => setScope(v as typeof scope)}
                  className="w-full"
                  options={[
                    {
                      value: "current",
                      label:
                        project.source_kind === "standalone"
                          ? `当前章（第 ${currentPage} 章）`
                          : `当前页（原第 ${currentPage} 页）`,
                    },
                    {
                      value: "all",
                      label: `全书已识别页（${project.pages.length} 页）`,
                    },
                    {
                      value: "suspect",
                      label: `仅疑页（${reviewState.findings.length} 页）`,
                    },
                    { value: "range", label: "自定义页码范围" },
                  ]}
                />
              </div>

              {bookAiRunning ? (
                <button
                  onClick={stopBookProofread}
                  className="inline-flex shrink-0 items-center gap-1 rounded-md bg-[#9e4029] px-3 py-1.5 font-medium text-white hover:bg-[#823320]"
                >
                  <Pause className="h-3.5 w-3.5" />
                  停止
                </button>
              ) : (
                <button
                  disabled={busyPage || startingBook}
                  onClick={() => void startProofread()}
                  className="inline-flex shrink-0 items-center gap-1 rounded-md bg-[#1f5d4b] px-3 py-1.5 font-medium text-white hover:bg-[#184b3c] disabled:opacity-50"
                >
                  <Sparkles
                    className={`h-3.5 w-3.5 ${
                      busyPage || startingBook ? "animate-spin" : ""
                    }`}
                  />
                  {busyPage
                    ? "校勘中…"
                    : startingBook
                      ? "启动中…"
                      : "开始校勘"}
                </button>
              )}
            </div>

            {scope === "range" && (
              <input
                disabled={bookAiRunning || startingBook}
                value={pageRange}
                onChange={(e) => setPageRange(e.target.value)}
                placeholder="输入页码范围，例如 1-20, 35"
                className="w-full rounded-md border border-[#bfd0c5] bg-white px-2.5 py-1.5 text-xs"
              />
            )}

            <div className="flex items-center justify-between gap-2 text-[11px] text-[#547063]">
              <span>先传纯文字校勘与排版修复；仅当 AI 主动请求时才附原图或标疑页。</span>
              {scope === "current" && project.source_kind !== "standalone" && (
                <button
                  disabled={busyPage || bookAiRunning}
                  onClick={() => void runSinglePageProofread(currentPage, true)}
                  className="inline-flex shrink-0 items-center gap-1 rounded border border-[#c6d4cb] bg-white px-2 py-0.5 text-[11px] text-[#264d3e] hover:bg-[#edf3ee] disabled:opacity-40"
                  title="强制将当前页扫描图连同文本发送给多模态模型"
                >
                  <Eye className="h-3 w-3" />
                  强制看图
                </button>
              )}
            </div>

            {bookAiRunning && bookAiProgress && (
              <div className="space-y-1 pt-1">
                <div className="flex justify-between text-[11px] text-[#264d3e]">
                  <span className="truncate">{bookAiProgress.message}</span>
                  <span className="shrink-0 font-medium">
                    {bookAiProgress.done}/{bookAiProgress.total}
                  </span>
                </div>
                <div className="h-1.5 overflow-hidden rounded-full bg-[#cfe2d7]">
                  <div
                    className="h-full rounded-full bg-[#1f5d4b] transition-all"
                    style={{
                      width: `${Math.round(
                        (bookAiProgress.done / Math.max(1, bookAiProgress.total)) * 100
                      )}%`,
                    }}
                  />
                </div>
              </div>
            )}
          </div>

          {/* Scrollable Review Queue */}
          <div className="flex-1 space-y-3 overflow-y-auto p-3.5 text-xs">
            {/* Pages where AI explicitly requested the scanned image */}
            {visionRequestedFindings.length > 0 && (
              <div className="rounded-lg border border-[#e6d19e] bg-[#fdf7e7] p-2.5">
                <div className="mb-1.5 flex items-center gap-1.5 font-semibold text-[#7b5214]">
                  <Eye className="h-3.5 w-3.5" />
                  AI 请求查看原图确认（{visionRequestedFindings.length} 页）
                </div>
                <div className="space-y-1.5">
                  {visionRequestedFindings.map((item) => (
                    <div
                      key={item.page}
                      className="flex items-start justify-between gap-2 rounded bg-white/80 px-2 py-1.5 text-[11px]"
                    >
                      <div className="min-w-0 flex-1">
                        <span className="font-medium text-[#7b5214]">
                          原第 {item.page} 页：
                        </span>
                        <span className="text-[#5a4218]">
                          {item.reasons
                            .map((r) => r.replace(/^AI 请求查看原图：/, ""))
                            .join("；")}
                        </span>
                      </div>
                      <div className="flex shrink-0 gap-1">
                        <button
                          onClick={() => onJumpToPage(item.page)}
                          className="rounded border border-[#dfca95] bg-white px-1.5 py-0.5 text-[10px] text-[#7b5214] hover:bg-[#faf0d3]"
                        >
                          看原图
                        </button>
                        <button
                          disabled={busyPage}
                          onClick={() => void runSinglePageProofread(item.page, true)}
                          className="rounded bg-[#8a5d17] px-1.5 py-0.5 text-[10px] text-white hover:bg-[#704b11] disabled:opacity-40"
                          title="使用已绑定的多模态模型重新看图复核本页"
                        >
                          送图复核
                        </button>
                      </div>
                    </div>
                  ))}
                </div>
              </div>
            )}

            {/* Suggestions Header */}
            <div className="flex items-center justify-between">
              <div className="inline-flex rounded border border-[#c6d4cb] bg-white p-0.5 text-[11px]">
                <button
                  onClick={() => setListScope("page")}
                  className={`rounded px-2 py-0.5 ${
                    listScope === "page"
                      ? "bg-[#1f5d4b] font-medium text-white"
                      : "text-[#456056]"
                  }`}
                >
                  本页 ({pageSuggestions.length})
                </button>
                <button
                  onClick={() => setListScope("book")}
                  className={`rounded px-2 py-0.5 ${
                    listScope === "book"
                      ? "bg-[#1f5d4b] font-medium text-white"
                      : "text-[#456056]"
                  }`}
                >
                  全书 ({totalBookSuggestions})
                </button>
              </div>
              {displayedGroups.length > 0 && (
                <button
                  onClick={() => {
                    const items: [number, Suggestion][] = displayedGroups.flatMap((g) =>
                      g.suggestions.map((s) => [g.page, s] as [number, Suggestion])
                    );
                    void acceptItems(items);
                  }}
                  className="inline-flex items-center gap-1 rounded bg-[#1f5d4b] px-2 py-1 text-[11px] font-medium text-white hover:bg-[#184b3c]"
                >
                  <Check className="h-3 w-3" />
                  采纳当前列表
                </button>
              )}
            </div>

            {displayedGroups.length === 0 ? (
              <div className="rounded-lg border border-dashed border-[#cfdcd3] bg-white px-4 py-8 text-center text-[#688075]">
                <p>当前没有待审阅的 AI 校勘建议。</p>
                <p className="mt-1 text-[11px] text-[#84998f]">
                  选择上方范围并点击「开始校勘」，所有建议都会经过原文锚点校验，仅在你点击采纳后写入正文。
                </p>
                {currentFinding && (
                  <p className="mt-2 text-[11px] text-[#8a5d17]">
                    本页静态疑点：{currentFinding.reasons.join("；")}
                  </p>
                )}
              </div>
            ) : (
              <div className="space-y-2.5">
                {displayedGroups.map((group) => (
                  <div key={group.page} className="space-y-1.5">
                    {listScope === "book" && (
                      <div className="flex items-center justify-between pt-1 text-[11px]">
                        <button
                          onClick={() => onJumpToPage(group.page)}
                          className="font-semibold text-[#1f5d4b] hover:underline"
                        >
                          原第 {group.page} 页（{group.suggestions.length} 条）→ 定位核对
                        </button>
                      </div>
                    )}
                    {group.suggestions.map((s, idx) => {
                      const itemKey = `${group.page}:${idx}:${s.original.slice(0, 24)}`;
                      const isSelected = selectedKey === itemKey;
                      return (
                        <div
                          key={itemKey}
                          ref={(el) => {
                            cardRefs.current[itemKey] = el;
                          }}
                          onClick={() =>
                            selectAndLocate({
                              key: itemKey,
                              page: group.page,
                              idx,
                              suggestion: s,
                            })
                          }
                          className={`cursor-pointer rounded-lg border p-2.5 transition ${
                            isSelected
                              ? "border-[#1f5d4b] bg-[#f1f9f5] ring-2 ring-[#1f5d4b]/25 shadow-sm"
                              : "border-[#d5dfd8] bg-white shadow-2xs hover:border-[#8bb3a3]"
                          }`}
                        >
                          <div className="space-y-1 font-mono text-[11px]">
                            <div className="rounded bg-[#fceee9] px-1.5 py-0.5 break-all text-[#982f1b] line-through">
                              {s.original}
                            </div>
                            <div className="rounded bg-[#e6f4ec] px-1.5 py-0.5 break-all text-[#165742]">
                              {s.replacement}
                            </div>
                          </div>
                          <div className="mt-2 flex items-center justify-between gap-2">
                            <span className="flex items-center gap-1 text-[11px] text-[#547063]">
                              {isSelected && (
                                <Crosshair className="h-3 w-3 shrink-0 text-[#1f5d4b]" />
                              )}
                              {s.reason}
                            </span>
                            <div
                              className="flex shrink-0 gap-1"
                              onClick={(e) => e.stopPropagation()}
                            >
                              <button
                                onClick={() => void acceptItems([[group.page, s]])}
                                className="rounded bg-[#1f5d4b] px-2 py-0.5 text-[11px] text-white hover:bg-[#184b3c]"
                              >
                                采纳
                              </button>
                              <button
                                onClick={() => void rejectSingle(group.page, idx)}
                                className="rounded border border-[#c6d4cb] px-2 py-0.5 text-[11px] text-[#547063] hover:bg-[#edf3ee]"
                              >
                                忽略
                              </button>
                            </div>
                          </div>
                        </div>
                      );
                    })}
                  </div>
                ))}
              </div>
            )}
          </div>

          <div className="border-t border-[#d5dfd8] bg-[#f2f6f1] px-3.5 py-1.5 text-[10px] text-[#547063]">
            点击卡片定位原文 · <kbd className="rounded bg-white px-1 py-0.5 shadow-2xs">↑</kbd>/
            <kbd className="rounded bg-white px-1 py-0.5 shadow-2xs">↓</kbd> 切换 ·{" "}
            <kbd className="rounded bg-white px-1 py-0.5 shadow-2xs">Enter</kbd> 采纳 ·{" "}
            <kbd className="rounded bg-white px-1 py-0.5 shadow-2xs">Del</kbd> 忽略 ·{" "}
            <kbd className="rounded bg-white px-1 py-0.5 shadow-2xs">Esc</kbd> 收起
          </div>
        </div>
      ) : (
        <div className="flex flex-1 flex-col overflow-hidden">
          <div className="space-y-2.5 border-b border-[#d5dfd8] bg-[#f4f8f5] p-3.5 text-xs">
            <p className="leading-relaxed text-[#456056]">
              分析全书段落块，自动识别多级标题（H1/H2/H3）、扉页居中、引文、诗行、注文、分页与拆章建议，绝不改动正文文字。
            </p>
            <div className="flex items-center gap-2">
              <button
                disabled={structBusy}
                onClick={() => void runStructureAnalysis()}
                className="inline-flex flex-1 items-center justify-center gap-1.5 rounded-md bg-[#1f5d4b] px-3 py-1.5 font-medium text-white hover:bg-[#184b3c] disabled:opacity-50"
              >
                <Sparkles className={`h-3.5 w-3.5 ${structBusy ? "animate-spin" : ""}`} />
                {structBusy ? "正在分析全书版式结构…" : "分析全书 EPUB 结构"}
              </button>
              {structSuggestions.length > 0 && (
                <button
                  onClick={() => void applyStructureItems(structSuggestions)}
                  className="inline-flex shrink-0 items-center gap-1 rounded-md border border-[#1f5d4b] bg-white px-2.5 py-1.5 font-medium text-[#1f5d4b] hover:bg-[#edf5f1]"
                >
                  <Check className="h-3.5 w-3.5" />
                  全部应用
                </button>
              )}
            </div>
          </div>

          <div className="flex-1 space-y-2 overflow-y-auto p-3.5 text-xs">
            {structSuggestions.length === 0 ? (
              <div className="rounded-lg border border-dashed border-[#cfdcd3] bg-white px-4 py-8 text-center text-[#688075]">
                点击上方按钮即可基于当前书稿生成 EPUB 版式建议，审阅后可逐条或一键应用。
              </div>
            ) : (
              structSuggestions.map((s) => (
                <div
                  key={s.block_key}
                  className="rounded-lg border border-[#d5dfd8] bg-white p-2.5 shadow-2xs"
                >
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="rounded bg-[#edf3ee] px-1.5 py-0.5 font-mono text-[10px] text-[#355348]">
                      {s.block_key}
                    </span>
                    <span className="rounded bg-[#e3f2eb] px-1.5 py-0.5 text-[10px] font-medium text-[#1b5c48]">
                      {s.role}
                    </span>
                    {s.align && (
                      <span className="rounded bg-[#f0f4f1] px-1.5 py-0.5 text-[10px] text-[#456056]">
                        对齐: {s.align}
                      </span>
                    )}
                    {s.no_indent && (
                      <span className="rounded bg-[#f0f4f1] px-1.5 py-0.5 text-[10px] text-[#456056]">
                        无首行缩进
                      </span>
                    )}
                    {s.page_break_before && (
                      <span className="rounded bg-[#f0f4f1] px-1.5 py-0.5 text-[10px] text-[#456056]">
                        段前分页
                      </span>
                    )}
                    {s.split_chapter_before && (
                      <span className="rounded bg-[#fef3e0] px-1.5 py-0.5 text-[10px] text-[#8a5d17]">
                        拆新章
                      </span>
                    )}
                  </div>
                  <div className="mt-1.5 flex items-center justify-between gap-2">
                    <span className="text-[11px] text-[#547063]">{s.reason}</span>
                    <div className="flex shrink-0 gap-1">
                      <button
                        onClick={() => void applyStructureItems([s])}
                        className="rounded bg-[#1f5d4b] px-2 py-0.5 text-[11px] text-white hover:bg-[#184b3c]"
                      >
                        应用
                      </button>
                      <button
                        onClick={() =>
                          setStructSuggestions((prev) =>
                            prev.filter((item) => item.block_key !== s.block_key)
                          )
                        }
                        className="rounded border border-[#c6d4cb] px-2 py-0.5 text-[11px] text-[#547063] hover:bg-[#edf3ee]"
                      >
                        忽略
                      </button>
                    </div>
                  </div>
                </div>
              ))
            )}
          </div>
        </div>
      )}
    </aside>
  );
}
