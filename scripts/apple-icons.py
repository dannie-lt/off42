#!/usr/bin/env python3
"""Check the OFF42 Apple icon set and write its preview sheet.

Reads design/icons/apple-icons.json (rules: design/icons/APPLE-ICONS.md) next to the suite set it is derived
from, checks that every suite name is either drawn or pending, that every path parses with the suite normaliser
and stays inside the grid, then writes design/icons/apple-preview.html.

  python3 scripts/apple-icons.py           check + write the preview
  python3 scripts/apple-icons.py --check   check only
  python3 scripts/apple-icons.py --png     also render apple-preview.png with headless Chrome, if installed

This script does not touch the apps: nothing reads the Apple set at run time yet.
"""
import html
import importlib.util
import json
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ICONS = ROOT / "design/icons"
SOURCE = ICONS / "apple-icons.json"
SUITE = ICONS / "suite-icons.json"
PREVIEW = ICONS / "apple-preview.html"
PNG = ICONS / "apple-preview.png"

_spec = importlib.util.spec_from_file_location("gen_icons", ROOT / "scripts/gen-icons.py")
gen_icons = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(gen_icons)

WEIGHTS = ("light", "regular", "semibold")
FILL_PARTS = ("solid", "cut", "hole", "line", "dots", "cutDots")


def load():
    data = json.loads(SOURCE.read_text(encoding="utf-8"))
    suite = json.loads(SUITE.read_text(encoding="utf-8"))
    return data, suite


def stroke_units(data, weight, scale):
    side = data["scales"][scale]["side"]
    return data["weights"][weight][scale] * data["grid"] / side


def parse_dots(spec):
    out = []
    for item in (spec or "").split():
        v = [float(x) for x in item.split(",")]
        out.append((v[0], v[1], v[2] if len(v) > 2 else None))
    return out


def bbox(d):
    xs, ys = [], []
    for seg in gen_icons.normalise(d):
        pts = seg[1:]
        xs += pts[0::2]
        ys += pts[1::2]
    return (min(xs), min(ys), max(xs), max(ys)) if xs else None


def check(data, suite):
    errors = []
    names = set(suite["icons"])
    drawn, pending = set(data["icons"]), set(data["pending"])
    for n in sorted(names - drawn - pending):
        errors.append(f"{n}: in the suite set but neither drawn nor pending")
    apple_only = set(data.get("appleOnly", []))
    for n in sorted((drawn | pending) - names - apple_only):
        errors.append(f"{n}: not a suite icon name")
    for n in sorted(apple_only & names):
        errors.append(f"{n}: listed in appleOnly but is a suite icon name")
    for n in sorted(apple_only - drawn):
        errors.append(f"{n}: listed in appleOnly but not drawn")
    aliases = data.get("aliases", {})
    for alias, target in aliases.items():
        if alias in drawn or target not in drawn:
            errors.append(f"aliases {alias}: must name a new name for a drawn icon")
    for symbol, target in data.get("sfSymbols", {}).items():
        if aliases.get(target, target) not in drawn:
            errors.append(f"sfSymbols {symbol}: maps to {target}, which is not drawn")
    for n in sorted(drawn & pending):
        errors.append(f"{n}: both drawn and pending")
    for name, e in data["icons"].items():
        paths = [("outline", e.get("outline", "")), ("small", e.get("small", "")), ("solid", e.get("solid", ""))]
        for key in ("fill", "smallFill"):
            if e.get(key):
                for part in ("solid", "cut", "hole", "line"):
                    paths.append((f"{key}.{part}", e[key].get(part, "")))
                unknown = set(e[key]) - set(FILL_PARTS)
                if unknown:
                    errors.append(f"{name}: unknown {key} parts {sorted(unknown)}")
        if not e.get("outline") and not e.get("dots") and not e.get("solid"):
            errors.append(f"{name}: empty outline")
        for label, d in paths:
            if not d:
                continue
            try:
                b = bbox(d)
            except Exception as exc:  # noqa: BLE001 - report every bad path
                errors.append(f"{name}.{label}: {exc}")
                continue
            if b and (b[0] < 1.5 or b[1] < 1.5 or b[2] > 22.5 or b[3] > 22.5):
                errors.append(f"{name}.{label}: outside the grid {tuple(round(v, 2) for v in b)}")
        if e.get("fill") and not e["fill"].get("solid"):
            errors.append(f"{name}: fill without solid")
        if e.get("status") not in ("redrawn", "kept"):
            errors.append(f"{name}: status must be redrawn or kept")
    return errors


class Svg:
    """Inline SVG for one icon variant; masks need document-unique ids."""

    counter = 0

    @classmethod
    def icon(cls, data, e, variant, weight, scale, side=None, colour="currentColor"):
        side = side or data["scales"][scale]["side"]
        sw = stroke_units(data, weight, scale)
        small = side <= 16
        rdot = lambda r: (r * sw / 1.8) if r else data["dotRadius"] * sw  # noqa: E731
        stroke_attr = (f'fill="none" stroke="{colour}" stroke-width="{sw:.3f}" '
                       f'stroke-linecap="round" stroke-linejoin="round"')
        body = []
        fill = (e.get("smallFill") if small and e.get("smallFill") else e.get("fill")) if variant == "fill" else None
        if fill:
            cls.counter += 1
            mid = f"m{cls.counter}"
            mask = ['<rect x="-2" y="-2" width="28" height="28" fill="#fff"/>']
            if fill.get("cut"):
                mask.append(f'<path d="{fill["cut"]}" fill="none" stroke="#000" stroke-width="{sw:.3f}" '
                            f'stroke-linecap="round" stroke-linejoin="round"/>')
            if fill.get("hole"):
                mask.append(f'<path d="{fill["hole"]}" fill="#000"/>')
            for x, y, r in parse_dots(fill.get("cutDots")):
                mask.append(f'<circle cx="{x}" cy="{y}" r="{rdot(r):.3f}" fill="#000"/>')
            body.append(f'<mask id="{mid}" maskUnits="userSpaceOnUse" x="-2" y="-2" width="28" height="28">'
                        + "".join(mask) + "</mask>")
            body.append(f'<path mask="url(#{mid})" d="{fill["solid"]}" fill="{colour}" fill-rule="evenodd" '
                        f'stroke="{colour}" stroke-width="{sw:.3f}" stroke-linejoin="round"/>')
            if fill.get("line"):
                body.append(f'<path d="{fill["line"]}" {stroke_attr}/>')
            for x, y, r in parse_dots(fill.get("dots")):
                body.append(f'<circle cx="{x}" cy="{y}" r="{rdot(r):.3f}" fill="{colour}"/>')
        else:
            if e.get("solid"):
                body.append(f'<path d="{e["solid"]}" fill="{colour}" stroke="{colour}" stroke-width="{sw:.3f}" '
                            f'stroke-linejoin="round"/>')
            d = e.get("small") if small and e.get("small") else e.get("outline")
            if d:
                body.append(f'<path d="{d}" {stroke_attr}/>')
            for x, y, r in parse_dots(e.get("dots")):
                body.append(f'<circle cx="{x}" cy="{y}" r="{rdot(r):.3f}" fill="{colour}"/>')
        return (f'<svg class="i" width="{side}" height="{side}" viewBox="0 0 24 24" '
                f'xmlns="http://www.w3.org/2000/svg">{"".join(body)}</svg>')

    @staticmethod
    def suite(suite, name, side, colour="currentColor", stroke=None):
        d = suite["icons"].get(name, "")  # Apple-only icons have no suite drawing
        prefix = suite.get("filledPrefix", "F:")
        if d.startswith(prefix):
            body = f'<path d="{d[len(prefix):]}" fill="{colour}" fill-rule="evenodd"/>'
        else:
            body = (f'<path d="{d}" fill="none" stroke="{colour}" stroke-width="{stroke or suite["stroke"]}" '
                    f'stroke-linecap="round" stroke-linejoin="round"/>')
        return (f'<svg class="i" width="{side}" height="{side}" viewBox="0 0 24 24" '
                f'xmlns="http://www.w3.org/2000/svg">{body}</svg>')


CSS = """
:root { color-scheme: light; --ink: #1d1d1f; --muted: #6e6e73; --line: #e5e5ea; --bg: #fff; --tint: #f5f5f7;
        --suite: #ff3b30; --over: #1d1d1fcc; }
:root.dark { color-scheme: dark; --ink: #f5f5f7; --muted: #98989d; --line: #38383a; --bg: #1e1e1e; --tint: #2c2c2e;
             --suite: #ff453a; --over: #f5f5f7cc; }
@media (prefers-color-scheme: dark) { :root:not(.light) { color-scheme: dark; --ink: #f5f5f7; --muted: #98989d;
  --line: #38383a; --bg: #1e1e1e; --tint: #2c2c2e; --suite: #ff453a; --over: #f5f5f7cc; } }
.theme { position: fixed; top: 12px; right: 16px; z-index: 5; font: inherit; padding: 4px 12px; border-radius: 6px;
         border: 1px solid var(--line); background: var(--tint); color: var(--ink); cursor: pointer; }
.tag.redrawn, .tag.kept { filter: saturate(.9); }
* { box-sizing: border-box; }
body { margin: 0; padding: 32px 40px 64px; font: 13px/1.4 -apple-system, BlinkMacSystemFont, "SF Pro Text", sans-serif;
       color: var(--ink); background: var(--bg); }
h1 { font: 600 26px/1.2 -apple-system, BlinkMacSystemFont, sans-serif; margin: 0 0 4px; }
h2 { font: 600 17px/1.3 -apple-system, BlinkMacSystemFont, sans-serif; margin: 36px 0 10px; }
p.lead { color: var(--muted); margin: 0 0 20px; max-width: 980px; }
table.w { border-collapse: collapse; margin: 6px 0 0; }
table.w td, table.w th { border: 1px solid var(--line); padding: 4px 10px; text-align: left; }
table.w th { background: var(--tint); font-weight: 600; }
.grid { border-collapse: collapse; width: 100%; }
.grid th { position: sticky; top: 0; background: var(--bg); font-weight: 600; font-size: 11px; color: var(--muted);
           text-align: center; padding: 6px 4px; border-bottom: 1px solid var(--line); z-index: 1; }
.grid td { border-bottom: 1px solid var(--line); padding: 8px 6px; text-align: center; vertical-align: middle; }
.grid td.n { text-align: left; white-space: nowrap; }
.grid td.n b { font-weight: 600; }
.grid td.n small { display: block; color: var(--muted); font-size: 11px; }
.grid td.sep { border-left: 1px solid var(--line); }
.grid td.chg { text-align: left; color: var(--muted); font-size: 11px; max-width: 220px; }
.tag { display: inline-block; font-size: 10px; padding: 0 5px; border-radius: 4px; margin-left: 4px; }
.tag.redrawn { background: #e3f0ff; color: #0a58ca; }
.tag.kept { background: #eef7ee; color: #2a7a2a; }
.overlay { position: relative; width: 72px; height: 72px; background: var(--tint); border-radius: 6px;
           display: inline-block; vertical-align: middle; }
.overlay svg { position: absolute; inset: 0; }
.txt { white-space: nowrap; text-align: left !important; }
.txt .menu { font-size: 13px; }
.txt .ios { font-size: 17px; display: block; margin-top: 4px; }
.txt .menu + .menu { margin-left: 10px; }
svg.i { overflow: visible; }
.on { color: #0a84ff; }
.align { display: flex; gap: 48px; align-items: flex-start; flex-wrap: wrap; }
.guide { position: relative; font-size: 64px; line-height: 1; padding: 24px 0 16px; white-space: nowrap; }
.guide .ln { position: absolute; left: 0; right: 0; height: 0; border-top: 1px dashed #ff3b30; }
.guide .ln.cap { border-color: #0a84ff; }
.guide .ln.mid { border-color: #34c759; }
.pend { display: grid; grid-template-columns: repeat(auto-fill, minmax(112px, 1fr)); gap: 6px; }
.pend div { background: var(--tint); border-radius: 6px; padding: 8px 6px; text-align: center; font-size: 11px;
            color: var(--muted); }
.pend svg { display: block; margin: 0 auto 4px; color: var(--ink); }
.pend.big { grid-template-columns: repeat(auto-fill, minmax(176px, 1fr)); }
.pend.big svg { display: inline-block; margin: 2px 5px 6px; }
.darkbox { background: #1e1e1e; color: #f5f5f7; border-radius: 8px; padding: 12px 16px; display: inline-block; }
"""

ALIGN_JS = """
// Theme: ?dark / ?light in the URL, or the button; otherwise the system setting.
(() => {
  const root = document.documentElement, q = location.search;
  if (q.includes('dark')) root.classList.add('dark');
  if (q.includes('light')) root.classList.add('light');
  document.querySelector('.theme').onclick = () => {
    const dark = root.classList.contains('dark') ||
      (!root.classList.contains('light') && matchMedia('(prefers-color-scheme: dark)').matches);
    root.classList.toggle('dark', !dark); root.classList.toggle('light', dark);
  };
})();
// Centre every inline icon on the cap-height middle of the font around it (APPLE-ICONS.md §6).
function capHeight(font) {
  const c = document.createElement('canvas').getContext('2d');
  c.font = font;
  return c.measureText('H').actualBoundingBoxAscent;
}
document.querySelectorAll('[data-align] svg.i').forEach(svg => {
  const cs = getComputedStyle(svg.parentElement);
  const cap = capHeight(cs.fontWeight + ' ' + cs.fontSize + ' ' + cs.fontFamily);
  const side = svg.getBoundingClientRect().height;
  svg.style.verticalAlign = ((cap - side) / 2) + 'px';
});
document.querySelectorAll('.guide').forEach(g => {
  const cs = getComputedStyle(g);
  const cap = capHeight(cs.fontWeight + ' ' + cs.fontSize + ' ' + cs.fontFamily);
  const probe = g.querySelector('.probe');
  const base = probe.offsetTop + probe.offsetHeight;   // baseline: bottom of a zero-height inline-block
  for (const [cls, y] of [['base', base], ['cap', base - cap], ['mid', base - cap / 2]]) {
    const l = document.createElement('div'); l.className = 'ln ' + cls; l.style.top = y + 'px'; g.appendChild(l);
  }
});
"""


def page(data, suite, usage):
    S = Svg
    out = ["<!DOCTYPE html>", '<html lang="en"><head><meta charset="utf-8">',
           "<title>OFF42 Apple icon set — preview</title>", f"<style>{CSS}</style></head><body>"]
    drawn = data["icons"]
    redrawn = sum(1 for e in drawn.values() if e["status"] == "redrawn")
    fills = sum(1 for e in drawn.values() if e.get("fill"))
    out.append('<button class="theme">Light / Dark</button><h1>OFF42 Apple icon set</h1>')
    out.append(f'<p class="lead">Derived from the suite set (<code>suite-icons.json</code>, {len(suite["icons"])} icons). '
               f"{len(drawn)} icons in this batch ({redrawn} with Apple geometry changes, "
               f"{len(drawn) - redrawn} kept as drawn and fitted with Apple weights and fills; {fills} have a fill "
               f'variant). {len(data["pending"])} pending (still drawn from the suite set). Rules: '
               f"<code>design/icons/APPLE-ICONS.md</code>. Generated by <code>scripts/apple-icons.py</code>; "
               f"do not edit.</p>")

    out.append("<h2>Strokes (points on screen → grid units)</h2><table class='w'><tr><th>scale</th><th>side</th>"
               "<th>text</th>" + "".join(f"<th>{w}</th>" for w in WEIGHTS) + "</tr>")
    for sc, v in data["scales"].items():
        out.append(f"<tr><td>{sc}</td><td>{v['side']} pt</td><td>{v['text']} pt</td>" + "".join(
            f"<td>{data['weights'][w][sc]} pt = {stroke_units(data, w, sc):.3f} u</td>" for w in WEIGHTS) + "</tr>")
    out.append(f"<tr><td>suite</td><td>any</td><td>—</td><td colspan=3>{suite['stroke']} u at every size "
               f"(1.2 pt at 18 pt)</td></tr></table>")

    # Alignment guides: icon box centred on the cap-height middle.
    sample = ["file", "checkCircle", "warn", "folder", "plus", "search"]
    out.append("<h2>Alignment to text</h2><p class='lead'>Red: baseline, blue: cap height, green: cap middle. "
               "Each icon box is centred on the green line (the 64 pt row uses a 72 pt icon box at the iOS stroke).</p>")
    out.append('<div class="guide" data-align>H<span class="probe" style="display:inline-block;height:0"></span>'
               + "".join(S.icon(data, drawn[n], "outline", "regular", "ios", side=72) for n in sample)
               + "xg " + "".join(S.icon(data, drawn[n], "fill", "regular", "ios", side=72) for n in sample[:4])
               + "</div>")
    out.append('<div class="align">')
    for w in WEIGHTS:
        fw = {"light": 300, "regular": 400, "semibold": 600}[w]
        out.append(f'<div data-align style="font-weight:{fw}"><div class="txt"><span class="menu">'
                   f'{S.icon(data, drawn["file"], "outline", w, "menu")} New Document</span>'
                   f'<span class="menu">{S.icon(data, drawn["trash"], "outline", w, "menu")} Delete</span>'
                   f'<span class="ios">{S.icon(data, drawn["share"], "outline", w, "ios")} Share '
                   f'{S.icon(data, drawn["comment"], "fill", w, "ios")} Comments</span></div>'
                   f'<small style="color:var(--muted)">{w}: 13 pt + 16 pt icons, 17 pt + 22 pt icons</small></div>')
    out.append(f'<div class="darkbox" data-align><span class="menu">{S.icon(data, drawn["folder"], "outline", "regular", "menu")} '
               f'Open Recent</span> &nbsp; <span class="menu on">{S.icon(data, drawn["star"], "fill", "regular", "menu")} '
               f"Favourite</span><br><small style='opacity:.6'>dark, accent “on” state uses the fill</small></div>")
    out.append("</div>")

    out.append("<h2>Overview — suite 1.6 · Apple outline · Apple fill (regular, toolbar stroke, 40 pt)</h2><div class='pend big'>")
    for name, e in drawn.items():
        out.append("<div>" + S.suite(suite, name, 40) + S.icon(data, e, "outline", "regular", "toolbar", side=40)
                   + (S.icon(data, e, "fill", "regular", "toolbar", side=40) if e.get("fill") else "")
                   + f"<br>{html.escape(name)}</div>")
    out.append("</div>")
    out.append("<h2>Icons</h2>")
    head = (["Icon", "Suite 18"] + [f"Outline {w[0].upper()}" for w in WEIGHTS] + [f"Fill {w[0].upper()}" for w in WEIGHTS]
            + ["16 / 18 / 22", "Suite (red) / Apple ×4", "Fill ×4", "In text (menu 13 pt · iOS 17 pt)", "Change"])
    out.append('<table class="grid"><tr>' + "".join(f"<th>{h}</th>" for h in head) + "</tr>")
    for name, e in drawn.items():
        uses = usage.get(name)
        cells = [f'<td class="n"><b>{html.escape(name)}</b><span class="tag {e["status"]}">{e["status"]}</span>'
                 f'<small>{uses} uses</small></td>' if uses else
                 f'<td class="n"><b>{html.escape(name)}</b><span class="tag {e["status"]}">{e["status"]}</span></td>',
                 f"<td>{S.suite(suite, name, 18)}</td>"]
        for i, w in enumerate(WEIGHTS):
            cells.append(f'<td{" class=sep" if i == 0 else ""}>{S.icon(data, e, "outline", w, "toolbar")}</td>')
        for i, w in enumerate(WEIGHTS):
            cells.append(f'<td{" class=sep" if i == 0 else ""}>' +
                         (S.icon(data, e, "fill", w, "toolbar") if e.get("fill") else '<span style="color:#c7c7cc">—</span>')
                         + "</td>")
        cells.append('<td class="sep" style="white-space:nowrap">' + " ".join(
            S.icon(data, e, "outline", "regular", sc) for sc in ("menu", "toolbar", "ios")) + "</td>")
        cells.append('<td><span class="overlay">' + "<span style='color:var(--suite)'>" + S.suite(suite, name, 72, stroke=1.6) + "</span>"
                     + "<span style='color:var(--over)'>" + S.icon(data, e, "outline", "regular", "toolbar", side=72) + "</span>" + "</span></td>")
        cells.append('<td><span class="overlay">' + (S.icon(data, e, "fill", "regular", "toolbar", side=72)
                     if e.get("fill") else "") + "</span></td>")
        label = re.sub(r"(?<!^)([A-Z])", r" \1", name).capitalize()
        cells.append(f'<td class="txt" data-align><span class="menu">{S.icon(data, e, "outline", "regular", "menu")} {label}</span>'
                     f'<span class="menu">{S.icon(data, e, "outline", "semibold", "menu")} <b>{label}</b></span>'
                     f'<span class="ios">{S.icon(data, e, "outline", "regular", "ios")} {label} '
                     + (S.icon(data, e, "fill", "regular", "ios") if e.get("fill") else "") + "</span></td>")
        cells.append(f'<td class="chg">{html.escape(e.get("change", ""))}</td>')
        out.append("<tr>" + "".join(cells) + "</tr>")
    out.append("</table>")

    if data["pending"]:
        out.append(f"<h2>Pending — not redrawn yet ({len(data['pending'])})</h2><p class='lead'>Apple code keeps the "
               "suite drawing for these. Shown in the suite drawing at 18 pt.</p><div class='pend'>")
        for name in data["pending"]:
            out.append(f"<div>{S.suite(suite, name, 18)}{html.escape(name)}</div>")
        out.append("</div>")
    out.append(f"<script>{ALIGN_JS}</script></body></html>")
    return "\n".join(out)


def usage_counts(data, suite):
    """How often Apple code names each icon (SF names via sfSymbols, or suite names), for ordering the sheet."""
    sf, icons, aliases = suite["sfSymbols"], suite["icons"], suite.get("aliases", {})
    counts = {}
    for f in list((ROOT / "Sources").rglob("*.swift")) + list((ROOT / "ios").rglob("*.swift")):
        if f.name in ("SuiteIconData.swift",):
            continue
        t = f.read_text(encoding="utf-8", errors="ignore")
        for m in re.finditer(r'"([a-z0-9][a-zA-Z0-9.]*)"', t):
            s = m.group(1)
            if "." not in s and not re.search(r"suite|ystemName|ymbol|icon|Icon|image|Image|glyph",
                                              t[max(0, m.start() - 60):m.start()]):
                continue
            base = re.sub(r"\.(fill|filled)$", "", s)
            target = sf.get(s) or sf.get(base) or (base if base in icons else None) or aliases.get(base)
            if target:
                counts[target] = counts.get(target, 0) + 1
    return counts


def main():
    data, suite = load()
    errors = check(data, suite)
    for e in errors:
        print("error:", e)
    if errors:
        return 1
    drawn = data["icons"]
    print(f"{len(drawn)} drawn ({sum(e['status'] == 'redrawn' for e in drawn.values())} redrawn), "
          f"{len(data['pending'])} pending, {sum(1 for e in drawn.values() if e.get('fill'))} with fill — ok")
    if "--check" in sys.argv:
        return 0
    PREVIEW.write_text(page(data, suite, usage_counts(data, suite)), encoding="utf-8")
    print("wrote", PREVIEW.relative_to(ROOT))
    if "--png" in sys.argv:
        chrome = shutil.which("google-chrome") or "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
        if not Path(chrome).exists():
            print("no Chrome: PNG skipped")
            return 0
        # Measured 2026-12-19 at 1600 px wide; keep a margin rather than cut the sheet.
        # (21845 px for 209 icons, nothing pending.)
        height = 900 + 90 * -(-len(drawn) // 8) + 90 * len(drawn) + 62 * -(-len(data["pending"]) // 12)
        subprocess.run([chrome, "--headless=new", "--disable-gpu", "--hide-scrollbars", "--force-device-scale-factor=2",
                        f"--window-size=1600,{height}", f"--screenshot={PNG}", PREVIEW.as_uri()],
                       check=True, capture_output=True, timeout=120)
        print("wrote", PNG.relative_to(ROOT))
    return 0


if __name__ == "__main__":
    sys.exit(main())
