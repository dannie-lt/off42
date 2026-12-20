// Build crawlable entry pages next to the shared application bundle.
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createHash } from 'node:crypto';
import products from '../src/products.json' with { type: 'json' };

export const toolNames = { documents: 'nav.documents', spreadsheets: 'nav.spreadsheets', presentations: 'nav.presentations',
  pdf: null, images: 'nav.images', scans: 'nav.scans', lbl42: 'nav.labels',
  mail: 'nav.mail', calls: 'nav.calls', calendar: 'nav.calendar', notes: 'nav.notes' };
/** The only origins a page may connect to besides its own, by app: COM42 reaches its relay and the Dannie ID sign-in
 * service (com42-core: links::DEFAULT_BASE_URL and account::ISSUER). Every other page keeps connect-src 'self'. The
 * hosting headers carry the same exception for /app/:lang/calls/* (test/fixtures/hosting-headers). */
export const networkOrigins = { calls: ['https://com.off42.cc', 'https://login.dannie.cc'] };
/** The page's Content-Security-Policy meta with the app's network origins added to connect-src. */
export function pagePolicy(html, id) {
  const origins = networkOrigins[id];
  if (!origins) return html;
  const policy = /(<meta http-equiv="Content-Security-Policy" content=")([^"]+)(")/;
  if (!policy.test(html)) throw new Error('the page has no Content-Security-Policy meta');
  return html.replace(policy, (_, start, content, end) => start + content.split(';').map(d => d.trim())
    .map(d => d.startsWith('connect-src ') ? [d, ...origins].join(' ') : d).join('; ') + end)
    .replace('<html ', '<html data-network="com42" ');
}
/** Former tool paths: the same page under the old name, with the new page as canonical URL (old links keep working). */
export const toolAliases = { labels: 'lbl42', signatures: 'pdf' };
export const toolPath = (lang, tool) => '/app/' + lang + '/' + tool + '/';
const escape = value => String(value).replace(/[&<>"']/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));

export function buildToolPages(dir) {
  const locales = fileURLToPath(new URL('../src/locales/', import.meta.url));
  const languages = readdirSync(locales).filter(f => f.endsWith('.json')).map(f => f.slice(0,-5));
  const template = readFileSync(join(dir,'index.html'),'utf8');
  const catalog = {};
  const pages = ['/app/'];
  for (const lang of languages) {
    const strings = JSON.parse(readFileSync(join(locales,lang+'.json'),'utf8'));
    const name = id => toolNames[id] ? strings[toolNames[id]] : 'PDF';
    catalog[lang] = Object.fromEntries(Object.keys(toolNames).map(id => [id, name(id)]));
    const nav = Object.keys(toolNames).map(id => '<a href="'+toolPath(lang,id)+'">'+escape(name(id))+'</a>').join(' ');
    for (const id of Object.keys(toolNames)) {
      const description = escape(strings['landing.'+id]);
      const title = escape(name(id)) + ' – OFF42';
      const canonical = 'https://off42.cc' + toolPath(lang,id);
      const alternates = [...languages,'x-default'].map(code => '<link rel="alternate" hreflang="'+code+'" href="https://off42.cc'+toolPath(code==='x-default'?'en':code,id)+'">').join('\n');
      const path = toolPath(lang,id);
      const product = products[id];
      const icons = [192,512].map(size => ({ src: `/app/app-icons/${product.toLowerCase()}-${size}.png`, sizes: `${size}x${size}`, type: 'image/png' }));
      const manifest = { id: toolPath('en',id), name: product + ' · ' + name(id), short_name: product, lang,
        start_url: path, scope: path, display: 'standalone', background_color: '#ffffff', theme_color: '#ffffff', icons };
      const head = '<title>'+title+'</title>\n<meta name="description" content="'+description+'">\n<link rel="canonical" href="'+canonical+'">\n'+alternates
        + `<link rel="manifest" href="${path}manifest.webmanifest"><link rel="apple-touch-icon" href="${icons[0].src}">`;
      const entry = '<main id="tool-entry"><h1>'+escape(name(id))+'</h1><p>'+description+'</p><nav aria-label="'+escape(strings['bar.menu'])+'">'+nav+'</nav></main>';
      const html = pagePolicy(template.replace('<html lang="en">','<html lang="'+lang+'" dir="'+(lang==='ar'?'rtl':'ltr')+'">')
        .replaceAll('href="/en/','href="/'+lang+'/')
        .replace(/<title>[^<]*<\/title>/,head).replace('<body>','<body>'+entry), id);
      for (const path of [id, ...Object.keys(toolAliases).filter(alias => toolAliases[alias] === id)]) {
        const dest = join(dir,lang,path);
        mkdirSync(dest,{recursive:true});
        writeFileSync(join(dest,'index.html'),html);
        if (path === id) writeFileSync(join(dest,'manifest.webmanifest'),JSON.stringify(manifest));
        pages.push(toolPath(lang,path));
      }
    }
  }
  writeFileSync(join(dir, 'tools.json'), JSON.stringify(catalog) + '\n');
  const fontCatalogs = ['fonts/suite/manifest.json', 'fonts/suite/previews.json'].filter(path => existsSync(join(dir, path)));
  const core = ['index.html','favicon.ico','favicon.svg', ...fontCatalogs, ...['assets','app-icons'].flatMap(folder =>
    readdirSync(join(dir,folder)).sort().map(file => folder+'/'+file))];
  const worker = readFileSync(new URL('./service-worker.js',import.meta.url),'utf8');
  const hash = createHash('sha256').update(worker).update(JSON.stringify(pages));
  for (const file of core) hash.update(file).update(readFileSync(join(dir,file)));
  writeFileSync(join(dir,'sw.js'), worker.replace('__CACHE_VERSION__',hash.digest('hex').slice(0,20))
    .replace('__CORE_FILES__',JSON.stringify(core.map(file => '/app/'+file))).replace('__PAGE_URLS__',JSON.stringify(pages)));
}
if (process.argv[2] && import.meta.url === new URL('file://' + process.argv[1]).href) buildToolPages(process.argv[2]);
