/**
 * The Owner's approval screen for a harness program, invoked by `host-chat.mjs` against the same running `calternal-host`: offered under "Ask an agent", shows the program, the runner image and what it can
 * reach, Decline applies nothing, an expired review is read again, and Approve makes the agent askable without the browser console.
 */
import assert from "node:assert/strict";
import path from "node:path";
import { HOST_EVENT_WAIT_MS } from "./host-test-waits.mjs";
import { slot } from "./host-run-log.mjs";

const wait = (page, selector, options = {}) => page.waitForSelector(selector, { timeout: HOST_EVENT_WAIT_MS, ...options });
const picker = '[data-slot-picker="harness"]';
const sheet = `[data-approval="${slot.filler}"]`;

const call = (page, space, name, input) =>
  page.evaluate(async ({ space, name, input }) => {
    const response = await fetch(`/v1/spaces/${space}/call`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ call: name, input }) });
    if (!response.ok) throw new Error(`${name} failed with HTTP ${response.status}`);
    return (await response.json()).result;
  }, { space, name, input });

const installed = async (page, space) => (await call(page, space, "s.plugins.list", {})).plugins.find((p) => p.id === slot.filler).installed;

async function openReview(page) {
  await page.click(picker);
  await page.getByRole("menuitem", { name: /^Review Claude Code/ }).click();
  await wait(page, `${sheet} [data-approval-program]`);
}

async function inside(page) {
  const faults = await page.evaluate((selector) => {
    const body = document.querySelector(selector);
    const surface = body.closest('[role="dialog"]').getBoundingClientRect();
    return [...body.querySelectorAll("h2, p, li, code, .card, button")]
      .filter((el) => { const r = el.getBoundingClientRect(); return r.width && (r.left < surface.left - 0.5 || r.right > surface.right + 0.5); })
      .map((el) => el.textContent.slice(0, 60));
  }, sheet);
  assert.deepEqual(faults, [], "the approval sheet's content stays inside it");
}

/** Drives the approval on the open chat of `page`; leaves the harness approved. */
export async function verifyApproval(page, space, shotDir) {
  await wait(page, picker);
  await page.click(picker);
  await page.getByRole("menuitem", { name: /^Review Claude Code.*Needs your approval/ }).waitFor();
  assert.equal(await page.getByRole("menuitem", { name: "Claude Code", exact: true }).count(), 0, "an unapproved agent cannot be asked");
  await page.keyboard.press("Escape");

  const review = await call(page, space, "s.plugins.inspect", { plugin: slot.filler });
  assert.deepEqual(review.requested.reads, ["calternal-chat-claude-code.runs", "calternal-chat.chats"]);
  assert.deepEqual(review.requested.writes, ["calternal-chat.chats.send"]);
  assert.deepEqual(review.requested.slots, ["calternal-chat:harness"]);
  await openReview(page);
  const text = await page.locator(sheet).innerText();
  assert.match(text, /Approve Claude Code\?/);
  assert.match(text, /sends the chat text it may read to Anthropic/);
  assert.match(text, /calternal-provider-claude-code/);
  assert.match(text, /Shipped with the plugin: programs\/calternal-provider-claude-code/);
  assert.equal((await page.locator(`${sheet} [data-approval-image] code`).innerText()).trim(), review.requested.runnerImage);
  assert.match(text, /any public internet address over HTTPS/);
  assert.match(text, /Private and local networks are blocked/);
  assert.match(text, /sends data nowhere/);
  assert.match(text, /Reads in the session: .*calternal-chat\.chats/);
  assert.match(text, /Writes in the session: calternal-chat.chats.send/);
  assert.match(text, /Fills: calternal-chat:harness/);
  await page.waitForTimeout(400);
  await inside(page);
  await page.screenshot({ path: path.join(shotDir, "approval-1280-light.png") });

  // Decline applies nothing, and the review is still offered.
  await page.click(`${sheet} button:has-text("Decline")`);
  await wait(page, sheet, { state: "detached" });
  assert.equal(await installed(page, space), false, "Decline approves nothing");

  const size = page.viewportSize();
  await page.setViewportSize({ width: 390, height: 844 });
  await openReview(page);
  await page.waitForTimeout(450);
  await inside(page);
  await page.screenshot({ path: path.join(shotDir, "approval-390-light.png") });
  await page.click(`${sheet} button:has-text("Decline")`);
  await wait(page, sheet, { state: "detached" });
  await page.setViewportSize(size);

  // A review that has expired is read again and asked again.
  await openReview(page);
  let refused = false;
  await page.route("**/v1/spaces/*/call", async (route) => {
    if (!refused && route.request().postData()?.includes('"s.plugins.apply"')) {
      refused = true;
      return route.fulfill({ status: 409, contentType: "application/json", body: JSON.stringify({ error: { code: "conflict", message: "Review this plugin again before applying it.", next: "Read it again." } }) });
    }
    await route.continue();
  });
  await page.click(`${sheet} button:has-text("Approve")`);
  await wait(page, `${sheet} :text("Review this plugin again before applying it.") >> nth=0`);
  assert.equal(await installed(page, space), false);
  await wait(page, `${sheet} [data-approval-program]`);
  await page.click(`${sheet} button:has-text("Approve")`);
  await wait(page, sheet, { state: "detached" });
  await page.unroute("**/v1/spaces/*/call");
  assert.equal(await installed(page, space), true);

  // The agent can now be asked, and nothing waits.
  await page.waitForTimeout(300);
  await page.click(picker);
  await page.getByRole("menuitem", { name: "Claude Code", exact: true }).waitFor();
  await page.getByRole("menuitem", { name: /^Review Claude Code/ }).waitFor({ state: "detached" });
  await page.keyboard.press("Escape");
}
