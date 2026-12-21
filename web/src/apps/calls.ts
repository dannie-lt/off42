// COM42 on the web: conversations, files, presence and calls through the COM42 relay, signed in with Dannie ID
// (login.dannie.cc, OpenID Connect with PKCE — the page never sees a password). Every relay request, token form and
// link comes from com42-core (`calls*` in off42-wasm), so the web client speaks the same protocol as the Mac, iOS,
// Android and desktop apps. A call opens the relay's call page in a new tab (no frame: the call page needs its own
// camera and microphone permission). Conversations are kept in this browser (IndexedDB); the relay keeps messages
// and files only as long as its own limits say.
//
// This page has the only Content-Security-Policy of the web app that allows network connections: to the relay and to
// login.dannie.cc (scripts/tool-pages.mjs, networkOrigins). Every other app page may connect only to its own origin.
import { el } from '../dom';
import { call, callTransferring, json } from '../engine';
import { LANGUAGES, language, t } from '../i18n';
import { icon } from '../icons';
import { type AppId, screenDrop, toolPath, toolSetup } from '../shell/app';
import { SEP, ask, button, dropdown, notify } from '../shell/ui';
import { MIME, bytesText, download, extension, message } from '../shell/util';
import { contactsView, loadBook, upsertContact } from './contacts';
import {
  avatar, chooseFiles, commScreen, deleteValue, emptyState, fileBytes, formSheet, getValue, keptHere, navItem, openLink,
  saveLater, searchField, setValue, sheetRow, shortWhen,
} from './comm';

type Tokens = { accessToken: string; refreshToken: string; idToken: string; expiresAtMs: number };
type Profile = { userId: string; dnccId: string; displayName: string; callsAllowed: boolean };
type Account = { tokens: Tokens; profile: Profile };
type Room = { id: string; slug: string; title: string; kind: 'channel' | 'direct' | 'meeting' | 'saved'; participants: string[];
  /** The room's host key (the core's `hostToken` field): kept here, sent only to the relay and the call page fragment. */
  hostToken?: string; isHost?: boolean; banned?: boolean;
  /** Joined without Dannie ID: usable with a room token while signed out. */
  guest?: boolean; peerUserId?: string; lastMessagePreview?: string; lastMessageTime?: string; unreadCount?: number };
type Message = { id: string; roomId: string; sender: string; senderId?: string; body: string; timestampISO: string; createdAt?: number; isSystem: boolean;
  replyToId?: string; replyPreview?: string; attachmentName?: string; fileId?: string; fileSize?: number; deliveryStatus?: string;
  reactions?: Record<string, string[]>; deleted?: boolean };
/** A core-built relay request; `auth` says which credential it takes (README of off42-wasm). */
type Request = { method: string; path: string; body: string | null; auth: 'account' | 'room' | 'none' };
type RoomToken = { token: string; expiresAt: number; principal: string; isHost?: boolean };
type Member = { id: string; kind: string; name: string; isHost: boolean };
type Members = { isHost: boolean; hostId: string; members: Member[]; bans: { id: string; name: string; at: number }[] };
/** A relay refusal with its error code (`banned`, `rate_limited`, …). */
class RelayError extends Error {
  constructor(readonly code: string, readonly status: number, text: string) { super(text); }
}
type Person = { id: string; name: string; roomSlug: string | null; isAccount: boolean };
type Blocked = Person & { key: string; blockedAtMs: number };
type CallEvent = { id: string; eventType: string; fromUserId: string; fromName: string; roomSlug: string; audioOnly: boolean };
type LogEntry = { id: string; roomSlug: string; roomTitle: string; kind: string; person: string | null; text: string; time: string };
type Summary = { slug: string; activeCallPeers: number; messageCount: number; lastSender: string; lastBody: string; lastTime: string };

const MAX_FILE = 8 * 1024 * 1024;
/** The Dannie ID client of the OFF42 apps (realm `projects`). */
const CLIENT = 'off42';
const PKCE_KEY = 'off42.com.pkce';
const ms = (iso: string) => Date.parse(iso) || 0;

export function setupCalls() {
  toolSetup.calls = buildCalls;
}

function buildCalls() {
  const id: AppId = 'calls';
  const screen = commScreen(id, 'com');
  let account: Account | null = null;
  let rooms: Room[] = [];
  const messages = new Map<string, Message[]>();
  let blocked = '';
  let terms = '';
  let tab: 'chats' | 'calls' | 'contacts' | 'blocked' = 'chats';
  let open = '';
  let query = '';
  let relayBase = '';
  let presence = new Map<string, { online: boolean; inCall: boolean }>();
  let replyTo: Message | null = null;
  const seenEvents = new Set<string>();
  /** Messages the relay did not accept (this session; they stay `pending` in the core's terms). */
  const failed = new Set<string>();
  /** Room tokens per slug (12 h), kept for rooms joined as a guest and for the call page. */
  let roomTokens: Record<string, RoomToken> = {};
  let guestName = '';
  /** The rooms usable now: all of them with an account, else those joined as a guest. */
  const usable = () => (account ? rooms : rooms.filter((r) => r.guest));
  const myName = () => account?.profile.displayName ?? guestName;
  /** My member id in a room: the account, else the guest principal of the room token. */
  const myId = (room: Room) => account?.profile.userId ?? roomTokens[room.slug]?.principal ?? '';

  // MARK: Endpoints from the core (no remote address is written in this bundle)
  async function endpoints() {
    relayBase ||= new URL(await call<string>('callsInviteLink', '', 'x')).origin;
    const oidc = await json<{ issuer: string; authorization: string; token: string; logout: string }>('callsOidcEndpoints', '');
    return { relay: relayBase, ...oidc };
  }
  /** The one redirect address registered with Dannie ID: the English COM42 page of this site. */
  const redirectUri = () => `${location.origin}${toolPath('calls', 'en')}`;
  /** Only the COM42 page of a production build may reach the network (its CSP); elsewhere the app explains why. */
  const networkAllowed = () => !import.meta.env.PROD || document.documentElement.dataset.network === 'com42';

  // MARK: Bar and side
  const search = searchField(t('com.search'), (v) => { query = v; draw(); });
  screen.barMiddle.append(search);
  const newChat = el('button', { type: 'button', className: 'pill-button com-new' }, icon('plus'), el('span', { textContent: t('com.new') }));
  dropdown(newChat, () => [
    { label: t('com.newRoom'), icon: 'chat', disabled: !account, run: () => newRoom() },
    { label: t('com.addById'), icon: 'person', disabled: !account, run: () => addByDannieId() },
    { label: t('com.joinByLink'), icon: 'link', run: () => joinByLink() },
    { label: t('com.importChat'), icon: 'upload', run: () => importChat() },
  ]);
  const nav = {
    chats: navItem('chat', t('com.chats'), () => show('chats')),
    calls: navItem('phone', t('com.calls'), () => show('calls')),
    contacts: navItem('person', t('contacts.title'), () => show('contacts')),
    blocked: navItem('shield', t('com.blocked'), () => show('blocked')),
  };
  const me = el('div', { className: 'com-me' });
  screen.side.append(newChat, el('nav', { className: 'comm-nav', aria: { label: t('com.sections') } }, ...Object.values(nav)), me,
    el('p', { className: 'comm-note', textContent: t('com.webNote') }));
  keptHere(screen.privacy, t('com.keptHere'));

  const listPane = el('div', { className: 'comm-list-pane com-list-pane' });
  const conversation = el('section', { className: 'com-conversation', aria: { label: t('com.conversation') } });
  const incoming = el('div', { className: 'com-incoming', role: 'alertdialog', aria: { live: 'assertive', label: t('com.incoming') }, hidden: true });
  screen.main.append(incoming, listPane, conversation);
  const contacts = contactsView({ chat: (c) => void directChat(c.registeredUserId!, c.name) });

  function show(next: typeof tab) {
    tab = next;
    draw();
  }

  // MARK: Storage
  async function load() {
    account = (await getValue<Account>('com.account')) ?? null;
    rooms = (await getValue<Room[]>('com.rooms')) ?? [];
    blocked = (await getValue<string>('com.blocked')) ?? '';
    terms = (await getValue<string>('com.terms')) ?? '';
    roomTokens = (await getValue<Record<string, RoomToken>>('com.roomTokens')) ?? {};
    guestName = (await getValue<string>('com.guestName')) ?? '';
    for (const r of rooms) messages.set(r.id, (await getValue<Message[]>(`com.messages.${r.slug}`)) ?? []);
  }
  const saveRooms = () => saveLater('com.rooms', () => rooms);
  const saveMessages = (room: Room) => saveLater(`com.messages.${room.slug}`, () => messages.get(room.id) ?? []);
  const saveTokens = () => saveLater('com.roomTokens', () => roomTokens);
  const saveAccount = () => (account ? setValue('com.account', account) : deleteValue('com.account'));

  // MARK: Dannie ID sign-in (OIDC authorization code with PKCE, RFC 8252 style: the browser goes to login.dannie.cc)
  async function signIn(action: '' | 'contacts' | 'delete' = '') {
    const { issuer } = await endpoints();
    const pkce = await json<{ challenge: string; state: string; verifier: string }>('callsPkce');
    sessionStorage.setItem(PKCE_KEY, JSON.stringify({ state: pkce.state, verifier: pkce.verifier, lang: language, action }));
    const url = action === 'contacts' ? await call<string>('callsAccountContactsUrl', issuer, CLIENT, redirectUri(), pkce.state, pkce.challenge)
      : action === 'delete' ? await call<string>('callsDeleteAccountUrl', issuer, CLIENT, redirectUri(), pkce.state, pkce.challenge)
        : await call<string>('callsAuthorizeUrl', issuer, CLIENT, redirectUri(), pkce.state, pkce.challenge, '');
    location.assign(url);
  }

  /** Completes a sign-in when the page is the redirect target (`?code=…&state=…`). */
  async function completeSignIn(): Promise<boolean> {
    const params = new URLSearchParams(location.search);
    if (!params.has('state') || !(params.has('code') || params.has('error'))) return false;
    history.replaceState(null, '', location.pathname);
    const saved = JSON.parse(sessionStorage.getItem(PKCE_KEY) ?? 'null') as { state: string; verifier: string; lang: string; action: string } | null;
    sessionStorage.removeItem(PKCE_KEY);
    if (!saved || saved.state !== params.get('state')) { notify(t('com.signInFailed'), 'warn'); return true; }
    if (params.has('error')) {
      if (saved.action === 'delete' && params.get('error') === 'login_required') await signOut(false);
      else if (params.get('error') !== 'access_denied') notify(t('com.signInFailed'), 'warn');
    } else {
      try {
        const { token } = await endpoints();
        const form = await call<string>('callsCodeExchangeForm', CLIENT, params.get('code'), redirectUri(), saved.verifier);
        const response = await fetch(token, { method: 'POST', headers: { 'Content-Type': 'application/x-www-form-urlencoded' }, body: form });
        const text = await response.text();
        if (!response.ok) throw new Error(await call<string>('callsParseError', text).catch(() => text));
        await acceptTokens(text, account?.tokens);
        await afterSignIn();
        notify(t('com.signedIn', { name: account!.profile.displayName }));
      } catch (error) {
        notify(`${t('com.signInFailed')} ${message(error)}`, 'warn');
      }
    }
    // Back to the language the person started from (the redirect address is the English page).
    if (saved.lang !== language && LANGUAGES.some(([code]) => code === saved.lang)) {
      location.replace(toolPath('calls', saved.lang));
    }
    return true;
  }

  async function acceptTokens(text: string, previous?: Tokens) {
    const tokens = await json<Tokens>('callsParseTokenResponse', text, Date.now(), previous ? JSON.stringify(previous) : '');
    const claims = await call<string>('callsDecodeIdClaims', tokens.idToken);
    const profile = await json<Profile>('callsProfileFromClaims', claims, account ? JSON.stringify(account.profile) : '');
    account = { tokens, profile };
    await saveAccount();
  }

  /** Registers the account in the relay's directory (name from the token) and adds Saved Messages (never sent). */
  async function afterSignIn() {
    try {
      const user = await json<{ displayName: string }>('callsParseSyncIdentity', await build('callsRelaySyncIdentity', '', '', account!.profile.displayName));
      if (user.displayName) account!.profile.displayName = user.displayName;
    } catch (error) { notify(message(error), 'warn'); }
    await ensureSaved();
    // Room tokens of guest sessions belong to the guest, not to the account.
    roomTokens = {};
    void saveTokens();
  }

  /** The account's local Saved Messages room (its messages never go to the relay). */
  async function ensureSaved() {
    if (!account) return;
    const slug = await call<string>('callsSavedSlug', account.profile.userId);
    if (rooms.some((r) => r.slug === slug)) return;
    addRoom({ id: await call<string>('callsRoomIdForSlug', slug), slug, title: t('com.saved'), kind: 'saved', participants: [] });
    await setValue('com.rooms', rooms);
  }

  let refreshing: Promise<boolean> | null = null;
  /** A fresh access token (refreshed a minute early), or null when the session has ended. */
  async function accessToken(renew = false): Promise<string | null> {
    if (!account) return null;
    if (!renew && account.tokens.expiresAtMs - Date.now() > 60_000) return account.tokens.accessToken;
    refreshing ??= (async () => {
      try {
        const { token } = await endpoints();
        const response = await fetch(token, { method: 'POST', headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
          body: await call<string>('callsRefreshForm', CLIENT, account!.tokens.refreshToken) });
        if (response.status === 400 || response.status === 401) { await signOut(false); notify(t('com.sessionEnded'), 'warn'); return false; }
        if (!response.ok) return false;
        await acceptTokens(await response.text(), account!.tokens);
        return true;
      } catch {
        return false;
      } finally {
        refreshing = null;
      }
    })();
    return (await refreshing) && account ? account.tokens.accessToken : null;
  }

  async function signOut(tellServer = true) {
    if (tellServer && account) {
      await build('callsRelayUnlinkIdentity').catch(() => undefined);
      const { logout } = await endpoints();
      const body = await call<string>('callsLogoutForm', CLIENT, account.tokens.refreshToken);
      await fetch(logout, { method: 'POST', headers: { 'Content-Type': 'application/x-www-form-urlencoded' }, body }).catch(() => undefined);
    }
    account = null;
    roomTokens = {};
    void saveTokens();
    await saveAccount();
    draw();
  }

  // MARK: Relay
  /**
   * Sends one core-built request with the credential its `auth` asks for: `account` the Dannie ID access token,
   * `room` the access token or else this room's token, `none` the access token when signed in. A refused credential
   * is renewed and the request sent once more.
   */
  async function relay(request: Request | string): Promise<string> {
    const r: Request = typeof request === 'string' ? JSON.parse(request) : request;
    const { relay: base } = await endpoints();
    const slug = /^\/api\/room\/([^/?]+)\//.exec(r.path)?.[1] ?? '';
    const credential = async (renew: boolean): Promise<string | null> => {
      const access = await accessToken(renew);
      if (access || r.auth === 'none') return access;
      if (r.auth === 'account') throw new Error(t('com.signInFirst'));
      return roomToken(slug, renew);
    };
    const send = (bearer: string | null) => fetch(base + r.path, { method: r.method, body: r.body ?? undefined,
      headers: { ...(bearer ? { Authorization: `Bearer ${bearer}` } : {}), ...(r.body ? { 'Content-Type': 'application/json' } : {}) } });
    let response = await send(await credential(false));
    let text = await response.text();
    if (!response.ok && await call<boolean>('callsIsCredentialError', response.status, text)) {
      response = await send(await credential(true));
      text = await response.text();
    }
    if (!response.ok) {
      const code = await call<string>('callsParseError', text).catch(() => '') || String(response.status);
      throw new RelayError(code, response.status, relayMessage(code));
    }
    return text;
  }
  const relayMessage = (code: string) => (['banned', 'not_a_member', 'rate_limited', 'file_too_large', 'host_only'].includes(code)
    ? t(`com.error.${code}`) : t('com.error.other', { code }));

  /** This room's token (requested with the access token when signed in, else as the guest holding the last token). */
  async function roomToken(slug: string, renew = false): Promise<string> {
    const cached = roomTokens[slug];
    if (cached && !renew && cached.expiresAt - Date.now() > 3_600_000) return cached.token;
    const room = rooms.find((x) => x.slug === slug);
    const reply = await relay(await call<string>('callsRelayRoomToken', slug, myName(), room?.hostToken ?? '', cached?.token ?? ''));
    roomTokens[slug] = await json<RoomToken>('callsParseRoomToken', reply);
    void saveTokens();
    return roomTokens[slug].token;
  }
  const build = (name: string, ...args: unknown[]) => call<string>(name, ...args).then(relay);

  // MARK: Rooms
  function addRoom(room: Room): Room {
    const existing = rooms.find((r) => r.slug === room.slug);
    if (existing) return existing;
    rooms.unshift(room);
    messages.set(room.id, messages.get(room.id) ?? []);
    void saveRooms();
    return room;
  }

  async function newRoom() {
    if (!(await ready())) return;
    const title = el('input', { name: 'title', required: true, autofocus: true, maxLength: 80 });
    if (!(await formSheet(t('com.newRoom'), [sheetRow(t('com.roomName'), title)], t('com.create')))) return;
    const slug = await call<string>('callsNewSlug');
    // A random host key, kept only in this browser: it makes this account the room's host.
    const hostToken = await call<string>('callsNewHostToken');
    const room = addRoom({ id: await call<string>('callsRoomIdForSlug', slug), slug, title: title.value.trim(), kind: 'channel', participants: [], hostToken });
    try {
      const created = await json<{ isHost: boolean }>('callsParseCreateRoom', await build('callsRelayCreateRoom', slug, hostToken, myName(), false));
      room.isHost = created.isHost;
      void saveRooms();
    } catch (error) { notify(message(error), 'warn'); }
    select(room.slug);
  }

  /** Joins a room by its invitation link; without Dannie ID as a guest with a name (room token only). */
  async function joinByLink() {
    if (!(await ready(false))) return;
    const link = el('input', { name: 'link', required: true, autofocus: true, placeholder: await call<string>('callsInviteLink', '', 'abc-defg-hij') });
    const title = el('input', { name: 'title' });
    const name = el('input', { name: 'name', required: true, maxLength: 60, value: guestName });
    if (!(await formSheet(t('com.joinByLink'), [sheetRow(t('com.link'), link), sheetRow(t('com.roomName'), title),
      account ? null : sheetRow(t('com.yourName'), name), account ? null : el('p', { className: 'comm-note', textContent: t('com.guestNote') })],
    t('com.join'), { className: 'com-join' }))) return;
    let slug = '';
    try { slug = await call<string>('callsParseInviteSlug', link.value.trim()); } catch { notify(t('com.badLink'), 'warn'); return; }
    if (!account) { guestName = name.value.trim(); await setValue('com.guestName', guestName); }
    const room = addRoom({ id: await call<string>('callsRoomIdForSlug', slug), slug, title: title.value.trim() || slug, kind: 'channel', participants: [] });
    room.banned = false;
    if (!account) room.guest = true;
    void saveRooms();
    select(room.slug);
  }

  /** Finds a person by their exact Dannie ID and opens a direct chat (the relay answers only exact IDs). */
  async function addByDannieId() {
    if (!(await ready())) return;
    const input = el('input', { name: 'dncc', required: true, autofocus: true, placeholder: 'DN-0000000000', dir: 'ltr', autocomplete: 'off' });
    if (!(await formSheet(t('com.addById'), [sheetRow(t('com.dnccId'), input), el('p', { className: 'comm-note', textContent: t('com.dnccIdHint') })],
      t('com.find'), { className: 'com-lookup' }))) return;
    const id = await call<string>('callsNormalizeDnccId', input.value);
    if (!id) { notify(t('com.badDnccId'), 'warn'); return; }
    try {
      const found = await json<{ userId: string; dnccId: string; displayName: string } | null>('callsParseLookup', await build('callsRelayLookup', id));
      if (!found) { notify(t('com.notFound', { id }), 'warn'); return; }
      if (found.userId === account!.profile.userId) { notify(t('com.thatsYou')); return; }
      const name = found.displayName || found.dnccId;
      const book = await loadBook();
      if (!book.some((c) => c.registeredUserId === found.userId)) {
        await upsertContact({ name, registeredUserId: found.userId, username: found.dnccId, source: 'com42' });
        notify(t('com.found', { name }));
      }
      await directChat(found.userId, name);
    } catch (error) { notify(message(error), 'warn'); }
  }

  async function directChat(peerUserId: string, name: string) {
    if (!(await ready())) return;
    const slug = await call<string>('callsDirectSlug', account!.profile.userId, peerUserId);
    const room = addRoom({ id: await call<string>('callsRoomIdForSlug', slug), slug, title: name, kind: 'direct', participants: [], peerUserId });
    tab = 'chats';
    select(room.slug);
  }

  async function importChat() {
    const [file] = await chooseFiles('.json,application/json');
    if (!file) return;
    try {
      const data = await json<{ room: Room; messages: Message[] }>('callsImportJson', await file.text());
      const room = addRoom({ ...data.room, hostToken: undefined, isHost: false });
      const known = new Set((messages.get(room.id) ?? []).map((m) => m.id));
      messages.set(room.id, [...(messages.get(room.id) ?? []), ...data.messages.filter((m) => !known.has(m.id))]
        .sort((a, b) => ms(a.timestampISO) - ms(b.timestampISO)));
      void saveMessages(room);
      select(room.slug);
    } catch (error) {
      notify(`${file.name}: ${message(error)}`, 'warn');
    }
  }

  function select(slug: string) {
    open = slug;
    replyTo = null;
    tab = 'chats';
    draw();
    void poll(true);
  }

  // MARK: Terms of use (accepted once per terms version, before the first message, file, call or join)
  async function ready(needAccount = true): Promise<boolean> {
    if (!account && needAccount) { await signIn(); return false; }
    if (!(await call<boolean>('callsTermsNeedsAcceptance', terms))) return true;
    const older = terms && await call<boolean>('callsTermsAcceptedOlderVersion', terms);
    const termsLink = el('a', { href: await call<string>('callsTermsUrl', language), target: '_blank', rel: 'noopener', textContent: t('com.readTerms') });
    const agree = el('input', { type: 'checkbox', name: 'agree', required: true });
    const form = await formSheet(older ? t('com.termsChanged') : t('com.termsTitle'), [
      el('p', { className: 'comm-note', textContent: t('com.termsText') }), termsLink,
      el('label', { className: 'save-as-note com-agree' }, agree, el('span', { textContent: t('com.agree') })),
    ], t('com.accept'), { className: 'com-terms' });
    if (!form) return false;
    terms = await call<string>('callsTermsAccept', Date.now());
    await setValue('com.terms', terms);
    return true;
  }

  // MARK: Messages
  const currentRoom = () => usable().find((r) => r.slug === open);

  async function send(room: Room, body: string, file?: File) {
    if (room.banned || !(await ready(false))) return;
    const draft: Message = { id: await call<string>('callsNewMessageId'), roomId: room.id, sender: myName(),
      senderId: myId(room), body, timestampISO: new Date().toISOString(), isSystem: false, deliveryStatus: 'pending', reactions: {} };
    if (replyTo) {
      draft.replyToId = replyTo.id;
      draft.replyPreview = await call<string>('callsReplyPreview', JSON.stringify(replyTo));
      replyTo = null;
    }
    const list = messages.get(room.id) ?? [];
    list.push(draft);
    messages.set(room.id, list);
    draw();
    try {
      // Saved Messages stay in this browser: nothing of them goes to the relay.
      if (file && room.kind === 'saved') {
        throw new Error(t('com.savedNoFiles'));
      } else if (file) {
        if (file.size > MAX_FILE) throw new Error(t('com.fileTooLarge', { size: bytesText(MAX_FILE) }));
        const fileId = await call<string>('callsNewFileId');
        const bytes = await fileBytes(file);
        await relay(await callTransferring<string>('callsRelayUploadFile', room.slug, fileId, file.name,
          file.type || MIME[extension(file.name)] || 'application/octet-stream', bytes));
        Object.assign(draft, { attachmentName: file.name, fileId, fileSize: file.size });
      }
      if (room.kind !== 'saved') {
        const reply = await build('callsRelaySend', room.slug, JSON.stringify(draft), '');
        const id = await call<string>('callsParseSend', reply).catch(() => '');
        if (id) draft.id = id;
      }
      if (!draft.senderId) draft.senderId = myId(room);
      draft.deliveryStatus = 'sent';
      failed.delete(draft.id);
    } catch (error) {
      failed.add(draft.id);
      notify(message(error), 'warn');
    }
    room.lastMessagePreview = file ? file.name : body;
    room.lastMessageTime = draft.timestampISO;
    void saveMessages(room);
    void saveRooms();
    draw();
  }

  async function downloadFile(room: Room, m: Message) {
    try {
      const text = await build('callsRelayDownloadFile', room.slug, m.fileId);
      const info = await json<{ fileName: string; mimeType: string }>('callsParseDownload', text);
      download(await call<Uint8Array>('callsParseDownloadData', text), info.fileName || m.attachmentName || 'file', info.mimeType || 'application/octet-stream');
    } catch (error) {
      notify(message(error), 'warn');
    }
  }

  // MARK: Calls
  /** Opens the relay's call page for a room in a new tab and, in a direct conversation, rings the other person. */
  async function startCall(room: Room, audioOnly: boolean) {
    if (room.kind === 'saved' || room.banned || !(await ready(false))) return;
    const page = window.open('', '_blank');
    // The call page gets a room token (and the host key) in its fragment; the access token never goes into a URL.
    let token = '';
    try { token = await roomToken(room.slug); } catch (error) { page?.close(); notify(message(error), 'warn'); return; }
    const url = await call<string>('callsPageUrl', '', JSON.stringify(room), JSON.stringify({ displayName: myName(), audioOnly, autojoin: true, roomToken: token }));
    if (page) { page.opener = null; page.location.href = url; } else openLink(url);
    if (account && room.kind === 'direct' && room.peerUserId) {
      try {
        const reply = await json<{ targetOnline: boolean; targetBusy: boolean }>('callsParseCallInvite',
          await build('callsRelayCallInvite', '', account.profile.displayName, room.peerUserId, room.slug, audioOnly));
        if (reply.targetBusy) notify(t('com.busy', { name: room.title }));
        else if (!reply.targetOnline) notify(t('com.offlineRing', { name: room.title }));
      } catch (error) { notify(message(error), 'warn'); }
    }
  }

  async function scheduleCall(room: Room) {
    const draft = await json<{ title: string; start: number; minutes: number; link: string; notesTemplate: string }>('callsEventDraft', JSON.stringify(room), '', Date.now() / 1000);
    const date = el('input', { type: 'datetime-local', name: 'start', required: true,
      value: new Date(draft.start * 1000 - new Date().getTimezoneOffset() * 60_000).toISOString().slice(0, 16) });
    const minutes = el('input', { type: 'number', name: 'minutes', min: '5', max: '600', step: '5', value: String(draft.minutes) });
    if (!(await formSheet(t('com.schedule'), [sheetRow(t('com.when'), date), sheetRow(t('com.minutes'), minutes)], t('com.downloadIcs')))) return;
    const start = Math.floor(new Date(date.value).getTime() / 1000);
    const ics = await call<string>('callsEventIcs', JSON.stringify({ ...draft, start, minutes: Number(minutes.value),
      notesTemplate: t('com.joinTemplate') }), `${room.slug}-${start}@off42.cc`, Math.floor(Date.now() / 1000));
    download(ics, `${room.title || 'COM42'}.ics`, 'text/calendar');
  }

  function answer(event: CallEvent, action: 'accept' | 'decline') {
    incoming.hidden = true;
    incoming.replaceChildren();
    void build('callsRelayCallRespond', event.id, '', '', '', action, '').catch(() => undefined);
  }

  async function ring(event: CallEvent) {
    const room = addRoom({ id: await call<string>('callsRoomIdForSlug', event.roomSlug), slug: event.roomSlug, title: event.fromName || t('com.someone'),
      kind: 'direct', participants: [], peerUserId: event.fromUserId });
    const accept = button(event.audioOnly ? t('com.answerVoice') : t('com.answerVideo'), async () => {
      answer(event, 'accept');
      await startCall(room, event.audioOnly);
    }, { icon: 'phone', className: 'pill-button com-accept' });
    const decline = button(t('com.decline'), () => answer(event, 'decline'), { className: 'outline-button com-decline' });
    incoming.replaceChildren(avatar(room.title, 'large'), el('div', { className: 'com-incoming-text' },
      el('strong', { textContent: room.title, dir: 'auto' }), el('span', { textContent: event.audioOnly ? t('com.incomingVoice') : t('com.incomingVideo') })),
    decline, accept);
    incoming.hidden = false;
    accept.focus();
    if ('Notification' in window && Notification.permission === 'granted' && document.hidden) {
      new Notification(room.title, { body: event.audioOnly ? t('com.incomingVoice') : t('com.incomingVideo'), tag: event.id });
    }
  }

  // MARK: Safety: report and block
  async function report(room: Room, m?: Message) {
    const person = m ? await json<Person>('callsMessageSender', JSON.stringify(m), JSON.stringify(room), account?.profile.userId ?? '', account?.profile.displayName ?? '', '')
      : { id: room.peerUserId ?? room.slug, name: room.title, roomSlug: room.kind === 'direct' ? null : room.slug, isAccount: !!room.peerUserId };
    const reasons = await json<{ id: string; title: string }[]>('callsReportReasons');
    const reason = el('select', { name: 'reason', required: true }, ...reasons.map((r) => el('option', { value: r.id, textContent: t(`com.reason.${r.id}`) })));
    const details = el('textarea', { name: 'details', rows: 3 });
    const alsoBlock = el('input', { type: 'checkbox', name: 'block', checked: true });
    const form = await formSheet(t('com.reportTitle', { name: person.name }), [
      sheetRow(t('com.reason'), reason), sheetRow(t('com.details'), details),
      el('label', { className: 'save-as-note' }, alsoBlock, el('span', { textContent: t('com.alsoBlock') })),
      el('p', { className: 'comm-note', textContent: t('com.reportNote') }),
    ], t('com.report'), { className: 'com-report' });
    if (!form) return;
    const draft = { ...await json<Record<string, unknown>>('callsNewReport', reason.value, JSON.stringify(person), room.slug, m ? JSON.stringify(m) : ''),
      details: details.value, reporterId: account?.profile.userId ?? '', reporterAccount: account?.profile.dnccId ?? '', platform: 'COM42 Web' };
    openLink(await call<string>('callsReportMailto', JSON.stringify(draft)));
    if (alsoBlock.checked) await block(person);
  }

  async function block(person: Person) {
    blocked = await call<string>('callsBlockListBlock', blocked, JSON.stringify(person), Date.now());
    await setValue('com.blocked', blocked);
    notify(t('com.blockedPerson', { name: person.name }));
    draw();
  }

  async function unblock(key: string) {
    blocked = await call<string>('callsBlockListUnblockEntry', blocked, key);
    await setValue('com.blocked', blocked);
    draw();
  }

  // MARK: Polling while the page is visible
  let timer = 0;
  let tick = 0;
  async function poll(now = false) {
    clearTimeout(timer);
    if (!usable().length || screen.section.hidden || document.hidden || !networkAllowed()) {
      timer = window.setTimeout(poll, 5000);
      return;
    }
    tick++;
    try {
      const room = currentRoom();
      if (room && room.kind !== 'saved' && !room.banned) await pollRoom(room);
      if (account) await pollAccount(now);
    } catch (error) {
      if (error instanceof RelayError && ['banned', 'not_a_member'].includes(error.code) && currentRoom()) {
        currentRoom()!.banned = true;
        void saveRooms();
      }
      if (now) notify(message(error), 'warn');
    }
    draw();
    timer = window.setTimeout(poll, 4000);
  }

  /** Directory, calls and summaries: only for a signed-in account (a room token is refused there). */
  async function pollAccount(now: boolean) {
    if (!account) return;
    if (tick === 1 || tick % 8 === 0) {
        if (tick === 1) await build('callsRelaySyncIdentity', '', '', account.profile.displayName).catch(() => undefined);
        await build('callsRelayHeartbeat', '');
      }
      const events = await json<CallEvent[]>('callsParseEvents', await build('callsRelayEvents', '', ''));
      for (const event of events) {
        if (seenEvents.has(event.id)) continue;
        seenEvents.add(event.id);
        if (event.eventType === 'ring') {
          if (await call<boolean>('callsShouldAutoDecline', JSON.stringify(event), blocked)) answer(event, 'decline');
          else await ring(event);
        } else if (event.eventType === 'cancel' && !incoming.hidden) {
          incoming.hidden = true;
        }
      }
      if (now || tick % 3 === 0) await pollSummaries();
      if (tick % 6 === 1) await pollPresence();
  }

  async function pollRoom(room: Room) {
    const reply = await json<{ messages: Message[]; receipts: { messageId: string; status: string }[]; isHost?: boolean }>('callsParsePoll',
      await build('callsRelayPoll', room.slug), room.id);
    if (reply.isHost !== undefined && room.isHost !== reply.isHost) { room.isHost = reply.isHost; void saveRooms(); }
    const list = messages.get(room.id) ?? [];
    const byId = new Map(list.map((m) => [m.id, m]));
    const fresh: string[] = [];
    for (const m of reply.messages) {
      const known = byId.get(m.id);
      if (known) Object.assign(known, { ...m, timestampISO: known.timestampISO, deliveryStatus: known.deliveryStatus === 'read' ? 'read' : m.deliveryStatus ?? known.deliveryStatus });
      else {
        // The relay's "HH:MM" label is UTC; createdAt (ms) is the exact time it stored the message.
        if (m.createdAt) m.timestampISO = new Date(m.createdAt).toISOString();
        else if (!Date.parse(m.timestampISO)) m.timestampISO = new Date().toISOString();
        list.push(m);
        byId.set(m.id, m);
        if (m.senderId !== myId(room) && !m.isSystem) fresh.push(m.id);
      }
    }
    for (const r of reply.receipts) { const m = byId.get(r.messageId); if (m) m.deliveryStatus = r.status; }
    list.sort((a, b) => ms(a.timestampISO) - ms(b.timestampISO));
    messages.set(room.id, list);
    if (fresh.length) {
      await build('callsRelayAck', room.slug, '', JSON.stringify(fresh), 'read', false).catch(() => undefined);
      const last = list.at(-1)!;
      room.lastMessagePreview = last.attachmentName || last.body;
      room.lastMessageTime = last.timestampISO;
      void saveRooms();
    }
    room.unreadCount = 0;
    // Someone who wrote in a direct conversation becomes a contact (for a later chat or call).
    if (room.kind === 'direct' && room.peerUserId && fresh.length) {
      const book = await loadBook();
      if (!book.some((c) => c.registeredUserId === room.peerUserId)) await upsertContact({ name: room.title, registeredUserId: room.peerUserId, com42Slug: room.slug, source: 'com42' });
    }
    void saveMessages(room);
  }

  async function pollSummaries() {
    const list = rooms.filter((r) => r.kind !== 'saved' && !r.banned);
    if (!list.length) return;
    const summaries = await json<Summary[]>('callsParseRoomSummaries', await build('callsRelayRoomSummaries', JSON.stringify(list.map((r) => r.slug))));
    for (const s of summaries) {
      const room = rooms.find((r) => r.slug === s.slug);
      if (!room || !s.lastTime || ms(s.lastTime) <= ms(room.lastMessageTime ?? '')) continue;
      room.lastMessagePreview = s.lastBody;
      room.lastMessageTime = s.lastTime;
      if (room.slug !== open) room.unreadCount = (room.unreadCount ?? 0) + 1;
    }
    void saveRooms();
  }

  async function pollPresence() {
    const ids = [...new Set(rooms.map((r) => r.peerUserId).filter(Boolean))] as string[];
    if (!ids.length) return;
    const list = await json<{ userId: string; online: boolean; inCall: boolean }[]>('callsParsePresence', await build('callsRelayPresence', JSON.stringify(ids)));
    presence = new Map(list.map((p) => [p.userId, p]));
  }

  document.addEventListener('visibilitychange', () => { if (!document.hidden) void poll(); });

  // MARK: Room details: members and, for the host, remove / ban / unban
  async function roomDetails(room: Room) {
    const list = el('ul', { className: 'comm-list com-members', aria: { label: t('com.members') } });
    const bans = el('ul', { className: 'comm-list com-bans', aria: { label: t('com.bans') } });
    const bansHead = el('h3', { className: 'com-members-head', textContent: t('com.bans') });
    const act = async (action: 'callsRelayRemoveMember' | 'callsRelayBanMember' | 'callsRelayUnbanMember', who: { id: string; name: string }) => {
      const [question, ok, done] = action === 'callsRelayRemoveMember' ? ['com.removeQuestion', 'com.remove', 'com.removed']
        : action === 'callsRelayBanMember' ? ['com.banQuestion', 'com.ban', 'com.bannedMember'] : ['com.unbanQuestion', 'com.unban', 'com.unbanned'];
      if (!(await ask(t(question, { name: who.name }), t(ok).replace(/…$/, '')))) return;
      try {
        await json('callsParseRoomHostAction', await build(action, room.slug, who.id));
        notify(t(done, { name: who.name }));
      } catch (error) { notify(message(error), 'warn'); }
      await fill();
    };
    async function fill() {
      let info: Members;
      try { info = await json<Members>('callsParseMembers', await build('callsRelayMembers', room.slug)); } catch (error) {
        list.replaceChildren(el('li', { className: 'comm-note', textContent: message(error) }));
        return;
      }
      room.isHost = info.isHost;
      const me = myId(room);
      list.replaceChildren(...info.members.map((m) => el('li', { className: 'comm-row com-member', dataset: { id: m.id } }, avatar(m.name || '?'),
        el('span', { className: 'comm-row-text' }, el('span', { className: 'comm-row-title', textContent: m.name || t('com.someone'), dir: 'auto' }),
          el('span', { className: 'comm-row-sub', textContent: [m.id === me ? t('com.you') : '', m.isHost ? t('com.host') : '', m.kind === 'guest' ? t('com.guest') : '']
            .filter(Boolean).join(' · ') })),
        ...(info.isHost && m.id !== me ? [
          button(t('com.remove'), () => act('callsRelayRemoveMember', m), { className: 'text-button com-remove' }),
          button(t('com.ban'), () => act('callsRelayBanMember', m), { className: 'outline-button com-ban' })] : []))));
      bans.replaceChildren(...info.bans.map((b) => el('li', { className: 'comm-row com-banned-member', dataset: { id: b.id } }, avatar(b.name || '?'),
        el('span', { className: 'comm-row-text' }, el('span', { className: 'comm-row-title', textContent: b.name || b.id, dir: 'auto' })),
        button(t('com.unban'), () => act('callsRelayUnbanMember', { id: b.id, name: b.name || b.id }), { className: 'outline-button com-unban-member' }))));
      bans.hidden = bansHead.hidden = !info.bans.length;
    }
    void fill();
    await formSheet(t('com.roomDetailsTitle', { name: room.title }), [el('h3', { className: 'com-members-head', textContent: t('com.members') }), list, bansHead, bans],
      t('com.close'), { className: 'com-details' });
  }

  // MARK: Drawing
  function drawMe() {
    if (!account && guestName) {
      me.replaceChildren(el('div', { className: 'comm-row com-guest' }, avatar(guestName),
        el('span', { className: 'comm-row-text' }, el('span', { className: 'comm-row-title', textContent: guestName, dir: 'auto' }),
          el('span', { className: 'comm-row-sub', textContent: t('com.guest') }))),
      button(t('com.signIn'), () => signIn(), { icon: 'key', className: 'outline-button com-sign-in' }));
      return;
    }
    if (!account) {
      me.replaceChildren(button(t('com.signIn'), () => signIn(), { icon: 'key', className: 'outline-button com-sign-in' }));
      return;
    }
    const menu = el('button', { type: 'button', className: 'comm-row com-account', aria: { label: t('com.account') } },
      avatar(account.profile.displayName),
      el('span', { className: 'comm-row-text' }, el('span', { className: 'comm-row-title', textContent: account.profile.displayName, dir: 'auto' }),
        el('span', { className: 'comm-row-sub', textContent: account.profile.dnccId, dir: 'ltr' })));
    dropdown(menu, () => [
      { label: t('com.accountContacts'), icon: 'person', run: () => signIn('contacts') },
      { label: t('com.notifications'), icon: 'info', disabled: !('Notification' in window) || Notification.permission !== 'default',
        run: () => Notification.requestPermission() },
      SEP,
      { label: t('com.signOut'), icon: 'back', run: () => signOut() },
      { label: t('com.deleteAccount'), icon: 'trash', run: async () => {
        if (await ask(t('com.deleteAccountQuestion'), t('com.deleteAccount'))) await signIn('delete');
      } },
    ]);
    me.replaceChildren(menu);
  }

  function draw() {
    drawMe();
    for (const [key, item] of Object.entries(nav)) item.setCurrent(key === tab);
    nav.chats.setCount(rooms.reduce((n, r) => n + (r.unreadCount ?? 0), 0));
    screen.section.classList.toggle('com-wide', tab === 'contacts' || tab === 'blocked');
    if (!networkAllowed()) {
      screen.title.textContent = '';
      listPane.replaceChildren();
      conversation.replaceChildren(emptyState('warn', t('com.noNetwork')));
      return;
    }
    if (!account && (!usable().length || tab !== 'chats')) {
      screen.title.textContent = '';
      listPane.replaceChildren();
      conversation.replaceChildren(emptyState('chat', t('com.signedOut'),
        button(t('com.signIn'), () => signIn(), { icon: 'key', className: 'pill-button com-sign-in-main' }),
        el('p', { className: 'comm-note', textContent: t('com.signInNote') }),
        button(t('com.joinAsGuest'), () => joinByLink(), { icon: 'link', className: 'outline-button com-join-guest' })));
      return;
    }
    if (tab === 'contacts') { screen.title.textContent = t('contacts.title'); listPane.replaceChildren(); if (!contacts.isConnected) { conversation.replaceChildren(contacts); contacts.refresh(); } return; }
    if (tab === 'blocked') return void drawBlocked();
    if (tab === 'calls') return void drawCallLog();
    drawRooms();
    void drawConversation();
  }

  function drawRooms() {
    const q = query.trim().toLocaleLowerCase(language);
    const list = usable().filter((r) => !q || r.title.toLocaleLowerCase(language).includes(q) || (r.lastMessagePreview ?? '').toLocaleLowerCase(language).includes(q))
      .sort((a, b) => ms(b.lastMessageTime ?? '') - ms(a.lastMessageTime ?? ''));
    listPane.replaceChildren(list.length ? el('ul', { className: 'comm-list com-rooms', aria: { label: t('com.chats') } }, ...list.map((r) => {
      const online = r.peerUserId ? presence.get(r.peerUserId) : undefined;
      const row = el('button', { type: 'button', className: 'comm-row', dataset: { slug: r.slug }, aria: { current: String(r.slug === open) } },
        el('span', { className: 'com-avatar-wrap' }, avatar(r.title), online?.online ? el('span', { className: `com-presence${online.inCall ? ' busy' : ''}`,
          title: online.inCall ? t('com.inCall') : t('com.online') }) : null),
        el('span', { className: 'comm-row-text' },
          el('span', { className: 'comm-row-line' }, el('span', { className: 'comm-row-title', textContent: r.title, dir: 'auto' }),
            r.lastMessageTime ? el('span', { className: 'comm-row-when', textContent: shortWhen(ms(r.lastMessageTime)) }) : null),
          el('span', { className: 'comm-row-sub', textContent: r.lastMessagePreview ?? '', dir: 'auto' })),
        r.unreadCount ? el('span', { className: 'comm-nav-count', textContent: String(r.unreadCount) }) : null);
      row.addEventListener('click', () => select(r.slug));
      return el('li', {}, row);
    })) : emptyState('chat', q ? t('com.noMatch', { query }) : t('com.noChats'),
      button(t('com.newRoom'), () => newRoom(), { icon: 'plus', className: 'outline-button' })));
  }

  let drawing = 0;
  async function drawConversation() {
    const room = currentRoom();
    const turn = ++drawing;
    if (!room) {
      screen.title.textContent = '';
      conversation.replaceChildren(emptyState('chat', t('com.choose')));
      return;
    }
    screen.title.textContent = room.title;
    const visible = await json<Message[]>('callsVisibleMessages', JSON.stringify(messages.get(room.id) ?? []), JSON.stringify(room), blocked);
    const texts = await Promise.all(visible.map((m) => (m.isSystem ? call<string>('callsDisplaySystemText', m.body, language) : Promise.resolve(m.body))));
    if (turn !== drawing) return;
    const keepComposer = conversation.querySelector<HTMLElement>('.com-composer');
    const scroller = conversation.querySelector('.com-messages');
    const atEnd = !scroller || scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 40;

    const voice = el('button', { type: 'button', className: 'icon-button com-voice', title: t('com.voiceCall'), aria: { label: t('com.voiceCall') } }, icon('phone'));
    const video = el('button', { type: 'button', className: 'icon-button com-video', title: t('com.videoCall'), aria: { label: t('com.videoCall') } }, icon('movie'));
    voice.addEventListener('click', () => void startCall(room, true));
    video.addEventListener('click', () => void startCall(room, false));
    const more = el('button', { type: 'button', className: 'icon-button com-more', title: t('bar.more'), aria: { label: t('bar.more') } }, icon('more'));
    /** The room as exported: never with its host key. */
    const shared = () => JSON.stringify({ ...room, hostToken: undefined, isHost: undefined, banned: undefined });
    const saved = room.kind === 'saved';
    voice.disabled = video.disabled = saved || !!room.banned;
    dropdown(more, () => [
      ...(saved ? [] : [{ label: t('com.roomDetails'), icon: 'info', run: () => roomDetails(room) }]),
      { label: t('com.copyLink'), icon: 'link', disabled: saved || room.kind === 'direct', run: async () => {
        await navigator.clipboard.writeText(await call<string>('callsInviteLink', '', room.slug));
        notify(t('com.linkCopied'));
      } },
      { label: t('com.schedule'), icon: 'calendar', run: () => scheduleCall(room) },
      SEP,
      { label: t('com.exportJson'), icon: 'download', run: async () => download(await call<string>('callsExportJson', shared(), JSON.stringify(messages.get(room.id) ?? [])), `${room.title}.json`, 'application/json') },
      { label: t('com.exportHtml'), icon: 'download', run: async () => download(await call<string>('callsExportHtml', shared(), JSON.stringify(messages.get(room.id) ?? []), '', language), `${room.title}.html`, 'text/html') },
      { label: t('com.exportText'), icon: 'download', run: async () => download(await call<string>('callsExportText', shared(), JSON.stringify(messages.get(room.id) ?? []), '', language), `${room.title}.txt`, 'text/plain') },
      SEP,
      { label: t('com.report'), icon: 'warn', run: () => report(room) },
      ...(room.kind === 'direct' && room.peerUserId ? [{ label: t('com.block'), icon: 'shield', run: () => block({ id: room.peerUserId!, name: room.title, roomSlug: null, isAccount: true }) }] : []),
      { label: t('com.removeChat'), icon: 'trash', run: async () => {
        if (!(await ask(t('com.removeChatQuestion', { name: room.title }), t('com.removeChat')))) return;
        rooms = rooms.filter((r) => r !== room);
        messages.delete(room.id);
        await deleteValue(`com.messages.${room.slug}`);
        void saveRooms();
        open = '';
        draw();
      } },
    ], { alignEnd: true });
    const online = room.peerUserId ? presence.get(room.peerUserId) : undefined;
    const head = el('header', { className: 'com-head' }, avatar(room.title),
      el('div', { className: 'com-head-text' }, el('h2', { textContent: room.title, dir: 'auto' }),
        el('span', { className: 'comm-row-sub', textContent: room.kind === 'direct' ? (online?.inCall ? t('com.inCall') : online?.online ? t('com.online') : t('com.offline')) : t('com.room') })),
      voice, video, more);

    let lastDay = '';
    const items: HTMLElement[] = [];
    visible.forEach((m, i) => {
      const when = new Date(ms(m.timestampISO));
      const day = when.toDateString();
      if (day !== lastDay) {
        lastDay = day;
        items.push(el('li', { className: 'com-day', textContent: new Intl.DateTimeFormat(language, { dateStyle: 'medium' }).format(when) }));
      }
      if (m.isSystem) { items.push(el('li', { className: 'com-system', textContent: texts[i] })); return; }
      const mine = !!m.senderId && m.senderId === myId(room);
      const actions = el('button', { type: 'button', className: 'icon-button com-message-more', title: t('bar.more'), aria: { label: t('bar.more') } }, icon('more'));
      dropdown(actions, () => [
        { label: t('com.reply'), icon: 'undo', run: () => { replyTo = m; draw(); } },
        { label: t('com.copy'), icon: 'copy', run: () => navigator.clipboard.writeText(m.body) },
        ...(account && !mine && m.senderId && !m.senderId.startsWith('g:') && room.kind !== 'direct' ? [{ label: t('com.messagePrivately'), icon: 'chat', run: () => directChat(m.senderId!, m.sender) }] : []),
        ...(mine ? [{ label: t('com.deleteMessage'), icon: 'trash', run: async () => {
          await build('callsRelayDeleteMessage', room.slug, m.id).catch((e) => notify(message(e), 'warn'));
          messages.set(room.id, (messages.get(room.id) ?? []).filter((x) => x.id !== m.id));
          void saveMessages(room);
          draw();
        } }] : [SEP, { label: t('com.report'), icon: 'warn', run: () => report(room, m) },
          ...(m.senderId ? [{ label: t('com.block'), icon: 'shield', run: async () => block(await json<Person>('callsMessageSender', JSON.stringify(m), JSON.stringify(room), myId(room), myName(), '')) }] : [])]),
      ], { alignEnd: mine });
      const file = m.attachmentName ? el('button', { type: 'button', className: 'comm-file com-file' }, icon('file'),
        el('span', { textContent: m.attachmentName, dir: 'auto' }), m.fileSize ? el('small', { textContent: bytesText(m.fileSize) }) : null) : null;
      file?.addEventListener('click', () => void downloadFile(room, m));
      items.push(el('li', { className: `com-message${mine ? ' mine' : ''}`, dataset: { id: m.id } },
        mine ? null : el('span', { className: 'com-sender', textContent: m.sender, dir: 'auto' }),
        el('div', { className: 'com-bubble' },
          m.replyPreview ? el('blockquote', { className: 'com-quote', textContent: m.replyPreview, dir: 'auto' }) : null,
          file, m.body ? el('p', { textContent: m.body, dir: 'auto' }) : null,
          el('span', { className: 'com-meta' }, new Intl.DateTimeFormat(language, { hour: '2-digit', minute: '2-digit' }).format(when),
            mine && m.deliveryStatus ? statusMark(failed.has(m.id) ? 'failed' : m.deliveryStatus) : null)),
        actions));
    });
    const list = el('ol', { className: 'com-messages', aria: { label: t('com.messages'), live: 'polite' } }, ...items);
    if (!items.length) list.append(el('li', { className: 'com-system', textContent: t('com.noMessages') }));
    const composer = keepComposer?.dataset.slug === room.slug ? keepComposer : composerFor(room);
    const quote = composer.querySelector<HTMLElement>('.com-replying')!;
    quote.hidden = !replyTo;
    quote.querySelector('span')!.textContent = replyTo ? `${replyTo.sender}: ${replyTo.body}` : '';
    composer.querySelectorAll<HTMLButtonElement | HTMLTextAreaElement>('button, textarea').forEach((c) => (c.disabled = !!room.banned));
    // Keep the active composer mounted during polls so typing and IME composition continue.
    const content = [head, list];
    if (room.banned) content.push(el('p', { className: 'comm-note com-banned', role: 'status', textContent: t('com.error.banned') }));
    if (composer === keepComposer) {
      for (const child of Array.from(conversation.children)) if (child !== composer) child.remove();
      composer.before(...content);
    } else {
      conversation.replaceChildren(...content, composer);
    }
    list.scrollTop = atEnd ? list.scrollHeight : (scroller?.scrollTop ?? 0);
  }

  const statusMark = (status: string) => el('span', { className: `com-status ${status}`, textContent: t(`com.status.${status}`) });

  function composerFor(room: Room): HTMLElement {
    const text = el('textarea', { className: 'com-input', rows: 1, placeholder: t('com.write'), aria: { label: t('com.write') }, dir: 'auto' });
    const attach = el('button', { type: 'button', className: 'icon-button com-attach', title: t('com.attach'), aria: { label: t('com.attach') } }, icon('attach'));
    const sendButton = el('button', { type: 'submit', className: 'pill-button com-send', textContent: t('com.send') });
    const cancelReply = el('button', { type: 'button', className: 'icon-button', title: t('common.cancel'), aria: { label: t('common.cancel') } }, icon('close'));
    cancelReply.addEventListener('click', () => { replyTo = null; draw(); });
    const form = el('form', { className: 'com-composer', dataset: { slug: room.slug } },
      el('div', { className: 'com-replying', hidden: true }, icon('undo', 'icon small'), el('span', { dir: 'auto' }), cancelReply),
      el('div', { className: 'com-compose-row' }, attach, text, sendButton));
    attach.addEventListener('click', async () => { for (const f of await chooseFiles('', true)) await send(room, '', f); });
    text.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) { e.preventDefault(); form.requestSubmit(); }
    });
    form.addEventListener('submit', (e) => {
      e.preventDefault();
      const body = text.value.trim();
      if (!body) return;
      text.value = '';
      void send(room, body);
    });
    return form;
  }

  async function drawCallLog() {
    screen.title.textContent = t('com.calls');
    const all = rooms.flatMap((r) => messages.get(r.id) ?? []);
    const log = await json<LogEntry[]>('callsCallLog', JSON.stringify(rooms), JSON.stringify(all));
    const rows = await Promise.all(log.map(async (entry) => {
      const room = rooms.find((r) => r.slug === entry.roomSlug)!;
      const back = el('button', { type: 'button', className: 'icon-button', title: t('com.callBack'), aria: { label: t('com.callBack') } }, icon('phone'));
      back.addEventListener('click', () => void startCall(room, entry.kind.endsWith('Voice')));
      return el('li', { className: `comm-row com-call${entry.kind.startsWith('missed') ? ' missed' : ''}` }, avatar(entry.roomTitle),
        el('span', { className: 'comm-row-text' }, el('span', { className: 'comm-row-title', textContent: entry.roomTitle, dir: 'auto' }),
          el('span', { className: 'comm-row-sub', textContent: `${await call<string>('callsDisplaySystemText', entry.text, language)} · ${shortWhen(ms(entry.time))}` })),
        back);
    }));
    listPane.replaceChildren(rows.length ? el('ul', { className: 'comm-list com-call-log' }, ...rows) : emptyState('phone', t('com.noCalls')));
    conversation.replaceChildren(emptyState('phone', t('com.callsNote')));
  }

  async function drawBlocked() {
    screen.title.textContent = t('com.blocked');
    const people = await json<Blocked[]>('callsBlockListPeople', blocked);
    listPane.replaceChildren();
    conversation.replaceChildren(el('div', { className: 'comm-pane-head' }, el('h2', { textContent: t('com.blocked') })),
      el('p', { className: 'comm-note', textContent: t('com.blockedNote') }),
      people.length ? el('ul', { className: 'comm-list com-blocked' }, ...people.map((p) => el('li', { className: 'comm-row' }, avatar(p.name),
        el('span', { className: 'comm-row-text' }, el('span', { className: 'comm-row-title', textContent: p.name, dir: 'auto' }),
          el('span', { className: 'comm-row-sub', textContent: shortWhen(p.blockedAtMs) })),
        button(t('com.unblock'), () => unblock(p.key), { className: 'outline-button com-unblock' }))))
        : emptyState('shield', t('com.noBlocked')));
  }

  screenDrop.calls = (files) => {
    const room = currentRoom();
    if (!room || !account) return;
    void (async () => { for (const f of files) await send(room, '', f); })();
  };

  void (async () => {
    await load();
    if (networkAllowed()) await completeSignIn();
    await ensureSaved();
    draw();
    void poll();
  })();
}
