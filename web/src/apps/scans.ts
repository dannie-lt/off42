import { el } from '../dom';
import { surfaceAssistant } from '../assistant';
import { call, callTransferring, json } from '../engine';
import { t } from '../i18n';
import { appLogo, icon } from '../icons';
import { bindDrawerTrigger, openDrawer } from '../shell/app';
import { showSettings } from '../shell/settings';
import { button, notify } from '../shell/ui';
import { $, MIME, download, message } from '../shell/util';
import { Renderer } from './pdf';

type ScanPage = { title: string; pdf: Uint8Array; index: number; preview?: string };

async function readPages(file: File): Promise<ScanPage[]> {
  if (file.type === 'application/pdf' || /\.pdf$/i.test(file.name)) {
    const pdf = new Uint8Array(await file.arrayBuffer());
    const { handle } = await json<{handle?: number}>('pdfOpen', pdf, '');
    if (!handle) throw new Error(t('pdf.encrypted'));
    let pages: ScanPage[];
    try {
      const state = await json<{pages: unknown[]}>('pdfState', handle);
      pages = state.pages.map((_, index) => ({ title: `${file.name} · ${t('pdf.page')} ${index + 1}`, pdf, index }));
    } finally { await call('pdfClose', handle); }
    // Page cards show the actual page, rendered by the same PDF renderer as PDF42 at thumbnail size.
    const renderer = new Renderer();
    try {
      await renderer.load(pdf);
      for (const page of pages) {
        try {
          const r = await renderer.request<{ width: number; height: number; pixels: Uint8Array }>('render',
            { page: page.index, width: 360, maxPixels: 600_000 });
          const canvas = document.createElement('canvas');
          canvas.width = r.width;
          canvas.height = r.height;
          canvas.getContext('2d')!.putImageData(new ImageData(new Uint8ClampedArray(r.pixels.buffer as ArrayBuffer, r.pixels.byteOffset, r.pixels.byteLength), r.width, r.height), 0, 0);
          const blob = await new Promise<Blob | null>(resolve => canvas.toBlob(resolve, 'image/jpeg', 0.85));
          if (blob) page.preview = URL.createObjectURL(blob);
        } catch { /* the card keeps its page icon */ }
      }
    } catch { /* thumbnails are optional; the pages still import */ } finally { renderer.dispose(); }
    return pages;
  }
  const image = await createImageBitmap(file);
  const canvas = document.createElement('canvas');
  // Keep phone photos within a practical canvas size while preserving their aspect ratio and EXIF orientation.
  const scale = Math.min(1, 4096 / Math.max(image.width, image.height));
  canvas.width = Math.max(1, Math.round(image.width * scale));
  canvas.height = Math.max(1, Math.round(image.height * scale));
  try {
    const context = canvas.getContext('2d')!;
    context.fillStyle = '#fff';
    context.fillRect(0, 0, canvas.width, canvas.height);
    context.drawImage(image, 0, 0, canvas.width, canvas.height);
  } finally { image.close(); }
  const blob = await new Promise<Blob>((resolve, reject) => canvas.toBlob(b => b ? resolve(b) : reject(new Error(file.name)), 'image/jpeg', 0.94));
  const jpeg = new Uint8Array(await blob.arrayBuffer());
  const page = { width: canvas.width, height: canvas.height, length: jpeg.length };
  const pdf = await callTransferring<Uint8Array>('deckImagesPdf', page.width * 0.75, page.height * 0.75, jpeg, JSON.stringify([page]));
  return [{ title: file.name, pdf, index: 0, preview: URL.createObjectURL(blob) }];
}

export function buildScans() {
  const pages: ScanPage[] = [];
  const list = el('ol', { className: 'scan-pages', aria: { label: t('pdf.pages') } });
  const files = el('input', { type: 'file', multiple: true, accept: 'image/*,application/pdf', hidden: true });
  const camera = el('input', { type: 'file', accept: 'image/*', capture: 'environment', hidden: true });
  let pending = false;
  let dirty = false;
  let revision = 0;
  let saved = false;
  // The suite's start window (DESIGN.md, "Start window"): the same left column as the other apps (icon, code, name,
  // actions, privacy, apps and settings); the right side is the scan itself, its pages in order. The status bar
  // carries the file state as in the editors.
  const add = button(t('scans.add'), () => files.click(), { className: 'pill-button home-open', icon: 'folder' });
  const photo = button(t('scans.photo'), () => camera.click(), { className: 'outline-button home-photo', icon: 'picture' });
  photo.hidden = !matchMedia('(pointer: coarse)').matches;
  const save = button(t('scans.save'), async () => {
    await withControls(async () => {
      const renderer = new Renderer();
      try {
        const { bytes } = await renderer.request<{ bytes: Uint8Array }>('assemblePages', { pages: pages.map(({ pdf, index }) => ({ pdf, index })) });
        download(bytes, 'Scan.pdf', MIME.pdf);
        dirty = false;
        saved = true;
      } finally { renderer.dispose(); }
    });
  }, { className: 'outline-button scan-save', icon: 'download' });
  const appsButton = el('button', { type: 'button', className: 'icon-button menu-button', title: t('home.apps'), aria: { label: t('home.apps') } }, icon('grid'));
  bindDrawerTrigger(appsButton);
  const titleSwitchButton = el('button', { type: 'button', className: 'icon-button app-switch-button', title: t('home.apps'),
    aria: { label: t('home.apps') } }, icon('grid'));
  bindDrawerTrigger(titleSwitchButton);
  const scanLogo = appLogo('scan', 44);
  scanLogo.classList.add('clickable-logo');
  scanLogo.addEventListener('click', openDrawer);
  const settingsButton = el('button', { type: 'button', className: 'icon-button settings-button', title: t('settings.title'), aria: { label: t('settings.title') } }, icon('settings'));
  settingsButton.addEventListener('click', () => showSettings(settingsButton));
  const side = el('aside', { className: 'home-side' },
    el('div', { className: 'app-title' }, scanLogo,
      el('div', { className: 'app-title-text' }, el('span', { className: 'app-code', textContent: 'SCN42', dir: 'ltr' }),
        el('h1', { textContent: t('nav.scans') })), titleSwitchButton),
    el('div', { className: 'home-actions' }, add, photo),
    el('div', { className: 'home-side-end' },
      el('p', { className: 'home-privacy', textContent: t('home.privacyShort') }),
      el('div', { className: 'home-side-tools' }, appsButton, settingsButton,
        el('span', { className: 'home-formats', textContent: 'JPG, PNG, HEIC, PDF → PDF', dir: 'ltr' }))));
  const heading = el('h2', { className: 'home-heading', id: 'scans-pages-heading', textContent: t('pdf.pages') });
  list.setAttribute('aria-labelledby', heading.id);
  list.removeAttribute('aria-label');
  const empty = el('div', { className: 'recent-empty-box scan-empty' }, icon('scanner', 'icon big'),
    el('p', { className: 'recent-empty', textContent: t('scans.empty') }));
  const stateDot = el('span', { className: 'file-dot' });
  const stateText = el('span', { className: 'file-state-label' });
  const countText = el('span', { className: 'status-item scan-count' });
  const fileState = el('span', { className: 'file-state', role: 'status' }, stateDot, stateText);
  const status = el('footer', { className: 'status-bar doc-status shell-status scan-status' }, countText,
    fileState, el('span', { className: 'doc-status-space' }));
  const section = el('section', { id: 'scans', hidden: true, className: 'screen file-screen app-scan' },
    el('div', { className: 'home scan-home' },
      el('div', { className: 'home-body' }, side,
        el('main', { className: 'home-main scan-workspace' },
          el('div', { className: 'home-main-head' }, heading, el('div', { className: 'scan-head-actions' }, save)), files, camera, list, empty)),
      status));
  function movePage(from: number, to: number) {
    if (from === to) return;
    const [page] = pages.splice(from, 1);
    pages.splice(to, 0, page);
    revision++;
    dirty = true;
    render();
  }
  const scanState = () => ({ pageCount: pages.length, revision, busy: pending });
  const assistant = surfaceAssistant({
    kind: 'scan',
    snapshot: scanState,
    actions: () => [
      { id: 'get_scan_info', label: t('pdf.pages'), readOnly: true, run: scanState },
      { id: 'move_page', label: t('pdf.movePage'), disabled: pending || pages.length < 2,
        value: 'from,to,revision (1-based current page, final position, revision from get_scan_info)',
        run(value) {
          const match = /^\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*$/.exec(value ?? '');
          if (!match) throw new Error('Use from,to,revision.');
          const [from, to, expectedRevision] = match.slice(1).map(Number);
          if (pending || expectedRevision !== revision) throw new Error(t('ai.stale'));
          if (from < 1 || from > pages.length || to < 1 || to > pages.length) throw new Error('Page number is outside this scan.');
          movePage(from - 1, to - 1);
        } },
    ],
  });
  // The assistant (web only) is a side panel, opened from the button beside Save PDF; no floating bubble.
  assistant.element.querySelector('.assistant-launcher')?.classList.replace('assistant-launcher', 'assistant-launcher-inner');
  const assistantSlot = el('aside', { className: 'workspace-assistant scan-assistant-slot', aria: { label: t('ai.title') } }, assistant.element);
  const assistantButton = el('button', { type: 'button', className: 'tool bar-tool assistant-launcher', title: t('ai.title'),
    aria: { label: t('ai.title'), pressed: 'false', expanded: 'false' } }, icon('assistant'));
  assistantButton.addEventListener('click', () => assistant.element.querySelector<HTMLButtonElement>('.assistant-launcher-inner')?.click());
  const dialog = assistant.element.querySelector('dialog');
  if (dialog) new MutationObserver(() => {
    section.querySelector('.scan-home')!.classList.toggle('with-assistant', dialog.open);
    assistantButton.setAttribute('aria-pressed', String(dialog.open));
    assistantButton.setAttribute('aria-expanded', String(dialog.open));
  }).observe(dialog, { attributes: true, attributeFilter: ['open'] });
  section.querySelector('.home-body')!.append(assistantSlot);
  section.querySelector('.scan-head-actions')!.append(assistantButton);
  function render() {
    add.disabled = photo.disabled = pending;
    save.disabled = pending || pages.length === 0;
    empty.hidden = pages.length > 0;
    countText.textContent = pages.length ? t('scans.pageCount', { count: pages.length }) : '';
    const state = pages.length === 0 ? 'clean' : dirty ? 'dirty' : saved ? 'saved' : 'clean';
    fileState.dataset.state = state;
    stateText.textContent = state === 'dirty' ? t('edit.edited') : state === 'saved' ? t('status.downloaded') : '';
    stateDot.hidden = pages.length === 0;
    document.title = pages.length ? `Scan.pdf — SCN42` : `SCN42 · ${t('nav.scans')}`;
    list.replaceChildren(...pages.map((page, i) => {
      const tool = (name: string, label: string, run: () => void) => {
        const b = el('button', { type: 'button', className: 'icon-button scan-tool', title: label, aria: { label } }, icon(name));
        b.addEventListener('click', run);
        return b;
      };
      const up = tool('moveUp', t('pdf.moveUp'), () => movePage(i, i - 1));
      const down = tool('moveDown', t('pdf.moveDown'), () => movePage(i, i + 1));
      const remove = tool('trash', t('pdf.deletePage'), () => {
        pages.splice(i, 1);
        revision++;
        if (page.preview) URL.revokeObjectURL(page.preview);
        dirty = pages.length > 0;
        render();
      });
      up.disabled = pending || i === 0;
      down.disabled = pending || i + 1 === pages.length;
      remove.disabled = pending;
      const art = el('div', { className: 'scan-art' }, page.preview ? el('img', { src: page.preview, alt: '' }) : icon('pages', 'icon big'));
      return el('li', { className: 'scan-card' }, art, el('span', { textContent: `${i + 1}. ${page.title}`, dir: 'auto' }),
        el('div', { className: 'scan-tools' }, up, down, remove));
    }));
  }
  // Files added (or dropped) while an import or save runs wait here and are imported after it.
  const queued: File[] = [];
  async function withControls(action: () => Promise<void>) {
    if (pending) return;
    pending = true;
    render();
    try { await action(); } catch (error) { notify(message(error), 'warn'); }
    finally {
      pending = false;
      render();
      if (queued.length) void append([]);
    }
  }
  function append(selected: File[]) {
    queued.push(...selected);
    if (pending) return Promise.resolve();
    return withControls(async () => {
      for (let file = queued.shift(); file; file = queued.shift()) {
        // One unreadable file is reported; the others are still imported.
        try {
          const imported = await readPages(file);
          for (const page of imported) pages.push(page);
          if (imported.length) { dirty = true; revision++; }
        } catch (error) { notify(`${file.name}: ${message(error)}`, 'warn'); }
      }
    });
  }
  for (const input of [files, camera]) input.addEventListener('change', () => {
    const selected = Array.from(input.files ?? []);
    input.value = '';
    void append(selected);
  });
  window.addEventListener('beforeunload', e => { if (dirty || pending) e.preventDefault(); });
  $('app').append(section);
  render();
  return append;
}
