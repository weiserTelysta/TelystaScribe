// A deliberately mistyped final line. No model, OCR request or user project is involved.
import React, { useState } from "react";
import { createRoot } from "react-dom/client";
import { ProofreadStage } from "../../web/src/components/ProofreadStage";
import { api } from "../../web/src/lib/api";

const sample = "雲母屏風燭影深，長河漸落曉星沉。\n嫦娥應悔偷靈藥①，碧海青夭夜夜心②。";
const rev = {
  ai_suggestions: {
    1: [
      {
        original: "青夭",
        replacement: "青天",
        category: "ocr_error",
        confidence: "high",
        reason: "演示建议，检查交互",
      },
    ],
  },
  reviewed_pages: [],
  findings: [],
};
const project = {
  source_kind: "ocr",
  title: "校对测试",
  root: "demo",
  pages: [1, 2],
  view: { page: 1 },
  meta: { title: "校对测试" },
  review_state: rev,
};
const flags = [];
let text = sample;
Object.assign(api, {
  loadPageData: async (_, n) => ({
    page: n,
    text: n === 1 ? text : "第二页",
    original_ocr: sample,
    blocks: [],
    regions: [{ text: "碧海青夭夜夜心", bounds: [0.74, 0.45, 0.78, 0.78] }],
    boundary: "Auto",
    previous_tail: "",
  }),
  renderPdfPagePng: async () => "/test.png",
  compilePagePreview: async () => ({ css: "", body_html: '<a id="ref" href="#note"><sup>1</sup></a><p id="note">注文 <a href="#ref">↩</a></p>'  }),
  pluginSettings: async () => ({ plugins: [], preferred: null }),
  savePageAiSuggestions: async (_, n, v) => {
    flags.push("retain");
    return { ...rev, ai_suggestions: { 1: v } };
  },
  applyAiSuggestionsBatch: async () => {
    flags.push("accept");
    text = sample.replace("青夭", "青天");
    return [1, 1, { ...rev, ai_suggestions: {} }];
  },
  history: async () => [{ id: "1", label: "采纳校对", pages: [[1, sample, text]] }],
  restoreText: async () => {
    flags.push("undo");
    text = sample;
    return rev;
  },
});
window.flags = flags;
const notify = (m) => console.log("notice", m);
function App() {
  const [v, set] = useState(project);
  return (
    <ProofreadStage
      project={v}
      onReviewStateChange={(s) => set({ ...project, review_state: s })}
      onNotify={notify}
    />
  );
}
createRoot(document.getElementById("root")).render(<App />);
