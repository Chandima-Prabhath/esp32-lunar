// Cloudflare Worker: serves GitHub release files over plain HTTP, because the
// board cannot do TLS. It needs no secrets, and the board checks signatures, so
// neither this relay nor the network in between can plant firmware.
const REPO = "Chandima-Prabhath/esp32-lunar";

export default {
  async fetch(request) {
    const path = new URL(request.url).pathname;
    const m = path.match(/^\/(latest|v\d+)\/(manifest\.txt|manifest\.sig|app-[ab]\.bin)$/);
    if (!m) return new Response("not found", { status: 404 });
    const [, tag, file] = m;
    const where = tag === "latest" ? "latest/download" : `download/${tag}`;
    const upstream = await fetch(`https://github.com/${REPO}/releases/${where}/${file}`);
    if (!upstream.ok) return new Response("upstream error", { status: upstream.status });
    const headers = { "content-type": "application/octet-stream", "cache-control": "no-store" };
    const length = upstream.headers.get("content-length");
    if (length) headers["content-length"] = length;
    return new Response(upstream.body, { headers });
  },
};
