// Checks the production build for the "nothing leaves the browser" promise: the page carries a Content
// Security Policy that limits fetches to its own origin, and the bundle loads its resources locally.
// Run after `npm run build`.
import { readFileSync, readdirSync } from 'node:fs';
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

// The QR form displays off42.cc; COM42 rooms open on first-party com.off42.cc.
const allowed = new Set(['https://off42.cc', 'https://com.off42.cc']);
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
