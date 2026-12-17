import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ButtonHTMLAttributes,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";

interface Props extends ButtonHTMLAttributes<HTMLButtonElement> {
  tip: string;
  active?: boolean;
  children: ReactNode;
}

/**
 * Compact icon button whose hover tooltip renders into document.body via a Portal
 * with viewport-edge clamping so it can NEVER be clipped by overflow-hidden parents.
 */
export function IconTipButton({
  tip,
  active = false,
  className = "",
  children,
  onMouseEnter,
  onMouseLeave,
  onFocus,
  onBlur,
  onClick,
  ...rest
}: Props) {
  const btnRef = useRef<HTMLButtonElement>(null);
  const tipRef = useRef<HTMLDivElement>(null);
  const [shown, setShown] = useState(false);
  const [coords, setCoords] = useState<{ top: number; left: number } | null>(null);

  const reposition = () => {
    const btn = btnRef.current;
    if (!btn) return;
    const rect = btn.getBoundingClientRect();
    const tipWidth = tipRef.current?.offsetWidth ?? Math.min(260, Math.max(80, tip.length * 8 + 18));
    const tipHeight = tipRef.current?.offsetHeight ?? 26;
    const margin = 8;

    let left = rect.left + rect.width / 2 - tipWidth / 2;
    left = Math.max(margin, Math.min(window.innerWidth - tipWidth - margin, left));

    let top = rect.bottom + 6;
    if (top + tipHeight + margin > window.innerHeight) {
      top = Math.max(margin, rect.top - tipHeight - 6);
    }
    setCoords({ top, left });
  };

  useLayoutEffect(() => {
    if (!shown) return;
    reposition();
  }, [shown, tip]);

  useEffect(() => {
    if (!shown) return;
    const close = () => setShown(false);
    window.addEventListener("scroll", close, true);
    window.addEventListener("resize", close);
    return () => {
      window.removeEventListener("scroll", close, true);
      window.removeEventListener("resize", close);
    };
  }, [shown]);

  return (
    <>
      <button
        ref={btnRef}
        type="button"
        aria-label={tip}
        onMouseEnter={(e) => {
          setShown(true);
          onMouseEnter?.(e);
        }}
        onMouseLeave={(e) => {
          setShown(false);
          onMouseLeave?.(e);
        }}
        onFocus={(e) => {
          setShown(true);
          onFocus?.(e);
        }}
        onBlur={(e) => {
          setShown(false);
          onBlur?.(e);
        }}
        onClick={(e) => {
          setShown(false);
          onClick?.(e);
        }}
        className={`inline-flex items-center justify-center rounded px-2 py-1 transition ${
          active
            ? "bg-[#1f5d4b] text-white shadow-2xs"
            : "text-[#456056] hover:bg-[#edf3ee] hover:text-[#173c30]"
        } disabled:opacity-40 ${className}`}
        {...rest}
      >
        {children}
      </button>
      {shown &&
        createPortal(
          <div
            ref={tipRef}
            role="tooltip"
            style={
              coords
                ? { top: `${coords.top}px`, left: `${coords.left}px` }
                : { top: "-9999px", left: "-9999px" }
            }
            className="pointer-events-none fixed z-[10050] whitespace-nowrap rounded-md bg-[#162f26] px-2.5 py-1 text-[11px] font-medium text-white shadow-lg"
          >
            {tip}
          </div>,
          document.body
        )}
    </>
  );
}
