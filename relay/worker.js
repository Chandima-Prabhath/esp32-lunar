// Cloudflare Worker: serves signed OTA v2 release assets over plain HTTP.
// The relay holds no signing key; firmware validates the signed metadata itself.
const REPO = "Chandima-Prabhath/esp32-lunar";
const METADATA_SIZE = 268;
const MAX_IMAGE_SIZE = 0x3e0000;

async function releaseAsset(tag, file) {
  const releaseTag = tag === "dev/latest" ? "dev-latest" : tag;
  const where = tag === "latest" ? "latest/download" : `download/${releaseTag}`;
  return fetch(`https://github.com/${REPO}/releases/${where}/${file}`);
}

export default {
  async fetch(request) {
    const path = new URL(request.url).pathname;
    // Rust OTA v2 has a separate asset namespace because its app images are
    // standard ESP-IDF binaries, not the legacy TinyGo image format.
    const rustMatch = path.match(/^\/rust-v2\/(latest|v\d+)\/(metadata\.bin|app-[ab]\.bin)$/);
    if (rustMatch) {
      const [, tag, file] = rustMatch;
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
    }

    const match = path.match(/^\/(dev\/latest|dev-v\d+|latest|v\d+)\/(metadata\.bin|app-[ab]\.bin)$/);
    if (!match) return new Response("not found", { status: 404 });

    const [, tag, file] = match;
    const upstream = await releaseAsset(tag, file);
    if (!upstream.ok) {
      return new Response("upstream error", { status: upstream.status });
    }

    const lengthHeader = upstream.headers.get("content-length");
    if (file === "metadata.bin") {
      // Metadata is intentionally fixed-size and small. Buffer it to enforce
      // the exact v2 envelope length before returning any bytes to the device.
      const metadata = new Uint8Array(await upstream.arrayBuffer());
      if (metadata.byteLength !== METADATA_SIZE) {
        return new Response("invalid OTA v2 metadata size", { status: 502 });
      }
      return new Response(metadata, {
        headers: {
          "content-type": "application/octet-stream",
          "content-length": String(METADATA_SIZE),
          "cache-control": "no-store",
        },
      });
    }

    if (lengthHeader) {
      const length = Number(lengthHeader);
      if (!Number.isSafeInteger(length) || length <= 0 || length > MAX_IMAGE_SIZE) {
        return new Response("invalid firmware image size", { status: 502 });
      }
    }
    const headers = {
      "content-type": "application/octet-stream",
      "cache-control": "no-store",
    };
    if (lengthHeader) headers["content-length"] = lengthHeader;
    return new Response(upstream.body, { headers });
  },
};
