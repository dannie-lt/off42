// The web checks in levels: quick ones first, deeper runs only where something failed.
//
//   unit   npm test (engine smoke, offline, text files) — always first; a failure stops here
//   smoke  one browser step per area (shell, phone, doc, xls, ppt, pdf, image, label, scan, assistant, i18n, frame,
//          eml, com, cal, not)
//   area   every step of the areas that failed (a step that fails in smoke and passes here is reported as flaky)
//   full   the whole of test/ui.mjs; run when the area level still fails, to see how far the failure reaches
//
//   node test/levels.mjs                    # auto: unit -> smoke -> area of the failures -> full
//   node test/levels.mjs --level smoke      # one level only (unit still runs first)
//   node test/levels.mjs --level area --areas xls,doc
//   node test/levels.mjs --list             # areas and their steps
//   --build runs `npm run build` first; --dir <dist> is passed to test/ui.mjs.
//
// Steps come from the names in test/ui.mjs and run there with --only and --keep-going. Steps that share the main page
// build on the first one (the loading screen), which therefore runs at every level. Exit code 0 only when the deepest
// level that ran has no failures. `npm run test:ui` stays the complete check before a release.
import { spawnSync, spawn } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const argv = process.argv.slice(2);
const arg = (name) => (argv.includes(name) ? argv[argv.indexOf(name) + 1] : undefined);
const level = arg('--level') ?? 'auto';

// Area of a step: the first pattern that matches its name.
const AREAS = [
  ['eml', /^EML42/],
  ['com', /^COM42/],
  ['cal', /^CAL42/],
  ['not', /^NOT42/],
  ['assistant', /assistant|chat|spending/i],
  ['scan', /^(scans|SCN42)\b/],
  ['label', /^LBL42/],
  ['pdf', /^PDF/],
  ['image', /^images?\b/i],
  ['ppt', /^(Presentations|presentations|edit slides|direct presentation|touch slideshow)/],
  ['xls', /^(Spreadsheets?|spreadsheets|Print the complete large sheet|Print visible ranges|a file opened in the wrong app)/],
  ['doc', /^(Documents|documents|DOCX|The first document|Native IME)/],
  ['i18n', /^(German|Arabic|browser language)/],
  ['phone', /^(phone width|touch workspace)/],
  ['frame', /^(frame|status bar)/],
  ['shell', /./],
];
// The smoke level: one step per area (by the start of its name).
const SMOKE = {
  shell: 'drawer: opens from',
  phone: 'phone width',
  doc: 'Documents: a blank document',
  xls: 'spreadsheets: inspector Number tab',
  ppt: 'presentations: Slide ▾',
  pdf: 'PDF: all pages in a column',
  image: 'images: several pictures in the filmstrip',
  label: 'LBL42: template chooser',
  scan: 'scans: PDF pages are rendered',
  assistant: 'assistant consent, local tools',
  i18n: 'browser language is the default',
  frame: 'frame: Open/Save',
  eml: 'EML42: ',
  com: 'COM42: ',
  cal: 'CAL42: ',
  not: 'NOT42: ',
};
const BASE = 'loading screen';

const source = readFileSync(join(root, 'test/ui.mjs'), 'utf8');
// step('name', …) and the ['name', check, …] rows of the step loops; a name may be several literals joined by +.
const steps = [...source.matchAll(/(?:step\(\s*|\[\s*)((?:'(?:\\.|[^'\\])*'\s*\+?\s*)+),\s*(?:async|\(\)|check\w+)/g)]
  .map((m) => [...m[1].matchAll(/'((?:\\.|[^'\\])*)'/g)].map((l) => l[1].replace(/\\'/g, "'")).join(''));
const areaOf = (name) => AREAS.find(([, re]) => re.test(name))[0];
const byArea = {};
for (const name of steps) (byArea[areaOf(name)] ??= []).push(name);
const find = (prefix) => {
  const hit = steps.filter((s) => s.startsWith(prefix));
  if (hit.length !== 1) throw new Error(`smoke step "${prefix}" matches ${hit.length} steps in test/ui.mjs`);
  return hit[0];
};
const base = find(BASE);

if (argv.includes('--list')) {
  for (const [area] of AREAS) {
    if (!byArea[area]) continue;
    console.log(`${area} (${byArea[area].length}): smoke ${SMOKE[area] ?? '-'}`);
    for (const s of byArea[area]) console.log(`  ${s.slice(0, 120)}`);
  }
  process.exit(0);
}

const npm = (script) => spawnSync('npm', ['run', script], { cwd: root, stdio: 'inherit' }).status;
if (argv.includes('--build') && npm('build') !== 0) process.exit(1);
if (!existsSync(join(root, arg('--dir') ?? 'dist', 'en'))) {
  console.error('no complete build (dist/en is missing): run `npm run build` or pass --build');
  process.exit(1);
}
console.log('\n== unit: npm test');
if (spawnSync('npm', ['test'], { cwd: root, stdio: 'inherit' }).status !== 0) {
  console.log('-- unit failed: the browser levels were not run');
  process.exit(1);
}

const escape = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
/** Runs the named steps (all of test/ui.mjs when names is undefined); resolves to { name: 'passed' | 'failed' }. */
function run(label, names) {
  const list = names && [...new Set([base, ...names])];
  console.log(`\n== ${label}: ${list ? list.length : 'all'} step(s)`);
  const started = Date.now();
  const args = ['test/ui.mjs', '--keep-going', ...(arg('--dir') ? ['--dir', arg('--dir')] : [])];
  if (list) args.push('--only', `^(${list.map(escape).join('|')})$`);
  return new Promise((resolve) => {
    const child = spawn('node', args, { cwd: root, stdio: ['ignore', 'pipe', 'pipe'] });
    let out = '';
    const take = (chunk) => { out += chunk; process.stdout.write(chunk); };
    child.stdout.on('data', take);
    child.stderr.on('data', take);
    child.on('close', (code) => {
      const results = {};
      for (const line of out.split('\n')) {
        const m = /^(ok|FAIL) {1,3}(.*)$/.exec(line);
        if (m && steps.includes(m[2])) results[m[2]] = m[1] === 'ok' ? 'passed' : 'failed';
      }
      // A step that printed nothing did not run to the end (the run stopped earlier): a failure.
      for (const name of list ?? steps) if (!results[name]) results[name] = 'failed';
      // The run's own final checks (no foreign requests, no page errors) belong to no step.
      if (code !== 0 && !Object.values(results).includes('failed')) results['(run checks)'] = 'failed';
      const count = (k) => Object.values(results).filter((v) => v === k).length;
      console.log(`-- ${label}: ${count('passed')} passed, ${count('failed')} failed in ${Math.round((Date.now() - started) / 1000)} s`);
      for (const [name, r] of Object.entries(results)) if (r === 'failed') console.log(`   FAIL ${name.slice(0, 140)}`);
      resolve(results);
    });
  });
}
const failedOf = (results) => Object.keys(results).filter((n) => results[n] === 'failed');

let code;
if (level === 'full') code = failedOf(await run('full')).length ? 1 : 0;
else if (level === 'area') {
  const areas = arg('--areas') ? arg('--areas').split(',') : Object.keys(byArea);
  const unknown = areas.filter((a) => !byArea[a]);
  if (unknown.length) { console.error(`unknown area(s) ${unknown.join(', ')}; see --list`); process.exit(2); }
  code = failedOf(await run(`area ${areas.join(',')}`, areas.flatMap((a) => byArea[a]))).length ? 1 : 0;
} else {
  const smoke = await run('smoke', Object.values(SMOKE).map(find));
  const failed = failedOf(smoke);
  if (!failed.length || level === 'smoke') code = failed.length ? 1 : 0;
  else {
    const areas = [...new Set(failed.map((n) => (steps.includes(n) ? areaOf(n) : 'shell')))];
    const deeper = await run(`area ${areas.join(',')}`, areas.flatMap((a) => byArea[a]));
    const flaky = failed.filter((n) => deeper[n] === 'passed');
    if (flaky.length) console.log(`FLAKY (failed in smoke, passed in area): ${flaky.join('; ')}`);
    code = failedOf(deeper).length ? (failedOf(await run('full')).length ? 1 : 0) : 0;
  }
}
process.exit(code);
