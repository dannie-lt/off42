// NOT42 on the web: notes, checklists, links and files on walls, over not42-core (a notes session in the engine worker
// whose files — Markdown notes, attachments and `.not42-meta.json` — are kept in IndexedDB, the same folder the Mac
// and desktop apps keep on disk). Walls with cards, groups and connections; a list; Markdown with tasks, tags and
// [[links]]; trash; import of Markdown, text, Evernote .enex and NOT42 .zip; export of a note or a whole wall.
import { el } from '../dom';
import { call, json } from '../engine';
import { t } from '../i18n';
import { icon } from '../icons';
import { segmented } from '../shell/kit';
import { type AppId, screenDrop, toolSetup } from '../shell/app';
import { SEP, ask, button, dropdown, notify, tool } from '../shell/ui';
import { MIME, debounce, download, extension, message } from '../shell/util';
import { chooseFiles, commScreen, emptyState, fileBytes, formSheet, getValue, keptHere, navItem, openLink, saveLater, searchField, sheetRow, shortWhen } from './comm';

type Kind = 'note' | 'checklist' | 'sticky' | 'link' | 'file';
type Tint = 'none' | 'amber' | 'mint' | 'sky' | 'lavender' | 'rose';
type Note = { file_name: string; title: string; kind: Kind; tint: Tint; pinned: boolean; tags: string[]; links: string[]; link_url: string;
  attachment: string | null; open_tasks: number; done_tasks: number; modified_ms: number; size: number; excerpt: string; wall_id: string };
type Card = { file_name: string; title: string; kind: Kind; tint: Tint; pinned: boolean; x: number; y: number; width: number; height: number;
  excerpt: string; open_tasks: number; done_tasks: number };
type Group = { id: string; title: string; tint: Tint; x: number; y: number; width: number; height: number; [key: string]: unknown };
type Board = { wall: { id: string; title: string }; cards: Card[]; groups: Group[]; connections: { from: string; to: string }[] };
type Wall = { id: string; title: string };
type Task = { index: number; checked: boolean; text: string; indent: number };
type Trashed = { trash_name: string; original_name: string; title: string; deleted_ms: number };
type Hit = { file_name: string; title: string; snippet: string };

const KEY = 'notes.files';
const TINTS: Tint[] = ['none', 'amber', 'mint', 'sky', 'lavender', 'rose'];
const ZOOMS = [0.5, 0.67, 0.8, 1, 1.25, 1.5];

export function setupNotes() {
  toolSetup.notes = buildNotes;
}

function buildNotes() {
  const id: AppId = 'notes';
  const screen = commScreen(id, 'not');
  let session = 0;
  let walls: Wall[] = [];
  let wallId = '';
  let mode: 'wall' | 'list' | 'trash' = 'wall';
  let query = '';
  let tag = '';
  let selected = '';
  let connecting = '';
  let connectMode = false;
  let zoom = 1;
  let state: 'saved' | 'saving' = 'saved';

  // MARK: Bar: wall title and state, Wall | List, search, export
  const views = segmented<'wall' | 'list'>({ value: 'wall', label: t('notes.view'), items: [
    { value: 'wall', label: t('notes.wall') }, { value: 'list', label: t('notes.list') }], onChange: (v) => { mode = v; void render(); } });
  views.classList.add('notes-views');
  views.querySelectorAll('button').forEach((b) => (b.textContent = b.getAttribute('aria-label')));
  const stateText = el('span', { className: 'comm-state', role: 'status' });
  screen.title.after(stateText);
  const search = searchField(t('notes.search'), (v) => { query = v; void render(); });
  const share = el('button', { type: 'button', className: 'pill-button notes-export' }, icon('share'), el('span', { textContent: t('notes.export') }));
  dropdown(share, () => [
    { label: t('notes.exportWall'), icon: 'archive', run: async () => {
      const wall = walls.find((w) => w.id === wallId);
      download(await call<Uint8Array>('notesExportArchive', session, wallId, wall?.title ?? 'NOT42'), `${wall?.title ?? 'NOT42'}.zip`, 'application/zip');
    } },
    { label: t('notes.exportAll'), icon: 'archive', run: async () => download(await call<Uint8Array>('notesExportArchive', session, '', 'NOT42'), 'NOT42.zip', 'application/zip') },
    SEP,
    ...(['markdown', 'text', 'html'] as const).map((format) => ({ label: t(`notes.exportNote.${format}`), icon: 'download', disabled: !selected,
      run: async () => {
        const file = await call<string>('notesExportFileName', session, selected, format);
        download(await call<Uint8Array>('notesExportNote', session, selected, format), file, MIME[extension(file)] ?? 'text/plain');
      } })),
  ], { alignEnd: true });
  screen.barMiddle.append(views, search);
  screen.barEnd.append(share);

  // MARK: Tool strip: new cards, connect, group, arrange, zoom, import
  const connectTool = tool('link', t('notes.connect'), () => { connectMode = !connectMode; connecting = ''; syncTools(); void render(); });
  const zoomOut = tool('zoomOut', t('menu.zoomOut'), () => setZoom(-1));
  const zoomIn = tool('zoomIn', t('menu.zoomIn'), () => setZoom(1));
  const group = (...tools: HTMLElement[]) => el('div', { className: 'tool-group' }, ...tools);
  const strip = el('div', { className: 'toolbar strip notes-strip', role: 'toolbar', aria: { label: t('notes.tools') } },
    group(tool('plus', t('notes.newNote'), () => create('note')), tool('bulletList', t('notes.newChecklist'), () => create('checklist')),
      tool('globe', t('notes.newLink'), () => create('link')), tool('attach', t('notes.attachFile'), attachFiles)),
    group(connectTool, tool('frame', t('notes.newGroup'), newGroup), tool('grid', t('notes.arrange'), async () => { await call('notesArrangeWall', session, wallId); await changed(); })),
    group(zoomOut, zoomIn),
    group(tool('upload', t('notes.import'), () => importFiles())));
  const syncTools = () => {
    connectTool.setAttribute('aria-pressed', String(connectMode));
    zoomOut.disabled = zoom <= ZOOMS[0];
    zoomIn.disabled = zoom >= ZOOMS.at(-1)!;
    strip.hidden = mode !== 'wall';
  };

  // MARK: Side: New note, walls, tags, trash
  const add = button(t('notes.newNote'), () => create('note'), { icon: 'plus', className: 'pill-button notes-new' });
  const wallList = el('nav', { className: 'comm-nav notes-walls', aria: { label: t('notes.walls') } });
  const addWall = el('button', { type: 'button', className: 'icon-button notes-add-wall', title: t('notes.newWall'), aria: { label: t('notes.newWall') } }, icon('plus'));
  addWall.addEventListener('click', () => void editWall());
  const tagList = el('div', { className: 'chips notes-tags', role: 'radiogroup', aria: { label: t('notes.tags') } });
  const trashItem = navItem('trash', t('notes.trash'), () => { mode = 'trash'; selected = ''; void render(); });
  screen.side.append(add, el('div', { className: 'comm-side-head' }, el('h2', { textContent: t('notes.walls') }), addWall), wallList, tagList,
    el('nav', { className: 'comm-nav' }, trashItem));
  keptHere(screen.privacy);

  // MARK: Content: the wall or the list, and the open note
  const content = el('div', { className: 'notes-content' });
  const editor = el('aside', { className: 'notes-editor', aria: { label: t('notes.note') } });
  screen.main.append(strip, el('div', { className: 'notes-body' }, content, editor));

  async function open() {
    const files = await getValue<unknown[]>(KEY);
    session = await call<number>('notesOpen', files ? JSON.stringify(files) : '', Date.now(), Math.floor(Math.random() * 2 ** 31));
    await call('notesSetLabels', session, JSON.stringify({ my_wall: t('notes.myWall'), see: t('notes.see'), new_note: t('notes.untitled'),
      new_group: t('notes.untitledGroup'), first_task: t('notes.firstTask'), second_task: t('notes.secondTask') }));
    wallId = await call<string>('notesDefaultWallId', session);
    await render();
  }

  /** Stores the session's files after a change (one write at a time, the newest state last). */
  const persist = debounce(() => {
    void saveLater(KEY, async () => JSON.parse(await call<string>('notesFiles', session))).then(() => { state = 'saved'; drawState(); });
  }, 400);
  async function changed(redraw = true) {
    state = 'saving';
    drawState();
    await call('notesSetNow', session, Date.now());
    persist();
    if (redraw) await render();
  }
  const drawState = () => { stateText.textContent = state === 'saving' ? t('notes.saving') : t('notes.saved'); };

  async function render() {
    if (!session) return;
    walls = await json<Wall[]>('notesWalls', session);
    if (!walls.some((w) => w.id === wallId)) wallId = walls[0]?.id ?? '';
    const wall = walls.find((w) => w.id === wallId);
    screen.title.textContent = mode === 'trash' ? t('notes.trash') : wall?.title ?? 'NOT42';
    document.title = `${screen.title.textContent} — NOT42`;
    drawState();
    views.set(mode === 'list' ? 'list' : 'wall');
    syncTools();
    await drawSide();
    if (query) await drawSearch();
    else if (mode === 'trash') await drawTrash();
    else if (mode === 'list' || tag) await drawList();
    else await drawWall();
    await drawEditor();
  }

  async function drawSide() {
    const all = await json<Note[]>('notesList', session, '');
    wallList.replaceChildren(...walls.map((w) => {
      const count = all.filter((n) => n.wall_id === w.id).length;
      const item = navItem('notes', w.title, () => { wallId = w.id; mode = mode === 'trash' ? 'wall' : mode; tag = ''; selected = ''; void render(); });
      item.querySelector('.comm-nav-label')!.replaceChildren(el('span', { textContent: w.title, dir: 'auto' }),
        el('small', { textContent: t('notes.cards', { count }) }));
      item.setCurrent(w.id === wallId && mode !== 'trash');
      item.addEventListener('contextmenu', (e) => { e.preventDefault(); void editWall(w); });
      item.dataset.wall = w.id;
      return item;
    }));
    const tags = await json<{ tag: string; count: number }[] | string[]>('notesTags', session);
    const names = tags.map((x) => (typeof x === 'string' ? x : x.tag));
    tagList.replaceChildren(...names.map((name) => {
      const b = el('button', { type: 'button', role: 'radio', textContent: `#${name}`, aria: { checked: String(tag === name) } });
      b.addEventListener('click', () => { tag = tag === name ? '' : name; void render(); });
      return b;
    }));
    tagList.hidden = !names.length;
    trashItem.setCurrent(mode === 'trash');
    trashItem.setCount((await json<Trashed[]>('notesTrash', session)).length);
  }

  // MARK: Wall
  async function drawWall() {
    const board = await json<Board>('notesWallBoard', session, wallId);
    const width = Math.max(1200, ...board.cards.map((c) => c.x + c.width + 200), ...board.groups.map((g) => g.x + g.width + 200));
    const height = Math.max(800, ...board.cards.map((c) => c.y + c.height + 200), ...board.groups.map((g) => g.y + g.height + 200));
    const surface = el('div', { className: `notes-board${connectMode ? ' connecting' : ''}` });
    Object.assign(surface.style, { width: `${width}px`, height: `${height}px`, transform: `scale(${zoom})` });
    const ns = 'http://www.w3.org/2000/svg';
    const lines = document.createElementNS(ns, 'svg');
    lines.setAttribute('class', 'notes-connections');
    lines.setAttribute('width', String(width));
    lines.setAttribute('height', String(height));
    const center = (name: string) => {
      const c = board.cards.find((x) => x.file_name === name);
      return c ? [c.x + c.width / 2, c.y + c.height / 2] : null;
    };
    for (const link of board.connections) {
      const [a, b] = [center(link.from), center(link.to)];
      if (!a || !b) continue;
      const path = document.createElementNS(ns, 'path');
      const mid = (a[0] + b[0]) / 2;
      path.setAttribute('d', `M${a[0]} ${a[1]} C${mid} ${a[1]} ${mid} ${b[1]} ${b[0]} ${b[1]}`);
      lines.append(path);
    }
    surface.append(lines, ...board.groups.map(groupFrame), ...board.cards.map(cardNode));
    const scroller = el('div', { className: 'notes-wall', dataset: { wall: wallId } }, el('div', { className: 'notes-board-size' }, surface));
    const size = scroller.firstElementChild as HTMLElement;
    Object.assign(size.style, { width: `${width * zoom}px`, height: `${height * zoom}px` });
    const previous = content.querySelector('.notes-wall');
    content.replaceChildren(scroller);
    if (previous) { scroller.scrollLeft = previous.scrollLeft; scroller.scrollTop = previous.scrollTop; }
    if (!board.cards.length && !board.groups.length) scroller.append(emptyState('notes', t('notes.emptyWall')));
    scroller.addEventListener('dblclick', (e) => {
      if (e.target !== surface && e.target !== scroller) return;
      const r = surface.getBoundingClientRect();
      void create('note', { x: (e.clientX - r.left) / zoom, y: (e.clientY - r.top) / zoom });
    });
  }

  function groupFrame(g: Group): HTMLElement {
    const node = el('div', { className: `notes-group tint-${g.tint}`, dataset: { group: g.id } },
      el('span', { className: 'notes-group-title', textContent: g.title, dir: 'auto' }));
    Object.assign(node.style, { left: `${g.x}px`, top: `${g.y}px`, width: `${g.width}px`, height: `${g.height}px` });
    drag(node.firstElementChild as HTMLElement, node, async (dx, dy) => { await call('notesMoveGroup', session, g.id, dx, dy); await changed(); },
      async () => {
        const title = el('input', { name: 'title', value: g.title, autofocus: true });
        const remove = el('button', { type: 'button', className: 'text-button', textContent: t('notes.deleteGroup') });
        let removing = false;
        remove.addEventListener('click', () => { removing = true; remove.closest('form')!.requestSubmit(); });
        if (!(await formSheet(t('notes.group'), [sheetRow(t('notes.title'), title)], t('notes.save'), { extra: [remove] }))) return;
        if (removing) await call('notesDeleteGroup', session, g.id);
        else await call('notesRenameGroup', session, g.id, title.value.trim());
        await changed();
      });
    return node;
  }

  function cardNode(c: Card): HTMLElement {
    const tasks = c.open_tasks + c.done_tasks;
    const node = el('article', { className: `notes-card tint-${c.tint} kind-${c.kind}${c.file_name === selected ? ' selected' : ''}${c.file_name === connecting ? ' connecting' : ''}`,
      tabIndex: 0, dataset: { note: c.file_name }, aria: { label: c.title } },
    el('h3', { textContent: c.title, dir: 'auto' }, c.pinned ? icon('pin', 'icon small') : null),
    el('p', { className: 'notes-excerpt', textContent: c.excerpt, dir: 'auto' }),
    tasks ? el('span', { className: 'notes-progress', textContent: t('notes.tasksDone', { done: c.done_tasks, total: tasks }) }) : null,
    el('span', { className: 'notes-resize', aria: { hidden: 'true' } }));
    Object.assign(node.style, { left: `${c.x}px`, top: `${c.y}px`, width: `${c.width}px`, height: `${c.height}px` });
    node.addEventListener('keydown', (e) => { if (e.key === 'Enter') void select(c.file_name); });
    drag(node, node, async (dx, dy) => { await call('notesMoveCard', session, c.file_name, c.x + dx, c.y + dy); await changed(); }, () => cardClick(c));
    const handle = node.querySelector<HTMLElement>('.notes-resize')!;
    handle.addEventListener('pointerdown', (down) => {
      down.stopPropagation();
      handle.setPointerCapture(down.pointerId);
      const move = (e: PointerEvent) => {
        node.style.width = `${Math.max(160, c.width + (e.clientX - down.clientX) / zoom)}px`;
        node.style.height = `${Math.max(90, c.height + (e.clientY - down.clientY) / zoom)}px`;
      };
      const up = async () => {
        handle.removeEventListener('pointermove', move);
        handle.removeEventListener('pointerup', up);
        await call('notesResizeCard', session, c.file_name, parseFloat(node.style.width), parseFloat(node.style.height));
        await changed();
      };
      handle.addEventListener('pointermove', move);
      handle.addEventListener('pointerup', up);
    });
    return node;
  }

  async function cardClick(c: Card) {
    if (!connectMode) return select(c.file_name);
    if (!connecting) { connecting = c.file_name; await render(); return; }
    if (connecting !== c.file_name) await call('notesToggleConnection', session, connecting, c.file_name);
    connecting = '';
    await changed();
  }

  /** Pointer drag of a card or group (`node` moves, `handle` grabs); a click without movement calls `click`. */
  function drag(handle: HTMLElement, node: HTMLElement, done: (dx: number, dy: number) => Promise<void>, click: () => unknown) {
    handle.addEventListener('pointerdown', (down) => {
      if (down.button !== 0) return;
      down.stopPropagation();
      let moved = false;
      const move = (e: PointerEvent) => {
        const dx = (e.clientX - down.clientX) / zoom;
        const dy = (e.clientY - down.clientY) / zoom;
        if (!moved && Math.hypot(dx, dy) < 4) return;
        if (!moved) handle.setPointerCapture(down.pointerId);
        moved = true;
        node.style.translate = `${dx}px ${dy}px`;
        node.classList.add('dragging');
      };
      const up = async (e: PointerEvent) => {
        handle.removeEventListener('pointermove', move);
        handle.removeEventListener('pointerup', up);
        if (!moved) { await click(); return; }
        node.style.translate = '';
        node.classList.remove('dragging');
        try { await done((e.clientX - down.clientX) / zoom, (e.clientY - down.clientY) / zoom); } catch (error) { notify(message(error), 'warn'); }
      };
      handle.addEventListener('pointermove', move);
      handle.addEventListener('pointerup', up);
    });
  }

  function setZoom(direction: number) {
    const i = ZOOMS.findIndex((z) => z >= zoom);
    zoom = ZOOMS[Math.max(0, Math.min(ZOOMS.length - 1, i + direction))];
    void render();
  }

  // MARK: List, search, trash
  async function drawList() {
    const notes = await json<Note[]>('notesList', session, JSON.stringify({ wall_id: tag ? '' : wallId, tag, kind: null, search: '', sort: 'ModifiedNewest', pinned_first: true }));
    content.replaceChildren(notes.length ? el('ul', { className: 'comm-list notes-list' }, ...notes.map((n) => noteRow(n.file_name, n.title, n.excerpt, n.modified_ms, n.tint)))
      : emptyState('notes', t('notes.emptyList')));
  }

  async function drawSearch() {
    const hits = await json<Hit[]>('notesSearch', session, query);
    content.replaceChildren(hits.length ? el('ul', { className: 'comm-list notes-list' }, ...hits.map((h) => noteRow(h.file_name, h.title, h.snippet)))
      : emptyState('search', t('notes.noMatch', { query })));
  }

  function noteRow(name: string, title: string, sub: string, modified?: number, tint: Tint = 'none'): HTMLElement {
    const b = el('button', { type: 'button', className: `comm-row notes-row tint-${tint}`, dataset: { note: name }, aria: { current: String(name === selected) } },
      el('span', { className: 'comm-row-text' },
        el('span', { className: 'comm-row-line' }, el('span', { className: 'comm-row-title', textContent: title, dir: 'auto' }),
          modified ? el('span', { className: 'comm-row-when', textContent: shortWhen(modified) }) : null),
        el('span', { className: 'comm-row-sub', textContent: sub, dir: 'auto' })));
    b.addEventListener('click', () => void select(name));
    return el('li', {}, b);
  }

  async function drawTrash() {
    const trashed = await json<Trashed[]>('notesTrash', session);
    const empty = button(t('notes.emptyTrash'), async () => {
      if (!(await ask(t('notes.emptyTrashQuestion', { count: trashed.length }), t('notes.emptyTrash')))) return;
      await call('notesEmptyTrash', session);
      await changed();
    }, { icon: 'trash', className: 'outline-button' });
    empty.disabled = !trashed.length;
    content.replaceChildren(el('div', { className: 'comm-pane-head' }, el('h2', { textContent: t('notes.trash') }), empty),
      trashed.length ? el('ul', { className: 'comm-list notes-list' }, ...trashed.map((n) => el('li', { className: 'comm-row notes-trashed' },
        el('span', { className: 'comm-row-text' }, el('span', { className: 'comm-row-title', textContent: n.title, dir: 'auto' }),
          el('span', { className: 'comm-row-sub', textContent: shortWhen(n.deleted_ms) })),
        button(t('notes.restore'), async () => { await call('notesRestore', session, n.trash_name); await changed(); }, { className: 'text-button' }),
        button(t('notes.deleteForever'), async () => { await call('notesDeleteFromTrash', session, n.trash_name); await changed(); }, { className: 'text-button' }))))
        : emptyState('trash', t('notes.trashEmpty')));
  }

  // MARK: The open note
  async function select(name: string) {
    selected = name;
    await render();
    editor.querySelector<HTMLTextAreaElement>('textarea')?.focus();
  }

  async function drawEditor() {
    const note = selected ? await json<Note>('notesNote', session, selected).catch(() => null) : null;
    editor.hidden = !note;
    content.querySelectorAll('.notes-card.selected, .notes-row[aria-current="true"]').forEach((n) => {
      if ((n as HTMLElement).dataset.note !== selected) n.classList.remove('selected');
    });
    if (!note) { selected = ''; editor.replaceChildren(); return; }
    const text = await call<string>('notesRead', session, note.file_name);
    const title = el('input', { className: 'notes-title', value: note.title, aria: { label: t('notes.title') } });
    title.addEventListener('change', async () => {
      if (!title.value.trim()) return;
      const renamed = await json<Note>('notesSetTitle', session, note.file_name, title.value.trim());
      selected = renamed.file_name;
      await changed();
    });
    const body = el('textarea', { className: 'notes-text', value: text, spellcheck: true, aria: { label: t('notes.text') }, dir: 'auto' });
    const write = debounce(async () => {
      try {
        await call('notesWrite', session, note.file_name, body.value);
        await changed(false);
        await drawTasks();
        // The wall keeps its scroll position; only the card's text changes.
        const card = content.querySelector<HTMLElement>(`[data-note="${CSS.escape(note.file_name)}"] .notes-excerpt`);
        if (card) card.textContent = (await json<Note>('notesNote', session, note.file_name)).excerpt;
      } catch (error) { notify(message(error), 'warn'); }
    }, 350);
    body.addEventListener('input', write);
    const tasks = el('ul', { className: 'notes-tasks', aria: { label: t('notes.tasks') } });
    async function drawTasks() {
      const list = await json<Task[]>('notesTasks', session, note!.file_name);
      tasks.replaceChildren(...list.map((task) => {
        const box = el('input', { type: 'checkbox', checked: task.checked, aria: { label: task.text } });
        box.addEventListener('change', async () => {
          await call('notesToggleTask', session, note!.file_name, task.index);
          body.value = await call<string>('notesRead', session, note!.file_name);
          await changed();
        });
        return el('li', { className: task.checked ? 'done' : '' }, el('label', {}, box, el('span', { textContent: task.text, dir: 'auto' })));
      }));
      tasks.hidden = !list.length;
    }
    await drawTasks();
    const addTask = el('input', { className: 'notes-add-task', placeholder: t('notes.addTask'), aria: { label: t('notes.addTask') } });
    addTask.addEventListener('keydown', async (e) => {
      if (e.key !== 'Enter' || !addTask.value.trim()) return;
      e.preventDefault();
      await call('notesAppendTask', session, note.file_name, addTask.value.trim());
      addTask.value = '';
      body.value = await call<string>('notesRead', session, note.file_name);
      await drawTasks();
      await changed(false);
    });
    const tints = el('div', { className: 'notes-tints', role: 'radiogroup', aria: { label: t('notes.colour') } }, ...TINTS.map((tint) => {
      const b = el('button', { type: 'button', role: 'radio', className: `notes-tint tint-${tint}`, title: t(`notes.tint.${tint}`),
        aria: { label: t(`notes.tint.${tint}`), checked: String(note.tint === tint) } });
      b.addEventListener('click', async () => { await call('notesSetTint', session, note.file_name, tint); await changed(); });
      return b;
    }));
    const pin = tool('pin', note.pinned ? t('notes.unpin') : t('notes.pin'), async () => { await call('notesTogglePin', session, note.file_name); await changed(); });
    pin.setAttribute('aria-pressed', String(note.pinned));
    const more = el('button', { type: 'button', className: 'icon-button', title: t('bar.more'), aria: { label: t('bar.more') } }, icon('more'));
    dropdown(more, () => [
      ...walls.filter((w) => w.id !== note.wall_id).map((w) => ({ label: t('notes.moveTo', { wall: w.title }), icon: 'moveRight',
        run: async () => { await call('notesMoveToWall', session, note.file_name, w.id); await changed(); } })),
      SEP,
      { label: t('notes.delete'), icon: 'trash', run: async () => { await call('notesDelete', session, note.file_name); selected = ''; notify(t('notes.trashed')); await changed(); } },
    ], { alignEnd: true });
    const close = el('button', { type: 'button', className: 'icon-button', title: t('files.close'), aria: { label: t('files.close') } }, icon('close'));
    close.addEventListener('click', () => { selected = ''; void render(); });
    const extra: HTMLElement[] = [];
    if (note.kind === 'link') {
      const url = el('input', { type: 'url', className: 'notes-url', value: note.link_url, placeholder: 'https://', aria: { label: t('notes.address') } });
      url.addEventListener('change', async () => { await call('notesSetLinkUrl', session, note.file_name, url.value.trim()); await changed(false); });
      extra.push(el('div', { className: 'notes-link' }, url, button(t('notes.openLink'), () => /^https?:\/\//i.test(url.value) && openLink(url.value), { icon: 'external', className: 'text-button' })));
    }
    if (note.kind === 'file' && note.attachment) {
      extra.push(button(t('notes.downloadFile', { name: note.attachment }), async () =>
        download(await call<Uint8Array>('notesReadFileCard', session, note.file_name), note.attachment!, MIME[extension(note.attachment!)] ?? 'application/octet-stream'),
      { icon: 'download', className: 'outline-button' }));
    }
    const backlinks = await json<string[] | Note[]>('notesBacklinks', session, note.file_name).catch(() => []);
    const back = backlinks.length ? el('div', { className: 'notes-backlinks' }, el('h3', { textContent: t('notes.backlinks') }),
      ...backlinks.map((b) => {
        const name = typeof b === 'string' ? b : b.file_name;
        const link = el('button', { type: 'button', className: 'text-button', textContent: typeof b === 'string' ? b.replace(/\.md$/, '') : b.title });
        link.addEventListener('click', () => void select(name));
        return link;
      })) : null;
    editor.replaceChildren(el('div', { className: 'notes-editor-head' }, title, pin, more, close), tints, ...extra, tasks,
      note.kind === 'checklist' ? addTask : '', body, back ?? '');
  }

  // MARK: Creating, importing
  async function create(kind: Kind, position?: { x: number; y: number }) {
    if (mode !== 'wall') { mode = 'wall'; tag = ''; }
    const created = await json<Note>('notesCreate', session, JSON.stringify({ title: '', body: kind === 'link' ? '' : null, kind,
      tint: kind === 'sticky' ? 'amber' : 'none', link_url: '', wall_id: wallId, position: position ?? null }));
    selected = created.file_name;
    await changed();
    editor.querySelector<HTMLInputElement>(kind === 'link' ? '.notes-url' : '.notes-title')?.select();
  }

  async function newGroup() {
    const board = await json<Board>('notesWallBoard', session, wallId);
    const y = Math.max(40, ...board.cards.map((c) => c.y + c.height + 40), ...board.groups.map((g) => g.y + g.height + 40));
    await call('notesCreateGroup', session, t('notes.untitledGroup'), 'amber', 40, y, 640, 320, wallId);
    await changed();
  }

  async function attachFiles() {
    for (const file of await chooseFiles('', true)) {
      try {
        const created = await json<Note>('notesAttachFile', session, file.name, await fileBytes(file), wallId, '');
        selected = created.file_name;
      } catch (error) { notify(`${file.name}: ${message(error)}`, 'warn'); }
    }
    await changed();
  }

  async function importFiles(files?: File[]) {
    const chosen = files ?? await chooseFiles('.md,.markdown,.txt,.enex,.zip,text/markdown,text/plain', true);
    let notes = 0;
    for (const file of chosen) {
      try {
        const report = await json<{ notes: number; files: number; skipped: number }>('notesImportFile', session, file.name,
          await fileBytes(file), file.lastModified || -1, wallId);
        notes += report.notes + report.files;
      } catch (error) { notify(`${file.name}: ${message(error)}`, 'warn'); }
    }
    if (chosen.length) {
      notify(t('notes.imported', { count: notes }));
      await changed();
    }
  }

  async function editWall(w?: Wall) {
    const title = el('input', { name: 'title', value: w?.title ?? '', required: true, autofocus: true });
    let removing = false;
    const remove = w && walls.length > 1 ? el('button', { type: 'button', className: 'text-button', textContent: t('notes.deleteWall') }) : null;
    remove?.addEventListener('click', () => { removing = true; remove.closest('form')!.requestSubmit(); });
    if (!(await formSheet(w ? t('notes.renameWall') : t('notes.newWall'), [sheetRow(t('notes.title'), title)], t('notes.save'), { extra: remove ? [remove] : [] }))) return;
    if (w && removing) {
      if (!(await ask(t('notes.deleteWallQuestion', { name: w.title }), t('notes.deleteWall')))) return;
      await call('notesDeleteWall', session, w.id);
    } else if (w) await call('notesRenameWall', session, w.id, title.value.trim());
    else wallId = (await json<Wall>('notesCreateWall', session, title.value.trim())).id;
    mode = 'wall';
    await changed();
  }

  screenDrop.notes = (files) => {
    const notesFiles = files.filter((f) => /\.(md|markdown|txt|enex|zip)$/i.test(f.name));
    if (notesFiles.length) void importFiles(notesFiles);
    const others = files.filter((f) => !notesFiles.includes(f));
    if (others.length) void (async () => {
      for (const file of others) await call('notesAttachFile', session, file.name, await fileBytes(file), wallId, '');
      await changed();
    })();
  };
  void open();
}
