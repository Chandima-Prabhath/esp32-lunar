import assert from "node:assert/strict";
import { test } from "node:test";
import worker from "./worker.js";

const request = (path) => new Request(`https://relay.example${path}`);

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

