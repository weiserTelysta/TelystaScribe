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
  Check,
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
  Sparkles,
  SplitSquareVertical,
  Superscript,
  Trash2,
  Undo2,
  X,
} from "lucide-react";
import { api } from "../lib/api";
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
  StructureSuggestion,
  TextAlign,
} from "../lib/types";

interface Props {
  project: ProjectDetail;
  onJumpToProofread: (page: number) => void;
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
  onJumpToProofread,
  onNotify,
  onProjectUpdated,
}: Props) {
  const [studio, setStudio] = useState<BookStudioState | null>(null);
  const [preview, setPreview] = useState<CompiledPreview | null>(null);
  const [chapterIdx, setChapterIdx] = useState(0);
  const [leftTab, setLeftTab] = useState<"toc" | "meta" | "css" | "preflight">("toc");
  const [previewVertical, setPreviewVertical] = useState(project.view.vertical);
  const [readerTheme, setReaderTheme] = useState<"paper" | "sepia" | "dark">("paper");
  const [readerFontScale, setReaderFontScale] = useState(100);
  const [showXhtmlSource, setShowXhtmlSource] = useState(false);

  const [selectedKey, setSelectedKey] = useState<string | null>(null);
  const [multiSelected, setMultiSelected] = useState<string[]>([]);
  const [undoStack, setUndoStack] = useState<StructureConfig[]>([]);
  const [preflight, setPreflight] = useState<PreflightReport | null>(null);
  const [preflightBusy, setPreflightBusy] = useState(false);
  const [blockDrafts, setBlockDrafts] = useState<Record<string, string>>({});
  const [dirtyKeys, setDirtyKeys] = useState<Record<string, boolean>>({});
  const [savingBlock, setSavingBlock] = useState(false);

  // Quick scan peek modal inside EPUB Studio
  const [peekScanPage, setPeekScanPage] = useState<number | null>(null);
  const [peekScanUrl, setPeekScanUrl] = useState<string | null>(null);

  const [lastPublish, setLastPublish] = useState<PublishOutput | null>(null);
  const [lastEpubPath, setLastEpubPath] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [aiStructBusy, setAiStructBusy] = useState(false);
  const [aiStructSuggestions, setAiStructSuggestions] = useState<StructureSuggestion[]>([]);

  const saveTimers = useRef<Record<string, number>>({});
  const blockRefs = useRef<Record<string, HTMLTextAreaElement | null>>({});
  const previewIframeRef = useRef<HTMLIFrameElement | null>(null);

  const loadStudio = useCallback(
    async (targetChapter?: number) => {
      try {
        const s = await api.getBookStudioState(project.root);
        setStudio(s);
        const idx = Math.min(
          targetChapter ?? chapterIdx,
          Math.max(0, s.toc.length - 1)
        );
        setChapterIdx(idx);
        const p = await api.compileChapterPreview(project.root, idx);
        setPreview(p);
      } catch (e) {
        onNotify(String(e), true);
      }
    },
    [project.root, chapterIdx, onNotify]
  );

  useEffect(() => {
    setBlockDrafts({});
    setDirtyKeys({});
    void loadStudio(0);
  }, [project.root]);

  useEffect(() => {
    if (!studio) return;
    api
      .compileChapterPreview(project.root, chapterIdx)
      .then(setPreview)
      .catch((e) => onNotify(String(e), true));
  }, [chapterIdx, project.root]);

  // Receive click-to-edit events from the right EPUB reader preview
  useEffect(() => {
    const onMessage = (ev: MessageEvent) => {
      if (ev.data && ev.data.type === "ts-block-click") {
        const key = String(ev.data.blockKey);
        setSelectedKey(key);
        const el = blockRefs.current[key];
        if (el) {
          el.scrollIntoView({ behavior: "smooth", block: "center" });
          el.focus();
        }
      }
    };
    window.addEventListener("message", onMessage);
    return () => window.removeEventListener("message", onMessage);
  }, []);

  const currentChapterBlocks: BlockSummary[] = useMemo(() => {
    if (!studio) return [];
    const tocList = preview?.toc ?? studio.toc;
    const chap = tocList[chapterIdx];
    if (!chap) return studio.blocks.slice(0, 80);
    // Slice blocks belonging to this chapter using cumulative block counts
    let offset = 0;
    for (let i = 0; i < chapterIdx; i++) {
      offset += tocList[i]?.block_count ?? 0;
    }
    return studio.blocks.slice(offset, offset + chap.block_count);
  }, [studio, preview, chapterIdx]);

  const selectedBlock = useMemo(
    () =>
      currentChapterBlocks.find((b) => b.key === selectedKey) ??
      currentChapterBlocks[0] ??
      null,
    [currentChapterBlocks, selectedKey]
  );

  useEffect(() => {
    if (
      currentChapterBlocks.length > 0 &&
      (!selectedKey || !currentChapterBlocks.some((b) => b.key === selectedKey))
    ) {
      setSelectedKey(currentChapterBlocks[0].key);
    }
    setMultiSelected([]);
  }, [currentChapterBlocks, selectedKey]);

  // 2-way sync: selecting a block in Center Editor highlights & scrolls it in Right Reader Preview
  useEffect(() => {
    if (selectedKey && previewIframeRef.current?.contentWindow) {
      previewIframeRef.current.contentWindow.postMessage(
        { type: "ts-focus-block", blockKey: selectedKey },
        "*"
      );
    }
  }, [selectedKey]);

  const flushBlockText = async (block: BlockSummary, textValue: string) => {
    if (saveTimers.current[block.key]) {
      window.clearTimeout(saveTimers.current[block.key]);
      delete saveTimers.current[block.key];
    }
    setSavingBlock(true);
    try {
      await api.updateBlockText(project.root, block.page, block.block_index, textValue);
      setDirtyKeys((prev) => ({ ...prev, [block.key]: false }));
      const p = await api.compileChapterPreview(project.root, chapterIdx);
      setPreview(p);
    } catch (e) {
      onNotify(`保存段落失败：${e}`, true);
    } finally {
      setSavingBlock(false);
    }
  };

  const handleBlockEdit = (block: BlockSummary, value: string) => {
    setBlockDrafts((prev) => ({ ...prev, [block.key]: value }));
    setDirtyKeys((prev) => ({ ...prev, [block.key]: true }));
    if (saveTimers.current[block.key]) {
      window.clearTimeout(saveTimers.current[block.key]);
    }
    saveTimers.current[block.key] = window.setTimeout(() => {
      void flushBlockText(block, value);
    }, 500);
  };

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
    setStudio({ ...studio, meta: next });
    try {
      await api.saveBookMeta(project.root, next);
      onProjectUpdated();
      await loadStudio(chapterIdx);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const saveStructure = async (next: StructureConfig, recordUndo = true) => {
    if (!studio) return;
    if (recordUndo) {
      setUndoStack((prev) => [...prev.slice(-19), studio.structure]);
    }
    setStudio({ ...studio, structure: next });
    try {
      await api.saveStructureConfig(project.root, next);
      await loadStudio(chapterIdx);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const undoStructure = async () => {
    if (undoStack.length === 0) return;
    const prev = undoStack[undoStack.length - 1];
    setUndoStack((stack) => stack.slice(0, -1));
    await saveStructure(prev, false);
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
        "\n"
      );
      setBlockDrafts({});
      setDirtyKeys({});
      setMultiSelected([]);
      await loadStudio(chapterIdx);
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

  const runPreflight = async () => {
    setPreflightBusy(true);
    setLeftTab("preflight");
    try {
      const report = await api.runEpubPreflight(project.root);
      setPreflight(report);
      onNotify(
        report.issues.length === 0
          ? "EPUB 出版体检通过，未发现问题。"
          : `EPUB 体检完成：共 ${report.issues.length} 条检查项。`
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
      prev.includes(key) ? prev.filter((k) => k !== key) : [...prev, key]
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
        await flushBlockText(block, blockDrafts[block.key] ?? block.text);
      }
      await api.mergeBlockWithNext(project.root, block.page, block.block_index, "");
      setBlockDrafts({});
      setDirtyKeys({});
      await loadStudio(chapterIdx);
      onNotify("已与下一段合并。");
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const insertAfter = async (block: BlockSummary) => {
    try {
      if (dirtyKeys[block.key]) {
        await flushBlockText(block, blockDrafts[block.key] ?? block.text);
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
        studio.meta.writing_mode
      );
      setLastPublish(out);
      onNotify(
        `已完成校验并发布至 ${out.directory}（${out.review_pages.length} 页建议复核）。`
      );
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(false);
    }
  };

  const exportSingle = async (format: "epub" | "markdown") => {
    if (!studio) return;
    try {
      const ext = format === "epub" ? "epub" : "zip";
      const label =
        format === "markdown" ? "分章 Markdown" : previewVertical ? "竖排" : "横排";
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

  const runAiStructure = async () => {
    setAiStructBusy(true);
    try {
      const list = await api.aiSuggestStructure(project.root);
      setAiStructSuggestions(list);
      if (list.length === 0) {
        onNotify("AI 结构分析完成，未发现需要调整的标题或块语义。");
      } else {
        onNotify(`AI 生成 ${list.length} 条排版结构建议，可在左侧目录面板审阅采纳。`);
        setLeftTab("toc");
      }
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setAiStructBusy(false);
    }
  };

  const applyStructureSuggestion = async (s: StructureSuggestion, idx: number) => {
    await updateBlockOverride(s.block_key, {
      role: s.role,
      split_chapter_before: s.split_chapter_before,
    });
    setAiStructSuggestions((prev) => prev.filter((_, i) => i !== idx));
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
    const bg =
      readerTheme === "dark" ? "#1c2020" : readerTheme === "sepia" ? "#f7f1e3" : "#ffffff";
    const fg =
      readerTheme === "dark" ? "#d8dfdc" : readerTheme === "sepia" ? "#33291e" : "#1b2421";
    return `<!DOCTYPE html>
<html lang="zh" class="${modeClass}">
<head>
<meta charset="utf-8" />
<style>
${preview.css}
html { background: ${bg}; color: ${fg}; font-size: ${readerFontScale}%; }
body { background: ${bg}; color: ${fg}; margin: 22px 28px; }
.ts-block { transition: outline 0.12s ease, background 0.12s ease; cursor: pointer; border-radius: 3px; }
.ts-block:hover { outline: 1px dashed #2a7560; background: rgba(42,117,96,0.08); }
.ts-block.ts-selected { outline: 2px solid #1f5d4b; background: rgba(31,93,75,0.12); }
html.vertical body { height: calc(100vh - 48px); box-sizing: border-box; }
</style>
</head>
<body>
<main>${preview.body_html}</main>
<script>
document.addEventListener("click", function(e) {
  var el = e.target.closest ? e.target.closest(".ts-block") : null;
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
  var target = document.querySelector('.ts-block[data-block-key="' + ev.data.blockKey + '"]');
  if (!target) return;
  document.querySelectorAll(".ts-selected").forEach(function(n){ n.classList.remove("ts-selected"); });
  target.classList.add("ts-selected");
  target.scrollIntoView({ behavior: "smooth", block: "center" });
});
</script>
</body>
</html>`;
  }, [preview, previewVertical, readerTheme, readerFontScale]);

  if (!studio) {
    return (
      <div className="flex h-full items-center justify-center text-sm text-[#547063]">
        正在加载 EPUB 排版工作台…
      </div>
    );
  }

  const selOverride = selectedBlock
    ? studio.structure.block_overrides[selectedBlock.key]
    : undefined;

  return (
    <div className="flex h-full flex-col overflow-hidden bg-[#f4f6f2]">
      {/* Top Studio Header Toolbar (wraps cleanly, zero clipping) */}
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[#d5dfd8] bg-[#fafbf8] px-3 py-2 text-xs">
        <div className="flex flex-wrap items-center gap-2">
          <span className="font-semibold text-[#173c30]">EPUB 3 专业排版编辑器</span>
          <span className="rounded bg-[#e6f1ec] px-2 py-0.5 text-[#1f5d4b]">
            {preview?.toc.length ?? 0} 章
          </span>
          <button
            disabled={aiStructBusy}
            onClick={runAiStructure}
            className="inline-flex items-center gap-1 rounded border border-[#1f5d4b] bg-white px-2 py-1 text-[#1f5d4b] hover:bg-[#edf5f1] disabled:opacity-40"
          >
            <Sparkles className="h-3.5 w-3.5" />
            {aiStructBusy ? "AI 分析中…" : "AI 结构建议"}
          </button>
          <button
            disabled={preflightBusy}
            onClick={runPreflight}
            className="inline-flex items-center gap-1 rounded border border-[#c6d4cb] bg-white px-2 py-1 text-[#173c30] hover:bg-[#edf3ee]"
          >
            <ShieldCheck className="h-3.5 w-3.5 text-[#1f5d4b]" />
            {preflightBusy ? "体检中…" : "出版体检"}
          </button>
          {undoStack.length > 0 && (
            <button
              onClick={undoStructure}
              className="inline-flex items-center gap-1 rounded border border-[#c6d4cb] bg-white px-2 py-1 text-[#456056] hover:bg-[#edf3ee]"
              title="撤销上一步排版结构修改"
            >
              <Undo2 className="h-3.5 w-3.5" />
              撤销 ({undoStack.length})
            </button>
          )}
          <span className="text-[#547063]">
            {savingBlock ? "正在保存并刷新预览…" : "所见即所得 · 修改自动落盘"}
          </span>
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          <div className="inline-flex rounded border border-[#c6d4cb] bg-white p-0.5">
            <button
              onClick={() => setPreviewVertical(false)}
              className={`rounded px-2 py-0.5 ${
                !previewVertical ? "bg-[#1f5d4b] text-white" : "text-[#456056]"
              }`}
            >
              横排
            </button>
            <button
              onClick={() => setPreviewVertical(true)}
              className={`rounded px-2 py-0.5 ${
                previewVertical ? "bg-[#1f5d4b] text-white" : "text-[#456056]"
              }`}
            >
              竖排
            </button>
          </div>

          <button
            disabled={busy}
            onClick={() => exportSingle("markdown")}
            className="rounded border border-[#c6d4cb] bg-white px-2 py-1 text-[#173c30] hover:bg-[#edf3ee]"
          >
            Markdown
          </button>
          <button
            disabled={busy}
            onClick={() => exportSingle("epub")}
            className="inline-flex items-center gap-1 rounded border border-[#c6d4cb] bg-white px-2 py-1 text-[#173c30] hover:bg-[#edf3ee]"
          >
            <Download className="h-3.5 w-3.5" />
            另存 EPUB
          </button>
          <button
            disabled={busy}
            onClick={publishPackage}
            className="inline-flex items-center gap-1 rounded bg-[#1f5d4b] px-2.5 py-1 font-medium text-white hover:bg-[#184b3c] disabled:opacity-40"
          >
            <BookOpen className="h-3.5 w-3.5" />
            {busy ? "校验发布中…" : "校验发布"}
          </button>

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
              成品目录
            </button>
          )}
        </div>
      </div>

      {/* 3-Pane Professional EPUB Editor Workspace */}
      <div className="flex flex-1 overflow-hidden">
        {/* PANE 1 (Left, 240px): TOC + Metadata/Style + CSS */}
        <aside className="flex w-60 shrink-0 flex-col border-r border-[#d5dfd8] bg-[#fafbf8]">
          <div className="grid grid-cols-4 border-b border-[#d5dfd8] bg-[#f2f6f1] text-[11px]">
            {[
              { id: "toc", label: "目录", icon: ListTree },
              { id: "meta", label: "书目", icon: Sliders },
              { id: "css", label: "CSS", icon: Code2 },
              { id: "preflight", label: "体检", icon: ShieldCheck },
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
                {aiStructSuggestions.length > 0 && (
                  <div className="rounded-md border border-[#b9d6c6] bg-[#eef7f2] p-2">
                    <div className="mb-1 flex items-center justify-between text-[11px] font-semibold text-[#173c30]">
                      <span>AI 建议 ({aiStructSuggestions.length})</span>
                      <button
                        onClick={() => setAiStructSuggestions([])}
                        className="font-normal text-[#547063]"
                      >
                        清空
                      </button>
                    </div>
                    <div className="space-y-1">
                      {aiStructSuggestions.map((s, idx) => (
                        <div
                          key={`${s.block_key}-${idx}`}
                          className="rounded bg-white p-1.5 text-[11px]"
                        >
                          <div className="font-medium text-[#173c30]">
                            {s.block_key} → {s.role}
                          </div>
                          <div className="text-[#547063]">{s.reason}</div>
                          <button
                            onClick={() => applyStructureSuggestion(s, idx)}
                            className="mt-1 inline-flex items-center gap-0.5 rounded bg-[#1f5d4b] px-1.5 py-0.5 text-[10px] text-white"
                          >
                            <Check className="h-2.5 w-2.5" />
                            采纳
                          </button>
                        </div>
                      ))}
                    </div>
                  </div>
                )}

                {project.source_kind === "standalone" && (
                  <button
                    onClick={addStandaloneChapter}
                    className="flex w-full items-center justify-center gap-1 rounded bg-[#1f5d4b] py-1.5 text-xs font-medium text-white hover:bg-[#184b3c]"
                  >
                    <Plus className="h-3.5 w-3.5" />
                    新增章节
                  </button>
                )}

                <div className="space-y-1">
                  {(preview?.toc ?? studio.toc).map((ch) => (
                    <div
                      key={ch.id}
                      onClick={() => setChapterIdx(ch.index)}
                      style={{ paddingLeft: `${6 + (ch.level - 1) * 10}px` }}
                      className={`flex cursor-pointer items-center justify-between rounded border px-2 py-1.5 ${
                        ch.index === chapterIdx
                          ? "border-[#246f5a] bg-[#e9f3ee] text-[#173c30]"
                          : "border-transparent bg-white hover:border-[#d5dfd8]"
                      }`}
                    >
                      <div className="min-w-0 flex-1">
                        <div className="truncate text-xs font-medium">
                          <span className="mr-1 text-[10px] text-[#547063]">
                            H{ch.level}
                          </span>
                          {ch.title}
                        </div>
                        <div className="text-[10px] text-[#547063]">
                          {ch.start_page !== null && project.source_kind !== "standalone"
                            ? `P${ch.start_page}–P${ch.end_page} · ${ch.block_count} 块`
                            : `${ch.block_count} 块`}
                        </div>
                      </div>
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
                                    (_, i) => i !== ch.index
                                  )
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
                  ))}
                </div>
              </div>
            )}

            {leftTab === "meta" && (
              <div className="space-y-3">
                <div className="flex items-center gap-2 rounded border border-[#dce6df] bg-white p-2">
                  {studio.cover_data_url ? (
                    <img
                      src={studio.cover_data_url}
                      alt="封面"
                      className="h-16 w-12 rounded border object-cover"
                    />
                  ) : (
                    <div className="flex h-16 w-12 items-center justify-center rounded border border-dashed border-[#bfd0c5] text-[#8ba498]">
                      <ImageIcon className="h-4 w-4" />
                    </div>
                  )}
                  <div className="flex-1">
                    <div className="font-medium text-[#173c30]">封面图</div>
                    <button
                      onClick={pickCover}
                      className="mt-1 rounded border border-[#c6d4cb] px-2 py-0.5 text-[11px] hover:bg-[#edf3ee]"
                    >
                      更换封面
                    </button>
                  </div>
                </div>

                {(
                  [
                    ["title", "书名"],
                    ["author", "作者"],
                    ["translator", "译者"],
                    ["publisher", "出版社"],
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

                <label className="block">
                  <span className="text-[11px] text-[#547063]">排版模板</span>
                  <select
                    value={studio.meta.profile}
                    onChange={(e) =>
                      void saveMeta({
                        ...studio.meta,
                        profile: e.target.value as BookProfile,
                      })
                    }
                    className="mt-0.5 w-full rounded border border-[#c6d4cb] bg-white px-2 py-1 text-xs"
                  >
                    <option value="historical">历史文献</option>
                    <option value="classical_poetry">古籍诗集</option>
                    <option value="modern_prose">现代通识</option>
                  </select>
                </label>

                <label className="block">
                  <span className="text-[11px] text-[#547063]">发布排向</span>
                  <select
                    value={studio.meta.writing_mode}
                    onChange={(e) =>
                      void saveMeta({
                        ...studio.meta,
                        writing_mode: e.target.value as Direction,
                      })
                    }
                    className="mt-0.5 w-full rounded border border-[#c6d4cb] bg-white px-2 py-1 text-xs"
                  >
                    <option value="Horizontal">横排</option>
                    <option value="Vertical">竖排</option>
                    <option value="Both">横排 + 竖排</option>
                  </select>
                </label>

                <label className="block">
                  <span className="text-[11px] text-[#547063]">字体族</span>
                  <select
                    value={studio.meta.typography.font_preset}
                    onChange={(e) =>
                      void saveMeta({
                        ...studio.meta,
                        typography: {
                          ...studio.meta.typography,
                          font_preset: e.target.value,
                        },
                      })
                    }
                    className="mt-0.5 w-full rounded border border-[#c6d4cb] bg-white px-2 py-1 text-xs"
                  >
                    <option value="songti">宋体 / 明体</option>
                    <option value="kaiti">楷体</option>
                    <option value="fangsong">仿宋</option>
                    <option value="heiti">黑体</option>
                  </select>
                </label>

                <label className="block">
                  <span className="text-[11px] text-[#547063]">
                    行高：{studio.meta.typography.line_height.toFixed(2)}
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
                    首行缩进：{studio.meta.typography.indent_em.toFixed(1)} em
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
              </div>
            )}

            {leftTab === "css" && (
              <div className="flex h-full flex-col gap-2">
                <textarea
                  value={studio.theme_css}
                  onChange={(e) =>
                    setStudio({ ...studio, theme_css: e.target.value })
                  }
                  placeholder={`/* 自定义 EPUB 样式 (theme.css) */\nh1 { letter-spacing: 0.1em; }`}
                  className="flex-1 rounded border border-[#c6d4cb] bg-white p-2 font-mono text-[11px] leading-5"
                />
                <button
                  onClick={saveCss}
                  className="rounded bg-[#1f5d4b] py-1.5 font-medium text-white hover:bg-[#184b3c]"
                >
                  保存 CSS 并刷新
                </button>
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
                  {preflightBusy ? "正在体检…" : "重新运行 EPUB 体检"}
                </button>
                {!preflight ? (
                  <p className="py-4 text-center text-[11px] text-[#547063]">
                    点击上方按钮检查封面、书目、空章、断图、编码及超长未分章问题。
                  </p>
                ) : preflight.issues.length === 0 ? (
                  <div className="rounded-md border border-[#b9d6c6] bg-[#eaf6ef] p-3 text-center text-[#185945]">
                    全部检查项通过（{preflight.chapters} 章 · {preflight.pages} 页）
                  </div>
                ) : (
                  <div className="space-y-1.5">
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

        {/* PANE 2 (Center, flex-1): REAL EDITABLE WYSIWYG BLOCK & FORMATTING EDITOR */}
        <section className="flex flex-1 flex-col overflow-hidden border-r border-[#d5dfd8] bg-[#f7f9f6]">
          {/* Rich Visual Formatting & Structure Bar for the Selected Block */}
          <div className="flex flex-wrap items-center gap-1.5 border-b border-[#d5dfd8] bg-[#f2f6f1] px-3 py-1.5 text-xs">
            {selectedBlock ? (
              <>
                <span className="rounded bg-[#e2ece5] px-1.5 py-0.5 font-mono text-[11px] text-[#173c30]">
                  P{selectedBlock.page} #{selectedBlock.block_index + 1}
                </span>

                {/* Block Type */}
                <select
                  value={selOverride?.role ?? "auto"}
                  onChange={(e) =>
                    updateBlockOverride(selectedBlock.key, {
                      role: e.target.value as BlockRoleOverride,
                    })
                  }
                  className="rounded border border-[#c6d4cb] bg-white px-1.5 py-0.5 text-xs"
                  title="段落语义角色"
                >
                  {ROLE_OPTIONS.map((opt) => (
                    <option key={opt.value} value={opt.value}>
                      {opt.label}
                    </option>
                  ))}
                </select>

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

          {/* Multi-Select Batch Formatting Bar */}
          {multiSelected.length >= 2 && (
            <div className="flex flex-wrap items-center gap-1.5 border-b border-[#b9d6c6] bg-[#e6f3ec] px-3 py-1.5 text-xs">
              <span className="font-semibold text-[#173c30]">
                批量排版（已选 {multiSelected.length} 块）
              </span>
              <button
                onClick={() => void batchUpdateOverrides({ align: "center", no_indent: true })}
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

          {/* Directly Editable Chapter Blocks Canvas */}
          <div className="flex-1 space-y-2 overflow-y-auto p-3">
            {currentChapterBlocks.map((b) => {
              const ov = studio.structure.block_overrides[b.key];
              const isSelected = selectedBlock?.key === b.key;
              const isChecked = multiSelected.includes(b.key);
              const value = blockDrafts[b.key] ?? b.text;
              const isDirty = dirtyKeys[b.key];
              const rows = Math.max(
                1,
                Math.min(10, Math.ceil(value.length / 42) + (value.match(/\n/g)?.length ?? 0))
              );

              return (
                <div
                  key={b.key}
                  onClick={() => setSelectedKey(b.key)}
                  className={`rounded-lg border transition ${
                    isChecked
                      ? "border-[#246f5a] bg-[#f2f9f5]"
                      : isSelected
                        ? "border-[#1f5d4b] bg-white shadow-xs ring-1 ring-[#1f5d4b]/20"
                        : "border-[#dce6df] bg-white/85 hover:border-[#b9cbc0]"
                  }`}
                >
                  <div className="flex items-center justify-between border-b border-[#edf2ee] px-2.5 py-1 text-[10px] text-[#547063]">
                    <div className="flex items-center gap-1.5">
                      <input
                        type="checkbox"
                        checked={isChecked}
                        onClick={(e) => {
                          e.stopPropagation();
                          toggleBlockCheck(b.key, e.shiftKey);
                        }}
                        onChange={() => {}}
                        title="勾选以批量排版（按住 Shift 可连选）"
                        className="h-3 w-3 accent-[#1f5d4b]"
                      />
                      <span className="font-mono font-medium text-[#1f5d4b]">
                        P{b.page}·#{b.block_index + 1}
                      </span>
                      <span className="rounded bg-[#eef4f0] px-1.5 py-0.2 text-[#264d3e]">
                        {ov?.role && ov.role !== "auto" ? ov.role : b.kind}
                      </span>
                      {ov?.align && (
                        <span className="rounded bg-[#e8eef7] px-1 text-[#264b70]">
                          {ov.align === "center"
                            ? "居中"
                            : ov.align === "right"
                              ? "右对齐"
                              : "左对齐"}
                        </span>
                      )}
                      {ov?.no_indent && (
                        <span className="rounded bg-[#f4efe4] px-1 text-[#78531b]">
                          无缩进
                        </span>
                      )}
                      {ov?.page_break_before && (
                        <span className="rounded bg-[#f3e8f7] px-1 text-[#5a2f75]">
                          段前分页
                        </span>
                      )}
                      {isDirty && <span className="text-[#9e4029]">未保存•</span>}
                    </div>
                    {project.source_kind !== "standalone" && (
                      <button
                        onClick={(e) => {
                          e.stopPropagation();
                          onJumpToProofread(b.page);
                        }}
                        className="text-[#547063] hover:text-[#1f5d4b] hover:underline"
                      >
                        去校对页
                      </button>
                    )}
                  </div>
                  <textarea
                    ref={(el) => {
                      blockRefs.current[b.key] = el;
                    }}
                    rows={rows}
                    value={value}
                    onFocus={() => setSelectedKey(b.key)}
                    onChange={(e) => handleBlockEdit(b, e.target.value)}
                    onKeyDown={(e) => {
                      if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
                        e.preventDefault();
                        void splitAtCursor(b);
                      }
                    }}
                    onBlur={() => {
                      if (dirtyKeys[b.key]) {
                        void flushBlockText(b, blockDrafts[b.key] ?? b.text);
                      }
                    }}
                    className={`w-full resize-y bg-transparent px-3 py-2 font-sans text-sm leading-6 text-[#152f27] outline-none ${
                      ov?.align === "center"
                        ? "text-center"
                        : ov?.align === "right"
                          ? "text-right"
                          : "text-left"
                    } ${
                      b.kind.startsWith("heading") || ov?.role?.startsWith("heading")
                        ? "font-semibold"
                        : ""
                    } ${ov?.role === "ignore" ? "opacity-40 line-through" : ""}`}
                  />
                </div>
              );
            })}
          </div>
        </section>

        {/* PANE 3 (Right, 42%): Interactive EPUB E-Reader Preview */}
        <section className="flex w-[42%] shrink-0 flex-col overflow-hidden bg-[#e8eee9]">
          <div className="flex flex-wrap items-center justify-between gap-1.5 border-b border-[#d5dfd8] bg-[#f2f6f1] px-3 py-1.5 text-xs text-[#456056]">
            <span className="truncate font-medium text-[#173c30]">
              阅读器预览 · {preview?.title ?? ""}
            </span>
            <div className="flex items-center gap-1">
              <button
                disabled={chapterIdx <= 0}
                onClick={() => setChapterIdx((i) => Math.max(0, i - 1))}
                className="rounded border border-[#c6d4cb] bg-white px-1.5 py-0.5 hover:bg-[#edf3ee] disabled:opacity-40"
              >
                上章
              </button>
              <button
                disabled={!preview || chapterIdx >= preview.toc.length - 1}
                onClick={() =>
                  setChapterIdx((i) =>
                    Math.min((preview?.toc.length ?? 1) - 1, i + 1)
                  )
                }
                className="rounded border border-[#c6d4cb] bg-white px-1.5 py-0.5 hover:bg-[#edf3ee] disabled:opacity-40"
              >
                下章
              </button>
              <select
                value={readerTheme}
                onChange={(e) =>
                  setReaderTheme(e.target.value as "paper" | "sepia" | "dark")
                }
                className="rounded border border-[#c6d4cb] bg-white px-1 py-0.5"
              >
                <option value="paper">纸白</option>
                <option value="sepia">护眼</option>
                <option value="dark">深色</option>
              </select>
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
          </div>

          {showXhtmlSource ? (
            <pre className="flex-1 overflow-auto bg-[#1b2421] p-3 font-mono text-[11px] leading-5 text-[#d5e4dc]">
              {preview?.body_html ?? ""}
            </pre>
          ) : (
            <div className="flex-1 overflow-hidden p-3">
              <div className="flex h-full flex-col overflow-hidden rounded-xl border border-[#c6d4cb] bg-white shadow-md">
                <iframe
                  ref={previewIframeRef}
                  title="EPUB 阅读器预览"
                  sandbox="allow-scripts"
                  srcDoc={previewDoc}
                  className="h-full w-full border-0"
                />
              </div>
            </div>
          )}
        </section>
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
                <div className="py-16 text-center text-sm text-[#547063]">
                  正在渲染扫描原页…
                </div>
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
