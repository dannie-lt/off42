// The shared address book of the communication apps (contacts42-core through the engine): one `contacts.json` list
// kept in this browser (IndexedDB), never uploaded. EML42 shows it as its Contacts folder and suggests addresses
// from it, COM42 as its Contacts tab (direct chats with people who use COM42). vCard 2.1/3.0/4.0 and CSV import,
// vCard and CSV export; duplicates merge.
import { el } from '../dom';
import { call, json } from '../engine';
import { t } from '../i18n';
import { icon } from '../icons';
import { SEP, button, dropdown, notify } from '../shell/ui';
import { download, message } from '../shell/util';
import { avatar, chooseFiles, emptyState, fileBytes, formSheet, getValue, saveLater, searchField, sheetRow } from './comm';

export type Contact = {
  id: string; name: string; email: string; phone: string; company: string; com42Slug: string; favorite: boolean; source: string;
  registeredUserId?: string; username?: string; extraEmails?: string[]; extraPhones?: string[]; note?: string;
  [key: string]: unknown;
};

const KEY = 'contacts';
let book: Contact[] | null = null;
const listeners = new Set<() => void>();

export async function loadBook(): Promise<Contact[]> {
  book ??= JSON.parse(await call<string>('contactsNormalize', (await getValue<string>(KEY)) ?? '[]')) as Contact[];
  return book;
}

/** Replaces the book (already normalised by the core), stores it and redraws every view of it. */
async function setBook(text: string) {
  book = JSON.parse(text) as Contact[];
  await saveLater(KEY, () => JSON.stringify(book));
  listeners.forEach((f) => f());
}

export const onBookChange = (f: () => void) => listeners.add(f);

/** Adds or updates one contact. */
export async function upsertContact(contact: Partial<Contact>): Promise<Contact> {
  const current = await loadBook();
  const id = contact.id || await call<string>('contactsNewId');
  const full = { name: '', email: '', phone: '', company: '', com42Slug: '', favorite: false, source: 'local', ...contact, id };
  await setBook(await call<string>('contactsUpsert', JSON.stringify(current), JSON.stringify(full)));
  return (await loadBook()).find((c) => c.id === id) ?? full as Contact;
}

/** Address suggestions for a field (`email`, `phone`). */
export async function suggestions(kind: 'email' | 'phone', query: string, limit = 8): Promise<{ label: string; value: string }[]> {
  const list = await json<{ name: string; email: string; phone: string; formatted: string }[]>('contactsSuggestions',
    JSON.stringify(await loadBook()), kind, query, limit);
  return list.map((s) => ({ label: s.formatted || s[kind], value: kind === 'email' ? s.formatted || s.email : s.phone }))
    .filter((s) => s.value);
}

/** The display name the book has for an address ("" when none). */
export async function nameForEmail(email: string): Promise<string> {
  return call<string>('contactsDisplayNameForEmail', JSON.stringify(await loadBook()), email);
}

/** Imports vCard or CSV files; reports how many contacts were added and updated. */
export async function importContacts(files?: File[]) {
  const chosen = files ?? await chooseFiles('.vcf,.vcard,.csv,text/vcard,text/csv', true);
  let added = 0;
  let updated = 0;
  for (const file of chosen) {
    try {
      const incoming = await call<string>('contactsParse', await fileBytes(file));
      const merged = await json<{ book: Contact[]; result: { added: number; updated: number } }>('contactsMerge',
        JSON.stringify(await loadBook()), incoming, false);
      added += merged.result.added;
      updated += merged.result.updated;
      await setBook(JSON.stringify(merged.book));
    } catch (error) {
      notify(`${file.name}: ${message(error)}`, 'warn');
    }
  }
  if (chosen.length) notify(t('contacts.imported', { added, updated }));
}

async function exportContacts(format: 'vcard' | 'csv') {
  const list = JSON.stringify(await loadBook());
  if (format === 'vcard') download(await call<string>('contactsExportVcard', list, '4.0'), 'Contacts.vcf', 'text/vcard');
  else download(await call<string>('contactsExportCsv', list, 'google'), 'Contacts.csv', 'text/csv');
}

/** The sheet that edits one contact (a new one when `contact` is undefined). */
export async function editContact(contact?: Partial<Contact>): Promise<Contact | null> {
  const field = (name: string, label: string, value = '', type = 'text') => {
    const input = el('input', { type, name, value, autocomplete: 'off', aria: { label } });
    return sheetRow(label, input);
  };
  const note = el('textarea', { name: 'note', rows: 3, value: String(contact?.note ?? ''), aria: { label: t('contacts.note') } });
  const form = await formSheet(contact?.id ? t('contacts.edit') : t('contacts.new'), [
    field('name', t('contacts.name'), contact?.name),
    field('email', t('contacts.email'), contact?.email, 'email'),
    field('phone', t('contacts.phone'), contact?.phone, 'tel'),
    field('company', t('contacts.company'), contact?.company),
    sheetRow(t('contacts.note'), note),
  ], t('contacts.save'));
  if (!form) return null;
  const data = new FormData(form);
  const value = (k: string) => String(data.get(k) ?? '').trim();
  if (!value('name') && !value('email') && !value('phone')) {
    notify(t('contacts.needsSomething'), 'warn');
    return null;
  }
  return upsertContact({ ...contact, name: value('name'), email: value('email'), phone: value('phone'), company: value('company'), note: value('note') });
}

export type ContactActions = {
  /** Writes an email (EML42). */
  email?: (contact: Contact) => void;
  /** Opens a direct chat (COM42, people with a COM42 account). */
  chat?: (contact: Contact) => void;
};

/** The address book view: search, New, Import/Export, the list and the selected contact. */
export function contactsView(actions: ContactActions = {}): HTMLElement & { refresh(): void } {
  let query = '';
  let selected = '';
  const search = searchField(t('contacts.search'), (v) => { query = v; void refresh(); });
  const add = button(t('contacts.new'), async () => {
    const c = await editContact();
    if (c) { selected = c.id; void refresh(); }
  }, { icon: 'plus', className: 'pill-button contacts-new' });
  const more = el('button', { type: 'button', className: 'icon-button contacts-more', title: t('bar.more'), aria: { label: t('bar.more') } }, icon('more'));
  dropdown(more, () => [
    { label: t('contacts.import'), icon: 'upload', run: () => importContacts() },
    SEP,
    { label: t('contacts.exportVcard'), icon: 'download', run: () => exportContacts('vcard') },
    { label: t('contacts.exportCsv'), icon: 'download', run: () => exportContacts('csv') },
    SEP,
    { label: t('contacts.mergeDuplicates'), icon: 'merge', run: mergeDuplicates },
  ], { alignEnd: true });
  const list = el('ul', { className: 'comm-list contacts-list', aria: { label: t('contacts.title') } });
  const detail = el('div', { className: 'contacts-detail' });
  const node = el('div', { className: 'contacts-view' },
    el('div', { className: 'comm-pane-head' }, search, add, more),
    el('div', { className: 'contacts-columns' }, list, detail));

  async function mergeDuplicates() {
    let current = JSON.stringify(await loadBook());
    const groups = JSON.parse(await call<string>('contactsDuplicates', current)) as unknown[];
    for (const group of groups) current = JSON.stringify((await json<{ book: Contact[] }>('contactsMergeDuplicateGroup', current, JSON.stringify(group))).book);
    await setBook(current);
    notify(t('contacts.merged', { count: groups.length }));
  }

  async function refresh() {
    const all = await loadBook();
    const shown = query ? JSON.parse(await call<string>('contactsSearch', JSON.stringify(all), query)) as Contact[] : all;
    const sorted = [...shown].sort((a, b) => (a.name || a.email).localeCompare(b.name || b.email));
    list.replaceChildren(...sorted.map((c) => {
      const row = el('button', { type: 'button', className: 'comm-row', dataset: { id: c.id }, aria: { current: String(c.id === selected) } },
        avatar(c.name || c.email || c.phone),
        el('span', { className: 'comm-row-text' }, el('span', { className: 'comm-row-title', textContent: c.name || c.email || c.phone, dir: 'auto' }),
          el('span', { className: 'comm-row-sub', textContent: [c.email, c.phone].filter(Boolean).join(' · '), dir: 'auto' })));
      row.addEventListener('click', () => { selected = c.id; void refresh(); });
      return el('li', {}, row);
    }));
    if (!all.length) list.replaceChildren(el('li', {}, emptyState('person', t('contacts.empty'),
      button(t('contacts.import'), () => importContacts(), { icon: 'upload', className: 'outline-button' }))));
    const c = all.find((x) => x.id === selected);
    detail.replaceChildren(...(c ? [contactCard(c)] : []));
    detail.hidden = !c;
  }

  function contactCard(c: Contact): HTMLElement {
    const rows: [string, string][] = [[t('contacts.email'), c.email], [t('contacts.phone'), c.phone], [t('contacts.company'), c.company],
      [t('contacts.note'), String(c.note ?? '')]];
    const buttons = [
      actions.email && c.email ? button(t('contacts.writeEmail'), () => actions.email!(c), { icon: 'envelope', className: 'outline-button' }) : null,
      actions.chat && c.registeredUserId ? button(t('contacts.message'), () => actions.chat!(c), { icon: 'chat', className: 'outline-button' }) : null,
      button(t('contacts.edit'), async () => { await editContact(c); void refresh(); }, { icon: 'pen', className: 'outline-button' }),
      button(t('contacts.delete'), async () => {
        await setBook(await call<string>('contactsDelete', JSON.stringify(await loadBook()), c.id));
        selected = '';
        void refresh();
      }, { icon: 'trash', className: 'outline-button contacts-delete' }),
    ];
    return el('article', { className: 'contact-card' },
      el('div', { className: 'contact-card-head' }, avatar(c.name || c.email, 'large'), el('h2', { textContent: c.name || c.email, dir: 'auto' })),
      el('dl', { className: 'contact-fields' }, ...rows.filter(([, v]) => v).flatMap(([k, v]) =>
        [el('dt', { textContent: k }), el('dd', { textContent: v, dir: 'auto' })])),
      el('div', { className: 'actions' }, ...buttons));
  }

  onBookChange(() => { if (node.isConnected) void refresh(); });
  void refresh();
  return Object.assign(node, { refresh: () => void refresh() });
}
