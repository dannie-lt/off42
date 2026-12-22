import { generateKeyPairSync } from "node:crypto";
import { readFileSync } from "node:fs";
import { defineConfig } from "vitest/config";
import { cloudflareTest } from "@cloudflare/vitest-plugin";

// Local signing keys standing in for the login.dannie.cc realm: the Worker fetches their public halves from the
// realm's JWKS URL, answered here by Miniflare's outbound service. Nothing leaves this machine.
const rsa = generateKeyPairSync("rsa", { modulusLength: 2048 });
const ec = generateKeyPairSync("ec", { namedCurve: "P-256" });
const stranger = generateKeyPairSync("rsa", { modulusLength: 2048 });
const pub = (k, kid, alg) => ({ ...k.publicKey.export({ format: "jwk" }), kid, alg, use: "sig" });
const priv = (k, kid, alg) => JSON.stringify({ ...k.privateKey.export({ format: "jwk" }), kid, alg });
const JWKS = { keys: [pub(rsa, "rsa-1", "RS256"), pub(ec, "ec-1", "ES256")] };
export const ISSUER = "https://login.dannie.cc/realms/projects";

// The Worker imports the call page and voice files as text and data (wrangler rules); Vite needs the same.
const htmlAsText = {
  name: "html-as-text",
  enforce: "pre",
  load(id) {
    if (id.endsWith(".html") || id.endsWith(".txt")) return `export default ${JSON.stringify(readFileSync(id, "utf8"))};`;
    if (id.endsWith(".bin")) return `export default Uint8Array.from(atob("${readFileSync(id, "base64")}"), c => c.charCodeAt(0)).buffer;`;
  },
};

export default defineConfig({
  plugins: [
    htmlAsText,
    cloudflareTest({
      wrangler: { configPath: "./wrangler.jsonc" },
      miniflare: {
        bindings: {
          ROOM_TOKEN_SECRET: "test-room-token-secret-0123456789abcdef",
          TEST_RSA_JWK: priv(rsa, "rsa-1", "RS256"),
          TEST_EC_JWK: priv(ec, "ec-1", "ES256"),
          TEST_STRANGER_JWK: priv(stranger, "rsa-1", "RS256"),
        },
        outboundService(request) {
          const url = new URL(request.url);
          if (url.href === `${ISSUER}/protocol/openid-connect/certs`) {
            return new Response(JSON.stringify(JWKS), { headers: { "Content-Type": "application/json" } });
          }
          return new Response("blocked in tests", { status: 599 });
        },
      },
    }),
  ],
  test: { include: ["test/**/*.test.js"] },
});
