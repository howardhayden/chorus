// Optional real-browser checks. The test runner is installed separately so the
// app and its users do not need browser automation packages.
import assert from "node:assert/strict";
import test from "node:test";
import { chromium, webkit } from "../build/checks/node_modules/playwright/index.mjs";

const url = process.env.CHORUS_URL || "http://127.0.0.1:8874/";
for (const [engine, width, height, turns] of [
  [chromium, 1366, 850, 24],
  [webkit, 390, 844, 24],
  [webkit, 834, 1194, 1],
  [webkit, 667, 375, 1],
  [chromium, 320, 568, 1],
]) {
  test(`${engine.name()} · ${width}×${height} · ${url} · ${turns} turns`, async (t) => {
    const browser = await engine.launch();
    t.after(() => browser.close());
    const page = await browser.newPage({
      viewport: { width, height }, hasTouch: width < 1000, reducedMotion: "reduce",
    });
    page.setDefaultTimeout(15000);
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    page.on("request", (r) => {
      const allowed = new URL(url).origin + "/";
      if (!["GET", "HEAD"].includes(r.method())) errors.push(r.method() + " " + r.url());
      if (!r.url().startsWith(allowed) && !r.url().startsWith("data:")) errors.push(r.url());
    });
    const press = (selector) => page.locator(selector).first().click();
    const moduleResponse = page.waitForResponse((res) => res.url().endsWith(".wasm"));
    const response = await page.goto(url);
    assert.equal(response.status(), 200);
    assert.match(response.headers()["cache-control"] ?? "", /\bno-transform\b/);
    assert.doesNotMatch(await response.text(), /static\.cloudflareinsights\.com\/beacon\.min\.js/);
    const wasm = await moduleResponse;
    assert.equal(wasm.status(), 200);
    assert.match(wasm.headers()["content-type"], /^application\/wasm/);
    await page.locator("html[data-engine=wasm] #prelude-title").waitFor();
    await press(".prelude-actions button");
    const sizes = await page.locator(".room-tabs button, .rail-heading button, .rail-actions button")
      .evaluateAll((items) => items.map((item) => {
        const { width, height } = item.getBoundingClientRect();
        return Math.min(width, height);
      }));
    assert.equal(sizes.length, 9);
    assert(sizes.every((size) => size >= 44));
    assert.deepEqual(await page.evaluate(() => Object.keys(localStorage)), []);
    await press(".rail-actions button:has-text('Advance')");
    await press(".rail-heading button");
    for (let i = 0; i < 6; i++) {
      await page.locator(".room-tabs button").nth(i).click();
      await press(".invitation-action button");
    }
    let turn = 0;
    for (let i = 0; i < 80 && turn < turns; i++) {
      const seat = page.locator(".room-tabs button:has-text('WAITING ON YOU')").first();
      if (!await seat.count()) {
        await press(".rail-actions button:has-text('Advance')");
        continue;
      }
      await seat.click();
      await press(".choice:not(.is-locked)");
      turn++;
      await page.waitForFunction((n) => document.querySelector(".house-status").textContent.includes("TURN " + n + "/24"), turn);
      if (turn === 1) {
        await press("#header-privacy");
        await press("summary:has-text('Browser slots')");
        await press("button:has-text('Check local slots')");
        await press("button:has-text('Enable slot A')");
        await press('button[aria-label="Save current night to slot A"]');
        await press('button[aria-label="Load slot A"]');
        await page.locator("#house-title").waitFor();
      }
    }
    assert.equal(turn, turns);
    if (turn === 24) {
      await press(".rail-actions button:has-text('Whole-night')");
      await page.locator(".plain-concept-receipt").waitFor();
      await press("#header-notes");
      await page.locator("iframe").first().scrollIntoViewIfNeeded();
      await page.frameLocator("iframe[name=chorus-scholarly-frame]").locator("h1").first().waitFor({ state: "attached" });
      await press('button[aria-label="Close house file"]');
      await press('button:has-text("Replay whole night")');
      await page.locator("#house-title").waitFor();
    }
    assert.deepEqual(errors, []);
  });
}
