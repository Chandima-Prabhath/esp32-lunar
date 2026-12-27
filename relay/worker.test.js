import { describe, expect, it, vi } from "vitest";
import worker from "./worker.js";

describe("Rust OTA v2 delivery", () => {
  it("rejects unknown and legacy TinyGo paths", async () => {
    const response = await worker.fetch(new Request("https://relay.example/v1/metadata.bin"));
    expect(response.status).toBe(404);
  });

  it("rejects metadata with an unexpected envelope size", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response(new Uint8Array(12), { status: 200 })));
    const response = await worker.fetch(new Request("https://relay.example/rust-v2/latest/metadata.bin"));
    expect(response.status).toBe(502);
    vi.unstubAllGlobals();
  });

  it("rejects images without a valid bounded content length", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response("image", { status: 200 })));
    const response = await worker.fetch(new Request("https://relay.example/rust-v2/v1/app-a.bin"));
    expect(response.status).toBe(502);
    vi.unstubAllGlobals();
  });
});
