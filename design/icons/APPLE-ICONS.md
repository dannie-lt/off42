# OFF42 Apple icon set — rules

Status: complete set (209 suite names + 10 Apple-only icons, listed in `appleOnly`) 2026-12-19; drawn by the Mac apps through `Sources/Shared/AppleIconData.swift`. Source: `design/icons/apple-icons.json`. Preview: `design/icons/apple-preview.html`
(regenerate with `python3 scripts/apple-icons.py`; `--png` also writes `apple-preview.png`). The sheet follows the
system light/dark setting and has a Light / Dark button.

OFF42 has two interface icon sets. The suite set (`suite-icons.json`) belongs to the cross-platform system (Windows,
Linux, Android, web). This set belongs to the Apple system (macOS, iOS, iPadOS). It is **derived from the suite set**:
the same names, the same metaphors and, wherever possible, the same coordinates, so an icon is recognisably the same
drawing on every platform. What changes is how it is fitted to Apple text and controls: stroke weight and optical
size like SF Symbols, outline and fill variants, alignment to the cap height of SF Pro, margins and optical
compensation. **No SF Symbol is used, traced or copied.** Where an Apple convention exists (e.g. a `.fill` variant
knocks inner marks out of a solid shape) we follow the convention, never the drawing.

Each icon is marked `redrawn` (geometry changed for Apple) or `kept` (the suite geometry already fits; it gets Apple
weights and, where it makes sense, a fill). A name not yet drawn would be listed in `pending`; the list is empty.

## 1. Grid and live area

- 24 × 24 design grid, y down, same coordinate space as the suite set. Path data is SVG, as in the suite JSON.
- Live area 3 … 21 (18 units). Nothing but optical overshoot crosses it; nothing crosses 2 … 22.
- Reference shapes (all centred on 12, 12):
  - square container 16 × 16 (4 … 20); wide container 18 × 16 (3 … 21 × 4 … 20); tall sheet 12–13 × 18 (3 … 21);
  - circle container: diameter 17.2–17.4 (r 8.6–8.7) — **8 % larger than the square** it stands next to, because a
    circle of the same size reads smaller;
  - free circle (the shape icon): r 8.1 against the 15-unit square shape;
  - triangle: base 19.2, apex 0.8 above the square's top edge, corners rounded r 1.8 (the rounding takes the apex
    back down to the square's optical top);
  - orthogonal cross/plus 15 units; a diagonal cross 11 × 11 (its arms are √2 longer, so it is drawn smaller);
  - chevrons 13 × 6.5, centred on the chevron's middle, not on its tip.
- Corner radius by container size: 2.5 when the longer side is ≥ 17 units and the shorter ≥ 10; 2 when the longer
  side is ≥ 12; otherwise 1.5; never more than a third of the shorter side (an archive lid 4 units high gets 1.3).
  Shapes that were drawn with a larger radius on purpose (the inspector/sidebar window, r 3) keep it. Apple icons have
  **no sharp container corners**; sharp corners stay only where they carry meaning: table cells, rows and columns
  (`sheet`, `merge`, `insert/deleteColumn`, `insert/deleteRow`, `border*`) and crop marks.
- Round caps and round joins everywhere, as in the suite set.

## 2. Weights

Three weights, matched to SF Pro text weights of the text the icon stands next to: **light**, **regular**
(default) and **semibold** (bold contexts, selected toolbar states, iOS tab bar). Weight changes only the stroke;
the drawing and the outer silhouette stay. Strokes are defined in points on screen and converted to grid units for
each scale (`units = points × 24 / side`):

| scale | side | text next to it | light | regular | semibold |
|---|---|---|---|---|---|
| `menu` (menus, sidebars, inspector rows, strip) | 16 pt | 13 pt | 1.00 pt = 1.50 u | 1.25 pt = 1.875 u | 1.55 pt = 2.325 u |
| `toolbar` (macOS window toolbar, tool strip buttons) | 18 pt | 13 pt | 1.10 pt = 1.467 u | 1.35 pt = 1.80 u | 1.65 pt = 2.20 u |
| `ios` (iOS / iPadOS bars, lists, buttons) | 22 pt | 17 pt | 1.30 pt = 1.418 u | 1.60 pt = 1.745 u | 1.95 pt = 2.127 u |

The suite set draws 1.6 u at every size (1.2 pt at 18 pt). Apple regular is a little heavier, as Apple's own
interface glyphs are next to SF Pro Regular; light comes close to the suite drawing.

Weights are not interpolated with thinner strokes at a larger side: a smaller side always gets proportionally
heavier units (optical size). iOS sizes follow Dynamic Type: the side scales with the body text style, the weight
row stays the same.

## 3. Optical sizes

- Three scales: `menu` 16, `toolbar` 18, `ios` 22. Below 16 pt use `menu`; at 28 pt and above (empty states) use the
  `ios` stroke in points (lighter in units).
- An icon may carry `small`: a simplified outline used at sides ≤ 16 pt when the regular drawing clogs (fewer
  serrations, wider gaps). It keeps the same silhouette and metaphor.
- An icon may carry a per-weight override (`outline.semibold`, …) when a heavier stroke closes a counter. None is
  needed so far.
- Minimum clear gap between two parallel strokes at semibold, menu size: 1.5 u (1 pt).

## 4. Outline and fill

Each icon has `outline` and, **where a filled version makes sense**, `fill`. A fill makes sense for closed objects
(document, folder, bubble, badge, lens, lock body, shapes). It does not for pure strokes: arrows, chevrons, plus,
cross, check, text-alignment lines, letters, numerals — those have `"fill": null`, and a `.fill` request draws the
outline.

A fill variant is described in parts, drawn in this order:

1. `solid` — closed shapes, filled **and** stroked at the current weight, so the filled silhouette has the same outer
   edge as the outline variant (no jump when a toggle turns on);
2. `cut` — strokes knocked out of the solid at the current weight (inner marks: a check in a seal, lines of a table,
   the fold of a sheet); `hole` — closed areas knocked out (the sun of a picture, the paper slot of a printer);
   `cutDots` — dots knocked out;
3. `line` — strokes drawn normally after the knock-out (parts that stay outlined: a pen's handle, the back sheet of
   a duplicate, a printer's top sheet);
4. `dots` — filled dots.

Renderers: SVG uses a mask for steps 2; CoreGraphics draws step 1, then step 2 with `.clear` blend mode in a
transparency layer, then steps 3–4 with `.normal`. Knock-outs never touch `line` or `dots`.

An icon that is solid by nature (`redact`) has no `fill` and a top-level `solid` instead: closed shapes drawn filled
and stroked at the current weight, so even a solid bar follows the weight.

## 5. Dots

The suite set draws a dot as a zero-length round-capped stroke (`h.01`). Here dots are a separate list, `dots:
"x,y x,y[,r]"`, drawn as filled circles. Default radius = 0.68 × current stroke, so a dot is 1.36 strokes wide —
dots next to lines look too small when they are only one stroke wide. An explicit `r` is the regular-weight radius
at the toolbar scale and scales with the stroke (`r × stroke / 1.8`), so `more` gets heavier dots at semibold.

## 6. Alignment to text

Icons sit next to SF Pro the way Apple glyphs do: **the icon box is centred vertically on the middle of the cap
height** of the adjacent font, not on the x-height and not on the baseline.

- SF Pro cap height = 0.705 em. For a text attachment or a custom label:
  `bounds = CGRect(x: 0, y: (font.capHeight − side) / 2, width: side, height: side)` (AppKit/UIKit y up).
  CSS: `vertical-align: (capHeight − side) / 2 px`.
- With the centre on the cap middle, the reference square (4 … 20) is 1.16 × cap height at menu size and overhangs the
  baseline and the cap line equally (about 0.75 pt at 13 pt). Flat-bottomed icons therefore do **not** sit on the
  baseline; they hang slightly below it, as Apple glyphs do.
- Horizontal: the side bearing is the empty band of the 24 grid (3 u = 2 pt at 16 pt). A label leaves 4 pt (menu)
  or 6 pt (iOS) between the icon box and the text.
- Optical horizontal centring: forward-pointing shapes (play triangle, forward chevron) are centred on their area,
  not on their bounding box; when such icons are added they carry the shift in the drawing.

## 7. Colour and states

Unchanged from the suite rules: template images in the text colour; accent only for an "on" state (and then the
fill variant, if the icon has one, as Apple toolbars do); disabled 35 %. No multicolour or hierarchical rendering in
this version.

## 8. Source format (`apple-icons.json`)

```json
{
  "grid": 24, "derivedFrom": "suite-icons.json",
  "scales": { "menu": { "side": 16, "text": 13 }, ... },
  "weights": { "light": { "menu": 1.0, "toolbar": 1.1, "ios": 1.3 }, ... },   // points
  "icons": {
    "trash": {
      "outline": "M3.5 6.5h17 …",
      "fill": { "solid": "…", "cut": "M10 10.5v6.5 …", "line": "M3.5 6.5h17 …" },
      "dots": "12,17",          // optional, outline variant
      "small": "…",             // optional optical simplification, ≤ 16 pt
      "change": "what differs from the suite drawing"
    },
    "plus": { "outline": "M12 4.5v15 M4.5 12h15", "fill": null }
  },
  "pending": []   // names not drawn yet: Apple code would keep the suite drawing for them
}
```

Aliases and the SF-name → icon map stay in `suite-icons.json` (one list for both sets), with three Apple-side
additions (2026-12-19): `appleOnly` lists icons the Apple set draws before the suite set has them (handset, hangUp,
video, inbox, send, reply, forward, replyAll, percent, currency); `sfSymbols` maps SF names to Apple icons and is
consulted before the suite map (e.g. "phone" → handset, "iphone" → smartphone, "video" → video, "tray" → inbox);
`aliases` gives an Apple icon a second name (`smartphone` → `phone`) so a mapped name never maps again to another
icon. Every name in the suite set is either in `icons` or in `pending`, `status` is `redrawn` or `kept`; `scripts/apple-icons.py` checks this, parses every path with the suite
normaliser and checks the grid bounds.

## 9. Integration (not done yet)

A later step teaches `scripts/gen-icons.py` to emit `AppleIconData.swift` for `Sources/Shared` and `ios/OFF42`, and
`NSImage.suite` / `Image(suite:)` to take a weight and scale (`.menu` 16, `.toolbar` 18, `.ios` 22), use the Apple
drawing when one exists, and fall back to the suite drawing for `pending` names. Until then nothing in the apps
changes.

## 10. Owner decisions — 2026-12-19

The owner accepted the drawings as they are on these points:

- Border icons (`border*`) keep dots at 1.36 × stroke, as in rule 5.
- Table icons keep square corners, because they show cell borders. These icons are `sheet`, `merge`, the row and
  column insert and delete icons, and `border*`.
- In the `shapes` fill, only the square is filled and the circle stays an outline behind it.
- `play` is shifted 0.8 units left, between its centroid and the frame centre.
- Where an icon has several objects, the fill goes to the main one:
  - `sendBack`: the back object;
  - `fillColor`: the paint;
  - `opacity`: the lower half of the drop;
  - `layers`: the top layer;
  - `pageSearch` and `pageLock`: the magnifier and the lock.
