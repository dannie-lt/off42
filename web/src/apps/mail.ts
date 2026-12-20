// EML42 on the web: a mailbox of .eml and .mbox files kept in this browser (IndexedDB) over eml42-core. A page has no
// sockets, so there is no IMAP/SMTP account here: messages come from files, are read with remote content blocked,
// searched (the core's query language: from:, is:unread, has:attachment, …), answered and forwarded; a new message
// is downloaded as .eml or handed to the computer's email app with a mailto: link.
import { el } from '../dom';
import { call, callTransferring, json } from '../engine';
import { language, t } from '../i18n';
import { icon } from '../icons';
import productNames from '../products.json';
import { type AppId, fileAppFor, openFile, screenDrop, toolSetup } from '../shell/app';
import { SEP, ask, button, dropdown, notify } from '../shell/ui';
import { MIME, bytesText, download, extension, message } from '../shell/util';
import {
  allValues, avatar, base64, chooseFiles, commScreen, deleteValue, emptyState, fileBytes, formSheet, fullWhen, getValue, keptHere,
  navItem, openLink, searchField, setValue, shortWhen, sheetRow,
} from './comm';
import { type Contact, contactsView, nameForEmail, onBookChange, suggestions, upsertContact } from './contacts';

type Address = { name: string; email: string };
type Summary = {
  id: string; messageId: string; from: Address[]; to: Address[]; cc: Address[]; subject: string; date: number; snippet: string;
  flags: { seen: boolean; flagged: boolean; answered: boolean; deleted: boolean; draft: boolean }; size: number; attachmentNames: string[];
  [key: string]: unknown;
};
type Parsed = Summary & {
  displayText: string; htmlBody: string | null; textBody: string; replyTo: Address[];
  attachments: { filename: string; mimeType: string; size: number; contentId: string; inline: boolean }[];
};
type Folder = 'inbox' | 'drafts' | 'trash';
/** One message in the browser's mailbox (`mail` store). */
type Stored = { id: string; folder: Folder; raw: Uint8Array; summary: Summary; text: string; seen: boolean; flagged: boolean; addedAt: number;
  /** For a message in the trash: where it came from. */
  from?: Folder };
type View = Folder | 'flagged' | 'contacts';
type Draft = {
  from: Address; to: Address[]; cc: Address[]; bcc: Address[]; replyTo: Address[]; subject: string; textBody: string; htmlBody: string | null;
  attachments: { filename: string; mimeType: string; dataBase64?: string; data?: number[]; size?: number }[];
  inReplyTo: string | null; references: string[]; extraHeaders: unknown[];
};

const IDENTITY = 'mail.identity';
const name = (a?: Address) => a ? a.name || a.email : '';
const people = (list: Address[]) => list.map(name).join(', ');

export function setupMail() {
  toolSetup.mail = buildMail;
}

function buildMail() {
  const id: AppId = 'mail';
  const screen = commScreen(id, 'eml');
  let messages: Stored[] = [];
  let view: View = 'inbox';
  let filter: 'all' | 'unread' | 'attachments' = 'all';
  let query = '';
  let matches: Set<string> | null = null;
  let selected = '';
  let generation = 0;

  // MARK: Side column: Compose, folders, contacts, open files
  const compose = button(t('mail.compose'), () => composeMessage(), { icon: 'pen', className: 'pill-button mail-compose' });
  const items: Record<View, ReturnType<typeof navItem>> = {
    inbox: navItem('envelope', t('mail.inbox'), () => show('inbox')),
    flagged: navItem('star', t('mail.flagged'), () => show('flagged')),
    drafts: navItem('file', t('mail.drafts'), () => show('drafts')),
    trash: navItem('trash', t('mail.trash'), () => show('trash')),
    contacts: navItem('person', t('contacts.title'), () => show('contacts')),
  };
  const open = button(t('mail.openFiles'), () => importFiles(), { icon: 'folder', className: 'outline-button mail-open' });
  screen.side.append(compose, el('nav', { className: 'comm-nav', aria: { label: t('mail.folders') } }, ...Object.values(items)), open,
    el('p', { className: 'comm-note', textContent: t('mail.webNote') }));
  keptHere(screen.privacy, t('mail.keptHere'));
  const search = searchField(t('mail.search'), (v) => { query = v; void render(); });
  screen.barMiddle.append(search);
  const identityButton = el('button', { type: 'button', className: 'icon-button mail-identity', title: t('mail.identity'),
    aria: { label: t('mail.identity') } }, icon('person'));
  identityButton.addEventListener('click', () => void editIdentity());
  screen.barEnd.append(identityButton);

  // MARK: Content: the list and the reading pane, or the address book
  const chipButtons = (['all', 'unread', 'attachments'] as const).map((value) => {
    const b = el('button', { type: 'button', role: 'radio', textContent: t(`mail.filter.${value}`), dataset: { value } });
    b.addEventListener('click', () => { filter = value; void render(); });
    return b;
  });
  const listMore = el('button', { type: 'button', className: 'icon-button', title: t('bar.more'), aria: { label: t('bar.more') } }, icon('more'));
  dropdown(listMore, () => [
    { label: t('mail.openFiles'), icon: 'folder', run: () => importFiles() },
    { label: t('mail.exportMbox'), icon: 'download', disabled: !visible().length, run: exportMbox },
    SEP,
    { label: t('mail.emptyTrash'), icon: 'trash', disabled: view !== 'trash' || !visible().length, run: emptyTrash },
  ], { alignEnd: true });
  const list = el('ul', { className: 'comm-list mail-list', aria: { label: t('mail.messages') } });
  const listPane = el('section', { className: 'mail-list-pane' },
    el('div', { className: 'comm-pane-head' }, el('div', { className: 'chips mail-chips', role: 'radiogroup', aria: { label: t('mail.show') } }, ...chipButtons), listMore),
    list);
  const reading = el('section', { className: 'mail-reading', aria: { label: t('mail.message') } });
  const mailbox = el('div', { className: 'mail-columns' }, listPane, reading);
  const contacts = contactsView({ email: (c: Contact) => composeMessage({ to: [{ name: c.name, email: c.email }] }) });
  screen.main.append(mailbox, contacts);
  onBookChange(() => { if (selected) void showMessage(selected); });

  const visible = () => {
    const inView = messages.filter((m) => view === 'flagged' ? m.flagged && m.folder !== 'trash' : m.folder === view);
    return inView.filter((m) => (filter === 'unread' ? !m.seen : filter === 'attachments' ? m.summary.attachmentNames.length > 0 : true)
      && (!matches || matches.has(m.id)))
      .sort((a, b) => (b.summary.date || b.addedAt / 1000) - (a.summary.date || a.addedAt / 1000));
  };

  function show(next: View) {
    view = next;
    selected = '';
    void render();
  }

  async function load() {
    messages = await allValues<Stored>('mail');
    await render();
  }

  async function render() {
    const run = ++generation;
    if (query) {
      const summaries = messages.map((m) => ({ ...m.summary, id: m.id, flags: { ...m.summary.flags, seen: m.seen, flagged: m.flagged } }));
      const bodies = Object.fromEntries(messages.map((m) => [m.id, m.text]));
      const ids = await json<string[]>('mailSearch', query, JSON.stringify(summaries), JSON.stringify(bodies));
      if (run !== generation) return;
      matches = new Set(ids);
    } else matches = null;
    for (const [key, item] of Object.entries(items)) item.setCurrent(key === view);
    items.inbox.setCount(messages.filter((m) => m.folder === 'inbox' && !m.seen).length);
    items.drafts.setCount(messages.filter((m) => m.folder === 'drafts').length);
    chipButtons.forEach((b) => b.setAttribute('aria-checked', String(b.dataset.value === filter)));
    mailbox.hidden = view === 'contacts';
    contacts.hidden = view !== 'contacts';
    screen.title.textContent = view === 'contacts' ? t('contacts.title') : items[view].querySelector('.comm-nav-label')!.textContent!;
    document.title = `${screen.title.textContent} — EML42`;
    if (view === 'contacts') return;
    const shown = visible();
    list.replaceChildren(...shown.map(row));
    if (!shown.length) {
      const text = query ? t('mail.noMatch', { query }) : view === 'inbox' && !messages.length ? t('mail.emptyInbox') : t('mail.emptyFolder');
      list.replaceChildren(el('li', {}, emptyState(view === 'trash' ? 'trash' : 'envelope', text,
        view === 'inbox' && !messages.length ? button(t('mail.openFiles'), () => importFiles(), { icon: 'folder', className: 'outline-button' }) : null)));
    }
    if (!shown.some((m) => m.id === selected)) selected = '';
    if (selected) await showMessage(selected);
    else reading.replaceChildren(emptyState('envelope', shown.length ? t('mail.choose') : ''));
  }

  function row(m: Stored): HTMLElement {
    const s = m.summary;
    const who = m.folder === 'drafts' ? people(s.to) || t('mail.noRecipients') : name(s.from[0]) || t('mail.unknownSender');
    const b = el('button', { type: 'button', className: `comm-row mail-row${m.seen ? '' : ' unread'}`, dataset: { id: m.id },
      aria: { current: String(m.id === selected) } },
    avatar(who),
    el('span', { className: 'comm-row-text' },
      el('span', { className: 'comm-row-line' }, el('span', { className: 'comm-row-title', textContent: who, dir: 'auto' }),
        m.flagged ? icon('star', 'icon small mail-flag') : null, s.attachmentNames.length ? icon('attach', 'icon small') : null,
        el('span', { className: 'comm-row-when', textContent: s.date ? shortWhen(s.date * 1000) : '' })),
      el('span', { className: 'mail-row-subject', textContent: s.subject || t('mail.noSubject'), dir: 'auto' }),
      el('span', { className: 'comm-row-sub', textContent: s.snippet, dir: 'auto' })));
    b.addEventListener('click', () => {
      selected = m.id;
      void render();
    });
    return el('li', {}, b);
  }

  async function update(m: Stored, change: Partial<Stored>) {
    Object.assign(m, change);
    await setValue(m.id, m, 'mail');
  }

  // MARK: Reading
  async function showMessage(messageId: string) {
    const m = messages.find((x) => x.id === messageId);
    if (!m) return;
    if (!m.seen) {
      await update(m, { seen: true });
      items.inbox.setCount(messages.filter((x) => x.folder === 'inbox' && !x.seen).length);
      list.querySelector(`[data-id="${CSS.escape(m.id)}"]`)?.classList.remove('unread');
    }
    const p = await json<Parsed>('mailParse', m.raw);
    if (selected !== messageId) return;
    const sender = p.from[0];
    const known = sender ? await nameForEmail(sender.email) : '';
    const replyAll = p.to.length + p.cc.length > 1;
    const actions = m.folder === 'drafts' ? el('div', { className: 'actions mail-actions' },
      button(t('mail.continueDraft'), () => continueDraft(m), { icon: 'pen', className: 'outline-button mail-continue' }))
      : el('div', { className: 'actions mail-actions' },
      button(t('mail.reply'), () => reply(m, 'reply'), { icon: 'undo', className: 'outline-button mail-reply' }),
      replyAll ? button(t('mail.replyAll'), () => reply(m, 'replyAll'), { icon: 'undo', className: 'outline-button mail-reply-all' }) : null,
      button(t('mail.forward'), () => reply(m, 'forward'), { icon: 'redo', className: 'outline-button mail-forward' }));
    const more = el('button', { type: 'button', className: 'icon-button mail-more', title: t('bar.more'), aria: { label: t('bar.more') } }, icon('more'));
    dropdown(more, () => [
      { label: m.flagged ? t('mail.unflag') : t('mail.flag'), icon: 'star', run: async () => { await update(m, { flagged: !m.flagged }); await render(); } },
      { label: t('mail.markUnread'), icon: 'envelope', run: async () => { await update(m, { seen: false }); selected = ''; await render(); } },
      { label: t('mail.downloadEml'), icon: 'download', run: () => download(m.raw, `${safeName(p.subject || 'message')}.eml`, 'message/rfc822') },
      ...(sender && !known ? [{ label: t('mail.addSender'), icon: 'person', run: async () => {
        await upsertContact({ name: sender.name, email: sender.email, source: 'local' });
        notify(t('mail.senderAdded', { name: name(sender) }));
      } }] : []),
      SEP,
      m.folder === 'trash'
        ? { label: t('mail.restore'), icon: 'undo', run: async () => { await update(m, { folder: m.from ?? 'inbox' }); selected = ''; await render(); } }
        : { label: t('mail.moveToTrash'), icon: 'trash', run: () => trash(m) },
      ...(m.folder === 'trash' ? [{ label: t('mail.deleteForever'), icon: 'trash', run: () => removeForever([m]) }] : []),
    ], { alignEnd: true });
    const recipients = [p.to.length ? `${t('mail.to')} ${people(p.to)}` : '', p.cc.length ? `${t('mail.cc')} ${people(p.cc)}` : ''].filter(Boolean).join(' · ');
    const head = el('header', { className: 'mail-head' },
      el('h2', { className: 'mail-subject', textContent: p.subject || t('mail.noSubject'), dir: 'auto' }),
      el('div', { className: 'mail-from' }, avatar(name(sender) || '?', 'large'),
        el('div', { className: 'comm-row-text' },
          el('span', { className: 'comm-row-title', textContent: known || name(sender) || t('mail.unknownSender'), dir: 'auto' },
            sender?.email && (known || sender.name) ? el('span', { className: 'mail-address', textContent: ` <${sender.email}>`, dir: 'ltr' }) : null),
          el('span', { className: 'comm-row-sub', textContent: [recipients, p.date ? fullWhen(p.date * 1000) : ''].filter(Boolean).join(' · '), dir: 'auto' })),
        actions, more));
    const body = await messageBody(m, p);
    const files = p.attachments.map((a, index) => ({ ...a, index })).filter((a) => !a.inline || !a.mimeType.startsWith('image/'));
    const attachments = files.length ? el('ul', { className: 'mail-attachments', aria: { label: t('mail.attachments') } },
      ...files.map((a) => attachmentCard(m, a))) : null;
    if (selected !== messageId) return;
    reading.replaceChildren(head, ...body, attachments ?? '');
  }

  function attachmentCard(m: Stored, a: Parsed['attachments'][number] & { index: number }): HTMLElement {
    const bytes = () => callTransferring<Uint8Array>('mailAttachment', m.raw.slice(), a.index);
    const app = fileAppFor(a.filename);
    const save = button(t('mail.save'), async () => download(await bytes(), a.filename || 'attachment', a.mimeType || MIME[extension(a.filename)] || 'application/octet-stream'),
      { icon: 'download', className: 'text-button' });
    const openIn = app ? button(t('mail.openIn', { app: productNames[app.id] }), async () => {
      await openFile({ name: a.filename, bytes: await bytes() }, app);
    }, { icon: 'open', className: 'text-button mail-open-in' }) : null;
    return el('li', { className: 'comm-file' }, icon('attach'),
      el('span', { className: 'comm-row-text' }, el('span', { className: 'comm-row-title', textContent: a.filename || t('mail.attachment'), dir: 'auto' }),
        el('span', { className: 'comm-row-sub', textContent: bytesText(a.size) })), save, openIn);
  }

  /** The body: the HTML part in a sandboxed frame without scripts and remote content, or the text. */
  async function messageBody(m: Stored, p: Parsed): Promise<HTMLElement[]> {
    if (!p.htmlBody) return [el('div', { className: 'mail-text', textContent: p.displayText || p.textBody, dir: 'auto' })];
    const inline = new Map<string, string>();
    for (const [index, a] of p.attachments.entries()) {
      if (!a.contentId || !a.mimeType.startsWith('image/') || a.size > 2_000_000) continue;
      const data = await callTransferring<Uint8Array>('mailAttachment', m.raw.slice(), index);
      inline.set(a.contentId.replace(/^<|>$/g, ''), `data:${a.mimeType};base64,${base64(data)}`);
    }
    const { html, blocked } = safeHtml(p.htmlBody, inline);
    const frame = el('iframe', { className: 'mail-frame', title: t('mail.message'), srcdoc: html });
    // No scripts run in the frame (no allow-scripts), so it may share the origin for its height; links open new tabs.
    frame.setAttribute('sandbox', 'allow-same-origin allow-popups allow-popups-to-escape-sandbox');
    frame.addEventListener('load', () => {
      const doc = frame.contentDocument;
      if (doc) frame.style.height = `${Math.max(120, doc.documentElement.scrollHeight)}px`;
    });
    const strip = blocked ? el('p', { className: 'mail-remote', role: 'note' }, icon('eyeOff', 'icon small'),
      el('span', { textContent: t('mail.remoteHidden') }), el('span', { className: 'muted', textContent: t('mail.remoteWeb') })) : null;
    return [strip ?? el('span', { hidden: true }), frame];
  }

  // MARK: Writing
  async function identity(): Promise<Address> {
    return (await getValue<Address>(IDENTITY)) ?? { name: '', email: '' };
  }

  async function editIdentity() {
    const me = await identity();
    const nameInput = el('input', { name: 'name', value: me.name, autocomplete: 'name' });
    const emailInput = el('input', { name: 'email', type: 'email', value: me.email, autocomplete: 'email' });
    const form = await formSheet(t('mail.identity'), [sheetRow(t('contacts.name'), nameInput), sheetRow(t('contacts.email'), emailInput),
      el('p', { className: 'save-as-note', textContent: t('mail.identityNote') })], t('contacts.save'));
    if (form) await setValue(IDENTITY, { name: nameInput.value.trim(), email: emailInput.value.trim() });
  }

  async function reply(m: Stored, kind: 'reply' | 'replyAll' | 'forward') {
    const me = await identity();
    const context = { from: me, selfAddresses: me.email ? [me.email] : [], attribution: t('mail.attribution'),
      forwardHeader: t('mail.forwardHeader'), dateText: m.summary.date ? fullWhen(m.summary.date * 1000) : '' };
    const draft = await json<Draft>('mailReply', m.raw, kind, JSON.stringify(context));
    await composeMessage(draft);
  }

  async function continueDraft(m: Stored) {
    const draft = await json<Draft>('mailDraftFromMessage', m.raw);
    await composeMessage(draft, m);
  }

  /** The compose sheet: From, To, Cc, Subject, text and attachments; Download .eml, Email app (mailto:) or Save draft. */
  async function composeMessage(start: Partial<Draft> = {}, draftRecord?: Stored) {
    const me = await identity();
    const draft: Draft = { from: me, to: [], cc: [], bcc: [], replyTo: [], subject: '', textBody: '', htmlBody: null, attachments: [],
      inReplyTo: null, references: [], extraHeaders: [], ...start };
    if (!draft.from?.email) draft.from = me;
    const addresses = (list: Address[]) => list.map((a) => (a.name ? `${a.name} <${a.email}>` : a.email)).join(', ');
    const listId = `mail-suggestions-${Date.now()}`;
    const datalist = el('datalist', { id: listId });
    const field = (key: string, label: string, value: string, type = 'text') => {
      const input = el('input', { name: key, type, value, autocomplete: 'off', aria: { label } });
      // Return in a field never sends the sheet off: the actions are chosen with their buttons.
      input.addEventListener('keydown', (e) => { if (e.key === 'Enter') e.preventDefault(); });
      if (key === 'to' || key === 'cc') {
        input.setAttribute('list', listId);
        input.addEventListener('input', async () => {
          const last = input.value.split(',').pop()!.trim();
          const prefix = input.value.slice(0, input.value.length - input.value.split(',').pop()!.length);
          const found = last.length > 0 ? await suggestions('email', last) : [];
          datalist.replaceChildren(...found.map((s) => el('option', { value: `${prefix}${prefix ? ' ' : ''}${s.value}` })));
        });
      }
      return sheetRow(label, input);
    };
    const text = el('textarea', { name: 'text', rows: 12, value: draft.textBody, className: 'mail-compose-text', aria: { label: t('mail.text') } });
    const attached = [...draft.attachments];
    const fileList = el('ul', { className: 'mail-attachments compose' });
    const drawFiles = () => fileList.replaceChildren(...attached.map((a, i) => {
      const remove = el('button', { type: 'button', className: 'icon-button', title: t('mail.removeAttachment'), aria: { label: t('mail.removeAttachment') } }, icon('close'));
      remove.addEventListener('click', () => { attached.splice(i, 1); drawFiles(); });
      return el('li', { className: 'comm-file' }, icon('attach'), el('span', { className: 'comm-row-title', textContent: a.filename, dir: 'auto' }), remove);
    }));
    drawFiles();
    const attach = button(t('mail.attach'), async () => {
      for (const file of await chooseFiles('', true)) {
        attached.push({ filename: file.name, mimeType: file.type || MIME[extension(file.name)] || 'application/octet-stream', dataBase64: base64(await fileBytes(file)) });
      }
      drawFiles();
    }, { icon: 'attach', className: 'outline-button' });
    let action = 'eml' as 'eml' | 'mailto' | 'draft';
    const mailto = el('button', { type: 'button', className: 'outline-button mail-mailto', textContent: t('mail.emailApp') });
    const saveDraft = el('button', { type: 'button', className: 'text-button mail-save-draft', textContent: t('mail.saveDraft') });
    for (const [b, kind] of [[mailto, 'mailto'], [saveDraft, 'draft']] as const) {
      b.addEventListener('click', () => { action = kind; b.closest('form')!.requestSubmit(); });
    }
    const form = await formSheet(t('mail.newMessage'), [
      datalist,
      field('from', t('mail.from'), draft.from.email ? addresses([draft.from]) : ''),
      field('to', t('mail.to'), addresses(draft.to)),
      field('cc', t('mail.cc'), addresses(draft.cc)),
      field('subject', t('mail.subject'), draft.subject),
      text, el('div', { className: 'mail-compose-files' }, attach, fileList),
      el('p', { className: 'save-as-note', textContent: t('mail.sendNote') }),
    ], t('mail.downloadEml'), { className: 'mail-compose', extra: [saveDraft, mailto] });
    if (!form) return;
    const data = new FormData(form);
    const parse = async (key: string) => json<Address[]>('mailParseAddresses', String(data.get(key) ?? ''));
    const from = (await parse('from'))[0] ?? { name: '', email: '' };
    const result: Draft = { ...draft, from, to: await parse('to'), cc: await parse('cc'), subject: String(data.get('subject') ?? ''),
      textBody: String(data.get('text') ?? ''), htmlBody: null, attachments: attached };
    if (from.email && !me.email) await setValue(IDENTITY, from);
    if (action === 'mailto') {
      const params = new URLSearchParams();
      if (result.cc.length) params.set('cc', result.cc.map((a) => a.email).join(','));
      if (result.subject) params.set('subject', result.subject);
      if (result.textBody) params.set('body', result.textBody);
      openLink(`mailto:${result.to.map((a) => encodeURIComponent(a.email)).join(',')}?${params.toString().replace(/\+/g, '%20')}`);
      if (attached.length) notify(t('mail.mailtoNoFiles'), 'warn');
      return;
    }
    const domain = from.email.split('@')[1] || 'off42.cc';
    const raw = await callTransferring<Uint8Array>('mailBuild', JSON.stringify(result), JSON.stringify({
      nowUnix: Math.floor(Date.now() / 1000), tzOffsetMinutes: -new Date().getTimezoneOffset(),
      messageId: await call<string>('mailGenerateMessageId', domain), keepBccHeader: false }));
    if (action === 'eml') download(raw, `${safeName(result.subject || t('mail.newMessage'))}.eml`, 'message/rfc822');
    await keep(raw, 'drafts', draftRecord);
    if (action === 'draft') notify(t('mail.draftSaved'));
  }

  // MARK: Files in and out
  async function keep(raw: Uint8Array, folder: Folder, replace?: Stored) {
    const summary = await json<Summary>('mailSummary', raw);
    const parsed = await json<Parsed>('mailParse', raw);
    const record: Stored = { id: replace?.id ?? crypto.randomUUID(), folder, raw, summary, text: parsed.displayText || parsed.textBody,
      seen: folder !== 'inbox', flagged: replace?.flagged ?? false, addedAt: Date.now() };
    await setValue(record.id, record, 'mail');
    messages = messages.filter((x) => x.id !== record.id).concat(record);
    await render();
    return record;
  }

  async function importFiles(files?: File[]) {
    const chosen = files ?? await chooseFiles('.eml,.mbox,.mbx,message/rfc822,application/mbox', true);
    let count = 0;
    for (const file of chosen) {
      try {
        const bytes = await fileBytes(file);
        if (/\.(mbox|mbx)$/i.test(file.name) || /^From /.test(new TextDecoder().decode(bytes.subarray(0, 5)))) {
          const total = await call<number>('mailMboxCount', bytes);
          for (let i = 0; i < total; i++) {
            await keep(await call<Uint8Array>('mailMboxMessage', bytes, i), 'inbox');
            count++;
          }
        } else {
          await keep(bytes, 'inbox');
          count++;
        }
      } catch (error) {
        notify(`${file.name}: ${message(error)}`, 'warn');
      }
    }
    if (chosen.length) {
      notify(t('mail.imported', { count }));
      view = 'inbox';
      await render();
    }
  }

  async function exportMbox() {
    const shown = visible();
    const lengths = new Uint32Array(shown.map((m) => m.raw.length));
    const joined = new Uint8Array(lengths.reduce((a, b) => a + b, 0));
    let at = 0;
    for (const m of shown) { joined.set(m.raw, at); at += m.raw.length; }
    download(await callTransferring<Uint8Array>('mailMboxJoin', joined, lengths), `${screen.title.textContent}.mbox`, 'application/mbox');
  }

  async function trash(m: Stored) {
    await update(m, { from: m.folder, folder: 'trash' });
    selected = '';
    notify(t('mail.trashed'));
    await render();
  }

  async function removeForever(list: Stored[]) {
    if (!(await ask(t('mail.deleteForeverQuestion', { count: list.length }), t('mail.deleteForever')))) return;
    for (const m of list) await deleteValue(m.id, 'mail');
    const gone = new Set(list.map((m) => m.id));
    messages = messages.filter((m) => !gone.has(m.id));
    selected = '';
    await render();
  }

  const emptyTrash = () => removeForever(messages.filter((m) => m.folder === 'trash'));

  screenDrop.mail = (files) => { void importFiles(files.filter((f) => /\.(eml|mbox|mbx)$/i.test(f.name))); };
  void load();
}

const safeName = (s: string) => s.replace(/[\\/:*?"<>|\u0000-\u001f]+/g, ' ').trim().slice(0, 80) || 'message';

/**
 * The HTML of a message made safe to show: no scripts, frames, forms or event attributes, and no remote content (the
 * page's Content-Security-Policy would block it anyway; removing it keeps the console quiet and counts what was
 * hidden). `cid:` pictures come from the message itself as data: URLs.
 */
export function safeHtml(source: string, inline: Map<string, string> = new Map()): { html: string; blocked: number } {
  const doc = new DOMParser().parseFromString(source, 'text/html');
  let blocked = 0;
  const remote = (url: string) => /^\s*(https?:|\/\/|ftp:)/i.test(url);
  doc.querySelectorAll('script, iframe, frame, frameset, object, embed, applet, link, meta, base, audio, video, source, track, svg, math, form, input, button, textarea, select')
    .forEach((n) => {
      if (n.matches('link, audio, video, source')) blocked++;
      n.remove();
    });
  doc.querySelectorAll('style').forEach((style) => {
    const css = style.textContent ?? '';
    const cleaned = css.replace(/@import[^;]*;?/gi, () => { blocked++; return ''; })
      .replace(/url\(\s*(['"]?)([^'")]*)\1\s*\)/gi, (match, _q, url) => (url.startsWith('data:') ? match : (blocked++, 'none')));
    style.textContent = cleaned;
  });
  doc.querySelectorAll<HTMLElement>('*').forEach((node) => {
    for (const attr of [...node.attributes]) {
      const n = attr.name.toLowerCase();
      if (n.startsWith('on') || n === 'srcset' || n === 'formaction' || n === 'ping') {
        if (n === 'srcset' && remote(attr.value.split(/[\s,]/)[0] ?? '')) blocked++;
        node.removeAttribute(attr.name);
      } else if (n === 'src' || n === 'background' || n === 'poster' || n === 'xlink:href') {
        const value = attr.value.trim();
        if (/^cid:/i.test(value)) {
          const data = inline.get(decodeURIComponent(value.slice(4)));
          if (data) node.setAttribute(attr.name, data);
          else node.removeAttribute(attr.name);
        } else if (!/^data:image\//i.test(value)) {
          if (remote(value)) blocked++;
          node.removeAttribute(attr.name);
        }
      } else if (n === 'style' && /url\(/i.test(attr.value)) {
        node.setAttribute('style', attr.value.replace(/url\(\s*(['"]?)([^'")]*)\1\s*\)/gi, (match, _q, url) => (url.startsWith('data:') ? match : (blocked++, 'none'))));
      } else if (n === 'href') {
        if (/^\s*(javascript|vbscript|data):/i.test(attr.value)) node.removeAttribute('href');
        else { node.setAttribute('target', '_blank'); node.setAttribute('rel', 'noopener noreferrer'); }
      }
    }
  });
  const policy = "default-src 'none'; img-src data:; style-src 'unsafe-inline'; font-src data:";
  const html = `<!doctype html><html lang="${language}"><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${policy}">`
    + `<base target="_blank"><style>body{margin:16px 20px;font:14px/1.5 system-ui,sans-serif;overflow-wrap:anywhere}img{max-width:100%;height:auto}</style>`
    + `</head><body>${doc.body.innerHTML}</body></html>`;
  return { html, blocked };
}
