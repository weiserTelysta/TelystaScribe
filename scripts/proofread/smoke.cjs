// Requires npm --prefix web run build, Playwright on NODE_PATH and local Chrome.
const { chromium } = require("playwright");
const esbuild = require("../../web/node_modules/esbuild");
const fs = require("fs"),
  path = require("path");
const dist = path.resolve(__dirname, "../../web/dist/assets/");
const bundle = esbuild.buildSync({
  entryPoints: [path.join(__dirname, "fixture.tsx")],
  nodePaths: [path.resolve(__dirname, "../../web/node_modules")],
  bundle: true,
  jsx: "automatic",
  write: false,
}).outputFiles[0].text;
const css = fs.readFileSync(dist + path.sep + fs.readdirSync(dist).find((x) => x.endsWith(".css")), "utf8");
(async () => {
  const b = await chromium.launch({ channel: "chrome", headless: true });
  const page = await b.newPage({ viewport: { width: 1340, height: 820 } });
  page.setDefaultTimeout(3000);
  page.on("console", (m) => console.log(m.text().slice(0, 130)));
  page.on("pageerror", (e) => {
    console.error(e.message);
    process.exitCode = 1;
  });
  try {
    await page.route("http://scribe.test/**", (r) =>
      r.request().url().endsWith(".png")
        ? r.fulfill({
            contentType: "image/svg+xml",
            body: '<svg xmlns="http://www.w3.org/2000/svg" width="550" height="800"><rect width="100%" height="100%" fill="white"/></svg>',
          })
        : r.fulfill({
            contentType: "text/html",
            body:
              '<!DOCTYPE html><meta charset=utf-8><div id="root" style="height:100vh"></div><style>' +
              css +
              "</style>",
          }),
    );
    await page.goto("http://scribe.test/");
    await page.addScriptTag({ content: bundle });
    const assert = require("node:assert/strict");
    await page.getByText("青夭", { exact: true }).waitFor();
    assert.equal(await page.getByText("青天", { exact: true }).count(), 0);
    await page.getByText("青夭", { exact: true }).click();
    await page.getByText("青天", { exact: true }).waitFor();
    console.log("normal mode: one mark expands");
    await page.getByText("集中校对", { exact: true }).click();
    await page.getByText("青天", { exact: true }).waitFor();
    await page.keyboard.press("j");
    await page.waitForTimeout(250);

    await page.getByText("青天", { exact: true }).click();
    await page.locator("textarea").first().waitFor();
    await page.getByText("撤销", { exact: true }).first().click();
    await page.getByText("青夭", { exact: true }).click();
    await page.waitForTimeout(150);
    await page.keyboard.press("ArrowRight");
    await page.waitForTimeout(240);
    console.log(
      "events",
      await page.evaluate(() => window.flags),
      "page2",
      await page.locator("textarea").first().inputValue(),
    );
    assert.deepEqual(await page.evaluate(() => window.flags), ["accept", "undo", "retain"]);
    const edit = page.locator("textarea").first();
    assert.equal(await edit.inputValue(), "第二页");
    await edit.click();
    await page.keyboard.press("ArrowLeft");
    await page.waitForTimeout(200);
    assert.equal(await edit.inputValue(), "第二页");
    await edit.dispatchEvent("wheel", { deltaY: -38, bubbles: true });
    await page.waitForTimeout(80);
    assert.equal(await edit.inputValue(), "第二页");
    await edit.dispatchEvent("wheel", { deltaY: -140, bubbles: true });
    await page.waitForTimeout(365);
    assert.match(await edit.inputValue(), /碧海青夭/);
    await page.evaluate(() => {
      localStorage.setItem("scribe.shortcut.next", "n");
      document.activeElement.blur();
    });
    await page.keyboard.press("n");
    await page.waitForTimeout(340);
    assert.equal(await edit.inputValue(), "第二页");
    await page.locator('[title="仅电子书阅读器实时预览"],[aria-label="仅电子书阅读器实时预览"]').first().click();
    const frame=page.frameLocator('iframe[title="本页阅读器实时预览"]');
    await frame.locator("sup").click();
    assert(await frame.locator("#note").evaluate(el=>el.getAnimations().length>0));
    await frame.locator("#note a").click();
    assert.equal(await frame.locator("#ref").evaluate(el=>el.ownerDocument.URL),"about:srcdoc");
    console.log("PASS note jumps and return");
    console.log("PASS editor keys, edge threshold, custom binding");
  } catch (e) {
    console.log(e.message.slice(0, 480));
    process.exitCode = 1;
  } finally {
    await b.close();
  }
})();
