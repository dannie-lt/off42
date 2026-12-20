#!/usr/bin/env python3
"""Generates the desktop and web canvas of OFF42's cross-platform system (Windows, Linux, web).

Reuses design/android/gen.py (icons, app tones, helpers). Writes design/desktop/project/*.dc.html and canvas.json;
app icons are this canvas's assets (/_blob ids in BLOB).
"""
import datetime
import importlib.util
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent
P = ROOT / "project"
spec = importlib.util.spec_from_file_location("agen", ROOT.parent / "android" / "gen.py")
A = importlib.util.module_from_spec(spec)
spec.loader.exec_module(A)
A.BLOB = {"doc": "769534eb36ec35f1bd4b4d8df10940eb", "xls": "e1545248b5be6ab909cdaf7463a80046",
          "ppt": "b19e3b3309bb8593a110089f8e8235b0", "pdf": "4ae696f1044beaaf6870dde9af459a80",
          "img": "a563070fc570d18fc3e69e624bb1c260", "scn": "486f94b591ebe6807d82bbfffbd9736e",
          "lbl": "b1fc90c08158da64483498e69793ec28", "eml": "493e6df8bcd2697a188461fb35e6acb0",
          "com": "82bc53612649dc7f9227a007901c00e5", "cal": "1c949319e3d6a9c72596fefef9802bb2",
          "not": "0af5d3980d5bfdb998443435fa2353a2"}
ic, logo, APPS, appvars = A.ic, A.logo, A.APPS, A.appvars

W, H = 1440, 900
FONTS = {"web": "system-ui,Roboto,'Segoe UI',sans-serif", "win": "'Segoe UI Variable','Segoe UI',Roboto,sans-serif",
         "linux": "Inter,Cantarell,Roboto,sans-serif"}

CSS = """<link rel="preconnect" href="https://fonts.googleapis.com">
<link href="https://fonts.googleapis.com/css2?family=Roboto:wght@400;500;700&family=Inter:wght@400;500;600&family=Roboto+Mono&display=swap" rel="stylesheet">
<style>
body{margin:0}
.d{color:#1d1d1f;-webkit-font-smoothing:antialiased;font-size:13px}
.d button{font:inherit;color:inherit;border:0;background:none;padding:0;cursor:pointer}
.d .grp{display:inline-flex;align-items:center;gap:2px;padding:3px 4px;border-radius:8px;background:rgba(0,0,0,.045);box-shadow:inset 0 0 0 1px rgba(0,0,0,.08);flex:none}
.d .tb{width:30px;height:26px;border-radius:5px;display:inline-flex;align-items:center;justify-content:center;color:#3a3a3c}
.d .ib{width:32px;height:32px;border-radius:6px;display:inline-flex;align-items:center;justify-content:center;color:#3a3a3c;flex:none}
.d .chip{height:26px;padding:0 10px;border-radius:8px;border:1px solid #d2d2d7!important;display:inline-flex;align-items:center;gap:6px;font-size:13px;font-weight:500;white-space:nowrap}
.d .on{background:var(--soft)!important;color:var(--on)!important;border-color:transparent!important}
.d .pill{height:32px;padding:0 16px 0 12px;border-radius:16px;display:inline-flex;align-items:center;gap:6px;font-size:13px;font-weight:500;background:var(--soft)!important;color:var(--on)!important;flex:none}
.d .out{height:32px;padding:0 14px;border-radius:16px;display:inline-flex;align-items:center;gap:6px;font-size:13px;font-weight:500;box-shadow:inset 0 0 0 1px #d2d2d7;flex:none}
.d .menu{padding:0 8px;height:28px;display:inline-flex;align-items:center;border-radius:6px;font-size:13px}
.d .field{height:28px;border:1px solid #d2d2d7;border-radius:6px;background:#fff;display:flex;align-items:center;padding:0 8px;font-size:13px;box-sizing:border-box}
.d .lab{font-size:11px;font-weight:600;color:#6e6e73;letter-spacing:.3px}
</style>"""


def page(title, body, w, h):
    return A.page(title, body, w, h).replace(A.CSS, CSS)


def tb(name, label, on=False):
    st = "background:var(--soft);color:var(--app)" if on else ""
    return f'<button class="tb" aria-label="{label}" style="{st}">{ic(name, 17)}</button>'


def ib(name, label, size=18):
    return f'<button class="ib" aria-label="{label}">{ic(name, size)}</button>'


def strip(groups, extra=""):
    gs = "".join(f'<div class="grp">{"".join(g)}</div>' for g in groups)
    return f'<div style="display:flex;gap:8px;padding:6px 12px;background:#edf1f7;border-bottom:1px solid #e2e2e5;flex:none;{extra}">{gs}</div>'


def topbar(app, title, sub, menus=True, right_extra=""):
    ms = "".join(f'<button class="menu">{m}</button>' for m in ["Файл", "Правка", "Вид", "Вставка", "Формат", "Сервис", "Справка"]) if menus else ""
    return (f'<div style="height:48px;display:flex;align-items:center;gap:6px;padding:0 10px;background:#f6f6f7;flex:none">'
            f'<button class="ib" aria-label="Приложения OFF42" style="width:36px;height:36px">{logo(app, 26, 6)}</button>'
            f'<div style="min-width:0;margin-right:8px"><div style="font-size:14px;font-weight:600;white-space:nowrap">{title}</div><div style="font-size:11px;color:#6e6e73">{sub}</div></div>'
            f'<div style="display:flex;gap:0">{ms}</div><div style="flex:1"></div>'
            f'{ib("undo","Отменить")}{ib("redo","Повторить")}'
            f'<div style="width:200px;height:32px;border-radius:16px;background:#eef1f5;display:flex;align-items:center;gap:8px;padding:0 12px;color:#6e6e73;margin:0 6px">{ic("search",16)}Поиск</div>'
            f'{right_extra}<button class="pill">{ic("share",16)}Поделиться</button>{ib("panel","Инспектор")}</div>')


def win_chrome(title, inner, app):
    btn = lambda n, l, red=False: f'<button aria-label="{l}" style="width:46px;height:32px;display:flex;align-items:center;justify-content:center;color:#1d1d1f">{ic(n,14)}</button>'
    bar = (f'<div style="height:32px;display:flex;align-items:center;background:#f3f3f3;flex:none;font-family:{FONTS["win"]}">'
           f'<div style="display:flex;align-items:center;gap:8px;padding-left:12px;font-size:12px;flex:1">{logo(app,16,3)}{title}</div>'
           f'{btn("minus","Свернуть")}{btn("expand","Развернуть")}{btn("close","Закрыть")}</div>')
    return (f'<div class="d" style="{appvars(app)}width:{W}px;height:{H}px;background:#fff;display:flex;flex-direction:column;overflow:hidden;'
            f'font-family:{FONTS["win"]};border:1px solid #c9c9cc;box-sizing:border-box;border-radius:8px">{bar}{inner}</div>')


def linux_chrome(title, inner, app):
    circ = lambda n, l: f'<button aria-label="{l}" style="width:24px;height:24px;border-radius:12px;background:#e6e6e8;display:flex;align-items:center;justify-content:center">{ic(n,12)}</button>'
    bar = (f'<div style="height:36px;display:flex;align-items:center;background:#ebebed;flex:none;padding:0 10px;gap:8px;border-bottom:1px solid #dcdcde">'
           f'<div style="flex:1"></div><div style="font-size:13px;font-weight:600">{title}</div><div style="flex:1"></div>'
           f'{circ("minus","Свернуть")}{circ("expand","Развернуть")}{circ("close","Закрыть")}</div>')
    return (f'<div class="d" style="{appvars(app)}width:{W}px;height:{H}px;background:#fff;display:flex;flex-direction:column;overflow:hidden;'
            f'font-family:{FONTS["linux"]};border-radius:12px;box-shadow:0 0 0 1px #c4c4c7;box-sizing:border-box">{bar}{inner}</div>')


def web_chrome(url, inner, app, tabtitle):
    bar = (f'<div style="height:40px;display:flex;align-items:flex-end;gap:6px;background:#dfe3e8;padding:0 10px;flex:none">'
           f'<div style="height:32px;border-radius:8px 8px 0 0;background:#fff;display:flex;align-items:center;gap:8px;padding:0 12px;font-size:12px;width:220px">{logo(app,14,3)}{tabtitle}</div></div>'
           f'<div style="height:40px;display:flex;align-items:center;gap:8px;background:#fff;padding:0 12px;border-bottom:1px solid #e2e2e5;flex:none">'
           f'{ib("back","Назад",16)}{ib("redo","Обновить",16)}<div style="flex:1;height:28px;border-radius:14px;background:#eef1f5;display:flex;align-items:center;padding:0 14px;font-size:13px;color:#3a3a3c">{url}</div></div>')
    return (f'<div class="d" style="{appvars(app)}width:{W}px;height:{H}px;background:#fff;display:flex;flex-direction:column;overflow:hidden;'
            f'font-family:{FONTS["web"]};border-radius:10px;box-shadow:0 0 0 1px #c4c4c7;box-sizing:border-box">{bar}{inner}</div>')


def inspector(app, title, body, width=272):
    return (f'<div style="width:{width}px;flex:none;background:#f9f9fa;border-left:1px solid #e2e2e5;display:flex;flex-direction:column;overflow:hidden">'
            f'<div style="display:flex;border-bottom:1px solid #e2e2e5;padding:0 6px">{title}</div>'
            f'<div style="padding:12px 14px;display:flex;flex-direction:column;gap:10px">{body}</div></div>')


def tabs(items, sel, col):
    return "".join(f'<button style="height:36px;padding:0 12px;font-size:13px;font-weight:500;{"color:" + col + ";box-shadow:inset 0 -2px 0 " + col if i == sel else "color:#6e6e73"}">{t}</button>' for i, t in enumerate(items))


def row(label, control):
    return f'<div style="display:flex;align-items:center;gap:8px"><div style="width:84px;flex:none;font-size:12px;color:#3a3a3c">{label}</div><div style="flex:1;display:flex;gap:6px;align-items:center">{control}</div></div>'


def sect(title):
    return f'<div style="display:flex;align-items:center;gap:6px;font-size:12px;font-weight:600;margin-top:4px">{ic("down",12)}{title}</div>'


def stepper(v):
    return (f'<div style="display:flex;align-items:center;height:28px;border:1px solid #d2d2d7;border-radius:6px;background:#fff">'
            f'<button aria-label="Меньше" style="width:24px;height:26px;display:flex;align-items:center;justify-content:center">{ic("minus",12)}</button>'
            f'<span style="font-size:13px;min-width:34px;text-align:center">{v}</span>'
            f'<button aria-label="Больше" style="width:24px;height:26px;display:flex;align-items:center;justify-content:center">{ic("plus",12)}</button></div>')


def seg(items, sel):
    return ('<div style="display:flex;background:#eef1f5;border-radius:8px;padding:2px">' + "".join(
        f'<button style="height:24px;padding:0 10px;border-radius:6px;font-size:12px;font-weight:500;{"background:var(--soft)!important;color:var(--on)!important" if i == sel else ""}">{t}</button>'
        for i, t in enumerate(items)) + '</div>')


def status(text):
    return f'<div style="height:26px;display:flex;align-items:center;gap:16px;padding:0 12px;background:#f6f6f7;border-top:1px solid #e2e2e5;font-size:12px;color:#6e6e73;flex:none">{text}</div>'


PAPER = """<div style="background:#fff;width:600px;margin:28px auto;padding:64px 72px;box-shadow:0 1px 3px rgba(60,64,67,.15),0 1px 1px rgba(60,64,67,.10);font-family:Georgia,serif;color:#1d1d1f">
<div style="font:700 22px/30px Georgia,serif;margin-bottom:16px">Договор поставки №17</div>
<p style="margin:0 0 12px;font-size:14px;line-height:22px">г. Вильнюс, 20 декабря 2026 г.</p>
<p style="margin:0 0 12px;font-size:14px;line-height:22px">UAB «Поставщик», далее «Поставщик», и UAB «Покупатель», далее «Покупатель», заключили настоящий договор о нижеследующем.</p>
<div style="font:700 15px/22px Georgia,serif;margin:18px 0 8px">1. Предмет договора</div>
<p style="margin:0 0 12px;font-size:14px;line-height:22px">1.1. Поставщик обязуется передать в собственность Покупателя товар, а Покупатель — принять и оплатить его на условиях настоящего договора.</p>
<div style="font:700 15px/22px Georgia,serif;margin:18px 0 8px">3. Сроки поставки</div>
<p style="margin:0;font-size:14px;line-height:22px">3.1. Поставка осуществляется не позднее <span style="background:#d3e3fd">20 января 2027 г.</span> по адресу Покупателя.</p></div>"""


# ---------------------------------------------------------------------------------------------------------------
def web_doc():
    st = strip([[tb("textFormat", "Стиль")], [tb("bold", "Жирный", True), tb("italic", "Курсив"), tb("underline", "Подчёркнутый"), tb("strike", "Зачёркнутый")],
                [tb("textColor", "Цвет текста"), tb("highlighter", "Выделение")],
                [tb("alignLeft", "Влево"), tb("alignCenter", "По центру"), tb("alignRight", "Вправо"), tb("bulletList", "Список"), tb("numberedList", "Нумерация")],
                [tb("picture", "Картинка"), tb("table", "Таблица"), tb("link", "Ссылка")], [tb("comment", "Комментарий"), tb("history", "Версии")]])
    insp = inspector("doc", tabs(["Текст", "Абзац", "Страница"], 0, "#1659D6"),
                     sect("Шрифт") + row("Гарнитура", '<div class="field" style="flex:1;justify-content:space-between">Georgia ' + ic("down", 12) + '</div>')
                     + row("Размер", stepper("14 pt")) + row("Начертание", '<div class="grp">' + tb("bold", "Жирный", True) + tb("italic", "Курсив") + tb("underline", "Подчёркнутый") + '</div>')
                     + sect("Интервалы") + row("Строки", seg(["1,0", "1,15", "1,5", "2,0"], 1)) + row("После абзаца", stepper("6 pt"))
                     + sect("Цвет") + row("Текст", '<div style="display:flex;flex-direction:column;align-items:center;gap:2px">' + ic("textColor", 17) + '<div style="width:20px;height:4px;border-radius:2px;background:#1d1d1f"></div></div>'))
    body = (topbar("doc", "Договор поставки №17", "Сохранено в браузере") + st +
            f'<div style="flex:1;display:flex;min-height:0"><div style="flex:1;background:#ececee;overflow:hidden">{PAPER}</div>{insp}</div>' +
            status("Страница 1 из 3 · 412 слов · русский") )
    return page("DOC42 в браузере", web_chrome("off42.cc/app/doc", body, "doc", "Договор поставки №17 — DOC42"), W, H)


def win_xls():
    cols = ["", "A", "B", "C", "D", "E", "F", "G", "H"]
    data = [["Статья", "Янв", "Фев", "Мар", "Q1", "Апр", "Май", "Июн"], ["Маркетинг", "80 000", "82 000", "88 000", "250 000", "100 000", "104 000", "106 000"],
            ["Разработка", "270 000", "272 000", "278 000", "820 000", "262 000", "264 000", "264 000"], ["Аренда", "32 000", "32 000", "32 000", "96 000", "32 000", "32 000", "32 000"],
            ["Связь", "6 100", "6 100", "6 200", "18 400", "6 400", "6 400", "6 400"], ["Итого", "388 100", "392 100", "404 200", "1 184 400", "400 400", "406 400", "408 400"]]
    cw = [44, 150, 110, 110, 110, 120, 110, 110, 110]
    head = "".join(f'<div style="width:{cw[i]}px;flex:none;height:24px;box-sizing:border-box;display:flex;align-items:center;justify-content:center;font-size:12px;color:{"#0E8A4A;font-weight:600" if c=="E" else "#6e6e73"};background:{"#cdebd9" if c=="E" else "#f6f6f7"};border-right:1px solid #e2e2e5;border-bottom:1px solid #e2e2e5">{c}</div>' for i, c in enumerate(cols))
    rows = ""
    for r in range(1, 23):
        cells = f'<div style="width:44px;flex:none;height:24px;box-sizing:border-box;display:flex;align-items:center;justify-content:center;font-size:12px;color:#6e6e73;background:#f6f6f7;border-right:1px solid #e2e2e5;border-bottom:1px solid #e2e2e5">{r}</div>'
        row_ = data[r - 1] if r <= len(data) else [""] * 8
        for c, v in enumerate(row_):
            sel = r == 3 and c == 4
            cells += (f'<div style="width:{cw[c+1]}px;flex:none;height:24px;box-sizing:border-box;display:flex;align-items:center;justify-content:{"flex-start" if c==0 else "flex-end"};padding:0 6px;font-size:13px;'
                      f'font-weight:{"600" if r in (1,6) else "400"};border-right:1px solid #ececee;border-bottom:1px solid #ececee;{"box-shadow:inset 0 0 0 2px #0E8A4A" if sel else ""}{";background:#0E8A4A12" if c==4 and 1<r<6 and not sel else ""}">{v}</div>')
        rows += f'<div style="display:flex">{cells}</div>'
    st = strip([[tb("cut", "Вырезать"), tb("copy", "Копировать"), tb("paste", "Вставить")], [tb("bold", "Жирный"), tb("italic", "Курсив"), tb("fillColor", "Заливка"), tb("borderAll", "Границы")],
                [tb("alignLeft", "Влево"), tb("alignRight", "Вправо"), tb("number", "Формат числа")], [tb("sum", "Сумма", True), tb("function", "Функция")],
                [tb("sortAsc", "Сортировка"), tb("filter", "Фильтр"), tb("table", "Закрепить")], [tb("chart", "Диаграмма"), tb("filter", "Условное форматирование")]])
    fbar = (f'<div style="display:flex;align-items:center;height:30px;border-bottom:1px solid #e2e2e5;flex:none"><div style="width:80px;text-align:center;font:500 12px Roboto Mono,monospace">E3</div>'
            f'<div style="width:32px;height:100%;display:flex;align-items:center;justify-content:center;border-left:1px solid #e2e2e5;border-right:1px solid #e2e2e5;color:#80868b;font:italic 13px Georgia,serif">fx</div>'
            f'<div style="padding:0 10px;font:13px Roboto Mono,monospace">=SUM(B3:D3)</div></div>')
    sheet_tabs = (f'<div style="height:34px;display:flex;align-items:stretch;background:#f6f6f7;border-top:1px solid #e2e2e5;padding-left:6px;flex:none">{ib("plus","Новый лист",16)}'
                  + "".join(f'<button style="padding:0 16px;font-size:13px;font-weight:500;{"background:#fff!important;color:#0E8A4A!important;box-shadow:inset 0 -2px 0 #0E8A4A,1px 0 0 #e2e2e5,-1px 0 0 #e2e2e5" if i==0 else "color:#3a3a3c"}">{t}</button>' for i, t in enumerate(["Бюджет", "По месяцам", "Справочник"]))
                  + '<div style="flex:1"></div><div style="display:flex;align-items:center;gap:14px;padding:0 12px;font-size:12px;color:#3a3a3c">Сумма: 820 000 · Среднее: 273 333 · Кол-во: 3</div></div>')
    insp = inspector("xls", tabs(["Ячейка", "Число", "Лист"], 1, "#0E8A4A"),
                     sect("Формат числа") + row("Вид", '<div class="field" style="flex:1;justify-content:space-between">Число ' + ic("down", 12) + '</div>')
                     + row("Знаков", stepper("0")) + row("Разделитель", seg(["1 000", "1000"], 0)) + row("Отрицательные", '<div class="field" style="flex:1;color:#b3261e">−1 234</div>')
                     + sect("Выравнивание") + row("По горизонт.", '<div class="grp">' + tb("alignLeft", "Влево") + tb("alignCenter", "По центру") + tb("alignRight", "Вправо", True) + '</div>'))
    inner = topbar("xls", "Бюджет 2027.xlsx", "Сохранено · OneDrive") + st + fbar + \
        f'<div style="flex:1;display:flex;min-height:0"><div style="flex:1;overflow:hidden"><div style="display:flex">{head}</div>{rows}</div>{insp}</div>' + sheet_tabs
    return page("XLS42 на Windows", win_chrome("Бюджет 2027.xlsx — XLS42", inner, "xls"), W, H)


def linux_ppt():
    def slide(w, h, big, n=1):
        t = ["Запуск OFF42", "План релиза", "Платформы", "Сроки"][n - 1]
        return (f'<div style="width:{w}px;height:{h}px;background:#fff;box-shadow:0 1px 3px rgba(60,64,67,.15);position:relative;overflow:hidden;flex:none">'
                f'<div style="position:absolute;left:0;top:0;bottom:0;width:{max(3,w//60)}px;background:#E5671A"></div>'
                f'<div style="position:absolute;left:{w*0.08}px;top:{h*0.38}px;font-size:{w*0.055}px;font-weight:700">{t}</div>'
                f'<div style="position:absolute;left:{w*0.08}px;top:{h*0.38 + w*0.075}px;font-size:{w*0.028}px;color:#6e6e73">Декабрь 2026 · план релиза</div></div>')
    rail = "".join(f'<div style="display:flex;gap:8px;align-items:flex-start"><div style="width:16px;text-align:right;font-size:11px;color:#6e6e73;padding-top:2px">{i}</div>'
                   f'<div style="{"box-shadow:0 0 0 3px #E5671A" if i==1 else ""}">{slide(150,84,False,i)}</div></div>' for i in range(1, 5))
    st = strip([[tb("slideAdd", "Новый слайд"), tb("layers", "Макет")], [tb("textBox", "Надпись", True), tb("picture", "Картинка"), tb("shapes", "Фигуры"), tb("table", "Таблица"), tb("chart", "Диаграмма")],
                [tb("bold", "Жирный"), tb("italic", "Курсив"), tb("textColor", "Цвет")], [tb("transition", "Переход"), tb("slideshow", "Анимация")], [tb("notes", "Заметки")]])
    insp = inspector("ppt", tabs(["Текст", "Фигура", "Расположение"], 2, "#E5671A"),
                     sect("Положение") + row("X / Y", '<div class="field" style="width:70px">48 мм</div><div class="field" style="width:70px">96 мм</div>')
                     + row("Размер", '<div class="field" style="width:70px">160 мм</div><div class="field" style="width:70px">32 мм</div>')
                     + row("Поворот", stepper("0°")) + sect("Порядок") + row("Слой", '<div class="grp">' + tb("bringFront", "Вперёд") + tb("sendBack", "Назад") + '</div>')
                     + row("Выровнять", '<div class="grp">' + tb("alignLeft", "По левому") + tb("alignCenter", "По центру") + tb("alignRight", "По правому") + '</div>'))
    play = f'<button class="pill">{ic("play",16)}Показ</button>'
    inner = topbar("ppt", "Запуск OFF42.odp", "Сохранено", right_extra=play) + st + \
        f'<div style="flex:1;display:flex;min-height:0"><div style="width:200px;flex:none;border-right:1px solid #e2e2e5;padding:14px 10px;display:flex;flex-direction:column;gap:14px;overflow:hidden;background:#fafafa">{rail}</div>' + \
        f'<div style="flex:1;background:#ececee;display:flex;align-items:center;justify-content:center;flex-direction:column;gap:12px"><div style="position:relative">{slide(760,428,True)}<div style="position:absolute;left:44px;top:146px;width:560px;height:112px;box-shadow:0 0 0 1.5px #E5671A"></div></div>' + \
        f'<div style="width:760px;height:70px;background:#fff;border:1px solid #e2e2e5;border-radius:8px;padding:8px 12px;box-sizing:border-box;font-size:13px;color:#6e6e73">Заметки докладчика: напомнить про сроки бета-версии.</div></div>{insp}</div>' + \
        status("Слайд 1 из 12 · Тема «Ясный» · 100 %")
    return page("PPT42 на Linux", linux_chrome("Запуск OFF42.odp — PPT42", inner, "ppt"), W, H)


def start():
    cards = "".join(
        f'<div style="display:flex;flex-direction:column;gap:8px;width:156px"><div style="height:204px;border-radius:12px;background:#fff;box-shadow:inset 0 0 0 1px #e2e2e5{";box-shadow:inset 0 0 0 2px #1659D6" if i==0 else ""};display:flex;align-items:center;justify-content:center;padding:22px;box-sizing:border-box">'
        + (f'<div style="color:#1659D6">{ic("plus",36)}</div>' if i == 0 else '<div style="width:100%;display:flex;flex-direction:column;gap:7px">' + f'<div style="height:9px;width:70%;background:{c}"></div>' + '<div style="height:4px;background:#e2e2e5"></div>' * 7 + '<div style="height:4px;width:60%;background:#e2e2e5"></div></div>')
        + f'</div><div style="font-size:13px;font-weight:500">{t}</div><div style="font-size:12px;color:#6e6e73">{s}</div></div>'
        for i, (t, s, c) in enumerate([("Новый документ", "Начать с пустого файла", ""), ("Письмо", "Шаблон", "#1659D6"), ("Договор", "Шаблон", "#1d1d1f"),
                                        ("Отчёт", "Шаблон", "#0E8A4A"), ("Резюме", "Шаблон", "#6A2BD9"), ("Протокол", "Шаблон", "#E5671A")]))
    side = (f'<div style="width:280px;flex:none;background:#f6f6f7;border-right:1px solid #e2e2e5;padding:32px 28px;box-sizing:border-box;display:flex;flex-direction:column;gap:14px">'
            f'{logo("doc",64,14)}<div style="font-size:24px;font-weight:600">DOC42</div><div style="font-size:14px;line-height:20px;color:#3a3a3c">Документы Word, OpenDocument, RTF и Markdown — открыть, править, сохранить в PDF.</div>'
            f'<button class="pill" style="height:40px;justify-content:center;font-size:14px">{ic("plus",18)}Новый документ</button>'
            f'<button class="out" style="height:40px;justify-content:space-between;font-size:14px"><span style="display:flex;gap:8px;align-items:center">{ic("open",18)}Открыть…</span><span style="color:#6e6e73;font-size:12px">Ctrl+O</span></button>'
            f'<div style="flex:1"></div><div style="font-size:12px;color:#6e6e73;line-height:18px">DOCX · DOC · ODT · RTF · MD · HTML · TXT</div>'
            f'<div class="field" style="justify-content:space-between">Русский {ic("down",12)}</div></div>')
    main = (f'<div style="flex:1;display:flex;flex-direction:column;padding:20px 40px;gap:20px;min-width:0">'
            f'<div style="display:flex;align-items:center;border-bottom:1px solid #e2e2e5">{tabs(["Новый", "Недавние"], 0, "#1659D6")}<div style="flex:1"></div></div>'
            f'<div style="display:flex;gap:8px"><button class="chip on">Все</button><button class="chip">Деловые</button><button class="chip">Личные</button><button class="chip">Учёба</button></div>'
            f'<div style="display:flex;gap:24px;flex-wrap:wrap">{cards}</div></div>')
    top = (f'<div style="height:48px;display:flex;align-items:center;gap:8px;padding:0 12px;border-bottom:1px solid #e2e2e5;flex:none">{ib("menu","Приложения OFF42")}'
           f'<div style="font-size:15px;font-weight:600;letter-spacing:.5px">OFF42</div><div style="flex:1"></div>{ib("help","Справка")}</div>')
    inner = top + f'<div style="flex:1;display:flex;min-height:0">{side}{main}</div>'
    return page("Стартовое окно DOC42", win_chrome("DOC42", inner, "doc"), W, H)


def pdf_win():
    thumbs = "".join(f'<div style="display:flex;flex-direction:column;align-items:center;gap:4px"><div style="width:120px;height:160px;background:#fff;box-shadow:{"0 0 0 3px #D81E35" if i==1 else "0 1px 3px rgba(0,0,0,.15)"};padding:12px;box-sizing:border-box;display:flex;flex-direction:column;gap:5px">'
                     + '<div style="height:6px;width:70%;background:#3a3a3c"></div>' + '<div style="height:3px;background:#e2e2e5"></div>' * 9 + f'</div><div style="font-size:11px;color:#6e6e73">{i}</div></div>' for i in range(1, 4))
    pg = """<div style="background:#fff;width:620px;margin:24px auto;padding:48px 56px;box-shadow:0 1px 3px rgba(60,64,67,.15);font-size:13px;line-height:19px;position:relative">
<div style="font-weight:700;font-size:17px;margin-bottom:10px">АКТ СВЕРКИ ВЗАИМНЫХ РАСЧЁТОВ</div><div style="color:#3a3a3c">за период 01.11.2026 — 30.11.2026 между UAB «Поставщик» и UAB «Покупатель»</div>
<div style="margin-top:18px;display:grid;grid-template-columns:repeat(4,minmax(0,1fr));border-top:1px solid #d2d2d7">
<div style="padding:7px 0;border-bottom:1px solid #eee;font-weight:600">Дата</div><div style="padding:7px 0;border-bottom:1px solid #eee;font-weight:600">Документ</div><div style="padding:7px 0;border-bottom:1px solid #eee;font-weight:600;text-align:right">Дебет</div><div style="padding:7px 0;border-bottom:1px solid #eee;font-weight:600;text-align:right">Кредит</div>
<div style="padding:7px 0;border-bottom:1px solid #eee">03.11</div><div style="padding:7px 0;border-bottom:1px solid #eee"><span style="background:#ffe36e99">Счёт №412</span></div><div style="padding:7px 0;border-bottom:1px solid #eee;text-align:right">12 400,00</div><div style="padding:7px 0;border-bottom:1px solid #eee"></div>
<div style="padding:7px 0;border-bottom:1px solid #eee">17.11</div><div style="padding:7px 0;border-bottom:1px solid #eee">Оплата п/п 88</div><div style="padding:7px 0;border-bottom:1px solid #eee"></div><div style="padding:7px 0;border-bottom:1px solid #eee;text-align:right">12 400,00</div></div>
<div style="margin-top:14px">Сальдо на 30.11.2026: 0,00 EUR.</div>
<div style="margin-top:40px;display:flex;justify-content:space-between;align-items:flex-end"><div>От Покупателя: ____________</div>
<div style="width:150px;height:52px;border:1.5px dashed #D81E35;border-radius:6px;display:flex;align-items:center;justify-content:center;color:#D81E35;font-weight:600">Подписать здесь</div></div>
<div style="position:absolute;left:330px;top:196px;width:26px;height:26px;border-radius:13px 13px 13px 2px;background:#ffcf4d;box-shadow:0 1px 3px rgba(0,0,0,.2)"></div></div>"""
    st = strip([[tb("pointer", "Выбор"), tb("hand", "Рука")], [tb("highlighter", "Выделение", True), tb("pen", "Рисование"), tb("textBox", "Текст"), tb("comment", "Заметка"), tb("shapes", "Фигуры")],
                [tb("sign", "Подпись"), tb("stamp", "Печать"), tb("redact", "Скрыть")], [tb("pages", "Страницы"), tb("rotate", "Повернуть")], [tb("zoomOut", "Меньше"), tb("zoomIn", "Больше")]])
    comments = "".join(f'<div style="border-radius:8px;background:#fff;box-shadow:inset 0 0 0 1px #e2e2e5;padding:10px;display:flex;flex-direction:column;gap:4px"><div style="display:flex;justify-content:space-between;font-size:12px"><b>{a}</b><span style="color:#6e6e73">{t}</span></div><div style="font-size:13px;line-height:18px">{x}</div></div>'
                       for a, t, x in [("Ирина С.", "10:12", "Проверить номер счёта — в 1С он 412/1."), ("Вы", "10:20", "Выделено жёлтым, номер верный.")])
    insp = inspector("pdf", tabs(["Пометки", "Свойства", "Подписи"], 0, "#D81E35"), f'<div class="lab">2 ЗАМЕТКИ</div>{comments}<button class="out" style="justify-content:center">Ответить…</button>')
    inner = topbar("pdf", "Акт сверки за ноябрь.pdf", "Изменён · 2 пометки") + st + \
        f'<div style="flex:1;display:flex;min-height:0"><div style="width:160px;flex:none;border-right:1px solid #e2e2e5;padding:14px 0;display:flex;flex-direction:column;gap:14px;align-items:center;background:#fafafa">{thumbs}</div>' + \
        f'<div style="flex:1;background:#ececee;overflow:hidden">{pg}</div>{insp}</div>' + status("Страница 1 из 3 · 110 % · A4")
    return page("PDF42 на Windows (тёмный акцент пометок)", win_chrome("Акт сверки за ноябрь.pdf — PDF42", inner, "pdf"), W, H)


def eml_web():
    folders = "".join(f'<div style="display:flex;align-items:center;gap:10px;height:34px;padding:0 10px;border-radius:8px;font-size:13px;{"background:var(--soft);color:var(--on);font-weight:600" if i==0 else ""}">{ic(n,17)}<span style="flex:1">{t}</span><span style="font-size:12px;color:#6e6e73">{c}</span></div>'
                      for i, (n, t, c) in enumerate([("inbox", "Входящие", "2"), ("send", "Отправленные", ""), ("file", "Черновики", "1"), ("star", "Помеченные", ""), ("trash", "Корзина", "")]))
    rows = "".join(
        f'<div style="display:flex;gap:12px;padding:10px 14px;border-bottom:1px solid #eeeef0;{"background:var(--soft)" if i==0 else ""}"><div style="width:32px;height:32px;border-radius:16px;background:{c};color:#fff;display:flex;align-items:center;justify-content:center;font-size:12px;font-weight:600;flex:none">{ini}</div>'
        f'<div style="flex:1;min-width:0"><div style="display:flex;justify-content:space-between;font-size:13px;font-weight:{"700" if u else "400"}"><span>{n}</span><span style="font-size:12px;color:#6e6e73;font-weight:400">{t}</span></div>'
        f'<div style="font-size:13px;font-weight:{"600" if u else "400"};white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{s}</div><div style="font-size:12px;color:#6e6e73;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{p}</div></div></div>'
        for i, (ini, c, n, t, s, p, u) in enumerate([
            ("ИС", "#C2185B", "Ирина Соколова", "10:02", "Договор поставки №17 — правки", "Посмотрела договор. По п. 3.1 предлагаю…", True),
            ("АК", "#188038", "Алексей Ким", "Вчера", "Бюджет 2027 — финальная версия", "Во вложении таблица…", True),
            ("ОТ", "#6A2BD9", "Ольга Титова", "Пт", "Фото с выставки", "Отобрала 9 лучших.", False),
            ("БУ", "#1659D6", "Бухгалтерия", "Пт", "Акт сверки за ноябрь", "Просим подписать до 25 декабря.", False)]))
    reading = (f'<div style="flex:1;padding:24px 32px;display:flex;flex-direction:column;gap:14px;min-width:0">'
               f'<div style="font-size:20px;font-weight:600">Договор поставки №17 — правки</div>'
               f'<div style="display:flex;align-items:center;gap:10px"><div style="width:36px;height:36px;border-radius:18px;background:#C2185B;color:#fff;display:flex;align-items:center;justify-content:center;font-weight:600">ИС</div>'
               f'<div style="flex:1"><div style="font-size:13px;font-weight:600">Ирина Соколова</div><div style="font-size:12px;color:#6e6e73">кому: мне · 10:02</div></div>'
               f'<button class="out">{ic("reply",16)}Ответить</button><button class="out">Переслать</button></div>'
               f'<div style="font-size:14px;line-height:22px;max-width:640px">Добрый день!<br><br>Посмотрела договор. По п. 3.1 предлагаю перенести дату поставки на 20 января 2027 г. Правки — во вложении.<br><br>Ирина</div>'
               f'<div style="display:flex;gap:12px;align-items:center;width:320px;border-radius:12px;box-shadow:inset 0 0 0 1px #e2e2e5;padding:10px">{logo("doc",32,8)}<div style="flex:1"><div style="font-size:13px;font-weight:500">Договор_17_правки.docx</div><div style="font-size:12px;color:#6e6e73">188 КБ · открыть в DOC42</div></div></div></div>')
    top = (f'<div style="height:52px;display:flex;align-items:center;gap:10px;padding:0 12px;background:#f6f6f7;border-bottom:1px solid #e2e2e5;flex:none">{logo("eml",26,6)}<div style="font-size:14px;font-weight:600;width:170px">EML42</div>'
           f'<div style="width:420px;height:32px;border-radius:16px;background:#eef1f5;display:flex;align-items:center;gap:8px;padding:0 12px;color:#6e6e73">{ic("search",16)}Поиск в почте</div><div style="flex:1"></div>'
           f'{ib("settings","Настройки")}<div style="width:30px;height:30px;border-radius:15px;background:#2563EB;color:#fff;display:flex;align-items:center;justify-content:center;font-size:12px;font-weight:600">С</div></div>')
    inner = top + (f'<div style="flex:1;display:flex;min-height:0"><div style="width:220px;flex:none;padding:12px 10px;display:flex;flex-direction:column;gap:2px;border-right:1px solid #e2e2e5;background:#fafafa">'
                   f'<button class="pill" style="height:40px;margin-bottom:10px;font-size:14px">{ic("pen",18)}Написать</button>{folders}</div>'
                   f'<div style="width:380px;flex:none;border-right:1px solid #e2e2e5;overflow:hidden"><div style="display:flex;gap:6px;padding:10px 14px;border-bottom:1px solid #e2e2e5"><button class="chip on">Все</button><button class="chip">Непрочитанные</button><button class="chip">Вложения</button></div>{rows}</div>{reading}</div>')
    return page("EML42 в браузере", web_chrome("off42.cc/app/mail", inner, "eml", "Входящие — EML42"), W, H)


def cal_win():
    days = ["Пн 14", "Вт 15", "Ср 16", "Чт 17", "Пт 18", "Сб 19", "Вс 20"]
    hours = list(range(8, 20))
    colw, rowh = 150, 52
    head = "".join(f'<div style="width:{colw}px;flex:none;height:44px;display:flex;align-items:center;justify-content:center;font-size:13px;font-weight:{"700;color:#E11D48" if i==6 else "500"};border-left:1px solid #e2e2e5">{d}</div>' for i, d in enumerate(days))
    grid = "".join(f'<div style="display:flex;height:{rowh}px"><div style="width:56px;flex:none;font-size:11px;color:#6e6e73;text-align:right;padding-right:8px;box-sizing:border-box;margin-top:-7px">{h}:00</div>'
                   + "".join(f'<div style="width:{colw}px;flex:none;border-left:1px solid #e2e2e5;border-top:1px solid #eeeef0;box-sizing:border-box{";background:#fff5f7" if i==6 else ""}"></div>' for i in range(7)) + '</div>' for h in hours)
    ev = lambda d, h0, h1, t, sub, c, soft: (f'<div style="position:absolute;left:{56 + d*colw + 4}px;top:{44 + (h0-8)*rowh + 2}px;width:{colw-10}px;height:{(h1-h0)*rowh - 4}px;border-radius:6px;background:{soft};box-shadow:inset 3px 0 0 {c};padding:6px 8px 6px 10px;box-sizing:border-box;font-size:12px;overflow:hidden">'
                                             f'<div style="font-weight:600">{t}</div><div style="color:#3a3a3c">{sub}</div></div>')
    events = (ev(0, 9, 10, "Планёрка", "09:00–10:00", "#E11D48", "#F9D2DB") + ev(1, 11, 12.5, "Обзор бюджета", "XLS42 · Бюджет 2027", "#0E8A4A", "#CDEBD9")
              + ev(3, 15, 16, "Созвон по проекту", "COM42 · ссылка", "#5B53F0", "#DEDCFC") + ev(4, 10, 11, "Подписать акт", "PDF42", "#D81E35", "#F8D3D8")
              + ev(6, 17, 18, "Тренировка", "17:00–18:00", "#D97706", "#F8E2C2") + ev(2, 13, 14, "Обед с партнёрами", "Gedimino pr. 12", "#E11D48", "#F9D2DB"))
    now = f'<div style="position:absolute;left:{56+6*colw}px;top:{44+(14.5-8)*rowh}px;width:{colw}px;height:2px;background:#E11D48"></div>'
    mini_days = "".join(f'<div style="height:26px;display:flex;align-items:center;justify-content:center;font-size:12px;{"background:#E11D48;color:#fff;border-radius:13px;font-weight:600" if n==20 else ("color:#b0b0b5" if n>31 else "")}">{n if n<=31 else n-31}</div>' for n in range(1, 36))
    cals = "".join(f'<label style="display:flex;align-items:center;gap:8px;font-size:13px;height:28px"><span style="width:14px;height:14px;border-radius:4px;background:{c}"></span>{t}</label>' for c, t in [("#E11D48", "Работа"), ("#D97706", "Личное"), ("#5B53F0", "Звонки COM42"), ("#0F7C86", "Google · подписка")])
    side = (f'<div style="width:240px;flex:none;border-right:1px solid #e2e2e5;padding:14px;display:flex;flex-direction:column;gap:14px;background:#fafafa">'
            f'<button class="pill" style="height:40px;font-size:14px">{ic("plus",18)}Событие</button>'
            f'<div style="font-size:13px;font-weight:600">Декабрь 2026</div><div style="display:grid;grid-template-columns:repeat(7,minmax(0,1fr));gap:2px">{mini_days}</div>'
            f'<div class="lab">КАЛЕНДАРИ</div>{cals}<button class="out" style="justify-content:center">{ic("upload",16)}Импорт .ics…</button></div>')
    top = (f'<div style="height:48px;display:flex;align-items:center;gap:8px;padding:0 12px;background:#f6f6f7;border-bottom:1px solid #e2e2e5;flex:none">{logo("cal",26,6)}'
           f'<div style="font-size:15px;font-weight:600;width:200px">14–20 декабря 2026</div>{ib("back","Назад")}<button class="out" style="height:28px">Сегодня</button>'
           f'<div style="flex:1"></div>{seg(["День","Неделя","Месяц","Год"],1)}<div style="width:200px;height:32px;border-radius:16px;background:#eef1f5;display:flex;align-items:center;gap:8px;padding:0 12px;color:#6e6e73;margin-left:8px">{ic("search",16)}Поиск</div></div>')
    inner = top + f'<div style="flex:1;display:flex;min-height:0">{side}<div style="flex:1;position:relative;overflow:hidden"><div style="display:flex;padding-left:56px;border-bottom:1px solid #e2e2e5">{head}</div>{grid}{events}{now}</div></div>'
    return page("CAL42 на Windows — неделя", win_chrome("Календарь — CAL42", inner, "cal"), W, H)


def com_linux():
    chats = "".join(
        f'<div style="display:flex;gap:10px;padding:10px 12px;border-radius:8px;{"background:var(--soft)" if i==0 else ""}"><div style="width:36px;height:36px;border-radius:18px;background:{c};color:#fff;display:flex;align-items:center;justify-content:center;font-size:12px;font-weight:600;flex:none">{ini}</div>'
        f'<div style="flex:1;min-width:0"><div style="display:flex;justify-content:space-between;font-size:13px;font-weight:600"><span>{n}</span><span style="font-size:11px;color:#6e6e73;font-weight:400">{t}</span></div><div style="font-size:12px;color:#6e6e73;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{m}</div></div></div>'
        for i, (ini, c, n, t, m) in enumerate([("ИС", "#C2185B", "Ирина Соколова", "10:05", "Пропущенный звонок"), ("ЗП", "#5B53F0", "Запуск OFF42 · 6", "09:40", "Алексей: бета в пятницу"),
                                                ("АК", "#188038", "Алексей Ким", "Вчера", "Таблица во вложении"), ("МП", "#3a3a3c", "Максим Петров", "Вт", "Ок, до четверга")]))
    bub = lambda me, t, time: (f'<div style="align-self:{"flex-end" if me else "flex-start"};max-width:420px;background:{"var(--soft)" if me else "#f2f2f4"};color:{"var(--on)" if me else "#1d1d1f"};border-radius:16px;{"border-bottom-right-radius:4px" if me else "border-bottom-left-radius:4px"};padding:9px 13px;font-size:14px;line-height:20px">{t}<div style="font-size:11px;opacity:.7;text-align:right">{time}</div></div>')
    call = ('<div style="position:absolute;right:20px;bottom:86px;width:380px;height:250px;border-radius:12px;background:#1f1f21;box-shadow:0 12px 32px rgba(0,0,0,.3);overflow:hidden;display:flex;flex-direction:column">'
            '<div style="flex:1;position:relative;background:linear-gradient(160deg,#2b2a4a,#3c3560);display:flex;align-items:center;justify-content:center"><div style="width:76px;height:76px;border-radius:38px;background:#C2185B;color:#fff;display:flex;align-items:center;justify-content:center;font-size:28px">ИС</div>'
            '<div style="position:absolute;right:10px;top:10px;width:84px;height:60px;border-radius:8px;background:#4a4a52"></div><div style="position:absolute;left:10px;top:10px;color:#fff;font-size:12px">Ирина Соколова · 04:12</div></div>'
            '<div style="display:flex;justify-content:center;gap:12px;padding:10px">' + "".join(f'<button aria-label="{t}" style="width:40px;height:40px;border-radius:20px;background:{bg};display:flex;align-items:center;justify-content:center">{ic(n,18,"#fff")}</button>' for n, t, bg in [("mic", "Микрофон", "#3a3a3c"), ("video", "Камера", "#3a3a3c"), ("share", "Экран", "#3a3a3c"), ("hangup", "Завершить", "#d32f2f")]) + '</div></div>')
    head = (f'<div style="height:56px;display:flex;align-items:center;gap:10px;padding:0 16px;border-bottom:1px solid #e2e2e5;flex:none"><div style="width:36px;height:36px;border-radius:18px;background:#C2185B;color:#fff;display:flex;align-items:center;justify-content:center;font-weight:600">ИС</div>'
            f'<div style="flex:1"><div style="font-size:14px;font-weight:600">Ирина Соколова</div><div style="font-size:12px;color:#188038">в сети</div></div>{ib("phone","Аудиозвонок")}{ib("video","Видеозвонок")}{ib("more","Ещё")}</div>')
    msgs = (f'<div style="flex:1;display:flex;flex-direction:column;gap:10px;padding:18px 24px;overflow:hidden">{bub(False,"Привет! Посмотри правки к договору, я поменяла дату в п. 3.1.","09:12")}'
            f'<div style="align-self:flex-start;display:flex;gap:12px;align-items:center;width:320px;border-radius:12px;box-shadow:inset 0 0 0 1px #e2e2e5;padding:10px">{logo("doc",32,8)}<div style="flex:1"><div style="font-size:13px;font-weight:500">Договор_17_правки.docx</div><div style="font-size:12px;color:#6e6e73">188 КБ · открыть в DOC42</div></div></div>'
            f'{bub(True,"Понял, 20 января подходит. Созвонимся в четверг?","09:30")}{bub(False,"Да, давай сейчас коротко.","10:04")}</div>')
    compose = (f'<div style="display:flex;align-items:center;gap:8px;padding:10px 16px;border-top:1px solid #e2e2e5;flex:none">{ib("attach","Вложение")}'
               f'<div style="flex:1;height:36px;border-radius:18px;background:#eef1f5;display:flex;align-items:center;padding:0 14px;color:#6e6e73;font-size:14px">Сообщение</div>{ib("mic","Голосовое")}<button class="pill">{ic("send",16)}Отправить</button></div>')
    top = (f'<div style="height:48px;display:flex;align-items:center;gap:8px;padding:0 12px;background:#f6f6f7;border-bottom:1px solid #e2e2e5;flex:none">{logo("com",26,6)}<div style="font-size:14px;font-weight:600;width:250px">COM42</div>'
           f'<div style="width:280px;height:32px;border-radius:16px;background:#eef1f5;display:flex;align-items:center;gap:8px;padding:0 12px;color:#6e6e73">{ic("search",16)}Поиск людей и чатов</div><div style="flex:1"></div>'
           f'<button class="out">{ic("link",16)}Звонок по ссылке</button>{ib("person","Контакты")}</div>')
    inner = top + (f'<div style="flex:1;display:flex;min-height:0;position:relative"><div style="width:320px;flex:none;border-right:1px solid #e2e2e5;padding:8px;display:flex;flex-direction:column;gap:2px;background:#fafafa">'
                   f'<div style="display:flex;border-bottom:1px solid #e2e2e5;margin-bottom:6px">{tabs(["Чаты","Звонки","Контакты"],0,"#5B53F0")}</div>{chats}</div>'
                   f'<div style="flex:1;display:flex;flex-direction:column;min-width:0">{head}{msgs}{compose}</div>{call}</div>')
    return page("COM42 на Linux — чат и звонок", linux_chrome("Ирина Соколова — COM42", inner, "com"), W, H)


def not_web():
    card = lambda x, y, w, t, body, c: (f'<div style="position:absolute;left:{x}px;top:{y}px;width:{w}px;background:{c};border-radius:12px;padding:14px;box-shadow:0 1px 3px rgba(0,0,0,.12);font-size:13px;line-height:19px;box-sizing:border-box">'
                                        f'<div style="font-size:15px;font-weight:600;margin-bottom:6px">{t}</div>{body}</div>')
    wall = ('<div style="flex:1;position:relative;overflow:hidden;background-color:#faf8f4;background-image:radial-gradient(#d9d4ca 1px,transparent 1px);background-size:22px 22px">'
            '<div style="position:absolute;left:40px;top:36px;width:640px;height:330px;border-radius:16px;background:#f8e2c255;box-shadow:inset 0 0 0 1.5px #e9c48e"></div>'
            '<div style="position:absolute;left:56px;top:46px;font-size:13px;font-weight:600;color:#5A3102">Запуск · 3 карточки</div>'
            + card(60, 80, 280, "План недели", '<div>☐ Видеоплеер IMG42</div><div>☑ <s>Звонки в COM42</s></div><div>☐ Импорт контактов</div><div>☐ Android на новой системе</div>', "#fff")
            + card(370, 80, 280, "Идеи", "Чек-листы прямо в карточках, связи между заметками, экспорт стены в PDF.<div style='margin-top:8px;color:#D97706'>#идеи</div>", "#FFF4D6")
            + card(200, 250, 300, "Ссылки", '<div style="color:#1659D6">off42.cc/app</div><div style="color:#1659D6">login.dannie.cc</div>', "#E8F1FD")
            + card(800, 120, 300, "Встреча 18.12", "Решили: две дизайн-системы, Android — кросс-платформенная. Следующий шаг — Windows и веб.", "#fff")
            + card(860, 380, 260, "Покупки", "<div>☐ Кабель USB-C</div><div>☐ Бумага A4</div>", "#E7F6EC")
            + '<svg style="position:absolute;left:0;top:0" width="1440" height="800" aria-hidden="true"><path d="M650 140 C 720 140, 730 170, 800 170" stroke="#D97706" stroke-width="2" stroke-dasharray="6 5" fill="none"></path></svg></div>')
    list_ = "".join(f'<div style="padding:8px 10px;border-radius:8px;{"background:var(--soft)" if i==0 else ""}"><div style="font-size:13px;font-weight:600">{t}</div><div style="font-size:12px;color:#6e6e73">{d}</div></div>'
                    for i, (t, d) in enumerate([("Запуск OFF42", "Стена · 5 карточек"), ("Рецепты", "Список · 12"), ("Книги 2027", "Список · 8"), ("Дом", "Стена · 3")]))
    st = strip([[tb("plus", "Заметка"), tb("list", "Чек-лист"), tb("link", "Ссылка"), tb("attach", "Файл")], [tb("dashedFrame", "Группа") if "dashedFrame" in A.I else tb("layers", "Группа"), tb("line", "Связать", True) if "line" in A.I else tb("link", "Связать", True)],
                [tb("zoomOut", "Меньше"), tb("zoomIn", "Больше")], [tb("download", "Экспорт")]])
    top = (f'<div style="height:48px;display:flex;align-items:center;gap:8px;padding:0 12px;background:#f6f6f7;flex:none">{logo("not",26,6)}<div style="font-size:14px;font-weight:600">Запуск OFF42</div><div style="font-size:12px;color:#6e6e73">Стена · сохранено</div><div style="flex:1"></div>'
           f'{seg(["Стена","Список"],0)}<div style="width:200px;height:32px;border-radius:16px;background:#eef1f5;display:flex;align-items:center;gap:8px;padding:0 12px;color:#6e6e73;margin-left:8px">{ic("search",16)}Поиск</div><button class="pill">{ic("share",16)}Поделиться</button></div>')
    inner = top + st + (f'<div style="flex:1;display:flex;min-height:0"><div style="width:220px;flex:none;border-right:1px solid #e2e2e5;padding:10px;display:flex;flex-direction:column;gap:2px;background:#fafafa">'
                        f'<button class="pill" style="height:36px;margin-bottom:8px">{ic("plus",16)}Новая заметка</button>{list_}</div>{wall}</div>')
    return page("NOT42 в браузере — стена", web_chrome("off42.cc/app/notes", inner, "not", "Запуск OFF42 — NOT42"), W, H)


def video_win():
    frame = ('<div style="flex:1;display:flex;align-items:center;justify-content:center;background:#111113;position:relative;min-height:0">'
             '<div style="width:760px;height:428px;background:linear-gradient(160deg,#6a7fb5 0%,#b98c6e 55%,#3a3226 100%);position:relative;border-radius:2px">'
             '<div style="position:absolute;left:60px;bottom:70px;width:150px;height:150px;border-radius:75px;background:#f1c27d55"></div>'
             '<div style="position:absolute;left:50%;bottom:22px;transform:translateX(-50%);background:#000a;color:#fff;font-size:15px;padding:4px 10px;border-radius:4px">Добро пожаловать на выставку</div></div>'
             '<div style="position:absolute;right:16px;top:14px;display:flex;gap:6px">'
             + "".join(f'<span style="background:#ffffff1f;color:#f2f2f4;font-size:12px;padding:3px 8px;border-radius:6px">{t}</span>' for t in ["1080p · 30 к/с", "Субтитры: RU"]) + '</div></div>')
    transport = (f'<div style="display:flex;align-items:center;gap:10px;padding:8px 16px;background:#1b1b1d;color:#f2f2f4;flex:none">'
                 + "".join(f'<button aria-label="{t}" style="width:32px;height:32px;display:flex;align-items:center;justify-content:center;color:#f2f2f4">{ic(n,18,"#f2f2f4")}</button>' for n, t in [("back", "Кадр назад"), ("play", "Воспроизвести")])
                 + f'<span style="font:13px Roboto Mono,monospace">00:42 / 03:18</span><div style="flex:1;height:4px;border-radius:2px;background:#3a3a3d;position:relative"><div style="width:21%;height:4px;border-radius:2px;background:#8B5CF6"></div><div style="position:absolute;left:21%;top:-5px;width:14px;height:14px;border-radius:7px;background:#fff;transform:translateX(-7px)"></div></div>'
                 + "".join(f'<button aria-label="{t}" style="height:28px;padding:0 8px;border-radius:6px;color:#f2f2f4;font-size:12px;display:flex;align-items:center;gap:4px">{x}</button>' for t, x in [("Скорость", "1×"), ("Громкость", ic("mic", 16, "#f2f2f4")), ("Субтитры", "CC"), ("Во весь экран", ic("expand", 16, "#f2f2f4"))]) + '</div>')
    thumbs = lambda n, c: "".join(f'<div style="width:46px;height:38px;flex:none;background:{c[i%len(c)]};border-right:1px solid #0003"></div>' for i in range(n))
    clipc = ["#6a7fb5", "#8a7a8e", "#b98c6e", "#7a6a5a"]
    clip2 = ["#3c4a3a", "#5a6a4a", "#4a5a3a"]
    timeline = (f'<div style="background:#f6f6f7;border-top:1px solid #e2e2e5;padding:10px 16px 12px;display:flex;flex-direction:column;gap:6px;flex:none">'
                f'<div style="display:flex;align-items:center;gap:8px"><div class="lab" style="width:80px">МОНТАЖ</div>'
                f'<div style="display:flex;justify-content:space-between;flex:1;font:11px Roboto Mono,monospace;color:#6e6e73">' + "".join(f'<span>{m}:{x:02d}</span>' for m, x in [(0,0),(0,30),(1,0),(1,30),(2,0),(2,30),(3,0)]) + '</div></div>'
                f'<div style="display:flex;align-items:center;gap:8px;position:relative"><div style="width:80px;font-size:12px;color:#3a3a3c;display:flex;gap:6px;align-items:center">{ic("video",16)}Видео</div>'
                f'<div style="flex:1;display:flex;gap:3px;height:44px;position:relative">'
                f'<div style="display:flex;overflow:hidden;border-radius:6px;box-shadow:0 0 0 2px #6A2BD9;width:520px;position:relative">{thumbs(12, clipc)}'
                f'<div style="position:absolute;left:0;top:0;bottom:0;width:10px;background:#6A2BD9;border-radius:6px 0 0 6px"></div><div style="position:absolute;right:0;top:0;bottom:0;width:10px;background:#6A2BD9;border-radius:0 6px 6px 0"></div>'
                f'<div style="position:absolute;left:14px;top:3px;font-size:11px;color:#fff;font-weight:600">выставка_01.mp4</div></div>'
                f'<div style="display:flex;overflow:hidden;border-radius:6px;width:300px;opacity:.95">{thumbs(7, clip2)}<div style="position:absolute;margin:3px 6px;font-size:11px;color:#fff;font-weight:600">стенд.mov</div></div>'
                f'<div style="position:absolute;left:220px;top:-30px;bottom:-34px;width:2px;background:#E11D48"></div></div></div>'
                f'<div style="display:flex;align-items:center;gap:8px"><div style="width:80px;font-size:12px;color:#3a3a3c;display:flex;gap:6px;align-items:center">{ic("mic",16)}Звук</div>'
                f'<div style="flex:1;height:26px;border-radius:6px;background:#E2D5F8;overflow:hidden;display:flex;align-items:center;gap:2px;padding:0 4px">'
                + "".join(f'<div style="width:3px;flex:none;height:{6 + (i*37)%18}px;background:#6A2BD9;border-radius:1px"></div>' for i in range(170)) + '</div></div></div>')
    st = strip([[tb("play", "Воспроизвести")], [tb("cut", "Разрезать", True), tb("crop", "Обрезать"), tb("trash", "Удалить фрагмент")], [tb("plus", "Добавить клип"), tb("text", "Титр"), tb("comment", "Субтитры")],
                [tb("adjust", "Цвет"), tb("rotate", "Повернуть")], [tb("picture", "Стоп-кадр")]])
    export = f'<button class="pill">{ic("download",16)}Экспорт…</button>'
    insp = inspector("img", tabs(["Клип", "Звук", "Экспорт"], 0, "#6A2BD9"),
                     sect("Фрагмент") + row("Начало", '<div class="field" style="flex:1;font-family:Roboto Mono,monospace">00:04.20</div>') + row("Конец", '<div class="field" style="flex:1;font-family:Roboto Mono,monospace">01:34.00</div>')
                     + row("Скорость", seg(["0,5×", "1×", "2×"], 1)) + row("Громкость", stepper("100 %"))
                     + sect("Экспорт") + row("Формат", '<div class="field" style="flex:1;justify-content:space-between">MP4 (H.264) ' + ic("down", 12) + '</div>')
                     + row("Размер", seg(["720p", "1080p", "4K"], 1)) + row("Длительность", '<span style="font-size:13px">2 мин 52 с · ≈ 64 МБ</span>'))
    inner = topbar("img", "Выставка — монтаж", "Изменено · 2 клипа", right_extra=export) + st + \
        f'<div style="flex:1;display:flex;min-height:0"><div style="flex:1;display:flex;flex-direction:column;min-width:0">{frame}{transport}{timeline}</div>{insp}</div>'
    return page("IMG42 на Windows — видео: просмотр и монтаж", win_chrome("Выставка — монтаж — IMG42", inner, "img"), W, H)


def main():
    sw = lambda c, n, v: (f'<div style="display:flex;flex-direction:column;gap:6px;width:130px"><div style="height:44px;border-radius:8px;background:{c};box-shadow:inset 0 0 0 1px rgba(0,0,0,.08)"></div>'
                          f'<div style="font-size:13px;font-weight:600">{n}</div><div style="font:12px Roboto Mono,monospace;color:#6e6e73">{v}</div></div>')
    neutrals = "".join(sw(*x) for x in [("#ffffff", "bg / paper", "#FFFFFF"), ("#f6f6f7", "chrome", "#F6F6F7"), ("#edf1f7", "toolbar", "#EDF1F7"), ("#eef1f5", "field", "#EEF1F5"),
                                         ("#e2e2e5", "line", "#E2E2E5"), ("#d2d2d7", "line-strong", "#D2D2D7"), ("#6e6e73", "muted", "#6E6E73"), ("#1d1d1f", "text", "#1D1D1F")])
    hosts = "".join(
        f'<div style="width:400px;display:flex;flex-direction:column;gap:10px"><div style="font-size:16px;font-weight:600">{t}</div>'
        f'<div style="border-radius:10px;overflow:hidden;box-shadow:0 0 0 1px #c4c4c7">{bar}</div><div style="font-size:13px;line-height:19px;color:#3a3a3c">{x}</div></div>'
        for t, bar, x in [
            ("Windows · win42", '<div style="height:32px;display:flex;align-items:center;background:#f3f3f3;font-size:12px;padding-left:12px;gap:8px">' + logo("xls", 16, 3) + '<span style="flex:1">Бюджет 2027.xlsx — XLS42</span>' + "".join(f'<span style="width:46px;height:32px;display:flex;align-items:center;justify-content:center">{ic(n,14)}</span>' for n in ["minus", "expand", "close"]) + '</div>',
             "Системная рамка Windows 11 (Mica), кнопки окна справа. Шрифт Segoe UI Variable. Меню, сочетания Ctrl, контекстные меню и диалоги — родные."),
            ("Linux · egui42", '<div style="height:36px;display:flex;align-items:center;background:#ebebed;font-size:13px;font-weight:600;padding:0 10px;gap:8px"><span style="flex:1;text-align:center">Запуск OFF42.odp — PPT42</span>' + "".join(f'<span style="width:24px;height:24px;border-radius:12px;background:#e0e0e2;display:flex;align-items:center;justify-content:center">{ic(n,12)}</span>' for n in ["minus", "expand", "close"]) + '</div>',
             "Рамку рисует окружение (GNOME, KDE); заголовок по центру, круглые кнопки. Шрифт Inter или системный. Сочетания Ctrl, файлы через портал."),
            ("Веб · web kit — эталон", '<div style="height:36px;display:flex;align-items:center;background:#fff;padding:0 10px;gap:8px"><span style="flex:1;height:24px;border-radius:12px;background:#eef1f5;font-size:12px;display:flex;align-items:center;padding:0 12px;color:#3a3a3c">off42.cc/app/doc</span></div>',
             "Без системной рамки: верхняя панель приложения сразу под адресной строкой. Системный шрифт. Ctrl+N не перехватывается — браузер оставляет его себе.")])
    rules = "".join(
        f'<div style="width:300px;display:flex;flex-direction:column;gap:6px"><div style="font-size:15px;font-weight:600">{t}</div><div style="font-size:13px;line-height:19px;color:#3a3a3c">{x}</div></div>'
        for t, x in [
            ("Одна система на три среды", "Веб-набор — эталон. Windows и Linux повторяют его окна, панели и элементы; отличаются только рамка окна, шрифт и родные меню и диалоги. Экраны Mac не копируем."),
            ("Окно редактора", "Верхняя панель 48: значок приложения (переключатель), название и состояние, меню, Отменить/Повторить, поиск, Поделиться, инспектор. Под ней полоса инструментов из групп, ниже рабочая область: слева миниатюры 200, справа инспектор 272."),
            ("Капсулы — только действия и поиск", "Капсулой рисуются кнопки действий (Новый документ, Поделиться, Показ) и поиск. Чипы, переключатели, поля и счётчики — 8, сегменты внутри — 6, вкладки разделов — с подчёркиванием. Как на Android."),
            ("Плотность для мыши", "Кнопки инструментов 30×26 со значками 17, строки списков 32–36, строки таблицы 24, поля 28. На сенсорном экране Windows и в вебе на планшете — 44."),
            ("Цвет приложения", "Оттенок приложения — у включённых инструментов, выделения, активной вкладки и главной кнопки. Документ, лист и слайд всегда белые; в тёмной теме темнеют только хром и стол."),
            ("Клавиатура", "Одни и те же сочетания везде: Ctrl+S, Ctrl+Z/Y, Ctrl+F, Ctrl+P, F5 — показ. Все команды есть в меню; Tab проходит панели по порядку, фокус — кольцо цвета приложения.")])
    comps = f"""
<div style="{appvars('doc')}display:flex;flex-direction:column;gap:12px;width:400px">
 <div class="lab">ВЕРХНЯЯ ПАНЕЛЬ И ПОЛОСА ИНСТРУМЕНТОВ</div>
 <div style="border-radius:8px;overflow:hidden;box-shadow:0 0 0 1px #e2e2e5">{strip([[tb('bold','Жирный',True),tb('italic','Курсив'),tb('underline','Подчёркнутый')],[tb('alignLeft','Влево'),tb('bulletList','Список')],[tb('picture','Картинка'),tb('table','Таблица')]])}</div>
 <div style="font-size:13px;line-height:19px;color:#3a3a3c">Группы — подложка 4,5 %, линия 8 %, радиус 8, между группами 8, между кнопками 2. Включённый инструмент — 18 % цвета приложения и значок в его цвете.</div>
 <div class="lab">КНОПКИ</div>
 <div style="display:flex;gap:10px;align-items:center"><button class="pill">{ic('plus',16)}Новый документ</button><button class="out">{ic('open',16)}Открыть…</button><button class="menu" style="color:#1659D6;font-weight:500">Отмена</button></div>
 <div class="lab">ПОИСК</div>
 <div style="width:260px;height:32px;border-radius:16px;background:#eef1f5;display:flex;align-items:center;gap:8px;padding:0 12px;color:#6e6e73">{ic('search',16)}Поиск</div>
</div>
<div style="{appvars('doc')}display:flex;flex-direction:column;gap:12px;width:300px">
 <div class="lab">ИНСПЕКТОР</div>
 <div style="border-radius:8px;box-shadow:0 0 0 1px #e2e2e5;background:#f9f9fa;overflow:hidden"><div style="display:flex;border-bottom:1px solid #e2e2e5;padding:0 6px">{tabs(['Текст','Абзац','Страница'],0,'#1659D6')}</div>
 <div style="padding:12px 14px;display:flex;flex-direction:column;gap:10px">{sect('Шрифт')}{row('Гарнитура','<div class="field" style="flex:1">Georgia</div>')}{row('Размер',stepper('14 pt'))}{row('Строки',seg(['1,0','1,15','1,5'],1))}</div></div>
 <div style="font-size:13px;line-height:19px;color:#3a3a3c">Разделы — вкладки с подчёркиванием; секции сворачиваются; подписи 84, поля 28, счётчик «− 14 +», переключатель 8/6.</div>
</div>
<div style="{appvars('doc')}display:flex;flex-direction:column;gap:12px;width:300px">
 <div class="lab">ЧИПЫ И ВКЛАДКИ</div>
 <div style="display:flex;gap:6px"><button class="chip on">Все</button><button class="chip">Деловые</button><button class="chip">Личные</button></div>
 <div style="display:flex;border-bottom:1px solid #e2e2e5">{tabs(['Новый','Недавние'],0,'#1659D6')}</div>
 <div class="lab">МЕНЮ</div>
 <div style="width:220px;background:#fff;border-radius:8px;box-shadow:0 0 0 1px rgba(0,0,0,.06),0 8px 24px rgba(0,0,0,.14);padding:4px">{''.join(f'<div style="display:flex;justify-content:space-between;height:28px;align-items:center;padding:0 10px;border-radius:5px;font-size:13px;{"background:#d3e3fd" if i==1 else ""}"><span>{a}</span><span style="color:#6e6e73;font-size:12px">{b}</span></div>' for i,(a,b) in enumerate([('Новый','Ctrl+N'),('Открыть…','Ctrl+O'),('Сохранить','Ctrl+S'),('Печать…','Ctrl+P')]))}</div>
 <div class="lab">УВЕДОМЛЕНИЕ</div>
 <div style="background:#30333a;color:#f1f3f4;border-radius:8px;height:40px;display:flex;align-items:center;justify-content:space-between;padding:0 6px 0 14px;font-size:13px">Сохранено в «Загрузки»<button style="color:#8ab4f8!important;font-weight:600;padding:0 10px">Открыть</button></div>
</div>"""
    body = f"""<div class="d" style="width:1440px;box-sizing:border-box;padding:56px 72px 40px;background:#fff;font-family:{FONTS['web']}">
<div style="display:flex;gap:16px">{''.join(logo(a,48,11) for a in ['doc','xls','ppt','pdf','img','scn','lbl'])}</div>
<h1 style="margin:24px 0 8px;font-size:40px;line-height:48px;font-weight:500">OFF42 для Windows, Linux и веба — дизайн-система</h1>
<p style="margin:0 0 28px;font-size:17px;line-height:26px;color:#3a3a3c;max-width:1000px">Кросс-платформенная система OFF42 на больших экранах. Эталон — веб-набор (web/src/shell): те же токены, окно редактора, полоса инструментов, инспектор и стартовое окно. Правила формы — как в Android-версии: капсулы только у действий и поиска.</p>
{A.section('Правила', 'Что общего у трёх сред и в чём они расходятся.', rules)}
{A.section('Три среды', 'Отличаются только рамка окна, шрифт и родные меню и диалоги.', hosts)}
{A.section('Цвета', 'Нейтральные — из веб-набора; цвет приложения совпадает со значком и с Android.', neutrals)}
{A.section('Компоненты', 'Плотность для мыши и клавиатуры; примеры в цвете DOC42.', comps)}
</div>"""
    return page("OFF42 для Windows, Linux и веба — дизайн-система", body, 1440, 1700)


BOARDS = [
    ("Main.dc.html", main, 1440, 1700, "Дизайн-система"),
    ("Start.dc.html", start, W, H, "Стартовое окно · Windows"),
    ("WebDoc.dc.html", web_doc, W, H, "DOC42 · веб"),
    ("WinXls.dc.html", win_xls, W, H, "XLS42 · Windows"),
    ("LinuxPpt.dc.html", linux_ppt, W, H, "PPT42 · Linux"),
    ("WinPdf.dc.html", pdf_win, W, H, "PDF42 · Windows"),
    ("WinVideo.dc.html", video_win, W, H, "IMG42 · видео · Windows"),
    ("WebEml.dc.html", eml_web, W, H, "EML42 · веб"),
    ("WinCal.dc.html", cal_win, W, H, "CAL42 · Windows"),
    ("LinuxCom.dc.html", com_linux, W, H, "COM42 · Linux"),
    ("WebNot.dc.html", not_web, W, H, "NOT42 · веб"),
]


def run():
    P.mkdir(parents=True, exist_ok=True)
    for f, fn, w, h, t in BOARDS:
        (P / f).write_text(fn())
    boards = {"Main.dc.html": {"x": 0, "y": 0, "w": 1440, "h": 1700, "title": "Дизайн-система"}}
    x0 = 1560
    grid = [["Start.dc.html", "WebDoc.dc.html", "WinXls.dc.html"], ["LinuxPpt.dc.html", "WinPdf.dc.html", "WinVideo.dc.html"],
            ["WebEml.dc.html", "WinCal.dc.html", "LinuxCom.dc.html", "WebNot.dc.html"]]
    titles = {b[0]: b[4] for b in BOARDS}
    for r, line in enumerate(grid):
        for i, f in enumerate(line):
            boards[f] = {"x": x0 + i * (W + 80), "y": 300 + r * (H + 120) + (300 if r == 2 else 0), "w": W, "h": H, "title": titles[f]}
    idx = {"v": 3, "createdOnFiles": {"v": 1, "at": datetime.datetime.utcnow().strftime("%Y-%m-%dT%H:%M:%SZ")},
           "title": "OFF42 для Windows, Linux и веба — дизайн-система и эскизы", "launch": {"view": "canvas"}, "pages": [],
           "boards": boards, "order": [b[0] for b in BOARDS],
           "notes": {"t1": {"x": x0, "y": 0, "text": "Окна редакторов: веб, Windows, Linux", "kind": "title1", "maxW": 3 * W + 160},
                     "t2": {"x": x0, "y": 300 + 2 * (H + 120), "text": "Почта, календарь, звонки, заметки", "kind": "title1", "maxW": 4 * W + 240}},
           "designSystems": []}
    (P / "canvas.json").write_text(json.dumps(idx, ensure_ascii=False, indent=1))
    for f, *_ in BOARDS:
        print(f, len((P / f).read_text()))


if __name__ == "__main__":
    run()
