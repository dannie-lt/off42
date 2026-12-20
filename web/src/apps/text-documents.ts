// DOC42 for files that are text (DESIGN.md, "Files with meaningful markup" and "Plain-text and source files", as on
// the Mac): Markdown and HTML are edited as their own text, plain-text and source files in the text editor.
//
// - Markdown/HTML (`viewMarkup`): the formatted view is drawn from the engine's blocks (doc42-core `markup`) on the
//   same contenteditable page as other documents; every `beforeinput` is cancelled and sent as a markup command, and
//   only the blocks the change names are drawn again. Undo/Redo put source snapshots back (`MarkupHistory`). The
//   formatted view is Continuous (not paginated; printing still lays out pages); Text in the status bar shows the
//   file's text in the text editor, and those edits become one `source` command when Continuous returns or the file is
//   saved. Saving writes the source in the encoding it was read with, byte for byte when nothing changed.
// - Text and source files (`viewTextFile`): the text editor only (no other view).
// Save As… (File menu) writes every format DOC42 writes here; another format becomes the open file (shell `saveAs`).
import { el } from '../dom';
import { call, callTransferring, json } from '../engine';
import { language, t } from '../i18n';
import { icon } from '../icons';
import { type Context, type Editor, fullScreenItem, isMod, toggleTool, zoomControl } from '../shell/app';
import { numberField, pair } from '../shell/kit';
import { type MenuItem, SEP, ask, attempt, dropdown, notify, showStats, tool, showAttached } from '../shell/ui';
import { MAC, bytesText, message, number, shortcut, stem } from '../shell/util';
import { CodeEditor } from './code-editor';
import { type DocView, rememberedView, statusBar, viewSwitch } from './doc-views';
import { documentKind, printPdf, saveFormats } from './documents';
import { type Leaf, type MarkupBlock, type MarkupChange, MarkupHistory, type TextMeta, blockLeaves, blockStarts, fileDetails,
  convertibleSource, findAll, lineCount, locate, sourceDiff, withoutImgTags } from './text-model';

type SourceFile = TextMeta & { text: string; language: string; indentUnit: string };
type Language = { id: string; name: string; lineComment: string | null; blockComment: [string, string] | null };

let languageList: Promise<Language[]> | undefined;
const languages = () => (languageList ??= json<Language[]>('sourceLanguages').catch((error) => {
  languageList = undefined;
  throw error;
}));

/** The language's name as shown in the status bar; plain text is named in the interface language. */
const languageName = (id: string, lang?: Language) => id === 'text' ? t('doc.plainText') : lang?.name ?? id;

const utf8 = (text: string) => new TextEncoder().encode(text);

/** Converts the file's text to another document format through the rich-document path (Save As…). */
async function convertText(bytes: Uint8Array, from: string, to: string, title = '', textOnly = bytes): Promise<Uint8Array> {
  // PDF: the text laid out as DOC42 prints it (a copy; the editor stays on its file), with the fonts its text needs
  // (asked of `textOnly`, the same text without pictures by relative path, which the font scan does not resolve).
  if (to === 'pdf') {
    return printPdf(() => call<string>('documentFontNeeds', textOnly, from),
      (options) => call<Uint8Array>('documentPdfWith', bytes, from, options), title);
  }
  try {
    return await call<Uint8Array>('documentConvert', bytes, from, to, false);
  } catch (error) {
    const text = message(error);
    if (!/package parts/.test(text)) throw error;
    if (!(await ask(t('doc.convertAnyway', { error: text, format: to.toUpperCase() }), t('common.convertAnyway')))) throw new Error('');
    return call<Uint8Array>('documentConvert', bytes, from, to, true);
  }
}

// MARK: - Shared pieces

type Field = { label: string; value: string; placeholder?: string; disabled?: boolean };

/** A small form in a dialog: resolves with the field values, `'extra'` for the extra button, or null when cancelled. */
function formDialog(title: string, fields: Field[], ok: string, extra?: string): Promise<string[] | 'extra' | null> {
  return new Promise((resolve) => {
    const inputs = fields.map((f) => el('input', { type: 'text', value: f.value, placeholder: f.placeholder ?? '', disabled: !!f.disabled,
      spellcheck: false, aria: { label: f.label.replace(/[:：]\s*$/, '') } }));
    const rows = fields.map((f, i) => el('label', { className: 'text-dialog-row' }, el('span', { textContent: f.label }), inputs[i]));
    const okButton = el('button', { type: 'submit', className: 'pill-button', textContent: ok });
    const cancel = el('button', { type: 'button', className: 'tool with-text', textContent: t('common.cancel') });
    const extraButton = extra ? el('button', { type: 'button', className: 'tool with-text text-dialog-extra', textContent: extra }) : null;
    const form = el('form', { className: 'slide-dialog-form' }, el('h2', { textContent: title }), ...rows,
      el('div', { className: 'dialog-actions' }, extraButton, cancel, okButton));
    const dialog = el('dialog', { className: 'slide-dialog text-dialog', aria: { label: title } }, form);
    let result: string[] | 'extra' | null = null;
    dialog.addEventListener('close', () => {
      dialog.remove();
      resolve(result);
    });
    cancel.onclick = () => dialog.close();
    if (extraButton) extraButton.onclick = () => { result = 'extra'; dialog.close(); };
    form.onsubmit = (e) => {
      e.preventDefault();
      result = inputs.map((i) => i.value);
      dialog.close();
    };
    document.body.append(dialog);
    showAttached(dialog);
    const first = inputs.find((i) => !i.disabled && !i.value) ?? inputs.find((i) => !i.disabled);
    first?.focus();
    first?.select();
  });
}

/** Go to Line: the line number dialog of the text editor. */
async function goToLine(editor: CodeEditor) {
  const max = lineCount(editor.value);
  const answer = await formDialog(t('doc.goToLineTitle'), [{ label: t('doc.lineNumber', { max: number(max) }),
    value: String(editor.position().line) }], t('doc.goToLineTitle'));
  if (!Array.isArray(answer)) return editor.focus();
  const line = Math.round(Number(answer[0].trim()));
  if (!Number.isFinite(line) || line < 1) return editor.focus();
  editor.goToLine(Math.min(line, max));
}

/** What the find bar searches: the text editor's text, or the formatted text of a Markdown/HTML file. */
type FindTarget = {
  text: () => string;
  select: (from: number, to: number) => void;
  mark?: (matches: [number, number][], current: number) => void;
  clear?: () => void;
  replace: (from: number, to: number, text: string) => Promise<void>;
  replaceAll: (find: string, replacement: string, matchCase: boolean) => Promise<number>;
  editable: () => boolean;
  focus: () => void;
  selectedText: () => string;
};

/** The find and replace bar above the text (same controls as the document editor). */
function findBar(target: () => FindTarget) {
  const findInput = el('input', { type: 'search', placeholder: t('xls.find'), aria: { label: t('xls.find') }, spellcheck: false });
  const replaceInput = el('input', { type: 'text', placeholder: t('xls.replaceWith'), aria: { label: t('xls.replaceWith') }, spellcheck: false });
  const caseBox = el('input', { type: 'checkbox' });
  const status = el('span', { className: 'find-status', aria: { live: 'polite' } });
  const prev = tool('prev', t('xls.findPrevious'), () => go(-1));
  const next = tool('next', t('xls.findNext'), () => go(1));
  const replaceOne = el('button', { type: 'button', className: 'tool with-text', textContent: t('xls.replace') });
  const replaceEvery = el('button', { type: 'button', className: 'tool with-text', textContent: t('xls.replaceAll') });
  const close = tool('close', t('files.close'), () => hide());
  const bar = el('div', { className: 'find-bar doc-find-bar', role: 'search', hidden: true },
    findInput, prev, next, status, el('label', { className: 'xls-check' }, caseBox, el('span', { textContent: t('doc.matchCase') })),
    replaceInput, replaceOne, replaceEvery, close);
  let matches: [number, number][] = [];
  let index = -1;
  const show = (select: boolean) => {
    const now = matches[index];
    status.textContent = !findInput.value ? '' : matches.length
      ? t('doc.matchOf', { index: number(index + 1), count: number(matches.length) }) : t('doc.noMatches');
    const editable = target().editable();
    replaceOne.disabled = !now || !editable;
    replaceEvery.disabled = !matches.length || !editable;
    prev.disabled = next.disabled = matches.length < 2;
    target().mark?.(matches, index);
    if (now && select) target().select(now[0], now[1]);
  };
  const refresh = (keep = false, select = true) => {
    const text = target().text();
    matches = findAll(text, findInput.value, caseBox.checked);
    if (!keep) index = 0;
    index = matches.length ? Math.min(Math.max(index, 0), matches.length - 1) : -1;
    show(select);
  };
  const go = (step: number) => {
    if (!matches.length) return;
    index = (index + step + matches.length) % matches.length;
    show(true);
  };
  let timer = 0;
  findInput.addEventListener('input', () => {
    clearTimeout(timer);
    timer = window.setTimeout(() => refresh(), 150);
  });
  caseBox.addEventListener('change', () => refresh());
  const keys = (e: KeyboardEvent, enter: () => void) => {
    if (e.key === 'Enter') {
      e.preventDefault();
      enter();
    } else if (e.key === 'Escape') {
      e.preventDefault();
      hide();
    }
  };
  findInput.addEventListener('keydown', (e) => keys(e, () => go(e.shiftKey ? -1 : 1)));
  replaceInput.addEventListener('keydown', (e) => keys(e, () => void attempt(replaceCurrent)));
  const replaceCurrent = async () => {
    const now = matches[index];
    if (!now || !target().editable()) return;
    await target().replace(now[0], now[1], replaceInput.value);
    refresh(true);
  };
  const replaceAll = async () => {
    if (!findInput.value || !target().editable()) return;
    const count = await target().replaceAll(findInput.value, replaceInput.value, caseBox.checked);
    notify(t('doc.replaced', { count: number(count) }));
    refresh();
  };
  replaceOne.addEventListener('click', () => attempt(replaceCurrent));
  replaceEvery.addEventListener('click', () => attempt(replaceAll));
  const open = () => {
    bar.hidden = false;
    const selected = target().selectedText();
    if (selected && !selected.includes('\n')) findInput.value = selected;
    findInput.focus();
    findInput.select();
    refresh();
  };
  const hide = () => {
    bar.hidden = true;
    clearTimeout(timer);
    target().clear?.();
    target().focus();
  };
  return { bar, open, hide, refresh: () => { if (!bar.hidden && findInput.value) refresh(true, false); },
    dispose: () => clearTimeout(timer) };
}

/** A printable copy of plain text (monospaced for source code). */
function printableText(text: string, mono: boolean): Node {
  const host = el('div', { className: 'print-document' });
  const shadow = host.attachShadow({ mode: 'open' });
  shadow.innerHTML = `<style>pre{margin:0;white-space:pre-wrap;overflow-wrap:anywhere;font:${mono
    ? '10pt/1.45 ui-monospace,Menlo,Consolas,monospace' : '12pt/1.5 Arial,"Helvetica Neue","Noto Sans",sans-serif'};color:#000;tab-size:4}</style>`;
  shadow.append(el('pre', { textContent: text }));
  return host;
}

const statusText = (selected: number, line: number, column: number) =>
  t('doc.lineColumn', { line: number(line), column: number(column) }) + (selected ? ` · ${t('doc.selectedCount', { count: number(selected) })}` : '');

// MARK: - Plain-text and source files

export async function viewTextFile(ctx: Context): Promise<Editor> {
  const { file } = ctx;
  const kind = ctx.kind;
  const opened = file.blank
    ? { text: '', encoding: 'utf-8', bom: false, lineEnding: 'lf', language: 'text', indentUnit: '    ' }
    : await json<SourceFile>('sourceOpen', file.bytes, file.name);
  const meta: TextMeta = { encoding: opened.encoding, bom: opened.bom, lineEnding: opened.lineEnding };
  const all = await languages().catch(() => [] as Language[]);
  const lang = all.find((l) => l.id === opened.language);
  const code = opened.language !== 'text';
  let savedText = opened.text;
  let edited = false;
  let shownDirty = false;
  const dirty = () => editor.value !== savedText;
  const stateChanged = () => {
    edited = true;
    if (shownDirty !== dirty()) {
      shownDirty = dirty();
      ctx.changed();
    }
  };
  const position = el('span', { className: 'doc-status-text' });
  const details = el('span', { className: 'doc-status-text muted', textContent: fileDetails(languageName(opened.language, lang), meta), dir: 'ltr' });
  const updateStatus = () => {
    const p = editor.position();
    position.textContent = statusText(p.selected, p.line, p.column);
  };
  const editor: CodeEditor = new CodeEditor({ text: opened.text, language: opened.language, indentUnit: opened.indentUnit,
    label: t('doc.textHelp'), onChange: () => { stateChanged(); updateStatus(); updateHistory(); find.refresh(); }, onCaret: updateStatus,
    onKey: (e) => editorKeys(e) });
  const editorKeys = (e: KeyboardEvent) => {
    if (!isMod(e)) return false;
    const key = e.key.toLowerCase();
    if (key === 'f' || (key === 'h' && !MAC)) find.open();
    else if (key === 'l') void goToLine(editor);
    else return false;
    e.preventDefault();
    return true;
  };
  const find = findBar(() => ({
    text: () => editor.value,
    select: (a, b) => editor.select(a, b),
    replace: async (a, b, text) => editor.replace(a, b, text),
    replaceAll: async (query, replacement, matchCase) => {
      const matches = findAll(editor.value, query, matchCase);
      if (!matches.length) return 0;
      const first = matches[0][0];
      const last = matches.at(-1)![1];
      let out = '';
      let at = first;
      for (const [a, b] of matches) {
        out += editor.value.slice(at, a) + replacement;
        at = b;
      }
      editor.replace(first, last, out + editor.value.slice(at, last));
      return matches.length;
    },
    editable: () => true,
    focus: () => editor.focus(),
    selectedText: () => { const s = editor.selection(); return editor.value.slice(s.from, s.to); },
  }));

  const view = el('div', { className: 'doc-view text-view' }, find.bar, editor.element);
  const zoom = zoomControl([50, 75, 90, 100, 125, 150, 200, 300], 100, (z) => editor.setZoom(z));
  // One view (Text): no view buttons; the zoom ends the status bar.
  view.append(statusBar([position], [details, zoom.button]));
  const wrapButton = toggleTool('wrap', t('doc.wrapLines'), () => setWrap(!editor.wrap));
  const setWrap = (on: boolean) => {
    editor.setWrap(on);
    wrapButton.setAttribute('aria-pressed', String(on));
  };
  wrapButton.setAttribute('aria-pressed', String(editor.wrap));
  const nativeCommand = (command: 'cut' | 'copy') => {
    editor.focus();
    if (!document.execCommand(command)) notify(t('edit.clipboardDenied', { shortcut: shortcut(command === 'cut' ? 'X' : 'C') }), 'warn');
  };
  // The editor's own history (not the browser's), so the buttons can show whether there is a step to take.
  const undo = () => { void editor.undo(); };
  const redo = () => { void editor.redo(); };
  const undoButton = tool('undo', `${t('edit.undo')} (${shortcut('Z')})`, undo);
  const redoButton = tool('redo', `${t('edit.redo')} (${MAC ? '⇧⌘Z' : 'Ctrl+Y'})`, redo);
  undoButton.addEventListener('mousedown', (e) => e.preventDefault());
  redoButton.addEventListener('mousedown', (e) => e.preventDefault());
  function updateHistory() {
    undoButton.disabled = !editor.canUndo;
    redoButton.disabled = !editor.canRedo;
  }
  updateHistory();
  const paste = async () => {
    editor.focus();
    try {
      const text = await navigator.clipboard.readText();
      if (text) editor.insert(text.replace(/\r\n?/g, '\n'));
    } catch {
      notify(t('edit.clipboardDenied', { shortcut: shortcut('V') }), 'warn');
    }
  };
  const commentable = !!(lang?.lineComment || lang?.blockComment);
  /** The file in its own format: the text in the encoding and line endings it was read with. */
  const ownBytes = async () => {
    await editor.settle();
    return call<Uint8Array>('sourceSave', editor.value, JSON.stringify(meta));
  };
  /** Save As… another format: plain text keeps the file's encoding; the others convert through the document path. */
  const write = async (to: string) => {
    if (to === 'txt') return ownBytes();
    await editor.settle();
    return convertText(utf8(editor.value), 'txt', to, ctx.stem()).catch((error) => {
      if (!message(error)) return null;
      throw error;
    });
  };
  const stats = () => showStats([
    [t('stats.words'), number((editor.value.match(/\S+/g) ?? []).length)], [t('stats.characters'), number(editor.value.length)],
    [t('stats.format'), lang ? languageName(lang.id, lang) : kind.toUpperCase()], [t('pdf.fileSize'), bytesText(file.bytes.length)],
  ]);
  return {
    body: view,
    assistantState: () => ({ textFile: kind, language: opened.language, lines: lineCount(editor.value), view: 'text' }),
    toolbar: [undoButton, redoButton,
      tool('print', t('menu.print'), ctx.print), 'sep', wrapButton,
      tool('search', `${t('xls.findReplace')} (${shortcut('F')})`, () => find.open())],
    exports: [],
    saveAs: { current: kind, write,
      // The file's own format first when it is not one of the document formats (source files, Makefile).
      formats: [...(kind === 'txt' ? [] : [{ ext: kind, label: languageName(opened.language, lang) }]), ...saveFormats('txt')] },
    fileItems: [{ label: t('stats.title'), icon: 'stats', run: stats }],
    menus: [
      { label: t('menu.edit'), items: () => [
        { label: t('edit.undo'), icon: 'undo', shortcut: shortcut('Z'), run: undo, disabled: !editor.canUndo },
        { label: t('edit.redo'), icon: 'redo', shortcut: MAC ? '⇧⌘Z' : 'Ctrl+Y', run: redo, disabled: !editor.canRedo }, SEP,
        { label: t('edit.cut'), gesture: true, icon: 'cut', shortcut: shortcut('X'), run: () => nativeCommand('cut') },
        { label: t('edit.copy'), gesture: true, icon: 'copy', shortcut: shortcut('C'), run: () => nativeCommand('copy') },
        { label: t('edit.paste'), gesture: true, icon: 'paste', shortcut: shortcut('V'), run: paste }, SEP,
        { label: t('edit.selectAll'), shortcut: shortcut('A'), run: () => { editor.focus(); editor.select(0, editor.value.length, false); } }, SEP,
        { label: t('xls.findReplace'), icon: 'search', shortcut: shortcut('F'), run: () => find.open() },
        { label: t('doc.goToLine'), shortcut: shortcut('L'), run: () => goToLine(editor) }, SEP,
        { label: t('doc.shiftRight'), shortcut: shortcut(']'), run: () => editor.run('sourceShiftRight') },
        { label: t('doc.shiftLeft'), shortcut: shortcut('['), run: () => editor.run('sourceShiftLeft') },
        { label: t('doc.toggleComment'), shortcut: shortcut('/'), run: () => editor.run('sourceComment'), disabled: !commentable }] },
      { label: t('menu.view'), items: () => [
        { label: t('doc.wrapLines'), icon: 'wrap', checked: editor.wrap, run: () => setWrap(!editor.wrap) }, SEP,
        ...zoom.items(), SEP, ...fullScreenItem()] },
    ],
    printable: () => printableText(editor.value, code),
    download: async () => {
      // Input still on its way counts: the download includes everything typed before Save.
      await editor.settle();
      if (!edited && !file.blank) return ctx.save(file.bytes, kind);
      if (!(await ctx.save(await ownBytes(), kind))) return;
      savedText = editor.value;
      shownDirty = false;
      ctx.changed();
    },
    settle: () => editor.settle().then(() => {}),
    pendingEdits: () => editor.pending,
    dirty: () => dirty() || (!!file.blank && edited),
    edited: () => edited,
    undo, redo,
    dispose: () => {
      editor.dispose();
      find.dispose();
    },
  };
}

// MARK: - Markdown and HTML

const SPAN_CLASS: Record<string, string> = { strong: 'md-strong', emphasis: 'md-em', strike: 'md-strike', underline: 'md-underline',
  code: 'md-code', link: 'md-link', superscript: 'md-sup', subscript: 'md-sub', mark: 'md-mark' };
type Mode = 'formatted' | 'markup';
type StyleChoice = { id: string; label: () => string; command: { style: string; level?: number } };
const STYLES: StyleChoice[] = [
  { id: 'paragraph', label: () => t('format.normal'), command: { style: 'paragraph' } },
  { id: 'heading1', label: () => t('format.heading', { level: '1' }), command: { style: 'heading', level: 1 } },
  { id: 'heading2', label: () => t('format.heading', { level: '2' }), command: { style: 'heading', level: 2 } },
  { id: 'heading3', label: () => t('format.heading', { level: '3' }), command: { style: 'heading', level: 3 } },
  { id: 'quote', label: () => t('doc.quote'), command: { style: 'quote' } },
];

/** Pictures chosen with Insert Image in this tab, by the name the file refers to them with (shown until reload). */
const pickedPictures = new Map<string, { url: string; file: File }>();

/** A picture inserted in this tab as a data URL (for converted copies), or null for pictures this page cannot read. */
const pictureData = (src: string): Promise<string | null> => {
  const picked = pickedPictures.get(src);
  if (!picked) return Promise.resolve(null);
  return new Promise((resolve) => {
    const reader = new FileReader();
    reader.onload = () => resolve(typeof reader.result === 'string' && /^data:image\//.test(reader.result) ? reader.result : null);
    reader.onerror = () => resolve(null);
    reader.readAsDataURL(picked.file);
  });
};

export async function viewMarkup(ctx: Context): Promise<Editor> {
  const { file } = ctx;
  const kind = ctx.kind;
  const id = await call<number>('markupOpen', file.blank ? new Uint8Array() : file.bytes, kind);
  let blocks: MarkupBlock[];
  let source: string;
  let info: TextMeta & { kind: 'markdown' | 'html' };
  try {
    [info, blocks, source] = await Promise.all([json<TextMeta & { kind: 'markdown' | 'html' }>('markupInfo', id),
      json<MarkupBlock[]>('markupBlocks', id), call<string>('markupSource', id)]);
  } catch (error) {
    call('markupClose', id).catch(() => {});
    throw error;
  }
  const html = info.kind === 'html';
  const sourceLanguage = html ? 'html' : 'markdown';
  const convertFrom = html ? 'html' : 'md';
  const history = new MarkupHistory();
  let mode: Mode = 'formatted';
  let edited = false;
  let closed = false;

  // Engine requests run one after another, so fast typing cannot overtake a pending change.
  let queue: Promise<unknown> = Promise.resolve();
  let pending = 0;
  const run = <T,>(task: () => Promise<T>): Promise<T> => {
    pending++;
    const next = queue.then(task, task).finally(() => { pending--; });
    queue = next.catch(() => undefined);
    return next;
  };

  // MARK: Drawing
  const surface = el('article', { className: 'doc-page md-page', spellcheck: true, role: 'textbox',
    aria: { multiline: 'true', label: t('doc.formattedHelp') } });
  surface.contentEditable = 'true';
  surface.dir = 'auto';
  const pageWrap = el('div', { className: 'page-wrap' }, surface);
  // Continuous: the formatted file flows to the window's width (no pages; printing still lays out pages).
  const canvas = el('div', { className: 'canvas doc-canvas continuous' }, pageWrap);
  const placeholder = el('p', { className: 'md-block md-empty' }, el('br'));
  let nodes: HTMLElement[] = [];
  let starts: number[] = [];

  const leafNode = (leaf: Leaf): HTMLElement => {
    const data = { r: String(leaf.start), len: String(leaf.end - leaf.start) };
    if (leaf.kind === 'marker') {
      return el('span', { className: 'md-marker', contentEditable: 'false', textContent: leaf.text.trim(), dataset: { ...data, k: 'm' } });
    }
    if (leaf.kind === 'break') return el('span', { className: 'md-break', dataset: { ...data, k: 'b' } }, el('br'));
    if (leaf.kind === 'image') {
      const src = leaf.src ?? '';
      const shown = pickedPictures.get(src)?.url ?? (/^data:image\//i.test(src) ? src : null);
      const node = el('span', { className: 'md-image', contentEditable: 'false', title: src, dataset: { ...data, k: 'i' } });
      // Pictures next to the file cannot be read by a web page, and remote ones are not fetched (the file stays on
      // this device): those show their address.
      if (shown) node.append(el('img', { src: shown, alt: src, draggable: false }));
      else node.append(icon('picture', 'icon small'), el('span', { textContent: src.split(/[\\/]/).pop() || src }));
      return node;
    }
    // Links are drawn as anchors without an address: shown, never followed (as in the other documents).
    const span = el(leaf.href !== undefined ? 'a' : 'span', { textContent: leaf.text, dataset: { ...data, k: 't' } });
    for (const mark of leaf.marks) if (SPAN_CLASS[mark]) span.classList.add(SPAN_CLASS[mark]);
    if (leaf.href !== undefined) span.title = leaf.href;
    return span;
  };
  const fill = (host: HTMLElement, leaves: Leaf[]) => {
    host.append(...leaves.map(leafNode));
    if (!leaves.length || leaves.at(-1)!.kind !== 'text') host.append(el('br'));
  };
  const renderBlock = (b: MarkupBlock): HTMLElement => {
    const level = Math.min(Math.max(b.level ?? 1, 1), 6);
    const tag = b.style === 'heading' ? (`h${level}` as 'h1') : b.style === 'paragraph' ? 'p' : 'div';
    const node = el(tag, { className: `md-block md-${b.style}` });
    if (b.quote) {
      node.classList.add('md-quote');
      node.style.setProperty('--quote', String(b.quote));
    }
    if (b.lists?.length) {
      node.classList.add('md-item');
      node.style.setProperty('--depth', String(b.lists.length));
    }
    if (b.style === 'table' && b.cells?.length) {
      const rows = new Map<number, typeof b.cells>();
      for (const cell of b.cells) rows.set(cell.row, [...(rows.get(cell.row) ?? []), cell]);
      const table = el('table', { className: 'md-table' }, el('tbody', {}, ...[...rows.keys()].sort((a, c) => a - c).map((r) =>
        el('tr', {}, ...rows.get(r)!.sort((a, c) => a.column - c.column).map((cell) => {
          const td = el(cell.header ? 'th' : 'td', { dataset: { cell: String(cell.rendered[0]) } });
          fill(td, blockLeaves(b, cell.rendered[0], cell.rendered[1]));
          return td;
        })))));
      node.append(table);
      return node;
    }
    fill(node, blockLeaves(b));
    return node;
  };
  const renderAll = () => {
    nodes = blocks.map(renderBlock);
    starts = blockStarts(blocks);
    surface.replaceChildren(...(nodes.length ? nodes : [placeholder]));
  };
  const fullText = () => blocks.map((b) => b.text).join('\n');

  /** Draws a change: blocks `first..first + removed` are replaced by the change's blocks. */
  const showChange = (change: MarkupChange) => {
    if (change.first + change.removed > blocks.length) return reload();
    const fresh = change.blocks.map(renderBlock);
    const after = nodes[change.first + change.removed] ?? null;
    nodes.slice(change.first, change.first + change.removed).forEach((n) => n.remove());
    placeholder.remove();
    for (const n of fresh) surface.insertBefore(n, after);
    blocks.splice(change.first, change.removed, ...change.blocks);
    nodes.splice(change.first, change.removed, ...fresh);
    starts = blockStarts(blocks);
    if (!nodes.length) surface.append(placeholder);
  };
  const reload = async () => {
    blocks = await json<MarkupBlock[]>('markupBlocks', id);
    renderAll();
  };

  // MARK: Positions: DOM ↔ rendered (UTF-16 offsets into the block texts joined with "\n")
  const blockOf = (node: Node | null) => {
    const element = node instanceof Element ? node : node?.parentElement;
    const block = element?.closest<HTMLElement>('.md-block');
    return block && block.parentElement === surface ? block : null;
  };
  const toPos = (node: Node, offset: number): number | null => {
    if (node === surface) {
      const child = surface.childNodes[offset];
      const i = child ? nodes.indexOf(child as HTMLElement) : -1;
      if (i >= 0) return starts[i];
      return blocks.length ? starts.at(-1)! + blocks.at(-1)!.text.length : 0;
    }
    const block = blockOf(node);
    if (!block) return null;
    const i = nodes.indexOf(block);
    if (i < 0) return 0;
    const base = starts[i];
    const element = node instanceof Element ? node : node.parentElement!;
    const leaf = element.closest<HTMLElement>('[data-r]');
    if (leaf && block.contains(leaf)) {
      const r = Number(leaf.dataset.r);
      const len = Number(leaf.dataset.len);
      if (leaf.dataset.k === 't' && node.nodeType === Node.TEXT_NODE) return base + r + Math.min(offset, len);
      if (node === leaf) return base + r + (offset > 0 ? len : 0);
      return base + r;
    }
    // Between runs (or in an empty cell): the next run's start, else the end of the run before.
    const point = document.createRange();
    try {
      point.setStart(node, offset);
    } catch {
      return base;
    }
    let before: HTMLElement | null = null;
    for (const l of block.querySelectorAll<HTMLElement>('[data-r]')) {
      if (point.comparePoint(l, 0) >= 0) return base + Number(l.dataset.r);
      before = l;
    }
    const cell = element.closest<HTMLElement>('[data-cell]');
    if (cell && block.contains(cell) && !cell.querySelector('[data-r]')) return base + Number(cell.dataset.cell);
    return base + (before ? Number(before.dataset.r) + Number(before.dataset.len) : blocks[i].text.length);
  };
  const toDom = (pos: number): { node: Node; offset: number } => {
    const at = locate(starts, blocks, pos);
    if (!at) return { node: placeholder, offset: 0 };
    const block = nodes[at.index];
    const rel = at.offset;
    let fallback: { node: Node; offset: number } | null = null;
    for (const l of block.querySelectorAll<HTMLElement>('[data-r]')) {
      const r = Number(l.dataset.r);
      const len = Number(l.dataset.len);
      if (rel < r || rel > r + len) continue;
      if (l.dataset.k === 't' && l.firstChild) return { node: l.firstChild, offset: rel - r };
      const parent = l.parentNode!;
      const index = [...parent.childNodes].indexOf(l);
      fallback ??= { node: parent, offset: index + (rel > r ? 1 : 0) };
      if (rel === r) break;
    }
    if (fallback) return fallback;
    const cell = [...block.querySelectorAll<HTMLElement>('[data-cell]')].find((c) => Number(c.dataset.cell) === rel);
    return { node: cell ?? block, offset: 0 };
  };
  let saved: { anchor: number; focus: number } = { anchor: 0, focus: 0 };
  let restoring = false;
  const domSelection = () => {
    const sel = document.getSelection();
    if (!sel?.anchorNode || !sel.focusNode || !surface.contains(sel.anchorNode)) return null;
    const anchor = toPos(sel.anchorNode, sel.anchorOffset);
    const focus = toPos(sel.focusNode, sel.focusOffset);
    return anchor === null || focus === null ? null : { anchor, focus };
  };
  const range = () => {
    const sel = domSelection() ?? saved;
    return { from: Math.min(sel.anchor, sel.focus), to: Math.max(sel.anchor, sel.focus) };
  };
  const placeCaret = (from: number, to = from, scroll = true) => {
    saved = { anchor: from, focus: to };
    if (mode !== 'formatted') return;
    const a = toDom(from);
    const b = toDom(to);
    restoring = true;
    try {
      document.getSelection()?.setBaseAndExtent(a.node, a.offset, b.node, b.offset);
    } catch {
      // A position the page cannot show (a picture's inside): the selection stays where it was.
    }
    restoring = false;
    if (scroll) (a.node instanceof Element ? a.node : a.node.parentElement)?.scrollIntoView({ block: 'nearest' });
    updateTools();
  };
  const domRange = (from: number, to: number) => {
    const a = toDom(from);
    const b = toDom(to);
    const r = document.createRange();
    try {
      r.setStart(a.node, a.offset);
      r.setEnd(b.node, b.offset);
    } catch {
      return null;
    }
    return r;
  };

  // MARK: Commands
  let shownDirty = false;
  const updateState = () => {
    undoButton.disabled = mode === 'formatted' ? !history.canUndo : !markup.canUndo;
    redoButton.disabled = mode === 'formatted' ? !history.canRedo : !markup.canRedo;
    const d = dirty();
    if (d !== shownDirty) {
      shownDirty = d;
      ctx.changed();
    }
    words.textContent = t('doc.words', { words: number(wordCount()) });
  };
  /** Applies a command; the change is drawn and (unless it is Undo/Redo) recorded. Refusals go to the snackbar. */
  const apply = async (command: object, options: { typing?: boolean; record?: boolean; caret?: boolean } = {}) => {
    let change: MarkupChange;
    try {
      change = await json<MarkupChange>('markupApply', id, JSON.stringify(command));
    } catch (error) {
      notify(message(error), 'warn');
      return null;
    }
    if (closed) return null;
    source = source.slice(0, change.from) + change.text + source.slice(change.to);
    showChange(change);
    if (options.record !== false) history.record(change, !!options.typing);
    if (change.old !== change.text) edited = true;
    if (options.caret !== false) placeCaret(change.caret);
    updateState();
    find.refresh();
    return change;
  };
  const send = (make: () => object | null, options: { typing?: boolean } = {}) => run(async () => {
    if (mode !== 'formatted') return null;
    const command = make();
    return command ? apply(command, options) : null;
  });
  const replaceSelection = (text: string, typing = false, at?: { from: number; to: number }) =>
    send(() => ({ op: 'replace', ...(at ?? range()), text }), { typing });
  const history_ = (redo: boolean) => run(async () => {
    if (mode === 'markup') {
      // The Markup view's own history (edits since the view was opened).
      await (redo ? markup.redo() : markup.undo());
      updateState();
      return;
    }
    await history.run(redo, (command) => apply(command, { record: false }));
    updateState();
  });
  const undo = () => history_(false);
  const redo = () => history_(true);

  const segment = (text: string, granularity: 'grapheme' | 'word') => [...new Intl.Segmenter(language, { granularity }).segment(text)];
  /** The range a delete key removes at a collapsed caret (characters, words, or to the line's start or end). */
  const deletion = (type: string, pos: number): { from: number; to: number } | null => {
    const at = locate(starts, blocks, pos);
    if (!at) return null;
    const text = blocks[at.index].text;
    const rel = at.offset;
    const start = starts[at.index];
    if (/Backward$/.test(type)) {
      if (rel === 0) return at.index === 0 ? null : { from: pos - 1, to: pos };
      let from = 0;
      if (type === 'deleteContentBackward') from = segment(text, 'grapheme').filter((s) => s.index < rel).at(-1)?.index ?? 0;
      else if (type === 'deleteWordBackward') from = segment(text, 'word').filter((s) => s.index < rel).reverse().find((s) => s.isWordLike)?.index ?? 0;
      return { from: start + from, to: pos };
    }
    if (rel >= text.length) return at.index === blocks.length - 1 ? null : { from: pos, to: pos + 1 };
    let to = text.length;
    if (type === 'deleteContentForward') {
      const s = segment(text, 'grapheme').find((x) => x.index >= rel);
      to = s ? s.index + s.segment.length : text.length;
    } else if (type === 'deleteWordForward') {
      const w = segment(text, 'word').find((s) => s.index >= rel && s.isWordLike);
      to = w ? w.index + w.segment.length : text.length;
    }
    return { from: pos, to: start + to };
  };
  const deleteContent = (type: string) => send(() => {
    const sel = range();
    if (sel.from !== sel.to) return { op: 'replace', ...sel, text: '' };
    if (type === 'deleteSelection') return null;
    const r = deletion(type, sel.from);
    return r ? { op: 'replace', ...r, text: '' } : null;
  }, { typing: false });
  const spanAt = (kind: string, pos: number) => {
    const at = locate(starts, blocks, pos);
    if (!at) return null;
    const span = (blocks[at.index].spans ?? []).find((s) => s.kind === kind && s.content[0] <= at.offset && at.offset <= s.content[1]
      && s.content[0] < s.content[1]);
    return span ? { span, from: starts[at.index] + span.content[0], to: starts[at.index] + span.content[1] } : null;
  };
  const marksAt = (pos: number) => {
    const at = locate(starts, blocks, pos);
    if (!at) return new Set<string>();
    const rel = at.offset;
    return new Set((blocks[at.index].spans ?? []).filter((s) => s.content[0] < s.content[1]
      && (s.content[0] < rel && rel <= s.content[1])).map((s) => s.kind));
  };
  const toggle = (span: string) => {
    if (span === 'underline' && !html) return;
    let keep = { from: 0, to: 0 };
    return send(() => {
      keep = range();
      return { op: 'toggle', span, ...keep };
    }).then((change) => {
      // Formatting does not move rendered text: the selection stays on the same characters.
      if (change && keep.from !== keep.to) placeCaret(keep.from, keep.to, false);
    });
  };
  const setStyle = (choice: StyleChoice) => send(() => ({ op: 'style', ...choice.command, ...range() }));
  const toggleList = (ordered: boolean) => send(() => ({ op: 'list', ordered, ...range() }));
  const styleOf = (pos: number) => {
    const at = locate(starts, blocks, pos);
    const b = at ? blocks[at.index] : undefined;
    if (!b) return 'paragraph';
    if (b.style === 'heading') return `heading${b.level ?? 1}`;
    return b.quote ? 'quote' : 'paragraph';
  };
  const listOf = (pos: number) => {
    const at = locate(starts, blocks, pos);
    return at ? blocks[at.index].lists?.at(-1) : undefined;
  };

  // Links, pictures and tables.
  const editLink = async () => {
    if (mode !== 'formatted') return;
    const sel = range();
    const existing = spanAt('link', sel.from);
    const target = existing ? { from: existing.from, to: existing.to } : sel;
    const shown = fullText().slice(target.from, target.to);
    const answer = await formDialog(existing ? t('doc.editLink') : t('doc.insertLink'), [
      { label: t('doc.linkText'), value: shown, placeholder: t('doc.linkPlaceholder'), disabled: !!existing || sel.from !== sel.to },
      { label: t('doc.linkAddress'), value: existing?.span.href ?? '', placeholder: 'https://' }],
    existing ? t('xls.apply') : t('marks.insert'), existing ? t('doc.removeLink') : undefined);
    surface.focus({ preventScroll: true });
    placeCaret(sel.from, sel.to, false);
    if (answer === 'extra') return removeLink();
    if (!answer) return;
    let address = answer[1].trim();
    if (!address) return;
    if (!address.startsWith('#') && !address.includes(':') && !address.includes('/') && !address.includes('.') && address.includes('@')) {
      address = 'mailto:' + address;
    } else if (!address.startsWith('#') && !address.includes(':') && address.startsWith('www.')) {
      address = 'https://' + address;
    }
    const text = answer[0];
    await send(() => ({ op: 'link', ...target, href: address, ...(!existing && target.from === target.to && text ? { text } : {}) }));
  };
  const removeLink = () => send(() => {
    const existing = spanAt('link', range().from);
    if (!existing) return null;
    return { op: 'link', from: existing.from, to: existing.to, href: '' };
  });
  const pictureInput = el('input', { type: 'file', accept: 'image/*', hidden: true });
  pictureInput.addEventListener('change', () => attempt(async () => {
    const chosen = pictureInput.files?.[0];
    pictureInput.value = '';
    if (!chosen) return;
    // A web page cannot see the file's folder: the picture is referred to by its name (next to the document).
    const src = chosen.name.replace(/ /g, '%20');
    if (!pickedPictures.has(src)) pickedPictures.set(src, { url: URL.createObjectURL(chosen), file: chosen });
    await send(() => ({ op: 'image', at: range().to, src, alt: stem(chosen.name) }));
  }));
  const insertImage = () => {
    if (mode !== 'formatted') return;
    pictureInput.click();
  };
  const insertTable = () => {
    if (mode !== 'formatted') return;
    const keep = range();
    const rows = numberField({ value: 3, min: 1, max: 100, label: t('slides.rows'), onChange: () => {} });
    const columns = numberField({ value: 3, min: 1, max: 32, label: t('slides.columns'), onChange: () => {} });
    const ok = el('button', { type: 'submit', className: 'pill-button', textContent: t('marks.insert') });
    const cancel = el('button', { type: 'button', className: 'tool with-text', textContent: t('common.cancel') });
    const form = el('form', { className: 'slide-dialog-form' }, el('h2', { textContent: t('doc.insertTable') }),
      pair(rows, columns), el('div', { className: 'dialog-actions' }, cancel, ok));
    const dialog = el('dialog', { className: 'slide-dialog doc-table-dialog', aria: { label: t('doc.insertTable') } }, form);
    dialog.addEventListener('close', () => dialog.remove());
    cancel.onclick = () => dialog.close();
    form.onsubmit = (e) => {
      e.preventDefault();
      dialog.close();
      surface.focus({ preventScroll: true });
      saved = { anchor: keep.from, focus: keep.to };
      void send(() => ({ op: 'table', at: keep.to, rows: rows.value(), columns: columns.value() }));
    };
    document.body.append(dialog);
    showAttached(dialog);
  };

  // MARK: Input
  let composing: { from: number; to: number } | null = null;
  surface.addEventListener('beforeinput', (e) => {
    const type = e.inputType;
    if (type === 'insertCompositionText' || type === 'deleteCompositionText' || type === 'insertFromComposition') return;
    e.preventDefault();
    if (mode !== 'formatted') return;
    // Target ranges are exact (word deletion, spelling replacements) when no earlier edit is still on its way.
    const targets = pending ? [] : e.getTargetRanges?.() ?? [];
    const target = targets[0] ? (() => {
      const a = toPos(targets[0].startContainer, targets[0].startOffset);
      const b = toPos(targets[0].endContainer, targets[0].endOffset);
      return a === null || b === null ? undefined : { from: Math.min(a, b), to: Math.max(a, b) };
    })() : undefined;
    const data = e.data ?? e.dataTransfer?.getData('text/plain') ?? '';
    if (type === 'insertText') {
      if (data) void replaceSelection(data, true);
    } else if (type === 'insertReplacementText') {
      if (data) void replaceSelection(data, false, target);
    } else if (type === 'insertParagraph') {
      void replaceSelection('\n');
    } else if (type === 'insertLineBreak') {
      void replaceSelection(' ');
    } else if (type === 'insertFromPaste' || type === 'insertFromDrop' || type === 'insertFromYank') {
      const text = (e.dataTransfer?.getData('text/plain') ?? '').replace(/\r\n?/g, '\n');
      if (text) void replaceSelection(text);
    } else if (type.startsWith('delete')) {
      if (type === 'deleteByCut' || type === 'deleteByDrag' || type === 'deleteContent') void deleteContent('deleteSelection');
      else if (target && target.from !== target.to && /Word|Line/.test(type)) void send(() => ({ op: 'replace', ...target, text: '' }));
      else void deleteContent(type);
    } else if (type === 'historyUndo') {
      void undo();
    } else if (type === 'historyRedo') {
      void redo();
    } else if (type === 'formatBold') {
      void toggle('strong');
    } else if (type === 'formatItalic') {
      void toggle('emphasis');
    } else if (type === 'formatUnderline') {
      void toggle('underline');
    } else if (type === 'formatStrikeThrough') {
      void toggle('strike');
    }
  });
  // Input methods change the page while composing; the composed text then goes to the engine as one replacement,
  // and the blocks the composition touched are drawn again from the model first.
  surface.addEventListener('compositionstart', () => { composing = range(); });
  surface.addEventListener('compositionend', (e) => {
    const where = composing;
    composing = null;
    if (!where) return;
    void run(async () => {
      const a = locate(starts, blocks, where.from);
      const b = locate(starts, blocks, where.to);
      if (a && b) {
        for (let i = a.index; i <= b.index; i++) {
          const fresh = renderBlock(blocks[i]);
          nodes[i].replaceWith(fresh);
          nodes[i] = fresh;
        }
      }
      placeCaret(where.from, where.to, false);
      if (e.data) await apply({ op: 'replace', ...where, text: e.data }, { typing: true });
    });
  });
  surface.addEventListener('cut', (e) => {
    e.preventDefault();
    e.clipboardData?.setData('text/plain', document.getSelection()?.toString() ?? '');
    void deleteContent('deleteSelection');
  });
  surface.addEventListener('dragstart', (e) => e.preventDefault());
  const formattedKeys = (e: KeyboardEvent) => {
    if (!isMod(e)) return false;
    const key = e.key.toLowerCase();
    if (key === 'z') void (e.shiftKey ? redo() : undo());
    else if (key === 'y' && !MAC) void redo();
    else if (key === 'b') void toggle('strong');
    else if (key === 'i') void toggle('emphasis');
    else if (key === 'u' && html) void toggle('underline');
    else if (key === 'k') void editLink();
    else if (key === 'f' || (key === 'h' && !MAC)) find.open();
    else return false;
    e.preventDefault();
    return true;
  };
  surface.addEventListener('keydown', (e) => {
    if (e.isComposing) return;
    formattedKeys(e);
  });
  const onSelection = () => {
    if (restoring || composing || mode !== 'formatted') return;
    const sel = domSelection();
    if (!sel) return;
    if (sel.anchor !== saved.anchor || sel.focus !== saved.focus) history.breakTyping();
    saved = sel;
    updateTools();
  };
  document.addEventListener('selectionchange', onSelection);

  // MARK: Markup view (the text editor over the source)
  const position = el('span', { className: 'doc-status-text' });
  const details = el('span', { className: 'doc-status-text muted', dir: 'ltr', hidden: true });
  const words = el('span', {});
  const markup: CodeEditor = new CodeEditor({ text: source, language: sourceLanguage, indentUnit: '  ', label: t('doc.markupHelp'),
    onChange: () => { updateState(); updateStatus(); find.refresh(); }, onCaret: () => updateStatus(),
    onKey: (e) => {
      if (!isMod(e)) return false;
      const key = e.key.toLowerCase();
      if (key === 'f' || (key === 'h' && !MAC)) find.open();
      else if (key === 'l') void goToLine(markup);
      else return false;
      e.preventDefault();
      return true;
    } });
  markup.element.hidden = true;
  void call<string>('sourceIndentUnit', source, sourceLanguage).then((unit) => markup.setLanguage(sourceLanguage, unit), () => {});
  const dirty = () => history.dirty || (mode === 'markup' && markup.value !== source);
  const updateStatus = () => {
    if (mode === 'markup') {
      const p = markup.position();
      position.textContent = statusText(p.selected, p.line, p.column);
    } else {
      position.textContent = '';
    }
  };
  /** Edits made in the Markup view become one `source` step. */
  const commitMarkup = async () => {
    await markup.settle();
    const diff = sourceDiff(source, markup.value);
    if (!diff) return true;
    return !!(await apply({ op: 'source', ...diff }, { caret: false }));
  };
  const setMode = (next: Mode) => run(async () => {
    if (next === mode) return;
    if (next === 'formatted') {
      if (!(await commitMarkup())) {
        switcher.set('text');
        return;
      }
      mode = 'formatted';
      markup.element.hidden = true;
      canvas.hidden = false;
      surface.focus({ preventScroll: true });
      placeCaret(Math.min(saved.focus, fullText().length));
    } else {
      mode = 'markup';
      markup.setValue(source);
      canvas.hidden = true;
      markup.element.hidden = false;
      markup.focus();
    }
    find.hide();
    switcher.set(viewOf(mode));
    details.hidden = mode !== 'markup';
    details.textContent = fileDetails(html ? 'HTML' : 'Markdown', info, source);
    updateTools();
    updateStatus();
    updateState();
    ctx.changed();
  });
  const viewOf = (m: Mode): DocView => m === 'formatted' ? 'continuous' : 'text';
  const firstView = rememberedView('markup', ['continuous', 'text'], 'continuous');
  const switcher = viewSwitch(['continuous', 'text'], 'continuous', 'markup',
    (v) => void setMode(v === 'text' ? 'markup' : 'formatted'));

  // MARK: Find
  const highlights = (globalThis as { CSS?: { highlights?: Map<string, unknown> } }).CSS?.highlights;
  const Highlight = (globalThis as { Highlight?: new (...ranges: Range[]) => unknown }).Highlight;
  const clearMarks = () => {
    highlights?.delete('doc-find');
    highlights?.delete('doc-find-current');
  };
  const find = findBar(() => mode === 'markup' ? {
    text: () => markup.value,
    select: (a, b) => markup.select(a, b),
    replace: async (a, b, text) => markup.replace(a, b, text),
    replaceAll: async (query, replacement, matchCase) => {
      const matches = findAll(markup.value, query, matchCase);
      if (!matches.length) return 0;
      const [first, last] = [matches[0][0], matches.at(-1)![1]];
      let out = '';
      let at = first;
      for (const [a, b] of matches) {
        out += markup.value.slice(at, a) + replacement;
        at = b;
      }
      markup.replace(first, last, out + markup.value.slice(at, last));
      return matches.length;
    },
    editable: () => true,
    focus: () => markup.focus(),
    selectedText: () => { const s = markup.selection(); return markup.value.slice(s.from, s.to); },
  } : {
    text: fullText,
    select: (a, b) => {
      saved = { anchor: a, focus: b };
      if (!highlights) placeCaret(a, b);
      else (toDom(a).node.parentElement ?? surface).scrollIntoView({ block: 'nearest' });
    },
    mark: (matches, current) => {
      if (!highlights || !Highlight) return;
      highlights.set('doc-find', new Highlight(...matches.slice(0, 2000).map(([a, b]) => domRange(a, b)).filter((r): r is Range => !!r)));
      const now = matches[current] && domRange(matches[current][0], matches[current][1]);
      if (now) highlights.set('doc-find-current', new Highlight(now));
      else highlights.delete('doc-find-current');
    },
    clear: clearMarks,
    replace: async (a, b, text) => { await send(() => ({ op: 'replace', from: a, to: b, text })); },
    replaceAll: async (query, replacement, matchCase) => {
      const change = await send(() => ({ op: 'replaceAll', find: query, with: replacement, matchCase }));
      return change?.count ?? 0;
    },
    editable: () => true,
    focus: () => {
      surface.focus({ preventScroll: true });
      placeCaret(saved.anchor, saved.focus, false);
    },
    selectedText: () => { const r = range(); return fullText().slice(r.from, r.to); },
  });

  // MARK: Toolbar, status bar and menus
  const keepFocus = <T extends HTMLElement>(b: T) => {
    b.addEventListener('mousedown', (e) => e.preventDefault());
    return b;
  };
  const undoButton = keepFocus(tool('undo', `${t('edit.undo')} (${shortcut('Z')})`, undo));
  const redoButton = keepFocus(tool('redo', `${t('edit.redo')} (${MAC ? '⇧⌘Z' : 'Ctrl+Y'})`, redo));
  const zoom = zoomControl([50, 75, 90, 100, 125, 150, 200], 100, (z) => {
    pageWrap.style.zoom = String(z / 100);
    markup.setZoom(z);
  });
  const styleLabelNode = el('span', { className: 'style-label', textContent: t('format.normal') });
  const styleButton = keepFocus(el('button', { type: 'button', className: 'tool with-text style-button', title: t('format.style'),
    aria: { label: t('format.style') } }, styleLabelNode, icon('down', 'icon small')));
  const styleItems = (): MenuItem[] => {
    const now = styleOf(range().from);
    return STYLES.map((s) => ({ label: s.label(), checked: now === s.id, radio: true, run: () => setStyle(s), disabled: mode !== 'formatted' }));
  };
  dropdown(styleButton, styleItems, { label: t('format.style') });
  const boldButton = toggleTool('bold', `${t('format.bold')} (${shortcut('B')})`, () => toggle('strong'));
  const italicButton = toggleTool('italic', `${t('format.italic')} (${shortcut('I')})`, () => toggle('emphasis'));
  const strikeButton = toggleTool('strike', t('doc.strike'), () => toggle('strike'));
  const underlineButton = toggleTool('underline', `${t('format.underline')} (${shortcut('U')})`, () => toggle('underline'));
  const codeButton = toggleTool('code', t('doc.code'), () => toggle('code'));
  const bulletButton = toggleTool('bulletList', t('format.bulletList'), () => toggleList(false));
  const numberedButton = toggleTool('numberedList', t('format.numberedList'), () => toggleList(true));
  const linkButton = keepFocus(tool('link', `${t('doc.insertLink')} (${shortcut('K')})`, editLink));
  const imageButton = keepFocus(tool('picture', t('doc.insertImage'), insertImage));
  const tableButton = keepFocus(tool('borderAll', t('doc.insertTable'), insertTable));
  const findButton = keepFocus(tool('search', `${t('xls.findReplace')} (${shortcut('F')})`, () => find.open()));
  const wordCount = () => segment(blocks.filter((b) => b.style !== 'raw').map((b) => b.text).join('\n'), 'word').filter((s) => s.isWordLike).length;
  const stats = () => showStats([
    [t('stats.words'), number(wordCount())], [t('stats.characters'), number(fullText().length)],
    [t('stats.paragraphs'), number(blocks.length)], [t('stats.format'), html ? 'HTML' : 'MD'],
    [t('pdf.fileSize'), bytesText(file.bytes.length)],
  ]);
  const statsButton = tool('stats', t('stats.title'), stats, words);
  const formattedControls: HTMLButtonElement[] = [styleButton, boldButton, italicButton, strikeButton, underlineButton, codeButton,
    bulletButton, numberedButton, linkButton, imageButton, tableButton];
  const updateTools = () => {
    const off = mode !== 'formatted';
    for (const c of formattedControls) c.disabled = off;
    const pos = range();
    const marks = marksAt(pos.from === pos.to ? pos.from : pos.from + 1);
    boldButton.setAttribute('aria-pressed', String(!off && marks.has('strong')));
    italicButton.setAttribute('aria-pressed', String(!off && marks.has('emphasis')));
    strikeButton.setAttribute('aria-pressed', String(!off && marks.has('strike')));
    underlineButton.setAttribute('aria-pressed', String(!off && marks.has('underline')));
    codeButton.setAttribute('aria-pressed', String(!off && marks.has('code')));
    const list = listOf(pos.from);
    bulletButton.setAttribute('aria-pressed', String(!off && !!list && !list.ordered));
    numberedButton.setAttribute('aria-pressed', String(!off && !!list?.ordered));
    const style = styleOf(pos.from);
    styleLabelNode.textContent = STYLES.find((s) => s.id === style)?.label() ?? t('format.normal');
  };
  const view = el('div', { className: 'doc-view text-view' }, find.bar, canvas, markup.element,
    statusBar([position], [details, switcher.element, zoom.button]), pictureInput);

  const clipboard = (command: 'cut' | 'copy') => {
    if (mode === 'markup') markup.focus();
    else {
      surface.focus({ preventScroll: true });
      placeCaret(saved.anchor, saved.focus, false);
    }
    if (!document.execCommand(command)) notify(t('edit.clipboardDenied', { shortcut: shortcut(command === 'cut' ? 'X' : 'C') }), 'warn');
  };
  const paste = async () => {
    let text: string;
    try {
      text = (await navigator.clipboard.readText()).replace(/\r\n?/g, '\n');
    } catch {
      notify(t('edit.clipboardDenied', { shortcut: shortcut('V') }), 'warn');
      return;
    }
    if (!text) return;
    if (mode === 'markup') markup.insert(text);
    else await replaceSelection(text);
  };
  const selectAll = () => {
    if (mode === 'markup') {
      markup.focus();
      markup.select(0, markup.value.length, false);
    } else {
      surface.focus();
      placeCaret(0, fullText().length, false);
    }
  };

  /** The file's bytes after committing Markup view edits: the source in its own encoding. */
  const bytes = () => run(async () => {
    if (mode === 'markup' && !(await commitMarkup())) throw new Error(t('files.failed'));
    return call<Uint8Array>('markupSave', id);
  });
  /** Save As… another format: converted through the document path (the shell then opens the converted file). */
  const write = async (to: string): Promise<Uint8Array | null> => {
    if (to === convertFrom) return bytes();
    await run(async () => { if (mode === 'markup') await commitMarkup(); });
    if (to === 'pdf') return pdfWithPictures();
    // A web page cannot read pictures next to the file: those inserted in this tab are embedded, the others become
    // their alternative text.
    const embedded = new Map<string, string>();
    for (const b of blocks) {
      for (const p of b.pieces) {
        if (p.kind !== 'atom' || !p.src || embedded.has(p.src)) continue;
        const data = await pictureData(p.src);
        if (data) embedded.set(p.src, data);
      }
    }
    const prepared = convertibleSource(source, blocks, html, (src) => embedded.get(src) ?? null);
    // The converters read UTF-8 only: send the decoded text, never the file's own (cp1251, UTF-16, BOM) bytes.
    const input = utf8(prepared);
    const fail = (error: unknown) => {
      if (!message(error)) return null;
      throw error;
    };
    let out: Uint8Array | null;
    try {
      out = await convertText(input, convertFrom, to, ctx.stem());
    } catch (error) {
      // Some pictures still cannot be placed (HTML pictures inside a line of text): the copy goes without pictures.
      const plain = withoutImgTags(convertibleSource(source, blocks, html), html, false);
      if (plain === prepared || !message(error)) out = fail(error);
      else out = await convertText(utf8(plain), convertFrom, to, ctx.stem()).catch(fail);
    }
    return out;
  };
  /** PDF: the file's own text, with the pictures inserted in this tab handed to the engine by the relative path the
   *  text uses (the page cannot read the file's folder; other pictures print as their alternative text). */
  const pdfWithPictures = async (): Promise<Uint8Array> => {
    const paths = new Set(blocks.flatMap((b) => b.pieces.filter((p) => p.kind === 'atom' && p.src).map((p) => p.src!)));
    let added = false;
    try {
      for (const src of paths) {
        const picked = pickedPictures.get(src);
        if (!picked) continue;
        await callTransferring<void>('addPdfResource', src, new Uint8Array(await picked.file.arrayBuffer()));
        added = true;
      }
      return await convertText(utf8(source), convertFrom, 'pdf', ctx.stem(), utf8(convertibleSource(source, blocks, html)));
    } finally {
      if (added) await call<void>('clearPdfResources').catch(() => {});
    }
  };
  const inFormatted = () => mode !== 'formatted';
  const formatItems = (): MenuItem[] => [...styleItems(), SEP,
    { label: t('format.bold'), icon: 'bold', shortcut: shortcut('B'), run: () => toggle('strong'), disabled: inFormatted() },
    { label: t('format.italic'), icon: 'italic', shortcut: shortcut('I'), run: () => toggle('emphasis'), disabled: inFormatted() },
    { label: t('doc.strike'), icon: 'strike', run: () => toggle('strike'), disabled: inFormatted() },
    ...(html ? [{ label: t('format.underline'), icon: 'underline', shortcut: shortcut('U'), run: () => toggle('underline'), disabled: inFormatted() }] : []),
    { label: t('doc.code'), icon: 'code', run: () => toggle('code'), disabled: inFormatted() }, SEP,
    { label: t('format.bulletList'), icon: 'bulletList', run: () => toggleList(false), disabled: inFormatted() },
    { label: t('format.numberedList'), icon: 'numberedList', run: () => toggleList(true), disabled: inFormatted() }];

  renderAll();
  if (firstView === 'text') void setMode('markup');
  underlineButton.hidden = !html;
  updateTools();
  updateState();
  return {
    body: view,
    assistantState: () => ({ markup: info.kind, view: viewOf(mode), words: wordCount(), paragraphs: blocks.length }),
    toolbar: [undoButton, redoButton, tool('print', t('menu.print'), ctx.print), 'sep', styleButton, 'sep',
      boldButton, italicButton, strikeButton, ...(html ? [underlineButton] : []), codeButton, 'sep', bulletButton, numberedButton, 'sep',
      linkButton, imageButton, tableButton, 'sep', findButton, 'sep', statsButton],
    exports: [],
    saveAs: { current: documentKind(kind), formats: saveFormats(convertFrom), write },
    shortcut: (e) => switcher.key(e),
    fileItems: [{ label: t('stats.title'), icon: 'stats', run: stats }],
    menus: [
      { label: t('menu.edit'), items: () => [
        { label: t('edit.undo'), icon: 'undo', shortcut: shortcut('Z'), run: undo, disabled: mode === 'formatted' ? !history.canUndo : !markup.canUndo },
        { label: t('edit.redo'), icon: 'redo', shortcut: MAC ? '⇧⌘Z' : 'Ctrl+Y', run: redo, disabled: mode === 'formatted' ? !history.canRedo : !markup.canRedo }, SEP,
        { label: t('edit.cut'), gesture: true, icon: 'cut', shortcut: shortcut('X'), run: () => clipboard('cut') },
        { label: t('edit.copy'), gesture: true, icon: 'copy', shortcut: shortcut('C'), run: () => clipboard('copy') },
        { label: t('edit.paste'), gesture: true, icon: 'paste', shortcut: shortcut('V'), run: paste }, SEP,
        { label: t('edit.selectAll'), shortcut: shortcut('A'), run: selectAll }, SEP,
        { label: t('xls.findReplace'), icon: 'search', shortcut: shortcut('F'), run: () => find.open() },
        ...(mode === 'markup' ? [
          { label: t('doc.goToLine'), shortcut: shortcut('L'), run: () => goToLine(markup) }, SEP,
          { label: t('doc.shiftRight'), shortcut: shortcut(']'), run: () => markup.run('sourceShiftRight') },
          { label: t('doc.shiftLeft'), shortcut: shortcut('['), run: () => markup.run('sourceShiftLeft') },
          { label: t('doc.toggleComment'), shortcut: shortcut('/'), run: () => markup.run('sourceComment') }] : [])] },
      { label: t('menu.view'), items: () => [
        ...switcher.items(), SEP,
        { label: t('doc.wrapLines'), icon: 'wrap', checked: markup.wrap, run: () => markup.setWrap(!markup.wrap), disabled: mode !== 'markup' },
        SEP, ...zoom.items(), SEP, ...fullScreenItem()] },
      { label: t('menu.insert'), items: () => [
        { label: spanAt('link', range().from) ? t('doc.editLink') : t('doc.insertLink'), icon: 'link', shortcut: shortcut('K'), run: editLink,
          disabled: inFormatted() },
        { label: t('doc.removeLink'), run: removeLink, disabled: inFormatted() || !spanAt('link', range().from) },
        { label: t('doc.insertImage'), icon: 'picture', run: insertImage, disabled: inFormatted() },
        { label: t('doc.insertTable'), icon: 'borderAll', run: insertTable, disabled: inFormatted() }] },
      { label: t('menu.format'), items: formatItems },
    ],
    keydown: (e) => { if (mode === 'formatted') formattedKeys(e); },
    printable: () => run(async () => {
      if (mode === 'markup') return printableText(markup.value, true);
      const host = el('div', { className: 'print-document' });
      const shadow = host.attachShadow({ mode: 'open' });
      shadow.innerHTML = `<style>.doc{font:12pt/1.5 Arial,"Helvetica Neue","Noto Sans",sans-serif;color:#000;white-space:pre-wrap}${PRINT_STYLE}</style>`;
      const copy = el('div', { className: 'doc' });
      copy.append(...[...surface.childNodes].map((n) => n.cloneNode(true)));
      copy.querySelectorAll('[contenteditable]').forEach((n) => n.removeAttribute('contenteditable'));
      shadow.append(copy);
      return host;
    }),
    download: async () => {
      // Keystrokes queued for the engine count: the download includes everything typed before Save.
      await run(async () => { await markup.settle(); });
      if (!edited && !file.blank && !(mode === 'markup' && markup.value !== source)) return ctx.save(file.bytes, kind);
      if (!(await ctx.save(await bytes(), kind))) return;
      history.markSaved();
      updateState();
    },
    settle: () => run(async () => { await markup.settle(); }),
    pendingEdits: () => pending > 0 || markup.pending,
    dirty: () => dirty() || (!!file.blank && edited),
    edited: () => edited || (mode === 'markup' && markup.value !== source),
    undo, redo,
    dispose: () => {
      closed = true;
      markup.dispose();
      find.dispose();
      clearMarks();
      document.removeEventListener('selectionchange', onSelection);
      call('markupClose', id).catch(() => {});
    },
  };
}

/** The formatted view's look in print (the page's own rules are not in the print shadow root). */
const PRINT_STYLE = `.md-block{margin:0 0 6pt}h1,h2,h3,h4,h5,h6{margin:12pt 0 6pt;line-height:1.25}h1{font-size:20pt}h2{font-size:16pt}
h3{font-size:13pt}.md-code,.md-raw{font:10pt/1.4 ui-monospace,Menlo,Consolas,monospace;background:#f2f2f2;padding:6pt}
.md-quote{border-inline-start:3px solid #ccc;padding-inline-start:12pt}.md-item{padding-inline-start:calc(var(--depth,1)*24pt)}
.md-marker{display:inline-block;width:24pt;margin-inline-start:-24pt}.md-rule{border-top:1px solid #999}.md-strong{font-weight:700}
.md-em{font-style:italic}.md-strike{text-decoration:line-through}.md-underline{text-decoration:underline}
.md-code{font-family:ui-monospace,Menlo,Consolas,monospace}.md-link{text-decoration:underline}.md-table{border-collapse:collapse}
.md-table td,.md-table th{border:1px solid #999;padding:3pt 6pt}img{max-width:100%}`;
