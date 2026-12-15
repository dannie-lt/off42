// Spreadsheets: grid, formula bar, sheet tabs, inspector and dialogs over the edit42 workbook session. Every change is
// one command sent to the session (one Undo step); the page redraws from the session's snapshot.
import { el } from '../dom';
import { call, json } from '../engine';
import { printableSheet, type PrintSheet } from '../sheet-print';
import { FONT_CATEGORIES, type FontPreview, type LibraryFont, fontLibrary, fontPreviews } from '../fonts';
import { language, t } from '../i18n';
import { icon } from '../icons';
import { type Context, EditSession, type Editor, editorAssistant, fullScreenItem, historyControls, isMod, toggleTool, zoomControl } from '../shell/app';
import { colorButton, colorWell, numberField, row, section, segmented, stepper } from '../shell/kit';
import { type MenuItem, SEP, ask, closeMenus, dropdown, notify, openMenus, showMenu, tool, showAttached } from '../shell/ui';
import { MAC, MIME, download, message, number, shortcut } from '../shell/util';
import { cssFont, fontPreviewNode, loadDocumentFonts } from './documents';
import english from './spreadsheet-functions/en.json';

// MARK: - Spreadsheets

export type Align = 'general' | 'left' | 'center' | 'right';
export type VAlign = 'bottom' | 'top' | 'middle';
export type CellStyleInfo = { bold: boolean; italic: boolean; underline: boolean; format: string; color?: string; background?: string;
  font?: string; size?: number; borders?: number; align?: Align; valign?: VAlign; wrap?: boolean };
export type ChartKind = 'bar' | 'line' | 'pie' | 'scatter';
export type ChartInfo = { id: number; title: string; kind: ChartKind; anchor: [number, number]; range: string | null;
  series: { name: string; points: [string, number | null][] }[] };
export type RuleInfo = { range: string; rule: 'greater' | 'less' | 'equal' | 'contains'; value: string; color: string | null;
  background: string | null; bold: boolean };
export type SheetSnapshot = {
  editable: boolean; reason: string | null; readOnly: boolean; external: boolean; sheets: { name: string }[]; active: number;
  sheet: { index: number; name: string; rows: number; cols: number; truncated: boolean; cells: [number, number, string][];
    inputs: [number, number, string][]; styles: [number, number, CellStyleInfo][]; rendered: [number, number, CellStyleInfo][];
    widths: [number, number][]; heights: [number, number][]; merges: [number, number, number, number][]; frozen: [number, number];
    hiddenRows: number[]; hiddenCols: number[]; filter: { range: string; column: string; contains: string; hidden: number[] } | null;
    conditional: RuleInfo[]; charts: ChartInfo[]; protected: boolean };
  canUndo: boolean; canRedo: boolean; dirty: boolean;
};
export const MAX_ROWS = 1000;
export const MAX_COLS = 100;
export const DEFAULT_WIDTH = 100;
export const DEFAULT_HEIGHT = 25;
export const NUMERIC = /^[-−+(]?([$€£¥₽₹₩₺₫฿₱₴₪]|zł|Ft|R\$|RM|Rp|Kč|kr|CHF|NT\$|HK\$|A\$|C\$|lei)?\s?\d[\d\s.,'’ ]*(%|[$€£¥₽₹₩₺₫฿₱₴₪]|\s?(zł|Ft|Kč|kr|lei)|\s?[A-Z]{3})?\)?$/;
export const PLAIN_NUMBER = /^[-−]?(\d{1,3}([,   ]\d{3})+|\d+)(\.\d+)?$/;
/** The currency symbol of the interface language and whether it goes before the number. */
export const CURRENCY: Record<string, [string, boolean]> = {
  en: ['$', true], de: ['€', false], fr: ['€', false], es: ['€', false], it: ['€', false], pt: ['R$', true], ru: ['₽', false],
  pl: ['zł', false], hu: ['Ft', false], tr: ['₺', true], ja: ['¥', true], 'zh-Hans': ['¥', true], 'zh-Hant': ['NT$', true],
  ko: ['₩', true], ar: ['$', true], id: ['Rp', true], ms: ['RM', true], th: ['฿', true], vi: ['₫', false], fil: ['₱', true],
};
/** Chart series colours: the app accents (DESIGN.md), then their tints. */
export const CHART_COLOURS = ['#1659D6', '#0E8A4A', '#E5671A', '#D81E35', '#6A2BD9', '#0B8FA6', '#F2B51B', '#8E1236'];
/** Messages of the engine when an opened Office file cannot take an edit without being rebuilt from the model. */
const NEEDS_DETACH = /cannot yet be updated safely|not yet supported safely|external Office format is not yet supported|View edits for this external/;

export function currencyFormat(): string {
  const [symbol, before] = CURRENCY[language] ?? CURRENCY.en;
  return before ? `"${symbol}"#,##0.00` : `#,##0.00 "${symbol}"`;
}

/** Date formats in the interface language's usual order. */
export function dateFormat(): string {
  if (['en'].includes(language)) return 'm/d/yyyy';
  if (['ja', 'zh-Hans', 'zh-Hant', 'ko', 'hu'].includes(language)) return 'yyyy-mm-dd';
  if (['de', 'ru', 'pl', 'tr'].includes(language)) return 'dd.mm.yyyy';
  return 'dd/mm/yyyy';
}

export function columnName(index: number): string {
  let name = '';
  for (let n = index + 1; n > 0; n = Math.floor((n - 1) / 26)) name = String.fromCharCode(65 + ((n - 1) % 26)) + name;
  return name;
}

/** "B3" → {r: 2, c: 1}; "C" → {r: -1, c: 2}. */
export function parseRef(text: string): { r: number; c: number } | null {
  const m = /^\$?([A-Za-z]{1,3})\$?([1-9][0-9]{0,6})?$/.exec(text.trim());
  if (!m) return null;
  const c = [...m[1].toUpperCase()].reduce((sum, ch) => sum * 26 + ch.charCodeAt(0) - 64, 0) - 1;
  return { r: m[2] ? Number(m[2]) - 1 : -1, c };
}

export function parseRange(text: string) {
  const [a, b = a] = text.split(':');
  const p = parseRef(a);
  const q = parseRef(b);
  if (!p || !q || p.r < 0 || q.r < 0) return null;
  return { r0: Math.min(p.r, q.r), r1: Math.max(p.r, q.r), c0: Math.min(p.c, q.c), c1: Math.max(p.c, q.c) };
}

/** Formats an optional cross-sheet qualifier (`Sheet2!` or `'Лист 2'!`). */
export function sheetPrefix(name: string | null | undefined): string {
  if (!name) return '';
  const plain = /^[A-Za-z_][A-Za-z0-9_]*$/.test(name) && !/^(true|false)$/i.test(name)
    && !(/^[A-Za-z]{1,3}[1-9][0-9]{0,6}$/.test(name) && (parseRef(name)?.c ?? 99999) < 16384 && (parseRef(name)?.r ?? 9999999) < 1048576);
  return plain ? `${name}!` : `'${name.replace(/'/g, "''")}'!`;
}

/** True when clicking/pointing at `caret` in `text` should insert or replace a formula reference. */
export function canInsertReference(text: string, caret: number, pointedSpan: { start: number; end: number } | null = null): boolean {
  if (!text.startsWith('=') || caret <= 0 || caret > text.length) return false;
  let inDouble = false, inSingle = false;
  for (let i = 0; i < caret; i++) {
    const ch = text[i];
    if (inDouble) {
      if (ch === '"') { if (text[i + 1] === '"' && i + 1 < caret) { i++; continue; } inDouble = false; }
    } else if (inSingle) {
      if (ch === "'") { if (text[i + 1] === "'" && i + 1 < caret) { i++; continue; } inSingle = false; }
    } else if (ch === '"') inDouble = true;
    else if (ch === "'") inSingle = true;
  }
  if (inDouble || inSingle) return false;
  if (pointedSpan && pointedSpan.end === caret && pointedSpan.end <= text.length) return true;
  return /[=(,;+\-*/^&<>:]\s*$/.test(text.slice(0, caret));
}

export type HighlightRef = {
  sheet: string | null; kind: 'cells' | 'rows' | 'cols';
  r0: number; c0: number; r1: number; c1: number;
  color: string; colorIndex: number; start: number; end: number;
};
export const REF_COLOURS = ['#1659D6', '#D33A2C', '#8430CE', '#188038', '#E8710A', '#0B8FA6', '#C2185B', '#795548'];

/** Finds all cell, range, whole-row (`3:7`) and whole-column (`B:D`) references outside string literals. */
export function findFormulaReferences(text: string): HighlightRef[] {
  if (!text.startsWith('=')) return [];
  let masked = '';
  let quoted = false;
  for (let i = 0; i < text.length; i++) {
    if (text[i] === '"') {
      if (quoted && text[i + 1] === '"') { masked += '  '; i++; continue; }
      quoted = !quoted;
      masked += '"';
      continue;
    }
    masked += quoted ? ' ' : text[i];
  }
  const re = /(?<![\p{L}\p{N}_.$!])((?:'(?:[^']|'')+'|[\p{L}_][\p{L}\p{N}_.]*)!)?(\$?[A-Za-z]{1,3}\$?[1-9][0-9]{0,6}(?::\$?[A-Za-z]{1,3}\$?[1-9][0-9]{0,6})?|\$?[A-Za-z]{1,3}:\$?[A-Za-z]{1,3}|\$?[1-9][0-9]{0,6}:\$?[1-9][0-9]{0,6})(?![\p{L}\p{N}_(])/gu;
  const colors = new Map<string, { color: string; colorIndex: number }>();
  const out: HighlightRef[] = [];
  for (const m of masked.matchAll(re)) {
    const start = m.index!;
    const end = start + m[0].length;
    let sheet: string | null = null;
    if (m[1]) {
      sheet = text.slice(start, start + m[1].length - 1);
      if (sheet.startsWith("'") && sheet.endsWith("'")) sheet = sheet.slice(1, -1).replace(/''/g, "'");
    }
    const clean = m[2].replace(/\$/g, '').toUpperCase();
    let parsed: Pick<HighlightRef, 'kind' | 'r0' | 'c0' | 'r1' | 'c1'> | null = null;
    let canonical = clean;
    const range = parseRange(clean);
    if (range && range.c1 < 16384 && range.r1 < 1048576) {
      parsed = { kind: 'cells', ...range };
      canonical = range.r0 === range.r1 && range.c0 === range.c1 ? `${columnName(range.c0)}${range.r0 + 1}`
        : `${columnName(range.c0)}${range.r0 + 1}:${columnName(range.c1)}${range.r1 + 1}`;
    } else if (clean.includes(':')) {
      const [a, b] = clean.split(':');
      if (/^[A-Z]{1,3}$/.test(a) && /^[A-Z]{1,3}$/.test(b)) {
        const ca = parseRef(a)?.c ?? -1, cb = parseRef(b)?.c ?? -1;
        if (ca >= 0 && cb >= 0 && ca < 16384 && cb < 16384) {
          const c0 = Math.min(ca, cb), c1 = Math.max(ca, cb);
          parsed = { kind: 'cols', r0: 0, r1: 1048575, c0, c1 };
          canonical = `${columnName(c0)}:${columnName(c1)}`;
        }
      } else if (/^[1-9][0-9]{0,6}$/.test(a) && /^[1-9][0-9]{0,6}$/.test(b)) {
        const ra = Number(a) - 1, rb = Number(b) - 1;
        if (ra >= 0 && rb >= 0 && ra < 1048576 && rb < 1048576) {
          const r0 = Math.min(ra, rb), r1 = Math.max(ra, rb);
          parsed = { kind: 'rows', r0, r1, c0: 0, c1: 16383 };
          canonical = `${r0 + 1}:${r1 + 1}`;
        }
      }
    }
    if (!parsed) continue;
    const key = `${(sheet ?? '').toLowerCase()}!${canonical}`;
    let entry = colors.get(key);
    if (!entry) {
      const colorIndex = colors.size % REF_COLOURS.length;
      entry = { color: REF_COLOURS[colorIndex], colorIndex };
      colors.set(key, entry);
    }
    out.push({ sheet, color: entry.color, colorIndex: entry.colorIndex, start, end, ...parsed });
  }
  return out;
}

// MARK: - Function catalogue (Insert ▸ Function, the formula hint)

export type FunctionInfo = { name: string; category: string; args: string; summary: string };
const FUNCTIONS: FunctionInfo[] = (english as { functions: [string, string, string, string][] }).functions
  .map(([name, category, args, summary]) => ({ name, category, args, summary }));
const translations = import.meta.glob<Record<string, string>>(['./spreadsheet-functions/*.json', '!./spreadsheet-functions/en.json'], { import: 'default' });
let functionStrings: Record<string, string> = {};
let functionLanguage = '';
async function loadFunctionStrings() {
  if (functionLanguage === language) return;
  const load = translations[`./spreadsheet-functions/${language}.json`];
  functionStrings = load ? await load() : {};
  functionLanguage = language;
}
const fnText = (text: string) => functionStrings[text] ?? text;
/** "SUM(number1, [number2], …)" with the list separator of the interface language. */
export const signature = (f: FunctionInfo) => `${f.name}(${f.args})`;
export const functionByName = (name: string) => FUNCTIONS.find((f) => f.name === name.toUpperCase());

/** The function whose argument list the caret is in ("=ROUND(SUM(A1:A3), |" → ROUND, argument 1). */
export function callAt(text: string, caret: number): { fn: FunctionInfo; arg: number } | null {
  if (!text.startsWith('=')) return null;
  const stack: { name: string; arg: number }[] = [];
  let quoted = false;
  for (let i = 0; i < caret && i < text.length; i++) {
    const ch = text[i];
    if (ch === '"') quoted = !quoted;
    if (quoted) continue;
    if (ch === '(') {
      const name = /([A-Za-z][A-Za-z0-9.]*)$/.exec(text.slice(0, i))?.[1] ?? '';
      stack.push({ name, arg: 0 });
    } else if (ch === ')') stack.pop();
    else if ((ch === ',' || ch === ';') && stack.length) stack[stack.length - 1].arg++;
  }
  for (let i = stack.length - 1; i >= 0; i--) {
    const fn = functionByName(stack[i].name);
    if (fn) return { fn, arg: stack[i].arg };
  }
  return null;
}

// MARK: - Charts

const svgNode = <K extends keyof SVGElementTagNameMap>(tag: K, attrs: Record<string, string | number> = {}, text?: string) => {
  const node = document.createElementNS('http://www.w3.org/2000/svg', tag);
  for (const [k, v] of Object.entries(attrs)) node.setAttribute(k, String(v));
  if (text !== undefined) node.textContent = text;
  return node;
};

/** A column, line, pie or scatter chart of computed series, drawn as SVG (titles, axes with ticks, legend). */
export function chartSvg(chart: ChartInfo, width = 480, height = 288): SVGSVGElement {
  const svg = svgNode('svg', { viewBox: `0 0 ${width} ${height}`, width, height, class: 'chart-svg', role: 'img',
    'aria-label': chart.title || t('xls.chart') });
  svg.append(svgNode('rect', { x: 0, y: 0, width, height, rx: 6, class: 'chart-bg' }));
  const top = chart.title ? 34 : 14;
  if (chart.title) svg.append(svgNode('text', { x: width / 2, y: 22, 'text-anchor': 'middle', class: 'chart-title' }, chart.title));
  const series = chart.series.filter((s) => s.points.length);
  const legendHeight = series.length > 1 || chart.kind === 'pie' ? 22 : 0;
  if (!series.length) {
    svg.append(svgNode('text', { x: width / 2, y: height / 2, 'text-anchor': 'middle', class: 'chart-label' }, t('xls.chartEmpty')));
    return svg;
  }
  const legend = (items: [string, string][]) => {
    let x = 12;
    for (const [name, colour] of items) {
      if (x > width - 40) break;
      svg.append(svgNode('rect', { x, y: height - 16, width: 10, height: 10, rx: 2, fill: colour }));
      const label = svgNode('text', { x: x + 14, y: height - 7, class: 'chart-label' }, name);
      svg.append(label);
      x += 24 + Math.min(120, name.length * 6.5);
    }
  };
  if (chart.kind === 'pie') {
    const points = series[0].points.filter(([, v]) => v !== null && v > 0) as [string, number][];
    const total = points.reduce((s, [, v]) => s + v, 0);
    const cx = width / 2, cy = top + (height - top - legendHeight) / 2, r = Math.max(10, Math.min(width / 2, (height - top - legendHeight) / 2) - 8);
    let angle = -Math.PI / 2;
    points.forEach(([label, v], i) => {
      const sweep = (v / total) * Math.PI * 2;
      const colour = CHART_COLOURS[i % CHART_COLOURS.length];
      const x0 = cx + r * Math.cos(angle), y0 = cy + r * Math.sin(angle);
      const x1 = cx + r * Math.cos(angle + sweep), y1 = cy + r * Math.sin(angle + sweep);
      const d = points.length === 1 ? `M${cx - r},${cy}a${r},${r} 0 1,0 ${2 * r},0a${r},${r} 0 1,0 ${-2 * r},0`
        : `M${cx},${cy}L${x0},${y0}A${r},${r} 0 ${sweep > Math.PI ? 1 : 0},1 ${x1},${y1}Z`;
      const slice = svgNode('path', { d, fill: colour, class: 'chart-slice' });
      slice.append(svgNode('title', {}, `${label}: ${number(v)} (${Math.round((v / total) * 100)}%)`));
      svg.append(slice);
      angle += sweep;
    });
    legend(points.map(([label], i) => [label, CHART_COLOURS[i % CHART_COLOURS.length]]));
    return svg;
  }
  const values = series.flatMap((s) => s.points.map(([, v]) => v)).filter((v): v is number => v !== null);
  const xs = chart.kind === 'scatter' ? series.flatMap((s) => s.points.map(([x]) => Number(x))).filter(Number.isFinite) : [];
  let lo = Math.min(0, ...values), hi = Math.max(0, ...values);
  if (lo === hi) hi = lo + 1;
  const step = niceStep((hi - lo) / 5);
  lo = Math.floor(lo / step) * step;
  hi = Math.ceil(hi / step) * step;
  const left = 48, right = width - 14, bottom = height - 26 - legendHeight;
  const y = (v: number) => bottom - ((v - lo) / (hi - lo)) * (bottom - top);
  for (let v = lo; v <= hi + step / 2; v += step) {
    svg.append(svgNode('line', { x1: left, x2: right, y1: y(v), y2: y(v), class: v === 0 ? 'chart-axis' : 'chart-gridline' }));
    svg.append(svgNode('text', { x: left - 6, y: y(v) + 4, 'text-anchor': 'end', class: 'chart-label' }, number(Math.round(v * 1e9) / 1e9)));
  }
  const labels = series[0].points.map(([label]) => label);
  const n = Math.max(1, ...series.map((s) => s.points.length));
  const band = (right - left) / n;
  let xlo = Math.min(...xs), xhi = Math.max(...xs);
  if (!(xhi > xlo)) { xlo = 0; xhi = Math.max(1, xhi); }
  const xAt = (i: number, label: string) => chart.kind === 'scatter' ? left + ((Number(label) - xlo) / (xhi - xlo)) * (right - left) : left + band * (i + 0.5);
  const every = Math.max(1, Math.ceil(n / Math.max(1, Math.floor((right - left) / 56))));
  if (chart.kind === 'scatter') {
    const xstep = niceStep((xhi - xlo) / 5);
    for (let v = Math.ceil(xlo / xstep) * xstep; v <= xhi; v += xstep) {
      svg.append(svgNode('text', { x: left + ((v - xlo) / (xhi - xlo)) * (right - left), y: bottom + 16, 'text-anchor': 'middle', class: 'chart-label' }, number(Math.round(v * 1e9) / 1e9)));
    }
  } else {
    labels.forEach((label, i) => {
      if (i % every === 0) svg.append(svgNode('text', { x: xAt(i, label), y: bottom + 16, 'text-anchor': 'middle', class: 'chart-label' }, label.length > 12 ? label.slice(0, 11) + '…' : label));
    });
  }
  series.forEach((s, k) => {
    const colour = CHART_COLOURS[k % CHART_COLOURS.length];
    if (chart.kind === 'bar') {
      const w = (band * 0.76) / series.length;
      s.points.forEach(([label, v], i) => {
        if (v === null) return;
        const x = left + band * i + band * 0.12 + w * k;
        const bar = svgNode('rect', { x, y: Math.min(y(v), y(0)), width: Math.max(1, w - 1), height: Math.abs(y(v) - y(0)), fill: colour, class: 'chart-bar' });
        bar.append(svgNode('title', {}, `${s.name} · ${label}: ${number(v)}`));
        svg.append(bar);
      });
    } else {
      const pts = s.points.map(([label, v], i) => (v === null ? null : [xAt(i, label), y(v), label, v] as const)).filter((p) => p !== null);
      if (chart.kind === 'line') {
        svg.append(svgNode('polyline', { points: pts.map(([x, yy]) => `${x},${yy}`).join(' '), fill: 'none', stroke: colour, 'stroke-width': 2, class: 'chart-line' }));
      }
      for (const [x, yy, label, v] of pts) {
        const dot = svgNode('circle', { cx: x, cy: yy, r: chart.kind === 'scatter' ? 3.5 : 3, fill: colour, class: 'chart-point' });
        dot.append(svgNode('title', {}, `${s.name} · ${label}: ${number(v)}`));
        svg.append(dot);
      }
    }
  });
  if (legendHeight) legend(series.map((s, k) => [s.name, CHART_COLOURS[k % CHART_COLOURS.length]]));
  return svg;
}

function niceStep(raw: number): number {
  if (!(raw > 0)) return 1;
  const magnitude = 10 ** Math.floor(Math.log10(raw));
  const f = raw / magnitude;
  return (f <= 1 ? 1 : f <= 2 ? 2 : f <= 5 ? 5 : 10) * magnitude;
}

// MARK: - Dialogs

/** A modal dialog with a title, content and OK/Cancel; resolves true on OK (Enter in a field submits). */
function formDialog(title: string, content: HTMLElement[], ok: string, options: { wide?: boolean; validate?: () => boolean } = {}): Promise<boolean> {
  return new Promise((resolve) => {
    const okButton = el('button', { type: 'submit', className: 'primary', textContent: ok });
    const cancel = el('button', { type: 'button', className: 'text-button', textContent: t('xls.cancel') });
    const form = el('form', { method: 'dialog', className: 'xls-form' }, ...content,
      el('div', { className: 'dialog-actions' }, cancel, okButton));
    const dialog = el('dialog', { className: `dialog xls-dialog${options.wide ? ' wide' : ''}`, aria: { label: title } },
      el('h2', { className: 'xls-dialog-title', textContent: title }), form);
    let result = false;
    form.addEventListener('submit', (e) => {
      if (options.validate && !options.validate()) {
        e.preventDefault();
        return;
      }
      result = true;
    });
    cancel.addEventListener('click', () => dialog.close());
    dialog.addEventListener('close', () => {
      dialog.remove();
      resolve(result);
    });
    document.body.append(dialog);
    showAttached(dialog);
    (dialog.querySelector('input, select, textarea') as HTMLElement | null)?.focus();
  });
}

const field = (label: string, control: HTMLElement) => el('label', { className: 'xls-field' }, el('span', { textContent: label }), control);
const options = (items: [string, string][], value: string) => {
  const select = el('select', {});
  for (const [v, label] of items) select.append(el('option', { value: v, textContent: label, selected: v === value }));
  return select;
};
const checkbox = (label: string, checked = false) => {
  const input = el('input', { type: 'checkbox', checked });
  return { input, node: el('label', { className: 'xls-check' }, input, el('span', { textContent: label })) };
};

// MARK: - The editor

export async function viewSpreadsheet(ctx: Context): Promise<Editor> {
  const { file, kind } = ctx;
  const session = await EditSession.open(file, 'spreadsheet', kind);
  const load = (sheet?: number) => session.snapshot<SheetSnapshot>({ ...(sheet === undefined ? {} : { sheet }), maxRows: MAX_ROWS, maxCols: MAX_COLS });
  let snap: SheetSnapshot;
  try {
    snap = await load();
  } catch (error) {
    session.close();
    throw error;
  }
  void loadFunctionStrings();
  const editable = snap.editable;
  let sheetIndex = snap.sheet.index;
  let table: HTMLTableElement;
  let cols: HTMLTableColElement[] = [];
  let size = { rows: 0, cols: 0 };
  let visibleRows: number[] = [], visibleCols: number[] = [];
  let rowIndex = new Map<number, number>(), colIndex = new Map<number, number>();
  let anchor = { r: 0, c: 0 };
  let focus = { r: 0, c: 0 };
  let marked: HTMLElement[] = [];
  let shown = new Map<string, string>();
  let inputs = new Map<string, string>();
  let styles = new Map<string, CellStyleInfo>();
  let rendered = new Map<string, CellStyleInfo>();
  /** Merged ranges by their top-left cell, and every cell they cover (other than the top-left) → its top-left. */
  let merges = new Map<string, { r1: number; c1: number }>();
  let covered = new Map<string, { r: number; c: number }>();
  let widths: number[] = [];
  let heights = new Map<number, number>();
  let hiddenRows = new Set<number>();
  let hiddenCols = new Set<number>();
  let selectedChart: number | null = null;
  let selectNewChart = false;
  const key = (r: number, c: number) => `${r},${c}`;
  const nameBox = el('span', { className: 'namebox', dir: 'ltr' });
  // The formula bar shows the active cell's input (a formula rather than its result) and edits it.
  const valueBox = el('span', { className: 'valuebox', dir: 'auto', spellcheck: false, role: 'textbox', aria: { label: t('sheet.formula') } });
  if (editable) {
    try {
      valueBox.contentEditable = 'plaintext-only';
    } catch {
      valueBox.contentEditable = 'true'; // browsers without plaintext-only editing
    }
  }
  const fxButton = el('button', { type: 'button', className: 'fx', textContent: 'fx', title: t('xls.insertFunction'),
    aria: { label: t('xls.insertFunction') }, disabled: !editable });
  const hint = el('div', { className: 'formula-hint', hidden: true, dir: 'ltr', role: 'status' });
  const scroll = el('div', { className: 'grid-scroll', dir: 'ltr', tabIndex: 0, aria: { label: t('nav.spreadsheets') } });
  const tabs = el('div', { className: 'sheet-tabs', role: 'tablist' });
  const note = el('span', { className: 'sheet-note' });
  const chip = el('span', { className: 'status-chip', hidden: true });
  const zoomTarget = el('div', { className: 'grid-zoom' });
  const refLayer = el('div', { className: 'ref-layer' });
  const chartLayer = el('div', { className: 'chart-layer' });
  const fillHandle = el('div', { className: 'fill-handle', hidden: !editable, title: t('xls.fillHandle') });
  const fillPreview = el('div', { className: 'fill-preview', hidden: true });
  scroll.append(zoomTarget);

  const cell = (r: number, c: number) => table.tBodies[0].rows[rowIndex.get(r) ?? -1]?.cells[(colIndex.get(c) ?? -2) + 1];
  const inputOf = (r: number, c: number) => inputs.get(key(r, c)) ?? shown.get(key(r, c)) ?? '';
  const ref = (r: number, c: number) => `${columnName(c)}${r + 1}`;
  const bounds = () => {
    let r0 = Math.min(anchor.r, focus.r), r1 = Math.max(anchor.r, focus.r), c0 = Math.min(anchor.c, focus.c), c1 = Math.max(anchor.c, focus.c);
    // A selection that touches a merged range covers all of it (whole rows and columns stay as selected).
    if ((r0 === 0 && r1 === size.rows - 1) || (c0 === 0 && c1 === size.cols - 1)) return { r0, r1, c0, c1 };
    for (const [k, m] of merges) {
      const [r, c] = k.split(',').map(Number);
      if (r <= r1 && m.r1 >= r0 && c <= c1 && m.c1 >= c0) {
        r0 = Math.min(r0, r); c0 = Math.min(c0, c); r1 = Math.max(r1, m.r1); c1 = Math.max(c1, m.c1);
      }
    }
    return { r0, r1, c0, c1 };
  };
  const rangeRef = () => {
    const { r0, r1, c0, c1 } = bounds();
    return r1 > r0 || c1 > c0 ? `${ref(r0, c0)}:${ref(r1, c1)}` : ref(r0, c0);
  };
  const visiblePosition = (value: number, axis: number[]) => axis.find(n => n >= value) ?? axis.at(-1)!;
  const clampFocus = (pos: { r: number; c: number }) => ({
    r: visiblePosition(pos.r, visibleRows), c: visiblePosition(pos.c, visibleCols),
  });
  const select = (to: { r: number; c: number }, extend = false) => {
    let target = clampFocus(to);
    const owner = covered.get(key(target.r, target.c));
    if (owner && rowIndex.has(owner.r) && colIndex.has(owner.c)) target = owner;
    focus = target;
    if (!extend) anchor = { ...focus };
    marked.forEach((n) => n.classList.remove('in-range', 'selected', 'hl'));
    marked = [];
    const { r0, r1, c0, c1 } = bounds();
    let sum = 0;
    let numbers = 0;
    let filled = 0;
    const many = r1 > r0 || c1 > c0;
    for (const r of visibleRows.filter(r => r >= r0 && r <= r1)) {
      for (const c of visibleCols.filter(c => c >= c0 && c <= c1)) {
        const td = cell(r, c);
        if (!td) continue;
        if (many && !(merges.has(key(r, c)) && merges.get(key(r, c))!.r1 === r1 && r === r0 && c === c0 && merges.get(key(r, c))!.c1 === c1)) {
          td.classList.add('in-range');
          marked.push(td);
        }
        const text = shown.get(key(r, c))?.trim() ?? '';
        if (text) filled++;
        if (PLAIN_NUMBER.test(text)) {
          sum += Number(text.replace(/[,   ]/g, '').replace('−', '-'));
          numbers++;
        }
      }
    }
    const active = cell(focus.r, focus.c)!;
    active.classList.add('selected');
    marked.push(active);
    for (const c of visibleCols.filter(c => c >= c0 && c <= c1)) {
      const th = table.tHead!.rows[0].cells[colIndex.get(c)! + 1];
      th.classList.add('hl');
      marked.push(th);
    }
    for (const r of visibleRows.filter(r => r >= r0 && r <= r1)) {
      const th = table.tBodies[0].rows[rowIndex.get(r)!].cells[0];
      th.classList.add('hl');
      marked.push(th);
    }
    nameBox.textContent = formulaOrigin ? ref(formulaOrigin.r, formulaOrigin.c) : rangeRef();
    if (document.activeElement !== valueBox && !formulaEdited && !editing) valueBox.textContent = inputOf(focus.r, focus.c);
    const parts = [];
    if (numbers) parts.push(t('sheet.sum', { sum: number(Math.round(sum * 1e10) / 1e10) }));
    if (filled > 1) parts.push(t('sheet.count', { count: number(filled) }));
    chip.textContent = parts.join(' · ');
    chip.hidden = parts.length === 0;
    placeFillHandle();
    updateTools();
    drawReferences();
  };
  const reveal = () => cell(focus.r, focus.c)?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  const activeStyle = () => styles.get(key(focus.r, focus.c));

  /** Where a cell's box lies in the grid (unzoomed pixels). */
  const box = (r: number, c: number) => {
    const td = cell(r, c);
    return td ? { x: td.offsetLeft, y: td.offsetTop, w: td.offsetWidth, h: td.offsetHeight } : { x: 0, y: 0, w: 0, h: 0 };
  };
  function placeFillHandle() {
    if (!editable || !table) return;
    const { r1, c1 } = bounds();
    const anchorCell = covered.get(key(r1, c1)) ?? { r: r1, c: c1 };
    const b = box(anchorCell.r, anchorCell.c);
    const m = merges.get(key(anchorCell.r, anchorCell.c));
    fillHandle.hidden = !!editing || hiddenRows.has(r1) || hiddenCols.has(c1) || (!m && b.w === 0);
    fillHandle.style.left = `${b.x + b.w - 4}px`;
    fillHandle.style.top = `${b.y + b.h - 4}px`;
  }

  // MARK: Drawing cells

  const fillCell = (td: HTMLTableCellElement, r: number, c: number) => {
    if (editing?.td === td) return;
    const k = key(r, c);
    const text = shown.get(k) ?? '';
    const style = rendered.get(k) ?? styles.get(k);
    td.textContent = text;
    td.style.color = style?.color ?? '';
    td.style.backgroundColor = style?.background ?? '';
    td.style.fontFamily = style?.font ? cssFont(style.font) : '';
    if (style?.font) td.dataset.font = style.font;
    else delete td.dataset.font;
    td.style.fontSize = style?.size ? `${style.size}pt` : '';
    td.style.textAlign = style?.align && style.align !== 'general' ? style.align : '';
    td.style.verticalAlign = style?.valign === 'top' ? 'top' : style?.valign === 'middle' ? 'middle' : '';
    const edges = style?.borders ?? 0;
    const shadows = [edges & 1 ? 'inset 0 1px 0 var(--cell-border)' : '', edges & 2 ? 'inset -1px 0 0 var(--cell-border)' : '',
      edges & 4 ? 'inset 0 -1px 0 var(--cell-border)' : '', edges & 8 ? 'inset 1px 0 0 var(--cell-border)' : ''].filter(Boolean);
    if (shadows.length) td.style.setProperty('--edges', shadows.join(', '));
    else td.style.removeProperty('--edges');
    td.className = [NUMERIC.test(text.trim()) && (!style?.align || style.align === 'general') ? 'num' : '', style?.bold ? 'b' : '',
      style?.italic ? 'i' : '', style?.underline ? 'u' : '', style?.wrap ? 'wrap' : '', covered.has(k) ? 'covered' : '',
      hiddenCols.has(c) ? 'hc' : ''].filter(Boolean).join(' ');
    const m = merges.get(k);
    td.colSpan = m ? visibleCols.filter(n => n >= c && n <= m.c1).length : 1;
    td.rowSpan = m ? visibleRows.filter(n => n >= r && n <= m.r1).length : 1;
  };

  /** Takes a snapshot of the shown sheet; redraws the grid (or only its cells when its size is unchanged). */
  const apply = (next: SheetSnapshot, keepSelection: boolean) => {
    snap = next;
    sheetIndex = next.sheet.index;
    const sheet = next.sheet;
    shown = new Map(sheet.cells.map(([r, c, text]) => [key(r, c), text]));
    inputs = new Map(sheet.inputs.map(([r, c, text]) => [key(r, c), text]));
    styles = new Map(sheet.styles.map(([r, c, style]) => [key(r, c), style]));
    rendered = new Map((sheet.rendered ?? []).map(([r, c, style]) => [key(r, c), style]));
    merges = new Map();
    covered = new Map();
    for (const [r0, c0, r1, c1] of sheet.merges ?? []) {
      merges.set(key(r0, c0), { r1, c1 });
      for (let r = r0; r <= r1; r++) for (let c = c0; c <= c1; c++) if (r !== r0 || c !== c0) covered.set(key(r, c), { r: r0, c: c0 });
    }
    hiddenRows = new Set([...(sheet.hiddenRows ?? []), ...(sheet.filter?.hidden ?? [])]);
    hiddenCols = new Set(sheet.hiddenCols ?? []);
    heights = new Map(sheet.heights ?? []);
    const used = sheet.cells.reduce(([r, c], [row, col]) => [Math.max(r, row + 1), Math.max(c, col + 1)], [0, 0]);
    const reach = (sheet.charts ?? []).reduce(([r, c], chart) => [Math.max(r, chart.anchor[0] + 14), Math.max(c, chart.anchor[1] + 6)], [0, 0]);
    const wanted = { rows: Math.min(Math.max(sheet.rows, used[0] + 20, reach[0], 40), MAX_ROWS), cols: Math.min(Math.max(sheet.cols, used[1] + 4, reach[1], 16), MAX_COLS) };
    const rows = visibleAxis(0, wanted.rows, hiddenRows, 1048576);
    const columns = visibleAxis(0, wanted.cols, hiddenCols, 16384);
    const same = (a: number[], b: number[]) => a.length === b.length && a.every((n, i) => n === b[i]);
    if (keepSelection && table && same(rows, visibleRows) && same(columns, visibleCols)) {
      for (const r of rows) for (const c of columns) fillCell(cell(r, c)!, r, c);
    } else {
      visibleRows = rows;
      visibleCols = columns;
      size = { rows: (rows.at(-1) ?? 0) + 1, cols: (columns.at(-1) ?? 0) + 1 };
      rowIndex = new Map(rows.map((n, i) => [n, i]));
      colIndex = new Map(columns.map((n, i) => [n, i]));
      buildTable();
    }
    layout();
    if (keepSelection) {
      anchor = clampFocus(anchor);
      select(focus, true);
    } else {
      scroll.scrollTo(0, 0);
      selectedChart = null;
      select({ r: 0, c: 0 });
      if (!editing && !formulaEdited && scroll.isConnected && scroll.offsetParent !== null
        && !document.activeElement?.closest('dialog, input, select, textarea, [contenteditable]')) {
        scroll.focus({ preventScroll: true });
      }
    }
    drawReferences();
    renderTabs();
    const notes = [];
    if (sheet.truncated) notes.push(t('sheet.truncated', { rows: number(MAX_ROWS), columns: number(MAX_COLS) }));
    if (sheet.protected) notes.push(t('xls.protected'));
    if (sheet.filter) notes.push(t('xls.filtered', { count: number(sheet.filter.hidden.length) }));
    note.textContent = notes.join(' · ');
    history.update();
    ctx.changed();
    const fonts = [...new Set([...styles.values()].map((s) => s.font).filter((f): f is string => !!f))];
    if (fonts.length) void loadDocumentFonts(fonts.map((font) => ({ font, text: [...shown.values()].join(' ').slice(0, 2000) })), table);
  };

  /** Column widths, row heights, hidden rows and columns, frozen panes and charts of the drawn grid. */
  function layout() {
    if (selectNewChart) {
      selectedChart = snap.sheet.charts?.at(-1)?.id ?? null;
      selectNewChart = false;
    }
    widths = Array.from({ length: size.cols }, () => DEFAULT_WIDTH);
    for (const [c, w] of snap.sheet.widths ?? []) if (c < size.cols) widths[c] = w;
    cols.forEach((col, i) => (col.style.width = `${widths[visibleCols[i]]}px`));
    table.style.width = `${46 + visibleCols.reduce((sum, c) => sum + widths[c], 0)}px`;
    const head = table.tHead!.rows[0];
    const body = table.tBodies[0];
    for (const r of visibleRows) {
      const tr = body.rows[rowIndex.get(r)!];
      const h = heights.get(r);
      tr.style.height = h ? `${h}px` : '';
      tr.classList.toggle('sized', !!h);
    }
    // Frozen rows and columns stay in view: sticky at their offsets below the header row and right of the row numbers.
    table.querySelectorAll('.frozen-row, .frozen-col, .frozen-edge-r, .frozen-edge-c').forEach((n) => {
      n.classList.remove('frozen-row', 'frozen-col', 'frozen-edge-r', 'frozen-edge-c');
      (n as HTMLElement).style.removeProperty('--top');
      (n as HTMLElement).style.removeProperty('--left');
    });
    const [frozenRows, frozenCols] = snap.sheet.frozen ?? [0, 0];
    for (const r of visibleRows.filter(r => r < frozenRows)) {
      const tr = body.rows[rowIndex.get(r)!];
      for (const td of [...tr.cells]) {
        td.classList.add('frozen-row');
        td.style.setProperty('--top', `${tr.offsetTop}px`);
        if (r === frozenRows - 1) td.classList.add('frozen-edge-r');
      }
    }
    if (frozenCols) {
      const lefts = [...head.cells].map((th) => th.offsetLeft);
      for (const tr of [head, ...body.rows]) {
        for (const c of visibleCols.filter(c => c < frozenCols)) {
          const i = colIndex.get(c)! + 1;
          const td = tr.cells[i];
          td.classList.add('frozen-col');
          td.style.setProperty('--left', `${lefts[i]}px`);
          if (c === frozenCols - 1) td.classList.add('frozen-edge-c');
        }
      }
    }
    drawCharts();
    drawReferences();
  }

  const buildTable = () => {
    cols = visibleCols.map(() => el('col', {}));
    const head = el('tr', {}, el('th', { className: 'corner', title: t('edit.selectAll') }),
      ...visibleCols.map(c => el('th', { scope: 'col', dataset: { col: String(c) } },
        el('span', { textContent: columnName(c) }), editable ? el('span', { className: 'col-resize', aria: { hidden: 'true' } }) : null)));
    const body = visibleRows.map(r => el('tr', {}, el('th', { scope: 'row', dataset: { row: String(r) } },
      el('span', { textContent: String(r + 1) }), editable ? el('span', { className: 'row-resize', aria: { hidden: 'true' } }) : null),
    ...visibleCols.map(c => {
      const td = el('td', { dataset: { ref: ref(r, c) } });
      fillCell(td, r, c);
      return td;
    })));
    table = el('table', { className: 'grid' }, el('colgroup', {}, el('col', { className: 'row-head-col' }), ...cols),
      el('thead', {}, head), el('tbody', {}, ...body));
    const at = (target: EventTarget | null) => {
      const td = (target as HTMLElement | null)?.closest?.('td');
      return td?.dataset.ref ? parseRef(td.dataset.ref) : null;
    };
    let dragging: 'cells' | 'rows' | 'cols' | null = null;
    let keepEditor = false;
    table.addEventListener('pointerdown', (e) => {
      const target = e.target as HTMLElement;
      if (e.button !== 0 || target.closest('.cell-editor')) return;
      if (target.closest('.col-resize, .row-resize')) return resizeStart(e, target);
      const th = target.closest('th');
      if (th) {
        if (pointing()) {
          e.preventDefault();
          keepEditor = true;
          const prefix = crossSheetPrefix();
          if (th.classList.contains('corner')) {
            insertReference(`${prefix}1:1048576`);
            pointAxisAnchor = null;
          } else if (th.dataset.col) {
            const c = Number(th.dataset.col);
            const start = e.shiftKey && lastAxisAnchor?.kind === 'cols' ? lastAxisAnchor.index : c;
            pointAxisAnchor = { kind: 'cols', index: start };
            lastAxisAnchor = pointAxisAnchor;
            insertReference(`${prefix}${columnName(Math.min(start, c))}:${columnName(Math.max(start, c))}`);
            dragging = 'cols';
          } else if (th.dataset.row) {
            const r = Number(th.dataset.row);
            const start = e.shiftKey && lastAxisAnchor?.kind === 'rows' ? lastAxisAnchor.index : r;
            pointAxisAnchor = { kind: 'rows', index: start };
            lastAxisAnchor = pointAxisAnchor;
            insertReference(`${prefix}${Math.min(start, r) + 1}:${Math.max(start, r) + 1}`);
            dragging = 'rows';
          }
          return;
        }
        if (editing || formulaEdited) commitEdit();
        scroll.focus({ preventScroll: true });
        selectedChart = null;
        drawCharts();
        if (th.classList.contains('corner')) {
          anchor = { r: 0, c: 0 };
          select({ r: size.rows - 1, c: size.cols - 1 }, true);
        } else if (th.dataset.col) {
          const c = Number(th.dataset.col);
          if (e.shiftKey) select({ r: size.rows - 1, c }, true);
          else { anchor = { r: 0, c }; select({ r: size.rows - 1, c }, true); }
          dragging = 'cols';
        } else if (th.dataset.row) {
          const r = Number(th.dataset.row);
          if (e.shiftKey) select({ r, c: size.cols - 1 }, true);
          else { anchor = { r, c: 0 }; select({ r, c: size.cols - 1 }, true); }
          dragging = 'rows';
        }
        return;
      }
      const pos = at(target);
      if (!pos) return;
      // While a formula is typed (in-cell or in the formula bar), a click puts the cell's reference into it (Excel's point mode).
      if (pointing()) {
        e.preventDefault();
        const start = e.shiftKey && (pointAnchor ?? arrowAnchor) ? (pointAnchor ?? arrowAnchor)! : pos;
        pointAnchor = start;
        arrowAnchor = start;
        arrowCursor = pos;
        pointAxisAnchor = null;
        const body = start.r === pos.r && start.c === pos.c ? ref(pos.r, pos.c)
          : `${ref(Math.min(start.r, pos.r), Math.min(start.c, pos.c))}:${ref(Math.max(start.r, pos.r), Math.max(start.c, pos.c))}`;
        insertReference(crossSheetPrefix() + body);
        keepEditor = true;
        dragging = 'cells';
        return;
      }
      if (editing || formulaEdited) commitEdit();
      scroll.focus({ preventScroll: true });
      selectedChart = null;
      drawCharts();
      select(pos, e.shiftKey);
      dragging = 'cells';
    });
    // A click that points at a cell or header must not take the focus from the cell editor or formula bar.
    table.addEventListener('mousedown', (e) => {
      if (keepEditor) e.preventDefault();
      keepEditor = false;
    });
    table.addEventListener('pointerover', (e) => {
      if (!dragging || e.buttons !== 1) return;
      const target = e.target as HTMLElement;
      if (dragging === 'cols') {
        const th = target.closest('th[data-col]') as HTMLElement | null;
        if (!th) return;
        const c = Number(th.dataset.col);
        if (pointAxisAnchor?.kind === 'cols') {
          insertReference(`${crossSheetPrefix()}${columnName(Math.min(pointAxisAnchor.index, c))}:${columnName(Math.max(pointAxisAnchor.index, c))}`, true);
        } else select({ r: size.rows - 1, c }, true);
        return;
      }
      if (dragging === 'rows') {
        const th = target.closest('th[data-row]') as HTMLElement | null;
        if (!th) return;
        const r = Number(th.dataset.row);
        if (pointAxisAnchor?.kind === 'rows') {
          insertReference(`${crossSheetPrefix()}${Math.min(pointAxisAnchor.index, r) + 1}:${Math.max(pointAxisAnchor.index, r) + 1}`, true);
        } else select({ r, c: size.cols - 1 }, true);
        return;
      }
      const pos = at(target);
      if (!pos) return;
      if (pointAnchor) {
        const a = pointAnchor;
        arrowCursor = pos;
        const text = a.r === pos.r && a.c === pos.c ? ref(a.r, a.c)
          : `${ref(Math.min(a.r, pos.r), Math.min(a.c, pos.c))}:${ref(Math.max(a.r, pos.r), Math.max(a.c, pos.c))}`;
        insertReference(crossSheetPrefix() + text, true);
        return;
      }
      select(pos, true);
    });
    table.addEventListener('dblclick', (e) => {
      const target = e.target as HTMLElement;
      const handle = target.closest('.col-resize, .row-resize');
      if (handle && editable) return autofit(handle.classList.contains('col-resize'), Number((handle.parentElement as HTMLElement).dataset.col ?? (handle.parentElement as HTMLElement).dataset.row));
      const pos = at(target);
      if (pos && editable) beginEdit(inputOf(pos.r, pos.c), false);
    });
    table.addEventListener('contextmenu', (e) => {
      const target = e.target as HTMLElement;
      const th = target.closest('th') as HTMLElement | null;
      const pos = at(target);
      if (!editable || (!pos && !th)) return;
      e.preventDefault();
      if (pos) {
        const { r0, r1, c0, c1 } = bounds();
        if (pos.r < r0 || pos.r > r1 || pos.c < c0 || pos.c > c1) select(pos);
      }
      const anchorNode = (pos ? cell(pos.r, pos.c) : th) as HTMLElement;
      const items = th?.dataset.col ? columnMenu() : th?.dataset.row ? rowMenu() : cellMenu();
      showMenu(items, anchorNode, 0, { focus: 'first' });
    });
    window.addEventListener('pointerup', () => {
      dragging = null;
      pointAnchor = null;
      pointAxisAnchor = null;
    });
    zoomTarget.replaceChildren(table, refLayer, chartLayer, fillHandle, fillPreview);
  };

  // MARK: Resizing columns and rows

  function resizeStart(e: PointerEvent, handle: HTMLElement) {
    e.preventDefault();
    const th = handle.parentElement as HTMLElement;
    const columns = handle.classList.contains('col-resize');
    const index = Number(columns ? th.dataset.col : th.dataset.row);
    const zoom = Number(zoomTarget.style.zoom || 1);
    const start = columns ? e.clientX : e.clientY;
    const initial = columns ? widths[index] : heights.get(index) ?? cell(index, visibleCols[0])?.parentElement?.offsetHeight ?? DEFAULT_HEIGHT;
    let value = initial;
    const tr = table.tBodies[0].rows[rowIndex.get(index) ?? -1];
    const move = (ev: PointerEvent) => {
      value = Math.round(Math.max(columns ? 12 : 8, initial + ((columns ? ev.clientX : ev.clientY) - start) / zoom));
      if (columns) {
        cols[colIndex.get(index)!].style.width = `${value}px`;
        table.style.width = `${46 + widths.reduce((s, w, c) => s + (hiddenCols.has(c) ? 0 : c === index ? value : w), 0)}px`;
      } else {
        tr.style.height = `${value}px`;
        tr.classList.add('sized');
      }
      th.title = `${value} px`;
    };
    const up = () => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      if (value === initial) return;
      // Dragging the edge of a selected column or row resizes every selected one, as in the Mac app.
      const { r0, r1, c0, c1 } = bounds();
      const whole = columns ? r0 === 0 && r1 === size.rows - 1 && index >= c0 && index <= c1 : c0 === 0 && c1 === size.cols - 1 && index >= r0 && index <= r1;
      const from = whole ? (columns ? c0 : r0) : index;
      const count = whole ? (columns ? c1 - c0 + 1 : r1 - r0 + 1) : 1;
      void send(withSheet(columns ? { command: 'set_column_width', column: columnName(from), count, width: value }
        : { command: 'set_row_height', row: from + 1, count, height: value }));
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
  }
  /** Double-click on a column's edge: the width of its widest content. Rows: the height of their tallest cell. */
  function autofit(columns: boolean, index: number) {
    if (columns) {
      let widest = 24;
      const probe = el('span', { className: 'grid-probe' });
      table.append(probe);
      for (const r of visibleRows) {
        const td = cell(r, index);
        if (!td?.textContent || td.colSpan > 1) continue;
        probe.style.font = getComputedStyle(td).font;
        probe.textContent = td.textContent;
        widest = Math.max(widest, probe.offsetWidth + 14);
      }
      probe.remove();
      void send(withSheet({ command: 'set_column_width', column: columnName(index), width: Math.min(1785, Math.ceil(widest)) }));
    } else {
      const tr = table.tBodies[0].rows[rowIndex.get(index) ?? -1];
      tr.style.height = '';
      tr.classList.remove('sized');
      const natural = Math.max(...[...tr.cells].map((td) => td.scrollHeight), 20);
      void send(withSheet({ command: 'set_row_height', row: index + 1, height: Math.min(545, natural) }));
    }
  }

  // MARK: Fill handle (AutoFill)

  fillHandle.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || !editable) return;
    e.preventDefault();
    e.stopPropagation();
    if (editing || formulaEdited) commitEdit();
    const source = bounds();
    let destination = { ...source };
    const target = (ev: PointerEvent) => {
      const td = (document.elementFromPoint(ev.clientX, ev.clientY) as HTMLElement | null)?.closest('td') as HTMLTableCellElement | null;
      if (!td || !table.contains(td)) return;
      const { r, c } = parseRef(td.dataset.ref!)!;
      const down = r - source.r1, up = source.r0 - r, right = c - source.c1, left = source.c0 - c;
      const vertical = Math.max(down, up) >= Math.max(right, left);
      destination = { ...source };
      if (vertical && down > 0) destination.r1 = r;
      else if (vertical && up > 0) destination.r0 = r;
      else if (!vertical && right > 0) destination.c1 = c;
      else if (!vertical && left > 0) destination.c0 = c;
      const a = box(destination.r0, destination.c0), b = box(destination.r1, destination.c1);
      Object.assign(fillPreview.style, { left: `${a.x}px`, top: `${a.y}px`, width: `${b.x + b.w - a.x}px`, height: `${b.y + b.h - a.y}px` });
      fillPreview.hidden = false;
    };
    const up = () => {
      window.removeEventListener('pointermove', target);
      window.removeEventListener('pointerup', up);
      fillPreview.hidden = true;
      if (destination.r0 === source.r0 && destination.r1 === source.r1 && destination.c0 === source.c0 && destination.c1 === source.c1) return;
      const text = (b: typeof source) => `${ref(b.r0, b.c0)}:${ref(b.r1, b.c1)}`;
      void send(withSheet({ command: 'autofill', source: text(source), destination: text(destination) }), () => {
        anchor = { r: destination.r0, c: destination.c0 };
        focus = { r: destination.r1, c: destination.c1 };
      });
    };
    window.addEventListener('pointermove', target);
    window.addEventListener('pointerup', up);
  });

  // MARK: Charts on the sheet

  function drawCharts() {
    chartLayer.replaceChildren();
    for (const chart of snap.sheet.charts ?? []) {
      const [r, c] = chart.anchor;
      const b = r < size.rows && c < size.cols ? box(r, c) : { x: 0, y: 0, w: 0, h: 0 };
      const frame = el('div', { className: `chart-frame${chart.id === selectedChart ? ' selected' : ''}`, tabIndex: 0, role: 'figure',
        aria: { label: chart.title || t('xls.chart') }, dataset: { chart: String(chart.id) } }, chartSvg(chart));
      frame.style.left = `${b.x}px`;
      frame.style.top = `${b.y}px`;
      frame.addEventListener('pointerdown', (e) => chartPointer(e, chart, frame));
      frame.addEventListener('keydown', (e) => {
        if ((e.key === 'Delete' || e.key === 'Backspace') && editable) {
          e.preventDefault();
          void send(withSheet({ command: 'delete_chart', id: chart.id }), () => (selectedChart = null));
        } else if (e.key === 'Escape') {
          selectedChart = null;
          drawCharts();
          scroll.focus({ preventScroll: true });
        }
      });
      chartLayer.append(frame);
    }
    updateInspector();
  }
  function chartPointer(e: PointerEvent, chart: ChartInfo, frame: HTMLElement) {
    if (e.button !== 0) return;
    e.preventDefault();
    if (editing || formulaEdited) commitEdit();
    selectedChart = chart.id;
    chartLayer.querySelectorAll('.chart-frame').forEach((f) => f.classList.toggle('selected', f === frame));
    frame.focus({ preventScroll: true });
    updateInspector();
    if (!editable) return;
    // Dragging moves the chart; it lands on the cell under its top-left corner.
    const zoom = Number(zoomTarget.style.zoom || 1);
    const sx = e.clientX, sy = e.clientY;
    const ox = frame.offsetLeft, oy = frame.offsetTop;
    let moved = false;
    const move = (ev: PointerEvent) => {
      const dx = (ev.clientX - sx) / zoom, dy = (ev.clientY - sy) / zoom;
      if (!moved && Math.hypot(dx, dy) < 4) return;
      moved = true;
      frame.style.left = `${Math.max(0, ox + dx)}px`;
      frame.style.top = `${Math.max(0, oy + dy)}px`;
    };
    const up = () => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      if (!moved) return;
      const x = frame.offsetLeft + 1, y = frame.offsetTop + 1;
      let row = visibleRows[0], col = visibleCols[0];
      const body = table.tBodies[0];
      for (const [i, r] of visibleRows.entries()) if (body.rows[i].offsetTop <= y) row = r;
      const head = table.tHead!.rows[0];
      for (const [i, c] of visibleCols.entries()) if (head.cells[i + 1].offsetLeft <= x) col = c;
      void send(withSheet({ command: 'update_chart', id: chart.id, anchor: ref(row, col) }));
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
  }

  // MARK: Sheet tabs

  const showSheet = (i: number) => {
    const target = (i + snap.sheets.length) % snap.sheets.length;
    if ((editing || formulaEdited) && (activeDraft()?.text ?? '').startsWith('=')) {
      return switchSheetInFormula(target);
    }
    return afterEdit(async () => {
      apply(await load(target), false);
    });
  };
  let dragTab: number | null = null;
  function renderTabs() {
    tabs.replaceChildren(...snap.sheets.map((sheet, i) => {
      const b = el('button', { type: 'button', role: 'tab', className: 'sheet-tab', dir: 'auto', draggable: editable,
        aria: { selected: String(i === sheetIndex) } }, i === sheetIndex && snap.sheet.protected ? icon('lock', 'icon small') : null,
      sheet.name);
      b.tabIndex = i === sheetIndex ? 0 : -1;
      b.addEventListener('mousedown', (e) => {
        if (e.button === 0 && (editing || formulaEdited) && (activeDraft()?.text ?? '').startsWith('=')) e.preventDefault();
      });
      b.addEventListener('click', () => i !== sheetIndex && showSheet(i));
      if (editable) {
        b.addEventListener('dblclick', () => renameSheet(i));
        b.addEventListener('contextmenu', (e) => {
          e.preventDefault();
          if (i !== sheetIndex) void showSheet(i);
          showMenu(sheetItems(i), b, 0, { focus: 'first' });
        });
        b.addEventListener('dragstart', (e) => { dragTab = i; e.dataTransfer?.setData('text/plain', sheet.name); });
        b.addEventListener('dragover', (e) => { if (dragTab !== null) e.preventDefault(); });
        b.addEventListener('drop', (e) => {
          e.preventDefault();
          if (dragTab !== null && dragTab !== i) void moveSheet(dragTab, i);
          dragTab = null;
        });
      }
      return b;
    }));
  }
  const sheetCommand = (command: Record<string, unknown>, show?: (result: unknown) => number) => afterEdit(async () => {
    let result: unknown;
    try {
      result = await session.apply(command);
    } catch (error) {
      notify(message(error), 'warn');
      return;
    }
    apply(await load(show ? show(result) : sheetIndex), !show);
  });
  const uniqueName = (base: string) => {
    const names = new Set(snap.sheets.map((s) => s.name.toLowerCase()));
    for (let n = snap.sheets.length + 1; ; n++) if (!names.has(`${base} ${n}`.toLowerCase())) return `${base} ${n}`;
  };
  const addSheet = () => sheetCommand({ command: 'add_sheet', name: uniqueName(t('xls.sheetBase')) }, (r) => (r as { sheet: number }).sheet);
  const duplicateSheet = (i: number) => sheetCommand({ command: 'duplicate_sheet', sheet: i, name: `${snap.sheets[i].name} (2)` },
    (r) => (r as { sheet: number }).sheet);
  const moveSheet = (from: number, to: number) => sheetCommand({ command: 'reorder_sheet', sheet: from, index: to }, () => to);
  const deleteSheet = async (i: number) => {
    if (snap.sheets.length < 2) return;
    if (!(await ask(t('xls.deleteSheetAsk', { name: snap.sheets[i].name }), t('xls.deleteSheet')))) return;
    await sheetCommand({ command: 'delete_sheet', sheet: i }, () => Math.max(0, i - 1));
  };
  function renameSheet(i: number) {
    const b = tabs.children[i] as HTMLElement | undefined;
    if (!b) return;
    const input = el('input', { className: 'sheet-tab-input', value: snap.sheets[i].name, aria: { label: t('xls.renameSheet') }, maxLength: 31 });
    b.replaceWith(input);
    input.focus();
    input.select();
    let done = false;
    const finish = (commit: boolean) => {
      if (done) return;
      done = true;
      const name = input.value.trim();
      if (commit && name && name !== snap.sheets[i].name) void sheetCommand({ command: 'rename_sheet', sheet: i, name }, () => i);
      else renderTabs();
    };
    input.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') finish(true);
      else if (e.key === 'Escape') finish(false);
      e.stopPropagation();
    });
    input.addEventListener('blur', () => finish(true));
  }
  const sheetItems = (i = sheetIndex): MenuItem[] => [
    { label: t('xls.newSheet'), icon: 'plus', run: addSheet },
    { label: t('xls.duplicateSheet'), icon: 'copy', run: () => duplicateSheet(i) },
    { label: t('xls.renameSheet'), icon: 'rename', run: () => renameSheet(i) },
    { label: t('xls.moveLeft'), icon: 'prev', disabled: i === 0, run: () => moveSheet(i, i - 1) },
    { label: t('xls.moveRight'), icon: 'next', disabled: i === snap.sheets.length - 1, run: () => moveSheet(i, i + 1) },
    SEP,
    { label: t('xls.deleteSheet'), disabled: snap.sheets.length < 2, run: () => deleteSheet(i) },
  ];

  // MARK: Commands

  // One request per action, sent with the shown sheet; the grid is redrawn from the new snapshot. An opened Office
  // file that cannot take an edit while its parts are patched asks once to be rebuilt from the workbook model.
  const send = (request: unknown | (() => unknown), after?: () => void) => session.run(async () => {
    const body = typeof request === 'function' ? request() : request;
    if (!body) return false;
    try {
      await session.apply(body);
    } catch (error) {
      const text = message(error);
      if (!(snap.external && NEEDS_DETACH.test(text))) {
        notify(text, 'warn');
        return false;
      }
      if (!(await ask(t('xls.detachAsk'), t('xls.detachOk')))) return false;
      try {
        await session.apply({ command: 'detach_original' });
        await session.apply(body);
      } catch (again) {
        notify(message(again), 'warn');
        apply(await load(sheetIndex), true);
        return false;
      }
    }
    after?.();
    apply(await load(sheetIndex), true);
    return true;
  });
  const withSheet = (command: Record<string, unknown>) => ({ ...command, sheet: sheetIndex });
  const historyStep = (redo: boolean) => afterEdit(async () => {
    const status = redo ? await session.redo() : await session.undo();
    if (status.changed) {
      const next = await load(Math.min(sheetIndex, Math.max(0, snap.sheets.length - 1)));
      apply(next, next.sheet.index === sheetIndex);
    }
  });
  const undo = () => historyStep(false);
  const redo = () => historyStep(true);
  const history = historyControls(session, undo, redo);

  // MARK: Cell editing

  // Typing replaces the cell, F2 or a double click edits its input, the formula bar edits it too.
  let editing: { input: HTMLInputElement; mirrorText: HTMLElement; td: HTMLTableCellElement; r: number; c: number; typed: boolean; original: string } | null = null;
  let formulaEdited = false;
  let formulaOrigin: { sheet: number; r: number; c: number; original: string } | null = null;
  let switchingFormulaSheet = false;
  let pendingCommit: Promise<boolean> | null = null;
  let pointAnchor: { r: number; c: number } | null = null;
  let pointAxisAnchor: { kind: 'rows' | 'cols'; index: number } | null = null;
  let lastAxisAnchor: { kind: 'rows' | 'cols'; index: number } | null = null;
  let arrowAnchor: { r: number; c: number } | null = null;
  let arrowCursor: { r: number; c: number } | null = null;
  let pointKeyboard = false;
  /** Where the last inserted reference sits in the edited text, so dragging replaces it. */
  let pointed: { start: number; end: number } | null = null;

  const caretIn = (node: HTMLElement) => {
    const s = document.getSelection();
    if (!s || !s.anchorNode || !node.contains(s.anchorNode)) return (node.textContent ?? '').length;
    const range = document.createRange();
    range.selectNodeContents(node);
    range.setEnd(s.anchorNode, s.anchorOffset);
    return range.toString().length;
  };
  const setValueBoxCaret = (offset: number) => {
    valueBox.focus({ preventScroll: true });
    const s = document.getSelection();
    if (!s) return;
    let node = valueBox.firstChild;
    if (!node) {
      node = document.createTextNode('');
      valueBox.append(node);
    }
    const clamped = Math.max(0, Math.min(offset, node.textContent?.length ?? 0));
    const range = document.createRange();
    range.setStart(node, clamped);
    range.collapse(true);
    s.removeAllRanges();
    s.addRange(range);
  };
  const activeDraft = (): { text: string; caret: number; inFormulaBar: boolean } | null => {
    if (editing) {
      return { text: editing.input.value, caret: editing.input.selectionStart ?? editing.input.value.length, inFormulaBar: false };
    }
    if (formulaEdited || document.activeElement === valueBox) {
      const text = valueBox.textContent ?? '';
      return { text, caret: document.activeElement === valueBox ? caretIn(valueBox) : text.length, inFormulaBar: true };
    }
    return null;
  };
  const crossSheetPrefix = () => (formulaOrigin && formulaOrigin.sheet !== sheetIndex ? sheetPrefix(snap.sheet.name) : '');
  const pointing = () => {
    if (!editable) return false;
    const draft = activeDraft();
    return !!draft && canInsertReference(draft.text, draft.caret, pointed);
  };
  const singleCellSelected = () => {
    const { r0, r1, c0, c1 } = bounds();
    if (r0 === r1 && c0 === c1) return true;
    const m = merges.get(key(r0, c0));
    return !!m && m.r1 === r1 && m.c1 === c1;
  };
  const supportsCustomHighlights = () => typeof CSS !== 'undefined' && 'highlights' in CSS && typeof Highlight !== 'undefined';
  function clearValueBoxHighlights() {
    if (!supportsCustomHighlights()) return;
    for (let i = 0; i < REF_COLOURS.length; i++) CSS.highlights.delete(`xls-ref-${i}`);
  }
  function renderFormulaTokens(host: HTMLElement, text: string, refs: HighlightRef[]) {
    if (!refs.length) {
      host.textContent = text;
      return;
    }
    const nodes: (Node | string)[] = [];
    let pos = 0;
    for (const r of refs) {
      if (r.start > pos) nodes.push(text.slice(pos, r.start));
      const span = el('span', { className: 'formula-ref', textContent: text.slice(r.start, r.end),
        dataset: { refColor: String(r.colorIndex) } });
      span.style.setProperty('--ref-color', `var(--xls-ref-${r.colorIndex}, ${r.color})`);
      nodes.push(span);
      pos = r.end;
    }
    if (pos < text.length) nodes.push(text.slice(pos));
    host.replaceChildren(...nodes);
  }
  function syncCellMirror(refs?: HighlightRef[]) {
    if (!editing) return;
    const text = editing.input.value;
    if (!text.startsWith('=')) {
      editing.td.classList.remove('formula-editing');
      editing.mirrorText.replaceChildren();
      return;
    }
    editing.td.classList.add('formula-editing');
    const resolved = refs ?? findFormulaReferences(text);
    renderFormulaTokens(editing.mirrorText, text, resolved);
    editing.mirrorText.style.transform = editing.input.scrollLeft ? `translateX(${-editing.input.scrollLeft}px)` : '';
  }
  function syncValueBoxHighlights(text: string, refs: HighlightRef[]) {
    clearValueBoxHighlights();
    if (supportsCustomHighlights()) {
      // Ensure valueBox holds a single plain Text node so Range offsets match `text` without touching caret/IME.
      if (valueBox.childNodes.length > 1 || (valueBox.firstChild && valueBox.firstChild.nodeType !== Node.TEXT_NODE)) {
        const focused = document.activeElement === valueBox;
        const caret = focused ? caretIn(valueBox) : -1;
        valueBox.textContent = text;
        if (focused && caret >= 0) setValueBoxCaret(caret);
      }
      const node = valueBox.firstChild;
      if (!node || node.nodeType !== Node.TEXT_NODE || !refs.length) return;
      const len = node.textContent?.length ?? 0;
      const buckets = new Map<number, Range[]>();
      for (const r of refs) {
        if (r.start < 0 || r.end > len || r.start >= r.end) continue;
        const range = document.createRange();
        range.setStart(node, r.start);
        range.setEnd(node, r.end);
        const list = buckets.get(r.colorIndex) ?? [];
        list.push(range);
        buckets.set(r.colorIndex, list);
      }
      for (const [colorIndex, ranges] of buckets) {
        CSS.highlights.set(`xls-ref-${colorIndex}`, new Highlight(...ranges));
      }
      return;
    }
    if (document.activeElement !== valueBox) {
      renderFormulaTokens(valueBox, text, refs);
    }
  }
  function drawReferences() {
    refLayer.replaceChildren();
    const draft = activeDraft();
    const selectedText = !draft && !selectedChart ? inputOf(focus.r, focus.c) : '';
    const formulaText = draft ? draft.text : selectedText;
    const isFormula = formulaText.startsWith('=');
    fxButton.classList.toggle('active', isFormula);
    const allRefs = isFormula ? findFormulaReferences(formulaText) : [];
    syncValueBoxHighlights(valueBox.textContent ?? '', isFormula ? allRefs : []);
    if (editing) syncCellMirror(isFormula ? allRefs : []);
    const showGrid = isFormula && (!!draft || singleCellSelected());
    if (!showGrid || !table) return;
    const originSheet = draft ? (formulaOrigin?.sheet ?? sheetIndex) : sheetIndex;
    const refs = allRefs.filter((r) =>
      r.sheet ? r.sheet.toLowerCase() === snap.sheet.name.toLowerCase() : originSheet === sheetIndex);
    for (const r of refs) {
      let x0 = 0, y0 = 0, x1 = 0, y1 = 0;
      if (r.kind === 'cells') {
        const rows = visibleRows.filter((row) => row >= r.r0 && row <= r.r1);
        const colsIn = visibleCols.filter((col) => col >= r.c0 && col <= r.c1);
        if (!rows.length || !colsIn.length) continue;
        const a = box(rows[0], colsIn[0]), b = box(rows.at(-1)!, colsIn.at(-1)!);
        x0 = a.x; y0 = a.y; x1 = b.x + b.w; y1 = b.y + b.h;
      } else if (r.kind === 'rows') {
        const rows = visibleRows.filter((row) => row >= r.r0 && row <= r.r1);
        if (!rows.length || !visibleCols.length) continue;
        const a = box(rows[0], visibleCols[0]), b = box(rows.at(-1)!, visibleCols.at(-1)!);
        x0 = a.x; y0 = a.y; x1 = b.x + b.w; y1 = b.y + b.h;
      } else {
        const colsIn = visibleCols.filter((col) => col >= r.c0 && col <= r.c1);
        if (!colsIn.length || !visibleRows.length) continue;
        const a = box(visibleRows[0], colsIn[0]), b = box(visibleRows.at(-1)!, colsIn.at(-1)!);
        x0 = a.x; y0 = a.y; x1 = b.x + b.w; y1 = b.y + b.h;
      }
      if (x1 <= x0 || y1 <= y0) continue;
      const overlay = el('div', { className: `ref-box${draft ? ' active' : ' selected-formula'}`,
        dataset: { refColor: String(r.colorIndex) } });
      overlay.style.setProperty('--ref-color', `var(--xls-ref-${r.colorIndex}, ${r.color})`);
      Object.assign(overlay.style, { left: `${x0}px`, top: `${y0}px`, width: `${x1 - x0}px`, height: `${y1 - y0}px` });
      refLayer.append(overlay);
    }
  }
  function insertReference(text: string, replace = false) {
    const draft = activeDraft();
    if (!draft) return;
    if (!formulaOrigin) formulaOrigin = { sheet: sheetIndex, r: editing?.r ?? focus.r, c: editing?.c ?? focus.c, original: editing?.original ?? inputOf(focus.r, focus.c) };
    const at = draft.caret;
    const start = replace && pointed ? pointed.start : (pointed && pointed.end === at ? pointed.start : at);
    const end = replace && pointed ? pointed.end : (pointed && pointed.end === at ? pointed.end : at);
    const next = draft.text.slice(0, start) + text + draft.text.slice(end);
    pointed = { start, end: start + text.length };
    pointKeyboard = true;
    if (editing) {
      editing.input.value = next;
      editing.input.setSelectionRange(pointed.end, pointed.end);
      editing.input.focus();
      valueBox.textContent = next;
    } else {
      formulaEdited = true;
      valueBox.textContent = next;
      setValueBoxCaret(pointed.end);
    }
    showHint(next, pointed.end);
    drawReferences();
  }
  async function switchSheetInFormula(targetSheet: number) {
    const draft = activeDraft();
    if (!draft) return;
    if (!formulaOrigin) {
      formulaOrigin = { sheet: sheetIndex, r: editing?.r ?? focus.r, c: editing?.c ?? focus.c, original: editing?.original ?? inputOf(focus.r, focus.c) };
    }
    const savedPointed = pointed;
    const savedPointKeyboard = pointKeyboard;
    switchingFormulaSheet = true;
    try {
      if (editing) {
        const done = editing;
        editing = null;
        done.td.classList.remove('editing', 'formula-editing');
        fillCell(done.td, done.r, done.c);
      }
      formulaEdited = true;
      valueBox.textContent = draft.text;
      arrowAnchor = null;
      arrowCursor = null;
      pointAxisAnchor = null;
      apply(await load(targetSheet), false);
      pointed = savedPointed;
      pointKeyboard = savedPointKeyboard;
      nameBox.textContent = ref(formulaOrigin.r, formulaOrigin.c);
      setValueBoxCaret(draft.caret);
      showHint(draft.text, draft.caret);
      drawReferences();
    } finally {
      switchingFormulaSheet = false;
    }
  }
  function showHint(text: string, caret: number) {
    const call = callAt(text, caret);
    if (!call) {
      hint.hidden = true;
      return;
    }
    const args = call.fn.args.split(', ');
    const repeating = args.at(-1) === '…';
    const index = repeating && call.arg >= args.length - 1 ? args.length - 2 : call.arg;
    hint.replaceChildren(el('b', { textContent: call.fn.name }), '(',
      ...args.flatMap((a, i) => [i ? ', ' : '', i === index ? el('strong', { className: 'current-arg', textContent: a }) : a]), ')',
      el('span', { className: 'hint-summary', textContent: ` — ${fnText(call.fn.summary)}`, dir: 'auto' }));
    hint.hidden = false;
  }
  const beginEdit = (text: string, typed: boolean) => {
    if (!editable) return;
    if (editing || formulaEdited) commitEdit();
    selectedChart = null;
    const td = cell(focus.r, focus.c)!;
    anchor = { ...focus };
    select(focus);
    const original = inputOf(focus.r, focus.c);
    const mirrorText = el('span', { className: 'cell-editor-mirror-text' });
    const mirror = el('span', { className: 'cell-editor-mirror', aria: { hidden: 'true' } }, mirrorText);
    const input = el('input', { className: 'cell-editor', value: text, spellcheck: false, aria: { label: t('sheet.cell', { cell: ref(focus.r, focus.c) }) } });
    editing = { input, mirrorText, td, r: focus.r, c: focus.c, typed, original };
    formulaOrigin = { sheet: sheetIndex, r: focus.r, c: focus.c, original };
    pointed = null;
    pointAnchor = null;
    pointAxisAnchor = null;
    arrowAnchor = null;
    arrowCursor = null;
    pointKeyboard = typed && canInsertReference(text, text.length, null);
    td.classList.add('editing');
    td.replaceChildren(mirror, input);
    placeFillHandle();
    input.focus();
    input.setSelectionRange(input.value.length, input.value.length);
    valueBox.textContent = text;
    showHint(text, text.length);
    drawReferences();
    const syncScroll = () => {
      if (editing?.input === input) mirrorText.style.transform = input.scrollLeft ? `translateX(${-input.scrollLeft}px)` : '';
    };
    input.addEventListener('scroll', syncScroll);
    input.addEventListener('select', syncScroll);
    input.addEventListener('pointerdown', () => { pointKeyboard = false; });
    input.addEventListener('input', () => {
      valueBox.textContent = input.value;
      pointed = null;
      arrowAnchor = null;
      arrowCursor = null;
      const caret = input.selectionStart ?? input.value.length;
      pointKeyboard = canInsertReference(input.value, caret, null);
      showHint(input.value, caret);
      drawReferences();
    });
    input.addEventListener('keyup', () => {
      syncScroll();
      showHint(input.value, input.selectionStart ?? input.value.length);
    });
    input.addEventListener('keydown', editorKey);
    input.addEventListener('blur', () => {
      // A click on a cell, header or sheet tab while pointing keeps the editor open.
      setTimeout(() => {
        if (editing?.input === input && document.activeElement !== input && !pointAnchor && !pointAxisAnchor && !switchingFormulaSheet) commitEdit();
      }, 0);
    });
  };
  const clearPointState = () => {
    pointed = null;
    pointAnchor = null;
    pointAxisAnchor = null;
    lastAxisAnchor = null;
    arrowAnchor = null;
    arrowCursor = null;
    pointKeyboard = false;
  };
  const finishEdit = () => {
    if (!editing) return null;
    const done = editing;
    editing = null;
    clearPointState();
    hint.hidden = true;
    done.td.classList.remove('editing', 'formula-editing');
    fillCell(done.td, done.r, done.c);
    placeFillHandle();
    return done;
  };
  const commitEdit = (advanceMove?: [number, number]) => {
    const done = finishEdit();
    if (!done && !formulaEdited) {
      formulaOrigin = null;
      drawReferences();
      return;
    }
    const origin = formulaOrigin ?? { sheet: sheetIndex, r: done?.r ?? focus.r, c: done?.c ?? focus.c, original: done ? done.original : inputOf(focus.r, focus.c) };
    formulaEdited = false;
    formulaOrigin = null;
    clearPointState();
    hint.hidden = true;
    drawReferences();
    const { r, c } = origin;
    const targetSheet = origin.sheet;
    const text = done ? done.input.value : valueBox.textContent ?? '';
    const switched = targetSheet !== sheetIndex;
    if (text === origin.original) {
      if (switched) {
        void session.run(async () => {
          apply(await load(targetSheet), false);
          select({ r, c });
          if (advanceMove) move(advanceMove[0], advanceMove[1]);
        });
      } else if (advanceMove) {
        move(advanceMove[0], advanceMove[1]);
      }
      return;
    }
    const target = !switched ? cell(r, c) : undefined;
    if (target) target.textContent = text;
    const write = session.run(async () => {
      const body = { command: 'set_cells', sheet: targetSheet, range: ref(r, c), values: [[text]] };
      try {
        await session.apply(body);
      } catch (error) {
        const msg = message(error);
        if (!(snap.external && NEEDS_DETACH.test(msg))) {
          notify(msg, 'warn');
          return false;
        }
        if (!(await ask(t('xls.detachAsk'), t('xls.detachOk')))) return false;
        try {
          await session.apply({ command: 'detach_original' });
          await session.apply(body);
        } catch (again) {
          notify(message(again), 'warn');
          apply(await load(targetSheet), !switched);
          return false;
        }
      }
      apply(await load(targetSheet), !switched);
      if (switched) select({ r, c });
      if (switched && advanceMove) move(advanceMove[0], advanceMove[1]);
      return true;
    });
    pendingCommit = write;
    if (!switched && advanceMove) move(advanceMove[0], advanceMove[1]);
    const settled = (accepted: boolean) => {
      if (pendingCommit === write) pendingCommit = null;
      if (accepted || !target || cell(r, c) !== target) return;
      if (editing?.td !== target && target.textContent === text) target.textContent = shown.get(key(r, c)) ?? '';
      if (focus.r === r && focus.c === c && !formulaEdited && !editing) {
        valueBox.textContent = inputOf(r, c);
        drawReferences();
      }
      ctx.changed();
    };
    write.then(settled, (error) => { settled(false); notify(message(error), 'warn'); });
  };
  // A click may already have committed on blur. A shortcut can arrive while the input is still focused.
  const afterEdit = <T>(action: () => Promise<T>) => {
    const returnFocus = (!!editing && document.activeElement === editing.input) || (formulaEdited && document.activeElement === valueBox);
    commitEdit();
    if (returnFocus) scroll.focus({ preventScroll: true });
    const write = pendingCommit;
    return session.run(async () => {
      if (!write || await write) return action();
    });
  };
  const cancelEdit = () => {
    const origin = formulaOrigin;
    formulaEdited = false;
    formulaOrigin = null;
    clearPointState();
    finishEdit();
    hint.hidden = true;
    drawReferences();
    if (origin && origin.sheet !== sheetIndex) {
      void session.run(async () => {
        apply(await load(origin.sheet), false);
        select({ r: origin.r, c: origin.c });
        valueBox.textContent = inputOf(origin.r, origin.c);
        drawReferences();
        scroll.focus({ preventScroll: true });
      });
      return;
    }
    valueBox.textContent = inputOf(focus.r, focus.c);
    drawReferences();
    scroll.focus({ preventScroll: true });
  };
  const move = (dr: number, dc: number, extend = false) => {
    let { r, c } = focus;
    // Skip hidden rows and columns, and step over merged ranges.
    const m = merges.get(key(r, c));
    if (m && !extend) {
      if (dr > 0) r = m.r1;
      if (dc > 0) c = m.c1;
    }
    do { r += dr; } while (dr && hiddenRows.has(r) && r > 0 && r < size.rows - 1);
    do { c += dc; } while (dc && hiddenCols.has(c) && c > 0 && c < size.cols - 1);
    select({ r, c }, extend);
    reveal();
  };
  const stepArrowPoint = (dr: number, dc: number, extend: boolean): boolean => {
    if (!pointKeyboard || !pointing()) return false;
    const base = (!formulaOrigin || formulaOrigin.sheet === sheetIndex)
      ? { r: formulaOrigin?.r ?? focus.r, c: formulaOrigin?.c ?? focus.c }
      : { ...focus };
    const cur = arrowCursor ?? base;
    let r = cur.r, c = cur.c;
    do { r += dr; } while (dr && hiddenRows.has(r) && r > 0 && r < size.rows - 1);
    do { c += dc; } while (dc && hiddenCols.has(c) && c > 0 && c < size.cols - 1);
    const next = clampFocus({ r: Math.max(0, Math.min(size.rows - 1, r)), c: Math.max(0, Math.min(size.cols - 1, c)) });
    const anc = extend ? (arrowAnchor ?? cur) : next;
    arrowAnchor = anc;
    arrowCursor = next;
    cell(next.r, next.c)?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    const body = anc.r === next.r && anc.c === next.c ? ref(next.r, next.c)
      : `${ref(Math.min(anc.r, next.r), Math.min(anc.c, next.c))}:${ref(Math.max(anc.r, next.r), Math.max(anc.c, next.c))}`;
    insertReference(crossSheetPrefix() + body, true);
    return true;
  };
  function editorKey(e: KeyboardEvent) {
    const arrows: Record<string, [number, number]> = { ArrowDown: [1, 0], ArrowUp: [-1, 0], ArrowRight: [0, 1], ArrowLeft: [0, -1] };
    if (e.key === 'F2') {
      pointKeyboard = !pointKeyboard;
      e.preventDefault();
      e.stopPropagation();
      return;
    }
    if (arrows[e.key] && stepArrowPoint(arrows[e.key][0], arrows[e.key][1], e.shiftKey)) {
      e.preventDefault();
      e.stopPropagation();
      return;
    }
    if (e.key === 'Enter' || e.key === 'Tab' || (editing?.typed && arrows[e.key] && !pointing())) {
      const [dr, dc] = e.key === 'Enter' ? [e.shiftKey ? -1 : 1, 0] : e.key === 'Tab' ? [0, e.shiftKey ? -1 : 1] : arrows[e.key];
      commitEdit([dr, dc]);
      scroll.focus({ preventScroll: true });
    } else if (e.key === 'Escape') {
      cancelEdit();
    } else return;
    e.preventDefault();
    e.stopPropagation();
  }
  valueBox.addEventListener('pointerdown', () => { pointKeyboard = false; });
  valueBox.addEventListener('keydown', (e) => {
    const arrows: Record<string, [number, number]> = { ArrowDown: [1, 0], ArrowUp: [-1, 0], ArrowRight: [0, 1], ArrowLeft: [0, -1] };
    if (e.key === 'F2') {
      pointKeyboard = !pointKeyboard;
      e.preventDefault();
      return;
    }
    if (arrows[e.key] && stepArrowPoint(arrows[e.key][0], arrows[e.key][1], e.shiftKey)) {
      e.preventDefault();
      return;
    }
    if (e.key === 'Enter') {
      commitEdit([e.shiftKey ? -1 : 1, 0]);
      scroll.focus({ preventScroll: true });
    } else if (e.key === 'Escape') {
      cancelEdit();
    } else return;
    e.preventDefault();
  });
  valueBox.addEventListener('keyup', () => showHint(valueBox.textContent ?? '', caretIn(valueBox)));
  valueBox.addEventListener('input', () => {
    if (!formulaOrigin) formulaOrigin = { sheet: sheetIndex, r: focus.r, c: focus.c, original: inputOf(focus.r, focus.c) };
    formulaEdited = true;
    pointed = null;
    arrowAnchor = null;
    arrowCursor = null;
    const text = valueBox.textContent ?? '';
    const caret = caretIn(valueBox);
    pointKeyboard = canInsertReference(text, caret, null);
    showHint(text, caret);
    drawReferences();
  });
  valueBox.addEventListener('focus', () => {
    if (!supportsCustomHighlights() && valueBox.childNodes.length > 1) {
      const caret = caretIn(valueBox);
      valueBox.textContent = valueBox.textContent ?? '';
      setValueBoxCaret(caret);
    }
    if (editing) {
      const draft = editing.input.value;
      formulaOrigin = formulaOrigin ?? { sheet: sheetIndex, r: editing.r, c: editing.c, original: editing.original };
      finishEdit();
      valueBox.textContent = draft;
      formulaEdited = draft !== formulaOrigin.original;
      drawReferences();
    } else if (!formulaOrigin) {
      formulaOrigin = { sheet: sheetIndex, r: focus.r, c: focus.c, original: inputOf(focus.r, focus.c) };
      drawReferences();
    }
  });
  valueBox.addEventListener('blur', () => {
    const origin = formulaOrigin;
    setTimeout(() => {
      // Escape can start a new edit before the old field's blur runs.
      if (origin !== formulaOrigin || editing) return;
      if (document.activeElement !== valueBox && !pointAnchor && !pointAxisAnchor && !switchingFormulaSheet) {
        commitEdit();
        hint.hidden = true;
      }
    }, 0);
  });

  // MARK: Formatting commands

  function visibleAxis(start: number, count: number, hidden: Set<number>, limit: number) {
    const values: number[] = [];
    for (let i = start; i < limit && values.length < count; i++) if (!hidden.has(i)) values.push(i);
    return values;
  }
  function contiguous(axis: number[]) {
    const runs: { start: number; end: number; offset: number }[] = [];
    for (const [i, n] of axis.entries()) {
      const last = runs.at(-1);
      if (last && n === last.end + 1) last.end = n;
      else runs.push({ start: n, end: n, offset: i });
    }
    return runs;
  }
  const selectionCommand = (name: string, extra: Record<string, unknown> = {}) => {
    const { r0,r1,c0,c1 } = bounds();
    const rr = contiguous(visibleRows.filter(r => r >= r0 && r <= r1)), cc = contiguous(visibleCols.filter(c => c >= c0 && c <= c1));
    return rr.flatMap(r => cc.map(c => withSheet({ command: name, range: ref(r.start,c.start) + ':' + ref(r.end,c.end), ...extra })));
  };
  const clear = () => send(selectionCommand('clear'));
  const toggleStyle = (mark: 'bold' | 'italic' | 'underline') => send(selectionCommand('set_text_style', { [mark]: !activeStyle()?.[mark] }));
  const toggleBold = () => toggleStyle('bold');
  const toggleItalic = () => toggleStyle('italic');
  const toggleUnderline = () => toggleStyle('underline');
  const cellFormat = (patch: Record<string, unknown>) => send(selectionCommand('set_cell_format', patch));
  const numberFormat = (format: string) => send(selectionCommand('set_number_format', { format }));
  const decimals = (delta: number) => send(selectionCommand('adjust_decimals', { delta }));
  const borders = (mode: string) => send(selectionCommand('set_borders', { borders: mode }));
  const isMerged = () => merges.has(key(bounds().r0, bounds().c0));
  const toggleMerge = () => send(withSheet({ command: isMerged() ? 'unmerge_cells' : 'merge_cells', range: rangeRef() }));
  const rowsCommand = (name: 'insert_rows' | 'delete_rows', below = false) => {
    const { r0, r1 } = bounds();
    const selected = visibleRows.filter(r => r >= r0 && r <= r1);
    if (name === 'delete_rows') return send(contiguous(selected).reverse().map(r => withSheet({ command: name, row: r.start + 1, count: r.end - r.start + 1 })));
    return send(withSheet({ command: name, row: (below ? r1 + 1 : r0) + 1, count: selected.length }));
  };
  const columnsCommand = (name: 'insert_columns' | 'delete_columns', right = false) => {
    const { c0, c1 } = bounds();
    const selected = visibleCols.filter(c => c >= c0 && c <= c1);
    if (name === 'delete_columns') return send(contiguous(selected).reverse().map(c => withSheet({ command: name, column: columnName(c.start), count: c.end - c.start + 1 })));
    return send(withSheet({ command: name, column: columnName(right ? c1 + 1 : c0), count: selected.length }));
  };
  const hideRows = (hidden: boolean) => {
    const { r0, r1 } = bounds();
    // Unhiding acts on the rows around the selection too, as when both neighbours of hidden rows are selected.
    const from = hidden ? r0 : Math.max(0, r0 - 1);
    return send(withSheet({ command: 'hide_rows', row: from + 1, count: (hidden ? r1 : Math.min(size.rows - 1, r1 + 1)) - from + 1, hidden }));
  };
  const hideColumns = (hidden: boolean) => {
    const { c0, c1 } = bounds();
    const from = hidden ? c0 : Math.max(0, c0 - 1);
    return send(withSheet({ command: 'hide_columns', column: columnName(from), count: (hidden ? c1 : Math.min(size.cols - 1, c1 + 1)) - from + 1, hidden }));
  };
  const freeze = (rows: number, columns: number) => send(withSheet({ command: 'set_freeze', rows, columns }));
  /** Sorts the selection by the active column; a single cell sorts the whole table around it, keeping a text header. */
  const sort = (descending: boolean) => send(() => {
    let { r0, r1, c0, c1 } = bounds();
    let header = false;
    if (r0 === r1 && c0 === c1) {
      const cells = [...shown.keys()].map((k) => k.split(',').map(Number));
      if (!cells.length) return null;
      r0 = 0;
      c0 = 0;
      r1 = Math.max(...cells.map(([r]) => r));
      c1 = Math.max(...cells.map(([, c]) => c));
      const first = Array.from({ length: c1 + 1 }, (_, c) => shown.get(key(0, c)) ?? '');
      header = first.every((text) => text && !NUMERIC.test(text.trim()))
        && Array.from({ length: r1 }, (_, r) => shown.get(key(r + 1, focus.c)) ?? '').some((text) => NUMERIC.test(text.trim()));
      if (!header) header = first.every((text) => text && !NUMERIC.test(text.trim())) && r1 > 0 && focus.r > 0;
    }
    if ([...hiddenRows].some(r => r >= r0 && r <= r1) || [...hiddenCols].some(c => c >= c0 && c <= c1)) {
      notify('Sorting a selection that spans hidden rows or columns is not supported', 'warn');
      return null;
    }
    return withSheet({ command: 'sort_range', range: `${ref(r0, c0)}:${ref(r1, c1)}`, by_column: columnName(focus.c), descending, has_header: header });
  });
  /** The table around the selection (the used block from row 1), for filters and charts of a single cell. */
  const tableRange = () => {
    const b = bounds();
    if (b.r1 > b.r0 || b.c1 > b.c0) return b;
    const cells = [...shown.keys()].map((k) => k.split(',').map(Number));
    if (!cells.length) return b;
    return { r0: 0, c0: 0, r1: Math.max(...cells.map(([r]) => r)), c1: Math.max(...cells.map(([, c]) => c)) };
  };
  const rangeText = (b: { r0: number; r1: number; c0: number; c1: number }) => `${ref(b.r0, b.c0)}:${ref(b.r1, b.c1)}`;

  // MARK: Clipboard

  // Displayed values as tab-separated text; pasted text fills from the active cell.
  const selectionText = () => {
    const { r0, r1, c0, c1 } = bounds();
    const selectedCols = visibleCols.filter(c => c >= c0 && c <= c1);
    return visibleRows.filter(r => r >= r0 && r <= r1).map(r =>
      selectedCols.map(c => shown.get(key(r, c)) ?? '').join('\t')).join('\n');
  };
  const pasteText = (text: string) => {
    const values = text.replace(/\r\n?/g, '\n').replace(/\n$/, '').split('\n').map(line => line.split('\t'));
    const height = values.length, width = values.reduce((max,row) => Math.max(max,row.length), 0);
    const rr = visibleAxis(Math.min(anchor.r,focus.r), height, hiddenRows, 1048576);
    const cc = visibleAxis(Math.min(anchor.c,focus.c), width, hiddenCols, 16384);
    if (rr.length !== height || cc.length !== width) { notify('Paste exceeds the worksheet bounds', 'warn'); return; }
    if (rr.at(-1)!-rr[0]+1 === height && cc.at(-1)!-cc[0]+1 === width)
      return send(withSheet({command:'set_cells', range:ref(rr[0],cc[0]), values}));
    const commands = values.flatMap((row,i) => contiguous(cc.slice(0,row.length)).map(c =>
      withSheet({command:'set_cells', range:ref(rr[i],c.start), values:[row.slice(c.offset,c.offset+c.end-c.start+1)]})));
    return send(commands);
  };
  scroll.addEventListener('copy', (e) => {
    if (editing) return;
    e.preventDefault();
    e.clipboardData?.setData('text/plain', selectionText());
  });
  scroll.addEventListener('cut', (e) => {
    if (editing || !editable) return;
    e.preventDefault();
    e.clipboardData?.setData('text/plain', selectionText());
    void clear();
  });
  scroll.addEventListener('paste', (e) => {
    if (editing || !editable) return;
    e.preventDefault();
    void pasteText(e.clipboardData?.getData('text/plain') ?? '');
  });
  const clipboard = async (command: 'cut' | 'copy' | 'paste') => {
    try {
      if (command === 'paste') return await pasteText(await navigator.clipboard.readText());
      await navigator.clipboard.writeText(selectionText());
      if (command === 'cut') await clear();
    } catch {
      notify(t('edit.clipboardDenied', { shortcut: shortcut(command === 'cut' ? 'X' : command === 'copy' ? 'C' : 'V') }), 'warn');
    }
  };

  // MARK: Find and replace

  const findInput = el('input', { type: 'search', className: 'find-input', placeholder: t('xls.find'), aria: { label: t('xls.find') } });
  const replaceInput = el('input', { type: 'text', className: 'replace-input', placeholder: t('xls.replaceWith'), aria: { label: t('xls.replaceWith') } });
  const matchCase = checkbox(t('xls.matchCase'));
  const wholeCell = checkbox(t('xls.wholeCell'));
  const inFormulas = checkbox(t('xls.inFormulas'));
  const inWorkbook = checkbox(t('xls.inWorkbook'));
  const findStatus = el('span', { className: 'find-status', role: 'status' });
  const findBar = el('div', { className: 'find-bar', hidden: true, role: 'search' });
  const matches = (text: string) => {
    const needle = findInput.value;
    if (!needle) return false;
    const a = matchCase.input.checked ? text : text.toLowerCase();
    const b = matchCase.input.checked ? needle : needle.toLowerCase();
    return wholeCell.input.checked ? a === b : a.includes(b);
  };
  const findNext = (backwards = false) => {
    const order: [number, number][] = [];
    for (const k of new Set([...shown.keys(), ...inputs.keys()])) {
      const [r, c] = k.split(',').map(Number);
      const text = inFormulas.input.checked ? inputOf(r, c) : shown.get(k) ?? '';
      if (matches(text) && !hiddenRows.has(r) && !hiddenCols.has(c)) order.push([r, c]);
    }
    order.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
    if (!order.length) {
      findStatus.textContent = t('xls.notFound');
      return false;
    }
    const after = order.findIndex(([r, c]) => r > focus.r || (r === focus.r && c > focus.c));
    let before = -1;
    order.forEach(([r, c], i) => { if (r < focus.r || (r === focus.r && c < focus.c)) before = i; });
    const [r, c] = backwards ? order[before >= 0 ? before : order.length - 1] : order[after >= 0 ? after : 0];
    select({ r, c });
    reveal();
    findStatus.textContent = t('xls.matches', { count: number(order.length) });
    return true;
  };
  const replaceOne = () => {
    const current = inputOf(focus.r, focus.c);
    const shownText = inFormulas.input.checked ? current : shown.get(key(focus.r, focus.c)) ?? '';
    if (!matches(shownText) || (!inFormulas.input.checked && current.startsWith('='))) {
      findNext();
      return;
    }
    const needle = findInput.value;
    let next: string;
    if (wholeCell.input.checked) next = replaceInput.value;
    else {
      const flags = matchCase.input.checked ? 'g' : 'gi';
      next = current.replace(new RegExp(needle.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), flags), () => replaceInput.value);
    }
    void send(withSheet({ command: 'set_cells', range: ref(focus.r, focus.c), values: [[next]] }), () => setTimeout(() => findNext(), 0));
  };
  const replaceAll = () => session.run(async () => {
    if (!findInput.value) return;
    let result: { replaced: number };
    try {
      result = await session.apply<{ replaced: number }>(withSheet({ command: 'replace_all', find: findInput.value, replace: replaceInput.value,
        match_case: matchCase.input.checked, whole_cell: wholeCell.input.checked, formulas: inFormulas.input.checked,
        scope: inWorkbook.input.checked ? 'workbook' : 'sheet' }));
    } catch (error) {
      notify(message(error), 'warn');
      return;
    }
    findStatus.textContent = t('xls.replaced', { count: number(result.replaced) });
    apply(await load(sheetIndex), true);
  });
  const findButton = (label: string, action: () => unknown, iconName?: string) => {
    const b = el('button', { type: 'button', className: iconName ? 'tool' : 'text-button', title: label, aria: { label } }, iconName ? icon(iconName) : label);
    b.addEventListener('click', () => action());
    return b;
  };
  const closeFind = () => {
    findBar.hidden = true;
    scroll.focus({ preventScroll: true });
  };
  findBar.append(icon('search', 'icon small'), findInput, findButton(t('xls.findPrevious'), () => findNext(true), 'up'),
    findButton(t('xls.findNext'), () => findNext(), 'down'),
    ...(editable ? [replaceInput, findButton(t('xls.replace'), replaceOne), findButton(t('xls.replaceAll'), replaceAll)] : []),
    matchCase.node, wholeCell.node, inFormulas.node, ...(editable ? [inWorkbook.node] : []), findStatus,
    findButton(t('xls.close'), closeFind, 'close'));
  findInput.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') { e.preventDefault(); findNext(e.shiftKey); }
    if (e.key === 'Escape') { e.preventDefault(); closeFind(); }
  });
  replaceInput.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') { e.preventDefault(); replaceOne(); }
    if (e.key === 'Escape') { e.preventDefault(); closeFind(); }
  });
  const openFind = () => {
    findBar.hidden = false;
    findStatus.textContent = '';
    findInput.focus();
    findInput.select();
  };

  // MARK: Dialogs: function, filter, conditional format, number format, sizes

  async function insertFunction() {
    if (!editable) return;
    await loadFunctionStrings();
    const search = el('input', { type: 'search', placeholder: t('xls.searchFunctions'), aria: { label: t('xls.searchFunctions') } });
    const categories = [...new Set(FUNCTIONS.map((f) => f.category))];
    const category = options([['', t('xls.allCategories')], ...categories.map((c) => [c, fnText(c)] as [string, string])], '');
    const list = el('div', { className: 'fn-list', role: 'listbox', tabIndex: 0, aria: { label: t('xls.functions') } });
    const detail = el('div', { className: 'fn-detail' });
    const argFields = el('div', { className: 'fn-args' });
    const preview = el('output', { className: 'fn-preview', dir: 'ltr' });
    let chosen: FunctionInfo | null = null;
    let fields: HTMLInputElement[] = [];
    const formula = () => {
      if (!chosen) return '';
      const values = fields.map((f) => f.value.trim());
      while (values.length && !values.at(-1)) values.pop();
      return `=${chosen.name}(${values.join(',')})`;
    };
    let previewToken = 0;
    const updatePreview = async () => {
      const text = formula();
      const token = ++previewToken;
      preview.textContent = text;
      if (!text) return;
      // The result comes from a private copy of the workbook, so nothing changes until Insert.
      try {
        const draft = await call<number>('editFork', session.id);
        try {
          const raw = await call<string>('editApply', draft, JSON.stringify([withSheet({ command: 'set_cells', range: ref(focus.r, focus.c), values: [[text]] }),
            withSheet({ command: 'read_cells', range: ref(focus.r, focus.c) })]));
          const value = (JSON.parse(raw) as [unknown, { values: string[][] }])[1].values[0][0];
          if (token === previewToken) preview.textContent = `${text}  →  ${value}`;
        } finally {
          void call('editClose', draft);
        }
      } catch {
        // A formula that cannot be entered yet keeps its text only.
      }
    };
    const choose = (f: FunctionInfo) => {
      chosen = f;
      list.querySelectorAll('[aria-selected="true"]').forEach((n) => n.setAttribute('aria-selected', 'false'));
      list.querySelector(`[data-name="${CSS.escape(f.name)}"]`)?.setAttribute('aria-selected', 'true');
      detail.replaceChildren(el('div', { className: 'fn-signature', textContent: signature(f), dir: 'ltr' }),
        el('div', { className: 'fn-summary', textContent: fnText(f.summary) }));
      const names = f.args ? f.args.split(', ').filter((a) => a !== '…') : [];
      fields = names.map((name) => el('input', { type: 'text', spellcheck: false, dir: 'ltr', placeholder: name, aria: { label: name } }));
      argFields.replaceChildren(...fields.map((input, i) => field(names[i].replace(/^\[|\]$/g, ''), input)));
      fields.forEach((input) => input.addEventListener('input', () => void updatePreview()));
      void updatePreview();
    };
    const fill = () => {
      const q = search.value.trim().toLowerCase();
      const items = FUNCTIONS.filter((f) => (!category.value || f.category === category.value)
        && (!q || f.name.toLowerCase().includes(q) || fnText(f.summary).toLowerCase().includes(q) || f.summary.toLowerCase().includes(q)));
      list.replaceChildren(...items.slice(0, 400).map((f) => {
        const option = el('div', { className: 'fn-item', role: 'option', dataset: { name: f.name }, aria: { selected: String(f === chosen) } },
          el('b', { textContent: f.name, dir: 'ltr' }), el('span', { textContent: fnText(f.summary) }));
        option.addEventListener('click', () => choose(f));
        option.addEventListener('dblclick', () => (dialog.querySelector('button[type="submit"]') as HTMLButtonElement | null)?.click());
        return option;
      }));
      if (items.length && (!chosen || !items.includes(chosen))) choose(items[0]);
    };
    search.addEventListener('input', fill);
    category.addEventListener('change', fill);
    search.addEventListener('keydown', (e) => {
      if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
      e.preventDefault();
      const items = [...list.children] as HTMLElement[];
      const at = items.findIndex((n) => n.getAttribute('aria-selected') === 'true');
      const next = items[Math.max(0, Math.min(items.length - 1, at + (e.key === 'ArrowDown' ? 1 : -1)))];
      if (next) { choose(functionByName(next.dataset.name!)!); next.scrollIntoView({ block: 'nearest' }); }
    });
    const content = [el('div', { className: 'fn-filters' }, search, category), list, detail, argFields, preview];
    const dialogPromise = formDialog(t('xls.insertFunction'), content, t('xls.insert'), { wide: true });
    const dialog = document.querySelector('dialog.xls-dialog:last-of-type') as HTMLDialogElement;
    // Opened with a cell that already holds a function: start from it.
    const current = /^=([A-Za-z][A-Za-z0-9.]*)\(/.exec(inputOf(focus.r, focus.c))?.[1];
    fill();
    const start = current && functionByName(current);
    if (start) choose(start);
    search.focus();
    if (!(await dialogPromise) || !chosen) return;
    await send(withSheet({ command: 'set_cells', range: ref(focus.r, focus.c), values: [[formula()]] }));
  }

  async function filterDialog() {
    const sheetFilter = snap.sheet.filter;
    const b = sheetFilter ? parseRange(sheetFilter.range)! : tableRange();
    const headers: [string, string][] = Array.from({ length: b.c1 - b.c0 + 1 }, (_, i) => {
      const c = b.c0 + i;
      const head = shown.get(key(b.r0, c));
      return [columnName(c), head ? `${columnName(c)} — ${head}` : columnName(c)];
    });
    const column = options(headers, sheetFilter?.column ?? columnName(Math.min(Math.max(focus.c, b.c0), b.c1)));
    const contains = el('input', { type: 'text', value: sheetFilter?.contains ?? '', spellcheck: false });
    const rangeInput = el('input', { type: 'text', value: rangeText(b), dir: 'ltr', spellcheck: false });
    const ok = await formDialog(t('xls.filter'), [el('p', { className: 'xls-note', textContent: t('xls.filterNote') }),
      field(t('xls.dataRange'), rangeInput), field(t('xls.column'), column), field(t('xls.contains'), contains)], t('xls.apply'), {
      validate: () => !!parseRange(rangeInput.value) || (notify(t('xls.badRange'), 'warn'), false),
    });
    if (!ok) return;
    await send(withSheet({ command: 'set_filter', range: rangeInput.value.trim().toUpperCase(), column: column.value, contains: contains.value }));
  }

  const HIGHLIGHTS: { id: string; label: string; color: string | null; background: string | null; bold: boolean }[] = [
    { id: 'red', label: t('xls.highlightRed'), color: '#8E1236', background: '#F4A3AD', bold: false },
    { id: 'yellow', label: t('xls.highlightYellow'), color: '#8A6200', background: '#FAE29A', bold: false },
    { id: 'green', label: t('xls.highlightGreen'), color: '#06532B', background: '#A7DCBD', bold: false },
    { id: 'bold', label: t('xls.highlightBold'), color: '#D81E35', background: null, bold: true },
  ];
  async function conditionalDialog() {
    const rule = options([['greater', t('xls.ruleGreater')], ['less', t('xls.ruleLess')], ['equal', t('xls.ruleEqual')],
      ['contains', t('xls.ruleContains')]], 'greater');
    const value = el('input', { type: 'text', spellcheck: false });
    const style = options(HIGHLIGHTS.map((h) => [h.id, h.label] as [string, string]), 'red');
    const rangeInput = el('input', { type: 'text', value: rangeRef(), dir: 'ltr', spellcheck: false });
    const ok = await formDialog(t('xls.conditional'), [field(t('xls.applyTo'), rangeInput), field(t('xls.rule'), rule),
      field(t('xls.value'), value), field(t('xls.highlight'), style)], t('xls.add'), {
      validate: () => {
        if (!parseRange(rangeInput.value)) return notify(t('xls.badRange'), 'warn'), false;
        if (!value.value.trim()) return notify(t('xls.needValue'), 'warn'), false;
        return true;
      },
    });
    if (!ok) return;
    const h = HIGHLIGHTS.find((x) => x.id === style.value)!;
    await send(withSheet({ command: 'add_conditional_format', range: rangeInput.value.trim().toUpperCase(), rule: rule.value, value: value.value,
      ...(h.color ? { color: h.color } : {}), ...(h.background ? { background: h.background } : {}), bold: h.bold }));
  }

  async function customFormat() {
    const code = el('input', { type: 'text', value: activeStyle()?.format ?? '', dir: 'ltr', spellcheck: false });
    const ok = await formDialog(t('xls.customFormat'), [el('p', { className: 'xls-note', textContent: t('xls.customFormatNote') }),
      field(t('xls.formatCode'), code)], t('xls.apply'));
    if (ok) await numberFormat(code.value.trim() || 'General');
  }

  async function sizeDialog(columns: boolean) {
    const { r0, r1, c0, c1 } = bounds();
    const current = columns ? widths[c0] ?? DEFAULT_WIDTH : heights.get(r0) ?? DEFAULT_HEIGHT;
    const input = el('input', { type: 'number', value: String(current), min: '2', max: columns ? '1785' : '545' });
    const ok = await formDialog(columns ? t('xls.columnWidth') : t('xls.rowHeight'), [field(t('xls.pixels'), input)], t('xls.apply'));
    const value = Math.round(Number(input.value));
    if (!ok || !Number.isFinite(value)) return;
    await send(withSheet(columns ? { command: 'set_column_width', column: columnName(c0), count: c1 - c0 + 1, width: value }
      : { command: 'set_row_height', row: r0 + 1, count: r1 - r0 + 1, height: value }));
  }

  const insertChart = (chartKind: ChartKind) => {
    const b = tableRange();
    // The new chart (the last one) is selected once the sheet is redrawn.
    return send(withSheet({ command: 'add_chart', kind: chartKind, range: rangeText(b), title: '', anchor: ref(b.r0, Math.min(MAX_COLS - 1, b.c1 + 2)) }),
      () => (selectNewChart = true));
  };

  // MARK: Keyboard

  scroll.addEventListener('keydown', (e) => {
    if (editing && e.target !== scroll) return;
    if (isMod(e)) {
      const k = e.key.toLowerCase();
      if (k === 'z') e.shiftKey ? redo() : undo();
      else if (k === 'y' && !MAC) redo();
      else if (k === 'b' && editable) toggleBold();
      else if (k === 'i' && editable) toggleItalic();
      else if (k === 'u' && editable) toggleUnderline();
      else if (k === 'f') openFind();
      else if (k === 'h' && editable) openFind();
      else if (k === 'a') { anchor = { r: 0, c: 0 }; select({ r: size.rows - 1, c: size.cols - 1 }, true); }
      else return;
      e.preventDefault();
      return;
    }
    if (e.shiftKey && e.key === 'F3' && editable) {
      e.preventDefault();
      void insertFunction();
      return;
    }
    const moves: Record<string, [number, number]> = { ArrowDown: [1, 0], ArrowUp: [-1, 0], ArrowRight: [0, 1], ArrowLeft: [0, -1], Enter: [1, 0] };
    const step = moves[e.key];
    if (step && !e.ctrlKey && !e.metaKey && !e.altKey) {
      if (e.key === 'Enter' && e.shiftKey) move(-1, 0);
      else move(step[0], step[1], e.shiftKey && e.key !== 'Enter');
    } else if (e.key === 'Escape') {
      allSheets.focus();
    } else if (e.key === 'F2' && editable) {
      beginEdit(inputOf(focus.r, focus.c), false);
    } else if ((e.key === 'Delete' || e.key === 'Backspace') && editable) {
      void clear();
    } else if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey && editable) {
      beginEdit(e.key, true);
    } else return;
    e.preventDefault();
  });

  // MARK: Toolbar

  const zoom = zoomControl([50, 75, 90, 100, 125, 150, 200], 100, (z) => {
    zoomTarget.style.zoom = String(z / 100);
  });
  const textTool = (text: string, label: string, action: () => unknown) => {
    const b = tool('', label, action, text);
    b.classList.add('text-tool');
    b.dir = 'ltr'; // ".00" and "123" read left to right in right-to-left languages too
    b.querySelector('svg')?.remove();
    return b;
  };
  const [currencySymbol] = CURRENCY[language] ?? CURRENCY.en;
  const formatsButton = el('button', { type: 'button', className: 'tool with-text', title: t('format.numberFormats'),
    aria: { label: t('format.numberFormats') } }, el('span', { textContent: '123', dir: 'ltr' }), icon('down', 'icon small'));
  const formatItems = (): MenuItem[] => {
    const now = activeStyle()?.format ?? '';
    const radio = (label: string, code: string, hint?: string): MenuItem => ({ label, hint, checked: now === code, radio: true, run: () => numberFormat(code || 'General') });
    return [
      radio(t('format.automatic'), ''),
      radio(t('format.number'), '#,##0.00', '1,000.12'),
      radio(t('format.currency'), currencyFormat(), currencySymbol),
      radio(t('format.percent'), '0.00%', '10.12%'),
      radio(t('xls.scientific'), '0.00E+00', '1.01E+03'),
      radio(t('xls.date'), dateFormat(), dateFormat()),
      radio(t('xls.longDate'), 'd mmmm yyyy', '3 December 2026'),
      radio(t('xls.time'), 'hh:mm', '14:30'),
      radio(t('xls.dateTime'), `${dateFormat()} hh:mm`),
      radio(t('xls.textFormat'), '@'),
      { label: t('xls.customFormat'), run: customFormat },
      SEP,
      { label: t('format.moreDecimals'), run: () => decimals(1) },
      { label: t('format.fewerDecimals'), run: () => decimals(-1) },
    ];
  };
  dropdown(formatsButton, formatItems, { label: t('format.numberFormats') });

  // Fonts: the families used on the sheet, then the font library by category (as in Documents).
  const fontLabel = el('span', { className: 'font-label' });
  const fontButton = el('button', { type: 'button', className: 'tool with-text font-button', title: t('format.font'),
    aria: { label: t('format.font') } }, fontLabel, icon('down', 'icon small'));
  let fontMenu: { library: LibraryFont[]; previews: Record<string, FontPreview> } | null = null;
  const currentFont = () => activeStyle()?.font || 'Calibri';
  const setFont = (font: string) => cellFormat({ font });
  const fontItems = (): MenuItem[] => {
    const now = currentFont();
    const used = [...new Set([now, ...[...styles.values()].map((s) => s.font || 'Calibri')])].sort();
    const items: MenuItem[] = [{ heading: t('format.fontsInDocument') }];
    for (const family of used) items.push({ label: family, checked: family === now, radio: true, run: () => setFont(family) });
    if (!fontMenu) {
      items.push(SEP, { label: t('format.fontsLoading'), disabled: true });
      return items;
    }
    for (const category of FONT_CATEGORIES) {
      const fonts = fontMenu.library.filter((f) => f.category === category);
      if (!fonts.length) continue;
      items.push(SEP, { heading: t(`format.fontCategory.${category}`) });
      for (const font of fonts) {
        const preview = fontMenu.previews[font.id];
        items.push({ label: font.name, checked: font.name === now, radio: true, run: () => setFont(font.name),
          hint: font.metric[0] ? `≈ ${font.metric[0]}` : undefined,
          preview: preview ? () => fontPreviewNode(preview, font.name) : undefined });
      }
    }
    return items;
  };
  fontButton.addEventListener('click', () => {
    if (fontMenu) return;
    void Promise.all([fontLibrary(), fontPreviews()]).then(([library, previews]) => {
      fontMenu = { library: library.fonts, previews };
      if (openMenus[0]?.anchor === fontButton) showMenu(fontItems(), fontButton, 0, { focus: 'first', label: t('format.font') });
    }, (error) => notify(message(error), 'warn'));
  }, true);
  dropdown(fontButton, fontItems, { label: t('format.font') });
  const sizeField = stepper({ value: 11, min: 1, max: 409, label: t('xls.fontSize'), onChange: (v) => cellFormat({ font_size: v }) });
  sizeField.querySelector('.kit-number-label')?.remove();
  const boldButton = toggleTool('bold', `${t('format.bold')} (${shortcut('B')})`, toggleBold);
  const italicButton = toggleTool('italic', `${t('format.italic')} (${shortcut('I')})`, toggleItalic);
  const underlineButton = toggleTool('underline', `${t('format.underline')} (${shortcut('U')})`, toggleUnderline);
  const textColour = colorButton({ icon: 'textColor', label: t('xls.textColour'), value: '#000000', allowNone: true,
    onChange: (v) => cellFormat({ color: v ?? '' }) });
  const fillColour = colorButton({ icon: 'fillColor', label: t('xls.fillColour'), value: null, allowNone: true,
    onChange: (v) => cellFormat({ background: v ?? '' }) });
  const aligns: [Align, string, string][] = [['left', 'alignLeft', 'format.alignLeft'], ['center', 'alignCenter', 'format.alignCenter'], ['right', 'alignRight', 'format.alignRight']];
  const alignButtons = aligns.map(([value, iconName, label]) => toggleTool(iconName, t(label), () =>
    cellFormat({ align: activeStyle()?.align === value ? 'general' : value })));
  const wrapButton = toggleTool('wrap', t('xls.wrap'), () => cellFormat({ wrap: !activeStyle()?.wrap }));
  const mergeButton = toggleTool('merge', t('xls.merge'), toggleMerge);
  const BORDERS: [string, string, string][] = [['all', 'borderAll', 'xls.bordersAll'], ['outline', 'borderOuter', 'xls.bordersOutline'],
    ['inside', 'borderInside', 'xls.bordersInside'], ['top', 'borderTop', 'xls.bordersTop'], ['bottom', 'borderBottom', 'xls.bordersBottom'],
    ['left', 'borderLeft', 'xls.bordersLeft'], ['right', 'borderRight', 'xls.bordersRight'], ['none', 'borderNone', 'xls.bordersNone']];
  const borderItems = (): MenuItem[] => BORDERS.map(([mode, iconName, label]) => ({ label: t(label), icon: iconName, run: () => borders(mode) }));
  const bordersButton = el('button', { type: 'button', className: 'tool with-text', title: t('xls.borders'), aria: { label: t('xls.borders') } },
    icon('borderAll'), icon('down', 'icon small'));
  dropdown(bordersButton, borderItems, { label: t('xls.borders') });
  const chartItems = (): MenuItem[] => ([['bar', 'xls.chartBar'], ['line', 'xls.chartLine'], ['pie', 'xls.chartPie'], ['scatter', 'xls.chartScatter']] as [ChartKind, string][])
    .map(([chartKind, label]) => ({ label: t(label), icon: 'chart', run: () => insertChart(chartKind) }));
  const chartButton = el('button', { type: 'button', className: 'tool with-text', title: t('xls.insertChart'), aria: { label: t('xls.insertChart') } },
    icon('chart'), icon('down', 'icon small'));
  dropdown(chartButton, chartItems, { label: t('xls.insertChart') });
  fxButton.addEventListener('click', () => void insertFunction());

  function updateTools() {
    const style = activeStyle();
    boldButton.setAttribute('aria-pressed', String(!!style?.bold));
    italicButton.setAttribute('aria-pressed', String(!!style?.italic));
    underlineButton.setAttribute('aria-pressed', String(!!style?.underline));
    alignButtons.forEach((b, i) => b.setAttribute('aria-pressed', String(style?.align === aligns[i][0])));
    wrapButton.setAttribute('aria-pressed', String(!!style?.wrap));
    mergeButton.setAttribute('aria-pressed', String(isMerged()));
    fontLabel.textContent = currentFont();
    sizeField.set(style?.size || 11);
    textColour.set(style?.color ?? '#000000');
    fillColour.set(style?.background ?? null);
    updateInspector();
  }

  // MARK: Inspector

  const inspectorFont = el('button', { type: 'button', className: 'xls-select', aria: { label: t('format.font') } });
  dropdown(inspectorFont, fontItems, { label: t('format.font') });
  inspectorFont.addEventListener('click', () => fontButton.dispatchEvent(new MouseEvent('click')), true);
  const inspectorSize = numberField({ value: 11, min: 1, max: 409, unit: 'pt', onChange: (v) => cellFormat({ font_size: v }) });
  const inspectorText = colorWell({ label: t('xls.textColour'), value: '#000000', allowNone: true, onChange: (v) => cellFormat({ color: v ?? '' }) });
  const inspectorFill = colorWell({ label: t('xls.fillColour'), value: null, allowNone: true, onChange: (v) => cellFormat({ background: v ?? '' }) });
  const hAlign = segmented<Align>({ value: 'general', label: t('xls.horizontal'), onChange: (v) => cellFormat({ align: v }), items: [
    { value: 'general', label: t('format.automatic'), icon: 'alignJustify' }, { value: 'left', label: t('format.alignLeft'), icon: 'alignLeft' },
    { value: 'center', label: t('format.alignCenter'), icon: 'alignCenter' }, { value: 'right', label: t('format.alignRight'), icon: 'alignRight' }] });
  const vAlign = segmented<VAlign>({ value: 'bottom', label: t('xls.vertical'), onChange: (v) => cellFormat({ valign: v }), items: [
    { value: 'top', label: t('xls.top'), icon: 'valignTop' }, { value: 'middle', label: t('xls.middle'), icon: 'valignMiddle' },
    { value: 'bottom', label: t('xls.bottom'), icon: 'valignBottom' }] });
  const wrapCheck = checkbox(t('xls.wrap'));
  wrapCheck.input.addEventListener('change', () => cellFormat({ wrap: wrapCheck.input.checked }));
  const mergeCheck = checkbox(t('xls.merge'));
  mergeCheck.input.addEventListener('change', () => toggleMerge());
  const borderRow = el('div', { className: 'xls-buttons' }, ...BORDERS.map(([mode, iconName, label]) => tool(iconName, t(label), () => borders(mode))));
  const formatLabel = el('span', { className: 'xls-select-label' });
  const inspectorFormat = el('button', { type: 'button', className: 'xls-select', aria: { label: t('format.numberFormats') } }, formatLabel, icon('down', 'icon small'));
  dropdown(inspectorFormat, formatItems, { label: t('format.numberFormats') });
  // Number tab as on the Mac: decimal places (0–10) and the thousands separator rewrite the number placeholders of the
  // active cell's code through the engine (date, time and text codes are kept); the code itself can be typed. Each change
  // is one `set_number_format` on the selection (one Undo step).
  const numberParts = (code: string) => {
    const first = (code.split(';')[0] ?? '').replace(/"[^"]*"|\\.|\[[^\]]*\]/g, '');
    const mantissa = first.toUpperCase().split('E')[0];
    const places = (mantissa.split('.')[1] ?? '').match(/^[0#?]*/)?.[0].length ?? 0;
    const numeric = !code || code === 'General' || (!/[dmyhs@]/i.test(first.replace(/E[+-]/i, '')) && /[0#?]/.test(first));
    return { places: Math.min(10, places), thousands: /#,##/.test(first), numeric };
  };
  // Quick clicks queue up: each change composes from the code the previous one left.
  let composing: Promise<unknown> = Promise.resolve();
  const composeNumber = (change: { places?: number; thousands?: boolean }) => (composing = composing.then(async () => {
    const code = activeStyle()?.format || 'General';
    const now = numberParts(code);
    const next = await call<string>('numberFormatCode', code, change.places ?? now.places, change.thousands ?? now.thousands, false);
    if (next && next !== code) await numberFormat(next);
  }).catch(() => undefined));
  const decimalsField = stepper({ value: 0, min: 0, max: 10, label: t('xls.decimalPlaces'), onChange: (v) => void composeNumber({ places: v }) });
  const thousandsCheck = checkbox(t('xls.thousands'));
  thousandsCheck.input.addEventListener('change', () => void composeNumber({ thousands: thousandsCheck.input.checked }));
  const formatCode = el('input', { type: 'text', className: 'xls-text xls-format-code', dir: 'ltr', spellcheck: false, aria: { label: t('xls.formatCode') } });
  formatCode.addEventListener('change', () => void numberFormat(formatCode.value.trim() || 'General'));
  const widthField = numberField({ value: DEFAULT_WIDTH, min: 2, max: 1785, unit: 'px', onChange: (v) => {
    const { c0, c1 } = bounds();
    void send(withSheet({ command: 'set_column_width', column: columnName(c0), count: c1 - c0 + 1, width: v }));
  } });
  const heightField = numberField({ value: DEFAULT_HEIGHT, min: 2, max: 545, unit: 'px', onChange: (v) => {
    const { r0, r1 } = bounds();
    void send(withSheet({ command: 'set_row_height', row: r0 + 1, count: r1 - r0 + 1, height: v }));
  } });
  const ruleList = el('div', { className: 'rule-list' });
  const addRule = el('button', { type: 'button', className: 'text-button', textContent: t('xls.addRule') });
  addRule.addEventListener('click', () => void conditionalDialog());
  const chartKind = segmented<ChartKind>({ value: 'bar', label: t('xls.chartType'), onChange: (v) => selectedChart !== null
    && void send(withSheet({ command: 'update_chart', id: selectedChart, kind: v })), items: [
    { value: 'bar', label: t('xls.chartBar') }, { value: 'line', label: t('xls.chartLine') },
    { value: 'pie', label: t('xls.chartPie') }, { value: 'scatter', label: t('xls.chartScatter') }] });
  const chartTitle = el('input', { type: 'text', className: 'xls-text', aria: { label: t('xls.chartTitle') } });
  chartTitle.addEventListener('change', () => selectedChart !== null && void send(withSheet({ command: 'update_chart', id: selectedChart, title: chartTitle.value })));
  const chartRange = el('input', { type: 'text', className: 'xls-text', dir: 'ltr', spellcheck: false, aria: { label: t('xls.dataRange') } });
  chartRange.addEventListener('change', () => {
    if (selectedChart === null) return;
    if (!parseRange(chartRange.value)) return notify(t('xls.badRange'), 'warn');
    void send(withSheet({ command: 'update_chart', id: selectedChart, range: chartRange.value.trim().toUpperCase() }));
  });
  const deleteChart = el('button', { type: 'button', className: 'text-button danger', textContent: t('xls.deleteChart') });
  deleteChart.addEventListener('click', () => selectedChart !== null && void send(withSheet({ command: 'delete_chart', id: selectedChart }), () => (selectedChart = null)));
  const chartSection = section(t('xls.chart'), [row(t('xls.chartType'), chartKind, { wide: true }), row(t('xls.chartTitle'), chartTitle),
    row(t('xls.dataRange'), chartRange), deleteChart]);
  const cellSections = [
    section(t('xls.text'), [row(t('format.font'), inspectorFont), row(t('xls.fontSize'), inspectorSize),
      row(t('xls.textColour'), inspectorText), row(t('xls.fillColour'), inspectorFill)]),
    section(t('xls.alignment'), [row(t('xls.horizontal'), hAlign, { wide: true }), row(t('xls.vertical'), vAlign, { wide: true }),
      wrapCheck.node, mergeCheck.node]),
    section(t('xls.borders'), [borderRow]),
    section(t('xls.number'), [row(t('xls.format'), inspectorFormat), row(t('xls.decimalPlaces'), decimalsField),
      thousandsCheck.node, row(t('xls.formatCode'), formatCode)]),
    section(t('xls.size'), [row(t('xls.columnWidth'), widthField), row(t('xls.rowHeight'), heightField)]),
    section(t('xls.conditional'), [ruleList, addRule], { collapsed: true }),
  ];
  const inspector = editable ? el('div', { className: 'xls-inspector' }, chartSection, ...cellSections) : undefined;
  const formatName = (code: string) => {
    if (!code) return t('format.automatic');
    const known: [string, string][] = [['#,##0.00', t('format.number')], [currencyFormat(), t('format.currency')], ['0.00%', t('format.percent')],
      ['0%', t('format.percent')], ['0.00E+00', t('xls.scientific')], [dateFormat(), t('xls.date')], ['d mmmm yyyy', t('xls.longDate')],
      ['hh:mm', t('xls.time')], ['@', t('xls.textFormat')]];
    return known.find(([c]) => c === code)?.[1] ?? code;
  };
  function updateInspector() {
    if (!inspector) return;
    const chart = (snap.sheet.charts ?? []).find((c) => c.id === selectedChart);
    chartSection.hidden = !chart;
    cellSections.forEach((s) => (s.hidden = !!chart));
    if (chart) {
      chartKind.set(chart.kind);
      if (document.activeElement !== chartTitle) chartTitle.value = chart.title;
      if (document.activeElement !== chartRange) chartRange.value = chart.range ?? '';
      return;
    }
    const style = activeStyle();
    inspectorFont.replaceChildren(el('span', { className: 'xls-select-label', textContent: currentFont() }), icon('down', 'icon small'));
    inspectorSize.set(style?.size || 11);
    inspectorText.set(style?.color ?? '#000000');
    inspectorFill.set(style?.background ?? null);
    hAlign.set(style?.align ?? 'general');
    vAlign.set(style?.valign ?? 'bottom');
    wrapCheck.input.checked = !!style?.wrap;
    mergeCheck.input.checked = isMerged();
    formatLabel.textContent = formatName(style?.format ?? '');
    const parts = numberParts(style?.format ?? '');
    decimalsField.set(parts.places);
    thousandsCheck.input.checked = parts.thousands;
    decimalsField.querySelectorAll<HTMLButtonElement | HTMLInputElement>('button, input').forEach((c) => (c.disabled = !parts.numeric));
    thousandsCheck.input.disabled = !parts.numeric;
    if (document.activeElement !== formatCode) formatCode.value = style?.format || 'General';
    const { r0, c0 } = bounds();
    widthField.set(widths[c0] ?? DEFAULT_WIDTH);
    heightField.set(heights.get(r0) ?? DEFAULT_HEIGHT);
    const b = bounds();
    const rules = (snap.sheet.conditional ?? []).filter((rule) => {
      const r = parseRange(rule.range);
      return r && r.r0 <= b.r1 && r.r1 >= b.r0 && r.c0 <= b.c1 && r.c1 >= b.c0;
    });
    ruleList.replaceChildren(...(rules.length ? rules.map((rule) => {
      const remove = tool('close', t('xls.removeRule'), () => send(withSheet({ command: 'clear_conditional_formats', range: rule.range })));
      const sample = el('span', { className: 'rule-sample', textContent: rule.value });
      sample.style.color = rule.color ?? '';
      sample.style.background = rule.background ?? '';
      sample.style.fontWeight = rule.bold ? '700' : '';
      return el('div', { className: 'rule' }, el('span', { textContent: `${rule.range} · ${t(`xls.rule${rule.rule[0].toUpperCase()}${rule.rule.slice(1)}`)}`, dir: 'auto' }), sample, remove);
    }) : [el('span', { className: 'kit-label', textContent: t('xls.noRules') })]));
  }

  // MARK: Context menus

  const cellMenu = (): MenuItem[] => [
    { label: t('edit.cut'), icon: 'cut', shortcut: shortcut('X'), run: () => clipboard('cut') },
    { label: t('edit.copy'), icon: 'copy', shortcut: shortcut('C'), run: () => clipboard('copy') },
    { label: t('edit.paste'), icon: 'paste', shortcut: shortcut('V'), run: () => clipboard('paste') }, SEP,
    { label: t('insert.rowAbove'), icon: 'insertRow', run: () => rowsCommand('insert_rows') },
    { label: t('insert.columnLeft'), icon: 'insertColumn', run: () => columnsCommand('insert_columns') },
    { label: t('edit.deleteRows'), icon: 'deleteRow', run: () => rowsCommand('delete_rows') },
    { label: t('edit.deleteColumns'), icon: 'deleteColumn', run: () => columnsCommand('delete_columns') }, SEP,
    { label: t('edit.clear'), shortcut: 'Del', run: clear },
    { label: isMerged() ? t('xls.unmerge') : t('xls.merge'), icon: 'merge', run: toggleMerge },
    { label: t('xls.insertFunction'), icon: 'function', run: insertFunction },
    { label: t('xls.conditional'), run: conditionalDialog },
  ];
  const rowMenu = (): MenuItem[] => [
    { label: t('insert.rowAbove'), icon: 'insertRow', run: () => rowsCommand('insert_rows') },
    { label: t('insert.rowBelow'), icon: 'insertRow', run: () => rowsCommand('insert_rows', true) },
    { label: t('edit.deleteRows'), icon: 'deleteRow', run: () => rowsCommand('delete_rows') }, SEP,
    { label: t('xls.rowHeight'), run: () => sizeDialog(false) },
    { label: t('xls.hideRows'), run: () => hideRows(true) },
    { label: t('xls.showRows'), run: () => hideRows(false) },
  ];
  const columnMenu = (): MenuItem[] => [
    { label: t('insert.columnLeft'), icon: 'insertColumn', run: () => columnsCommand('insert_columns') },
    { label: t('insert.columnRight'), icon: 'insertColumn', run: () => columnsCommand('insert_columns', true) },
    { label: t('edit.deleteColumns'), icon: 'deleteColumn', run: () => columnsCommand('delete_columns') }, SEP,
    { label: t('xls.columnWidth'), run: () => sizeDialog(true) },
    { label: t('xls.hideColumns'), run: () => hideColumns(true) },
    { label: t('xls.showColumns'), run: () => hideColumns(false) },
    SEP,
    { label: t('data.sortAsc'), icon: 'sortAsc', run: () => sort(false) },
    { label: t('data.sortDesc'), icon: 'sortDesc', run: () => sort(true) },
  ];

  renderTabs();
  apply(snap, false);

  const editTools: (HTMLElement | 'sep')[] = editable ? [
    'sep', fontButton, sizeField,
    'sep', boldButton, italicButton, underlineButton, textColour, fillColour,
    'sep', ...alignButtons, wrapButton, mergeButton, bordersButton,
    'sep',
    textTool(currencySymbol, t('format.currency'), () => numberFormat(currencyFormat())),
    textTool('%', t('format.percent'), () => numberFormat('0%')),
    textTool('.0', t('format.fewerDecimals'), () => decimals(-1)),
    textTool('.00', t('format.moreDecimals'), () => decimals(1)),
    formatsButton, 'sep',
    tool('insertRow', t('insert.rowAbove'), () => rowsCommand('insert_rows')),
    tool('deleteRow', t('edit.deleteRows'), () => rowsCommand('delete_rows')),
    tool('insertColumn', t('insert.columnLeft'), () => columnsCommand('insert_columns')),
    tool('deleteColumn', t('edit.deleteColumns'), () => columnsCommand('delete_columns')),
    'sep',
    tool('sortAsc', t('data.sortAsc'), () => sort(false)),
    tool('sortDesc', t('data.sortDesc'), () => sort(true)),
    tool('filter', t('xls.filter'), filterDialog),
    'sep', tool('function', t('xls.insertFunction'), insertFunction), chartButton,
  ] : [];

  const allSheets = el('button', { type: 'button', className: 'tool', title: t('menu.allSheets'), aria: { label: t('menu.allSheets') } }, icon('list'));
  const sheetList = (): MenuItem[] => snap.sheets.map((s, i) => ({ label: s.name, checked: i === sheetIndex, radio: true, run: () => showSheet(i) }));
  dropdown(allSheets, sheetList, { label: t('menu.allSheets') });
  const addSheetButton = el('button', { type: 'button', className: 'tool', title: t('xls.newSheet'), aria: { label: t('xls.newSheet') }, hidden: !editable }, icon('plus'));
  addSheetButton.addEventListener('click', () => void addSheet());
  const markSaved = async () => {
    if (!session.edited) return;
    await session.markSaved();
    ctx.changed();
  };
  // Displayed values of the shown sheet: from the edited workbook once it was edited (saved as XLSX first).
  const valuesCsv = () => afterEdit(async () => {
    const [bytes, from] = session.edited ? [await session.save('xlsx'), 'xlsx'] : [file.bytes, kind];
    download(await call<Uint8Array>('spreadsheetValuesCsv', bytes, from, sheetIndex), `${ctx.stem()} - ${snap.sheets[sheetIndex].name}.csv`, MIME.csv);
  });
  // PDF of the sheet on screen (as XLS42 prints by default), or of every sheet.
  const pdfCopy = async (bytes: Uint8Array, from: string, all = false) => {
    const options = all ? { allSheets: true, charts: true } : { sheet: sheetIndex, charts: true };
    ctx.save(await call<Uint8Array>('spreadsheetPdf', bytes, from, JSON.stringify(options)), 'pdf');
  };
  const pdfAll = () => afterEdit(async () => {
    if (snap.readOnly) return pdfCopy(file.bytes, kind, true);
    const format = kind === 'ods' ? 'ods' : 'xlsx';
    await pdfCopy(await session.save(format), format, true);
  });
  const convert = async (to: string) => {
    if (!(await ctx.save(await session.save(to), to))) return;
    await markSaved();
  };
  const editMenu = (): MenuItem[] => [...history.items(), SEP,
    { label: t('edit.cut'), gesture: true, icon: 'cut', shortcut: shortcut('X'), run: () => clipboard('cut') },
    { label: t('edit.copy'), gesture: true, icon: 'copy', shortcut: shortcut('C'), run: () => clipboard('copy') },
    { label: t('edit.paste'), gesture: true, icon: 'paste', shortcut: shortcut('V'), run: () => clipboard('paste') }, SEP,
    { label: t('edit.clear'), shortcut: 'Del', run: clear },
    { label: t('edit.deleteRows'), icon: 'deleteRow', run: () => rowsCommand('delete_rows') },
    { label: t('edit.deleteColumns'), icon: 'deleteColumn', run: () => columnsCommand('delete_columns') }, SEP,
    { label: t('xls.findReplace'), icon: 'search', shortcut: shortcut('F'), run: openFind }];
  const [frozenRows, frozenCols] = [() => snap.sheet.frozen?.[0] ?? 0, () => snap.sheet.frozen?.[1] ?? 0];
  const viewMenu = (): MenuItem[] => [...zoom.items(), SEP,
    ...(editable ? [
      { label: t('xls.freezeAtCell'), run: () => freeze(focus.r, focus.c), disabled: focus.r === 0 && focus.c === 0 },
      { label: t('xls.freezeTopRow'), checked: frozenRows() === 1 && frozenCols() === 0, run: () => freeze(1, 0) },
      { label: t('xls.freezeFirstColumn'), checked: frozenRows() === 0 && frozenCols() === 1, run: () => freeze(0, 1) },
      { label: t('xls.unfreeze'), disabled: !frozenRows() && !frozenCols(), run: () => freeze(0, 0) }, SEP] as MenuItem[] : []),
    { label: t('xls.findReplace'), icon: 'search', shortcut: shortcut('F'), run: openFind },
    ...fullScreenItem()];
  const assistant = editable ? editorAssistant('spreadsheet', session, ctx,
    () => ({ sheet: sheetIndex, selection: rangeRef() }),
    async () => { apply(await load(sheetIndex), true); }) : null;
  const printable = async (current: () => boolean) => {
    const sheet = await afterEdit(() => json<PrintSheet>('editSnapshot', session.id, JSON.stringify({ sheet: sheetIndex, print: true })));
    if (sheet && current()) return printableSheet(sheet, current);
  };
  return {
    body: el('div', { className: 'sheet-view' },
      el('div', { className: 'formula-bar' }, nameBox, fxButton, valueBox),
      hint, findBar, scroll,
      el('footer', { className: 'sheet-bar' }, allSheets, addSheetButton, tabs, note, chip)),
    inspector,
    assistant: assistant?.element,
    assistantState: () => ({sheet:sheetIndex,selection:rangeRef(),readOnly:!editable}),
    assistantActions: () => [zoom.action(),{
      id:'select_cells', label:t('nav.spreadsheets'), value:'A1 or A1:B5 in the displayed sheet', run:value=>{
        const bounds = (value ?? '').toUpperCase().split(':').map(part=>{
          const match=/^([A-Z]{1,3})([1-9][0-9]{0,6})$/.exec(part);
          if (!match) throw new Error('Invalid cell address.');
          const pos={r:Number(match[2])-1,c:[...match[1]].reduce((sum,ch)=>sum*26+ch.charCodeAt(0)-64,0)-1};
          if (pos.r>=size.rows || pos.c>=size.cols) throw new Error('Cell lies outside the displayed grid.');
          return pos;
        });
        if(bounds.length>2) throw new Error('Invalid range.');
        select(bounds[0]); if(bounds[1]) select(bounds[1],true);
        cell(bounds[0].r,bounds[0].c)?.scrollIntoView({block:'nearest'});
      }}],
    toolbar: [...(editable ? history.buttons : []), tool('print', t('menu.print'), ctx.print), 'sep', zoom.button, ...editTools],
    exports: snap.readOnly ? [{ label: 'PDF', ext: 'pdf', run: () => pdfCopy(file.bytes, kind) }] : [
      ...[['xlsx', 'Microsoft Excel'], ['ods', t('format.ods')], ['csv', 'CSV']].map(([ext, label]) => ({ label, ext, run: () => afterEdit(() => convert(ext)) })),
      // PDF: the shown sheet as it is now (unsaved edits included) laid out by the engine as XLS42 prints it, with its
      // page setup and charts (every sheet: the extra item below). A copy: the workbook stays open in its own format, still unsaved.
      { label: 'PDF', ext: 'pdf', run: () => afterEdit(async () => {
        const format = kind === 'ods' ? 'ods' : 'xlsx';
        await pdfCopy(await session.save(format), format);
      }) }],
    extraExports: [{ label: `PDF — ${t('menu.allSheets')}`, run: pdfAll }, { label: t('sheet.valuesCsv'), run: valuesCsv }],
    badge: snap.readOnly ? { text: t('sheet.readOnlyBadge'), title: t(kind === 'xls' ? 'sheet.readOnly' : 'sheet.signedReadOnly') } : undefined,
    menus: [
      ...(editable ? [{ label: t('menu.edit'), items: editMenu }] : []),
      { label: t('menu.view'), items: viewMenu },
      ...(editable ? [
        { label: t('menu.insert'), items: (): MenuItem[] => [
          { label: t('insert.rowAbove'), icon: 'insertRow', run: () => rowsCommand('insert_rows') },
          { label: t('insert.rowBelow'), icon: 'insertRow', run: () => rowsCommand('insert_rows', true) },
          { label: t('insert.columnLeft'), icon: 'insertColumn', run: () => columnsCommand('insert_columns') },
          { label: t('insert.columnRight'), icon: 'insertColumn', run: () => columnsCommand('insert_columns', true) }, SEP,
          { label: t('xls.insertFunction'), icon: 'function', shortcut: '⇧F3', run: insertFunction },
          { label: t('xls.insertChart'), icon: 'chart', submenu: chartItems }, SEP,
          { label: t('xls.newSheet'), icon: 'plus', run: addSheet }] },
        { label: t('menu.format'), items: (): MenuItem[] => [
          { label: t('format.numberFormats'), submenu: formatItems }, SEP,
          { label: t('format.bold'), icon: 'bold', shortcut: shortcut('B'), checked: !!activeStyle()?.bold, run: toggleBold },
          { label: t('format.italic'), icon: 'italic', shortcut: shortcut('I'), checked: !!activeStyle()?.italic, run: toggleItalic },
          { label: t('format.underline'), icon: 'underline', shortcut: shortcut('U'), checked: !!activeStyle()?.underline, run: toggleUnderline },
          { label: t('xls.alignment'), submenu: () => [
            ...aligns.map(([value, iconName, label]) => ({ label: t(label), icon: iconName, checked: activeStyle()?.align === value, run: () => cellFormat({ align: value }) })),
            { label: t('format.automatic'), checked: !activeStyle()?.align || activeStyle()?.align === 'general', run: () => cellFormat({ align: 'general' }) }, SEP,
            { label: t('xls.top'), checked: activeStyle()?.valign === 'top', run: () => cellFormat({ valign: 'top' }) },
            { label: t('xls.middle'), checked: activeStyle()?.valign === 'middle', run: () => cellFormat({ valign: 'middle' }) },
            { label: t('xls.bottom'), checked: !activeStyle()?.valign || activeStyle()?.valign === 'bottom', run: () => cellFormat({ valign: 'bottom' }) }] },
          { label: t('xls.wrap'), icon: 'wrap', checked: !!activeStyle()?.wrap, run: () => cellFormat({ wrap: !activeStyle()?.wrap }) },
          { label: isMerged() ? t('xls.unmerge') : t('xls.merge'), icon: 'merge', run: toggleMerge },
          { label: t('xls.borders'), submenu: borderItems }, SEP,
          { label: t('xls.columnWidth'), run: () => sizeDialog(true) },
          { label: t('xls.rowHeight'), run: () => sizeDialog(false) },
          { label: t('xls.hideRows'), run: () => hideRows(true) },
          { label: t('xls.showRows'), run: () => hideRows(false) },
          { label: t('xls.hideColumns'), run: () => hideColumns(true) },
          { label: t('xls.showColumns'), run: () => hideColumns(false) }, SEP,
          { label: t('xls.conditional'), run: conditionalDialog },
          { label: t('xls.clearRules'), disabled: !(snap.sheet.conditional ?? []).length, run: () => send(selectionCommand('clear_conditional_formats')) }] },
        { label: t('menu.data'), items: (): MenuItem[] => [
          { label: t('data.sortAsc'), icon: 'sortAsc', run: () => sort(false) },
          { label: t('data.sortDesc'), icon: 'sortDesc', run: () => sort(true) }, SEP,
          { label: t('xls.filter'), icon: 'filter', run: filterDialog },
          { label: t('xls.clearFilter'), disabled: !snap.sheet.filter, run: () => send(withSheet({ command: 'clear_filter' })) }] },
      ] : []),
      { label: t('menu.sheet'), items: () => [...sheetList(), SEP,
        { label: t('menu.previousSheet'), icon: 'prev', disabled: snap.sheets.length < 2, run: () => showSheet(sheetIndex - 1) },
        { label: t('menu.nextSheet'), icon: 'next', disabled: snap.sheets.length < 2, run: () => showSheet(sheetIndex + 1) },
        ...(editable ? [SEP, ...sheetItems()] : [])] },
    ],
    printable,
    keydown: (e) => {
      if (e.key === 'PageDown' && e.altKey) showSheet(sheetIndex + 1);
      else if (e.key === 'PageUp' && e.altKey) showSheet(sheetIndex - 1);
      else if (isMod(e) && e.key.toLowerCase() === 'f' && !findBar.contains(e.target as Node)) openFind();
      else return;
      e.preventDefault();
    },
    download: () => afterEdit(async () => {
      // Unchanged files (and read-only XLS) download exactly as opened.
      if ((!session.edited && !file.blank) || snap.readOnly) return ctx.save(file.bytes, kind);
      await convert(kind);
    }),
    dirty: () => session.status.dirty || !!pendingCommit || formulaEdited || (!!editing && editing.input.value !== editing.original),
    edited: () => session.edited,
    ...(editable ? { undo, redo } : {}),
    dispose: () => { clearValueBoxHighlights(); assistant?.dispose(); closeMenus(); session.close(); },
  };
}
