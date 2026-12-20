#!/usr/bin/env python3
"""Generates the Android design canvas (OFF42 cross-platform system, Android edition).

Writes design/android/project/*.dc.html and canvas.json; app icons are the canvas assets (/_blob ids in BLOB)."""
import json, re, datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parent
P = ROOT / "project"
I = dict(re.findall(r'"(\w+)": "([^"]*)"', (ROOT.parent.parent / "web/src/icons.generated.ts").read_text()))
I.update({
    "mic": "M12 3a3 3 0 0 1 3 3v6a3 3 0 0 1-6 0V6a3 3 0 0 1 3-3z M5 11a7 7 0 0 0 14 0 M12 18v3",
    "video": "M3 7h12a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1V8a1 1 0 0 1 1-1z M16 10.5 21 8v8l-5-2.5",
    "send": "M4 12 20 4l-4 16-4-7z M12 13l8-9",
    "reply": "M10 8 5 12l5 4 M5 12h9a5 5 0 0 1 5 5v1",
    "inbox": "M4 13l2.5-8h11L20 13v6H4z M4 13h5l1 2h4l1-2h5",
    "hangup": "M3 14c5-4.5 13-4.5 18 0l-2.2 2.6-3.3-1.5V12.5c-2.3-.8-4.7-.8-7 0v2.6l-3.3 1.5z",
    "keyboard": "M3 6h18v12H3z M7 10h.01 M11 10h.01 M15 10h.01 M7 14h10",
})
BLOB = {"doc": "579dc5955ccbf7989071854abde80415", "xls": "bcdc2127f5a3efdb4f9e3a9f161152ad",
        "ppt": "0d83308e6c7dd6050f7c16ead834d48b", "pdf": "b6bde99065e230c79fec978dac7c2add",
        "img": "00c94e7bbcb61951385f1d4ad270d232", "scn": "a63cd25b40438e0f91c9beac6b1fcf1d",
        "lbl": "ac0927dc959e8d3e652e1eb905743288", "eml": "443102fb275a5743fc3253d2a295eed3",
        "com": "e4a5442dac39d77949d2a052f3b0fc1b", "cal": "b8990c09124e1c3c25abb7d556458643",
        "not": "e917e735321665741cae9fd2fbd220b7"}
# Each app: accent (icons' darker end), soft container, on-container text. Shared hues across both systems.
APPS = {
    "doc": ("DOC42", "#1659D6", "#D6E3FB", "#0B2F6B"), "xls": ("XLS42", "#0E8A4A", "#CDEBD9", "#073D21"),
    "ppt": ("PPT42", "#E5671A", "#FBDDC9", "#5C2606"), "pdf": ("PDF42", "#D81E35", "#F8D3D8", "#5E0A15"),
    "img": ("IMG42", "#6A2BD9", "#E2D5F8", "#2C0F66"), "scn": ("SCN42", "#0F7C86", "#CBE9EC", "#053A3F"),
    "lbl": ("LBL42", "#E2522C", "#F9D8CE", "#5A1C0B"), "eml": ("EML42", "#2563EB", "#D7E3FC", "#0C2A66"),
    "com": ("COM42", "#5B53F0", "#DEDCFC", "#211C6B"), "cal": ("CAL42", "#E11D48", "#F9D2DB", "#5C0A1C"),
    "not": ("NOT42", "#D97706", "#F8E2C2", "#5A3102"),
}


def ic(name, size=24, color="currentColor", sw=1.6):
    v = I[name]
    parts = re.split(r"\s*(?=F:)", v)
    out = []
    for p in parts:
        if not p:
            continue
        if p.startswith("F:"):
            out.append(f'<path d="{p[2:]}" fill="{color}" stroke="none"></path>')
        else:
            out.append(f'<path d="{p}"></path>')
    return (f'<svg width="{size}" height="{size}" viewBox="0 0 24 24" fill="none" stroke="{color}" stroke-width="{sw}" '
            f'stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">{"".join(out)}</svg>')


def ib(name, label, extra="", size=24):
    return f'<button class="ib" aria-label="{label}" style="{extra}">{ic(name, size)}</button>'


def logo(app, size=28, radius=7):
    return f'<img src="/_blob/{BLOB[app]}" alt="" style="width:{size}px;height:{size}px;border-radius:{radius}px;display:block">'


def appvars(app):
    _, a, s, o = APPS[app]
    return f"--app:{a};--soft:{s};--on:{o};"


CSS = """<link rel="preconnect" href="https://fonts.googleapis.com">
<link href="https://fonts.googleapis.com/css2?family=Roboto:wght@400;500;700&family=Roboto+Mono&display=swap" rel="stylesheet">
<style>
body{margin:0}
.r{font-family:Roboto,system-ui,sans-serif;color:#1d1d1f;-webkit-font-smoothing:antialiased}
.r button{font:inherit;color:inherit;border:0;background:none;padding:0;cursor:pointer}
.r .ib{width:48px;height:48px;border-radius:50%;display:inline-flex;align-items:center;justify-content:center;color:#3a3a3c;flex:none}
.r .chip{height:32px;padding:0 12px;border-radius:8px;border:1px solid #d2d2d7!important;display:inline-flex;align-items:center;gap:6px;font-size:14px;font-weight:500;white-space:nowrap;flex:none}
.r .on{background:var(--soft)!important;color:var(--on)!important;border-color:transparent!important}
.r .pill{height:40px;padding:0 20px 0 16px;border-radius:20px;display:inline-flex;align-items:center;gap:8px;font-size:14px;font-weight:500;background:var(--soft)!important;color:var(--on)!important}
.r .grp{display:inline-flex;align-items:center;gap:2px;padding:3px 4px;border-radius:8px;background:rgba(0,0,0,.045);box-shadow:inset 0 0 0 1px rgba(0,0,0,.08);flex:none}
.dk .ib{color:#d8d8dc}
.r .tb{width:40px;height:36px;border-radius:6px;display:inline-flex;align-items:center;justify-content:center;color:#3a3a3c}
.lab{font-size:12px;font-weight:500;color:#6e6e73;letter-spacing:.2px}
.snack{background:#30333a;color:#f1f3f4;border-radius:8px;padding:0 8px 0 16px;height:48px;display:flex;align-items:center;justify-content:space-between;font-size:14px;box-shadow:0 2px 6px rgba(0,0,0,.15),0 8px 24px rgba(0,0,0,.12)}
.nav{display:flex;justify-content:space-around;align-items:flex-start;height:80px;padding-top:12px;box-sizing:border-box;background:#f6f6f7;border-top:1px solid #e2e2e5}
.ni{display:flex;flex-direction:column;align-items:center;gap:4px;font-size:12px;font-weight:500;color:#3a3a3c;width:72px}
.nb{width:56px;height:32px;display:flex;align-items:center;justify-content:center}
.ni.sel{color:var(--app);font-weight:700}
.ni.sel .nb{color:var(--app)}
</style>"""


def page(title, body, w, h, lang="ru"):
    return f"""<!doctype html>
<html lang="{lang}">
<head>
<meta charset="utf-8">
<title>{title}</title>
<script src="./support.js"></script>
</head>
<body>
<x-dc>
<helmet>
{CSS}
</helmet>
{body}
</x-dc>
<script type="text/x-dc" data-dc-script data-props='{{"$preview":{{"width":{w},"height":{h}}}}}'>
class Component extends DCLogic {{
renderVals() {{ return {{}}; }}
}}
</script>
</body>
</html>
"""


PW, PH = 412, 915


def phone(app, inner, dark=False):
    bg = "#121214" if dark else "#ffffff"
    col = "#f2f2f4" if dark else "#1d1d1f"
    return (f'<div class="r{" dk" if dark else ""}" style="{appvars(app)}width:{PW}px;height:{PH}px;background:{bg};color:{col};position:relative;'
            f'overflow:hidden;display:flex;flex-direction:column;box-sizing:border-box;padding-top:24px">{inner}</div>')


def appbar(app, title, sub="", right="", back=True, dark=False):
    lead = ib("back", "Назад") if back else f'<button class="ib" aria-label="Приложения OFF42">{logo(app, 28)}</button>'
    subh = f'<div style="font-size:12px;color:{"#a1a1a6" if dark else "#6e6e73"}">{sub}</div>' if sub else ""
    return (f'<div style="height:64px;display:flex;align-items:center;padding:0 4px;gap:2px;flex:none">{lead}'
            f'<div style="flex:1;min-width:0;padding-left:4px"><div style="font-size:18px;font-weight:500;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{title}</div>{subh}</div>'
            f'{right}</div>')


def strip(groups, bg="#f6f6f7", border="#e2e2e5"):
    gs = "".join(f'<div class="grp">{"".join(g)}</div>' for g in groups)
    return (f'<div style="display:flex;gap:8px;padding:8px 12px;overflow:hidden;background:{bg};border-bottom:1px solid {border};flex:none">{gs}</div>')


def tb(name, label, on=False):
    st = "background:var(--soft);color:var(--app)" if on else ""
    return f'<button class="tb" aria-label="{label}" style="{st}">{ic(name, 20)}</button>'


def snack(text, action):
    return (f'<div class="snack" style="position:absolute;left:12px;right:12px;bottom:96px"><span>{text}</span>'
            f'<button style="color:#8ab4f8!important;font-weight:500;padding:0 12px;height:40px">{action}</button></div>')


# ---------------------------------------------------------------------------------------------------------------
# Main: the design system board.
def swatch(hexv, name, note, dark=False):
    fg = "#fff" if dark else "#1d1d1f"
    return (f'<div style="display:flex;flex-direction:column;gap:6px;width:150px"><div style="height:56px;border-radius:12px;background:{hexv};'
            f'box-shadow:inset 0 0 0 1px rgba(0,0,0,.08)"></div><div style="font-size:13px;font-weight:500">{name}</div>'
            f'<div style="font-size:12px;color:#6e6e73;font-family:Roboto Mono,monospace">{note}</div></div>')


def section(title, lead, inner):
    return (f'<section style="display:flex;flex-direction:column;gap:16px;padding:40px 0;border-top:1px solid #e2e2e5">'
            f'<div style="display:flex;gap:48px;flex-wrap:wrap"><h2 style="margin:0;font-size:24px;font-weight:500;width:260px;flex:none">{title}</h2>'
            f'<p style="margin:0;font-size:15px;line-height:22px;color:#3a3a3c;flex:1 1 480px;max-width:760px">{lead}</p></div>'
            f'<div style="display:flex;flex-wrap:wrap;gap:24px;align-items:flex-start">{inner}</div></section>')


def main():
    apps = "".join(
        f'<div style="display:flex;align-items:center;gap:10px;width:200px">{logo(k, 36, 9)}<div><div style="font-size:14px;font-weight:500">{n}</div>'
        f'<div style="font-size:12px;color:#6e6e73;font-family:Roboto Mono,monospace">{a}</div></div>'
        f'<div style="margin-left:auto;display:flex;gap:4px"><div style="width:18px;height:18px;border-radius:9px;background:{a}"></div>'
        f'<div style="width:18px;height:18px;border-radius:9px;background:{s}"></div></div></div>'
        for k, (n, a, s, o) in APPS.items())
    neutrals = "".join(swatch(*x) for x in [
        ("#ffffff", "bg / paper", "#FFFFFF"), ("#f6f6f7", "chrome", "#F6F6F7 · бары"), ("#f2f2f4", "strip", "#F2F2F4"),
        ("#eef1f5", "field", "#EEF1F5 · поиск, поля"), ("#e2e2e5", "line", "#E2E2E5"), ("#6e6e73", "muted", "#6E6E73"),
        ("#1d1d1f", "text", "#1D1D1F"), ("#30333a", "snack", "#30333A")])
    darks = "".join(swatch(*x, dark=True) for x in [
        ("#1f1f21", "bg", "#1F1F21"), ("#262628", "chrome", "#262628"), ("#2c2c2e", "surface", "#2C2C2E"),
        ("#2f2f32", "field", "#2F2F32"), ("#3a3a3d", "line", "#3A3A3D"), ("#a1a1a6", "muted", "#A1A1A6")])
    type_rows = "".join(
        f'<div style="display:flex;align-items:baseline;gap:24px;padding:10px 0;border-bottom:1px solid #eeeef0;width:100%">'
        f'<div style="width:170px;flex:none;font-size:12px;color:#6e6e73;font-family:Roboto Mono,monospace">{t}</div>'
        f'<div style="font-size:{sz}px;line-height:{lh}px;font-weight:{wt}">{ex}</div></div>'
        for t, sz, lh, wt, ex in [
            ("Headline · 28/36 400", 28, 36, 400, "Документы"), ("Title · 22/28 400", 22, 28, 400, "Договор поставки №17"),
            ("Title S · 18/24 500", 18, 24, 500, "Панель приложения"), ("Body · 16/24 400", 16, 24, 400, "Основной текст списков и диалогов"),
            ("Body S · 14/20 400", 14, 20, 400, "Вторая строка, время, размер файла"), ("Label · 14/20 500", 14, 20, 500, "Кнопки и чипы"),
            ("Label S · 12/16 500", 12, 16, 500, "Подписи нижней навигации и инструментов")])
    shapes = "".join(
        f'<div style="display:flex;flex-direction:column;gap:8px;align-items:center;width:120px"><div style="width:96px;height:56px;background:#d6e3fb;border-radius:{r}"></div>'
        f'<div style="font-size:13px;font-weight:500">{n}</div><div style="font-size:12px;color:#6e6e73;text-align:center">{u}</div></div>'
        for r, n, u in [("28px", "Капсула", "только кнопки действий и поиск"), ("8px", "8 dp", "чипы, переключатели, группы панели, меню"),
                        ("12px", "12 dp", "карточки, миниатюры, снекбар 8"), ("20px 20px 0 0", "20 dp сверху", "нижние листы"),
                        ("20px", "20 dp", "диалоги"), ("6px", "6 dp", "поля ввода, инструмент")])
    comps = f"""
<div style="{appvars('doc')}display:flex;flex-direction:column;gap:14px;width:300px">
 <div class="lab">КНОПКИ</div>
 <div style="display:flex;gap:10px;flex-wrap:wrap"><button class="pill">{ic('plus',20)}Новый документ</button>
 <button class="pill" style="background:transparent!important;color:#1d1d1f!important;box-shadow:inset 0 0 0 1px #d2d2d7">{ic('open',20)}Открыть…</button>
 <button class="pill" style="background:transparent!important;color:var(--app)!important;padding:0 12px">Отмена</button></div>
 <div class="lab">ЧИПЫ ФИЛЬТРА</div>
 <div style="display:flex;gap:8px;flex-wrap:wrap"><button class="chip on">{ic('check',18)}Все</button><button class="chip">Word</button><button class="chip">PDF</button><button class="chip">Таблицы</button></div>
 <div class="lab">ПОИСК</div>
 <div style="height:48px;border-radius:24px;background:#eef1f5;display:flex;align-items:center;gap:12px;padding:0 16px;color:#6e6e73;font-size:16px">{ic('search',22)}Поиск по имени и тексту</div>
 <div class="lab">ПОЛЕ</div>
 <label style="display:flex;flex-direction:column;gap:4px;font-size:12px;color:#6e6e73">Имя файла<input value="Договор поставки" style="height:44px;border:1px solid #d2d2d7;border-radius:6px;padding:0 12px;font:16px Roboto,sans-serif;color:#1d1d1f"></label>
</div>
<div style="{appvars('doc')}display:flex;flex-direction:column;gap:14px;width:360px">
 <div class="lab">ПАНЕЛЬ ИНСТРУМЕНТОВ (как в веб-наборе)</div>
 <div style="display:flex;gap:8px;flex-wrap:wrap">{''.join(f'<div class="grp">{g}</div>' for g in [tb('bold','Жирный',True)+tb('italic','Курсив')+tb('underline','Подчёркнутый'), tb('alignLeft','Влево')+tb('bulletList','Список'), tb('textColor','Цвет текста')+tb('fillColor','Заливка')])}</div>
 <div style="font-size:13px;line-height:19px;color:#3a3a3c">Группы — полупрозрачная подложка, радиус 8, кнопки 40×36 со значками 20 dp. Включённый инструмент — мягкий цвет приложения и значок в цвете приложения. На телефоне полоса прокручивается вбок, лишнее уходит в «Ещё».</div>
 <div class="lab">FAB</div>
 <div style="display:flex;gap:12px;align-items:center"><button class="pill" style="height:56px;border-radius:16px;padding:0 20px 0 16px;box-shadow:0 2px 6px rgba(0,0,0,.15),0 6px 16px rgba(0,0,0,.10);font-size:15px">{ic('plus',24)}Создать</button>
 <button aria-label="Создать" style="width:56px;height:56px;border-radius:16px;background:var(--soft);color:var(--on);display:flex;align-items:center;justify-content:center;box-shadow:0 2px 6px rgba(0,0,0,.15),0 6px 16px rgba(0,0,0,.10)">{ic('plus',24)}</button></div>
 <div class="lab">СНЕКБАР</div>
 <div class="snack"><span>Сохранено в «Загрузки»</span><button style="color:#8ab4f8!important;font-weight:500;padding:0 12px;height:40px">Открыть</button></div>
</div>
<div style="{appvars('doc')}display:flex;flex-direction:column;gap:14px;width:380px">
 <div class="lab">СТРОКА ФАЙЛА</div>
 <div style="display:flex;align-items:center;gap:16px;padding:8px 4px 8px 16px;border-radius:12px;background:#fff;box-shadow:inset 0 0 0 1px #e2e2e5">{logo('doc',40,10)}<div style="flex:1;min-width:0"><div style="font-size:16px">Договор поставки №17.docx</div><div style="font-size:14px;color:#6e6e73">Вчера, 18:20 · 188 КБ</div></div>{ib('more','Действия')}</div>
 <div class="lab">НИЖНИЙ ЛИСТ</div>
 <div style="background:#f6f6f7;border-radius:20px 20px 0 0;padding:8px 0 16px;box-shadow:0 -1px 0 #e2e2e5">
  <div style="width:32px;height:4px;border-radius:2px;background:#c7c7cc;margin:6px auto 14px"></div>
  {''.join(f'<div style="display:flex;align-items:center;gap:16px;height:52px;padding:0 24px;font-size:16px;color:#1d1d1f">{ic(n,22)}{t}</div>' for n,t in [('share','Поделиться'),('download','Сохранить как…'),('print','Печать'),('rename','Переименовать')])}
 </div>
 <div class="lab">НАВИГАЦИЯ</div>
 <div class="nav" style="border-radius:12px;border:1px solid #e2e2e5"><div class="ni sel"><div class="nb">{ic('file',22)}</div>Файлы</div><div class="ni"><div class="nb">{ic('history',22)}</div>Недавние</div><div class="ni"><div class="nb">{ic('star',22)}</div>Избранное</div><div class="ni"><div class="nb">{ic('settings',22)}</div>Настройки</div></div>
</div>"""
    rules = "".join(
        f'<div style="width:300px;display:flex;flex-direction:column;gap:6px"><div style="font-size:15px;font-weight:500">{t}</div>'
        f'<div style="font-size:14px;line-height:20px;color:#3a3a3c">{x}</div></div>'
        for t, x in [
            ("Та же система, что веб, Windows и Linux", "Android — кросс-платформенная система, эталон — веб-набор. Не копирует экраны iPhone и Mac: никаких стеклянных доков и материалов Apple; формы и элементы — Material 3 с токенами веб-набора."),
            ("Родные механизмы Android", "Жест «Назад» и предиктивная анимация, края экрана без рамок (edge-to-edge), системный выбор файлов и «Поделиться», меню и нижние листы Material 3, вибрация на касаниях."),
            ("Компактное, среднее, широкое окно", "До 600 dp — нижняя навигация и редактор на весь экран. 600–840 dp — навигационная рейка. От 840 dp — рейка, список файлов рядом с редактором и инспектор 320 dp."),
            ("Панель вместо дока", "Под верхней панелью — полоса инструментов из групп со скруглением 8, как в веб-редакторе. Инспектор открывается нижним листом на телефоне и боковой панелью на планшете."),
            ("Цвет приложения", "Каждое приложение красит выделение, FAB, активные чипы и навигацию своим оттенком (мягкий контейнер + текст на нём). Документ, лист и слайд всегда белые, даже в тёмной теме."),
            ("Значки", "Набор значков пакета (suite icons), линия 1.6 на сетке 24. Размеры 20 в панели, 22–24 в барах. Значки Apple на Android не используются."),
            ("Касания", "Цель не меньше 48 dp; кнопки панели 40×36 внутри групп с полями 48. Строки списков от 56 dp, строки таблицы 44 dp."),
            ("Тексты и языки", "Все строки — из общих каталогов, 20 языков, справа налево для арабского. Подписи коротких кнопок короче 12 символов на всех языках.")])
    body = f"""<div class="r" style="width:1440px;box-sizing:border-box;padding:56px 72px 40px;background:#fff">
<div style="display:flex;align-items:center;gap:20px">{logo('doc',56,14)}{logo('xls',56,14)}{logo('ppt',56,14)}{logo('pdf',56,14)}</div>
<h1 style="margin:24px 0 8px;font-size:44px;line-height:52px;font-weight:400">OFF42 для Android — дизайн-система</h1>
<p style="margin:0 0 32px;font-size:18px;line-height:28px;color:#3a3a3c;max-width:980px">Кросс-платформенная система OFF42 (веб, Windows, Linux, Android) в варианте для телефонов и планшетов Android. Основа — веб-набор: те же цвета, формы и полоса инструментов; поверх — родные для Android навигация, жесты, листы и меню Material 3.</p>
{section('Правила', 'Что отличает Android-версию и чего в ней быть не должно.', rules)}
{section('Цвета приложений', 'Оттенки общие для обеих систем и совпадают со значками. Мягкий контейнер — выбранный чип, включённый инструмент, FAB; текст на нём — тёмный вариант того же оттенка.', apps)}
{section('Нейтральные — светлая тема', 'Из веб-набора без изменений: фон, хром баров, полоса инструментов, поле поиска, линии, текст.', neutrals)}
{section('Нейтральные — тёмная тема', 'Хром и поверхности темнеют, акценты светлеют. Страница документа, лист таблицы и слайд остаются белыми.', darks)}
{section('Шрифт', 'Системный Roboto (Roboto Flex на Android 12+), моноширинный — Roboto Mono для формул и кода. Размеры масштабируются системным размером шрифта.', f'<div style="width:100%">{type_rows}</div>')}
{section('Формы и отступы', 'Сетка 4 dp: 4, 8, 12, 16, 24, 32. Капсула — только у кнопок действий и поиска; чипы, переключатели и счётчики — 8 dp, разделы — вкладки с подчёркиванием. Тени только у плавающих элементов: FAB, меню, снекбар.', shapes)}
{section('Компоненты', 'Набор, из которого собираются все экраны. Цвет примеров — DOC42; в другом приложении меняется только оттенок.', comps)}
</div>"""
    return page("OFF42 для Android — дизайн-система", body, 1440, 3080)


# ---------------------------------------------------------------------------------------------------------------
def home():
    chips = "".join(f'<button class="chip{" on" if i == 0 else ""}">{"" if i else ic("check", 18)}{t}</button>'
                    for i, t in enumerate(["Все", "Word", "Таблицы", "PDF", "Слайды", "Картинки"]))
    rows = "".join(
        f'<div style="display:flex;align-items:center;gap:16px;height:64px;padding:0 4px 0 16px">{logo(a,40,10)}'
        f'<div style="flex:1;min-width:0"><div style="font-size:16px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{n}</div>'
        f'<div style="font-size:14px;color:#6e6e73">{m}</div></div>{ib("more","Действия")}</div>'
        for a, n, m in [("doc", "Договор поставки №17.docx", "Вчера, 18:20 · 188 КБ"), ("xls", "Бюджет 2027.xlsx", "Пт · 64 КБ"),
                        ("pdf", "Акт сверки за ноябрь.pdf", "Пт · 1,2 МБ"), ("ppt", "Запуск OFF42.pptx", "12 дек · 4,8 МБ"),
                        ("img", "Фото с выставки.jpg", "10 дек · 3,1 МБ"), ("lbl", "Адресные наклейки.lbl", "2 дек · 12 КБ")])
    news = "".join(
        f'<button aria-label="Создать: {t}" style="flex:1;min-width:0;height:88px;border-radius:16px;background:{APPS[a][2]}!important;color:{APPS[a][3]}!important;'
        f'display:flex;flex-direction:column;align-items:center;justify-content:center;gap:8px;font-size:13px;font-weight:500;position:relative">'
        f'{logo(a,36,9)}<span style="white-space:nowrap">{t}</span>'
        f'<span style="position:absolute;right:6px;top:6px;width:20px;height:20px;border-radius:10px;background:#fff;display:flex;align-items:center;justify-content:center">{ic("plus",14,APPS[a][1],2)}</span></button>'
        for a, t in [("doc", "Документ"), ("xls", "Таблица"), ("ppt", "Слайды"), ("scn", "Скан")])
    inner = f"""<div style="height:64px;display:flex;align-items:center;padding:0 4px;flex:none"><button class="ib" aria-label="Приложения OFF42">{ic('menu')}</button>
<div style="flex:1;font-size:22px;font-weight:400;padding-left:4px">OFF42</div>{ib('settings','Настройки')}</div>
<div style="padding:0 16px 12px;flex:none"><div style="height:48px;border-radius:24px;background:#eef1f5;display:flex;align-items:center;gap:12px;padding:0 16px;color:#6e6e73;font-size:16px">{ic('search',22)}Поиск по имени и тексту</div></div>
<div style="display:flex;gap:8px;padding:0 16px 16px;overflow:hidden;flex:none">{chips}</div>
<div style="padding:0 16px;font-size:14px;font-weight:500;color:#3a3a3c;flex:none">Создать</div>
<div style="display:flex;gap:12px;padding:10px 16px 18px;flex:none">{news}</div>
<div style="display:flex;align-items:center;padding:0 8px 0 16px;flex:none"><div style="flex:1;font-size:14px;font-weight:500;color:#3a3a3c">Недавние</div>{ib('list','Вид списка')}</div>
<div style="flex:1;overflow:hidden">{rows}</div>
<button class="pill" style="position:absolute;right:16px;bottom:96px;height:56px;border-radius:16px;font-size:15px;box-shadow:0 2px 6px rgba(0,0,0,.15),0 6px 16px rgba(0,0,0,.10)">{ic('plus',24)}Создать</button>
<div class="nav"><div class="ni sel"><div class="nb">{ic('file',22)}</div>Файлы</div><div class="ni"><div class="nb">{ic('star',22)}</div>Избранное</div><div class="ni"><div class="nb">{ic('folder',22)}</div>Папки</div><div class="ni"><div class="nb">{ic('scanner',22)}</div>Сканер</div></div>"""
    return page("Главная OFF42 — телефон", phone("doc", inner), PW, PH)


def doc():
    paper = """<div style="background:#fff;margin:16px;padding:28px 24px;box-shadow:0 1px 3px rgba(60,64,67,.15),0 1px 1px rgba(60,64,67,.10);font-family:Georgia,serif;color:#1d1d1f">
<div style="font:700 19px/26px Georgia,serif;margin-bottom:12px">Договор поставки №17</div>
<p style="margin:0 0 10px;font-size:14px;line-height:21px">г. Вильнюс, 20 декабря 2026 г.</p>
<p style="margin:0 0 10px;font-size:14px;line-height:21px">UAB «Поставщик», далее «Поставщик», и UAB «Покупатель», далее «Покупатель», заключили настоящий договор о нижеследующем.</p>
<div style="font:700 15px/22px Georgia,serif;margin:14px 0 6px">3. Сроки поставки</div>
<p style="margin:0;font-size:14px;line-height:21px">3.1. Поставка осуществляется не позднее <span style="background:#d3e3fd">20 января 2027 г.</span> по адресу Покупателя.</p></div>"""
    right = ib("undo", "Отменить") + ib("redo", "Повторить") + ib("more", "Ещё")
    st = strip([[tb("textFormat", "Стиль")], [tb("bold", "Жирный", True), tb("italic", "Курсив"), tb("underline", "Подчёркнутый")],
                [tb("alignLeft", "Выравнивание"), tb("bulletList", "Список")], [tb("comment", "Комментарий")]])
    kb = f"""<div style="margin-top:auto;flex:none">{strip([[tb('undo','Отменить'),tb('redo','Повторить')],[tb('bold','Жирный',True),tb('italic','Курсив'),tb('textColor','Цвет')],[tb('picture','Картинка'),tb('table','Таблица')]], bg='#eef1f5', border='#e2e2e5')}
<div style="height:250px;background:#e4e6ea;display:flex;align-items:center;justify-content:center;color:#6e6e73;font-size:14px;gap:8px">{ic('keyboard',22)}Клавиатура</div></div>"""
    inner = appbar("doc", "Договор поставки №17", "Изменено · сохраняется", right) + st + \
        f'<div style="flex:1;overflow:hidden;background:#ececee">{paper}</div>' + kb
    return page("DOC42 — редактирование", phone("doc", inner), PW, PH)


def xls():
    cols = ["", "A", "B", "C", "D"]
    data = [["Статья", "Q1", "Q2", "Итого"], ["Маркетинг", "250 000", "310 000", "560 000"], ["Разработка", "820 000", "790 000", "1 610 000"],
            ["Аренда", "96 000", "96 000", "192 000"], ["Связь", "18 400", "19 200", "37 600"], ["Итого", "1 184 400", "1 215 200", "2 399 600"]]
    head = "".join(f'<div style="height:28px;display:flex;align-items:center;justify-content:center;font-size:12px;color:#6e6e73;background:#f8f9fa;border-right:1px solid #e1e3e6;border-bottom:1px solid #e1e3e6;{"width:36px" if i==0 else "width:94px"};flex:none{";background:#d6e3fb33;color:#0E8A4A;font-weight:500" if c=="D" else ""}">{c}</div>' for i, c in enumerate(cols))
    rows = ""
    for r, row in enumerate(data, start=1):
        cells = f'<div style="width:36px;flex:none;height:44px;display:flex;align-items:center;justify-content:center;font-size:12px;color:#6e6e73;background:#f8f9fa;border-right:1px solid #e1e3e6;border-bottom:1px solid #e1e3e6">{r}</div>'
        for c, v in enumerate(row):
            sel = r == 3 and c == 3
            al = "flex-start" if c == 0 else "flex-end"
            wt = "500" if r in (1, 6) else "400"
            cells += (f'<div style="width:94px;flex:none;height:44px;box-sizing:border-box;display:flex;align-items:center;justify-content:{al};padding:0 8px;font-size:14px;font-weight:{wt};'
                      f'border-right:1px solid #e1e3e6;border-bottom:1px solid #e1e3e6;{"box-shadow:inset 0 0 0 2px #0E8A4A;background:#0E8A4A14" if sel else ""}">{v}</div>')
        rows += f'<div style="display:flex">{cells}</div>'
    tabs = "".join(f'<button style="height:44px;padding:0 14px;font-size:14px;font-weight:500;{"color:#0E8A4A!important;box-shadow:inset 0 -3px 0 #0E8A4A;background:#fff!important" if i==0 else "color:#3a3a3c"}">{t}</button>' for i, t in enumerate(["Бюджет", "По месяцам", "Справочник"]))
    right = ib("undo", "Отменить") + ib("share", "Поделиться") + ib("more", "Ещё")
    st = strip([[tb("sum", "Сумма"), tb("function", "Функция")], [tb("sortAsc", "Сортировка"), tb("filter", "Фильтр", True)],
                [tb("fillColor", "Заливка"), tb("number", "Формат числа")], [tb("chart", "Диаграмма")]])
    fbar = (f'<div style="display:flex;align-items:center;height:44px;border-bottom:1px solid #e1e3e6;flex:none"><div style="width:56px;text-align:center;font:500 13px Roboto Mono,monospace;color:#3a3a3c">D3</div>'
            f'<div style="width:40px;height:100%;display:flex;align-items:center;justify-content:center;border-left:1px solid #e1e3e6;border-right:1px solid #e1e3e6;color:#80868b;font:italic 14px Georgia,serif">fx</div>'
            f'<div style="padding:0 12px;font:14px Roboto Mono,monospace">=SUM(B3:C3)</div></div>')
    sheet = f'<div style="flex:1;overflow:hidden"><div style="display:flex">{head}</div>{rows}</div>'
    sel = (f'<div style="display:flex;align-items:center;gap:8px;padding:8px 16px;font-size:13px;color:#3a3a3c;flex:none;border-top:1px solid #e2e2e5">Сумма: 1 610 000 · Среднее: 805 000</div>')
    tabsbar = f'<div style="display:flex;gap:0;padding:0 4px 8px;align-items:flex-start;background:#f6f6f7;border-top:1px solid #e2e2e5;flex:none">{ib("plus","Новый лист").replace("height:48px","height:44px")}{tabs}</div>'
    inner = appbar("xls", "Бюджет 2027", "Сохранено", right) + st + fbar + sheet + sel + tabsbar
    return page("XLS42 — таблица", phone("xls", inner), PW, PH)


def ppt():
    slide = lambda w, h, big: (f'<div style="width:{w}px;height:{h}px;background:#fff;border-radius:{4 if big else 3}px;box-shadow:0 1px 3px rgba(60,64,67,.15),0 1px 1px rgba(60,64,67,.10);'
                                f'display:flex;flex-direction:column;justify-content:center;padding:0 {24 if big else 8}px;box-sizing:border-box;position:relative;overflow:hidden">'
                                f'<div style="position:absolute;left:0;top:0;bottom:0;width:{10 if big else 4}px;background:#E5671A"></div>'
                                f'<div style="font-size:{22 if big else 7}px;font-weight:700">Запуск OFF42</div><div style="font-size:{13 if big else 5}px;color:#6e6e73;margin-top:{6 if big else 2}px">Декабрь 2026 · план релиза</div></div>')
    thumbs = "".join(f'<div style="display:flex;flex-direction:column;align-items:center;gap:4px;flex:none"><div style="border-radius:5px;{"box-shadow:0 0 0 3px #E5671A" if i==0 else ""}">{slide(96,54,False)}</div><div style="font-size:12px;color:#6e6e73">{i+1}</div></div>' for i in range(4))
    right = f'<button class="pill" style="height:36px;padding:0 14px 0 10px">{ic("play",20)}Показ</button>' + ib("undo", "Отменить") + ib("more", "Ещё")
    st = strip([[tb("slideAdd", "Новый слайд")], [tb("textBox", "Надпись"), tb("picture", "Картинка"), tb("shapes", "Фигуры"), tb("table", "Таблица")],
                [tb("transition", "Переход")], [tb("notes", "Заметки")]])
    sheet = f"""<div style="background:#f6f6f7;border-radius:20px 20px 0 0;box-shadow:0 -2px 8px rgba(0,0,0,.08);padding:8px 16px 20px;flex:none">
<div style="width:32px;height:4px;border-radius:2px;background:#c7c7cc;margin:6px auto 12px"></div>
<div style="font-size:16px;font-weight:500;margin-bottom:4px">Надпись</div>
<div style="display:flex;border-bottom:1px solid #e2e2e5;margin:0 -16px;padding:0 8px">{''.join(f'<button style="height:44px;padding:0 14px;font-size:14px;font-weight:500;{"color:#E5671A!important;box-shadow:inset 0 -3px 0 #E5671A" if i==0 else "color:#3a3a3c"}">{t}</button>' for i,t in enumerate(['Текст','Фигура','Расположение']))}</div>
<div style="display:flex;gap:8px;margin-top:14px;flex-wrap:wrap"><div class="grp">{tb('bold','Жирный',True)}{tb('italic','Курсив')}{tb('textColor','Цвет')}</div><div class="grp">{tb('alignLeft','Влево')}{tb('alignCenter','По центру')}</div>
<div style="display:flex;align-items:center;gap:4px;height:42px;padding:0 4px;border-radius:8px;background:#fff;box-shadow:inset 0 0 0 1px #d2d2d7"><button class="ib" style="width:32px;height:32px" aria-label="Меньше">{ic('minus',18)}</button><span style="font-size:14px;width:28px;text-align:center">28</span><button class="ib" style="width:32px;height:32px" aria-label="Больше">{ic('plus',18)}</button></div></div></div>"""
    inner = appbar("ppt", "Запуск OFF42", "Слайд 1 из 12", right) + st + \
        f'<div style="flex:1;background:#ececee;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:18px"><div style="position:relative">{slide(364,205,True)}<div style="position:absolute;left:18px;top:70px;width:260px;height:62px;box-shadow:0 0 0 2px #E5671A"></div></div>' + \
        f'<div style="display:flex;gap:12px;padding:0 16px;overflow:hidden;width:100%;box-sizing:border-box">{thumbs}</div></div>' + sheet
    return page("PPT42 — слайды", phone("ppt", inner), PW, PH)


def pdf():
    page_ = """<div style="background:#fff;margin:16px 20px;padding:24px 22px;box-shadow:0 1px 3px rgba(60,64,67,.15),0 1px 1px rgba(60,64,67,.10);font-size:12px;line-height:18px;color:#1d1d1f;position:relative">
<div style="font-weight:700;font-size:15px;margin-bottom:10px">АКТ СВЕРКИ ВЗАИМНЫХ РАСЧЁТОВ</div>
<div style="color:#3a3a3c">за период 01.11.2026 — 30.11.2026</div>
<div style="margin-top:14px;display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:0;border-top:1px solid #d2d2d7">
<div style="padding:6px 0;border-bottom:1px solid #eee">Дата</div><div style="padding:6px 0;border-bottom:1px solid #eee">Документ</div><div style="padding:6px 0;border-bottom:1px solid #eee;text-align:right">Сумма</div>
<div style="padding:6px 0;border-bottom:1px solid #eee">03.11</div><div style="padding:6px 0;border-bottom:1px solid #eee"><span style="background:#ffe36e99">Счёт №412</span></div><div style="padding:6px 0;border-bottom:1px solid #eee;text-align:right">12 400,00</div>
<div style="padding:6px 0;border-bottom:1px solid #eee">17.11</div><div style="padding:6px 0;border-bottom:1px solid #eee">Оплата</div><div style="padding:6px 0;border-bottom:1px solid #eee;text-align:right">−12 400,00</div></div>
<div style="margin-top:28px;display:flex;justify-content:space-between;align-items:flex-end"><div>Подпись покупателя</div>
<div style="width:130px;height:46px;border:1.5px dashed #D81E35;border-radius:6px;display:flex;align-items:center;justify-content:center;color:#D81E35;font-weight:500">Подписать здесь</div></div></div>"""
    right = ib("search", "Найти") + ib("share", "Поделиться") + ib("more", "Ещё")
    st = strip([[tb("pointer", "Выбор"), tb("highlighter", "Выделение", True), tb("pen", "Рисование")], [tb("textBox", "Текст"), tb("comment", "Заметка")],
                [tb("sign", "Подпись"), tb("stamp", "Печать")], [tb("pages", "Страницы")]])
    colors = "".join(f'<button aria-label="Цвет" style="width:32px;height:32px;border-radius:16px;background:{c};{"box-shadow:0 0 0 2px #fff,0 0 0 4px #D81E35" if i==0 else ""}"></button>' for i, c in enumerate(["#ffe36e", "#9be7a4", "#9fd0ff", "#ffb3c7", "#d2b8ff"]))
    bar = f'<div style="display:flex;align-items:center;gap:14px;padding:10px 16px;background:#f6f6f7;border-top:1px solid #e2e2e5;flex:none"><div class="lab" style="margin-right:4px">ЦВЕТ</div>{colors}<div style="flex:1"></div>{ib("undo","Отменить")}</div>'
    pagechip = '<div style="position:absolute;left:50%;transform:translateX(-50%);bottom:84px;background:#30333acc;color:#fff;font-size:13px;padding:6px 12px;border-radius:14px">1 / 3</div>'
    inner = appbar("pdf", "Акт сверки за ноябрь.pdf", "Пометки · 2", right) + st + f'<div style="flex:1;overflow:hidden;background:#ececee">{page_}</div>' + bar + pagechip
    return page("PDF42 — пометки", phone("pdf", inner), PW, PH)


def img():
    right = ib("info", "Сведения") + ib("share", "Поделиться") + ib("more", "Ещё")
    photo = ('<div style="flex:1;display:flex;align-items:center;justify-content:center"><div style="width:412px;height:300px;'
             'background:linear-gradient(160deg,#6a7fb5 0%,#b98c6e 55%,#3a3226 100%);position:relative">'
             '<div style="position:absolute;left:40px;bottom:46px;width:120px;height:120px;border-radius:60px;background:#f1c27d55"></div></div></div>')
    film = "".join(f'<div style="width:52px;height:52px;border-radius:8px;flex:none;background:{c};{"box-shadow:0 0 0 2px #fff" if i==2 else ""}"></div>' for i, c in enumerate(["#4a5a7a", "#8a6a4e", "#6a7fb5", "#3c4a3a", "#7a3c3c", "#5a5a6a"]))
    tools = "".join(f'<div style="display:flex;flex-direction:column;align-items:center;gap:4px;width:64px;font-size:12px;color:#d8d8dc">{ic(n,22)}{t}</div>'
                    for n, t in [("brush", "Пометки"), ("adjust", "Цвет"), ("crop", "Кадр"), ("rotate", "Повернуть"), ("resize", "Размер")])
    inner = appbar("img", "Фото с выставки.jpg", "3 из 24 · 4032×3024", right, dark=True).replace("#3a3a3c", "#d8d8dc") + photo + \
        f'<div style="display:flex;gap:8px;padding:12px 16px;justify-content:center;flex:none">{film}</div>' + \
        f'<div style="display:flex;justify-content:space-around;padding:12px 8px 28px;border-top:1px solid #2c2c2e;flex:none">{tools}</div>'
    return page("IMG42 — просмотр", phone("img", inner, dark=True), PW, PH)


def scn():
    right = ib("settings", "Настройки")
    cam = ('<div style="flex:1;position:relative;background:#2a2b2e;overflow:hidden"><div style="position:absolute;left:58px;top:70px;width:290px;height:390px;background:#f4f1ea;transform:rotate(-4deg);box-shadow:0 10px 30px rgba(0,0,0,.4)">'
           '<div style="margin:30px 24px;height:10px;background:#c9c5bb;width:60%"></div><div style="margin:0 24px 10px;height:6px;background:#dcd8cf"></div><div style="margin:0 24px 10px;height:6px;background:#dcd8cf"></div><div style="margin:0 24px;height:6px;background:#dcd8cf;width:70%"></div></div>'
           '<div style="position:absolute;left:52px;top:62px;width:302px;height:404px;border:3px solid #2ec4cf;border-radius:4px;transform:rotate(-4deg)"></div>'
           '<div style="position:absolute;top:14px;left:50%;transform:translateX(-50%);background:#0F7C86;color:#fff;font-size:13px;padding:6px 14px;border-radius:16px">Документ найден — держите ровно</div></div>')
    modes = "".join(f'<button class="chip{" on" if i==0 else ""}" style="border-color:#48484c!important;color:#d8d8dc">{t}</button>' for i, t in enumerate(["Документ", "Квитанция", "Фото", "Книга"]))
    ctrl = (f'<div style="background:#121214;padding:14px 0 30px;flex:none"><div style="display:flex;gap:8px;justify-content:center;margin-bottom:18px">{modes}</div>'
            f'<div style="display:flex;align-items:center;justify-content:space-around"><div style="width:52px;height:52px;border-radius:8px;background:#f4f1ea;position:relative">'
            f'<div style="position:absolute;right:-8px;top:-8px;background:#0F7C86;color:#fff;font-size:12px;width:22px;height:22px;border-radius:11px;display:flex;align-items:center;justify-content:center">3</div></div>'
            f'<button aria-label="Снять" style="width:76px;height:76px;border-radius:38px;background:#fff;box-shadow:0 0 0 4px #121214,0 0 0 7px #fff"></button>'
            f'<button class="pill" style="height:44px">Готово</button></div></div>')
    inner = appbar("scn", "Новый скан", "Авто · A4", right, dark=True).replace("#3a3a3c", "#d8d8dc") + cam + ctrl
    return page("SCN42 — съёмка", phone("scn", inner, dark=True), PW, PH)


def lbl():
    labels = "".join('<div style="background:#fff;border-radius:6px;box-shadow:inset 0 0 0 1px #e2e2e5;padding:8px 10px;font-size:10px;line-height:14px;height:62px;box-sizing:border-box">'
                     f'<b>{n}</b><br>{a}<br>LT-01100 Vilnius</div>' for n, a in [("Ирина Соколова", "Gedimino pr. 12"), ("Алексей Ким", "Pylimo g. 4"), ("Ольга Титова", "Vokiečių g. 2"),
                                                                                  ("Максим Петров", "Totorių g. 7"), ("Бухгалтерия", "Konstitucijos pr. 21"), ("Склад №2", "Savanorių pr. 178")])
    right = f'<button class="pill" style="height:36px;padding:0 14px 0 10px">{ic("print",20)}Печать</button>' + ib("more", "Ещё")
    seg = (f'<div style="display:flex;margin:12px 16px;background:#eef1f5;border-radius:8px;padding:3px;flex:none">'
           f'<button style="flex:1;height:34px;border-radius:6px;font-size:14px;font-weight:500">Наклейка</button>'
           f'<button style="flex:1;height:34px;border-radius:6px;font-size:14px;font-weight:500;background:var(--soft)!important;color:var(--on)!important">Лист</button></div>')
    sheet = f'<div style="flex:1;background:#ececee;padding:8px 16px;overflow:hidden"><div style="background:#fff;padding:14px;display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:8px;box-shadow:0 1px 3px rgba(60,64,67,.15)">{labels}</div></div>'
    data = (f'<div style="background:#f6f6f7;border-top:1px solid #e2e2e5;padding:12px 16px 20px;flex:none;display:flex;flex-direction:column;gap:10px">'
            f'<div style="display:flex;align-items:center;gap:8px"><div style="font-size:15px;font-weight:500;flex:1">Данные · 48 строк</div><button class="chip">{ic("upload",18)}Открыть таблицу</button></div>'
            f'<div style="display:flex;gap:8px"><button class="chip on">Имя</button><button class="chip on">Адрес</button><button class="chip">Индекс</button><button class="chip">{ic("plus",16)}Колонка</button></div>'
            f'<div style="font-size:13px;color:#6e6e73">Avery L7160 · 21 на листе · пропустить 0 наклеек</div></div>')
    inner = appbar("lbl", "Адресные наклейки", "A4 · Avery L7160", right) + seg + sheet + data
    return page("LBL42 — лист наклеек", phone("lbl", inner), PW, PH)


# ---- Tablet --------------------------------------------------------------------------------------------------
def tablet():
    W, H = 1280, 800
    rail = "".join(f'<div class="ni{" sel" if i==0 else ""}" style="width:80px"><div class="nb">{logo(a,24,6) if False else ic(n,22)}</div>{t}</div>'
                   for i, (a, n, t) in enumerate([("doc", "file", "Файлы"), ("doc", "history", "Недавние"), ("doc", "star", "Избранное"), ("doc", "folder", "Папки")]))
    files = "".join(f'<div style="display:flex;align-items:center;gap:12px;height:60px;padding:0 12px;border-radius:12px;{"background:var(--soft)" if i==0 else ""}">{logo(a,32,8)}'
                    f'<div style="min-width:0"><div style="font-size:14px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{n}</div><div style="font-size:12px;color:#6e6e73">{m}</div></div></div>'
                    for i, (a, n, m) in enumerate([("doc", "Договор поставки №17", "Вчера"), ("doc", "Письмо партнёрам", "Пт"), ("doc", "Регламент отпусков", "12 дек"), ("doc", "Заметки встречи", "9 дек")]))
    st = strip([[tb("textFormat", "Стиль")], [tb("bold", "Жирный", True), tb("italic", "Курсив"), tb("underline", "Подчёркнутый"), tb("strike", "Зачёркнутый")],
                [tb("alignLeft", "Влево"), tb("alignCenter", "По центру"), tb("bulletList", "Список"), tb("numberedList", "Нумерация")],
                [tb("textColor", "Цвет текста"), tb("highlighter", "Выделение")], [tb("picture", "Картинка"), tb("table", "Таблица"), tb("link", "Ссылка")], [tb("comment", "Комментарий")]])
    paper = """<div style="background:#fff;width:520px;margin:24px auto;padding:48px 56px;box-shadow:0 1px 3px rgba(60,64,67,.15),0 1px 1px rgba(60,64,67,.10);font-family:Georgia,serif">
<div style="font:700 22px/30px Georgia,serif;margin-bottom:16px">Договор поставки №17</div>
<p style="margin:0 0 12px;font-size:15px;line-height:23px">г. Вильнюс, 20 декабря 2026 г.</p>
<p style="margin:0 0 12px;font-size:15px;line-height:23px">UAB «Поставщик», далее «Поставщик», и UAB «Покупатель», далее «Покупатель», заключили настоящий договор о нижеследующем.</p>
<div style="font:700 16px/24px Georgia,serif;margin:16px 0 8px">3. Сроки поставки</div>
<p style="margin:0;font-size:15px;line-height:23px">3.1. Поставка осуществляется не позднее <span style="background:#d3e3fd">20 января 2027 г.</span> по адресу Покупателя.</p></div>"""
    insp = f"""<div style="width:320px;flex:none;background:#f9f9fa;border-left:1px solid #e2e2e5;padding:16px;box-sizing:border-box;display:flex;flex-direction:column;gap:14px">
<div style="display:flex;background:#eef1f5;border-radius:8px;padding:3px"><button style="flex:1;height:30px;border-radius:6px;font-size:13px;font-weight:500;background:var(--soft)!important;color:var(--on)!important">Текст</button><button style="flex:1;height:30px;font-size:13px;font-weight:500">Абзац</button><button style="flex:1;height:30px;font-size:13px;font-weight:500">Страница</button></div>
<div style="font-size:12px;font-weight:600;color:#3a3a3c">Шрифт</div>
<div style="height:40px;border:1px solid #d2d2d7;border-radius:6px;display:flex;align-items:center;justify-content:space-between;padding:0 12px;font-size:14px;background:#fff">Georgia {ic('down',18)}</div>
<div style="display:flex;gap:8px"><div style="flex:1;height:40px;border:1px solid #d2d2d7;border-radius:6px;display:flex;align-items:center;padding:0 12px;font-size:14px;background:#fff">15 pt</div><div class="grp">{tb('bold','Жирный',True)}{tb('italic','Курсив')}{tb('underline','Подчёркнутый')}</div></div>
<div style="font-size:12px;font-weight:600;color:#3a3a3c">Интервал</div>
<div style="display:flex;gap:8px"><button class="chip">1,0</button><button class="chip on">1,15</button><button class="chip">1,5</button><button class="chip">2,0</button></div>
<div style="font-size:12px;font-weight:600;color:#3a3a3c">Цвет</div>
<div style="display:flex;gap:8px">{''.join(f'<div style="width:28px;height:28px;border-radius:14px;background:{c}"></div>' for c in ['#1d1d1f','#1659D6','#0E8A4A','#D81E35','#E5671A','#6A2BD9'])}</div></div>"""
    body = f"""<div class="r" style="{appvars('doc')}width:{W}px;height:{H}px;background:#fff;display:flex;overflow:hidden;box-sizing:border-box;padding-top:24px">
<div style="width:88px;flex:none;background:#f6f6f7;border-right:1px solid #e2e2e5;display:flex;flex-direction:column;align-items:center;gap:14px;padding-top:12px">
<button class="ib" aria-label="Приложения OFF42">{logo('doc',32,8)}</button>
<button aria-label="Создать" style="width:56px;height:56px;border-radius:16px;background:var(--soft);color:var(--on);display:flex;align-items:center;justify-content:center;margin-bottom:8px">{ic('plus',24)}</button>{rail}</div>
<div style="width:280px;flex:none;border-right:1px solid #e2e2e5;padding:12px;box-sizing:border-box;display:flex;flex-direction:column;gap:6px">
<div style="height:44px;border-radius:22px;background:#eef1f5;display:flex;align-items:center;gap:10px;padding:0 14px;color:#6e6e73;font-size:14px;margin-bottom:8px">{ic('search',20)}Поиск</div>{files}</div>
<div style="flex:1;min-width:0;display:flex;flex-direction:column">
{appbar('doc','Договор поставки №17','Сохранено', ib('undo','Отменить')+ib('redo','Повторить')+ib('share','Поделиться')+ib('inspector','Инспектор')+ib('more','Ещё'), back=False).replace(logo('doc',28), ic('sidebar'))}
{st}<div style="flex:1;display:flex;min-height:0"><div style="flex:1;background:#ececee;overflow:hidden">{paper}</div>{insp}</div></div></div>"""
    return page("DOC42 — планшет", body, W, H)


# ---- Suite apps ----------------------------------------------------------------------------------------------
def eml():
    rows = "".join(
        f'<div style="display:flex;gap:14px;padding:12px 16px;{"background:var(--soft)" if i==0 else ""}"><div style="width:40px;height:40px;border-radius:20px;background:{c};color:#fff;display:flex;align-items:center;justify-content:center;font-size:15px;font-weight:500;flex:none">{ini}</div>'
        f'<div style="flex:1;min-width:0"><div style="display:flex;justify-content:space-between"><span style="font-size:15px;font-weight:{"700" if u else "400"}">{n}</span><span style="font-size:12px;color:#6e6e73">{t}</span></div>'
        f'<div style="font-size:14px;font-weight:{"500" if u else "400"};white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{s}</div>'
        f'<div style="font-size:14px;color:#6e6e73;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{p}</div></div></div>'
        for i, (ini, c, n, t, s, p, u) in enumerate([
            ("ИС", "#C2185B", "Ирина Соколова", "10:02", "Договор поставки №17 — правки", "Добрый день! Посмотрела договор. По п. 3.1 предлагаю…", True),
            ("АК", "#188038", "Алексей Ким", "Вчера", "Бюджет 2027 — финальная версия", "Во вложении таблица, маркетинг увеличили…", True),
            ("ОТ", "#6A2BD9", "Ольга Титова", "Пт", "Фото с выставки", "Отобрала 9 лучших, остальные в архиве.", False),
            ("БУ", "#1659D6", "Бухгалтерия", "Пт", "Акт сверки за ноябрь", "Просим подписать до 25 декабря.", False),
            ("МП", "#3a3a3c", "Максим Петров", "Вт", "Созвон по проекту", "Предлагаю четверг, 15:00. Ссылка COM42…", False)]))
    chips = "".join(f'<button class="chip{" on" if i==0 else ""}">{t}</button>' for i, t in enumerate(["Все", "Непрочитанные", "Вложения"]))
    inner = (f'<div style="height:64px;display:flex;align-items:center;padding:0 4px;flex:none">{ib("menu","Папки")}<div style="flex:1;height:48px;border-radius:24px;background:#eef1f5;display:flex;align-items:center;padding:0 16px;color:#6e6e73;font-size:16px">Поиск в почте</div>'
             f'<div style="width:36px;height:36px;border-radius:18px;background:#2563EB;color:#fff;margin:0 10px;display:flex;align-items:center;justify-content:center;font-size:14px;font-weight:500;flex:none">С</div></div>'
             f'<div style="display:flex;gap:8px;padding:4px 16px 8px;flex:none">{chips}</div><div style="padding:8px 16px;font-size:14px;font-weight:500;color:#3a3a3c;flex:none">Входящие · 2 новых</div>'
             f'<div style="flex:1;overflow:hidden">{rows}</div>'
             f'<button class="pill" style="position:absolute;right:16px;bottom:24px;height:56px;border-radius:16px;font-size:15px;box-shadow:0 2px 6px rgba(0,0,0,.15),0 6px 16px rgba(0,0,0,.10)">{ic("pen",22)}Написать</button>')
    return page("EML42 — входящие", phone("eml", inner), PW, PH)


def com():
    bub = lambda me, t, time: (f'<div style="align-self:{"flex-end" if me else "flex-start"};max-width:280px;background:{"var(--soft)" if me else "#f2f2f4"};color:{"var(--on)" if me else "#1d1d1f"};'
                               f'border-radius:20px;{"border-bottom-right-radius:6px" if me else "border-bottom-left-radius:6px"};padding:10px 14px;font-size:15px;line-height:21px">{t}<div style="font-size:11px;opacity:.7;text-align:right;margin-top:2px">{time}</div></div>')
    card = (f'<div style="align-self:flex-start;width:280px;border-radius:12px;box-shadow:inset 0 0 0 1px #e2e2e5;padding:12px;display:flex;flex-direction:column;gap:10px">'
            f'<div style="display:flex;gap:12px;align-items:center">{logo("doc",36,9)}<div><div style="font-size:14px;font-weight:500">Договор_17_правки.docx</div><div style="font-size:12px;color:#6e6e73">188 КБ · откроется в DOC42</div></div></div>'
            f'<div style="display:flex;gap:8px"><button class="pill" style="height:36px;padding:0 16px">Открыть</button><button class="chip" style="height:36px">Поделиться</button></div></div>')
    call = (f'<div style="align-self:center;display:flex;align-items:center;gap:10px;background:#fdecef;color:#b3261e;border-radius:18px;padding:8px 8px 8px 14px;font-size:14px">{ic("phone",18)}Пропущенный звонок · 10:05'
            f'<button class="chip" style="height:30px;border-color:transparent!important;background:#fff!important;color:#5B53F0!important">Перезвонить</button></div>')
    head = (f'<div style="height:64px;display:flex;align-items:center;padding:0 4px;gap:4px;flex:none">{ib("back","Назад")}<div style="width:40px;height:40px;border-radius:20px;background:#C2185B;color:#fff;display:flex;align-items:center;justify-content:center;font-weight:500">ИС</div>'
            f'<div style="flex:1;padding-left:8px"><div style="font-size:17px;font-weight:500">Ирина Соколова</div><div style="font-size:12px;color:#188038">в сети</div></div>{ib("phone","Аудиозвонок")}{ib("video","Видеозвонок")}</div>')
    compose = (f'<div style="display:flex;align-items:center;gap:8px;padding:8px 8px 28px 12px;flex:none">{ib("plus","Вложение")}<div style="flex:1;height:48px;border-radius:24px;background:#eef1f5;display:flex;align-items:center;padding:0 16px;color:#6e6e73;font-size:16px">Сообщение</div>'
               f'<button aria-label="Голосовое" style="width:48px;height:48px;border-radius:24px;background:#5B53F0;color:#fff;display:flex;align-items:center;justify-content:center">{ic("mic",22,"#fff")}</button></div>')
    inner = head + f'<div style="flex:1;display:flex;flex-direction:column;gap:10px;padding:12px 16px;overflow:hidden;border-top:1px solid #e2e2e5">' + \
        bub(False, "Привет! Посмотри правки к договору, я поменяла дату в п. 3.1.", "09:12") + card + bub(True, "Понял, 20 января подходит. Созвонимся в четверг?", "09:30") + call + "</div>" + compose
    return page("COM42 — переписка", phone("com", inner), PW, PH)


def call():
    tiles = (f'<div style="flex:1;display:grid;grid-template-columns:repeat(1,minmax(0,1fr));gap:8px;padding:8px">'
             f'<div style="border-radius:20px;background:linear-gradient(160deg,#2b2a4a,#3c3560);position:relative;display:flex;align-items:center;justify-content:center"><div style="width:120px;height:120px;border-radius:60px;background:#C2185B;color:#fff;display:flex;align-items:center;justify-content:center;font-size:44px">ИС</div>'
             f'<div style="position:absolute;left:14px;bottom:14px;background:#0008;color:#fff;font-size:13px;padding:4px 10px;border-radius:12px">Ирина Соколова</div></div></div>')
    me = '<div style="position:absolute;right:20px;top:110px;width:104px;height:150px;border-radius:16px;background:#4a4a52;box-shadow:0 4px 16px #0008"></div>'
    btn = lambda n, t, bg, col="#fff": f'<div style="display:flex;flex-direction:column;align-items:center;gap:6px;font-size:12px;color:#d8d8dc"><button aria-label="{t}" style="width:60px;height:60px;border-radius:30px;background:{bg};color:{col};display:flex;align-items:center;justify-content:center">{ic(n,26,col)}</button>{t}</div>'
    bar = f'<div style="display:flex;justify-content:space-around;padding:16px 8px 32px;flex:none">{btn("mic","Микрофон","#3a3a3c")}{btn("video","Камера","#3a3a3c")}{btn("share","Экран","#3a3a3c")}{btn("more","Ещё","#3a3a3c")}{btn("hangup","Завершить","#d32f2f")}</div>'
    inner = (f'<div style="height:64px;display:flex;align-items:center;padding:0 4px;flex:none;color:#f2f2f4">{ib("down","Свернуть").replace("#3a3a3c","#d8d8dc")}<div style="flex:1;padding-left:4px"><div style="font-size:17px;font-weight:500">Созвон по договору</div><div style="font-size:12px;color:#a1a1a6">04:12 · 2 участника</div></div>{ib("person","Участники").replace("#3a3a3c","#d8d8dc")}</div>'
             + tiles + me + bar)
    return page("COM42 — звонок", phone("com", inner, dark=True), PW, PH)


def cal():
    days = ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"]
    head = "".join(f'<div style="text-align:center;font-size:12px;color:#6e6e73">{d}</div>' for d in days)
    nums = list(range(30, 31)) + list(range(1, 32)) + [1, 2, 3]
    cells = ""
    for i, n in enumerate(nums[:35]):
        other = i == 0 or i > 31
        today = n == 20 and not other
        dot = n in (14, 15, 16, 18, 19, 20) and not other
        cells += (f'<div style="height:48px;display:flex;flex-direction:column;align-items:center;gap:3px;padding-top:6px">'
                  f'<div style="width:34px;height:34px;border-radius:17px;display:flex;align-items:center;justify-content:center;font-size:14px;{"background:#E11D48;color:#fff;font-weight:500" if today else ""}{"color:#b0b0b5" if other else ""}">{n}</div>'
                  f'{"<div style=" + chr(39) + "width:5px;height:5px;border-radius:3px;background:#E11D48" + chr(39) + "></div>" if dot and not today else ""}</div>')
    ev = lambda t, time, c, link: (f'<div style="display:flex;gap:12px;align-items:center;padding:12px 14px;border-radius:12px;background:{c}1a;margin:0 16px 8px">'
                                    f'<div style="width:4px;align-self:stretch;border-radius:2px;background:{c}"></div><div style="flex:1"><div style="font-size:15px;font-weight:500">{t}</div><div style="font-size:13px;color:#6e6e73">{time}</div></div>'
                                    + (f'<button class="pill" style="height:36px;padding:0 14px 0 10px;background:#DEDCFC!important;color:#211C6B!important">{ic("video",18)}Войти</button>' if link else "") + '</div>')
    seg = (f'<div style="display:flex;background:#eef1f5;border-radius:8px;padding:3px">'
           + "".join(f'<button style="height:30px;padding:0 14px;border-radius:6px;font-size:13px;font-weight:500;{"background:var(--soft)!important;color:var(--on)!important" if i==2 else ""}">{t}</button>' for i, t in enumerate(["День", "Неделя", "Месяц"])) + '</div>')
    inner = (f'<div style="height:64px;display:flex;align-items:center;padding:0 4px;flex:none">{ib("menu","Календари")}<div style="flex:1;font-size:22px;padding-left:4px">Декабрь 2026</div>{ib("search","Поиск")}{ib("calendar","Сегодня")}</div>'
             f'<div style="display:flex;justify-content:center;padding:0 16px 10px;flex:none">{seg}</div>'
             f'<div style="display:grid;grid-template-columns:repeat(7,minmax(0,1fr));padding:0 12px;flex:none">{head}{cells}</div>'
             f'<div style="padding:16px 16px 10px;font-size:14px;font-weight:500;color:#E11D48;border-top:1px solid #e2e2e5;margin-top:8px;flex:none">Воскресенье, 20 декабря</div>'
             + ev("Созвон по проекту", "15:00–16:00 · COM42", "#5B53F0", True) + ev("Тренировка", "17:00–18:00", "#D97706", False) +
             f'<div style="flex:1"></div><button class="pill" style="position:absolute;right:16px;bottom:24px;height:56px;border-radius:16px;font-size:15px;box-shadow:0 2px 6px rgba(0,0,0,.15),0 6px 16px rgba(0,0,0,.10)">{ic("plus",24)}Событие</button>')
    return page("CAL42 — месяц", phone("cal", inner), PW, PH)


def notes():
    card = lambda x, y, w, t, body, c: (f'<div style="position:absolute;left:{x}px;top:{y}px;width:{w}px;background:{c};border-radius:12px;padding:12px;box-shadow:0 1px 3px rgba(0,0,0,.12);font-size:12px;line-height:17px">'
                                        f'<div style="font-size:14px;font-weight:500;margin-bottom:6px">{t}</div>{body}</div>')
    wall = ('<div style="flex:1;position:relative;overflow:hidden;background-color:#faf8f4;background-image:radial-gradient(#d9d4ca 1px,transparent 1px);background-size:20px 20px">'
            '<div style="position:absolute;left:14px;top:16px;width:384px;height:250px;border-radius:16px;background:#f8e2c255;box-shadow:inset 0 0 0 1.5px #e9c48e"></div>'
            '<div style="position:absolute;left:26px;top:24px;font-size:13px;font-weight:500;color:#5A3102">Запуск · 3</div>'
            + card(24, 52, 166, "План недели", '<div>☐ Видеоплеер IMG42</div><div>☑ <s>Звонки в COM42</s></div><div>☐ Импорт контактов</div>', "#fff")
            + card(206, 52, 166, "Идеи", "Единый стиль значков, чек-листы прямо в карточках.<div style='margin-top:6px;color:#D97706'>#идеи</div>", "#FFF4D6")
            + card(110, 300, 200, "Ссылка", '<div style="color:#1659D6">off42.cc/app</div>', "#E8F1FD")
            + '<svg style="position:absolute;left:0;top:0" width="412" height="600" aria-hidden="true"><path d="M210 196 C 210 250, 210 260, 210 300" stroke="#D97706" stroke-width="2" stroke-dasharray="6 5" fill="none"></path></svg></div>')
    st = strip([[tb("plus", "Заметка"), tb("list", "Чек-лист"), tb("link", "Ссылка"), tb("attach", "Файл")], [tb("dashedFrame", "Группа"), tb("line", "Связать", True)], [tb("zoomOut", "Меньше"), tb("zoomIn", "Больше")]])
    inner = appbar("not", "Запуск OFF42", "Стена · 4 карточки", ib("search", "Поиск") + ib("list", "Списком") + ib("more", "Ещё")) + st + wall
    return page("NOT42 — стена", phone("not", inner), PW, PH)


def video():
    frame = ('<div style="height:232px;background:linear-gradient(160deg,#6a7fb5 0%,#b98c6e 55%,#3a3226 100%);position:relative;flex:none">'
             '<div style="position:absolute;left:30px;bottom:40px;width:80px;height:80px;border-radius:40px;background:#f1c27d55"></div>'
             '<div style="position:absolute;left:50%;bottom:12px;transform:translateX(-50%);background:#000a;color:#fff;font-size:13px;padding:3px 8px;border-radius:4px;white-space:nowrap">Добро пожаловать на выставку</div></div>')
    transport = (f'<div style="display:flex;align-items:center;gap:10px;padding:10px 16px;color:#f2f2f4;flex:none"><span style="font:12px Roboto Mono,monospace">00:42</span>'
                 f'<div style="flex:1;height:4px;border-radius:2px;background:#3a3a3d;position:relative"><div style="width:21%;height:4px;border-radius:2px;background:#8B5CF6"></div><div style="position:absolute;left:21%;top:-6px;width:16px;height:16px;border-radius:8px;background:#fff;transform:translateX(-8px)"></div></div>'
                 f'<span style="font:12px Roboto Mono,monospace">03:18</span></div>'
                 f'<div style="display:flex;justify-content:center;align-items:center;gap:22px;padding:4px 0 14px;flex:none">'
                 + "".join(f'<button aria-label="{t}" style="width:{s_}px;height:{s_}px;border-radius:{s_//2}px;{bg}display:flex;align-items:center;justify-content:center">{ic(n,22 if s_<60 else 28,c)}</button>'
                           for n, t, s_, bg, c in [("comment", "Субтитры", 48, "", "#d8d8dc"), ("back", "Назад 10 с", 48, "", "#d8d8dc"), ("play", "Воспроизвести", 64, "background:#fff;", "#121214"), ("redo", "Вперёд 10 с", 48, "", "#d8d8dc"), ("expand", "Во весь экран", 48, "", "#d8d8dc")]) + '</div>')
    thumbs = "".join(f'<div style="width:32px;height:52px;flex:none;background:{c};border-right:1px solid #0004"></div>' for c in ["#6a7fb5", "#8a7a8e", "#b98c6e", "#7a6a5a"] * 3)
    trim = (f'<div style="background:#1c1c1f;border-radius:20px 20px 0 0;padding:10px 16px 18px;display:flex;flex-direction:column;gap:12px;flex:1">'
            f'<div style="width:32px;height:4px;border-radius:2px;background:#4a4a4e;margin:2px auto 0"></div>'
            f'<div style="display:flex;border-bottom:1px solid #3a3a3d;margin:0 -16px;padding:0 8px">' + "".join(f'<button style="height:44px;padding:0 14px;font-size:14px;font-weight:500;{"color:#C4A8FF!important;box-shadow:inset 0 -3px 0 #8B5CF6" if i==0 else "color:#a1a1a6"}">{t}</button>' for i, t in enumerate(["Обрезка", "Клипы", "Звук", "Экспорт"])) + '</div>'
            f'<div style="position:relative;display:flex;overflow:hidden;border-radius:8px;height:52px">{thumbs}'
            f'<div style="position:absolute;left:0;top:0;bottom:0;width:52px;background:#0009"></div><div style="position:absolute;right:0;top:0;bottom:0;width:70px;background:#0009"></div>'
            f'<div style="position:absolute;left:52px;right:70px;top:0;bottom:0;box-shadow:inset 0 0 0 3px #8B5CF6;border-radius:6px"></div>'
            f'<div style="position:absolute;left:44px;top:0;bottom:0;width:14px;background:#8B5CF6;border-radius:6px 0 0 6px"></div><div style="position:absolute;right:62px;top:0;bottom:0;width:14px;background:#8B5CF6;border-radius:0 6px 6px 0"></div>'
            f'<div style="position:absolute;left:120px;top:-4px;bottom:-4px;width:2px;background:#fff"></div></div>'
            f'<div style="display:flex;justify-content:space-between;font:12px Roboto Mono,monospace;color:#a1a1a6"><span>00:04.2</span><span style="color:#f2f2f4">Фрагмент 2:52</span><span>03:01.0</span></div>'
            f'<div style="display:flex;gap:8px">' + "".join(f'<button class="chip" style="border-color:#48484c!important;color:#d8d8dc">{ic(n,16)}{t}</button>' for n, t in [("cut", "Разрезать"), ("plus", "Клип"), ("text", "Титр")]) + '</div>'
            f'<div style="flex:1"></div><div style="display:flex;justify-content:space-between;align-items:center"><span style="font-size:13px;color:#a1a1a6">MP4 · 1080p · ≈ 64 МБ</span><button class="pill" style="background:#33245A!important;color:#E6DCFF!important">{ic("download",18)}Сохранить</button></div></div>')
    right = ib("info", "Сведения") + ib("share", "Поделиться") + ib("more", "Ещё")
    inner = appbar("img", "выставка_01.mp4", "Видео · 1080p · 3:18", right, dark=True) + frame + transport + trim
    return page("IMG42 — видео: просмотр и обрезка", phone("img", inner, dark=True), PW, PH)


BOARDS = [
    ("Main.dc.html", main, 1440, 3080, "Дизайн-система"),
    ("Home.dc.html", home, PW, PH, "Главная (OFF42)"), ("Doc.dc.html", doc, PW, PH, "DOC42"), ("Xls.dc.html", xls, PW, PH, "XLS42"),
    ("Ppt.dc.html", ppt, PW, PH, "PPT42"), ("Pdf.dc.html", pdf, PW, PH, "PDF42"), ("Img.dc.html", img, PW, PH, "IMG42"),
    ("Scn.dc.html", scn, PW, PH, "SCN42"), ("Lbl.dc.html", lbl, PW, PH, "LBL42"),
    ("Tablet.dc.html", tablet, 1280, 800, "Планшет · DOC42"),
    ("Eml.dc.html", eml, PW, PH, "EML42"), ("Com.dc.html", com, PW, PH, "COM42 · чат"), ("Call.dc.html", call, PW, PH, "COM42 · звонок"),
    ("Cal.dc.html", cal, PW, PH, "CAL42"), ("Not.dc.html", notes, PW, PH, "NOT42"),
    ("Video.dc.html", video, PW, PH, "IMG42 · видео"),
]


def layout():
    boards = {}
    boards["Main.dc.html"] = {"x": 0, "y": 0, "w": 1440, "h": 3080, "title": "Дизайн-система"}
    x0, y = 1560, 0
    row1 = ["Home.dc.html", "Doc.dc.html", "Xls.dc.html", "Ppt.dc.html", "Pdf.dc.html"]
    row2 = ["Img.dc.html", "Video.dc.html", "Scn.dc.html", "Lbl.dc.html"]
    row3 = ["Eml.dc.html", "Com.dc.html", "Call.dc.html", "Cal.dc.html", "Not.dc.html"]
    titles = {b[0]: b[4] for b in BOARDS}
    for r, row in enumerate([row1, row2, row3]):
        yy = 300 + r * (PH + 420)
        for i, f in enumerate(row):
            boards[f] = {"x": x0 + i * (PW + 80), "y": yy, "w": PW, "h": PH, "title": titles[f]}
    boards["Tablet.dc.html"] = {"x": x0 + 4 * (PW + 80), "y": 300 + (PH + 420), "w": 1280, "h": 800, "title": titles["Tablet.dc.html"]}
    notes = {
        "t1": {"x": x0, "y": 0, "text": "Офисные приложения — телефон", "kind": "title1", "maxW": 2400},
        "t2": {"x": x0, "y": 300 + PH + 120, "text": "Просмотр, скан, наклейки · планшет", "kind": "title1", "maxW": 2400},
        "t3": {"x": x0, "y": 300 + 2 * (PH + 420) - 300, "text": "Почта, звонки, календарь, заметки", "kind": "title1", "maxW": 2400},
    }
    return boards, notes


def run():
    P.mkdir(parents=True, exist_ok=True)
    for f, fn, w, h, t in BOARDS:
        (P / f).write_text(fn())
    boards, notes = layout()
    order = [b[0] for b in BOARDS]
    idx = {"v": 3, "createdOnFiles": {"v": 1, "at": datetime.datetime.utcnow().strftime("%Y-%m-%dT%H:%M:%SZ")},
           "title": "OFF42 для Android — дизайн-система и эскизы", "launch": {"view": "canvas"}, "pages": [],
           "boards": boards, "order": order, "notes": notes, "designSystems": []}
    (P / "canvas.json").write_text(json.dumps(idx, ensure_ascii=False, indent=1))
    for f, *_ in BOARDS:
        print(f, len((P / f).read_text()))


if __name__ == "__main__":
    run()
