// Uses the same optional Playwright installation and server as browser.test.mjs.
import assert from "node:assert/strict";
import test from "node:test";
import { chromium, webkit } from "../build/checks/node_modules/playwright/index.mjs";

const url = process.env.CHORUS_URL || "http://127.0.0.1:8874/";
for (const engine of [chromium, webkit]) {
  test(`${engine.name()} · 390×844 · repeated Advance taps cannot regenerate a night`, async (t) => {
    const browser = await engine.launch();
    t.after(() => browser.close());
    const page = await browser.newPage({
      viewport: { width: 390, height: 844 }, hasTouch: true, reducedMotion: "reduce",
    });
    page.setDefaultTimeout(15000);
    const prompts = [];
    let acceptReset = false;
    page.on("dialog", async (dialog) => {
      prompts.push(dialog.type());
      if (acceptReset) await dialog.accept();
      else await dialog.dismiss();
    });

    await page.goto(url);
    await page.locator("html[data-engine=wasm] .prelude-actions button").tap();
    // In the opening night, Fare Pilot has an artifact ready at minute zero.
    await page.locator(".room-tabs button").filter({ hasText: "Fare Pilot" }).tap();
    await page.locator(".invitation-action button").tap();
    await page.locator(".choice:not(.is-locked)").first().tap();
    const status = page.locator(".house-status");
    await status.filter({ hasText: "TURN 1/24" }).waitFor({ state: "attached" });
    const advance = page.locator(".rail-actions button").filter({ hasText: "Advance" });
    const regenerate = page.locator(".rail-actions button").filter({ hasText: /regenerate/i });
    const box = await advance.boundingBox();
    assert.ok(box && await advance.isEnabled(), "the first decision leaves arrivals to advance to");

    // Keep tapping the original screen position even after the final arrival.
    // Locating Advance afresh for each tap would miss a reset moving underneath.
    const x = Math.round(box.x + box.width / 2);
    const y = Math.round(box.y + box.height / 2);
    for (let i = 0; i < 6 && await advance.isEnabled(); i++) {
      const before = await status.textContent();
      await page.touchscreen.tap(x, y);
      await page.waitForFunction((old) => document.querySelector(".house-status").textContent !== old, before);
      assert.equal(await advance.count(), 1, "Advance must never disappear under a finger");
    }
    assert.ok(await advance.isDisabled(), "Advance stays in place after the last arrival");
    assert.deepEqual(await advance.boundingBox(), box);
    const progress = await status.textContent();
    assert.match(progress, /TURN 1\/24/);
    await page.touchscreen.tap(x, y);
    await page.touchscreen.tap(x, y);
    assert.deepEqual(prompts, []);
    assert.equal(await status.textContent(), progress);

    await regenerate.tap();
    assert.deepEqual(prompts, ["confirm"]);
    assert.equal(await status.textContent(), progress);
    assert.ok(await advance.isDisabled());
    acceptReset = true;
    await regenerate.tap();
    assert.deepEqual(prompts, ["confirm", "confirm"]);
    await status.filter({ hasText: "TURN 0/24" }).waitFor({ state: "attached" });
    assert.deepEqual(await page.evaluate(() => Object.keys(localStorage)), []);
  });
}
