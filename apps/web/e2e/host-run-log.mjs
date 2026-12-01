// Exercise the run wire protocol on a cookie-authenticated host socket.
import assert from "node:assert/strict";
import { HOST_EVENT_WAIT_MS } from "./host-test-waits.mjs";

export const runText = "hold: live log";
export const runKey = "host-run-log";
export const slot = { slot: "harness", filler: "calternal-chat-claude-code" };

// The fixture acts as its disposable Owner. The approval screen can use these calls.
export function approveHarness(page, space) {
  return page.evaluate(async ({ space, plugin }) => {
    async function call(name, input) {
      const response = await fetch(`/v1/spaces/${space}/call`, {
        method: "POST", headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ call: name, input }),
      });
      if (!response.ok) throw new Error(`${name} failed with HTTP ${response.status}`);
      return (await response.json()).result;
    }
    const review = await call("s.plugins.inspect", { plugin });
    if (!review.current) await call("s.plugins.apply", { plugin, approval: review.approval });
  }, { space, plugin: slot.filler });
}

export async function verifyRunLog(page, item) {
  const proof = await page.evaluate(async ({ item, runText, runKey, slot, waitMs }) => {
    const { space } = window.host.session;
    const abort = new AbortController();
    const sockets = [];
    async function call(name, input, extra = {}) {
      const response = await fetch(`/v1/spaces/${space}/call`, {
        method: "POST",
        signal: abort.signal,
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ call: name, input, ...extra }),
      });
      const body = await response.json();
      if (!response.ok) throw new Error(`${name}: ${body.error.code}`);
      return body.result;
    }
    async function subscribe(run, after) {
      const socket = new WebSocket(`ws://${location.host}/v1/spaces/${space}/live`);
      sockets.push(socket);
      const queue = [];
      let notify;
      let failure;
      const fail = (error) => {
        failure = error;
        notify?.();
      };
      socket.addEventListener("message", ({ data }) => {
        queue.push(JSON.parse(data));
        notify?.();
      });
      socket.addEventListener("error", () => fail(new Error("run log socket failed")));
      socket.addEventListener("close", () => fail(new Error("run log socket closed")));
      async function nextFrame() {
        while (!queue.length) {
          if (failure) throw failure;
          await new Promise((resolve) => { notify = resolve; });
        }
        const frame = queue.shift();
        if (frame.type === "error") throw new Error(`log: ${frame.code}`);
        return frame;
      }
      while ((await nextFrame()).type !== "ready") {}
      socket.send(JSON.stringify({ type: "subscribe", sub: "run", run_log: { run, after } }));
      return {
        close: () => socket.close(),
        async next() {
          for (;;) {
            const frame = await nextFrame();
            if (frame.type === "run_log") return frame;
          }
        },
      };
    }
    async function proof() {
      const { run } = await call("calternal-chat.chats.send", { item, text: runText }, {
        idempotency_key: runKey,
        slot_selection: slot,
      });
      const live = await subscribe(run.id, 0);
      const chunks = [];
      let offset = 0;
      let output = "";
      while (!output.includes(runText)) {
        const frame = await live.next();
        offset = frame.offset;
        for (const chunk of frame.chunks) {
          chunks.push(chunk.offset);
          if (chunk.event === "data" && chunk.stream === "stdout") output += atob(chunk.bytes);
        }
      }
      live.close();
      await call("s.run.stop", { id: run.id });

      const resumed = await subscribe(run.id, offset);
      const suffix = [];
      let stopped = false;
      let terminal;
      while (!stopped) {
        const frame = await resumed.next();
        stopped = frame.stopped;
        terminal = frame.terminal;
        suffix.push(...frame.chunks);
      }
      resumed.close();
      return { run: run.id, chunks, offset, suffix: suffix.map(({ offset }) => offset), exit: suffix.at(-1), terminal };
    }
    let timer;
    try {
      return await Promise.race([
        proof(),
        new Promise((_, reject) => { timer = setTimeout(() => reject(new Error("run log timed out")), waitMs); }),
      ]);
    } finally {
      clearTimeout(timer);
      abort.abort();
      for (const socket of sockets) socket.close();
    }
  }, { item, runText, runKey, slot, waitMs: HOST_EVENT_WAIT_MS });
  assert.ok(proof.suffix.length > 0);
  assert.equal(proof.exit.event, "exit");
  assert.equal(proof.terminal.code, proof.exit.code);
  assert.equal(proof.terminal.signal, proof.exit.signal);
  assert.deepEqual(proof.terminal.replies, { expected: true, stored: 0, failed: 0 });
  assert.equal(proof.chunks.at(-1), proof.offset);
  const all = [...proof.chunks, ...proof.suffix];
  assert.deepEqual(all, all.map((_, i) => i + 1));
  return proof.run;
}
