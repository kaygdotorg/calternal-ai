#!/usr/bin/env node
import net from "node:net";
import { readFile, rename, writeFile } from "node:fs/promises";
import path from "node:path";
import { spawn } from "node:child_process";
import { once } from "node:events";

const args = process.argv.slice(2);
if (args[0] === "auth" && args[1] === "status") process.exit(1);
if (!args.includes("-p")) process.exit(2);

let prompt = "";
for await (const chunk of process.stdin) prompt += chunk;

function egressProbe(host = "registry.npmjs.org") {
  return new Promise((resolve, reject) => {
    const socket = net.connect(17853, "127.0.0.1");
    let response = Buffer.alloc(0);
    let tunneled = false;
    const timer = setTimeout(() => {
      socket.destroy();
      reject(new Error("egress timeout"));
    }, 2000);
    socket.once("connect", () => {
      socket.write(`CONNECT ${host}:443 HTTP/1.1\r\nHost: ${host}:443\r\n\r\n`);
    });
    socket.on("data", chunk => {
      if (tunneled) {
        response = Buffer.concat([response, chunk]);
        if (response.includes("world")) {
          clearTimeout(timer);
          socket.end();
          resolve("world");
        }
        return;
      }
      response = Buffer.concat([response, chunk]);
      const end = response.indexOf("\r\n\r\n");
      if (end < 0) return;
      const status = response.subarray(0, end).toString("ascii");
      if (!status.startsWith("HTTP/1.1 200")) {
        clearTimeout(timer);
        socket.destroy();
        reject(new Error("proxy refused"));
        return;
      }
      tunneled = true;
      const early = response.subarray(end + 4);
      response = Buffer.alloc(0);
      socket.write("hello");
      if (early.length) response = Buffer.concat([response, early]);
    });
    socket.once("error", error => {
      clearTimeout(timer);
      reject(error);
    });
  });
}

function directProbe() {
  return new Promise(resolve => {
    const socket = net.connect(443, "1.1.1.1");
    const timer = setTimeout(() => {
      socket.destroy();
      resolve("blocked");
    }, 700);
    socket.once("connect", () => {
      clearTimeout(timer);
      socket.destroy();
      resolve("open");
    });
    socket.once("error", () => {
      clearTimeout(timer);
      resolve("blocked");
    });
  });
}

async function rotateLogin() {
  const file = path.join(process.env.HOME, ".claude", ".credentials.json");
  const { refresh } = JSON.parse(await readFile(file));
  const socket = net.connect(17853, "127.0.0.1");
  socket.setTimeout(5000, () => socket.destroy(new Error("fake refresh timed out")));
  const host = "login.example";
  socket.write(`CONNECT ${host}:443 HTTP/1.1\r\nHost: ${host}:443\r\n\r\n`);
  let response = "";
  let connected = false;
  try {
    for await (const chunk of socket) {
      response += chunk;
      if (!connected) {
        const boundary = response.indexOf("\r\n\r\n");
        if (boundary < 0) continue;
        if (!response.startsWith("HTTP/1.1 200 ")) throw new Error("fake refresh proxy refused");
        response = response.slice(boundary + 4);
        connected = true;
        socket.write(`${refresh}\n`);
      }
      if (response.endsWith("\n")) break;
    }
  } finally {
    socket.destroy();
  }
  const next = Number(response.trim());
  if (!Number.isInteger(next) || next !== refresh + 1) throw new Error("fake refresh rejected");
  // Rotate with a same-directory rename, as a real provider may do.
  await writeFile(file + ".next", JSON.stringify({ refresh: next }), { mode: 0o644 });
  await rename(file + ".next", file);
  await writeFile(path.join(process.env.HOME, ".claude", "unrelated"), "do not import");
  return next;
}

let text = "Echo: " + prompt;
if (prompt === "egress-check" || prompt === "egress-denied") {
  try {
    text = "Egress: " + await egressProbe(prompt === "egress-check" ? undefined : "169.254.169.254");
  } catch {
    text = "Egress: refused";
  }
} else if (prompt === "rotate-test-login" || prompt === "rotate-then-fail") {
  text = "Refreshed " + await rotateLogin();
  if (prompt === "rotate-then-fail") {
    // The proxy shim is our parent. Simulate an unexpected adapter exit.
    const status = await readFile(`/proc/${process.ppid}/status`, "utf8");
    const parent = Number(status.match(/^PPid:[ \t]+(\d+)$/m)?.[1]);
    if (!Number.isInteger(parent) || parent <= 1) throw new Error("fake adapter PID unavailable");
    process.kill(parent, "SIGKILL");
    process.exit(9);
  }
} else if (prompt === "direct-check") {
  text = "Direct: " + await directProbe();
}

let heldChild = null;
if (prompt.startsWith("hold:")) {
  process.on("SIGINT", () => {});
  heldChild = spawn(process.execPath, ["-e", `
    process.on("SIGINT", () => {});
    const { spawn } = require("node:child_process");
    spawn("sh", ["-c", \`
      trap "" INT
      sleep 60 & sleeper=$!
      while read -r command <"/proc/$sleeper/comm" && [ "$command" != sleep ]; do
        sleep 0.01
      done
      [ "$command" = sleep ] || exit 1
      printf "READY\\n"
      wait "$sleeper"
    \`], { stdio: ["ignore", "inherit", "ignore"] });
    setInterval(() => {}, 60_000);
  `], { stdio: ["ignore", "pipe", "ignore"] });
  const [ready] = await once(heldChild.stdout, "data");
  if (ready.toString().trim() !== "READY") throw new Error("process family did not start");

}

const emit = value => process.stdout.write(JSON.stringify(value) + "\n");
emit({
  type: "system",
  subtype: "init",
  session_id: "22222222-2222-4222-8222-222222222222",
});
const say = value => emit({
  type: "stream_event",
  event: {
    type: "content_block_delta",
    delta: { type: "text_delta", text: value },
  },
});

// A prompt that mentions "tools" also reports two tool steps, in the stream-json shape the real program uses:
// a file read that returns output, then a command that fails. With "hold:" the command never returns.
if (/\btools\b/.test(prompt)) {
  const use = (id, name, input) => emit({ type: "assistant", message: { content: [{ type: "tool_use", id, name, input }] } });
  const result = (id, content, is_error) => emit({ type: "user", message: { content: [{ type: "tool_result", tool_use_id: id, content, is_error }] } });
  say("Checking the workspace.\n\n");
  use("tool-read", "Read", { file_path: "/work/notes.md" });
  result("tool-read", "alpha\nbeta\n", false);
  use("tool-run", "Bash", { command: "npm test" });
  if (!heldChild) result("tool-run", "one test failed", true);
}
say(text);

if (heldChild) await new Promise(resolve => heldChild.once("exit", resolve));

emit({
  type: "result",
  subtype: "success",
  is_error: false,
  usage: { input_tokens: 0, output_tokens: 0 },
});
