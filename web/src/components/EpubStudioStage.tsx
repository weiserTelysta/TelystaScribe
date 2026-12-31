import { previewLinks } from "../lib/previewLinks";
import { RepeatedTitles } from "./RepeatedTitles";
import { preference } from "./EngineSettings";
import {
  ChevronDown,
  PanelLeft,
  Columns2,
  FilePenLine,
  Search,
  Ellipsis,
  ChevronLeft,
  ChevronRight,
  Check,
} from "lucide-react";
import { StudioTools } from "./StudioTools";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { open, save } from "@tauri-apps/plugin-dialog";
import {
  AlignCenter,
  AlignLeft,
  AlignRight,
  ArrowDown,
  ArrowUp,
  Bold,
  BookOpen,
  Code2,
  Download,
  ExternalLink,
  Eye,
  FolderOpen,
  Image as ImageIcon,
  IndentDecrease,
  Italic,
  ListTree,
  Merge,
  Plus,
  RefreshCw,
  Scissors,
  ShieldCheck,
  Sliders,
  SplitSquareVertical,
  Superscript,
  Trash2,
  Undo2,
  X,
} from "lucide-react";
import { api } from "../lib/api";
import { useLocale } from "../lib/i18n";
import { BOOK_PROFILE_PRESETS } from "../lib/profiles";
import { Select } from "./ui/Select";
import type {
  BlockOverride,
  BlockRoleOverride,
  BlockSummary,
  BookMeta,
  BookProfile,
  BookStudioState,
  CompiledPreview,
  Direction,
  PreflightReport,
  ProjectDetail,
  PublishOutput,
  StandaloneChapter,
  StructureConfig,
  TextAlign,
} from "../lib/types";

interface Props {
  project: ProjectDetail;
  active?: boolean;
  syncPageTarget?: { page: number; seq: number } | null;
  reloadNonce?: number;
  onActivePageChange?: (page: number, snippet?: string) => void;
  onContentEdited?: () => void;
  onJumpToProofread: (page: number, snippet?: string) => void;
  onTargetedAiCheck?: (pages: number[]) => void;
  onNotify: (msg: string, isError?: boolean) => void;
  onProjectUpdated: () => void;
}

const ROLE_OPTIONS: { value: BlockRoleOverride; label: string }[] = [
  { value: "auto", label: "自动" },
  { value: "heading1", label: "H1" },
  { value: "heading2", label: "H2" },
  { value: "heading3", label: "H3" },
  { value: "paragraph", label: "正文" },
  { value: "quote", label: "引文" },
  { value: "verse", label: "诗行" },
  { value: "note", label: "注文" },
  { value: "caption", label: "图注" },
  { value: "ignore", label: "隐藏" },
];

export function EpubStudioStage({
  project,
  active = true,
  syncPageTarget = null,
  reloadNonce = 0,
  onActivePageChange,
  onContentEdited,
  onJumpToProofread,
  onTargetedAiCheck,
  onNotify,
  onProjectUpdated,
}: Props) {
  type Workspace = "read" | "write" | "both";
  type Format = "epub" | "pdf" | "markdown";
  const [workspace, view] = useState(() => preference("workspace", "read") as Workspace);
  const [format, setFormat] = useState(() => preference("export", "epub") as Format);
  const [navOpen, showNav] = useState(() => preference("nav", "open") === "open");
  const [filter, search] = useState("");
  const [organize, manage] = useState(false);
  const [advanced, expand] = useState(false);
  const [menu, show] = useState<"export" | "tools" | null>(null);
  const tocCurrent = useRef<HTMLDivElement>(null);
  const focusKey = useRef<string | null>(null);
  const editor = useRef<HTMLDivElement>(null);

  const lastSync = useRef<number | null>(null);
  const loadId = useRef(0);
  const compileId = useRef(0);
  useEffect(() => {
    const apply = (e: Event) => {
      const key = (e as CustomEvent<string>).detail;
      if (key === "workspace") view(preference(key, "read") as Workspace);
      if (key === "export") setFormat(preference(key, "epub") as Format);
      if (key === "nav") showNav(preference(key, "open") === "open");
      if (key === "readerScale") setReaderFontScale(Number(preference(key, "100")));
      if (key === "theme") setReaderTheme(preference(key, "paper") as "paper" | "sepia" | "dark");
    };
    window.addEventListener("scribe-settings", apply);
    return () => window.removeEventListener("scribe-settings", apply);
  }, []);
  useEffect(() => {
    if (!menu) return;
    const dismiss = (e: Event) => {
      if (!(e.target as Element)?.closest?.(".studio-menu")) show(null);
    };
    const escape = (e: KeyboardEvent) => {
      if (e.key === "Escape") show(null);
    };
    window.addEventListener("pointerdown", dismiss);
    window.addEventListener("keydown", escape);
    return () => {
      window.removeEventListener("pointerdown", dismiss);
      window.removeEventListener("keydown", escape);
    };
  }, [menu]);
  const { tr, locale } = useLocale();
  const [studio, setStudio] = useState<BookStudioState | null>(null);
  const [preview, setPreview] = useState<CompiledPreview | null>(null);
  const [chapterIdx, setChapterIdx] = useState(0);
  const [leftTab, setLeftTab] = useState<"toc" | "meta" | "css" | "preflight">("toc");
  const [previewVertical, setPreviewVertical] = useState(() => {
    const v = localStorage.getItem("scribe.direction." + project.root);
    return v ? v === "vertical" : project.meta.writing_mode === "Vertical" || project.view.vertical;
  });
  const [readerTheme, setReaderTheme] = useState(
    () => preference("theme", "paper") as "paper" | "sepia" | "dark",
  );
  const [readerFontScale, setReaderFontScale] = useState(() =>
    Number(preference("readerScale", "100")),
  );
  const [showXhtmlSource, setShowXhtmlSource] = useState(false);

  const [selectedKey, setSelectedKey] = useState<string | null>(null);
  const [multiSelected, setMultiSelected] = useState<string[]>([]);
  const [undoStack, setUndoStack] = useState<StructureConfig[]>([]);
  const [preflight, setPreflight] = useState<PreflightReport | null>(null);
  const [preflightBusy, setPreflightBusy] = useState(false);
  const [unwrapBusy, setUnwrapBusy] = useState(false);
  const [blockDrafts, setBlockDrafts] = useState<Record<string, string>>({});

  const [dirtyKeys, setDirtyKeys] = useState<Record<string, boolean>>({});
  const [savingBlock, setSavingBlock] = useState(false);
  const writes = useRef(Promise.resolve());
  const revision = useRef<Record<string, number>>({});
  const chapterRef = useRef(chapterIdx);
  chapterRef.current = chapterIdx;

  // Quick scan peek modal inside EPUB Studio
  const [peekScanPage, setPeekScanPage] = useState<number | null>(null);
  const [peekScanUrl, setPeekScanUrl] = useState<string | null>(null);

  const [lastPublish, setLastPublish] = useState<PublishOutput | null>(null);
  const [lastEpubPath, setLastEpubPath] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const saveTimers = useRef<Record<string, number>>({});
  const blockRefs = useRef<Record<string, HTMLTextAreaElement | null>>({});
  const pendingAnchor = useRef<{index:number;hash:string}|null>(null);
  const previewIframeRef = useRef<HTMLIFrameElement | null>(null);

  const compile = useCallback(
    async (idx: number) => {
      const id = ++compileId.current;
      const result = await api.compileChapterPreview(project.root, idx);
      if (id === compileId.current) setPreview(result);
    },
    [project.root],
  );
  const loadStudio = useCallback(
    async (targetChapter?: number) => {
      try {
        const request = ++loadId.current;
        const s = await api.getBookStudioState(project.root);
        if (request !== loadId.current) return;
        setStudio(s);
        const idx = Math.min(targetChapter ?? chapterRef.current, Math.max(0, s.toc.length - 1));
        setChapterIdx(idx);
        await compile(idx);
      } catch (e) {
        onNotify(String(e), true);
      }
    },
    [project.root, chapterIdx, onNotify],
  );

  useEffect(() => {
    setPreview(null);
    lastSync.current = null;
    setSelectedKey(null);
    search("");
    setUndoStack([]);
    setBlockDrafts({});
    setDirtyKeys({});
    void loadStudio(0);
  }, [project.root]);

  const locateChapterForPage = useCallback((s: BookStudioState, targetPage: number) => {
    const tocList = s.toc;
    let offset = 0;
    for (let i = 0; i < tocList.length; i++) {
      const count = tocList[i].block_count;
      const slice = s.blocks.slice(offset, offset + count);
      const match = slice.find((b) => b.page === targetPage);
      if (match) {
        return { chapter: i, blockKey: match.key };
      }
      offset += count;
    }
    // Fallback: find chapter whose page span covers targetPage
    const spanIdx = tocList.findIndex(
      (ch) =>
        ch.start_page !== null &&
        ch.end_page !== null &&
        targetPage >= ch.start_page &&
        targetPage <= ch.end_page,
    );
    return spanIdx >= 0 ? { chapter: spanIdx, blockKey: null } : null;
  }, []);

  useEffect(() => {
    if (!syncPageTarget || !active || !studio || lastSync.current === syncPageTarget.seq) return;
    lastSync.current = syncPageTarget.seq;
    const found = locateChapterForPage(studio, syncPageTarget.page);
    if (found) {
      setChapterIdx(found.chapter);
      chapterRef.current = found.chapter;
      if (found.blockKey) {
        setSelectedKey(found.blockKey);
        focusKey.current = found.blockKey;
      }
    }
  }, [syncPageTarget, studio, active, locateChapterForPage]);
  useEffect(() => {
    if (active && studio) void loadStudio(chapterRef.current);
  }, [active, reloadNonce]);
  useEffect(() => {
    if (!studio) return;
    setPreview(null);
    void compile(chapterIdx).catch((e) => onNotify(String(e), true));
    editor.current?.scrollTo(0, 0);
  }, [chapterIdx, project.root]);
  useEffect(() => {
    if (active && navOpen && leftTab === "toc" && !filter)
      tocCurrent.current?.scrollIntoView({ block: "nearest" });
  }, [active, chapterIdx, navOpen, leftTab, filter, studio?.toc.length]);
  useEffect(() => {
    if (!active || workspace === "read" || !editor.current) return;
    const pane = editor.current;
    const fit = (el: HTMLTextAreaElement) => {
      el.style.height = "auto";
      el.style.height = el.scrollHeight + "px";
    };
    let width = 0;
    const size = () => {
      if (!pane.clientWidth || pane.clientWidth === width) return;
      width = pane.clientWidth;
      const boxes = pane.querySelectorAll("textarea");
      boxes.forEach((el) => (el.style.height = "auto"));
      const heights = Array.from(boxes, (el) => el.scrollHeight);
      boxes.forEach((el, i) => (el.style.height = heights[i] + "px"));
      const target = focusKey.current || selectedKey;
      if (target && blockRefs.current[target]) {
        const el = blockRefs.current[target]!;
        el.scrollIntoView({ block: "nearest" });
        if (focusKey.current === target) {
          el.focus({ preventScroll: true });
          focusKey.current = null;
        }
      }
    };
    const resize = new ResizeObserver(size);
    resize.observe(pane);
    size();
    const onInput = (e: Event) => {
      if (e.target instanceof HTMLTextAreaElement) fit(e.target);
    };
    pane.addEventListener("input", onInput);
    return () => {
      resize.disconnect();
      pane.removeEventListener("input", onInput);
    };
  }, [workspace, active, chapterIdx, studio?.blocks]);
  useEffect(() => {
    const keys = (event: KeyboardEvent) => {
      if (
        !active ||
        workspace === "write" ||
        event.defaultPrevented ||
        event.isComposing ||
        event.altKey ||
        event.ctrlKey ||
        event.metaKey ||
        event.shiftKey ||
        peekScanPage !== null ||
        menu ||
        document.querySelector('[aria-modal="true"],dialog[open]')
      )
        return;
      if (
        (event.target as HTMLElement).closest("input,select,textarea,[contenteditable=true]")
      )
        return;
      const direction = event.key === "ArrowLeft" ? -1 : event.key === "ArrowRight" ? 1 : 0;
      if (!direction || !studio) return;
      event.preventDefault();
      setChapterIdx((i) => Math.min(studio.toc.length - 1, Math.max(0, i + direction)));
    };
    window.addEventListener("keydown", keys);
    return () => window.removeEventListener("keydown", keys);
  }, [active, workspace, studio, menu, peekScanPage]);
  // Receive click-to-edit events from the right EPUB reader preview
  useEffect(() => {
    const onMessage = (ev: MessageEvent) => {
      if (
        !active ||
        ev.source !== previewIframeRef.current?.contentWindow ||
        document.querySelector('[aria-modal="true"],dialog[open]')
      )
        return;
      if (
        ev.data?.type === "ts-chapter" &&
        Number.isInteger(ev.data.index) &&
        ev.data.index >= 0 &&
        ev.data.index < (studio?.toc.length ?? 0)
      ) {
        pendingAnchor.current = typeof ev.data.hash==="string" ? {index:ev.data.index,hash:ev.data.hash} : null;
        setChapterIdx(ev.data.index);
        return;
      }
      if (ev.data && ev.data.type === "ts-block-click") {
        const key = String(ev.data.blockKey);
        if (!studio?.blocks.some((b) => b.key === key)) return;
        setSelectedKey(key);
        if (workspace === "read") {
          focusKey.current = key;
          view("write");
          return;
        }
        const el = blockRefs.current[key];
        if (el) {
          el.scrollIntoView({ behavior: "smooth", block: "center" });
          el.focus();
        }
      }
    };
    window.addEventListener("message", onMessage);
    return () => window.removeEventListener("message", onMessage);
  }, [studio, workspace, active]);

  const currentChapterBlocks: BlockSummary[] = useMemo(() => {
    if (!studio) return [];
    const tocList = studio.toc;
    const chap = tocList[chapterIdx];
    if (!chap) return studio.blocks.slice(0, 80);
    // Slice blocks belonging to this chapter using cumulative block counts
    let offset = 0;
    for (let i = 0; i < chapterIdx; i++) {
      offset += tocList[i]?.block_count ?? 0;
    }
    return studio.blocks.slice(offset, offset + chap.block_count);
  }, [studio, chapterIdx]);

  const selectedBlock = useMemo(
    () =>
      currentChapterBlocks.find((b) => b.key === selectedKey) ?? currentChapterBlocks[0] ?? null,
    [currentChapterBlocks, selectedKey],
  );

  useEffect(() => {
    if (
      currentChapterBlocks.length > 0 &&
      (!selectedKey || !currentChapterBlocks.some((b) => b.key === selectedKey))
    ) {
      setSelectedKey(currentChapterBlocks[0].key);
    }
  }, [currentChapterBlocks, selectedKey]);
  useEffect(() => setMultiSelected([]), [chapterIdx, project.root]);

  // 2-way sync: selecting a block in Center Editor highlights & scrolls it in Right Reader Preview
  // AND notifies App.tsx of the current source page so switching to Proofread opens the exact same page!
  useEffect(() => {
    if (selectedKey && previewIframeRef.current?.contentWindow) {
      previewIframeRef.current.contentWindow.postMessage(
        { type: "ts-focus-block", blockKey: selectedKey },
        "*",
      );
    }
  }, [selectedKey]);

  useEffect(() => {
    if (!active || !selectedBlock) return;
    onActivePageChange?.(selectedBlock.page, selectedBlock.text);
  }, [active, selectedBlock, onActivePageChange]);

  const flushBlockText = async (block: BlockSummary, textValue: string) => {
    if (saveTimers.current[block.key]) {
      window.clearTimeout(saveTimers.current[block.key]);
      delete saveTimers.current[block.key];
    }
    const rev = revision.current[block.key];
    setSavingBlock(true);
    const task = writes.current.then(async () => {
      await api.updateBlockText(project.root, block.page, block.block_index, textValue);
      if (revision.current[block.key] !== rev) return;
      setDirtyKeys((prev) => ({ ...prev, [block.key]: false }));
      if (chapterRef.current === chapterIdx)
        void compile(chapterIdx).catch((e) => onNotify(String(e), true));
      onContentEdited?.();
    });
    writes.current = task.catch(() => {});
    const tail = writes.current;
    try {
      await task;
      return true;
    } catch (e) {
      onNotify("段落保存失败，请重试。" + String(e), true);
      return false;
    } finally {
      if (writes.current === tail) setSavingBlock(false);
    }
  };

  const handleBlockEdit = (block: BlockSummary, value: string) => {
    revision.current[block.key] = (revision.current[block.key] ?? 0) + 1;
    setBlockDrafts((prev) => ({ ...prev, [block.key]: value }));
    setDirtyKeys((prev) => ({ ...prev, [block.key]: true }));
    if (saveTimers.current[block.key]) {
      window.clearTimeout(saveTimers.current[block.key]);
    }
    saveTimers.current[block.key] = window.setTimeout(() => {
      void flushBlockText(block, value);
    }, 500);
  };

  useEffect(() => {
    if (!selectedKey) return;
    const el = blockRefs.current[selectedKey];
    if (el && el.clientWidth) {
      el.style.height = "auto";
      el.style.height = el.scrollHeight + "px";
    }
  }, [blockDrafts, selectedKey]);
  const wrapSelection = (before: string, after: string) => {
    if (!selectedBlock) return;
    const el = blockRefs.current[selectedBlock.key];
    const current = blockDrafts[selectedBlock.key] ?? selectedBlock.text;
    if (!el) return;
    const start = el.selectionStart ?? current.length;
    const end = el.selectionEnd ?? current.length;
    const selected = current.slice(start, end) || "文字";
    const next = `${current.slice(0, start)}${before}${selected}${after}${current.slice(end)}`;
    handleBlockEdit(selectedBlock, next);
    window.setTimeout(() => {
      el.focus();
      el.setSelectionRange(start + before.length, start + before.length + selected.length);
    }, 10);
  };

  const saveMeta = async (next: BookMeta) => {
    if (!studio) return;
    if (next.writing_mode !== studio.meta.writing_mode && next.writing_mode !== "Both") {
      localStorage.setItem(
        "scribe.direction." + project.root,
        next.writing_mode === "Vertical" ? "vertical" : "horizontal",
      );
      setPreviewVertical(next.writing_mode === "Vertical");
    }
    setStudio({ ...studio, meta: next });
    try {
      await api.saveBookMeta(project.root, next);
      onProjectUpdated();
      await loadStudio(chapterIdx);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const saveStructure = async (next: StructureConfig, recordUndo = true, target = chapterIdx) => {
    if (!studio) return false;
    try {
      await api.saveStructureConfig(project.root, next);
      if (recordUndo) {
        setUndoStack((prev) => [...prev.slice(-19), studio.structure]);
      }
      await loadStudio(target);
      return true;
    } catch (e) {
      onNotify(String(e), true);
      return false;
    }
  };

  const undoStructure = async () => {
    if (undoStack.length === 0) return;
    const prev = undoStack[undoStack.length - 1];
    if (!(await saveStructure(prev, false))) return;
    setUndoStack((stack) => stack.slice(0, -1));
    onNotify("已撤销上一步排版调整。");
  };

  const batchUpdateOverrides = async (patch: Partial<BlockOverride>) => {
    if (!studio || multiSelected.length === 0) return;
    const nextOverrides = { ...studio.structure.block_overrides };
    for (const key of multiSelected) {
      const prev = nextOverrides[key] ?? {
        role: "auto",
        align: null,
        no_indent: false,
        page_break_before: false,
        split_chapter_before: false,
        merge_with_previous_chapter: false,
        custom_title: null,
      };
      nextOverrides[key] = { ...prev, ...patch };
    }
    await saveStructure({ ...studio.structure, block_overrides: nextOverrides });
    onNotify(`已对选中的 ${multiSelected.length} 个段落应用批量排版。`);
  };

  const batchMergeSelected = async () => {
    if (multiSelected.length < 2) return;
    const chosen = currentChapterBlocks
      .filter((b) => multiSelected.includes(b.key))
      .sort((a, b) => a.page - b.page || a.block_index - b.block_index);
    const firstPage = chosen[0]?.page;
    if (!chosen.every((b) => b.page === firstPage)) {
      onNotify("批量合并仅支持同一原页内的连续段落。", true);
      return;
    }
    for (let i = 1; i < chosen.length; i++) {
      if (chosen[i].block_index !== chosen[i - 1].block_index + 1) {
        onNotify("批量合并要求所选段落连续相邻。", true);
        return;
      }
    }
    try {
      await api.mergeBlockRange(
        project.root,
        firstPage,
        chosen[0].block_index,
        chosen[chosen.length - 1].block_index,
        "",
      );
      setBlockDrafts({});
      setDirtyKeys({});
      setMultiSelected([]);
      await loadStudio(chapterIdx);
      onContentEdited?.();
      onNotify(`已合并 ${chosen.length} 个连续段落。`);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const splitAtCursor = async (block: BlockSummary) => {
    const el = blockRefs.current[block.key];
    const current = blockDrafts[block.key] ?? block.text;
    const pos = el?.selectionStart ?? Math.floor(current.length / 2);
    try {
      if (dirtyKeys[block.key]) {
        await flushBlockText(block, current);
      }
      await api.splitBlock(project.root, block.page, block.block_index, pos);
      setBlockDrafts({});
      setDirtyKeys({});
      await loadStudio(chapterIdx);
      setSelectedKey(`${block.page}:${block.block_index + 1}`);
      onNotify("已在光标处拆分为两段。");
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const runBookUnwrapLines = async () => {
    setUnwrapBusy(true);
    try {
      const [pagesChanged, merges] = await api.unwrapBrokenParagraphs(project.root, null);
      if (merges === 0) {
        onNotify("全书未发现需要合并的 OCR 异常断行。");
        return;
      }
      setBlockDrafts({});
      setDirtyKeys({});
      await loadStudio(chapterIdx);
      onContentEdited?.();
      onNotify(`全书断行修复完成：共合并 ${merges} 处异常断行（更新 ${pagesChanged} 页）。`);
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setUnwrapBusy(false);
    }
  };

  const runPreflight = async () => {
    setPreflightBusy(true);
    showNav(true);
    setLeftTab("preflight");
    try {
      const report = await api.runEpubPreflight(project.root);
      setPreflight(report);
      onNotify(
        report.issues.length === 0
          ? "EPUB 出版体检通过，未发现问题。"
          : `EPUB 体检完成：共 ${report.issues.length} 条检查项。`,
      );
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setPreflightBusy(false);
    }
  };

  const toggleBlockCheck = (key: string, shiftKey: boolean) => {
    if (shiftKey && selectedKey) {
      const a = currentChapterBlocks.findIndex((b) => b.key === selectedKey);
      const b = currentChapterBlocks.findIndex((b) => b.key === key);
      if (a >= 0 && b >= 0) {
        const [lo, hi] = a < b ? [a, b] : [b, a];
        const range = currentChapterBlocks.slice(lo, hi + 1).map((x) => x.key);
        setMultiSelected((prev) => Array.from(new Set([...prev, ...range])));
        return;
      }
    }
    setMultiSelected((prev) =>
      prev.includes(key) ? prev.filter((k) => k !== key) : [...prev, key],
    );
  };

  const updateBlockOverride = async (key: string, patch: Partial<BlockOverride>) => {
    if (!studio) return;
    const prev = studio.structure.block_overrides[key] ?? {
      role: "auto",
      align: null,
      no_indent: false,
      page_break_before: false,
      split_chapter_before: false,
      merge_with_previous_chapter: false,
      custom_title: null,
    };
    const merged: BlockOverride = { ...prev, ...patch };
    const nextOverrides = { ...studio.structure.block_overrides, [key]: merged };
    await saveStructure({ ...studio.structure, block_overrides: nextOverrides });
  };

  const mergeWithNext = async (block: BlockSummary) => {
    try {
      if (dirtyKeys[block.key]) {
        if (!(await flushBlockText(block, blockDrafts[block.key] ?? block.text))) return;
      }
      await api.mergeBlockWithNext(project.root, block.page, block.block_index, "");
      setBlockDrafts({});
      setDirtyKeys({});
      await loadStudio(chapterIdx);
      onContentEdited?.();
      onNotify("已与下一段合并。");
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const insertAfter = async (block: BlockSummary) => {
    try {
      if (dirtyKeys[block.key]) {
        if (!(await flushBlockText(block, blockDrafts[block.key] ?? block.text))) return;
      }
      await api.insertBlockAfter(project.root, block.page, block.block_index, "新段落");
      setBlockDrafts({});
      setDirtyKeys({});
      await loadStudio(chapterIdx);
      setSelectedKey(`${block.page}:${block.block_index + 1}`);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const deleteSelectedBlock = async (block: BlockSummary) => {
    try {
      await api.deleteBlock(project.root, block.page, block.block_index);
      setBlockDrafts({});
      setDirtyKeys({});
      await loadStudio(chapterIdx);
      onNotify("已删除该段落块。");
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const openScanPeek = async (pageNum: number) => {
    setPeekScanPage(pageNum);
    setPeekScanUrl(null);
    try {
      const url = await api.renderPdfPagePng(project.root, pageNum);
      setPeekScanUrl(url);
    } catch (e) {
      onNotify(`无法预览原第 ${pageNum} 页：${e}`, true);
    }
  };

  const saveCss = async () => {
    if (!studio) return;
    try {
      await api.saveThemeCss(project.root, studio.theme_css);
      await loadStudio(chapterIdx);
      onNotify("自定义 CSS 已保存并刷新预览。");
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const pickCover = async () => {
    try {
      const file = await open({
        multiple: false,
        filters: [{ name: "Image", extensions: ["png", "jpg", "jpeg", "gif"] }],
      });
      if (!file || Array.isArray(file)) return;
      await api.setBookCover(project.root, file);
      await loadStudio(chapterIdx);
      onProjectUpdated();
      onNotify("封面图片已更新。");
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const publishPackage = async () => {
    if (!studio) return;
    setBusy(true);
    try {
      const out = await api.publishProjectPackage(
        project.root,
        null,
        studio.meta.writing_mode === "Both" ? "Both" : previewVertical ? "Vertical" : "Horizontal",
      );
      setLastPublish(out);
      onNotify(`已完成校验并发布至 ${out.directory}（${out.review_pages.length} 页建议复核）。`);
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(false);
    }
  };

  const exportSingle = async (format: "epub" | "markdown" | "pdf") => {
    if (!studio) return;
    try {
      const ext = format === "markdown" ? "zip" : format;
      const label = format === "markdown" ? "分章 Markdown" : previewVertical ? "竖排" : "横排";
      const dest = await save({
        defaultPath: `${studio.meta.title || project.title}（${label}）.${ext}`,
        filters: [{ name: format.toUpperCase(), extensions: [ext] }],
      });
      if (!dest) return;
      setBusy(true);
      await api.exportSingleFile(project.root, dest, format, previewVertical);
      if (format === "epub") setLastEpubPath(dest);
      onNotify(`已导出：${dest}`);
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(false);
    }
  };

  // Standalone chapter helpers
  const updateStandaloneList = async (chapters: StandaloneChapter[]) => {
    if (!studio) return;
    try {
      const updated = await api.saveStandaloneChapters(project.root, chapters);
      setStudio({ ...studio, structure: updated });
      setBlockDrafts({});
      await loadStudio(Math.min(chapterIdx, Math.max(0, chapters.length - 1)));
      onProjectUpdated();
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const addStandaloneChapter = () => {
    if (!studio) return;
    const nextIdx = studio.structure.standalone_chapters.length + 1;
    const next: StandaloneChapter = {
      id: `ch-${Date.now()}`,
      title: `第 ${nextIdx} 章`,
      level: 2,
      markdown: `## 第 ${nextIdx} 章\n\n在此输入章节正文。`,
    };
    void updateStandaloneList([...studio.structure.standalone_chapters, next]);
  };

  const moveStandaloneChapter = (idx: number, delta: number) => {
    if (!studio) return;
    const list = [...studio.structure.standalone_chapters];
    const target = idx + delta;
    if (target < 0 || target >= list.length) return;
    [list[idx], list[target]] = [list[target], list[idx]];
    void updateStandaloneList(list);
  };

  const previewDoc = useMemo(() => {
    if (!preview) return "";
    const modeClass = previewVertical ? "vertical" : "horizontal";
    const bg = readerTheme === "dark" ? "#1c2020" : readerTheme === "sepia" ? "#f7f1e3" : "#ffffff";
    const fg = readerTheme === "dark" ? "#d8dfdc" : readerTheme === "sepia" ? "#33291e" : "#1b2421";
    return `<!DOCTYPE html>
<html lang="zh" class="${modeClass}">
<head>
<meta charset="utf-8" />
<style>
${preview.css}
html { background: ${bg}; color: ${fg}; font-size: ${readerFontScale}% !important; }
body { background: ${bg}; color: ${fg}; margin:0; padding:0; }
html.horizontal body {max-width: 39em; margin:0 auto; padding:clamp(24px,5vw,52px) clamp(20px,5vw,60px) 96px; line-height:${studio?.meta.typography.line_height || 1.85};}
html.vertical body {margin:24px;}
html.horizontal main > :first-child {margin-top:0;}
.ts-block.ts-selected,.ts-joined.ts-selected{ scroll-margin-block:36px; }
.ts-block { transition: outline 0.12s ease, background 0.12s ease; cursor: pointer; border-radius: 3px; }
.ts-block:hover { outline: 1px dashed #2a7560; background: rgba(42,117,96,0.08); }
.ts-block.ts-selected, .ts-joined.ts-selected { outline: none; background: rgba(31,93,75,0.065); border-radius: 2px; }
html.vertical body { height: calc(100vh - 48px); box-sizing: border-box; }
</style>
</head>
<body tabindex="-1">
<main>${preview.body_html}</main>
<script>
${previewLinks(locale === "en",preview.chapter_index)}
document.addEventListener("wheel", function(e) {
  if (!document.documentElement.classList.contains("vertical") || e.ctrlKey || e.metaKey ||
      Math.abs(e.deltaY)<=Math.abs(e.deltaX)) return;
  e.preventDefault();
  window.scrollBy(-e.deltaY*(e.deltaMode===1?16:1),0);
}, {passive:false});
document.addEventListener("keydown", function(e) {
  if(e.isComposing||e.ctrlKey||e.altKey||e.metaKey||e.shiftKey)return;
  if(e.key==="ArrowRight"||e.key==="ArrowLeft"){
    e.preventDefault();
    window.parent.postMessage({type:"ts-chapter",index:${preview.chapter_index}+(e.key==="ArrowRight"?1:-1)},"*");
  }
});
document.addEventListener("click", function(e) {
  if(!window.getSelection().isCollapsed)return;
  var el = e.target.closest ? (e.target.closest(".ts-joined") || e.target.closest(".ts-block")) : null;
  if (!el) return;
  document.querySelectorAll(".ts-selected").forEach(function(n){ n.classList.remove("ts-selected"); });
  el.classList.add("ts-selected");
  window.parent.postMessage({
    type: "ts-block-click",
    blockKey: el.getAttribute("data-block-key"),
    page: Number(el.getAttribute("data-page"))
  }, "*");
});
window.addEventListener("message", function(ev) {
  if (!ev.data || ev.data.type !== "ts-focus-block") return;
  var target = document.querySelector('[data-block-key="' + ev.data.blockKey + '"]');
  if (!target) return;
  document.querySelectorAll(".ts-selected").forEach(function(n){ n.classList.remove("ts-selected"); });
  target.classList.add("ts-selected");
  target.scrollIntoView({ behavior: "smooth", block: "center" });
});
</script>
</body>
</html>`;
  }, [locale, preview, previewVertical, readerTheme, readerFontScale, studio?.meta.typography.line_height]);

  if (!studio) {
    return (
      <div className="flex h-full items-center justify-center text-sm text-[#547063]">
        正在加载 EPUB 排版工作台…
      </div>
    );
  }

  let tocOffset = 0;
  const navRows = studio.toc
    .map((ch) => {
      const anchor = studio.blocks[tocOffset]?.key;
      tocOffset += ch.block_count;
      return { ch, anchor, rank: studio.structure.block_overrides[anchor]?.toc_rank ?? ch.index };
    })
    .sort((a, b) => a.rank - b.rank);
  const moveNav = async (index: number, delta: number) => {
    const nav = navRows.slice();
    if (!nav[index + delta]) return;
    [nav[index], nav[index + delta]] = [nav[index + delta], nav[index]];
    const rules = { ...studio.structure.block_overrides };
    nav.forEach(({ anchor }, i) => {
      if (anchor) rules[anchor] = { ...rules[anchor], toc_rank: i };
    });
    await saveStructure({ ...studio.structure, block_overrides: rules });
  };

  const selOverride = selectedBlock
    ? studio.structure.block_overrides[selectedBlock.key]
    : undefined;

  const formats = { epub: "EPUB", pdf: tr("文字 PDF", "Text PDF"), markdown: tr("分章 Markdown", "Markdown by chapter") };
  const pending = savingBlock || Object.values(dirtyKeys).some(Boolean);
  const chapter = studio.toc[chapterIdx];
  const editable = workspace !== "read";
  const switchView = (mode: Workspace) => {
    view(mode);
    setShowXhtmlSource(false);
  };
  const go = (index: number) => {
    if (index >= 0 && index < studio.toc.length) {
      ++loadId.current;
      setChapterIdx(index);
      setSelectedKey(null);
      setMultiSelected([]);
    }
  };
  return (
    <div className="scribe-studio flex h-full flex-col" data-view={workspace}>
      <header className="workbar">
        <button
          title={navOpen ? tr("收起侧栏", "Hide sidebar") : tr("展开侧栏", "Show sidebar")}
          aria-label={tr("显示或隐藏目录", "Toggle contents")}
          onClick={() => showNav(!navOpen)}
        >
          <PanelLeft size={17} />
        </button>
        <div className="view-tabs">
          {(
            [
              ["read", tr("成书预览", "Preview"), BookOpen],
              ["write", tr("编辑正文", "Edit"), FilePenLine],
              ["both", tr("并排对照", "Split view"), Columns2],
            ] as const
          ).map(([id, title, Icon]) => (
            <button key={id} onClick={() => switchView(id)} aria-pressed={workspace === id}>
              <Icon size={15} />
              {title}
            </button>
          ))}
        </div>
        {undoStack.length > 0 && (
          <button title={tr("撤销排版调整", "Undo layout changes")} onClick={() => void undoStructure()}>
            <Undo2 size={15} />
            {tr("撤销", "Undo")}</button>
        )}
        <span className="save-label">
          {savingBlock ? tr("正在保存…", "Saving…") : pending ? tr("有未保存的修改", "Unsaved edits") : ""}
        </span>
        <div className="grow" />
        <button
          className="template-name"
          onClick={() => {
            showNav(true);
            setLeftTab("meta");
          }}
          title={tr("模板、封面与书目信息", "Template, cover and metadata")}
        >
          <Sliders size={15} />
          {BOOK_PROFILE_PRESETS.find((p) => p.value === studio.meta.profile)?.shortLabel ??
            tr("排版样式", "Layout")}
          <ChevronDown size={13} />
        </button>
        <div className="view-tabs">
          {[false, true].map((vertical) => (
            <button
              key={String(vertical)}
              aria-pressed={previewVertical === vertical}
              onClick={() => {
                setPreviewVertical(vertical);
                if (workspace === "write") view("read");
                localStorage.setItem(
                  "scribe.direction." + project.root,
                  vertical ? "vertical" : "horizontal",
                );
              }}
            >
              {vertical ? tr("竖排", "Vertical") : tr("横排", "Horizontal")}
            </button>
          ))}
        </div>
        <div className="studio-menu">
          <button title={tr("整理与检查", "Organize and check")} onClick={() => show(menu === "tools" ? null : "tools")}>
            <Ellipsis size={18} />
          </button>
          {menu === "tools" && (
            <div className="menu-list" onClick={() => show(null)}>
              <button
                disabled={busy}
                className="rounded border border-[#c6d4cb] bg-white px-2 py-1 text-[#173c30]"
                onClick={async () => {
                  setBusy(true);
                  try {
                    const count = await api.rebuildIndex(project.root);
                    await loadStudio(chapterIdx);
                    onNotify("已重新整理 " + count + " 章，保留人工调整");
                  } catch (e) {
                    onNotify(String(e), true);
                  } finally {
                    setBusy(false);
                  }
                }}
              >
                {tr("整理全文", "Organize book")}</button>
              <button
                disabled={unwrapBusy}
                onClick={() => void runBookUnwrapLines()}
                className="inline-flex items-center gap-1 rounded border border-[#c6d4cb] bg-white px-2 py-1 text-[#173c30] hover:bg-[#edf3ee] disabled:opacity-50"
                title={tr(
                  "用本地 Rust 规则批量合并 OCR 按物理行拆碎的段落，不消耗 AI 额度",
                  "Deterministically merge OCR line-per-paragraph wraps across the book",
                )}
              >
                <Merge className="h-3.5 w-3.5 text-[#1f5d4b]" />
                {unwrapBusy ? tr("合并中…", "Merging…") : tr("一键合断行", "Fix Line Wraps")}
              </button>
              <button
                disabled={preflightBusy}
                onClick={runPreflight}
                className="inline-flex items-center gap-1 rounded border border-[#c6d4cb] bg-white px-2 py-1 text-[#173c30] hover:bg-[#edf3ee]"
              >
                <ShieldCheck className="h-3.5 w-3.5 text-[#1f5d4b]" />
                {preflightBusy ? tr("体检中…", "Checking…") : tr("出版体检", "Preflight")}
              </button>
              {undoStack.length > 0 && (
                <button
                  onClick={undoStructure}
                  className="inline-flex items-center gap-1 rounded border border-[#c6d4cb] bg-white px-2 py-1 text-[#456056] hover:bg-[#edf3ee]"
                  title={tr("撤销上一步排版结构修改", "Undo last structure edit")}
                >
                  <Undo2 className="h-3.5 w-3.5" />
                  {tr(`撤销 (${undoStack.length})`, `Undo (${undoStack.length})`)}
                </button>
              )}

              <button
                onClick={() => {
                  showNav(true);
                  setLeftTab("css");
                }}
              >
                <Code2 size={14} />
                {tr("自定义 CSS", "Custom CSS")}</button>
            </div>
          )}
        </div>
        <div className="studio-menu primary-actions">
          <button disabled={busy || pending} onClick={() => void exportSingle(format)}>
            <Download size={15} />
            {busy ? tr("处理中…", "Working…") : tr("导出 ", "Export ") + formats[format]}
          </button>
          <button
            aria-label={tr("更多导出格式", "More formats")}
            onClick={() => show(menu === "export" ? null : "export")}
          >
            <ChevronDown size={15} />
          </button>
          {menu === "export" && (
            <div className="menu-list" onClick={() => show(null)}>
              {(Object.keys(formats) as Format[]).map((f) => (
                <button disabled={busy || pending} key={f} onClick={() => void exportSingle(f)}>
                  {formats[f]}
                  {format === f && <Check size={14} />}
                </button>
              ))}
              <button disabled={busy || pending} onClick={publishPackage}>
                <ShieldCheck size={14} />
                {tr("校验并发布整套文件", "Validate and publish all files")}</button>
              {lastEpubPath && (
                <>
                  <button
                    onClick={() =>
                      api
                        .openInExternalEditor(lastEpubPath, "sigil")
                        .catch((e) => onNotify(String(e), true))
                    }
                    className="inline-flex items-center gap-0.5 rounded border border-[#c6d4cb] bg-white px-2 py-1 text-[#456056] hover:bg-[#edf3ee]"
                  >
                    <ExternalLink className="h-3 w-3" />
                    Sigil
                  </button>
                  <button
                    onClick={() =>
                      api
                        .openInExternalEditor(lastEpubPath, "calibre")
                        .catch((e) => onNotify(String(e), true))
                    }
                    className="inline-flex items-center gap-0.5 rounded border border-[#c6d4cb] bg-white px-2 py-1 text-[#456056] hover:bg-[#edf3ee]"
                  >
                    <ExternalLink className="h-3 w-3" />
                    Calibre
                  </button>
                </>
              )}
              {lastPublish && (
                <button
                  onClick={() => api.revealPath(lastPublish.directory)}
                  className="inline-flex items-center gap-1 rounded border border-[#246f5a] bg-[#e4f2eb] px-2 py-1 text-[#1b5e49]"
                >
                  <FolderOpen className="h-3 w-3" />
                  {tr("成品目录", "Output folder")}</button>
              )}
            </div>
          )}
        </div>
      </header>
      <div className="flex min-h-0 flex-1">
        {navOpen && (
          <aside className="studio-nav">
            <div className="grid grid-flow-col auto-cols-fr border-b border-[#d5dfd8] bg-[#f2f6f1] text-[11px]">
              {[
                { id: "toc", label: tr("目录", "TOC"), icon: ListTree },
                { id: "meta", label: tr("样式", "Style"), icon: Sliders },
                ...(leftTab === "css" ? [{ id: "css", label: "CSS", icon: Code2 }] : []),
                { id: "preflight", label: tr("体检", "Check"), icon: ShieldCheck },
              ].map((tab) => {
                const Icon = tab.icon;
                const active = leftTab === tab.id;
                return (
                  <button
                    key={tab.id}
                    onClick={() => setLeftTab(tab.id as typeof leftTab)}
                    className={`flex items-center justify-center gap-1 border-b-2 py-2 font-medium ${
                      active
                        ? "border-[#1f5d4b] bg-white text-[#173c30]"
                        : "border-transparent text-[#547063] hover:text-[#173c30]"
                    }`}
                  >
                    <Icon className="h-3 w-3" />
                    {tab.label}
                  </button>
                );
              })}
            </div>

            <div className="flex-1 overflow-y-auto p-2.5 text-xs">
              {leftTab === "toc" && (
                <div className="space-y-2">
                  {project.source_kind === "standalone" && (
                    <button
                      onClick={addStandaloneChapter}
                      className="flex w-full items-center justify-center gap-1 rounded bg-[#1f5d4b] py-1.5 text-xs font-medium text-white hover:bg-[#184b3c]"
                    >
                      <Plus className="h-3.5 w-3.5" />
                      {tr("新增章节", "Add chapter")}</button>
                  )}

                  <div className="sticky top-0 z-10 bg-[#f8faf8] pb-2">
                    <div className="mb-3 flex items-center justify-between px-1">
                      <strong>
                        {tr("章节目录", "Contents ")}<span className="font-normal text-[#71857b]">{navRows.length} {tr("章", " chapters")}</span>
                      </strong>
                      {project.source_kind !== "standalone" && (
                        <button className="text-[#20755c]" onClick={() => manage(!organize)}>
                          {organize ? tr("完成", "Done") : tr("编辑目录", "Edit contents")}
                        </button>
                      )}
                    </div>
                    <label className="toc-search">
                      <Search size={14} />
                      <input
                        type="search"
                        placeholder={tr("搜索章节", "Search chapters")}
                        value={filter}
                        onChange={(e) => search(e.target.value)}
                      />
                    </label>
                  </div>
                  {organize &&
                    project.source_kind !== "standalone" &&
                    navRows
                      .filter((r) => r.ch.index === chapterIdx)
                      .map(
                        ({ ch, anchor }) =>
                          anchor && (
                            <div
                              className="flex flex-col gap-1 rounded border border-[#d6e5da] bg-white p-2"
                              key={anchor}
                            >
                              <label className="text-[#345446]">
                                {tr("当前目录标题", "Chapter title")}<input
                                  className="mt-1 w-full rounded border border-[#bfd1c4] p-1.5"
                                  defaultValue={ch.title}
                                  onBlur={(e) => {
                                    const t = e.currentTarget.value.trim();
                                    if (t && t !== ch.title)
                                      void updateBlockOverride(anchor, {
                                        custom_title: t,
                                        split_chapter_before: true,
                                        merge_with_previous_chapter: false,
                                      });
                                  }}
                                />
                              </label>
                              <div className="flex justify-between">
                                <button
                                  disabled={!selectedBlock}
                                  title={tr("选择正文中的起始段", "Select the first paragraph")}
                                  onClick={() =>
                                    selectedBlock &&
                                    void updateBlockOverride(selectedBlock.key, {
                                      split_chapter_before: true,
                                      merge_with_previous_chapter: false,
                                      custom_title: selectedBlock.text.slice(0, 32),
                                    })
                                  }
                                >
                                  {tr("从所选段新建", "Split here")}</button>
                                {ch.index > 0 && (
                                  <button
                                    title={tr("只合并章节，保留正文", "Merge chapters and keep text")}
                                    onClick={() =>
                                      void updateBlockOverride(anchor, {
                                        merge_with_previous_chapter: true,
                                        split_chapter_before: false,
                                        custom_title: null,
                                      })
                                    }
                                  >
                                    {tr("并入前章", "Merge up")}</button>
                                )}
                              </div>
                            </div>
                          ),
                      )}

                  {project.source_kind === "ocr" && !filter && (
                    <RepeatedTitles
                      studio={studio}
                      current={chapterIdx}
                      disabled={pending}
                      apply={(next, target) => saveStructure(next, true, target)}
                      inspect={(idx) => {
                        go(idx);
                        switchView("read");
                      }}
                    />
                  )}
                  <div className="toc-list">
                    {!navRows.some(({ ch }) =>
                      ch.title.toLowerCase().includes(filter.toLowerCase()),
                    ) && <p className="p-3 text-[#63796d]">{tr("没有匹配的章节", "No matching chapters")}</p>}
                    {navRows.map(
                      ({ ch, anchor }, row) =>
                        ch.title.toLowerCase().includes(filter.toLowerCase()) && (
                          <div
                            key={ch.id}
                            ref={ch.index === chapterIdx ? tocCurrent : null}
                            className="toc-item"
                            aria-current={ch.index === chapterIdx ? "location" : undefined}
                          >
                            <button
                              style={{ paddingLeft: 10 + Math.max(0, ch.level - 1) * 12 }}
                              onClick={() => go(ch.index)}
                              title={ch.title}
                            >
                              <span>{ch.title}</span>
                              {!organize &&
                                ch.start_page !== null &&
                                project.source_kind !== "standalone" && (
                                  <small>{ch.start_page}</small>
                                )}
                            </button>
                            {organize &&
                              project.source_kind !== "standalone" &&
                              anchor &&
                              chapterIdx === ch.index && (
                                <div
                                  className="ml-1 flex gap-1"
                                  onClick={(e) => e.stopPropagation()}
                                >
                                  <button
                                    title={tr("上移目录项，保留正文顺序", "Move entry up without moving text")}
                                    disabled={!row}
                                    onClick={() => void moveNav(row, -1)}
                                  >
                                    ↑
                                  </button>
                                  <button
                                    title={tr("下移目录项，保留正文顺序", "Move entry down without moving text")}
                                    disabled={row === navRows.length - 1}
                                    onClick={() => void moveNav(row, 1)}
                                  >
                                    ↓
                                  </button>
                                  <button
                                    title={tr("调整目录层级", "Adjust level")}
                                    onClick={() =>
                                      void updateBlockOverride(anchor, {
                                        toc_level: (ch.level % 3) + 1,
                                      })
                                    }
                                  >
                                    H{ch.level}
                                  </button>
                                </div>
                              )}
                            {project.source_kind === "standalone" && (
                              <div
                                className="ml-1 flex items-center"
                                onClick={(e) => e.stopPropagation()}
                              >
                                <button
                                  onClick={() => moveStandaloneChapter(ch.index, -1)}
                                  className="rounded p-0.5 hover:bg-[#dce8e1]"
                                >
                                  <ArrowUp className="h-3 w-3" />
                                </button>
                                <button
                                  onClick={() => moveStandaloneChapter(ch.index, 1)}
                                  className="rounded p-0.5 hover:bg-[#dce8e1]"
                                >
                                  <ArrowDown className="h-3 w-3" />
                                </button>
                                {studio.structure.standalone_chapters.length > 1 && (
                                  <button
                                    onClick={() =>
                                      updateStandaloneList(
                                        studio.structure.standalone_chapters.filter(
                                          (_, i) => i !== ch.index,
                                        ),
                                      )
                                    }
                                    className="rounded p-0.5 text-[#9e3f27] hover:bg-[#fbe9e4]"
                                  >
                                    <Trash2 className="h-3 w-3" />
                                  </button>
                                )}
                              </div>
                            )}
                          </div>
                        ),
                    )}
                  </div>
                </div>
              )}

              {leftTab === "meta" && (
                <div className="space-y-3">
                  <label className="block">
                    <span className="text-[11px] text-[#547063]">{tr("排版模板", "Template")}</span>
                    <Select
                      value={studio.meta.profile}
                      onChange={(v) => {
                        const nextProfile = v as BookProfile;
                        const preset = BOOK_PROFILE_PRESETS.find((p) => p.value === nextProfile);
                        if (preset) {
                          setPreviewVertical(preset.writing_mode === "Vertical");
                          void saveMeta({
                            ...studio.meta,
                            profile: nextProfile,
                            writing_mode: preset.writing_mode,
                            typography: { ...preset.typography },
                          });
                        } else {
                          void saveMeta({ ...studio.meta, profile: nextProfile });
                        }
                      }}
                      className="mt-0.5 w-full"
                      options={BOOK_PROFILE_PRESETS.map((p) => ({
                        value: p.value,
                        label: p.shortLabel,
                      }))}
                    />
                  </label>

                  <label className="block">
                    <span className="text-[11px] text-[#547063]">{tr("发布排向", "Writing direction")}</span>
                    <Select
                      value={studio.meta.writing_mode}
                      onChange={(v) => {
                        if (v !== "Both") setPreviewVertical(v === "Vertical");
                        void saveMeta({ ...studio.meta, writing_mode: v as Direction });
                      }}
                      className="mt-0.5 w-full"
                      options={[
                        { value: "Horizontal", label: tr("横排", "Horizontal") },
                        { value: "Vertical", label: tr("竖排", "Vertical") },
                        { value: "Both", label: tr("横排 + 竖排", "Both") },
                      ]}
                    />
                  </label>

                  <label className="block">
                    <span className="text-[11px] text-[#547063]">{tr("正文字体", "Body font")}</span>
                    <Select
                      value={studio.meta.typography.font_preset}
                      onChange={(v) =>
                        void saveMeta({
                          ...studio.meta,
                          typography: { ...studio.meta.typography, font_preset: v },
                        })
                      }
                      className="mt-0.5 w-full"
                      options={[
                        { value: "songti", label: tr("宋体 / 明体", "Song / Ming") },
                        { value: "kaiti", label: tr("楷体", "Kai") },
                        { value: "fangsong", label: tr("仿宋", "Fangsong") },
                        { value: "heiti", label: tr("黑体", "Hei") },
                      ]}
                    />
                  </label>

                  <label className="block">
                    <span className="text-[11px] text-[#547063]">
                      {tr("行高：", "Line height ")}{studio.meta.typography.line_height.toFixed(2)}
                    </span>
                    <input
                      type="range"
                      min={1.4}
                      max={2.4}
                      step={0.05}
                      value={studio.meta.typography.line_height}
                      onChange={(e) =>
                        void saveMeta({
                          ...studio.meta,
                          typography: {
                            ...studio.meta.typography,
                            line_height: Number(e.target.value),
                          },
                        })
                      }
                      className="w-full"
                    />
                  </label>

                  <label className="block">
                    <span className="text-[11px] text-[#547063]">
                      {tr("首行缩进：", "First-line indent ")}{studio.meta.typography.indent_em.toFixed(1)} em
                    </span>
                    <input
                      type="range"
                      min={0}
                      max={3}
                      step={0.5}
                      value={studio.meta.typography.indent_em}
                      onChange={(e) =>
                        void saveMeta({
                          ...studio.meta,
                          typography: {
                            ...studio.meta.typography,
                            indent_em: Number(e.target.value),
                          },
                        })
                      }
                      className="w-full"
                    />
                  </label>
                  <details className="book-details">
                    <summary>{tr("书目信息、封面与版本", "Metadata, cover and version")}</summary>{" "}
                    <div className="flex items-center gap-2 rounded border border-[#dce6df] bg-white p-2">
                      {studio.cover_data_url ? (
                        <img
                          src={studio.cover_data_url}
                          alt={tr("封面", "Cover")}
                          className="h-16 w-12 rounded border object-cover"
                        />
                      ) : (
                        <div className="flex h-16 w-12 items-center justify-center rounded border border-dashed border-[#bfd0c5] text-[#8ba498]">
                          <ImageIcon className="h-4 w-4" />
                        </div>
                      )}
                      <div className="flex-1">
                        <div className="font-medium text-[#173c30]">
                          {studio.meta.cover ? tr("自选封面", "Custom cover") : tr("自动封面 · 随书名更新", "Auto cover follows the title")}
                        </div>
                        <button
                          onClick={pickCover}
                          className="mt-1 rounded border border-[#c6d4cb] px-2 py-0.5 text-[11px] hover:bg-[#edf3ee]"
                        >
                          {tr("更换封面", "Change cover")}</button>
                        {studio.meta.cover && (
                          <button
                            className="ml-2 text-xs text-[#30684f]"
                            onClick={() => void saveMeta({ ...studio.meta, cover: null })}
                          >
                            {tr("恢复自动", "Reset cover")}</button>
                        )}
                      </div>
                    </div>
                    <StudioTools
                      studio={studio}
                      project={project}
                      notify={onNotify}
                      refresh={async () => {
                        await loadStudio(chapterIdx);
                        onProjectUpdated();
                      }}
                    />
                    {(
                      [
                        ["title", tr("书名", "Title")],
                        ["author", tr("作者", "Author")],
                        ["translator", tr("译者", "Translator")],
                        ["publisher", tr("出版社", "Publisher")],
                      ] as const
                    ).map(([field, label]) => (
                      <label key={field} className="block">
                        <span className="text-[11px] text-[#547063]">{label}</span>
                        <input
                          value={studio.meta[field]}
                          onChange={(e) =>
                            setStudio({
                              ...studio,
                              meta: { ...studio.meta, [field]: e.target.value },
                            })
                          }
                          onBlur={() => void saveMeta(studio.meta)}
                          className="mt-0.5 w-full rounded border border-[#c6d4cb] bg-white px-2 py-1 text-xs"
                        />
                      </label>
                    ))}
                  </details>
                </div>
              )}

              {leftTab === "css" && (
                <div className="flex h-full flex-col gap-2">
                  <textarea
                    value={studio.theme_css}
                    onChange={(e) => setStudio({ ...studio, theme_css: e.target.value })}
                    placeholder={`/* 自定义 EPUB 样式 (theme.css) */\nh1 { letter-spacing: 0.1em; }`}
                    className="flex-1 rounded border border-[#c6d4cb] bg-white p-2 font-mono text-[11px] leading-5"
                  />
                  <button
                    onClick={saveCss}
                    className="rounded bg-[#1f5d4b] py-1.5 font-medium text-white hover:bg-[#184b3c]"
                  >
                    {tr("保存 CSS 并刷新", "Save CSS and refresh")}</button>
                </div>
              )}

              {leftTab === "preflight" && (
                <div className="space-y-2.5">
                  <button
                    disabled={preflightBusy}
                    onClick={runPreflight}
                    className="flex w-full items-center justify-center gap-1 rounded bg-[#1f5d4b] py-1.5 font-medium text-white hover:bg-[#184b3c]"
                  >
                    <ShieldCheck className="h-3.5 w-3.5" />
                    {preflightBusy ? tr("正在体检…", "Checking…") : tr("重新运行 EPUB 体检", "Run EPUB checks")}
                  </button>
                  {!preflight ? (
                    <p className="py-4 text-center text-[11px] text-[#547063]">
                      {tr("点击上方按钮检查封面、书目、空章、断图、编码、未配对脚注、跨页长注及残留页眉页码。", "Check the cover, metadata, empty chapters, images, encoding, notes and stray headers.")}</p>
                  ) : preflight.issues.length === 0 ? (
                    <div className="rounded-md border border-[#b9d6c6] bg-[#eaf6ef] p-3 text-center text-[#185945]">
                      全部检查项通过（{preflight.chapters} 章 · {preflight.pages} 页）
                    </div>
                  ) : (
                    <div className="space-y-1.5">
                      {(() => {
                        const suspectPages = Array.from(
                          new Set(
                            preflight.issues
                              .filter(
                                (it) =>
                                  it.page !== null &&
                                  (it.category === "注释核对" ||
                                    it.category === "编码异常" ||
                                    it.category === "跨页长注"),
                              )
                              .map((it) => it.page as number),
                          ),
                        ).sort((a, b) => a - b);
                        if (suspectPages.length === 0 || !onTargetedAiCheck) return null;
                        return (
                          <button
                            onClick={() => onTargetedAiCheck(suspectPages)}
                            className="flex w-full items-center justify-center gap-1 rounded border border-[#1f5d4b] bg-[#edf6f1] py-1.5 text-[11px] font-medium text-[#173c30] hover:bg-[#dff0e7]"
                            title="仅将存在未配对脚注或编码异常的少数疑页交给 AI 定向核查，不扫描全书"
                          >
                            AI 定向核查这 {suspectPages.length} 页疑点 →
                          </button>
                        );
                      })()}
                      {preflight.issues.map((item, idx) => (
                        <div
                          key={idx}
                          onClick={() => {
                            if (item.chapter_index !== null) {
                              setChapterIdx(item.chapter_index);
                              if (item.block_key) setSelectedKey(item.block_key);
                            } else if (item.category === "元数据" || item.category === "封面") {
                              setLeftTab("meta");
                            }
                          }}
                          className={`cursor-pointer rounded border p-2 text-[11px] transition hover:shadow-xs ${
                            item.severity === "error"
                              ? "border-[#e7bfb5] bg-[#fdf1ee] text-[#94311c]"
                              : item.severity === "warning"
                                ? "border-[#e6d5ab] bg-[#fbf6e7] text-[#755017]"
                                : "border-[#cfdcd5] bg-white text-[#456056]"
                          }`}
                        >
                          <div className="font-semibold">
                            [{item.category}] {item.severity.toUpperCase()}
                          </div>
                          <div className="mt-0.5">{item.message}</div>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              )}
            </div>
          </aside>
        )}
        <div className="chapter-stage">
          <div className="chapter-strip">
            <button
              disabled={chapterIdx === 0}
              title="上一章（←）"
              onClick={() => go(chapterIdx - 1)}
            >
              <ChevronLeft size={17} />
            </button>
            <span>
              {chapterIdx + 1} / {studio.toc.length}
            </span>
            <button
              disabled={chapterIdx >= studio.toc.length - 1}
              title="下一章（→）"
              onClick={() => go(chapterIdx + 1)}
            >
              <ChevronRight size={17} />
            </button>
            <strong className="truncate">{chapter?.title}</strong>
            <div className="grow" />
            {workspace === "read" && <span className="reading-hint">点击正文编辑</span>}
            {workspace !== "write" && (
              <div className="flex items-center gap-1">
                <Select
                  value={readerTheme}
                  onChange={(v) => setReaderTheme(v as "paper" | "sepia" | "dark")}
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
                <button
                  onClick={() => setShowXhtmlSource((s) => !s)}
                  className={`rounded border px-1.5 py-0.5 ${
                    showXhtmlSource
                      ? "border-[#1f5d4b] bg-[#e5f0eb] text-[#173c30]"
                      : "border-[#c6d4cb] bg-white"
                  }`}
                  title="查看编译后 XHTML 源码"
                >
                  <Code2 className="h-3.5 w-3.5" />
                </button>
                <button
                  onClick={() => void loadStudio(chapterIdx)}
                  className="rounded border border-[#c6d4cb] bg-white p-1 hover:bg-[#edf3ee]"
                  title="手动刷新预览"
                >
                  <RefreshCw className="h-3 w-3" />
                </button>
              </div>
            )}
            {editable && (
              <button
                className="advanced-btn"
                aria-expanded={advanced}
                onClick={() => expand(!advanced)}
              >
                {tr("段落工具", "Paragraph tools")}<ChevronDown size={13} />
              </button>
            )}
          </div>
          <div className="flex min-h-0 flex-1">
            {editable && (
              <section className="editor-pane">
                {advanced && (
                  <>
                    {" "}
                    {/* Rich Visual Formatting & Structure Bar for the Selected Block */}
                    <div className="flex flex-wrap items-center gap-1.5 border-b border-[#d5dfd8] bg-[#f2f6f1] px-3 py-1.5 text-xs">
                      {selectedBlock ? (
                        <>
                          <span className="rounded bg-[#e2ece5] px-1.5 py-0.5 font-mono text-[11px] text-[#173c30]">
                            P{selectedBlock.page} #{selectedBlock.block_index + 1}
                          </span>

                          {/* Block Type */}
                          <Select
                            value={selOverride?.role ?? "auto"}
                            onChange={(v) =>
                              void updateBlockOverride(selectedBlock.key, {
                                role: v as BlockRoleOverride,
                              })
                            }
                            title="段落语义角色"
                            options={ROLE_OPTIONS}
                          />

                          {/* Alignment */}
                          <div className="inline-flex rounded border border-[#c6d4cb] bg-white p-0.5">
                            {(
                              [
                                ["left", AlignLeft, "左对齐"],
                                ["center", AlignCenter, "居中"],
                                ["right", AlignRight, "右对齐"],
                              ] as [TextAlign, typeof AlignLeft, string][]
                            ).map(([val, Icon, tip]) => (
                              <button
                                key={val}
                                title={tip}
                                onClick={() =>
                                  updateBlockOverride(selectedBlock.key, {
                                    align: selOverride?.align === val ? null : val,
                                  })
                                }
                                className={`rounded p-1 ${
                                  selOverride?.align === val
                                    ? "bg-[#1f5d4b] text-white"
                                    : "text-[#456056] hover:bg-[#edf3ee]"
                                }`}
                              >
                                <Icon className="h-3.5 w-3.5" />
                              </button>
                            ))}
                          </div>

                          {/* Inline Formatting */}
                          <div className="inline-flex rounded border border-[#c6d4cb] bg-white p-0.5">
                            <button
                              title="加粗选中文字"
                              onClick={() => wrapSelection("**", "**")}
                              className="rounded p-1 text-[#456056] hover:bg-[#edf3ee]"
                            >
                              <Bold className="h-3.5 w-3.5" />
                            </button>
                            <button
                              title="斜体选中文字"
                              onClick={() => wrapSelection("*", "*")}
                              className="rounded p-1 text-[#456056] hover:bg-[#edf3ee]"
                            >
                              <Italic className="h-3.5 w-3.5" />
                            </button>
                            <button
                              title="插入注号上标"
                              onClick={() => wrapSelection("$^{", "}$")}
                              className="rounded p-1 text-[#456056] hover:bg-[#edf3ee]"
                            >
                              <Superscript className="h-3.5 w-3.5" />
                            </button>
                          </div>

                          {/* Block typography toggles */}
                          <button
                            title="取消首行缩进（适合扉页、外文引文、署名）"
                            onClick={() =>
                              updateBlockOverride(selectedBlock.key, {
                                no_indent: !selOverride?.no_indent,
                              })
                            }
                            className={`inline-flex items-center gap-0.5 rounded border px-1.5 py-0.5 text-[11px] ${
                              selOverride?.no_indent
                                ? "border-[#1f5d4b] bg-[#e3f2eb] text-[#173c30]"
                                : "border-[#c6d4cb] bg-white text-[#456056]"
                            }`}
                          >
                            <IndentDecrease className="h-3 w-3" />
                            无缩进
                          </button>
                          <button
                            title="在此段前插入 EPUB 分页符"
                            onClick={() =>
                              updateBlockOverride(selectedBlock.key, {
                                page_break_before: !selOverride?.page_break_before,
                              })
                            }
                            className={`rounded border px-1.5 py-0.5 text-[11px] ${
                              selOverride?.page_break_before
                                ? "border-[#1f5d4b] bg-[#e3f2eb] text-[#173c30]"
                                : "border-[#c6d4cb] bg-white text-[#456056]"
                            }`}
                          >
                            段前分页
                          </button>
                          <button
                            title="在此段前拆分为新章节"
                            onClick={() =>
                              updateBlockOverride(selectedBlock.key, {
                                split_chapter_before: !selOverride?.split_chapter_before,
                              })
                            }
                            className={`inline-flex items-center gap-0.5 rounded border px-1.5 py-0.5 text-[11px] ${
                              selOverride?.split_chapter_before
                                ? "border-[#1f5d4b] bg-[#e3f2eb] text-[#173c30]"
                                : "border-[#c6d4cb] bg-white text-[#456056]"
                            }`}
                          >
                            <Scissors className="h-3 w-3" />
                            拆新章
                          </button>

                          {/* Structural actions */}
                          <button
                            title="在光标位置将本段拆分为两段 (⌘/Ctrl + Enter)"
                            onClick={() => void splitAtCursor(selectedBlock)}
                            className="inline-flex items-center gap-0.5 rounded border border-[#c6d4cb] bg-white px-1.5 py-0.5 text-[11px] text-[#173c30] hover:bg-[#edf3ee]"
                          >
                            <SplitSquareVertical className="h-3 w-3" />
                            光标拆段
                          </button>
                          <button
                            title="与本页下一段落合并"
                            onClick={() => void mergeWithNext(selectedBlock)}
                            className="inline-flex items-center gap-0.5 rounded border border-[#c6d4cb] bg-white px-1.5 py-0.5 text-[11px] text-[#173c30] hover:bg-[#edf3ee]"
                          >
                            <Merge className="h-3 w-3" />
                            并下段
                          </button>
                          <button
                            title="在下方插入新段落"
                            onClick={() => void insertAfter(selectedBlock)}
                            className="inline-flex items-center gap-0.5 rounded border border-[#c6d4cb] bg-white px-1.5 py-0.5 text-[11px] text-[#173c30] hover:bg-[#edf3ee]"
                          >
                            <Plus className="h-3 w-3" />
                            插新段
                          </button>
                          <button
                            title="删除当前段落块"
                            onClick={() => void deleteSelectedBlock(selectedBlock)}
                            className="rounded border border-[#e3c7be] bg-white p-1 text-[#9e3f27] hover:bg-[#fdf2ef]"
                          >
                            <Trash2 className="h-3 w-3" />
                          </button>

                          {project.source_kind !== "standalone" && (
                            <button
                              onClick={() => void openScanPeek(selectedBlock.page)}
                              className="ml-auto inline-flex items-center gap-1 rounded border border-[#1f5d4b] bg-white px-2 py-0.5 text-[11px] text-[#1f5d4b] hover:bg-[#edf5f1]"
                            >
                              <Eye className="h-3 w-3" />
                              对照原第 {selectedBlock.page} 页
                            </button>
                          )}
                        </>
                      ) : (
                        <span className="text-[#547063]">本章暂无可编辑段落</span>
                      )}
                    </div>
                  </>
                )}
                {/* Multi-Select Batch Formatting Bar */}
                {multiSelected.length >= 2 && (
                  <div className="flex flex-wrap items-center gap-1.5 border-b border-[#b9d6c6] bg-[#e6f3ec] px-3 py-1.5 text-xs">
                    <span className="font-semibold text-[#173c30]">
                      批量排版（已选 {multiSelected.length} 块）
                    </span>
                    <button
                      onClick={() =>
                        void batchUpdateOverrides({ align: "center", no_indent: true })
                      }
                      className="rounded bg-white px-2 py-0.5 text-[#173c30] shadow-2xs hover:bg-[#f2f8f5]"
                    >
                      统一居中
                    </button>
                    <button
                      onClick={() => void batchUpdateOverrides({ align: "left" })}
                      className="rounded bg-white px-2 py-0.5 text-[#173c30] shadow-2xs hover:bg-[#f2f8f5]"
                    >
                      左对齐
                    </button>
                    <button
                      onClick={() => void batchUpdateOverrides({ no_indent: true })}
                      className="rounded bg-white px-2 py-0.5 text-[#173c30] shadow-2xs hover:bg-[#f2f8f5]"
                    >
                      取消缩进
                    </button>
                    <button
                      onClick={() => void batchUpdateOverrides({ role: "quote" })}
                      className="rounded bg-white px-2 py-0.5 text-[#173c30] shadow-2xs hover:bg-[#f2f8f5]"
                    >
                      设为引文
                    </button>
                    <button
                      onClick={() => void batchUpdateOverrides({ role: "note" })}
                      className="rounded bg-white px-2 py-0.5 text-[#173c30] shadow-2xs hover:bg-[#f2f8f5]"
                    >
                      设为注文
                    </button>
                    <button
                      onClick={() => void batchUpdateOverrides({ role: "ignore" })}
                      className="rounded bg-white px-2 py-0.5 text-[#9e3f27] shadow-2xs hover:bg-[#fdf2ef]"
                    >
                      批量隐藏
                    </button>
                    <button
                      onClick={() => void batchMergeSelected()}
                      className="rounded bg-[#1f5d4b] px-2 py-0.5 font-medium text-white hover:bg-[#184b3c]"
                    >
                      合并为一段
                    </button>
                    <button
                      onClick={() => setMultiSelected([])}
                      className="ml-auto text-[#456056] hover:underline"
                    >
                      取消多选
                    </button>
                  </div>
                )}

                <div ref={editor} className="editor-scroll">
                  <article
                    className="flow-sheet"
                    style={{ lineHeight: studio.meta.typography.line_height }}
                  >
                    {currentChapterBlocks.map((b) => {
                      const ov = studio.structure.block_overrides[b.key];
                      const isSelected = selectedBlock?.key === b.key;
                      const isChecked = multiSelected.includes(b.key);
                      const value = blockDrafts[b.key] ?? b.text;
                      const isDirty = dirtyKeys[b.key];

                      const role = ov?.role && ov.role !== "auto" ? ov.role : b.kind;
                      return (
                        <div
                          key={b.key}
                          className="flow-paragraph"
                          data-checked={isChecked}
                          data-current={isSelected}
                          data-role={role}
                        >
                          <div className="margin-marker">
                            <input
                              type="checkbox"
                              aria-label={"选择段落 " + b.key}
                              checked={isChecked}
                              onChange={() => {}}
                              onClick={(e) => toggleBlockCheck(b.key, e.shiftKey)}
                              title="勾选多个段落，按住 Shift 连选"
                            />
                            {project.source_kind !== "standalone" && (
                              <button
                                title={"到原第 " + b.page + " 页校对"}
                                onClick={() => onJumpToProofread(b.page, value)}
                              >
                                {b.page}
                              </button>
                            )}
                          </div>
                          <textarea
                            rows={1}
                            aria-label={"编辑段落 " + b.key}
                            ref={(el) => {
                              blockRefs.current[b.key] = el;
                            }}
                            style={{
                              textAlign: ov?.align || undefined,
                              textIndent:
                                ov?.no_indent || role !== "paragraph"
                                  ? "0"
                                  : studio.meta.typography.indent_em + "em",
                            }}
                            value={value}
                            onFocus={() => setSelectedKey(b.key)}
                            onChange={(e) => handleBlockEdit(b, e.target.value)}
                            onKeyDown={(e) => {
                              if (
                                !e.nativeEvent.isComposing &&
                                (e.metaKey || e.ctrlKey) &&
                                e.key === "Enter"
                              ) {
                                e.preventDefault();
                                void splitAtCursor(b);
                              }
                            }}
                            onBlur={() => {
                              if (isDirty && (saveTimers.current[b.key] || !savingBlock))
                                void flushBlockText(b, value);
                            }}
                          />
                        </div>
                      );
                    })}
                  </article>
                </div>
                {selectedBlock && (
                  <footer className="edit-footer">
                    <button onClick={() => expand(!advanced)}>
                      {ROLE_OPTIONS.find(
                        (o) => o.value === (selOverride?.role || selectedBlock.kind),
                      )?.label || "段落"}{" "}
                      · 第 {selectedBlock.block_index + 1} 段
                    </button>
                    <div className="grow" />
                    {project.source_kind !== "standalone" && (
                      <>
                        <button onClick={() => void openScanPeek(selectedBlock.page)}>
                          查看原图
                        </button>
                        <button
                          onClick={() =>
                            onJumpToProofread(
                              selectedBlock.page,
                              blockDrafts[selectedBlock.key] ?? selectedBlock.text,
                            )
                          }
                        >
                          去第 {selectedBlock.page} 页校对 →
                        </button>
                      </>
                    )}
                  </footer>
                )}
              </section>
            )}
            {workspace !== "write" && (
              <section className="reader-pane">
                {!preview ? (
                  <div className="m-auto text-sm text-[#64786f]">正在排版…</div>
                ) : showXhtmlSource ? (
                  <pre className="flex-1 overflow-auto bg-[#1b2421] p-3 font-mono text-[11px] leading-5 text-[#d5e4dc]">
                    {preview?.body_html ?? ""}
                  </pre>
                ) : (
                  <div className="reader-frame">
                    <div className="h-full overflow-hidden">
                      <iframe
                        ref={previewIframeRef}
                        onLoad={() => {
                          const anchor = pendingAnchor.current;
                          if(anchor && anchor.index===preview?.chapter_index){
                            pendingAnchor.current=null;
                            previewIframeRef.current?.contentWindow?.postMessage({type:"ts-anchor",hash:anchor.hash},"*");
                            return;
                          }
                          if (selectedKey && selectedKey !== currentChapterBlocks[0]?.key)
                            previewIframeRef.current?.contentWindow?.postMessage(
                              { type: "ts-focus-block", blockKey: selectedKey },
                              "*",
                            );
                        }}
                        title={tr("EPUB 阅读器预览","EPUB preview")}
                        sandbox="allow-scripts"
                        srcDoc={previewDoc}
                        className="h-full w-full border-0"
                      />
                    </div>
                  </div>
                )}
              </section>
            )}
          </div>
        </div>
      </div>
      {/* Original Scan Peek Overlay (compare scan while editing inside EPUB Studio) */}
      {peekScanPage !== null && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/45 p-6">
          <div className="flex max-h-[90vh] w-full max-w-3xl flex-col overflow-hidden rounded-xl bg-white shadow-2xl">
            <div className="flex items-center justify-between border-b border-[#d5dfd8] bg-[#fafbf8] px-4 py-2.5 text-sm">
              <span className="font-semibold text-[#173c30]">
                原稿扫描对照 · 原第 {peekScanPage} 页
              </span>
              <button
                onClick={() => setPeekScanPage(null)}
                className="rounded p-1 text-[#547063] hover:bg-[#e8efe9]"
              >
                <X className="h-4 w-4" />
              </button>
            </div>
            <div className="flex-1 overflow-auto bg-[#e6ece6] p-4">
              {peekScanUrl ? (
                <img
                  src={peekScanUrl}
                  alt={`原第 ${peekScanPage} 页`}
                  className="mx-auto max-w-full rounded shadow"
                />
              ) : (
                <div className="py-16 text-center text-sm text-[#547063]">正在渲染扫描原页…</div>
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
