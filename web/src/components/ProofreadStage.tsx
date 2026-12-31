import { previewLinks } from "../lib/previewLinks";
import {InlineReview,pageMarks,PageTools,type Mark} from "./InlineReview";
import {binding,preference} from "./EngineSettings";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  AlertTriangle,
  BookOpen,
  CheckCircle2,
  ChevronLeft,
  ChevronRight,
  Columns2,
  Crosshair,
  FileCode2,
  GitCompare,
  Maximize2,
  PanelLeftClose,
  PanelLeftOpen,
  RotateCcw,
  Search,
  Sparkles,
  Wand2,
  X,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import { api } from "../lib/api";
import { useLocale } from "../lib/i18n";
import { IconTipButton } from "./ui/IconTipButton";
import { Select } from "./ui/Select";
import type {
  Boundary,
  CompiledPreview,
  Finding,
  PagePayload,
  ProjectDetail,
  ReviewState,
  SearchMatch,
} from "../lib/types";

interface SpotlightTarget {
  page: number;
  original: string;
  replacement: string;
  reason: string;
  seq: number;
}

interface JumpTarget {
  page: number;
  text?: string;
  seq: number;
}

interface Props {
  project: ProjectDetail;
  active?: boolean;
  jumpTarget?: JumpTarget | null;
  reloadNonce?: number;
  spotlight?: SpotlightTarget | null;
  onClearSpotlight?: () => void;
  onActivePageChange?: (page: number) => void;
  onContentEdited?: () => void;
  onOpenAiDrawer?: () => void;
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
  active = true,
  jumpTarget = null,
  reloadNonce = 0,
  spotlight = null,
  onClearSpotlight,
  onActivePageChange,
  onContentEdited,
  onOpenAiDrawer,
  onReviewStateChange,
  onNotify,
}: Props) {
  const { tr, locale } = useLocale();
  const [scanRetrySeq, setScanRetrySeq] = useState(0);
  const pages = project.pages;
  const [pageIdx, setPageIdx] = useState(() => {
    const target = jumpTarget?.page ?? project.view.page;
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
  const [scanCollapsed, setScanCollapsed] = useState(false);
  const [lightboxOpen, setLightboxOpen] = useState(false);
  const [lightboxZoom, setLightboxZoom] = useState(1.2);
  const lightboxScrollRef = useRef<HTMLDivElement>(null);
  const lightboxPan = useRef<{ active: boolean; x: number; y: number; sl: number; st: number }>({
    active: false,
    x: 0,
    y: 0,
    sl: 0,
    st: 0,
  });
  const [spotlightFlash, setSpotlightFlash] = useState(false);
  const [spotlightLine, setSpotlightLine] = useState<number | null>(null);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const readerIframeRef = useRef<HTMLIFrameElement>(null);
  const scanClickOrigin = useRef<{ x: number; y: number } | null>(null);
  const [pageInput, setPageInput] = useState(String(currentPage));
  const [showOriginalDiff, setShowOriginalDiff] = useState(false);

  // Right pane display mode: raw source / reader preview / split edit+reader
  const [rightMode, setRightMode] = useState<"edit" | "reader" | "both">("edit");
  const [readerVertical, setReaderVertical] = useState(project.view.vertical);
  const [readerTheme, setReaderTheme] = useState<ReaderTheme>(()=>preference("theme","paper") as ReaderTheme);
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

  const scanCacheRef = useRef<Map<string, string>>(new Map());

  const [reviewState, setReviewState] = useState<ReviewState>(project.review_state);
  const [scanning, setScanning] = useState(false);
  const [filterMode, setFilterMode] = useState<"all" | "suspect" | "unreviewed">("all");
  const [hygieneUndo, setHygieneUndo] = useState<string | null>(null);
  const [showHygiene, setShowHygiene] = useState(false);
  const [hygienePos, setHygienePos] = useState<{ top: number; left: number } | null>(null);
  const hygieneWrapRef = useRef<HTMLDivElement>(null);
  const hygieneMenuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!showHygiene) return;
    const onDown = (e: MouseEvent) => {
      const target = e.target as Node;
      if (
        hygieneWrapRef.current?.contains(target) ||
        hygieneMenuRef.current?.contains(target)
      ) {
        return;
      }
      setShowHygiene(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setShowHygiene(false);
    };
    window.addEventListener("mousedown", onDown);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("mousedown", onDown);
      window.removeEventListener("keydown", onKey);
    };
  }, [showHygiene]);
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

  const pendingScrollTextRef = useRef<string | null>(null);
  const prevActiveRef = useRef<boolean>(active);
  const [activeReloadTick, setActiveReloadTick] = useState(0);

  useEffect(() => {
    setReviewState(project.review_state);
  }, [project.review_state]);

  useEffect(() => {
    if (!jumpTarget) return;
    const idx = pages.indexOf(jumpTarget.page);
    if (jumpTarget.text) {
      pendingScrollTextRef.current = jumpTarget.text;
    }
    if (idx >= 0) {
      void flushSave().then(ok=>{if(ok)setPageIdx(idx);});
    }
  }, [jumpTarget, pages]);

  const flushSave = useCallback(async () => {
    if (saveTimerRef.current) {
      window.clearTimeout(saveTimerRef.current);
      saveTimerRef.current = null;
    }
    if (!dirtyRef.current) return true;
    const n=currentPageRef.current;
    const value=latestTextRef.current;
    setSaving(true);
    try {
      await api.savePageText(project.root,n,value);
      if(n===currentPageRef.current&&value===latestTextRef.current){dirtyRef.current=false;setDirty(false);}
      onContentEdited?.();
      return true;
    } catch (e) {
      onNotify(`保存失败：${e}`, true);
      return false;
    } finally {
      setSaving(false);
    }
  }, [project.root, onNotify, onContentEdited]);

  // Flush unsaved edits immediately when switching away from Proofread,
  // and trigger a cancellation-safe reload when returning from EPUB Studio.
  useEffect(() => {
    const wasActive = prevActiveRef.current;
    prevActiveRef.current = active;
    if (wasActive && !active) {
      void flushSave();
    } else if (!wasActive && active && !dirtyRef.current) {
      setActiveReloadTick((n) => n + 1);
    }
  }, [active, flushSave]);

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

  // Load page text data
  useEffect(() => {
    let alive = true;
    setPageInput(String(currentPage));

    api
      .loadPageData(project.root, currentPage)
      .then((data) => {
        if (!alive) return;
        setPayload(data);
        const text = data.text ?? "";
        setDraftText(text);
        setDirty(false);
        void refreshReaderPreview(currentPage, text);
      })
      .catch((e) => {
        if (alive) onNotify(String(e), true);
      });

    return () => {
      alive = false;
    };
  }, [project.root, currentPage, activeReloadTick, onNotify, refreshReaderPreview]);

  // Load PDF scan preview ONLY when ProofreadStage is visible; prefetch next page strictly AFTER active page resolves
  useEffect(() => {
    if (!active || project.source_kind === "standalone") return;
    let alive = true;
    setPreviewError(null);

    const cacheKey = `${project.root}:${currentPage}`;
    const cached = scanCacheRef.current.get(cacheKey);
    const prefetchNext = () => {
      const nextNum = pages[pageIdx + 1];
      if (nextNum === undefined) return;
      const nextKey = `${project.root}:${nextNum}`;
      if (!alive || scanCacheRef.current.has(nextKey)) return;
      api
        .renderPdfPagePng(project.root, nextNum)
        .then((url) => {
          scanCacheRef.current.set(nextKey, url);
        })
        .catch(() => {});
    };

    if (cached) {
      setPreviewUrl(cached);
      const t = window.setTimeout(prefetchNext, 180);
      return () => {
        alive = false;
        window.clearTimeout(t);
      };
    }

    setPreviewUrl(null);
    const renderActive = (allowRetry: boolean) => {
      api
        .renderPdfPagePng(project.root, currentPage)
        .then((url) => {
          scanCacheRef.current.set(cacheKey, url);
          if (scanCacheRef.current.size > 20) {
            const firstKey = scanCacheRef.current.keys().next().value;
            if (firstKey) scanCacheRef.current.delete(firstKey);
          }
          if (!alive) return;
          setPreviewUrl(url);
          prefetchNext();
        })
        .catch((e) => {
          if (!alive) return;
          const msg = String(e);
          if (msg.includes("SUPERSEDED")) {
            if (allowRetry) {
              window.setTimeout(() => {
                if (alive) renderActive(false);
              }, 120);
            }
            return;
          }
          setPreviewError(msg);
        });
    };
    renderActive(true);

    return () => {
      alive = false;
    };
  }, [active, project.root, project.source_kind, currentPage, pageIdx, pages, scanRetrySeq]);

  useEffect(() => {
    if (active) {
      onActivePageChange?.(currentPage);
    }
  }, [active, currentPage, onActivePageChange]);

  // Scroll editor & reader preview to synced snippet when switching back from EPUB Studio
  useEffect(() => {
    if (!active || !pendingScrollTextRef.current || !draftText) return;
    const snippet = pendingScrollTextRef.current.trim().slice(0, 28);
    if (!snippet) {
      pendingScrollTextRef.current = null;
      return;
    }
    const idx = draftText.indexOf(snippet);
    if (idx >= 0) {
      pendingScrollTextRef.current = null;
      const lineNo = draftText.slice(0, idx).split("\n").length;
      setSpotlightLine(lineNo);
      const ta = textareaRef.current;
      if (ta) {
        ta.scrollTo({
          top: Math.max(0, (lineNo - 4) * 28),
          behavior: "smooth",
        });
      }
      const win = readerIframeRef.current?.contentWindow;
      if (win) {
        win.postMessage({ type: "ts-spotlight", text: snippet }, "*");
      }
    }
  }, [active, draftText, currentPage]);

  // Reload current page text when AI Assistant applies edits externally
  useEffect(() => {
    if (reloadNonce === 0) return;
    api
      .loadPageData(project.root, currentPage)
      .then((data) => {
        setPayload(data);
        const val = data.text ?? "";
        setDraftText(val);
        setDirty(false);
        void refreshReaderPreview(currentPage, val);
      })
      .catch(() => {});
  }, [reloadNonce, project.root, currentPage, refreshReaderPreview]);

  // Locate & highlight text when user clicks an AI suggestion card
  const pushReaderSpotlight = useCallback((text: string) => {
    const win = readerIframeRef.current?.contentWindow;
    if (win) {
      win.postMessage({ type: "ts-spotlight", text }, "*");
    }
  }, []);

  useEffect(() => {
    if (!spotlight || spotlight.page !== currentPage) {
      setSpotlightLine(null);
      return;
    }
    const idx = draftText.indexOf(spotlight.original);
    if (idx >= 0) {
      const lineNo = draftText.slice(0, idx).split("\n").length;
      setSpotlightLine(lineNo);
      const ta = textareaRef.current;
      if (ta) {
        ta.setSelectionRange(idx,idx+spotlight.original.length);
        const lineHeightPx = 28;
        ta.scrollTo({
          top: Math.max(0, (lineNo - 4) * lineHeightPx),
          behavior: "smooth",
        });
      }
    } else {
      setSpotlightLine(null);
    }
    setSpotlightFlash(true);
    pushReaderSpotlight(spotlight.original);
    const t1 = window.setTimeout(() => pushReaderSpotlight(spotlight.original), 220);
    const t2 = window.setTimeout(() => setSpotlightFlash(false), 1200);
    return () => {
      window.clearTimeout(t1);
      window.clearTimeout(t2);
    };
  }, [spotlight, currentPage, draftText, pushReaderSpotlight]);

  useEffect(() => {
    return () => {
      void flushSave();
    };
  }, [flushSave]);

  const navigateToIndex = useCallback(
    async (nextIdx: number) => {
      if (nextIdx < 0 || nextIdx >= pages.length || nextIdx === pageIdx) return;
      if(await flushSave())setPageIdx(nextIdx);
    },
    [flushSave, pageIdx, pages.length]
  );

  // Lightbox keyboard navigation
  useEffect(() => {
    if (!lightboxOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        setLightboxOpen(false);
      } else if (e.key === "ArrowLeft") {
        e.preventDefault();
        void navigateToIndex(pageIdx - 1);
      } else if (e.key === "ArrowRight") {
        e.preventDefault();
        void navigateToIndex(pageIdx + 1);
      } else if (e.key === "+" || e.key === "=") {
        e.preventDefault();
        setLightboxZoom((z) => Math.min(4, Number((z + 0.25).toFixed(2))));
      } else if (e.key === "-") {
        e.preventDefault();
        setLightboxZoom((z) => Math.max(0.5, Number((z - 0.25).toFixed(2))));
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [lightboxOpen, pageIdx, navigateToIndex]);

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
    latestTextRef.current=val;dirtyRef.current=true;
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

  const pageSuggestionCount = useMemo(
    () => (reviewState.ai_suggestions?.[String(currentPage)] ?? []).length,
    [reviewState.ai_suggestions, currentPage]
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

  const prefKey="scribe.mode."+project.root;
  const [focusMode,setFocusMode]=useState(()=>localStorage.getItem(prefKey)==="focus"||(!localStorage.getItem(prefKey)&&preference("review","normal")==="focus"));
  const [picked,pick]=useState("");
  const [manual,setManual]=useState(false);
  const marks=useMemo(()=>pageMarks(reviewState,currentPage,draftText),[reviewState,currentPage,draftText]);
  const selected=marks.find(m=>m.key===picked);
  const [committing,setCommitting]=useState(false);
  const useInline=marks.length>0&&!manual;
  const reload=(r?:ReviewState)=>{
    if(r){setReviewState(r);onReviewStateChange(r);}
    setActiveReloadTick(n=>n+1);onContentEdited?.();
  };
  useEffect(()=>{
    setManual(false);pick("");
    if(scanScrollRef.current)scanScrollRef.current.scrollTo(0,0);
    if(textareaRef.current)textareaRef.current.scrollTop=0;
  },[currentPage]);
  useEffect(()=>{
    const el=scanScrollRef.current;
    if(!el||!active)return;
    const scale=(e:WheelEvent)=>{
      if(!e.ctrlKey&&!e.metaKey)return;
      e.preventDefault();
      const r=el.getBoundingClientRect();
      const x=e.clientX-r.left,y=e.clientY-r.top;
      const next=Math.min(3,Math.max(.5,zoom+(e.deltaY<0?.15:-.15)));
      const px=(el.scrollLeft+x-16)*next/zoom,py=(el.scrollTop+y-16)*next/zoom;
      setZoom(next);
      requestAnimationFrame(()=>el.scrollTo(px+16-x,py+16-y));
    };
    el.addEventListener("wheel",scale,{passive:false});
    return ()=>el.removeEventListener("wheel",scale);
  },[active,zoom,scanCollapsed]);
  useEffect(()=>{
    const refresh=()=>{setReaderTheme(preference("theme","paper") as ReaderTheme);setFocusMode((localStorage.getItem(prefKey)??preference("review","normal"))==="focus");};
    window.addEventListener("scribe-settings",refresh);return ()=>window.removeEventListener("scribe-settings",refresh);
  },[prefKey]);
  useEffect(()=>{
    if(spotlight?.page!==currentPage||payload?.page!==currentPage)return;
    const hit=marks.find(m=>m.s.original===spotlight.original&&m.s.replacement===spotlight.replacement);
    if(hit){setManual(false);setRightMode(v=>v==="reader"?"edit":v);pick(hit.key);}
  },[spotlight?.seq,currentPage,payload?.page,marks.length]);
  const matching=selected&&payload?.page===currentPage?payload?.regions?.filter(r=>r.text.includes(selected.old)&&r.text.split(selected.old).length===2):[];
  const area=matching?.length===1?matching[0].bounds:null;
  const boxRef=useRef<HTMLSpanElement>(null);
  useEffect(()=>{boxRef.current?.scrollIntoView({block:"center",inline:"center"});},[selected?.key,previewUrl,zoom]);
  const decide=async(m:Mark,accept:boolean)=>{
    if(committing||dirty||payload?.page!==currentPage)return;
    setCommitting(true);
    try{
      const remaining=(reviewState.ai_suggestions?.[String(m.page)]??[]).filter(s=>s!==m.s);
      const next=accept?(await api.applyAiSuggestionsBatch(project.root,[[m.page,m.s]]))[2]:await api.savePageAiSuggestions(project.root,m.page,remaining);
      const idx=marks.indexOf(m);
      pick(marks[idx+1]?.key??marks[idx-1]?.key??"");
      onClearSpotlight?.();
      if(accept)reload(next);else{setReviewState(next);onReviewStateChange(next);}
    }catch(e){onNotify(String(e),true);}finally{setCommitting(false);}
  };
  const undo=async(redo=false)=>{
    if(dirty||committing)return;
    try{
      reload(await api.restoreText(project.root,"",redo?"redo":"undo",currentPage));
    }catch(e){onNotify(String(e),true);}
  };
  const edge=useRef({at:0,motion:0,lock:0});
  const wheel=(e:React.WheelEvent<HTMLElement>)=>{
    if(e.ctrlKey||e.metaKey||preference("wheel","yes")!=="yes"||Math.abs(e.deltaY)<=Math.abs(e.deltaX))return;
    const el=e.currentTarget,now=performance.now(),w=edge.current;
    if(now<w.lock)return;
    if(e.deltaY>0?el.scrollHeight-el.scrollTop-el.clientHeight>2:el.scrollTop>2){w.motion=0;return;}
    if(now-w.at>450||w.motion*e.deltaY<0)w.motion=0;
    w.at=now;w.motion+=e.deltaY*(e.deltaMode===1?16:1);
    if(Math.abs(w.motion)>125){
      w.motion=0;w.lock=now+700;void navigateToIndex(pageIdx+Math.sign(e.deltaY));
    }
  };
  const moveMark=(dir:number)=>{
    const i=selected?marks.indexOf(selected)+dir:dir>0?0:marks.length-1;
    if(marks[i]){pick(marks[i].key);setManual(false);if(rightMode==="reader")setRightMode("edit");}
    else{
      const list=dir>0?pages.slice(pageIdx+1):pages.slice(0,pageIdx).reverse();
      const next=list.find(n=>reviewState.ai_suggestions?.[String(n)]?.length);
      if(next)void navigateToPage(next);else onNotify("已到本书疑点边界");
    }
  };
  useEffect(()=>{
    const key=(e:KeyboardEvent)=>{
      const el=e.target as HTMLElement;
      if(!active||lightboxOpen||e.isComposing||e.defaultPrevented||el.closest("input,textarea,select,[contenteditable=true],dialog")||document.querySelector('dialog[open],[aria-modal="true"]'))return;
      const keys=preference("keys","jk");
      if(e.ctrlKey||e.metaKey){
        if(e.key.toLowerCase()==="z"){e.preventDefault();void undo(e.shiftKey);}
        return;
      }
      if(e.altKey)return;
      if(e.key===binding("next")||e.key===binding("previous")){e.preventDefault();void navigateToIndex(pageIdx+(e.key===binding("next")?1:-1));return;}
      if(keys==="off")return;
      if(e.key==="ArrowDown"||e.key==="ArrowUp"||(keys==="jk"&&[binding("forward"),binding("back")].includes(e.key))){
        e.preventDefault();moveMark(["ArrowDown",binding("forward")].includes(e.key)?1:-1);
      }else if(selected&&e.key==="Escape"){pick("");onClearSpotlight?.();}
      else if(selected&&!el.closest("button")&&!e.repeat&&[binding("yes"),binding("no")].includes(e.key)){
        e.preventDefault();void decide(selected,e.key===binding("yes"));
      }
    };
    window.addEventListener("keydown",key,true);return ()=>window.removeEventListener("keydown",key,true);
  });
  // Keyboard shortcuts
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (!active || lightboxOpen || document.querySelector('dialog[open],[aria-modal="true"]') || e.defaultPrevented || e.isComposing || (e.target as HTMLElement).closest("input,textarea,select,[contenteditable=true]")) return;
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
  }, [active,lightboxOpen,pageIdx, navigateToIndex, flushSave, payload]);

  const runRustUnwrap = async (wholeBook: boolean) => {
    setShowHygiene(false);
    try {
      await flushSave();
      const [pagesChanged, merges] = await api.unwrapBrokenParagraphs(
        project.root,
        wholeBook ? null : currentPage
      );
      if (merges === 0) {
        onNotify(
          wholeBook
            ? "全书未发现可安全合并的 OCR 异常断行。"
            : "本页未发现可安全合并的 OCR 异常断行。"
        );
        return;
      }
      if (!wholeBook) {
        setHygieneUndo(draftText);
      }
      const refreshed = await api.loadPageData(project.root, currentPage);
      setPayload(refreshed);
      const val = refreshed.text ?? "";
      setDraftText(val);
      setDirty(false);
      void refreshReaderPreview(currentPage, val);
      onContentEdited?.();
      onNotify(
        wholeBook
          ? `全书断行修复完成：共合并 ${merges} 处异常断行（更新 ${pagesChanged} 页）。`
          : `本页断行修复完成：共合并 ${merges} 处异常断行。`
      );
    } catch (e) {
      onNotify(String(e), true);
    }
  };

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
            .replace(/\+/g, " + ")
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
main > * { transition: opacity 0.28s ease; }
main.ts-dimmed > *:not(.ts-ai-focus) { opacity: 0.28; }
mark.ts-ai-hit {
  background: #fde68a;
  color: #1c1917;
  padding: 0.08em 0.2em;
  border-radius: 3px;
  box-shadow: 0 0 0 2px rgba(217, 119, 6, 0.55);
}
</style>
</head>
<body>
<main>${pageReaderPreview.body_html || "<p style='opacity:.5'>（本页暂无可预览内容）</p>"}</main>
<script>
${previewLinks(locale === "en")}
var dimTimer = null;
function clearHit() {
  var main = document.querySelector("main");
  if (!main) return;
  main.classList.remove("ts-dimmed");
  main.querySelectorAll(".ts-ai-focus").forEach(function(el) { el.classList.remove("ts-ai-focus"); });
  main.querySelectorAll("mark.ts-ai-hit").forEach(function(m) {
    var parent = m.parentNode;
    if (!parent) return;
    while (m.firstChild) parent.insertBefore(m.firstChild, m);
    parent.removeChild(m);
    parent.normalize();
  });
}
function highlightText(rawNeedle) {
  clearHit();
  if (!rawNeedle) return;
  var main = document.querySelector("main");
  if (!main) return;
  var needle = rawNeedle.replace(/^#+\\s*/, "").trim();
  if (!needle) return;
  var walker = document.createTreeWalker(main, NodeFilter.SHOW_TEXT);
  var node, matchedEl = null;
  while ((node = walker.nextNode())) {
    var val = node.nodeValue || "";
    var idx = val.indexOf(needle);
    if (idx === -1 && needle.length > 12) {
      var shortNeedle = needle.slice(0, Math.min(20, needle.length));
      idx = val.indexOf(shortNeedle);
      if (idx !== -1) needle = shortNeedle;
    }
    if (idx !== -1) {
      var range = document.createRange();
      range.setStart(node, idx);
      range.setEnd(node, Math.min(val.length, idx + needle.length));
      var mark = document.createElement("mark");
      mark.className = "ts-ai-hit";
      try {
        range.surroundContents(mark);
        matchedEl = mark;
      } catch (e) {
        matchedEl = node.parentElement;
      }
      break;
    }
  }
  if (!matchedEl) {
    var blocks = Array.from(main.children);
    var probe = needle.replace(/\\s+/g, "").slice(0, 14);
    for (var i = 0; i < blocks.length; i++) {
      var t = (blocks[i].textContent || "").replace(/\\s+/g, "");
      if (probe && t.indexOf(probe) !== -1) {
        matchedEl = blocks[i];
        break;
      }
    }
  }
  if (matchedEl) {
    var topBlock = matchedEl;
    while (topBlock && topBlock.parentElement !== main) {
      topBlock = topBlock.parentElement;
    }
    if (topBlock) topBlock.classList.add("ts-ai-focus");
    main.classList.add("ts-dimmed");
    matchedEl.scrollIntoView({ behavior: "smooth", block: "center" });
    if (dimTimer) clearTimeout(dimTimer);
    dimTimer = setTimeout(function() {
      main.classList.remove("ts-dimmed");
    }, 2400);
  }
}
window.addEventListener("message", function(ev) {
  if (ev.data && ev.data.type === "ts-spotlight") {
    highlightText(ev.data.text || "");
  }
});
</script>
</body>
</html>`;
  }, [locale, pageReaderPreview, readerTheme, readerVertical, readerFontScale]);

  const autoJoinText =
    payload?.auto_join === true
      ? tr("自动接段（当前判定：接上一段）", "Auto (join)")
      : payload?.auto_join === false
        ? tr("自动接段（当前判定：另起一段）", "Auto (separate)")
        : tr("自动接段", "Auto");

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

  return (
    <div data-paper={readerTheme} className="flex h-full flex-col overflow-hidden bg-[#f4f6f2]">
      {/* Top proofreading utility bar */}
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[#d5dfd8] bg-[#fafbf8] px-4 py-2 text-xs">
        <div className="flex items-center gap-1.5">
          <button
            disabled={pageIdx <= 0}
            onClick={() => navigateToIndex(pageIdx - 1)}
            className="rounded border border-[#c6d4cb] bg-white p-1 hover:bg-[#edf3ee] disabled:opacity-40"
            title={tr("上一页 (⌘/Ctrl + ←)", "Previous page (⌘/Ctrl + ←)")}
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
              {project.source_kind === "standalone" ? tr("章", "Ch.") : tr("原第", "P.")}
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
            title={tr("下一页 (⌘/Ctrl + →)", "Next page (⌘/Ctrl + →)")}
          >
            <ChevronRight className="h-3.5 w-3.5" />
          </button>

          <Select
            value={filterMode}
            onChange={(v) => setFilterMode(v as typeof filterMode)}
            className="ml-1.5"
            options={[
              { value: "all", label: tr(`全部页 (${pages.length})`, `All (${pages.length})`) },
              {
                value: "suspect",
                label: tr(
                  `仅疑页 (${reviewState.findings.length})`,
                  `Suspect (${reviewState.findings.length})`
                ),
              },
              {
                value: "unreviewed",
                label: tr(
                  `未校对 (${pages.length - reviewState.reviewed_pages.length})`,
                  `Unreviewed (${pages.length - reviewState.reviewed_pages.length})`
                ),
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
            {payload?.is_reviewed ? tr("已校对", "Reviewed") : tr("标为已校", "Mark Reviewed")}
          </button>
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          <button
            onClick={runScan}
            disabled={scanning}
            className="inline-flex items-center gap-1 rounded border border-[#c6d4cb] bg-white px-2.5 py-1 text-[#173c30] hover:bg-[#edf3ee]"
          >
            <AlertTriangle className="h-3.5 w-3.5 text-[#a16c1b]" />
            {scanning
              ? tr("扫描中…", "Checking…")
              : tr(
                  `检查疑页 (${reviewState.findings.length})`,
                  `Check Issues (${reviewState.findings.length})`
                )}
          </button>
          {reviewState.findings.length > 0 && (
            <>
              <button
                onClick={() => stepSuspect(false)}
                className="rounded border border-[#e3d2ab] bg-[#fbf5e6] px-2 py-1 text-[#78531b] hover:bg-[#f4e9cc]"
              >
                {tr("上一疑页", "Prev Issue")}
              </button>
              <button
                onClick={() => stepSuspect(true)}
                className="rounded border border-[#e3d2ab] bg-[#fbf5e6] px-2 py-1 text-[#78531b] hover:bg-[#f4e9cc]"
              >
                {tr("下一疑页", "Next Issue")}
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
            {tr("全书查找替换", "Find & Replace")}
          </button>
          {pageSuggestionCount > 0 && onOpenAiDrawer && (
            <button
              onClick={onOpenAiDrawer}
              className="inline-flex items-center gap-1 rounded border border-[#246f5a] bg-[#e3f2eb] px-2.5 py-1 font-medium text-[#1c5e4b] hover:bg-[#d6ebdf]"
            >
              <Sparkles className="h-3.5 w-3.5" />
              {tr(
                `本页待审 AI 建议 (${pageSuggestionCount})`,
                `AI Suggestions (${pageSuggestionCount})`
              )}
            </button>
          )}
        </div>
      </div>

      {/* Suspect banner if current page has findings */}
      {currentFinding && (
        <div className="flex items-center gap-2 border-b border-[#e8d9b5] bg-[#fbf4e1] px-4 py-1.5 text-xs text-[#734f18]">
          <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
          <span className="font-medium">{tr("本页疑点提示：", "Page issues")}</span>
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
              placeholder={tr("全书查找内容（如误识人名/专有名词）", "Search the entire book")}
              className="w-56 rounded border border-[#bfd0c5] bg-white px-2 py-1"
            />
            <input
              value={replaceQuery}
              onChange={(e) => setReplaceQuery(e.target.value)}
              placeholder={tr("替换为…", "Replace with…")}
              className="w-56 rounded border border-[#bfd0c5] bg-white px-2 py-1"
            />
            <label className="flex items-center gap-1 text-[#456056]">
              <input
                type="checkbox"
                checked={caseSensitive}
                onChange={(e) => setCaseSensitive(e.target.checked)}
              />
              {tr("区分大小写", "Match case")}</label>
            <button
              onClick={runSearch}
              className="rounded border border-[#bfd0c5] bg-white px-2.5 py-1 hover:bg-[#e5ede7]"
            >
              {tr("查找", "Find")}</button>
            <button
              onClick={runReplaceAll}
              disabled={!searchQuery}
              className="rounded bg-[#9e4029] px-2.5 py-1 text-white hover:bg-[#803220] disabled:opacity-40"
            >
              {tr("全书替换", "Replace all")}</button>
            <span className="text-[#547063]">{tr("命中", "Found on ")}{searchResults.length} {tr("页", " pages")}</span>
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
        {/* Left: Collapsible Scanned PDF preview */}
        {project.source_kind !== "standalone" &&
          (scanCollapsed ? (
            <div className="flex w-9 shrink-0 flex-col items-center border-r border-[#d0dbd3] bg-[#edf3ee] py-2">
              <button
                onClick={() => setScanCollapsed(false)}
                className="rounded p-1.5 text-[#1f5d4b] hover:bg-white"
                title={tr("展开扫描原页", "Show scan")}
              >
                <PanelLeftOpen className="h-4 w-4" />
              </button>
              <button
                onClick={() => setScanCollapsed(false)}
                className="mt-3 text-[11px] font-medium tracking-widest text-[#456056] [writing-mode:vertical-rl] hover:text-[#173c30]"
              >
                {tr("展开扫描原页", "Show scan")}</button>
            </div>
          ) : (
            <>
              <div
                style={{ width: `${splitPct}%` }}
                className="flex h-full flex-col bg-[#e4ebe5]"
              >
                <div className="flex flex-wrap items-center justify-between gap-1 border-b border-[#d0dbd3] bg-[#f2f6f1] px-2.5 py-1.5 text-xs">
                  <div className="flex items-center gap-1.5">
                    <button
                      onClick={() => setScanCollapsed(true)}
                      className="rounded p-1 text-[#456056] hover:bg-white hover:text-[#173c30]"
                      title={tr("折叠扫描原页，扩大编辑与预览区", "Hide scan")}
                    >
                      <PanelLeftClose className="h-3.5 w-3.5" />
                    </button>
                    <span className="font-medium text-[#1f3e33]">
                      {tr("扫描原页", "Scan")}
                    </span>
                  </div>
                  <div className="flex items-center gap-1">
                    <PageTools key={currentPage} trial engine={project.ocr_selection?.key} root={project.root} page={currentPage} notify={onNotify} reload={reload} disabled={dirty||!payload?.text}/>
                    <IconTipButton
                      tip={tr("全屏放大查看原图", "Open fullscreen zoom lightbox")}
                      disabled={!previewUrl}
                      onClick={() => {
                        setLightboxZoom(1.25);
                        setLightboxOpen(true);
                      }}
                      className="border border-[#c6d4cb] bg-white"
                    >
                      <Maximize2 className="h-3.5 w-3.5" />
                    </IconTipButton>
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
                      className="min-w-11 rounded border border-[#c6d4cb] bg-white px-1 py-0.5 text-center hover:bg-[#edf3ee]"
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
                  className={`flex-1 overflow-auto p-4 ${zoom > 1 ? "cursor-grab active:cursor-grabbing" : "cursor-zoom-in"}`}
                  onMouseDown={(e) => {
                    scanClickOrigin.current = { x: e.clientX, y: e.clientY };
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
                  onMouseUp={(e) => {
                    panState.current.active = false;
                    if (scanClickOrigin.current && previewUrl) {
                      const dx = Math.abs(e.clientX - scanClickOrigin.current.x);
                      const dy = Math.abs(e.clientY - scanClickOrigin.current.y);
                      if (dx < 5 && dy < 5) {
                        setLightboxZoom(1.3);
                        setLightboxOpen(true);
                      }
                    }
                    scanClickOrigin.current = null;
                  }}
                  onMouseLeave={() => {
                    panState.current.active = false;
                    scanClickOrigin.current = null;
                  }}
                  onWheel={wheel}
                >
                  {previewUrl ? (
                    <div className="relative mx-auto" style={{width:zoom*100+"%"}}>
                    <img
                      src={previewUrl}
                      alt={`原第 ${currentPage} 页`}
                      draggable={false}
                      style={{width:"100%"}}
                      className="mx-auto max-w-none rounded shadow-sm transition hover:shadow-md"
                      title={tr("点击查看大图并自由缩放", "Zoom in")}
                    />
                    {area&&<span ref={boxRef} className="pointer-events-none absolute rounded-sm border-2 border-amber-600 bg-amber-300/20" style={{left:area[0]*100+"%",top:area[1]*100+"%",width:(area[2]-area[0])*100+"%",height:(area[3]-area[1])*100+"%"}}/>}
                    </div>
                  ) : (
                    <div className="flex h-full flex-col items-center justify-center gap-2 text-sm text-[#547063]">
                      <span>
                        {previewError
                          ? tr(`原页无法预览：${previewError}`, `Preview error: ${previewError}`)
                          : tr("正在渲染原页…", "Rendering scanned page…")}
                      </span>
                      <button
                        type="button"
                        onClick={() => {
                          scanCacheRef.current.delete(`${project.root}:${currentPage}`);
                          setScanRetrySeq((n) => n + 1);
                        }}
                        className="rounded border border-[#c6d4cb] bg-white px-2.5 py-1 text-xs text-[#1f5d4b] hover:bg-[#edf3ee]"
                      >
                        {tr("重新加载原页", "Retry Render")}
                      </button>
                    </div>
                  )}
                </div>
              </div>

              <div
                onMouseDown={startDrag}
                className="w-1.5 cursor-col-resize bg-[#d0dbd3] transition hover:bg-[#2a7560]"
                title={tr("拖拽调整左右分栏比例", "Drag to resize")}
              />
            </>
          ))}

        {/* Right: Editor + Real-Time Reader Preview + AI Review Queue */}
        <div className="flex flex-1 flex-col overflow-hidden bg-[#fafbf8]">
          <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[#d5dfd8] bg-[#f2f6f1] px-3 py-1.5 text-xs">
            <div className="flex items-center gap-2">
              {/* Compact Icon-Only View Mode Switcher with Hover Tooltips */}
              <div className="inline-flex rounded border border-[#c6d4cb] bg-white p-0.5">
                <IconTipButton
                  active={rightMode === "edit"}
                  tip={tr("源码校对（仅文本编辑器）", "Source Editor Only")}
                  onClick={() => setRightMode("edit")}
                >
                  <FileCode2 className="h-3.5 w-3.5" />
                </IconTipButton>
                <IconTipButton
                  active={rightMode === "both"}
                  tip={tr("编辑 + 实时阅读预览（分栏）", "Split: Editor + Reader Preview")}
                  onClick={() => setRightMode("both")}
                >
                  <Columns2 className="h-3.5 w-3.5" />
                </IconTipButton>
                <IconTipButton
                  active={rightMode === "reader"}
                  tip={tr("仅电子书阅读器实时预览", "Reader Preview Only")}
                  onClick={() => setRightMode("reader")}
                >
                  <BookOpen className="h-3.5 w-3.5" />
                </IconTipButton>
              </div>

              <span className="text-[#547063]">
                {saving
                  ? tr("保存中…", "Saving…")
                  : dirty
                    ? tr("未保存 •", "Unsaved •")
                    : payload?.is_edited
                      ? tr("校对稿已保存", "Saved")
                      : tr("原始 OCR", "Raw OCR")}
              </span>
              {payload?.original_ocr && rightMode !== "reader" && (
                <>
                  <IconTipButton
                    active={showOriginalDiff}
                    tip={
                      showOriginalDiff
                        ? tr("关闭原始 OCR 对照", "Hide raw OCR diff")
                        : tr("对照原始 OCR 稿", "Compare with raw OCR")
                    }
                    onClick={() => setShowOriginalDiff((s) => !s)}
                    className="border border-[#c6d4cb] bg-white"
                  >
                    <GitCompare className="h-3.5 w-3.5" />
                  </IconTipButton>
                  {payload.is_edited && (
                    <IconTipButton
                      tip={tr("还原为原始 OCR 稿", "Revert page to raw OCR")}
                      onClick={revertToOcr}
                      className="border border-[#e3c7be] bg-white text-[#9e3f27] hover:bg-[#fdf2ef]"
                    >
                      <RotateCcw className="h-3.5 w-3.5" />
                    </IconTipButton>
                  )}
                </>
              )}
              {rightMode !== "reader" && payload?.text !== null && (
                <div ref={hygieneWrapRef} className="inline-flex">
                  <IconTipButton
                    active={showHygiene}
                    tip={tr(
                      "本页排版清洗（伪公式 / 标点 / 断行）",
                      "Page hygiene tools (pseudo-LaTeX, punctuation, line unwrap)"
                    )}
                    onClick={() => {
                      if (!showHygiene && hygieneWrapRef.current) {
                        const rect = hygieneWrapRef.current.getBoundingClientRect();
                        const menuW = 216;
                        const left = Math.max(
                          8,
                          Math.min(window.innerWidth - menuW - 8, rect.left)
                        );
                        setHygienePos({ top: rect.bottom + 6, left });
                      }
                      setShowHygiene((s) => !s);
                    }}
                    className="border border-[#c6d4cb] bg-white"
                  >
                    <Wand2 className="h-3.5 w-3.5" />
                  </IconTipButton>
                  {showHygiene &&
                    hygienePos &&
                    createPortal(
                      <div
                        ref={hygieneMenuRef}
                        style={{ top: `${hygienePos.top}px`, left: `${hygienePos.left}px` }}
                        className="fixed z-[10040] w-54 rounded-md border border-[#c6d4cb] bg-white py-1 text-xs shadow-xl"
                      >
                        <button
                          onClick={() => runHygiene("pseudo_latex")}
                          className="block w-full px-3 py-1.5 text-left hover:bg-[#edf3ee]"
                        >
                          {tr("清理 OCR 伪 LaTeX 公式", "Unwrap OCR pseudo-LaTeX")}
                        </button>
                        <button
                          onClick={() => runHygiene("cjk_spaces")}
                          className="block w-full px-3 py-1.5 text-left hover:bg-[#edf3ee]"
                        >
                          {tr("清理汉字间多余空格", "Strip stray CJK spaces")}
                        </button>
                        <button
                          onClick={() => runHygiene("fullwidth_punct")}
                          className="block w-full px-3 py-1.5 text-left hover:bg-[#edf3ee]"
                        >
                          {tr("标点全角规范化", "Normalize full-width punctuation")}
                        </button>
                        <button
                          onClick={() => void runRustUnwrap(false)}
                          className="block w-full px-3 py-1.5 text-left font-medium text-[#173c30] hover:bg-[#edf3ee]"
                        >
                          {tr("合并本页 OCR 异常断行（按句合并）", "Merge broken OCR lines (page)")}
                        </button>
                        <button
                          onClick={() => void runRustUnwrap(true)}
                          className="block w-full border-b border-[#e3ece6] px-3 py-1.5 text-left font-medium text-[#1f5d4b] hover:bg-[#edf3ee]"
                        >
                          {tr("全书批量修复 OCR 异常断行", "Merge broken OCR lines (book)")}
                        </button>
                        <button
                          onClick={() => runHygiene("unwrap_lines")}
                          className="block w-full px-3 py-1.5 text-left hover:bg-[#edf3ee]"
                        >
                          {tr("合并段内多余单换行", "Unwrap hard paragraph breaks")}
                        </button>
                        <button
                          onClick={() => runHygiene("curly_quotes")}
                          className="block w-full px-3 py-1.5 text-left hover:bg-[#edf3ee]"
                        >
                          {tr("直引号转中文弯引号 “”", "Convert quotes to “ ”")}
                        </button>
                        <button
                          onClick={() => runHygiene("corner_quotes")}
                          className="block w-full px-3 py-1.5 text-left hover:bg-[#edf3ee]"
                        >
                          {tr("引号转直角引号 「」", "Convert quotes to 「 」")}
                        </button>
                      </div>,
                      document.body
                    )}
                </div>
              )}
              {hygieneUndo !== null && (
                <button
                  onClick={() => {
                    handleTextChange(hygieneUndo);
                    setHygieneUndo(null);
                    onNotify(tr("已撤销上次清洗。", "Undid last hygiene cleanup."));
                  }}
                  className="rounded border border-[#d9c9b4] bg-[#fbf6ec] px-2 py-0.5 text-[#7a5219]"
                >
                  {tr("撤销清洗", "Undo")}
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
                    {readerVertical ? tr("竖排", "RTL") : tr("横排", "LTR")}
                  </button>
                  <Select
                    value={readerTheme}
                    onChange={(v) => setReaderTheme(v as ReaderTheme)}
                    options={[
                      { value: "paper", label: tr("纸白", "Paper") },
                      { value: "sepia", label: tr("护眼", "Sepia") },
                      { value: "dark", label: tr("深色", "Dark") },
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
                  title={tr("切换跨页接段 (⌘/Ctrl + J)", "Toggle paragraph join (⌘/Ctrl + J)")}
                  options={[
                    { value: "Auto", label: autoJoinText },
                    { value: "Join", label: tr("强制接上一段", "Join previous") },
                    { value: "Separate", label: tr("强制另起一段", "Start paragraph") },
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

          <div className="flex flex-wrap items-center gap-1.5 border-b border-[#d9e6de] bg-[#fafcf9] px-3 py-2 text-xs text-[#214e3b]">
            {[false,true].map(v=><button key={String(v)} onClick={()=>{setFocusMode(v);localStorage.setItem(prefKey,v?"focus":"normal");setManual(false);if(rightMode==="reader")setRightMode("edit");}} className={"rounded-md px-2 py-1 "+(focusMode===v?"bg-[#19533e] text-white":"hover:bg-[#ddebe2]")}>{v?tr("集中校对", "Focused"):tr("普通校对", "Normal")}</button>)}
            {marks.length>0&&<button className="rounded border border-[#d0e0d5] px-2 py-1" onClick={()=>{setManual(!manual);if(rightMode==="reader")setRightMode("edit");}}>{manual?tr("返回行内校对", "Inline review"):tr("编辑原稿", "Edit source")} · {marks.length}</button>}
            <button onClick={()=>moveMark(-1)} title={tr("上一疑点 ", "Previous issue ")+binding("back")+" / ↑"}>↑</button><button onClick={()=>moveMark(1)} title={tr("下一疑点 ", "Next issue ")+binding("forward")+" / ↓"}>↓</button>
            <button className="ml-auto" onClick={()=>void undo()}>{tr("撤销", "Undo")}</button>
            <button onClick={()=>void undo(true)}>{tr("重做", "Redo")}</button>
            <PageTools key={currentPage} root={project.root} page={currentPage} notify={onNotify} reload={reload} disabled={dirty}/>
            {selected&&<div className="w-full truncate leading-5 text-[#6f5729]" title={selected.s.reason}>
              {area?tr("已框出扫描区域", "Scan area highlighted"):tr("定位到原页", "Source page")} · {selected.s.anchor?.second&&<button className="mr-2 underline" onClick={()=>void navigateToPage(selected.continued?selected.page:selected.page+1)}>{tr("跨页", "Across pages ")}{selected.s.original} → {selected.s.replacement}</button>}{selected.s.reason}</div>}
          </div>
          {/* Editor and/or E-Reader Preview Area */}
          {!useInline && spotlight && spotlight.page === currentPage && (
            <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[#e8cf8e] bg-[#fef7e0] px-3 py-1.5 text-xs text-[#6d4911]">
              <div className="flex min-w-0 flex-1 items-center gap-1.5">
                <Crosshair className="h-3.5 w-3.5 shrink-0 text-[#b47412]" />
                <span className="shrink-0 font-semibold">
                  已定位{spotlightLine ? `第 ${spotlightLine} 行` : "本页"}：
                </span>
                <span className="truncate rounded bg-[#fde68a]/80 px-1.5 py-0.5 font-mono text-[11px] text-[#4a3109]">
                  {spotlight.original}
                </span>
              </div>
              <div className="flex shrink-0 items-center gap-1.5">
                <button
                  onClick={() => {
                    const ta = textareaRef.current;
                    const idx = draftText.indexOf(spotlight.original);
                    if (ta && idx >= 0) {
                      ta.focus();
                      ta.setSelectionRange(idx, idx + spotlight.original.length);
                    }
                  }}
                  className="rounded border border-[#dfb963] bg-white px-2 py-0.5 text-[11px] text-[#6d4911] hover:bg-[#fdf1ca]"
                >
                  {tr("选中编辑", "Edit selection")}</button>
                {onClearSpotlight && (
                  <button
                    onClick={onClearSpotlight}
                    className="rounded p-0.5 opacity-70 hover:opacity-100"
                    title={tr("关闭定位提示", "Close")}
                  >
                    <X className="h-3.5 w-3.5" />
                  </button>
                )}
              </div>
            </div>
          )}

          <div className="flex flex-1 overflow-hidden">
            {rightMode !== "reader" && (
              <div
                className={`relative flex flex-1 overflow-hidden transition-colors duration-500 ${
                  rightMode === "both" ? "border-r border-[#d5dfd8]" : ""
                } ${spotlightFlash ? "ring-2 ring-inset ring-[#d97706]/60" : ""}`}
              >
                {spotlightFlash && (
                  <div className="pointer-events-none absolute inset-0 z-10 bg-black/8 transition-opacity duration-500" />
                )}
                {showOriginalDiff && payload?.original_ocr && (
                  <div className="w-1/2 overflow-auto border-r border-[#d5dfd8] bg-[#f6f8f5] p-3">
                    <div className="mb-1.5 text-[11px] font-medium text-[#547063]">
                      {tr("原始 OCR（只读）", "Raw OCR (read-only)")}</div>
                    <pre className="whitespace-pre-wrap font-sans text-sm leading-7 text-[#4c6258]">
                      {payload.original_ocr}
                    </pre>
                  </div>
                )}

                {useInline?<InlineReview text={draftText} marks={marks} focus={focusMode} selected={picked} pick={pick} decide={(m,yes)=>void decide(m,yes)} edit={()=>setManual(true)} wheel={wheel}/>:<textarea
                  onWheel={wheel}
                  ref={textareaRef}
                  value={draftText}
                  onChange={(e) => handleTextChange(e.target.value)}
                  onBlur={() => void flushSave()}
                  readOnly={payload?.text === null}
                  placeholder={
                    payload?.text === null
                      ? tr("本页 OCR 结果尚未返回，请先在「① 识别管理」中执行识别。", "Run OCR first to read this page.")
                      : tr("在此校对文字。段落间用空行分隔，诗行可用换行分隔。", "Separate paragraphs with blank lines and verse with single line breaks.")
                  }
                  className="scribe-proof-text flex-1 resize-none bg-white text-[#152f27] outline-none"
                />}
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
                    <span className="min-w-0 truncate" title={project.meta.title || project.title}>
                      {tr("电子书阅读器实时预览 ·", "Reader preview · ")}{project.meta.title || project.title}
                    </span>
                    <span className="ml-2 shrink-0">
                      {readerVertical ? tr("竖排 RTL", "Vertical RTL") : tr("横排 LTR", "Horizontal LTR")} {tr("· 原第", " · Page ")}{currentPage}{tr(" 页", "")}
                    </span>
                  </div>
                  <iframe
                    ref={readerIframeRef}
                    title={tr("本页阅读器实时预览", "Live page preview")}
                    sandbox="allow-scripts"
                    srcDoc={readerSrcDoc}
                    onLoad={() => {
                      if (spotlight && spotlight.page === currentPage) {
                        pushReaderSpotlight(spotlight.original);
                      }
                    }}
                    className="w-full flex-1 border-0"
                  />
                </div>
              </div>
            )}
          </div>

          {filterMode !== "all" && filteredPages.length > 0 && (
            <div className="flex items-center gap-1 overflow-x-auto border-t border-[#d5dfd8] bg-[#f2f6f1] px-3 py-1.5 text-[11px]">
              <span className="shrink-0 text-[#547063]">{tr("筛选页码：", "Filter pages")}</span>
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

      {/* Fullscreen High-Res Scan Lightbox */}
      {lightboxOpen && previewUrl && (
        <div
          className="fixed inset-0 z-[95] flex flex-col bg-black/82 backdrop-blur-xs"
          onClick={() => setLightboxOpen(false)}
        >
          <div
            className="flex items-center justify-between border-b border-white/15 bg-black/60 px-4 py-2.5 text-xs text-white"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-center gap-3">
              <span className="font-semibold">
                原第 {currentPage} 页（{pageIdx + 1}/{pages.length}）
              </span>
              <button
                disabled={pageIdx <= 0}
                onClick={() => void navigateToIndex(pageIdx - 1)}
                className="rounded border border-white/25 px-2 py-0.5 hover:bg-white/15 disabled:opacity-35"
              >
                {tr("← 上一页", "← Previous")}</button>
              <button
                disabled={pageIdx >= pages.length - 1}
                onClick={() => void navigateToIndex(pageIdx + 1)}
                className="rounded border border-white/25 px-2 py-0.5 hover:bg-white/15 disabled:opacity-35"
              >
                {tr("下一页 →", "Next →")}</button>
            </div>
            <div className="flex items-center gap-1.5">
              <button
                onClick={() =>
                  setLightboxZoom((z) => Math.max(0.5, Number((z - 0.25).toFixed(2))))
                }
                className="rounded border border-white/25 p-1 hover:bg-white/15"
                title={tr("缩小 (-)", "Zoom out (-)")}
              >
                <ZoomOut className="h-3.5 w-3.5" />
              </button>
              {[1, 1.5, 2].map((preset) => (
                <button
                  key={preset}
                  onClick={() => setLightboxZoom(preset)}
                  className={`rounded border px-2 py-0.5 ${
                    Math.abs(lightboxZoom - preset) < 0.05
                      ? "border-emerald-400 bg-emerald-600/80"
                      : "border-white/25 hover:bg-white/15"
                  }`}
                >
                  {Math.round(preset * 100)}%
                </button>
              ))}
              <button
                onClick={() =>
                  setLightboxZoom((z) => Math.min(4, Number((z + 0.25).toFixed(2))))
                }
                className="rounded border border-white/25 p-1 hover:bg-white/15"
                title={tr("放大 (+)", "Zoom in (+)")}
              >
                <ZoomIn className="h-3.5 w-3.5" />
              </button>
              <span className="ml-1 text-[11px] text-white/70">
                当前 {Math.round(lightboxZoom * 100)}% · 滚轮缩放 / 拖拽平移
              </span>
              <button
                onClick={() => setLightboxOpen(false)}
                className="ml-3 rounded border border-white/25 p-1 hover:bg-white/20"
                title={tr("关闭 (Esc)", "Close (Esc)")}
              >
                <X className="h-4 w-4" />
              </button>
            </div>
          </div>

          <div
            ref={lightboxScrollRef}
            className="flex-1 cursor-grab overflow-auto p-6 active:cursor-grabbing"
            onClick={(e) => {
              if (e.target === e.currentTarget) setLightboxOpen(false);
            }}
            onMouseDown={(e) => {
              if (!lightboxScrollRef.current) return;
              lightboxPan.current = {
                active: true,
                x: e.clientX,
                y: e.clientY,
                sl: lightboxScrollRef.current.scrollLeft,
                st: lightboxScrollRef.current.scrollTop,
              };
            }}
            onMouseMove={(e) => {
              if (!lightboxPan.current.active || !lightboxScrollRef.current) return;
              lightboxScrollRef.current.scrollLeft =
                lightboxPan.current.sl - (e.clientX - lightboxPan.current.x);
              lightboxScrollRef.current.scrollTop =
                lightboxPan.current.st - (e.clientY - lightboxPan.current.y);
            }}
            onMouseUp={() => {
              lightboxPan.current.active = false;
            }}
            onMouseLeave={() => {
              lightboxPan.current.active = false;
            }}
            onWheel={(e) => {
              e.preventDefault();
              setLightboxZoom((z) =>
                Math.max(
                  0.5,
                  Math.min(4, Number((z + (e.deltaY < 0 ? 0.15 : -0.15)).toFixed(2)))
                )
              );
            }}
          >
            <img
              src={previewUrl}
              alt={`原第 ${currentPage} 页大图`}
              draggable={false}
              style={{ width: `${Math.round(lightboxZoom * 850)}px` }}
              className="mx-auto max-w-none rounded-lg shadow-2xl"
              onClick={(e) => e.stopPropagation()}
            />
          </div>
        </div>
      )}
    </div>
  );
}
