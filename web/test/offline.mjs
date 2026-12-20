// Checks the production build for the "nothing leaves the browser" promise: the page carries a Content
// Security Policy that limits fetches to its own origin, and the bundle loads its resources locally.
// Run after `npm run build`.
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';
import assert from 'node:assert/strict';

const dist = join(dirname(fileURLToPath(import.meta.url)), '..', 'dist');
const index = join(dist, 'index.html');
const html = readFileSync(index, 'utf8');

const csp = html.match(/http-equiv="Content-Security-Policy" content="([^"]+)"/)?.[1];
assert.ok(csp, 'index.html has a Content-Security-Policy');
const directives = Object.fromEntries(csp.split(';').map((d) => d.trim().split(/\s+/)).map(([k, ...v]) => [k, v]));
assert.deepEqual(directives['connect-src'], ["'self'"]);
assert.deepEqual(directives['default-src'], ["'self'"]);
assert.ok(!directives['script-src'].some((s) => /^https?:|\*/.test(s)), 'scripts only from the app');

// The QR form displays this URL as example content.
const allowed = new Set(['https://off42.cc']);
// This literal in the Emscripten loader is help text in an exception. All PDFium fetches use the bundled WASM.
const pdfiumHelp = 'https://emscripten.org/docs/getting_started/FAQ.html#how-do-i-run-a-local-webserver-for-testing-why-does-my-program-stall-in-downloading-or-preparing';
const files = [index, ...readdirSync(join(dist, 'assets'))
  .filter((f) => /\.(js|css)$/.test(f)).map((f) => join(dist, 'assets', f))];
for (const file of files) {
  // The About dialog links to the publisher's website. Only an explicit click opens it.
  const source = file === index
    ? html.replace(/(<a\s+href=")https:\/\/dnn\.cc\/(?=")/g, '$1')
    : readFileSync(file, 'utf8');
  for (const url of source.match(/https?:\/\/[^"'`\s)<>]+/g) ?? []) {
    assert.ok(allowed.has(url) || (file.includes('/pdf.worker-') && url === pdfiumHelp) || url.startsWith('http://www.w3.org/'), `unexpected remote URL ${url} in ${file}`);
  }
}
assert.ok(readdirSync(join(dist, 'assets')).some((f) => f.endsWith('.wasm')), 'the engine is bundled as a local file');
console.log('ok   production build is self-contained (CSP connect-src \'self\', local resources)');

// Every generated app page keeps the same policy, except the COM42 pages: they may also connect to the COM42 relay and
// to Dannie ID sign-in (scripts/tool-pages.mjs, networkOrigins). The site's headers say the same, path by path.
const { networkOrigins, toolNames, toolAliases } = await import('../scripts/tool-pages.mjs');
const { parseHeaders } = await import('./serve.mjs');
const policyOf = (text) => Object.fromEntries(text.split(';').map((d) => d.trim().split(/\s+/)).filter(([k]) => k).map(([k, ...v]) => [k, v]));
assert.deepEqual(Object.keys(networkOrigins), ['calls'], 'only COM42 reaches the network');
const hosting = parseHeaders(readFileSync(join(dirname(fileURLToPath(import.meta.url)), 'fixtures', 'hosting-headers'), 'utf8'));
/** The connections the site's header allows on a path (connect-src, else default-src). */
const effective = (path) => {
  const header = policyOf(hosting(path).get('content-security-policy') ?? '');
  return header['connect-src'] ?? header['default-src'];
};
const langs = readdirSync(dist).filter((d) => existsSync(join(dist, d, 'documents', 'index.html')));
assert.equal(langs.length, 20, 'tool pages in 20 languages');
let pages = 0;
for (const lang of langs) {
  for (const tool of [...Object.keys(toolNames), ...Object.keys(toolAliases)]) {
    const page = readFileSync(join(dist, lang, tool, 'index.html'), 'utf8');
    const meta = policyOf(page.match(/http-equiv="Content-Security-Policy" content="([^"]+)"/)?.[1] ?? '');
    const header = effective(`/app/${lang}/${tool}/`);
    const expected = ["'self'", ...(networkOrigins[tool] ?? [])];
    assert.deepEqual(meta['connect-src'], expected, `connect-src of /app/${lang}/${tool}/`);
    assert.deepEqual(header, expected, `hosting connect-src of /app/${lang}/${tool}/`);
    for (const key of Object.keys(directives)) if (key !== 'connect-src') assert.deepEqual(meta[key], directives[key], `${key} of /app/${lang}/${tool}/`);
    assert.equal(/<html[^>]*data-network="com42"/.test(page), tool in networkOrigins, `network marker of /app/${lang}/${tool}/`);
    for (const url of page.replace(/http-equiv="Content-Security-Policy" content="[^"]+"/, '').match(/https?:\/\/[^"'`\s)<>]+/g) ?? []) {
      assert.ok(allowed.has(url) || url === 'https://dnn.cc/' || url.startsWith('https://off42.cc/'), `unexpected remote URL ${url} in /app/${lang}/${tool}/`);
    }
    pages++;
  }
}
for (const path of ['/app/', '/app/index.html', '/app/assets/x.js', '/app/sw.js', '/app/en/calls-x/', '/app/calls/', '/app/en/mail/calls/']) {
  assert.deepEqual(effective(path), ["'self'"], `hosting connect-src of ${path}`);
}
// The origins come from com42-core (the bundle holds no remote address): the relay of the invite links, the issuer.
const wasm = await import('../src/wasm/off42_wasm.js');
wasm.initSync({ module: readFileSync(new URL('../src/wasm/off42_wasm_bg.wasm', import.meta.url)) });
const oidc = JSON.parse(wasm.callsOidcEndpoints(''));
assert.deepEqual(networkOrigins.calls, [new URL(wasm.callsInviteLink('', 'x')).origin, new URL(oidc.issuer).origin]);
for (const url of Object.values(oidc)) assert.equal(new URL(url).origin, networkOrigins.calls[1]);
console.log(`ok   ${pages} app pages: only COM42 may connect to its relay and Dannie ID; meta and hosting headers agree`);
