import { describe, expect, it } from "vitest";
import { SELF } from "cloudflare:test";

const wasm = "https://com.off42.cc/scene/1/vision_wasm_module_internal.wasm";
describe("background module", () => {
  it("goes out compressed in advance, and plain to clients that cannot read it", async () => {
    const br = await SELF.fetch(wasm, { headers: { "Accept-Encoding": "gzip, br" }, encodeResponseBody: "manual" });
    expect(br.headers.get("Content-Encoding")).toBe("br");
    expect(br.headers.get("Content-Type")).toBe("application/wasm");
    expect(br.headers.get("Content-Security-Policy")).toContain("connect-src 'self'");
    expect(br.headers.get("Cache-Control")).toContain("immutable");
    const plain = await SELF.fetch(wasm, { headers: { "Accept-Encoding": "identity" } });
    expect(plain.headers.get("Content-Encoding")).toBe(null);
    expect(new Uint8Array(await plain.arrayBuffer()).slice(0, 4)).toEqual(new Uint8Array([0, 97, 115, 109]));
  });
  // Uncompressed it is over the limit for one file, so a client without Brotli gets nothing and keeps the small model.
  it("offers the large background runtime only compressed", async () => {
    const url = "https://com.off42.cc/scene/2/ort.wasm";
    const br = await SELF.fetch(url, { headers: { "Accept-Encoding": "gzip, br" }, encodeResponseBody: "manual" });
    expect([br.status, br.headers.get("Content-Encoding"), br.headers.get("Content-Type")]).toEqual([200, "br", "application/wasm"]);
    expect(br.headers.get("Cache-Control")).toContain("immutable");
    await br.arrayBuffer();
    const plain = await SELF.fetch(url, { headers: { "Accept-Encoding": "identity" } });
    expect(plain.status).toBe(404);
    await plain.arrayBuffer();
  });
});
