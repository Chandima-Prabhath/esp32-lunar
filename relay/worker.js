// Cloudflare Worker: HTTPS byte relay for signed Rust OTA v3 assets.
// It is deliberately not a signing authority; the device verifies Ed25519.
const REPO = "Chandima-Prabhath/esp32-lunar";
const MANIFEST_SIZE = 216;
const MAX_IMAGE_SIZE = 0x120000;
const MANIFEST_ASSET = "lunar-update-manifest.bin";
const FIRMWARE_ASSET = "lunar-update-firmware.bin";

function releaseUrl(channel, tag, asset) {
  const releasePath = tag === "latest"
    ? (channel === "stable" ? "latest/download" : "download/dev-latest")
    : `download/${tag}`;
  return `https://github.com/${REPO}/releases/${releasePath}/${asset}`;
}

export default {
  async fetch(request) {
    if (request.method !== "GET") {
      return new Response("method not allowed", { status: 405, headers: { allow: "GET" } });
    }
    const path = new URL(request.url).pathname;
    const match = path.match(/^\/rust-v3\/(stable|development)\/(latest|v[0-9]+)\/(manifest\.bin|firmware\.bin)$/);
    if (!match) return new Response("not found", { status: 404 });

    const [, channel, tag, file] = match;
    const asset = file === "manifest.bin" ? MANIFEST_ASSET : FIRMWARE_ASSET;
    const upstream = await fetch(releaseUrl(channel, tag, asset));
    if (!upstream.ok) {
      return new Response("Rust OTA v3 asset unavailable", { status: upstream.status });
    }

    const headers = {
      "content-type": "application/octet-stream",
      "cache-control": "no-store",
      "x-content-type-options": "nosniff",
    };

    if (file === "manifest.bin") {
      const manifest = new Uint8Array(await upstream.arrayBuffer());
      if (manifest.byteLength !== MANIFEST_SIZE) {
        return new Response("invalid Rust OTA v3 manifest size", { status: 502 });
      }
      headers["content-length"] = String(MANIFEST_SIZE);
      return new Response(manifest, { status: 200, headers });
    }

    const length = upstream.headers.get("content-length");
    const size = Number(length);
    if (!length || !Number.isSafeInteger(size) || size <= 0 || size > MAX_IMAGE_SIZE) {
      return new Response("invalid Rust OTA v3 image size", { status: 502 });
    }
    headers["content-length"] = String(size);
    return new Response(upstream.body, { status: 200, headers });
  },
};
