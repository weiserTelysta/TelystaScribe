import { createContext, useContext } from "react";

export type Locale = "zh" | "en";

const MESSAGES: Record<Locale, Record<string, string>> = {
  zh: {
    library: "书库",
    stageOcr: "① 识别管理",
    stageProofread: "② 图文校对",
    stageProofreadStandalone: "① 文稿校对",
    stageStudio: "③ EPUB 排版",
    stageStudioStandalone: "② EPUB 排版",
    queueRunning: "后台队列运行中",
    queueIdle: "后台队列",
    aiAssistant: "AI 助手",
    settingsAi: "设置",
    ready: "就绪。",
    footerTagline: "TelystaScribe v0.3.2 · 历史文献校对与独立 EPUB 3 排版工作台",
  },
  en: {
    library: "Library",
    stageOcr: "1. OCR",
    stageProofread: "2. Proofread",
    stageProofreadStandalone: "1. Draft",
    stageStudio: "3. EPUB Studio",
    stageStudioStandalone: "2. EPUB Studio",
    queueRunning: "Queue Running",
    queueIdle: "Queue",
    aiAssistant: "AI Assistant",
    settingsAi: "Settings",
    ready: "Ready.",
    footerTagline: "TelystaScribe v0.3.2 · Historical OCR Proofreading & Standalone EPUB 3 Studio",
  },
};

export function loadLocale(): Locale {
  try {
    const saved = window.localStorage.getItem("telysta-locale");
    return saved === "en" ? "en" : "zh";
  } catch {
    return "zh";
  }
}

export function saveLocale(locale: Locale) {
  try {
    window.localStorage.setItem("telysta-locale", locale);
  } catch {
    // ignore storage failures
  }
}

export function t(locale: Locale, key: string): string {
  return MESSAGES[locale]?.[key] ?? MESSAGES.zh[key] ?? key;
}

export const LocaleContext = createContext<Locale>("zh");

export function useLocale() {
  const locale = useContext(LocaleContext);
  const tr = (zh: string, en: string) => (locale === "en" ? en : zh);
  return { locale, tr };
}
