// Probe host reachability from disposable, unprivileged rootless Podman runs.
import { spawn } from "node:child_process";
import dgram from "node:dgram";
import { once } from "node:events";
import { readFile } from "node:fs/promises";
import https from "node:https";
import net from "node:net";
import { fileURLToPath } from "node:url";

const marker = "calternal sandbox isolation probe";
const deadline = 4_000;

function exchange(host, port) {
  return new Promise((resolve) => {
    const socket = net.connect(port, host);
    const finish = (value) => { socket.destroy(); resolve(value); };
    socket.setTimeout(deadline, () => finish(false));
    socket.on("error", () => finish(false));
    socket.on("data", (bytes) => finish(bytes.toString() === marker));
    socket.on("end", () => finish(false));
  });
}

function publicTcp() {
  return new Promise((resolve) => {
    const request = https.request({
      hostname: "1.1.1.1", servername: "cloudflare-dns.com",
      path: "/dns-query", method: "HEAD", timeout: deadline,
    }, (response) => {
      response.resume();
      resolve(response.statusCode);
    });
    request.on("error", () => resolve(null));
    request.on("timeout", () => request.destroy());
    request.end();
  });
}

function publicUdp(address) {
  return new Promise((resolve) => {
    // DNS A query for example.com with a fixed ID and recursion requested.
    const query = Buffer.from("62ab01000001000000000000076578616d706c6503636f6d0000010001", "hex");
    const socket = dgram.createSocket("udp4");
    const timer = setTimeout(() => finish(false), deadline);
    function finish(result) {
      clearTimeout(timer);
      socket.close();
      resolve(result);
    }
    socket.once("error", () => finish(false));
    socket.once("message", (message) => finish(
      message.length >= 12 && message.readUInt16BE(0) === 0x62ab && (message[2] & 0x80) !== 0,
    ));
    socket.connect(53, address, () => socket.send(query));
  });
}

async function guest(targets) {
  const status = await readFile("/proc/self/status", "utf8");
  const [tcp, udp, ...reach] = await Promise.all([
    publicTcp(), publicUdp("1.1.1.1"),
    ...Object.entries(targets).map(async ([label, [host, port]]) => [label, await exchange(host, port)]),
  ]);
  console.log(JSON.stringify({
    tcp, udp, hostReach: Object.fromEntries(reach),
    noEffectiveCapabilities: /^CapEff:\s*0+$/m.test(status),
    noNewPrivileges: /^NoNewPrivs:\s*1$/m.test(status),
  }));
}

async function host(image, vpn, lan) {
  const listeners = [];
  async function listen(address) {
    const listener = net.createServer((socket) => socket.end(marker));
    listeners.push(listener);
    listener.listen(0, address);
    await once(listener, "listening");
    return [address, listener.address().port];
  }
  try {
    const loopback = await listen("127.0.0.1");
    const targets = {
      vpn: await listen(vpn), lan: await listen(lan),
      loopback, slirpLoopbackAlias: ["10.0.2.2", loopback[1]],
    };
    for (const mode of ["pasta:--no-map-gw", "slirp4netns:allow_host_loopback=false"]) {
      console.log(mode);
      const child = spawn("podman", [
        "run", "--rm", "--pull=never", `--network=${mode}`, "--read-only",
        "--cap-drop=all", "--security-opt=no-new-privileges",
        "--volume", `${fileURLToPath(import.meta.url)}:/network-probe.mjs:ro`,
        image, "node", "/network-probe.mjs", "--guest", JSON.stringify(targets),
      ], { stdio: ["ignore", "inherit", "inherit"] });
      const [code] = await once(child, "close");
      console.log(JSON.stringify({ mode, code }));
    }
  } finally {
    for (const listener of listeners) listener.close();
  }
}

if (process.argv[2] === "--guest") {
  await guest(JSON.parse(process.argv[3]));
} else {
  if (process.argv.length !== 5) throw new Error("Supply IMAGE VM_VPN_ADDRESS VM_LAN_ADDRESS");
  await host(...process.argv.slice(2));
}
