const assert = require("node:assert/strict"),
  fs = require("fs"),
  path = require("path");

// Run from the repository root after npm --prefix web run build.
// Use installed Chrome, Playwright and a synthetic three-page book. No Tauri writes.
const { chromium } = require("playwright");
const dir = path.resolve(__dirname, "../../web/dist");
const titles = ["春日", "春日", "夏日"];
const toc = titles.map((title, index) => ({
  title,
  index,
  id: "c" + index,
  level: 1,
  start_page: index + 1,
  end_page: index + 1,
  block_count: 2,
}));
const paragraph = "晨光照到书桌，纸上的字迹渐渐清晰。".repeat(180);
const blocks = titles.flatMap((title, i) =>
  ["## " + title, paragraph].map((text, j) => ({
    page: i + 1,
    key: i + 1 + ":" + j,
    block_index: j,
    text,
    kind: j ? "paragraph" : "heading2",
  })),
);
const studio = {
  toc,
  blocks,
  meta: {
    title: "示例文集",
    profile: "historical",
    writing_mode: "Horizontal",
    typography: { font_preset: "songti", line_height: 1.85, indent_em: 2 },
  },
  theme_css: "",
  structure: { block_overrides: {}, standalone_chapters: [] },
};
const previews = toc.map(({ index, title }) => ({
  title,
  toc,
  chapter_index: index,
  css: "html.vertical { writing-mode: vertical-rl }",
  body_html:
    "<h2>" +
    title +
    '</h2><div class="ts-block" data-block-key="' +
    (index + 1) +
    ':1"><p>' +
    paragraph +
    '</p></div><a id="ref" href="#%6eote"><sup>1</sup></a><p id="note">Note <a href="#ref">↩</a></p><a href="#absent">Missing</a><a href="c00002.xhtml#note">Other chapter</a>',
}));
const data = { studio, previews };
(async () => {
  const browser = await chromium.launch({ channel: "chrome", headless: true });
  const page = await browser.newPage({
    viewport: { width: 1340, height: 848 },
  });
  page.setDefaultTimeout(3500);
  page.on("pageerror", (e) => {
    console.error("Page error", String(e).slice(0, 220));
    process.exitCode = 1;
  });
  page.on("console", (msg) => {
    if (msg.type() !== "debug") console.log(msg.text().slice(0, 140));
  });
  await page.route("**/*", (r) => {
    const u = new URL(r.request().url());
    if (u.hostname !== "reader.test") return r.abort();
    return r.fulfill({
      path: dir + (u.pathname === "/" ? "/index.html" : u.pathname),
    });
  });
  await page.addInitScript(({ studio, previews }) => {
    const p = {
      root: "copy",
      title: studio.meta.title,
      author: "",
      source_kind: "ocr",
      meta: studio.meta,
      review_state: { ai_suggestions: {}, reviewed_pages: [], findings: [] },
      total_pages: 3,
      completed_pages: 3,
      reviewed_pages: 0,
      view: { page: 1, vertical: false },
      pages: Array.from({ length: 3 }, (_, i) => i + 1),
    };
    const registry = {
      plugins: [
        {
          id: "rapidocr",
          version: "3.10.1",
          name: "PP-OCR · ONNX",
          models: ["v6-small", "v6-medium", "v5-mobile"],
          regions: true,
          enabled: true,
        },
      ],
      preferred: null,
    };
    window.calls = [];
    window.__TAURI_INTERNALS__ = {
      transformCallback: () => 1,
      invoke: async (name, arg) => {
        window.calls.push(name);
        switch (name) {
          case "plugin:event|listen":
            return 0;
          case "list_library":
            return [p];
          case "open_project":
            return p;
          case "get_book_studio_state":
            return structuredClone(studio);
          case "compile_chapter_preview":
            return structuredClone(previews[arg.chapterIndex] || previews[0]);
          case "get_queue_state":
            return { tasks: [], running: false };
          case "plugin_settings":
            return registry;
          case "get_chunk_statuses":
          case "get_ai_presets":
            return [];
          case "get_ai_config":
            return {
              providers: [],
              roles: {},
              ocr: {
                engine: "paddle_ocr",
                paddle_url: "",
                paddle_model: "PaddleOCR-VL-1.8",
              },
            };
          case "load_page_data":
            return {
              page: arg.page,
              text: "",
              blocks: [],
              regions: [],
              boundary: "Auto",
            };
          case "compile_page_preview":
            return previews[0];
          case "save_structure_config":
            studio.structure = arg.config;
            window.result = arg.config;
            return;
          case "update_block_text":
            studio.blocks.find(
              (b) => b.key === arg.page + ":" + arg.blockIndex,
            ).text = arg.newText;
            return;
          default:
            console.debug("other", name);
            return null;
        }
      },
    };
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
  }, data);
  const btn = (t) => page.getByRole("button", { name: t, exact: true }).first();
  const chapter = (t) =>
    page.locator(".chapter-strip strong").filter({ hasText: t }).waitFor();
  const assertFit = async () => {
    await page.waitForFunction(() => {
      const boxes = Array.from(
        document.querySelectorAll(".flow-paragraph textarea"),
      );
      return (
        boxes.length > 0 &&
        boxes.every(
          (el) => el.clientHeight > 0 && el.scrollHeight <= el.clientHeight + 2,
        )
      );
    });
  };
  try {
    await page.goto("http://reader.test/");
    await page
      .getByText(/示例文集/)
      .first()
      .click();
    await page
      .getByText(/排版出书/)
      .first()
      .click();
    await page.locator(".toc-item button").nth(1).click();
    await page.locator(".repeat-hint").click();
    await page.locator(".repeat-review>label input").check();
    await page.locator(".repeat-review footer button").last().click();
    await btn("撤销").waitFor();
    assert.equal(
      await page.evaluate(() => window.result.block_overrides["2:0"].role),
      "ignore",
    );
    await btn("撤销").click();
    await page.waitForFunction(
      () => Object.keys(window.result.block_overrides).length === 0,
    );
    await page.locator(".toc-item button").nth(1).click();
    await btn("竖排").click();
    const body = page
      .frameLocator('iframe[title="EPUB 阅读器预览"]')
      .locator("html.vertical body");
    await body.evaluate((el) =>
      el.dispatchEvent(
        new WheelEvent("wheel", {
          bubbles: true,
          cancelable: true,
          deltaY: 200,
        }),
      ),
    );
    await page.waitForTimeout(120);
    assert.ok(
      await body.evaluate((el) => el.ownerDocument.defaultView.scrollX < 0),
    );
    await body.press("ArrowRight");
    await chapter("夏日");
    await body.locator("h2").filter({hasText:"夏日"}).waitFor();
    await body.press("ArrowLeft");
    await chapter("春日");
    await body.locator("h2").filter({hasText:"春日"}).waitFor();
    await body.locator("#ref sup").click();
    assert(
      await body
        .locator("#note")
        .evaluate((el) => el.getAnimations().length > 0),
    );
    await body.locator("#note a").press("Enter");
    assert(
      await body
        .locator("#ref")
        .evaluate((el) => el.getAnimations().length > 0),
    );
    await body.getByText("Missing").click();
    await body.getByRole("status").waitFor();
    assert.equal(
      await body.evaluate((el) => el.ownerDocument.URL),
      "about:srcdoc",
    );
    await body.getByText("Other chapter").click();
    await body.locator("h2").filter({hasText:"夏日"}).waitFor();
    assert(await body.locator("#note").evaluate(el=>el.getAnimations().length>0));
    await body.press("ArrowLeft");
    await body.locator("h2").filter({hasText:"春日"}).waitFor();
    await btn("横排").click();
    await page
      .frameLocator('iframe[title="EPUB 阅读器预览"]')
      .locator("html.horizontal .ts-block p")
      .first()
      .click({ position: { x: 12, y: 12 } });
    await assertFit();
    await page
      .locator(".flow-paragraph textarea")
      .nth(1)
      .fill(paragraph.repeat(2));
    await page.waitForFunction(() =>
      window.calls.includes("update_block_text"),
    );
    await btn("并排对照").click();
    await page.setViewportSize({ width: 1000, height: 670 });
    await assertFit();
    await btn("设置").click();
    for (const name of [
      "本地识别",
      "备份与恢复",
      "网络识别",
      "AI 辅助",
      "关于与更新",
      "排版与导出",
    ]) {
      await btn(name).click();
      await page
        .locator(".settings-window h2")
        .filter({ hasText: name })
        .waitFor();
    }
    await page.getByLabel("默认导出格式").selectOption("pdf");
    await btn("关闭设置").click();
    await btn("导出 文字 PDF").waitFor();
    await page.getByPlaceholder("搜索章节").fill("夏日");
    await page.locator(".toc-item button").first().click();
    await chapter("夏日");
    await btn("EN").click();
    await btn("Settings").click();
    for (const name of [
      "Reading & review",
      "Layout & export",
      "Local OCR",
      "Network OCR",
      "AI assistance",
      "Backup & restore",
      "About & updates",
    ]) {
      await btn(name).click();
      const modal = page.locator(".settings-window");
      await modal.locator("h2").filter({ hasText: name }).waitFor();
      assert.doesNotMatch(await modal.innerText(), /[一-龥]/);
      assert(
        await modal
          .locator(".settings-body")
          .evaluate((el) => el.scrollWidth <= el.clientWidth + 1),
        name,
      );
    }
    await btn("Close settings").click();
    await page.getByPlaceholder("Search chapters").waitFor();
    await btn("Settings").click();
    await page.keyboard.press("Escape");
    await btn("Settings").click();
    const box = await page
      .locator('button[title*="Switch Language"]')
      .boundingBox();
    await page.mouse.click(box.x + 2, box.y + 2);
    await page.locator(".settings-window").waitFor({ state: "hidden" });
    assert.equal(
      await page.evaluate(() => localStorage.getItem("telysta-locale")),
      "en",
    );
    await page.reload();
    await btn("Settings").click();
    await btn("Reading & review").waitFor();
    console.log(
      "PASS chapter navigation, repeat review, edit, resize, settings, export preference",
    );
  } finally {
    await browser.close();
  }
})();
