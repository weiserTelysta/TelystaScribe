import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { AlertCircle, CheckCircle2, Info, X } from "lucide-react";

export type ToastKind = "info" | "success" | "error";

export interface ToastItem {
  id: number;
  message: string;
  kind: ToastKind;
  durationMs: number;
}

function ToastCard({
  item,
  onRemove,
}: {
  item: ToastItem;
  onRemove: (id: number) => void;
}) {
  const [phase, setPhase] = useState<"enter" | "visible" | "exit">("enter");
  const pausedRef = useRef(false);
  const remainingRef = useRef(item.durationMs);
  const startRef = useRef(Date.now());
  const timerRef = useRef<number | null>(null);

  const beginExit = () => {
    setPhase("exit");
    window.setTimeout(() => onRemove(item.id), 320);
  };

  const scheduleDismiss = () => {
    if (timerRef.current) window.clearTimeout(timerRef.current);
    startRef.current = Date.now();
    timerRef.current = window.setTimeout(() => {
      if (!pausedRef.current) {
        beginExit();
      }
    }, Math.max(400, remainingRef.current));
  };

  useEffect(() => {
    const raf = window.requestAnimationFrame(() => setPhase("visible"));
    scheduleDismiss();
    return () => {
      window.cancelAnimationFrame(raf);
      if (timerRef.current) window.clearTimeout(timerRef.current);
    };
  }, []);

  const handleMouseEnter = () => {
    pausedRef.current = true;
    const elapsed = Date.now() - startRef.current;
    remainingRef.current = Math.max(800, remainingRef.current - elapsed);
    if (timerRef.current) {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  };

  const handleMouseLeave = () => {
    pausedRef.current = false;
    scheduleDismiss();
  };

  const styleByKind: Record<ToastKind, string> = {
    error: "border-[#e5b9ae] bg-[#fff5f2]/95 text-[#8f2d1b]",
    success: "border-[#b8d8c7] bg-[#f3fbf6]/95 text-[#175440]",
    info: "border-[#c6d6cc] bg-white/95 text-[#1d4235]",
  };

  return (
    <div
      role="status"
      onMouseEnter={handleMouseEnter}
      onMouseLeave={handleMouseLeave}
      className={`pointer-events-auto flex max-w-md items-start gap-2.5 rounded-lg border px-3.5 py-2.5 text-xs shadow-lg backdrop-blur-sm transition-all duration-300 ease-out ${
        styleByKind[item.kind]
      } ${
        phase === "visible"
          ? "translate-y-0 scale-100 opacity-100"
          : phase === "enter"
            ? "-translate-y-2 scale-95 opacity-0"
            : "-translate-y-1.5 scale-95 opacity-0"
      }`}
    >
      {item.kind === "error" ? (
        <AlertCircle className="mt-0.5 h-4 w-4 shrink-0 text-[#b83b24]" />
      ) : item.kind === "success" ? (
        <CheckCircle2 className="mt-0.5 h-4 w-4 shrink-0 text-[#1f6a54]" />
      ) : (
        <Info className="mt-0.5 h-4 w-4 shrink-0 text-[#2b6251]" />
      )}
      <span className="flex-1 leading-relaxed break-words">{item.message}</span>
      <button
        type="button"
        onClick={beginExit}
        className="mt-0.5 shrink-0 rounded p-0.5 opacity-60 transition hover:bg-black/5 hover:opacity-100"
        aria-label="关闭提示"
      >
        <X className="h-3.5 w-3.5" />
      </button>
    </div>
  );
}

export function ToastContainer({
  toasts,
  onRemove,
}: {
  toasts: ToastItem[];
  onRemove: (id: number) => void;
}) {
  if (toasts.length === 0) return null;
  return createPortal(
    <div className="pointer-events-none fixed top-4 left-1/2 z-[10000] flex w-full max-w-md -translate-x-1/2 flex-col items-center gap-2 px-4">
      {toasts.map((item) => (
        <ToastCard key={item.id} item={item} onRemove={onRemove} />
      ))}
    </div>,
    document.body
  );
}
