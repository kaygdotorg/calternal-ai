// Run with the pinned image and --network=none, using a private writable HOME.
// The probe creates only fake credentials and refuses every CONNECT locally.
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdir, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import path from "node:path";

const home = process.env.HOME;
if (home !== "/tmp/calternal-expiry-probe") throw new Error("Use the probe's disposable HOME");
const mode = process.argv[2];
if (!["expired", "unexpired"].includes(mode)) throw new Error("Choose expired or unexpired");
const config = path.join(home, ".claude");
await mkdir(config, { recursive: true, mode: 0o700 });
await writeFile(path.join(config, ".credentials.json"), JSON.stringify({
  claudeAiOauth: {
    accessToken: "sk-ant-oat01-calternal-fake-expired",
    refreshToken: "sk-ant-ort01-calternal-fake",
    expiresAt: mode === "expired" ? Date.UTC(2000, 0, 1) : Date.now() + 3_600_000,
    scopes: ["user:profile", "user:inference", "user:sessions:claude_code"],
    subscriptionType: "max",
    rateLimitTier: null,
  },
}), { mode: 0o600, flag: "wx" });

const hosts = new Set();
const proxy = createServer((_request, response) => response.writeHead(403).end());
proxy.on("connect", (request, socket) => {
  const host = /^([a-z0-9.-]+):443$/i.exec(request.url)?.[1];
  if (host) hosts.add(host);
  socket.on("error", () => socket.destroy());
  socket.end("HTTP/1.1 403 Forbidden\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
});
proxy.listen(0, "127.0.0.1");
await once(proxy, "listening");

const endpoint = `http://127.0.0.1:${proxy.address().port}`;
const child = spawn("/usr/local/bin/claude", ["-p", "--model", "claude-haiku-5-5", "Offline probe"], {
  env: {
    PATH: process.env.PATH,
    HOME: home,
    CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: "1",
    HTTPS_PROXY: endpoint,
    HTTP_PROXY: endpoint,
    ALL_PROXY: endpoint,
  },
  stdio: "ignore",
});
const timer = setTimeout(() => child.kill("SIGKILL"), 20_000);
const [code, signal] = await once(child, "close");
clearTimeout(timer);
proxy.close();
console.log(JSON.stringify({ mode, code, signal, refused: [...hosts].sort() }));
