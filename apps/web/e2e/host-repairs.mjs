#!/usr/bin/env node
/**
 * End-to-end Chromium regression suite for review 4 browser client repairs:
 * - R4-3: Edit waits for item detail; submits only changed fields, explicitly edited body, and loaded `base` version.
 * - R4-7: Multi-group item membership and collision-free typed group keys (`false` vs `"false"`).
 * - R4-10: Board move calls declared `set` operation; neutral declared primary action labels; empty optional boolean != No.
 * - R4-11: Exact declared table columns; neutral row heading; empty add forms stay empty.
 * - R4-13: Restricted `change` writable fields; `base` on `perform` for `together` fields; coded `choice` & `list(number)`.
 * - R4-15: Named-total errors displayed beside the named total.
 * - R4-16: Outside records rendered explicitly; Quote offered only when valid anchor + verified excerpt exist.
 * - R4-18: BoardShell drag cleanup on unmount restores previous `userSelect` style.
 * - Send retry: One request key per send gesture, keeping both key and selected quote across retries.
 *
 * Runs against the built `@calternal/web` `/host` bundle backed by an in-process mock HTTP/WS server
 * so every declaration shape and error/timing edge case is exercised deterministically in Chromium.
 */
import assert from "node:assert/strict";
import { once } from "node:events";
import { createServer as httpServer } from "node:http";
import { createServer as tcpServer } from "node:net";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";
import { preview } from "vite";
import { WebSocketServer } from "ws";

const WEB = fileURLToPath(new URL("../", import.meta.url));
const SPACE = "00000000-0000-7000-8000-000000000001";
const ACCOUNT = "00000000-0000-7000-8000-000000000002";

const ITEM_DETAIL = "00000000-0000-7000-8000-000000000101";
const ITEM_DUAL = "00000000-0000-7000-8000-000000000102";
const ITEM_BOOL_F = "00000000-0000-7000-8000-000000000103";
const ITEM_STR_F = "00000000-0000-7000-8000-000000000104";
const ITEM_FLAG_NONE = "00000000-0000-7000-8000-000000000105";
const ITEM_FLAG_NO = "00000000-0000-7000-8000-000000000106";
const ITEM_FLAG_YES = "00000000-0000-7000-8000-000000000107";
const ITEM_RESTRICTED = "00000000-0000-7000-8000-000000000108";
const ITEM_REC = "00000000-0000-7000-8000-000000000109";

const DECLARATIONS = {
  space: SPACE,
  plugins: [
    {
      id: "alpha-app",
      name: "Alpha",
      icon: "apps",
      version: "1.0.0",
      description: "Test plugin",
      slots: {
        composer: {
          name: "composer",
          label: "Write entry",
          cardinality: "single",
          gives: "operation",
          recommended: "alpha-app",
          pickedBy: "space",
          inputOperation: null,
          composer: { text: "text", draft: "draft", quote: "quote" },
          fillers: [{ plugin: "alpha-app", kind: "operation", target: "logs.post", label: "Post" }],
        },
      },
      fills: {},
      kinds: {
        work: {
          id: "work",
          qualified: "alpha-app.work",
          plugin: "alpha-app",
          name: "Entry",
          folder: "Entries",
          editable: "outside",
          fields: {
            due: { name: "due", type: "date", required: false, computed: false },
            label: { name: "label", type: "text", required: true, computed: false },
            stage: { name: "stage", type: "choice(open, done)", choices: ["open", "done"], required: false, computed: false },
            finished: { name: "finished", type: "time", required: false, computed: false },
            flag: { name: "flag", type: "yes/no", required: false, computed: false },
            band: { name: "band", type: "text", required: false, computed: false },
            step: { name: "step", type: "number", required: false, computed: false },
          },
          records: {},
          state: {},
          row: ["label"],
          page: [{ kind: "field", name: "label" }, { kind: "field", name: "due" }, { kind: "body" }],
          search: ["label"],
          together: [["band", "step"]],
          operations: {
            add: { name: "add", form: "add", fields: [], inputs: {}, placement: [] },
            change: { name: "change", form: "change", fields: [], inputs: {}, placement: [] },
            complete: {
              name: "complete",
              form: "set",
              fields: [],
              assignments: [
                { target: "stage", value: "done" },
                { target: "finished", computed: true },
              ],
              inputs: {},
              placement: ["primary"],
            },
            schedule: {
              name: "schedule",
              form: "set",
              fields: [],
              assignments: [{ target: "due", value: "ask", ask: true }],
              inputs: {},
              placement: ["primary"],
            },
            bump: {
              name: "bump",
              form: "set",
              fields: [],
              assignments: [{ target: "step", value: 2 }],
              inputs: {},
              placement: ["menu"],
            },
            score: {
              name: "score",
              form: "code",
              fields: [],
              inputs: {
                item: { name: "item", type: "link(work)", required: true },
                mode: { name: "mode", type: "choice(alpha, beta)", choices: ["alpha", "beta"], required: true },
                scores: { name: "scores", type: "list(number)", itemType: "number", required: true },
              },
              placement: ["menu"],
            },
          },
        },
        narrow_edit: {
          id: "narrow_edit",
          qualified: "alpha-app.narrow_edit",
          plugin: "alpha-app",
          name: "Limited",
          folder: "Limited",
          editable: "operations",
          fields: {
            label: { name: "label", type: "text", required: true, computed: false },
            extra: { name: "extra", type: "text", required: false, computed: false },
          },
          records: {},
          state: {},
          row: ["label"],
          page: [{ kind: "field", name: "label" }, { kind: "field", name: "extra" }, { kind: "body" }],
          operations: {
            change: { name: "change", form: "change", fields: ["label"], inputs: {}, placement: [] },
          },
        },
        logs: {
          id: "logs",
          qualified: "alpha-app.logs",
          plugin: "alpha-app",
          name: "Log",
          folder: "Logs",
          editable: "operations",
          fields: {
            label: { name: "label", type: "text", required: true, computed: false },
          },
          records: {
            quote: { name: "quote", type: "link(logs.records)", required: false },
          },
          state: {
            draft: { name: "draft", type: "text", required: false },
          },
          row: ["label"],
          page: [{ kind: "records" }],
          operations: {
            post: {
              name: "post",
              form: "code",
              fields: [],
              inputs: {
                item: { name: "item", type: "link(logs)", required: true },
                text: { name: "text", type: "long text", required: true },
                quote: { name: "quote", type: "link(logs.records)", required: false },
              },
              placement: [],
            },
          },
        },
      },
      collections: {
        table_board: {
          id: "table_board",
          qualified: "alpha-app.table_board",
          plugin: "alpha-app",
          title: "Table & Board",
          from: "alpha-app.work",
          sort: [],
          views: [
            { type: "table", columns: ["due", "label"] },
            { type: "board", columns: ["stage"] },
            { type: "board", columns: ["flag"] },
          ],
          grouped: false,
          totals: [],
          namedTotals: ["ratio"],
        },
        grouped: {
          id: "grouped",
          qualified: "alpha-app.grouped",
          plugin: "alpha-app",
          title: "Grouped",
          from: "alpha-app.work",
          sort: [],
          views: [{ type: "list", columns: ["label"] }],
          grouped: true,
          totals: [],
          namedTotals: [],
        },
        limited: {
          id: "limited",
          qualified: "alpha-app.limited",
          plugin: "alpha-app",
          title: "Limited",
          from: "alpha-app.narrow_edit",
          sort: [],
          views: [{ type: "list", columns: ["label"] }],
          grouped: false,
          totals: [],
          namedTotals: [],
        },
        logs: {
          id: "logs",
          qualified: "alpha-app.logs",
          plugin: "alpha-app",
          title: "Logs",
          from: "alpha-app.logs",
          sort: [],
          views: [{ type: "list", columns: ["label"] }],
          grouped: false,
          totals: [],
          namedTotals: [],
        },
      },
      sidebars: {
        main: {
          id: "main",
          plugin: "alpha-app",
          title: "Alpha",
          entries: [
            { type: "collection", title: "Table & Board", collection: "alpha-app.table_board" },
            { type: "collection", title: "Grouped", collection: "alpha-app.grouped" },
            { type: "collection", title: "Limited", collection: "alpha-app.limited" },
            { type: "collection", title: "Logs", collection: "alpha-app.logs" },
          ],
        },
      },
    },
  ],
};

async function port() {
  const probe = tcpServer().listen(0, "127.0.0.1");
  await once(probe, "listening");
  const p = probe.address().port;
  await new Promise((r) => probe.close(r));
  return p;
}

const calls = [];
let releaseReadDetail;
let readDetailGate = new Promise((r) => (releaseReadDetail = r));
let failNextPost = true;

const apiPort = await port();
const webPort = await port();
const origin = `http://localhost:${webPort}`;

const apiServer = httpServer(async (req, res) => {
  if (req.url === "/v1/auth/status") {
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify({ setup: false, session: { account: ACCOUNT, name: "Ada", space: SPACE } }));
    return;
  }
  if (req.url === `/v1/spaces/${SPACE}/call` && req.method === "POST") {
    let raw = "";
    for await (const chunk of req) raw += chunk;
    const body = JSON.parse(raw);
    calls.push(body);
    if (body.call === "s.declarations") {
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ result: DECLARATIONS }));
      return;
    }
    if (body.call === "s.read") {
      if (body.input?.item === ITEM_DETAIL) {
        await readDetailGate;
        res.writeHead(200, { "content-type": "application/json" });
        res.end(
          JSON.stringify({
            result: {
              id: ITEM_DETAIL,
              kind: "alpha-app.work",
              fields: { label: "Alpha", due: "2026-12-05", stage: "open", band: "x", step: 1 },
              computed: {},
              state: {},
              when: { complete: true, schedule: true, bump: true, score: true },
              body: "Keep this body intact",
              records: [],
              version: 4,
            },
          }),
        );
        return;
      }
      if (body.input?.item === ITEM_RESTRICTED) {
        res.writeHead(200, { "content-type": "application/json" });
        res.end(
          JSON.stringify({
            result: {
              id: ITEM_RESTRICTED,
              kind: "alpha-app.narrow_edit",
              fields: { label: "Only label", extra: "Read only" },
              computed: {},
              state: {},
              when: {},
              body: "Restricted body",
              records: [],
              version: 2,
            },
          }),
        );
        return;
      }
    }
    if (body.call === "alpha-app.logs.post") {
      if (failNextPost) {
        failNextPost = false;
        res.writeHead(503, { "content-type": "application/json" });
        res.end(JSON.stringify({ error: { code: "unavailable", message: "Temporary failure.", next: "Retry." } }));
        return;
      }
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ result: { changes: [{ id: ITEM_REC, version: 2, anchor: "r3" }] } }));
      return;
    }
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify({ result: { changes: [{ id: "00000000-0000-7000-8000-000000000999", version: 1 }] } }));
    return;
  }
  res.writeHead(404);
  res.end();
});

const wss = new WebSocketServer({ server: apiServer });
wss.on("connection", (ws) => {
  ws.send(JSON.stringify({ type: "ready", account: ACCOUNT, space: SPACE }));
  ws.on("message", (raw) => {
    const msg = JSON.parse(String(raw));
    if (msg.type !== "subscribe") return;
    if (msg.query?.collection === "alpha-app.table_board") {
      ws.send(
        JSON.stringify({
          type: "rows",
          sub: msg.sub,
          rows: [
            {
              id: ITEM_DETAIL,
              kind: "alpha-app.work",
              fields: { label: "Alpha", due: "2026-12-05", stage: "open", band: "x", step: 1, flag: false },
              computed: {},
              when: { complete: true, schedule: true, bump: true, score: true },
              version: 4,
            },
            {
              id: ITEM_FLAG_NONE,
              kind: "alpha-app.work",
              fields: { label: "No flag set", due: "2026-12-06", stage: "open" },
              computed: {},
              when: { complete: true, schedule: true },
              version: 1,
            },
            {
              id: ITEM_FLAG_NO,
              kind: "alpha-app.work",
              fields: { label: "Explicit No", stage: "open", flag: false },
              computed: {},
              when: { complete: true },
              version: 1,
            },
            {
              id: ITEM_FLAG_YES,
              kind: "alpha-app.work",
              fields: { label: "Explicit Yes", stage: "done", flag: true },
              computed: {},
              when: { complete: false },
              version: 1,
            },
            {
              id: "00000000-0000-7000-8000-000000000110",
              kind: "alpha-app.work",
              fields: { title: "Must not leak", name: "Also ignored" },
              computed: {},
              when: {},
              version: 1,
            },
          ],
          groups: [],
          totals: [],
          namedTotals: {},
          namedTotalErrors: { ratio: "Division by zero." },
          cursor: null,
        }),
      );
    } else if (msg.query?.collection === "alpha-app.grouped") {
      ws.send(
        JSON.stringify({
          type: "rows",
          sub: msg.sub,
          rows: [
            {
              id: ITEM_DUAL,
              kind: "alpha-app.work",
              fields: { label: "Dual item" },
              computed: {},
              groups: ["work", "today"],
              version: 1,
            },
            {
              id: ITEM_BOOL_F,
              kind: "alpha-app.work",
              fields: { label: "Bool false item" },
              computed: {},
              groups: [false],
              version: 1,
            },
            {
              id: ITEM_STR_F,
              kind: "alpha-app.work",
              fields: { label: "Text false item" },
              computed: {},
              groups: ["false"],
              version: 1,
            },
          ],
          groups: [
            { key: "work", matched: 1, totals: [] },
            { key: "today", matched: 1, totals: [] },
            { key: false, matched: 1, totals: [] },
            { key: "false", matched: 1, totals: [] },
          ],
          totals: [],
          namedTotals: {},
          cursor: null,
        }),
      );
    } else if (msg.query?.collection === "alpha-app.limited") {
      ws.send(
        JSON.stringify({
          type: "rows",
          sub: msg.sub,
          rows: [
            {
              id: ITEM_RESTRICTED,
              kind: "alpha-app.narrow_edit",
              fields: { label: "Only label", extra: "Read only" },
              computed: {},
              version: 2,
            },
          ],
          groups: [],
          totals: [],
          namedTotals: {},
          cursor: null,
        }),
      );
    } else if (msg.query?.collection === "alpha-app.logs") {
      ws.send(
        JSON.stringify({
          type: "rows",
          sub: msg.sub,
          rows: [
            {
              id: ITEM_REC,
              kind: "alpha-app.logs",
              fields: { label: "Audit log" },
              computed: {},
              version: 1,
            },
          ],
          groups: [],
          totals: [],
          namedTotals: {},
          cursor: null,
        }),
      );
    } else if (msg.records?.item === ITEM_REC) {
      ws.send(
        JSON.stringify({
          type: "records",
          sub: msg.sub,
          item: ITEM_REC,
          version: 1,
          fields: { label: "Audit log" },
          computed: {},
          state: {},
          when: {},
          mode: "snapshot",
          after: null,
          last_anchor: "r2",
          records: [
            {
              anchor: "r1",
              author: ACCOUNT,
              writer: { type: "person", account: ACCOUNT, name: "Ada" },
              at: Date.UTC(2026, 10, 29, 10),
              body: "Verified line one\nline two",
              fields: {},
            },
            {
              anchor: "r2",
              author: "outside",
              writer: { type: "outside" },
              at: null,
              body: null,
              fields: {},
            },
          ],
        }),
      );
    }
  });
});

let server;
let browser;
try {
  await new Promise((r) => apiServer.listen(apiPort, "127.0.0.1", r));
  server = await preview({
    configFile: false,
    root: WEB,
    preview: {
      host: "127.0.0.1",
      port: webPort,
      strictPort: true,
      proxy: { "/v1": { target: `http://127.0.0.1:${apiPort}`, ws: true } },
    },
    plugins: [
      {
        name: "spa-host-fallback",
        configurePreviewServer(srv) {
          srv.middlewares.use((req, _res, next) => {
            const p = (req.url || "/").split("?")[0];
            if (p === "/host" || p.startsWith("/host/")) req.url = "/index.html";
            next();
          });
        },
      },
    ],
  });

  browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await page.goto(`${origin}/host`);
  await page.waitForSelector('[data-sidebar-body] [data-cid="alpha-app.table_board"]');
  await page.click('[data-sidebar-body] [data-cid="alpha-app.table_board"] .tog');

  // --- R4-15: namedTotalErrors shown beside named total ---
  await page.waitForSelector('[data-total-error="ratio"]:has-text("Division by zero.")');
  console.log("PASS R4-15: namedTotalErrors displayed beside named total");

  // --- R4-11: Exact declared table columns, neutral row heading, empty add form ---
  const headers = await page.locator("table[data-table] thead th").allInnerTexts();
  assert.deepEqual(headers.map((s) => s.trim()), ["Due", "Label"]);
  const firstRowCells = await page.locator("table[data-table] tbody tr").first().locator("td").allInnerTexts();
  assert.ok(firstRowCells[0].includes("5") || firstRowCells[0].includes("Dec"), `expected date in Due column, got ${firstRowCells[0]}`);
  assert.equal(firstRowCells[1].trim(), "Alpha");
  // Neutral row heading: item with undeclared `title`/`name` must NOT show "Must not leak" in sidebar
  const sidebarTexts = await page.locator('[data-cid="alpha-app.table_board"] .rows .irow .t').allInnerTexts();
  assert.ok(sidebarTexts.includes("Untitled"), `expected neutral Untitled fallback, got ${JSON.stringify(sidebarTexts)}`);
  assert.ok(!sidebarTexts.some((t) => t.includes("Must not leak") || t.includes("Also ignored")));
  // Empty add form must not invent a `title` field
  await page.click('[data-canvas] button:has-text("New Entry")');
  await page.waitForSelector('h2:has-text("New Entry")');
  assert.equal(await page.locator('form.f input, form.f textarea, form.f select').count(), 0, "empty add form must stay empty");
  await page.click('button[type="submit"]:has-text("Create Entry")');
  await page.waitForSelector('h2:has-text("New Entry")', { state: "detached" });
  const addCall = calls.findLast((c) => c.call === "s.write" && c.input?.changes?.[0]?.op === "add");
  assert.deepEqual(addCall.input.changes[0].fields, {});
  console.log("PASS R4-11: exact table columns, neutral row heading, and empty add form preserved");

  // --- R4-10 + R4-18: Board declared transition, neutral primary buttons, empty != No, drag unmount cleanup ---
  await page.locator('[data-view-tab="board"]').nth(0).click();
  await page.waitForSelector('[data-board] [data-col="open"] [data-row="' + ITEM_DETAIL + '"]');
  // Neutral primary actions (no hardcoded checkmark button)
  assert.equal(await page.locator(".chk-btn").count(), 0, "must not hardcode checkmark for arbitrary primary ops");
  await page.waitForSelector(`[data-row="${ITEM_DETAIL}"] [data-primary-op="complete"]:has-text("Complete")`);
  await page.waitForSelector(`[data-row="${ITEM_DETAIL}"] [data-primary-op="schedule"]:has-text("Schedule")`);

  // Drag Alpha from `open` to `done` -> must call declared `complete` operation (`perform`), not `change`
  const cardBox = await page.locator(`[data-col="open"] [data-row="${ITEM_DETAIL}"]`).boundingBox();
  const doneBox = await page.locator('[data-col="done"]').boundingBox();
  await page.mouse.move(cardBox.x + 20, cardBox.y + 15);
  await page.mouse.down();
  await page.mouse.move(doneBox.x + doneBox.width / 2, doneBox.y + 40, { steps: 6 });
  await page.mouse.up();
  const moveCall = calls.findLast((c) => c.call === "s.write" && c.input?.changes?.[0]?.op === "perform");
  assert.equal(moveCall?.input?.changes?.[0]?.operation, "complete");

  // R4-18: start drag, unmount board before pointerup -> userSelect restored
  await page.evaluate(() => { document.documentElement.style.userSelect = "text"; });
  await page.mouse.move(cardBox.x + 20, cardBox.y + 15);
  await page.mouse.down();
  await page.mouse.move(cardBox.x + 40, cardBox.y + 15, { steps: 4 });
  assert.equal(await page.evaluate(() => document.documentElement.style.userSelect), "none");
  // Switch to table tab while pointer is still held down (unmounts BoardShell)
  await page.evaluate(() => document.querySelector('[data-view-tab="table"]').click());
  await page.waitForSelector("table[data-table]");
  assert.equal(await page.evaluate(() => document.documentElement.style.userSelect), "text", "userSelect must be restored on unmount");
  await page.mouse.up();
  console.log("PASS R4-18: BoardShell drag cleans up listeners and restores userSelect on unmount");

  // Optional boolean board: empty must NOT land in `No`
  await page.locator('[data-view-tab="board"]').nth(1).click();
  await page.waitForSelector(`[data-col="__empty__"] [data-row="${ITEM_FLAG_NONE}"]`);
  assert.equal(await page.locator(`[data-col="false"] [data-row="${ITEM_FLAG_NONE}"]`).count(), 0);
  await page.waitForSelector(`[data-col="false"] [data-row="${ITEM_FLAG_NO}"]`);
  await page.waitForSelector(`[data-col="true"] [data-row="${ITEM_FLAG_YES}"]`);
  console.log("PASS R4-10: board move calls declared operation, neutral primary buttons, empty != No");

  // --- R4-7: Multi-group membership and typed group keys ---
  await page.click('[data-sidebar-body] [data-cid="alpha-app.grouped"] .tog');
  await page.waitForSelector(`[data-group-key="str:work"] [data-row="${ITEM_DUAL}"]`);
  await page.waitForSelector(`[data-group-key="str:today"] [data-row="${ITEM_DUAL}"]`);
  await page.waitForSelector(`[data-group-key="bool:false"] [data-row="${ITEM_BOOL_F}"]`);
  assert.equal(await page.locator(`[data-group-key="bool:false"] [data-row="${ITEM_STR_F}"]`).count(), 0);
  await page.waitForSelector(`[data-group-key="str:false"] [data-row="${ITEM_STR_F}"]`);
  assert.equal(await page.locator(`[data-group-key="str:false"] [data-row="${ITEM_BOOL_F}"]`).count(), 0);
  console.log("PASS R4-7: multi-group item appears in all groups and bool:false stays distinct from str:false");

  // --- R4-3: Edit waits for detail, sends only changed fields + loaded `base` version, preserves untouched body ---
  await page.click('[data-sidebar-body] [data-cid="alpha-app.table_board"] button:has-text("Alpha") >> nth=0');
  await page.waitForSelector("[data-item-page]");
  await page.waitForSelector("[data-edit-item][disabled]");
  releaseReadDetail();
  await page.waitForSelector("[data-edit-item]:not([disabled])");
  await page.click("[data-edit-item]");
  await page.waitForSelector('h2:has-text("Edit Entry")');
  await page.fill('input[name="label"]', "Alpha updated");
  await page.click('button[type="submit"]:has-text("Save")');
  await page.waitForSelector('h2:has-text("Edit Entry")', { state: "detached" });
  const editCall = calls.findLast((c) => c.call === "s.write" && c.input?.changes?.[0]?.op === "change");
  assert.deepEqual(editCall.input.changes[0], {
    op: "change",
    item: ITEM_DETAIL,
    fields: { label: "Alpha updated" },
    base: 4,
  });
  console.log("PASS R4-3: Edit waits for detail, sends only changed fields + base version, leaves untouched body alone");

  // --- R4-13: `set` on `together` fields sends `base`, coded `choice` + `list(number)`, restricted `change` ---
  await page.click('button[aria-label="Window menu"]');
  await page.getByRole("menuitem", { name: "Bump", exact: true }).click();
  const bumpCall = calls.findLast((c) => c.call === "s.write" && c.input?.changes?.[0]?.operation === "bump");
  assert.equal(bumpCall.input.changes[0].base, 4, "perform changing grouped fields must include base version");

  await page.click('button[aria-label="Window menu"]');
  await page.getByRole("menuitem", { name: "Score", exact: true }).click();
  await page.waitForSelector('h2:has-text("Score")');
  const choiceOpts = await page.locator('select[name="mode"] option').allInnerTexts();
  assert.deepEqual(choiceOpts, ["Alpha", "Beta"]);
  await page.selectOption('select[name="mode"]', "beta");
  await page.fill('input[name="scores"]', "10, 20.5, 3");
  await page.click('button[type="submit"]:has-text("Score")');
  await page.waitForSelector('h2:has-text("Score")', { state: "detached" });
  const scoreCall = calls.findLast((c) => c.call === "alpha-app.work.score");
  assert.deepEqual(scoreCall.input, { item: ITEM_DETAIL, mode: "beta", scores: [10, 20.5, 3] });

  // Restricted `change: label` only exposes `label` (no `extra`, no `__body__`)
  await page.click('[data-sidebar-body] [data-cid="alpha-app.limited"] button:has-text("Only label") >> nth=0');
  await page.waitForSelector("[data-edit-item]:not([disabled])");
  await page.click("[data-edit-item]");
  await page.waitForSelector('h2:has-text("Edit Limited")');
  const limitedInputs = await page.locator("form.f [name]").evaluateAll((els) => els.map((e) => e.getAttribute("name")));
  assert.deepEqual(limitedInputs, ["label"]);
  await page.click('button:has-text("Cancel")');
  console.log("PASS R4-13: restricted change fields, perform base version, coded choice options, and list(number)");

  // --- R4-16 + Send retry key & quote preservation ---
  await page.click('[data-sidebar-body] [data-cid="alpha-app.logs"] button:has-text("Audit log") >> nth=0');
  await page.waitForSelector('[data-record-anchor="r1"]');
  await page.waitForSelector('[data-record-anchor="r2"][data-outside-record="true"]:has-text("Outside change (unverified)")');
  assert.equal(await page.locator('[data-record-anchor="r2"] button[aria-label="Message actions"]').count(), 0, "outside record must not offer actions/Quote");

  // Quote verified record r1
  await page.locator('[data-record-anchor="r1"]').hover();
  await page.click('[data-record-anchor="r1"] button[aria-label="Message actions"]');
  await page.getByRole("menuitem", { name: "Quote", exact: true }).click();
  await page.waitForSelector('[data-composer-quote="r1"]');

  // First send fails -> draft & quote restored; retry reuses exact same idempotency_key + quote
  await page.fill('textarea[aria-label="Write entry"]', "Retry gesture text");
  await page.click('button[aria-label="Post"]');
  await page.waitForSelector('.cerr:has-text("Temporary failure.")');
  assert.equal(await page.locator('textarea[aria-label="Write entry"]').inputValue(), "Retry gesture text");
  await page.waitForSelector('[data-composer-quote="r1"]');

  await page.click('button[aria-label="Post"]');
  await page.waitForSelector('[data-composer-quote="r1"]', { state: "detached" });
  const postCalls = calls.filter((c) => c.call === "alpha-app.logs.post");
  assert.equal(postCalls.length, 2);
  assert.equal(postCalls[0].idempotency_key, postCalls[1].idempotency_key, "retry must reuse the same request key");
  assert.equal(postCalls[0].input.quote, "r1");
  assert.equal(postCalls[1].input.quote, "r1");

  // Next gesture uses a fresh request key
  await page.fill('textarea[aria-label="Write entry"]', "Second gesture");
  await page.click('button[aria-label="Post"]');
  await page.waitForFunction(() => document.querySelector('textarea[aria-label="Write entry"]').value === "");
  const allPosts = calls.filter((c) => c.call === "alpha-app.logs.post");
  assert.equal(allPosts.length, 3);
  assert.notEqual(allPosts[2].idempotency_key, allPosts[1].idempotency_key, "new gesture must use a new request key");
  console.log("PASS R4-16 & Send retry: outside record unquotable, retry preserves request key and quote");
} finally {
  await browser?.close();
  server?.httpServer?.close();
  apiServer.close();
}
