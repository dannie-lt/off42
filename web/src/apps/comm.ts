// Shared pieces of the communication apps — EML42 (mail.ts), COM42 (calls.ts), CAL42 (calendar.ts), NOT42
// (notes.ts) — and the address book they share (contacts.ts): the browser's persistent storage, the app window (bar,
// side column, content) and small helpers. The cores (eml42-core, com42-core, cal42-core, not42-core,
// contacts42-core) run in the engine worker; this page keeps their data in IndexedDB, never on a server (COM42 sends
// its chats through its relay, see calls.ts).
import { el, type Child } from '../dom';
import { language, t } from '../i18n';
import { appLogo, icon } from '../icons';
import products from '../products.json';
import { type AppId, appInfo, bindDrawerTrigger } from '../shell/app';
import { showSettings } from '../shell/settings';
import { showSheet } from '../shell/ui';
import { $ } from '../shell/util';

// MARK: - Storage: one IndexedDB database for the four apps

const DB_NAME = 'off42-comm';
/** `kv`: values by key (calendar snapshot, notes files, contacts, COM42 account and chats); `mail`: messages by id. */
const STORES = ['kv', 'mail'] as const;
type StoreName = (typeof STORES)[number];

let opening: Promise<IDBDatabase | null> | undefined;
/** Values kept in this tab when the browser has no IndexedDB (some private windows). */
const memory: Record<StoreName, Map<string, unknown>> = { kv: new Map(), mail: new Map() };

function database(): Promise<IDBDatabase | null> {
  opening ??= new Promise((resolve) => {
    try {
      const request = indexedDB.open(DB_NAME, 1);
      request.onupgradeneeded = () => {
        for (const name of STORES) if (!request.result.objectStoreNames.contains(name)) request.result.createObjectStore(name);
      };
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => resolve(null);
      request.onblocked = () => resolve(null);
    } catch {
      resolve(null);
    }
  });
  return opening;
}

/** Whether data survives closing the tab (false: IndexedDB is not available, values live in this tab only). */
export async function persistent(): Promise<boolean> {
  return !!(await database());
}

async function run<T>(store: StoreName, mode: IDBTransactionMode, body: (s: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  const db = await database();
  if (!db) throw new Error('no database');
  return new Promise<T>((resolve, reject) => {
    const tx = db.transaction(store, mode);
    const request = body(tx.objectStore(store));
    tx.oncomplete = () => resolve(request.result);
    tx.onerror = () => reject(tx.error ?? request.error);
    tx.onabort = () => reject(tx.error ?? new Error('storage aborted'));
  });
}

export async function getValue<T>(key: string, store: StoreName = 'kv'): Promise<T | undefined> {
  if (!(await database())) return memory[store].get(key) as T | undefined;
  return run<T | undefined>(store, 'readonly', (s) => s.get(key) as IDBRequest<T | undefined>);
}

export async function setValue(key: string, value: unknown, store: StoreName = 'kv'): Promise<void> {
  if (!(await database())) { memory[store].set(key, value); return; }
  await run(store, 'readwrite', (s) => s.put(value, key));
}

export async function deleteValue(key: string, store: StoreName = 'kv'): Promise<void> {
  if (!(await database())) { memory[store].delete(key); return; }
  await run(store, 'readwrite', (s) => s.delete(key));
}

export async function allValues<T>(store: StoreName): Promise<T[]> {
  if (!(await database())) return [...memory[store].values()] as T[];
  return run<T[]>(store, 'readonly', (s) => s.getAll() as IDBRequest<T[]>);
}

/** Keys of `kv` that start with `prefix`. */
export async function keysWithPrefix(prefix: string): Promise<string[]> {
  if (!(await database())) return [...memory.kv.keys()].filter((k) => k.startsWith(prefix));
  const keys = await run<IDBValidKey[]>('kv', 'readonly', (s) => s.getAllKeys(IDBKeyRange.bound(prefix, prefix + '\uffff')));
  return keys.map(String);
}

/** Writes are queued per key, so a slow write never lands after a newer one. */
const writes = new Map<string, Promise<void>>();
export function saveLater(key: string, value: () => unknown | Promise<unknown>): Promise<void> {
  const next = (writes.get(key) ?? Promise.resolve()).catch(() => {}).then(async () => setValue(key, await value()));
  writes.set(key, next);
  return next;
}

// MARK: - The app window

export type CommScreen = {
  section: HTMLElement;
  /** Text after the app code in the bar (the open folder, chat, week, wall). */
  title: HTMLElement;
  /** Between the title and the end of the bar (search field, view switch). */
  barMiddle: HTMLElement;
  /** Actions at the end of the bar, before the settings. */
  barEnd: HTMLElement;
  side: HTMLElement;
  main: HTMLElement;
  /** The note at the bottom of the side column (where the data is kept). */
  privacy: HTMLElement;
};

/**
 * The window of a communication app in the cross-platform kit (desktop canvas boards WebEml, WinCal, LinuxCom, WebNot):
 * a 56 px bar with the app logo (opens the apps drawer), code and title, the search field and actions; under it a side
 * column (primary action, navigation, the storage note) and the content.
 */
export function commScreen(id: AppId, accent: string): CommScreen {
  const info = appInfo(id);
  const logo = el('button', { type: 'button', className: 'logo-button comm-logo', title: t('home.apps'), aria: { label: t('home.apps') } },
    appLogo(info.logo, 28));
  bindDrawerTrigger(logo);
  const title = el('span', { className: 'comm-title', dir: 'auto' });
  const settings = el('button', { type: 'button', className: 'icon-button settings-button', title: t('settings.title'),
    aria: { label: t('settings.title') } }, icon('settings'));
  settings.addEventListener('click', () => showSettings(settings));
  const barMiddle = el('div', { className: 'comm-bar-middle' });
  const barEnd = el('div', { className: 'comm-bar-end' });
  const privacy = el('p', { className: 'comm-privacy' });
  const side = el('aside', { className: 'comm-side', aria: { label: info.name() } });
  const main = el('main', { className: 'comm-main' });
  const section = el('section', { id, className: `screen comm-screen app-${accent}` },
    el('header', { className: 'comm-bar' }, logo,
      el('div', { className: 'comm-heading' }, el('h1', { className: 'comm-code', textContent: products[id], dir: 'ltr' }), title),
      barMiddle, el('span', { className: 'topbar-space' }), barEnd, settings),
    el('div', { className: 'comm-body' }, el('div', { className: 'comm-side-wrap' }, side, privacy), main));
  $('app').append(section);
  return { section, title, barMiddle, barEnd, side, main, privacy };
}

/** A capsule search field. */
export function searchField(placeholder: string, onInput: (value: string) => void): HTMLLabelElement & { input: HTMLInputElement } {
  const input = el('input', { type: 'search', placeholder, aria: { label: placeholder } });
  input.addEventListener('input', () => onInput(input.value.trim()));
  return Object.assign(el('label', { className: 'search-field comm-search' }, icon('search'), input), { input });
}

/** A row of the side navigation: icon, label and an optional count; the current one is bold in the accent. */
export function navItem(iconName: string, label: string, onClick: () => void): HTMLButtonElement & { setCount(n: number): void; setCurrent(on: boolean): void } {
  const count = el('span', { className: 'comm-nav-count' });
  const b = el('button', { type: 'button', className: 'comm-nav-item' }, icon(iconName), el('span', { className: 'comm-nav-label', textContent: label }), count);
  b.addEventListener('click', onClick);
  return Object.assign(b, {
    setCount(n: number) { count.textContent = n > 0 ? String(n) : ''; },
    setCurrent(on: boolean) { if (on) b.setAttribute('aria-current', 'page'); else b.removeAttribute('aria-current'); },
  });
}

/** Underline tabs (role tablist) for a panel: Chats | Calls | Contacts. */
export function panelTabs<V extends string>(label: string, items: { value: V; label: string }[], onChange: (value: V) => void) {
  const node = el('div', { className: 'panel-tabs comm-tabs', role: 'tablist', aria: { label } });
  let value = items[0].value;
  const buttons = items.map((item) => {
    const b = el('button', { type: 'button', className: 'panel-tab', role: 'tab', textContent: item.label, dataset: { value: item.value } });
    b.addEventListener('click', () => { set(item.value); onChange(item.value); });
    b.addEventListener('keydown', (e) => {
      const step = e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0;
      if (!step) return;
      const i = (items.findIndex((x) => x.value === value) + (document.documentElement.dir === 'rtl' ? -step : step) + items.length) % items.length;
      set(items[i].value);
      onChange(items[i].value);
      buttons[i].focus();
      e.preventDefault();
    });
    return b;
  });
  const set = (v: V) => {
    value = v;
    items.forEach((item, i) => {
      buttons[i].setAttribute('aria-selected', String(item.value === v));
      buttons[i].tabIndex = item.value === v ? 0 : -1;
    });
  };
  node.append(...buttons);
  set(value);
  return Object.assign(node, { set, value: () => value });
}

/** A round avatar with initials, coloured from the name. */
export function avatar(name: string, size: 'small' | 'large' = 'small'): HTMLElement {
  const words = name.trim().split(/[\s@._-]+/).filter(Boolean);
  const initials = (words.length > 1 ? words[0][0] + words[1][0] : (words[0] ?? '?').slice(0, 2)).toLocaleUpperCase(language);
  let hash = 0;
  for (const c of name) hash = (hash * 31 + c.codePointAt(0)!) >>> 0;
  return el('span', { className: `comm-avatar ${size} tone-${hash % 8}`, textContent: initials, aria: { hidden: 'true' } });
}

/** An empty state in the content: an icon, a line and optional actions. */
export function emptyState(iconName: string, text: string, ...actions: Child[]): HTMLElement {
  return el('div', { className: 'comm-empty' }, icon(iconName, 'icon big'), el('p', { textContent: text }), ...actions);
}

/** A form sheet with labelled rows; resolves with the form when submitted, null when cancelled. */
export function formSheet(title: string, rows: Child[], ok: string, options: { className?: string; extra?: HTMLElement[]; danger?: boolean } = {}): Promise<HTMLFormElement | null> {
  return new Promise((resolve) => {
    const okButton = el('button', { type: 'submit', className: `pill-button${options.danger ? ' danger' : ''}`, textContent: ok });
    const cancel = el('button', { type: 'button', className: 'text-button', textContent: t('common.cancel') });
    const form = el('form', { className: 'sheet-form comm-form' }, el('h2', { textContent: title }), ...rows,
      el('div', { className: 'dialog-actions' }, ...(options.extra ?? []), cancel, okButton));
    const dialog = el('dialog', { className: `comm-sheet ${options.className ?? ''}`.trim(), aria: { label: title } }, form);
    let result: HTMLFormElement | null = null;
    dialog.addEventListener('close', () => { dialog.remove(); resolve(result); });
    cancel.addEventListener('click', () => dialog.close());
    form.addEventListener('submit', (e) => {
      e.preventDefault();
      if (!form.reportValidity()) return;
      result = form;
      dialog.close();
    });
    (document.querySelector('.comm-screen:not([hidden])') ?? document.body).append(dialog);
    showSheet(dialog);
    form.querySelector<HTMLElement>('[autofocus], input:not([type="hidden"]), textarea, select')?.focus();
  });
}

/** A labelled row of a sheet form. */
export function sheetRow(label: string, control: HTMLElement): HTMLElement {
  return el('label', { className: 'sheet-row' }, el('span', { textContent: label }), control);
}

/** Reads files chosen in a file picker (multiple when asked). */
export function chooseFiles(accept: string, multiple = false): Promise<File[]> {
  return new Promise((resolve) => {
    const input = el('input', { type: 'file', accept, multiple, className: 'visually-hidden', tabIndex: -1 });
    input.addEventListener('change', () => { resolve(Array.from(input.files ?? [])); input.remove(); });
    input.addEventListener('cancel', () => { resolve([]); input.remove(); });
    document.body.append(input);
    input.click();
  });
}

export const fileBytes = async (file: File) => new Uint8Array(await file.arrayBuffer());

/** Base64 of bytes (for JSON fields such as mail attachments). */
export function base64(bytes: Uint8Array): string {
  let text = '';
  for (let i = 0; i < bytes.length; i += 0x8000) text += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(text);
}

export function fromBase64(text: string): Uint8Array {
  const raw = atob(text);
  const bytes = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i++) bytes[i] = raw.charCodeAt(i);
  return bytes;
}

/** A short date for lists: the time today, the weekday this week, else the date. */
export function shortWhen(ms: number, now = Date.now()): string {
  const d = new Date(ms);
  const today = new Date(now);
  if (d.toDateString() === today.toDateString()) return new Intl.DateTimeFormat(language, { hour: '2-digit', minute: '2-digit' }).format(d);
  if (Math.abs(now - ms) < 6 * 86_400_000) return new Intl.DateTimeFormat(language, { weekday: 'short' }).format(d);
  return new Intl.DateTimeFormat(language, { day: 'numeric', month: 'short', year: d.getFullYear() === today.getFullYear() ? undefined : 'numeric' }).format(d);
}

export const fullWhen = (ms: number) => new Intl.DateTimeFormat(language, { dateStyle: 'medium', timeStyle: 'short' }).format(new Date(ms));

/** Opens a mailto: (or other external) link the user asked for, in the same way a click on a link would. */
export function openLink(href: string) {
  const a = el('a', { href, rel: 'noopener noreferrer' });
  if (!href.startsWith('mailto:')) a.target = '_blank';
  a.click();
}

/** The privacy note under the side column. */
export function keptHere(node: HTMLElement, text = t('comm.keptHere')) {
  node.replaceChildren(icon('lock', 'icon small'), el('span', { textContent: text }));
  void persistent().then((ok) => { if (!ok) node.lastElementChild!.textContent = t('comm.notKept'); });
}
