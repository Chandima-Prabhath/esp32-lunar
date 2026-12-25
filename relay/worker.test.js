import assert from "node:assert/strict";
import { test } from "node:test";
import worker from "./worker.js";

async function requestPath(path, responseLength = 268, declaredLength = responseLength) {
  const originalFetch = globalThis.fetch;
  let requestedURL = "";
  globalThis.fetch = async (url) => {
    requestedURL = String(url);
    return new Response(new Uint8Array(responseLength), {
      status: 200,
      headers: { "content-length": String(declaredLength) },
    });
  };
  try {
    const response = await worker.fetch(
      new Request("https://relay.example.test" + path),
      { REPO: "example/moonlamp" },
    );
    return { response, requestedURL };
  } finally {
    globalThis.fetch = originalFetch;
  }
}

test("development latest metadata maps to dev-latest release", async () => {
  const { response, requestedURL } = await requestPath("/dev/latest/metadata.bin");
  assert.equal(response.status, 200);
  assert.equal(requestedURL, "https://github.com/Chandima-Prabhath/esp32-lunar/releases/download/dev-latest/metadata.bin");
  assert.equal(response.headers.get("cache-control"), "no-store");
});

test("development versioned image maps to dev-vN release", async () => {
  const { response, requestedURL } = await requestPath("/dev-v123/app-a.bin", 152);
  assert.equal(response.status, 200);
  assert.equal(requestedURL, "https://github.com/Chandima-Prabhath/esp32-lunar/releases/download/dev-v123/app-a.bin");
});

test("stable latest metadata maps to GitHub latest release", async () => {
  const { response, requestedURL } = await requestPath("/latest/metadata.bin");
  assert.equal(response.status, 200);
  assert.equal(requestedURL, "https://github.com/Chandima-Prabhath/esp32-lunar/releases/latest/download/metadata.bin");
});

test("stable versioned image maps to vN release", async () => {
  const { response, requestedURL } = await requestPath("/v123/app-b.bin", 152);
  assert.equal(response.status, 200);
  assert.equal(requestedURL, "https://github.com/Chandima-Prabhath/esp32-lunar/releases/download/v123/app-b.bin");
});

test("unknown route is rejected without contacting GitHub", async () => {
  const originalFetch = globalThis.fetch;
  let called = false;
  globalThis.fetch = async () => {
    called = true;
    return new Response("unexpected");
  };
  try {
    const response = await worker.fetch(
      new Request("https://relay.example.test/latest/manifest.txt"),
      { REPO: "example/moonlamp" },
    );
    assert.equal(response.status, 404);
    assert.equal(called, false);
  } finally {
    globalThis.fetch = originalFetch;
  }
});

test("metadata larger than the exact envelope size is rejected", async () => {
  const { response } = await requestPath("/dev/latest/metadata.bin", 269, 269);
  assert.equal(response.status, 502);
});
