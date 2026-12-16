import type { ButtonHTMLAttributes, ReactNode } from "react";

interface Props extends ButtonHTMLAttributes<HTMLButtonElement> {
  tip: string;
  active?: boolean;
  children: ReactNode;
}

/**
 * Compact icon button with a styled hover tooltip so dense toolbars stay clean
 * across both Chinese and English locales.
 */
export function IconTipButton({
  tip,
  active = false,
  className = "",
  children,
  ...rest
}: Props) {
  return (
    <button
      type="button"
      title={tip}
      aria-label={tip}
      className={`group relative inline-flex items-center justify-center rounded px-2 py-1 transition ${
        active
          ? "bg-[#1f5d4b] text-white shadow-2xs"
          : "text-[#456056] hover:bg-[#edf3ee] hover:text-[#173c30]"
      } disabled:opacity-40 ${className}`}
      {...rest}
    >
      {children}
      <span className="pointer-events-none absolute top-full left-1/2 z-50 mt-1.5 -translate-x-1/2 whitespace-nowrap rounded-md bg-[#162f26] px-2 py-1 text-[11px] font-medium text-white opacity-0 shadow-md transition-opacity duration-150 group-hover:opacity-100">
        {tip}
      </span>
    </button>
  );
}
