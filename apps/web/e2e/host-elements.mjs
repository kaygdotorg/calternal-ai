/**
 * Chat element checks invoked by `host-chat.mjs` against the same running `calternal-host`: day chip, grouped entries, the sending state, the agent entry with its provider mark and "asked by", tool-call cards
 * (finished, running, stopped), Stop and Send sharing one button, code blocks, quoting, the jump to the latest with its count, and nothing drawn outside the conversation's card at 1280 and 390 wide.
 */
import assert from "node:assert/strict";
import path from "node:path";
import { HOST_EVENT_WAIT_MS } from "./host-test-waits.mjs";

const TITLE = "Element check";
const chatRow = `[data-sidebar-body] [data-cid="calternal-chat.chats"] button:has-text("${TITLE}") >> nth=0`;
const wait = (page, selector, options = {}) => page.waitForSelector(selector, { timeout: HOST_EVENT_WAIT_MS, ...options });
const field = 'textarea[aria-label="Message"]';
const entry = (text) => `[data-record-anchor]:has([data-entry-text]:has-text("${text}"))`;

async function send(page, text) {
  await page.fill(field, text);
  await page.click('button[aria-label="Send"]');
}

async function askClaude(page) {
  await page.click('[data-slot-picker="harness"]');
  await page.getByRole("menuitem", { name: "Claude Code", exact: true }).click();
  await wait(page, '[data-asking="calternal-chat-claude-code"]');
}

/** Every bubble, code block, tool card and composer lies inside the conversation, and nothing there scrolls sideways except a code block. */
export async function assertInsideCard(page, label) {
  const faults = await page.evaluate(() => {
    const out = [];
    for (const page of document.querySelectorAll("[data-chat-page]")) {
      const box = page.getBoundingClientRect();
      const card = page.closest(".cv-wn")?.getBoundingClientRect() ?? box;
      for (const el of page.querySelectorAll(".bub, .eh, .meta, pre, [data-tool-calls], .mk time, form[aria-label='Composer'], .jb:not(.away)")) {
        const r = el.getBoundingClientRect();
        if (!r.width) continue;
        if (r.left < card.left - 0.5 || r.right > card.right + 0.5) out.push(`${el.className} leaves the card: ${r.left}-${r.right} in ${card.left}-${card.right}`);
        const bubble = el.closest(".bub");
        if (bubble && bubble !== el) {
          const b = bubble.getBoundingClientRect();
          if (r.left < b.left - 0.5 || r.right > b.right + 0.5) out.push(`${el.className} leaves its bubble`);
        }
      }
      const list = page.querySelector(".tr");
      if (list && list.scrollWidth > list.clientWidth + 1) out.push(`the list scrolls sideways: ${list.scrollWidth} > ${list.clientWidth}`);
    }
    return out;
  });
  assert.deepEqual(faults, [], `${label}: content stays inside its card`);
}

const atEnd = (page) => page.evaluate(() => {
  const list = document.querySelector("[data-chat-page] .tr");
  return list.scrollHeight - list.scrollTop - list.clientHeight < 40;
});

/** Drives the elements on desktop `a`, with a second tab of the same session as the other reader, and on the signed-in narrow `phone`. */
export async function verifyChatElements(a, phone, origin, shotDir) {
  const page = a.page;
  const other = await a.context.newPage();
  await other.setViewportSize({ width: 1280, height: 800 });
  await other.goto(`${origin}/host`);
  const b = { page: other };
  if ((await page.evaluate(() => document.documentElement.getAttribute("data-scheme"))) !== "light") {
    await page.click("[data-profile]");
    await page.getByRole("menuitem", { name: "Light appearance", exact: true }).click();
  }
  await page.click('[data-sidebar-body] [data-cid="calternal-chat.chats"] .tog');
  await page.click('[data-canvas] button:has-text("New Chat")');
  await page.fill('input[name="title"]', TITLE);
  await page.click('button:has-text("Create Chat")');
  await wait(page, `[data-open-title]:has-text("${TITLE}")`);
  await wait(page, '[data-chat-page] p:has-text("No messages yet.")');
  const composer = await page.evaluate(() => {
    const form = document.querySelector("[data-chat-page] form");
    const box = form.getBoundingClientRect();
    return [...form.querySelectorAll("textarea, button.ask-b, button.send")].every((el) => {
      const r = el.getBoundingClientRect();
      return r.top >= box.top - 0.5 && r.bottom <= box.bottom + 0.5;
    });
  });
  assert.equal(composer, true, "the composer holds its field and buttons");
  assert.equal(await page.locator('button[aria-label="Send"]').isDisabled(), true, "nothing to send yet");

  // The sending state: hold the call, see the outlined entry, release it, and see the same entry become the stored message.
  let release;
  const held = new Promise((resolve) => (release = resolve));
  await page.route("**/v1/spaces/*/call", async (route) => {
    if (route.request().postData()?.includes('"calternal-chat.chats.send"')) await held;
    await route.continue();
  });
  await send(page, "Plain words\nwith `inline code` on a second line");
  await wait(page, '[data-pending-entry].queued [data-entry-state]:text-is("Sending…")');
  assert.equal(await page.locator(field).inputValue(), "", "the field empties at once");
  await page.evaluate(() => (window.__sendingEntry = document.querySelector("[data-pending-entry]")));
  await page.screenshot({ path: path.join(shotDir, "elements-sending-1280-light.png") });
  release();
  await wait(page, entry("Plain words"));
  await wait(page, "[data-pending-entry]", { state: "detached" });
  await page.unroute("**/v1/spaces/*/call");
  assert.equal(
    await page.evaluate(() => window.__sendingEntry.isConnected && window.__sendingEntry.hasAttribute("data-record-anchor")),
    true,
    "the waiting entry turns into the stored message in place",
  );
  assert.equal(await page.locator(`${entry("Plain words")} code.ic:text-is("inline code")`).count(), 1);
  assert.equal(await page.locator(`${entry("Plain words")}.own .eh`).count(), 0, "your own entry has no name above it");
  assert.match(await page.locator("[data-chat-page] .mk time").first().innerText(), /^[A-Z][a-z]+day \d{1,2} [A-Z][a-z]+$/);
  assert.match(await page.locator(`${entry("Plain words")} .meta time`).innerText(), /^\d{2}:\d{2}$/);

  // Grouping and a code block.
  await send(page, "A block:\n\n```sh\nnpm install --save-dev a-package-with-a-rather-long-name@4.1.2 && npm audit --omit=dev # found 0 vulnerabilities\n```");
  await wait(page, `${entry("A block:")} pre.c`);
  assert.equal(await page.locator(`${entry("A block:")}.own:not(.first)`).count(), 1, "a second message within five minutes joins the group");
  assert.equal(await page.locator(`${entry("Plain words")}.own:not(.last)`).count(), 1);

  // Quote: from the message's menu into the composer, then drawn in the sent entry.
  await page.locator(entry("Plain words")).locator(".bub").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Quote", exact: true }).click();
  await wait(page, "[data-composer-quote]");
  await send(page, "Answering that.");
  await wait(page, `${entry("Answering that.")} [data-quote]:has-text("Ada"):has-text("Plain words with inline code")`);
  await wait(page, "[data-composer-quote]", { state: "detached" });

  // Copy puts the message's own text on the clipboard.
  await a.context.grantPermissions(["clipboard-read", "clipboard-write"], { origin });
  await page.locator(entry("Answering that.")).locator(".bub").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Copy", exact: true }).click();
  await page.waitForFunction(async () => (await navigator.clipboard.readText()) === "Answering that.");

  // A finished run with tool steps: provider mark, who asked, the card folded, then opened.
  await askClaude(page);
  await send(page, "tools: inspect the notes");
  assert.equal(await page.getAttribute('[data-slot-picker="harness"]', "data-selected-filler"), "", "the choice of agent lasts one message");
  const reply = entry("Echo: tools: inspect the notes");
  await wait(page, `${reply} [data-tool-calls][data-running="false"]`);
  await wait(page, "[data-stream-run]", { state: "detached" });
  assert.equal(await page.locator(`${reply} .eh [role="img"][data-p="claude"]`).count(), 1, "the agent entry carries its provider's mark");
  assert.equal(await page.locator(`${reply} .eh .ask:text-is("asked by Ada")`).count(), 1);
  const card = page.locator(`${reply} [data-tool-calls]`);
  assert.match(await card.locator("button[aria-expanded]").innerText(), /Used 2 tools, 1 failed/);
  assert.equal(await card.locator("button[aria-expanded]").getAttribute("aria-expanded"), "false", "a finished card folds");
  await card.locator("button[aria-expanded]").click();
  await wait(page, `${reply} [data-tool-call="Read"][data-tool-state="done"]:has-text("Read /work/notes.md"):has-text("11 B")`);
  await wait(page, `${reply} [data-tool-call="Bash"][data-tool-state="failed"]:has-text("failed")`);
  await page.waitForTimeout(350);
  await assertInsideCard(page, "desktop, finished reply");
  await page.screenshot({ path: path.join(shotDir, "elements-tools-1280-light.png") });

  // A running step: the card is open, Stop and Send share the button, and Stop marks the step stopped.
  await askClaude(page);
  await send(page, "hold: tools while running");
  const live = '[data-stream-run][data-run-state="streaming"]';
  await wait(page, `${live} [data-tool-calls][data-running="true"] [data-tool-call="Bash"][data-tool-state="running"]`);
  await wait(page, `${live} [data-entry-text]:has-text("Echo: hold: tools while running")`);
  await wait(page, 'button.send.stop[aria-label="Stop"]:not([disabled])');
  await page.fill(field, "a plain message while it runs");
  assert.equal(await page.locator('button[aria-label="Stop"]').count(), 0, "with something to send the button sends");
  assert.equal(await page.locator('button[aria-label="Send"]').isDisabled(), false);
  await askClaude(page);
  await wait(page, 'button.send.stop[aria-label="Stop"]'); // a second run is not started over the first
  await page.click('button[aria-label="Do not ask an agent"]');
  await page.fill(field, "");
  await page.waitForTimeout(350);
  await assertInsideCard(page, "desktop, running reply");
  await page.screenshot({ path: path.join(shotDir, "elements-running-1280-light.png") });
  await page.click('button[aria-label="Stop"]');
  await wait(page, '[data-stream-run][data-run-state="stopped"] [data-tool-calls][data-running="false"]');
  await page.locator("[data-stream-run] [data-tool-calls] button[aria-expanded]").click();
  await wait(page, '[data-stream-run] [data-tool-call="Bash"][data-tool-state="stopped"]');
  await page.click('[data-stream-run] button:has-text("Dismiss")');
  await wait(page, "[data-stream-run]", { state: "detached" });

  // Jump to the latest: another desktop reads further up while an agent's reply arrives.
  for (let i = 1; i <= 12; i++) {
    await send(page, `Filler ${i}`);
    await wait(page, entry(`Filler ${i}`));
  }
  await b.page.click(chatRow);
  await wait(b.page, entry("Filler 12"));
  await b.page.waitForTimeout(400);
  assert.equal(await atEnd(b.page), true, "a conversation opens at its end");
  assert.equal(await b.page.locator(".jb.away").count(), 1, "no jump button at the end");
  await b.page.evaluate(() => (document.querySelector("[data-chat-page] .tr").scrollTop = 0));
  await wait(b.page, 'button.jb:not(.away)[aria-label="Jump to the latest"]');
  await askClaude(page);
  await send(page, "A reply to count");
  await wait(b.page, 'button.jb:not(.away)[aria-label="Jump to the latest, 1 new"]');
  assert.equal(await atEnd(b.page), false, "nothing moves under a reader");
  await b.page.waitForTimeout(300);
  await b.page.screenshot({ path: path.join(shotDir, "elements-jump-1280-light.png") });
  await b.page.click("button.jb:not(.away)");
  await wait(b.page, ".jb.away", { state: "attached" });
  await b.page.waitForFunction(() => {
    const list = document.querySelector("[data-chat-page] .tr");
    return list.scrollHeight - list.scrollTop - list.clientHeight < 2;
  });
  await wait(page, entry("Echo: A reply to count"));
  assert.equal(await atEnd(page), true, "the sender stays at the end while the reply grows");

  // The same conversation on a phone.
  await phone.page.evaluate(() => sessionStorage.clear());
  await phone.page.goto(`${origin}/host?scheme=light`);
  await wait(phone.page, chatRow.replace(" >> nth=0", ""));
  await phone.page.click(chatRow);
  await wait(phone.page, entry("Echo: A reply to count"));
  await phone.page.waitForTimeout(500);
  await assertInsideCard(phone.page, "phone");
  await phone.page.screenshot({ path: path.join(shotDir, "elements-390-light.png") });
  await phone.page.evaluate(() => (document.querySelector("[data-chat-page] .tr").scrollTop = 0));
  await phone.page.waitForTimeout(400);
  await assertInsideCard(phone.page, "phone, top");
  await phone.page.screenshot({ path: path.join(shotDir, "elements-top-390-light.png") });
  const savedTools = `${reply} [data-tool-calls][data-running="false"]`;
  await wait(phone.page, savedTools);
  await phone.page.reload();
  await wait(phone.page, savedTools);
  await phone.page.locator(`${savedTools} button[aria-expanded]`).click();
  await wait(phone.page, `${savedTools} [data-tool-call="Read"][data-tool-state="done"]:has-text("11 B")`);
  await wait(phone.page, `${savedTools} [data-tool-call="Bash"][data-tool-state="failed"]`);
  await other.close();
  await showcase(page, phone.page, origin, shotDir);
}

async function setScheme(page, scheme) {
  if ((await page.evaluate(() => document.documentElement.getAttribute("data-scheme"))) === scheme) return;
  await page.click("[data-profile]");
  await page.getByRole("menuitem", { name: scheme === "dark" ? "Dark appearance" : "Light appearance", exact: true }).click();
}

/** One conversation holding what the mockup's Chat shows, for the side-by-side screenshots at 1280 and 390, light and dark. */
async function showcase(page, phone, origin, shotDir) {
  const title = "Dependency audit";
  await page.click('[data-sidebar-body] [data-cid="calternal-chat.chats"] .tog');
  await page.click('[data-canvas] button:has-text("New Chat")');
  await page.fill('input[name="title"]', title);
  await page.click('button:has-text("Create Chat")');
  await wait(page, `[data-open-title]:has-text("${title}")`);
  await send(page, "Morning! Did the dependency audit finish overnight?");
  await wait(page, entry("Morning!"));
  await send(page, "It finished at 6. Three advisories, all in dev dependencies, none reachable from the app.");
  await wait(page, entry("It finished at 6."));
  await page.locator(entry("It finished at 6.")).locator(".bub").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Quote", exact: true }).click();
  await askClaude(page);
  await send(page, "tools: summarise them for the release notes and check `npm audit` again:\n\n```sh\nnpm install --save-dev eslint-plugin-x@4.1.2\nnpm audit --omit=dev   # found 0 vulnerabilities\n```");
  const reply = entry("Echo: tools: summarise");
  await wait(page, reply);
  await wait(page, "[data-stream-run]", { state: "detached" });
  await page.locator(`${reply} [data-tool-calls] button[aria-expanded]`).click();
  let release;
  const held = new Promise((resolve) => (release = resolve));
  await page.route("**/v1/spaces/*/call", async (route) => {
    if (route.request().postData()?.includes('"calternal-chat.chats.send"')) await held;
    await route.continue();
  });
  await send(page, "Merging the fix now.");
  await wait(page, "[data-pending-entry]");
  for (const scheme of ["light", "dark"]) {
    await setScheme(page, scheme);
    await page.mouse.move(0, 0);
    await page.waitForTimeout(600);
    await assertInsideCard(page, `showcase 1280 ${scheme}`);
    await page.screenshot({ path: path.join(shotDir, `elements-chat-1280-${scheme}.png`) });
  }
  await setScheme(page, "light");
  release();
  await wait(page, entry("Merging the fix now."));
  await page.unroute("**/v1/spaces/*/call");

  // The narrow screen as a touch screen: touch sizes, a hold on a bubble opens its menu, and the composer's targets are 44 px.
  const touch = await phone.context().newCDPSession(phone);
  await touch.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  for (const scheme of ["light", "dark"]) {
    await phone.evaluate(() => sessionStorage.clear());
    await phone.goto(`${origin}/host?scheme=${scheme}`);
    const row = `[data-sidebar-body] [data-cid="calternal-chat.chats"] button:has-text("${title}")`;
    await wait(phone, row);
    await phone.waitForTimeout(500);
    await phone.screenshot({ path: path.join(shotDir, `elements-list-390-${scheme}.png`) });
    await phone.click(row);
    await wait(phone, entry("Merging the fix now."));
    await phone.waitForTimeout(600);
    await assertInsideCard(phone, `showcase 390 ${scheme}`);
    await phone.screenshot({ path: path.join(shotDir, `elements-chat-390-${scheme}.png`) });
  }
  for (const selector of ["button.send", "button.ask-b", 'textarea[aria-label="Message"]']) {
    const box = await phone.locator(selector).boundingBox();
    assert.ok(box.height >= 43.5, `${selector} is a 44 px touch target, got ${box.height}`);
  }
  const bubble = await phone.locator(`${entry("Merging the fix now.")} .bub`).boundingBox();
  const point = { x: bubble.x + bubble.width / 2, y: bubble.y + bubble.height / 2 };
  await touch.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [point] });
  await phone.waitForTimeout(800);
  await touch.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  await phone.getByRole("menuitem", { name: "Quote", exact: true }).click();
  await wait(phone, '[data-composer-quote]:has-text("Merging the fix now.")');
  await phone.waitForTimeout(400);
  await assertInsideCard(phone, "touch, quoting");
  await phone.screenshot({ path: path.join(shotDir, "elements-quote-390-dark.png") });
  await phone.click('button[aria-label="Remove quote"]');
  await wait(phone, "[data-composer-quote]", { state: "detached" });
  await touch.send("Emulation.setTouchEmulationEnabled", { enabled: false });
}
