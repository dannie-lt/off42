// The app shell: app list, drawer, routing, recent files, the start window, the editor frame (toolbar row, tool
// strip, inspector with tabs, the assistant panel, status bar), Save/Save As, printing, zoom, edit sessions and
// history controls.
import { type EditorAction, fileAssistant, surfaceAssistant } from '../assistant';
import { type Selection as AssistantSelection } from '../assistant-context';
import { el } from '../dom';
import { searchCommands } from './command-search';
import { call, json } from '../engine';
import { LANGUAGES, language, switchLanguage, t } from '../i18n';
import { canSaveInPlace, chooseSaveTarget, forgetStored, keepCopy, loadHandle, loadThumb, permitted, pickWithHandles, readCopy,
  saveHandle, saveThumb, thumbnail, writeHandle } from './files';
import { showSettings } from './settings';
import { appLogo, icon } from '../icons';
import products from '../products.json';
import { type MenuItem, type MenuSpec, SEP, anchorFor, ask, busy, button, closeMenus, dropdown, menubar, notify, placeAttached,
  setupDialog, showAbout, showAttached, showMenu, showSheet, tool } from './ui';
import { $, MAC, MIME, download, extension, message, percent, rtl, shortcut, stem } from './util';

// MARK: - Apps, drawer and routing

export type AppId = keyof typeof products;
export const APPS: { id: AppId; logo: string; name: () => string }[] = [
  { id: 'documents', logo: 'doc', name: () => t('nav.documents') },
  { id: 'spreadsheets', logo: 'xls', name: () => t('nav.spreadsheets') },
  { id: 'presentations', logo: 'ppt', name: () => t('nav.presentations') },
  { id: 'images', logo: 'img', name: () => t('nav.images') },
  { id: 'pdf', logo: 'pdf', name: () => 'PDF' },
  { id: 'scans', logo: 'scan', name: () => t('nav.scans') },
  { id: 'lbl42', logo: 'labels', name: () => t('nav.labels') },
  { id: 'mail', logo: 'mail', name: () => t('nav.mail') },
  { id: 'calls', logo: 'calls', name: () => t('nav.calls') },
  { id: 'calendar', logo: 'calendar', name: () => t('nav.calendar') },
  { id: 'notes', logo: 'notes', name: () => t('nav.notes') },
];
/** COM42 talks to its relay and to login.dannie.cc, so its pages (`/app/<lang>/calls/`) are built with a Content
 * Security Policy of their own that allows exactly those two origins (scripts/tool-pages.mjs, `data-network`); every
 * other app page allows only its own origin. Moving between COM42 and another app therefore loads the other page
 * instead of switching screens in place, so no document is ever edited under the COM42 policy. */
export const NETWORK_APPS = new Set<AppId>(['calls']);
const networkPage = () => document.documentElement.dataset.network === 'com42';
/** Whether showing `id` here would run it under the wrong page policy (never in the dev server, which has none). */
export const crossesPolicy = (id: AppId) => import.meta.env.PROD && NETWORK_APPS.has(id) !== networkPage();
export const appInfo = (id: AppId) => APPS.find((a) => a.id === id)!;
export const toolSetup: Partial<Record<AppId, () => void>> = {
};
/** Files dropped on the window while an app without an editor is shown (mail files on EML42, .ics on CAL42…). */
export const screenDrop: Partial<Record<AppId, (files: File[]) => void>> = {};
/** Former tool ids that now open another app (old links and bookmarks). Signatures and stamps live in PDF ▸ Sign. */
export const APP_ALIASES: Record<string, AppId> = { labels: 'lbl42', signatures: 'pdf' };
export const initialised = new Set<string>();
export let current: AppId = 'documents';

function policyReload(set?: string): string | null {
  try {
    if (set === undefined) return sessionStorage.getItem('off42.policyReload');
    if (set) sessionStorage.setItem('off42.policyReload', set);
    else sessionStorage.removeItem('off42.policyReload');
  } catch {
    // Storage unavailable: count this page as tried, so a wrong offline copy never reloads in a loop.
    return location.pathname;
  }
  return null;
}

export function route() {
  const root = location.pathname === '/app/' || location.pathname === '/';
  // Early releases bookmarked tools as /app/#signatures and /app/#documents.
  const segment = root ? location.hash.slice(1) : location.pathname.split('/')[3];
  const requested = (APP_ALIASES[segment] ?? segment) as AppId;
  const id = APPS.some((a) => a.id === requested) ? requested : 'documents';
  if (crossesPolicy(id)) {
    // Load the app's own page (once: an offline copy of the wrong page must not reload for ever).
    const target = toolPath(id);
    if (policyReload() !== target) {
      policyReload(target);
      location.replace(target);
      return;
    }
  }
  policyReload('');
  current = id;
  closeMenus(0);
  document.querySelectorAll<HTMLElement>('#app > .screen').forEach((s) => (s.hidden = s.id !== id));
  document.querySelectorAll<HTMLElement>('.drawer-app').forEach((a) => {
    if (a.dataset.app === id) a.setAttribute('aria-current', 'page');
    else a.removeAttribute('aria-current');
  });
  const path = toolPath(id);
  if (root || segment in APP_ALIASES) history.replaceState(null, '', path);
  document.title = appInfo(id).name() + ' – OFF42';
  const product = products[id].toLowerCase();
  for (const [rel, href] of [['manifest', path + 'manifest.webmanifest'], ['apple-touch-icon', `/app/app-icons/${product}-192.png`]]) {
    const link = document.querySelector<HTMLLinkElement>(`link[rel="${rel}"]`) ?? el('link', { rel });
    link.href = href;
    if (!link.isConnected) document.head.append(link);
  }
  document.querySelector('meta[name="description"]')?.setAttribute('content', t('landing.' + id));
  document.querySelector('link[rel="canonical"]')?.setAttribute('href', location.origin + path);
  document.querySelectorAll<HTMLLinkElement>('link[hreflang]').forEach(link => {
    link.href = toolPath(id, link.hreflang === 'x-default' ? 'en' : link.hreflang);
  });
  if (!initialised.has(id) && toolSetup[id]) {
    initialised.add(id);
    toolSetup[id]!();
  }
}

export function toolPath(id: AppId, lang = language) { return '/app/' + lang + '/' + id + '/'; }

export function navigate(id: AppId) {
  const path = toolPath(id);
  if (crossesPolicy(id)) {
    location.assign(path);
    return;
  }
  if (location.pathname === path && current === id) return closeMenus(0);
  if (location.pathname !== path) history.pushState(null, '', path);
  route();
}

const drawerTriggers = new Set<HTMLElement>();
function syncDrawerExpanded(open: boolean) {
  const value = String(open);
  drawerTriggers.forEach((node) => {
    if (!node.isConnected) drawerTriggers.delete(node);
    else node.setAttribute('aria-expanded', value);
  });
}
export function bindDrawerTrigger(button: HTMLElement) {
  button.setAttribute('aria-haspopup', 'dialog');
  button.setAttribute('aria-controls', 'drawer');
  button.setAttribute('aria-expanded', String($<HTMLDialogElement>('drawer').open));
  button.addEventListener('click', openDrawer);
  drawerTriggers.add(button);
}

let updateDrawerActions: (() => void) | undefined;

export function setupDrawer() {
  const drawer = $<HTMLDialogElement>('drawer');
  const appsNav = $('drawer-apps');
  const homeBtn = el('button', { type: 'button', className: 'drawer-link drawer-home', hidden: true },
    icon('back'), el('span', { textContent: t('home.view') }));
  const homeSep = el('div', { className: 'drawer-sep', hidden: true });
  homeBtn.addEventListener('click', () => {
    const active = fileApps.find((a) => a.id === current);
    drawer.close();
    if (active?.editor) void closeEditor(active);
  });
  const openBtn = el('button', { type: 'button', className: 'drawer-link drawer-open' },
    icon('folder'), el('span', { textContent: t('home.openFile') }));
  openBtn.addEventListener('click', () => {
    const active = fileApps.find((a) => a.id === current);
    drawer.close();
    void pickAnyFile(active);
  });
  appsNav.before(homeBtn, homeSep);
  appsNav.after(openBtn);
  updateDrawerActions = () => {
    const hasOpenEditor = !!fileApps.find((a) => a.id === current)?.editor;
    homeBtn.hidden = !hasOpenEditor;
    homeSep.hidden = !hasOpenEditor;
  };
  appsNav.replaceChildren(...APPS.map((app) => {
    const link = el('a', { className: 'drawer-app', href: toolPath(app.id), dataset: { app: app.id } }, appLogo(app.logo, 22),
      el('span', { textContent: app.name() }));
    link.addEventListener('click', (event) => {
      if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey || event.button !== 0) return;
      if (matchMedia('(display-mode: standalone)').matches && current !== app.id) return;
      event.preventDefault();
      const fromOpenDrawer = drawer.open;
      drawer.close();
      const targetApp = fileApps.find((a) => a.id === app.id);
      if (fromOpenDrawer && current === app.id && targetApp?.editor) {
        void closeEditor(targetApp);
        return;
      }
      navigate(app.id);
    });
    return link;
  }));
  const site = `/${language}/`;
  $<HTMLAnchorElement>('drawer-download').href = `${site}download/`;
  $<HTMLAnchorElement>('drawer-about').href = `${site}about/`;
  $<HTMLAnchorElement>('drawer-privacy').href = `${site}privacy/`;
  $<HTMLAnchorElement>('about-site').href = site;
  $<HTMLAnchorElement>('about-privacy-link').href = `${site}privacy/`;
  $<HTMLAnchorElement>('about-download').href = `${site}download/`;
  setupDialog(drawer);
  drawer.addEventListener('close', () => syncDrawerExpanded(false));
  // Keep Tab inside the drawer while it is open.
  drawer.addEventListener('keydown', (e) => {
    if (e.key !== 'Tab') return;
    const focusable = [...drawer.querySelectorAll<HTMLElement>('a[href], button')].filter((n) => n.offsetParent);
    const first = focusable[0];
    const last = focusable.at(-1)!;
    if (e.shiftKey && document.activeElement === first) {
      last.focus();
      e.preventDefault();
    } else if (!e.shiftKey && document.activeElement === last) {
      first.focus();
      e.preventDefault();
    }
  });
}

export function openDrawer() {
  closeMenus(0);
  updateDrawerActions?.();
  const drawer = $<HTMLDialogElement>('drawer');
  if (!drawer.open) drawer.showModal();
  syncDrawerExpanded(true);
  (drawer.querySelector<HTMLElement>('.drawer-app[aria-current]') ?? drawer.querySelector<HTMLElement>('.drawer-app'))?.focus();
}

export function languageItems(): MenuItem[] {
  return LANGUAGES.map(([code, name]) => ({ label: name, lang: code, checked: code === language, radio: true,
    run: () => switchLanguage(code) }));
}

/** The top bar of a home screen: ☰ (the drawer, to switch apps), the wordmark and Help. The app's name, its actions
 * and the language picker live in the start screen's left column. */
export function topBar(): HTMLElement {
  const menuButton = el('button', { type: 'button', className: 'icon-button menu-button', title: t('bar.menu'),
    aria: { label: t('bar.menu') } }, icon('menu'));
  menuButton.addEventListener('click', openDrawer);
  const helpButton = el('button', { type: 'button', className: 'icon-button help-button', title: t('bar.help'),
    aria: { label: t('bar.help') } }, icon('help'));
  helpButton.addEventListener('click', showAbout);
  const wordmark = el('a', { className: 'wordmark small', href: `/${language}/`, dir: 'ltr', aria: { label: 'OFF42' } });
  wordmark.innerHTML = 'off<span class="wm-n">42<svg class="wm-star" viewBox="0 0 24 24" aria-hidden="true"><path d="M12 2v20M2 12h20M4.9 4.9l14.2 14.2M19.1 4.9 4.9 19.1"/></svg></span>';
  return el('header', { className: 'topbar' }, menuButton, wordmark, el('span', { className: 'topbar-space' }),
    el('div', { className: 'topbar-end' }, helpButton));
}

// MARK: - Recent files
//
// Names, sizes, times and pins are stored in this browser's localStorage. Where the browser can (Chromium), the file's
// handle is kept in IndexedDB, so the file reopens from disk after the browser asks for permission; elsewhere a copy of
// the file is kept in the origin-private file system. Files opened in this tab also stay in memory and reopen at once.

export type Recent = { app: AppId; name: string; size: number; at: number; id?: string; pinned?: boolean; stored?: 'handle' | 'copy' };
export const RECENT_KEY = 'off42.recent';
export const sessionFiles = new Map<string, Uint8Array>();
export const recentKey = (r: { app: string; name: string; size: number }) => `${r.app}\u0000${r.name}\u0000${r.size}`;

export function loadRecent(): Recent[] {
  try {
    const list = JSON.parse(localStorage.getItem(RECENT_KEY) ?? '[]');
    return Array.isArray(list) ? list.filter((r) => r && typeof r.name === 'string' && typeof r.app === 'string'
      && Number.isFinite(r.size) && Number.isFinite(r.at)) : [];
  } catch {
    return [];
  }
}

export function saveRecent(list: Recent[]) {
  try {
    localStorage.setItem(RECENT_KEY, JSON.stringify(list.slice(0, 40)));
  } catch {
    // Storage may be unavailable (private mode, blocked site data): the list then lasts for this tab only.
  }
}

export let memoryRecent: Recent[] | null = null;
export const recentList = () => memoryRecent ?? loadRecent();
const listeners = new Set<() => void>();
const recentChanged = () => listeners.forEach((f) => f());

function updateRecent(change: (list: Recent[]) => Recent[]) {
  const list = change(recentList());
  saveRecent(list);
  if (loadRecent().length === 0 && list.length) memoryRecent = list;
  else if (memoryRecent) memoryRecent = list;
  recentChanged();
}

/** Adds a file to the top of the recent list, keeping its handle (Chromium) or a private copy (other browsers). */
export function remember(app: AppId, file: OpenFile) {
  const previous = recentList().find((r) => (file.recentId && r.id === file.recentId) || recentKey(r) === recentKey({ app, name: file.name, size: file.bytes.length }));
  const id = previous?.id ?? file.recentId ?? crypto.randomUUID();
  file.recentId = id;
  const entry: Recent = { app, name: file.name, size: file.bytes.length, at: Date.now(), id, pinned: previous?.pinned,
    stored: file.handle ? 'handle' : previous?.stored === 'copy' ? 'copy' : undefined };
  // A file saved again under the same name without a handle (a download, a private copy) replaces its older entry:
  // there is no folder to tell the two apart.
  const replaced = (r: Recent) => !file.handle && r.stored !== 'handle' && r.app === app && r.name === file.name;
  for (const r of recentList()) if (r.id && r.id !== id && replaced(r)) void forgetStored(r.id);
  updateRecent((list) => [entry, ...list.filter((r) => r !== previous && r.id !== id && recentKey(r) !== recentKey(entry) && !replaced(r))]);
  sessionFiles.delete(recentKey(entry));
  sessionFiles.set(recentKey(entry), file.bytes);
  while (sessionFiles.size > 12) sessionFiles.delete(sessionFiles.keys().next().value!);
  const mark = (stored: Recent['stored']) => updateRecent((list) => list.map((r) => (r.id === id ? { ...r, stored } : r)));
  if (file.handle) void saveHandle(id, file.handle);
  else void keepCopy(id, file.bytes).then((kept) => kept && mark('copy'));
  const type = MIME[extension(file.name)];
  if (app === 'images' && type) void thumbnail(file.bytes, type).then((url) => { if (url) void saveThumb(id, url).then(recentChanged); });
}

export function forget(entry: Recent) {
  updateRecent((list) => list.filter((r) => !(recentKey(r) === recentKey(entry) || (entry.id && r.id === entry.id))));
  sessionFiles.delete(recentKey(entry));
  if (entry.id) void forgetStored(entry.id);
}

export function setPinned(entry: Recent, pinned: boolean) {
  updateRecent((list) => list.map((r) => (r === entry || (entry.id && r.id === entry.id) || recentKey(r) === recentKey(entry) ? { ...r, pinned } : r)));
}

/** The bytes of a recent file without asking the person again, when this browser has them: memory, handle or copy. */
async function recentBytes(entry: Recent): Promise<OpenFile | null> {
  const handle = entry.id && entry.stored === 'handle' ? await loadHandle(entry.id) : undefined;
  const memory = sessionFiles.get(recentKey(entry));
  if (memory) return { name: entry.name, bytes: memory, handle, recentId: entry.id };
  if (handle && (await permitted(handle, 'read'))) {
    try {
      const file = await handle.getFile();
      return { name: file.name, bytes: new Uint8Array(await file.arrayBuffer()), handle, recentId: entry.id };
    } catch {
      return null; // Moved or deleted since.
    }
  }
  if (entry.id && entry.stored === 'copy') {
    const bytes = await readCopy(entry.id);
    if (bytes) return { name: entry.name, bytes, recentId: entry.id };
  }
  return null;
}

/** Opens a recent file: from this browser when it can, otherwise the Open dialog asks for it again. */
export async function reopen(app: FileApp, entry: Recent) {
  const file = await recentBytes(entry);
  if (file) return openFile(file, app);
  // The browser gives a page no access to a file it has not been handed again.
  notify(t('home.reopen', { name: entry.name }));
  return pickFile(app);
}

export function whenText(at: number): string {
  const date = new Date(at);
  const now = new Date();
  const midnight = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const days = Math.round((midnight(now) - midnight(date)) / 86_400_000);
  if (days === 0 || days === 1) {
    const day = new Intl.RelativeTimeFormat(language, { numeric: 'auto' }).format(-days, 'day');
    const time = new Intl.DateTimeFormat(language, { hour: 'numeric', minute: '2-digit' }).format(date);
    return t('home.when', { day: day.charAt(0).toLocaleUpperCase(language) + day.slice(1), time });
  }
  return new Intl.DateTimeFormat(language, { day: 'numeric', month: 'short',
    year: date.getFullYear() === now.getFullYear() ? undefined : 'numeric' }).format(date);
}

// MARK: - Installing an app (Chromium: the address bar's Install button, the start window and File ▸ Install)

type InstallPrompt = Event & { prompt: () => Promise<void>; userChoice: Promise<{ outcome: string }> };
let installPrompt: InstallPrompt | null = null;
const installListeners = new Set<() => void>();
window.addEventListener('beforeinstallprompt', (e) => {
  e.preventDefault();
  installPrompt = e as InstallPrompt;
  installListeners.forEach((f) => f());
});
window.addEventListener('appinstalled', () => {
  installPrompt = null;
  installListeners.forEach((f) => f());
});
export const canInstall = () => !!installPrompt && !matchMedia('(display-mode: standalone)').matches;
export async function install() {
  const prompt = installPrompt;
  if (!prompt) return;
  await prompt.prompt();
  await prompt.userChoice.catch(() => null);
  installPrompt = null;
  installListeners.forEach((f) => f());
}

// MARK: - File apps: start window and editor

/**
 * A file to show; `blank` is a new file (File ▸ New, the start window's New), `theme` the slide theme it starts in,
 * `handle` the file on disk it was opened from or saved to (Chromium), `recentId` its entry in the recent list.
 */
export type OpenFile = { name: string; bytes: Uint8Array; blank?: boolean; theme?: string; handle?: FileSystemFileHandle; recentId?: string };
export type Context = {
  file: OpenFile; kind: string;
  assistantActions: () => EditorAction[];
  /** The file name without extension as currently shown in the title (Rename changes it). */
  stem: () => string;
  /**
   * Saves `data` in format `ext`: into the open file when it is that format and the browser can write files, else to a
   * place the person chooses (Chromium) or as a download. Resolves false when the person cancelled.
   */
  save: (data: Uint8Array | string, ext: string) => Promise<boolean>;
  print: () => void;
  /** Editors that edit report their state: shown as "Edited"/"Saved" in the title and status bar; menus are rebuilt. */
  changed: () => void;
  showSidebar: (shown: boolean) => void;
  /** Shows the inspector (docked, or floating on narrow windows), closing the assistant that shares its place. */
  showInspector?: () => void;
};

export type Editor = {
  body: HTMLElement;
  assistant?: HTMLElement;
  assistantActions?: () => EditorAction[];
  assistantState?: () => unknown;
  toolbar: (HTMLElement | 'sep')[];
  /** Download as ▸ entries (editors without `saveAs`). */
  exports: { label: string; ext: string; run: () => Promise<void> }[];
  /** File ▸ Save As… in place of Download as ▸ (DOC42): saving in another format converts the open file. */
  saveAs?: SaveAs;
  /** ⌘/Ctrl shortcuts of the editor beyond the shell's own (DOC42: ⌘1 Pages, ⌘2 Text); true when handled. */
  shortcut?: (e: KeyboardEvent) => boolean;
  extraExports?: { label: string; run: () => Promise<void> }[];
  fileItems?: MenuItem[];
  menus?: MenuSpec[];
  actions?: HTMLElement[];
  /** Toolbar row buttons before Insert ▾ (PPT42: Slide ▾). */
  startActions?: HTMLElement[];
  /** The editor's primary action at the right of the toolbar row, before search and Share (PPT42: ▶ Play ▾). */
  endActions?: HTMLElement[];
  badge?: { text: string; title: string };
  printable?: (current: () => boolean) => Node | Promise<Node | undefined>;
  keydown?: (e: KeyboardEvent) => void;
  dispose?: () => void;
  /** Download in the file's own format (the edited content); without it Download returns the file as opened. */
  download?: () => Promise<unknown>;
  /** Changes since the file was opened, created or last downloaded. */
  dirty?: () => boolean;
  pendingEdits?: () => boolean;
  settle?: () => Promise<void>;
  /** Whether anything was edited in this editor (shows the Edited/Saved state). */
  edited?: () => boolean;
  undo?: () => unknown;
  redo?: () => unknown;
  /** Left panel: page or slide thumbnails, outline (kit `thumbRail`). The shell adds its show/hide toggle. */
  sidebar?: HTMLElement;
  /** Right panel: the inspector for the selection (kit `section`/`row`). The shell adds its show/hide toggle. */
  inspector?: HTMLElement;
};
/**
 * A format Save As offers; `loss` is the line shown before saving when the file has formatting the format drops.
 * A `copy` format (PDF) cannot be edited: it is downloaded alongside and the editor stays on the open file, unsaved
 * changes included; its line names that file.
 */
export type SaveFormat = { ext: string; label: string; loss?: string; copy?: boolean };
export type SaveAs = {
  /** The formats the editor writes; `current` (the open file's format) is the default choice. */
  formats: SaveFormat[];
  current: string;
  /** The file's content in another format (not downloaded yet), or null when the person cancelled a question. */
  write: (ext: string) => Promise<Uint8Array | null>;
  /** Set when the open file's own format cannot be written (Word 97 .doc): Download opens Save As in `current`
   *  instead, and the dialog shows this line. */
  note?: string;
};


export type FileApp = {
  id: AppId; logo: string; extensions: string[]; formats: string;
  view: (ctx: Context) => Promise<Editor>;
  section: HTMLElement; home: HTMLElement; editorHost: HTMLElement; input: HTMLInputElement; search: HTMLInputElement;
  renderRecent: () => void;
  /** Shows the start window again (its recent list refreshed). */
  showHome: () => void;
  /**
   * The templates window's content: the blank card, then the app's templates (PPT42 themes; LBL42 fills it with its
   * chooser). Apps whose templates window has more than the blank card offer From Template….
   */
  newPane?: HTMLElement;
  /** Opens the templates window (From Template…, ⇧ Ctrl/⌘+Alt+N). */
  showTemplates?: () => void;
  editor?: { editor: Editor | null; ctx: Context; download: () => unknown; saveAs: () => unknown; loadWhenReady?: () => Promise<void> };
  /** `menu` names File ▸ New and the start window's New button; `bytes` makes the new file (PDF). */
  blank?: { menu: () => string; untitled: () => string; ext: string; bytes?: () => Uint8Array };
  /** Files the app opens by their whole name rather than an extension (DOC42: `Makefile`, `.gitignore`…). */
  accepts?: (name: string) => boolean;
};

export const fileApps: FileApp[] = [];
export const fileAppFor = (name: string) => fileApps.find((a) => a.extensions.includes(extension(name)))
  ?? fileApps.find((a) => a.accepts?.(name));

export async function openFile(file: OpenFile, app = fileAppFor(file.name)) {
  if (!app) {
    notify(t('files.unsupported', { extension: extension(file.name) }), 'warn');
    return;
  }
  navigate(app.id);
  if (!(await mayDiscard(app))) return;
  remember(app.id, file);
  app.renderRecent();
  await openEditor(app, file);
}

/** A new file, empty or in a slide theme (not in the recent list until it is saved). */
export async function createBlank(app: FileApp, options: { theme?: string } = {}) {
  if (!app.blank) return;
  navigate(app.id);
  if (!(await mayDiscard(app))) return;
  await openEditor(app, { name: `${app.blank.untitled()}.${app.blank.ext}`, bytes: app.blank.bytes?.() ?? new Uint8Array(), blank: true,
    ...options });
}

/** Before an editor with unsaved changes is replaced or closed: asks whether to discard them. */
export async function mayDiscard(app: FileApp): Promise<boolean> {
  const open = app.editor;
  await open?.editor?.settle?.();
  if (app.editor !== open) return false;
  if (!open?.editor?.dirty?.()) return true;
  return await ask(t('edit.discard', { name: open.ctx.stem() + (open.ctx.kind ? `.${open.ctx.kind}` : '') }), t('edit.discardButton')) && app.editor === open;
}

export async function openPicked(input: HTMLInputElement, app: FileApp) {
  const picked = input.files?.[0];
  if (!picked) return;
  const file = { name: picked.name, bytes: new Uint8Array(await picked.arrayBuffer()) };
  input.value = '';
  await openFile(file, fileAppFor(file.name) ?? app);
}

let universalInput: HTMLInputElement | null = null;
let universalFallback: FileApp | undefined;

/** Open… across all OFF42 formats, routing the chosen file to its matching app. */
export async function pickAnyFile(fallbackApp?: FileApp) {
  if (!canSaveInPlace()) {
    if (!universalInput) {
      universalInput = el('input', { type: 'file', className: 'visually-hidden', tabIndex: -1 });
      universalInput.addEventListener('change', () => {
        if (universalInput) void openPicked(universalInput, universalFallback ?? fileApps[0]);
      });
      document.body.append(universalInput);
    }
    universalFallback = fallbackApp;
    universalInput.click();
    return;
  }
  const picked = await pickWithHandles(null);
  const file = picked?.[0];
  if (file) await openFile(file, fileAppFor(file.name) ?? fallbackApp);
}

/** Menu items for creating a new file in any creatable OFF42 app (plus From Template… for the active app). */
function newSuiteItems(currentApp?: FileApp): MenuItem[] {
  const items: MenuItem[] = fileApps.filter((target) => target.blank).map((target) => ({
    label: target.id === 'pdf' ? 'PDF' : target.blank!.menu(),
    logo: target.logo,
    gesture: true,
    shortcut: target === currentApp ? newShortcut() : undefined,
    run: () => createBlank(target),
  }));
  if (currentApp?.showTemplates && currentApp.newPane && (currentApp.id === 'lbl42' || currentApp.newPane.querySelectorAll('.new-card').length > 1)) {
    items.push(SEP, { label: t('home.fromTemplate'), icon: 'pages', shortcut: templateShortcut(), run: () => currentApp.showTemplates!() });
  }
  return items;
}

/** Open…: the File System Access dialog where the browser has it (the file can then be saved in place), else the file input. */
export async function pickFile(app: FileApp) {
  if (!canSaveInPlace()) return app.input.click();
  const picked = await pickWithHandles(app.accepts ? null : app.extensions);
  const file = picked?.[0];
  if (file) await openFile(file, fileAppFor(file.name) ?? app);
}

/** A start-window action in the left column, with its keyboard shortcut as a hint. */
function homeAction(label: string, iconName: string, className: string, run: () => unknown, keys?: string, aria?: string): HTMLButtonElement {
  const b = button(label, run, { icon: iconName, className });
  if (keys) b.title = `${label} (${keys})`;
  if (aria) b.setAttribute('aria-keyshortcuts', aria);
  return b;
}

export const newShortcut = () => (MAC ? '⌥⌘N' : 'Ctrl+Alt+N');
export const templateShortcut = () => (MAC ? '⇧⌥⌘N' : 'Ctrl+Shift+Alt+N');

/**
 * The start window, the same in all seven apps (DESIGN.md, "Start window"). Left: the app's icon, code and caption
 * ("DOC42 · Documents"), New (creates at once), From Template… (apps with templates), Open File…, and at the bottom the
 * privacy line, Install and the settings. Right: one flat Recent list with a search field, pinned files first, each a
 * card with a picture, name, date and where the browser keeps it. No tabs and no headings beyond "Recent".
 */
export function buildFileApp(app: FileApp) {
  const info = appInfo(app.id);
  app.input = el('input', { type: 'file', id: `file-input-${app.id}`, className: 'visually-hidden', tabIndex: -1,
    // Apps that also open files by name (DOC42: Makefile, .gitignore) cannot filter the picker by extension.
    accept: app.accepts ? '' : app.extensions.map((e) => `.${e}`).join(',') });
  app.input.addEventListener('change', () => openPicked(app.input, app));
  const pick = () => pickFile(app);
  const blank = app.blank;
  const code = products[app.id];

  // MARK: Templates window (built empty; the blank card comes first, apps add their templates)
  if (blank) {
    const blankCard = el('button', { type: 'button', className: 'new-card blank-tile', aria: { label: blank.menu() } },
      el('span', { className: 'new-card-art' }, el('span', { className: 'blank-sheet' }, icon('plus', 'icon blank-plus'))),
      el('span', { className: 'new-card-label', textContent: blank.menu() }),
      el('span', { className: 'new-card-text', textContent: t('home.startEmpty') }));
    blankCard.addEventListener('click', () => busy(blankCard, async () => { closeTemplates(); await createBlank(app); }));
    app.newPane = el('section', { id: `${app.id}-pane-new`, className: 'home-pane new-pane', dataset: { pane: 'new' } },
      el('div', { className: 'new-cards' }, blankCard));
  }
  let templates: HTMLDialogElement | null = null;
  const closeTemplates = () => templates?.close();
  app.showTemplates = () => {
    if (!app.newPane) return;
    if (templates?.open) return;
    navigate(app.id);
    const title = t('home.templates');
    const close = el('button', { type: 'button', className: 'icon-button', title: t('common.cancel'), aria: { label: t('common.cancel') } }, icon('close'));
    templates = el('dialog', { className: 'templates-window', aria: { label: title } },
      el('header', { className: 'templates-head' }, el('h2', { textContent: title }), close), app.newPane);
    app.newPane.hidden = false;
    close.addEventListener('click', closeTemplates);
    templates.addEventListener('close', () => {
      app.newPane?.remove();
      templates?.remove();
      templates = null;
    }, { once: true });
    app.section.append(templates); // inside the app's screen, so its styles and the app's handlers still apply
    showSheet(templates);
    templates.classList.add('wide');
    placeAttached(templates, null);
  };

  // MARK: Left column
  const hasTemplates = () => !!app.newPane && app.newPane.querySelectorAll('.new-card, .lbl-card, .lbl-choose').length > 1
    || app.id === 'lbl42' || app.id === 'presentations'; // their templates are drawn by the core after start
  const newAction = blank ? homeAction(blank.menu(), 'plus', 'pill-button home-new', () => createBlank(app), newShortcut(),
    MAC ? 'Meta+Alt+N' : 'Control+Alt+N') : null;
  const templateAction = blank ? homeAction(t('home.fromTemplate'), 'pages', 'outline-button home-template', () => app.showTemplates?.()) : null;
  const openAction = homeAction(t('home.openFile'), 'folder', `${blank && app.id !== 'pdf' ? 'outline-button' : 'pill-button'} home-open`, pick,
    shortcut('O'), MAC ? 'Meta+O' : 'Control+O');
  // PDF42 opens PDFs first (its New makes a blank one-page document); IMG42 creates nothing in the browser.
  const actions = app.id === 'pdf' ? [openAction, newAction] : [newAction, templateAction, openAction];
  if (app.id === 'pdf' && newAction) newAction.className = 'outline-button home-new';
  const installButton = homeAction(t('home.install', { app: code }), 'download', 'outline-button home-install', install);
  const syncInstall = () => { installButton.hidden = !canInstall(); };
  installListeners.add(syncInstall);
  syncInstall();
  const appsButton = el('button', { type: 'button', className: 'icon-button menu-button', title: t('home.apps'), aria: { label: t('home.apps') } }, icon('grid'));
  bindDrawerTrigger(appsButton);
  const titleSwitchButton = el('button', { type: 'button', className: 'icon-button app-switch-button', title: t('home.apps'),
    aria: { label: t('home.apps') } }, icon('grid'));
  bindDrawerTrigger(titleSwitchButton);
  const homeLogo = appLogo(info.logo, 44);
  homeLogo.classList.add('clickable-logo');
  homeLogo.addEventListener('click', openDrawer);
  const settingsButton = el('button', { type: 'button', className: 'icon-button settings-button', title: t('settings.title'), aria: { label: t('settings.title') } }, icon('settings'));
  settingsButton.addEventListener('click', () => showSettings(settingsButton));
  const side = el('aside', { className: 'home-side' },
    el('div', { className: 'app-title' }, homeLogo,
      el('div', { className: 'app-title-text' }, el('span', { className: 'app-code', textContent: code, dir: 'ltr' }),
        el('h1', { textContent: info.name() })), titleSwitchButton),
    el('div', { className: 'home-actions' }, ...actions),
    el('div', { className: 'home-side-end' },
      el('p', { className: 'home-privacy', textContent: t('home.privacyShort') }),
      installButton,
      el('div', { className: 'home-side-tools' }, appsButton, settingsButton,
        el('span', { className: 'home-formats', textContent: app.formats, dir: 'ltr', title: app.formats }))));

  // MARK: Right side: one flat Recent list
  app.search = el('input', { type: 'search', placeholder: t('home.search'), aria: { label: t('home.search') } });
  const search = el('label', { className: 'search-field home-search' }, icon('search'), app.search);
  const heading = el('h2', { className: 'home-heading', id: `${app.id}-recent-heading`, textContent: t('home.recent') });
  const list = el('ul', { className: 'recent-list recent-grid', aria: { labelledby: heading.id } });
  const empty = el('p', { className: 'recent-empty' });
  const emptyOpen = button(t('home.openFile'), pick, { icon: 'folder', className: 'outline-button' });
  const emptyBox = el('div', { className: 'recent-empty-box' }, icon('history', 'icon big'), empty, emptyOpen);

  let generation = 0;
  app.renderRecent = () => {
    const query = app.search.value.trim().toLocaleLowerCase();
    const mine = recentList().filter((r) => r.app === app.id);
    // Pinned files first, then the rest by the time they were opened.
    const ordered = [...mine.filter((r) => r.pinned), ...mine.filter((r) => !r.pinned)];
    app.home.classList.toggle('no-recent-files', mine.length === 0);
    const shown = query ? ordered.filter((r) => r.name.toLocaleLowerCase().includes(query)) : ordered;
    const run = ++generation;
    list.replaceChildren(...shown.map((entry) => recentCard(app, entry, () => run === generation)));
    empty.textContent = mine.length === 0 ? t('home.noRecent') : shown.length === 0 ? t('home.noMatch', { query: app.search.value.trim() }) : '';
    emptyBox.hidden = shown.length > 0;
    emptyOpen.hidden = mine.length > 0;
    templateAction && (templateAction.hidden = !hasTemplates());
  };
  app.showHome = () => app.renderRecent();
  // Apps add their templates once the core has drawn them (PPT42's themes, LBL42's catalogue).
  if (app.newPane && templateAction) {
    new MutationObserver(() => { templateAction.hidden = !hasTemplates(); })
      .observe(app.newPane, { childList: true, subtree: true });
  }
  app.search.addEventListener('input', app.renderRecent);
  listeners.add(() => { if (!app.home.hidden) app.renderRecent(); });

  app.home = el('div', { className: 'home' },
    el('div', { className: 'home-body' }, side,
      el('main', { className: 'home-main' },
        el('div', { className: 'home-main-head' }, heading, search),
        list, emptyBox)));
  app.editorHost = el('div', { className: 'editor', hidden: true });
  app.section = el('section', { id: app.id, className: `screen file-screen app-${info.logo}`, hidden: true },
    app.home, app.editorHost, app.input);
  $('app').append(app.section);
  app.showHome();
}

/** The picture of a recent file: an image's thumbnail, else a page, sheet or slide drawn in outline. */
function recentArt(app: FileApp, entry: Recent, current: () => boolean): HTMLElement {
  const art = el('span', { className: `recent-art art-${app.id}` });
  const sketch = el('span', { className: 'recent-sketch' }, ...Array.from({ length: app.id === 'spreadsheets' ? 0 : 7 }, (_, i) =>
    el('i', { className: i === 0 ? 'line head' : 'line' })));
  art.append(sketch);
  if (app.id === 'images') {
    const bytes = sessionFiles.get(recentKey(entry));
    const show = (src: string) => current() && art.replaceChildren(el('img', { src, alt: '', decoding: 'async' }));
    if (entry.id) void loadThumb(entry.id).then((url) => url && show(url));
    else if (bytes) void thumbnail(bytes, MIME[extension(entry.name)] ?? '').then((url) => url && show(url));
  }
  return art;
}

/** Where this browser keeps a recent file: on disk (handle), a private copy, this tab's memory, or nowhere. */
function recentWhere(entry: Recent): { text: string; again: boolean } {
  if (entry.stored === 'handle') return { text: t('recent.onComputer'), again: false };
  if (entry.stored === 'copy') return { text: t('recent.inBrowser'), again: false };
  if (sessionFiles.has(recentKey(entry))) return { text: t('recent.inBrowser'), again: false };
  return { text: t('recent.chooseAgain'), again: true };
}

/** A card of the recent list: picture, name, date · location (pinned files show a red pushpin by the date). */
export function recentCard(app: FileApp, entry: Recent, current: () => boolean): HTMLElement {
  const where = recentWhere(entry);
  const meta = el('span', { className: `recent-meta${where.again ? ' again' : ''}` },
    entry.pinned ? el('span', { className: 'recent-pin', title: t('recent.pinned'), aria: { label: t('recent.pinned') } }, icon('pin')) : null,
    el('span', { textContent: `${whenText(entry.at)} · ${where.text}` }));
  const open = el('button', { type: 'button', className: 'recent-open',
    title: where.again ? t('home.reopen', { name: entry.name }) : entry.name },
  el('span', { className: 'recent-thumb' }, recentArt(app, entry, current)),
  el('span', { className: 'recent-name' }, el('span', { className: 'name', textContent: entry.name, dir: 'auto' }), meta));
  open.addEventListener('click', () => busy(open, () => reopen(app, entry)));
  const more = el('button', { type: 'button', className: 'icon-button recent-more', title: t('recent.actions', { name: entry.name }),
    aria: { label: t('recent.actions', { name: entry.name }) } }, icon('more'));
  const items = (): MenuItem[] => [
    { label: t('menu.open'), icon: 'folder', run: () => reopen(app, entry) },
    { label: entry.pinned ? t('recent.unpin') : t('recent.pin'), icon: 'pin', run: () => setPinned(entry, !entry.pinned) },
    SEP,
    { label: t('recent.remove'), icon: 'close', run: () => forget(entry) },
  ];
  dropdown(more, items, { alignEnd: true });
  const row = el('li', { className: `recent-row${entry.pinned ? ' pinned' : ''}` }, open, more);
  row.addEventListener('contextmenu', (e) => {
    e.preventDefault();
    showMenu(items(), more, 0, { focus: 'first', alignEnd: true });
  });
  return row;
}

export async function closeEditor(app: FileApp) {
  if (!(await mayDiscard(app))) return;
  app.editor?.editor?.dispose?.();
  app.editor = undefined;
  closeMenus(0);
  app.editorHost.replaceChildren();
  app.editorHost.hidden = true;
  app.home.hidden = false;
  document.title = `${products[app.id]} · ${appInfo(app.id).name()}`;
  app.showHome();
}

/** Both the menu and the chat resolve callbacks from the currently open editor. */
export function menuActions(specs: MenuSpec[]): EditorAction[] {
  const result: EditorAction[] = [];
  function visit(items: MenuItem[], path: string[]) {
    for (const item of items) {
      if (!('label' in item) || item.disabled) continue;
      const parts = [...path, item.hint ? item.label + ' (' + item.hint + ')' : item.label];
      if (item.submenu) visit(item.submenu(), parts);
      else if (item.run) {
        const label = parts.join(' › ');
        result.push({id: item.actionId ?? label, label, gesture:item.gesture, run:item.run});
      }
    }
  }
  for (const menu of specs) visit(menu.items(), [menu.label]);
  return result;
}

/** Where a save goes when Save As, Share or the assistant chose it rather than the open file. */
type SaveTarget = { stem: string; handle?: FileSystemFileHandle | null; share?: boolean };

/** A toolbar button of the shell (icon, optional text and chevron), with its name as tooltip. */
function barButton(iconName: string, label: string, className: string, text?: string, chevron = false): HTMLButtonElement {
  const b = el('button', { type: 'button', className: `tool bar-tool ${className}${text ? ' with-text' : ''}`, title: label, aria: { label } }, icon(iconName));
  if (text) b.append(el('span', { textContent: text }));
  if (chevron) b.append(icon('down', 'icon small'));
  return b;
}

const narrowLayout = matchMedia('(max-width: 900px)');
const phoneLayout = matchMedia('(max-width: 600px)');

/**
 * The editor frame (DESIGN.md, "Editor frame", web): ONE toolbar row — sidebar, the file name with its state under
 * it, the menus, Undo/Redo and Insert ▾, then search, Share, the assistant and the inspector at the end; under it the
 * editor's tool strip (36 px, extra tools fold into More ▾ when the window is narrow); the workspace with the
 * sidebar, the page and the inspector (272 px, tabs); the status bar (28 px): position and counters, the file's state
 * (dot · state · name, where), the view switch and the zoom. At 900 px and below the menus move into the ☰ button and
 * the panels float over the page; at 600 px and below the phone layout applies.
 */
export async function openEditor(app: FileApp, file: OpenFile) {
  document.querySelector<HTMLDialogElement>('dialog.templates-window[open]')?.close();
  app.editor?.editor?.dispose?.();
  const code = products[app.id];
  const kind = extension(file.name);
  const formatName = kind ? `.${kind}` : file.name;
  /** The file on disk this editor writes to (Chromium), and how the last save went. */
  let handle = file.handle;
  let lastSave: 'file' | 'download' | null = null;
  let target: SaveTarget | null = null;

  const nameInput = el('input', { className: 'file-name', value: stem(file.name), spellcheck: false, aria: { label: t('editor.fileName') } });
  let previousName = nameInput.value;
  nameInput.addEventListener('focus', () => { previousName = nameInput.value; });
  nameInput.addEventListener('input', () => updateState());
  nameInput.addEventListener('blur', () => {
    nameInput.value = nameInput.value.trim() || previousName;
    updateState();
  });
  nameInput.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' || e.key === 'Escape') {
      if (e.isComposing) return;
      if (e.key === 'Escape') nameInput.value = previousName;
      nameInput.blur();
    }
  });
  const saveState = el('span', { className: 'save-state', role: 'status' });
  const titleBlock = el('div', { className: 'title-block' }, nameInput, saveState);

  const ctx: Context = {
    file, kind,
    assistantActions: () => {
      if (app.editor !== state) return [];
      return [
        {id:'rename_file', label:t('menu.rename'), value:'New base name, without the extension', run:name => {
          if (!name?.trim() || name.length>255 || /[\x00-\x1f/\\]/.test(name)) throw new Error('Invalid file name.');
          nameInput.value=name.trim();
          nameInput.dispatchEvent(new Event('input'));
        }},
        ...(state.editor?.assistantActions?.() ?? []), ...menuActions(specs()),
        // The formats of File ▸ Save As… (a copy in another format), as direct commands for the assistant.
        ...(state.editor?.exports ?? []).map((x): EditorAction => ({ id: 'export_' + x.ext,
          label: `${t('menu.saveAs')} › ${x.label} (.${x.ext})`, run: () => x.run() })),
        ...(state.editor?.extraExports ?? []).map((x): EditorAction => ({ id: x.label, label: `${t('menu.saveAs')} › ${x.label}`, run: () => x.run() })),
      ];
    },
    stem: () => nameInput.value.trim() || stem(file.name),
    save: (data, ext) => writeOut(data, ext),
    print: () => printEditor(app),
    changed: () => render(),
    showSidebar: shown => {
      docked.sidebar = shown;
      if (narrowLayout.matches && (shown || overlay === 'sidebar')) overlay = shown ? 'sidebar' : undefined;
      syncPanels();
    },
    showInspector: () => {
      if (assistantOpen) closeAssistant();
      if (narrowLayout.matches) overlay = 'inspector'; else docked.inspector = true;
      syncPanels();
    },
  };

  /** Writes the editor's content: Save As / Share target, the open file (same format), a chosen place, or a download. */
  const writeOut = async (data: Uint8Array | string, ext: string): Promise<boolean> => {
    const mime = MIME[ext] ?? 'application/octet-stream';
    const chosen = target;
    const own = ext === kind;
    if (chosen?.share) {
      const shared = new File([data as BlobPart], ext ? `${chosen.stem}.${ext}` : chosen.stem, { type: mime });
      await navigator.share({ files: [shared], title: shared.name }).catch((error) => {
        if (!(error instanceof DOMException && error.name === 'AbortError')) throw error;
      });
      return false;
    }
    const name = ext ? `${chosen?.stem ?? ctx.stem()}.${ext}` : chosen?.stem ?? ctx.stem();
    if (canSaveInPlace()) {
      let to = chosen ? chosen.handle ?? null : own ? handle ?? null : null;
      if (!to) to = await chooseSaveTarget(name, ext, mime, ext.toUpperCase());
      if (!to) return false;
      if (!(await writeHandle(to, data))) {
        notify(t('files.noPermission', { name }), 'warn');
        return false;
      }
      if (own && app.editor === state) {
        const renamed = handle !== to;
        handle = to;
        file.handle = to;
        lastSave = 'file';
        if (renamed) {
          nameInput.value = stem(to.name);
          const bytes = typeof data === 'string' ? new TextEncoder().encode(data) : data;
          remember(app.id, { name: to.name, bytes, handle: to, recentId: file.recentId });
        }
        updateState();
      }
      notify(t('files.savedTo', { name: to.name }));
      return true;
    }
    download(data, name, mime);
    if (own && app.editor === state) {
      lastSave = 'download';
      updateState();
    }
    return true;
  };

  const downloadOriginal = () => ctx.save(file.bytes, kind);
  // Save in the file's own format: the edited content once the editor edits, otherwise the file as opened.
  const saveCurrent = (): unknown => (state.editor?.saveAs?.note ? saveAs() : (state.editor?.download ?? downloadOriginal)());
  /** Runs a save with a target chosen in Save As or Share; the editor's own code then calls `ctx.save`. */
  const withTarget = async (chosen: SaveTarget, run: () => unknown) => {
    target = chosen;
    try {
      await run();
    } finally {
      target = null;
    }
  };

  // Save As… (all seven apps): name, format and place. The own format saves under the new name (and becomes the open
  // file); in DOC42 another format converts the open file; elsewhere it writes a copy in that format.
  const saveAs = async (): Promise<unknown> => {
    if (!state.editor || app.editor !== state) return;
    await state.editor.settle?.();
    const editor = state.editor;
    const spec = editor.saveAs;
    const formats: SaveFormat[] = spec ? spec.formats : [
      { ext: kind, label: editor.exports.find((x) => x.ext === kind)?.label ?? kind.toUpperCase() },
      ...editor.exports.filter((x) => x.ext !== kind).map((x) => ({ ext: x.ext, label: x.label, copy: true })),
      ...(editor.extraExports ?? []).map((x, i) => ({ ext: `extra:${i}`, label: x.label, copy: true })),
    ];
    const choice = await saveAsSheet({ formats, current: spec?.current ?? kind, note: spec?.note }, ctx.stem(),
      kind ? `${ctx.stem()}.${kind}` : ctx.stem());
    if (!choice || app.editor !== state) return;
    const format = formats.find((f) => f.ext === choice.ext);
    if (choice.ext.startsWith('extra:')) return withTarget(choice, () => editor.extraExports![Number(choice.ext.slice(6))].run());
    if (!spec) {
      if (choice.ext === kind) {
        await withTarget(choice, saveCurrent);
        if (!canSaveInPlace() && app.editor === state) nameInput.value = choice.stem;
        updateState();
        return;
      }
      const run = editor.exports.find((x) => x.ext === choice.ext)?.run;
      return run && withTarget(choice, run);
    }
    if (format?.copy) {
      // PDF: written as a copy under the chosen name; the open file keeps its name, format and unsaved state.
      const bytes = await spec.write(choice.ext);
      if (bytes && app.editor === state) await withTarget(choice, () => writeOut(bytes, choice.ext));
      return;
    }
    if (choice.ext === spec.current && !spec.note) {
      await withTarget(choice, saveCurrent);
      if (!canSaveInPlace() && app.editor === state) nameInput.value = choice.stem;
      updateState();
      return;
    }
    const bytes = await spec.write(choice.ext);
    if (!bytes || app.editor !== state) return;
    const name = choice.ext ? `${choice.stem}.${choice.ext}` : choice.stem;
    let written: FileSystemFileHandle | undefined;
    if (canSaveInPlace()) {
      const to = choice.handle ?? await chooseSaveTarget(name, choice.ext, MIME[choice.ext] ?? 'application/octet-stream', choice.ext.toUpperCase());
      if (!to || !(await writeHandle(to, bytes))) return;
      written = to;
    } else download(bytes, name, MIME[choice.ext] ?? 'application/octet-stream');
    const opened: OpenFile = { name: written?.name ?? name, bytes, handle: written };
    if (fileAppFor(opened.name) === app) {
      remember(app.id, opened);
      await openEditor(app, opened);
    }
  };
  /** Revert to Saved: the file as it is on disk (or as it was opened), after asking when there are changes. */
  const revert = async () => {
    if (!(await mayDiscard(app)) || app.editor !== state) return;
    let bytes = file.bytes;
    if (handle && (await permitted(handle, 'read'))) bytes = new Uint8Array(await (await handle.getFile()).arrayBuffer());
    await openEditor(app, { ...file, name: handle?.name ?? file.name, bytes, handle });
  };
  const share = () => withTarget({ stem: ctx.stem(), share: true }, saveCurrent);
  const canShareFiles = () => {
    try {
      return typeof navigator.share === 'function' && !!navigator.canShare?.({ files: [new File([''], 'x.txt', { type: 'text/plain' })] });
    } catch {
      return false;
    }
  };

  const state: NonNullable<FileApp['editor']> = { editor: null, ctx, download: saveCurrent, saveAs };
  app.editor = state;
  const pick = () => pickFile(app);
  const close = () => closeEditor(app);
  const saveLabel = () => (canSaveInPlace() ? t('menu.download') : t('menu.downloadFile'));

  // MARK: The toolbar row
  const appLogoButton = el('button', { type: 'button', className: 'tool bar-tool app-logo-button',
    title: `${code} · ${t('home.apps')}`, aria: { label: t('home.apps') } }, appLogo(appInfo(app.id).logo, 22));
  bindDrawerTrigger(appLogoButton);
  const newFileButton = barButton('newFile', t('home.new'), 'new-file-button');
  dropdown(newFileButton, () => newSuiteItems(app), { label: t('home.new') });
  const openFileButton = barButton('folder', `${t('home.openFile')} (${shortcut('O')})`, 'open-file-button');
  openFileButton.setAttribute('aria-label', t('home.openFile'));
  openFileButton.setAttribute('aria-keyshortcuts', MAC ? 'Meta+O' : 'Control+O');
  openFileButton.addEventListener('click', () => void pickAnyFile(app));
  const commandSearch = barButton('search', `${t('bar.findCommand')} (${MAC ? '⇧⌘K' : 'Alt+Q'})`, 'find-command');
  commandSearch.setAttribute('aria-keyshortcuts', MAC ? 'Meta+Shift+K' : 'Alt+Q');
  commandSearch.setAttribute('aria-label', t('bar.findCommand')); // the shortcut is in the tooltip and aria-keyshortcuts
  const availableCommands = () => app.editor === state && current === app.id ? menuActions(specs()) : [];
  commandSearch.onclick = event => searchCommands(availableCommands,
    event.detail === 0 && document.activeElement instanceof HTMLElement ? document.activeElement : commandSearch);
  const shareButton = barButton('share', t('bar.share'), 'share-button');
  dropdown(shareButton, () => [
    ...(canShareFiles() ? [{ label: t('menu.share'), icon: 'share', gesture: true, run: share }] : []),
    { label: saveLabel(), icon: 'download', shortcut: shortcut('S'), run: saveCurrent },
    { label: t('menu.saveAs'), icon: 'download', shortcut: MAC ? '⇧⌘S' : 'Ctrl+Shift+S', run: saveAs },
    ...(state.editor?.printable ? [SEP, { label: t('menu.print'), icon: 'print', shortcut: shortcut('P'), run: ctx.print }] : []),
  ], { alignEnd: true, label: t('bar.share') });
  const assistantButton = barButton('assistant', t('ai.title'), 'assistant-launcher');
  assistantButton.setAttribute('aria-pressed', 'false');
  assistantButton.setAttribute('aria-expanded', 'false');
  const insertButton = barButton('plus', t('menu.insert'), 'insert-button', t('menu.insert'), true);
  dropdown(insertButton, () => specs().find((s) => s.label === t('menu.insert'))?.items() ?? [], { label: t('menu.insert') });
  const menusButton = barButton('menu', t('editor.menu'), 'menus-button');
  // Narrow windows and phones: the menus in one list, grouped under the menu names.
  dropdown(menusButton, () => specs().flatMap((spec, i) => [...(i ? [SEP] : []), { heading: spec.label }, ...spec.items()]),
    { label: t('editor.menu') });
  const menubarSlot = el('div', { className: 'menubar-slot' });
  const mainTools = el('div', { className: 'bar-tools' });
  const actions = el('div', { className: 'editor-actions' });

  // MARK: The status bar: position and counters, the file's state, the views and the zoom.
  const fileDot = el('span', { className: 'file-dot' });
  const fileStateLabel = el('span', { className: 'file-state-label' });
  const fileName = el('span', { className: 'file-state-name', dir: 'auto' });
  const formatBadge = el('span', { className: 'format-badge', textContent: kind ? formatName : '', dir: 'ltr' });
  const fileWhere = el('span', { className: 'file-state-where' });
  const fileState = el('span', { className: 'file-state', role: 'status' }, fileDot, fileStateLabel, fileName, formatBadge, fileWhere);
  const statusSpace = el('span', { className: 'doc-status-space' });
  const status = el('footer', { className: 'status-bar doc-status shell-status' }, fileState, statusSpace);
  const statusStart: Node[] = [];
  const statusEnd: Node[] = [];
  /** Puts the editor's own status items (and the zoom found in its tools) into the shell's status bar. */
  const layStatus = () => {
    status.replaceChildren(...statusStart, fileState, statusSpace, ...statusEnd);
  };
  const updateState = () => {
    const editor = state.editor;
    const edited = !!editor?.edited?.();
    const dirty = !!editor?.dirty?.();
    // The title: "Edited" until the changes are saved, then "Saved"; nothing before the first edit.
    saveState.textContent = edited ? t(dirty ? 'edit.edited' : 'edit.saved') : '';
    saveState.className = `save-state${dirty ? ' dirty' : ''}`;
    saveState.hidden = !edited;
    const label = dirty ? t('edit.edited') : edited && lastSave === 'file' ? t('status.savedToFile')
      : edited && lastSave === 'download' ? t('status.downloaded') : edited ? t('edit.saved') : '';
    fileStateLabel.textContent = label ? `${label} · ` : '';
    fileName.textContent = ctx.stem();
    fileWhere.textContent = `, ${handle ? t('status.onComputer') : t('status.inTab')}`;
    fileState.dataset.state = dirty ? 'dirty' : edited ? 'saved' : 'clean';
    fileState.title = `${ctx.stem()}${kind ? formatName : ''}`;
    document.title = `${ctx.stem()} — ${code}`;
  };

  // MARK: Panels: sidebar and inspector docked on wide windows (remembered), floating one at a time when narrow.
  type Panel = 'sidebar' | 'inspector';
  const panelKey = (side: Panel) => `off42.panel.${app.id}.${side}`;
  const dockedByDefault = (side: Panel) => {
    try { return localStorage.getItem(panelKey(side)) !== '0'; } catch { return true; }
  };
  const docked = { sidebar: dockedByDefault('sidebar'), inspector: dockedByDefault('inspector') };
  let overlay: Panel | undefined;
  let assistantOpen = false;
  const workspace = el('div', { className: 'workspace' });
  const panelToggle = (side: Panel) => {
    const label = t(side === 'sidebar' ? 'kit.sidebar' : 'kit.inspector');
    const b = barButton(side === 'sidebar' ? 'sidebar' : 'inspector', label, `strip-panel-toggle ${side}`);
    b.setAttribute('aria-pressed', 'false');
    b.addEventListener('click', () => {
      if (side === 'inspector' && assistantOpen) {
        closeAssistant();
        if (!narrowLayout.matches) docked.inspector = true;
        else overlay = 'inspector';
      } else if (narrowLayout.matches) overlay = overlay === side ? undefined : side;
      else {
        docked[side] = !docked[side];
        try { localStorage.setItem(panelKey(side), docked[side] ? '1' : '0'); } catch { /* storage unavailable */ }
      }
      syncPanels();
    });
    return b;
  };
  const panelButtons = { sidebar: panelToggle('sidebar'), inspector: panelToggle('inspector') };
  const syncPanels = () => {
    const editor = state.editor;
    const narrow = narrowLayout.matches;
    app.editorHost.classList.toggle('narrow', narrow);
    app.editorHost.classList.toggle('phone', phoneLayout.matches);
    for (const side of ['sidebar', 'inspector'] as const) {
      const shown = !!editor?.[side] && !(side === 'inspector' && assistantOpen) && (narrow ? overlay === side : docked[side]);
      workspace.classList.toggle(`with-${side}`, shown);
      panelButtons[side].setAttribute('aria-pressed', String(shown));
    }
    workspace.classList.toggle('with-assistant', assistantOpen);
    assistantButton.setAttribute('aria-pressed', String(assistantOpen));
    assistantButton.setAttribute('aria-expanded', String(assistantOpen));
  };
  const layoutChanged = () => { overlay = undefined; syncPanels(); fitStrip(); };

  // MARK: The assistant: a panel in the inspector's place (web only); its edits are undone like any other.
  let assistantDialog: HTMLDialogElement | null = null;
  const closeAssistant = () => assistantDialog?.open && assistantDialog.querySelector<HTMLButtonElement>('header .icon-button')?.click();
  assistantButton.addEventListener('click', () => {
    const inner = state.editor?.assistant?.querySelector<HTMLButtonElement>('.assistant-launcher-inner');
    inner?.click();
  });

  // MARK: The tool strip: the editor's tools in capsule groups; at 900 px and below the extra ones fold into More ▾.
  const toolbar = el('div', { className: 'toolbar strip', role: 'toolbar', aria: { label: t('editor.toolbar') } });
  const moreButton = barButton('more', t('bar.more'), 'strip-more');
  const overflow = el('div', { className: 'strip-overflow' });
  moreButton.hidden = true;
  moreButton.setAttribute('aria-haspopup', 'dialog');
  moreButton.addEventListener('click', () => {
    const open = document.querySelector<HTMLDialogElement>('dialog.strip-popover[open]');
    if (open) return open.close();
    const dialog = el('dialog', { className: 'strip-popover', aria: { label: t('bar.more') } }, overflow);
    dialog.addEventListener('close', () => dialog.remove(), { once: true });
    showAttached(dialog, moreButton);
  });
  let groups: HTMLElement[] = [];
  const fitStrip = () => {
    toolbar.replaceChildren(...groups, moreButton);
    moreButton.hidden = true;
    overflow.replaceChildren();
    // Phones scroll the strip sideways instead (page 12).
    if (!toolbar.isConnected || toolbar.hidden || !groups.length || phoneLayout.matches) return;
    if (toolbar.scrollWidth <= toolbar.clientWidth + 1) return;
    moreButton.hidden = false;
    const moved: HTMLElement[] = [];
    for (let i = groups.length - 1; i > 0 && toolbar.scrollWidth > toolbar.clientWidth + 1; i--) {
      moved.unshift(groups[i]);
      groups[i].remove();
    }
    overflow.replaceChildren(...moved);
  };
  const stripObserver = new ResizeObserver(() => fitStrip());

  const fileMenu = (): MenuItem[] => {
    const editor = state.editor;
    const recent = recentList().filter((r) => r.app === app.id).slice(0, 10);
    return [
      ...(app.blank ? [{ label: t('menu.new'), gesture: true, icon: 'newFile', shortcut: newShortcut(), run: () => createBlank(app) }] : []),
      ...(app.showTemplates && app.newPane && (app.id === 'lbl42' || app.newPane.querySelectorAll('.new-card').length > 1)
        ? [{ label: t('home.fromTemplate'), icon: 'pages', run: () => app.showTemplates!() }] : []),
      { label: t('menu.open'), gesture: true, icon: 'folder', shortcut: shortcut('O'), run: pick },
      { label: t('menu.recent'), icon: 'history', disabled: !recent.length,
        submenu: () => recent.map((r) => ({ label: r.name, run: () => reopen(app, r) })) },
      SEP,
      { label: saveLabel(), hint: formatName, icon: 'download', actionId: 'download', shortcut: shortcut('S'), run: saveCurrent, disabled: !editor },
      { label: t('menu.saveAs'), icon: 'download', actionId: 'save_as', shortcut: MAC ? '⇧⌘S' : 'Ctrl+Shift+S', run: saveAs, disabled: !editor },
      { label: t('menu.revert'), icon: 'history', run: revert, disabled: !editor?.dirty?.() },
      { label: t('menu.rename'), icon: 'rename', run: () => { nameInput.focus(); nameInput.select(); }, disabled: !editor },
      ...(editor?.fileItems?.length || editor?.printable ? [SEP] : []),
      ...(editor?.fileItems ?? []),
      ...(editor?.printable ? [{ label: t('menu.print'), icon: 'print', actionId:'print', shortcut: shortcut('P'), run: ctx.print }] : []),
      ...(canInstall() ? [SEP, { label: t('menu.install', { app: code }), gesture: true, icon: 'download', run: install }] : []),
      SEP,
      { label: t('files.close'), gesture: true, icon: 'close', actionId: 'close', run: close },
    ];
  };
  const viewItems = (): MenuItem[] => [
    { label: t('menu.showStatusBar'), checked: !status.hidden, run: () => { status.hidden = !status.hidden; } },
    { label: t('menu.showToolStrip'), checked: !toolbar.classList.contains('user-hidden'),
      run: () => { toolbar.classList.toggle('user-hidden'); toolbar.hidden = toolbar.classList.contains('user-hidden') || !groups.length; fitStrip(); } },
    { label: `${t('settings.title')}…`, icon: 'settings', run: () => showSettings(anchorFor(null) ?? menusButton) },
  ];
  const helpMenu = (): MenuItem[] => [
    { label: t('app.site'), icon: 'info', run: showAbout },
    { label: t('menu.website'), gesture: true, icon: 'external', run: () => window.open(`/${language}/`, '_blank', 'noopener') },
  ];
  const specs = (): MenuSpec[] => {
    const own = state.editor?.menus ?? [];
    const view = own.find((m) => m.label === t('menu.view'));
    const menus = view ? own.map((m) => (m === view ? { label: m.label, items: () => [...m.items(), SEP, ...viewItems()] } : m))
      : [...own.slice(0, 1), { label: t('menu.view'), items: viewItems }, ...own.slice(1)];
    return [{ label: t('menu.file'), items: fileMenu }, ...menus, { label: t('menu.help'), items: helpMenu }];
  };

  const render = () => {
    const editor = state.editor;
    menubarSlot.replaceChildren(menubar(specs()));
    commandSearch.disabled = !editor;
    shareButton.disabled = !editor;
    // The editor's tools: Undo/Redo move to the toolbar row, Print stays in the File and Share menus, the word count
    // goes to the status bar's start and the zoom to its end; the rest are the strip.
    const strip: (HTMLElement | 'sep')[] = [];
    const main: HTMLElement[] = [];
    for (const item of editor?.toolbar ?? []) {
      if (item === 'sep') strip.push(item);
      else if (item.dataset.tool === 'undo' || item.dataset.tool === 'redo') main.push(item);
      else if (item.dataset.tool === 'print') continue;
      else if (item.dataset.tool === 'stats') { if (!statusStart.includes(item)) statusStart.push(item); }
      else if (item.classList.contains('zoom-button')) { if (!statusEnd.includes(item)) statusEnd.push(item); }
      else strip.push(item);
    }
    const hasInsert = specs().some((s) => s.label === t('menu.insert'));
    const hasAfterMain = !!(editor?.startActions?.length || (hasInsert && editor) || editor?.actions?.length);
    mainTools.replaceChildren(
      newFileButton, openFileButton,
      ...(main.length ? [el('span', { className: 'bar-sep' }), ...main] : []),
      ...(hasAfterMain ? [el('span', { className: 'bar-sep' })] : []),
      ...(editor?.startActions ?? []), ...(hasInsert && editor ? [insertButton] : []), ...(editor?.actions ?? []));
    actions.replaceChildren(...(editor?.endActions ?? []), commandSearch, shareButton, ...(editor?.assistant ? [assistantButton] : []),
      ...(editor?.inspector ? [panelButtons.inspector] : []));
    // The strip: runs of tools between separators become capsule groups, as in the macOS apps.
    groups = [];
    let group: HTMLElement | null = null;
    for (const item of strip) {
      if (item === 'sep') { group = null; continue; }
      if (!group) { group = el('div', { className: 'tool-group' }); groups.push(group); }
      group.append(item);
    }
    toolbar.hidden = !editor || groups.length === 0 || toolbar.classList.contains('user-hidden');
    fitStrip();
    layStatus();
    updateState();
    const badge = titleBlock.querySelector('.read-only');
    badge?.remove();
    if (editor?.badge) saveState.before(el('span', { className: 'read-only', textContent: editor.badge.text, title: editor.badge.title }));
  };

  const body = el('div', { className: 'editor-body' }, el('div', { className: 'loading' }, el('span', { className: 'spinner' }),
    el('span', { textContent: t('files.opening', { name: file.name }) })));
  const sidebarSlot = el('div', { className: 'bar-sidebar' });
  app.editorHost.replaceChildren(
    el('header', { className: 'editor-bar' }, appLogoButton, sidebarSlot, titleBlock, menusButton, menubarSlot, mainTools,
      el('span', { className: 'bar-space' }), actions),
    toolbar, body, status);
  app.home.hidden = true;
  app.editorHost.hidden = false;
  render();
  stripObserver.observe(toolbar);

  const load = async () => {
    delete state.loadWhenReady;
    try {
      const editor = await app.view(ctx);
      if (app.editor !== state) return editor.dispose?.();
      state.editor = editor;
      const center = el('div', { className: 'workspace-center' }, editor.body);
      // Status bars the editor drew itself: their items join the shell's (start before the file's state, end after).
      for (const bar of editor.body.querySelectorAll<HTMLElement>('.status-bar')) {
        const space = bar.querySelector('.doc-status-space');
        const items = [...bar.childNodes];
        const at = space ? items.indexOf(space) : items.length;
        statusStart.push(...items.slice(0, at));
        statusEnd.push(...items.slice(at + 1));
        bar.remove();
      }
      if (!editor.assistant) {
        const kinds = {documents:'document_view', spreadsheets:'spreadsheet_view', presentations:'presentation', images:'image', pdf:'pdf'} as const;
        const kind = kinds[app.id as keyof typeof kinds];
        if (kind) {
          const panel = surfaceAssistant({kind, actions:ctx.assistantActions, snapshot:() => ({
            filename:ctx.stem() + (ctx.kind ? '.' + ctx.kind : ''), view:editor.assistantState?.() ?? {badge:editor.badge?.text}
          })});
          const dispose = editor.dispose;
          editor.dispose = () => { panel.dispose(); dispose?.(); };
          editor.assistant = panel.element;
        }
      }
      // Tools whose assistant belongs to the whole screen (LBL42 creates labels from the start window too): while a
      // file is open, that same chat moves into the inspector slot and returns to the screen afterwards.
      if (!editor.assistant) {
        const shared = app.section.querySelector<HTMLElement>(':scope > .assistant-chat');
        if (shared) {
          editor.assistant = shared;
          const dispose = editor.dispose;
          editor.dispose = () => {
            shared.querySelector('.assistant-launcher-inner')?.classList.replace('assistant-launcher-inner', 'assistant-launcher');
            app.section.append(shared);
            dispose?.();
          };
        }
      }
      let assistantSlot: HTMLElement | null = null;
      assistantOpen = false;
      if (editor.assistant) {
        // The chat's own round launcher is replaced by the toolbar's assistant button.
        editor.assistant.querySelector('.assistant-launcher')?.classList.replace('assistant-launcher', 'assistant-launcher-inner');
        assistantDialog = editor.assistant.querySelector('dialog');
        assistantSlot = el('aside', { className: 'workspace-assistant', aria: { label: t('ai.title') } }, editor.assistant);
        if (assistantDialog) {
          const watch = new MutationObserver(() => {
            assistantOpen = !!assistantDialog?.open;
            syncPanels();
          });
          watch.observe(assistantDialog, { attributes: true, attributeFilter: ['open'] });
          // A screen-wide chat (LBL42) may already be open when the file opens: it stays open, now in the panel.
          assistantOpen = assistantDialog.open;
          const dispose = editor.dispose;
          editor.dispose = () => { watch.disconnect(); dispose?.(); };
        }
      }
      const inspector = editor.inspector ? tabbedInspector(editor.inspector, app.id) : null;
      workspace.replaceChildren(
        ...(editor.sidebar ? [el('aside', { className: 'workspace-sidebar', aria: { label: t('kit.sidebar') } }, editor.sidebar)] : []),
        center,
        ...(inspector ? [el('aside', { className: 'workspace-inspector', aria: { label: t('kit.inspector') } }, inspector.element)] : []),
        ...(assistantSlot ? [assistantSlot] : []));
      sidebarSlot.replaceChildren(...(editor.sidebar ? [panelButtons.sidebar] : []));
      syncPanels();
      narrowLayout.addEventListener('change', layoutChanged);
      phoneLayout.addEventListener('change', layoutChanged);
      const dispose = editor.dispose;
      editor.dispose = () => {
        drawerTriggers.delete(appLogoButton);
        narrowLayout.removeEventListener('change', layoutChanged);
        phoneLayout.removeEventListener('change', layoutChanged);
        stripObserver.disconnect();
        inspector?.dispose();
        dispose?.();
      };
      body.replaceChildren(workspace);
      render();
    } catch (error) {
      if (app.editor !== state) return;
      body.replaceChildren(el('div', { className: 'canvas failed' }, el('div', { className: 'failed-box' },
        icon('warn', 'icon big'), el('h2', { textContent: t('files.failed') }),
        el('p', { className: 'error-text', textContent: message(error) }),
        button(t('files.openFile'), pick, { icon: 'folder', className: 'pill-button' }))));
    }
  };
  if (document.body.dataset.ready) await load();
  else state.loadWhenReady = load;
}

/**
 * The inspector with tabs (DESIGN.md, "Inspector pattern"): the editor's inspector sections become tabs over one
 * pane; a tab appears only while its section is shown. With a single section there are no tabs. Opening a section
 * from a command (`kit` `reveal`) chooses its tab.
 */
function tabbedInspector(content: HTMLElement, appId: string) {
  const key = `off42.inspector.${appId}`;
  let chosen: string | null = null;
  try { chosen = localStorage.getItem(key); } catch { /* storage unavailable */ }
  const tabs = el('div', { className: 'inspector-tabs kit-segmented', role: 'tablist', aria: { label: t('kit.inspector') } });
  const element = el('div', { className: 'inspector' }, tabs, content);
  let titles = '';
  const sections = () => [...content.querySelectorAll<HTMLElement>(':scope > .kit-section, :scope > * > .kit-section')]
    .filter((s) => !s.hidden && !s.parentElement?.hidden);
  const title = (s: HTMLElement) => s.querySelector('.kit-section-header > span')?.textContent ?? '';
  let known: Set<string> | null = null;
  const sync = () => {
    const list = sections();
    // A section that appears with a tool or a selection (IMG42's Crop, a selected shape) comes forward, as the Mac's
    // inspector follows the current tool; the first layout keeps the tab chosen last time.
    const fresh = known ? list.filter((s) => !known!.has(title(s))) : [];
    if (fresh.length) chosen = title(fresh[0]);
    known = new Set(list.map(title));
    const tabbed = list.length > 1;
    element.classList.toggle('tabbed', tabbed);
    const active = list.find((s) => title(s) === chosen) ?? list[0];
    for (const s of content.querySelectorAll<HTMLElement>('.kit-section')) s.classList.toggle('tab-hidden', tabbed && s !== active);
    if (active && tabbed) active.classList.remove('collapsed');
    const names = list.map(title).join('\u0000');
    tabs.hidden = !tabbed;
    if (names !== titles) {
      titles = names;
      tabs.replaceChildren(...list.map((s) => {
        const b = el('button', { type: 'button', role: 'tab', textContent: title(s) });
        b.addEventListener('click', () => select(title(s)));
        return b;
      }));
    }
    [...tabs.children].forEach((b) => {
      const on = b.textContent === title(active!);
      b.setAttribute('aria-selected', String(on));
      b.setAttribute('aria-checked', String(on));
      (b as HTMLElement).tabIndex = on ? 0 : -1;
    });
  };
  const select = (name: string) => {
    chosen = name;
    try { localStorage.setItem(key, name); } catch { /* storage unavailable */ }
    sync();
  };
  tabs.addEventListener('keydown', (e) => {
    const buttons = [...tabs.querySelectorAll<HTMLButtonElement>('button')];
    const at = buttons.findIndex((b) => b.getAttribute('aria-selected') === 'true');
    const [forward, back] = rtl() ? ['ArrowLeft', 'ArrowRight'] : ['ArrowRight', 'ArrowLeft'];
    const step = e.key === forward ? 1 : e.key === back ? -1 : 0;
    if (!step) return;
    e.preventDefault();
    const next = buttons[(at + step + buttons.length) % buttons.length];
    select(next.textContent ?? '');
    next.focus();
  });
  // A command that opens a section (Page Setup…) chooses its tab before it focuses a field there.
  content.addEventListener('kit-reveal', (e) => {
    const s = (e.target as HTMLElement).closest<HTMLElement>('.kit-section');
    if (s) select(title(s));
  });
  let frame = 0;
  const observer = new MutationObserver(() => {
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(sync);
  });
  observer.observe(content, { childList: true, subtree: true, attributes: true, attributeFilter: ['hidden'] });
  sync();
  return { element, dispose: () => observer.disconnect() };
}

/**
 * Save As, the same sheet in all seven apps: the name, the format (the current one chosen; a line says what a format
 * drops) and where — a place on the computer (Chromium; chosen here or after Save) or the Downloads folder (Safari,
 * Firefox, whose button then says Download). Resolves with the choice, or null when cancelled.
 */
function saveAsSheet(spec: { formats: SaveFormat[]; current: string; note?: string }, name: string, fileName: string)
  : Promise<SaveTarget & { ext: string } | null> {
  return new Promise((resolve) => {
    const title = t('menu.saveAs').replace(/…$/, '');
    const nameInput = el('input', { type: 'text', value: name, spellcheck: false, className: 'save-as-name', aria: { label: t('editor.fileName') } });
    const ext = el('span', { className: 'save-as-ext', dir: 'ltr' });
    const select = el('select', { className: 'save-as-format', aria: { label: t('stats.format') } },
      ...spec.formats.map((f) => el('option', { value: f.ext,
        textContent: f.ext && !f.ext.startsWith('extra:') && f.label.toLowerCase() !== f.ext ? `${f.label} (.${f.ext})` : f.label })));
    select.value = spec.formats.some((f) => f.ext === spec.current) ? spec.current : spec.formats[0]?.ext ?? '';
    const note = spec.note ? el('p', { className: 'save-as-note', textContent: spec.note }) : null;
    const loss = el('p', { className: 'save-as-loss', role: 'status' });
    let chosen: FileSystemFileHandle | null = null;
    const where = canSaveInPlace()
      ? el('button', { type: 'button', className: 'save-as-where outline-button', textContent: t('saveAs.choosePlace') })
      : el('span', { className: 'save-as-where muted', textContent: t('saveAs.downloads') });
    const realExt = () => (select.value.startsWith('extra:') ? '' : select.value);
    const show = () => {
      const format = spec.formats.find((f) => f.ext === select.value);
      ext.textContent = realExt() ? `.${realExt()}` : '';
      const line = format?.copy && format.ext === 'pdf' && spec.formats.some((f) => f.ext === spec.current && !f.copy)
        ? t('doc.lossPdf', { file: fileName }) : format?.loss;
      loss.textContent = line ?? '';
      loss.hidden = !line;
      if (chosen && extension(chosen.name) !== realExt()) {
        chosen = null;
        where.textContent = t('saveAs.choosePlace');
      }
    };
    select.addEventListener('change', show);
    show();
    if (where instanceof HTMLButtonElement) {
      where.addEventListener('click', async () => {
        const e = realExt();
        const picked = await chooseSaveTarget(`${nameInput.value.trim() || name}${e ? `.${e}` : ''}`, e, MIME[e] ?? 'application/octet-stream', e.toUpperCase());
        if (!picked) return;
        chosen = picked;
        nameInput.value = stem(picked.name);
        where.textContent = picked.name;
      });
    }
    const ok = el('button', { type: 'submit', className: 'pill-button', textContent: canSaveInPlace() ? t('saveAs.save') : t('saveAs.download') });
    const cancel = el('button', { type: 'button', className: 'outline-button', textContent: t('common.cancel') });
    const form = el('form', { className: 'sheet-form' }, el('h2', { textContent: title }),
      el('label', { className: 'sheet-row' }, el('span', { textContent: t('editor.fileName') }),
        el('span', { className: 'save-as-file' }, nameInput, ext)),
      el('label', { className: 'sheet-row' }, el('span', { textContent: t('stats.format') }), select),
      el('div', { className: 'sheet-row' }, el('span', { textContent: t('saveAs.where') }), where),
      note, loss, el('div', { className: 'dialog-actions' }, cancel, ok));
    const dialog = el('dialog', { className: 'save-as-dialog', aria: { label: title } }, form);
    let result: SaveTarget & { ext: string } | null = null;
    dialog.addEventListener('close', () => {
      dialog.remove();
      resolve(result);
    });
    cancel.onclick = () => dialog.close();
    form.onsubmit = (e) => {
      e.preventDefault();
      result = { stem: nameInput.value.trim() || name, ext: select.value, handle: chosen };
      dialog.close();
    };
    showSheet(dialog);
    nameInput.focus();
    nameInput.select();
  });
}

// MARK: - Printing: the editor puts printable content in #print-root, print CSS hides everything else.

let printRequest = 0;
export async function printEditor(app: FileApp) {
  const state = app.editor;
  const request = ++printRequest;
  const stillCurrent = () => request === printRequest && app.editor === state && current === app.id;
  let content;
  try {
    content = await state?.editor?.printable?.(stillCurrent);
  } catch (error) {
    notify(message(error), 'warn');
    return;
  }
  if (!content || !stillCurrent()) return;
  $('print-root').className = `print-root app-${appInfo(app.id).logo}`;
  $('print-root').replaceChildren(content);
  document.documentElement.classList.add('printing');
  window.print();
}

window.addEventListener('afterprint', () => {
  document.documentElement.classList.remove('printing');
  $('print-root').replaceChildren();
});

// MARK: - Shared editor pieces

/**
 * The status bar's zoom (DESIGN.md, "Status bar"): −, a mini slider over the zoom levels, +, then the percentage; a
 * click on the percentage fits (the page, slide or image). `current` is the effective zoom in percent.
 */
export function statusZoom(o: { levels: number[]; label: HTMLElement; current: () => number; set: (zoom: number) => void;
  fit: () => void; fitTitle: string }) {
  const { levels } = o;
  const step = (direction: number) => {
    const now = o.current();
    const next = direction > 0 ? levels.find((z) => z > now + 0.5) : [...levels].reverse().find((z) => z < now - 0.5);
    if (next) o.set(next);
  };
  const out = el('button', { type: 'button', className: 'tool zoom-step zoom-out', title: t('menu.zoomOut'), aria: { label: t('menu.zoomOut') } }, icon('zoomOut'));
  const into = el('button', { type: 'button', className: 'tool zoom-step zoom-in', title: t('menu.zoomIn'), aria: { label: t('menu.zoomIn') } }, icon('zoomIn'));
  out.addEventListener('click', () => step(-1));
  into.addEventListener('click', () => step(1));
  const slider = el('input', { type: 'range', className: 'zoom-slider', min: '0', max: String(levels.length - 1), step: '1',
    title: t('menu.zoom'), aria: { label: t('menu.zoom') } });
  slider.addEventListener('input', () => o.set(levels[Number(slider.value)]));
  const fit = el('button', { type: 'button', className: 'tool with-text zoom-fit', title: o.fitTitle, aria: { label: `${t('menu.zoom')}: ${o.fitTitle}` } }, o.label);
  fit.addEventListener('click', () => o.fit());
  const element = el('div', { className: 'zoom-button status-zoom', role: 'group', aria: { label: t('menu.zoom') } }, out, slider, into, fit);
  const sync = () => {
    const now = o.current();
    let nearest = 0;
    levels.forEach((z, i) => { if (Math.abs(z - now) < Math.abs(levels[nearest] - now)) nearest = i; });
    slider.value = String(nearest);
    slider.setAttribute('aria-valuetext', percent(Math.round(now)));
    out.disabled = now <= levels[0] + 0.5;
    into.disabled = now >= levels.at(-1)! - 0.5;
  };
  return { element, sync };
}

/**
 * The zoom of an editor: the status bar control (`button`) plus View menu commands. `0` means "fit" where `fit` is
 * offered; `fitTo` computes a fitting percentage (DOC42: the page width) for editors without a fit mode, else a click on
 * the percentage returns to 100 %.
 */
export function zoomControl(levels: number[], initial: number, apply: (zoom: number) => void, fit = false, fitTo?: () => number) {
  let value = initial;
  const label = el('span', { className: 'zoom-label' });
  const set = (zoom: number) => {
    value = zoom;
    label.textContent = zoom === 0 ? t('menu.fit') : percent(zoom);
    apply(zoom);
    control.sync();
  };
  const step = (direction: number) => {
    const now = value === 0 ? 100 : value;
    const next = direction > 0 ? levels.find((z) => z > now) : [...levels].reverse().find((z) => z < now);
    if (next) set(next);
  };
  const control = statusZoom({ levels, label, current: () => (value === 0 ? 100 : value), set,
    fit: () => (fit ? set(0) : set(fitTo ? Math.max(levels[0], Math.min(levels.at(-1)!, Math.round(fitTo()))) : 100)),
    fitTitle: fit || fitTo ? t('menu.fit') : t('menu.actualSize') });
  set(initial);
  return {
    button: control.element,
    action: (): EditorAction => ({id:'set_zoom', label:t('menu.zoom'), value:[...(fit ? [0] : []), ...levels].join(', '),
      run:input => {
        const target=Number(input);
        if (!(fit && target===0) && !levels.includes(target)) throw new Error('Unsupported zoom level.');
        set(target);
      }}),
    items: (): MenuItem[] => [
      { label: t('menu.zoomIn'), icon: 'zoomIn', run: () => step(1), disabled: value !== 0 && value >= levels.at(-1)! },
      { label: t('menu.zoomOut'), icon: 'zoomOut', run: () => step(-1), disabled: value !== 0 && value <= levels[0] },
      fit ? { label: t('menu.fit'), checked: value === 0, radio: true, run: () => set(0) }
        : { label: t('menu.actualSize'), checked: value === 100, radio: true, run: () => set(100) },
      ...(fitTo ? [{ label: t('menu.fit'), run: () => control.element.querySelector<HTMLButtonElement>('.zoom-fit')!.click() }] : []),
    ],
  };
}

export function fullScreenItem(): MenuItem[] {
  if (!document.fullscreenEnabled) return [];
  return [{ label: t('menu.fullScreen'), gesture: true, icon: 'fullscreen', checked: !!document.fullscreenElement,
    run: () => (document.fullscreenElement ? document.exitFullscreen() : document.documentElement.requestFullscreen()) }];
}

// MARK: - Edit sessions
//
// An open document or workbook lives in the engine as an edit session (crates/edit42 through off42-wasm). Every
// change is a command sent to it, one request per user action (one Undo step); the page redraws from the
// session's snapshot. Requests run one after another, so fast typing cannot overtake a pending change.

export class EditSession {
  private queue: Promise<unknown> = Promise.resolve();
  /** Whether a command has changed anything in this session (Download then saves instead of returning the file). */
  edited = false;
  revision = 0;
  status = { canUndo: false, canRedo: false, dirty: false };

  private constructor(readonly id: number) {}

  static async open(file: OpenFile, kind: 'document' | 'spreadsheet', format: string) {
    // A blank file starts empty; a new file from a template (blank, with bytes) opens its content.
    return new EditSession(file.blank && !file.bytes.length ? await call<number>('editNew', kind) : await call<number>('editOpen', file.bytes, format));
  }

  /** Runs `task` after every task queued before it. */
  run<T>(task: () => Promise<T>): Promise<T> {
    const next = this.queue.then(task, task);
    this.queue = next.catch(() => undefined);
    return next;
  }

  async apply<T = unknown>(request: unknown): Promise<T> {
    const result = await json<T>('editApply', this.id, JSON.stringify(request));
    this.edited = true;
    this.revision++;
    return result;
  }

  async undo() {
    const result = await json<typeof this.status & { changed: boolean }>('editUndo', this.id);
    if (result.changed) this.revision++;
    this.status = { canUndo: result.canUndo, canRedo: result.canRedo, dirty: result.dirty };
    return result;
  }

  async redo() {
    const result = await json<typeof this.status & { changed: boolean }>('editRedo', this.id);
    if (result.changed) this.revision++;
    this.status = { canUndo: result.canUndo, canRedo: result.canRedo, dirty: result.dirty };
    return result;
  }

  async snapshot<T extends { canUndo: boolean; canRedo: boolean; dirty: boolean }>(options: object = {}): Promise<T> {
    const snap = await json<T>('editSnapshot', this.id, JSON.stringify(options));
    this.status = { canUndo: snap.canUndo, canRedo: snap.canRedo, dirty: snap.dirty };
    return snap;
  }

  save(ext: string, dropPackageParts = false) {
    return call<Uint8Array>('editSave', this.id, ext, dropPackageParts);
  }

  async markSaved() {
    await call('editMarkSaved', this.id);
    this.status = { ...this.status, dirty: false };
  }

  close() {
    this.revision++;
    call('editClose', this.id).catch(() => {});
  }
}

export function editorAssistant(kind: 'document' | 'spreadsheet', session: EditSession, ctx: Context,
  context: () => { selection: AssistantSelection; sheet?: number }, redraw: () => Promise<void>) {
  return fileAssistant({
    kind, actions:ctx.assistantActions,
    start: () => {
      const target = context();
      return session.run(async () => ({
        draft: await call<number>('editFork', session.id), version: session.revision, ...target,
      }));
    },
    commit: (commands, version, signal) => session.run(async () => {
      signal.throwIfAborted();
      if (version !== session.revision) throw new Error('ai.stale');
      if (commands.length) {
        await session.apply(commands);
        await redraw();
      }
    }),
  });
}

/** Undo and Redo toolbar buttons and Edit menu items that follow a session's state. */
export function historyControls(session: EditSession, undo: () => unknown, redo: () => unknown) {
  const undoButton = tool('undo', `${t('edit.undo')} (${shortcut('Z')})`, undo);
  const redoButton = tool('redo', `${t('edit.redo')} (${MAC ? '⇧⌘Z' : 'Ctrl+Y'})`, redo);
  return {
    buttons: [undoButton, redoButton],
    update: () => {
      undoButton.disabled = !session.status.canUndo;
      redoButton.disabled = !session.status.canRedo;
    },
    items: (): MenuItem[] => [
      { label: t('edit.undo'), icon: 'undo', shortcut: shortcut('Z'), run: undo, disabled: !session.status.canUndo },
      { label: t('edit.redo'), icon: 'redo', shortcut: MAC ? '⇧⌘Z' : 'Ctrl+Y', run: redo, disabled: !session.status.canRedo },
    ],
  };
}

/** A toolbar toggle (aria-pressed) that runs its action without stealing the editing focus. */
export function toggleTool(iconName: string, label: string, action: () => unknown): HTMLButtonElement {
  const b = tool(iconName, label, action);
  b.setAttribute('aria-pressed', 'false');
  b.addEventListener('mousedown', (e) => e.preventDefault());
  return b;
}

export const isMod = (e: KeyboardEvent) => (MAC ? e.metaKey : e.ctrlKey) && !e.altKey;
