// DOC42's rulers (DESIGN.md, "DOC42 rulers"; canvas page 5): shown in the Pages view, a horizontal ruler over the page
// and a vertical one beside it, in centimetres (inches for US English). The grey ends are the margins; a margin is
// dragged at its boundary in the middle of the ruler, the triangles are the selected paragraphs' indents (first line on
// top; left and right below) and the small L marks their left tab stops: a click on the ruler adds a stop, dragging moves
// it and dragging it off the ruler removes it. While dragging, a dashed guide crosses the page and a tooltip shows the
// value; releasing sends one command (one Undo step): `set_page_setup`, `set_paragraph_indent` or `set_tab_stops`.
import { el } from '../dom';
import { language, t } from '../i18n';
import { number } from '../shell/util';
import { type DocPage } from './documents';

const MM_PX = 96 / 25.4;
const PT_MM = 25.4 / 72;
type Edge = 'marginLeftMm' | 'marginRightMm' | 'marginTopMm' | 'marginBottomMm';
/** The selected paragraphs' indents and left tab stops, in points (the first paragraph's when several are selected). */
export type RulerParagraph = { left: number; first: number; right: number; tabs: number[] };
type IndentChange = { left_pt?: number; first_line_pt?: number; right_pt?: number };

export function docRulers(options: { canvas: HTMLElement; pageWrap: HTMLElement; setPage: (page: DocPage) => unknown; editable: () => boolean;
  setIndent: (change: IndentChange) => unknown; setTabs: (stops: number[]) => unknown }) {
  const inches = /^en-US$/i.test(navigator.language) && language === 'en';
  const unitMm = inches ? 25.4 : 10;
  const horizontal = el('div', { className: 'doc-ruler h', role: 'presentation' });
  const vertical = el('div', { className: 'doc-ruler v', role: 'presentation' });
  const hBar = el('div', { className: 'doc-ruler-bar' });
  const vBar = el('div', { className: 'doc-ruler-bar' });
  // Ticks are redrawn into their own layer; the shades and markers stay put, so a marker keeps its pointer capture
  // while it is dragged (moving a node in the DOM would release it).
  const hTicks = el('div', { className: 'doc-ruler-ticks' });
  const vTicks = el('div', { className: 'doc-ruler-ticks' });
  horizontal.append(hBar);
  vertical.append(vBar);
  const guide = el('div', { className: 'doc-ruler-guide', hidden: true });
  const tip = el('div', { className: 'doc-ruler-tip', hidden: true, role: 'status' });
  let page: DocPage | null = null;
  let zoom = 1;
  let para: RulerParagraph | null = null;
  let dragging = false;

  const label = (edge: Edge) => t(edge === 'marginLeftMm' ? 'doc.left' : edge === 'marginRightMm' ? 'doc.right' : edge === 'marginTopMm' ? 'doc.top' : 'doc.bottom');
  const format = (mm: number) => inches ? `${number(Math.round((mm / 25.4) * 100) / 100)} in` : `${number(Math.round(mm / 10 * 100) / 100)} ${t('doc.cm')}`;

  const ticks = (length: number, bar: HTMLElement, axis: 'h' | 'v') => {
    const step = unitMm / (inches ? 8 : 4);
    const nodes: HTMLElement[] = [];
    for (let i = 0, mm = 0; mm <= length + 0.01; i++, mm = i * step) {
      const major = Math.abs(mm % unitMm) < 0.01 || Math.abs((mm % unitMm) - unitMm) < 0.01;
      const half = !major && Math.abs((mm % unitMm) - unitMm / 2) < 0.01;
      const tick = el('i', { className: `tick${major ? ' major' : half ? ' half' : ''}` });
      tick.style[axis === 'h' ? 'left' : 'top'] = `${mm * MM_PX * zoom}px`;
      nodes.push(tick);
      if (major && mm > 0) {
        const n = el('span', { className: 'num', textContent: String(Math.round(mm / unitMm)) });
        n.style[axis === 'h' ? 'left' : 'top'] = `${mm * MM_PX * zoom}px`;
        nodes.push(n);
      }
    }
    bar.replaceChildren(...nodes);
  };

  const marker = (edge: Edge) => {
    const m = el('button', { type: 'button', className: `doc-ruler-marker ${edge}`, tabIndex: -1, aria: { label: label(edge) }, title: label(edge) });
    m.addEventListener('pointerdown', (e) => drag(e, edge, m));
    return m;
  };
  const markers = { marginLeftMm: marker('marginLeftMm'), marginRightMm: marker('marginRightMm'), marginTopMm: marker('marginTopMm'),
    marginBottomMm: marker('marginBottomMm') };
  // Paragraph markers: first-line indent (top, pointing down), left and right indents (bottom, pointing up), tab stops.
  type Kind = 'first' | 'left' | 'right';
  const kindLabel = (kind: Kind) => t(kind === 'first' ? 'doc.firstLine' : kind === 'left' ? 'doc.indent' : 'doc.rightIndent');
  const indentMarker = (kind: Kind) => {
    const m = el('button', { type: 'button', className: `doc-ruler-indent ${kind}`, tabIndex: -1, aria: { label: kindLabel(kind) }, title: kindLabel(kind) });
    m.addEventListener('pointerdown', (e) => dragIndent(e, kind, m));
    return m;
  };
  const indents = { first: indentMarker('first'), left: indentMarker('left'), right: indentMarker('right') };
  const tabLayer = el('div', { className: 'doc-ruler-tabs' });
  const shadeH = [el('i', { className: 'shade' }), el('i', { className: 'shade' })];
  const shadeV = [el('i', { className: 'shade' }), el('i', { className: 'shade' })];
  hBar.append(...shadeH, hTicks, tabLayer, indents.first, indents.left, indents.right, markers.marginLeftMm, markers.marginRightMm);
  vBar.append(...shadeV, vTicks, markers.marginTopMm, markers.marginBottomMm);

  // The rulers sit outside the scrolling canvas: [corner | horizontal] over [vertical | canvas].
  const element = el('div', { className: 'doc-ruled' }, el('i', { className: 'doc-ruler-corner' }), horizontal, vertical, options.canvas, guide, tip);

  /** Ticks, margins and markers for the current page and zoom. */
  const layout = () => {
    if (!page) return;
    hBar.style.width = `${page.widthMm * MM_PX * zoom}px`;
    vBar.style.height = `${page.heightMm * MM_PX * zoom}px`;
    ticks(page.widthMm, hTicks, 'h');
    ticks(page.heightMm, vTicks, 'v');
    const px = (mm: number) => `${mm * MM_PX * zoom}px`;
    Object.assign(shadeH[0].style, { left: '0', width: px(page.marginLeftMm) });
    Object.assign(shadeH[1].style, { right: '0', width: px(page.marginRightMm) });
    Object.assign(shadeV[0].style, { top: '0', height: px(page.marginTopMm) });
    Object.assign(shadeV[1].style, { bottom: '0', height: px(page.marginBottomMm) });
    markers.marginLeftMm.style.left = px(page.marginLeftMm);
    markers.marginRightMm.style.left = px(page.widthMm - page.marginRightMm);
    markers.marginTopMm.style.top = px(page.marginTopMm);
    markers.marginBottomMm.style.top = px(page.heightMm - page.marginBottomMm);
    for (const m of Object.values(indents)) m.hidden = !para;
    if (para) {
      indents.left.style.left = px(page.marginLeftMm + para.left * PT_MM);
      indents.first.style.left = px(page.marginLeftMm + (para.left + para.first) * PT_MM);
      indents.right.style.left = px(page.widthMm - page.marginRightMm - para.right * PT_MM);
    }
    // Tab marks are redrawn only between drags (the dragged mark keeps its pointer capture).
    // The same stops keep their marks (only moved), so a pointer over a mark is not lost when the selection is re-read.
    if (!dragging) {
      const stops = para?.tabs ?? [];
      const marks = [...tabLayer.children] as HTMLElement[];
      const same = marks.length === stops.length && marks.every((m, i) => !m.classList.contains('new') && Number(m.dataset.pos) === stops[i]);
      if (!same) {
        tabLayer.replaceChildren(...stops.map((pos) => {
          const m = tabMarker();
          m.dataset.pos = String(pos);
          return m;
        }));
      }
      ([...tabLayer.children] as HTMLElement[]).forEach((m, i) => { m.style.left = px(page!.marginLeftMm + stops[i] * PT_MM); });
    }
    position();
  };
  /** Follows the page as the canvas scrolls or resizes. */
  const position = () => {
    const paper = options.pageWrap.firstElementChild as HTMLElement | null ?? options.pageWrap;
    const pageBox = paper.getBoundingClientRect();
    const hBox = horizontal.getBoundingClientRect();
    const vBox = vertical.getBoundingClientRect();
    hBar.style.transform = `translateX(${pageBox.left - hBox.left}px)`;
    vBar.style.transform = `translateY(${pageBox.top - vBox.top}px)`;
  };

  /** Dragging a margin: a dashed guide over the page and the value in a tooltip; one command on release. */
  const drag = (e: PointerEvent, edge: Edge, handle: HTMLElement) => {
    if (!page || !options.editable() || e.button !== 0) return;
    e.preventDefault();
    handle.setPointerCapture(e.pointerId);
    const start = { ...page };
    const horizontalEdge = edge === 'marginLeftMm' || edge === 'marginRightMm';
    const bar = horizontalEdge ? hBar : vBar;
    const size = horizontalEdge ? start.widthMm : start.heightMm;
    const other = edge === 'marginLeftMm' ? start.marginRightMm : edge === 'marginRightMm' ? start.marginLeftMm
      : edge === 'marginTopMm' ? start.marginBottomMm : start.marginTopMm;
    let value = start[edge];
    const move = (ev: PointerEvent) => {
      const barBox = bar.getBoundingClientRect();
      const along = horizontalEdge ? (ev.clientX - barBox.left) : (ev.clientY - barBox.top);
      let mm = along / (MM_PX * zoom);
      if (edge === 'marginRightMm' || edge === 'marginBottomMm') mm = size - mm;
      // Half-millimetre steps (Shift: no steps); at least 20 mm of text stays between the margins.
      mm = ev.shiftKey ? mm : Math.round(mm * 2) / 2;
      value = Math.max(0, Math.min(size - other - 20, mm));
      page = { ...start, [edge]: value };
      layout();
      const box = element.getBoundingClientRect();
      const markBox = handle.getBoundingClientRect();
      guide.hidden = false;
      guide.className = `doc-ruler-guide ${horizontalEdge ? 'v' : 'h'}`;
      if (horizontalEdge) Object.assign(guide.style, { left: `${markBox.left + markBox.width / 2 - box.left}px`, top: '' });
      else Object.assign(guide.style, { top: `${markBox.top + markBox.height / 2 - box.top}px`, left: '' });
      tip.hidden = false;
      tip.textContent = `${label(edge)}: ${format(value)}`;
      Object.assign(tip.style, { left: `${Math.min(markBox.left - box.left + 12, box.width - 160)}px`, top: `${markBox.top - box.top + 18}px` });
    };
    const up = () => {
      handle.removeEventListener('pointermove', move);
      handle.removeEventListener('pointerup', up);
      handle.removeEventListener('pointercancel', up);
      guide.hidden = true;
      tip.hidden = true;
      if (value !== start[edge]) void options.setPage({ ...start, [edge]: value });
    };
    handle.addEventListener('pointermove', move);
    handle.addEventListener('pointerup', up);
    handle.addEventListener('pointercancel', up);
  };

  /** Shows the dashed guide at `handle` and `text` in the tooltip. */
  const showGuide = (handle: HTMLElement, text: string) => {
    const box = element.getBoundingClientRect();
    const markBox = handle.getBoundingClientRect();
    guide.hidden = false;
    guide.className = 'doc-ruler-guide v';
    Object.assign(guide.style, { left: `${markBox.left + markBox.width / 2 - box.left}px`, top: '' });
    tip.hidden = false;
    tip.textContent = text;
    Object.assign(tip.style, { left: `${Math.min(markBox.left - box.left + 12, box.width - 180)}px`, top: `${markBox.top - box.top + 18}px` });
  };
  const hideGuide = () => { guide.hidden = true; tip.hidden = true; };
  /** Millimetres from the page's left edge under the pointer (half-millimetre steps; Shift: free). */
  const pointerMm = (ev: PointerEvent) => {
    const mm = (ev.clientX - hBar.getBoundingClientRect().left) / (MM_PX * zoom);
    return ev.shiftKey ? mm : Math.round(mm * 2) / 2;
  };
  /** Follows the pointer on `handle` until release; `step` returns whether the value changed. */
  const track = (e: PointerEvent, handle: HTMLElement, step: (ev: PointerEvent) => void, done: (moved: boolean) => void) => {
    e.preventDefault();
    e.stopPropagation();
    handle.setPointerCapture(e.pointerId);
    dragging = true;
    let moved = false;
    const move = (ev: PointerEvent) => { moved = true; step(ev); };
    const up = () => {
      handle.removeEventListener('pointermove', move);
      handle.removeEventListener('pointerup', up);
      handle.removeEventListener('pointercancel', up);
      dragging = false;
      hideGuide();
      done(moved);
    };
    handle.addEventListener('pointermove', move);
    handle.addEventListener('pointerup', up);
    handle.addEventListener('pointercancel', up);
  };
  const toPt = (mm: number) => Math.round((mm / PT_MM) * 10) / 10;

  /** Dragging an indent triangle: the first line and the left indent move on their own (the first line keeps its place
   *  when the left indent moves, as in the Mac's ruler); at least 10 mm of text stays between the indents. */
  const dragIndent = (e: PointerEvent, kind: Kind, handle: HTMLElement) => {
    if (!page || !para || !options.editable() || e.button !== 0) return;
    const start = { ...para };
    const p0 = page;
    const textMm = p0.widthMm - p0.marginLeftMm - p0.marginRightMm;
    let next = { ...start };
    track(e, handle, (ev) => {
      const mm = pointerMm(ev) - p0.marginLeftMm;
      const firstAbs = start.left + start.first;
      if (kind === 'left') {
        const left = Math.max(0, Math.min(textMm - 10 - start.right * PT_MM, mm));
        next = { ...start, left: toPt(left), first: Math.round((firstAbs - toPt(left)) * 10) / 10 };
      } else if (kind === 'first') {
        const abs = Math.max(0, Math.min(textMm - 10 - start.right * PT_MM, mm));
        next = { ...start, first: Math.round((toPt(abs) - start.left) * 10) / 10 };
      } else {
        const right = Math.max(0, Math.min(textMm - 10 - start.left * PT_MM, textMm - mm));
        next = { ...start, right: toPt(right) };
      }
      para = next;
      layout();
      const value = kind === 'left' ? next.left : kind === 'first' ? next.first : next.right;
      showGuide(handle, `${kindLabel(kind)}: ${format(value * PT_MM)}`);
    }, (moved) => {
      para = start;
      if (!moved) { layout(); return; }
      const change: IndentChange = kind === 'right' ? { right_pt: next.right }
        : kind === 'first' ? { first_line_pt: next.first } : { left_pt: next.left, first_line_pt: next.first };
      const same = kind === 'right' ? next.right === start.right : kind === 'first' ? next.first === start.first : next.left === start.left;
      if (same) { layout(); return; }
      para = next;
      layout();
      void options.setIndent(change);
    });
  };

  /** A left tab stop mark: dragging moves it; dragging it off the ruler (down or up) removes it. */
  function tabMarker() {
    const m = el('button', { type: 'button', className: 'doc-ruler-tab', tabIndex: -1, aria: { label: t('doc.tabStop') }, title: t('doc.tabStop') });
    m.addEventListener('pointerdown', (e) => dragTab(e, m, Number(m.dataset.pos)));
    return m;
  }
  const dragTab = (e: PointerEvent, handle: HTMLElement, from: number | null) => {
    if (!page || !para || !options.editable() || e.button !== 0) return;
    const p0 = page;
    const textMm = p0.widthMm - p0.marginLeftMm - p0.marginRightMm;
    const others = para.tabs.filter((x) => x !== from);
    const barBox = hBar.getBoundingClientRect();
    let pos = from ?? 0;
    let off = false;
    const place = (ev: PointerEvent) => {
      const mm = Math.max(0, Math.min(textMm, pointerMm(ev) - p0.marginLeftMm));
      pos = toPt(mm);
      off = ev.clientY > barBox.bottom + 18 || ev.clientY < barBox.top - 18;
      handle.style.left = `${(p0.marginLeftMm + mm) * MM_PX * zoom}px`;
      handle.classList.toggle('removing', off);
      showGuide(handle, off ? `${t('doc.tabStop')}: −` : `${t('doc.tabStop')}: ${format(mm)}`);
    };
    if (from === null) place(e);
    track(e, handle, place, (moved) => {
      const stops = off ? others : [...others, pos].sort((a, b) => a - b);
      const changed = from === null ? !off : (moved && (off || pos !== from));
      if (!changed) { if (from === null) handle.remove(); layout(); return; }
      para = { ...para!, tabs: stops };
      layout();
      void options.setTabs(stops);
    });
  };
  // A press on the ruler between the margins (not on a marker) adds a tab stop there and can drag it into place.
  hBar.addEventListener('pointerdown', (e) => {
    if (!page || !para || !options.editable() || e.button !== 0 || (e.target as HTMLElement).closest('button')) return;
    const mm = pointerMm(e);
    if (mm < page.marginLeftMm || mm > page.widthMm - page.marginRightMm) return;
    const m = tabMarker();
    m.classList.add('new');
    tabLayer.append(m);
    dragTab(e, m, null);
  });

  const observer = new ResizeObserver(() => position());
  observer.observe(options.canvas);
  observer.observe(options.pageWrap);
  options.canvas.addEventListener('scroll', position, { passive: true });

  return {
    element,
    /** The document's page and zoom changed (redrawn from the snapshot). */
    update(next: DocPage, nextZoom = zoom) {
      page = next;
      zoom = nextZoom;
      layout();
    },
    /** The selected paragraphs' indents and tab stops (null: none, e.g. read-only). */
    setParagraph(next: RulerParagraph | null) {
      if (dragging) return;
      para = next;
      layout();
    },
    dispose: () => observer.disconnect(),
  };
}
