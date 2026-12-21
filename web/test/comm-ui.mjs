// The communication apps on the web (DESIGN.md, "Web: communication apps"): EML42 mail files, CAL42 local calendars,
// NOT42 walls and COM42 chats and calls. COM42 talks to a fake relay and a fake Dannie ID (Playwright routes in this
// process): nothing reaches com.off42.cc or login.dannie.cc. The fake relay takes its paths from com42-core's request
// builders, so a protocol change in the core shows up here. Run from ui.mjs.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const wasm = await import('../src/wasm/off42_wasm.js');
wasm.initSync({ module: readFileSync(new URL('../src/wasm/off42_wasm_bg.wasm', import.meta.url)) });
const RELAY = new URL(wasm.callsInviteLink('', 'x')).origin;
const OIDC = JSON.parse(wasm.callsOidcEndpoints(''));
const IDP = new URL(OIDC.issuer).origin;

const choose = async (page, click, files) => {
  const [chooser] = await Promise.all([page.waitForEvent('filechooser'), click()]);
  await chooser.setFiles(files);
};
const downloadOf = async (page, click) => {
  const [download] = await Promise.all([page.waitForEvent('download'), click()]);
  return { name: download.suggestedFilename(), text: readFileSync(await download.path(), 'utf8') };
};
const menuItem = (page, label) => page.locator(`.menu .menu-item:has(.menu-label:text-is("${label}"))`).last();
const crlf = (text) => text.replace(/\n/g, '\r\n');

// MARK: EML42

const quarterly = crlf(`From: Grace Hopper <grace@example.org>
To: Ada Lovelace <ada@example.org>, Team <team@example.org>
Subject: Quarterly plan
Date: Mon, 14 Dec 2026 09:30:00 +0000
Message-ID: <plan-1@example.org>
MIME-Version: 1.0
Content-Type: multipart/mixed; boundary="b1"

--b1
Content-Type: text/html; charset=utf-8

<html><body><p>Hello team, the <b>plan</b> is attached.</p><img src="https://tracker.example/pixel.gif"><script>parent.__ran = 1</script></body></html>
--b1
Content-Type: text/plain; name="notes.txt"
Content-Disposition: attachment; filename="notes.txt"

Budget notes
--b1--
`);
const mbox = `From grace@example.org Mon Dec 14 10:00:00 2026
${crlf(`From: Grace Hopper <grace@example.org>
To: ada@example.org
Subject: Invoice 42
Date: Mon, 14 Dec 2026 10:00:00 +0000
Message-ID: <inv-42@example.org>

Please find the invoice details below.
`)}
From linus@example.org Tue Dec 15 08:00:00 2026
${crlf(`From: Linus <linus@example.org>
To: ada@example.org
Subject: Lunch
Date: Tue, 15 Dec 2026 08:00:00 +0000
Message-ID: <lunch@example.org>

Lunch at noon?
`)}`;

export async function checkMail(page, { app, ready }) {
  await page.goto(app + 'en/mail/');
  await ready(page);
  await page.waitForSelector('#mail:not([hidden]) .mail-columns');
  assert.equal(await page.textContent('#mail .comm-code'), 'EML42');
  assert.match(await page.textContent('#mail .comm-side .comm-note'), /does not connect to a mail server/);
  // Open one .eml and one .mbox (two messages).
  await choose(page, () => page.click('#mail .mail-open'), [
    { name: 'plan.eml', mimeType: 'message/rfc822', buffer: Buffer.from(quarterly) },
    { name: 'box.mbox', mimeType: 'application/mbox', buffer: Buffer.from(mbox) },
  ]);
  await page.waitForFunction(() => document.querySelectorAll('#mail .mail-list .mail-row').length === 3);
  // Reading an HTML message: no script, no remote picture, a note that remote content is hidden.
  await page.click('#mail .mail-row:has-text("Quarterly plan")');
  await page.waitForSelector('#mail .mail-subject:text-is("Quarterly plan")');
  await page.waitForSelector('#mail .mail-remote');
  const srcdoc = await page.getAttribute('#mail .mail-frame', 'srcdoc');
  assert.ok(!srcdoc.includes('tracker.example') && !/<script/i.test(srcdoc), 'remote content and scripts are removed');
  assert.match(srcdoc, /default-src 'none'/);
  const frame = page.frameLocator('#mail .mail-frame');
  await frame.locator('text=attached').waitFor();
  assert.equal(await page.evaluate(() => window.__ran), undefined, 'the message cannot run scripts');
  // The attachment downloads with its bytes.
  const saved = await downloadOf(page, () => page.click('#mail .mail-attachments li:has-text("notes.txt") button:has-text("Save")'));
  assert.deepEqual([saved.name, saved.text.trim()], ['notes.txt', 'Budget notes']);
  // Reply all: recipients and subject come from the core, the result is an .eml download kept in Drafts.
  await page.click('#mail .mail-reply-all');
  await page.waitForSelector('dialog.mail-compose[open]');
  assert.equal(await page.inputValue('dialog.mail-compose input[name="subject"]'), 'Re: Quarterly plan');
  assert.match(await page.inputValue('dialog.mail-compose input[name="to"]'), /grace@example\.org/);
  await page.fill('dialog.mail-compose input[name="from"]', 'Ada Lovelace <ada@example.org>');
  await page.locator('dialog.mail-compose textarea[name="text"]').press('Control+Home');
  await page.keyboard.type('Thanks, looks good.\n');
  const eml = await downloadOf(page, () => page.click('dialog.mail-compose button[type="submit"]'));
  assert.match(eml.name, /\.eml$/);
  assert.match(eml.text, /In-Reply-To: <plan-1@example\.org>/);
  assert.match(eml.text, /Thanks, looks good\./);
  assert.match(eml.text, /^From: Ada Lovelace <ada@example\.org>/m);
  await page.waitForFunction(() => document.querySelector('#mail .comm-nav-item:nth-child(3) .comm-nav-count')?.textContent === '1');
  // Search finds the invoice by its body text.
  await page.fill('#mail .comm-search input', 'invoice details');
  await page.waitForFunction(() => document.querySelectorAll('#mail .mail-list .mail-row').length === 1);
  assert.match(await page.textContent('#mail .mail-list'), /Invoice 42/);
  await page.fill('#mail .comm-search input', '');
  await page.waitForFunction(() => document.querySelectorAll('#mail .mail-list .mail-row').length === 3);
  // The sender becomes a contact; the contact list exports a vCard.
  await page.click('#mail .mail-row:has-text("Lunch")');
  await page.click('#mail .mail-more');
  await menuItem(page, 'Add sender to contacts').click();
  await page.waitForSelector('#snackbar:has-text("Linus was added to contacts.")');
  await page.click('#mail .comm-nav-item:has-text("Contacts")');
  await page.waitForSelector('#mail .contacts-list .comm-row:has-text("Linus")');
  await page.click('#mail .contacts-more');
  const card = await downloadOf(page, () => menuItem(page, 'Export vCard').click());
  assert.match(card.text, /BEGIN:VCARD[\s\S]*linus@example\.org[\s\S]*END:VCARD/);
  // Move to Trash, then the inbox keeps two after a reload (IndexedDB).
  await page.click('#mail .comm-nav-item:has-text("Inbox")');
  await page.click('#mail .mail-row:has-text("Lunch")');
  await page.click('#mail .mail-more');
  await menuItem(page, 'Move to Trash').click();
  await page.waitForFunction(() => document.querySelectorAll('#mail .mail-list .mail-row').length === 2);
  await page.reload();
  await ready(page);
  await page.waitForFunction(() => document.querySelectorAll('#mail .mail-list .mail-row').length === 2);
  await page.click('#mail .comm-nav-item:has-text("Trash")');
  await page.waitForSelector('#mail .mail-row:has-text("Lunch")');
}

// MARK: CAL42

const dentist = crlf(`BEGIN:VCALENDAR
VERSION:2.0
PRODID:-//test//EN
BEGIN:VEVENT
UID:dentist-1@example.org
DTSTAMP:20261201T000000Z
DTSTART:20270115T140000Z
DTEND:20270115T150000Z
SUMMARY:Dentist
END:VEVENT
END:VCALENDAR
`);

export async function checkCalendar(page, { app, ready }) {
  await page.goto(app + 'en/calendar/');
  await ready(page);
  await page.waitForSelector('#calendar:not([hidden]) .cal-grid .cal-day-column');
  assert.equal(await page.locator('#calendar .cal-day-column').count(), 7, 'the week view');
  assert.deepEqual(await page.locator('#calendar .cal-calendar label span').allTextContents(), ['Work', 'Meetings', 'Personal', 'Family']);
  // A weekly event through the event sheet.
  await page.click('#calendar .cal-new');
  await page.waitForSelector('dialog.cal-event-sheet[open]');
  await page.fill('dialog.cal-event-sheet input[name="title"]', 'Standup');
  await page.fill('dialog.cal-event-sheet input[name="startTime"]', '09:00');
  await page.fill('dialog.cal-event-sheet input[name="endTime"]', '09:30');
  await page.selectOption('dialog.cal-event-sheet select[name="repeat"]', 'WEEKLY');
  await page.selectOption('dialog.cal-event-sheet select[name="alert"]', '10');
  await page.click('dialog.cal-event-sheet button[type="submit"]');
  await page.waitForSelector('#calendar .cal-event:has-text("Standup")');
  assert.match(await page.textContent('#calendar .cal-event:has-text("Standup")'), /09:00/);
  // Undo removes it, Redo brings it back.
  await page.click('#calendar .cal-undo');
  await page.waitForSelector('#calendar .cal-event:has-text("Standup")', { state: 'detached' });
  await page.click('#calendar .cal-redo');
  await page.waitForSelector('#calendar .cal-event:has-text("Standup")');
  // The month shows every week's occurrence.
  await page.click('#calendar .cal-views button:text-is("Month")');
  await page.waitForSelector('#calendar .cal-month');
  await page.waitForSelector('#calendar .cal-month-cell.today .cal-chip:has-text("Standup")');
  await page.click('#calendar .cal-next');
  await page.waitForFunction(() => document.querySelectorAll('#calendar .cal-month-cell:not(.other) .cal-chip').length >= 4);
  assert.ok(await page.locator('#calendar .cal-month-cell:not(.other) .cal-chip:has-text("Standup")').count() >= 4, 'every week of the next month');
  // Export, then import an .ics file: the view moves to the imported event.
  const ics = await downloadOf(page, () => page.click('#calendar .cal-export'));
  assert.match(ics.text, /SUMMARY:Standup[\s\S]*RRULE:FREQ=WEEKLY|RRULE:FREQ=WEEKLY[\s\S]*SUMMARY:Standup/);
  assert.match(ics.text, /BEGIN:VALARM[\s\S]*TRIGGER:-PT10M/);
  await choose(page, () => page.click('#calendar .cal-import'), [{ name: 'dentist.ics', mimeType: 'text/calendar', buffer: Buffer.from(dentist) }]);
  await page.waitForSelector('#snackbar:has-text("dentist.ics: 1 added")');
  await page.waitForSelector('#calendar .cal-chip:has-text("Dentist")');
  assert.match(await page.textContent('#calendar .comm-title'), /January 2027/);
  // Kept after a reload.
  await page.reload();
  await ready(page);
  await page.waitForSelector('#calendar .cal-event:has-text("Standup")');
}

// MARK: NOT42

export async function checkNotes(page, { app, ready }) {
  await page.goto(app + 'en/notes/');
  await ready(page);
  await page.waitForSelector('#notes:not([hidden]) .notes-board');
  assert.match(await page.textContent('#notes .comm-title'), /My Wall/);
  await page.click('#notes .notes-new');
  await page.waitForSelector('#notes .notes-editor:not([hidden]) .notes-title');
  await page.fill('#notes .notes-title', 'Groceries');
  await page.press('#notes .notes-title', 'Tab');
  await page.waitForSelector('#notes .notes-card:has(h3:text-is("Groceries"))');
  await page.fill('#notes .notes-text', '# Groceries\n\n- [ ] milk\n- [ ] eggs #shopping\n');
  await page.waitForFunction(() => document.querySelectorAll('#notes .notes-tasks input[type="checkbox"]').length === 2);
  await page.locator('#notes .notes-tasks input[type="checkbox"]').first().check();
  await page.waitForSelector('#notes .notes-card:has-text("1 of 2 done")');
  await page.waitForSelector('#notes .notes-tags button:text-is("#shopping")');
  // Drag the card on the wall.
  const card = page.locator('#notes .notes-card:has(h3:text-is("Groceries"))');
  const before = await card.boundingBox();
  await page.mouse.move(before.x + 40, before.y + 20);
  await page.mouse.down();
  await page.mouse.move(before.x + 140, before.y + 80, { steps: 6 });
  await page.mouse.up();
  await page.waitForFunction((x) => {
    const c = [...document.querySelectorAll('#notes .notes-card')].find((n) => n.querySelector('h3')?.textContent === 'Groceries');
    return c && c.getBoundingClientRect().x > x + 60;
  }, before.x);
  // Second note, list view and search.
  await page.click('#notes .notes-strip [data-tool="bulletList"]');
  await page.waitForFunction(() => document.querySelectorAll('#notes .notes-card').length === 2);
  await page.click('#notes .notes-views button:text-is("List")');
  await page.waitForFunction(() => document.querySelectorAll('#notes .notes-list .notes-row').length === 2);
  await page.fill('#notes .comm-search input', 'eggs');
  await page.waitForFunction(() => document.querySelectorAll('#notes .notes-list .notes-row').length === 1);
  await page.fill('#notes .comm-search input', '');
  // Export the wall as a NOT42 archive.
  await page.click('#notes .notes-export');
  const [archive] = await Promise.all([page.waitForEvent('download'), menuItem(page, 'Export this wall (.zip)').click()]);
  assert.match(archive.suggestedFilename(), /\.zip$/);
  // Kept after a reload; delete moves to the trash and restore brings it back.
  await page.waitForSelector('#notes .comm-state:text-is("Saved")');
  await page.reload();
  await ready(page);
  await page.waitForSelector('#notes .notes-card:has(h3:text-is("Groceries")):has-text("1 of 2 done")');
  await card.click();
  await page.click('#notes .notes-editor-head .icon-button[aria-label="More"]');
  await menuItem(page, 'Move to Trash').click();
  await page.waitForFunction(() => document.querySelectorAll('#notes .notes-card').length === 1);
  await page.click('#notes .comm-nav-item:has-text("Trash")');
  await page.click('#notes .notes-trashed button:has-text("Restore")');
  await page.click('#notes .comm-nav-item:has-text("My Wall")');
  await page.waitForFunction(() => document.querySelectorAll('#notes .notes-card').length === 2);
}

// MARK: COM42 with a fake relay and a fake Dannie ID

/** Path patterns of the relay API, from the core's request builders (sentinels become capture groups), with the
 *  credential each request declares (`auth`). */
function relayRoutes() {
  const r = (json) => JSON.parse(json);
  const pattern = (path) => new RegExp('^' + path.replace(/[.*+?^${}()|[\]\\]/g, '\\$&').replace(/__[A-Z]__/g, '([^/?&]*)') + '$');
  const message = JSON.stringify({ id: 'm', roomId: 'r', sender: 's', body: 'b', timestampISO: '', isSystem: false });
  const list = {
    heartbeat: r(wasm.callsRelayHeartbeat('')), sync: r(wasm.callsRelaySyncIdentity('', '', 'N')), unlink: r(wasm.callsRelayUnlinkIdentity()),
    lookup: r(wasm.callsRelayLookup('DN-1234567890')), events: r(wasm.callsRelayEvents('', '')), presence: r(wasm.callsRelayPresence('[]')),
    invite: r(wasm.callsRelayCallInvite('', 'b', 'c', 'd', false)), respond: r(wasm.callsRelayCallRespond('a', '', '', '', 'decline', '')),
    summaries: r(wasm.callsRelayRoomSummaries('[]')), token: r(wasm.callsRelayRoomToken('__S__', 'n', '', '')),
    create: r(wasm.callsRelayCreateRoom('__S__', 'h', 'n', false)), send: r(wasm.callsRelaySend('__S__', message, '')),
    file: r(wasm.callsRelayUploadFile('__S__', 'f', 'n', 't', new Uint8Array([1]))), download: r(wasm.callsRelayDownloadFile('__S__', '__F__')),
    poll: r(wasm.callsRelayPoll('__S__')), ack: r(wasm.callsRelayAck('__S__', '', '[]', 'read', false)),
    remove: r(wasm.callsRelayDeleteMessage('__S__', 'm')), members: r(wasm.callsRelayMembers('__S__')),
    kick: r(wasm.callsRelayRemoveMember('__S__', 'x')), ban: r(wasm.callsRelayBanMember('__S__', 'x')), unban: r(wasm.callsRelayUnbanMember('__S__', 'x')),
  };
  return Object.entries(list).map(([name, req]) => ({ name, method: req.method, auth: req.auth,
    re: pattern(req.path.replace('lookup?q=DN-1234567890', 'lookup?q=__Q__')) }));
}

const b64url = (o) => Buffer.from(JSON.stringify(o)).toString('base64url');
const idToken = b64url({ alg: 'none' }) + '.' + b64url({ sub: 'u-ada', dncc_id: 'DN-1234567891', name: 'Ada Lovelace', exp: 4102444800 }) + '.sig';

/**
 * The fake services under the rules of the reworked relay (server/com42-relay/API.md): a Dannie ID access token
 * (`access-N`) or a room token (`rt1.…`, one room) in `Authorization: Bearer`; account endpoints refuse room tokens
 * (401 `account_required`); the sender comes from the credential; the host (the creator with a host key) can remove,
 * ban and unban; banned callers get 403 `banned`. The IdP signs Ada in and refreshes tokens.
 */
export function fakeServices() {
  const routes = relayRoutes();
  const state = { calls: [], rooms: new Map(), events: [], files: new Map(), tokens: [], logout: 0, authorize: [],
    expired: new Set(), roomTokens: new Map(), guests: 0, issued: 0 };
  const cors = (origin) => ({ 'access-control-allow-origin': origin ?? '*', 'access-control-allow-headers': 'Authorization, Content-Type',
    'access-control-allow-methods': 'GET, POST, OPTIONS', vary: 'Origin' });
  const room = (slug) => {
    if (!state.rooms.has(slug)) state.rooms.set(slug, { messages: [], members: new Map(), bans: new Map(), host: '', hostKey: '' });
    return state.rooms.get(slug);
  };
  const ada = { id: 'u-ada', name: 'Ada Lovelace', kind: 'user' };
  const issue = (slug, who) => {
    const token = `rt1.${Buffer.from(slug).toString('base64url')}.${++state.issued}`;
    state.roomTokens.set(token, { slug, ...who });
    return { ok: true, token, expiresAt: Date.now() + 12 * 3_600_000, principal: who.id, isHost: room(slug).host === who.id };
  };
  async function handle(route) {
    const request = route.request();
    const url = new URL(request.url());
    const headers = cors(request.headers().origin);
    if (request.method() === 'OPTIONS') return route.fulfill({ status: 204, headers });
    const json = (body, status = 200) => route.fulfill({ status, headers: { ...headers, 'content-type': 'application/json' }, body: JSON.stringify(body) });
    const fail = (status, error) => json({ ok: false, error }, status);
    if (url.origin === IDP) {
      if (url.href.startsWith(OIDC.authorization)) {
        state.authorize.push(Object.fromEntries(url.searchParams));
        const back = new URL(url.searchParams.get('redirect_uri'));
        back.searchParams.set('code', 'code-1');
        back.searchParams.set('state', url.searchParams.get('state'));
        return route.fulfill({ status: 302, headers: { location: back.href } });
      }
      if (url.href === OIDC.token) {
        const form = new URLSearchParams(request.postData() ?? '');
        state.tokens.push(Object.fromEntries(form));
        return json({ access_token: 'access-' + state.tokens.length, refresh_token: 'refresh-1', id_token: idToken, expires_in: 300, token_type: 'Bearer' });
      }
      if (url.href === OIDC.logout) { state.logout++; return route.fulfill({ status: 204, headers }); }
      return fail(404, 'not_found');
    }
    const path = url.pathname + url.search;
    const hit = routes.map((r) => ({ ...r, m: r.method === request.method() && path.match(r.re) })).find((r) => r.m);
    const body = request.postData() ? JSON.parse(request.postData()) : {};
    const bearer = /^Bearer (.+)$/.exec(request.headers().authorization ?? '')?.[1] ?? '';
    const call = { name: hit?.name ?? 'unknown', path, body, bearer, auth: hit?.auth, status: 200 };
    state.calls.push(call);
    const reply = (b, status = 200) => { call.status = status; return json(b, status); };
    const refuse = (status, error) => { call.status = status; call.error = error; return fail(status, error); };
    if (!hit) return refuse(404, 'not_found');
    // Who is calling.
    let who = null;
    if (/^access-\d+$/.test(bearer)) {
      if (state.expired.has(bearer)) return refuse(401, 'token_expired');
      who = { ...ada, account: true };
    } else if (bearer.startsWith('rt1.')) {
      const t = state.roomTokens.get(bearer);
      if (!t) return refuse(401, 'invalid_token');
      if (hit.auth === 'account') return refuse(401, 'account_required');
      who = { ...t, room: true };
    } else if (bearer) return refuse(401, 'invalid_token');
    const slug = hit.m[1];
    if (hit.auth === 'account' && !who) return refuse(401, 'missing_token');
    if (hit.name === 'token') {
      const r = room(slug);
      if (who?.account) { if (r.bans.has(ada.id)) return refuse(403, 'banned'); return reply(issue(slug, ada)); }
      const previous = state.roomTokens.get(body.roomToken ?? '');
      const guest = previous?.slug === slug ? { id: previous.id, name: previous.name, kind: previous.kind }
        : { id: `g:${++state.guests}`, name: body.name || 'Guest', kind: 'guest' };
      if (r.bans.has(guest.id)) return refuse(403, 'banned');
      return reply(issue(slug, guest));
    }
    if (hit.auth === 'room') {
      if (!who) return refuse(401, 'missing_token');
      if (who.room && who.slug !== slug) return refuse(403, 'wrong_room');
      const r = room(slug);
      if (r.bans.has(who.id)) return refuse(403, 'banned');
      r.members.set(who.id, { id: who.id, name: who.name, kind: who.kind });
    }
    const r = slug ? room(slug) : null;
    switch (hit.name) {
      case 'sync': return reply({ ok: true, user: { userId: ada.id, dnccId: 'DN-1234567891', displayName: ada.name } });
      case 'unlink': return reply({ ok: true, removed: true });
      case 'lookup': {
        const q = decodeURIComponent(hit.m[1]);
        return reply({ ok: true, matches: q === 'DN-1234567890' ? [{ userId: 'u-bob', dnccId: q, displayName: 'Bob', online: true }] : [] });
      }
      case 'events': return reply({ ok: true, events: state.events.splice(0) });
      case 'presence': return reply({ ok: true, presence: Object.fromEntries((body.userIds ?? []).map((id) => [id, { online: id === 'u-bob', inCall: false }])) });
      case 'invite': return reply({ ok: true, callId: 'call-1', targetOnline: true, targetBusy: false });
      case 'summaries': return reply({ ok: true, summaries: {} });
      case 'create':
        if (!r.host) { r.host = who.id; r.hostKey = body.hostKey; }
        return reply({ ok: true, isHost: r.host === who.id, waitingRoom: false });
      case 'send': {
        if (body.userId || body.senderId) return refuse(400, 'identity_in_body');
        const id = body.id || 'srv-' + (r.messages.length + 1);
        // The sender is the credential's; the relay gives only the time of day.
        r.messages.push({ id, sender: who.name, senderId: who.id, senderKind: who.kind, body: body.body ?? '', timestampISO: '10:00',
          createdAt: Date.now(), isSystem: false, attachmentName: body.attachmentName, fileId: body.fileId, reactions: {} });
        return reply({ ok: true, message: r.messages.at(-1) });
      }
      case 'file': state.files.set(body.fileId, body); return reply({ ok: true, fileId: body.fileId, sizeBytes: Buffer.from(body.dataBase64, 'base64').length });
      case 'download': {
        const f = state.files.get(hit.m[2]);
        return f ? reply({ ok: true, fileId: f.fileId, fileName: f.fileName, mimeType: f.mimeType, dataBase64: f.dataBase64 }) : refuse(404, 'not_found');
      }
      case 'poll': return reply({ ok: true, status: 'chat', activeCallPeers: 0, messages: r.messages, receipts: {}, closed: false, isHost: r.host === who.id });
      case 'members': return reply({ ok: true, isHost: r.host === who.id, hostId: r.host,
        members: [...r.members.values()].map((m) => ({ ...m, isHost: m.id === r.host })),
        bans: r.host === who.id ? [...r.bans.values()] : [] });
      case 'kick': case 'ban': case 'unban': {
        if (r.host !== who.id) return refuse(403, 'host_only');
        const target = body.target;
        if (hit.name === 'unban') { r.bans.delete(target); return reply({ ok: true }); }
        const member = r.members.get(target);
        if (!member) return refuse(400, 'unknown_target');
        r.members.delete(target);
        if (hit.name === 'ban') { r.bans.set(target, { id: target, name: member.name, at: Date.now() }); return reply({ ok: true, banned: target, waitingRoom: true }); }
        return reply({ ok: true, removed: target });
      }
      default: return reply({ ok: true });
    }
  }
  return { state, handle };
}

/** A browser context whose only way out is the two fakes; window.open and link clicks are recorded. */
async function fakeContext(browser, origin, services, foreign) {
  const context = await browser.newContext({ acceptDownloads: true, viewport: { width: 1440, height: 900 } });
  await context.route((url) => !url.href.startsWith(origin), (route) => {
    const url = new URL(route.request().url());
    if (url.origin === RELAY || url.origin === IDP) return services.handle(route);
    if (!/^(data|blob|about):/.test(url.href)) foreign.push(url.href);
    return route.abort();
  });
  await context.addInitScript(() => {
    window.__opened = [];
    window.__links = [];
    window.open = (url) => {
      if (url) window.__opened.push(url);
      return { opener: null, close() {}, location: { set href(v) { window.__opened.push(v); } } };
    };
    const click = HTMLAnchorElement.prototype.click;
    HTMLAnchorElement.prototype.click = function () {
      if (this.href.startsWith('mailto:') || this.target === '_blank') { window.__links.push(this.href); return; }
      return click.call(this);
    };
  });
  return context;
}

export async function checkCalls(browser, { app, origin, ready, foreign, errors }) {
  const services = fakeServices();
  const context = await fakeContext(browser, origin, services, foreign);
  const page = await context.newPage();
  page.on('pageerror', (error) => errors.push(error.message));
  // The one deliberate policy violation below (the mail page trying the relay) is expected in the console, and so
  // are the relay's refusals the scenario provokes (a banned guest, an expired token).
  let probing = false;
  const expected = (text) => (probing && /Content Security Policy/.test(text)) || /Failed to load resource: the server responded with a status of (401|403)/.test(text);
  page.on('console', (msg) => msg.type() === 'error' && !expected(msg.text()) && errors.push(msg.text()));
  const calls = (name) => services.state.calls.filter((c) => c.name === name);
  try {
    // The COM42 page carries its own policy; signed out it offers Dannie ID sign-in only (no password field).
    const response = await page.goto(app + 'de/calls/');
    assert.match(response.headers()['content-security-policy'], /connect-src 'self' https:\/\/com\.off42\.cc https:\/\/login\.dannie\.cc/);
    await ready(page);
    assert.equal(await page.getAttribute('html', 'data-network'), 'com42');
    await page.waitForSelector('#calls .com-sign-in-main');
    assert.equal(await page.locator('#calls input[type="password"]').count(), 0);
    // Sign in: PKCE to the authorization endpoint, back to the one registered address (English page), then the language.
    await page.click('#calls .com-sign-in-main');
    await page.waitForURL(/\/app\/de\/calls\/$/);
    await ready(page);
    await page.waitForSelector('#calls .com-account:has-text("Ada Lovelace")');
    const auth = services.state.authorize[0];
    assert.equal(auth.client_id, 'off42');
    assert.equal(auth.code_challenge_method, 'S256');
    assert.equal(auth.redirect_uri, `${origin}/app/en/calls/`);
    assert.equal(services.state.tokens[0].grant_type, 'authorization_code');
    assert.equal(services.state.tokens[0].redirect_uri, `${origin}/app/en/calls/`);
    assert.ok(services.state.tokens[0].code_verifier?.length >= 43, 'the PKCE verifier is sent with the code');
    await page.goto(app + 'en/calls/');
    await ready(page);
    await page.waitForSelector('#calls .com-account:has-text("DN-1234567891")');
    // After sign-in the account is in the relay's directory (name only in the body) and Saved Messages exist locally.
    assert.deepEqual(calls('sync')[0].body, { displayName: 'Ada Lovelace' });
    assert.equal(calls('sync')[0].bearer, 'access-1');
    await page.waitForSelector('#calls .com-rooms .comm-row:has-text("Saved Messages")');
    // A new room: the terms of use come first.
    await page.click('#calls .com-new');
    await menuItem(page, 'New room').click();
    await page.waitForSelector('dialog.com-terms[open]');
    assert.equal(await page.getAttribute('dialog.com-terms a', 'href'), 'https://off42.cc/en/terms/');
    await page.click('dialog.com-terms button[type="submit"]');
    assert.equal(await page.locator('dialog.com-terms[open]').count(), 1, 'the terms need the checkbox');
    await page.check('dialog.com-terms input[name="agree"]');
    await page.click('dialog.com-terms button[type="submit"]');
    await page.fill('dialog.comm-sheet[open] input[name="title"]', 'Team');
    await page.click('dialog.comm-sheet[open] button[type="submit"]');
    await page.waitForSelector('#calls .com-head h2:text-is("Team")');
    assert.equal(calls('create').length, 1);
    const slug = calls('create')[0].path.split('/')[3];
    const hostKey = calls('create')[0].body.hostKey;
    assert.ok(hostKey?.length >= 16, 'a random host key');
    assert.equal(calls('create')[0].bearer, 'access-1');
    // Send a message and a file through the relay, with the account's bearer token.
    await page.fill('#calls .com-input', 'hello team');
    // A relay refresh while typing must not steal focus or drop the draft.
    const priorList = await page.waitForSelector('#calls .com-messages');
    await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
    await page.waitForFunction((list) => !list.isConnected, priorList, { timeout: 10_000 });
    await priorList.dispose();
    assert.ok(await page.locator('#calls .com-input').evaluate((field) => document.activeElement === field));
    assert.equal(await page.inputValue('#calls .com-input'), 'hello team');
    await page.keyboard.press('Enter');
    await page.waitForSelector('#calls .com-message.mine:has-text("hello team") .com-status:text-is("Sent")');
    assert.equal(calls('send')[0].body.body, 'hello team');
    assert.equal(calls('send')[0].bearer, 'access-1');
    assert.ok(!('userId' in calls('send')[0].body) && !('senderId' in calls('send')[0].body), 'the sender comes from the credential');
    await choose(page, () => page.click('#calls .com-attach'), [{ name: 'agenda.txt', mimeType: 'text/plain', buffer: Buffer.from('1. hello') }]);
    await page.waitForSelector('#calls .com-message.mine .com-file:has-text("agenda.txt")');
    assert.equal(calls('file')[0].body.fileName, 'agenda.txt');
    assert.equal(calls('send').at(-1).body.attachmentName, 'agenda.txt');
    // Bob writes in the room; his message arrives by polling.
    services.state.rooms.get(slug).messages.push({ id: 'bob-1', sender: 'Bob', senderId: 'u-bob', senderKind: 'user', body: 'hi Ada', timestampISO: '10:00', createdAt: Date.now(), isSystem: false });
    await page.waitForSelector('#calls .com-message:not(.mine):has-text("hi Ada")', { timeout: 15_000 });
    // A message the relay stored three days ago is dated by its createdAt, not by when it arrives here.
    const earlier = Date.now() - 3 * 86_400_000;
    services.state.rooms.get(slug).messages.push({ id: 'bob-0', sender: 'Bob', senderId: 'u-bob', senderKind: 'user', body: 'from the weekend', timestampISO: '07:00', createdAt: earlier, isSystem: false });
    await page.waitForSelector('#calls .com-message:has-text("from the weekend")', { timeout: 15_000 });
    const earlierDay = await page.evaluate((t) => new Intl.DateTimeFormat('en', { dateStyle: 'medium' }).format(new Date(t)), earlier);
    const order = await page.$$eval('#calls .com-day, #calls .com-message', (n) => n.map((e) => e.textContent));
    const at = order.findIndex((x) => x.includes('from the weekend'));
    assert.ok(at > 0 && order[at - 1] === earlierDay, `dated ${earlierDay}: ${JSON.stringify(order)}`);
    assert.ok(at < order.findIndex((x) => x.includes('hi Ada')), 'sorted before the newer message');
    // A call opens the relay's call page in a new tab.
    await page.click('#calls .com-voice');
    await page.waitForFunction((s) => window.__opened.some((u) => u.includes('/join/' + s)), slug);
    const opened = await page.evaluate(() => window.__opened.at(-1));
    assert.ok(opened.startsWith(`${RELAY}/join/${slug}`), opened);
    // The call page gets the host key and a room token (fetched with the account) in its fragment, never the access token.
    const fragment = new URLSearchParams(new URL(opened).hash.slice(1));
    assert.equal(fragment.get('hk'), hostKey);
    assert.match(fragment.get('rt'), /^rt1\./);
    assert.ok(!opened.includes('access-'), 'no access token in the URL');
    assert.equal(calls('token').at(-1).bearer, 'access-1');
    assert.equal(services.state.roomTokens.get(fragment.get('rt')).id, 'u-ada');
    // Saved Messages stay in this browser.
    await page.click('#calls .com-rooms .comm-row:has-text("Saved Messages")');
    await page.waitForSelector('#calls .com-composer[data-slug^="saved-"]');
    await page.fill('#calls .com-input', 'note to self');
    await page.press('#calls .com-input', 'Enter');
    await page.waitForSelector('#calls .com-message.mine:has-text("note to self")');
    assert.ok(services.state.calls.every((c) => !c.path.includes('/saved-')), 'nothing of Saved Messages reaches the relay');
    // An expired access token is renewed once and the request repeated.
    const latest = `access-${services.state.tokens.length}`;
    services.state.expired.add(latest);
    await page.click('#calls .com-rooms .comm-row:has-text("Team")');
    await waitFor(() => services.state.tokens.some((t) => t.grant_type === 'refresh_token'));
    await waitFor(() => services.state.calls.some((c) => c.bearer === latest && c.status === 401));
    await waitFor(() => services.state.calls.some((c) => c.bearer === `access-${services.state.tokens.length}` && c.status === 200));
    assert.notEqual(`access-${services.state.tokens.length}`, latest);
    // Add by Dannie ID: an exact ID finds Bob and opens a direct chat; a malformed one is refused before asking.
    await page.click('#calls .com-new');
    await menuItem(page, 'Add by Dannie ID…').click();
    await page.fill('dialog.com-lookup input[name="dncc"]', 'Bob');
    await page.click('dialog.com-lookup button[type="submit"]');
    await page.waitForSelector('#snackbar:has-text("A Dannie ID is DN- followed by 10 digits.")');
    assert.equal(calls('lookup').length, 0);
    await page.click('#calls .com-new');
    await menuItem(page, 'Add by Dannie ID…').click();
    await page.fill('dialog.com-lookup input[name="dncc"]', 'dn 1234567890');
    await page.click('dialog.com-lookup button[type="submit"]');
    await page.waitForSelector('#calls .com-head h2:text-is("Bob")');
    assert.equal(calls('lookup')[0].path, '/api/users/lookup?q=DN-1234567890');
    assert.equal(calls('lookup')[0].bearer.startsWith('access-'), true);
    await page.click('#calls .com-voice');
    await waitFor(() => calls('invite').some((c) => c.body.toUserId === 'u-bob' && c.body.roomSlug === 'dm-u-ada-u-bob'));
    await page.click('#calls .comm-nav-item:has-text("Contacts")');
    await page.waitForSelector('#calls .contacts-list .comm-row:has-text("Bob")');
    await page.click('#calls .comm-nav-item:has-text("Chats")');
    // A guest joins by link in another browser: a room token only, never an account endpoint.
    const guestContext = await fakeContext(browser, origin, services, foreign);
    const guest = await guestContext.newPage();
    guest.on('pageerror', (error) => errors.push(error.message));
    guest.on('console', (msg) => msg.type() === 'error' && !expected(msg.text()) && errors.push(msg.text()));
    try {
      await guest.goto(app + 'en/calls/');
      await ready(guest);
      await guest.click('#calls .com-join-guest');
      await guest.waitForSelector('dialog.com-terms[open]');
      await guest.check('dialog.com-terms input[name="agree"]');
      await guest.click('dialog.com-terms button[type="submit"]');
      await guest.fill('dialog.com-join input[name="link"]', `${RELAY}/join/${slug}`);
      await guest.fill('dialog.com-join input[name="title"]', 'Team');
      await guest.fill('dialog.com-join input[name="name"]', 'Gus');
      await guest.click('dialog.com-join button[type="submit"]');
      await guest.waitForSelector('#calls .com-message:has-text("hello team")', { timeout: 15_000 });
      await guest.fill('#calls .com-input', 'guest hello');
      await guest.press('#calls .com-input', 'Enter');
      await guest.waitForSelector('#calls .com-message.mine:has-text("guest hello") .com-status:text-is("Sent")');
      const guestCalls = services.state.calls.filter((c) => c.bearer.startsWith('rt1.') || (c.name === 'token' && !c.bearer));
      assert.ok(guestCalls.some((c) => c.name === 'token' && !c.bearer && c.body.name === 'Gus'), 'the guest asks for a room token without a credential');
      assert.ok(guestCalls.every((c) => c.auth !== 'account'), 'a room token never goes to an account endpoint');
      const sent = services.state.rooms.get(slug).messages.find((m) => m.body === 'guest hello');
      assert.deepEqual([sent.sender, sent.senderKind, sent.senderId.startsWith('g:')], ['Gus', 'guest', true]);
      // The host sees the guest in Room details and bans them (with confirmation); the guest is shut out.
      await page.click('#calls .com-rooms .comm-row:has-text("Team")');
      await page.waitForSelector('#calls .com-message:has-text("guest hello")', { timeout: 15_000 });
      await page.click('#calls .com-more');
      await menuItem(page, 'Room details…').click();
      await page.waitForSelector('dialog.com-details[open] .com-member:has-text("Gus")');
      assert.match(await page.textContent('dialog.com-details .com-member:has-text("Ada Lovelace")'), /You · Host/);
      await page.click('dialog.com-details .com-member:has-text("Gus") .com-ban');
      await page.waitForSelector('#confirm[open]');
      assert.match(await page.textContent('#confirm-text'), /Ban Gus from this room/);
      await page.click('#confirm-ok');
      await page.waitForSelector('dialog.com-details[open] .com-banned-member:has-text("Gus")');
      assert.equal(calls('ban')[0].body.target, sent.senderId);
      await guest.waitForSelector('#calls .com-banned', { timeout: 15_000 });
      assert.ok(await guest.locator('#calls .com-input').isDisabled(), 'a banned guest cannot write');
      // Unban, also confirmed.
      await page.click('dialog.com-details .com-banned-member:has-text("Gus") .com-unban-member');
      await page.click('#confirm-ok');
      await page.waitForSelector('dialog.com-details[open] .com-banned-member', { state: 'detached' });
      assert.equal(calls('unban')[0].body.target, sent.senderId);
      assert.equal(services.state.rooms.get(slug).bans.size, 0);
      await page.click('dialog.com-details button[type="submit"]');
      // The guest's account endpoints would be refused: the fake answers 401 account_required to a room token.
      const status = await guest.evaluate(async ([base, token]) => (await fetch(base + '/api/users/heartbeat', { method: 'POST',
        headers: { Authorization: 'Bearer ' + token, 'Content-Type': 'application/json' }, body: '{}' })).status,
      [RELAY, [...services.state.roomTokens.entries()].find(([, v]) => v.name === 'Gus')[0]]);
      assert.equal(status, 401);
      assert.equal(services.state.calls.at(-1).error, 'account_required');
    } finally {
      await guestContext.close();
    }
    // An incoming call from Bob: Decline answers through the relay.
    services.state.events.push({ id: 'ring-1', type: 'call_ring', fromUserId: 'u-bob', fromName: 'Bob', toUserId: 'u-ada', roomSlug: 'dm-u-ada-u-bob', audioOnly: true, createdAt: Date.now() });
    await page.waitForSelector('#calls .com-incoming:not([hidden]):has-text("Bob")', { timeout: 15_000 });
    await page.click('#calls .com-incoming .com-decline');
    await page.waitForFunction(() => document.querySelector('#calls .com-incoming').hidden);
    await waitFor(() => calls('respond').some((c) => c.body.action === 'decline' && c.body.callId === 'ring-1'));
    assert.deepEqual(Object.keys(calls('respond')[0].body).sort(), ['action', 'callId']);
    // Report Bob's message: the email app opens addressed to info@dnn.cc, and "Also block" hides him.
    await page.click('#calls .com-rooms .comm-row:has-text("Team")');
    await page.hover('#calls .com-message:has-text("hi Ada")');
    await page.click('#calls .com-message:has-text("hi Ada") .com-message-more');
    await menuItem(page, 'Report…').click();
    await page.waitForSelector('dialog.com-report[open]');
    await page.selectOption('dialog.com-report select[name="reason"]', 'spam');
    await page.fill('dialog.com-report textarea[name="details"]', 'unsolicited offers');
    await page.click('dialog.com-report button[type="submit"]');
    await page.waitForFunction(() => window.__links.some((u) => u.startsWith('mailto:')));
    const mailto = await page.evaluate(() => window.__links.find((u) => u.startsWith('mailto:')));
    assert.match(mailto, /^mailto:info@dnn\.cc\?subject=COM42%20report/);
    assert.match(decodeURIComponent(mailto), /unsolicited offers/);
    assert.match(decodeURIComponent(mailto), /u-bob/);
    await page.waitForSelector('#calls .com-message:has-text("hi Ada")', { state: 'detached' });
    // A blocked caller is declined without ringing.
    services.state.events.push({ id: 'ring-2', type: 'call_ring', fromUserId: 'u-bob', fromName: 'Bob', toUserId: 'u-ada', roomSlug: 'dm-u-ada-u-bob', audioOnly: false, createdAt: Date.now() });
    await waitFor(() => calls('respond').some((c) => c.body.callId === 'ring-2' && c.body.action === 'decline'));
    assert.ok(await page.evaluate(() => document.querySelector('#calls .com-incoming').hidden), 'no ringing for a blocked person');
    // Blocked people: Unblock brings the message back.
    await page.click('#calls .comm-nav-item:has-text("Blocked people")');
    await page.waitForSelector('#calls .com-blocked .comm-row:has-text("Bob")');
    await page.click('#calls .com-unblock');
    await page.waitForSelector('#calls .com-blocked', { state: 'detached' });
    await page.click('#calls .comm-nav-item:has-text("Chats")');
    await page.click('#calls .com-rooms .comm-row:has-text("Team")');
    await page.waitForSelector('#calls .com-message:has-text("hi Ada")');
    // Account & contacts opens Dannie ID's own screen (kc_action), never a form of ours.
    await page.click('#calls .com-account');
    const signIns = services.state.authorize.length;
    await menuItem(page, 'Account & contacts').click();
    await waitFor(() => services.state.authorize.length > signIns && services.state.tokens.length > 1);
    assert.equal(services.state.authorize.at(-1).kc_action, 'dncc-passport');
    await ready(page);
    await page.waitForSelector('#calls .com-account:has-text("Ada Lovelace")');
    // Another app's page keeps the strict policy: the relay is out of reach there.
    await page.click('#calls .comm-logo');
    await page.waitForSelector('#drawer[open]');
    await page.click('#drawer .drawer-app[data-app="mail"]');
    await page.waitForURL(/\/app\/en\/mail\/$/);
    await ready(page);
    assert.equal(await page.getAttribute('html', 'data-network'), null);
    const before = services.state.calls.length;
    probing = true;
    assert.equal(await page.evaluate((url) => fetch(url).then(() => 'reached', () => 'refused'), RELAY + '/api/users/heartbeat'), 'refused');
    await page.waitForTimeout(200);
    probing = false;
    assert.equal(services.state.calls.length, before, 'the mail page cannot reach the relay');
    // Sign out tells Dannie ID and returns to the signed-out state.
    await page.goto(app + 'en/calls/');
    await ready(page);
    await page.click('#calls .com-account');
    await menuItem(page, 'Sign out').click();
    await page.waitForSelector('#calls .com-sign-in-main');
    assert.equal(services.state.logout, 1);
    assert.equal(calls('unlink').length, 1, 'sign-out removes the directory entry');
    assert.ok(services.state.calls.every((c) => c.name !== 'unknown'), `unknown relay paths: ${services.state.calls.filter((c) => c.name === 'unknown').map((c) => c.path)}`);
  } finally {
    await context.close();
  }
}

async function waitFor(test, timeout = 15_000) {
  const end = Date.now() + timeout;
  while (!test()) {
    if (Date.now() > end) throw new Error(`timed out waiting for ${test}`);
    await new Promise((r) => setTimeout(r, 100));
  }
}
