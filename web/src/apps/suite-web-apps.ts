// Web apps for EML42 (Mail), COM42 (Calls & Rooms), CAL42 (Calendar) and NOT42 (Markdown Notes).
// Every app works 100% locally in the browser without registration and integrates seamlessly with com.off42.cc.
import { el } from '../dom';
import { t } from '../i18n';
import { appLogo, icon } from '../icons';
import { bindDrawerTrigger } from '../shell/app';
import { showSettings } from '../shell/settings';
import { notify } from '../shell/ui';
import { $, download } from '../shell/util';

const COM_BASE = 'https://com.off42.cc';
const isRu = () => (document.documentElement.lang || '').toLowerCase().startsWith('ru');
const L = (ru: string, en: string) => (isRu() ? ru : en);

function makeAppShell(id: string, logo: string, code: string, title: string, toolbarExtra: HTMLElement[] = []) {
  const screen = el('section', { id, className: 'screen suite-web-screen', hidden: true });
  const appsBtn = el('button', { type: 'button', className: 'icon-button menu-button', title: t('home.apps'), aria: { label: t('home.apps') } }, icon('grid'));
  bindDrawerTrigger(appsBtn);
  const settingsBtn = el('button', { type: 'button', className: 'icon-button', title: t('settings.title'), aria: { label: t('settings.title') } }, icon('settings'));
  settingsBtn.addEventListener('click', () => showSettings(settingsBtn));

  const header = el('header', { className: 'suite-web-bar' },
    el('div', { className: 'suite-web-brand' },
      appsBtn,
      appLogo(logo, 24),
      el('strong', { textContent: code }),
      el('span', { className: 'suite-web-sub', textContent: title }),
    ),
    el('div', { className: 'suite-web-actions' }, ...toolbarExtra, settingsBtn),
  );
  const body = el('div', { className: 'suite-web-body' });
  screen.append(header, body);
  $('app').append(screen);
  return { screen, body };
}

function injectSuiteStyles() {
  if (document.getElementById('off42-suite-web-css')) return;
  const style = el('style', { id: 'off42-suite-web-css', textContent: `
    .suite-web-screen { display: flex; flex-direction: column; height: 100%; width: 100%; background: var(--bg, #f7f7f9); color: var(--fg, #18181b); }
    .suite-web-screen[hidden] { display: none !important; }
    .suite-web-bar { display: flex; align-items: center; justify-content: space-between; gap: 12px; padding: 10px 16px; border-bottom: 1px solid var(--line, rgba(128,128,140,.2)); background: var(--surface, rgba(255,255,255,.75)); backdrop-filter: blur(12px); flex-shrink: 0; }
    .suite-web-brand { display: flex; align-items: center; gap: 10px; font-size: 14px; }
    .suite-web-sub { opacity: .65; font-size: 13px; }
    .suite-web-actions { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
    .suite-web-body { flex: 1; min-height: 0; display: flex; overflow: hidden; }
    .suite-pane-list { width: 290px; max-width: 40vw; border-right: 1px solid var(--line, rgba(128,128,140,.2)); display: flex; flex-direction: column; overflow: hidden; flex-shrink: 0; }
    .suite-pane-scroll { flex: 1; overflow-y: auto; padding: 10px; display: flex; flex-direction: column; gap: 6px; }
    .suite-pane-main { flex: 1; min-width: 0; display: flex; flex-direction: column; overflow: auto; padding: 18px 22px; gap: 14px; }
    .suite-item { padding: 10px 12px; border-radius: 8px; border: 1px solid transparent; cursor: pointer; text-align: left; background: transparent; color: inherit; display: flex; flex-direction: column; gap: 3px; width: 100%; }
    .suite-item:hover { background: rgba(128,128,140,.10); }
    .suite-item.active { background: rgba(91,83,240,.14); border-color: rgba(91,83,240,.35); }
    .suite-item-title { font-weight: 600; font-size: 13px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .suite-item-meta { font-size: 11.5px; opacity: .65; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .suite-input, .suite-textarea { width: 100%; padding: 8px 11px; border-radius: 7px; border: 1px solid var(--line, rgba(128,128,140,.28)); background: var(--surface, transparent); color: inherit; font: inherit; font-size: 13.5px; }
    .suite-textarea { resize: vertical; min-height: 220px; line-height: 1.55; font-family: ui-monospace, SFMono-Regular, Menlo, monospace; }
    .suite-card { padding: 14px 16px; border-radius: 10px; border: 1px solid var(--line, rgba(128,128,140,.22)); background: var(--surface, rgba(128,128,140,.06)); }
    .suite-row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
    .suite-btn-primary { padding: 7px 14px; border-radius: 7px; border: 0; background: #2563eb; color: #fff; font: inherit; font-size: 13px; font-weight: 600; cursor: pointer; }
    .suite-btn-primary:hover { background: #1d4ed8; }
    .suite-tag { display: inline-flex; padding: 2px 7px; border-radius: 5px; font-size: 11.5px; background: rgba(91,83,240,.15); color: inherit; }
    .suite-iframe { width: 100%; height: 100%; border: 0; background: #0b0e14; }
    .suite-search-box { padding: 10px; border-bottom: 1px solid var(--line, rgba(128,128,140,.2)); display: flex; gap: 6px; }
    .suite-h2 { margin: 0; font-size: 18px; }
    .suite-between { justify-content: space-between; }
    .suite-center { justify-content: center; }
    .suite-mt { margin-top: 6px; }
    .suite-pad8 { padding: 8px; }
    .suite-grow { flex: 1; }
    .suite-flush { padding: 0; gap: 0; }
    .suite-pre { margin: 0; white-space: pre-wrap; font: inherit; line-height: 1.6; }
    .suite-hero { padding: 32px; max-width: 520px; margin: auto; text-align: center; display: flex; flex-direction: column; gap: 14px; align-items: center; }
    .suite-call-bar { padding: 8px 14px; justify-content: space-between; border-bottom: 1px solid var(--line, rgba(128,128,140,.2)); }
    .suite-call-title { font-size: 13px; font-weight: 600; }
    .suite-link-sm { font-size: 11.5px; color: #5b53f0; }
    .suite-del-sm { padding: 0; font-size: 11px; }
    .suite-editor-tall { flex: 1; min-height: 360px; }
    @media (max-width: 720px) { .suite-web-body { flex-direction: column; } .suite-pane-list { width: 100%; max-width: 100%; max-height: 36vh; border-right: 0; border-bottom: 1px solid var(--line, rgba(128,128,140,.2)); } }
  ` });
  document.head.append(style);
}

// ============================================================================
// 1. EML42 — Web Mail (.eml viewer, composer, local offline archive)
// ============================================================================

type WebEmail = { id: string; from: string; to: string; subject: string; date: string; body: string };

function parseSimpleEml(raw: string, fallbackName: string): WebEmail {
  const norm = raw.replace(/\r\n/g, '\n');
  const sep = norm.indexOf('\n\n');
  const head = sep >= 0 ? norm.slice(0, sep) : norm;
  const body = sep >= 0 ? norm.slice(sep + 2) : '';
  const get = (h: string) => {
    const m = head.match(new RegExp(`^${h}:\\s*(.+)$`, 'im'));
    return m ? m[1].trim() : '';
  };
  return {
    id: `eml-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
    from: get('From') || 'unknown@off42.cc',
    to: get('To') || '',
    subject: get('Subject') || fallbackName,
    date: get('Date') || new Date().toISOString().slice(0, 16).replace('T', ' '),
    body: body.trim(),
  };
}

export function buildMail() {
  injectSuiteStyles();
  const STORAGE_KEY = 'off42_web_mail_v1';
  let items: WebEmail[] = [];
  try { items = JSON.parse(localStorage.getItem(STORAGE_KEY) || '[]'); } catch { items = []; }
  if (!items.length) {
    items = [{
      id: 'welcome-eml',
      from: 'team@off42.cc',
      to: 'you@off42.cc',
      subject: L('Добро пожаловать в EML42 Web', 'Welcome to EML42 Web'),
      date: new Date().toISOString().slice(0, 16).replace('T', ' '),
      body: L(
        'Открывайте локальные файлы .eml, ищите по переписке и сохраняйте новые письма в формате RFC 5322 (.eml) без регистрации и отправки на сторонние серверы.',
        'Open local .eml files, search your messages and save new RFC 5322 (.eml) emails directly in your browser without registration.',
      ),
    }];
  }
  let selectedId = items[0].id;
  let composing = false;
  let query = '';

  const save = () => { try { localStorage.setItem(STORAGE_KEY, JSON.stringify(items)); } catch {} };
  const fileInput = el('input', { type: 'file', accept: '.eml,message/rfc822', multiple: true, hidden: true });
  const openBtn = el('button', { type: 'button', className: 'outline-button', textContent: L('Открыть .eml', 'Open .eml') });
  openBtn.addEventListener('click', () => fileInput.click());
  const newBtn = el('button', { type: 'button', className: 'suite-btn-primary', textContent: L('Написать письмо', 'New Email') });

  const { body } = makeAppShell('mail', 'mail', 'EML42', t('nav.mail'), [openBtn, newBtn, fileInput]);
  const searchInput = el('input', { className: 'suite-input', placeholder: L('Поиск по письмам…', 'Search mail…') });
  const listEl = el('div', { className: 'suite-pane-scroll' });
  const mainEl = el('div', { className: 'suite-pane-main' });
  const leftPane = el('aside', { className: 'suite-pane-list' }, el('div', { className: 'suite-search-box' }, searchInput), listEl);
  body.append(leftPane, mainEl);

  const render = () => {
    const q = query.trim().toLowerCase();
    const filtered = items.filter((m) => !q || `${m.subject} ${m.from} ${m.to} ${m.body}`.toLowerCase().includes(q));
    listEl.replaceChildren(...filtered.map((m) => {
      const btn = el('button', { type: 'button', className: 'suite-item' + (!composing && m.id === selectedId ? ' active' : '') },
        el('div', { className: 'suite-item-title', textContent: m.subject || L('(Без темы)', '(No subject)') }),
        el('div', { className: 'suite-item-meta', textContent: `${m.from} · ${m.date}` }),
      );
      btn.addEventListener('click', () => { composing = false; selectedId = m.id; render(); });
      return btn;
    }));

    if (composing) {
      const fromI = el('input', { className: 'suite-input', placeholder: L('От (you@off42.cc)', 'From (you@off42.cc)'), value: 'you@off42.cc' });
      const toI = el('input', { className: 'suite-input', placeholder: L('Кому (colleague@company.com)', 'To (colleague@company.com)') });
      const subjI = el('input', { className: 'suite-input', placeholder: L('Тема письма', 'Subject') });
      const bodyI = el('textarea', { className: 'suite-textarea', placeholder: L('Текст письма…', 'Write your message…') });
      const saveEml = el('button', { type: 'button', className: 'suite-btn-primary', textContent: L('Сохранить и скачать .eml', 'Save & Download .eml') });
      saveEml.addEventListener('click', () => {
        const msg: WebEmail = {
          id: `eml-${Date.now()}`,
          from: fromI.value.trim() || 'you@off42.cc',
          to: toI.value.trim() || 'recipient@off42.cc',
          subject: subjI.value.trim() || L('Новое письмо', 'New message'),
          date: new Date().toISOString().slice(0, 16).replace('T', ' '),
          body: bodyI.value,
        };
        items.unshift(msg);
        selectedId = msg.id;
        composing = false;
        save();
        const raw = `From: ${msg.from}\r\nTo: ${msg.to}\r\nSubject: ${msg.subject}\r\nDate: ${new Date().toUTCString()}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n${msg.body}\r\n`;
        download(new TextEncoder().encode(raw), `${msg.subject.replace(/[^a-zA-Z0-9а-яА-Я_-]+/g, '_') || 'mail'}.eml`, 'message/rfc822');
        notify(L('Письмо сохранено в .eml', 'Saved as .eml'));
        render();
      });
      mainEl.replaceChildren(
        el('h2', { className: 'suite-h2', textContent: L('Новое письмо (.eml)', 'New Email (.eml)') }),
        fromI, toI, subjI, bodyI,
        el('div', { className: 'suite-row' }, saveEml),
      );
      return;
    }

    const cur = items.find((m) => m.id === selectedId) ?? filtered[0];
    if (!cur) {
      mainEl.replaceChildren(el('p', { className: 'suite-web-sub', textContent: L('Нет писем. Откройте файл .eml или создайте новое письмо.', 'No messages yet. Open an .eml file or compose a new email.') }));
      return;
    }
    const dlBtn = el('button', { type: 'button', className: 'outline-button', textContent: L('Скачать .eml', 'Download .eml') });
    dlBtn.addEventListener('click', () => {
      const raw = `From: ${cur.from}\r\nTo: ${cur.to}\r\nSubject: ${cur.subject}\r\nDate: ${cur.date}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n${cur.body}\r\n`;
      download(new TextEncoder().encode(raw), `${cur.id}.eml`, 'message/rfc822');
    });
    const delBtn = el('button', { type: 'button', className: 'text-button', textContent: L('Удалить', 'Delete') });
    delBtn.addEventListener('click', () => {
      items = items.filter((x) => x.id !== cur.id);
      selectedId = items[0]?.id ?? '';
      save();
      render();
    });
    mainEl.replaceChildren(
      el('div', { className: 'suite-card' },
        el('div', { className: 'suite-row suite-between' },
          el('h2', { className: 'suite-h2', textContent: cur.subject }),
          el('div', { className: 'suite-row' }, dlBtn, delBtn),
        ),
        el('div', { className: 'suite-item-meta suite-mt', textContent: `${L('От', 'From')}: ${cur.from}  ·  ${L('Кому', 'To')}: ${cur.to || '—'}  ·  ${cur.date}` }),
      ),
      el('pre', { className: 'suite-card suite-pre', textContent: cur.body || L('(Пустое письмо)', '(Empty message)') }),
    );
  };

  newBtn.addEventListener('click', () => { composing = true; render(); });
  searchInput.addEventListener('input', () => { query = searchInput.value; render(); });
  fileInput.addEventListener('change', async () => {
    for (const f of Array.from(fileInput.files ?? [])) {
      const parsed = parseSimpleEml(await f.text(), f.name);
      items.unshift(parsed);
      selectedId = parsed.id;
    }
    composing = false;
    save();
    render();
    fileInput.value = '';
  });
  render();
}

// ============================================================================
// 2. COM42 — Web Voice & Video Calls (embeds live com.off42.cc acoustic/video stage)
// ============================================================================

type WebComRoom = { slug: string; title: string; audioOnly: boolean; createdAt: string };

export function buildCom() {
  injectSuiteStyles();
  const STORAGE_KEY = 'off42_web_com_rooms_v1';
  let rooms: WebComRoom[] = [];
  try { rooms = JSON.parse(localStorage.getItem(STORAGE_KEY) || '[]'); } catch { rooms = []; }
  let activeRoom: WebComRoom | null = null;
  const save = () => { try { localStorage.setItem(STORAGE_KEY, JSON.stringify(rooms.slice(0, 30))); } catch {} };

  const newVoiceBtn = el('button', { type: 'button', className: 'suite-btn-primary', textContent: L('Голосовой звонок', 'Voice Call') });
  const newVideoBtn = el('button', { type: 'button', className: 'outline-button', textContent: L('Видеозвонок', 'Video Call') });
  const { body } = makeAppShell('com', 'com', 'COM42', t('nav.com'), [newVoiceBtn, newVideoBtn]);

  const joinInput = el('input', { className: 'suite-input', placeholder: L('Ссылка com.off42.cc/join/… или код', 'Paste com.off42.cc/join/… or room code') });
  const joinBtn = el('button', { type: 'button', className: 'outline-button', textContent: L('Войти', 'Join') });
  const listEl = el('div', { className: 'suite-pane-scroll' });
  const mainEl = el('div', { className: 'suite-pane-main suite-flush' });
  const leftPane = el('aside', { className: 'suite-pane-list' },
    el('div', { className: 'suite-search-box' }, joinInput, joinBtn),
    listEl,
  );
  body.append(leftPane, mainEl);

  const openRoom = (slug: string, audioOnly: boolean, title?: string) => {
    const clean = slug.toLowerCase().replace(/[^a-z0-9_-]/g, '') || `call-${Math.random().toString(36).slice(2, 8)}`;
    const existing = rooms.find((r) => r.slug === clean);
    const rec: WebComRoom = existing ?? {
      slug: clean,
      title: title || `${L('Комната', 'Room')} ${clean}`,
      audioOnly,
      createdAt: new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }),
    };
    rec.audioOnly = audioOnly;
    rooms = [rec, ...rooms.filter((r) => r.slug !== clean)];
    activeRoom = rec;
    save();
    render();
  };

  const render = () => {
    listEl.replaceChildren(
      ...(rooms.length ? rooms.map((r) => {
        const btn = el('button', { type: 'button', className: 'suite-item' + (activeRoom?.slug === r.slug ? ' active' : '') },
          el('div', { className: 'suite-item-title', textContent: `${r.audioOnly ? '🎙 ' : '🎥 '}${r.title}` }),
          el('div', { className: 'suite-item-meta', textContent: `/join/${r.slug} · ${r.createdAt}` }),
        );
        btn.addEventListener('click', () => { activeRoom = r; render(); });
        return btn;
      }) : [el('p', { className: 'suite-item-meta suite-pad8', textContent: L('Создайте голосовой или видеозвонок — или вставьте ссылку выше.', 'Start a voice or video call, or paste a room link above.') })]),
    );

    if (!activeRoom) {
      const startVoice = el('button', { type: 'button', className: 'suite-btn-primary', textContent: L('Начать голосовой звонок', 'Start Voice Call') });
      startVoice.addEventListener('click', () => openRoom(`call-${Math.random().toString(36).slice(2, 8)}`, true));
      const startVideo = el('button', { type: 'button', className: 'outline-button', textContent: L('Начать видеозвонок', 'Start Video Call') });
      startVideo.addEventListener('click', () => openRoom(`call-${Math.random().toString(36).slice(2, 8)}`, false));
      mainEl.replaceChildren(
        el('div', { className: 'suite-hero' },
          appLogo('com', 56),
          el('h2', { className: 'suite-h2', textContent: L('COM42 в браузере без установки', 'COM42 in your browser — no install') }),
          el('p', { className: 'suite-web-sub', textContent: L('Акустическая сцена для голоса, бесшовный переход в видео, показ экрана с рисованием и релей через com.off42.cc.', 'Acoustic voice stage, seamless upgrade to video, screen sharing with annotations and TURN relay on com.off42.cc.') }),
          el('div', { className: 'suite-row suite-center' }, startVoice, startVideo),
        ),
      );
      return;
    }

    const url = `${COM_BASE}/join/${encodeURIComponent(activeRoom.slug)}${activeRoom.audioOnly ? '?audioOnly=1' : ''}`;
    const copyBtn = el('button', { type: 'button', className: 'outline-button', textContent: L('Копировать ссылку', 'Copy Link') });
    copyBtn.addEventListener('click', () => {
      navigator.clipboard?.writeText(`${COM_BASE}/join/${activeRoom!.slug}`).catch(() => {});
      notify(`${L('Ссылка скопирована', 'Link copied')}: ${COM_BASE}/join/${activeRoom!.slug}`);
    });
    const extBtn = el('a', { className: 'outline-button', href: url, target: '_blank', rel: 'noopener', textContent: L('В отдельной вкладке', 'Open in New Tab') });
    const closeBtn = el('button', { type: 'button', className: 'text-button', textContent: L('Закрыть', 'Close') });
    closeBtn.addEventListener('click', () => { activeRoom = null; render(); });
    const iframe = el('iframe', {
      className: 'suite-iframe',
      src: url,
      allow: 'camera; microphone; display-capture; fullscreen; autoplay',
    });
    mainEl.replaceChildren(
      el('div', { className: 'suite-row suite-call-bar' },
        el('span', { className: 'suite-call-title', textContent: `${activeRoom.title} (${COM_BASE}/join/${activeRoom.slug})` }),
        el('div', { className: 'suite-row' }, copyBtn, extBtn, closeBtn),
      ),
      iframe,
    );
  };

  newVoiceBtn.addEventListener('click', () => openRoom(`call-${Math.random().toString(36).slice(2, 8)}`, true));
  newVideoBtn.addEventListener('click', () => openRoom(`call-${Math.random().toString(36).slice(2, 8)}`, false));
  const doJoin = () => {
    const raw = joinInput.value.trim();
    if (!raw) return;
    const m = raw.match(/\/join\/([^?#]+)/i);
    const slug = m ? m[1] : raw.replace(/^com42:\/\/join\//i, '');
    openRoom(slug, raw.includes('audioOnly=1'));
    joinInput.value = '';
  };
  joinBtn.addEventListener('click', doJoin);
  joinInput.addEventListener('keydown', (e) => { if (e.key === 'Enter') doJoin(); });
  render();
}

// ============================================================================
// 3. CAL42 — Web Calendar (.ics import/export + 1-click COM42 call links)
// ============================================================================

type WebEvent = { id: string; title: string; start: string; end: string; location: string; notes: string; callUrl: string };

function parseIcsBasic(text: string): WebEvent[] {
  const out: WebEvent[] = [];
  const blocks = text.replace(/\r\n/g, '\n').split('BEGIN:VEVENT').slice(1);
  for (const b of blocks) {
    const get = (k: string) => {
      const m = b.match(new RegExp(`^${k}(?:;[^:]*)?:(.+)$`, 'm'));
      return m ? m[1].trim() : '';
    };
    const toIso = (d: string) => {
      const dig = d.replace(/\D/g, '');
      if (dig.length >= 12) return `${dig.slice(0, 4)}-${dig.slice(4, 6)}-${dig.slice(6, 8)}T${dig.slice(8, 10)}:${dig.slice(10, 12)}`;
      if (dig.length >= 8) return `${dig.slice(0, 4)}-${dig.slice(4, 6)}-${dig.slice(6, 8)}T09:00`;
      return d;
    };
    out.push({
      id: get('UID') || `ev-${Date.now()}-${out.length}`,
      title: get('SUMMARY') || L('Событие', 'Event'),
      start: toIso(get('DTSTART')),
      end: toIso(get('DTEND')),
      location: get('LOCATION'),
      notes: get('DESCRIPTION').replace(/\\n/g, '\n'),
      callUrl: get('URL'),
    });
  }
  return out;
}

function exportIcsBasic(events: WebEvent[]): string {
  const toIcs = (iso: string) => {
    const d = iso.replace(/\D/g, '');
    return d.length >= 12 ? `${d.slice(0, 8)}T${d.slice(8, 12)}00` : `${d.slice(0, 8)}T090000`;
  };
  return [
    'BEGIN:VCALENDAR',
    'VERSION:2.0',
    'PRODID:-//OFF42//CAL42 Web//EN',
    ...events.flatMap((e) => [
      'BEGIN:VEVENT',
      `UID:${e.id}`,
      `SUMMARY:${e.title.replace(/,/g, '\\,')}`,
      `DTSTART:${toIcs(e.start)}`,
      `DTEND:${toIcs(e.end)}`,
      ...(e.location ? [`LOCATION:${e.location}`] : []),
      ...(e.notes ? [`DESCRIPTION:${e.notes.replace(/\n/g, '\\n')}`] : []),
      ...(e.callUrl ? [`URL:${e.callUrl}`] : []),
      'END:VEVENT',
    ]),
    'END:VCALENDAR',
    '',
  ].join('\r\n');
}

export function buildCalendar() {
  injectSuiteStyles();
  const STORAGE_KEY = 'off42_web_cal_v1';
  let events: WebEvent[] = [];
  try { events = JSON.parse(localStorage.getItem(STORAGE_KEY) || '[]'); } catch { events = []; }
  const save = () => { try { localStorage.setItem(STORAGE_KEY, JSON.stringify(events)); } catch {} };

  const fileInput = el('input', { type: 'file', accept: '.ics,text/calendar', hidden: true });
  const importBtn = el('button', { type: 'button', className: 'outline-button', textContent: L('Импорт .ics', 'Import .ics') });
  importBtn.addEventListener('click', () => fileInput.click());
  const exportBtn = el('button', { type: 'button', className: 'outline-button', textContent: L('Экспорт .ics', 'Export .ics') });
  exportBtn.addEventListener('click', () => {
    download(new TextEncoder().encode(exportIcsBasic(events)), 'off42-calendar.ics', 'text/calendar');
    notify(L('Календарь экспортирован в .ics', 'Calendar exported to .ics'));
  });

  const { body } = makeAppShell('calendar', 'calendar', 'CAL42', t('nav.calendar'), [importBtn, exportBtn, fileInput]);
  const listEl = el('div', { className: 'suite-pane-scroll' });
  const mainEl = el('div', { className: 'suite-pane-main' });
  body.append(el('aside', { className: 'suite-pane-list' }, listEl), mainEl);

  const today = new Date().toISOString().slice(0, 10);
  const titleI = el('input', { className: 'suite-input', placeholder: L('Название встречи', 'Event title') });
  const startI = el('input', { className: 'suite-input', type: 'datetime-local', value: `${today}T10:00` });
  const endI = el('input', { className: 'suite-input', type: 'datetime-local', value: `${today}T11:00` });
  startI.addEventListener('change', () => {
    if (endI.value && startI.value && endI.value <= startI.value) {
      const dt = new Date(startI.value);
      if (!Number.isNaN(dt.getTime())) {
        dt.setHours(dt.getHours() + 1);
        endI.value = dt.toISOString().slice(0, 16);
      }
    }
  });
  const locI = el('input', { className: 'suite-input', placeholder: L('Место или ссылка', 'Location or link') });
  const callI = el('input', { className: 'suite-input', placeholder: L('Ссылка на звонок COM42 (необязательно)', 'COM42 call link (optional)') });
  const genCallBtn = el('button', { type: 'button', className: 'outline-button', textContent: L('+ Ссылка COM42', '+ COM42 Link') });
  genCallBtn.addEventListener('click', () => {
    callI.value = `${COM_BASE}/join/cal-${Math.random().toString(36).slice(2, 8)}`;
  });
  const addBtn = el('button', { type: 'button', className: 'suite-btn-primary', textContent: L('Добавить событие', 'Add Event') });

  const render = () => {
    const sorted = [...events].sort((a, b) => a.start.localeCompare(b.start));
    listEl.replaceChildren(
      ...(sorted.length ? sorted.map((ev) => {
        const del = el('button', { type: 'button', className: 'text-button suite-del-sm', textContent: L('Удалить', 'Delete') });
        del.addEventListener('click', (e) => { e.stopPropagation(); events = events.filter((x) => x.id !== ev.id); save(); render(); });
        const row = el('div', { className: 'suite-item' },
          el('div', { className: 'suite-item-title', textContent: ev.title }),
          el('div', { className: 'suite-item-meta', textContent: `${ev.start.replace('T', ' ')} — ${ev.end.slice(11)}` }),
          ...(ev.callUrl ? [el('a', { href: ev.callUrl, target: '_blank', rel: 'noopener', className: 'suite-link-sm', textContent: L('Открыть звонок COM42 ↗', 'Join COM42 Call ↗') })] : []),
          del,
        );
        return row;
      }) : [el('p', { className: 'suite-item-meta suite-pad8', textContent: L('Событий пока нет. Создайте встречу справа или импортируйте .ics.', 'No events yet. Create one on the right or import .ics.') })]),
    );
  };

  addBtn.addEventListener('click', () => {
    if (!titleI.value.trim()) { notify(L('Укажите название события', 'Enter an event title')); return; }
    events.push({
      id: `ev-${Date.now()}@off42.cc`,
      title: titleI.value.trim(),
      start: startI.value,
      end: endI.value,
      location: locI.value.trim(),
      notes: '',
      callUrl: callI.value.trim(),
    });
    titleI.value = '';
    locI.value = '';
    callI.value = '';
    save();
    render();
    notify(L('Событие добавлено', 'Event added'));
  });

  fileInput.addEventListener('change', async () => {
    const f = fileInput.files?.[0];
    if (!f) return;
    const parsed = parseIcsBasic(await f.text());
    events.push(...parsed);
    save();
    render();
    notify(`${L('Импортировано событий', 'Imported events')}: ${parsed.length}`);
    fileInput.value = '';
  });

  mainEl.replaceChildren(
    el('h2', { className: 'suite-h2', textContent: L('Новое событие', 'New Event') }),
    titleI,
    el('div', { className: 'suite-row' }, startI, endI),
    locI,
    el('div', { className: 'suite-row' }, el('div', { className: 'suite-grow' }, callI), genCallBtn),
    el('div', { className: 'suite-row' }, addBtn),
  );
  render();
}

// ============================================================================
// 4. NOT42 — Web Markdown Notes (#tags, [[wiki-links]], checklists, .md export)
// ============================================================================

type WebNote = { id: string; body: string; updatedAt: string };

function analyzeNote(body: string) {
  const lines = body.split('\n');
  const h1 = lines.find((l) => l.trim().startsWith('# '))?.trim().slice(2).trim() || L('Без названия', 'Untitled');
  const tags = Array.from(new Set((body.match(/(?:^|\s)#([a-zA-Z0-9а-яА-ЯёЁ_-]+)/g) || []).map((s) => s.trim().slice(1).toLowerCase())));
  const links = Array.from(new Set(Array.from(body.matchAll(/\[\[([^\]]+)\]\]/g)).map((m) => m[1].trim())));
  const openTasks = lines.filter((l) => /^[-*]\s+\[\s\]/.test(l.trim())).length;
  const doneTasks = lines.filter((l) => /^[-*]\s+\[[xX]\]/.test(l.trim())).length;
  return { title: h1, tags, links, openTasks, doneTasks };
}

export function buildNotes() {
  injectSuiteStyles();
  const STORAGE_KEY = 'off42_web_notes_v1';
  let notes: WebNote[] = [];
  try { notes = JSON.parse(localStorage.getItem(STORAGE_KEY) || '[]'); } catch { notes = []; }
  if (!notes.length) {
    notes = [{
      id: 'welcome-note',
      body: L(
        '# Добро пожаловать в NOT42 Web\n\n#off42 #заметки\n\nХраните заметки в чистом Markdown прямо в браузере:\n- [x] Поддержка #тегов и [[ссылок]]\n- [ ] Импорт и экспорт .md файлов\n',
        '# Welcome to NOT42 Web\n\n#off42 #notes\n\nKeep local-first Markdown notes right in your browser:\n- [x] #tags and [[wiki-links]]\n- [ ] Import and export plain .md files\n',
      ),
      updatedAt: new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }),
    }];
  }
  let selectedId = notes[0].id;
  let query = '';
  const save = () => { try { localStorage.setItem(STORAGE_KEY, JSON.stringify(notes)); } catch {} };

  const fileInput = el('input', { type: 'file', accept: '.md,.markdown,.txt', multiple: true, hidden: true });
  const importBtn = el('button', { type: 'button', className: 'outline-button', textContent: L('Открыть .md', 'Open .md') });
  importBtn.addEventListener('click', () => fileInput.click());
  const newBtn = el('button', { type: 'button', className: 'suite-btn-primary', textContent: L('Новая заметка', 'New Note') });

  const { body } = makeAppShell('notes', 'notes', 'NOT42', t('nav.notes'), [importBtn, newBtn, fileInput]);
  const searchInput = el('input', { className: 'suite-input', placeholder: L('Поиск по заметкам и #тегам…', 'Search notes & #tags…') });
  const listEl = el('div', { className: 'suite-pane-scroll' });
  const mainEl = el('div', { className: 'suite-pane-main' });
  body.append(
    el('aside', { className: 'suite-pane-list' }, el('div', { className: 'suite-search-box' }, searchInput), listEl),
    mainEl,
  );

  const metaBar = el('div', { className: 'suite-row' });
  const editor = el('textarea', { className: 'suite-textarea suite-editor-tall' });
  const dlBtn = el('button', { type: 'button', className: 'outline-button', textContent: L('Скачать .md', 'Download .md') });
  const delBtn = el('button', { type: 'button', className: 'text-button', textContent: L('Удалить', 'Delete') });
  mainEl.append(el('div', { className: 'suite-row suite-between' }, metaBar, el('div', { className: 'suite-row' }, dlBtn, delBtn)), editor);

  const renderMeta = (text: string) => {
    const m = analyzeNote(text);
    metaBar.replaceChildren(
      ...m.tags.map((tg) => el('span', { className: 'suite-tag', textContent: `#${tg}` })),
      ...m.links.map((lk) => el('span', { className: 'suite-tag', textContent: `[[${lk}]]` })),
      el('span', { className: 'suite-item-meta', textContent: `${L('Задачи', 'Tasks')}: ${m.doneTasks}/${m.openTasks + m.doneTasks}` }),
    );
  };

  const renderList = () => {
    const q = query.trim().toLowerCase();
    const filtered = notes.filter((n) => !q || n.body.toLowerCase().includes(q));
    listEl.replaceChildren(...filtered.map((n) => {
      const m = analyzeNote(n.body);
      const btn = el('button', { type: 'button', className: 'suite-item' + (n.id === selectedId ? ' active' : '') },
        el('div', { className: 'suite-item-title', textContent: m.title }),
        el('div', { className: 'suite-item-meta', textContent: `${m.tags.map((x) => '#' + x).join(' ') || 'Markdown'} · ${n.updatedAt}` }),
      );
      btn.addEventListener('click', () => { selectedId = n.id; loadEditor(); renderList(); });
      return btn;
    }));
  };

  const loadEditor = () => {
    const cur = notes.find((n) => n.id === selectedId) ?? notes[0];
    if (!cur) { editor.value = ''; metaBar.replaceChildren(); return; }
    selectedId = cur.id;
    editor.value = cur.body;
    renderMeta(cur.body);
  };

  editor.addEventListener('input', () => {
    const cur = notes.find((n) => n.id === selectedId);
    if (!cur) return;
    cur.body = editor.value;
    cur.updatedAt = new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
    save();
    renderMeta(cur.body);
    renderList();
  });

  newBtn.addEventListener('click', () => {
    const n: WebNote = { id: `note-${Date.now()}`, body: L('# Новая заметка\n\n- [ ] ', '# New Note\n\n- [ ] '), updatedAt: new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }) };
    notes.unshift(n);
    selectedId = n.id;
    save();
    loadEditor();
    renderList();
    editor.focus();
  });

  dlBtn.addEventListener('click', () => {
    const cur = notes.find((n) => n.id === selectedId);
    if (!cur) return;
    const m = analyzeNote(cur.body);
    download(new TextEncoder().encode(cur.body), `${m.title.replace(/[^a-zA-Z0-9а-яА-Я_-]+/g, '_') || 'note'}.md`, 'text/markdown');
  });

  delBtn.addEventListener('click', () => {
    notes = notes.filter((n) => n.id !== selectedId);
    selectedId = notes[0]?.id ?? '';
    save();
    loadEditor();
    renderList();
  });

  searchInput.addEventListener('input', () => { query = searchInput.value; renderList(); });
  fileInput.addEventListener('change', async () => {
    for (const f of Array.from(fileInput.files ?? [])) {
      const n: WebNote = { id: `note-${Date.now()}-${Math.random().toString(36).slice(2, 5)}`, body: await f.text(), updatedAt: new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }) };
      notes.unshift(n);
      selectedId = n.id;
    }
    save();
    loadEditor();
    renderList();
    fileInput.value = '';
  });

  loadEditor();
  renderList();
}
