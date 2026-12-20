// CAL42 on the web: local calendars over cal42-core (a calendar session in the engine worker, its snapshot kept in
// IndexedDB): day, week and month views, events with repetition (RRULE) and reminders, .ics import and export, Undo
// and Redo. Reminders appear while the tab is open (Notification API when allowed, otherwise in the page).
// Subscriptions by URL are not offered: the page may only connect to its own origin, so a feed is imported as a file.
import { el } from '../dom';
import { call, json } from '../engine';
import { language, t } from '../i18n';
import { icon } from '../icons';
import { segmented } from '../shell/kit';
import { type AppId, screenDrop, toolSetup } from '../shell/app';
import { SEP, ask, button, dropdown, notify } from '../shell/ui';
import { download, message } from '../shell/util';
import { chooseFiles, commScreen, emptyState, fileBytes, formSheet, getValue, keptHere, saveLater, searchField, sheetRow } from './comm';

type Calendar = { id: string; name: string; color: string; kind: string; visible: boolean; subscription: unknown };
type Day = { year: number; month: number; day: number };
type Occurrence = {
  event_id: string; instance_id: string; calendar_id: string; title: string; color: string; start_utc: number; end_utc: number;
  start_local: number; end_local: number; all_day: boolean; recurrence_id: number; recurring: boolean; is_override: boolean; status: string;
};
type CalEvent = {
  id: string; uid: string; calendar_id: string; title: string; location: string; notes: string; url: string; all_day: boolean;
  start: number; end: number; time_zone: string; rrule: string; exdates: number[]; rdates: number[]; recurrence_id: number | null;
  alarms: number[]; [key: string]: unknown;
};
type Placed = { index: number; instance_id: string; lane: number; lanes: number; start_minute: number; end_minute: number };
type View = 'day' | 'week' | 'month';

const KEY = 'calendar';
const HOUR = 48; // px per hour in the day and week grids
const BUILT_IN = new Set(['Work', 'Meetings', 'Personal', 'Family']);
const COLORS = ['#BE185D', '#4F46E5', '#A16207', '#127A3E', '#0E7490', '#C2410C', '#7C3AED', '#475569'];

/** Wall-clock seconds (the core's local times are wall clock written as UTC). */
const wall = (d: Day, hour = 0, minute = 0) => Date.UTC(d.year, d.month - 1, d.day, hour, minute) / 1000;
const dayOf = (seconds: number): Day => {
  const d = new Date(seconds * 1000);
  return { year: d.getUTCFullYear(), month: d.getUTCMonth() + 1, day: d.getUTCDate() };
};
const addDays = (d: Day, n: number) => dayOf(wall(d) + n * 86_400);
const sameDay = (a: Day, b: Day) => a.year === b.year && a.month === b.month && a.day === b.day;
const fmt = (seconds: number, options: Intl.DateTimeFormatOptions) =>
  new Intl.DateTimeFormat(language, { ...options, timeZone: 'UTC' }).format(new Date(seconds * 1000));
const time = (seconds: number) => fmt(seconds, { hour: '2-digit', minute: '2-digit' });
const isoDate = (seconds: number) => new Date(seconds * 1000).toISOString().slice(0, 10);
const isoTime = (seconds: number) => new Date(seconds * 1000).toISOString().slice(11, 16);

function weekStart(): 'monday' | 'sunday' | 'saturday' {
  try {
    const info = (new Intl.Locale(navigator.language) as Intl.Locale & { weekInfo?: { firstDay: number }; getWeekInfo?: () => { firstDay: number } });
    const first = (info.getWeekInfo?.() ?? info.weekInfo)?.firstDay;
    return first === 7 ? 'sunday' : first === 6 ? 'saturday' : 'monday';
  } catch {
    return 'monday';
  }
}

function timeZone(): string {
  try { return Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC'; } catch { return 'UTC'; }
}

export function setupCalendar() {
  toolSetup.calendar = buildCalendar;
}

function buildCalendar() {
  const id: AppId = 'calendar';
  const screen = commScreen(id, 'cal');
  const tz = timeZone();
  const start = weekStart();
  let session = 0;
  let view: View = 'week';
  const nowUtc = () => Math.floor(Date.now() / 1000);
  let today: Day = dayOf(nowUtc());
  let anchor: Day = today;
  let query = '';
  let calendars: Calendar[] = [];

  // MARK: Bar: range, previous/next, Today, Day/Week/Month, search, Undo/Redo
  const prev = el('button', { type: 'button', className: 'icon-button cal-prev', title: t('cal.previous'), aria: { label: t('cal.previous') } }, icon('prev'));
  const next = el('button', { type: 'button', className: 'icon-button cal-next', title: t('cal.next'), aria: { label: t('cal.next') } }, icon('next'));
  prev.addEventListener('click', () => step(-1));
  next.addEventListener('click', () => step(1));
  const todayButton = button(t('cal.today'), () => { anchor = today; void render(); }, { className: 'outline-button cal-today' });
  const views = segmented<View>({ value: view, label: t('cal.view'), items: [
    { value: 'day', label: t('cal.day') }, { value: 'week', label: t('cal.week') }, { value: 'month', label: t('cal.month') }],
  onChange: (v) => { view = v; void render(); } });
  views.classList.add('cal-views');
  views.querySelectorAll('button').forEach((b) => (b.textContent = b.getAttribute('aria-label')));
  const search = searchField(t('cal.search'), (v) => { query = v; void render(); });
  screen.barMiddle.append(prev, next, todayButton);
  const undo = el('button', { type: 'button', className: 'icon-button cal-undo', title: t('edit.undo'), aria: { label: t('edit.undo') } }, icon('undo'));
  const redo = el('button', { type: 'button', className: 'icon-button cal-redo', title: t('edit.redo'), aria: { label: t('edit.redo') } }, icon('redo'));
  undo.addEventListener('click', () => history('calUndo'));
  redo.addEventListener('click', () => history('calRedo'));
  screen.barEnd.append(views, search, undo, redo);

  // MARK: Side: New event, quick add, the month, calendars, import/export, reminders
  const add = button(t('cal.newEvent'), () => editEvent(), { icon: 'plus', className: 'pill-button cal-new' });
  const quick = el('input', { type: 'text', className: 'cal-quick', placeholder: t('cal.quickAdd'), aria: { label: t('cal.quickAdd') } });
  quick.addEventListener('keydown', async (e) => {
    if (e.key !== 'Enter' || !quick.value.trim()) return;
    e.preventDefault();
    const found = await json<{ title: string; start: number; end: number } | null>('calQuickAdd', quick.value.trim(), await call<number>('calUtcToLocal', nowUtc(), tz));
    if (!found) { notify(t('cal.quickAddFailed'), 'warn'); return; }
    quick.value = '';
    await editEvent(undefined, { title: found.title, start: found.start, end: found.end });
  });
  const mini = el('div', { className: 'cal-mini', aria: { label: t('cal.month') } });
  const calendarList = el('ul', { className: 'cal-calendars', aria: { label: t('cal.calendars') } });
  const addCalendar = el('button', { type: 'button', className: 'icon-button cal-add-calendar', title: t('cal.newCalendar'), aria: { label: t('cal.newCalendar') } }, icon('plus'));
  addCalendar.addEventListener('click', () => void editCalendar());
  const importButton = button(t('cal.import'), () => importFiles(), { icon: 'upload', className: 'outline-button cal-import' });
  const exportButton = button(t('cal.export'), async () => download(await call<string>('calExportAllIcs', session), 'Calendar.ics', 'text/calendar'),
    { icon: 'download', className: 'text-button cal-export' });
  const reminders = button(t('cal.allowReminders'), async () => {
    await Notification.requestPermission();
    syncReminderButton();
  }, { icon: 'info', className: 'text-button cal-reminders' });
  const syncReminderButton = () => { reminders.hidden = !('Notification' in window) || Notification.permission !== 'default'; };
  syncReminderButton();
  screen.side.append(add, quick, mini,
    el('div', { className: 'comm-side-head' }, el('h2', { textContent: t('cal.calendars') }), addCalendar), calendarList,
    importButton, exportButton, reminders,
    el('p', { className: 'comm-note', textContent: t('cal.webNote') }));
  keptHere(screen.privacy);

  const content = el('div', { className: 'cal-content' });
  screen.main.append(content);

  // MARK: Session and storage
  async function open() {
    try {
      session = await call<number>('calOpen', (await getValue<string>(KEY)) ?? '', tz, nowUtc());
    } catch (error) {
      notify(message(error), 'warn');
      session = await call<number>('calOpen', '', tz, nowUtc());
    }
    await render();
    setInterval(checkReminders, 30_000);
    void checkReminders();
  }

  async function changed() {
    await saveLater(KEY, () => call<string>('calSnapshot', session));
    await render();
  }

  async function history(name: 'calUndo' | 'calRedo') {
    if (await call<boolean>(name, session)) await changed();
  }

  const calendarName = (c: Calendar) => (BUILT_IN.has(c.id) && c.name === c.id ? t(`cal.builtin.${c.id}`) : c.name);

  // MARK: Drawing
  function step(direction: number) {
    if (view === 'month') {
      const m = anchor.month - 1 + direction;
      anchor = { year: anchor.year + Math.floor(m / 12), month: ((m % 12) + 12) % 12 + 1, day: 1 };
    } else anchor = addDays(anchor, direction * (view === 'week' ? 7 : 1));
    void render();
  }

  async function render() {
    if (!session) return;
    today = dayOf(await call<number>('calUtcToLocal', nowUtc(), tz));
    calendars = await json<Calendar[]>('calCalendars', session);
    const state = await json<{ canUndo: boolean; canRedo: boolean }>('calUndoState', session);
    undo.disabled = !state.canUndo;
    redo.disabled = !state.canRedo;
    views.set(view);
    drawCalendars();
    await drawMini();
    if (query) return drawSearch();
    if (view === 'month') await drawMonth();
    else await drawDays(view === 'week' ? await json<Day[]>('calWeekDays', anchor.year, anchor.month, anchor.day, start) : [anchor]);
  }

  function drawCalendars() {
    calendarList.replaceChildren(...calendars.map((c) => {
      const box = el('input', { type: 'checkbox', checked: c.visible, aria: { label: calendarName(c) } });
      box.style.setProperty('--cal', c.color);
      box.addEventListener('change', async () => { await call('calSetCalendarVisible', session, c.id, box.checked); await changed(); });
      const more = el('button', { type: 'button', className: 'icon-button', title: t('bar.more'), aria: { label: t('bar.more') } }, icon('more'));
      dropdown(more, () => [
        { label: t('cal.editCalendar'), icon: 'pen', run: () => editCalendar(c) },
        { label: t('cal.exportCalendar'), icon: 'download', run: async () => download(await call<string>('calExportCalendarIcs', session, c.id), `${calendarName(c)}.ics`, 'text/calendar') },
        SEP,
        { label: t('cal.deleteCalendar'), icon: 'trash', disabled: calendars.length < 2, run: async () => {
          if (!(await ask(t('cal.deleteCalendarQuestion', { name: calendarName(c) }), t('cal.deleteCalendar')))) return;
          await call('calRemoveCalendar', session, c.id);
          await changed();
        } },
      ], { alignEnd: true });
      return el('li', { className: 'cal-calendar' }, el('label', {}, box, el('span', { textContent: calendarName(c), dir: 'auto' })), more);
    }));
  }

  async function drawMini() {
    const grid = await json<Day[][]>('calMonthGrid', anchor.year, anchor.month, start, true);
    const head = fmt(wall({ ...anchor, day: 1 }), { month: 'long', year: 'numeric' });
    mini.replaceChildren(el('h2', { className: 'cal-mini-title', textContent: head }),
      el('div', { className: 'cal-mini-grid', role: 'grid' }, ...grid[0].map((d) => el('span', { className: 'cal-mini-weekday', textContent: fmt(wall(d), { weekday: 'narrow' }) })),
        ...grid.flat().map((d) => {
          const b = el('button', { type: 'button', textContent: String(d.day), className: `cal-mini-day${d.month !== anchor.month ? ' other' : ''}${sameDay(d, today) ? ' today' : ''}`,
            aria: { label: fmt(wall(d), { dateStyle: 'full' }), current: sameDay(d, anchor) ? 'date' : 'false' } });
          b.addEventListener('click', () => { anchor = d; if (view === 'month') view = 'day'; void render(); });
          return b;
        })));
  }

  function setTitle(text: string) {
    screen.title.textContent = text;
    document.title = `${text} — CAL42`;
  }

  async function drawDays(days: Day[]) {
    const first = days[0];
    const last = days[days.length - 1];
    setTitle(days.length === 1 ? fmt(wall(first), { dateStyle: 'full' })
      : new Intl.DateTimeFormat(language, { day: 'numeric', month: 'long', year: 'numeric', timeZone: 'UTC' }).formatRange(new Date(wall(first) * 1000), new Date(wall(last) * 1000)));
    const columns: HTMLElement[] = [];
    const heads: HTMLElement[] = [];
    const allDay: HTMLElement[] = [];
    for (const d of days) {
      const occurrences = await json<Occurrence[]>('calOccurrencesOnDay', session, d.year, d.month, d.day, tz);
      const timed = occurrences.filter((o) => !o.all_day);
      const placed = await json<Placed[]>('calDayLayout', JSON.stringify(timed), d.year, d.month, d.day, 15);
      heads.push(el('div', { className: `cal-day-head${sameDay(d, today) ? ' today' : ''}` },
        el('span', { textContent: fmt(wall(d), { weekday: 'short' }) }), el('strong', { textContent: String(d.day) })));
      allDay.push(el('div', { className: 'cal-all-day-cell' }, ...occurrences.filter((o) => o.all_day).map((o) => eventChip(o))));
      const column = el('div', { className: `cal-day-column${sameDay(d, today) ? ' today' : ''}`, dataset: { day: isoDate(wall(d)) } },
        ...placed.map((p) => eventBlock(timed[p.index], p, d)));
      column.addEventListener('click', (e) => {
        if (e.target !== column) return;
        const minutes = Math.floor((e.offsetY / HOUR) * 2) * 30;
        void editEvent(undefined, { start: wall(d, 0, minutes), end: wall(d, 0, minutes + 60) });
      });
      if (sameDay(d, today)) {
        const now = await call<number>('calUtcToLocal', nowUtc(), tz);
        const line = el('div', { className: 'cal-now' });
        line.style.top = `${((now - wall(d)) / 3600) * HOUR}px`;
        column.append(line);
      }
      columns.push(column);
    }
    const hours = el('div', { className: 'cal-hours' }, ...Array.from({ length: 24 }, (_, h) =>
      el('span', { textContent: h ? time(wall(first, h)) : '' })));
    const grid = el('div', { className: `cal-grid days-${days.length}` },
      el('div', { className: 'cal-grid-head' }, el('span', {}), ...heads),
      el('div', { className: 'cal-grid-all-day' }, el('span', { className: 'cal-all-day-label', textContent: t('cal.allDay') }), ...allDay),
      el('div', { className: 'cal-grid-scroll' }, el('div', { className: 'cal-grid-body' }, hours, ...columns)));
    content.replaceChildren(grid);
    grid.querySelector('.cal-grid-scroll')!.scrollTop = 7.5 * HOUR;
  }

  function eventBlock(o: Occurrence, p: Placed, d: Day): HTMLElement {
    const top = (p.start_minute / 60) * HOUR;
    const height = Math.max(18, ((p.end_minute - p.start_minute) / 60) * HOUR - 2);
    const block = el('button', { type: 'button', className: 'cal-event', dataset: { event: o.event_id, instance: o.instance_id },
      aria: { label: `${o.title}, ${time(o.start_local)}–${time(o.end_local)}` } },
    el('strong', { textContent: o.title || t('cal.untitled'), dir: 'auto' }), el('span', { textContent: `${time(o.start_local)}–${time(o.end_local)}` }));
    block.style.setProperty('--cal', o.color);
    Object.assign(block.style, { top: `${top}px`, height: `${height}px`, insetInlineStart: `${(p.lane / p.lanes) * 100}%`, width: `${100 / p.lanes}%` });
    dragToMove(block, o, d);
    return block;
  }

  function eventChip(o: Occurrence): HTMLElement {
    const chip = el('button', { type: 'button', className: 'cal-chip', dataset: { event: o.event_id, instance: o.instance_id } },
      o.all_day ? '' : el('span', { className: 'cal-chip-time', textContent: time(o.start_local) }), el('span', { textContent: o.title || t('cal.untitled'), dir: 'auto' }));
    chip.style.setProperty('--cal', o.color);
    chip.addEventListener('click', () => void editEvent(o));
    return chip;
  }

  /** Drag an event of the day or week grid to another time or day (15-minute steps); a click opens it. */
  function dragToMove(block: HTMLElement, o: Occurrence, d: Day) {
    block.addEventListener('pointerdown', (down) => {
      if (down.button !== 0) return;
      const startY = down.clientY;
      const startX = down.clientX;
      const columns = [...content.querySelectorAll<HTMLElement>('.cal-day-column')];
      const width = columns[0]?.getBoundingClientRect().width ?? 1;
      let moved = false;
      let minutes = 0;
      let days = 0;
      const move = (e: PointerEvent) => {
        if (!moved && Math.hypot(e.clientX - startX, e.clientY - startY) < 5) return;
        if (!moved) block.setPointerCapture(down.pointerId);
        moved = true;
        minutes = Math.round(((e.clientY - startY) / HOUR) * 4) * 15;
        days = columns.length > 1 ? Math.round((document.documentElement.dir === 'rtl' ? startX - e.clientX : e.clientX - startX) / width) : 0;
        block.style.transform = `translate(${days * width * (document.documentElement.dir === 'rtl' ? -1 : 1)}px, ${(minutes / 60) * HOUR}px)`;
        block.classList.add('dragging');
      };
      const up = async () => {
        block.removeEventListener('pointermove', move);
        block.removeEventListener('pointerup', up);
        block.removeEventListener('pointercancel', up);
        if (!moved) { void editEvent(o); return; }
        block.style.transform = '';
        block.classList.remove('dragging');
        if (!minutes && !days) return;
        if (o.recurring) { notify(t('cal.moveSeries'), 'warn'); await render(); return; }
        try {
          const event = await json<CalEvent>('calEvent', session, o.event_id);
          await call('calMoveEvent', session, o.event_id, event.start + minutes * 60 + days * 86_400);
          await changed();
        } catch (error) { notify(message(error), 'warn'); await render(); }
      };
      block.addEventListener('pointermove', move);
      block.addEventListener('pointerup', up);
      block.addEventListener('pointercancel', up);
    });
    void d;
  }

  async function drawMonth() {
    setTitle(fmt(wall({ ...anchor, day: 1 }), { month: 'long', year: 'numeric' }));
    const grid = await json<Day[][]>('calMonthGrid', anchor.year, anchor.month, start, true);
    const occurrences = await json<Occurrence[]>('calOccurrencesInMonth', session, anchor.year, anchor.month, start, tz);
    const byDay = new Map<string, Occurrence[]>();
    for (const o of occurrences) {
      for (let s = wall(dayOf(o.start_local)); s < Math.max(o.end_local, o.start_local + 1); s += 86_400) {
        const key = isoDate(s);
        byDay.set(key, [...(byDay.get(key) ?? []), o]);
      }
    }
    const cells = grid.flat().map((d) => {
      const list = byDay.get(isoDate(wall(d))) ?? [];
      const more = list.length > 3 ? el('button', { type: 'button', className: 'cal-more', textContent: t('cal.more', { count: list.length - 3 }) }) : null;
      more?.addEventListener('click', () => { anchor = d; view = 'day'; void render(); });
      const number = el('button', { type: 'button', className: 'cal-month-number', textContent: String(d.day), aria: { label: fmt(wall(d), { dateStyle: 'full' }) } });
      number.addEventListener('click', () => { anchor = d; view = 'day'; void render(); });
      const cell = el('div', { className: `cal-month-cell${d.month !== anchor.month ? ' other' : ''}${sameDay(d, today) ? ' today' : ''}`, dataset: { day: isoDate(wall(d)) } },
        number, ...list.slice(0, 3).map(eventChip), more);
      cell.addEventListener('dblclick', (e) => { if (e.target === cell) void editEvent(undefined, { start: wall(d, 9), end: wall(d, 10) }); });
      return cell;
    });
    content.replaceChildren(el('div', { className: 'cal-month' },
      ...grid[0].map((d) => el('span', { className: 'cal-month-weekday', textContent: fmt(wall(d), { weekday: 'short' }) })), ...cells));
  }

  async function drawSearch() {
    setTitle(t('cal.searchResults'));
    const events = await json<CalEvent[]>('calSearch', session, query);
    if (!events.length) { content.replaceChildren(emptyState('search', t('cal.noMatch', { query }))); return; }
    content.replaceChildren(el('ul', { className: 'comm-list cal-results' }, ...events.map((e) => {
      const b = el('button', { type: 'button', className: 'comm-row' },
        el('span', { className: 'comm-row-text' }, el('span', { className: 'comm-row-title', textContent: e.title || t('cal.untitled'), dir: 'auto' }),
          el('span', { className: 'comm-row-sub', textContent: e.all_day ? fmt(e.start, { dateStyle: 'medium' }) : fmt(e.start, { dateStyle: 'medium', timeStyle: 'short' }) })));
      b.addEventListener('click', () => { anchor = dayOf(e.start); query = ''; search.input.value = ''; view = 'day'; void render(); });
      return el('li', {}, b);
    })));
  }

  // MARK: Editing
  /** The event sheet for a new event (`start`/`end` wall clock) or an occurrence. */
  async function editEvent(o?: Occurrence, start?: { title?: string; start: number; end: number }) {
    const existing = o ? await json<CalEvent>('calEvent', session, o.event_id) : null;
    const begin = o ? o.start_local : start?.start ?? wall(anchor, 9);
    const end = o ? o.end_local : start?.end ?? begin + 3600;
    const allDay = o?.all_day ?? false;
    const titleInput = el('input', { name: 'title', value: existing?.title ?? start?.title ?? '', required: false, autofocus: true });
    const calendarSelect = el('select', { name: 'calendar' }, ...calendars.map((c) =>
      el('option', { value: c.id, textContent: calendarName(c), selected: c.id === (existing?.calendar_id ?? calendars.find((x) => x.visible)?.id) })));
    const allDayBox = el('input', { type: 'checkbox', name: 'allDay', checked: allDay });
    const startDate = el('input', { type: 'date', name: 'startDate', value: isoDate(begin), required: true });
    const startTime = el('input', { type: 'time', name: 'startTime', value: isoTime(begin), step: '300' });
    const endDate = el('input', { type: 'date', name: 'endDate', value: isoDate(allDay ? end - 86_400 : end), required: true });
    const endTime = el('input', { type: 'time', name: 'endTime', value: isoTime(end), step: '300' });
    const syncTimes = () => { startTime.hidden = endTime.hidden = allDayBox.checked; };
    allDayBox.addEventListener('change', syncTimes);
    syncTimes();
    const rule = existing?.rrule ?? '';
    const freq = /FREQ=(\w+)/.exec(rule)?.[1] ?? '';
    const repeat = el('select', { name: 'repeat' }, ...['', 'DAILY', 'WEEKLY', 'MONTHLY', 'YEARLY'].map((f) =>
      el('option', { value: f, textContent: t(`cal.repeat.${f || 'none'}`), selected: f === freq })));
    if (freq && rule !== `FREQ=${freq}`) repeat.append(el('option', { value: 'keep', textContent: t('cal.repeat.custom'), selected: true }));
    const alarm = existing?.alarms?.[0];
    const alert = el('select', { name: 'alert' }, ...[-1, 0, 5, 10, 15, 30, 60, 1440].map((m) =>
      el('option', { value: String(m), textContent: m < 0 ? t('cal.alert.none') : m === 0 ? t('cal.alert.atStart') : t('cal.alert.before', { minutes: m }),
        selected: m === (alarm ?? -1) })));
    const location = el('input', { name: 'location', value: existing?.location ?? '' });
    const notes = el('textarea', { name: 'notes', rows: 3, value: existing?.notes ?? '' });
    const scope = o?.recurring ? el('select', { name: 'scope' },
      el('option', { value: 'one', textContent: t('cal.scope.one') }), el('option', { value: 'all', textContent: t('cal.scope.all') })) : null;
    let remove = false;
    const deleteButton = existing ? el('button', { type: 'button', className: 'text-button cal-delete', textContent: t('cal.delete') }) : null;
    deleteButton?.addEventListener('click', () => { remove = true; deleteButton.closest('form')!.requestSubmit(); });
    const form = await formSheet(existing ? t('cal.editEvent') : t('cal.newEvent'), [
      sheetRow(t('cal.title'), titleInput),
      sheetRow(t('cal.calendar'), calendarSelect),
      el('label', { className: 'sheet-row' }, el('span', { textContent: t('cal.allDay') }), el('span', { className: 'cal-check' }, allDayBox)),
      el('div', { className: 'sheet-row' }, el('span', { textContent: t('cal.starts') }), el('span', { className: 'cal-when' }, startDate, startTime)),
      el('div', { className: 'sheet-row' }, el('span', { textContent: t('cal.ends') }), el('span', { className: 'cal-when' }, endDate, endTime)),
      sheetRow(t('cal.repeat'), repeat),
      sheetRow(t('cal.alert'), alert),
      sheetRow(t('cal.location'), location),
      sheetRow(t('cal.notes'), notes),
      scope ? sheetRow(t('cal.scope'), scope) : null,
    ], t('cal.save'), { className: 'cal-event-sheet', extra: deleteButton ? [deleteButton] : [] });
    if (!form) return;
    try {
      if (remove && existing && o) {
        if (scope?.value === 'one') await call('calDeleteOccurrence', session, o.event_id, o.recurrence_id);
        else await call('calDeleteEvent', session, o.event_id);
        await changed();
        return;
      }
      const at = (date: string, hhmm: string) => Date.UTC(+date.slice(0, 4), +date.slice(5, 7) - 1, +date.slice(8, 10), +hhmm.slice(0, 2) || 0, +hhmm.slice(3, 5) || 0) / 1000;
      const isAllDay = allDayBox.checked;
      const s = isAllDay ? at(startDate.value, '00:00') : at(startDate.value, startTime.value);
      let e = isAllDay ? at(endDate.value, '00:00') + 86_400 : at(endDate.value, endTime.value);
      if (e <= s) e = s + (isAllDay ? 86_400 : 3600);
      const minutes = Number(alert.value);
      const event: CalEvent = {
        ...(existing ?? { id: '', uid: '', url: '', exdates: [], rdates: [], recurrence_id: null }),
        calendar_id: calendarSelect.value, title: titleInput.value.trim(), location: location.value.trim(), notes: notes.value,
        all_day: isAllDay, start: s, end: e, time_zone: isAllDay ? '' : tz,
        rrule: repeat.value === 'keep' ? rule : repeat.value ? `FREQ=${repeat.value}` : '',
        alarms: minutes < 0 ? [] : [minutes],
      } as CalEvent;
      if (existing && o?.recurring && scope?.value === 'one') {
        await call('calUpdateOccurrence', session, o.event_id, o.recurrence_id, JSON.stringify({ ...event, rrule: '' }));
      } else if (existing) {
        if (existing.calendar_id !== event.calendar_id) await call('calMoveEventToCalendar', session, existing.id, event.calendar_id);
        await call('calUpdateEvent', session, JSON.stringify(event));
      } else await call('calAddEvent', session, JSON.stringify(event));
      await changed();
    } catch (error) {
      notify(message(error), 'warn');
    }
  }

  async function editCalendar(c?: Calendar) {
    const nameInput = el('input', { name: 'name', value: c ? calendarName(c) : '', required: true, autofocus: true });
    const color = el('select', { name: 'color', className: 'cal-color-select' }, ...COLORS.map((value, i) =>
      el('option', { value, textContent: t(`cal.color.${i}`), selected: value === (c?.color ?? COLORS[calendars.length % COLORS.length]) })));
    const form = await formSheet(c ? t('cal.editCalendar') : t('cal.newCalendar'), [sheetRow(t('cal.name'), nameInput), sheetRow(t('cal.colour'), color)], t('cal.save'));
    if (!form) return;
    if (c) await call('calUpdateCalendar', session, JSON.stringify({ ...c, name: nameInput.value.trim(), color: color.value }));
    else await call('calAddCalendar', session, nameInput.value.trim(), color.value);
    await changed();
  }

  async function importFiles(files?: File[]) {
    const chosen = files ?? await chooseFiles('.ics,.ical,.ifb,text/calendar', true);
    for (const file of chosen) {
      try {
        const report = await json<{ added: number; updated: number; skipped: number; warnings: string[]; event_ids: string[] }>('calImportIcs',
          session, new TextDecoder().decode(await fileBytes(file)), '');
        notify(t('cal.imported', { name: file.name, added: report.added, updated: report.updated }));
        const first = report.event_ids[0] && await json<CalEvent>('calEvent', session, report.event_ids[0]);
        if (first) anchor = dayOf(first.start);
      } catch (error) {
        notify(`${file.name}: ${message(error)}`, 'warn');
      }
    }
    if (chosen.length) await changed();
  }

  // MARK: Reminders while the tab is open
  const fired = new Set<string>();
  async function checkReminders() {
    if (!session) return;
    const now = nowUtc();
    const upcoming = await json<Occurrence[]>('calOccurrencesInRange', session, now - 120, now + 2 * 86_400, tz, true);
    for (const o of upcoming) {
      const event = await json<CalEvent>('calEvent', session, o.event_id).catch(() => null);
      for (const minutes of event?.alarms ?? []) {
        const at = o.start_utc - minutes * 60;
        const key = `${o.instance_id}/${minutes}`;
        if (at > now || at < now - 90 || fired.has(key)) continue;
        fired.add(key);
        const body = o.all_day ? t('cal.allDay') : `${time(o.start_local)}–${time(o.end_local)}`;
        if ('Notification' in window && Notification.permission === 'granted') new Notification(o.title || t('cal.untitled'), { body, tag: key });
        else notify(`${o.title || t('cal.untitled')} · ${body}`);
      }
    }
  }

  document.addEventListener('keydown', (e) => {
    const target = e.target as HTMLElement;
    if (screen.section.hidden || e.defaultPrevented || !(e.metaKey || e.ctrlKey) || e.altKey || /^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName) || document.querySelector('dialog[open]')) return;
    if (e.key.toLowerCase() === 'z') { e.preventDefault(); void history(e.shiftKey ? 'calRedo' : 'calUndo'); }
    else if (e.key.toLowerCase() === 'y') { e.preventDefault(); void history('calRedo'); }
  });
  screenDrop.calendar = (files) => { void importFiles(files.filter((f) => /\.(ics|ical|ifb)$/i.test(f.name))); };
  void open();
}
