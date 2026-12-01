// Drive the host WebAuthn ceremony with a Playwright Chromium authenticator.
import assert from "node:assert/strict";

export async function virtualPasskey(context) {
  const page = await context.newPage();
  const cdp = await context.newCDPSession(page);
  await cdp.send("WebAuthn.enable");
  await cdp.send("WebAuthn.addVirtualAuthenticator", {
    options: { protocol: "ctap2", transport: "internal", hasResidentKey: true,
      hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true },
  });
  return page;
}

function credential(page, mode, options) {
  return page.evaluate(async ({ mode, options }) => {
    const response = mode === "setup"
      ? await navigator.credentials.create({
          publicKey: PublicKeyCredential.parseCreationOptionsFromJSON(options.publicKey),
        })
      : await navigator.credentials.get({
          publicKey: PublicKeyCredential.parseRequestOptionsFromJSON(options.publicKey),
        });
    return response.toJSON();
  }, { mode, options });
}

export function post(page, url, input) {
  return page.evaluate(async ({ url, input }) => {
    const response = await fetch(url, {
      method: "POST", headers: { "Content-Type": "application/json" },
      body: JSON.stringify(input),
    });
    return { status: response.status, data: response.status === 204 ? null : await response.json() };
  }, { url, input });
}

export async function ceremony(page, signer, mode, input) {
  const start = await post(page, `/v1/auth/${mode}/start`, input);
  assert.equal(start.status, 200, `${mode} start`);
  const options = start.data.options;
  const rpId = mode === "setup" ? options.publicKey.rp.id : options.publicKey.rpId;
  assert.equal(rpId, new URL(page.url()).hostname);
  const signed = await credential(signer, mode, options);
  const response = page.waitForResponse((response) => response.url().endsWith(`/v1/auth/${mode}/finish`));
  const finished = await post(page, `/v1/auth/${mode}/finish`, { ceremony: start.data.ceremony, credential: signed });
  assert.equal(finished.status, 200, `${mode} finish`);
  const cookie = await (await response).headerValue("set-cookie");
  for (const part of ["__Host-calternal_session=", "Path=/", "Secure", "HttpOnly", "SameSite=Strict"]) {
    assert.ok(cookie.includes(part), `missing cookie attribute ${part}`);
  }
  return finished.data.session;
}
