// Run only against the disposable HTTPS fixture supplied by the shell smoke.
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { ceremony, post, virtualPasskey } from "./preview-passkey.mjs";

const [origin, ip] = process.argv.slice(2);
const { hostname } = new URL(origin);
process.stdin.setEncoding("utf8");
let code = "";
for await (const chunk of process.stdin) code += chunk;
const browser = await chromium.launch({
  args: ["--no-proxy-server", `--host-resolver-rules=MAP ${hostname} ${ip}`],
});
try {
  const context = await browser.newContext();
  const page = await virtualPasskey(context);
  assert.equal((await page.goto(`${origin}/host`)).status(), 200);
  await page.getByRole("heading", { name: "Set up Calternal" }).waitFor();
  assert.ok(await page.evaluate(() => isSecureContext));
  console.log("PASS Chromium loaded the setup page in a secure context");

  const session = await ceremony(page, page, "setup", { token: code.trim(), name: "HTTPS smoke" });
  const status = () => page.evaluate(() => fetch("/v1/auth/status").then((response) => response.json()));
  assert.equal((await status()).session.account, session.account);
  assert.equal((await post(page, "/v1/auth/logout", {})).status, 204);
  await page.reload();
  await page.getByRole("button", { name: "Sign in with a passkey" }).waitFor();
  assert.equal((await status()).session, null);
  assert.equal((await ceremony(page, page, "login", {})).account, session.account);
  assert.equal((await status()).session.account, session.account);
  console.log("PASS software passkey enrolled and signed in, and Chromium returned the Secure cookie");

  const ready = await page.evaluate(({ space }) => new Promise((resolve, reject) => {
    const socket = new WebSocket(`wss://${location.host}/v1/spaces/${space}/live`);
    const timeout = setTimeout(() => {
      socket.close();
      reject(new Error("No live ready frame"));
    }, 5000);
    socket.onmessage = (message) => {
      clearTimeout(timeout);
      socket.close();
      resolve(JSON.parse(message.data));
    };
    socket.onerror = () => {
      clearTimeout(timeout);
      reject(new Error("Live WebSocket failed"));
    };
  }), session);
  assert.deepEqual(ready, { type: "ready", account: session.account, space: session.space });
  console.log("PASS authenticated WebSocket received its ready frame through TLS");

  const foreign = await context.request.post(`${origin}/v1/auth/logout`, {
    headers: { Origin: "https://foreign.invalid" }, data: {},
  });
  assert.equal(foreign.status(), 403);
  assert.equal((await status()).session.account, session.account);
  console.log("PASS a different Origin received 403 and the session stayed signed in");
} finally {
  await browser.close();
}
