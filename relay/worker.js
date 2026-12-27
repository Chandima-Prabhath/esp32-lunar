// Cloudflare Worker: delivers signed Rust OTA v2 assets and nonce-bound time.
const REPO = "Chandima-Prabhath/esp32-lunar";
const METADATA_SIZE = 268;
const TIME_RESPONSE_SIZE = 116;
const TIME_DOMAIN = new TextEncoder().encode("MOONLAMP-TIME-V1\0");
const TIME_MAGIC = new TextEncoder().encode("LUNARTIM");
let cachedTimeKey;
let cachedTimeKeyMaterial;

function decodeBase64(value) {
  const binary = atob(value);
  return Uint8Array.from(binary, (character) => character.charCodeAt(0));
}

function concatenate(...parts) {
  const size = parts.reduce((total, part) => total + part.length, 0);
  const output = new Uint8Array(size);
  let offset = 0;
  for (const part of parts) {
    output.set(part, offset);
    offset += part.length;
  }
  return output;
}

async function timeSigningKey(env) {
  const encoded = env?.TIME_SIGNING_KEY_PKCS8;
  if (!encoded) return null;
  if (cachedTimeKey && cachedTimeKeyMaterial === encoded) return cachedTimeKey;
  cachedTimeKey = crypto.subtle.importKey(
    "pkcs8",
    decodeBase64(encoded),
    { name: "Ed25519" },
    false,
    ["sign"],
  );
  cachedTimeKeyMaterial = encoded;
  return cachedTimeKey;
}

async function signedTimeResponse(nonceHex, env) {
  if (!/^[0-9a-f]{64}$/.test(nonceHex)) {
    return new Response("invalid nonce", { status: 400 });
  }

  const keyPromise = timeSigningKey(env);
  if (!keyPromise) {
    return new Response("time signing service is not configured", { status: 503 });
  }

  try {
    const key = await keyPromise;
    const statement = new Uint8Array(52);
    statement.set(TIME_MAGIC, 0);
    const view = new DataView(statement.buffer);
    view.setUint16(8, 1, true);
    view.setUint16(10, 0, true);
    view.setBigUint64(12, BigInt(Math.floor(Date.now() / 1000)), true);
    for (let index = 0; index < 32; index++) {
      statement[20 + index] = Number.parseInt(nonceHex.slice(index * 2, index * 2 + 2), 16);
    }
    const signature = new Uint8Array(
      await crypto.subtle.sign("Ed25519", key, concatenate(TIME_DOMAIN, statement)),
    );
    const response = concatenate(statement, signature);
    if (response.length !== TIME_RESPONSE_SIZE) {
      return new Response("invalid signed time response", { status: 500 });
    }
    return new Response(response, {
      headers: {
        "content-type": "application/octet-stream",
        "content-length": String(TIME_RESPONSE_SIZE),
        "cache-control": "no-store, no-cache, must-revalidate",
        pragma: "no-cache",
      },
    });
  } catch {
    return new Response("time signing unavailable", { status: 503 });
  }
}

async function releaseAsset(tag, file) {
  const where = tag === "latest" ? "latest/download" : `download/${tag}`;
  return fetch(`https://github.com/${REPO}/releases/${where}/${file}`);
}

export default {
  async fetch(request, env) {
    const path = new URL(request.url).pathname;
    const timeMatch = path.match(/^\/time\/v1\/([0-9a-f]{64})$/);
    if (timeMatch) return signedTimeResponse(timeMatch[1], env);

    const match = path.match(/^\/rust-v2\/(latest|v\\d+)\/(metadata\\.bin|app-[ab]\\.bin)$/);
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
