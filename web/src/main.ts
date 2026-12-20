// The OFF42 web app: a browser shell over the off42 Rust cores (crates/off42-wasm), which run in a Web Worker
// (engine.worker.ts). Files are read from the user's disk, processed in this tab and offered back as downloads;
// nothing is sent over the network.
//
// Code layout: shell/ holds what every app shares (util.ts helpers, ui.ts controls and menus, app.ts routing, home
// screen and editor frame); apps/ holds one module per app. This file starts the engine and registers the apps.
import { viewDocument } from './apps/documents';
import { MARKUP_EXTENSIONS, SOURCE_EXTENSIONS, TEXT_EXTENSIONS, isSourceFileName } from './apps/text-model';
import { viewImage } from './apps/images';
import { setupLabelHome, viewLabel } from './apps/lbl42';
import { blankPdf, viewPdf } from './apps/pdf';
import { setupSlideThemes, viewPresentation } from './apps/presentations';
import { docTemplates, setupTemplates, sheetTemplates } from './apps/templates';
import { viewSpreadsheet } from './apps/spreadsheets';
import { buildScans } from './apps/scans';
import { setupMail } from './apps/mail';
import { setupCalls } from './apps/calls';
import { setupCalendar } from './apps/calendar';
import { setupNotes } from './apps/notes';
import { type Progress, startEngine } from './engine';
import { chooseLanguage, loadLanguage, t, translatePage } from './i18n';
import { placeIcons } from './icons';
import { type FileApp, buildFileApp, screenDrop, createBlank, current, fileAppFor, fileApps, openFile, pickFile, route, setupDrawer } from './shell/app';
import { applyTheme } from './shell/settings';
import { attempt, button, setupDialog } from './shell/ui';
import { $, MAC, bytesText, message } from './shell/util';

// MARK: - Start

function setupDrop(addScans: (files: File[]) => Promise<void>) {
  const overlay = $('drop-overlay');
  let depth = 0;
  const hasFiles = (e: DragEvent) => [...(e.dataTransfer?.types ?? [])].includes('Files');
  window.addEventListener('dragenter', (e) => {
    if (!hasFiles(e)) return;
    depth += 1;
    overlay.hidden = false;
  });
  window.addEventListener('dragleave', () => {
    depth = Math.max(0, depth - 1);
    if (!depth) overlay.hidden = true;
  });
  window.addEventListener('dragover', (e) => hasFiles(e) && e.preventDefault());
  window.addEventListener('drop', async (e) => {
    if (!hasFiles(e)) return;
    e.preventDefault();
    depth = 0;
    overlay.hidden = true;
    if (current === 'scans') return addScans(Array.from(e.dataTransfer?.files ?? []));
    if (screenDrop[current]) return screenDrop[current]!(Array.from(e.dataTransfer?.files ?? []));
    const dropped = e.dataTransfer?.files[0];
    if (!dropped) return;
    // Chromium hands over the dropped file's handle, so it can be saved in place like a file chosen with Open….
    const item = [...(e.dataTransfer?.items ?? [])].find((i) => i.kind === 'file') as
      (DataTransferItem & { getAsFileSystemHandle?: () => Promise<FileSystemHandle | null> }) | undefined;
    const handle = item?.getAsFileSystemHandle?.().catch(() => null);
    const app = fileApps.find((a) => a.id === current);
    const bytes = new Uint8Array(await dropped.arrayBuffer());
    const fileHandle = await handle;
    await openFile({ name: dropped.name, bytes, handle: fileHandle?.kind === 'file' ? fileHandle as FileSystemFileHandle : undefined },
      fileAppFor(dropped.name) ?? app);
  });
}

function setupKeys() {
  document.addEventListener('keydown', (e) => {
    if (e.defaultPrevented) return;
    const target = e.target as HTMLElement;
    if (target.closest('.menu, .assistant-chat, dialog') || document.querySelector('dialog:modal')) return;
    // The menubar keeps focus after a menu command; its own keys navigate it, but ⌘/Ctrl shortcuts still apply.
    if (target.closest('[role="menubar"]') && !(e.ctrlKey || e.metaKey)) return;
    const app = fileApps.find((a) => a.id === current);
    const open = app?.editor;
    const findCommand = MAC ? e.metaKey && e.shiftKey && !e.ctrlKey && !e.altKey && e.code === 'KeyK'
      : e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey && e.code === 'KeyQ';
    if (findCommand && open?.editor && !e.isComposing) {
      e.preventDefault();
      app?.editorHost.querySelector<HTMLButtonElement>('.find-command')?.click();
      return;
    }
    // New (⌥⌘N / Ctrl+Alt+N) and From Template… (with ⇧): browsers keep ⌘/Ctrl+N, W and T for their windows and tabs.
    if ((e.ctrlKey || e.metaKey) && e.altKey && e.code === 'KeyN' && app && !e.isComposing) {
      e.preventDefault();
      if (e.shiftKey) app.showTemplates?.();
      else if (app.blank) attempt(() => createBlank(app));
      return;
    }
    // The editor's ⌥⌘ / Ctrl+Alt shortcuts (DOC42: + 1, 2, 3 choose the view; browsers keep ⌘/Ctrl+digit for tabs).
    if ((e.ctrlKey || e.metaKey) && e.altKey && !e.shiftKey && app && open?.editor?.shortcut?.(e)) {
      e.preventDefault();
      return;
    }
    if ((e.ctrlKey || e.metaKey) && !e.altKey && app) {
      const key = e.key.toLowerCase();
      const typing = /^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName) || target.isContentEditable;
      // Undo/Redo of the editor (editing surfaces handle these keys themselves first).
      if (!typing && open?.editor?.undo && (key === 'z' || key === 'y')) {
        attempt(key === 'y' || e.shiftKey ? open.editor.redo! : open.editor.undo);
        e.preventDefault();
        return;
      }
      if (e.shiftKey) {
        // ⇧⌘S / Ctrl+Shift+S: Save As… (every editor).
        if (key === 's' && open?.editor) {
          attempt(open.saveAs);
          e.preventDefault();
        }
        return;
      }
      // The editor's own ⌘/Ctrl shortcuts.
      if (open?.editor?.shortcut?.(e)) {
        e.preventDefault();
        return;
      }
      if (key === 'o') attempt(() => pickFile(app));
      else if (key === 's' && open?.editor) attempt(open.download);
      else if (key === 'p' && open?.editor?.printable) open.ctx.print();
      else return;
      e.preventDefault();
      return;
    }
    if (e.ctrlKey || e.metaKey || /^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName) || target.isContentEditable
      || target.closest('.grid-scroll')) return;
    open?.editor?.keydown?.(e);
  });
  // Changes that were not downloaded: the browser asks before the tab is closed or reloaded.
  window.addEventListener('beforeunload', (e) => {
    if (fileApps.some((app) => app.editor?.editor?.dirty?.() || app.editor?.editor?.pendingEdits?.())) e.preventDefault();
  });
}

function splashProgress({ loaded, total }: Progress) {
  const value = total ? Math.min(100, Math.round((loaded / total) * 100)) : 0;
  $('splash-fill').style.width = `${value}%`;
  $('splash').setAttribute('aria-valuenow', String(value));
  $('splash-text').textContent = t('app.loadingPercent', { percent: value });
  $('splash-note').textContent = total ? t('app.loadingBytes', { loaded: bytesText(loaded), total: bytesText(total) }) : '';
}

let loadingProgress: Progress = { loaded: 0, total: 0 };
function fetchEngine() {
  loadingProgress = { loaded: 0, total: 0 };
  return startEngine(progress => {
    loadingProgress = progress;
    if (document.body.dataset.shellReady) splashProgress(progress);
  }).then(version => ({ version }), error => ({ error: message(error) }));
}

async function loadEngine(attempt = fetchEngine()) {
  const splash = $('splash');
  splash.classList.remove('failed');
  splash.setAttribute('role', 'progressbar');
  splashProgress(loadingProgress);
  const result = await attempt;
  if ('error' in result) {
    splash.classList.add('failed');
    splash.setAttribute('role', 'alert');
    $('splash-text').textContent = t('app.engineFailed', { error: result.error });
    $('splash-note').replaceChildren(button(t('app.reload'), () => loadEngine(), { icon: 'refresh', className: 'pill-button' }));
    return;
  }
  $('engine-version').textContent = t('app.engine', { version: result.version });
  $('about-version').textContent = t('app.engine', { version: result.version });
  setupLabelHome(fileApps.find((app) => app.id === 'lbl42')!);
  setupTemplates(fileApps.find((app) => app.id === 'documents')!, docTemplates, ['letters', 'contracts', 'reports', 'personal']);
  setupTemplates(fileApps.find((app) => app.id === 'spreadsheets')!, sheetTemplates, ['finance', 'work', 'home']);
  void setupSlideThemes(fileApps.find((app) => app.id === 'presentations')!).catch(() => {});
  for (const app of fileApps) app.editor?.loadWhenReady?.();
  splash.classList.add('done');
  setTimeout(() => splash.remove(), 400);
  document.body.dataset.ready = 'true';
  if (import.meta.env.PROD && 'serviceWorker' in navigator) {
    void navigator.serviceWorker.register('/app/sw.js', { scope: '/app/' }).catch(() => {});
  }
}

async function start() {
  applyTheme();
  const engine = fetchEngine();
  await loadLanguage(chooseLanguage());
  translatePage();
  const apps: Pick<FileApp, 'id' | 'logo' | 'extensions' | 'formats' | 'view' | 'blank' | 'accepts'>[] = [
    { id: 'documents', logo: 'doc', extensions: ['docx', 'doc', 'odt', 'rtf', 'epub', ...MARKUP_EXTENSIONS, ...TEXT_EXTENSIONS, ...SOURCE_EXTENSIONS],
      // Also files known by name alone: Makefile, Dockerfile, .gitignore, .env…
      accepts: isSourceFileName, formats: 'DOCX, DOC, ODT, RTF, EPUB, Markdown, HTML, TXT, JSON, PY…', view: viewDocument,
      blank: { menu: () => t('menu.newDocument'), untitled: () => t('documents.untitled'), ext: 'docx' } },
    { id: 'spreadsheets', logo: 'xls', extensions: ['xlsx', 'ods', 'xls', 'csv'], formats: 'XLSX, ODS, XLS, CSV', view: viewSpreadsheet,
      blank: { menu: () => t('menu.newSpreadsheet'), untitled: () => t('spreadsheets.untitled'), ext: 'xlsx' } },
    { id: 'presentations', logo: 'ppt', extensions: ['pptx', 'odp'], formats: 'PPTX, ODP', view: viewPresentation,
      blank: { menu: () => t('menu.newPresentation'), untitled: () => t('presentations.untitled'), ext: 'pptx' } },
    { id: 'images', logo: 'img', extensions: ['png', 'jpg', 'jpeg', 'bmp', 'webp', 'gif'], formats: 'PNG, JPEG, BMP, WebP, GIF', view: viewImage },
    { id: 'pdf', logo: 'pdf', extensions: ['pdf'], formats: 'PDF', view: viewPdf,
      blank: { menu: () => t('menu.newDocument'), untitled: () => t('documents.untitled'), ext: 'pdf', bytes: blankPdf } },
    { id: 'lbl42', logo: 'labels', extensions: ['lbl42'], formats: 'LBL42', view: viewLabel,
      blank: { menu: () => t('lbl.newLabel'), untitled: () => t('lbl.untitled'), ext: 'lbl42' } },
  ];
  for (const spec of apps) {
    const app = spec as FileApp;
    fileApps.push(app);
    buildFileApp(app);
  }
  placeIcons();
  setupDrawer();
  ['about', 'stats', 'confirm'].forEach((id) => setupDialog($<HTMLDialogElement>(id)));
  setupDrop(buildScans());
  // Mail, calls, calendar and notes are built when first shown (shell/app.ts route).
  setupMail();
  setupCalls();
  setupCalendar();
  setupNotes();
  setupKeys();
  window.addEventListener('popstate', route);
  route();
  document.getElementById('tool-entry')?.remove();
  $('app').hidden = false;
  $('splash').classList.add('compact');
  document.body.dataset.shellReady = 'true';
  await loadEngine(engine);
}

start();
