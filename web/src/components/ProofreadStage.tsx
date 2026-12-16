import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  BookOpen,
  Check,
  CheckCircle2,
  ChevronLeft,
  ChevronRight,
  Columns2,
  Eye,
  FileCode2,
  GitCompare,
  Pause,
  RefreshCw,
  RotateCcw,
  Search,
  Sparkles,
  Wand2,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import { api } from "../lib/api";
import { Select } from "./ui/Select";
import type {
  AiProofreadProgressEvent,
  Boundary,
  CompiledPreview,
  Finding,
  PagePayload,
  ProjectDetail,
  ReviewState,
  SearchMatch,
  Suggestion,
} from "../lib/types";

interface Props {
  project: ProjectDetail;
  initialPage?: number;
  bookAiProgress: AiProofreadProgressEvent | null;
  onReviewStateChange: (state: ReviewState) => void;
  onNotify: (msg: string, isError?: boolean) => void;
}

type ReaderTheme = "paper" | "sepia" | "dark";

const READER_THEMES: Record<
  ReaderTheme,
  { label: string; bg: string; fg: string; frame: string }
> = {
  paper: { label: "纸白", bg: "#ffffff", fg: "#1b2421", frame: "#d9e2dc" },
  sepia: { label: "护眼", bg: "#f7f1e3", fg: "#33291e", frame: "#dfd3bc" },
  dark: { label: "深色", bg: "#1c2020", fg: "#d8dfdc", frame: "#333c3a" },
};

export function ProofreadStage({
  project,
  initialPage,
  bookAiProgress,
  onReviewStateChange,
  onNotify,
}: Props) {
  const pages = project.pages;
  const [pageIdx, setPageIdx] = useState(() => {
    const target = initialPage ?? project.view.page;
    const found = pages.indexOf(target);
    return found >= 0 ? found : 0;
  });
  const currentPage = pages[pageIdx] ?? pages[0] ?? 1;

  const [payload, setPayload] = useState<PagePayload | null>(null);
  const [draftText, setDraftText] = useState("");
  const [dirty, setDirty] = useState(false);
  const [saving, setSaving] = useState(false);
  const [previewUrl, setPreviewUrl] = useState<string | null>(null);
  const [previewError, setPreviewError] = useState<string | null>(null);
  const [zoom, setZoom] = useState(1);
  const [splitPct, setSplitPct] = useState(46);
  const [pageInput, setPageInput] = useState(String(currentPage));
  const [showOriginalDiff, setShowOriginalDiff] = useState(false);

  // Right pane display mode: raw source / reader preview / split edit+reader
  const [rightMode, setRightMode] = useState<"edit" | "reader" | "both">("both");
  const [readerVertical, setReaderVertical] = useState(project.view.vertical);
  const [readerTheme, setReaderTheme] = useState<ReaderTheme>("paper");
  const [readerFontScale, setReaderFontScale] = useState(100);
  const [pageReaderPreview, setPageReaderPreview] = useState<CompiledPreview | null>(
    null
  );

  // Search & Replace
  const [showSearch, setShowSearch] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [replaceQuery, setReplaceQuery] = useState("");
  const [searchResults, setSearchResults] = useState<SearchMatch[]>([]);
  const [caseSensitive, setCaseSensitive] = useState(true);

  // Whole-book AI Proofread panel (AI automatically decides when to invoke vision!)
  const [showBookAiPanel, setShowBookAiPanel] = useState(false);
  const [bookAiScope, setBookAiScope] = useState<"all" | "suspect" | "range">("all");
  const [bookAiRange, setBookAiRange] = useState("");
  const [bookAiStarting, setBookAiStarting] = useState(false);
  const [bookAiFeedback, setBookAiFeedback] = useState<{ ok: boolean; text: string } | null>(
    null
  );
  const [suggestionScopeTab, setSuggestionScopeTab] = useState<"page" | "book">("page");

  const scanCacheRef = useRef<Map<string, string>>(new Map());

  const [reviewState, setReviewState] = useState<ReviewState>(project.review_state);
  const [scanning, setScanning] = useState(false);
  const [aiBusy, setAiBusy] = useState(false);
  const [filterMode, setFilterMode] = useState<"all" | "suspect" | "unreviewed">("all");
  const [hygieneUndo, setHygieneUndo] = useState<string | null>(null);
  const [showHygiene, setShowHygiene] = useState(false);
  const scanScrollRef = useRef<HTMLDivElement>(null);
  const panState = useRef<{ active: boolean; x: number; y: number; sl: number; st: number }>({
    active: false,
    x: 0,
    y: 0,
    sl: 0,
    st: 0,
  });

  const saveTimerRef = useRef<number | null>(null);
  const previewTimerRef = useRef<number | null>(null);
  const latestTextRef = useRef(draftText);
  latestTextRef.current = draftText;
  const dirtyRef = useRef(dirty);
  dirtyRef.current = dirty;
  const currentPageRef = useRef(currentPage);
  currentPageRef.current = currentPage;
  const containerRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    setReviewState(project.review_state);
  }, [project.review_state]);

  useEffect(() => {
    if (initialPage !== undefined) {
      const idx = pages.indexOf(initialPage);
      if (idx >= 0) setPageIdx(idx);
    }
  }, [initialPage, pages]);

  const flushSave = useCallback(async () => {
    if (saveTimerRef.current) {
      window.clearTimeout(saveTimerRef.current);
      saveTimerRef.current = null;
    }
    if (!dirtyRef.current) return;
    setSaving(true);
    try {
      await api.savePageText(project.root, currentPageRef.current, latestTextRef.current);
      setDirty(false);
    } catch (e) {
      onNotify(`保存失败：${e}`, true);
    } finally {
      setSaving(false);
    }
  }, [project.root, onNotify]);

  // Compile live single-page reader preview whenever page or text changes
  const refreshReaderPreview = useCallback(
    async (pageNum: number, textVal: string) => {
      try {
        const compiled = await api.compilePagePreview(project.root, pageNum, textVal);
        setPageReaderPreview(compiled);
      } catch {
        // Ignore transient compile error while typing incomplete markup
      }
    },
    [project.root]
  );

  // Load page data + PDF preview
  useEffect(() => {
    let active = true;
    setPageInput(String(currentPage));
    setPreviewError(null);
    setPreviewUrl(null);

    api
      .loadPageData(project.root, currentPage)
      .then((data) => {
        if (!active) return;
        setPayload(data);
        const text = data.text ?? "";
        setDraftText(text);
        setDirty(false);
        void refreshReaderPreview(currentPage, text);
      })
      .catch((e) => {
        if (active) onNotify(String(e), true);
      });

    if (project.source_kind !== "standalone") {
      const cacheKey = `${project.root}:${currentPage}`;
      const cached = scanCacheRef.current.get(cacheKey);
      if (cached) {
        setPreviewUrl(cached);
      } else {
        api
          .renderPdfPagePng(project.root, currentPage)
          .then((url) => {
            scanCacheRef.current.set(cacheKey, url);
            if (scanCacheRef.current.size > 20) {
              const firstKey = scanCacheRef.current.keys().next().value;
              if (firstKey) scanCacheRef.current.delete(firstKey);
            }
            if (active) setPreviewUrl(url);
          })
          .catch((e) => {
            const msg = String(e);
            if (active && !msg.includes("SUPERSEDED")) {
              setPreviewError(msg);
            }
          });
      }
      // Quietly prefetch next page into cache so flipping forward feels instant
      const nextNum = pages[pageIdx + 1];
      if (nextNum !== undefined) {
        const nextKey = `${project.root}:${nextNum}`;
        if (!scanCacheRef.current.has(nextKey)) {
          window.setTimeout(() => {
            if (!active || scanCacheRef.current.has(nextKey)) return;
            api
              .renderPdfPagePng(project.root, nextNum)
              .then((url) => {
                scanCacheRef.current.set(nextKey, url);
              })
              .catch(() => {});
          }, 450);
        }
      }
    }

    return () => {
      active = false;
    };
  }, [project.root, project.source_kind, currentPage, onNotify, refreshReaderPreview]);

  useEffect(() => {
    return () => {
      void flushSave();
    };
  }, [flushSave]);

  const navigateToIndex = useCallback(
    async (nextIdx: number) => {
      if (nextIdx < 0 || nextIdx >= pages.length || nextIdx === pageIdx) return;
      await flushSave();
      setPageIdx(nextIdx);
    },
    [flushSave, pageIdx, pages.length]
  );

  const navigateToPage = useCallback(
    async (pageNum: number) => {
      const idx = pages.indexOf(pageNum);
      if (idx >= 0) {
        await navigateToIndex(idx);
      } else {
        onNotify(`原第 ${pageNum} 页不在当前项目选页范围内。`, true);
        setPageInput(String(currentPage));
      }
    },
    [pages, navigateToIndex, onNotify, currentPage]
  );

  const handleTextChange = (val: string) => {
    setDraftText(val);
    setDirty(true);
    if (saveTimerRef.current) window.clearTimeout(saveTimerRef.current);
    saveTimerRef.current = window.setTimeout(() => {
      void flushSave();
    }, 650);
    if (previewTimerRef.current) window.clearTimeout(previewTimerRef.current);
    previewTimerRef.current = window.setTimeout(() => {
      void refreshReaderPreview(currentPageRef.current, val);
    }, 320);
  };

  const changeBoundary = async (next: Boundary) => {
    try {
      await api.savePageBoundary(project.root, currentPage, next);
      setPayload((p) => (p ? { ...p, boundary: next } : p));
      onNotify("接段设置已保存。");
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const toggleReviewed = async () => {
    if (!payload) return;
    try {
      const next = await api.togglePageReviewed(
        project.root,
        currentPage,
        !payload.is_reviewed
      );
      setReviewState(next);
      onReviewStateChange(next);
      setPayload({ ...payload, is_reviewed: !payload.is_reviewed });
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const revertToOcr = async () => {
    try {
      const text = await api.revertPageToOcr(project.root, currentPage);
      const val = text ?? "";
      setDraftText(val);
      setDirty(false);
      setPayload((p) => (p ? { ...p, is_edited: false, text } : p));
      void refreshReaderPreview(currentPage, val);
      onNotify("已还原为本页原始 OCR 稿。");
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const runScan = async () => {
    setScanning(true);
    try {
      await flushSave();
      const next = await api.runStaticReview(project.root);
      setReviewState(next);
      onReviewStateChange(next);
      onNotify(
        `全书质检完成：共标记 ${next.findings.length} 页建议复核。${next.warning ?? ""}`
      );
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setScanning(false);
    }
  };

  const currentFinding: Finding | undefined = useMemo(
    () => reviewState.findings.find((f) => f.page === currentPage),
    [reviewState.findings, currentPage]
  );

  const pageSuggestions: Suggestion[] = useMemo(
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

  const totalBookSuggestionCount = useMemo(
    () => allBookSuggestions.reduce((acc, item) => acc + item.suggestions.length, 0),
    [allBookSuggestions]
  );

  const stepSuspect = async (forward: boolean) => {
    const list = reviewState.findings.map((f) => f.page).sort((a, b) => a - b);
    if (list.length === 0) return;
    let target = list[0];
    if (forward) {
      target = list.find((p) => p > currentPage) ?? list[0];
    } else {
      const prevs = list.filter((p) => p < currentPage);
      target = prevs.length > 0 ? prevs[prevs.length - 1] : list[list.length - 1];
    }
    await navigateToPage(target);
  };

  const runAiProofread = async (useVision: boolean) => {
    setAiBusy(true);
    try {
      await flushSave();
      const list = await api.aiProofreadPage(
        project.root,
        currentPage,
        currentFinding?.reasons ?? [],
        useVision
      );
      const nextMap = { ...(reviewState.ai_suggestions ?? {}) };
      if (list.length === 0) {
        delete nextMap[String(currentPage)];
      } else {
        nextMap[String(currentPage)] = list;
      }
      const nextReview = { ...reviewState, ai_suggestions: nextMap };
      setReviewState(nextReview);
      onReviewStateChange(nextReview);
      setSuggestionScopeTab("page");
      if (list.length === 0) {
        onNotify("AI 校勘完成，未发现需要修改的错字或异常。");
      } else {
        onNotify(`AI 生成 ${list.length} 条带原文锚点的校勘建议，请核对后采纳。`);
      }
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setAiBusy(false);
    }
  };

  const startWholeBookAi = async () => {
    setBookAiStarting(true);
    setBookAiFeedback({ ok: true, text: "正在初始化 AI 全文校勘与排版修复任务…" });
    try {
      await flushSave();
      const count = await api.startBookAiProofread(
        project.root,
        bookAiScope,
        bookAiScope === "range" ? bookAiRange : null,
        false
      );
      setSuggestionScopeTab("book");
      const msg = `已启动 AI 全文校勘与排版修复（共 ${count} 页，AI 将自动判断疑难页是否看图复核）。`;
      setBookAiFeedback({ ok: true, text: msg });
      onNotify(msg);
    } catch (e) {
      const err = String(e);
      setBookAiFeedback({ ok: false, text: err });
      onNotify(err, true);
    } finally {
      setBookAiStarting(false);
    }
  };

  const stopWholeBookAi = async () => {
    try {
      await api.pauseBookAiProofread(project.root);
      onNotify("正在停止 AI 全文校勘，已完成页的建议均已保留。");
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const acceptSingleSuggestion = async (pageNum: number, s: Suggestion) => {
    try {
      await flushSave();
      const [, applied, updatedReview] = await api.applyAiSuggestionsBatch(
        project.root,
        [[pageNum, s]]
      );
      setReviewState(updatedReview);
      onReviewStateChange(updatedReview);
      if (applied === 0) {
        onNotify("原文片段已变动或不再唯一，未能应用该条建议。", true);
        return;
      }
      if (pageNum === currentPage) {
        const refreshed = await api.loadPageData(project.root, currentPage);
        setPayload(refreshed);
        const val = refreshed.text ?? "";
        setDraftText(val);
        setDirty(false);
        void refreshReaderPreview(currentPage, val);
      }
      onNotify(`已采纳原第 ${pageNum} 页的 1 条建议。`);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const rejectSingleSuggestion = async (pageNum: number, idx: number) => {
    const currentList = reviewState.ai_suggestions?.[String(pageNum)] ?? [];
    const remaining = currentList.filter((_, i) => i !== idx);
    try {
      const updated = await api.savePageAiSuggestions(project.root, pageNum, remaining);
      setReviewState(updated);
      onReviewStateChange(updated);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const acceptBatchSuggestions = async (items: [number, Suggestion][]) => {
    if (items.length === 0) return;
    try {
      await flushSave();
      const [pagesChanged, applied, updatedReview] =
        await api.applyAiSuggestionsBatch(project.root, items);
      setReviewState(updatedReview);
      onReviewStateChange(updatedReview);
      const refreshed = await api.loadPageData(project.root, currentPage);
      setPayload(refreshed);
      const val = refreshed.text ?? "";
      setDraftText(val);
      setDirty(false);
      void refreshReaderPreview(currentPage, val);
      onNotify(`已批量采纳 ${applied} 条建议（共更新 ${pagesChanged} 页）。`);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const runSearch = async () => {
    if (!searchQuery) {
      setSearchResults([]);
      return;
    }
    try {
      await flushSave();
      const res = await api.searchBook(project.root, searchQuery, caseSensitive);
      setSearchResults(res);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const runReplaceAll = async () => {
    if (!searchQuery) return;
    try {
      await flushSave();
      const [pagesChanged, count] = await api.replaceBookAll(
        project.root,
        searchQuery,
        replaceQuery,
        caseSensitive
      );
      onNotify(`全书替换完成：共修改 ${pagesChanged} 页，替换 ${count} 处。`);
      const refreshed = await api.loadPageData(project.root, currentPage);
      setPayload(refreshed);
      const val = refreshed.text ?? "";
      setDraftText(val);
      setDirty(false);
      void refreshReaderPreview(currentPage, val);
      void runSearch();
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  // Keyboard shortcuts
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const mod = e.metaKey || e.ctrlKey;
      if (mod && e.key === "ArrowLeft") {
        e.preventDefault();
        void navigateToIndex(pageIdx - 1);
      } else if (mod && e.key === "ArrowRight") {
        e.preventDefault();
        void navigateToIndex(pageIdx + 1);
      } else if (mod && e.key.toLowerCase() === "f") {
        e.preventDefault();
        setShowSearch((s) => !s);
      } else if (mod && e.key.toLowerCase() === "s") {
        e.preventDefault();
        void flushSave();
      } else if (mod && e.key.toLowerCase() === "j" && payload?.has_adjacent_previous) {
        e.preventDefault();
        const cycle: Boundary[] = ["Auto", "Join", "Separate"];
        const next = cycle[(cycle.indexOf(payload.boundary) + 1) % 3];
        void changeBoundary(next);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [pageIdx, navigateToIndex, flushSave, payload]);

  const runHygiene = (
    mode:
      | "cjk_spaces"
      | "fullwidth_punct"
      | "unwrap_lines"
      | "curly_quotes"
      | "corner_quotes"
      | "pseudo_latex"
  ) => {
    setHygieneUndo(draftText);
    let next = draftText;
    if (mode === "pseudo_latex") {
      next = next
        .replace(/\$\$\s*([\s\S]*?)\s*\$\$/g, (full, inner: string) => {
          if (
            !(
              inner.includes("\\mathrm") ||
              inner.includes("\\text") ||
              inner.includes("\\begin{array}") ||
              inner.includes("\\begin {array}")
            )
          ) {
            return full;
          }
          return inner
            .replace(/\\begin\s*\{array\}\s*\{[^}]*\}/g, "")
            .replace(/\\end\s*\{array\}/g, "")
            .replace(/\\(?:mathrm|text|mathbf|textit)\s*\{([^}]*)\}/g, "$1")
            .replace(/~/g, " ")
            .replace(/\\\\/g, "\n")
            .replace(/[ \t]+/g, " ")
            .trim();
        });
    } else if (mode === "cjk_spaces") {
      // Remove stray spaces between CJK characters (common OCR artifact)
      next = next.replace(/([\u3400-\u9fff])[ \t]+([\u3400-\u9fff])/g, "$1$2");
      next = next.replace(/([\u3400-\u9fff])[ \t]+([\u3400-\u9fff])/g, "$1$2");
    } else if (mode === "fullwidth_punct") {
      next = next
        .replace(/([\u3400-\u9fff]),/g, "$1，")
        .replace(/([\u3400-\u9fff]);/g, "$1；")
        .replace(/([\u3400-\u9fff]):/g, "$1：")
        .replace(/([\u3400-\u9fff])\?/g, "$1？")
        .replace(/([\u3400-\u9fff])!/g, "$1！");
    } else if (mode === "unwrap_lines") {
      // Merge single newlines inside normal prose paragraphs while keeping blank lines, headings, and HTML intact
      next = next
        .split("\n\n")
        .map((block) => {
          const trimmed = block.trim();
          if (
            trimmed.startsWith("#") ||
            trimmed.startsWith("<") ||
            trimmed.startsWith(">") ||
            trimmed.startsWith("-") ||
            trimmed.startsWith("*") ||
            trimmed.includes("![")
          ) {
            return block;
          }
          return block.replace(/([^\n])\n([^\n])/g, "$1$2");
        })
        .join("\n\n");
    } else if (mode === "curly_quotes") {
      let open = true;
      next = next.replace(/"/g, () => {
        const ch = open ? "“" : "”";
        open = !open;
        return ch;
      });
    } else if (mode === "corner_quotes") {
      let open = true;
      next = next.replace(/[“”"]/g, () => {
        const ch = open ? "「" : "」";
        open = !open;
        return ch;
      });
    }
    setShowHygiene(false);
    if (next === draftText) {
      onNotify("本页未发现需要清洗的内容。");
      return;
    }
    handleTextChange(next);
    onNotify("已完成本页排版清洗（可随时点击「撤销清洗」恢复）。");
  };

  const startDrag = (e: React.MouseEvent) => {
    e.preventDefault();
    const move = (ev: MouseEvent) => {
      if (!containerRef.current) return;
      const rect = containerRef.current.getBoundingClientRect();
      const pct = ((ev.clientX - rect.left) / rect.width) * 100;
      setSplitPct(Math.max(25, Math.min(72, pct)));
    };
    const up = () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  };

  const readerSrcDoc = useMemo(() => {
    if (!pageReaderPreview) return "";
    const th = READER_THEMES[readerTheme];
    const modeClass = readerVertical ? "vertical" : "horizontal";
    return `<!DOCTYPE html>
<html lang="zh" class="${modeClass}">
<head>
<meta charset="utf-8" />
<style>
${pageReaderPreview.css}
html { background: ${th.bg}; color: ${th.fg}; font-size: ${readerFontScale}%; }
body { margin: 22px 26px; background: ${th.bg}; color: ${th.fg}; }
html.vertical body { height: calc(100vh - 44px); box-sizing: border-box; }
figure img, img { max-width: 100%; height: auto; border-radius: 4px; }
</style>
</head>
<body><main>${pageReaderPreview.body_html || "<p style='opacity:.5'>（本页暂无可预览内容）</p>"}</main></body>
</html>`;
  }, [pageReaderPreview, readerTheme, readerVertical, readerFontScale]);

  const autoJoinText =
    payload?.auto_join === true
      ? "自动接段（当前判定：接上一段）"
      : payload?.auto_join === false
        ? "自动接段（当前判定：另起一段）"
        : "自动接段";

  const filteredPages = useMemo(() => {
    if (filterMode === "suspect") {
      const set = new Set(reviewState.findings.map((f) => f.page));
      return pages.filter((p) => set.has(p));
    }
    if (filterMode === "unreviewed") {
      const set = new Set(reviewState.reviewed_pages);
      return pages.filter((p) => !set.has(p));
    }
    return pages;
  }, [filterMode, pages, reviewState]);

  const bookAiRunning = bookAiProgress !== null && !bookAiProgress.finished;

  return (
    <div className="flex h-full flex-col overflow-hidden bg-[#f4f6f2]">
      {/* Top proofreading utility bar */}
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[#d5dfd8] bg-[#fafbf8] px-4 py-2 text-xs">
        <div className="flex items-center gap-1.5">
          <button
            disabled={pageIdx <= 0}
            onClick={() => navigateToIndex(pageIdx - 1)}
            className="rounded border border-[#c6d4cb] bg-white p-1 hover:bg-[#edf3ee] disabled:opacity-40"
            title="上一页 (⌘/Ctrl + ←)"
          >
            <ChevronLeft className="h-3.5 w-3.5" />
          </button>
          <form
            onSubmit={(e) => {
              e.preventDefault();
              const num = parseInt(pageInput, 10);
              if (!Number.isNaN(num)) void navigateToPage(num);
            }}
            className="flex items-center gap-1"
          >
            <span className="text-[#547063]">
              {project.source_kind === "standalone" ? "章" : "原第"}
            </span>
            <input
              value={pageInput}
              onChange={(e) => setPageInput(e.target.value)}
              className="w-14 rounded border border-[#c6d4cb] bg-white px-1.5 py-0.5 text-center text-xs"
            />
            <span className="text-[#547063]">
              ({pageIdx + 1}/{pages.length})
            </span>
          </form>
          <button
            disabled={pageIdx >= pages.length - 1}
            onClick={() => navigateToIndex(pageIdx + 1)}
            className="rounded border border-[#c6d4cb] bg-white p-1 hover:bg-[#edf3ee] disabled:opacity-40"
            title="下一页 (⌘/Ctrl + →)"
          >
            <ChevronRight className="h-3.5 w-3.5" />
          </button>

          <Select
            value={filterMode}
            onChange={(v) => setFilterMode(v as typeof filterMode)}
            className="ml-1.5"
            options={[
              { value: "all", label: `全部页 (${pages.length})` },
              { value: "suspect", label: `仅疑页 (${reviewState.findings.length})` },
              {
                value: "unreviewed",
                label: `未校对 (${pages.length - reviewState.reviewed_pages.length})`,
              },
            ]}
          />

          <button
            onClick={toggleReviewed}
            className={`ml-1 inline-flex items-center gap-1 rounded border px-2 py-0.5 ${
              payload?.is_reviewed
                ? "border-[#246f5a] bg-[#e3f2eb] text-[#1c5e4b]"
                : "border-[#c6d4cb] bg-white text-[#547063] hover:bg-[#edf3ee]"
            }`}
          >
            <CheckCircle2 className="h-3.5 w-3.5" />
            {payload?.is_reviewed ? "已校对" : "标为已校"}
          </button>
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          <button
            onClick={runScan}
            disabled={scanning}
            className="inline-flex items-center gap-1 rounded border border-[#c6d4cb] bg-white px-2.5 py-1 text-[#173c30] hover:bg-[#edf3ee]"
          >
            <AlertTriangle className="h-3.5 w-3.5 text-[#a16c1b]" />
            {scanning ? "扫描中…" : `检查疑页 (${reviewState.findings.length})`}
          </button>
          {reviewState.findings.length > 0 && (
            <>
              <button
                onClick={() => stepSuspect(false)}
                className="rounded border border-[#e3d2ab] bg-[#fbf5e6] px-2 py-1 text-[#78531b] hover:bg-[#f4e9cc]"
              >
                上一疑页
              </button>
              <button
                onClick={() => stepSuspect(true)}
                className="rounded border border-[#e3d2ab] bg-[#fbf5e6] px-2 py-1 text-[#78531b] hover:bg-[#f4e9cc]"
              >
                下一疑页
              </button>
            </>
          )}
          <button
            onClick={() => setShowSearch((s) => !s)}
            className={`inline-flex items-center gap-1 rounded border px-2.5 py-1 ${
              showSearch
                ? "border-[#1f5d4b] bg-[#e5f0eb] text-[#173c30]"
                : "border-[#c6d4cb] bg-white text-[#173c30] hover:bg-[#edf3ee]"
            }`}
          >
            <Search className="h-3.5 w-3.5" />
            全书查找替换
          </button>
          <button
            disabled={aiBusy || !payload?.text}
            onClick={() => runAiProofread(false)}
            className="inline-flex items-center gap-1 rounded border border-[#1f5d4b] bg-white px-2.5 py-1 text-[#1f5d4b] hover:bg-[#edf5f1] disabled:opacity-40"
          >
            <Sparkles className="h-3.5 w-3.5" />
            {aiBusy ? "校勘中…" : "AI 校勘本页"}
          </button>
          <button
            onClick={() => setShowBookAiPanel((s) => !s)}
            className={`inline-flex items-center gap-1 rounded px-2.5 py-1 font-medium text-white ${
              bookAiRunning
                ? "bg-[#9e4029] hover:bg-[#823320]"
                : "bg-[#1f5d4b] hover:bg-[#184b3c]"
            }`}
          >
            <Sparkles className="h-3.5 w-3.5" />
            {bookAiRunning
              ? `AI 全文校勘中 (${bookAiProgress.done}/${bookAiProgress.total})`
              : `AI 全文校对${totalBookSuggestionCount > 0 ? ` (${totalBookSuggestionCount})` : ""}`}
          </button>
          {project.source_kind !== "standalone" && (
            <button
              disabled={aiBusy || !payload?.text}
              onClick={() => runAiProofread(true)}
              className="inline-flex items-center gap-1 rounded border border-[#c6d4cb] bg-white px-2 py-1 text-[#456056] hover:bg-[#edf3ee] disabled:opacity-40"
              title="将本页扫描图和识别稿一起发给多模态模型复核"
            >
              <Eye className="h-3.5 w-3.5" />
              看图复核
            </button>
          )}
        </div>
      </div>

      {/* Whole-book AI Proofreading & Formatting Control Bar */}
      {showBookAiPanel && (
        <div className="space-y-2 border-b border-[#c5d7cc] bg-[#ecf5f0] px-4 py-2.5 text-xs">
          <div className="flex flex-wrap items-center gap-2.5">
            <span className="font-semibold text-[#173c30]">
              AI 全文校勘与排版修复
            </span>
            <Select
              disabled={bookAiRunning || bookAiStarting}
              value={bookAiScope}
              onChange={(v) => setBookAiScope(v as typeof bookAiScope)}
              options={[
                { value: "all", label: `全部已识别页 (${pages.length} 页)` },
                { value: "suspect", label: `仅静态质检疑页 (${reviewState.findings.length} 页)` },
                { value: "range", label: "自定义页码范围" },
              ]}
            />
            {bookAiScope === "range" && (
              <input
                disabled={bookAiRunning || bookAiStarting}
                value={bookAiRange}
                onChange={(e) => setBookAiRange(e.target.value)}
                placeholder="如 1-20, 35"
                className="w-36 rounded-md border border-[#bfd0c5] bg-white px-2 py-1"
              />
            )}
            <span className="rounded-full bg-white/80 px-2.5 py-0.5 text-[11px] text-[#264d3e]">
              智能按需看图：AI 自动判读疑难页并调用多模态复核
            </span>
            {bookAiRunning ? (
              <button
                onClick={stopWholeBookAi}
                className="inline-flex items-center gap-1 rounded-md bg-[#9e4029] px-3 py-1 font-medium text-white hover:bg-[#823320]"
              >
                <Pause className="h-3.5 w-3.5" />
                停止校勘
              </button>
            ) : (
              <button
                disabled={bookAiStarting}
                onClick={() => void startWholeBookAi()}
                className="inline-flex items-center gap-1 rounded-md bg-[#1f5d4b] px-3 py-1 font-medium text-white hover:bg-[#184b3c] disabled:opacity-50"
              >
                <Sparkles className={`h-3.5 w-3.5 ${bookAiStarting ? "animate-spin" : ""}`} />
                {bookAiStarting ? "正在启动…" : "开始全文校勘"}
              </button>
            )}
          </div>

          {bookAiRunning && bookAiProgress && (
            <div className="space-y-1">
              <div className="flex justify-between text-[11px] text-[#264d3e]">
                <span>{bookAiProgress.message}</span>
                <span>
                  {bookAiProgress.done} / {bookAiProgress.total} 页 · 已发现{" "}
                  {bookAiProgress.suggestions_found} 条建议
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

          {!bookAiRunning && (bookAiProgress?.error || bookAiFeedback) && (
            <div
              className={`rounded-md border px-2.5 py-1.5 text-[11px] ${
                bookAiProgress?.error || bookAiFeedback?.ok === false
                  ? "border-[#e6bfb5] bg-[#fdf0ec] text-[#96311c]"
                  : "border-[#bdd9c8] bg-white text-[#1b5e49]"
              }`}
            >
              {bookAiProgress?.error ?? bookAiProgress?.message ?? bookAiFeedback?.text}
            </div>
          )}
        </div>
      )}

      {/* Suspect banner if current page has findings */}
      {currentFinding && (
        <div className="flex items-center gap-2 border-b border-[#e8d9b5] bg-[#fbf4e1] px-4 py-1.5 text-xs text-[#734f18]">
          <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
          <span className="font-medium">本页疑点提示：</span>
          <span>{currentFinding.reasons.join(" · ")}</span>
        </div>
      )}

      {/* Global Find & Replace Drawer */}
      {showSearch && (
        <div className="border-b border-[#d5dfd8] bg-[#eef3ef] px-4 py-2.5 text-xs">
          <div className="flex flex-wrap items-center gap-2">
            <input
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && void runSearch()}
              placeholder="全书查找内容（如误识人名/专有名词）"
              className="w-56 rounded border border-[#bfd0c5] bg-white px-2 py-1"
            />
            <input
              value={replaceQuery}
              onChange={(e) => setReplaceQuery(e.target.value)}
              placeholder="替换为…"
              className="w-56 rounded border border-[#bfd0c5] bg-white px-2 py-1"
            />
            <label className="flex items-center gap-1 text-[#456056]">
              <input
                type="checkbox"
                checked={caseSensitive}
                onChange={(e) => setCaseSensitive(e.target.checked)}
              />
              区分大小写
            </label>
            <button
              onClick={runSearch}
              className="rounded border border-[#bfd0c5] bg-white px-2.5 py-1 hover:bg-[#e5ede7]"
            >
              查找
            </button>
            <button
              onClick={runReplaceAll}
              disabled={!searchQuery}
              className="rounded bg-[#9e4029] px-2.5 py-1 text-white hover:bg-[#803220] disabled:opacity-40"
            >
              全书替换
            </button>
            <span className="text-[#547063]">命中 {searchResults.length} 页</span>
          </div>
          {searchResults.length > 0 && (
            <div className="mt-2 flex max-h-24 flex-wrap gap-1.5 overflow-y-auto">
              {searchResults.map((m) => (
                <button
                  key={m.page}
                  onClick={() => navigateToPage(m.page)}
                  className="rounded border border-[#c6d4cb] bg-white px-2 py-0.5 text-left hover:border-[#1f5d4b]"
                >
                  <span className="font-medium text-[#173c30]">
                    P{m.page} ({m.count})
                  </span>{" "}
                  <span className="text-[#547063]">{m.snippet}</span>
                </button>
              ))}
            </div>
          )}
        </div>
      )}

      {/* Main Split Workspace */}
      <div ref={containerRef} className="relative flex flex-1 overflow-hidden">
        {/* Left: Scanned PDF preview */}
        {project.source_kind !== "standalone" && (
          <>
            <div
              style={{ width: `${splitPct}%` }}
              className="flex h-full flex-col bg-[#e4ebe5]"
            >
              <div className="flex items-center justify-between border-b border-[#d0dbd3] bg-[#f2f6f1] px-3 py-1.5 text-xs">
                <span className="font-medium text-[#1f3e33]">扫描原页</span>
                <div className="flex items-center gap-1">
                  <button
                    onClick={() =>
                      api
                        .reOcrSinglePage(project.root, currentPage)
                        .catch((e) => onNotify(String(e), true))
                    }
                    className="mr-2 inline-flex items-center gap-1 rounded border border-[#c6d4cb] bg-white px-2 py-0.5 text-[#456056] hover:bg-[#edf3ee]"
                    title="按当前设置的 OCR 引擎重新识别本页（保留现有校对稿）"
                  >
                    <RefreshCw className="h-3 w-3" />
                    单页重识
                  </button>
                  <button
                    onClick={() =>
                      setZoom((z) => Math.max(0.5, Number((z - 0.25).toFixed(2))))
                    }
                    className="rounded border border-[#c6d4cb] bg-white p-1 hover:bg-[#edf3ee]"
                  >
                    <ZoomOut className="h-3.5 w-3.5" />
                  </button>
                  <button
                    onClick={() => setZoom(1)}
                    className="min-w-12 rounded border border-[#c6d4cb] bg-white px-1.5 py-0.5 text-center hover:bg-[#edf3ee]"
                  >
                    {Math.round(zoom * 100)}%
                  </button>
                  <button
                    onClick={() =>
                      setZoom((z) => Math.min(3, Number((z + 0.25).toFixed(2))))
                    }
                    className="rounded border border-[#c6d4cb] bg-white p-1 hover:bg-[#edf3ee]"
                  >
                    <ZoomIn className="h-3.5 w-3.5" />
                  </button>
                </div>
              </div>
              <div
                ref={scanScrollRef}
                className={`flex-1 overflow-auto p-4 ${zoom > 1 ? "cursor-grab active:cursor-grabbing" : ""}`}
                onMouseDown={(e) => {
                  if (zoom <= 1 || !scanScrollRef.current) return;
                  panState.current = {
                    active: true,
                    x: e.clientX,
                    y: e.clientY,
                    sl: scanScrollRef.current.scrollLeft,
                    st: scanScrollRef.current.scrollTop,
                  };
                }}
                onMouseMove={(e) => {
                  if (!panState.current.active || !scanScrollRef.current) return;
                  scanScrollRef.current.scrollLeft =
                    panState.current.sl - (e.clientX - panState.current.x);
                  scanScrollRef.current.scrollTop =
                    panState.current.st - (e.clientY - panState.current.y);
                }}
                onMouseUp={() => {
                  panState.current.active = false;
                }}
                onMouseLeave={() => {
                  panState.current.active = false;
                }}
                onWheel={(e) => {
                  if (e.ctrlKey || e.metaKey) {
                    e.preventDefault();
                    setZoom((z) =>
                      Math.max(
                        0.5,
                        Math.min(3, Number((z + (e.deltaY < 0 ? 0.15 : -0.15)).toFixed(2)))
                      )
                    );
                  }
                }}
              >
                {previewUrl ? (
                  <img
                    src={previewUrl}
                    alt={`原第 ${currentPage} 页`}
                    style={{ width: `${zoom * 100}%` }}
                    className="mx-auto max-w-none rounded shadow-sm"
                  />
                ) : (
                  <div className="flex h-full items-center justify-center text-sm text-[#547063]">
                    {previewError ? `原页无法预览：${previewError}` : "正在渲染原页…"}
                  </div>
                )}
              </div>
            </div>

            <div
              onMouseDown={startDrag}
              className="w-1.5 cursor-col-resize bg-[#d0dbd3] transition hover:bg-[#2a7560]"
              title="拖拽调整左右分栏比例"
            />
          </>
        )}

        {/* Right: Editor + Real-Time Reader Preview + AI Review Queue */}
        <div className="flex flex-1 flex-col overflow-hidden bg-[#fafbf8]">
          <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[#d5dfd8] bg-[#f2f6f1] px-3 py-1.5 text-xs">
            <div className="flex items-center gap-2">
              {/* View Mode Switcher: Source / Reader Preview / Split */}
              <div className="inline-flex rounded border border-[#c6d4cb] bg-white p-0.5">
                <button
                  onClick={() => setRightMode("edit")}
                  className={`inline-flex items-center gap-1 rounded px-2 py-0.5 ${
                    rightMode === "edit"
                      ? "bg-[#1f5d4b] text-white"
                      : "text-[#456056] hover:text-[#173c30]"
                  }`}
                >
                  <FileCode2 className="h-3 w-3" />
                  源码校对
                </button>
                <button
                  onClick={() => setRightMode("both")}
                  className={`inline-flex items-center gap-1 rounded px-2 py-0.5 ${
                    rightMode === "both"
                      ? "bg-[#1f5d4b] text-white"
                      : "text-[#456056] hover:text-[#173c30]"
                  }`}
                >
                  <Columns2 className="h-3 w-3" />
                  编辑+阅读预览
                </button>
                <button
                  onClick={() => setRightMode("reader")}
                  className={`inline-flex items-center gap-1 rounded px-2 py-0.5 ${
                    rightMode === "reader"
                      ? "bg-[#1f5d4b] text-white"
                      : "text-[#456056] hover:text-[#173c30]"
                  }`}
                >
                  <BookOpen className="h-3 w-3" />
                  阅读器预览
                </button>
              </div>

              <span className="text-[#547063]">
                {saving
                  ? "保存中…"
                  : dirty
                    ? "未保存 •"
                    : payload?.is_edited
                      ? "校对稿已保存"
                      : "原始 OCR"}
              </span>
              {payload?.original_ocr && rightMode !== "reader" && (
                <>
                  <button
                    onClick={() => setShowOriginalDiff((s) => !s)}
                    className="inline-flex items-center gap-1 rounded border border-[#c6d4cb] bg-white px-2 py-0.5 text-[#456056] hover:bg-[#edf3ee]"
                  >
                    <GitCompare className="h-3 w-3" />
                    {showOriginalDiff ? "关闭对照" : "对照 OCR"}
                  </button>
                  {payload.is_edited && (
                    <button
                      onClick={revertToOcr}
                      className="inline-flex items-center gap-1 rounded border border-[#e3c7be] bg-white px-2 py-0.5 text-[#9e3f27] hover:bg-[#fdf2ef]"
                    >
                      <RotateCcw className="h-3 w-3" />
                      还原
                    </button>
                  )}
                </>
              )}
              {rightMode !== "reader" && payload?.text !== null && (
                <div className="relative">
                  <button
                    onClick={() => setShowHygiene((s) => !s)}
                    className="inline-flex items-center gap-1 rounded border border-[#c6d4cb] bg-white px-2 py-0.5 text-[#173c30] hover:bg-[#edf3ee]"
                  >
                    <Wand2 className="h-3 w-3 text-[#1f5d4b]" />
                    本页清洗
                  </button>
                  {showHygiene && (
                    <div className="absolute left-0 top-7 z-30 w-48 rounded-md border border-[#c6d4cb] bg-white py-1 shadow-lg">
                      <button
                        onClick={() => runHygiene("pseudo_latex")}
                        className="block w-full px-3 py-1.5 text-left hover:bg-[#edf3ee]"
                      >
                        清理 OCR 伪 LaTeX 公式
                      </button>
                      <button
                        onClick={() => runHygiene("cjk_spaces")}
                        className="block w-full px-3 py-1.5 text-left hover:bg-[#edf3ee]"
                      >
                        清理汉字间多余空格
                      </button>
                      <button
                        onClick={() => runHygiene("fullwidth_punct")}
                        className="block w-full px-3 py-1.5 text-left hover:bg-[#edf3ee]"
                      >
                        标点全角规范化
                      </button>
                      <button
                        onClick={() => runHygiene("unwrap_lines")}
                        className="block w-full px-3 py-1.5 text-left hover:bg-[#edf3ee]"
                      >
                        合并段内多余单换行
                      </button>
                      <button
                        onClick={() => runHygiene("curly_quotes")}
                        className="block w-full px-3 py-1.5 text-left hover:bg-[#edf3ee]"
                      >
                        直引号转中文弯引号 “”
                      </button>
                      <button
                        onClick={() => runHygiene("corner_quotes")}
                        className="block w-full px-3 py-1.5 text-left hover:bg-[#edf3ee]"
                      >
                        引号转直角引号 「」
                      </button>
                    </div>
                  )}
                </div>
              )}
              {hygieneUndo !== null && (
                <button
                  onClick={() => {
                    handleTextChange(hygieneUndo);
                    setHygieneUndo(null);
                    onNotify("已撤销上次清洗。");
                  }}
                  className="rounded border border-[#d9c9b4] bg-[#fbf6ec] px-2 py-0.5 text-[#7a5219]"
                >
                  撤销清洗
                </button>
              )}
            </div>

            <div className="flex items-center gap-1.5">
              {rightMode !== "edit" && (
                <>
                  <button
                    onClick={() => setReaderVertical((v) => !v)}
                    className="rounded border border-[#c6d4cb] bg-white px-2 py-0.5 text-[#173c30] hover:bg-[#edf3ee]"
                  >
                    {readerVertical ? "竖排" : "横排"}
                  </button>
                  <Select
                    value={readerTheme}
                    onChange={(v) => setReaderTheme(v as ReaderTheme)}
                    options={[
                      { value: "paper", label: "纸白" },
                      { value: "sepia", label: "护眼" },
                      { value: "dark", label: "深色" },
                    ]}
                  />
                  <button
                    onClick={() => setReaderFontScale((s) => Math.max(80, s - 10))}
                    className="rounded border border-[#c6d4cb] bg-white px-1.5 py-0.5"
                  >
                    A-
                  </button>
                  <button
                    onClick={() => setReaderFontScale((s) => Math.min(150, s + 10))}
                    className="rounded border border-[#c6d4cb] bg-white px-1.5 py-0.5"
                  >
                    A+
                  </button>
                </>
              )}
              {payload?.has_adjacent_previous && (
                <Select
                  value={payload.boundary}
                  onChange={(v) => void changeBoundary(v as Boundary)}
                  title="切换跨页接段 (⌘/Ctrl + J)"
                  options={[
                    { value: "Auto", label: autoJoinText },
                    { value: "Join", label: "强制接上一段" },
                    { value: "Separate", label: "强制另起一段" },
                  ]}
                />
              )}
            </div>
          </div>

          {payload?.previous_tail && (
            <div className="flex items-center gap-2 border-b border-[#e1eae4] bg-[#edf3ee] px-3 py-1 text-xs text-[#456056]">
              <span className="shrink-0 font-medium text-[#1f5d4b]">上页末尾</span>
              <span className="truncate">{payload.previous_tail}</span>
            </div>
          )}

          {/* Editor and/or E-Reader Preview Area */}
          <div className="flex flex-1 overflow-hidden">
            {rightMode !== "reader" && (
              <div
                className={`flex flex-1 overflow-hidden ${
                  rightMode === "both" ? "border-r border-[#d5dfd8]" : ""
                }`}
              >
                {showOriginalDiff && payload?.original_ocr && (
                  <div className="w-1/2 overflow-auto border-r border-[#d5dfd8] bg-[#f6f8f5] p-3">
                    <div className="mb-1.5 text-[11px] font-medium text-[#547063]">
                      原始 OCR（只读）
                    </div>
                    <pre className="whitespace-pre-wrap font-sans text-sm leading-7 text-[#4c6258]">
                      {payload.original_ocr}
                    </pre>
                  </div>
                )}

                <textarea
                  value={draftText}
                  onChange={(e) => handleTextChange(e.target.value)}
                  onBlur={() => void flushSave()}
                  readOnly={payload?.text === null}
                  placeholder={
                    payload?.text === null
                      ? "本页 OCR 结果尚未返回，请先在「① 识别管理」中执行识别。"
                      : "在此校对文字。段落间用空行分隔，诗行可用换行分隔。"
                  }
                  className="flex-1 resize-none bg-white p-4 font-sans text-[14px] leading-7 text-[#152f27] outline-none"
                />
              </div>
            )}

            {rightMode !== "edit" && (
              <div className="flex flex-1 flex-col overflow-hidden bg-[#e7ede8] p-3">
                <div
                  className="flex h-full flex-col overflow-hidden rounded-xl border shadow-sm"
                  style={{
                    borderColor: READER_THEMES[readerTheme].frame,
                    background: READER_THEMES[readerTheme].bg,
                  }}
                >
                  <div
                    className="flex items-center justify-between border-b px-3.5 py-1.5 text-[11px]"
                    style={{
                      borderColor: READER_THEMES[readerTheme].frame,
                      color: READER_THEMES[readerTheme].fg,
                      opacity: 0.72,
                    }}
                  >
                    <span>
                      电子书阅读器实时预览 · {project.meta.title || project.title}
                    </span>
                    <span>
                      {readerVertical ? "竖排 RTL" : "横排 LTR"} · 原第 {currentPage} 页
                    </span>
                  </div>
                  <iframe
                    title="本页阅读器实时预览"
                    sandbox="allow-same-origin"
                    srcDoc={readerSrcDoc}
                    className="w-full flex-1 border-0"
                  />
                </div>
              </div>
            )}
          </div>

          {/* Grounded AI Proofreading Suggestions Panel (Page + Whole-Book Review Queue) */}
          {(pageSuggestions.length > 0 || totalBookSuggestionCount > 0) && (
            <div className="max-h-64 overflow-y-auto border-t border-[#c5d7cc] bg-[#f1f7f3] p-3">
              <div className="mb-2 flex flex-wrap items-center justify-between gap-2 text-xs">
                <div className="flex items-center gap-2">
                  <div className="inline-flex rounded border border-[#bfd0c5] bg-white p-0.5 text-[11px]">
                    <button
                      onClick={() => setSuggestionScopeTab("page")}
                      className={`rounded px-2 py-0.5 ${
                        suggestionScopeTab === "page"
                          ? "bg-[#1f5d4b] text-white"
                          : "text-[#456056]"
                      }`}
                    >
                      本页建议 ({pageSuggestions.length})
                    </button>
                    <button
                      onClick={() => setSuggestionScopeTab("book")}
                      className={`rounded px-2 py-0.5 ${
                        suggestionScopeTab === "book"
                          ? "bg-[#1f5d4b] text-white"
                          : "text-[#456056]"
                      }`}
                    >
                      全书待审阅 ({totalBookSuggestionCount})
                    </button>
                  </div>
                  <span className="text-[11px] text-[#547063]">
                    均已核验原文唯一锚点，需确认后才改写校对稿
                  </span>
                </div>

                <div className="flex gap-1.5">
                  {suggestionScopeTab === "page" && pageSuggestions.length > 0 && (
                    <button
                      onClick={() =>
                        void acceptBatchSuggestions(
                          pageSuggestions.map((s) => [currentPage, s])
                        )
                      }
                      className="rounded bg-[#1f5d4b] px-2.5 py-0.5 text-white hover:bg-[#184b3c]"
                    >
                      采纳本页全部
                    </button>
                  )}
                  {suggestionScopeTab === "book" && totalBookSuggestionCount > 0 && (
                    <button
                      onClick={() => {
                        const flat: [number, Suggestion][] = allBookSuggestions.flatMap(
                          (entry) => entry.suggestions.map((s) => [entry.page, s] as [number, Suggestion])
                        );
                        void acceptBatchSuggestions(flat);
                      }}
                      className="rounded bg-[#1f5d4b] px-2.5 py-0.5 text-white hover:bg-[#184b3c]"
                    >
                      一键采纳全书全部 ({totalBookSuggestionCount})
                    </button>
                  )}
                </div>
              </div>

              {suggestionScopeTab === "page" ? (
                pageSuggestions.length === 0 ? (
                  <p className="py-2 text-center text-xs text-[#547063]">
                    当前页暂无待审阅建议，可切换到「全书待审阅」查看其他页。
                  </p>
                ) : (
                  <div className="space-y-1.5">
                    {pageSuggestions.map((s, idx) => (
                      <div
                        key={`${s.original}-${idx}`}
                        className="flex items-start justify-between gap-3 rounded-md border border-[#d0dfd6] bg-white p-2 text-xs"
                      >
                        <div className="min-w-0 flex-1">
                          <div className="flex flex-wrap items-center gap-1.5">
                            <span className="rounded bg-[#fdebe8] px-1.5 py-0.5 text-[#9e3f27] line-through">
                              {s.original}
                            </span>
                            <span className="text-[#547063]">→</span>
                            <span className="rounded bg-[#e4f4eb] px-1.5 py-0.5 font-medium text-[#1b5e49]">
                              {s.replacement}
                            </span>
                          </div>
                          <p className="mt-1 text-[#547063]">{s.reason}</p>
                        </div>
                        <div className="flex shrink-0 gap-1">
                          <button
                            onClick={() => void acceptSingleSuggestion(currentPage, s)}
                            className="inline-flex items-center gap-0.5 rounded bg-[#1f5d4b] px-2 py-1 text-white hover:bg-[#184b3c]"
                          >
                            <Check className="h-3 w-3" />
                            采纳
                          </button>
                          <button
                            onClick={() => void rejectSingleSuggestion(currentPage, idx)}
                            className="rounded border border-[#c6d4cb] px-2 py-1 text-[#547063] hover:bg-[#f2f5f3]"
                          >
                            驳回
                          </button>
                        </div>
                      </div>
                    ))}
                  </div>
                )
              ) : (
                <div className="space-y-2">
                  {allBookSuggestions.map((group) => (
                    <div
                      key={group.page}
                      className="rounded-md border border-[#d0dfd6] bg-white p-2 text-xs"
                    >
                      <div className="mb-1.5 flex items-center justify-between">
                        <button
                          onClick={() => void navigateToPage(group.page)}
                          className="font-semibold text-[#1f5d4b] hover:underline"
                        >
                          原第 {group.page} 页（{group.suggestions.length} 条 · 点击跳转对照原图）
                        </button>
                        <button
                          onClick={() =>
                            void acceptBatchSuggestions(
                              group.suggestions.map((s) => [group.page, s])
                            )
                          }
                          className="rounded border border-[#1f5d4b] px-2 py-0.5 text-[11px] text-[#1f5d4b] hover:bg-[#edf5f1]"
                        >
                          采纳本页
                        </button>
                      </div>
                      <div className="space-y-1">
                        {group.suggestions.map((s, idx) => (
                          <div
                            key={`${group.page}-${idx}`}
                            className="flex items-start justify-between gap-2 border-t border-[#eef3ef] pt-1.5"
                          >
                            <div className="min-w-0 flex-1">
                              <span className="rounded bg-[#fdebe8] px-1 text-[#9e3f27] line-through">
                                {s.original}
                              </span>{" "}
                              →{" "}
                              <span className="rounded bg-[#e4f4eb] px-1 font-medium text-[#1b5e49]">
                                {s.replacement}
                              </span>
                              <span className="ml-2 text-[#547063]">{s.reason}</span>
                            </div>
                            <div className="flex shrink-0 gap-1">
                              <button
                                onClick={() => void acceptSingleSuggestion(group.page, s)}
                                className="rounded bg-[#1f5d4b] px-1.5 py-0.5 text-[11px] text-white"
                              >
                                采纳
                              </button>
                              <button
                                onClick={() => void rejectSingleSuggestion(group.page, idx)}
                                className="rounded border border-[#c6d4cb] px-1.5 py-0.5 text-[11px] text-[#547063]"
                              >
                                驳回
                              </button>
                            </div>
                          </div>
                        ))}
                      </div>
                    </div>
                  ))}
                </div>
              )}
            </div>
          )}

          {filterMode !== "all" && filteredPages.length > 0 && (
            <div className="flex items-center gap-1 overflow-x-auto border-t border-[#d5dfd8] bg-[#f2f6f1] px-3 py-1.5 text-[11px]">
              <span className="shrink-0 text-[#547063]">筛选页码：</span>
              {filteredPages.slice(0, 60).map((p) => (
                <button
                  key={p}
                  onClick={() => navigateToPage(p)}
                  className={`rounded px-1.5 py-0.5 ${
                    p === currentPage
                      ? "bg-[#1f5d4b] text-white"
                      : "bg-white text-[#173c30] hover:bg-[#e4eee8]"
                  }`}
                >
                  {p}
                </button>
              ))}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
