// Background replacement for the COM42 camera. Runs in its own worker: gets a camera frame, finds the person,
// returns the frame with another background. Nothing leaves this computer.
import { ImageSegmenter } from './vision.mjs';

const MW = 256, MH = 144;
const small = new OffscreenCanvas(MW, MH), sctx = small.getContext('2d', { willReadFrequently: true });
const out = new OffscreenCanvas(16, 16), gl = out.getContext('webgl2', { alpha: false, antialias: false, premultipliedAlpha: false });
let segmenter, W = 0, H = 0, past = null, backdrop = { kind: 'blur', level: 1 }, picture = null, clock = 0;

const VS = `#version 300 es
in vec2 p; out vec2 uv; uniform float flip;
void main(){ uv = p*.5+.5; gl_Position = vec4(p.x, p.y*flip, 0., 1.); }`;
const head = `#version 300 es
precision highp float; in vec2 uv; out vec4 o; uniform sampler2D a,b,c; uniform vec2 px; uniform float k;
`;
// Sharpen the coarse mask along the edges that the camera picture itself has.
const REFINE = head + `void main(){
  vec3 me = texture(a,uv).rgb; float sum = 0., w = 0.;
  for (int y=-3;y<=3;y++) for (int x=-3;x<=3;x++) {
    vec2 at = uv + vec2(x,y)*px; vec3 d = texture(a,at).rgb - me;
    float g = exp(-float(x*x+y*y)*.09 - dot(d,d)*90.);
    sum += texture(b,at).r*g; w += g;
  }
  o = vec4(sum/w); }`;
// Blur only the room: the person's colours are left out, so there is no glow around them.
const START = head + `void main(){ float w = 1.-smoothstep(.15,.6,texture(b,uv).r)*k; o = vec4(texture(a,uv).rgb*w, w); }`;
const BLUR = head + `void main(){ vec4 s = vec4(0.); for (int i=-8;i<=8;i++) s += texture(a,uv+px*float(i))*exp(-float(i*i)/28.); o = s/9.2; }`;
// Colours of the person only, spread a little outwards: they replace the old room's tint at the edge.
const PERSON = head + `void main(){ float w = smoothstep(.72,.98,texture(b,uv).r); o = vec4(texture(a,uv).rgb*w, w); }`;
// a: camera, b: sharp mask, c: soft mask, d: new room, e: colours of the person, f: light of the room.
const MIX = head + `uniform sampler2D d,e,f; uniform vec3 tone;
void main(){
  vec3 cam = texture(a,uv).rgb; float sharp = texture(b,uv).r, soft = texture(c,uv).r;
  vec4 g = texture(d,uv); vec3 room = k>.5 ? g.rgb/max(g.a,.004) : g.rgb;
  float m = smoothstep(.30,.92,mix(sharp,soft,.65));
  vec4 p = texture(e,uv);
  vec3 clean = mix(cam, p.rgb/max(p.a,.004), smoothstep(.02,.12,p.a)*(1.-smoothstep(.35,.97,m))*.85);
  if (k<.5) {
    clean *= tone;
    // The room's light reaches slightly over the shoulders and hair, as it would through a lens.
    vec3 light = texture(f,uv).rgb; float rim = 1.-smoothstep(.55,1.,soft);
    clean = 1.-(1.-clean)*(1.-light*rim*.30);
  }
  o = vec4(mix(room, clean, m), 1.); }`;
const programs = {};
function program(name, fs) {
  const p = gl.createProgram();
  for (const [type, src] of [[gl.VERTEX_SHADER, VS], [gl.FRAGMENT_SHADER, fs]]) {
    const s = gl.createShader(type); gl.shaderSource(s, src); gl.compileShader(s); gl.attachShader(p, s);
  }
  gl.bindAttribLocation(p, 0, 'p'); gl.linkProgram(p);
  if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw Error(gl.getProgramInfoLog(p));
  gl.useProgram(p);
  ['a', 'b', 'c', 'd', 'e', 'f'].forEach((n, i) => gl.uniform1i(gl.getUniformLocation(p, n), i));
  programs[name] = { p, px: gl.getUniformLocation(p, 'px'), k: gl.getUniformLocation(p, 'k'), flip: gl.getUniformLocation(p, 'flip'), tone: gl.getUniformLocation(p, 'tone') };
}
function texture() {
  const t = gl.createTexture(); gl.bindTexture(gl.TEXTURE_2D, t);
  for (const [k, v] of [[gl.TEXTURE_MIN_FILTER, gl.LINEAR], [gl.TEXTURE_MAG_FILTER, gl.LINEAR], [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE]]) gl.texParameteri(gl.TEXTURE_2D, k, v);
  return t;
}
const tex = {}, targets = {};
function target(name, w, h) {
  const old = targets[name];
  if (old?.w === w && old.h === h) return old;
  if (old) { gl.deleteTexture(old.t); gl.deleteFramebuffer(old.f); }
  const t = texture(); gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, w, h, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
  const f = gl.createFramebuffer(); gl.bindFramebuffer(gl.FRAMEBUFFER, f);
  gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, t, 0);
  return targets[name] = { t, f, w, h };
}
function pass(name, to, inputs, px = [0, 0], k = 0) {
  const p = programs[name];
  gl.useProgram(p.p);
  gl.bindFramebuffer(gl.FRAMEBUFFER, to?.f ?? null);
  gl.viewport(0, 0, to?.w ?? W, to?.h ?? H);
  inputs.forEach((t, i) => { gl.activeTexture(gl.TEXTURE0 + i); gl.bindTexture(gl.TEXTURE_2D, t); });
  gl.uniform2f(p.px, ...px); gl.uniform1f(p.k, k); if (p.tone) gl.uniform3f(p.tone, ...tone); gl.uniform1f(p.flip, to ? 1 : -1);
  gl.drawArrays(gl.TRIANGLES, 0, 3);
  gl.activeTexture(gl.TEXTURE0);
}
function blur(source, mask, level, without) {
  const w = Math.max(16, W >> (level > 1 ? 3 : 2)), h = Math.max(16, H >> (level > 1 ? 3 : 2)), A = target('blurA', w, h), B = target('blurB', w, h);
  pass('start', A, [source, mask], [0, 0], without);
  for (let i = 0; i < (level > 1 ? 2 : 1); i++) { pass('blur', B, [A.t], [1.15 / w, 0]); pass('blur', A, [B.t], [0, 1.15 / h]); }
  return A.t;
}
let glow = null, roomTone = null, tone = [1, 1, 1];
function upload(t, source) { gl.bindTexture(gl.TEXTURE_2D, t); gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, source); }
function setPicture() {
  if (backdrop.kind !== 'picture' || !W) return;
  const c = new OffscreenCanvas(W, H), x = c.getContext('2d', { willReadFrequently: true }), p = backdrop.bitmap, s = Math.max(W / p.width, H / p.height);
  x.drawImage(p, (W - p.width * s) / 2, (H - p.height * s) / 2, p.width * s, p.height * s);
  picture ??= texture(); upload(picture, x.getImageData(0, 0, W, H));
  // A lens focused on the face leaves the room slightly out of focus.
  const A = target('roomA', W, H), B = target('roomB', W, H);
  pass('blur', B, [picture], [.75 / 1280, 0]); pass('blur', A, [B.t], [0, .75 / 720]);
  const t = new OffscreenCanvas(16, 9), y = t.getContext('2d', { willReadFrequently: true });
  y.imageSmoothingQuality = 'high'; y.drawImage(c, 0, 0, 16, 9);
  const d = y.getImageData(0, 0, 16, 9); glow ??= texture(); upload(glow, d);
  roomTone = [0, 1, 2].map(n => { let q = 0; for (let i = n; i < d.data.length; i += 4) q += d.data[i]; return q / 144 / 255; });
}
// Bring the person's overall light and colour a little closer to the room's.
function setTone(image, mask) {
  const d = image.data, sum = [0, 0, 0]; let w = 0;
  for (let i = 0; i < mask.length; i += 5) if (mask[i] > .8) { w++; for (let n = 0; n < 3; n++) sum[n] += d[i * 4 + n]; }
  if (w < 60 || !roomTone) return;
  const mine = sum.map(v => v / w / 255), lum = v => v[0] * .3 + v[1] * .59 + v[2] * .11, a = lum(mine), b = lum(roomTone);
  const level = Math.min(1.12, Math.max(.84, ((b + .12) / (a + .12)) ** .22));
  for (let n = 0; n < 3; n++) {
    const hue = Math.min(1.07, Math.max(.93, (((roomTone[n] + .1) / (b + .1)) / ((mine[n] + .1) / (a + .1))) ** .16));
    tone[n] += (level * hue - tone[n]) * .08;
  }
}
// Small patches away from the person are pieces of the room that the model mistook for them.
const label = new Int32Array(MW * MH), stack = new Int32Array(MW * MH);
function dropPatches(m) {
  label.fill(0);
  const area = [0]; let n = 0;
  for (let i = 0; i < m.length; i++) {
    if (label[i] || m[i] < .2) continue;
    let top = 0, size = 0; stack[top++] = i; label[i] = ++n;
    while (top) {
      const j = stack[--top], x = j % MW; size++;
      for (const k of [x ? j - 1 : -1, x < MW - 1 ? j + 1 : -1, j - MW, j + MW]) if (k >= 0 && k < m.length && !label[k] && m[k] >= .2) { label[k] = n; stack[top++] = k; }
    }
    area.push(size);
  }
  if (n < 2) return;
  const least = Math.max(...area) * .06;
  for (let i = 0; i < m.length; i++) if (label[i] && area[label[i]] < least) m[i] = 0;
}
// In a dark room the model loses dark clothes or the whole person. It also looks at a brighter copy;
// the picture itself is not changed.
function brighten(image) {
  const d = image.data; let sum = 0, n = 0;
  // Pure black does not count: it is usually the bars beside an upright picture.
  for (let i = 0; i < d.length; i += 16) { const v = d[i] * .3 + d[i + 1] * .59 + d[i + 2] * .11; if (v > 3) { sum += v; n++; } }
  const mean = n ? sum / n / 255 : 0;
  if (mean > .24) return null;
  const power = Math.max(.42, Math.log(.4) / Math.log(Math.max(mean, .02))), curve = new Uint8ClampedArray(256);
  for (let i = 0; i < 256; i++) curve[i] = 255 * (i / 255) ** power;
  for (let i = 0; i < d.length; i += 4) { d[i] = curve[d[i]]; d[i + 1] = curve[d[i + 1]]; d[i + 2] = curve[d[i + 2]]; }
  return image;
}
function findPerson(frame) {
  sctx.drawImage(frame, 0, 0, MW, MH);
  const look = image => { let m; clock = Math.max(clock + 1, Math.round(performance.now())); segmenter.segmentForVideo(image, clock, r => { m = r.confidenceMasks[0].getAsFloat32Array().slice(); }); return m; };
  const image = sctx.getImageData(0, 0, MW, MH), now = look(image), light = brighten(image);
  if (light) look(light).forEach((v, i) => { if (v > now[i]) now[i] = v; });
  dropPatches(now);
  if (backdrop.kind === 'picture') setTone(image, now);
  // Hold a steady edge, but follow a real movement at once.
  if (past?.length === now.length) for (let i = 0; i < now.length; i++) { const d = now[i] - past[i], sure = Math.abs(now[i] - .5) * 2; now[i] = past[i] + d * Math.min(1, .12 + sure * .3 + Math.abs(d) * sure * 1.3); }
  past = now;
  const bytes = new Uint8Array(now.length);
  // Decide first, soften the outline later: a doubtful area must not turn into smoke.
  for (let i = 0; i < now.length; i++) { const v = Math.min(1, Math.max(0, (now[i] - .36) / .28)); bytes[i] = v * v * (3 - 2 * v) * 255; }
  return bytes;
}
function render(frame) {
  if (frame.width !== W || frame.height !== H) { W = out.width = frame.width; H = out.height = frame.height; past = null; setPicture(); }
  const mask = findPerson(frame);
  gl.bindTexture(gl.TEXTURE_2D, tex.frame); gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, frame);
  gl.bindTexture(gl.TEXTURE_2D, tex.mask); gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.R8, MW, MH, 0, gl.RED, gl.UNSIGNED_BYTE, mask);
  const edge = target('edge', W >> 1, H >> 1);
  pass('refine', edge, [tex.frame, tex.mask], [1 / 320, 1 / 180]);
  const w = W >> 1, h = H >> 1, softA = target('softA', w, h), softB = target('softB', w, h);
  pass('blur', softB, [edge.t], [.8 / 640, 0]); pass('blur', softA, [softB.t], [0, .8 / 360]);
  const skinA = target('skinA', W >> 2, H >> 2), skinB = target('skinB', W >> 2, H >> 2);
  pass('person', skinA, [tex.frame, edge.t]);
  pass('blur', skinB, [skinA.t], [1 / 320, 0]); pass('blur', skinA, [skinB.t], [0, 1 / 180]);
  const isBlur = backdrop.kind === 'blur', room = isBlur ? blur(tex.frame, edge.t, backdrop.level, 1) : targets.roomA.t;
  pass('mix', null, [tex.frame, edge.t, softA.t, room, skinA.t, isBlur ? room : glow], [0, 0], isBlur ? 1 : 0);
  if (gl.isContextLost()) throw Error('context lost');
  return out.transferToImageBitmap();
}
// The large file is read here first, to report progress; MediaPipe then takes it from the browser's cache.
const WASM = new URL('vision_wasm_module_internal.wasm', import.meta.url), WASM_BYTES = 13793942;
async function load(url, note) {
  const r = await fetch(url);
  if (!r.ok) throw Error('load ' + r.status);
  const parts = [], reader = r.body.getReader();
  let bytes = 0, told = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    bytes += value.length;
    if (note) { if (performance.now() - told > 200) { told = performance.now(); note(bytes); } } else parts.push(value);
  }
  return note ? null : new Uint8Array(await new Blob(parts).arrayBuffer());
}
self.onmessage = async ({ data }) => {
  try {
    if (data.backdrop) { backdrop = data.backdrop; setPicture(); }
    if (data.start) {
      if (!gl) throw Error('no webgl2');
      const [model] = await Promise.all([load(new URL('selfie.tflite', import.meta.url)), load(WASM, bytes => postMessage({ loaded: Math.min(.99, bytes / WASM_BYTES) }))]);
      postMessage({ loaded: 1 });
      segmenter = await ImageSegmenter.createFromOptions({
        wasmLoaderPath: new URL('vision_wasm_module_internal.js', import.meta.url).href, wasmBinaryPath: WASM.href
      }, { baseOptions: { modelAssetBuffer: model, delegate: 'CPU' }, runningMode: 'VIDEO', outputConfidenceMasks: true, outputCategoryMask: false });
      const quad = gl.createBuffer(); gl.bindBuffer(gl.ARRAY_BUFFER, quad);
      gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
      gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
      program('refine', REFINE); program('start', START); program('blur', BLUR); program('person', PERSON); program('mix', MIX);
      tex.frame = texture(); tex.mask = texture();
      // The page's own timers slow down in a hidden tab; a worker's do not.
      setInterval(() => postMessage({ tick: true }), 1000 / 24);
      postMessage({ ready: true });
    }
    if (data.frame) {
      const began = performance.now(), result = render(data.frame);
      data.frame.close();
      postMessage({ result, ms: performance.now() - began }, [result]);
    }
  } catch (error) { postMessage({ error: String(error?.message || error) }); }
};
