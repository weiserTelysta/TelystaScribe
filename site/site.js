const currentLang=document.documentElement.lang==='en'?'en':'zh';
const url=new URL(location.href);
const old=url.searchParams.get('lang');
if(old==='zh'||old==='en'){
  url.searchParams.delete('lang');
  if(old!==currentLang)url.pathname=new URL(document.querySelector('.lang-opt[lang="'+(old==='zh'?'zh-CN':'en')+'"]').href).pathname;
  location.replace(url.href);
}
for(const link of document.querySelectorAll('.lang-opt')){
  link.addEventListener('click',()=>{link.hash=location.hash});
}
const I18N={
  "en": {
    "mockH": "Horizontal LTR",
    "mockV": "Vertical RTL",
    "mockAiPill": "AI Review (2)",
    "mockAiDone": "AI Review (1)",
    "mockScan": "Scanned Source",
    "mockPreview": "Live EPUB Preview",
    "mockDrawer": "Grounded AI Diff",
    "mockReason": "OCR char confusion",
    "mockAccept": "Accept",
    "mockUndo": "Undo",
    "mockVisTitle": "On-Demand Vision",
    "mockVisDesc": "Requests scan verification only when text is illegible.",
    "copyBtn": "Copy",
    "copiedBtn": "Copied"
  },
  "zh": {
    "mockH": "横排 LTR",
    "mockV": "竖排 RTL",
    "mockAiPill": "AI 审阅 (2)",
    "mockAiDone": "AI 审阅 (1)",
    "mockScan": "扫描原页",
    "mockPreview": "实时阅读器预览",
    "mockDrawer": "原文锚点建议",
    "mockReason": "形近字误识",
    "mockAccept": "采纳",
    "mockUndo": "撤销",
    "mockVisTitle": "按需看图复核",
    "mockVisDesc": "先传纯文字，仅在缺字或乱码无法确定时请求原图。",
    "copyBtn": "复制",
    "copiedBtn": "已复制"
  }
};
    let diffApplied = false;

    function syncSpecimenState() {
      const dict = I18N[currentLang];
      const phrase = document.getElementById("mockPhrase");
      const btn = document.getElementById("mockAcceptBtn");
      const status = document.getElementById("mockStatus");
      phrase.textContent = diffApplied ? "集注" : "繁注";
      phrase.classList.toggle("is-resolved", diffApplied);
      btn.textContent = diffApplied ? dict.mockUndo : dict.mockAccept;
      btn.classList.toggle("is-applied", diffApplied);
      status.textContent = diffApplied ? dict.mockAiDone : dict.mockAiPill;
    }

    document.getElementById("mockAcceptBtn").addEventListener("click", () => {
      diffApplied = !diffApplied;
      syncSpecimenState();
    });

    // Interactive horizontal/vertical toggle in Hero specimen
    document.querySelectorAll(".mock-tab").forEach((btn) => {
      btn.addEventListener("click", () => {
        document.querySelectorAll(".mock-tab").forEach((b) => b.classList.remove("active"));
        btn.classList.add("active");
        const reader = document.getElementById("mockReader");
        if (btn.getAttribute("data-mode") === "vertical") {
          reader.classList.add("vertical");
        } else {
          reader.classList.remove("vertical");
        }
      });
    });

    // Copy buttons
    document.querySelectorAll(".copy-btn").forEach((btn) => {
      btn.addEventListener("click", async () => {
        const text = btn.getAttribute("data-copy") || "";
        try {
          await navigator.clipboard.writeText(text);
          btn.textContent = I18N[currentLang].copiedBtn;
          setTimeout(() => { btn.textContent = I18N[currentLang].copyBtn; }, 1600);
        } catch {}
      });
    });

syncSpecimenState();
