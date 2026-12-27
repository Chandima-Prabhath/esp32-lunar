import assert from "node:assert/strict";
import { test } from "node:test";
import { webcrypto } from "node:crypto";
import worker from "./worker.js";

globalThis.crypto ??= webcrypto;

const request = (path) => new Request(`https://relay.example${path}`);
const testPrivateKey =
  "MC4CAQAwBQYDK2VwBCIEICAN7aaijk44yCgGV93mEAUweOwNeBAvNhgKG9HrysYs";
const testPublicKey = Uint8Array.from([
  0x08, 0xaa, 0x19, 0x2b, 0x78, 0xc7, 0xdd, 0x80,
  0x62, 0xb0, 0x56, 0x9f, 0x1b, 0x38, 0x22, 0x1d,
  0x07, 0x20, 0x3c, 0xfe, 0xe5, 0x4a, 0x94, 0xbc,
  0x83, 0x0b, 0xa5, 0x0d, 0xb8, 0x6b, 0x59, 0x81,
]);

test("rejects unknown and legacy OTA paths", async () => {
  const response = await worker.fetch(request("/v1/metadata.bin"));
  assert.equal(response.status, 404);
});

test("rejects metadata with an unexpected envelope size", async () => {
  const originalFetch = globalThis.fetch;
  globalThis.fetch = async () => new Response(new Uint8Array(12));
  try {
    const response = await worker.fetch(request("/rust-v2/latest/metadata.bin"));
    assert.equal(response.status, 502);
  } finally {
    globalThis.fetch = originalFetch;
  }
});

test("rejects images without a valid bounded content length", async () => {
  const originalFetch = globalThis.fetch;
  globalThis.fetch = async () => new Response("image");
  try {
    const response = await worker.fetch(request("/rust-v2/v1/app-a.bin"));
    assert.equal(response.status, 502);
  } finally {
    globalThis.fetch = originalFetch;
  }
});

test("serves correctly sized Rust OTA metadata without caching", async () => {
  const originalFetch = globalThis.fetch;
  globalThis.fetch = async () => new Response(new Uint8Array(268));
  try {
    const response = await worker.fetch(request("/rust-v2/latest/metadata.bin"));
    assert.equal(response.status, 200);
    assert.equal(response.headers.get("content-length"), "268");
    assert.equal(response.headers.get("cache-control"), "no-store");
  } finally {
    globalThis.fetch = originalFetch;
  }
});

test("time bootstrap rejects malformed nonces and fails closed without its secret", async () => {
  assert.equal((await worker.fetch(request("/time/v1/not-a-nonce"), {})).status, 400);
  assert.equal((await worker.fetch(request(`/time/v1/${"42".repeat(32)}`), {})).status, 503);
});

test("time bootstrap returns a nonce-bound Ed25519 signature", async () => {
  const nonce = "42".repeat(32);
  const response = await worker.fetch(request(`/time/v1/${nonce}`), {
    TIME_SIGNING_KEY_PKCS8: testPrivateKey,
  });
  assert.equal(response.status, 200);
  assert.equal(response.headers.get("content-length"), "116");
  assert.equal(response.headers.get("cache-control"), "no-store, no-cache, must-revalidate");

  const bytes = new Uint8Array(await response.arrayBuffer());
  assert.equal(bytes.length, 116);
  assert.equal(new TextDecoder().decode(bytes.slice(0, 8)), "LUNARTIM");
  assert.deepEqual(bytes.slice(20, 52), new Uint8Array(32).fill(0x42));

  const publicKey = await crypto.subtle.importKey(
    "raw", testPublicKey, { name: "Ed25519" }, false, ["verify"],
  );
  const domain = new TextEncoder().encode("MOONLAMP-TIME-V1\0");
  const payload = new Uint8Array(domain.length + 52);
  payload.set(domain);
  payload.set(bytes.slice(0, 52), domain.length);
  assert.equal(await crypto.subtle.verify("Ed25519", publicKey, bytes.slice(52), payload), true);
});
