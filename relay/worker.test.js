import assert from "node:assert/strict";
import { test } from "node:test";
import worker from "./worker.js";

const request = (path, method = "GET") => new Request(`https://relay.example${path}`, { method });
const originalFetch = globalThis.fetch;

test("rejects unknown, legacy and non-GET paths", async () => {
  assert.equal((await worker.fetch(request("/rust-v2/latest/metadata.bin"))).status, 404);
  assert.equal((await worker.fetch(request("/rust-v3/stable/latest/manifest.bin", "POST"))).status, 405);
  assert.equal((await worker.fetch(request("/rust-v3/other/latest/manifest.bin"))).status, 404);
});

test("stable latest resolves to the latest GitHub release", async () => {
  let requested;
  globalThis.fetch = async (url) => {
    requested = String(url);
    return new Response(new Uint8Array(216));
  };
  try {
    const response = await worker.fetch(request("/rust-v3/stable/latest/manifest.bin"));
    assert.equal(response.status, 200);
    assert.equal(response.headers.get("content-length"), "216");
    assert.equal(response.headers.get("cache-control"), "no-store");
    assert.equal(requested, "https://github.com/Chandima-Prabhath/esp32-lunar/releases/latest/download/lunar-update-manifest.bin");
  } finally { globalThis.fetch = originalFetch; }
});

test("development latest resolves to the dev-latest release tag", async () => {
  let requested;
  globalThis.fetch = async (url) => {
    requested = String(url);
    return new Response(new Uint8Array(216));
  };
  try {
    const response = await worker.fetch(request("/rust-v3/development/latest/manifest.bin"));
    assert.equal(response.status, 200);
    assert.equal(requested, "https://github.com/Chandima-Prabhath/esp32-lunar/releases/download/dev-latest/lunar-update-manifest.bin");
  } finally { globalThis.fetch = originalFetch; }
});

test("rejects a manifest with a noncanonical binary size", async () => {
  globalThis.fetch = async () => new Response(new Uint8Array(12));
  try { assert.equal((await worker.fetch(request("/rust-v3/stable/v42/manifest.bin"))).status, 502); }
  finally { globalThis.fetch = originalFetch; }
});

test("rejects firmware without a valid bounded content length", async () => {
  globalThis.fetch = async () => new Response("image");
  try { assert.equal((await worker.fetch(request("/rust-v3/stable/v42/firmware.bin"))).status, 502); }
  finally { globalThis.fetch = originalFetch; }
});

test("streams firmware with exact length and no-store policy", async () => {
  globalThis.fetch = async () => new Response(new Uint8Array([1, 2, 3]), {
    headers: { "content-length": "3" },
  });
  try {
    const response = await worker.fetch(request("/rust-v3/stable/v42/firmware.bin"));
    assert.equal(response.status, 200);
    assert.equal(response.headers.get("content-length"), "3");
    assert.equal(response.headers.get("cache-control"), "no-store");
    assert.deepEqual(new Uint8Array(await response.arrayBuffer()), new Uint8Array([1, 2, 3]));
  } finally { globalThis.fetch = originalFetch; }
});
