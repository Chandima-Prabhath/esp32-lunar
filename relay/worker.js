// Cloudflare Worker: transports signed Rust OTA v2 assets. It is not a trust authority.
const REPO = "Chandima-Prabhath/esp32-lunar";
const METADATA_SIZE = 268;

async function releaseAsset(tag, file) {
  const where = tag === "latest" ? "latest/download" : `download/${tag}`;
  return fetch(`https://github.com/${REPO}/releases/${where}/${file}`);
}

export default {
  async fetch(request) {
    const path = new URL(request.url).pathname;
    const match = path.match(/^\/rust-v2\/(latest|v\d+)\/(metadata\.bin|app-[ab]\.bin)$/);
    if (!match) return new Response("not found", { status: 404 });

    const [, tag, file] = match;
    const asset = file === "metadata.bin" ? "rust-v2-metadata.bin" : `rust-v2-${file}`;
    const upstream = await releaseAsset(tag, asset);
    if (!upstream.ok) return new Response("Rust OTA v2 asset unavailable", { status: upstream.status });

    const headers = { "content-type": "application/octet-stream", "cache-control": "no-store" };
    if (file === "metadata.bin") {
      const metadata = new Uint8Array(await upstream.arrayBuffer());
      if (metadata.byteLength !== METADATA_SIZE) {
        return new Response("invalid Rust OTA v2 metadata size", { status: 502 });
      }
      headers["content-length"] = String(METADATA_SIZE);
      return new Response(metadata, { headers });
    }
    const length = upstream.headers.get("content-length");
    if (!length || !Number.isSafeInteger(Number(length)) ||
        Number(length) <= 0 || Number(length) > 0x120000) {
      return new Response("invalid Rust OTA v2 image size", { status: 502 });
    }
    headers["content-length"] = length;
    return new Response(upstream.body, { headers });
  },
};
