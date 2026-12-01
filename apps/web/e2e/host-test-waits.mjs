// Bounds for events from disposable hosts on a shared build machine.
import { setTimeout as delay } from "node:timers/promises";

export const HOST_EVENT_WAIT_MS = 90_000;

export async function waitForHost(origin, host) {
  const deadline = AbortSignal.timeout(HOST_EVENT_WAIT_MS);
  const exited = new AbortController();
  const onExit = (code, signal) => exited.abort(new Error(`calternal-host exited before serving (${signal ?? code})`));
  const onError = (error) => exited.abort(error);
  host.once("exit", onExit);
  host.once("error", onError);
  if (host.exitCode !== null || host.signalCode !== null) onExit(host.exitCode, host.signalCode);
  const signal = AbortSignal.any([deadline, exited.signal]);
  try {
    for (;;) {
      signal.throwIfAborted();
      try {
        const response = await fetch(`${origin}/v1/auth/status`, { signal });
        await response.body?.cancel();
        if (response.ok) return;
      } catch {
        signal.throwIfAborted();
      }
      await delay(100, undefined, { signal });
    }
  } catch (error) {
    if (exited.signal.aborted) throw exited.signal.reason;
    if (deadline.aborted) throw new Error("Timed out waiting for calternal-host readiness", { cause: error });
    throw error;
  } finally {
    host.off("exit", onExit);
    host.off("error", onError);
  }
}
