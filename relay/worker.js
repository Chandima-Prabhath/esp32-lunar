// Cloudflare Worker: serves GitHub release files over plain HTTP, because the
// board cannot do TLS. It needs no secrets, and the board checks signatures, so
// neither this relay nor the network in between can plant firmware.
const REPO = "Chandima-Prabhath/esp32-lunar";

async function releaseAsset(tag, file) {
  const where = tag === "latest" ? "latest/download" : `download/${tag}`;
  return fetch(`https://github.com/${REPO}/releases/${where}/${file}`);
}

export default {
  async fetch(request) {
    const path = new URL(request.url).pathname;

    // The ESP32 has too little free heap to open two TCP connections for the
    // manifest and signature. Bundle both assets into one bounded response:
    // uint16 little-endian manifest length, manifest bytes, 128-byte hex sig.
    if (path === "/latest/metadata.bin") {
      const [manifest, signature] = await Promise.all([
        releaseAsset("latest", "manifest.txt"),
        releaseAsset("latest", "manifest.sig"),
      ]);
      if (!manifest.ok || !signature.ok) {
        return new Response("release metadata unavailable", { status: 502 });
      }
      const [manifestBytes, signatureBuffer] = await Promise.all([
        manifest.arrayBuffer(),
        signature.arrayBuffer(),
      ]);
      // Older releases were written with a trailing LF by the signing tool.
      // Accept exactly that legacy representation, but put only the canonical
      // 128 ASCII hex characters on the wire.
      let signatureBytes = new Uint8Array(signatureBuffer);
      if (signatureBytes.length === 129 && signatureBytes[128] === 0x0a) {
        signatureBytes = signatureBytes.subarray(0, 128);
      }
      const isHex = signatureBytes.length === 128 &&
        signatureBytes.every((byte) =>
          (byte >= 0x30 && byte <= 0x39) ||
          (byte >= 0x61 && byte <= 0x66) ||
          (byte >= 0x41 && byte <= 0x46));
      if (manifestBytes.byteLength === 0 || manifestBytes.byteLength > 256 || !isHex) {
        return new Response("invalid release metadata", { status: 502 });
      }
      const bundle = new Uint8Array(2 + manifestBytes.byteLength + signatureBytes.byteLength);
      new DataView(bundle.buffer).setUint16(0, manifestBytes.byteLength, true);
      bundle.set(new Uint8Array(manifestBytes), 2);
      bundle.set(signatureBytes, 2 + manifestBytes.byteLength);
      return new Response(bundle, {
        headers: {
          "content-type": "application/octet-stream",
          "content-length": String(bundle.byteLength),
          "cache-control": "no-store",
        },
      });
    }

    const m = path.match(/^\/(latest|v\d+)\/(manifest\.txt|manifest\.sig|app-[ab]\.bin)$/);
    if (!m) return new Response("not found", { status: 404 });
    const [, tag, file] = m;
    const upstream = await releaseAsset(tag, file);
    if (!upstream.ok) return new Response("upstream error", { status: upstream.status });
    const headers = { "content-type": "application/octet-stream", "cache-control": "no-store" };
    const length = upstream.headers.get("content-length");
    if (length) headers["content-length"] = length;
    return new Response(upstream.body, { headers });
  },
};
