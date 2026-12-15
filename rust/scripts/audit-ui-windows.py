#!/usr/bin/env python3
"""Exercise native windows and production dialogs through their normal commands."""
import argparse
import csv
import ctypes as c
from ctypes import wintypes as w
import hashlib
import json
import math
import os
from pathlib import Path
import re
import struct
import subprocess
import sys
import time
import traceback
import uuid
import zlib
import zipfile

if os.name != "nt":
    raise SystemExit("Run this audit on Windows.")

u = c.WinDLL("user32", use_last_error=True)
u.EnumWindows.argtypes = [c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM), w.LPARAM]
u.EnumChildWindows.argtypes = [w.HWND] + u.EnumWindows.argtypes
u.GetWindowThreadProcessId.argtypes = [w.HWND, c.POINTER(w.DWORD)]
u.GetClassNameW.argtypes = [w.HWND, w.LPWSTR, c.c_int]
u.GetWindowTextLengthW.argtypes = [w.HWND]
u.GetWindowTextW.argtypes = [w.HWND, w.LPWSTR, c.c_int]
u.GetDlgItem.argtypes = [w.HWND, c.c_int]
u.GetDlgItem.restype = w.HWND
u.GetDlgCtrlID.argtypes = [w.HWND]
u.GetWindowLongW.argtypes=[w.HWND,c.c_int]
u.GetWindowLongW.restype=c.c_long
u.GetParent.argtypes, u.GetParent.restype = [w.HWND], w.HWND
u.GetMenu.argtypes, u.GetMenu.restype = [w.HWND], w.HMENU
u.GetMenuState.argtypes, u.GetMenuState.restype = [w.HMENU, w.UINT, w.UINT], w.UINT
u.GetPropW.argtypes, u.GetPropW.restype = [w.HWND, w.LPCWSTR], w.HANDLE


def window_menu(hwnd):
    """The document window's menu bar. It is drawn in the one title row (`title_bar.rs`), detached from the window,
    which keeps it in the OFF42Menu property; the property is removed during a slide show, as `GetMenu` was."""
    return u.GetPropW(hwnd, "OFF42Menu")


u.IsWindowVisible.argtypes = [w.HWND]
u.IsWindowEnabled.argtypes = [w.HWND]
u.SetForegroundWindow.argtypes = [w.HWND]
u.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
u.SendMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
u.SendMessageW.restype = w.LPARAM
u.SendMessageTimeoutW.argtypes=[w.HWND,w.UINT,w.WPARAM,w.LPARAM,w.UINT,w.UINT,c.POINTER(c.c_size_t)]
u.SendMessageTimeoutW.restype=w.LPARAM
WM_COMMAND, WM_SETTEXT, WM_CLOSE = 0x111, 0xC, 0x10


def bounded_send(hwnd,message,first=0,second=0):
    result=c.c_size_t()
    c.set_last_error(0)
    if not u.SendMessageTimeoutW(hwnd,message,first,second,2,5000,c.byref(result)):
        raise AssertionError(f'Native message {message:#x} timed out or failed; Windows code {c.get_last_error()}')
    return result.value


def text(hwnd):
    try:
        length = bounded_send(hwnd, 0xE)  # WM_GETTEXTLENGTH marshals cross-process controls.
        value = c.create_unicode_buffer(length + 1)
        bounded_send(hwnd, 0xD, len(value), c.cast(value, c.c_void_p).value)
        return value.value
    except AssertionError:
        if c.get_last_error()==1400 or not u.IsWindow(hwnd):return '' # A dialog can close between enumeration and reading its title.
        raise


def replace_selection(hwnd,value,undoable=1):
    data=c.create_unicode_buffer(value)
    try:bounded_send(hwnd,0xC2,undoable,c.cast(data,c.c_void_p).value)
    except AssertionError as error:
        pid=w.DWORD();u.GetWindowThreadProcessId(hwnd,c.byref(pid))
        dialogs=[]
        for h in windows(pid.value):
            if classname(h)=='#32770':
                dialogs.append((text(h),[(classname(child),text(child))for child in windows_for_dialog(h)]))
        raise AssertionError(f'{error}; modal dialogs: {dialogs}')from error


def classname(hwnd):
    value = c.create_unicode_buffer(256)
    u.GetClassNameW(hwnd, value, len(value))
    return value.value


def windows(pid, parent=None):
    found = []
    @c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    def collect(hwnd, _):
        owner = w.DWORD()
        u.GetWindowThreadProcessId(hwnd, c.byref(owner))
        if owner.value == pid and u.IsWindowVisible(hwnd):
            found.append(hwnd)
        return True
    if parent:
        u.EnumChildWindows(parent, collect, 0)
    else:
        u.EnumWindows(collect, 0)
    return found


def wait_for(predicate, description, process, timeout=25):
    until = time.monotonic() + timeout
    while time.monotonic() < until:
        result = predicate()
        if result:
            return result
        if process.poll() is not None:
            raise AssertionError(f"App exited while waiting for {description}, code {process.returncode}")
        time.sleep(0.05)
    snapshot = [(classname(h), text(h), [(classname(c), text(c)) for c in windows_for_dialog(h)]) for h in windows(process.pid)]
    raise AssertionError(f"Timed out waiting for {description}. Windows: {snapshot}")


# Forms the document window used to ask for in a modal Suite42InputDialog are shown in its inspector pane
# (Suite42Inspector, a child window) with the same control ids: fields from 100, OK 1, Cancel 2. The pane's window
# text is the form's title while the form is shown, so `modal` finds it by title and `gone` sees it close.
INSPECTOR_TITLES = {}


def inspector_forms(pid):
    found = []
    for top in windows(pid):
        found.extend(h for h in windows(pid, top) if classname(h) == "Suite42Inspector")
    return found


def modal(process, title=None, native_class=None):
    def find():
        candidates = list(windows(process.pid))
        if native_class == "Suite42InputDialog":
            candidates += inspector_forms(process.pid)
        for h in candidates:
            kind = classname(h)
            matches_class = native_class is None or kind == native_class or (native_class == "Suite42InputDialog" and kind == "Suite42Inspector")
            if not matches_class or not u.IsWindowEnabled(h):
                continue
            # Reading a top-level caption across processes does not message the
            # owner thread, which may be blocked while Windows enumerates printers.
            if title is not None and kind == "#32770":
                caption = c.create_unicode_buffer(len(title) + 2)
                u.GetWindowTextW(h, caption, len(caption))
                if caption.value != title:
                    continue
            if title is None or kind == "#32770" or text(h) == title:
                if kind == "Suite42Inspector":
                    # The pane receives its title before it finishes building the form.
                    if not u.GetDlgItem(h, 1):
                        continue
                    INSPECTOR_TITLES[h] = text(h)
                return h
        return None
    return wait_for(find, title or native_class or "modal", process)


def modified(main, language="en"):
    """The localized status bar, not the title, carries the document state."""
    found = []

    @c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    def collect(hwnd, _):
        if classname(hwnd).lower() == "static":
            found.append(text(hwnd))
        return True
    u.EnumChildWindows(main, collect, 0)
    return any(t.rstrip().endswith(translated(language, "Modified")) for t in found)


def gone(dialog):
    """A dialog was closed, or the inspector left the form it showed."""
    if not u.IsWindow(dialog):
        return True
    if classname(dialog) == "Suite42Inspector":
        return not u.IsWindowVisible(dialog) or text(dialog) != INSPECTOR_TITLES.get(dialog)
    return False


def command(hwnd, identifier):
    assert u.PostMessageW(hwnd, WM_COMMAND, identifier, 0)


def save_as(main):
    # Older downloadable previews used 18, which collided with image crop/PDF tools.
    identifier = 65507 if u.GetMenuState(window_menu(main), 65507, 0) != 0xFFFFFFFF else 18
    command(main, identifier)


def click(dialog, identifier):
    button = u.GetDlgItem(dialog, identifier)
    if not button and identifier == 1:
        matches = [h for h in windows_for_dialog(dialog) if classname(h).lower() == "button" and text(h).replace("&", "").lower() in {"ok", "save", "open"}]
        if len(matches) == 1:
            button = matches[0]
    assert button, [(classname(h), u.GetDlgCtrlID(h), text(h)) for h in windows_for_dialog(dialog)]
    u.SetForegroundWindow(dialog)
    assert u.PostMessageW(button, 0xF5, 0, 0)  # BM_CLICK


def windows_for_dialog(dialog):
    pid = w.DWORD()
    u.GetWindowThreadProcessId(dialog, c.byref(pid))
    return windows(pid.value, dialog)


def set_text(hwnd, value):
    data = c.create_unicode_buffer(value)
    u.SendMessageW(hwnd, WM_SETTEXT, 0, c.cast(data, c.c_void_p).value)
    assert text(hwnd) == value, (classname(hwnd), u.GetDlgCtrlID(hwnd), text(hwnd), value)


def replace_editor_text(hwnd, value):
    # WM_SETTEXT does not send EN_CHANGE for a multiline standard EDIT.
    # Replace the selection through the same editing path as typed/pasted text.
    data = c.create_unicode_buffer(value)
    u.SendMessageW(hwnd, 0xB1, 0, -1)  # EM_SETSEL
    replace_selection(hwnd,value)
    assert text(hwnd) == value, (classname(hwnd), u.GetDlgCtrlID(hwnd), text(hwnd), value)


def fill_prompt(process, main, identifier, title, values):
    command(main, identifier)
    dialog = modal(process, title=title, native_class="Suite42InputDialog")
    for index, value in enumerate(values):
        # Opening the inspector can trigger a layout pass that recreates the fields.
        control = wait_for(lambda: u.GetDlgItem(dialog, 100 + index), f"field {index} in {title}", process)
        if title == "Speaker Notes":
            replace_editor_text(control, value)
        else:
            set_text(control, value)
    # The language picker and individual corrections are both named Spelling.
    # The inspector HWND can stay alive while its controls are replaced.
    submit = u.GetDlgItem(dialog, 1)
    click(dialog, 1)
    wait_for(lambda: gone(dialog) or (title == "Spelling" and not u.IsWindow(submit)),
             title + " applied and closed", process)
    return dialog


def find_prompt(process, main, identifier, title, values):
    """Edit › Find (7) / Replace (8) on the inspector's Find tab, with the values the old Find next / Replace all
    dialogs took: Find, [Replace with], Match case, Whole words, Regular expression, then the direction or action."""
    # show_find rebuilds its controls during layout. Wait for WM_COMMAND to return
    # before using the new fields, especially on repeated Find Next operations.
    bounded_send(main, WM_COMMAND, identifier)
    pane = wait_for(lambda: next((h for h in inspector_forms(process.pid) if u.GetDlgItem(h, 192)), None), title + " in the inspector", process)
    replace = identifier == 8
    set_text(u.GetDlgItem(pane, 192), values[0])
    rest = list(values[1:])
    if replace:
        set_text(u.GetDlgItem(pane, 193), rest.pop(0))
    for index, value in enumerate((rest[:3] + ["No"] * 3)[:3]):
        box = u.GetDlgItem(pane, 180 + index)
        assert box, f"Missing find option {index}"
        if (u.SendMessageW(box, 0xF0, 0, 0) == 1) != (value == "Yes"):  # BM_GETCHECK
            u.SendMessageW(box, 0xF5, 0, 0)  # BM_CLICK
    action = rest[3] if len(rest) > 3 else ("Replace All" if replace else "Next")
    button = {"Next": 195, "Previous": 196, "Replace": 197, "Replace All": 194}[action]
    click(pane, button)
    return pane


def open_fixture(process,main,path):
    """Replace this isolated audit process's previous fixture through the normal discard prompt."""
    command(main, 1)
    picker = choose_file(process, path)

    def opened():
        return (
            not u.IsWindowVisible(picker)
            and text(main).startswith(path.name + " — ")
            # Reopening the current file leaves its title unchanged while the discard prompt is pending.
            and not modified(main)
            and u.IsWindowEnabled(main)
        )

    def opened_or_discard():
        dialog = next((h for h in windows(process.pid) if classname(h) == "#32770"
                       and all(u.GetDlgItem(h, identifier) for identifier in (2, 6, 7))), None)
        if dialog:
            return "discard", dialog
        if opened():
            return "opened", None
        return None

    state, dialog = wait_for(opened_or_discard, "fixture open or unsaved-change prompt", process)
    if state == "discard":
        click(dialog, 7)
        wait_for(lambda: not u.IsWindowVisible(dialog) and opened(), "previous audit fixture discarded", process)


def choose_file(process, path, format_name=None, keep_preview=False, open_preview=True, expected_name=None):
    preview=[None]
    def filename_control():
        for dialog in windows(process.pid):
            if classname(dialog) != "#32770" or not u.IsWindowEnabled(dialog):
                continue
            edits = [h for h in windows(process.pid, dialog) if classname(h).lower() == "edit"]
            control = next((h for h in edits if u.GetDlgCtrlID(h) in (1148, 1001)), edits[0] if len(edits) == 1 else None)
            if control:
                return dialog, control
        if open_preview and preview[0]is None:
            window=next((h for h in windows(process.pid)if classname(h)=="Off42PdfPreviewWindow"and u.IsWindowEnabled(h)),None)
            if window:
                preview[0]=window;click(window,1)
        return None
    dialog, control = wait_for(filename_control, "file dialog filename field", process)
    if format_name is not None:
        def format_selector():
            # A previous Open dialog may still be closing when Save As starts.
            # Resolve the live dialog and its filter together on every poll.
            current = filename_control()
            if not current:
                return None
            for combo in windows(process.pid, current[0]):
                if classname(combo).lower() != "combobox":
                    continue
                count = u.SendMessageW(combo, 0x146, 0, 0)  # CB_GETCOUNT
                if not 0 < count <= 64:
                    continue
                for index in range(count):
                    length = u.SendMessageW(combo, 0x149, index, 0)  # CB_GETLBTEXTLEN
                    if not 0 <= length < 1024:
                        continue
                    value = c.create_unicode_buffer(length + 1)
                    u.SendMessageW(combo, 0x148, index, c.cast(value, c.c_void_p).value)
                    if value.value == format_name:
                        return combo, index
            return None
        selector, index = wait_for(format_selector, "save format " + format_name, process)
        # CB_SETCURSEL does not emit CBN_* notifications itself. Notify the
        # actual parent so the shell updates the extension and selected filter.
        assert u.SendMessageW(selector, 0x14E, index, 0) == index
        parent, identifier = u.GetParent(selector), u.GetDlgCtrlID(selector)
        for notification in (1, 9):  # CBN_SELCHANGE, CBN_SELENDOK
            u.SendMessageW(parent, WM_COMMAND, identifier | (notification << 16), selector)
        assert u.SendMessageW(selector, 0x147, 0, 0) == index, (text(selector), index)
        dialog, control = wait_for(filename_control, "filename field after format selection", process)
    if expected_name is not None:
        initial = text(control)
        assert expected_name.fullmatch(initial), (expected_name.pattern, initial)
    if path is None:
        click(dialog, 2)
        return dialog
    if text(control):
        # The shell caches a supplied filename until the edit sends a change
        # notification. Replace the selected text through the edit's input path.
        replace_editor_text(control, str(path))
    else:
        set_text(control, str(path))
    click(dialog, 1)
    if preview[0]is not None and not keep_preview:
        window=preview[0]
        wait_for(lambda:gone(dialog)and u.IsWindowEnabled(window),"label preview after Save",process)
        click(window,2)
        wait_for(lambda:not u.IsWindow(window),"label preview closed",process)
    return dialog


def output_ready(process, main, path, signature):
    def ready():
        try:
            return path.stat().st_size > 32 and u.IsWindowEnabled(main) and path.read_bytes().startswith(signature)
        except (FileNotFoundError, PermissionError):
            # Atomic replace can briefly remove/lock the destination between the existence check and read.
            return False
    wait_for(ready, str(path), process)


def minimal_pdf(path, labels=None, logical_prefix=None):
    if labels is None:
        objects = [b"<< /Type /Catalog /Pages 2 0 R >>", b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R >>", b"<< /Length 0 >>\nstream\n\nendstream"]
    else:
        kids = " ".join(f"{3 + i * 2} 0 R" for i in range(len(labels)))
        objects = [b"<< /Type /Catalog /Pages 2 0 R >>", f"<< /Type /Pages /Kids [{kids}] /Count {len(labels)} >>".encode()]
        font = 3 + len(labels) * 2
        for index, label in enumerate(labels):
            assert label.isascii() and not any(char in label for char in "()\\")
            content = f"BT /F1 18 Tf 40 760 Td ({label}) Tj ET".encode()
            objects.extend([f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 {font} 0 R >> >> /Contents {4 + index * 2} 0 R >>".encode(), f"<< /Length {len(content)} >>\nstream\n".encode() + content + b"\nendstream"])
        objects.append(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
    if logical_prefix is not None:
        assert labels and logical_prefix.isascii() and not any(c in logical_prefix for c in "()\\")
        outlines=len(objects)+1;item=outlines+1
        objects[0]=f"<< /Type /Catalog /Pages 2 0 R /PageLabels << /Nums [0 << /S /r /St 4 /P ({logical_prefix}) >>] >> /Outlines {outlines} 0 R >>".encode()
        objects.extend([f"<< /Type /Outlines /First {item} 0 R /Last {item} 0 R /Count 1 >>".encode(),f"<< /Title (Start {logical_prefix}) /Parent {outlines} 0 R /Dest [3 0 R /Fit] >>".encode()])
    data = bytearray(b"%PDF-1.4\n")
    offsets = [0]
    for number, obj in enumerate(objects, 1):
        offsets.append(len(data))
        data.extend(f"{number} 0 obj\n".encode() + obj + b"\nendobj\n")
    xref = len(data)
    data.extend(f"xref\n0 {len(offsets)}\n0000000000 65535 f \n".encode())
    for offset in offsets[1:]:
        data.extend(f"{offset:010d} 00000 n \n".encode())
    data.extend(f"trailer\n<< /Root 1 0 R /Size {len(offsets)} >>\nstartxref\n{xref}\n%%EOF\n".encode())
    path.write_bytes(data)


def write_png(path, width, height, rgba):
    def chunk(name, data):
        return struct.pack(">I", len(data)) + name + data + struct.pack(">I", zlib.crc32(name + data))
    rows = b"".join(b"\0" + rgba[y * width * 4:(y + 1) * width * 4] for y in range(height))
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


def png_pixels(path):
    data = path.read_bytes()
    assert data.startswith(b"\x89PNG\r\n\x1a\n")
    offset, compressed = 8, bytearray()
    while offset < len(data):
        size = struct.unpack_from(">I", data, offset)[0]
        kind = data[offset + 4:offset + 8]
        payload = data[offset + 8:offset + 8 + size]
        if kind == b"IHDR":
            width, height, depth, color, _, _, interlace = struct.unpack(">IIBBBBB", payload)
            assert depth == 8 and color in (2, 6) and interlace == 0
        elif kind == b"IDAT":
            compressed.extend(payload)
        offset += size + 12
    channels = 4 if color == 6 else 3
    stride = width * channels
    raw, rows, previous = zlib.decompress(compressed), [], bytearray(stride)
    for row in range(height):
        start = row * (stride + 1)
        mode, line = raw[start], bytearray(raw[start + 1:start + stride + 1])
        for index in range(stride):
            left = line[index - channels] if index >= channels else 0
            above = previous[index]
            corner = previous[index - channels] if index >= channels else 0
            if mode == 1:
                predictor = left
            elif mode == 2:
                predictor = above
            elif mode == 3:
                predictor = (left + above) // 2
            elif mode == 4:
                prediction = left + above - corner
                scores = [(abs(prediction - value), order, value) for order, value in enumerate((left, above, corner))]
                predictor = min(scores)[2]
            else:
                assert mode == 0
                predictor = 0
            line[index] = (line[index] + predictor) & 255
        if channels == 4:
            rows.append(line)
        else:
            rows.extend(line[i:i + 3] + b"\xff" for i in range(0, stride, channels))
        previous = line
    return width, height, b"".join(rows)


# The suite's start window (class Suite42Start): shown at launch without a file, for New Window and after a
# language restart; not for SCN42, not for File > New, not with a file on the command line and not over recovery data.
START_ACTIONS = {
    "DOC42": ("New Document", "Open…", False),
    "XLS42": ("New Spreadsheet", "Open…", False),
    "PPT42": ("New Presentation", "Open…", False),
    "PDF42": ("New Document", "Open PDF…", False),
    "IMG42": (None, "Open…", True),
    "SCN42": ("Scan…", "Open…", False),
}
RESOURCES = Path(__file__).resolve().parents[1] / "crates" / "suite42-app" / "resources"
_START_CATALOGS = {}
u.GetWindowRect.argtypes = [w.HWND, c.POINTER(w.RECT)]


def translated(language, source):
    """The interface text the apps show for `source` in `language` (Windows overrides over the shared catalog)."""
    if language == "en":
        return source
    if language not in _START_CATALOGS:
        catalog = json.loads((RESOURCES / "translations" / (language + ".json")).read_text(encoding="utf-8"))
        catalog.update(json.loads((RESOURCES / "windows-translations.json").read_text(encoding="utf-8")).get(language, {}))
        _START_CATALOGS[language] = catalog
    return _START_CATALOGS[language].get(source, source)


def window_rect(hwnd):
    value = w.RECT()
    assert u.GetWindowRect(hwnd, c.byref(value))
    return value


def press(button):
    """Click a start-window button the way the button itself reports a click: BN_CLICKED to its parent."""
    assert u.PostMessageW(u.GetParent(button), WM_COMMAND, u.GetDlgCtrlID(button) & 0xFFFF, button)


def start_or_main(process, timeout=25):
    """(class, hwnd) of whichever comes first: the start window or the main window."""
    return wait_for(lambda: next(((classname(h), h) for h in windows(process.pid)
                                  if u.IsWindowEnabled(h) and classname(h) in ("Suite42Start", "Suite42Native")), None),
                    "start window or main window", process, timeout)


def start_image(output):
    path = output / "start-window-image.png"
    if not path.exists():
        write_png(path, 64, 64, bytes([255] * (64 * 64 * 4)))
    return path


def recent_rows(start):
    """Names on the Recent tab's rows, top to bottom (the rows live in the scrolling pane)."""
    rows = [h for h in windows_for_dialog(start) if classname(h).lower() == "button" and u.GetParent(h) != start]
    # Each recent document also has its own Pin/Unpin button.
    names = {text(h) for h in rows}
    return [text(h) for h in sorted(rows, key=lambda h: window_rect(h).top)
            if not any(text(h).startswith(prefix) and text(h)[len(prefix):] in names for prefix in ("Pin ", "Unpin "))]


def check_start_window(process, start, app, language="en", tab=None):
    """Assert the start window's left column (actions top to bottom, the version line at the bottom, no Language
    button: the language lives in Settings) and its custom caption; return its controls. `tab` is accepted for older
    callers: the approved start window has no New/Recent tabs (templates open in their own window)."""
    new_title, open_title, open_folder = START_ACTIONS[app]
    assert text(start) == app, ("start window title", text(start))
    own = lambda: [h for h in windows_for_dialog(start) if u.GetParent(h) == start]
    def find(title):
        name = translated(language, title)
        return next((h for h in own() if classname(h).lower() == "button" and text(h) == name), None)
    controls = {}
    wanted = ([("new", new_title)] if new_title else []) + [("open", open_title)] + ([("folder", "Open Folder…")] if open_folder else [])
    for key, title in wanted:
        controls[key] = wait_for(lambda: find(title), f"start window {key} action '{translated(language, title)}'", process)
    if app == "PDF42":
        wanted.reverse()  # PDF opens existing documents first.
    template_action = find("New from Template…")
    if template_action:
        controls["template"] = template_action
        wanted.insert(1, ("template", "New from Template…"))
    assert find("Language") is None, (app, "the start window no longer carries a Language button (moved to Settings)")
    for title in ["Minimize", "Maximize", "Close"]:
        assert any(text(h) == translated(language, title) for h in own()), (app, "start window caption button", title)
    template = translated(language, "Version %@")
    pattern = re.compile(r"\d+\.\d+\.\d+".join(re.escape(part) for part in template.split("%@")))
    version = wait_for(lambda: next((h for h in own() if classname(h).lower() == "static" and u.GetDlgCtrlID(h) == 998), None), "start window version line", process)
    assert pattern.fullmatch(text(version)), (app, "version line", text(version), template)
    # Left column: the actions top to bottom and the version line under them.
    order = [controls[key] for key, _ in wanted]
    tops = [window_rect(h).top for h in order]
    assert tops == sorted(tops) and len(set(tops)) == len(tops), (app, "left column order", tops)
    assert window_rect(version).top >= window_rect(order[-1]).bottom, (app, "version line is not under the actions")
    controls["version"] = version
    return controls


def enter_editor(process, app, language="en", open_path=None, tab=None, start=None):
    """Go through the start window to the editor: its New, or (IMG42) Open… with `open_path`."""
    start = start or modal(process, native_class="Suite42Start")
    assert not any(classname(h) == "Suite42Native" for h in windows(process.pid)), (app, "main window shown under the start window")
    controls = check_start_window(process, start, app, language, tab)
    if START_ACTIONS[app][0]:
        press(controls["new"])
    else:
        assert open_path, app + " has no New: give a file to open"
        press(controls["open"])
        choose_file(process, open_path)
    main = modal(process, native_class="Suite42Native")
    wait_for(lambda: not any(classname(h) == "Suite42Start" for h in windows(process.pid)), app + " start window closed", process)
    if open_path:
        wait_for(lambda: open_path.name in text(main) and u.IsWindowEnabled(main), app + " start window Open reaches the editor", process)
    return main


def choose_menu_entry(popup, title, process):
    """Pick `title` in a popup menu window (#32768): select it, then Enter, as the keyboard does."""
    MN_GETHMENU, MN_SELECTITEM, WM_KEYDOWN, VK_RETURN = 0x1E1, 0x1E5, 0x100, 0x0D
    u.GetMenuItemCount.argtypes = [w.HMENU]
    u.GetMenuStringW.argtypes = [w.HMENU, w.UINT, w.LPWSTR, c.c_int, w.UINT]
    menu = wait_for(lambda: u.SendMessageW(popup, MN_GETHMENU, 0, 0), "popup menu handle", process)
    names = []
    for index in range(u.GetMenuItemCount(menu)):
        label = c.create_unicode_buffer(256)
        u.GetMenuStringW(menu, index, label, len(label), 0x400)
        names.append(label.value)
    assert title in names, (title, names)
    index = names.index(title)
    u.SendMessageW(popup, MN_SELECTITEM, index, 0)
    assert u.PostMessageW(popup, WM_KEYDOWN, VK_RETURN, 0)
    return names


def finish_prompt(process, title, values):
    dialog = modal(process, title=title, native_class="Suite42InputDialog")
    for index, value in enumerate(values):
        control = u.GetDlgItem(dialog, 100 + index)
        assert control
        set_text(control, value)
    click(dialog, 1)
    return dialog


def audit_generators(process, main, binary, output, results, local_app_data):
    """Create Signature… and Create Stamp…: generated variants, the native picker and the shared library."""
    root = Path(local_app_data) / "off42"
    scratch, library = root / "Generator", root / "Signatures and Stamps"

    def inked(path, minimum):
        width, height, pixels = png_pixels(path)
        ink = sum(1 for i in range(3, len(pixels), 4) if pixels[i] > 128)
        assert width > 80 and height > 40 and ink >= minimum, (path.name, width, height, ink)
        return width, height, ink

    def pick_variant(title, belongs, timeout=25):
        # The shell picker opens after the last PNG is closed. Read its system
        # caption without sending messages to the busy generator thread.
        def find_picker():
            caption = c.create_unicode_buffer(len(title) + 2)
            for dialog in windows(process.pid):
                if classname(dialog) == "#32770" and u.IsWindowEnabled(dialog):
                    if u.GetWindowTextW(dialog, caption, len(caption)) and caption.value == title:
                        return dialog
            return None
        started = time.monotonic()
        picker = wait_for(find_picker, title, process, timeout=timeout)
        elapsed = time.monotonic() - started
        print(f"{title}: picker ready in {elapsed:.2f}s", flush=True)
        variants = sorted(scratch.glob("*.png"))
        assert len(variants) == 6 and all(belongs(path.name) for path in variants), (title, variants)
        assert len({hashlib.sha256(path.read_bytes()).digest() for path in variants}) == 6, (title, "duplicate images")
        sizes = {inked(path, 300) for path in variants}
        assert len(sizes) > 1, "variants differ"
        assert choose_file(process, variants[1]) == picker
        wait_for(lambda: gone(picker), "variant picker closed", process)
        saved = modal(process, title="off42", native_class="#32770")
        assert any(text(h) == "Saved to the shared signature and stamp library." for h in windows_for_dialog(saved))
        click(saved, 1)
        wait_for(lambda: gone(saved) and u.IsWindowEnabled(main), "library confirmation closed", process)
        return variants[1]

    command(main, 65498)
    finish_prompt(process, "Create Signature", ["Sergey Zorin", "Full name", "Gel pen", "Violet ink"])
    chosen = pick_variant("Choose a Signature", lambda name: name.startswith("Sergey Zorin "))
    signature = wait_for(lambda: next(iter(library.glob("Signature - Sergey Zorin*.png")), None), "signature kept in the library", process)
    assert signature.read_bytes() == chosen.read_bytes()
    inked(signature, 300)

    command(main, 65497)
    settings = finish_prompt(process, "Create Stamp", ["ru.ooo", "Red ink"])
    wait_for(lambda: gone(settings) or classname(u.GetDlgItem(settings, 100)).lower() == "edit",
             "stamp settings replaced by its text fields", process)
    finish_prompt(process, "Create Stamp", [])
    pick_variant("Choose a Stamp", lambda name: not name.startswith("Sergey Zorin "), timeout=120)
    stamp = wait_for(lambda: next(iter(library.glob("Stamp - *.png")), None), "stamp kept in the library", process)
    _, _, ink = inked(stamp, 2000)
    width, height, pixels = png_pixels(stamp)
    red = sum(1 for i in range(0, len(pixels), 4) if pixels[i + 3] > 128 and pixels[i] > 2 * max(pixels[i + 1], pixels[i + 2]))
    assert red > ink // 2, ("red stamp-pad ink", red, ink)

    # Learn Signature from Samples…: two pictures of one hand (a wave with a loop, dark ink on off-white paper),
    # chosen together in the multi-select picker, traced, then six copies in the chosen pen and ink.
    def sample(path, shift):
        width, height, rows = 300, 120, bytearray()
        for y in range(height):
            for x in range(width):
                wave = abs(y - (66 + 26 * math.sin((x - shift) / 22))) <= 3 and 30 <= x <= 270
                ring = abs(math.hypot(x - 70, y - 44) - 20) <= 3
                rows += bytes([25, 30, 90, 255] if wave or ring else [246, 244, 236, 255])
        write_png(path, width, height, bytes(rows))
    samples = [output / f"audit-learn-{uuid.uuid4().hex}-{i}.png" for i in range(2)]
    for i, path in enumerate(samples):
        sample(path, i * 3)
    command(main, 65499)
    choose_file(process, " ".join(f'"{path}"' for path in samples))
    finish_prompt(process, "Learn Signature", ["Gel pen", "Violet ink"])
    learned_choice = pick_variant("Choose a Signature", lambda name: name.startswith("My Signature "))
    learned = wait_for(lambda: next(iter(library.glob("Signature - My Signature*.png")), None), "learned signature kept in the library", process)
    assert learned.read_bytes() == learned_choice.read_bytes()
    _, _, ink = inked(learned, 300)
    _, _, pixels = png_pixels(learned)
    violet = sum(1 for i in range(0, len(pixels), 4) if pixels[i + 3] > 128 and pixels[i + 2] > pixels[i + 1])
    assert violet > ink // 2, ("violet ink of the learned copy", violet, ink)

    command(main, 65515)
    choose_file(process, signature)
    finish_prompt(process, "Place Signature or Stamp", ["4", "4", "40", "20"])
    wait_for(lambda: u.IsWindowEnabled(main), "generated signature placed", process)
    command(main, 4)
    results["checks"].append("generated signatures and stamps: settings, six distinct variants, native picker, library copy, ink colour and placement; signature learned from two picture samples (multi-select picker, tracing, six distinct copies, library copy, ink colour)")


def audit_marks(process, main, binary, output, results, local_app_data):
    source = output / f"audit-mark-{uuid.uuid4().hex}.png"
    write_png(source, 2, 2, bytes([255,255,255,255, 0,0,0,255, 0,0,255,255, 255,255,255,255]))
    library = Path(local_app_data) / "off42" / "Signatures and Stamps" / ("Mark - " + source.stem + ".png")
    try:
        command(main, 65516)
        choose_file(process, source)
        finish_prompt(process, "Import Signature or Stamp", ["yes"])
        message = modal(process, native_class="#32770")
        click(message, 1)
        wait_for(lambda: library.is_file() and u.IsWindowEnabled(main), "shared library import", process)
        command(main, 65515)
        choose_file(process, library)
        finish_prompt(process, "Place Signature or Stamp", ["8", "12", "20", "20"])
        wait_for(lambda: u.IsWindowEnabled(main), "mark placed", process)
        def export(name):
            path = output / f"{binary.stem}-{name}.png"
            if binary.stem.lower() == "scn42":
                command(main, 31)
            else:
                save_as(main)
            choose_file(process, path)
            output_ready(process, main, path, b"\x89PNG\r\n\x1a\n")
            return png_pixels(path)
        marked = export("marked")
        assert marked[:2] == (64, 64)
        pixels = marked[2]
        assert any(value != 255 for value in pixels)
        for y in range(64):
            for x in range(64):
                if not (8 <= x < 28 and 12 <= y < 32):
                    assert pixels[(y * 64 + x) * 4:(y * 64 + x + 1) * 4] == bytes([255] * 4)
        command(main, 4)
        restored = export("undo")
        assert restored[2] == bytes([255] * (64 * 64 * 4))
        command(main, 5)
        assert export("redo") == marked
        if binary.stem.lower() == "scn42":
            project = output / "marked.scn42"
            save_as(main)
            choose_file(process, project)
            wait_for(lambda: project.is_file() and u.IsWindowEnabled(main), "scan project saved", process)
            command(main, 1)
            choose_file(process, project)
            wait_for(lambda: project.name in text(main) and u.IsWindowEnabled(main), "scan project reopened", process)
            assert export("reopened") == marked
        results["checks"].append("shared mark import, white cleanup, placement, pixel bounds, Undo/Redo and saved output")
    finally:
        if library.exists():
            library.unlink()


def audit_sheet_pictures(process, main, output, results):
    source = output / "sheet-own-stamp.png"
    write_png(source, 20, 10, bytes([255, 0, 0, 255] * 200))
    command(main, 76)
    choose_file(process, source)
    wait_for(lambda: u.IsWindowEnabled(main), "picture inserted", process)
    fill_prompt(process, main, 77, "Picture Position and Size", ["2", "2", "6", "6", "30", "15"])
    wait_for(lambda: u.IsWindowEnabled(main), "picture geometry applied", process)
    project = output / "pictures.xls42"
    save_as(main)
    choose_file(process, project, format_name="XLS42 workbook")
    output_ready(process, main, project, b"{")
    def picture():
        images = json.loads(project.read_text(encoding="utf-8"))["sheets"][0]["images"]
        return images[0] if images else None
    def wait_for_picture(matches, description):
        def saved():
            try:
                image = picture()
            except (FileNotFoundError, PermissionError):
                # Windows can lock or replace the file during Save. An unreadable
                # workbook must not count as a successfully deleted picture.
                return False
            return matches(image)
        wait_for(saved, description, process)

    original = picture()
    geometry = tuple(original[k] for k in ("row", "column", "offset_x", "offset_y", "width_points", "height_points"))
    assert geometry == (1, 1, 6, 6, 30, 15), ("picture geometry immediately after Done", geometry)
    grid = u.GetDlgItem(main, 102)
    assert classname(grid) == "Off42VariableGrid"
    gdi = c.WinDLL("gdi32", use_last_error=True)
    gdi.GetPixel.argtypes = [w.HDC, c.c_int, c.c_int]
    gdi.GetPixel.restype = w.DWORD
    u.GetDC.argtypes, u.GetDC.restype = [w.HWND], w.HDC
    u.ReleaseDC.argtypes = [w.HWND, w.HDC]
    def red(x, y):
        dc = u.GetDC(grid)
        try:
            return gdi.GetPixel(dc, x, y) == 0x0000FF
        finally:
            u.ReleaseDC(grid, dc)
    bounded_send(grid,0x000F)
    capture_window(grid,output/'XLS42-picture-before-drag.bmp')
    wait_for(lambda: red(166, 63), "rendered picture pixels", process)
    def point(x, y):
        return (y << 16) | x
    u.SendMessageW(grid, 0x201, 1, point(166, 63))
    u.SendMessageW(grid, 0x200, 1, point(246, 83))
    u.SendMessageW(grid, 0x202, 0, point(246, 83))
    command(main, 2)
    wait_for_picture(lambda image: image["column"] == 2 and image["row"] == 2, "drag saved at the new anchor")
    moved = picture()
    wait_for(lambda: red(246, 83), "picture renders after dragging", process)
    command(main, 4)
    command(main, 2)
    wait_for_picture(lambda image: image == original, "Undo restores complete picture geometry")
    command(main, 5)
    command(main, 2)
    wait_for_picture(lambda image: image == moved, "Redo restores complete picture geometry")
    command(main, 78)
    command(main, 2)
    wait_for_picture(lambda image: image is None, "picture deletion saved")
    command(main, 4)
    command(main, 2)
    wait_for_picture(lambda image: image == moved, "Undo restores deleted picture and data")
    command(main, 1)
    choose_file(process, project)
    wait_for(lambda: project.name in text(main) and u.IsWindowEnabled(main), "picture project reopened", process)
    wait_for(lambda: red(246, 83), "saved picture renders after reopening", process)
    results["checks"].append("spreadsheet picture insertion, exact geometry, native pixels, mouse drag, Undo/Redo, deletion and reopen")


def audit_technical_objects(process, main, binary, output, results):
    fill_prompt(process, main, 65509, "Symbol or Code", ["QR", "PCB-0007", "20", "no"])
    wait_for(lambda: u.IsWindowEnabled(main), "technical object inserted", process)
    def editor_value(expected, change=False):
        command(main, 65508)
        dialog = modal(process, title="Symbol or Code", native_class="Suite42InputDialog")
        wait_for(lambda: text(u.GetDlgItem(dialog, 101)) == expected,
                 "technical editor value " + expected, process)
        if change:
            set_text(u.GetDlgItem(dialog, 101), "PCB-0008" if change is True else change)
            set_text(u.GetDlgItem(dialog, 102), "25")
        click(dialog, 1 if change else 2)
        wait_for(lambda: gone(dialog) and u.IsWindowEnabled(main), "technical editor closed", process)
    editor_value("PCB-0007", True)
    extension = {"doc42": "doc42", "xls42": "xls42", "pdf42": "pdf", "ppt42": "json"}[binary.stem.lower()]
    saved = output / f"{binary.stem}-technical.{extension}"
    save_as(main)
    project_format = {"doc42": "DOC42 project", "xls42": "XLS42 workbook"}.get(extension)
    choose_file(process, saved, format_name=project_format)
    output_ready(process, main, saved, b"%PDF-" if extension == "pdf" else b"{")
    command(main, 4)
    editor_value("PCB-0007")
    command(main, 5)
    editor_value("PCB-0008")
    editor_value("PCB-0008", "PCB-UNSAVED")
    command(main, 1)
    choose_file(process, saved)
    confirmation = wait_for(lambda: next((h for h in windows(process.pid)
        if classname(h) == "#32770" and u.IsWindowEnabled(h)
        and all(u.GetDlgItem(h, identifier) for identifier in (2, 6, 7))), None),
        "unsaved document Save/Discard/Cancel confirmation", process)
    click(confirmation, 7)
    wait_for(lambda: saved.name in text(main) and not modified(main) and u.IsWindowEnabled(main), "technical document reopened from saved bytes", process)
    editor_value("PCB-0008")
    results["checks"].append("technical object insertion, recipe editing, Undo/Redo and edit after saved-document reopen")


def pdf_text(dll_path, path, by_page=False):
    pdf = c.WinDLL(str(dll_path))
    pdf.FPDF_LoadDocument.argtypes, pdf.FPDF_LoadDocument.restype = [c.c_char_p, c.c_char_p], c.c_void_p
    pdf.FPDF_GetPageCount.argtypes = [c.c_void_p]
    pdf.FPDF_LoadPage.argtypes, pdf.FPDF_LoadPage.restype = [c.c_void_p, c.c_int], c.c_void_p
    pdf.FPDFText_LoadPage.argtypes, pdf.FPDFText_LoadPage.restype = [c.c_void_p], c.c_void_p
    pdf.FPDFText_CountChars.argtypes = [c.c_void_p]
    pdf.FPDFText_GetText.argtypes = [c.c_void_p, c.c_int, c.c_int, c.POINTER(c.c_ushort)]
    for name in ("FPDF_CloseDocument", "FPDF_ClosePage", "FPDFText_ClosePage"):
        getattr(pdf, name).argtypes = [c.c_void_p]
    pdf.FPDF_InitLibrary()
    document = pdf.FPDF_LoadDocument(str(path).encode("utf-8"), None)
    assert document, str(path)
    try:
        output = []
        assert 0 < pdf.FPDF_GetPageCount(document) <= 1000
        for index in range(pdf.FPDF_GetPageCount(document)):
            page = pdf.FPDF_LoadPage(document, index)
            assert page
            text_page = pdf.FPDFText_LoadPage(page)
            assert text_page
            try:
                count = pdf.FPDFText_CountChars(text_page)
                assert 0 <= count <= 500_000
                data = (c.c_ushort * (count + 1))()
                length = pdf.FPDFText_GetText(text_page, 0, count, data)
                output.append(bytes(data)[:max(0, length - 1) * 2].decode("utf-16-le"))
            finally:
                pdf.FPDFText_ClosePage(text_page)
                pdf.FPDF_ClosePage(page)
        return output if by_page else "\n".join(output)
    finally:
        pdf.FPDF_CloseDocument(document)
        pdf.FPDF_DestroyLibrary()


def pdf_image_layout(dll_path, path):
    pdf = c.WinDLL(str(dll_path))
    pdf.FPDF_LoadDocument.argtypes, pdf.FPDF_LoadDocument.restype = [c.c_char_p, c.c_char_p], c.c_void_p
    pdf.FPDF_GetPageCount.argtypes = [c.c_void_p]
    pdf.FPDF_LoadPage.argtypes, pdf.FPDF_LoadPage.restype = [c.c_void_p, c.c_int], c.c_void_p
    pdf.FPDF_CloseDocument.argtypes = [c.c_void_p]
    pdf.FPDF_ClosePage.argtypes = [c.c_void_p]
    pdf.FPDF_GetPageWidthF.argtypes, pdf.FPDF_GetPageWidthF.restype = [c.c_void_p], c.c_float
    pdf.FPDF_GetPageHeightF.argtypes, pdf.FPDF_GetPageHeightF.restype = [c.c_void_p], c.c_float
    pdf.FPDFPage_CountObjects.argtypes = [c.c_void_p]
    pdf.FPDFPage_GetObject.argtypes, pdf.FPDFPage_GetObject.restype = [c.c_void_p, c.c_int], c.c_void_p
    pdf.FPDFPageObj_GetType.argtypes = [c.c_void_p]
    pdf.FPDFImageObj_GetImagePixelSize.argtypes = [c.c_void_p, c.POINTER(c.c_uint), c.POINTER(c.c_uint)]
    pdf.FPDF_InitLibrary()
    document = pdf.FPDF_LoadDocument(str(path).encode("utf-8"), None)
    assert document
    layout = []
    try:
        for index in range(pdf.FPDF_GetPageCount(document)):
            page = pdf.FPDF_LoadPage(document, index)
            assert page
            try:
                images = []
                for i in range(pdf.FPDFPage_CountObjects(page)):
                    obj = pdf.FPDFPage_GetObject(page, i)
                    if pdf.FPDFPageObj_GetType(obj) == 3:
                        width, height = c.c_uint(), c.c_uint()
                        assert pdf.FPDFImageObj_GetImagePixelSize(obj, c.byref(width), c.byref(height))
                        images.append((width.value, height.value))
                layout.append(((pdf.FPDF_GetPageWidthF(page), pdf.FPDF_GetPageHeightF(page)), images))
            finally:
                pdf.FPDF_ClosePage(page)
        return layout
    finally:
        pdf.FPDF_CloseDocument(document)
        pdf.FPDF_DestroyLibrary()


def pdf_page_labels(dll_path, path):
    # FPDF_GetPageLabel returns UTF-16LE byte count including the terminator.
    # https://pdfium.googlesource.com/pdfium/+/refs/heads/main/public/fpdf_doc.h
    pdf = c.WinDLL(str(dll_path))
    pdf.FPDF_LoadDocument.argtypes, pdf.FPDF_LoadDocument.restype = [c.c_char_p, c.c_char_p], c.c_void_p
    pdf.FPDF_GetPageCount.argtypes = [c.c_void_p]
    pdf.FPDF_GetPageLabel.argtypes, pdf.FPDF_GetPageLabel.restype = [c.c_void_p, c.c_int, c.c_void_p, c.c_ulong], c.c_ulong
    pdf.FPDF_CloseDocument.argtypes = [c.c_void_p]
    pdf.FPDF_InitLibrary()
    document = pdf.FPDF_LoadDocument(str(path).encode("utf-8"), None)
    assert document
    try:
        labels = []
        for index in range(pdf.FPDF_GetPageCount(document)):
            size = pdf.FPDF_GetPageLabel(document, index, None, 0)
            assert size <= 65536 and size % 2 == 0
            if size == 0:
                labels.append(None)
                continue
            value = c.create_string_buffer(size)
            assert pdf.FPDF_GetPageLabel(document, index, value, size) == size
            labels.append(value.raw[:-2].decode("utf-16-le"))
        return labels
    finally:
        pdf.FPDF_CloseDocument(document)


def audit_page_labels(process, main, binary, output, results):
    expected = ["Плата-aa", "Плата-bb", "Плата-cc"]
    fill_prompt(process, main, 83, "Page Labels", ["1", "3", "a, b, c", "Плата-", "27"])
    def save(name):
        path = output / name
        save_as(main)
        choose_file(process, path)
        output_ready(process, main, path, b"%PDF-")
        return pdf_page_labels(binary.parent / "pdfium.dll", path)
    assert save("page-labels.pdf") == expected
    command(main, 4)
    assert save("page-labels-undo.pdf") == [None, None, None]
    command(main, 5)
    assert save("page-labels-redo.pdf") == expected
    fill_prompt(process, main, 84, "Go to Page", ["Плата-bb"])
    wait_for(lambda: u.SendMessageW(u.GetDlgItem(main, 100), 0x188, 0, 0) == 1, "navigation by custom page label", process)
    command(main, 85)
    assert save("page-labels-clear.pdf") == [None, None, None]
    command(main, 4)
    assert save("page-labels-restored.pdf") == expected
    command(main, 1)
    choose_file(process, output / "page-labels.pdf")
    wait_for(lambda: "page-labels.pdf" in text(main) and u.IsWindowEnabled(main), "labelled document reopened", process)
    fill_prompt(process, main, 84, "Go to Page", ["Плата-cc"])
    wait_for(lambda: u.SendMessageW(u.GetDlgItem(main, 100), 0x188, 0, 0) == 2, "label navigation after reopen", process)
    results["checks"].append("native PDF label range/style/prefix, full Undo/Redo, clearing, independent PDFium labels and navigation after reopen")


def audit_pdf_page_exports(process, main, binary, output, results):
    source = output / "page-export-source.pdf"
    minimal_pdf(source, ["PAGE-ONE", "PAGE-TWO", "PAGE-THREE"])
    original = source.read_bytes()
    command(main, 1)
    choose_file(process, source)
    wait_for(lambda: source.name in text(main) and u.IsWindowEnabled(main), "three-page source opened", process)
    caption = text(main)
    command(main, 80)
    settings = modal(process, title="Extract PDF Pages", native_class="Suite42InputDialog")
    click(settings, 2)
    wait_for(lambda: gone(settings) and u.IsWindowEnabled(main), "page settings cancelled", process)
    assert text(main) == caption
    fill_prompt(process, main, 80, "Extract PDF Pages", ["3,1"])
    target = output / "chosen-pages.pdf"
    choose_file(process, target)
    output_ready(process, main, target, b"%PDF-")
    wait_for(lambda: any("exported successfully" in text(h) for h in windows(process.pid, main)), "page export completed", process)
    extracted = pdf_text(binary.parent / "pdfium.dll", target, by_page=True)
    assert [page.strip() for page in extracted] == ["PAGE-THREE", "PAGE-ONE"], extracted
    fill_prompt(process, main, 81, "Split PDF Pages to ZIP", ["3-1"])
    archive = output / "split-pages.zip"
    choose_file(process, archive)
    output_ready(process, main, archive, b"PK")
    wait_for(lambda: any("exported successfully" in text(h) for h in windows(process.pid, main)), "split export completed", process)
    with zipfile.ZipFile(archive) as zip_file:
        expected = [("0001-page-0003.pdf", "PAGE-THREE"), ("0002-page-0002.pdf", "PAGE-TWO"), ("0003-page-0001.pdf", "PAGE-ONE")]
        assert zip_file.namelist() == [name for name, _ in expected]
        for name, label in expected:
            path = output / name
            path.write_bytes(zip_file.read(name))
            assert [page.strip() for page in pdf_text(binary.parent / "pdfium.dll", path, by_page=True)] == [label]
    invalid = output / "invalid-selection.pdf"
    fill_prompt(process, main, 80, "Extract PDF Pages", ["1-2,2"])
    choose_file(process, invalid)
    error = wait_for(lambda: next((h for h in windows(process.pid)
        if classname(h) == "#32770" and u.IsWindowEnabled(h)
        and "only once" in " ".join(text(control) for control in windows_for_dialog(h))), None),
        "overlapping page selection error", process)
    assert "only once" in " ".join(text(h) for h in windows_for_dialog(error))
    click(error, 1)
    wait_for(lambda: u.IsWindowEnabled(main), "invalid page range refused", process)
    assert not invalid.exists() and source.read_bytes() == original and text(main) == caption
    results["checks"].append("native page-list extraction/split ZIP, reverse ordering, independent PDFium text, settings Cancel and overlapping-range refusal preserve the source")
    audit_page_labels(process, main, binary, output, results)



def audit_crop_command(process, main, binary, output, results):
    def export(suffix):
        path = output / f"{binary.stem}-crop-{suffix}.png"
        if binary.stem.lower() == "scn42":
            command(main, 31)
        else:
            save_as(main)
        choose_file(process, path)
        output_ready(process, main, path, b"\x89PNG\r\n\x1a\n")
        return png_pixels(path)
    baseline = export("baseline")
    assert baseline[:2] == (64, 64)
    title = "Crop page" if binary.stem.lower() == "scn42" else "Crop rectangle"
    fill_prompt(process, main, 18, title, ["4", "8", "32", "32"])
    wait_for(lambda: u.IsWindowEnabled(main), "native crop applied", process)
    cropped = export("applied")
    expected = b"".join(baseline[2][(y * 64 + 4) * 4:(y * 64 + 36) * 4] for y in range(8, 40))
    assert cropped == (32, 32, expected)
    command(main, 4)
    assert export("undo") == baseline
    command(main, 5)
    assert export("redo") == cropped
    results["checks"].append("crop has its own native command, exact pixel bounds and full Undo/Redo; Save As remains separate")


def pdf_annotation_counts(dll_path, path):
    pdf = c.WinDLL(str(dll_path))
    pdf.FPDF_LoadDocument.argtypes, pdf.FPDF_LoadDocument.restype = [c.c_char_p, c.c_char_p], c.c_void_p
    pdf.FPDF_GetPageCount.argtypes = [c.c_void_p]
    pdf.FPDF_LoadPage.argtypes, pdf.FPDF_LoadPage.restype = [c.c_void_p, c.c_int], c.c_void_p
    pdf.FPDFPage_GetAnnotCount.argtypes = [c.c_void_p]
    pdf.FPDF_ClosePage.argtypes, pdf.FPDF_CloseDocument.argtypes = [c.c_void_p], [c.c_void_p]
    pdf.FPDF_InitLibrary()
    document = pdf.FPDF_LoadDocument(str(path).encode("utf-8"), None)
    assert document
    try:
        counts = []
        for index in range(pdf.FPDF_GetPageCount(document)):
            page = pdf.FPDF_LoadPage(document, index)
            assert page
            try:
                count = pdf.FPDFPage_GetAnnotCount(page)
                assert count >= 0
                counts.append(count)
            finally:
                pdf.FPDF_ClosePage(page)
        return counts
    finally:
        pdf.FPDF_CloseDocument(document)


def audit_rectangle_command(process, main, binary, output, results):
    def save(suffix):
        path = output / f"rectangle-{suffix}.pdf"
        save_as(main)
        choose_file(process, path)
        output_ready(process, main, path, b"%PDF-")
        return path, pdf_annotation_counts(binary.parent / "pdfium.dll", path)
    _, baseline = save("baseline")
    snackbar = wait_for(lambda: next((h for h in windows(process.pid) if classname(h) == "Off42Snackbar" and u.IsWindowVisible(h)), None), "save snackbar", process)
    assert text(snackbar) == "Saved: rectangle-baseline.pdf", text(snackbar)
    assert len([h for h in windows(process.pid) if classname(h) == "Off42Snackbar"]) == 1, "more than one snackbar"
    command(main, 18)
    wait_for(lambda: any("Tool: Rectangle" in text(h) for h in windows(process.pid, main)), "rectangle tool command", process)
    canvas = wait_for(lambda: next((h for h in windows(process.pid, main) if classname(h) == "Suite42Canvas"), None), "rendered PDF canvas", process)
    u.SendMessageW(canvas, 0x201, 1, page_point(canvas, 80, 80))
    u.SendMessageW(canvas, 0x200, 1, page_point(canvas, 180, 160))
    u.SendMessageW(canvas, 0x202, 0, page_point(canvas, 180, 160))
    marked_path, marked = save("applied")
    assert sum(marked) == sum(baseline) + 1
    import re
    assert re.search(rb"/Subtype\s*/Square", marked_path.read_bytes())
    command(main, 4)
    assert save("undo")[1] == baseline
    command(main, 5)
    assert save("redo")[1] == marked
    results["checks"].append("rectangle command is separate from Save As; native mouse drawing, PDFium annotation count and Undo/Redo output")



def audit_pdf_text_exports(process, main, binary, output, results):
    import xml.etree.ElementTree as ET
    from html.parser import HTMLParser
    source = output / "pdf-text-source.pdf"
    minimal_pdf(source, ["PAGE-ONE", "PAGE-TWO", "PAGE-THREE"])
    original = source.read_bytes()
    command(main, 1)
    choose_file(process, source)
    wait_for(lambda: source.name in text(main) and u.IsWindowEnabled(main), "text export source opened", process)
    command(main, 11)  # Delete the first page without saving the PDF.
    wait_for(lambda: modified(main) and any("Page 1 of 2" in text(h) for h in windows(process.pid, main)), "current PDF page deletion", process)
    caption = text(main)
    command(main, 86)
    settings = modal(process, title="Export PDF Text", native_class="Suite42InputDialog")
    click(settings, 2)
    wait_for(lambda: gone(settings) and u.IsWindowEnabled(main), "text settings cancelled", process)
    formats = [("txt", "Plain text (TXT)"), ("rtf", "Rich text (RTF)"), ("html", "Web page (HTML)"), ("docx", "Word document (DOCX)")]
    for extension, name in formats:
        fill_prompt(process, main, 86, "Export PDF Text", ["2,1", name])
        path = output / ("current-pdf-text." + extension)
        choose_file(process, path)
        wait_for(lambda: path.is_file() and any("PDF text exported successfully" in text(h) for h in windows(process.pid, main)), "text export " + extension, process)
        data = path.read_bytes()
        if extension == "docx":
            with zipfile.ZipFile(path) as archive:
                root = ET.fromstring(archive.read("word/document.xml"))
            ns = {"w": "http://schemas.openxmlformats.org/wordprocessingml/2006/main"}
            value = "\n".join(node.text or "" for node in root.findall(".//w:t", ns))
            assert root.find(".//w:pageBreakBefore", ns) is not None
        elif extension == "html":
            class Extract(HTMLParser):
                def __init__(self):
                    super().__init__(); self.parts = []
                def handle_data(self, value):
                    self.parts.append(value)
            parser = Extract(); parser.feed(data.decode("utf-8")); value = "".join(parser.parts)
            assert "page-break-before:always" in data.decode("utf-8")
        elif extension == "rtf":
            assert data.startswith(b"{\\rtf") and b"\\pagebb" in data
            value = data.decode("ascii")
        else:
            value = data.decode("utf-8")
            assert "\f" in value
        assert value.index("PAGE-THREE") < value.index("PAGE-TWO"), value
        assert "PAGE-ONE" not in value, value
        assert source.read_bytes() == original and text(main) == caption
    fill_prompt(process, main, 86, "Export PDF Text", ["1-2", "Plain text (TXT)"])
    picker = modal(process, native_class="#32770")
    click(picker, 2)
    wait_for(lambda: u.IsWindowEnabled(main), "text file picker cancelled", process)
    assert source.read_bytes() == original and text(main) == caption
    command(main, 4)
    wait_for(lambda: not modified(main), "export leaves page Undo intact", process)
    results["checks"].append("native TXT/RTF/HTML/DOCX exports use current unsaved pages in requested order, retain page boundaries, cancel without changes and preserve PDF source/history")


def copied_selection(edit):
    u.SendMessageW(edit,0x301,0,0)  # WM_COPY operates inside the actual Rich Edit process.
    return clipboard_text()


def clipboard_text():
    u.OpenClipboard.argtypes=[w.HWND]
    u.GetClipboardData.argtypes,u.GetClipboardData.restype=[w.UINT],w.HANDLE
    kernel=c.WinDLL("kernel32",use_last_error=True)
    kernel.GlobalLock.argtypes,kernel.GlobalLock.restype=[w.HANDLE],c.c_void_p
    kernel.GlobalUnlock.argtypes=[w.HANDLE]
    kernel.GlobalSize.argtypes,kernel.GlobalSize.restype=[w.HANDLE],c.c_size_t
    if not u.OpenClipboard(None):return None
    try:
        data=u.GetClipboardData(13)
        if not data:return None
        size=kernel.GlobalSize(data)
        assert 0<size<=65536
        pointer=kernel.GlobalLock(data)
        if not pointer:return None
        try:
            value=c.string_at(pointer,size)
            return value.decode("utf-16-le").split("\0",1)[0]
        finally:kernel.GlobalUnlock(data)
    finally:u.CloseClipboard()


def audit_rich_format(process,main,binary,output,results):
    picture=output/'format-picture.png'
    write_png(picture,2,2,bytes([80,30,180,255])*4)
    source=output/'rich-format-source.rtf'
    source.write_bytes(br'{\rtf1\ansi\deff0{\fonttbl{\f0 Arial;}}\pard Head \u-10179?\u-8704?\par '
        +br'\trowd\cellx2000\cellx4000\pard\intbl Cell\cell Other\cell\row '
        +br'\pard {\pict\pngblip\picw2\pich2\picwgoal240\pichgoal240 '+picture.read_bytes().hex().encode('ascii')
        +br'}\par After\par Tail\par}')
    original=source.read_bytes()
    open_fixture(process,main,source)
    wait_for(lambda:source.name in text(main)and u.IsWindowEnabled(main),'format fixture opened',process)
    edit=u.GetDlgItem(main,101)
    def saved(name):
        path=output/name;save_as(main);choose_file(process,path,format_name='DOC42 project');output_ready(process,main,path,b'{')
        return json.loads(path.read_text(encoding='utf-8'))['state']
    def selection():
        packed=u.SendMessageW(edit,0xB0,0,0);return packed&0xffff,(packed>>16)&0xffff
    def find(query):
        find_prompt(process,main,7,'Find next',[query])
        wait_for(lambda:copied_selection(edit)==query,'native formatting selection '+query,process)
        return selection()
    def runs(state):
        paragraphs=[]
        for block in state['blocks']:
            if 'Paragraph'in block:paragraphs.append(block['Paragraph'])
            if 'Table'in block:
                for row in block['Table']['rows']:
                    for cell in row:paragraphs.extend(cell['paragraphs'])
        return [run for paragraph in paragraphs for run in paragraph['runs']]
    baseline=saved('rich-format-before.doc42')
    _,end=find('After');u.SendMessageW(edit,0xB1,end,end)
    assert u.GetMenuState(window_menu(main),300,0)&3==0,'Bold is unavailable at the insertion point'
    caption=text(main)
    command(main,300)
    wait_for(lambda:u.GetMenuState(window_menu(main),300,0)&8,'bold insertion attributes enabled',process)
    assert text(main)==caption,'Changing typing attributes dirtied existing content'
    click(main,303);font=modal(process,native_class='#32770');click(font,2)
    wait_for(lambda:u.IsWindowEnabled(main),'font Cancel',process);assert text(main)==caption
    class GuiThreadInfo(c.Structure):
        _fields_=[('size',w.DWORD),('flags',w.DWORD)]+[(name,w.HWND)for name in['active','focus','capture','menu_owner','move_size','caret']]+[('caret_rect',w.RECT)]
    info=GuiThreadInfo();info.size=c.sizeof(info);u.GetGUIThreadInfo.argtypes=[w.DWORD,c.POINTER(GuiThreadInfo)]
    wait_for(lambda:u.GetGUIThreadInfo(u.GetWindowThreadProcessId(main,None),c.byref(info))and info.focus==edit,'Font Cancel returns keyboard focus to the document',process)
    assert u.GetMenuState(window_menu(main),300,0)&8,'Font Cancel changed insertion formatting'
    replace_selection(edit,' typed',undoable=0)
    wait_for(lambda: modified(main),'typed styled text committed',process)
    typed=saved('rich-format-typed.doc42')
    assert any('typed'in run['text']and run['style']['bold']for run in runs(typed)),runs(typed)
    assert any(run['text']=='After'and not run['style']['bold']for run in runs(typed)),runs(typed)
    command(main,4);assert saved('rich-format-typing-undo.doc42')['blocks']==baseline['blocks']
    command(main,5);assert saved('rich-format-typing-redo.doc42')['blocks']==typed['blocks']
    find('Cell');assert u.GetMenuState(window_menu(main),300,0)&3==0,'Bold unavailable in a table cell'
    command(main,300);wait_for(lambda: modified(main),'table character style committed',process)
    table=saved('rich-format-table.doc42')
    assert any(run['text']=='Cell'and run['style']['bold']for run in runs(table)),runs(table)
    assert any(run['text']=='Other'and not run['style']['bold']for run in runs(table)),runs(table)
    assert [b for b in table['blocks']if 'Image'in b]==[b for b in baseline['blocks']if 'Image'in b]
    command(main,4);assert saved('rich-format-table-undo.doc42')['blocks']==typed['blocks']
    command(main,5);assert saved('rich-format-table-redo.doc42')['blocks']==table['blocks']
    start,_=find('After');_,end=find('Tail');u.SendMessageW(edit,0xB1,start,end)
    command(main,301);wait_for(lambda: modified(main),'multiple paragraph character style',process)
    multi=saved('rich-format-multiple.doc42')
    for word in('After','typed','Tail'):
        assert any(word in run['text']and run['style']['italic']for run in runs(multi)),(word,runs(multi))
    command(main,4);assert saved('rich-format-multiple-undo.doc42')['blocks']==table['blocks']
    command(main,5);assert saved('rich-format-multiple-redo.doc42')['blocks']==multi['blocks']
    reopened=output/'rich-format-multiple.doc42';command(main,1);choose_file(process,reopened)
    wait_for(lambda:reopened.name in text(main) and not modified(main),'formatted document reopened',process)
    assert saved('rich-format-reopened.doc42')['blocks']==multi['blocks']
    _,end=find('After');u.SendMessageW(edit,0xB1,end,end)
    command(main,307);wait_for(lambda: modified(main),'caret paragraph aligned right',process)
    right=saved('rich-paragraph-right.doc42')
    def paragraph(state,word):
        return next(block['Paragraph']for block in state['blocks']if'Paragraph'in block and word in''.join(run['text']for run in block['Paragraph']['runs']))
    assert paragraph(right,'After')['style']['alignment']=='Right'
    assert paragraph(right,'Tail')['style']['alignment']=='Left'
    command(main,4);assert saved('rich-paragraph-right-undo.doc42')['blocks']==multi['blocks']
    command(main,5);assert saved('rich-paragraph-right-redo.doc42')['blocks']==right['blocks']
    start,_=find('After');_,end=find('Tail');u.SendMessageW(edit,0xB1,start,end)
    command(main,306);wait_for(lambda: modified(main),'paragraph range centered',process)
    centered=saved('rich-paragraph-centered.doc42')
    for word in('After','Tail'):assert paragraph(centered,word)['style']['alignment']=='Center'
    assert [block for block in centered['blocks']if'Table'in block]==[block for block in right['blocks']if'Table'in block]
    command(main,4);assert saved('rich-paragraph-centered-undo.doc42')['blocks']==right['blocks']
    command(main,5);assert saved('rich-paragraph-centered-redo.doc42')['blocks']==centered['blocks']
    open_fixture(process,main,output/'rich-paragraph-centered.doc42')
    assert saved('rich-paragraph-reopened.doc42')['blocks']==centered['blocks']
    capture_window(main,output/'DOC42-rich-formatted.bmp')
    assert source.read_bytes()==original
    results['checks'].append('insertion-point formatting leaves existing content clean, typed bold after a picture survives save/Undo/Redo, Font Cancel is readonly, table formatting preserves other cells/images, multi-paragraph italic and caret/range paragraph alignment survive complete Undo/Redo and reopen')


def audit_rich_search(process,main,binary,output,results):
    picture=output/"search-picture.png"
    write_png(picture,2,2,bytes([20,40,60,255])*4)
    original_picture=picture.read_bytes()
    source=output/"rich-search-source.rtf"
    body=br"{\rtf1\ansi\deff0{\fonttbl{\f0 Arial;}}\pard Before \u-10179?\u-8704? TARGET\par "
    body+=br"\trowd\cellx2000\cellx4000\pard\intbl Table TARGET\cell Other cell\cell\row "
    body+=br"\pard {\pict\pngblip\picw2\pich2\picwgoal240\pichgoal240 "+original_picture.hex().encode("ascii")+br"}\par After TARGET\par}"
    source.write_bytes(body);original=source.read_bytes()
    command(main,1);choose_file(process,source)
    wait_for(lambda:source.name in text(main)and u.IsWindowEnabled(main),"rich table/picture source opened",process)
    edit=u.GetDlgItem(main,101)
    def selection():
        packed=u.SendMessageW(edit,0xB0,0,0)
        return packed&0xffff,(packed>>16)&0xffff
    def statistics(characters, selected=None):
        before = selection()
        command(main,360)
        dialog=modal(process,title="Statistics",native_class="#32770")
        value=" ".join(text(h)for h in windows_for_dialog(dialog))
        document, _, part = value.partition("Selection\n")
        assert "Words: 8" in document and f"Characters (with spaces): {characters}" in document and f"Characters (no spaces): {characters-5}" in document and "Paragraphs: 4" in document,value
        lines = bounded_send(edit, 0xBA)  # EM_GETLINECOUNT
        assert lines >= 4 and f"Lines: {lines}" in document, value
        if selected is not None:
            words, count, nonspace, paragraphs = selected
            assert (f"Words: {words}\n" in part and f"Characters (with spaces): {count}\n" in part
                    and f"Characters (no spaces): {nonspace}\n" in part and f"Paragraphs: {paragraphs}" in part), value
            first = bounded_send(edit, 0x400 + 54, 0, before[0])
            last = bounded_send(edit, 0x400 + 54, 0, before[1] - 1)
            assert first <= last < lines and f"Lines: {last - first + 1}" in part, value
        elif before[0] == before[1]:
            assert not part and "Selection statistics unavailable" not in value, value
        click(dialog,1)
        wait_for(lambda:u.IsWindowEnabled(main),"read-only statistics closed",process)
        assert selection() == before
        wait_for(lambda:any("8 words"in text(h)for h in windows(process.pid,main)),"structured document status word count",process)
    statistics(49)
    u.SendMessageW(edit,0xB1,0,0)
    positions=[]
    for index in range(4):
        previous=selection()
        find_prompt(process,main,7,"Find next",["TARGET"])
        expected=positions[0] if index==3 else None
        wait_for(lambda:u.IsWindowEnabled(main)and selection()!=previous and (expected is None or selection()==expected),"find body/table/after-picture wrap",process)
        assert copied_selection(edit)=="TARGET"
        positions.append(selection())
    assert positions[0][0]<positions[1][0]<positions[2][0] and positions[3]==positions[0],positions
    u.SendMessageW(edit, 0xB1, positions[1][0], positions[1][1])
    statistics(49, (1, 6, 6, 1))
    u.SendMessageW(edit, 0xB1, positions[0][0], positions[2][1])
    statistics(49, (7, 40, 37, 4))
    assert not modified(main) and source.read_bytes()==original
    def saved(name):
        target=output/name
        save_as(main);choose_file(process,target,format_name="DOC42 project")
        output_ready(process,main,target,b"{")
        return json.loads(target.read_text(encoding="utf-8"))
    baseline=saved("rich-search-before.doc42")
    find_prompt(process,main,8,"Replace all",["TARGET","REPLACED"])
    confirmation=wait_for(lambda:next((h for h in windows(process.pid)if classname(h)=="#32770"and u.IsWindowEnabled(h)and "Replaced 3"in" ".join(text(c)for c in windows_for_dialog(h))),None),"three body/table replacements",process)
    click(confirmation,1)
    replaced=saved("rich-search-after.doc42")
    statistics(55)
    blocks=replaced["state"]["blocks"]
    paragraphs=[]
    for block in blocks:
        if "Paragraph"in block:paragraphs.append(block["Paragraph"])
        if "Table"in block:
            for row in block["Table"]["rows"]:
                for cell in row:paragraphs.extend(cell["paragraphs"])
    visible="\n".join("".join(run["text"]for run in p["runs"])for p in paragraphs)
    assert visible.count("REPLACED")==3 and "TARGET"not in visible
    assert sum("Table"in block for block in blocks)==1
    pictures=[block["Image"]for block in blocks if "Image"in block]
    assert len(pictures)==1 and bytes(pictures[0]["data"])==original_picture
    assert pictures==[block["Image"]for block in baseline["state"]["blocks"]if "Image"in block]
    command(main,4)
    assert saved("rich-search-undo.doc42")["state"]["blocks"]==baseline["state"]["blocks"]
    command(main,5)
    assert saved("rich-search-redo.doc42")["state"]["blocks"]==blocks
    command(main,4)
    command(main,1);choose_file(process,output/"rich-search-after.doc42")
    confirmation=wait_for(lambda:next((h for h in windows(process.pid)if classname(h)=="#32770"and u.IsWindowEnabled(h)and all(u.GetDlgItem(h,i)for i in (2,6,7))),None),"discard rich replacement undo",process)
    click(confirmation,7)
    wait_for(lambda:"rich-search-after.doc42"in text(main) and not modified(main),"rich replacement reopened",process)
    u.SendMessageW(edit,0xB1,0,0)
    find_prompt(process,main,7,"Find next",["REPLACED"])
    wait_for(lambda:selection()[1]-selection()[0]==8,"reopened rich text search",process)
    assert copied_selection(edit)=="REPLACED" and source.read_bytes()==original
    statistics(55)
    results["checks"].append("structured body/table/image and selection statistics retain Unicode grapheme counts through replace/history/reopen, across cells and around an image; native rich Find traverses offsets and wraps; Replace All retains table/image bytes, complete Undo/Redo/save and dirty/discard/reopen")


def audit_doc_navigator(process, main, output, results):
    fixture = Path(__file__).resolve().parent.parent / "crates/doc42-core/fixtures/native-rich-edit-picture.doc42"
    project = json.loads(fixture.read_text(encoding="utf-8"))
    state = project["state"]
    state["blocks"][0]["Paragraph"]["style"]["outline_level"] = 0
    state["blocks"][2]["Image"]["alt"] = "Board photograph"
    state["blocks"][3]["Paragraph"]["style"]["outline_level"] = 1
    state["blocks"][4]["Paragraph"]["runs"][0]["link"] = "https://example.com/"
    position = {"paragraph": 6, "offset": 0}
    state["bookmarks"] = [{"id": 8, "name": "BoardTarget", "start": position, "end": position}]
    state["next_id"] = 9
    source = output / "doc-navigator-source.doc42"
    source.write_text(json.dumps(project), encoding="utf-8")
    original = source.read_bytes()
    open_fixture(process, main, source)
    listing, edit = u.GetDlgItem(main, 100), u.GetDlgItem(main, 101)

    def labels():
        count = u.SendMessageW(listing, 0x18B, 0, 0)
        assert 0 <= count <= 100
        result = []
        for index in range(count):
            length = u.SendMessageW(listing, 0x18A, index, 0)
            assert 0 <= length <= 512
            buffer = c.create_unicode_buffer(length + 1)
            u.SendMessageW(listing, 0x189, index, c.cast(buffer, c.c_void_p).value)
            result.append(buffer.value)
        return result

    def selection():
        packed = u.SendMessageW(edit, 0xB0, 0, 0)
        return packed & 0xffff, (packed >> 16) & 0xffff

    def jump(label, accept):
        row = labels().index(label)
        assert u.SendMessageW(listing, 0x186, row, 0) == row
        command(main, 100 | (1 << 16))
        return wait_for(lambda: selection() if accept(selection()) else None, f"Navigator jump to {label}", process)

    assert not u.IsWindowVisible(listing)
    command(main, 361)
    wait_for(lambda: u.IsWindowVisible(listing) and "BoardTarget" in labels(), "Navigator sidebar shown", process)
    assert labels()[:3] == ["Headings", "Head 😀", "  After"]
    assert all(label in labels() for label in ("Tables", "Table 1", "Images", "Board photograph", "Bookmarks", "Links"))
    head = jump("Head 😀", lambda selected: selected == (0, 7))
    assert copied_selection(edit) == "Head 😀"
    table = jump("Table 1", lambda selected: selected[0] == selected[1] and selected[0] > head[1])
    picture = jump("Board photograph", lambda selected: selected[1] == selected[0] + 1 and selected[0] > table[0])
    heading = jump("  After", lambda selected: selected[1] == selected[0] + 5 and selected[0] > picture[1])
    assert copied_selection(edit) == "After"
    jump("Tail", lambda selected: selected[1] == selected[0] + 4 and selected[0] > heading[1])
    assert jump("BoardTarget", lambda selected: selected == (heading[0], heading[0])) == (heading[0], heading[0])
    assert not modified(main) and u.GetMenuState(window_menu(main), 4, 0) & 3
    jump("  After", lambda selected: selected == heading)
    replacement = c.create_unicode_buffer("Updated heading")
    u.SendMessageW(edit, 0xC2, 1, c.cast(replacement, c.c_void_p).value)
    try:
        wait_for(lambda: "  Updated heading" in labels(), "Navigator heading changes after editing", process)
    except AssertionError as error:
        raise AssertionError(f"{error}\nNavigator rows: {labels()}") from error
    assert "  After" not in labels()
    capture_window(main, output / "DOC42-navigator.bmp")
    command(main, 4)
    wait_for(lambda: "  After" in labels() and not modified(main), "Navigator and dirty state restored by Undo", process)
    command(main, 361)
    wait_for(lambda: not u.IsWindowVisible(listing), "Navigator hidden", process)
    assert source.read_bytes() == original
    results["checks"].append("DOC42 Navigator sidebar follows native edit and Undo, jumps through Unicode headings, tables, image markers and a bookmark after nontext blocks without changing source or edit history")


def audit_doc_search_options(process, main, output, results):
    picture = output / "search-picture.png"
    image = picture.read_bytes()
    source = output / "search-options.rtf"
    body = br"{\rtf1\ansi\deff0{\fonttbl{\f0 Arial;}}\pard \u-10179?\u-8704? \b Cat-17\b0  cat-23 SCAT-99\par "
    body += br"\trowd\cellx2000\cellx4000\pard\intbl cat-42\cell Other cell\cell\row "
    body += br"\pard {\pict\pngblip\picw2\pich2\picwgoal240\pichgoal240 " + image.hex().encode("ascii") + br"}\par After CAT-55\par}"
    source.write_bytes(body)
    open_fixture(process, main, source)
    edit = u.GetDlgItem(main, 101)

    def saved(suffix):
        target = output / ("search-options-" + suffix + ".doc42")
        save_as(main)
        choose_file(process, target, format_name="DOC42 project")
        output_ready(process, main, target, b"{")
        return json.loads(target.read_text(encoding="utf-8"))["state"]

    def find(pattern, match_case, regex, direction, expected):
        find_prompt(process, main, 7, "Find next", [pattern, match_case, "Yes", regex, direction])
        wait_for(lambda: u.IsWindowEnabled(main) and copied_selection(edit) == expected,
                 "DOC42 find selected " + expected, process)

    baseline = saved("before")
    u.SendMessageW(edit, 0xB1, 0, 0)
    find("cat", "Yes", "No", "Next", "cat")
    u.SendMessageW(edit, 0xB1, 0, 0)
    pattern = r"cat-(\d+)"
    find(pattern, "No", "Yes", "Next", "Cat-17")
    find(pattern, "No", "Yes", "Previous", "CAT-55")
    find_prompt(process, main, 8, "Replace all", [pattern, "REF:$1", "No", "Yes", "Yes", "Replace"])
    wait_for(lambda: u.IsWindowEnabled(main) and copied_selection(edit) == "Cat-17",
             "replace selection wrapped to next match", process)
    one = saved("one")
    assert one["blocks"][:-1] == baseline["blocks"][:-1]
    assert "REF:55" in "".join(run["text"] for run in one["blocks"][-1]["Paragraph"]["runs"])
    command(main, 4)
    assert saved("one-undo")["blocks"] == baseline["blocks"]
    command(main, 5)
    assert saved("one-redo")["blocks"] == one["blocks"]
    find_prompt(process, main, 8, "Replace all", [pattern, "ID-$1", "No", "Yes", "Yes", "Replace All"])
    confirmation = wait_for(lambda: next((h for h in windows(process.pid) if classname(h) == "#32770"
        and "Replaced 3" in " ".join(text(c) for c in windows_for_dialog(h))), None),
        "three whole-word capture replacements", process)
    click(confirmation, 1)
    changed = saved("all")
    first = changed["blocks"][0]["Paragraph"]["runs"]
    assert "ID-17 ID-23 SCAT-99" in "".join(run["text"] for run in first)
    assert any("ID-17" in run["text"] and run["style"]["bold"] for run in first)
    table = next(block["Table"] for block in changed["blocks"] if "Table" in block)
    assert table["rows"][0][0]["paragraphs"][0]["runs"][0]["text"] == "ID-42"
    assert [block for block in changed["blocks"] if "Image" in block] == [block for block in baseline["blocks"] if "Image" in block]
    command(main, 4)
    assert saved("all-undo")["blocks"] == one["blocks"]
    command(main, 5)
    assert saved("all-redo")["blocks"] == changed["blocks"]
    open_fixture(process, main, output / "search-options-all.doc42")
    assert saved("reopened")["blocks"] == changed["blocks"]
    assert source.read_bytes() == body and picture.read_bytes() == image
    results["checks"].append("DOC42 case-sensitive whole words, Unicode-aware next/previous, regex captures, one rich replacement with next match, whole-word all replacement, intact bold/table/image, Undo/Redo and normal reopen")


def audit_goal_seek(process,main,binary,output,results):
    source=output/'goal-seek-source.csv'
    with source.open('w',encoding='utf-8',newline='')as stream:
        csv.writer(stream).writerows([['1','=A1^2','UNCHANGED'],['1000','=PMT(0.05/12,120,A2)','OTHER'],['0','=1','CONSTANT']])
    original=source.read_bytes();open_fixture(process,main,source)
    wait_for(lambda:source.name in text(main)and u.IsWindowEnabled(main),'Goal Seek fixture opened',process)
    caption=text(main)
    fill_prompt(process,main,79,'Goal Seek',['B1','2','A1'])
    found=modal(process,title='Goal Seek found a solution',native_class='#32770')
    assert text(main)==caption and source.read_bytes()==original,'Trial calculations changed the live workbook'
    assert 'A1' in' '.join(text(h)for h in windows_for_dialog(found))
    click(found,7);wait_for(lambda:u.IsWindowEnabled(main),'Goal Seek result discarded',process);assert text(main)==caption
    def saved(name):
        path=output/name;save_as(main);choose_file(process,path,format_name='XLS42 workbook');output_ready(process,main,path,b'{')
        return json.loads(path.read_text(encoding='utf-8'))
    baseline=saved('goal-seek-before.xls42')
    fill_prompt(process,main,79,'Goal Seek',['B1','2','A1']);found=modal(process,title='Goal Seek found a solution',native_class='#32770');click(found,6)
    wait_for(lambda:u.IsWindowEnabled(main) and modified(main),'Goal Seek value accepted',process)
    changed=saved('goal-seek-after.xls42')
    cells={(cell['row'],cell['col']):cell for cell in changed['sheets'][0]['cells']}
    assert cells[(0,0)]['content']['type']=='Number'and abs(float(cells[(0,0)]['content']['value']['raw'])-2**0.5)<1e-8
    assert cells[(0,1)]['content']['value']['raw']=='=A1^2'
    before={(cell['row'],cell['col']):cell for cell in baseline['sheets'][0]['cells']}
    assert {key:value for key,value in cells.items()if key!=(0,0)}=={key:value for key,value in before.items()if key!=(0,0)}
    command(main,4);assert saved('goal-seek-undo.xls42')['sheets']==baseline['sheets']
    command(main,5);assert saved('goal-seek-redo.xls42')['sheets']==changed['sheets']
    caption=text(main);fill_prompt(process,main,79,'Goal Seek',['B3','2','A3'])
    failed=modal(process,title='Goal Seek',native_class='#32770');click(failed,1);wait_for(lambda:u.IsWindowEnabled(main),'unsolvable Goal Seek closed',process);assert text(main)==caption
    command(main,32);wait_for(lambda:u.GetMenuState(window_menu(main),79,0)&3,'protected Goal Seek disabled',process)
    command(main,33);wait_for(lambda:u.GetMenuState(window_menu(main),79,0)&3==0,'Goal Seek enabled after unprotect',process)
    dirty=modified(main);command(main,1);choose_file(process,output/'goal-seek-after.xls42')
    if dirty:
        discard=wait_for(lambda:next((h for h in windows(process.pid)if classname(h)=='#32770'and all(u.GetDlgItem(h,i)for i in(2,6,7))),None),'discard protection history',process);click(discard,7)
    wait_for(lambda:'goal-seek-after.xls42'in text(main) and not modified(main),'Goal Seek result reopened',process)
    assert saved('goal-seek-reopened.xls42')['sheets']==changed['sheets'] and source.read_bytes()==original
    results['checks'].append('background Goal Seek trials and No preserve the clean source, accepted square-root value changes one numeric cell, complete one-step Undo/Redo and reopen retain formulas and other cells, unsolvable trials are readonly, and protected sheets disable the command')


def audit_spelling(process,main,binary,output,results):
    import copy
    fixture=Path(__file__).resolve().parents[1]/'crates/doc42-core/fixtures/native-rich-edit-picture.doc42'
    project=json.loads(fixture.read_text(encoding='utf-8'));blocks=project['state']['blocks']
    blocks[0]['Paragraph']['runs'][0]['text']='😀 speling world'
    blocks[0]['Paragraph']['runs'][0]['style']['bold']=True
    table=next(b['Table']for b in blocks if 'Table'in b);table['rows'][0][0]['paragraphs'][0]['runs'][0]['text']='hello speling'
    source=output/'spelling-source.doc42';source.write_text(json.dumps(project,ensure_ascii=False),encoding='utf-8');original=source.read_bytes();open_fixture(process,main,source)
    edit=u.GetDlgItem(main,101)
    def saved(name):
        path=output/name;save_as(main);choose_file(process,path,format_name='DOC42 project');output_ready(process,main,path,b'{');return json.loads(path.read_text(encoding='utf-8'))['state']
    def select_word():
        bounded_send(edit,0xB1,0,0)
        find_prompt(process,main,7,'Find next',['speling']);wait_for(lambda:copied_selection(edit)=='speling','misspelled word selected',process)
    def start():
        fill_prompt(process,main,65504,'Spelling',['en-US'])
        dialog=modal(process,title='Spelling',native_class='Suite42InputDialog')
        assert text(u.GetDlgItem(dialog,100))=='speling'
        assert u.GetWindowLongW(u.GetDlgItem(dialog,100),-16)&0x800,'Original word must be readonly'
        combo=u.GetDlgItem(dialog,101);count=bounded_send(combo,0x146)
        choices=[]
        for index in range(count):
            buf=c.create_unicode_buffer(2048);bounded_send(combo,0x148,index,c.cast(buf,c.c_void_p).value);choices.append(buf.value)
        assert 'spelling'in choices,choices
        return dialog
    def complete():
        dialog=modal(process,title='Spelling',native_class='#32770');assert 'Spelling check complete.'in' '.join(text(h)for h in windows_for_dialog(dialog));click(dialog,1);wait_for(lambda:u.IsWindowEnabled(main),'spelling completion closed',process)
    baseline=saved('spelling-before.doc42');select_word();caption=text(main)
    dialog=start();capture_window(dialog,output/'DOC42-spelling-dialog.bmp');click(dialog,2);wait_for(lambda:gone(dialog) and u.IsWindowEnabled(main),'spelling Cancel closed',process)
    assert text(main)==caption and saved('spelling-cancel.doc42')==baseline
    select_word();dialog=start();set_text(u.GetDlgItem(dialog,101),'spelling');set_text(u.GetDlgItem(dialog,102),'Replace');click(dialog,1);complete()
    first=saved('spelling-body.doc42');expected=copy.deepcopy(baseline);expected['blocks'][0]['Paragraph']['runs'][0]['text']='😀 spelling world';assert first==expected,'Body correction changed formatting, tables or picture bytes'
    command(main,4);assert saved('spelling-body-undo.doc42')==baseline
    command(main,5);assert saved('spelling-body-redo.doc42')==first
    select_word();dialog=start();set_text(u.GetDlgItem(dialog,102),'Skip');click(dialog,1);complete();assert saved('spelling-skip.doc42')==first
    select_word();dialog=start();set_text(u.GetDlgItem(dialog,101),'spelling');click(dialog,1);complete()
    second=saved('spelling-table.doc42');expected=copy.deepcopy(first);table=next(b['Table']for b in expected['blocks']if 'Table'in b);table['rows'][0][0]['paragraphs'][0]['runs'][0]['text']='hello spelling';assert second==expected,'Table correction lost native/object offsets or formatting'
    command(main,4);assert saved('spelling-table-undo.doc42')==first
    command(main,5);assert saved('spelling-table-redo.doc42')==second
    open_fixture(process,main,output/'spelling-table.doc42');assert saved('spelling-reopened.doc42')==second and source.read_bytes()==original
    results['checks'].append('real Windows en-US dictionary detects selected misspelling and suggests spelling; original word readonly; Cancel/Skip preserve complete model; corrections after emoji and inside table preserve all formatting/picture bytes, full Undo/Redo/save/reopen/source; no grammar or unavailable-language coverage claimed')


def audit_solver(process,main,binary,output,results):
    source=output/'solver-source.csv'
    with source.open('w',encoding='utf-8',newline='')as stream:
        csv.writer(stream).writerows([['0','0','=3*A1+5*B1','UNCHANGED'],['=A1'],['=2*B1'],['=3*A1+2*B1']])
    original=source.read_bytes();open_fixture(process,main,source)
    def saved(name,kind='XLS42 workbook'):
        path=output/name;save_as(main);choose_file(process,path,format_name=kind)
        output_ready(process,main,path,b'{'if kind=='XLS42 workbook'else b'PK')
        return json.loads(path.read_text(encoding='utf-8'))if kind=='XLS42 workbook'else path
    def cells(project):return {(v['row'],v['col']):v for v in project['sheets'][0]['cells']}
    def number(project,cell):
        content=cells(project)[cell]['content'];assert content['type']=='Number';return float(content['value']['raw'])
    values=['C1','Maximum','0','A1:B1','A2 <= 4\r\nA3 <= 12\r\nA4 <= 18','Yes','Linear (simplex)']
    before=saved('solver-before.xls42');caption=text(main)
    fill_prompt(process,main,82,'Solver',values);found=modal(process,title='Solver found a solution',native_class='#32770')
    assert text(main)==caption and source.read_bytes()==original,'Solver trials mutated the live book'
    details=' '.join(text(h)for h in windows_for_dialog(found));assert 'A1 = 2'in details and'B1 = 6'in details,details
    click(found,7);wait_for(lambda:u.IsWindowEnabled(main),'Solver No closed',process)
    model_only=saved('solver-model-only.xls42');assert cells(model_only)==cells(before)
    model=model_only['sheets'][0]['solver'];assert model['objective']==[0,2]and model['variables']==[[0,0],[0,1]]and len(model['constraints'])==3
    # A saved model prefills all seven native fields, including a multiline constraints control.
    command(main,82);dialog=modal(process,title='Solver',native_class='Suite42InputDialog')
    assert text(u.GetDlgItem(dialog,100))=='C1'and'A3 <= 12'in text(u.GetDlgItem(dialog,104))
    assert u.GetWindowLongW(u.GetDlgItem(dialog,104),-16)&4,'Constraints field must accept multiple lines'
    capture_window(dialog,output/'XLS42-solver-dialog.bmp');click(dialog,1)
    found=modal(process,title='Solver found a solution',native_class='#32770');click(found,6);wait_for(lambda:u.IsWindowEnabled(main),'Solver Yes closed',process)
    changed=saved('solver-after.xls42');assert abs(number(changed,(0,0))-2)<1e-8 and abs(number(changed,(0,1))-6)<1e-8
    assert {k:v for k,v in cells(changed).items()if k not in((0,0),(0,1))}=={k:v for k,v in cells(before).items()if k not in((0,0),(0,1))}
    command(main,4);assert saved('solver-undo.xls42')['sheets']==model_only['sheets']
    command(main,5);assert saved('solver-redo.xls42')['sheets']==changed['sheets']
    for ext,kind in [('xlsx','Excel workbook'),('ods','OpenDocument spreadsheet')]:
        open_fixture(process,main,output/'solver-after.xls42')
        path=saved('solver-office.'+ext,kind)
        with zipfile.ZipFile(path)as archive:
            xml=archive.read('xl/workbook.xml'if ext=='xlsx'else'content.xml').decode('utf-8')
            assert all(name in xml for name in('solver_opt','solver_adj','solver_lhs1','solver_rel3','solver_num'))
            independent=output/('solver-independent.'+ext)
            with zipfile.ZipFile(independent,'w')as target:
                for item in archive.infolist():
                    if item.filename!='xls42/project.json':target.writestr(item,archive.read(item.filename))
        open_fixture(process,main,independent)
        command(main,82);dialog=modal(process,title='Solver',native_class='Suite42InputDialog');assert text(u.GetDlgItem(dialog,100))=='C1'and'A4 <= 18'in text(u.GetDlgItem(dialog,104));click(dialog,2)
        reopened=saved('solver-independent-reopened.'+ext,kind)
        import xml.etree.ElementTree as ET
        with zipfile.ZipFile(reopened)as archive:
            if ext=='xlsx':
                root=ET.fromstring(archive.read('xl/worksheets/sheet1.xml'));ns={'s':'http://schemas.openxmlformats.org/spreadsheetml/2006/main'}
                actual={cell.attrib['r']:cell.findtext('s:v',namespaces=ns)for cell in root.findall('.//s:c',ns)}
                assert float(actual['A1'])==2 and float(actual['B1'])==6
            else:
                ns={'t':'urn:oasis:names:tc:opendocument:xmlns:table:1.0','o':'urn:oasis:names:tc:opendocument:xmlns:office:1.0'}
                root=ET.fromstring(archive.read('content.xml'));row=root.find('.//t:table/t:table-row',ns)
                actual=[cell.attrib.get('{'+ns['o']+'}value')for cell in row.findall('t:table-cell',ns)]
                assert float(actual[0])==2 and float(actual[1])==6
    integer_source=output/'solver-integer.csv';integer_source.write_text('0,=A1,2.5\n',encoding='utf-8');open_fixture(process,main,integer_source)
    fill_prompt(process,main,82,'Solver',['B1','Maximum','0','A1','A1 <= C1\r\nA1 integer','Yes','Linear (simplex)']);found=modal(process,title='Solver found a solution',native_class='#32770');click(found,6);wait_for(lambda:u.IsWindowEnabled(main),'integer Solver accepted',process)
    integer=saved('solver-integer.xls42');assert number(integer,(0,0))==2
    nonlinear_source=output/'solver-nonlinear.csv';nonlinear_source.write_text('0,0,=(A1-3)^2+(B1-2)^2\n',encoding='utf-8');open_fixture(process,main,nonlinear_source)
    fill_prompt(process,main,82,'Solver',['C1','Minimum','0','A1:B1','','Yes','Nonlinear (Nelder–Mead)']);found=modal(process,title='Solver found a solution',native_class='#32770');click(found,6);wait_for(lambda:u.IsWindowEnabled(main),'nonlinear Solver accepted',process)
    nonlinear=saved('solver-nonlinear.xls42');assert abs(number(nonlinear,(0,0))-3)<1e-5 and abs(number(nonlinear,(0,1))-2)<1e-5
    command(main,32);wait_for(lambda:u.GetMenuState(window_menu(main),82,0)&3,'protected Solver disabled',process)
    command(main,33);wait_for(lambda:u.GetMenuState(window_menu(main),82,0)&3==0,'Solver enabled after unprotect',process)
    assert source.read_bytes()==original
    results['checks'].append('native Solver menu/form and multiline constraints; readonly LP trials; No retains model only; Yes writes exact two-cell optimum; full one-step Undo/Redo; real XLSX/ODS hidden names and independent imports prefill model; integer optimum and nonlinear minimum; protected-sheet disablement; source preserved')


def audit_sheet_tabs(process,main,binary,output,results):
    import xml.etree.ElementTree as ET
    seed=output/'tabs-seed.csv';seed.write_text('FIRST\n',encoding='utf-8');seed_bytes=seed.read_bytes();open_fixture(process,main,seed)
    fill_prompt(process,main,20,'Sheet name',['Second']);replace_editor_text(u.GetDlgItem(main,101),'SECOND')
    def saved(name,kind,extension):
        path=output/('tabs-'+name+'.'+extension);save_as(main);choose_file(process,path,format_name=kind);output_ready(process,main,path,b'{'if extension=='xls42'else b'PK');return path
    native=saved('source','XLS42 workbook','xls42');native_bytes=native.read_bytes()
    def parts(path):
        with zipfile.ZipFile(path)as archive:return {name:archive.read(name)for name in archive.namelist()}
    for extension,kind in [('xlsx','Excel workbook'),('ods','OpenDocument spreadsheet')]:
        open_fixture(process,main,native);source=saved('native-'+extension,kind,extension);independent=output/('tabs-independent.'+extension)
        with zipfile.ZipFile(source)as archive,zipfile.ZipFile(independent,'w')as out:
            for entry in archive.infolist():
                if entry.filename=='xls42/project.json':continue
                data=archive.read(entry)
                if entry.filename in('[Content_Types].xml','META-INF/manifest.xml'):
                    ns='http://schemas.openxmlformats.org/package/2006/content-types'if extension=='xlsx'else'urn:oasis:names:tc:opendocument:xmlns:manifest:1.0';ET.register_namespace(''if extension=='xlsx'else'manifest',ns);root=ET.fromstring(data)
                    for child in list(root):
                        if any(value.lstrip('/')=='xls42/project.json'for value in child.attrib.values()):root.remove(child)
                    data=ET.tostring(root,encoding='utf-8',xml_declaration=True)
                out.writestr(entry,data)
            out.writestr('custom/tab-opaque.bin',b'preserve tab source')
        original=independent.read_bytes();before=parts(independent);open_fixture(process,main,independent)
        wait_for(lambda:text(u.GetDlgItem(main,101))=='SECOND','standard active second sheet imported',process)
        fill_prompt(process,main,24,'Switch sheet',['Sheet1']);wait_for(lambda:text(u.GetDlgItem(main,101))=='FIRST','first sheet selected',process)
        changed=saved('selected-'+extension,kind,extension);after=parts(changed);assert set(after)==set(before)and'xls42/project.json'not in after
        for name,data in before.items():
            if name==('xl/workbook.xml'if extension=='xlsx'else'settings.xml'):continue
            if extension=='xlsx'and name.startswith('xl/worksheets/')and name.endswith('.xml'):
                strip=lambda value:re.sub(rb'<sheetViews\b[^>]*(?:/>|>.*?</sheetViews>)',b'',value,flags=re.S)
                assert strip(data)==strip(after[name]),'Tab selection rewrote worksheet data'
            else:assert data==after[name],(extension,name)
        if extension=='xlsx':
            ns={'s':'http://schemas.openxmlformats.org/spreadsheetml/2006/main'};root=ET.fromstring(after['xl/workbook.xml']);assert root.find('s:bookViews/s:workbookView',ns).attrib['activeTab']=='0'
            for i in(1,2):
                view=ET.fromstring(after[f'xl/worksheets/sheet{i}.xml']).find('s:sheetViews/s:sheetView',ns);assert view is not None and view.attrib.get('tabSelected','0')==('1'if i==1 else'0')
        command(main,4);wait_for(lambda:text(u.GetDlgItem(main,101))=='SECOND','tab Undo restores second sheet',process);undone=saved('undo-'+extension,kind,extension);assert undone.read_bytes()==original
        command(main,5);wait_for(lambda:text(u.GetDlgItem(main,101))=='FIRST','tab Redo restores first sheet',process);assert parts(saved('redo-'+extension,kind,extension))==after
        open_fixture(process,main,changed);wait_for(lambda:text(u.GetDlgItem(main,101))=='FIRST','saved standard active first sheet reopened',process);assert independent.read_bytes()==original
    assert native.read_bytes()==native_bytes and seed.read_bytes()==seed_bytes
    results['checks'].append('normal add/switch-sheet commands and actual editor text; native and independent XLSX/ODS active-sheet import, external tab-only saves and standard single-tab flags, unchanged worksheet data/styles/unknown parts, complete Undo/Redo with byte-exact original restoration and saved reopen')


def audit_ods_number_formats(process,main,binary,output,results):
    import xml.etree.ElementTree as ET
    seed=output/'numbers-source.csv';seed.write_text('0.123456789,1.23456789,42\n=1/3,12345.6789,7\n999.999,12.30001,0.000125\n',encoding='utf-8');original=seed.read_bytes();open_fixture(process,main,seed)
    def saved(name,kind='XLS42 workbook',extension='xls42'):
        path=output/('numbers-'+name+'.'+extension);save_as(main);choose_file(process,path,format_name=kind);output_ready(process,main,path,b'{'if extension=='xls42'else b'PK');return json.loads(path.read_text(encoding='utf-8'))if extension=='xls42'else path
    cases = [
        (0, 0, '0.00%', '12.35%', 0.123456789),
        (1, 0, '0.000', '0.333', 1 / 3),
        (0, 1, '0.00', '1.23', 1.23456789),
        (1, 1, '#,##0.00', '12,345.68', 12345.6789),
        (0, 2, '000000', '000042', 42),
        (1, 2, '00', '07', 7),
        (2, 0, '0.00E+00', '1.00E+03', 999.999),
        (2, 1, '0.0##', '12.3', 12.30001),
        (2, 2, '0.0#E-000', '1.25E-004', 0.000125),
    ]
    for i,(row,col,code,_,_)in enumerate(cases):
        fill_prompt(process,main,25,'Range (1-based)',[str(row+1),str(col+1),str(row+1),str(col+1)])
        if i==len(cases)-1:before=saved('before-last-format')
        fill_prompt(process,main,38,'Number format',[code])
    changed=saved('formatted');command(main,4);undone=saved('format-undo');assert undone['sheets']==before['sheets']and undone['styles']==before['styles']and undone['selection']==before['selection'];command(main,5);redone=saved('format-redo');assert redone['sheets']==changed['sheets']and redone['styles']==changed['styles']and redone['selection']==changed['selection']
    native=saved('native','OpenDocument spreadsheet','ods');ns={'o':'urn:oasis:names:tc:opendocument:xmlns:office:1.0','s':'urn:oasis:names:tc:opendocument:xmlns:style:1.0','t':'urn:oasis:names:tc:opendocument:xmlns:table:1.0','n':'urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0','p':'urn:oasis:names:tc:opendocument:xmlns:text:1.0'}
    def inspect(path):
        with zipfile.ZipFile(path)as archive:root=ET.fromstring(archive.read('content.xml'))
        table=root.find('.//t:table',ns);rows=table.findall('t:table-row',ns);cells={(r,c):v for r,row in enumerate(rows)for c,v in enumerate(row.findall('t:table-cell',ns))};styles={v.attrib['{'+ns['s']+'}name']:v for v in root.findall('.//s:style',ns)};formats={v.attrib['{'+ns['s']+'}name']:v for v in root.iter()if v.tag in('{'+ns['n']+'}number-style','{'+ns['n']+'}percentage-style')}
        return cells,styles,formats
    cells,styles,formats=inspect(native)
    for row,col,code,display,value in cases:
        cell=cells[(row,col)];assert cell.findtext('p:p',namespaces=ns)==display,(row,col,ET.tostring(cell));assert float(cell.attrib['{'+ns['o']+'}value'])==value
        style=styles[cell.attrib['{'+ns['t']+'}style-name']];fmt=formats[style.attrib['{'+ns['s']+'}data-style-name']];assert fmt.tag=='{'+ns['n']+'}'+('percentage-style'if code.endswith('%')else'number-style');assert cell.attrib['{'+ns['o']+'}value-type']==('percentage'if code.endswith('%')else'float')
        if 'E' in code:
            scientific = fmt.find('n:scientific-number', ns)
            assert scientific is not None
            assert scientific.get('{' + ns['n'] + '}forced-exponent-sign') == str('E+' in code).lower()
            assert int(scientific.get('{' + ns['n'] + '}min-exponent-digits')) == len(code.split('E')[1]) - 1
        elif '#' in code.split('.')[-1]:
            decimal = fmt.find('n:number', ns)
            assert decimal.get('{' + ns['n'] + '}min-decimal-places') == '1'
            assert decimal.get('{' + ns['n'] + '}decimal-places') == '3'
    replace_editor_text(u.GetDlgItem(main,101),'REOPEN-STALE');open_fixture(process,main,native);restored=saved('reopened');assert restored['sheets']==changed['sheets']and restored['styles']==changed['styles']
    independent=output/'numbers-independent.ods'
    with zipfile.ZipFile(native)as archive,zipfile.ZipFile(independent,'w')as out:
        for entry in archive.infolist():
            if entry.filename=='xls42/project.json':continue
            data=archive.read(entry)
            if entry.filename=='META-INF/manifest.xml':
                manifest='urn:oasis:names:tc:opendocument:xmlns:manifest:1.0';ET.register_namespace('manifest',manifest);root=ET.fromstring(data)
                for child in list(root):
                    if any(v.lstrip('/')=='xls42/project.json'for v in child.attrib.values()):root.remove(child)
                data=ET.tostring(root,encoding='utf-8',xml_declaration=True)
            out.writestr(entry,data)
        out.writestr('custom/number-opaque.bin',b'keep foreign number part')
    source_bytes=independent.read_bytes();open_fixture(process,main,independent);wait_for(lambda:text(u.GetDlgItem(main,101))=='0.123456789','independent ODS full precision input',process)
    replace_editor_text(u.GetDlgItem(main,101),'0.987654321');edited=saved('edited','OpenDocument spreadsheet','ods');cells,_,_=inspect(edited);assert cells[(0,0)].findtext('p:p',namespaces=ns)=='98.77%'and float(cells[(0,0)].attrib['{'+ns['o']+'}value'])==0.987654321;assert cells[(0,0)].attrib['{'+ns['o']+'}value-type']=='percentage';assert cells[(1,0)].findtext('p:p',namespaces=ns)=='0.333'
    with zipfile.ZipFile(edited)as archive:assert archive.read('custom/number-opaque.bin')==b'keep foreign number part'and'xls42/project.json'not in archive.namelist()
    command(main,4);undo=saved('external-undo','OpenDocument spreadsheet','ods');assert undo.read_bytes()==source_bytes
    command(main,5);redo=saved('external-redo','OpenDocument spreadsheet','ods');assert inspect(redo)[0][(0,0)].findtext('p:p',namespaces=ns)=='98.77%'
    replace_editor_text(u.GetDlgItem(main,101),'STALE');open_fixture(process,main,edited);wait_for(lambda:text(u.GetDlgItem(main,101))=='0.987654321','independent formatted ODS edited value reopens',process)
    assert independent.read_bytes()==source_bytes and seed.read_bytes()==original
    results['checks'].append('normal Number Format controls for fixed and optional decimals, grouped numbers, percentages, zero padding and scientific notation; complete style/value/selection Undo/Redo; standard ODS number-style links, formatted text caches and exact unrounded numeric attributes independently checked; native and snapshot-free foreign reopen, percentage and scalar-formula cache edits, unknown part preserved, byte-exact external Undo and unchanged sources')


def audit_advanced_sort(process,main,binary,output,results):
    import xml.etree.ElementTree as ET
    seed=output/'sort-source.csv';seed.write_text('Priority,Part,ID\nlow,R10,first\nHIGH,R2,second\nMedium,R1,third\nlow,R02,fourth\n',encoding='utf-8');original=seed.read_bytes();open_fixture(process,main,seed)
    def saved(name,kind='XLS42 workbook',extension='xls42'):
        path=output/('sort-'+name+'.'+extension);save_as(main);choose_file(process,path,format_name=kind);output_ready(process,main,path,b'{'if extension=='xls42'else b'PK');return json.loads(path.read_text(encoding='utf-8'))if extension=='xls42'else path
    def cells(project):return {(v['row'],v['col']):v['content']['value']['raw']for v in project['sheets'][0]['cells']}
    fill_prompt(process,main,25,'Range (1-based)',['1','1','8','3']);before=saved('before')
    fill_prompt(process,main,85,'Advanced Sort',['1 asc\n2 asc','Rows','yes','no','yes','high;medium;low']);changed=saved('multi')
    assert [cells(changed)[(row,2)]for row in range(1,5)]==['second','third','fourth','first'];assert [cells(changed)[(0,col)]for col in range(3)]==['Priority','Part','ID']
    command(main,4);undo=saved('undo');assert undo['sheets']==before['sheets']and undo['selection']==before['selection'];command(main,5);redo=saved('redo');assert redo['sheets']==changed['sheets']and redo['selection']==changed['selection']
    for extension,kind in [('xlsx','Excel workbook'),('ods','OpenDocument spreadsheet')]:
        path = saved('multi-' + extension, kind, extension)
        replace_editor_text(u.GetDlgItem(main, 101), 'REOPEN-STALE')
        wait_for(lambda: modified(main), "sort fixture edited before reload", process)
        open_fixture(process, main, path)
        assert cells(saved('reopened-' + extension)) == cells(changed)
    assert seed.read_bytes()==original
    horizontal=output/'sort-horizontal.csv';horizontal.write_text('Label,R10,R2,R1,R02\nValue,=B3*2,=C3*2,=D3*2,=E3*2\nN,10,20,30,40\n',encoding='utf-8');horizontal_bytes=horizontal.read_bytes();open_fixture(process,main,horizontal)
    fill_prompt(process,main,25,'Range (1-based)',['1','1','3','5']);before=saved('horizontal-before');fill_prompt(process,main,85,'Advanced Sort',['1 asc','Columns','yes','no','yes','']);changed=saved('horizontal')
    assert [cells(changed)[(0,col)]for col in range(5)]==['Label','R1','R2','R02','R10'];assert [cells(changed)[(1,col)]for col in range(1,5)]==['=B3*2','=C3*2','=D3*2','=E3*2'];assert [cells(changed)[(2,col)]for col in range(1,5)]==['30','20','40','10']
    path=saved('horizontal-xlsx','Excel workbook','xlsx');ns={'s':'http://schemas.openxmlformats.org/spreadsheetml/2006/main'}
    with zipfile.ZipFile(path)as archive:root=ET.fromstring(archive.read('xl/worksheets/sheet1.xml'))
    cached={v.attrib['r']:v.findtext('s:v',namespaces=ns)for v in root.findall('.//s:c',ns)};assert [cached[key]for key in('B2','C2','D2','E2')]==['60','40','80','20']
    command(main,4);undo=saved('horizontal-undo');assert undo['sheets']==before['sheets']and undo['selection']==before['selection'];command(main,5);redo=saved('horizontal-redo');assert redo['sheets']==changed['sheets']and redo['selection']==changed['selection'];assert horizontal.read_bytes()==horizontal_bytes
    model=saved('full-seed');sheet=model['sheets'][0];sheet['rows']=1048576;sheet['cols']=16384;sheet['cells']=[]
    for row,col,kind,raw in[(0,0,'Number','3'),(0,16383,'Text','THREE'),(99,0,'Number','2'),(99,16383,'Text','TWO'),(1048575,0,'Number','1'),(1048575,16383,'Text','ONE')]:sheet['cells'].append({'row':row,'col':col,'content':{'type':kind,'value':{'raw':raw,'crlf':False}},'style':0})
    model['selection']={'top':0,'left':0,'bottom':0,'right':0};source=output/'sort-full-source.xls42';source.write_text(json.dumps(model),encoding='utf-8');source_bytes=source.read_bytes();open_fixture(process,main,source)
    fill_prompt(process,main,25,'Range (1-based)',['1','1','1048576','16384']);before=saved('full-before');fill_prompt(process,main,28,'Sort selection',['1','no']);changed=saved('full')
    assert cells(changed)=={(0,0):'1',(0,16383):'ONE',(1,0):'2',(1,16383):'TWO',(2,0):'3',(2,16383):'THREE'}
    command(main,4);undo=saved('full-undo');assert undo['sheets']==before['sheets']and undo['selection']==before['selection'];command(main,5);redo=saved('full-redo');assert redo['sheets']==changed['sheets']and redo['selection']==changed['selection']
    replace_editor_text(u.GetDlgItem(main,101),'99');open_fixture(process,main,output/'sort-full-redo.xls42');assert cells(saved('full-reopened'))==cells(changed);assert source.read_bytes()==source_bytes
    results['checks'].append('normal Advanced Sort multiline keys and choices; custom priorities, natural part numbers, stable header and complete rows; horizontal column sort translates every formula and independently checked XLSX caches; full Excel-size sparse row sort moves XFD data; complete dimensions/data/selection Undo/Redo, XLSX/ODS and native reopen; sources unchanged')


def audit_validation_choices(process, main, output, results):
    import xml.etree.ElementTree as ET

    source = output / "validation-source.csv"
    source.write_text("Keep\n", encoding="utf-8")
    original = source.read_bytes()
    open_fixture(process, main, source)
    grid, edit = u.GetDlgItem(main, 102), u.GetDlgItem(main, 101)
    fill_prompt(process, main, 42, "List validation", ["=40+2;007;Yes;R&D", "yes", ""])

    def popup():
        return next((h for h in windows(process.pid) if classname(h) == "#32768"), None)

    def key(code):
        u.keybd_event(code, 0, 0, 0)
        u.keybd_event(code, 0, 2, 0)

    def pick(index, expected, choices=5):
        menu = wait_for(popup, "native list-validation popup", process)
        if index is None:
            key(27)
        else:
            rect = w.RECT()
            assert u.GetWindowRect(menu, c.byref(rect))
            assert rect.bottom - rect.top >= 10 * choices
            x = (rect.left + rect.right) // 2
            y = rect.top + (2 * index + 1) * (rect.bottom - rect.top) // (2 * choices)
            assert u.SetCursorPos(x, y)
            u.mouse_event(2, 0, 0, 0, 0)
            u.mouse_event(4, 0, 0, 0, 0)
        wait_for(lambda: not popup() and text(edit) == expected, "list-validation popup closed", process)

    u.keybd_event.argtypes = [c.c_ubyte, c.c_ubyte, w.DWORD, c.c_size_t]
    u.GetWindowRect.argtypes = [w.HWND, c.POINTER(w.RECT)]
    u.SetCursorPos.argtypes = [c.c_int, c.c_int]
    u.mouse_event.argtypes = [w.DWORD, w.DWORD, w.DWORD, w.DWORD, c.c_size_t]
    u.SetForegroundWindow(main)
    u.SendMessageW(grid, 0x104, 40, 1 << 29)  # Alt+Down in the focused grid.
    pick(None, "Keep")
    # The selected cell's arrow is in the rightmost 18 logical pixels of A1.
    assert u.PostMessageW(grid, 0x201, 1, (35 << 16) | 138)
    pick(0, "=40+2")

    def saved(name, extension="xls42", kind="XLS42 workbook"):
        path = output / f"validation-{name}.{extension}"
        save_as(main)
        choose_file(process, path, format_name=kind)
        output_ready(process, main, path, b"{" if extension == "xls42" else b"PK")
        return path

    def content(name):
        sheet = json.loads(saved(name).read_text(encoding="utf-8"))["sheets"][0]
        cell = next(c for c in sheet["cells"] if (c["row"], c["col"]) == (0, 0))
        return cell["content"], sheet["validations"]

    chosen, rule = content("chosen")
    assert chosen == {"type": "Text", "value": {"raw": "=40+2", "crlf": False}}
    command(main, 4)
    undone, undo_rule = content("undo")
    assert undone["value"]["raw"] == "Keep" and undo_rule == rule
    command(main, 5)
    assert content("redo") == (chosen, rule)
    xlsx = saved("exported", "xlsx", "Excel workbook")
    ns = {"s": "http://schemas.openxmlformats.org/spreadsheetml/2006/main"}
    with zipfile.ZipFile(xlsx) as package:
        root = ET.fromstring(package.read("xl/worksheets/sheet1.xml"))
        cell = root.find(".//s:c[@r='A1']", ns)
        assert cell.get("t") in {"s", "inlineStr"} and cell.find("s:f", ns) is None
        validation = root.find(".//s:dataValidation", ns)
        assert validation.get("type") == "list" and validation.get("sqref") == "A1"
    open_fixture(process, main, source)
    open_fixture(process, main, xlsx)
    u.SetForegroundWindow(main)
    u.SendMessageW(grid, 0x104, 40, 1 << 29)
    pick(1, "007")
    reopened, reopened_rule = content("reopened")
    assert reopened == {"type": "Text", "value": {"raw": "007", "crlf": False}} and reopened_rule == rule
    def independent(source, name):
        target = output / name
        with zipfile.ZipFile(source) as package, zipfile.ZipFile(target, "w", zipfile.ZIP_DEFLATED) as stripped:
            for name in package.namelist():
                if name == "xls42/project.json":
                    continue
                payload = package.read(name)
                if name == "[Content_Types].xml":
                    types = ET.fromstring(payload)
                    for node in list(types):
                        if node.get("PartName") == "/xls42/project.json":
                            types.remove(node)
                    payload = ET.tostring(types, encoding="utf-8")
                stripped.writestr(name, payload)
        return target

    foreign = independent(xlsx, "validation-external.xlsx")
    foreign_original = foreign.read_bytes()
    open_fixture(process, main, foreign)
    wait_for(lambda: text(edit) == "=40+2", "external XLSX source opened", process)
    u.SetForegroundWindow(main)
    u.SendMessageW(grid, 0x104, 40, 1 << 29)
    pick(1, "007")
    foreign_saved = saved("external-edited", "xlsx", "Excel workbook")
    with zipfile.ZipFile(foreign) as before, zipfile.ZipFile(foreign_saved) as after:
        before_sheet = ET.fromstring(before.read("xl/worksheets/sheet1.xml"))
        after_sheet = ET.fromstring(after.read("xl/worksheets/sheet1.xml"))
        assert ET.tostring(before_sheet.find("s:dataValidations", ns)) == ET.tostring(after_sheet.find("s:dataValidations", ns))
    assert foreign.read_bytes() == foreign_original
    assert source.read_bytes() == original
    results["checks"].append("XLS42 list validation uses an active-cell arrow and Alt+Down native popup, Cancel, typed literal and leading zeros, Undo/Redo, standard XLSX list metadata and normal reopen with or without an off42 project part")

    source = output / "validation-range-source.csv"
    source.write_text("Keep,Board A\n,=40+2\n", encoding="utf-8")
    original = source.read_bytes()
    open_fixture(process, main, source)
    fill_prompt(process, main, 42, "List validation", ["", "no", "B1:B2"])
    u.SetForegroundWindow(main)
    u.SendMessageW(grid, 0x104, 40, 1 << 29)
    pick(1, "42", choices=2)
    chosen, rule = content("range-chosen")
    assert chosen["type"] == "Number" and chosen["value"]["raw"] == "42"
    assert rule[0]["kind"] == {"ListRange": {"source": {"top": 0, "left": 1, "bottom": 1, "right": 1}}}
    xlsx = saved("range-exported", "xlsx", "Excel workbook")
    with zipfile.ZipFile(xlsx) as package:
        sheet = ET.fromstring(package.read("xl/worksheets/sheet1.xml"))
        assert sheet.find(".//s:dataValidation/s:formula1", ns).text == "$B$1:$B$2"
        cell = sheet.find(".//s:c[@r='A1']", ns)
        assert cell.get("t") in {None, "n"} and cell.find("s:v", ns).text == "42"
    foreign = independent(xlsx, "validation-range-external.xlsx")
    foreign_original = foreign.read_bytes()
    open_fixture(process, main, foreign)
    u.SetForegroundWindow(main)
    u.SendMessageW(grid, 0x104, 40, 1 << 29)
    pick(0, "Board A", choices=2)
    external_saved = saved("range-external-edited", "xlsx", "Excel workbook")
    with zipfile.ZipFile(foreign) as before, zipfile.ZipFile(external_saved) as after:
        before_sheet = ET.fromstring(before.read("xl/worksheets/sheet1.xml"))
        after_sheet = ET.fromstring(after.read("xl/worksheets/sheet1.xml"))
        assert ET.tostring(before_sheet.find("s:dataValidations", ns)) == ET.tostring(after_sheet.find("s:dataValidations", ns))
    assert foreign.read_bytes() == foreign_original and source.read_bytes() == original
    results["checks"].append("XLS42 creates a same-sheet range validation in the normal dialog, chooses a calculated numeric value, writes a standard absolute source formula and reopens its dropdown without an off42 project part")


def audit_grid_expansion(process,main,binary,output,results):
    seed=output/'growth-source.csv';seed.write_text('KEEP\n',encoding='utf-8');original=seed.read_bytes();open_fixture(process,main,seed)
    def saved(name):
        path=output/('growth-'+name+'.xls42');save_as(main);choose_file(process,path,format_name='XLS42 workbook');output_ready(process,main,path,b'{');return json.loads(path.read_text(encoding='utf-8'))
    before=saved('before');grid=u.GetDlgItem(main,102)
    bounded_send(grid,0x115,7,0);bounded_send(grid,0x114,7,0)  # Native bottom-scroll commands extend viewport space.
    scrolled=saved('scrolled');assert scrolled['sheets']==before['sheets']and scrolled['selection']==before['selection'],'Scrolling changed workbook data'
    fill_prompt(process,main,25,'Range (1-based)',['501','31','501','31']);edit=u.GetDlgItem(main,101);wait_for(lambda:text(edit)=='','virtual empty cell selected',process)
    selected=saved('selected');assert selected['sheets']==before['sheets']and selected['selection']==before['selection'],'Blank viewport selection allocated document cells'
    replace_editor_text(edit,'=10+20');changed=saved('edited');sheet=changed['sheets'][0];assert (sheet['rows'],sheet['cols'])==(501,31)
    cells=lambda project:{(v['row'],v['col']):v for v in project['sheets'][0]['cells']}
    assert cells(changed)[(500,30)]['content']['value']['raw']=='=10+20'and {k:v for k,v in cells(changed).items()if k!=(500,30)}==cells(before)
    bounded_send(grid,0x000F);capture_window(grid,output/'XLS42-expanded-grid.bmp')
    command(main,4);undone=saved('undo');assert undone['sheets']==before['sheets']and undone['selection']==before['selection'],'Growth was not undone with the cell edit'
    command(main,5);redone=saved('redo');assert redone['sheets']==changed['sheets']and redone['selection']==changed['selection']
    fill_prompt(process,main,25,'Range (1-based)',['800','41','800','41']);command(main,31);formatted=saved('formatted');assert (formatted['sheets'][0]['rows'],formatted['sheets'][0]['cols'])==(800,41)
    style=cells(formatted)[(799,40)]['style'];assert formatted['styles'][style]['bold']and cells(formatted)[(799,40)]['content']['value']['raw']==''
    command(main,4);format_undo=saved('format-undo');assert format_undo['sheets']==changed['sheets']and format_undo['selection']==changed['selection'];command(main,5);format_redo=saved('format-redo');assert format_redo['sheets']==formatted['sheets']and format_redo['selection']==formatted['selection']
    fill_prompt(process,main,25,'Range (1-based)',['900','51','900','51'])
    # Copy real text from the standard editor, then invoke the spreadsheet's normal Paste command.
    replace_editor_text(edit,'10\t20\r\n30\t=1+2');u.SendMessageW(edit,0xB1,0,-1);u.SendMessageW(edit,0x301,0,0);assert clipboard_text()=='10\t20\r\n30\t=1+2'
    command(main,4)  # Undo the temporary source cell so Paste is the only operation under test.
    baseline=saved('paste-baseline');command(main,40);pasted=saved('pasted');assert (pasted['sheets'][0]['rows'],pasted['sheets'][0]['cols'])==(901,52)
    assert {(r,c):v['content']['value']['raw']for(r,c),v in cells(pasted).items()if r>=899}=={(899,50):'10',(899,51):'20',(900,50):'30',(900,51):'=1+2'}
    command(main,4);paste_undo=saved('paste-undo');assert paste_undo['sheets']==baseline['sheets']and paste_undo['selection']==baseline['selection'];command(main,5);paste_redo=saved('paste-redo');assert paste_redo['sheets']==pasted['sheets']and paste_redo['selection']==pasted['selection']
    replace_editor_text(edit,'REOPEN-STALE');open_fixture(process,main,output/'growth-paste-redo.xls42');wait_for(lambda:text(edit)=='10','expanded project reopens at saved selection',process)
    fill_prompt(process,main,25,'Range (1-based)',['1200','81','1200','81']);fill_prompt(process,main,65509,'Symbol or Code',['QR','PCB-GROW-42','20','no'])
    artwork=saved('artwork');assert (artwork['sheets'][0]['rows'],artwork['sheets'][0]['cols'])==(1200,81)
    import base64
    picture=artwork['sheets'][0]['images'][0];assert (picture['row'],picture['column'])==(1199,80)and picture['data'];assert artwork['sheets'][0]['cells']==pasted['sheets'][0]['cells']
    prefix,encoded=picture['description'].split(':',1);assert prefix=='Suite42.TechnicalElement.v1'
    assert json.loads(base64.b64decode(encoded,validate=True))=={'codeType':'qr','value':'PCB-GROW-42','widthMM':20.0,'caption':False}
    png=base64.b64decode(picture['data'],validate=True);assert png.startswith(b'\x89PNG\r\n\x1a\n');offset=8;descriptions=[]
    while offset+12<=len(png):
        size=int.from_bytes(png[offset:offset+4],'big');tag=png[offset+4:offset+8];chunk=png[offset+8:offset+8+size]
        if tag==b'tEXt'and chunk.startswith(b'Description\0'):descriptions.append(chunk.split(b'\0',1)[1].decode('utf-8'))
        offset+=size+12
    assert descriptions==[picture['description']],'Saved picture recipe and PNG recipe differ'
    command(main,4);art_undo=saved('artwork-undo');assert art_undo['sheets']==pasted['sheets']and art_undo['selection']==pasted['selection'];command(main,5);art_redo=saved('artwork-redo');assert art_redo['sheets']==artwork['sheets']and art_redo['selection']==artwork['selection']
    fill_prompt(process,main,77,'Picture Position and Size',['1400','101','5','7','60','60']);moved=saved('artwork-moved');assert (moved['sheets'][0]['rows'],moved['sheets'][0]['cols'])==(1400,101)
    next_picture=moved['sheets'][0]['images'][0];assert (next_picture['row'],next_picture['column'],next_picture['offset_x'],next_picture['offset_y'],next_picture['width_points'],next_picture['height_points'])==(1399,100,5,7,60,60)
    assert {k:v for k,v in picture.items()if k not in('row','column','offset_x','offset_y','width_points','height_points')}=={k:v for k,v in next_picture.items()if k not in('row','column','offset_x','offset_y','width_points','height_points')}
    command(main,4);move_undo=saved('artwork-move-undo');assert move_undo['sheets']==artwork['sheets']and move_undo['selection']==artwork['selection'];command(main,5);move_redo=saved('artwork-move-redo');assert move_redo['sheets']==moved['sheets']and move_redo['selection']==moved['selection']
    fill_prompt(process,main,25,'Range (1-based)',['1600','121','1602','121']);fill_prompt(process,main,75,'Fill Serial Numbers',['PCB-GROW-','7','2','4'])
    serial=saved('serial');assert (serial['sheets'][0]['rows'],serial['sheets'][0]['cols'])==(1602,121)
    assert [cells(serial)[(row,120)]['content']['value']['raw']for row in(1599,1600,1601)]==['PCB-GROW-0007','PCB-GROW-0009','PCB-GROW-0011']
    assert all(cells(serial)[(row,120)]['content']['type']=='Text'for row in(1599,1600,1601))
    command(main,4);serial_undo=saved('serial-undo');assert serial_undo['sheets']==moved['sheets']and serial_undo['selection']==moved['selection'];command(main,5);serial_redo=saved('serial-redo');assert serial_redo['sheets']==serial['sheets']and serial_redo['selection']==serial['selection']
    assert seed.read_bytes()==original
    results['checks'].append('native scroll extends blank grid without document mutation; normal far-range selection remains virtual; actual text edit, empty-cell Bold and clipboard Paste allocate only written bounds with complete one-step dimensions/data/style/selection Undo/Redo and saved reopen; technical QR insertion and geometry move extend allocation atomically with exact recipe/payload retention and complete history; source unchanged')


def audit_sparse_capacity(process,main,binary,output,results):
    import xml.etree.ElementTree as ET
    seed=output/'sparse-seed.csv';seed.write_text('2,KEEP\n',encoding='utf-8');open_fixture(process,main,seed)
    def saved(name,kind='XLS42 workbook'):
        path=output/('sparse-'+name+('.xls42'if kind=='XLS42 workbook'else '.xlsx'));save_as(main);choose_file(process,path,format_name=kind);output_ready(process,main,path,b'{'if kind=='XLS42 workbook'else b'PK')
        return json.loads(path.read_text(encoding='utf-8'))if kind=='XLS42 workbook'else path
    model=saved('seed');sheet=model['sheets'][0];sheet['rows']=1048576;sheet['cols']=16384
    sheet['cells'][0]['content']={'type':'Formula','value':{'raw':'=XFD1048576*3','crlf':False}}
    sheet['cells'].append({'row':1048575,'col':16383,'content':{'type':'Number','value':{'raw':'7','crlf':False}},'style':0})
    for row,kind,raw,col in [(1,'Formula','=SUM(XFD:XFD)',0),(2,'Formula','=COUNTBLANK(XFD:XFD)',0),(3,'Error','#N/A',0),(1,'Text','#N/A',1),(4,'Formula','=SUMIF(XFD:XFD,">0")',0),(5,'Formula','=COUNTIF(XFD:XFD,">0")',0),(6,'Formula','=SUMIFS(XFD:XFD,XFD:XFD,">0")',0),(7,'Formula','=AVERAGEIF(XFD:XFD,">0")',0),(8,'Formula','=MINIFS(XFD:XFD,XFD:XFD,">0")',0),(9,'Formula','=COUNTIFS(XFD:XFD,"")',0)]:sheet['cells'].append({'row':row,'col':col,'content':{'type':kind,'value':{'raw':raw,'crlf':False}},'style':0})
    source=output/'sparse-full-size.xls42';source.write_text(json.dumps(model),encoding='utf-8');original=source.read_bytes();open_fixture(process,main,source)
    grid=u.GetDlgItem(main,102);assert classname(grid)=='Off42VariableGrid'
    fill_prompt(process,main,25,'Range (1-based)',['1048576','16384','1048576','16384'])
    edit=u.GetDlgItem(main,101);wait_for(lambda:text(edit)=='7','last Excel cell selected',process)
    class ScrollInfo(c.Structure):_fields_=[('cbSize',w.UINT),('fMask',w.UINT),('nMin',c.c_int),('nMax',c.c_int),('nPage',w.UINT),('nPos',c.c_int),('nTrackPos',c.c_int)]
    u.GetScrollInfo.argtypes=[w.HWND,c.c_int,c.POINTER(ScrollInfo)];u.GetScrollInfo.restype=w.BOOL
    def scroll_position(bar):
        info=ScrollInfo();info.cbSize=c.sizeof(info);info.fMask=0x17;assert u.GetScrollInfo(grid,bar,c.byref(info));return info.nPos
    wait_for(lambda:scroll_position(1)>20_000_000 and scroll_position(0)>1_300_000,'far range selection scrolls both native axes',process)
    # Flush the invalidated paint before sampling; fast automation can otherwise capture the old A1 frame.
    bounded_send(grid,0x000F)
    rect=w.RECT();u.GetClientRect.argtypes=[w.HWND,c.POINTER(w.RECT)];assert u.GetClientRect(grid,c.byref(rect))
    gdi=c.WinDLL('gdi32',use_last_error=True);gdi.GetPixel.argtypes=[w.HDC,c.c_int,c.c_int];gdi.GetPixel.restype=w.DWORD
    u.GetDC.argtypes=[w.HWND];u.GetDC.restype=w.HDC;u.ReleaseDC.argtypes=[w.HWND,w.HDC]
    dc=u.GetDC(grid)
    try:assert gdi.GetPixel(dc,rect.right-5,rect.bottom-5)==(210|(228<<8)|(252<<16)),'Far selected cell did not render at the scrolled viewport edge'
    finally:u.ReleaseDC(grid,dc)
    capture_window(grid,output/'XLS42-last-cell.bmp');before=saved('before')
    replace_editor_text(edit,'11');changed=saved('after')
    def cells(project):return {(v['row'],v['col']):v for v in project['sheets'][0]['cells']}
    assert cells(changed)[(1048575,16383)]['content']['value']['raw']=='11'
    assert {k:v for k,v in cells(before).items()if k!=(1048575,16383)}=={k:v for k,v in cells(changed).items()if k!=(1048575,16383)}
    path=saved('after','Excel workbook')
    def verify_xlsx(path):
        ns={'s':'http://schemas.openxmlformats.org/spreadsheetml/2006/main'}
        with zipfile.ZipFile(path)as archive:root=ET.fromstring(archive.read('xl/worksheets/sheet1.xml'))
        values={cell.attrib['r']:cell.findtext('s:v',namespaces=ns)for cell in root.findall('.//s:c',ns)}
        assert values['XFD1048576']=='11'and values['A1']=='33'and values['A2']=='11'and values['A3']=='1048575',values
        assert {key:values[key]for key in('A5','A6','A7','A8','A9','A10')}==dict(zip(('A5','A6','A7','A8','A9','A10'),('11','1','11','11','11','1048575'))),values
        cells={cell.attrib['r']:cell for cell in root.findall('.//s:c',ns)};assert cells['A4'].attrib.get('t')=='e'and values['A4']=='#N/A';assert cells['B2'].attrib.get('t')in('s','inlineStr'),'Error-looking text lost its distinct string type'

    verify_xlsx(path)
    command(main,4);undone=saved('undo');assert undone['sheets']==before['sheets']and undone['selection']==before['selection']
    command(main,5);redone=saved('redo');assert redone['sheets']==changed['sheets']and redone['selection']==changed['selection']
    open_fixture(process,main,output/'sparse-redo.xls42');verify_xlsx(saved('reopened','Excel workbook'))
    assert source.read_bytes()==original
    results['checks'].append('full 1048576 by 16384 sparse workbook opens through the normal dialog; selecting XFD1048576 scrolls both axes, native editing changes only that cell, saved XLSX has independently checked far value, dependent A1/SUM/COUNTBLANK caches and distinct literal-error/text cell types, complete one-step Undo/Redo and reopen preserve every sheet cell and original source')


def audit_engineering_formulas(process, main, binary, output, results, include_extended=False):
    source = output / "engineering-formulas.csv"
    records = [
        ["16", "", "", "", "", "", "", ""],
        ["13", "=BITAND(A2,25)", "", "", "", "", "", ""],
        ["1", '=CONVERT(A3,"Mibyte","bit")', "", "", "", "", "", ""],
        ["FF", "=HEX2DEC(A4)", "", "", "", "", "", ""],
        ["-1", "=DEC2BIN(A5)", "", "", "", "", "", ""],
    ]
    if include_extended:
        records.extend([
            ["a--b", '=TEXTJOIN("-",FALSE,"a","","b")', "", "", "", "", "", ""],
            ["1.234,5", '=NUMBERVALUE(A7,",",".")', "", "", "", "", "", ""],
            ["BOARD-42", '=TEXTAFTER(A8,"-")', "", "", "", "", "", ""],
            ["ПЛАТА", '=UNICODE(A9)', "", "", "", "", "", ""],
            ["", '=CONCAT(A6:A9)', "", "", "", "", "", ""],
            ["", '=TEXTJOIN("|",FALSE,A10:A11)', "", "", "", "", "", ""],
            ["10", '=COMBIN(A12,3)', "", "", "", "", "", ""],
            ["5.5", '=CEILING.MATH(-A13,2,1)', "", "", "", "", "", ""],
            ["100", '=SUMSQ(A12:A14)', "", "", "", "", "", ""],
            ["24", '=GCD(A12,A15)', "", "", "", "", "", ""],
            ["0", '=ATAN2(1,0)', "", "", "", "", "", ""],
            ["7", '=FACTDOUBLE(A17)', "", "", "", "", "", ""],
            ["4", '=MULTINOMIAL(2,3,A18)', "", "", "", "", "", ""],
            ["12", '=TRUNC(-A19/10,0)', "", "", "", "", "", ""],
            ["0", '=COT(A20)', "", "", "", "", "", ""],
            ["0", '=PERMUT(10,3)', "", "", "", "", "", ""],
        ])
    localized_start=len(records)+1
    records.extend([
        ["",'=СУММ({1,2;3,4};5)',"","","","","",""],
        ["",'=ЕСЛИОШИБКА(#ДЕЛ/0!;9)',"","","","","",""],
        ["",'=СЧЁТЕСЛИ(A1:A5;">0")',"","","","","",""],
        ["",'=СЦЕП("a;";"СУММ(1;2)")',"","","","","",""],
    ])
    with source.open("w", encoding="utf-8", newline="") as file:
        csv.writer(file).writerows(records)
    original = source.read_bytes()
    open_fixture(process,main,source)
    wait_for(lambda: source.name in text(main) and u.IsWindowEnabled(main), "engineering source opened", process)
    fill_prompt(process, main, 25, "Range (1-based)", ["1", "2", "1", "2"])
    wait_for(lambda: text(u.GetDlgItem(main, 104)) == "B1", "B1 selected in the name box", process)
    edit = u.GetDlgItem(main, 101)
    replace_editor_text(edit, "=DEC2HEX($A$1,4)")
    def save(name):
        target = output / name
        save_as(main)
        choose_file(process, target, format_name="Excel workbook")
        output_ready(process, main, target, b"PK")
        import xml.etree.ElementTree as ET
        with zipfile.ZipFile(target) as archive:
            sheet = ET.fromstring(archive.read("xl/worksheets/sheet1.xml"))
        ns = {"s": "http://schemas.openxmlformats.org/spreadsheetml/2006/main"}
        cells = {cell.attrib["r"]: (cell.findtext("s:f", namespaces=ns), cell.findtext("s:v", namespaces=ns), cell.attrib.get("t")) for cell in sheet.findall(".//s:c", ns)}
        return target, cells
    saved, cells = save("engineering-results.xlsx")
    expected = {"B1":"0010", "B2":"9", "B3":"8388608", "B4":"255", "B5":"1111111111"}
    if include_extended:
        expected.update({"B6":"a--b", "B7":"1234.5", "B8":"42", "B9":"1055", "B10":"a--b1.234,5BOARD-42ПЛАТА", "B11":"|"})
        expected.update({"B12":"120", "B13":"-6", "B14":"10130.25", "B15":"2", "B16":"0", "B17":"105", "B18":"1260", "B19":"-1", "B20":"#DIV/0!", "B21":"720"})
    expected.update({'B'+str(localized_start+i):value for i,value in enumerate(['15','9','3','a;СУММ(1;2)'])})
    assert cells['B'+str(localized_start)][0]=='SUM({1,2;3,4},5)'
    assert cells['B'+str(localized_start+1)][0]=='IFERROR(#DIV/0!,9)'
    for address, value in expected.items():
        assert cells[address][1] == value, (address, cells[address])
    assert cells["B1"][0] == "DEC2HEX($A$1,4)"
    assert cells["B1"][2] == "str" and cells["B5"][2] == "str", "Formula strings must preserve leading zeroes and text type"
    if include_extended:
        assert all(cells[address][2] == "str" for address in ["B6", "B8", "B10", "B11"])
        assert cells["B20"][2] == "e"
        assert all(cells["B" + str(row)][2] in (None,"n") for row in [12,13,14,15,16,17,18,19,21])
    command(main, 4)
    wait_for(lambda: text(edit) == "", "Undo typed engineering formula", process)
    command(main, 5)
    wait_for(lambda: text(edit) == "=DEC2HEX($A$1,4)", "Redo engineering formula", process)
    replace_editor_text(edit, "=DEC2HEX($A$1,2)")
    command(main, 1)
    choose_file(process, saved)
    confirmation = wait_for(lambda: next((h for h in windows(process.pid)
        if classname(h) == "#32770" and u.IsWindowEnabled(h)
        and all(u.GetDlgItem(h, identifier) for identifier in (2, 6, 7))), None), "discard unsaved formula edit", process)
    click(confirmation, 7)
    wait_for(lambda: saved.name in text(main) and not modified(main) and u.IsWindowEnabled(main), "engineering XLSX reopened from saved bytes", process)
    fill_prompt(process, main, 25, "Range (1-based)", ["1", "2", "1", "2"])
    wait_for(lambda: text(u.GetDlgItem(main, 101)) == "=DEC2HEX($A$1,4)", "saved B1 formula after range selection", process)
    _, restored = save("engineering-reopened.xlsx")
    for address, value in expected.items():
        assert restored[address][1] == value
    replace_editor_text(u.GetDlgItem(main,101),'=СУММ(1;2)');_,localized=save('engineering-localized-typed.xlsx')
    assert localized['B1'][0]=='SUM(1,2)'and localized['B1'][1]=='3'
    command(main,4);wait_for(lambda:text(u.GetDlgItem(main,101))=='=DEC2HEX($A$1,4)','Undo localized formula preserves raw input',process)
    command(main,5);wait_for(lambda:text(u.GetDlgItem(main,101))=='=СУММ(1;2)','Redo localized formula preserves raw input',process)
    results['checks'].append('actual Russian formula entry retains editor text through Undo/Redo; native XLSX uses canonical English functions, comma arguments, intact inline-array rows/quoted semicolons and localized constant-error results')
    assert source.read_bytes() == original
    results["checks"].append("engineering formula typed through native editor, independent XLSX cached results, Undo/Redo and discard/reopen preserve formulas and source")

    if include_extended:
        results["checks"].append("native XLSX math/text functions, numeric/error/text cache types, explicit numeric separators, Unicode and blank range slots survive discard/reopen")


def audit_ppt_show(process, main, output, results):
    import xml.etree.ElementTree as ET

    def text_value(raw):
        return {"raw": raw, "crlf": False}

    colors = ([200, 20, 20], [20, 160, 20], [20, 20, 200])
    slides = []
    for index, color in enumerate(colors):
        slides.append({
            "id": index + 1, "title_text": text_value(f"Slide {index + 1}"),
            "body_text": text_value(""), "next_object_id": 2,
            "objects": [{"id": 1, "kind": "Rectangle", "x": 200, "y": 100, "width": 320,
                         "height": 205, "fill": color, "stroke": color, "text": ""}],
        })
    source = output / "ppt-show-source.json"
    source.write_text(json.dumps({"version": 2, "next_id": 4, "slides": slides}), encoding="utf-8")
    original = source.read_bytes()
    open_fixture(process, main, source)

    def saved(name, extension, kind):
        path = output / f"ppt-show-{name}.{extension}"
        save_as(main)
        choose_file(process, path, format_name=kind)
        output_ready(process, main, path, b"{" if extension == "json" else b"PK")
        return path

    listing = u.GetDlgItem(main, 100)
    u.SendMessageW(listing, 0x186, 1, 0)
    command(main, 100 | (1 << 16))
    wait_for(lambda: u.SendMessageW(listing, 0x188, 0, 0) == 1, "second slide selected", process)
    before = saved("before", "json", "off42 slides JSON")
    command(main, 73)
    hidden = saved("hidden", "json", "off42 slides JSON")
    assert json.loads(hidden.read_text(encoding="utf-8"))["slides"][1]["hidden"]
    command(main, 4)
    undo = saved("undo", "json", "off42 slides JSON")
    assert undo.read_bytes() == before.read_bytes()
    command(main, 5)
    redo = saved("redo", "json", "off42 slides JSON")
    assert redo.read_bytes() == hidden.read_bytes()
    pptx = saved("hidden", "pptx", "PowerPoint presentation")
    odp = saved("hidden", "odp", "OpenDocument presentation")
    with zipfile.ZipFile(pptx) as package:
        assert ET.fromstring(package.read("ppt/slides/slide2.xml")).get("show") == "0"
        assert ET.fromstring(package.read("ppt/slides/slide1.xml")).get("show") is None
    with zipfile.ZipFile(odp) as package:
        content = ET.fromstring(package.read("content.xml"))
        ns = {"s": "urn:oasis:names:tc:opendocument:xmlns:style:1.0",
              "d": "urn:oasis:names:tc:opendocument:xmlns:drawing:1.0",
              "p": "urn:oasis:names:tc:opendocument:xmlns:presentation:1.0"}
        pages = content.findall(".//d:page", ns)
        styles = {style.get("{" + ns["s"] + "}name"): style for style in content.findall(".//s:style", ns)}
        second = styles[pages[1].get("{" + ns["d"] + "}style-name")]
        assert second.find("s:drawing-page-properties", ns).get("{" + ns["p"] + "}visibility") == "hidden"
    open_fixture(process, main, pptx)
    fill_prompt(process, main, 72, "Slide Show Settings", ["No", "No"])
    gdi = c.WinDLL("gdi32", use_last_error=True)
    gdi.GetPixel.argtypes, gdi.GetPixel.restype = [w.HDC, c.c_int, c.c_int], w.DWORD
    u.GetDC.argtypes, u.GetDC.restype = [w.HWND], w.HDC
    u.ReleaseDC.argtypes = [w.HWND, w.HDC]
    u.GetWindowRect.argtypes = [w.HWND, c.POINTER(w.RECT)]
    u.GetClientRect.argtypes = [w.HWND, c.POINTER(w.RECT)]
    u.RedrawWindow.argtypes = [w.HWND, c.c_void_p, c.c_void_p, w.UINT]

    def placement():
        rect = w.RECT()
        assert u.GetWindowRect(main, c.byref(rect))
        return rect.left, rect.top, rect.right, rect.bottom

    def playing():
        return not window_menu(main) and not u.IsWindowVisible(listing)

    def current_canvas():
        return next((h for h in windows(process.pid, main)
                     if classname(h) == "Suite42Canvas" and u.IsWindowVisible(h)), None)

    def expect(color, description, uniform=False):
        value = color[0] | color[1] << 8 | color[2] << 16
        def actual():
            canvas = current_canvas()
            if not canvas:
                return False
            rect = w.RECT()
            u.GetClientRect(canvas, c.byref(rect))
            u.RedrawWindow(canvas, None, None, 0x101)
            dc = u.GetDC(canvas)
            try:
                points = [(rect.right // 2, rect.bottom // 2)]
                if uniform:
                    points.extend([(5, 5), (rect.right - 6, rect.bottom - 6)])
                return all(gdi.GetPixel(dc, x, y) == value for x, y in points)
            finally:
                u.ReleaseDC(canvas, dc)
        wait_for(actual, description, process)

    def key(value):
        assert u.PostMessageW(current_canvas(), 0x100, value, 0)

    prior = placement()
    command(main, 71)
    wait_for(playing, "PPT42 playing in its window", process)
    assert placement() == prior and not u.GetWindowLongW(main, -16) & 0x80000000
    expect(colors[0], "first slide rendered")
    canvas = current_canvas()
    canvas_rect = w.RECT()
    assert u.GetClientRect(canvas, c.byref(canvas_rect))
    cx, cy = canvas_rect.right // 2, canvas_rect.bottom // 2
    center = w.POINT(cx, cy)
    u.ClientToScreen.argtypes = [w.HWND, c.POINTER(w.POINT)]
    u.SetCursorPos.argtypes = [c.c_int, c.c_int]
    assert u.ClientToScreen(canvas, c.byref(center))
    assert u.SetCursorPos(center.x, center.y)
    key(ord("L"))
    assert u.PostMessageW(canvas, 0x200, 0, cx | (cy << 16))
    expect([230, 32, 36], "laser pointer tracks hover without a button")
    assert u.PostMessageW(canvas, 0x2A3, 0, 0)
    expect(colors[0], "laser pointer clears when leaving the canvas")
    key(27)
    key(ord("P"))
    assert u.PostMessageW(canvas, 0x201, 1, (cx - 35) | (cy << 16))
    assert u.PostMessageW(canvas, 0x200, 1, cx | (cy << 16))
    assert u.PostMessageW(canvas, 0x202, 0, (cx + 35) | (cy << 16))

    def ink_visible():
        u.RedrawWindow(canvas, None, None, 0x101)
        dc = u.GetDC(canvas)
        try:
            red = 230 | 32 << 8 | 36 << 16
            return any(gdi.GetPixel(dc, cx, y) == red for y in range(cy - 2, cy + 3))
        finally:
            u.ReleaseDC(canvas, dc)

    wait_for(ink_visible, "pen draws without advancing", process)
    key(39)
    expect(colors[2], "ink stays on its own slide")
    key(37)
    wait_for(ink_visible, "ink returns when revisiting the slide", process)
    key(ord("E"))
    wait_for(lambda: not ink_visible(), "erase clears the current slide ink", process)
    key(27)
    assert playing()

    def overview_point(x, y):
        scale = min(canvas_rect.right / 720, canvas_rect.bottom / 405)
        return (round((canvas_rect.right - 720 * scale) / 2 + x * scale),
                round((canvas_rect.bottom - 405 * scale) / 2 + y * scale))

    def overview_pixel(x, y, color):
        px, py = overview_point(x, y)
        u.RedrawWindow(canvas, None, None, 0x101)
        dc = u.GetDC(canvas)
        try:
            return gdi.GetPixel(dc, px, py) == (color[0] | color[1] << 8 | color[2] << 16)
        finally:
            u.ReleaseDC(canvas, dc)

    def overview_ready():
        return (overview_pixel(99, 91, colors[0]) and overview_pixel(273, 91, colors[2])
                and overview_pixel(447, 91, [28, 30, 36]))

    key(ord("G"))
    wait_for(overview_ready, "overview shows visible slide thumbnails in order", process)
    capture_window(main, output / "PPT42-slide-overview.bmp")
    key(27)
    expect(colors[0], "Escape closes the overview without leaving the slide show")
    key(ord("G"))
    wait_for(overview_ready, "overview reopens", process)
    key(39)
    key(13)
    expect(colors[2], "overview keyboard chooses a slide")
    key(36)
    expect(colors[0], "return to the first slide")
    key(ord("G"))
    wait_for(overview_ready, "overview opens before pointer selection", process)
    x, y = overview_point(273, 91)
    assert u.PostMessageW(canvas, 0x201, 1, x | (y << 16))
    assert u.PostMessageW(canvas, 0x202, 0, x | (y << 16))
    expect(colors[2], "overview pointer chooses a slide")
    key(36)
    expect(colors[0], "return before black and white blanking checks")
    key(66)
    expect([0, 0, 0], "black screen covers slide and surrounding area", uniform=True)
    key(39)
    expect(colors[0], "first navigation reveals without moving")
    key(ord("2"))
    key(13)
    expect(colors[2], "numeric jump skips the hidden slide")
    key(87)
    expect([255, 255, 255], "white screen covers slide and surrounding area", uniform=True)
    key(36)
    expect(colors[0], "Home returns to the first visible slide")
    key(35)
    expect(colors[2], "End goes to the final visible slide")
    assert u.PostMessageW(main, 0x10, 0, 0)
    wait_for(lambda: bool(window_menu(main)) and u.IsWindowVisible(listing), "window close exits show", process)
    assert placement() == prior and u.SendMessageW(listing, 0x188, 0, 0) == 2
    command(main, 71)
    wait_for(playing, "windowed show started from final slide", process)
    canvas = current_canvas()
    rect = w.RECT()
    u.GetClientRect(canvas, c.byref(rect))
    center = rect.right // 2 | (rect.bottom // 2) << 16
    assert u.PostMessageW(canvas, 0x201, 1, center)
    assert u.PostMessageW(canvas, 0x202, 0, center)
    wait_for(lambda: bool(window_menu(main)) and u.IsWindowVisible(listing), "clicking final slide restores editor", process)
    assert placement() == prior
    fill_prompt(process, main, 72, "Slide Show Settings", ["Yes", "Yes"])
    open_fixture(process, main, odp)
    command(main, 67)
    wait_for(playing, "fullscreen slide show started", process)
    assert u.GetWindowLongW(main, -16) & 0x80000000
    expect(colors[0], "fullscreen first slide")
    key(39)
    expect(colors[1], "preference includes hidden slide after reopening")
    key(35)
    expect(colors[2], "fullscreen last slide")
    key(39)
    expect(colors[0], "loop returns to the beginning")
    key(ord("Q"))
    wait_for(lambda: bool(window_menu(main)) and u.IsWindowVisible(listing), "fullscreen exit restores editor", process)
    fill_prompt(process, main, 72, "Slide Show Settings", ["No", "No"])
    assert source.read_bytes() == original
    results["checks"].append("PPT42 normal Hide Slide and complete history, native PPTX/ODP visibility metadata, windowed and fullscreen pixels, black/white screens, navigation and skipping, persisted include-hidden and loop, restored editor window")
    results["checks"].append("PPT42 presentation laser follows native hover and clears on leave; pen draws without advancing, stays with its slide, returns on revisit and erases without changing the presentation")
    results["checks"].append("PPT42 slide overview renders real thumbnails in visible order and supports Escape, keyboard and pointer navigation in the native canvas")


def audit_ppt_notes(process, main, output, results):
    import xml.etree.ElementTree as ET

    def text_value(raw):
        return {"raw": raw, "crlf": False}

    first = "First slide\nprivate cue"
    second = "  Заметки 42\n\nX < 9\tkeep  space"
    source = output / "ppt-notes-source.json"
    slides = [{"id": index, "title_text": text_value(f"Slide {index}"),
               "body_text": text_value(""), "notes": notes}
              for index, notes in enumerate([first, "Original cue"], 1)]
    source.write_text(json.dumps({"version": 2, "next_id": 3, "slides": slides}), encoding="utf-8")
    original = source.read_bytes()
    open_fixture(process, main, source)

    def select_second():
        listing = u.GetDlgItem(main, 100)
        u.SendMessageW(listing, 0x186, 1, 0)
        command(main, 100 | (1 << 16))

    def notes_prompt(expected):
        command(main, 74)
        dialog = modal(process, title="Speaker Notes", native_class="Suite42InputDialog")
        edit = u.GetDlgItem(dialog, 100)
        assert classname(edit).lower() == "edit" and u.GetWindowLongW(edit, -16) & 4
        assert text(edit) == expected.replace("\n", "\r\n")
        return dialog, edit

    def saved(name, extension, kind):
        path = output / f"ppt-notes-{name}.{extension}"
        save_as(main)
        choose_file(process, path, format_name=kind)
        output_ready(process, main, path, b"{" if extension == "json" else b"PK")
        return path

    def project_notes(name):
        project = saved(name, "json", "off42 slides JSON")
        return [slide.get("notes", "") for slide in json.loads(project.read_text(encoding="utf-8"))["slides"]]

    select_second()
    dialog, edit = notes_prompt("Original cue")
    replace_editor_text(edit, "discard this draft")
    # Notes apply live. Done commits the last input, and Undo discards the draft.
    click(dialog, 1)
    wait_for(lambda: gone(dialog) and modified(main), "speaker notes committed", process)
    command(main, 4)
    wait_for(lambda: not modified(main), "speaker notes draft undone", process)
    dialog, _ = notes_prompt("Original cue")
    click(dialog, 1)
    wait_for(lambda: gone(dialog), "original notes retained", process)
    assert text(main).startswith(source.name + " — ")
    fill_prompt(process, main, 74, "Speaker Notes", [second.replace("\n", "\r\n")])
    command(main, 4)
    assert project_notes("undo") == [first, "Original cue"]
    command(main, 5)
    assert project_notes("redo") == [first, second]
    pptx = saved("edited", "pptx", "PowerPoint presentation")
    odp = saved("edited", "odp", "OpenDocument presentation")
    ppt_ns = {"p": "http://schemas.openxmlformats.org/presentationml/2006/main",
              "a": "http://schemas.openxmlformats.org/drawingml/2006/main"}
    with zipfile.ZipFile(pptx) as package:
        first_part = package.read("ppt/notesSlides/notesSlide1.xml")
        second_links = package.read("ppt/notesSlides/_rels/notesSlide2.xml.rels")
        notes = ET.fromstring(package.read("ppt/notesSlides/notesSlide2.xml"))
        assert [node.text for node in notes.findall(".//a:t", ppt_ns)] == ["  Заметки 42", "X < 9\tkeep  space"]
        assert "ppt/notesMasters/notesMaster1.xml" in package.namelist()
    odf_ns = {"p": "urn:oasis:names:tc:opendocument:xmlns:presentation:1.0",
              "t": "urn:oasis:names:tc:opendocument:xmlns:text:1.0"}
    with zipfile.ZipFile(odp) as package:
        notes = ET.fromstring(package.read("content.xml")).findall(".//p:notes", odf_ns)
        assert len(notes) == 2 and len(notes[1].findall(".//t:p", odf_ns)) == 3
    open_fixture(process, main, source)
    open_fixture(process, main, odp)
    select_second()
    dialog, _ = notes_prompt(second)
    click(dialog, 1)
    wait_for(lambda: gone(dialog), "reopened ODP notes checked", process)
    open_fixture(process, main, pptx)
    select_second()
    dialog, edit = notes_prompt(second)
    replace_editor_text(edit, "Office source\r\nrevised")
    click(dialog, 1)
    wait_for(lambda: gone(dialog), "imported PPTX notes edited", process)
    updated = saved("overlay", "pptx", "PowerPoint presentation")
    with zipfile.ZipFile(updated) as package:
        assert package.read("ppt/notesSlides/notesSlide1.xml") == first_part
        assert package.read("ppt/notesSlides/_rels/notesSlide2.xml.rels") == second_links
    open_fixture(process, main, source)
    open_fixture(process, main, updated)
    select_second()
    dialog, _ = notes_prompt("Office source\nrevised")
    click(dialog, 1)
    wait_for(lambda: gone(dialog), "reopened PPTX notes checked", process)
    without_notes = output / "ppt-show-hidden.pptx"
    original_pptx = without_notes.read_bytes()
    open_fixture(process, main, without_notes)
    fill_prompt(process, main, 74, "Speaker Notes", ["First note in this presentation"])
    with_notes = saved("first-note", "pptx", "PowerPoint presentation")
    with zipfile.ZipFile(without_notes) as before, zipfile.ZipFile(with_notes) as after:
        assert before.read("ppt/slides/slide1.xml") == after.read("ppt/slides/slide1.xml")
        assert before.read("ppt/theme/theme1.xml") == after.read("ppt/theme/theme1.xml")
        assert not any(name.startswith("ppt/notesMasters/") for name in before.namelist())
        assert "ppt/notesMasters/off42NotesMaster.xml" in after.namelist()
    open_fixture(process, main, without_notes)
    open_fixture(process, main, with_notes)
    dialog, _ = notes_prompt("First note in this presentation")
    click(dialog, 1)
    wait_for(lambda: gone(dialog), "new PPTX notes part reopened", process)
    assert without_notes.read_bytes() == original_pptx
    assert source.read_bytes() == original
    results["checks"].append("PPT42 live multiline notes and draft rollback, per-slide identity, Undo/Redo, standard PPTX/ODP parts and reopen, imported PPTX note edit and first note/master creation preserving unrelated package bytes")


def audit_ppt_rehearsal(process, main, output, results):
    source = output / "ppt-notes-first-note.pptx"
    original = source.read_bytes()
    open_fixture(process, main, source)
    gdi = c.WinDLL("gdi32", use_last_error=True)
    gdi.GetPixel.argtypes, gdi.GetPixel.restype = [w.HDC, c.c_int, c.c_int], w.DWORD
    u.GetDC.argtypes, u.GetDC.restype = [w.HWND], w.HDC
    u.ReleaseDC.argtypes = [w.HWND, w.HDC]
    u.GetClientRect.argtypes = [w.HWND, c.POINTER(w.RECT)]
    u.RedrawWindow.argtypes = [w.HWND, c.c_void_p, c.c_void_p, w.UINT]

    def control(identifier):
        return u.GetDlgItem(main, identifier)

    def playing():
        return not window_menu(main) and u.IsWindowVisible(control(65484))

    def canvas():
        return next((h for h in windows(process.pid, main) if classname(h) == "Suite42Canvas"), None)

    def expect(hwnd, color, description):
        value = color[0] | color[1] << 8 | color[2] << 16

        def current():
            rect = w.RECT()
            u.GetClientRect(hwnd, c.byref(rect))
            u.RedrawWindow(hwnd, None, None, 0x101)
            dc = u.GetDC(hwnd)
            try:
                return gdi.GetPixel(dc, rect.right // 2, rect.bottom // 2) == value
            finally:
                u.ReleaseDC(hwnd, dc)

        wait_for(current, description, process)

    command(main, 75)
    wait_for(playing, "rehearsal controls visible", process)
    notes, header, preview = control(65484), control(65480), control(65482)
    assert u.GetWindowLongW(notes, -16) & 0x804 == 0x804
    assert text(notes) == "First note in this presentation"
    initial = text(header)
    assert initial.endswith("Slide 1 of 2")
    wait_for(lambda: text(header) != initial, "rehearsal clock advancing", process)
    expect(canvas(), [200, 20, 20], "current slide pixels in Presenter View")
    expect(preview, [20, 20, 200], "next slide skips hidden slide")
    click(main, 65487)
    expect(canvas(), [0, 0, 0], "presenter current slide blanked")
    expect(preview, [20, 20, 200], "next preview unaffected by blanking")
    assert text(notes) == "First note in this presentation"
    click(main, 65486)
    expect(canvas(), [200, 20, 20], "first navigation reveals current slide")
    click(main, 65486)
    wait_for(lambda: text(header).endswith("Slide 2 of 2") and text(notes) == "No notes",
             "next shows new slide and clears previous notes", process)
    expect(canvas(), [20, 20, 200], "final current slide pixels")
    expect(preview, [0, 0, 0], "no preview after final slide")
    click(main, 65485)
    wait_for(lambda: text(notes) == "First note in this presentation", "previous restores notes", process)
    assert u.PostMessageW(notes, 0x100, 27, 0)
    wait_for(lambda: window_menu(main) and not u.IsWindow(notes), "Escape restores editor and removes rehearsal controls", process)
    assert text(main).startswith(source.name + " — ") and source.read_bytes() == original
    command(main, 75)
    wait_for(playing, "rehearsal can restart", process)
    click(main, 65488)
    wait_for(lambda: window_menu(main) and not playing(), "End Show button restores editor", process)
    results["checks"].append("PPT42 rehearsal current/next pixels, hidden-slide order, scrollable read-only notes, elapsed timer, Previous/Next/Black/End controls, Escape and unchanged saved input")


def audit_ppt_outline_export(process, main, output, results):
    def text_value(raw):
        return {"raw": raw, "crlf": False}

    slides = [{"id": 1, "title_text": text_value("Питание & I/O"),
               "body_text": text_value("Check [SDA]\nSee <ref>"), "notes": "Private *cue*\nSecond line"},
              {"id": 2, "title_text": text_value("Hidden slide"),
               "body_text": text_value("Second bullet"), "hidden": True}]
    source = output / "ppt-outline-source.json"
    source.write_text(json.dumps({"version": 2, "next_id": 3, "slides": slides}), encoding="utf-8")
    original = source.read_bytes()
    open_fixture(process, main, source)
    before = text(main)
    fill_prompt(process, main, 76, "Export Outline", ["Markdown"])
    markdown = output / "ppt-outline.md"
    choose_file(process, markdown)
    output_ready(process, main, markdown, b"## ")
    content = markdown.read_text(encoding="utf-8")
    assert content == ("## 1. Питание \\& I/O\n\n- Check \\[SDA\\]\n- See \\<ref\\>\n\n"
                       "> Private \\*cue\\*\n> Second line\n\n## 2. Hidden slide\n\n- Second bullet\n\n")
    fill_prompt(process, main, 76, "Export Outline", ["Rich Text (RTF)"])
    rtf = output / "ppt-outline.rtf"
    choose_file(process, rtf)
    output_ready(process, main, rtf, b"{\\rtf")
    rtf_text = rtf.read_text(encoding="ascii")
    assert r"\u1055" in rtf_text and "Check [SDA]" in rtf_text
    assert rtf_text.index("Check [SDA]") < rtf_text.index("Hidden slide")
    assert "Second bullet" in rtf_text and "Private" not in rtf_text
    assert text(main) == before and source.read_bytes() == original
    results["checks"].append("PPT42 normal Outline export picker, UTF-8 Markdown escaping and notes, styled Unicode RTF, hidden slide order and unchanged source document")


def audit_ppt_slide_images(process, main, output, results):
    source = output / "ppt-show-hidden.pptx"
    original = source.read_bytes()
    open_fixture(process, main, source)
    caption = text(main)

    def export(filename, options):
        path = output / filename
        fill_prompt(process, main, 77, "Export Slide Images", options)
        choose_file(process, path)
        return path

    prefix = export("slide-images.png", ["PNG", "1280", "No"])
    paths = [output / f"slide-images-{index:03}.png" for index in (1, 3)]
    for path, color in zip(paths, [(200, 20, 20), (20, 20, 200)]):
        output_ready(process, main, path, b"\x89PNG\r\n\x1a\n")
        width, height, pixels = png_pixels(path)
        assert (width, height) == (1280, 720)
        center = (width * (height // 2) + width // 2) * 4
        assert pixels[center:center + 4] == bytes([*color, 255])
    assert not prefix.exists() and not (output / "slide-images-002.png").exists()
    preserved = [path.read_bytes() for path in paths]
    export(prefix.name, ["PNG", "1280", "Yes"])
    collision = wait_for(lambda: next((h for h in windows(process.pid)
        if classname(h) == "#32770" and "Slide image export destination exists" in
        " ".join(text(child) for child in windows_for_dialog(h))), None),
        "slide image destination collision refused", process)
    click(collision, 1)
    wait_for(lambda: not u.IsWindowVisible(collision) and u.IsWindowEnabled(main), "slide export collision closed", process)
    assert [path.read_bytes() for path in paths] == preserved
    assert not (output / "slide-images-002.png").exists()
    export("slide-jpeg.jpg", ["JPEG", "1920", "Yes"])
    for index in (1, 2, 3):
        path = output / f"slide-jpeg-{index:03}.jpg"
        output_ready(process, main, path, b"\xff\xd8")
        jpeg = path.read_bytes()
        sof = jpeg.index(b"\xff\xc0")
        assert struct.unpack_from(">HH", jpeg, sof + 5) == (1080, 1920)
    assert text(main) == caption and source.read_bytes() == original
    results["checks"].append("PPT42 exports numbered PNG and JPEG through normal settings, actual PNG pixels, selected dimensions and hidden-slide scope, no clobber and unchanged presentation")


def audit_ppt_charts(process, main, output, results):
    def text_value(raw):
        return {"raw": raw, "crlf": False}

    source = output / "ppt-chart-source.json"
    source.write_text(json.dumps({"version": 2, "next_id": 2, "slides": [
        {"id": 1, "title_text": text_value(""), "body_text": text_value("")}]}), encoding="utf-8")
    original = source.read_bytes()
    open_fixture(process, main, source)

    def saved(name, extension, kind):
        path = output / f"ppt-chart-{name}.{extension}"
        save_as(main)
        choose_file(process, path, format_name=kind)
        output_ready(process, main, path, b"{" if extension == "json" else b"PK")
        return path

    def project_chart(name):
        project = json.loads(saved(name, "json", "off42 slides JSON").read_text(encoding="utf-8"))
        return project["slides"][0]["objects"][0]["chart"]

    def chart_prompt():
        command(main, 81)
        dialog = modal(process, title="Edit Chart", native_class="Suite42InputDialog")
        values = [text(u.GetDlgItem(dialog, 100 + index)) for index in range(4)]
        click(dialog, 2)
        wait_for(lambda: gone(dialog), "chart editor cancelled", process)
        return values

    def palette_pixels(name):
        path = output / f"ppt-chart-{name}.png"
        fill_prompt(process, main, 77, "Export Slide Images", ["PNG", "1280", "No"])
        choose_file(process, path)
        path = output / f"ppt-chart-{name}-001.png"
        output_ready(process, main, path, b"\x89PNG\r\n\x1a\n")
        _, _, pixels = png_pixels(path)
        counts = {}
        for offset in range(0, len(pixels), 4):
            color = tuple(pixels[offset:offset + 3])
            if color in ((0x44, 0x72, 0xC4), (0xED, 0x7D, 0x31)):
                counts[color] = counts.get(color, 0) + 1
        return counts

    grid = "\tNorth\tSouth\r\nQ1\t1\t2\r\nQ2\t3\t4"
    fill_prompt(process, main, 80, "Insert Chart", ["Column", "Revenue", "Yes", grid])
    counts = palette_pixels("column")
    assert counts.get((0x44, 0x72, 0xC4), 0) > 500 and counts.get((0xED, 0x7D, 0x31), 0) > 500, counts
    fill_prompt(process, main, 81, "Edit Chart", ["Pie", "Share", "No", "\tShare\r\nA\t1\r\nB\t3"])
    assert chart_prompt() == ["Pie", "Share", "No", "\tShare\r\nA\t1\r\nB\t3"]
    command(main, 4)
    assert project_chart("undo")["kind"] == "Column"
    command(main, 5)
    chart = project_chart("redo")
    assert chart["kind"] == "Pie" and chart["categories"] == ["A", "B"] and chart["legend"] is False
    counts = palette_pixels("pie")
    assert counts.get((0xED, 0x7D, 0x31), 0) > 2 * counts.get((0x44, 0x72, 0xC4), 0) > 0, counts
    pptx = saved("edited", "pptx", "PowerPoint presentation")
    odp = saved("edited", "odp", "OpenDocument presentation")
    with zipfile.ZipFile(pptx) as package:
        names = package.namelist()
        parts = [name for name in names if name.startswith("ppt/charts/") and name.endswith(".xml") and "/_rels/" not in name]
        assert len(parts) == 1 and b"<c:pieChart>" in package.read(parts[0])
        books = [name for name in names if name.startswith("ppt/embeddings/") and name.endswith(".xlsx")]
        assert len(books) == 1
        assert b"drawingml.chart+xml" in package.read("[Content_Types].xml")
    with zipfile.ZipFile(odp) as package:
        objects = [name for name in package.namelist() if name.endswith("/content.xml") and name != "content.xml"]
        assert len(objects) == 1 and b'chart:class="chart:circle"' in package.read(objects[0])
        assert b"application/vnd.oasis.opendocument.chart" in package.read("META-INF/manifest.xml")
    open_fixture(process, main, odp)
    command(main, 46)
    assert chart_prompt()[0] == "Pie"
    open_fixture(process, main, pptx)
    command(main, 46)
    assert chart_prompt() == ["Pie", "Share", "No", "\tShare\r\nA\t1\r\nB\t3"]
    fill_prompt(process, main, 81, "Edit Chart", ["Line", "Trend", "Yes", "\tShare\r\nA\t1\r\nB\t3\r\nC\t2"])
    overlay = saved("overlay", "pptx", "PowerPoint presentation")
    with zipfile.ZipFile(pptx) as before, zipfile.ZipFile(overlay) as after:
        assert sorted(before.namelist()) == sorted(after.namelist())
        assert b"<c:lineChart>" in after.read(parts[0])
        import io
        with zipfile.ZipFile(io.BytesIO(after.read(books[0]))) as book:
            assert b">C</t>" in book.read("xl/worksheets/sheet1.xml")
        assert before.read("ppt/slides/slide1.xml") == after.read("ppt/slides/slide1.xml")
    open_fixture(process, main, overlay)
    command(main, 46)
    assert chart_prompt()[:2] == ["Line", "Trend"]
    assert source.read_bytes() == original
    results["checks"].append("PPT42 Insert/Edit Chart dialogs, drawn column and pie pixels, Undo/Redo, PPTX chart part and workbook, ODF chart object, reopen in both formats and in-place PPTX chart overlay")


def audit_ppt_theme(process, main, output, results):
    def text_value(raw):
        return {"raw": raw, "crlf": False}

    source = output / "ppt-theme-source.json"
    source.write_text(json.dumps({"version": 2, "next_id": 2, "slides": [
        {"id": 1, "title_text": text_value("Themed"), "body_text": text_value("")}]}), encoding="utf-8")
    original = source.read_bytes()
    open_fixture(process, main, source)

    def center(name):
        path = output / f"ppt-theme-{name}.png"
        fill_prompt(process, main, 77, "Export Slide Images", ["PNG", "1280", "No"])
        choose_file(process, path)
        path = output / f"ppt-theme-{name}-001.png"
        output_ready(process, main, path, b"\x89PNG\r\n\x1a\n")
        width, height, pixels = png_pixels(path)
        offset = (width * (height * 3 // 4) + width // 2) * 4
        return tuple(pixels[offset:offset + 3])

    def saved(name, extension, kind):
        path = output / f"ppt-theme-{name}.{extension}"
        save_as(main)
        choose_file(process, path, format_name=kind)
        output_ready(process, main, path, b"PK")
        return path

    midnight = (0x14, 0x1B, 0x2D)
    fill_prompt(process, main, 82, "Slide Theme", ["Midnight"])
    assert center("midnight") == midnight
    command(main, 4)
    assert center("undo") == (255, 255, 255)
    command(main, 5)
    pptx = saved("midnight", "pptx", "PowerPoint presentation")
    odp = saved("midnight", "odp", "OpenDocument presentation")
    with zipfile.ZipFile(pptx) as package:
        theme = package.read("ppt/theme/theme1.xml")
        assert b'name="Midnight"' in theme and b'<a:lt1><a:srgbClr val="141B2D"/>' in theme
        assert b"<p:bg>" in package.read("ppt/slideMasters/slideMaster1.xml")
    with zipfile.ZipFile(odp) as package:
        assert b'draw:fill-color="#141b2d"' in package.read("styles.xml")
    open_fixture(process, main, pptx)
    assert center("reopened-pptx") == midnight
    open_fixture(process, main, odp)
    assert center("reopened-odp") == midnight
    assert source.read_bytes() == original
    results["checks"].append("PPT42 Slide Theme dialog, themed background pixels, Undo/Redo, PPTX theme and master background, ODF master page background and reopened backgrounds")


def audit_ppt_animations(process, main, output, results):
    def text_value(raw):
        return {"raw": raw, "crlf": False}

    red, green = [200, 20, 20], [20, 160, 20]
    slides = []
    for index, color in enumerate((red, green)):
        slides.append({
            "id": index + 1, "title_text": text_value(""), "body_text": text_value(""), "next_object_id": 2,
            "objects": [{"id": 1, "kind": "Rectangle", "x": 200, "y": 100, "width": 320,
                         "height": 205, "fill": color, "stroke": color, "text": ""}],
        })
    source = output / "ppt-anim-source.json"
    source.write_text(json.dumps({"version": 2, "next_id": 3, "slides": slides}), encoding="utf-8")
    original = source.read_bytes()
    open_fixture(process, main, source)

    def saved(name, extension, kind):
        path = output / f"ppt-anim-{name}.{extension}"
        save_as(main)
        choose_file(process, path, format_name=kind)
        output_ready(process, main, path, b"{" if extension == "json" else b"PK")
        return path

    def project(name):
        return json.loads(saved(name, "json", "off42 slides JSON").read_text(encoding="utf-8"))["slides"][0].get("animations", [])

    command(main, 46)
    fill_prompt(process, main, 83, "Object Animation", ["Fade", "On click", "300", "0"])
    command(main, 4)
    assert project("undo") == []
    command(main, 5)
    assert project("redo") == [{"object": 1, "effect": "Fade", "start": "OnClick", "duration_ms": 300, "delay_ms": 0}]
    pptx = saved("fade", "pptx", "PowerPoint presentation")
    odp = saved("fade", "odp", "OpenDocument presentation")
    with zipfile.ZipFile(pptx) as package:
        slide = package.read("ppt/slides/slide1.xml")
        assert b'presetID="10" presetClass="entr"' in slide and b'nodeType="clickEffect"' in slide
        assert b"<p:timing" not in package.read("ppt/slides/slide2.xml")
    with zipfile.ZipFile(odp) as package:
        content = package.read("content.xml")
        assert b'presentation:preset-id="ooo-entrance-fade-in"' in content and b'smil:targetElement="anim0_1"' in content
    open_fixture(process, main, odp)
    open_fixture(process, main, pptx)
    command(main, 46)
    command(main, 83)
    dialog = modal(process, title="Object Animation", native_class="Suite42InputDialog")
    assert [text(u.GetDlgItem(dialog, 100 + index)) for index in range(4)] == ["Fade", "On click", "300", "0"]
    click(dialog, 2)
    wait_for(lambda: gone(dialog), "animation dialog cancelled", process)
    fill_prompt(process, main, 72, "Slide Show Settings", ["No", "No"])

    gdi = c.WinDLL("gdi32", use_last_error=True)
    gdi.GetPixel.argtypes, gdi.GetPixel.restype = [w.HDC, c.c_int, c.c_int], w.DWORD
    u.GetDC.argtypes, u.GetDC.restype = [w.HWND], w.HDC
    u.ReleaseDC.argtypes = [w.HWND, w.HDC]
    u.GetClientRect.argtypes = [w.HWND, c.POINTER(w.RECT)]
    u.RedrawWindow.argtypes = [w.HWND, c.c_void_p, c.c_void_p, w.UINT]
    listing = u.GetDlgItem(main, 100)

    def canvas():
        return next((h for h in windows(process.pid, main)
                     if classname(h) == "Suite42Canvas" and u.IsWindowVisible(h)), None)

    def expect(color, description):
        value = color[0] | color[1] << 8 | color[2] << 16

        def actual():
            target = canvas()
            if not target:
                return False
            rect = w.RECT()
            u.GetClientRect(target, c.byref(rect))
            u.RedrawWindow(target, None, None, 0x101)
            dc = u.GetDC(target)
            try:
                return gdi.GetPixel(dc, rect.right // 2, rect.bottom // 2) == value
            finally:
                u.ReleaseDC(target, dc)
        wait_for(actual, description, process)

    def key(value):
        assert u.PostMessageW(canvas(), 0x100, value, 0)

    command(main, 71)
    wait_for(lambda: not window_menu(main) and not u.IsWindowVisible(listing), "PPT42 presenting the animated deck", process)
    expect([255, 255, 255], "entrance hides the object until the click")
    key(39)
    expect(red, "click fades the object in on the same slide")
    key(39)
    expect(green, "next click moves to the following slide")
    key(37)
    expect(red, "returning shows the finished animation")
    key(37)
    expect([255, 255, 255], "stepping back reverses the click")
    key(27)
    wait_for(lambda: window_menu(main) and u.IsWindowVisible(listing), "show ended", process)
    assert source.read_bytes() == original
    results["checks"].append("PPT42 Object Animation dialog, Undo/Redo, PPTX p:timing and ODF anim:par output, reopened settings and click-step fade playback with back navigation in the slide show")


def audit_ppt_smartart(process, main, output, results):
    base = output / "ppt-anim-fade.pptx"
    source = output / "ppt-smartart.pptx"
    frame = ('<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="40" name="Diagram"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>'
             '<p:xfrm><a:off x="0" y="0"/><a:ext cx="3657600" cy="1828800"/></p:xfrm><a:graphic>'
             '<a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/diagram">'
             '<dgm:relIds xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" r:dm="dm1" r:lo="lo1" r:qs="qs1" r:cs="cs1"/>'
             '</a:graphicData></a:graphic></p:graphicFrame>')
    drawing = ('<dsp:drawing xmlns:dsp="http://schemas.microsoft.com/office/drawing/2008/diagram" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">'
               '<dsp:spTree><dsp:nvGrpSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvGrpSpPr/></dsp:nvGrpSpPr><dsp:grpSpPr/>'
               '<dsp:sp modelId="{1}"><dsp:nvSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvSpPr/></dsp:nvSpPr><dsp:spPr>'
               '<a:xfrm><a:off x="0" y="0"/><a:ext cx="1828800" cy="914400"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom>'
               '<a:solidFill><a:schemeClr val="accent1"/></a:solidFill></dsp:spPr><dsp:style><a:fontRef idx="minor"><a:schemeClr val="lt1"/></a:fontRef></dsp:style>'
               '<dsp:txBody><a:bodyPr/><a:p><a:r><a:t>Plan</a:t></a:r></a:p></dsp:txBody></dsp:sp></dsp:spTree></dsp:drawing>')
    data = ('<dgm:dataModel xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">'
            '<dgm:ptLst/><dgm:extLst><a:ext uri="http://schemas.microsoft.com/office/drawing/2008/diagram">'
            '<dsp:dataModelExt xmlns:dsp="http://schemas.microsoft.com/office/drawing/2008/diagram" relId="dr1"/></a:ext></dgm:extLst></dgm:dataModel>')
    with zipfile.ZipFile(base) as before, zipfile.ZipFile(source, "w", zipfile.ZIP_DEFLATED) as after:
        for name in before.namelist():
            content = before.read(name)
            if name == "ppt/slides/slide1.xml":
                content = content.replace(b"</p:spTree>", frame.encode() + b"</p:spTree>")
            elif name == "ppt/slides/_rels/slide1.xml.rels":
                content = content.replace(b"</Relationships>", b'<Relationship Id="dm1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/diagramData" Target="../diagrams/data1.xml"/><Relationship Id="dr1" Type="http://schemas.microsoft.com/office/2007/relationships/diagramDrawing" Target="../diagrams/drawing1.xml"/></Relationships>')
            after.writestr(name, content)
        after.writestr("ppt/diagrams/data1.xml", data)
        after.writestr("ppt/diagrams/drawing1.xml", drawing)
    original = source.read_bytes()
    open_fixture(process, main, source)
    image = output / "ppt-smartart.png"
    fill_prompt(process, main, 77, "Export Slide Images", ["PNG", "1280", "No"])
    choose_file(process, image)
    image = output / "ppt-smartart-001.png"
    output_ready(process, main, image, b"\x89PNG\r\n\x1a\n")
    width, _, pixels = png_pixels(image)
    offset = (width * 18 + 36) * 4
    assert tuple(pixels[offset:offset + 3]) == (0x44, 0x72, 0xC4), tuple(pixels[offset:offset + 3])
    command(main, 46)
    command(main, 26)
    dialog = modal(process, title="Object geometry", native_class="Suite42InputDialog")
    set_text(u.GetDlgItem(dialog, 100), "210")
    click(dialog, 1)
    wait_for(lambda: gone(dialog), "geometry applied", process)
    saved = output / "ppt-smartart-saved.pptx"
    save_as(main)
    choose_file(process, saved, format_name="PowerPoint presentation")
    output_ready(process, main, saved, b"PK")
    with zipfile.ZipFile(source) as before, zipfile.ZipFile(saved) as after:
        for name in ("ppt/diagrams/data1.xml", "ppt/diagrams/drawing1.xml", "ppt/slides/_rels/slide1.xml.rels"):
            assert before.read(name) == after.read(name), name
        assert b'r:dm="dm1"' in after.read("ppt/slides/slide1.xml")
        assert before.read("ppt/slides/slide1.xml") != after.read("ppt/slides/slide1.xml")
    assert source.read_bytes() == original
    results["checks"].append("PPT42 draws SmartArt from its PPTX drawing part (exported pixels) and keeps the diagram parts byte-identical while other objects are edited and saved")


def audit_ppt_pdf(process, main, binary, output, results, native_print):
    dll = binary.parent / "pdfium.dll"

    def export(name, layout, include_hidden, handouts="6"):
        path = output / name
        fill_prompt(process, main, 78, "Export as PDF", [layout, include_hidden, handouts])
        choose_file(process, path)
        output_ready(process, main, path, b"%PDF")
        return path

    slides = output / "ppt-show-hidden.pptx"
    open_fixture(process, main, slides)
    before = text(main), slides.read_bytes()
    for hidden, colors in (("No", [(200, 20, 20), (20, 20, 200)]),
                           ("Yes", [(200, 20, 20), (20, 160, 20), (20, 20, 200)])):
        path = export(f"ppt-slides-hidden-{hidden}.pdf", "Slides", hidden)
        assert len(pdf_text(dll, path, by_page=True)) == len(colors)
        for index, color in enumerate(colors):
            width, height, pixels = pdf_pixels(dll, path, index)
            assert (width, height) == (720, 405), (width, height)
            center = (width * (height // 2) + width // 2) * 4
            assert all(abs(a - b) <= 4 for a, b in zip(pixels[center:center + 3], reversed(color)))
    handout = export("ppt-handout.pdf", "Handouts", "Yes", "2")
    assert len(pdf_text(dll, handout, by_page=True)) == 2
    for index, points in enumerate((
        [(224, (200, 20, 20)), (617, (20, 160, 20))],
        [(224, (20, 20, 200)), (617, (255, 255, 255))],
    )):
        width, height, pixels = pdf_pixels(dll, handout, index)
        assert (width, height) == (595, 842)
        for y, color in points:
            offset = (y * width + width // 2) * 4
            assert all(abs(a - b) <= 4 for a, b in zip(pixels[offset:offset + 3], reversed(color)))
    assert (text(main), slides.read_bytes()) == before

    project = output / "ppt-long-notes.json"
    long_notes = ["Проверить питание и разъёмы"] + [f"NOTE-CUE-{i:03}" for i in range(1, 81)]
    long_word = "SUPPLYTRACE" * 22
    def slide(id, title, notes, hidden=False):
        return {"id": id, "title_text": {"raw": title, "crlf": False},
                "body_text": {"raw": "", "crlf": False}, "notes": notes, "hidden": hidden}
    project.write_text(json.dumps({"version": 2, "next_id": 4, "slides": [
        slide(1, "Visible slide", "\n".join(long_notes + [long_word, "END-CUE"])),
        slide(2, "Hidden slide", "HIDDEN-CUE", hidden=True),
        slide(3, "Last slide", "LAST-CUE"),
    ]}), encoding="utf-8")
    open_fixture(process, main, project)
    before = text(main), project.read_bytes()
    path = export("ppt-notes.pdf", "Notes Pages", "No")
    pages = pdf_text(dll, path, by_page=True)
    joined = "\n".join(pages)
    assert len(pages) == 4 and pages[-1].strip() == "LAST-CUE", pages
    assert all(joined.count(line) == 1 for line in long_notes)
    assert "END-CUE" in pages[-2] and "HIDDEN-CUE" not in joined
    assert long_word in "".join(joined.split())
    for index, first_line_top in ((0, 350), (1, 54)):
        width, height, pixels = pdf_pixels(dll, path, index)
        assert (width, height) == (595, 842), (width, height)
        region = (pixels[(y * width + x) * 4] for y in range(first_line_top, first_line_top + 22)
                  for x in range(54, 230))
        assert sum(value < 100 for value in region) > 20, "Notes must visibly render"
    assert (text(main), project.read_bytes()) == before
    if native_print:
        fill_prompt(process, main, 79, "Print Layout", ["Notes Pages", "No", "6"])
        printed = print_to_virtual_pdf(process, main, lambda: command(main, 40),
                                      output / "ppt-notes-printed-page-two.pdf", output)
        assert len(pdf_text(dll, printed, by_page=True)) == 1
        width, height, pixels = pdf_pixels(dll, printed)
        assert sum(pixels[i] < 100 for i in range(0, len(pixels), 4)) > 100
        fill_prompt(process, main, 79, "Print Layout", ["Slides", "No", "6"])
        assert (text(main), project.read_bytes()) == before
        results["checks"].append("PPT42 Notes Pages layout reaches the native printer and prints a selected continuation page without changing the presentation")
    results["checks"].append("PPT42 Slides/Notes Pages/Handouts PDF chooser, original slide page size, hidden slide scope and rendered colors, two slides per A4 handout, searchable Unicode notes with visible pagination and unchanged source")


def audit_preset_shapes(process,main,output,results):
    import xml.etree.ElementTree as ET
    command(main,68)
    picker=modal(process,title="Insert shape",native_class="Suite42InputDialog")
    selector=u.GetDlgItem(picker,100)
    assert classname(selector).lower()=="combobox" and u.SendMessageW(selector,0x146,0,0)==187
    set_text(selector,"Round Rect")
    click(picker,1)
    wait_for(lambda:gone(picker) and u.IsWindowEnabled(main),"preset inserted",process)
    fill_prompt(process,main,26,"Object geometry",["300","150","180","90","0"])
    wait_for(lambda:u.IsWindowEnabled(main),"preset positioned",process)
    project=output/"preset-shapes.json"
    save_as(main)
    choose_file(process,project,format_name="off42 slides JSON")
    output_ready(process,main,project,b"{")
    def current():
        def available():
            try:source=project.read_text(encoding="utf-8")
            except (PermissionError,FileNotFoundError):return None
            objects=json.loads(source)["slides"][0]["objects"]
            return next(o for o in objects if o.get("preset"))
        return wait_for(available,"read preset project after atomic save",process)
    original=current()
    assert original["preset"]=={"name":"roundRect"}
    canvas=wait_for(lambda:next((h for h in windows(process.pid,main) if classname(h)=="Suite42Canvas"),None),"PPT canvas",process)
    gdi=c.WinDLL("gdi32",use_last_error=True)
    gdi.GetPixel.argtypes=[w.HDC,c.c_int,c.c_int]
    gdi.GetPixel.restype=w.DWORD
    u.GetDC.argtypes,u.GetDC.restype=[w.HWND],w.HDC
    u.ReleaseDC.argtypes=[w.HWND,w.HDC]
    margin=page_offset(canvas)
    def pixel(x,y):
        dc=u.GetDC(canvas)
        try:return gdi.GetPixel(dc,x+margin,y+margin)
        finally:u.ReleaseDC(canvas,dc)
    fill=220|(230<<8)|(245<<16)
    wait_for(lambda:pixel(390,195)==fill and pixel(303,153)==0xFFFFFF,"rounded shape filled curves",process)
    assert pixel(320,153)==fill,hex(pixel(320,153))
    def point(x,y):return page_point(canvas,x,y)
    u.SendMessageW(canvas,0x201,1,point(315,150))
    u.SendMessageW(canvas,0x200,1,point(330,150))
    u.SendMessageW(canvas,0x202,0,point(330,150))
    command(main,2)
    wait_for(lambda:current()!=original,"handle drag persisted",process)
    moved=current()
    assert 33000<moved["preset"]["adjustments"]["adj"]<33700,moved
    assert all(moved[k]==original[k] for k in ("id","x","y","width","height","rotation_degrees"))
    command(main,4);command(main,2)
    wait_for(lambda:current()==original,"handle Undo",process)
    command(main,5);command(main,2)
    wait_for(lambda:current()==moved,"handle Redo",process)
    fill_prompt(process,main,70,"Shape adjustments",["40000"])
    wait_for(lambda:u.IsWindowEnabled(main),"shape adjustment applied",process)
    wait_for(lambda:pixel(320,153)==0xFFFFFF,"curve radius changes actual pixels",process)
    fill_prompt(process,main,69,"Shape type",["Donut"])
    wait_for(lambda:u.IsWindowEnabled(main),"shape type changed",process)
    wait_for(lambda:pixel(390,195)==0xFFFFFF and pixel(310,195)==fill,"compound even-odd donut fill",process)
    capture_window(main,output/"PPT42-preset-donut.bmp")
    command(main,2)
    wait_for(lambda:current()["preset"]["name"]=="donut","shape type persisted",process)
    office=[]
    for extension,format_name in [("pptx","PowerPoint presentation"),("odp","OpenDocument presentation")]:
        path=output/("preset-shapes."+extension)
        save_as(main);choose_file(process,path,format_name=format_name);output_ready(process,main,path,b"PK")
        with zipfile.ZipFile(path) as archive:
            if extension=="pptx":
                root=ET.fromstring(archive.read("ppt/slides/slide1.xml"))
                assert any(n.attrib.get("prst")=="donut" for n in root.iter() if n.tag.endswith("}prstGeom"))
            else:
                root=ET.fromstring(archive.read("content.xml"))
                assert any(n.attrib.get("{urn:oasis:names:tc:opendocument:xmlns:drawing:1.0}type")=="ooxml-donut" for n in root.iter())
        office.append(path)
    fill_prompt(process,main,70,"Shape adjustments",["12000"])
    wait_for(lambda:u.IsWindowEnabled(main),"unsaved shape change",process)
    command(main,1);choose_file(process,office[-1])
    confirmation=wait_for(lambda:next((h for h in windows(process.pid) if classname(h)=="#32770" and u.IsWindowEnabled(h) and all(u.GetDlgItem(h,i) for i in (2,6,7))),None),"discard unsaved preset",process)
    click(confirmation,7)
    wait_for(lambda:office[-1].name in text(main) and not modified(main) and u.IsWindowEnabled(main),"ODP preset reopened",process)
    wait_for(lambda:pixel(390,195)==0xFFFFFF and pixel(310,195)==fill,"reopened preset actual pixels",process)
    u.SendMessageW(canvas,0x201,1,point(310,195));u.SendMessageW(canvas,0x202,0,point(310,195))
    fill_prompt(process,main,70,"Shape adjustments",["35000"])
    wait_for(lambda:u.IsWindowEnabled(main),"reopened preset editable",process)
    overlay=output/"preset-overlay.odp"
    save_as(main);choose_file(process,overlay,format_name="OpenDocument presentation");output_ready(process,main,overlay,b"PK")
    with zipfile.ZipFile(overlay) as archive:
        root=ET.fromstring(archive.read("content.xml"))
        geometries=[n for n in root.iter() if n.attrib.get("{urn:oasis:names:tc:opendocument:xmlns:drawing:1.0}type")=="ooxml-donut"]
        assert len(geometries)==1
        assert geometries[0].attrib["{urn:sfzorin:ppt42}adjust"]=="adj=35000"
    results["checks"].append("187-shape picker, actual curved/compound fill pixels, handle drag, one-step Undo/Redo, radius/type edits, PPTX/ODP output, dirty/discard/reopen and editable ODP overlay")


def pdf_pixels(dll_path,path,index=0,annotations=False):
    """Render the saved PDF independently of the app's WinRT canvas/cache."""
    pdf=c.WinDLL(str(dll_path))
    pdf.FPDF_LoadDocument.argtypes,pdf.FPDF_LoadDocument.restype=[c.c_char_p,c.c_char_p],c.c_void_p
    pdf.FPDF_LoadPage.argtypes,pdf.FPDF_LoadPage.restype=[c.c_void_p,c.c_int],c.c_void_p
    pdf.FPDF_GetPageWidth.argtypes,pdf.FPDF_GetPageWidth.restype=[c.c_void_p],c.c_double
    pdf.FPDF_GetPageHeight.argtypes,pdf.FPDF_GetPageHeight.restype=[c.c_void_p],c.c_double
    pdf.FPDFBitmap_Create.argtypes,pdf.FPDFBitmap_Create.restype=[c.c_int,c.c_int,c.c_int],c.c_void_p
    pdf.FPDFBitmap_FillRect.argtypes=[c.c_void_p,c.c_int,c.c_int,c.c_int,c.c_int,w.DWORD]
    pdf.FPDF_RenderPageBitmap.argtypes=[c.c_void_p,c.c_void_p,c.c_int,c.c_int,c.c_int,c.c_int,c.c_int,c.c_int]
    pdf.FPDFBitmap_GetBuffer.argtypes,pdf.FPDFBitmap_GetBuffer.restype=[c.c_void_p],c.c_void_p
    pdf.FPDFBitmap_GetStride.argtypes,pdf.FPDFBitmap_GetStride.restype=[c.c_void_p],c.c_int
    for name in ("FPDF_ClosePage","FPDF_CloseDocument","FPDFBitmap_Destroy"):getattr(pdf,name).argtypes=[c.c_void_p]
    pdf.FPDF_InitLibrary();document=pdf.FPDF_LoadDocument(str(path).encode(),None);assert document
    page=None;bitmap=None
    try:
        page=pdf.FPDF_LoadPage(document,index);assert page
        width,height=round(pdf.FPDF_GetPageWidth(page)),round(pdf.FPDF_GetPageHeight(page))
        assert 0<width*height<=4_000_000
        bitmap=pdf.FPDFBitmap_Create(width,height,1);assert bitmap
        pdf.FPDFBitmap_FillRect(bitmap,0,0,width,height,0xFFFFFFFF)
        pdf.FPDF_RenderPageBitmap(bitmap,page,0,0,width,height,0,int(annotations))
        stride=pdf.FPDFBitmap_GetStride(bitmap)
        pixels=c.string_at(pdf.FPDFBitmap_GetBuffer(bitmap),stride*height)
        return width,height,pixels
    finally:
        if bitmap:pdf.FPDFBitmap_Destroy(bitmap)
        if page:pdf.FPDF_ClosePage(page)
        pdf.FPDF_CloseDocument(document)


def audit_pdf_decorations(process,main,binary,output,results):
    source=output/"decorations-source.pdf"
    minimal_pdf(source,["BODY-ONE","BODY-TWO","BODY-THREE"]);original=source.read_bytes()
    def open_file(path):
        command(main,1);choose_file(process,path)
        def state():
            if path.name in text(main) and not modified(main) and u.IsWindowEnabled(main):return (True,None)
            prompt=next((h for h in windows(process.pid)if classname(h)=="#32770" and u.IsWindowEnabled(h) and all(u.GetDlgItem(h,i)for i in (2,6,7))),None)
            return (False,prompt) if prompt else None
        opened,prompt=wait_for(state,"PDF decoration open/discard",process)
        if not opened:
            click(prompt,7)
            wait_for(lambda:path.name in text(main) and not modified(main) and u.IsWindowEnabled(main),"PDF decoration committed open",process)
    open_file(source)
    command(main,10)
    def save(name):
        path=output/("decorations-"+name+".pdf")
        save_as(main);choose_file(process,path,format_name="PDF document");output_ready(process,main,path,b"%PDF-")
        return path
    baseline=save("baseline")
    fill_prompt(process,main,90,"Text Watermark",["AUDIT-WATERMARK","36","70","0","#D21923","1,3"])
    wait_for(lambda:u.IsWindowEnabled(main),"watermark added",process)
    marked=save("watermarked")
    assert "AUDIT-WATERMARK" not in pdf_text(binary.parent/"pdfium.dll",marked)
    def red(path,index=0):
        _,_,pixels=pdf_pixels(binary.parent/"pdfium.dll",path,index)
        return sum(pixels[i+2]>pixels[i+1]+30 and pixels[i+2]>pixels[i]+30 for i in range(0,len(pixels),4))
    assert red(baseline)==0 and red(marked)>100
    assert red(marked,1)==0 and red(marked,2)>100
    command(main,4);undone=save("watermark-undo");assert red(undone)==0 and red(undone,2)==0
    command(main,5);redone=save("watermark-redo");assert pdf_pixels(binary.parent/"pdfium.dll",redone)==pdf_pixels(binary.parent/"pdfium.dll",marked)
    fill_prompt(process,main,91,"Page Numbers",["Bottom center","Page n of total","5","Yes","10","28","3-1"])
    wait_for(lambda:u.IsWindowEnabled(main),"numbered selected pages",process)
    caption=text(main)
    fill_prompt(process,main,93,"Bates Numbering Settings",["PCB-","-X","6","7","2026-11-07"])
    wait_for(lambda:u.IsWindowEnabled(main),"Bates settings changed",process);assert text(main)==caption
    fill_prompt(process,main,92,"Header & Footer",["FILE <<file>>","Sheet <<label>> <<page>>/<<pages>>","<<date>>","<<bates>>","Проверено","END","10","28","36","3-1"])
    wait_for(lambda:u.IsWindowEnabled(main),"header/footer added",process)
    numbered=save("headers")
    pages=pdf_text(binary.parent/"pdfium.dll",numbered,by_page=True)
    for i,page in enumerate(pages):
        assert "PCB-00000"+str(i+7)+"-X" in page and "Проверено" in page and "2026-11-07" in page and redone.name in page,(i,page)
        assert ["BODY-ONE","BODY-TWO","BODY-THREE"][i] in page
    assert "Page 5 of 6" not in pages[0] and "Page 5 of 6" in pages[1] and "Page 6 of 6" in pages[2]
    command(main,96);removed=save("headers-removed");assert "PCB-" not in pdf_text(binary.parent/"pdfium.dll",removed)
    command(main,4);restored=save("headers-undo");assert pdf_text(binary.parent/"pdfium.dll",restored,by_page=True)==pages
    command(main,95);without=save("watermarks-removed");texts=pdf_text(binary.parent/"pdfium.dll",without,by_page=True)
    assert red(without)==0 and all("Page 5 of 6" not in page and "Page 6 of 6" not in page for page in texts)
    assert all("PCB-" in page for page in texts)
    command(main,4)
    image=output/"watermark-own-image.png";write_png(image,2,1,bytes([0,0,255,128,0,0,255,0]))
    fill_prompt(process,main,94,"Image Watermark",["80","0","2"]);choose_file(process,image)
    wait_for(lambda:u.IsWindowEnabled(main),"image watermark added",process)
    image_saved=save("image")
    _,_,pixels=pdf_pixels(binary.parent/"pdfium.dll",image_saved,1)
    assert sum(pixels[i]>pixels[i+1]+20 and pixels[i]>pixels[i+2]+20 for i in range(0,len(pixels),4))>1000
    fill_prompt(process,main,90,"Text Watermark",["UNSAVED","20","50","0","#D21923","1"])
    wait_for(lambda:u.IsWindowEnabled(main),"unsaved decoration edit",process)
    open_file(numbered)
    assert u.GetMenuState(window_menu(main),95,0)&3, "Baked marks are page content after reopen"
    reopened=save("reopened")
    assert pdf_text(binary.parent/"pdfium.dll",reopened,by_page=True)==pages
    assert pdf_pixels(binary.parent/"pdfium.dll",reopened)==pdf_pixels(binary.parent/"pdfium.dll",numbered)
    assert source.read_bytes()==original
    results["checks"].append("text/image watermarks with opacity, selected-page pixels/rotation, searchable Unicode headers/Bates/date/file tokens, ordered numbering, atomic Undo/Redo/removal and saved PDFium text/pixels")


def audit_pdf_header_fonts(process,main,binary,output,results,include_print=False):
    source=output/'header-fonts-source.pdf';minimal_pdf(source,['FONT-BODY-ONE','FONT-BODY-TWO']);original=source.read_bytes()
    choices=[('Arial','Arial'),('Arial Bold','Arial-Bold'),('Times New Roman','TimesNewRoman'),('Times New Roman Bold','TimesNewRomanPS-Bold'),('Courier New','CourierNew')]
    rendered=[]
    def save(name):
        path=output/('header-font-'+name+'.pdf');save_as(main);choose_file(process,path,format_name='PDF document');output_ready(process,main,path,b'%PDF-');return path
    for index,(choice,font_name)in enumerate(choices):
        open_fixture(process,main,source)
        fill_prompt(process,main,92,'Header & Footer',['','WWW iii FONT-42 Привет','','','','','14','28','36','2','No',choice,'#AA0011'])
        saved=save(str(index));data=saved.read_bytes();assert b'/FontFile2'in data and b'/ToUnicode'in data
        names=re.findall(rb'/BaseFont\s*/([^\s/<>\[\]()]+)',data);assert any(font_name.encode()in n for n in names),(choice,names)
        pages=pdf_text(binary.parent/'pdfium.dll',saved,by_page=True);assert 'WWW iii FONT-42 Привет'in pages[1]and'FONT-42 Привет'not in pages[0]
        pixels=pdf_pixels(binary.parent/'pdfium.dll',saved,1);red=sum(pixels[2][i+2]>pixels[2][i]+40 and pixels[2][i+2]>pixels[2][i+1]+40 for i in range(0,len(pixels[2]),4));assert red>100,(choice,red)
        assert all(pixels!=other for other in rendered),'Different selected font families/styles rendered identically';rendered.append(pixels)
        command(main,4);undone=save('undo-'+str(index));assert 'FONT-42 Привет'not in pdf_text(binary.parent/'pdfium.dll',undone)
        command(main,5);redone=save('redo-'+str(index));assert pdf_pixels(binary.parent/'pdfium.dll',redone,1)==pixels
        open_fixture(process,main,redone);reopened=save('reopened-'+str(index));assert pdf_pixels(binary.parent/'pdfium.dll',reopened,1)==pixels and 'FONT-42 Привет'in pdf_text(binary.parent/'pdfium.dll',reopened)
    if include_print:
        caption=text(main);printed=print_to_virtual_pdf(process,main,lambda:command(main,52),output/'header-font-printed.pdf',output)
        assert len(pdf_text(binary.parent/'pdfium.dll',printed,by_page=True))==1
        _,_,pixels=pdf_pixels(binary.parent/'pdfium.dll',printed);assert sum(pixels[i+2]>pixels[i]+40 and pixels[i+2]>pixels[i+1]+40 for i in range(0,len(pixels),4))>50,'Selected-font colored header was lost by the real PDF printer'
        assert text(main)==caption
    assert source.read_bytes()==original
    results['checks'].append('five actual Windows header fonts and header color chosen in the normal dialog; embedded TrueType/ToUnicode and Cyrillic text, distinct independently rendered glyph pixels, selected page, full Undo/Redo and reopen retain exact appearance; virtual printing retains the colored header when enabled; source unchanged')


def audit_pdf_signatures(process, main, output, results):
    reserve = 16384
    marker = b"[0 0000000000 0000000000 0000000000]"
    content = b"BT /F1 12 Tf 20 40 Td (Audit document) Tj ET"
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] /SigFlags 3 >> >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Annots [4 0 R] "
        b"/Resources << /Font << /F1 7 0 R >> >> /Contents 6 0 R >>",
        b"<< /Type /Annot /Subtype /Widget /Rect [0 0 0 0] /P 3 0 R /FT /Sig /T (Audit signature) /V 5 0 R >>",
        b"<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached /ByteRange "
        + marker + b" /Contents <" + b"0" * (reserve * 2) + b"> >>",
        b"<< /Length " + str(len(content)).encode() + b" >>\nstream\n" + content + b"\nendstream",
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ]
    data = bytearray(b"%PDF-1.5\n")
    offsets = [0]
    for i, obj in enumerate(objects, 1):
        offsets.append(len(data))
        data.extend(f"{i} 0 obj\n".encode() + obj + b"\nendobj\n")
    xref = len(data)
    data.extend(f"xref\n0 {len(offsets)}\n0000000000 65535 f \n".encode())
    for offset in offsets[1:]:
        data.extend(f"{offset:010d} 00000 n \n".encode())
    data.extend(f"trailer\n<< /Root 1 0 R /Size {len(offsets)} >>\nstartxref\n{xref}\n%%EOF\n".encode())
    gap = data.index(b"/Contents <") + len(b"/Contents ")
    end = gap + reserve * 2 + 2
    index = data.index(marker)
    data[index:index + len(marker)] = f"[0 {gap:010d} {end:010d} {len(data) - end:010d}]".encode()
    ranges = output / "signature-audit-ranges.bin"
    ranges.write_bytes(data[:gap] + data[end:])
    detached = output / "signature-audit-detached.der"
    attached = output / "signature-audit-attached.der"
    sign = output / "signature-audit.ps1"
    sign.write_text(r'''
param([string]$Bytes, [string]$Detached, [string]$Attached)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Security.Cryptography.Pkcs
$key = [System.Security.Cryptography.RSA]::Create(2048)
try {
    $req = [System.Security.Cryptography.X509Certificates.CertificateRequest]::new(
        "CN=off42 audit signer", $key, [System.Security.Cryptography.HashAlgorithmName]::SHA256,
        [System.Security.Cryptography.RSASignaturePadding]::Pkcs1)
    $now = [DateTimeOffset]::UtcNow
    $cert = $req.CreateSelfSigned($now.AddHours(-1), $now.AddHours(1))
    try {
        $content = [System.Security.Cryptography.Pkcs.ContentInfo]::new([IO.File]::ReadAllBytes($Bytes))
        $signer = [System.Security.Cryptography.Pkcs.CmsSigner]::new($cert)
        $signer.IncludeOption = [System.Security.Cryptography.X509Certificates.X509IncludeOption]::EndCertOnly
        foreach ($isDetached in @($true, $false)) {
            $message = [System.Security.Cryptography.Pkcs.SignedCms]::new($content, $isDetached)
            $message.ComputeSignature($signer)
            $destination = if ($isDetached) { $Detached } else { $Attached }
            [IO.File]::WriteAllBytes($destination, $message.Encode())
        }
    } finally { $cert.Dispose() }
} finally { $key.Dispose() }
''', encoding="utf-8")
    subprocess.run(["pwsh", "-NoProfile", "-NonInteractive", "-File", str(sign), str(ranges),
                    str(detached), str(attached)], check=True, timeout=40, capture_output=True)

    def fixture(name, der):
        cms = der.read_bytes()
        assert 0 < len(cms) <= reserve
        signed = bytes(data[:gap + 1]) + cms.hex().encode().ljust(reserve * 2, b"0") + bytes(data[end - 1:])
        assert len(signed) == len(data)
        path = output / f"signature-audit-{name}.pdf"
        path.write_bytes(signed)
        return path

    intact = fixture("intact", detached)
    embedded = fixture("attached", attached)
    changed = output / "signature-audit-changed.pdf"
    changed.write_bytes(intact.read_bytes().replace(b"Audit document", b"Edit! document", 1))
    extended = output / "signature-audit-extended.pdf"
    extended.write_bytes(intact.read_bytes() + b"\n% unsigned bytes\n")
    fixtures = {path: path.read_bytes() for path in (intact, changed, extended, embedded)}
    original_caption = text(main)
    def check_report(expected, coverage, capture=False):
        report = modal(process, title="PDF Signature Verification", native_class="Off42ReportWindow")
        table = u.GetDlgItem(report, 100)
        assert u.SendMessageW(table, 0x1004, 0, 0) == 1
        u.SendMessageW(table, 0x100, 0x24, 0)
        u.SendMessageW(table, 0x101, 0x24, 0)
        details = wait_for(lambda: value if expected in (value := text(u.GetDlgItem(report, 102))) else None,
                           "signature verification report: " + expected, process)
        assert coverage in details
        if "intact" in expected:
            assert "off42 audit signer" in details
        if capture:
            capture_window(report, output / "PDF42-signature-verification.bmp")
        click(report, 2)
        wait_for(lambda: not u.IsWindowVisible(report) and u.IsWindowEnabled(main), "signature report closed", process)

    for path, expected, coverage in [
        (intact, "Signature intact. Certificate trust not established", "Entire file"),
        (changed, "Signature verification failed", "Entire file"),
        (extended, "Signature intact. Certificate trust not established", "Earlier revision"),
        (embedded, "Invalid or non-detached CMS signature", ""),
    ]:
        command(main, 125)
        choose_file(process, path)
        check_report(expected, coverage, capture=path == intact)
    assert all(path.read_bytes() == original for path, original in fixtures.items())
    assert text(main) == original_caption
    results["checks"].append("native PDF signature verification with ephemeral self-signed CMS, detached byte-range integrity, untrusted chain and earlier revision coverage, altered bytes and embedded content refusal, no source edits")
    open_fixture(process, main, intact)
    wait_for(lambda: any("signature fields and is open read-only" in text(h)
                        for h in windows(process.pid, main)), "signed PDF opens read-only", process)
    assert u.GetMenuState(window_menu(main), 2, 0) & 3
    assert u.GetMenuState(window_menu(main), 10, 0) & 3
    command(main, 126)
    check_report("Signature intact. Certificate trust not established", "Entire file")
    copy = output / "signature-audit-copy.pdf"
    command(main, 127)
    choose_file(process, copy)
    output_ready(process, main, copy, b"%PDF-")
    assert copy.read_bytes() == fixtures[intact] == intact.read_bytes()
    results["checks"].append("normal signed PDF view protects editing and Save, validates its retained bytes and exports a byte-identical signed copy")
    unsigned = output / "signature-audit-unsigned.pdf"
    minimal_pdf(unsigned, ["Unsigned certificate settings fixture"])
    original = unsigned.read_bytes()
    open_fixture(process, main, unsigned)
    command(main, 128)
    prompt = modal(process, title="Certificate Signature", native_class="Suite42InputDialog")
    assert text(u.GetDlgItem(prompt, 100)) == "No"
    set_text(u.GetDlgItem(prompt, 100), "Yes")
    set_text(u.GetDlgItem(prompt, 101), "Board revision 42")
    click(prompt, 2)
    wait_for(lambda: gone(prompt) and u.IsWindowEnabled(main), "certificate settings cancelled", process)
    assert text(main).startswith(unsigned.name + " — ") and unsigned.read_bytes() == original
    results["checks"].append("certificate-signing settings offer an optional visible appearance and reason, and Cancel preserves the unsigned PDF")


def audit_pdf_comparison(process,main,binary,output,results):
    source=output/"comparison-source.pdf";other=output/"comparison-other.pdf"
    minimal_pdf(source,["BOARD uses 10k resistor","REMOVE THIS"])
    minimal_pdf(other,["BOARD uses 20k resistor","","ADDED PAGE"])
    originals=(source.read_bytes(),other.read_bytes())
    def open_file(path):
        command(main,1);choose_file(process,path)
        def state():
            if path.name in text(main) and not modified(main)and u.IsWindowEnabled(main):return(True,None)
            prompt=next((h for h in windows(process.pid)if classname(h)=="#32770"and u.IsWindowEnabled(h)and all(u.GetDlgItem(h,i)for i in(2,6,7))),None)
            return(False,prompt)if prompt else None
        opened,prompt=wait_for(state,"comparison PDF open/discard",process)
        if not opened:click(prompt,7);wait_for(lambda:path.name in text(main) and not modified(main)and u.IsWindowEnabled(main),"comparison PDF committed open",process)
    def save(name):
        path=output/("comparison-"+name+".pdf");save_as(main);choose_file(process,path,format_name="PDF document");output_ready(process,main,path,b"%PDF-");return path
    open_file(source);baseline=save("baseline")
    def compare(path=other):
        command(main,97);choose_file(process,path)
        report=modal(process,native_class="Off42ReportWindow")
        assert"Comparison"in text(report)
        u.MoveWindow.argtypes=[w.HWND,c.c_int,c.c_int,c.c_int,c.c_int,w.BOOL]
        assert u.MoveWindow(report,1120,40,760,650,True)
        table=u.GetDlgItem(report,100);assert classname(table)=="SysListView32"
        return report,table
    report,table=compare()
    assert u.SendMessageW(table,0x1004,0,0)==3  # LVM_GETITEMCOUNT
    assert not modified(main)
    canvas=wait_for(lambda:next((h for h in windows(process.pid,main)if classname(h)=="Suite42Canvas"),None),"comparison canvas",process)
    def colored():
        path=output/"PDF42-comparison-temporary.bmp";capture_window(canvas,path);data=path.read_bytes()[54:]
        return sum(data[i+2]>data[i+1]+20 and data[i+1]>data[i]+20 for i in range(0,len(data),4))
    wait_for(lambda:colored()>20,"temporary orange comparison pixels",process)
    u.SendMessageW(table,0x100,0x24,0);u.SendMessageW(table,0x101,0x24,0)  # Home
    wait_for(lambda:"10k"in text(u.GetDlgItem(report,102))and"20k"in text(u.GetDlgItem(report,102)),"replacement row contents",process)
    u.SendMessageW(table,0x100,0x23,0);u.SendMessageW(table,0x101,0x23,0)  # End
    wait_for(lambda:"ADDED PAGE"in text(u.GetDlgItem(report,102)),"inserted page row",process)
    assert u.MoveWindow(report,20,20,min(760,u.GetSystemMetrics(0)-40),min(650,u.GetSystemMetrics(1)-40),True)
    u.RedrawWindow.argtypes=[w.HWND,c.c_void_p,c.c_void_p,w.UINT]
    assert u.RedrawWindow(report,None,None,0x181)  # invalidate/update all children
    capture_window(report,output/"PDF42-comparison-report.bmp")
    assert len(set((output/"PDF42-comparison-report.bmp").read_bytes()[54:]))>30

    click(report,2);wait_for(lambda:u.IsWindowEnabled(main),"comparison closed without keeping",process)
    unkept=save("unkept")
    assert pdf_annotation_counts(binary.parent/"pdfium.dll",unkept)==[0,0]
    assert pdf_text(binary.parent/"pdfium.dll",unkept,by_page=True)==pdf_text(binary.parent/"pdfium.dll",baseline,by_page=True)
    report,table=compare();click(report,10)
    wait_for(lambda:u.SendMessageW(u.GetDlgItem(report,10),0xF0,0,0)==1 and modified(main),"explicit keep highlights",process)
    click(report,2);wait_for(lambda:u.IsWindowEnabled(main),"kept comparison closed",process)
    kept=save("kept");assert pdf_annotation_counts(binary.parent/"pdfium.dll",kept)==[1,1]
    for index in [0,1]:
        _,_,pixels=pdf_pixels(binary.parent/"pdfium.dll",kept,index,annotations=True)
        assert sum(pixels[i+2]>pixels[i]+30 and pixels[i+2]>pixels[i+1]+20 for i in range(0,len(pixels),4))>20

    assert pdf_text(binary.parent/"pdfium.dll",kept,by_page=True)==pdf_text(binary.parent/"pdfium.dll",baseline,by_page=True)
    command(main,98);cleared=save("cleared");assert pdf_annotation_counts(binary.parent/"pdfium.dll",cleared)==[0,0]
    command(main,4);undone=save("undo-clear");assert pdf_annotation_counts(binary.parent/"pdfium.dll",undone)==[1,1]
    command(main,5);redone=save("redo-clear");assert pdf_annotation_counts(binary.parent/"pdfium.dll",redone)==[0,0]
    report,table=compare(source);assert u.SendMessageW(table,0x1004,0,0)==0
    assert not u.IsWindowEnabled(u.GetDlgItem(report,10));click(report,2);wait_for(lambda:u.IsWindowEnabled(main),"identical comparison closed",process)
    open_file(kept);reopened=save("reopened");assert pdf_annotation_counts(binary.parent/"pdfium.dll",reopened)==[1,1]
    assert source.read_bytes()==originals[0]and other.read_bytes()==originals[1]
    results["checks"].append("background word comparison, replacement/deletion/added-page report and navigation, temporary orange pixels without document edits, explicit kept highlights, clear/history and PDFium saved/reopened annotations/text, identical input and unchanged source files")


def pdf_bookmarks(dll_path,path):
    pdf=c.CDLL(str(dll_path));handle=c.c_void_p
    pdf.FPDF_LoadDocument.argtypes,pdf.FPDF_LoadDocument.restype=[c.c_char_p,c.c_char_p],handle
    pdf.FPDF_CloseDocument.argtypes=[handle]
    pdf.FPDFBookmark_GetFirstChild.argtypes,pdf.FPDFBookmark_GetFirstChild.restype=[handle,handle],handle
    pdf.FPDFBookmark_GetNextSibling.argtypes,pdf.FPDFBookmark_GetNextSibling.restype=[handle,handle],handle
    pdf.FPDFBookmark_GetTitle.argtypes,pdf.FPDFBookmark_GetTitle.restype=[handle,c.c_void_p,c.c_ulong],c.c_ulong
    pdf.FPDFBookmark_GetDest.argtypes,pdf.FPDFBookmark_GetDest.restype=[handle,handle],handle
    pdf.FPDFDest_GetDestPageIndex.argtypes,pdf.FPDFDest_GetDestPageIndex.restype=[handle,handle],c.c_int
    pdf.FPDF_InitLibrary();doc=pdf.FPDF_LoadDocument(str(path).encode("utf-8"),None);assert doc
    result=[]
    def visit(parent,depth=0):
        assert depth<32
        item=pdf.FPDFBookmark_GetFirstChild(doc,parent)
        while item:
            assert len(result)<10000
            length=pdf.FPDFBookmark_GetTitle(item,None,0);assert 2<=length<=65536
            title=c.create_string_buffer(length);assert pdf.FPDFBookmark_GetTitle(item,title,length)==length
            dest=pdf.FPDFBookmark_GetDest(doc,item);assert dest
            result.append((title.raw.decode("utf-16-le").rstrip("\0"),pdf.FPDFDest_GetDestPageIndex(doc,dest)))
            visit(item,depth+1);item=pdf.FPDFBookmark_GetNextSibling(doc,item)
    try:visit(None);return result
    finally:pdf.FPDF_CloseDocument(doc)


def audit_pdf_merge(process,main,binary,output,results):
    first=output/"merge-01-first.pdf";second=output/"merge-02-second.pdf";parent=output/"merge-parent.pdf"
    minimal_pdf(first,["MERGE A1","MERGE A2"],"A-");minimal_pdf(second,["MERGE B1"],"B-");minimal_pdf(parent,["DIRTY PARENT"])
    originals=[p.read_bytes()for p in(first,second,parent)]
    command(main,1);choose_file(process,parent)
    def opened():
        if parent.name in text(main)and u.IsWindowEnabled(main):return True
        dialog=next((h for h in windows(process.pid)if classname(h)=="#32770"and u.IsWindowEnabled(h)and all(u.GetDlgItem(h,i)for i in(2,6,7))),None)
        if dialog:click(dialog,7)
        return None
    wait_for(opened,"merge parent opened",process);command(main,10)
    wait_for(lambda: modified(main),"parent dirty before merge",process);caption=text(main)
    command(main,110);picker=modal(process,title="Merge Files…",native_class="#32770");click(picker,2)
    wait_for(lambda:u.IsWindowEnabled(main),"merge picker cancel",process);assert text(main)==caption
    before=set(child_processes(process.pid,binary.name));target=output/("merged-window-"+uuid.uuid4().hex+".pdf")
    command(main,110);picker=modal(process,title="Merge Files…",native_class="#32770")
    choose_file(process,'"'+str(first)+'" "'+str(second)+'"')
    wait_for(lambda:not u.IsWindowVisible(picker)or text(picker)!="Merge Files…","input picker closed before merge destination",process)
    choose_file(process,target)
    output_ready(process,main,target,b"%PDF-")
    pid=wait_for(lambda:next(iter(set(child_processes(process.pid,binary.name))-before),None),"merged PDF separate process",process)
    child=OwnedChildProcess(pid)
    try:
        window=modal(child,native_class="Suite42Native")
        wait_for(lambda:target.name in text(window) and not modified(window),"merged PDF clean separate window",child)
        assert text(main)==caption and u.IsWindowEnabled(main)
        assert[page.strip()for page in pdf_text(binary.parent/"pdfium.dll",target,by_page=True)]==["MERGE A1","MERGE A2","MERGE B1"]
        assert pdf_page_labels(binary.parent/"pdfium.dll",target)==["A-iv","A-v","B-iv"]
        assert pdf_bookmarks(binary.parent/"pdfium.dll",target)==[("Start A-",0),("Start B-",2)]

        command(main,4);wait_for(lambda: not modified(main),"parent history unchanged by batch merge",process)
        command(main,5);wait_for(lambda:text(main)==caption,"parent redo unchanged by batch merge",process)
        u.PostMessageW(window,WM_CLOSE,0,0);child.wait(timeout=5)
    finally:
        if child.poll()is None:child.terminate();child.wait(timeout=5)
        child.close_handle()
    assert[p.read_bytes()for p in(first,second,parent)]==originals
    results["checks"].append("native multi-file merge picker and cancellation, complete ordered PDFium text, atomic output and clean separate result process preserve dirty parent source/history")


def audit_pdf_batch_headers(process,main,binary,output,results):
    parent=output/"bates-parent.pdf";a=output/"bates-file2.pdf";b=output/"bates-file10.pdf";bad=output/"bates-file3.pdf"
    minimal_pdf(parent,["CURRENT BODY"]);minimal_pdf(a,["BODY A1","BODY A2"],"A-");minimal_pdf(b,["BODY B1"])
    bad.write_bytes(b"damaged PDF fixture");originals={p:p.read_bytes()for p in(parent,a,b,bad)}
    command(main,1);choose_file(process,parent)
    def opened():
        if parent.name in text(main) and not modified(main)and u.IsWindowEnabled(main):return True
        prompt=next((h for h in windows(process.pid)if classname(h)=="#32770"and u.IsWindowEnabled(h)and all(u.GetDlgItem(h,i)for i in(2,6,7))),None)
        if prompt:click(prompt,7)
        return None
    wait_for(opened,"Bates parent open/discard",process)
    caption=text(main);command(main,112);picker=modal(process,title="Apply Headers to Other PDFs…",native_class="#32770");click(picker,2)
    wait_for(lambda:u.IsWindowEnabled(main),"Bates picker Cancel",process);assert text(main)==caption
    fill_prompt(process,main,93,"Bates Numbering Settings",["CASE-","-X","6","41","2026-11-08"])
    command(main,92);dialog=modal(process,title="Header & Footer",native_class="Suite42InputDialog")
    rect=w.RECT();assert u.GetClientRect(dialog,c.byref(rect))
    # Every field and both buttons must be inside the usable dialog, including the long token label.
    for identifier in list(range(100,111))+[1,2]:
        control=u.GetDlgItem(dialog,identifier);assert control
        bounds=w.RECT();assert u.GetWindowRect(control,c.byref(bounds));point=w.POINT(bounds.left,bounds.top);assert u.ScreenToClient(dialog,c.byref(point))
        assert 0<=point.x<rect.right and 0<=point.y<rect.bottom,(identifier,point.x,point.y,rect.right,rect.bottom)
        # A combo's dropped-list rectangle may extend below the field while its visible closed field stays inside.
        if classname(control).lower()!="combobox":assert point.y+bounds.bottom-bounds.top<=rect.bottom
    values=["<<file>>","<<page>>/<<pages>>","<<date>>","CASE <<bates>>","","","10","28","36","1","Yes"]
    for index,value in enumerate(values):set_text(u.GetDlgItem(dialog,100+index),value)
    capture_window(dialog,output/"PDF42-bates-settings.bmp");click(dialog,1)
    picker=modal(process,title="Apply Headers to Other PDFs…",native_class="#32770")
    folder=output/("bates-copies-"+uuid.uuid4().hex);folder.mkdir()
    choose_file(process,'"'+str(b)+'" "'+str(bad)+'" "'+str(a)+'"')
    wait_for(lambda:not u.IsWindowVisible(picker)or text(picker)!="Apply Headers to Other PDFs…","Bates inputs selected",process)
    modal(process,title="Choose a Folder for PDF Copies",native_class="#32770");choose_file(process,folder)
    report=modal(process,title="Batch Headers & Bates Numbers",native_class="Off42ReportWindow")
    table=u.GetDlgItem(report,100);assert u.SendMessageW(table,0x1004,0,0)==3
    assert"2 / 3"in text(u.GetDlgItem(report,101))and"45"in text(u.GetDlgItem(report,101)),text(u.GetDlgItem(report,101))
    assert not u.IsWindowVisible(u.GetDlgItem(report,10))and not u.IsWindowVisible(u.GetDlgItem(report,11))
    u.SendMessageW(table,0x100,0x23,0);u.SendMessageW(table,0x101,0x23,0)
    wait_for(lambda:b.name in text(u.GetDlgItem(report,102))and"44–44"in text(u.GetDlgItem(report,102)),"natural order and copied Bates range",process)
    capture_window(report,output/"PDF42-bates-results.bmp");click(report,2);wait_for(lambda:u.IsWindowEnabled(main),"Bates report closed",process)
    assert modified(main)
    assert sorted(p.name for p in folder.iterdir())==sorted([a.name,b.name])
    atext=pdf_text(binary.parent/"pdfium.dll",folder/a.name,by_page=True);btext=pdf_text(binary.parent/"pdfium.dll",folder/b.name,by_page=True)
    for text_page,body,number in [(atext[0],"BODY A1",42),(atext[1],"BODY A2",43),(btext[0],"BODY B1",44)]:
        assert body in text_page and f"CASE-{number:06}-X"in text_page and"2026-11-08"in text_page,text_page
    assert all(a.name in page for page in atext)and b.name in btext[0]
    assert pdf_page_labels(binary.parent/"pdfium.dll",folder/a.name)==["A-iv","A-v"]
    assert pdf_bookmarks(binary.parent/"pdfium.dll",folder/a.name)==[("Start A-",0)]
    command(main,93);settings=modal(process,title="Bates Numbering Settings",native_class="Suite42InputDialog")
    assert text(u.GetDlgItem(settings,103))=="45";click(settings,2);wait_for(lambda:u.IsWindowEnabled(main),"continued Bates settings Cancel",process)
    def save(name):
        path=output/("bates-current-"+name+".pdf");save_as(main);choose_file(process,path,format_name="PDF document");output_ready(process,main,path,b"%PDF-");return path
    saved=save("saved");assert"CASE-000041-X"in pdf_text(binary.parent/"pdfium.dll",saved)
    command(main,4);undone=save("undo");assert"CASE-"not in pdf_text(binary.parent/"pdfium.dll",undone)
    command(main,5);redone=save("redo");assert pdf_text(binary.parent/"pdfium.dll",redone)==pdf_text(binary.parent/"pdfium.dll",saved)
    assert all(path.read_bytes()==data for path,data in originals.items())
    results["checks"].append("native batch-header continuation, all long-form controls onscreen, natural filename order, independent PDFium body/Bates/file/date/labels/bookmarks, damaged-file report without consuming a number, unchanged sources and current-document one-step Undo/Redo")


def audit_statistical_formulas(process,main,output,binary,results):
    import math
    import xml.etree.ElementTree as ET
    source=output/"statistical-source.csv"
    formulas=["=STDEV.S(A1:A5)","=AVERAGEA(A1:A5)","=COUNTBLANK(A1:A5)","=CORREL(A1:A5,B1:B5)","=NORM.DIST(A1,0,1,TRUE)","=BETA.INV(0.5,2,2)","=T.DIST.2T(A1,10)","=VAR.S(A1:A5)","=NORM.S.INV(1e-100)","=T.DIST.RT(20,100)","=CHISQ.INV.RT(1e-20,2)","=ERF(8,9)","=F.INV.RT(1e-20,5,8)","=PERCENTILE.EXC(A1:A2,0.5)","=PERCENTILE.EXC(A1:A2,0)"]
    formulas += ["=PV(.1/12,12,-100*A1)","=RATE(12,-100*A1,1000)","=CUMIPMT(.1/12,36,1000*A1,1,12,0)","=IRR(D3:D5)","=XIRR(D3:D5,D6:D8)","=XNPV(0,D3:D5,D6:D8)","=WORKDAY(DATE(2024,12,20),A1,D1:D2)","=NETWORKDAYS(DATE(2024,12,20),DATE(2024,12,31),D1:D2)","=EDATE(DATE(2024,1,31),A1)"]
    formulas += ['=IFNA(NA(),"fallback")','=IFS(A1>2,"large",TRUE,"small")','=SWITCH(A1,1,"one",4,"four","other")','=CHOOSE(2,"first","second")','=MAXIFS(B1:B5,A1:A5,">0")','=MINIFS(B1:B5,A1:A5,">0")','=ERROR.TYPE(1/0)','=TYPE(A4)','=ISFORMULA(C1)','=CELL("address",B3)','=CELL("contents",A1)','=ADDRESS(2,3)','=AND(RAND()>=0,RAND()<1)','=AND(RANDBETWEEN(1,6)>=1,RANDBETWEEN(1,6)<=6)','=OR(TRUE,1/0)','=TYPE(NA())']
    formulas += ['=SUM(OFFSET(A1,0,0,2,1))','=SUM(INDEX(A1:B5,0,2))','=INDIRECT("A"&1)','=SUM(INDIRECT("A1:A2"))','=INDIRECT("R2C1",FALSE)','=XMATCH(6,B1:B5)','=XMATCH(5,B1:B5,1)','=XMATCH(5,B1:B5,-1)','=HLOOKUP(2,A1:B2,2,FALSE)','=SUBTOTAL(9,A1:A5)','=AGGREGATE(9,6,A1:A5)','=ISREF(OFFSET(A1,1,1))','=CELL("address",OFFSET(A1,1,1))','=FORMULATEXT(INDEX(C1:C2,1))','=SUM(INDEX(A1:B5,2,0))','=OFFSET(A1,1,1)']
    dates=["2024-12-25","2025-01-01","-100","0","121","2021-01-01","2022-01-01","2023-01-01"]
    a=["1","2","text","TRUE",""];b=["2","4","6","8","10"]
    with source.open("w",encoding="utf-8",newline="")as file:
        csv.writer(file).writerows([[a[i]if i<len(a)else"",b[i]if i<len(b)else"",formula,dates[i]if i<len(dates)else"","","","",""]for i,formula in enumerate(formulas)])
    original=source.read_bytes()
    def open_file(path):
        command(main,1);choose_file(process,path)
        def state():
            if path.name in text(main) and not modified(main)and u.IsWindowEnabled(main):return(True,None)
            prompt=next((h for h in windows(process.pid)if classname(h)=="#32770"and u.IsWindowEnabled(h)and all(u.GetDlgItem(h,i)for i in(2,6,7))),None)
            return(False,prompt)if prompt else None
        opened,prompt=wait_for(state,"statistics file open/discard",process)
        if not opened:
            click(prompt,7);wait_for(lambda:path.name in text(main) and not modified(main)and u.IsWindowEnabled(main),"statistics file committed open",process)
    open_file(source)
    def save(name):
        path=output/("statistics-"+name+".xlsx")
        save_as(main);choose_file(process,path,format_name="Excel workbook");output_ready(process,main,path,b"PK")
        with zipfile.ZipFile(path)as archive:root=ET.fromstring(archive.read("xl/worksheets/sheet1.xml"))
        ns={"s":"http://schemas.openxmlformats.org/spreadsheetml/2006/main"}
        cells={cell.attrib["r"]:(cell.findtext("s:f",namespaces=ns),cell.findtext("s:v",namespaces=ns),cell.attrib.get("t"))for cell in root.findall(".//s:c",ns)}
        return path,cells
    baseline,cells=save("baseline")
    def value(cells,address,expected):
        assert cells[address][2]in(None,"n"),cells[address]
        assert math.isclose(float(cells[address][1]),expected,rel_tol=2e-9,abs_tol=0.0),(address,cells[address],expected)
    value(cells,"C1",math.sqrt(.5));value(cells,"C2",1.0);value(cells,"C3",1.0);value(cells,"C4",1.0);value(cells,"C5",.8413447460685429);value(cells,"C6",.5);value(cells,"C8",.5);value(cells,"C14",1.5)
    assert cells["C15"][1:]==("#NUM!","e")
    oracle=json.loads((Path(__file__).resolve().parents[1]/"crates/xls42-core/fixtures/independent-distribution-cases.json").read_text())
    expected={case["formula"]:case["expected"]for case in oracle["cases"]}
    for address,formula in [("C9","=NORM.S.INV(1e-100)"),("C10","=T.DIST.RT(20.0,100.0)"),("C11","=CHISQ.INV.RT(1e-20,2.0)"),("C12","=ERF(8.0,9.0)"),("C13","=F.INV.RT(1e-20,5.0,8.0)")]:value(cells,address,expected[formula])
    finance_oracle=json.loads((Path(__file__).resolve().parents[1]/"crates/xls42-core/fixtures/independent-finance-cases.json").read_text())
    finance_expected={c["formula"]:c["expected"]for c in finance_oracle["cases"]}
    def finance(cells,payment,present):
        # PV annuity identity is independent of the application evaluator.
        rate=.1/12;pv=100*payment*(1-(1+rate)**-12)/rate
        value(cells,"C16",pv)
        value(cells,"C17",finance_expected[f"=RATE(12.0,{-100.0*payment},1000.0)"])
        value(cells,"C18",finance_expected[f"=CUMIPMT({rate!r},36.0,{present:.1f},1.0,12.0,0.0)"])
        value(cells,"C19",.1);value(cells,"C20",.1);value(cells,"C21",21.0);value(cells,"C23",7.0)
    finance(cells,1,1000)
    value(cells,"C22",45649.0);value(cells,"C24",45351.0)
    def information(cells,changed=False):
        for address,expected in [("C25","fallback"),("C26","large"if changed else"small"),("C27","four"if changed else"one"),("C28","second"),("C34","$B$3"),("C36","$C$2")]:assert cells[address][1:]==(expected,"str"),(address,cells[address])
        for address,expected in [("C29",4.0),("C30",2.0),("C31",2.0),("C32",4.0),("C35",4.0 if changed else 1.0),("C40",16.0)]:value(cells,address,expected)
        for address in ["C33","C37","C38"]:assert cells[address][1:]==("1","b"),(address,cells[address])
        assert cells["C39"][1:]==("#DIV/0!","e")
    information(cells)
    def references(cells,changed=False,filtered=False):
        for address,expected in [("C41",6 if changed else 3),("C42",30),("C43",4 if changed else 1),("C44",6 if changed else 3),("C45",2),("C46",3),("C47",3),("C48",2),("C49",4),("C50",1 if filtered else 6 if changed else 3),("C51",1 if filtered else 6 if changed else 3),("C55",6),("C56",4)]:value(cells,address,expected)
        assert cells["C52"][1:]==("1","b"),cells["C52"]
        assert cells["C53"][1:]==("$B$2","str"),cells["C53"]
        assert cells["C54"][1:]==("=STDEV.S(A1:A5)","str"),cells["C54"]
    references(cells)
    fill_prompt(process,main,25,"Range (1-based)",["1","1","1","1"])
    edit=u.GetDlgItem(main,101);replace_editor_text(edit,"4")
    _,changed=save("changed")
    value(changed,"C1",math.sqrt(2));value(changed,"C2",1.75);value(changed,"C4",-1.0);value(changed,"C5",.9999683287581669);value(changed,"C8",2.0);value(changed,"C14",3.0)
    finance(changed,4,4000)
    information(changed,True)
    references(changed,True)
    value(changed,"C22",45653.0);value(changed,"C24",45443.0)
    command(main,4);_,undone=save("undo")
    assert all(undone["C"+str(i+1)]==cells["C"+str(i+1)]for i in range(len(formulas)))
    command(main,5);_,redone=save("redo")
    assert all(redone["C"+str(i+1)]==changed["C"+str(i+1)]for i in range(len(formulas)))
    replace_editor_text(edit,"9");open_file(baseline);_,reopened=save("reopened")
    assert all(reopened["C"+str(i+1)]==cells["C"+str(i+1)]for i in range(len(formulas)))
    fill_prompt(process,main,25,"Range (1-based)",["1","1","5","2"])
    fill_prompt(process,main,63,"Filter selection (first row is header)",["1","1"])
    _,filtered=save("filtered");references(filtered,filtered=True)
    command(main,4);_,filter_undo=save("filter-undo");references(filter_undo)
    command(main,5);_,filter_redo=save("filter-redo");references(filter_redo,filtered=True)
    ods=output/"statistics-filtered.ods";save_as(main);choose_file(process,ods,format_name="OpenDocument spreadsheet");output_ready(process,main,ods,b"PK")
    with zipfile.ZipFile(ods)as archive:root=ET.fromstring(archive.read("content.xml"))
    ods_ns={"t":"urn:oasis:names:tc:opendocument:xmlns:table:1.0"}
    condition=root.find(".//t:filter-condition",ods_ns);assert condition is not None
    assert condition.attrib["{"+ods_ns["t"]+"}operator"]=="contains"and condition.attrib["{"+ods_ns["t"]+"}value"]=="1"
    open_file(baseline);open_file(ods);_,ods_reopened=save("ods-reopened");references(ods_reopened,filtered=True)
    def without_project(path):
        target=output/("external-"+path.name)
        with zipfile.ZipFile(path)as source_zip,zipfile.ZipFile(target,"w")as target_zip:
            for item in source_zip.infolist():
                if item.filename!="xls42/project.json":target_zip.writestr(item,source_zip.read(item.filename))
        return target
    external=without_project(baseline);external_original=external.read_bytes();open_file(external)
    fill_prompt(process,main,25,"Range (1-based)",["1","1","1","1"]);replace_editor_text(u.GetDlgItem(main,101),"4")
    external_changed,ext_cells=save("external-changed");references(ext_cells,True);information(ext_cells,True);finance(ext_cells,4,4000)
    with zipfile.ZipFile(external_changed)as archive:assert"xls42/project.json"not in archive.namelist()
    command(main,4);_,ext_undo=save("external-undo");assert all(ext_undo["C"+str(i+1)]==cells["C"+str(i+1)]for i in range(len(formulas)))
    command(main,5);_,ext_redo=save("external-redo");assert all(ext_redo["C"+str(i+1)]==ext_cells["C"+str(i+1)]for i in range(len(formulas)))
    assert external.read_bytes()==external_original
    external_ods=without_project(ods);external_ods_original=external_ods.read_bytes();open_file(external_ods)
    fill_prompt(process,main,25,"Range (1-based)",["1","1","1","1"]);replace_editor_text(u.GetDlgItem(main,101),"4")
    ods_saved=output/"statistics-external-edited.ods";save_as(main);choose_file(process,ods_saved,format_name="OpenDocument spreadsheet");output_ready(process,main,ods_saved,b"PK")
    with zipfile.ZipFile(ods_saved)as archive:
        assert"xls42/project.json"not in archive.namelist();root=ET.fromstring(archive.read("content.xml"))
    office="urn:oasis:names:tc:opendocument:xmlns:office:1.0";table="urn:oasis:names:tc:opendocument:xmlns:table:1.0";cache={}
    for row_index,row in enumerate(root.findall(".//{"+table+"}table-row")):
        column=0
        for cell in row:
            repeat=int(cell.attrib.get("{"+table+"}number-columns-repeated",1))
            if column<=2<column+repeat:cache[row_index+1]=cell
            column+=repeat
    for row,expected in [(41,"6"),(43,"4"),(50,"4"),(51,"4")]:assert cache[row].attrib.get("{"+office+"}value")==expected,(row,cache[row].attrib)
    assert cache[52].attrib.get("{"+office+"}boolean-value")=="true"
    assert cache[53].attrib.get("{"+office+"}string-value")=="$B$2"
    assert external_ods.read_bytes()==external_ods_original
    assert source.read_bytes()==original
    results["checks"].append("date entry and calendar/annuity/cash-flow calculations, statistical range/reference typing, distributions and 1e-100 literals, small-tail quantiles against an independent oracle, typed XLSX caches, computed references/lookup and filter-aware summaries, native filter/history and standard ODS output/reopen, external XLSX/ODS typed cache refresh without private snapshots, input recalculation, complete Undo/Redo and dirty/discard/reopen")


def audit_array_formulas(process,main,binary,output,results):
    import math
    import xml.etree.ElementTree as ET
    source=output/"array-source.csv";data=[[""]*16 for _ in range(20)]
    for r,n in enumerate(["3","1","2"]):data[r][0]=n
    for r,c,value in [(0,2,'=SORT(A1:A3)'),(0,3,'=SEQUENCE(2,3)'),(4,3,'=C2*10'),(0,7,'=TRANSPOSE(A1:A3)'),(2,7,'x'),(1,7,'=SEQUENCE(2)'),(1,9,'=IF(A1:A3>1,"y","n")'),(1,10,'=IFERROR(1/(A1:A3-1),"e")'),(1,11,'=LEN(A1:A3)&"!"'),(8,0,'=LINEST({3;5;8;10;13},{1;2;3;4;5},TRUE,TRUE)'),(8,3,'=TEXTSPLIT("αXβxγ;δ",{"x","XX"},";",FALSE,1,99)'),(8,7,'=REGEXEXTRACT("a12b34","[0-9]+",1)'),(8,9,'=REGEXEXTRACT("Ж12","(Ж)([0-9]+)",2)'),(8,13,'=REGEXREPLACE("a1b2","([a-z])([0-9])","$2$1")'),(9,13,'=FIXED(1234.567,-2,TRUE)'),(10,13,'=ROMAN(1999)'),(11,13,'=ARABIC("-iv")'),(12,13,'=TREND({3;5;8;10;13},{1;2;3;4;5},6)'),(13,13,'=TEXT(7,"0000")')]:data[r][c]=value
    with source.open("w",encoding="utf-8",newline="")as file:csv.writer(file).writerows(data)
    original=source.read_bytes()
    def open_file(path):
        command(main,1);choose_file(process,path)
        def opened():
            if path.name in text(main) and not modified(main)and u.IsWindowEnabled(main):return True
            prompt=next((h for h in windows(process.pid)if classname(h)=="#32770"and u.IsWindowEnabled(h)and all(u.GetDlgItem(h,i)for i in(2,6,7))),None)
            if prompt:click(prompt,7)
            return None
        wait_for(opened,"array source open/discard",process)
    shared_strings=[]
    def save(name):
        nonlocal shared_strings
        path=output/("arrays-"+name+".xlsx");save_as(main);choose_file(process,path,format_name="Excel workbook");output_ready(process,main,path,b"PK")
        with zipfile.ZipFile(path)as archive:
            root=ET.fromstring(archive.read("xl/worksheets/sheet1.xml"));assert"xl/metadata.xml"in archive.namelist()
            shared_strings=["".join(n.itertext())for n in ET.fromstring(archive.read("xl/sharedStrings.xml"))]if"xl/sharedStrings.xml"in archive.namelist()else[]
        ns={"s":"http://schemas.openxmlformats.org/spreadsheetml/2006/main"};cells={cell.attrib["r"]:cell for cell in root.findall(".//s:c",ns)}
        return path,cells,ns
    def cell_value(cells,ns,address):
        cell=cells[address];value=cell.findtext("s:v",namespaces=ns)
        if cell.attrib.get("t")=="inlineStr":
            inline=cell.find("s:is",ns);assert inline is not None
            return"".join(node.text or""for node in inline.findall("s:t",ns)+inline.findall("s:r/s:t",ns))
        return shared_strings[int(value)]if cell.attrib.get("t")=="s"else value
    def value(cells,ns,address,expected):
        cell=cells[address];assert cell_value(cells,ns,address)==expected,(address,ET.tostring(cell,encoding="unicode"),expected)
    def baseline_values(cells,ns):
        for address,wanted in [("C1","1"),("C2","2"),("C3","3"),("D1","1"),("E1","2"),("F1","3"),("D2","4"),("E2","5"),("F2","6"),("D5","20"),("H1","3"),("I1","1"),("J1","2"),("H2","#SPILL!"),("J2","n"),("K2","e"),("L2","1!")]:value(cells,ns,address,wanted)
        assert cells["H2"].attrib.get("t")=="e"
        for address,wanted in [("D9","α"),("E9","β"),("F9","γ"),("D10","δ"),("E10","99"),("F10","99"),("H9","12"),("H10","34"),("J9","Ж"),("K9","12"),("N9","1a2b"),("N10","1200"),("N11","MCMXCIX"),("N12","-4"),("N14","0007")]:value(cells,ns,address,wanted)
        for address,wanted in [("A9",2.5),("B9",0.3),("N13",15.3)]:
            actual=float(cells[address].findtext("s:v",namespaces=ns));assert math.isclose(actual,wanted,rel_tol=1e-12,abs_tol=1e-12),(address,actual,wanted)
        for address,span in [("C1","C1:C3"),("D1","D1:F2"),("H1","H1:J1"),("A9","A9:B13"),("D9","D9:F10"),("H9","H9:H10"),("J9","J9:K9")]:
            cell=cells[address];formula=cell.find("s:f",ns);assert cell.attrib.get("cm")=="1"and formula.attrib.get("t")=="array"and formula.attrib.get("ref")==span,(address,cell.attrib,formula.attrib)
        assert cells["C2"].find("s:f",ns)is None
    open_file(source);baseline,cells,ns=save("baseline");baseline_values(cells,ns)
    grid=u.GetDlgItem(main,102);assert classname(grid)=="Off42VariableGrid";capture_window(grid,output/"XLS42-arrays.bmp")
    fill_prompt(process,main,25,"Range (1-based)",["9","1","9","2"]);command(main,39)
    wait_for(lambda:clipboard_text()=="2.5\t0.3","formatted general clipboard values",process)
    fill_prompt(process,main,25,"Range (1-based)",["2","3","2","3"])
    editor=u.GetDlgItem(main,101);wait_for(lambda:text(editor)=="","spill child retains an empty input",process)
    replace_editor_text(editor,"blocked");_,blocked,ns=save("blocked");value(blocked,ns,"C1","#SPILL!");assert blocked["C1"].attrib.get("t")=="e"
    value(blocked,ns,"C2","blocked")
    command(main,4);_,undone,ns=save("undo");baseline_values(undone,ns);assert text(editor)==""
    command(main,5);_,redone,ns=save("redo");value(redone,ns,"C1","#SPILL!");assert text(editor)=="blocked"
    command(main,4)
    ods=output/"arrays-native.ods";save_as(main);choose_file(process,ods,format_name="OpenDocument spreadsheet");output_ready(process,main,ods,b"PK")
    with zipfile.ZipFile(ods)as archive:root=ET.fromstring(archive.read("content.xml"))
    table="urn:oasis:names:tc:opendocument:xmlns:table:1.0";office="urn:oasis:names:tc:opendocument:xmlns:office:1.0";row=root.find(".//{"+table+"}table-row");column=0;anchors={}
    for cell in row:
        repeat=int(cell.attrib.get("{"+table+"}number-columns-repeated",1));anchors[column]=cell;column+=repeat
    assert anchors[2].attrib["{"+table+"}number-matrix-rows-spanned"]=="3"
    assert anchors[3].attrib["{"+table+"}number-matrix-columns-spanned"]=="3"
    open_file(baseline);_,reopened,ns=save("reopened");baseline_values(reopened,ns)
    open_file(ods);_,ods_reopened,ns=save("ods-reopened");baseline_values(ods_reopened,ns)
    def strip_private(path,name):
        destination=output/name
        with zipfile.ZipFile(path)as archive,zipfile.ZipFile(destination,"w",compression=zipfile.ZIP_DEFLATED)as target:
            for item in archive.infolist():
                if item.filename=="xls42/project.json":continue
                data=archive.read(item.filename)
                if item.filename in("[Content_Types].xml","META-INF/manifest.xml"):
                    root=ET.fromstring(data)
                    for child in list(root):
                        if any(key.split("}")[-1]in("PartName","full-path")and value.lstrip("/")=="xls42/project.json"for key,value in child.attrib.items()):root.remove(child)
                    data=ET.tostring(root,encoding="utf-8",xml_declaration=True)
                target.writestr(item,data)
        return destination
    external_xlsx=strip_private(baseline,"arrays-external.xlsx");external_ods=strip_private(ods,"arrays-external.ods")
    external_sources={path:path.read_bytes()for path in(external_xlsx,external_ods)}
    open_file(external_xlsx);_,external_base,ns=save("external-baseline");baseline_values(external_base,ns)
    fill_prompt(process,main,25,"Range (1-based)",["1","4","1","4"]);editor=u.GetDlgItem(main,101)
    wait_for(lambda:text(editor)=="=SEQUENCE(2,3)","standard external array anchor formula",process)
    replace_editor_text(editor,"=SEQUENCE(3,2)");resized_path,resized,ns=save("external-resized")
    def resized_values(cells,ns):
        for address,wanted in[("D1","1"),("E1","2"),("D2","3"),("E2","4"),("D3","5"),("E3","6")]:value(cells,ns,address,wanted)
        assert all(address not in cells or cell_value(cells,ns,address)in(None,"")for address in("F1","F2"))
        assert cells["D1"].find("s:f",ns).attrib["ref"]=="D1:E3"
    resized_values(resized,ns)
    command(main,4);_,external_undo,ns=save("external-undo");baseline_values(external_undo,ns)
    command(main,5);_,external_redo,ns=save("external-redo");resized_values(external_redo,ns)
    fill_prompt(process,main,25,"Range (1-based)",["2","4","2","4"]);wait_for(lambda:text(editor)=="","external spill child empty source",process)
    replace_editor_text(editor,"stop");_,external_blocked,ns=save("external-blocked");value(external_blocked,ns,"D1","#SPILL!");value(external_blocked,ns,"D2","stop")
    assert all(address not in external_blocked or cell_value(external_blocked,ns,address)in(None,"")for address in("E1","E2","D3","E3"))
    command(main,4);_,external_unblock,ns=save("external-unblock");resized_values(external_unblock,ns)
    open_file(resized_path);_,external_reopened,ns=save("external-reopened");resized_values(external_reopened,ns)
    with zipfile.ZipFile(resized_path)as archive:assert"xls42/project.json"not in archive.namelist()
    def save_external_ods(name):
        path=output/("arrays-"+name+".ods");save_as(main);choose_file(process,path,format_name="OpenDocument spreadsheet");output_ready(process,main,path,b"PK")
        with zipfile.ZipFile(path)as archive:
            assert"xls42/project.json"not in archive.namelist();root=ET.fromstring(archive.read("content.xml"))
        values={};ranges={};row=0
        for node in root.findall(".//{"+table+"}table-row"):
            count=int(node.attrib.get("{"+table+"}number-rows-repeated",1));col=0
            for cell in node:
                repeat=int(cell.attrib.get("{"+table+"}number-columns-repeated",1))
                cached=next((cell.attrib["{"+office+"}"+key]for key in("value","string-value","boolean-value")if"{"+office+"}"+key in cell.attrib),"\n".join("".join(paragraph.itertext())for paragraph in cell.findall("{urn:oasis:names:tc:opendocument:xmlns:text:1.0}p")))
                for r in range(row,row+count):
                    for c in range(col,col+repeat):values[chr(65+c)+str(r+1)]=cached
                if"{"+table+"}formula"in cell.attrib:ranges[chr(65+col)+str(row+1)]=(int(cell.attrib.get("{"+table+"}number-matrix-rows-spanned",1)),int(cell.attrib.get("{"+table+"}number-matrix-columns-spanned",1)))
                col+=repeat
            row+=count
        return path,values,ranges
    open_file(external_ods);_,od_base,od_ranges=save_external_ods("external-ods-baseline");assert od_base["C2"]=="2"and od_base["F2"]=="6"and od_ranges["D1"]==(2,3)
    fill_prompt(process,main,25,"Range (1-based)",["1","4","1","4"]);wait_for(lambda:text(editor)=="=SEQUENCE(2,3)","external ODS array anchor",process);replace_editor_text(editor,"=SEQUENCE(3,2)")
    ods_resized,od_resized,od_ranges=save_external_ods("external-ods-resized");assert od_ranges["D1"]==(3,2)
    for address,wanted in[("D1","1"),("E1","2"),("D2","3"),("E2","4"),("D3","5"),("E3","6"),("F1",""),("F2","")]:assert od_resized.get(address,"")==wanted,(address,od_resized.get(address),wanted)
    command(main,4);_,od_undo,od_ranges=save_external_ods("external-ods-undo");assert od_ranges["D1"]==(2,3)and od_undo["F2"]=="6"
    command(main,5);_,od_redo,od_ranges=save_external_ods("external-ods-redo");assert od_ranges["D1"]==(3,2)and od_redo["E3"]=="6"
    fill_prompt(process,main,25,"Range (1-based)",["2","4","2","4"]);wait_for(lambda:text(editor)=="","external ODS spill child empty source",process);replace_editor_text(editor,"stop")
    _,od_blocked,_=save_external_ods("external-ods-blocked");assert od_blocked["D1"]=="#SPILL!"and od_blocked["D2"]=="stop"
    assert all(not od_blocked.get(address)for address in("E1","E2","D3","E3"))
    command(main,4);_,od_unblock,_=save_external_ods("external-ods-unblock");assert od_unblock["E3"]=="6"and text(editor)==""
    open_file(ods_resized);_,od_reopened,od_ranges=save_external_ods("external-ods-reopened");assert od_reopened["E3"]=="6"and od_ranges["D1"]==(3,2)
    assert all(path.read_bytes()==before for path,before in external_sources.items())
    assert source.read_bytes()==original
    results["checks"].append("dynamic arrays render/spill with empty child inputs, rounded General/clipboard text with full-precision numeric file caches, independent XLSX typed values/array ranges/metadata and ODS matrix spans, conflict errors, complete one-step Undo/Redo, saved/reopened results, standard external XLSX/ODS without private snapshots, resize/cache cleanup/blocking with complete Undo/Redo/reopening and unchanged sources")


def audit_bundled_ocr(process,main,binary,output,results):
    fixture=Path(__file__).resolve().parent.parent/'crates/win42/fixtures/ocr-english.png'
    original=fixture.read_bytes()
    dll=binary.parent/'pdfium.dll'
    def status():return ' '.join(text(h)for h in windows(process.pid,main))
    def open_pdf(path):
        command(main,1);choose_file(process,path)
        def state():
            if path.name in text(main) and not modified(main) and u.IsWindowEnabled(main):return (True,None)
            prompt=next((h for h in windows(process.pid)if classname(h)=='#32770'and u.IsWindowEnabled(h)and all(u.GetDlgItem(h,i)for i in(2,6,7))),None)
            return (False,prompt)if prompt else None
        opened,prompt=wait_for(state,'OCR source open/discard',process)
        if not opened:
            click(prompt,7);wait_for(lambda:path.name in text(main) and not modified(main)and u.IsWindowEnabled(main),'OCR PDF opened',process)
    is_pdf=binary.stem.lower()=='pdf42'
    if is_pdf:
        width,height,rgba=png_pixels(fixture)
        rgb=b''.join(rgba[i:i+3]for i in range(0,len(rgba),4));image=zlib.compress(rgb)
        body=b'q 600 0 0 160 10 20 cm /Image Do Q\n'
        objects=[b'<< /Type /Catalog /Pages 2 0 R >>',b'<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>']
        for rotation in(0,90):
            objects.append(f'<< /Type /Page /Parent 2 0 R /MediaBox [10 20 610 180] /CropBox [20 30 600 170] /Rotate {rotation} /Resources << /XObject << /Image 5 0 R >> >> /Contents 6 0 R >>'.encode())
        objects.extend([f'<< /Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {len(image)} >>\nstream\n'.encode()+image+b'\nendstream',f'<< /Length {len(body)} >>\nstream\n'.encode()+body+b'endstream'])
        data=bytearray(b'%PDF-1.4\n');offsets=[0]
        for number,obj in enumerate(objects,1):offsets.append(len(data));data.extend(f'{number} 0 obj\n'.encode()+obj+b'\nendobj\n')
        xref=len(data);data.extend(f'xref\n0 {len(offsets)}\n0000000000 65535 f \n'.encode())
        for offset in offsets[1:]:data.extend(f'{offset:010d} 00000 n \n'.encode())
        data.extend(f'trailer\n<< /Root 1 0 R /Size {len(offsets)} >>\nstartxref\n{xref}\n%%EOF\n'.encode())
        source=output/'ocr-image-source.pdf';source.write_bytes(data);before_source=source.read_bytes();open_pdf(source)
    else:
        command(main,20);choose_file(process,fixture)
        wait_for(lambda:status().startswith('2 pages |')or'2 pages |'in status(),'OCR image imported as second page',process)
    def save(name):
        path=output/f'{binary.stem}-ocr-{name}.pdf'
        if is_pdf:save_as(main)
        else:command(main,21)
        choose_file(process,path,format_name='PDF document'if is_pdf else None);output_ready(process,main,path,b'%PDF-');return path
    baseline=save('baseline');assert '1234567890'not in pdf_text(dll,baseline)
    if is_pdf:
        caption=text(main);command(main,114);dialog=modal(process,title='Recognize PDF Text',native_class='Suite42InputDialog');click(dialog,2)
        wait_for(lambda:u.IsWindowEnabled(main),'OCR settings cancelled',process);assert text(main)==caption
        fill_prompt(process,main,114,'Recognize PDF Text',['2','eng','180'])
        wait_for(lambda:'Text recognized on 1 of 1 pages'in status(),'PDF real OCR completed',process,timeout=90)
    else:
        fill_prompt(process,main,38,'Built-in OCR (offline; up to 3 languages)',['en-US','2','2'])
        wait_for(lambda:'Recognition complete'in status(),'scan real OCR completed',process,timeout=90)
    recognized=save('recognized');pages=pdf_text(dll,recognized,by_page=True)
    assert len(pages)==2 and '1234567890'not in pages[0],pages
    assert 'offline text recognition'in pages[1]and'1234567890'in pages[1],pages
    for i in range(2):assert pdf_pixels(dll,baseline,i)==pdf_pixels(dll,recognized,i),(binary.stem,i)
    command(main,4);undone=save('undo');assert '1234567890'not in pdf_text(dll,undone)
    command(main,5);redone=save('redo');assert pdf_text(dll,redone,by_page=True)==pages
    if is_pdf:
        open_pdf(redone)
        fill_prompt(process,main,114,'Recognize PDF Text',['2','eng','180'])
        wait_for(lambda:'Text recognized on 1 of 1 pages'in status(),'reopened PDF re-recognition',process,timeout=90)
        replaced=save('replaced');assert pdf_text(dll,replaced,by_page=True)==pages
        assert pdf_pixels(dll,replaced,1)==pdf_pixels(dll,baseline,1)
        open_pdf(source)
        fill_prompt(process,main,114,'Recognize PDF Text',['1-2','eng','300'])
        command(main,115)
        wait_for(lambda:'recognition cancelled'in status().lower(),'PDF OCR cancellation',process)
        cancelled=save('cancelled');assert '1234567890'not in pdf_text(dll,cancelled)
        assert source.read_bytes()==before_source
    else:
        project=output/'ocr-scan.scn42';save_as(main);choose_file(process,project);output_ready(process,main,project,b'SCN42')
        command(main,1);choose_file(process,project);wait_for(lambda:project.name in text(main)and u.IsWindowEnabled(main),'OCR scan reopened',process)
        reopened=save('reopened');assert pdf_text(dll,reopened,by_page=True)==pages
        audit_scan_pdf_options(process, main, output, results, dll, project, pages)
    assert fixture.read_bytes()==original
    results['checks'].append('bundled static OCR recognizes real image pixels offline through native settings; selected page only, independent PDFium text/exact pixels, one-step Undo/Redo and saved reopen'+('; PDF crop/rotation retained, own layer replaced without duplicate text, settings and worker Cancel leave no OCR'if is_pdf else '; project retains recognized text'))


def audit_scan_pdf_options(process, main, output, results, dll, project, original_text):
    original = project.read_bytes()
    listing = u.GetDlgItem(main, 100)
    u.SendMessageW(listing, 0x186, 1, 0)
    command(main, 100 | (1 << 16))
    fill_prompt(process, main, 26, "Physical page resolution (default 150 DPI)", ["600", "300"])

    def saved(name):
        path = output / f"scan-pdf-options-{name}.pdf"
        command(main, 21)
        choose_file(process, path)
        output_ready(process, main, path, b"%PDF-")
        return path

    lossless = saved("lossless")
    baseline = pdf_image_layout(dll, lossless)
    assert baseline[1][1] == [(1200, 320)]
    assert pdf_text(dll, lossless, by_page=True) == original_text
    fill_prompt(process, main, 36, "Export quality and compression", ["90", "1", "Balanced (200 dpi)", "No"])
    compact = saved("image-only")
    actual = pdf_image_layout(dll, compact)
    assert [page[0] for page in actual] == [page[0] for page in baseline]
    assert actual[1][1] == [(400, 213)], actual
    assert pdf_text(dll, compact, by_page=True) == ["", ""]
    assert b"/DCTDecode" in compact.read_bytes()
    audit_scan_image_batch(process, main, output, results, baseline)
    fill_prompt(process, main, 36, "Export quality and compression", ["90", "1", "Balanced (200 dpi)", "Yes"])
    prefix = output / "scan-pages.pdf"
    command(main, 40)
    choose_file(process, prefix)
    targets = [output / f"scan-pages-{index:03}.pdf" for index in (1, 2)]
    for index, path in enumerate(targets):
        output_ready(process, main, path, b"%PDF-")
        assert pdf_image_layout(dll, path) == [actual[index]]
        assert pdf_text(dll, path, by_page=True) == [original_text[index]]
    published = [path.read_bytes() for path in targets]
    assert not prefix.exists()
    command(main, 40)
    choose_file(process, prefix)
    warning = wait_for(lambda: next((h for h in windows(process.pid) if classname(h) == "#32770"
        and "PDF export destination exists" in " ".join(text(child) for child in windows_for_dialog(h))), None),
        "split PDF destination collision rejected", process)
    click(warning, 1)
    wait_for(lambda: not u.IsWindowVisible(warning) and u.IsWindowEnabled(main), "collision dialog closed", process)
    assert [path.read_bytes() for path in targets] == published
    command(main, 4)
    wait_for(lambda: u.IsWindowEnabled(main) and not modified(main), "export left only the DPI edit in history", process)
    assert project.read_bytes() == original
    results["checks"].append("SCN42 PDF preset, physical page dimensions with independently checked raster DPI, searchable toggle, separate searchable page files, no clobber, and export leaves project history untouched")
    audit_scan_history(process, main, output, results, lossless, targets)
    audit_scan_export_naming(process, main, output, results)


def audit_scan_export_naming(process, main, output, results):
    settings = output / "scan-audit-settings" / "off42" / "Scan Export Naming.json"
    fill_prompt(process, main, 44, "File Name", ["Batch YYYY-MM-DD {n} {title}"])
    original = json.loads(settings.read_text(encoding="utf-8"))
    assert original["template"] == "Batch YYYY-MM-DD {n} {title}"
    caption = text(main)
    listing = u.GetDlgItem(main, 100)
    u.SendMessageW(listing, 0x186, 1, 0)
    command(main, 100 | (1 << 16))

    def pattern(number):
        return re.compile(rf"Batch \d{{4}}-\d{{2}}-\d{{2}} {number:03} [^<>:\"/\\|?*]+")

    command(main, 31)
    picker = choose_file(process, None, expected_name=pattern(original["next"]))
    wait_for(lambda: not u.IsWindow(picker) and u.IsWindowEnabled(main), "scan export name picker cancelled", process)
    assert json.loads(settings.read_text(encoding="utf-8")) == original
    command(main, 31)
    target = output / "scan-naming-overridden.png"
    choose_file(process, target, expected_name=pattern(original["next"]))
    output_ready(process, main, target, b"\x89PNG\r\n\x1a\n")
    assert json.loads(settings.read_text(encoding="utf-8")) == {
        "template": original["template"], "next": original["next"] + 1,
    }
    command(main, 31)
    picker = choose_file(process, None, expected_name=pattern(original["next"] + 1))
    wait_for(lambda: not u.IsWindow(picker) and u.IsWindowEnabled(main), "next filename suggestion cancelled", process)
    assert text(main) == caption
    results["checks"].append("SCN42 local filename template expands date, counter and OCR line in the normal Save picker, accepts manual override, advances only after successful export and preserves the project")


def audit_scan_image_batch(process, main, output, results, baseline):
    before = text(main)
    fixture = Path(__file__).resolve().parent.parent / "crates/win42/fixtures/ocr-english.png"

    def export(prefix, format):
        fill_prompt(process, main, 43, "Export Pages as Images", [format])
        choose_file(process, prefix)

    records = []
    for format, extension, magic in (("PNG", "png", b"\x89PNG\r\n\x1a\n"),
                                     ("JPEG", "jpg", b"\xff\xd8")):
        prefix = output / f"scan-image-batch.{extension}"
        export(prefix, format)
        for i in range(2):
            path = output / f"scan-image-batch-{i + 1:03}.{extension}"
            output_ready(process, main, path, magic)
            records.append(path)
            data = path.read_bytes()
            (expected_width, expected_height), = baseline[i][1]
            if format == "PNG":
                assert png_pixels(path)[:2] == (expected_width, expected_height)
                if i == 1:
                    assert png_pixels(path) == png_pixels(fixture)
                    x, y, unit = struct.unpack_from(">IIB", data, data.index(b"pHYs") + 4)
                    assert unit == 1 and (round(x * 0.0254), round(y * 0.0254)) == (600, 300)
            else:
                assert struct.unpack_from(">HH", data, data.index(b"\xff\xc0") + 5) == (expected_height, expected_width)
                if i == 1:
                    density = data.index(b"JFIF\x00") + 7
                    assert struct.unpack_from(">BHH", data, density) == (1, 600, 300)
        assert not prefix.exists()
    blocked = output / "scan-image-blocked-002.png"
    blocked.write_bytes(b"occupied")
    export(output / "scan-image-blocked.png", "PNG")
    warning = wait_for(lambda: next((h for h in windows(process.pid) if classname(h) == "#32770"
        and "Scan image export destination exists" in " ".join(text(child) for child in windows_for_dialog(h))), None),
        "scan image batch collision rejected", process)
    click(warning, 1)
    wait_for(lambda: not u.IsWindowVisible(warning) and u.IsWindowEnabled(main), "image collision dialog closed", process)
    assert not (output / "scan-image-blocked-001.png").exists() and blocked.read_bytes() == b"occupied"
    history = output / "scan-audit-settings" / "off42" / "Scan History.json"
    entries = {Path(entry["path"]).name: entry for entry in json.loads(history.read_text(encoding="utf-8"))}
    assert all(entries[path.name]["pages"] == 1 and entries[path.name]["bytes"] == path.stat().st_size for path in records)
    assert blocked.name not in entries and text(main) == before
    results["checks"].append("SCN42 bulk PNG/JPEG native export, ordered files with original pixels/dimensions and unequal DPI, no partial output on conflict, history and unchanged project")


def audit_scan_history(process, main, output, results, lossless, targets):
    history_file = output / "scan-audit-settings" / "off42" / "Scan History.json"
    keep = {path: path.read_bytes() for path in [lossless, *targets]}

    def entries():
        return {Path(entry["path"]).name: entry for entry in json.loads(history_file.read_text(encoding="utf-8"))}

    records = entries()
    for path, pages in [(lossless, 2), *((path, 1) for path in targets)]:
        entry = records[path.name]
        assert entry["pages"] == pages and entry["bytes"] == len(keep[path])
    assert "scan-pages.pdf" not in records
    original_caption = text(main)
    command(main, 41)
    dialog = modal(process, title="Scan History", native_class="Suite42InputDialog")
    assert targets[0].name in text(u.GetDlgItem(dialog, 100))
    assert text(u.GetDlgItem(dialog, 101)) == "Open in New Window"
    click(dialog, 1)
    pid = wait_for(lambda: next(iter(child_processes(process.pid, "SCN42.exe")), None), "history opens a new SCN42 process", process)
    child = OwnedChildProcess(pid)
    try:
        window = modal(child, native_class="Suite42Native")
        def imported_single_page():
            for handle in windows(child.pid, window):
                fields = text(handle).split(" · ", 1)[0].split(" | ")
                if fields[0] == "1 pages" and "PDF pages imported" in fields:
                    return True
            return False

        wait_for(imported_single_page,
                 "single page reopened from scan history", child)
        assert text(main) == original_caption and u.IsWindowEnabled(main)
    finally:
        if child.poll() is None:
            child.terminate()
            child.wait(timeout=5)
        child.close_handle()
    command(main, 41)
    dialog = modal(process, title="Scan History", native_class="Suite42InputDialog")
    set_text(u.GetDlgItem(dialog, 101), "Remove from History")
    click(dialog, 1)
    wait_for(lambda: u.IsWindowEnabled(main) and targets[0].name not in entries(), "one history entry removed", process)
    command(main, 42)
    confirm = modal(process, title="Clear Scan History", native_class="#32770")
    click(confirm, 7)
    wait_for(lambda: u.IsWindowEnabled(main) and not u.IsWindow(confirm), "clear history declined", process)
    assert targets[1].name in entries()
    command(main, 42)
    confirm = modal(process, title="Clear Scan History", native_class="#32770")
    click(confirm, 6)
    wait_for(lambda: u.IsWindowEnabled(main) and not entries(), "history cleared", process)
    assert all(path.read_bytes() == payload for path, payload in keep.items())
    results["checks"].append("SCN42 history records actual PDF outputs and page counts, reopens one in an independent window, removes one and clears all records without touching any exported bytes")


def audit_smart_lasso(process, main, output, results):
    source = output / "smart-lasso-source.png"
    target = [32 <= x < 96 and 32 <= y < 96 for y in range(128) for x in range(128)]
    original_pixels = b"".join(bytes([20, 20, 20, 255] if inside else [240, 240, 240, 255]) for inside in target)
    write_png(source, 128, 128, original_pixels)
    original = source.read_bytes()
    open_fixture(process, main, source)
    u.SendMessageW(main, WM_COMMAND, 13, 0)  # 80% zoom from Fit to Window.
    u.SendMessageW(main, WM_COMMAND, 50, 0)
    canvas = wait_for(lambda: next((h for h in windows(process.pid, main)
        if classname(h) == "Suite42Canvas" and u.IsWindowVisible(h)), None),
        "smart lasso canvas visible", process)
    rect = w.RECT()
    assert u.GetClientRect(canvas, c.byref(rect))
    scale = 0.8

    def point(x, y):
        px = round((rect.right - 128 * scale) / 2 + x * scale)
        py = round((rect.bottom - 128 * scale) / 2 + y * scale)
        return (py << 16) | px

    def send(message, x, y):
        u.SendMessageW(canvas, message, 1 if message != 0x202 else 0, point(x, y))

    send(0x201, 25, 25)
    send(0x200, 103, 25)
    u.SendMessageW(canvas, 0x100, 27, 0)
    assert u.GetMenuState(window_menu(main), 51, 0) & 3
    send(0x201, 25, 25)
    send(0x200, 103, 25)
    send(0x200, 103, 103)
    u.SendMessageW(canvas, 0x200, 0, point(49, 42))  # Stale move generated during pointer capture.
    send(0x200, 25, 103)
    u.RedrawWindow.argtypes = [w.HWND, c.c_void_p, c.c_void_p, w.UINT]
    u.RedrawWindow(canvas, None, None, 0x101)
    capture_window(main, output / "IMG42-smart-lasso-drag.bmp")
    send(0x202, 25, 25)
    assert not modified(main)
    command(main, 51)
    selected_path = output / "smart-lasso-selected.png"
    choose_file(process, selected_path, format_name="PNG image")
    output_ready(process, main, selected_path, b"\x89PNG\r\n\x1a\n")
    width, height, selected = png_pixels(selected_path)
    assert (width, height) == (128, 128)
    actual = [alpha == 255 for alpha in selected[3::4]]
    intersection = sum(a and b for a, b in zip(actual, target))
    union = sum(a or b for a, b in zip(actual, target))
    assert intersection / union > 0.93, (intersection, union)
    expected_selected = b"".join(original_pixels[i * 4:i * 4 + 4] if inside else b"\0" * 4
                                 for i, inside in enumerate(actual))
    assert selected == expected_selected

    def saved(suffix):
        path = output / f"smart-lasso-{suffix}.png"
        save_as(main)
        choose_file(process, path, format_name="PNG image")
        output_ready(process, main, path, b"\x89PNG\r\n\x1a\n")
        return path

    command(main, 35)
    removed = saved("removed")
    expected_removed = b"".join(b"\0" * 4 if inside else original_pixels[i * 4:i * 4 + 4]
                                for i, inside in enumerate(actual))
    assert png_pixels(removed) == (128, 128, expected_removed)
    command(main, 4)
    assert png_pixels(saved("undo")) == (128, 128, original_pixels)
    command(main, 5)
    assert png_pixels(saved("redo")) == (128, 128, expected_removed)
    open_fixture(process, main, removed)
    assert png_pixels(saved("reopened")) == (128, 128, expected_removed)
    assert source.read_bytes() == original
    results["checks"].append("IMG42 native Smart Lasso drag and Escape, edge-snapped PNG selection with measured alpha overlap, ordinary File export, complementary delete pixels, exact Undo/Redo and PNG reopen")


def audit_uniform_background(process, main, output, results):
    source = output / "uniform-background-source.png"
    original = bytearray()
    expected = bytearray()
    for y in range(32):
        for x in range(32):
            foreground = 8 <= x < 24 and 8 <= y < 24
            pixel = [40, 80, 100, 255] if foreground and (x, y) != (15, 15) else [240 + x % 8, 245, 246, 255]
            original.extend(pixel)
            expected.extend(pixel if foreground else [0, 0, 0, 0])
    write_png(source, 32, 32, original)
    source_bytes = source.read_bytes()
    open_fixture(process, main, source)
    command(main, 52)
    dialog = modal(process, title="Remove Uniform Background", native_class="Suite42InputDialog")
    click(dialog, 2)
    wait_for(lambda: gone(dialog), "uniform-background dialog cancelled", process)
    assert text(main).startswith(source.name + " — ")
    fill_prompt(process, main, 52, "Remove Uniform Background", ["16"])
    wait_for(lambda: any("Uniform background removed" in text(h) for h in windows(process.pid, main)),
             "offline uniform background removed", process)

    def saved(suffix):
        path = output / f"uniform-background-{suffix}.png"
        save_as(main)
        choose_file(process, path, format_name="PNG image")
        output_ready(process, main, path, b"\x89PNG\r\n\x1a\n")
        return path

    removed = saved("removed")
    assert png_pixels(removed) == (32, 32, bytes(expected))
    command(main, 4)
    assert png_pixels(saved("undo")) == (32, 32, bytes(original))
    command(main, 5)
    assert png_pixels(saved("redo")) == (32, 32, bytes(expected))
    open_fixture(process, main, removed)
    assert png_pixels(saved("reopened")) == (32, 32, bytes(expected))
    assert source.read_bytes() == source_bytes
    results["checks"].append("IMG42 native uniform-background settings and Cancel, asynchronous edge-connected alpha, preserves disconnected matching color, exact Undo/Redo and PNG reopen")


def audit_image_live_text(process,main,binary,output,results):
    folder=output/'live-text-images';folder.mkdir()
    first=folder/'a-text.png';first.write_bytes((Path(__file__).resolve().parent.parent/'crates/win42/fixtures/ocr-english.png').read_bytes())
    second=folder/'b-green.png';write_png(second,320,240,bytes([0,200,0,255])*(320*240))
    original=first.read_bytes()
    command(main,1);choose_file(process,first)
    def opened():
        if first.name in text(main) and not modified(main)and u.IsWindowEnabled(main):return(True,None)
        prompt=next((h for h in windows(process.pid)if classname(h)=='#32770'and u.IsWindowEnabled(h)and all(u.GetDlgItem(h,i)for i in(2,6,7))),None)
        return(False,prompt)if prompt else None
    ready,prompt=wait_for(opened,'Live Text source open',process)
    if not ready:click(prompt,7);wait_for(lambda:first.name in text(main)and u.IsWindowEnabled(main),'Live Text source after discard',process)
    def status():return ' '.join(text(h)for h in windows(process.pid,main))
    fill_prompt(process,main,43,'Recognize Image Text',['eng'])
    wait_for(lambda:'recognized words'in status(),'image words recognized',process,timeout=90)
    assert not modified(main)
    command(main,45);all_text=wait_for(lambda:(v if(v:=clipboard_text())and'offline text recognition'in v and'1234567890'in v else None),'copy all image text',process)
    canvas=wait_for(lambda:next((h for h in windows(process.pid,main)if classname(h)=='Suite42Canvas'),None),'Live Text image canvas',process)
    rect=w.RECT();assert u.GetClientRect(canvas,c.byref(rect));scale=min(rect.right/1200,rect.bottom/320)
    def point(x,y):return(round((rect.bottom-320*scale)/2+y*scale)<<16)|round((rect.right-1200*scale)/2+x*scale)
    p=point(330,110)
    u.SendMessageW(canvas,0x201,1,p);u.SendMessageW(canvas,0x203,1,p);u.SendMessageW(canvas,0x202,0,p)
    wait_for(lambda:not(u.GetMenuState(window_menu(main),44,0)&3),'copy command enabled after text selection',process)
    # A brief clipboard lease in another process must not turn Copy into an error dialog.
    api=c.WinDLL('user32',use_last_error=True);api.OpenClipboard.argtypes=[w.HWND]
    wait_for(lambda:bool(api.OpenClipboard(None)),'temporary clipboard contention',process)
    try:command(main,44);time.sleep(0.05)
    finally:assert api.CloseClipboard()
    wait_for(lambda:clipboard_text()=='offline','native double-click recognized word after clipboard contention',process)
    u.SendMessageW(canvas,0x201,1,point(330,110));u.SendMessageW(canvas,0x200,1,point(500,110));u.SendMessageW(canvas,0x202,0,point(500,110))
    command(main,44);wait_for(lambda:clipboard_text()=='offline text','native drag across recognized words',process)
    command(main,46);command(main,44);wait_for(lambda:clipboard_text()==all_text,'native select all recognized text',process)
    u.SetForegroundWindow(main)
    u.RedrawWindow.argtypes=[w.HWND,c.c_void_p,w.HANDLE,w.UINT]
    assert u.RedrawWindow(canvas,None,None,0x185)  # invalidate/erase/update now, including children
    capture_window(canvas,output/'IMG42-live-text-canvas.bmp')
    raster=(output/'IMG42-live-text-canvas.bmp').read_bytes()[54:]
    assert sum(raster[i]>raster[i+2]+30 and raster[i]>raster[i+1]+30 for i in range(0,len(raster),4))>2000,'Recognized selection is not visibly painted'
    assert sum(max(raster[i:i+3])<160 for i in range(0,len(raster),4))>500,'Image text glyphs are not visibly painted'
    capture_window(main,output/'IMG42-live-text-selection.bmp')
    u.SendMessageW(canvas,0x100,27,0)
    wait_for(lambda:bool(u.GetMenuState(window_menu(main),44,0)&3),'Escape clears recognized selection',process)
    def save(name):
        path=output/f'IMG42-live-text-{name}.png';save_as(main);choose_file(process,path);output_ready(process,main,path,b'\x89PNG\r\n\x1a\n');return png_pixels(path)
    assert save('reading')==png_pixels(first)
    command(main,24);u.SendMessageW(canvas,0x201,1,point(280,100));u.SendMessageW(canvas,0x200,1,point(410,100));u.SendMessageW(canvas,0x202,0,point(410,100))
    assert save('ink')!=png_pixels(first)
    command(main,4);assert save('undo')==png_pixels(first)
    command(main,1);choose_file(process,first)
    wait_for(lambda:first.name in text(main) and not modified(main)and u.IsWindowEnabled(main),'original image reopened for navigation',process)
    wait_for(lambda:'recognized words'in status(),'reopened image recognized',process,timeout=90)
    command(main,49);command(main,46)
    wait_for(lambda:not(u.GetMenuState(window_menu(main),44,0)&3),'selection active before Space navigation',process)
    # Space must leave a text selection and advance the actual displayed file.
    u.SendMessageW(canvas,0x100,32,0)
    wait_for(lambda:second.name in text(main)and'320 × 240 pixels'in status(),'Space navigates after Live Text',process)
    assert u.GetMenuState(window_menu(main),44,0)&3
    assert first.read_bytes()==original
    results['checks'].append('offline image OCR, copy all, native double-click/select-all/Escape, exact saved image pixels, drawing over text with complete Undo, and Space navigation invalidate old recognized text')


def print_to_virtual_pdf(process,owner,request,printed,output):
    # Only an explicitly identified virtual queue may receive unattended jobs.
    # Both calls use the product's real Print button and standard PRINTDLG.
    request()
    printer=modal(process,title='Print',native_class='#32770')
    capture_window(printer,output/(printed.stem+'-dialog.bmp'))
    controls=[(u.GetDlgCtrlID(h),classname(h),text(h))for h in windows_for_dialog(printer)]
    (output/(printed.stem+'-controls.json')).write_text(json.dumps(controls,ensure_ascii=False,indent=2),encoding='utf-8')
    click(printer,2);wait_for(lambda:u.IsWindowEnabled(owner),'Print Cancel returns to preview',process)
    request();printer=modal(process,title='Print',native_class='#32770')
    combo=u.GetDlgItem(printer,1139)
    if combo:
        selected=u.SendMessageW(combo,0x147,0,0);assert selected>=0
        value=c.create_unicode_buffer(512);u.SendMessageW(combo,0x148,selected,c.cast(value,c.c_void_p).value)
        assert value.value=='Microsoft Print to PDF',('Refusing an unidentified printer',value.value)
        click(printer,1058)
        wait_for(lambda:u.SendMessageW(u.GetDlgItem(printer,1058),0xF0,0,0)==1,'Print page range selected',process)
        set_text(u.GetDlgItem(printer,1152),'2');set_text(u.GetDlgItem(printer,1153),'2')
    else:
        # ComCtl v6 presents printers through a shell list instead of cmb4.
        # Require the only installed/default queue to be the explicit virtual PDF driver.
        spool=c.WinDLL('winspool.drv',use_last_error=True)
        spool.GetDefaultPrinterW.argtypes=[w.LPWSTR,c.POINTER(w.DWORD)]
        size=w.DWORD();spool.GetDefaultPrinterW(None,c.byref(size));value=c.create_unicode_buffer(size.value)
        assert spool.GetDefaultPrinterW(value,c.byref(size))and value.value=='Microsoft Print to PDF',('Refusing the default printer',value.value)
        class Printer(c.Structure):_fields_=[('name',w.LPWSTR),('server',w.LPWSTR),('attributes',w.DWORD)]
        spool.EnumPrintersW.argtypes=[w.DWORD,w.LPWSTR,w.DWORD,c.c_void_p,w.DWORD,c.POINTER(w.DWORD),c.POINTER(w.DWORD)]
        needed=w.DWORD();count=w.DWORD();spool.EnumPrintersW(6,None,4,None,0,c.byref(needed),c.byref(count));buffer=c.create_string_buffer(needed.value)
        assert spool.EnumPrintersW(6,None,4,buffer,needed.value,c.byref(needed),c.byref(count))
        queues=c.cast(buffer,c.POINTER(Printer));names=[queues[i].name for i in range(count.value)]
        assert names==['Microsoft Print to PDF'],('Refusing ambiguous installed printers',names)
        wait_for(lambda: next((h for h in windows_for_dialog(printer)
            if classname(h) == 'SysListView32' and u.SendMessageW(h, 0x1004, 0, 0) == 1
            and u.SendMessageW(h, 0x100C, -1, 2) == 0), None), 'virtual printer is selected', process)
        radio=next(h for h in windows_for_dialog(printer)if u.GetDlgCtrlID(h)==1059)
        click(u.GetParent(radio),1059)
        wait_for(lambda:u.SendMessageW(radio,0xF0,0,0)==1,'modern Print page range selected',process)
        entry=next(h for h in windows_for_dialog(printer)if u.GetDlgCtrlID(h)==1152)
        set_text(entry,'2')
    click(printer,1)
    choose_file(process,printed,keep_preview=True,open_preview=False)
    wait_for(lambda:printed.is_file()and printed.stat().st_size>100 and u.IsWindowEnabled(owner),'native PDF printer completes',process,timeout=60)
    return printed


def audit_pdf_vector_print(process,main,binary,output,results):
    source=output/'native-vector-print-source.pdf'
    def stream(content,extra=''):
        return f'<< /Length {len(content)} {extra} >>\nstream\n'.encode()+content+b'\nendstream'
    objects=[b'<< /Type /Catalog /Pages 2 0 R >>',b'<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>',
        b'<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 7 0 R >> >> /Contents 4 0 R >>',
        stream(b'BT /F1 20 Tf 40 780 Td (PRIVATE-PAGE-ONE) Tj ET'),
        b'<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 7 0 R >> >> /Contents 6 0 R /Annots [8 0 R 10 0 R] >>',
        stream(b'BT /F1 20 Tf 40 780 Td (PRINT-PAGE-TWO) Tj ET'),b'<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>',
        b'<< /Type /Annot /Subtype /Square /Rect [40 700 80 740] /F 0 /AP << /N 9 0 R >> >>',
        stream(b'0 1 0 rg 0 0 40 40 re f','/Type /XObject /Subtype /Form /BBox [0 0 40 40]'),
        b'<< /Type /Annot /Subtype /Square /Rect [100 700 140 740] /F 36 /AP << /N 11 0 R >> >>',
        stream(b'0 1 1 rg 0 0 40 40 re f','/Type /XObject /Subtype /Form /BBox [0 0 40 40]')]
    data=bytearray(b'%PDF-1.4\n');offsets=[0]
    for index,body in enumerate(objects,1):offsets.append(len(data));data.extend(f'{index} 0 obj\n'.encode()+body+b'\nendobj\n')
    crossref=len(data);data.extend(f'xref\n0 {len(offsets)}\n0000000000 65535 f \n'.encode())
    for offset in offsets[1:]:data.extend(f'{offset:010} 00000 n \n'.encode())
    data.extend(f'trailer\n<< /Root 1 0 R /Size {len(offsets)} >>\nstartxref\n{crossref}\n%%EOF\n'.encode());source.write_bytes(data);original=source.read_bytes()
    command(main,1);choose_file(process,source)
    def opened():
        if source.name in text(main) and not modified(main)and u.IsWindowEnabled(main):return(True,None)
        prompt=next((h for h in windows(process.pid)if classname(h)=='#32770'and all(u.GetDlgItem(h,i)for i in(2,6,7))),None)
        return(False,prompt)if prompt else None
    ready,prompt=wait_for(opened,'normal PDF print source',process)
    if not ready:click(prompt,7);wait_for(lambda:source.name in text(main) and not modified(main)and u.IsWindowEnabled(main),'normal print source after discard',process)
    fill_prompt(process,main,84,'Go to Page',['2']);u.SendMessageW(main,WM_COMMAND,10,0)
    fill_prompt(process,main,21,'Crop page (PDF points)',['20','20','575','820'])
    # Crop drops the previous page image, so the on-screen green annotation reappears only after the new render.
    # Crop drops the previous page image; until the new one arrives the canvas paints only its off-white backdrop
    # (#F8F9FB), so a pure white page sheet on the repainted canvas means the cropped page has rendered.
    u.RedrawWindow.argtypes=[w.HWND,c.c_void_p,w.HANDLE,w.UINT]
    def page_painted():
        canvas=next((h for h in windows(process.pid,main)if classname(h)=='Suite42Canvas'),None)
        if not canvas:return False
        u.SetForegroundWindow(main);u.RedrawWindow(canvas,None,None,0x185)
        shot=output/'PDF42-print-source-canvas.bmp';capture_window(canvas,shot);raster=shot.read_bytes()[54:]
        return sum(raster[i]==255 and raster[i+1]==255 and raster[i+2]==255 for i in range(0,len(raster),16))>2000
    wait_for(page_painted,'rotated/cropped print page rendered',process)
    command(main,18);wait_for(lambda:any('Tool: Rectangle'in text(h)for h in windows(process.pid,main)),'print annotation tool',process)
    canvas=next(h for h in windows(process.pid,main)if classname(h)=='Suite42Canvas')
    u.SendMessageW(canvas,0x201,1,page_point(canvas,90,180));u.SendMessageW(canvas,0x200,1,page_point(canvas,190,260));u.SendMessageW(canvas,0x202,0,page_point(canvas,190,260))
    fill_prompt(process,main,90,'Text Watermark',['UNSAVED-PRINT','30','100','0','#0000FF','2'])
    caption=text(main);assert modified(main)
    def reference(name):
        path=output/('native-print-reference-'+name+'.pdf')
        command(main,80);finish_prompt(process,'Extract PDF Pages',['2']);choose_file(process,path);output_ready(process,main,path,b'%PDF-');return path
    before=reference('before');assert text(main)==caption
    def color_points(width,pixels,color):
        matches=[]
        for i in range(0,len(pixels),4):
            blue,green,red=pixels[i:i+3]
            match={'red':red>green+50 and red>blue+50,'blue':blue>red+50 and blue>green+50,'green':green>red+50 and green>blue+50,'cyan':green>red+50 and blue>red+50}[color]
            if match:matches.append((i//4%width,i//4//width))
        return matches
    def bounds(points):
        assert len(points)>30,'Expected visible printed artwork'
        return(min(x for x,y in points),min(y for x,y in points),max(x for x,y in points),max(y for x,y in points))
    rw,rh,rp=pdf_pixels(binary.parent/'pdfium.dll',before,0,True)
    assert(rw,rh)==(800,555)and len(color_points(rw,rp,'green'))>500 and not color_points(rw,rp,'cyan')
    printed=print_to_virtual_pdf(process,main,lambda:command(main,52),output/'normal-pdf-printed-page-2.pdf',output)
    assert text(main)==caption and source.read_bytes()==original
    assert len(pdf_text(binary.parent/'pdfium.dll',printed,by_page=True))==1
    ow,oh,op=pdf_pixels(binary.parent/'pdfium.dll',printed,0)
    factor=min(1,ow/rw,oh/rh);offset=((ow-rw*factor)/2,(oh-rh*factor)/2)
    for color in['red','blue']:
        expected=bounds(color_points(rw,rp,color));actual=bounds(color_points(ow,op,color))
        mapped=[expected[0]*factor+offset[0],expected[1]*factor+offset[1],expected[2]*factor+offset[0],expected[3]*factor+offset[1]]
        assert all(abs(a-b)<=3 for a,b in zip(actual,mapped)),('Wrong rotated/cropped PDF print fit',color,actual,mapped)
    assert not color_points(ow,op,'green'),'A nonprinting annotation reached the printer'
    assert len(color_points(ow,op,'cyan'))>100,'A print-only annotation was lost'
    command(main,4);undo=reference('undo');_,_,pixels=pdf_pixels(binary.parent/'pdfium.dll',undo,0,True);assert not color_points(rw,pixels,'blue')and color_points(rw,pixels,'red')
    command(main,5);redo=reference('redo');assert pdf_pixels(binary.parent/'pdfium.dll',redo,0,True)==(rw,rh,rp)
    assert text(main)==caption and source.read_bytes()==original
    results['checks'].append('ordinary PDF printing uses a vector snapshot, native page range and Mac-style no-upscale centered fit, preserves crop/rotation and unsaved edits, honors print-only/nonprinting annotations, and leaves source/history/Undo/Redo intact')


def toolbar_buttons(main, app):
    # Caption and menus have ID zero. Zoom, text view modes and Add sheet live below the editor.
    excluded = {0, 2, 65460, 65461, 65462}
    if app == "DOC42":
        excluded.update((403, 404))  # Pages and Continuous (doc42/src/modes.rs)
    if app == "XLS42":
        excluded.add(20)
    return [h for h in windows_for_dialog(main) if u.GetParent(h) == main and classname(h) == "Button"
            and u.GetDlgCtrlID(h) not in excluded]


def audit_common_print_command(process,main,app,results):
    identifier={'DOC42':315,'XLS42':62,'PDF42':52,'IMG42':36,'PPT42':40,'SCN42':27}[app]
    u.GetSubMenu.argtypes,u.GetSubMenu.restype=[w.HMENU,c.c_int],w.HMENU
    file_menu=u.GetSubMenu(window_menu(main),0)
    assert u.GetMenuState(file_menu,identifier,0)!=0xffffffff,'Print is absent from File menu'
    if app=='DOC42':
        client=w.RECT();u.GetClientRect(main,c.byref(client))
        buttons = toolbar_buttons(main, app)
        if client.right>=900:
            tops=[]
            for button in buttons:
                rect=w.RECT();u.GetWindowRect(button,c.byref(rect));tops.append(rect.top)
            assert len(set(tops)) == 1, ('DOC toolbar must occupy one row', tops)
        assert u.GetMenuState(window_menu(main),323,0)!=0xffffffff,'A secondary command disappeared with toolbar compaction'
    caption=text(main);u.SetForegroundWindow(main)
    u.keybd_event.argtypes=[c.c_ubyte,c.c_ubyte,w.DWORD,c.c_size_t]
    u.keybd_event(0x11,0,0,0);u.keybd_event(0x50,0,0,0);u.keybd_event(0x50,0,2,0);u.keybd_event(0x11,0,2,0)
    printer=modal(process,title='Print',native_class='#32770');click(printer,2)
    wait_for(lambda:u.IsWindowEnabled(main),'Ctrl+P Cancel returns to '+app,process)
    assert text(main)==caption
    results['checks'].append('File Print and actual Ctrl+P reach the native printer dialog; Cancel preserves the document')


def audit(binary, output, extended, pictures=False, technical=False, pages=False, host_commands=False, engineering=False, text_exports=False, extended_formulas=False, rich_search=False, preset_shapes=False, pdf_decorations=False, statistical_formulas=False, pdf_comparison=False, pdf_merge=False, pdf_batch_headers=False, array_formulas=False, ocr=False, ocr_only=False, native_print=False):
    startup = None
    if extended:
        if binary.stem.lower() == "pdf42":
            startup = output / "startup.pdf"
            minimal_pdf(startup)
        elif binary.stem.lower() == "xls42":
            startup = output / "startup.csv"
            startup.write_text("Name,Code,,,,,,\nBoard 0007,PCB-0007,,,,,,\nBoard 0008,PCB-0008,,,,,,\n", encoding="utf-8")
        elif binary.stem.lower() in {"img42", "scn42"}:
            startup = output / (binary.stem + "-canvas.png")
            write_png(startup, 64, 64, bytes([255] * (64 * 64 * 4)))
        elif binary.stem.lower() == "doc42":
            startup = output / "startup.rtf"
            startup.write_bytes(br"{\rtf1\ansi Board 0007}")
    environment = os.environ.copy()
    environment["OFF42_UI_TRACE_FILE"] = str(output / (binary.stem + "-commands.log"))
    environment["OFF42_AUDIT_OUTPUT"]=str(output)
    if binary.stem.lower() == "scn42" and (ocr or ocr_only):
        environment["LOCALAPPDATA"] = str(output / "scan-audit-settings")
    process = subprocess.Popen([str(binary)] + ([str(startup)] if startup else []), env=environment)
    results = {"app": binary.name, "sha256": hashlib.sha256(binary.read_bytes()).hexdigest(), "checks": []}
    try:
        app_name = binary.stem.upper()
        if startup is None and app_name in START_ACTIONS:
            main = enter_editor(process, app_name, open_path=start_image(output) if app_name == "IMG42" else None)
            results["checks"].append("start window at launch without a file: left column actions, language and version line, "
                                     "New/Recent tabs with one checked; its New (IMG42: Open…) reaches the editor")
        else:
            main = modal(process, native_class="Suite42Native")
            assert not any(classname(h) == "Suite42Start" for h in windows(process.pid)), "start window shown over a command-line file"
        results["checks"].append("native main window visible")
        if startup:
            if binary.stem.lower() == "scn42":
                wait_for(lambda: any(text(h).startswith("1 pages |") for h in windows(process.pid, main)), "scan image import", process)
            else:
                wait_for(lambda: startup.name in text(main) and u.IsWindowEnabled(main), "command-line file open", process)
            results["checks"].append("command-line file open reaches the normal document session")
        if extended and binary.stem.lower() in {"doc42", "ppt42"}:
            original_caption = text(main)
            command(main, 101 | (0x400 << 16))  # EN_UPDATE must not dispatch app action 101.
            command(main, 101 | (0x200 << 16))  # EN_KILLFOCUS is also only a notification.
            time.sleep(0.1)
            assert text(main) == original_caption, "Control notification changed document state"
            results["checks"].append("editor layout/focus notifications do not reload or dirty the document")
        command(main, 6)
        about = modal(process, native_class="#32770")
        content = " ".join(text(h) for h in windows(process.pid, about))
        assert binary.stem.upper() in content, content
        click(about, 1)
        wait_for(lambda: u.IsWindowEnabled(main), "About closed", process)
        results["checks"].append("About command identifies app and closes")
        if native_print:audit_common_print_command(process,main,binary.stem.upper(),results)
        if ocr_only:
            if binary.stem.lower()=="img42":audit_image_live_text(process,main,binary,output,results)
            else:audit_bundled_ocr(process,main,binary,output,results)
            return results
        if extended and binary.stem.lower() in {"doc42", "ppt42"}:
            edit = u.GetDlgItem(main, 101)
            assert u.SendMessageW(edit, 1024 + 121, 0, 0) & 0x0800
            command(main, 65510)
            wait_for(lambda: not (u.SendMessageW(edit, 1024 + 121, 0, 0) & 0x0800), "spelling disabled", process)
            command(main, 65510)
            wait_for(lambda: u.SendMessageW(edit, 1024 + 121, 0, 0) & 0x0800, "spelling enabled", process)
            results["checks"].append("native inline proofing flags follow the menu toggle")
        if extended and binary.stem.lower() in {"img42", "scn42"}:
            audit_marks(process, main, binary, output, results, environment["LOCALAPPDATA"])
            if binary.stem.lower() == "img42":
                audit_generators(process, main, binary, output, results, environment["LOCALAPPDATA"])
            if host_commands:
                audit_crop_command(process, main, binary, output, results)
        if binary.stem.lower() not in {"doc42", "pdf42", "xls42"}:
            if ocr and binary.stem.lower()=="scn42":audit_bundled_ocr(process,main,binary,output,results)
            if ocr and binary.stem.lower()=="img42":audit_image_live_text(process,main,binary,output,results)
            if extended and binary.stem.lower()=="img42":
                audit_smart_lasso(process,main,output,results)
                audit_uniform_background(process,main,output,results)
            if technical and binary.stem.lower() == "ppt42":
                audit_technical_objects(process, main, binary, output, results)
            if preset_shapes and binary.stem.lower() == "ppt42":
                audit_preset_shapes(process,main,output,results)
                audit_ppt_show(process,main,output,results)
                audit_ppt_notes(process,main,output,results)
                audit_ppt_rehearsal(process,main,output,results)
                audit_ppt_outline_export(process,main,output,results)
                audit_ppt_slide_images(process,main,output,results)
                audit_ppt_charts(process,main,output,results)
                audit_ppt_theme(process,main,output,results)
                audit_ppt_animations(process,main,output,results)
                audit_ppt_smartart(process,main,output,results)
                audit_ppt_pdf(process,main,binary,output,results,native_print)
            return results
        if binary.stem.lower() == "pdf42" and not startup:
            source = output / "input.pdf"
            minimal_pdf(source)
            command(main, 1)
            choose_file(process, source)
            wait_for(lambda: source.name in text(main) and u.IsWindowEnabled(main), "PDF open", process)
        elif binary.stem.lower() == "xls42":
            if not startup:
                source = output / "input.csv"
                source.write_text("Name,Code\nBoard 0007,PCB-0007\nBoard 0008,PCB-0008\n", encoding="utf-8")
                command(main, 1)
                choose_file(process, source)
                wait_for(lambda: source.name in text(main) and u.IsWindowEnabled(main), "CSV open", process)
            fill_prompt(process, main, 25, "Range (1-based)", ["1", "1", "3", "2"])
            wait_for(lambda: u.IsWindowEnabled(main), "range selected", process)
        png = output / f"{binary.stem}-barcode.png"
        fill_prompt(process, main, 65517, "Create Barcode", ["PCB-0007", "Code 128", "55"])
        choose_file(process, png)
        output_ready(process, main, png, b"\x89PNG\r\n\x1a\n")
        width, height = struct.unpack_from(">II", png.read_bytes(), 16)
        assert width > 100 and height > 20
        results["checks"].append("barcode created through native dialog and saved as PNG")
        if extended:
            symbol = output / f"{binary.stem}-symbol.png"
            fill_prompt(process, main, 65514, "Symbol or Code", ["Protective earth", "", "20", "no"])
            choose_file(process, symbol)
            output_ready(process, main, symbol, b"\x89PNG\r\n\x1a\n")
            raw = symbol.read_bytes()
            assert b"Description\0Suite42.TechnicalElement.v1:" in raw
            results["checks"].append("technical symbol exported with a reusable recipe")
            calibration = output / f"{binary.stem}-calibration.pdf"
            command(main, 65511)
            choose_file(process, calibration)
            output_ready(process, main, calibration, b"%PDF-")
            results["checks"].append("calibration sheet exported through the normal menu")
        if pictures and binary.stem.lower() == "xls42":
            audit_sheet_pictures(process, main, output, results)
        if technical:
            audit_technical_objects(process, main, binary, output, results)
        if rich_search and binary.stem.lower() == "doc42":
            audit_rich_search(process, main, binary, output, results)
            audit_doc_navigator(process, main, output, results)
            audit_doc_search_options(process, main, output, results)
            audit_rich_format(process, main, binary, output, results)
            audit_spelling(process,main,binary,output,results)
        if engineering and binary.stem.lower() == "xls42":
            audit_engineering_formulas(process, main, binary, output, results, include_extended=extended_formulas)
            audit_goal_seek(process,main,binary,output,results)
            audit_solver(process,main,binary,output,results)
            audit_sparse_capacity(process,main,binary,output,results)
            audit_sheet_tabs(process,main,binary,output,results)
            audit_grid_expansion(process,main,binary,output,results)
            audit_advanced_sort(process,main,binary,output,results)
            audit_validation_choices(process,main,output,results)
            audit_ods_number_formats(process,main,binary,output,results)
        if statistical_formulas and binary.stem.lower()=="xls42":
            audit_statistical_formulas(process,main,output,binary,results)
        if array_formulas and binary.stem.lower()=="xls42":
            audit_array_formulas(process,main,binary,output,results)
        if host_commands and binary.stem.lower() == "pdf42":
            audit_rectangle_command(process, main, binary, output, results)
        if pages and binary.stem.lower() == "pdf42":
            audit_pdf_page_exports(process, main, binary, output, results)
        if text_exports and binary.stem.lower() == "pdf42":
            audit_pdf_text_exports(process, main, binary, output, results)
        if pdf_decorations and binary.stem.lower()=="pdf42":
            audit_pdf_decorations(process,main,binary,output,results)
            audit_pdf_header_fonts(process,main,binary,output,results,native_print)
        if pdf_comparison and binary.stem.lower()=="pdf42":
            audit_pdf_comparison(process,main,binary,output,results)
            audit_pdf_signatures(process,main,output,results)
        if pdf_merge and binary.stem.lower()=="pdf42":
            audit_pdf_merge(process,main,binary,output,results)
        if pdf_batch_headers and binary.stem.lower()=="pdf42":
            audit_pdf_batch_headers(process,main,binary,output,results)
        if ocr and binary.stem.lower()=='pdf42':
            audit_bundled_ocr(process,main,binary,output,results)
        if native_print and binary.stem.lower()=='pdf42':audit_pdf_vector_print(process,main,binary,output,results)
        return results
    finally:
        if process.poll() is None:
            for hwnd in windows(process.pid):
                if classname(hwnd) == "Suite42Native":
                    u.PostMessageW(hwnd, WM_CLOSE, 0, 0)
            try:
                process.wait(timeout=3)
            except subprocess.TimeoutExpired:
                process.terminate()
                process.wait(timeout=5)



CANVAS_MARGIN = 24


def page_offset(canvas):
    """Pixels between the canvas edge and the PDF page or PPT slide (win42 CANVAS_MARGIN at the canvas DPI)."""
    u.GetDpiForWindow.argtypes, u.GetDpiForWindow.restype = [w.HWND], w.UINT
    return CANVAS_MARGIN * max(96, u.GetDpiForWindow(canvas)) // 96


def page_point(canvas, x, y):
    """Mouse lParam for page/slide pixel (x, y): the same document position as before the margin existed."""
    m = page_offset(canvas)
    return ((y + m) << 16) | (x + m)


def capture_window(hwnd, path):
    """Capture the actual test-owned native window as a standalone BMP."""
    gdi = c.WinDLL("gdi32", use_last_error=True)
    u.GetWindowRect.argtypes = [w.HWND, c.POINTER(w.RECT)]
    u.GetWindowDC.argtypes, u.GetWindowDC.restype = [w.HWND], w.HDC
    u.ReleaseDC.argtypes = [w.HWND, w.HDC]
    gdi.CreateCompatibleDC.argtypes, gdi.CreateCompatibleDC.restype = [w.HDC], w.HDC
    gdi.CreateCompatibleBitmap.argtypes, gdi.CreateCompatibleBitmap.restype = [w.HDC, c.c_int, c.c_int], w.HBITMAP
    gdi.SelectObject.argtypes, gdi.SelectObject.restype = [w.HDC, w.HANDLE], w.HANDLE
    gdi.BitBlt.argtypes = [w.HDC, c.c_int, c.c_int, c.c_int, c.c_int, w.HDC, c.c_int, c.c_int, w.DWORD]
    gdi.GetDIBits.argtypes = [w.HDC, w.HBITMAP, w.UINT, w.UINT, c.c_void_p, c.c_void_p, w.UINT]
    gdi.DeleteObject.argtypes, gdi.DeleteDC.argtypes = [w.HANDLE], [w.HDC]
    rect = w.RECT()
    assert u.GetWindowRect(hwnd, c.byref(rect))
    width, height = rect.right - rect.left, rect.bottom - rect.top
    assert 0 < width < 5000 and 0 < height < 5000
    dc = u.GetWindowDC(hwnd)
    target = gdi.CreateCompatibleDC(dc)
    bitmap = gdi.CreateCompatibleBitmap(dc, width, height)
    previous = gdi.SelectObject(target, bitmap)
    try:
        assert gdi.BitBlt(target, 0, 0, width, height, dc, 0, 0, 0x00CC0020)
        gdi.SelectObject(target, previous)
        info = struct.pack("<IiiHHIIiiII", 40, width, height, 1, 32, 0, width * height * 4, 0, 0, 0, 0)
        header = c.create_string_buffer(info)
        pixels = c.create_string_buffer(width * height * 4)
        assert gdi.GetDIBits(dc, bitmap, 0, height, pixels, header, 0) == height
        path.write_bytes(struct.pack("<2sIHHI", b"BM", 54 + len(pixels), 0, 0, 54) + info + pixels.raw)
    finally:
        gdi.SelectObject(target, previous)
        gdi.DeleteObject(bitmap)
        gdi.DeleteDC(target)
        u.ReleaseDC(hwnd, dc)


def audit_language(binary, output, code, index):
    source = output / "language-source.rtf"
    source.write_bytes(br"{\rtf1\ansi Board 0007}")
    environment = os.environ.copy()
    environment["OFF42_UI_TRACE_FILE"] = str(output / f"language-{code}-commands.log")
    process = subprocess.Popen([str(binary), "--language", code, "--", str(source)], env=environment)
    result = {"language": code, "checks": []}
    try:
        main = modal(process, native_class="Suite42Native")
        wait_for(lambda: source.name in text(main) and u.IsWindowEnabled(main), "localized file opening", process)
        catalogs = Path(__file__).resolve().parents[1] / "crates" / "suite42-app" / "resources" / "translations"
        catalog = {} if code == "en" else json.loads((catalogs / (code + ".json")).read_text(encoding="utf-8"))
        overrides = json.loads((catalogs.parent / "windows-translations.json").read_text(encoding="utf-8"))
        catalog.update(overrides.get(code, {}))
        u.GetMenu.argtypes, u.GetMenu.restype = [w.HWND], w.HMENU
        u.GetMenuStringW.argtypes = [w.HMENU, w.UINT, w.LPWSTR, c.c_int, w.UINT]
        u.GetMenuState.argtypes = [w.HMENU, w.UINT, w.UINT]
        menu = window_menu(main)
        label = c.create_unicode_buffer(512)
        assert u.GetMenuStringW(menu, 0, label, len(label), 0x400)
        assert label.value.replace("&", "") == catalog.get("File", "File"), (code, label.value)
        assert u.GetMenuState(menu, 64000 + index, 0) & 8, (code, "language not checked")
        assert text(u.GetDlgItem(main, 101)) == "Board 0007", (code, "document text changed")
        result["checks"].append("translated File menu, checked language and unchanged document text")
        command(main, 65509)
        dialog = modal(process, native_class="Suite42InputDialog")
        assert text(u.GetDlgItem(dialog, 2)) == catalog.get("Cancel", "Cancel")
        labels = [text(h) for h in windows_for_dialog(dialog) if classname(h).upper() == "STATIC"]
        for key in ["Symbol or barcode format", "Barcode value", "Width (mm)", "Caption (yes/no)"]:
            assert catalog.get(key, key) in labels, (code, key, labels)
        set_text(u.GetDlgItem(dialog, 101), "PCB-0007")
        set_text(u.GetDlgItem(dialog, 102), "20")
        # Leave the translated Yes choice selected: returning its stable original value is essential.
        if code in {"ru", "ar", "zh-Hans", "zh-Hant", "de", "ja"}:
            u.SetForegroundWindow(dialog)
            time.sleep(0.15)
            capture_window(dialog, output / f"language-{code}.bmp")
        click(dialog, 1)
        wait_for(lambda: gone(dialog) and u.IsWindowEnabled(main), "localized technical insertion", process)
        command(main, 65508)
        dialog = modal(process, native_class="Suite42InputDialog")
        wait_for(lambda: text(u.GetDlgItem(dialog, 101)) == "PCB-0007", f"{code} inserted barcode value", process)
        yes = next((value for key, value in catalog.items() if key.lower() == "yes"), "yes")
        assert text(u.GetDlgItem(dialog, 103)) == yes, (code, "choice lost its value")
        click(dialog, 2)
        wait_for(lambda: u.IsWindowEnabled(main), "localized Cancel", process)
        command(main, 4)
        wait_for(lambda: text(u.GetDlgItem(main, 101)) == "Board 0007", "localized Undo preserves text", process)
        result["checks"].append("translated prompt actions and choice survive insertion/edit; barcode payload and text preserved")
        return result
    finally:
        if process.poll() is None:
            process.terminate()
            process.wait(timeout=5)



def audit_recents(binary, output):
    """Use isolated local preferences; never clear the user's actual recent list."""
    root = output / "lifecycle-settings"
    root.mkdir(exist_ok=True)
    environment = os.environ.copy()
    environment["LOCALAPPDATA"] = str(root)
    source_a, source_b = [output / ("recent-" + uuid.uuid4().hex + suffix + ".rtf") for suffix in ("-A", "-B")]
    source_a.write_bytes(br"{\rtf1\ansi Board A}")
    source_b.write_bytes(br"{\rtf1\ansi Board B}")
    process = subprocess.Popen([str(binary), "--language", "en", "--", str(source_a)], env=environment)
    result = {"app": binary.name, "scenario": "recent documents", "checks": []}
    prefs = root / "off42" / "Recent Documents" / "DOC42.json"
    def paths():
        try:
            return json.loads(prefs.read_text(encoding="utf-8"))["paths"]
        except (FileNotFoundError, ValueError):
            return []
    try:
        main = modal(process, native_class="Suite42Native")
        wait_for(lambda: source_a.name in text(main) and paths() == [str(source_a)], "first successful open recorded", process)
        command(main, 1)
        choose_file(process, source_b)
        wait_for(lambda: source_b.name in text(main) and paths() == [str(source_b), str(source_a)], "second successful open recorded", process)
        command(main, 62001)
        wait_for(lambda: source_a.name in text(main) and paths() == [str(source_a), str(source_b)], "recent command opens original file and moves it first", process)
        edit = u.GetDlgItem(main, 101)
        set_text(edit, "unsaved own text")
        wait_for(lambda: modified(main), "editor dirty state", process)
        command(main, 62001)
        confirmation = modal(process, native_class="#32770")
        click(confirmation, 2)  # Cancel must preserve all unsaved text.
        wait_for(lambda: u.IsWindowEnabled(main), "recent open cancelled", process)
        assert source_a.name in text(main) and text(edit) == "unsaved own text"
        assert paths() == [str(source_a), str(source_b)]
        command(main, 62001)
        confirmation = modal(process, native_class="#32770")
        click(confirmation, 7)  # Explicit discard in this test-owned document.
        wait_for(lambda: source_b.name in text(main) and u.IsWindowEnabled(main), "confirmed recent open", process)
        result["checks"].append("recent order/deduplication and real unsaved-change Cancel/Discard preserve expected document state")
        u.PostMessageW(main, WM_CLOSE, 0, 0)
        process.wait(timeout=5)
        process = subprocess.Popen([str(binary), "--language", "en"], env=environment)
        # Without a file the app opens on its start window, on the Recent tab because recent files exist.
        start = modal(process, native_class="Suite42Start")
        check_start_window(process, start, "DOC42", tab="Recent")
        stored = paths()
        assert sorted(stored) == sorted([str(source_a), str(source_b)]), stored
        rows = wait_for(lambda: recent_rows(start) if len(recent_rows(start)) == 2 else None, "start window Recent rows after restart", process)
        assert rows == [Path(path).name for path in stored], ("start window Recent rows follow the recent list", rows, stored)
        press(next(h for h in windows_for_dialog(start) if classname(h).lower() == "button" and u.GetParent(h) != start and text(h) == source_a.name))
        main = modal(process, native_class="Suite42Native")
        wait_for(lambda: source_a.name in text(main) and u.IsWindowEnabled(main) and paths() == [str(source_a), str(source_b)],
                 "start window Recent row opens the file and moves it first", process)
        command(main, 62001)
        wait_for(lambda: source_b.name in text(main) and paths() == [str(source_b), str(source_a)], "recent menu restored after process restart", process)
        result["checks"].append("after a restart the start window opens on Recent with the stored rows in order; a row opens its file")
        command(main, 62010)
        wait_for(lambda: paths() == [], "recent menu cleared persistently", process)
        result["checks"].append("recent paths survive restart and Clear Menu persists without altering source files")
        assert source_a.read_bytes() == br"{\rtf1\ansi Board A}"
        assert source_b.read_bytes() == br"{\rtf1\ansi Board B}"
        return result
    finally:
        if process.poll() is None:
            process.terminate()
            process.wait(timeout=5)



class OwnedChildProcess:
    """Handle only the new process displaying this test's unique document path."""
    def __init__(self, pid):
        self.pid = pid
        self.kernel = c.WinDLL("kernel32", use_last_error=True)
        self.kernel.OpenProcess.argtypes, self.kernel.OpenProcess.restype = [w.DWORD, w.BOOL, w.DWORD], w.HANDLE
        self.kernel.GetExitCodeProcess.argtypes = [w.HANDLE, c.POINTER(w.DWORD)]
        self.kernel.TerminateProcess.argtypes = [w.HANDLE, w.UINT]
        self.kernel.CloseHandle.argtypes = [w.HANDLE]
        self.handle = self.kernel.OpenProcess(0x1000 | 0x0001, False, pid)
        if not self.handle:
            raise c.WinError(c.get_last_error())
    def poll(self):
        status = w.DWORD()
        assert self.kernel.GetExitCodeProcess(self.handle, c.byref(status))
        return None if status.value == 259 else status.value
    def terminate(self):
        assert self.kernel.TerminateProcess(self.handle, 1)
    def wait(self, timeout):
        until = time.monotonic() + timeout
        while time.monotonic() < until:
            if self.poll() is not None:
                return self.poll()
            time.sleep(0.05)
        raise subprocess.TimeoutExpired("owned language child", timeout)
    def close_handle(self):
        if self.handle:
            self.kernel.CloseHandle(self.handle)
            self.handle = None


def child_processes(parent, executable):
    kernel = c.WinDLL("kernel32", use_last_error=True)
    class Entry(c.Structure):
        _fields_ = [("dwSize",w.DWORD),("cntUsage",w.DWORD),("th32ProcessID",w.DWORD),
            ("th32DefaultHeapID",c.c_size_t),("th32ModuleID",w.DWORD),("cntThreads",w.DWORD),
            ("th32ParentProcessID",w.DWORD),("pcPriClassBase",w.LONG),("dwFlags",w.DWORD),("szExeFile",w.WCHAR*260)]
    kernel.CreateToolhelp32Snapshot.argtypes, kernel.CreateToolhelp32Snapshot.restype = [w.DWORD,w.DWORD],w.HANDLE
    kernel.Process32FirstW.argtypes = kernel.Process32NextW.argtypes = [w.HANDLE,c.POINTER(Entry)]
    kernel.CloseHandle.argtypes = [w.HANDLE]
    snapshot = kernel.CreateToolhelp32Snapshot(2,0)
    assert snapshot and snapshot != w.HANDLE(-1).value
    found = []
    try:
        entry = Entry(); entry.dwSize = c.sizeof(entry)
        valid = kernel.Process32FirstW(snapshot,c.byref(entry))
        while valid:
            if entry.th32ParentProcessID == parent and entry.szExeFile.casefold() == executable.casefold():
                found.append(entry.th32ProcessID)
            valid = kernel.Process32NextW(snapshot,c.byref(entry))
    finally:
        kernel.CloseHandle(snapshot)
    return found


def audit_multiple_windows(bin_dir, output):
    root = output / "multiwindow-settings"
    root.mkdir(exist_ok=True)
    environment = os.environ.copy(); environment["LOCALAPPDATA"] = str(root)
    result = {"scenario":"independent document windows", "checks":[]}
    for app in ["DOC42","XLS42","PPT42","SCN42","PDF42","IMG42"]:
        binary = bin_dir / (app + ".exe")
        source = output / ("new-window-" + uuid.uuid4().hex + ".rtf")
        if app == "DOC42": source.write_bytes(br"{\rtf1\ansi Parent source}")
        process = subprocess.Popen([str(binary),"--language","de","--"] + ([str(source)] if app=="DOC42" else []),env=environment)
        owned = []
        try:
            if app in START_ACTIONS and app != "DOC42":
                # Launched without a file, the parent goes through its German start window (SCN42 has none).
                main = enter_editor(process,app,language="de",open_path=start_image(output) if app=="IMG42" else None)
            else:
                main = modal(process,native_class="Suite42Native")
            if app == "DOC42":
                wait_for(lambda: source.name in text(main),"parent source opened",process)
                replace_editor_text(u.GetDlgItem(main,101),"parent unsaved text")
                wait_for(lambda: modified(main, "de"),"parent remains dirty",process)
            caption = text(main)
            for identifier in ([9,65506] if app=="DOC42" else [65506] if app in {"PDF42","IMG42"} else [9]):
                command(main,identifier)
                pid = wait_for(lambda: next(iter(child_processes(process.pid,binary.name)),None),"owned child for " + app,process)
                child = OwnedChildProcess(pid); owned.append(child)
                if identifier == 65506:
                    # New Window shows the start window, in the inherited German; its New (IMG42: Open…) opens the editor.
                    window = enter_editor(child,app,language="de",open_path=start_image(output) if app=="IMG42" else None)
                else:
                    window = modal(child,native_class="Suite42Native")
                    assert not any(classname(h)=="Suite42Start" for h in windows(child.pid)),"File > New showed the start window"
                assert u.GetMenuState(window_menu(window),64009,0)&8,"Child did not inherit the current German language override"
                assert u.IsWindowEnabled(main) and text(main)==caption and process.poll() is None
                if app=="DOC42":
                    edit=u.GetDlgItem(window,101)
                    wait_for(lambda: text(edit)=="","new document starts empty",child)
                    replace_editor_text(edit,"child window text")
                    command(window,4)
                    wait_for(lambda: text(edit)=="","child history is independent",child)
                    command(window,5)
                    wait_for(lambda: text(edit)=="child window text","child redo",child)
                    target=output/f"new-window-{identifier}.doc42"
                    save_as(window); choose_file(child, target, format_name=translated("de", "DOC42 project"))
                    output_ready(child,window,target,b"{")
                    assert b"child window text" in target.read_bytes()
                    assert text(u.GetDlgItem(main,101))=="parent unsaved text" and text(main)==caption
                    assert source.read_bytes()==br"{\rtf1\ansi Parent source}"
                if app=="PDF42":
                    u.PostMessageW(main,WM_CLOSE,0,0); process.wait(timeout=5)
                    assert child.poll() is None and u.IsWindowVisible(window)
                    command(window,6)
                    about=modal(child,native_class="#32770"); click(about,1)
                    wait_for(lambda: u.IsWindowEnabled(window),"child still works after parent close",child)
                u.PostMessageW(window,WM_CLOSE,0,0); child.wait(timeout=5); child.close_handle(); owned.remove(child)
                if app!="PDF42": assert process.poll() is None and text(main)==caption
            result["checks"].append(app + ": New/New Window opens an independent native session, inherits language and leaves the parent open"
                                    + ("; New Window goes through the German start window" if app in {"DOC42","PDF42","IMG42"} else ""))
        finally:
            for pid in child_processes(process.pid,binary.name):
                if all(child.pid != pid for child in owned):
                    try:
                        owned.append(OwnedChildProcess(pid))
                    except OSError as error:
                        # A closed window can exit between the process snapshot and OpenProcess.
                        if error.winerror != 87 or pid in child_processes(process.pid, binary.name):
                            raise
            for child in owned:
                if child.poll() is None: child.terminate()
                child.close_handle()
            if process.poll() is None: process.terminate(); process.wait(timeout=5)
    result["checks"].append("Closing the PDF parent leaves its child usable; closing other children leaves their parents usable")
    result["checks"].append("Dirty DOC parent text/source stay intact while both New commands create editable child documents with independent Undo/Redo/save/close")
    return result


def audit_window_layout(bin_dir,output):
    class Placement(c.Structure):
        _fields_=[("length",w.UINT),("flags",w.UINT),("showCmd",w.UINT),("ptMinPosition",w.POINT),("ptMaxPosition",w.POINT),("rcNormalPosition",w.RECT)]
    u.GetWindowPlacement.argtypes=[w.HWND,c.POINTER(Placement)]
    u.SetWindowPos.argtypes=[w.HWND,w.HWND,c.c_int,c.c_int,c.c_int,c.c_int,w.UINT]
    u.ShowWindow.argtypes=[w.HWND,c.c_int]
    u.IsZoomed.argtypes=[w.HWND]
    u.MonitorFromWindow.argtypes,u.MonitorFromWindow.restype=[w.HWND,w.DWORD],w.HANDLE
    def placement(hwnd):
        value=Placement();value.length=c.sizeof(value)
        assert u.GetWindowPlacement(hwnd,c.byref(value))
        r=value.rcNormalPosition
        return [r.left,r.top,r.right,r.bottom]
    root=output/"window-layout-settings";root.mkdir(exist_ok=True)
    environment=os.environ.copy();environment["LOCALAPPDATA"]=str(root)
    result={"scenario":"native window placement", "checks":[]}
    for app in ["DOC42","XLS42","PDF42","IMG42","PPT42","SCN42"]:
        process=None
        def launch():
            process=subprocess.Popen([str(bin_dir/(app+".exe")),"--language","en"],env=environment)
            if app in START_ACTIONS:
                return process,enter_editor(process,app,open_path=start_image(output) if app=="IMG42" else None)
            return process,modal(process,native_class="Suite42Native")
        preferences=root/"off42"/"Window Layout"/(app+".json")
        try:
            process,main=launch()
            assert u.SetWindowPos(main,None,70,80,800,560,0x14)
            expected=placement(main)
            assert expected[2]-expected[0]==800 and expected[3]-expected[1]==560
            def body_rect():
                children=windows(process.pid,main)
                body=next((h for h in children if u.IsWindowVisible(h)and u.GetDlgCtrlID(h)==102),None)or next((h for h in children if u.IsWindowVisible(h)and u.GetDlgCtrlID(h)==101),None)or next(h for h in children if u.IsWindowVisible(h)and'canvas'in classname(h).lower())
                value=w.RECT();assert u.GetWindowRect(body,c.byref(value));return(value.left,value.top,value.right-value.left,value.bottom-value.top)
            def hidden_panels():
                children=windows(process.pid,main)
                # The caption and its menus stay visible when the panels are hidden.
                return not toolbar_buttons(main, app) and not any(
                    classname(h).lower() == 'static' and u.GetDlgCtrlID(h) == 0 and u.GetParent(h) == main
                    for h in children)
            fixture = audit_chrome_structure(process,main,app,result,output)
            caption=text(main);history=[u.GetMenuState(window_menu(main),i,0)for i in(4,5)];before=body_rect()
            toggles=[i for i in(65503,65502,65501,65500)if u.GetMenuState(window_menu(main),i,0)&3==0]
            assert 65501 in toggles
            if 65502 not in toggles:
                assert not toolbar_buttons(main, app), app+' disabled a populated toolbar'
            names={65503:'sidebar',65502:'toolbar',65501:'status',65500:'rulers'}
            for identifier in toggles:
                assert u.GetMenuState(window_menu(main),identifier,0)&8
                command(main,identifier);wait_for(lambda:u.GetMenuState(window_menu(main),identifier,0)&8==0,'panel hidden '+str(identifier)+' '+app,process)
            wait_for(hidden_panels,'toolbar/status hidden '+app,process)
            assert u.GetMenuState(window_menu(main), 2, 0) != 0xffffffff, (app, 'File > Save missing with panels hidden')
            after=body_rect();assert after[0]<=before[0]and after[1]<=before[1]and after[2]>=before[2]and after[3]>=before[3],(app,before,after)
            assert text(main)==caption and[u.GetMenuState(window_menu(main),i,0)for i in(4,5)]==history
            stored=json.loads(preferences.read_text(encoding='utf-8'));assert all(stored['panels'][names[i]]is False for i in toggles)
            if app in{'DOC42','XLS42'}:capture_window(main,output/(app+'-panels-hidden.bmp'))
            u.PostMessageW(main,WM_CLOSE,0,0);process.wait(timeout=5)
            process,main=launch();wait_for(hidden_panels,'panel preferences restored '+app,process)
            # A fresh process starts untitled. Compare the restored panels, caption and
            # history on the same clean document used for the original measurements.
            if fixture is not None:
                open_fixture(process, main, fixture)
            assert all(u.GetMenuState(window_menu(main),i,0)&8==0 for i in toggles)
            for identifier in toggles:
                command(main,identifier);wait_for(lambda:u.GetMenuState(window_menu(main),identifier,0)&8,'panel restored '+str(identifier)+' '+app,process)
            wait_for(lambda:body_rect()==before,'exact document area restored '+app,process)
            assert text(main)==caption and[u.GetMenuState(window_menu(main),i,0)for i in(4,5)]==history
            result['checks'].append(app+': toolbar/status and available sidebar/rulers toggle through View, reclaim document area, preserve caption/history, persist across relaunch and restore exact geometry')
            u.PostMessageW(main,WM_CLOSE,0,0);process.wait(timeout=5)
            saved=json.loads(preferences.read_text(encoding="utf-8"))
            assert saved=={"version":1,"normal":expected,"maximized":False}
            process,main=launch()
            wait_for(lambda: placement(main)==expected and not u.IsZoomed(main),"restored normal frame "+app,process)
            u.ShowWindow(main,3)
            wait_for(lambda: u.IsZoomed(main),"maximized frame "+app,process)
            u.PostMessageW(main,WM_CLOSE,0,0);process.wait(timeout=5)
            saved=json.loads(preferences.read_text(encoding="utf-8"))
            assert saved["maximized"] and saved["normal"]==expected
            process,main=launch()
            wait_for(lambda: u.IsZoomed(main),"restored maximized state "+app,process)
            u.ShowWindow(main,9)
            wait_for(lambda: placement(main)==expected and not u.IsZoomed(main),"maximized window restores original normal bounds "+app,process)
            u.PostMessageW(main,WM_CLOSE,0,0);process.wait(timeout=5)
            preferences.write_text(json.dumps({"version":1,"normal":[100000,100000,100800,100560],"maximized":False}),encoding="utf-8")
            process,main=launch()
            wait_for(lambda: bool(u.MonitorFromWindow(main,0)),"offscreen saved position relocated to a current monitor "+app,process)
            assert placement(main)!=[100000,100000,100800,100560]
            u.PostMessageW(main,WM_CLOSE,0,0);process.wait(timeout=5)
            result["checks"].append(app+": normal bounds, maximize/restore and offscreen recovery survive real process restarts")
        finally:
            if process and process.poll() is None:process.terminate();process.wait(timeout=5)
    return result


def audit_chrome_structure(process, main, app, result, output=None):
    """Title row, one toolbar strip, flat panels and app-specific structure of the shared OFF42 chrome."""
    GWL_STYLE, GWL_EXSTYLE, WS_EX_CLIENTEDGE = -16, -20, 0x200
    LBS_OWNERDRAWFIXED, LBS_HASSTRINGS, LBS_MULTICOLUMN = 0x10, 0x40, 0x200
    u.GetWindowLongW.argtypes, u.GetWindowLongW.restype = [w.HWND, c.c_int], c.c_long
    u.GetMenuItemCount.argtypes = [w.HMENU]
    u.GetSubMenu.argtypes, u.GetSubMenu.restype = [w.HMENU, c.c_int], w.HMENU
    def rect(h):
        value = w.RECT()
        assert u.GetWindowRect(h, c.byref(value))
        return value
    frame = rect(main)
    client = w.RECT()
    assert u.GetClientRect(main, c.byref(client))
    origin = w.POINT(0, 0)
    u.ClientToScreen.argtypes = [w.HWND, c.POINTER(w.POINT)]
    assert u.ClientToScreen(main, c.byref(origin))
    # Save stays in File. The custom title row now contains the menus and window controls.
    assert not u.IsWindowVisible(u.GetDlgItem(main, 2)), (app, "unexpected title Save button")
    assert u.GetMenuState(window_menu(main), 2, 0) != 0xffffffff, (app, "File > Save missing")
    close = next(h for h in windows_for_dialog(main) if classname(h) == "Button" and text(h) == "Close" and u.GetParent(h) == main)
    box = rect(close)
    # One toolbar strip in a single row below the title row: Undo and Redo first.
    undo, redo = u.GetDlgItem(main, 4), u.GetDlgItem(main, 5)
    assert undo and redo and classname(undo) == "Button" and classname(redo) == "Button", (app, "Undo/Redo toolbar buttons")
    assert text(undo) == "Undo" and text(redo) == "Redo"
    strip_buttons = toolbar_buttons(main, app)
    assert undo in strip_buttons and redo in strip_buttons, (app, "hidden Undo/Redo")
    tops = {rect(h).top for h in strip_buttons}
    assert len(tops) == 1 and min(tops) > box.top, (app, "toolbar is not one strip below the title row", sorted(tops))
    assert rect(undo).left < rect(redo).left and all(rect(undo).left <= rect(h).left for h in strip_buttons), (app, "Undo does not lead the strip")
    assert bool(u.IsWindowEnabled(undo)) == (u.GetMenuState(window_menu(main), 4, 0) & 3 == 0), (app, "Undo button and menu disagree")
    # The primary action is text-sized. The other commands use 32 by 28 DIP icon cells.
    primary = {"SCN42": 19, "PPT42": 41, "LBL42": 33}.get(app)
    icons = [h for h in strip_buttons if u.GetDlgCtrlID(h) not in (primary, 65520)]
    u.GetDpiForWindow.argtypes, u.GetDpiForWindow.restype = [w.HWND], w.UINT
    scale = u.GetDpiForWindow(main) / 96
    icon_cell = round(32 * scale), round(28 * scale)
    sizes = {text(h): (rect(h).right - rect(h).left, rect(h).bottom - rect(h).top) for h in icons}
    text_buttons = {name: size for name, size in sizes.items() if any(abs(a - b) > 1 for a, b in zip(size, icon_cell))}
    assert not text_buttons, (app, "toolbar commands drawn as text buttons", icon_cell, text_buttons)
    assert all(text(h).strip() for h in strip_buttons), (app, "toolbar icon button without an accessible name")
    tooltips = []
    @c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    def collect_tooltips(hwnd, _):
        owner = w.DWORD()
        u.GetWindowThreadProcessId(hwnd, c.byref(owner))
        if owner.value == process.pid and classname(hwnd) == "tooltips_class32" and u.GetWindow(hwnd, 4) == main:  # GW_OWNER
            tooltips.append(hwnd)
        return True
    u.GetWindow.argtypes, u.GetWindow.restype = [w.HWND, w.UINT], w.HWND
    u.EnumWindows(collect_tooltips, 0)
    tool_count = max((u.SendMessageW(h, 0x40D, 0, 0) for h in tooltips), default=0)  # TTM_GETTOOLCOUNT
    assert tool_count >= len(icons), (app, "toolbar icon buttons without tooltips", tool_count, len(icons))
    # Flat panels: no sunken client edges on the side list, the editor or the table.
    for identifier in (100, 101, 102):
        control = u.GetDlgItem(main, identifier)
        if control and classname(control).lower() in {"listbox", "edit", "richedit50w", "syslistview32"}:
            assert not u.GetWindowLongW(control, GWL_EXSTYLE) & WS_EX_CLIENTEDGE, (app, identifier, "sunken border")
    listing = u.GetDlgItem(main, 100)
    style = u.GetWindowLongW(listing, GWL_STYLE)
    assert style & LBS_OWNERDRAWFIXED and style & LBS_HASSTRINGS, (app, "side list is not drawn by the shared chrome")
    checks = ["File > Save and custom title row", "single toolbar strip led by Undo/Redo", "flat owner-drawn side list"]
    if app == "XLS42":
        grid, editor, add = rect(u.GetDlgItem(main, 102)), rect(u.GetDlgItem(main, 101)), u.GetDlgItem(main, 20)
        tabs = rect(listing)
        assert style & LBS_MULTICOLUMN and u.IsWindowVisible(listing), "sheet list is not a tab strip"
        assert tabs.top >= grid.bottom and tabs.bottom <= origin.y + client.bottom, ("sheet tabs are not below the grid", tabs.top, grid.bottom)
        assert add and text(add) == "Add sheet" and u.IsWindowVisible(add) and rect(add).right <= tabs.left and abs(rect(add).top - tabs.top) < 12, "sheet + button"
        assert editor.bottom <= grid.top and editor.top > box.bottom and editor.right - editor.left > (client.right - client.left) // 2, ("formula bar is not above the grid", editor.top, editor.bottom, grid.top)
        assert grid.left - origin.x <= 1 and origin.x + client.right - grid.right <= 1, "grid is not full width"
        # A new workbook opens at A1: the grid created before layout must not scroll row 1 and column A away.
        u.GetScrollPos.argtypes = [w.HWND, c.c_int]
        grid_window = u.GetDlgItem(main, 102)
        offsets = (u.GetScrollPos(grid_window, 0), u.GetScrollPos(grid_window, 1))
        assert offsets == (0, 0), ("new workbook grid is scrolled past A1", offsets)
        checks.append("formula bar above a full-width grid scrolled to A1, sheet tabs with + below it")
        # No status row: the sheet-tab bar is the last strip above the window's bottom edge, nothing sits below it,
        # and the status line never repeats the sheet name (the tab) or the cell address (the name box).
        bottom = origin.y + client.bottom
        assert 0 <= bottom - tabs.bottom <= 1, ("status row below the sheet tabs", tabs.bottom, bottom)
        below = [(classname(h), u.GetDlgCtrlID(h)) for h in windows(process.pid, main)
                 if u.IsWindowVisible(h) and rect(h).bottom > rect(h).top and rect(h).top >= tabs.bottom - 1]
        assert not below, ("controls below the sheet-tab bar", below)
        name_box = u.GetDlgItem(main, 104)
        assert name_box and classname(name_box).lower() == "static" and u.IsWindowVisible(name_box), "native name box"
        assert text(name_box) == "A1" and rect(name_box).bottom <= grid.top, ("name box", text(name_box))
        length = u.SendMessageW(listing, 0x18A, 0, 0)  # LB_GETTEXTLEN of the first sheet tab
        buffer = c.create_unicode_buffer(max(length, 0) + 1)
        u.SendMessageW(listing, 0x189, 0, c.cast(buffer, c.c_void_p).value)
        sheet = buffer.value
        assert sheet, "first sheet tab name"
        def statuses():
            # windows() lists visible windows only: a hidden chip shows nothing.
            return [h for h in windows(process.pid, main) if classname(h).lower() == "static" and u.GetDlgCtrlID(h) != 104]
        def status_texts():
            return [text(h) for h in statuses() if text(h)]
        def repeats(value):
            return sheet in value or re.search(r"\b\$?[A-Z]{1,3}\$?[0-9]+\b", value)
        assert not any(repeats(value) for value in status_texts()), ("status repeats the sheet or cell", sheet, status_texts())
        # A shift-selected numeric range puts "Sum · Count" in a chip at the right end of the tab bar.
        fixture = (output or Path(os.environ.get("TEMP", "."))) / "chrome-selection-sum.csv"
        fixture.write_text("Amount\n7000\n8000\n7000\n9500\nNote\n", encoding="utf-8")
        open_fixture(process, main, fixture)
        wait_for(lambda: text(name_box) == "A1", "fixture opens at A1 in the name box", process)
        u.keybd_event.argtypes = [c.c_ubyte, c.c_ubyte, w.DWORD, c.c_size_t]
        def key(code, flags=0):
            u.keybd_event(code, 0, flags, 0)
            u.keybd_event(code, 0, flags | 2, 0)
        u.GetForegroundWindow.restype = w.HWND
        u.SetForegroundWindow(main)
        point = ((25 + 6) << 16) | (64 + 8)  # inside A1, just past the column and row headers
        assert u.PostMessageW(grid_window, 0x201, 1, point) and u.PostMessageW(grid_window, 0x202, 0, point)
        wait_for(lambda: text(name_box) == "A1" and u.GetForegroundWindow() == main, "grid focused at A1", process)
        key(0x28, 1)  # Down
        wait_for(lambda: text(name_box) == "A2", "A2 selected", process)
        assert not any(repeats(value) for value in status_texts()), ("status repeats the cell", status_texts())
        u.keybd_event(0x10, 0, 0, 0)  # Shift held for three Down presses
        try:
            for _ in range(3):
                key(0x28, 1)
        finally:
            u.keybd_event(0x10, 0, 2, 0)
        wait_for(lambda: text(name_box) == "A2:A5", "shift-selected A2:A5", process)
        chip = wait_for(lambda: next((h for h in statuses() if text(h)), None), "selection chip", process)
        assert text(chip) == "Sum: 31,500 · Count: 4 · Modified", ("selection chip text", text(chip))
        tabs = rect(listing)
        box_chip = rect(chip)
        assert tabs.top - 1 <= box_chip.top and box_chip.bottom <= bottom and box_chip.left >= tabs.right, ("chip is not in the tab bar", (box_chip.left, box_chip.top, box_chip.right, box_chip.bottom), (tabs.left, tabs.top, tabs.right, tabs.bottom))
        assert box_chip.right <= origin.x + client.right and 0 <= bottom - tabs.bottom <= 1, "chip or tabs moved into a new row"
        assert not repeats(text(chip)), ("chip repeats the sheet or cell", text(chip))
        checks.append("no status row below the last strip (sheet tabs), status never repeats sheet or cell, native name box, shift-selected numbers show Sum · Count in a chip inside the tab bar")
    if app == "PPT42":
        u.SendMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
        height = u.SendMessageW(listing, 0x1A1, 0, 0)  # LB_GETITEMHEIGHT
        assert height > 60 and rect(listing).right - rect(listing).left > 150, ("slide strip has no thumbnails", height)
        checks.append("slide strip with thumbnail rows")
    file_menu = u.GetSubMenu(window_menu(main), 0)
    formats = [u.GetMenuState(window_menu(main), 63800 + i, 0) for i in range(3)]
    if formats[0] != 0xFFFFFFFF:
        assert u.GetMenuState(window_menu(main), 65507, 0) != 0xFFFFFFFF, (app, "Save As dialog entry missing from the format submenu")
        checks.append("File > Save As submenu lists the save formats")
    assert u.GetMenuItemCount(file_menu) > 0
    result["checks"].append(app + ": " + ", ".join(checks))
    if output:
        time.sleep(0.3)
        capture_window(main, output / (app + "-chrome.bmp"))
    if app == "XLS42":
        # The workbook keeps its selection, so the shift-selection marks it edited: reopen the fixture through the
        # normal discard prompt so the panel checks that follow start from a clean, closable window.
        open_fixture(process, main, fixture)
        wait_for(lambda: text(name_box) == "A1" and not modified(main), "selection fixture reopened clean", process)
        return fixture


def audit_dark_mode(bin_dir, output):
    """Switch the current user's app mode through the registry and check that chrome follows while content stays paper."""
    import winreg
    dwm = c.WinDLL("dwmapi")
    dwm.DwmGetWindowAttribute.argtypes = [w.HWND, w.DWORD, c.c_void_p, w.DWORD]
    dwm.DwmGetWindowAttribute.restype = c.c_long
    gdi = c.WinDLL("gdi32", use_last_error=True)
    u.GetWindowRect.argtypes = [w.HWND, c.POINTER(w.RECT)]
    u.GetDC.argtypes, u.GetDC.restype = [w.HWND], w.HDC
    u.ReleaseDC.argtypes = [w.HWND, w.HDC]
    u.PrintWindow.argtypes = [w.HWND, w.HDC, w.UINT]
    gdi.CreateCompatibleDC.argtypes, gdi.CreateCompatibleDC.restype = [w.HDC], w.HDC
    gdi.CreateCompatibleBitmap.argtypes, gdi.CreateCompatibleBitmap.restype = [w.HDC, c.c_int, c.c_int], w.HBITMAP
    gdi.SelectObject.argtypes, gdi.SelectObject.restype = [w.HDC, w.HANDLE], w.HANDLE
    gdi.GetPixel.argtypes, gdi.GetPixel.restype = [w.HDC, c.c_int, c.c_int], w.DWORD
    gdi.DeleteObject.argtypes, gdi.DeleteDC.argtypes = [w.HANDLE], [w.HDC]
    path = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"
    name = "AppsUseLightTheme"

    def rect(hwnd):
        value = w.RECT()
        assert u.GetWindowRect(hwnd, c.byref(value))
        return value

    def luminance(main, control):
        """Average a 3x3 patch near the right end of a control, rendered through PrintWindow."""
        frame, box = rect(main), rect(control)
        width, height = frame.right - frame.left, frame.bottom - frame.top
        screen = u.GetDC(None)
        target = gdi.CreateCompatibleDC(screen)
        bitmap = gdi.CreateCompatibleBitmap(screen, width, height)
        previous = gdi.SelectObject(target, bitmap)
        try:
            assert u.PrintWindow(main, target, 2), "PrintWindow failed"
            x = box.right - frame.left - 8
            y = (box.top + box.bottom) // 2 - frame.top
            values = []
            for dx in (-1, 0, 1):
                for dy in (-1, 0, 1):
                    colour = gdi.GetPixel(target, x + dx, y + dy)
                    values.append(((colour & 0xFF) + (colour >> 8 & 0xFF) + (colour >> 16 & 0xFF)) / 3)
            return sum(values) / len(values)
        finally:
            gdi.SelectObject(target, previous)
            gdi.DeleteObject(bitmap)
            gdi.DeleteDC(target)
            u.ReleaseDC(None, screen)

    def luminance_at(main, x, y):
        """Average a 3x3 patch at client point (x, y), rendered through PrintWindow."""
        frame = rect(main)
        point = w.POINT(x, y)
        u.ClientToScreen.argtypes = [w.HWND, c.POINTER(w.POINT)]
        assert u.ClientToScreen(main, c.byref(point))
        width, height = frame.right - frame.left, frame.bottom - frame.top
        screen = u.GetDC(None)
        target = gdi.CreateCompatibleDC(screen)
        bitmap = gdi.CreateCompatibleBitmap(screen, width, height)
        previous = gdi.SelectObject(target, bitmap)
        try:
            assert u.PrintWindow(main, target, 2), "PrintWindow failed"
            values = []
            for dx in (-1, 0, 1):
                for dy in (-1, 0, 1):
                    colour = gdi.GetPixel(target, point.x - frame.left + dx, point.y - frame.top + dy)
                    values.append(((colour & 0xFF) + (colour >> 8 & 0xFF) + (colour >> 16 & 0xFF)) / 3)
            return sum(values) / len(values)
        finally:
            gdi.SelectObject(target, previous)
            gdi.DeleteObject(bitmap)
            gdi.DeleteDC(target)
            u.ReleaseDC(None, screen)

    def caption_dark(main):
        value = c.c_int(-1)
        result = dwm.DwmGetWindowAttribute(main, 20, c.byref(value), 4)
        return None if result != 0 else bool(value.value)

    def set_mode(light):
        with winreg.CreateKeyEx(winreg.HKEY_CURRENT_USER, path, 0, winreg.KEY_SET_VALUE) as key:
            winreg.SetValueEx(key, name, 0, winreg.REG_DWORD, int(light))

    def broadcast(main):
        message = c.create_unicode_buffer("ImmersiveColorSet")
        result = c.c_size_t()
        assert u.SendMessageTimeoutW(main, 0x1A, 0, c.cast(message, c.c_void_p).value, 2, 5000, c.byref(result))

    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, path) as key:
            original = winreg.QueryValueEx(key, name)[0]
    except FileNotFoundError:
        original = None
    root = output / "dark-mode-settings"
    root.mkdir(exist_ok=True)
    environment = os.environ.copy()
    environment["LOCALAPPDATA"] = str(root)
    result = {"scenario": "system dark mode", "checks": [], "notes": []}
    try:
        for app in ["DOC42", "XLS42", "PDF42", "IMG42", "PPT42", "SCN42"]:
            process = None
            try:
                set_mode(False)
                process = subprocess.Popen([str(bin_dir / (app + ".exe")), "--language", "en"], env=environment)
                if app in START_ACTIONS:
                    start = modal(process, native_class="Suite42Start")
                    check_start_window(process, start, app)

                    def start_state(dark):
                        client = w.RECT()
                        u.GetClientRect(start, c.byref(client))
                        caption = caption_dark(start)
                        # The left column below its actions' left edge, and the right side above the tabs.
                        surfaces = [luminance_at(start, 8, client.bottom // 2), luminance_at(start, client.right - 40, 6)]
                        ok = (caption is None or caption == dark) and all(v < 80 if dark else v > 170 for v in surfaces)
                        return ok, (caption, [round(v) for v in surfaces])

                    seen = {}
                    def start_reached(dark):
                        ok, observed = start_state(dark)
                        seen["observed"] = observed
                        return ok
                    wait_for(lambda: start_reached(True), app + " dark start window at launch", process, timeout=10)
                    capture_window(start, output / (app + "-start-dark.bmp"))
                    set_mode(True)
                    broadcast(start)
                    wait_for(lambda: start_reached(False), app + " light start window after ImmersiveColorSet", process, timeout=10)
                    set_mode(False)
                    broadcast(start)
                    wait_for(lambda: start_reached(True), app + " dark start window restored live", process, timeout=10)
                    result["checks"].append(app + ": dark start window caption, left column and right side at launch, live switch to light and back"
                                            + f"; last observed {seen['observed']}")
                    main = enter_editor(process, app, open_path=start_image(output) if app == "IMG42" else None, start=start)
                else:
                    main = modal(process, native_class="Suite42Native")
                # XLS42 has no status row: its bottom chrome is the sheet-tab bar (100), which holds the status chip.
                status = wait_for(lambda: u.GetDlgItem(main, 100) if app == "XLS42" else max((h for h in windows(process.pid, main) if classname(h).lower() == "static"),
                                              key=lambda h: rect(h).bottom, default=None), "status bar " + app, process)
                content = next((h for h in windows(process.pid, main) if u.GetDlgCtrlID(h) == 101), None) if app == "DOC42" else None

                undo = u.GetDlgItem(main, 4)

                def state(dark):
                    caption = caption_dark(main)
                    chrome = luminance(main, status)
                    # PrintWindow can paint the parent background over the page after a theme switch.
                    # Read the blank document directly from its visible native editor.
                    paper = None
                    if content:
                        dc = u.GetDC(content)
                        try:
                            # Pages clips the edit control to the visible part of the active page.
                            clip = w.RECT()
                            gdi.GetClipBox.argtypes = [w.HDC, c.POINTER(w.RECT)]
                            assert gdi.GetClipBox(dc, c.byref(clip)), "cannot read editor clipping region"
                            colour = gdi.GetPixel(dc, (clip.left + clip.right) // 2, (clip.top + clip.bottom) // 2)
                            paper = 0 if colour == 0xffffffff else ((colour & 255) + (colour >> 8 & 255) + (colour >> 16 & 255)) / 3
                        finally:
                            u.ReleaseDC(content, dc)
                    # Sample the margins before the app mark and Undo, outside coloured action buttons.
                    title = luminance_at(main, 6, 26)
                    strip_box = rect(undo)
                    origin = w.POINT(0, 0)
                    u.ClientToScreen(main, c.byref(origin))
                    strip = luminance_at(main, 5, (strip_box.top + strip_box.bottom) // 2 - origin.y)
                    surfaces = [chrome, title, strip]
                    ok = (caption is None or caption == dark) and all(v < 80 if dark else v > 170 for v in surfaces)
                    return ok and (paper is None or paper > 160), (caption, [round(v) for v in surfaces], paper and round(paper))

                last = {}
                def reached(dark):
                    ok, observed = state(dark)
                    last["observed"] = observed
                    return ok
                try:
                    wait_for(lambda: reached(True), app + " dark chrome at launch", process, timeout=10)
                except AssertionError as error:
                    raise AssertionError((app, "dark chrome at launch", last["observed"])) from error
                if last["observed"][0] is None:
                    result["notes"].append(app + ": DwmGetWindowAttribute(20) unavailable; caption not read back")
                capture_window(main, output / (app + "-dark.bmp"))
                set_mode(True)
                broadcast(main)
                wait_for(lambda: reached(False), app + " light chrome after ImmersiveColorSet", process, timeout=10)
                set_mode(False)
                broadcast(main)
                try:
                    wait_for(lambda: reached(True), app + " dark chrome restored live", process, timeout=10)
                except AssertionError as error:
                    raise AssertionError((app, "dark chrome after switch", last["observed"])) from error
                result["checks"].append(app + ": dark caption/status bar/title row/toolbar strip at launch, live switch to light and back via "
                                        "WM_SETTINGCHANGE ImmersiveColorSet" + ("; document editor stays white" if content else "")
                                        + f"; last observed {last['observed']}")
                u.PostMessageW(main, WM_CLOSE, 0, 0)
                process.wait(timeout=5)
            finally:
                if process and process.poll() is None:
                    process.terminate()
                    process.wait(timeout=5)
    finally:
        if original is None:
            try:
                with winreg.OpenKey(winreg.HKEY_CURRENT_USER, path, 0, winreg.KEY_SET_VALUE) as key:
                    winreg.DeleteValue(key, name)
            except FileNotFoundError:
                pass
        else:
            set_mode(bool(original))
    return result


def audit_language_picker(bin_dir, output):
    root = output / "language-picker-settings"
    root.mkdir(exist_ok=True)
    environment = os.environ.copy()
    environment["LOCALAPPDATA"] = str(root)
    source = output / ("language-picker-" + uuid.uuid4().hex + ".rtf")
    source.write_bytes(br"{\rtf1\ansi Language seed}")
    process = subprocess.Popen([str(bin_dir / "DOC42.exe"), "--language", "en", "--", str(source)], env=environment)
    child = None
    result = {"scenario": "shared language picker", "checks": []}
    try:
        main = modal(process, native_class="Suite42Native")
        wait_for(lambda: source.name in text(main), "language source opened", process)
        set_text(u.GetDlgItem(main, 101), "unsaved own text")
        wait_for(lambda: modified(main), "language source dirty", process)
        preferences = root / "off42" / "Preferences" / "language.json"
        command(main, 64008)  # Native Russian entry in View > Language.
        confirmation = modal(process, native_class="#32770")
        click(confirmation, 2)
        wait_for(lambda: u.IsWindowEnabled(main), "language switch cancelled", process)
        assert not preferences.exists() and text(u.GetDlgItem(main, 101)) == "unsaved own text"
        result["checks"].append("Cancel retains unsaved text, original process and original shared language")
        command(main, 64008)
        confirmation = modal(process, native_class="#32770")
        click(confirmation, 7)
        # The app deliberately starts a new process. Identify it by the unique test-owned filename.
        until = time.monotonic() + 25
        replacement = []
        @c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
        def collect(hwnd, _):
            if u.IsWindowVisible(hwnd) and classname(hwnd) == "Suite42Native" and source.name in text(hwnd):
                pid = w.DWORD()
                u.GetWindowThreadProcessId(hwnd, c.byref(pid))
                if pid.value != process.pid:
                    replacement.append((hwnd, pid.value))
            return True
        while time.monotonic() < until and not replacement:
            u.EnumWindows(collect, 0)
            time.sleep(0.05)
        assert len(replacement) == 1, "Language switch did not reopen the saved test document"
        process.wait(timeout=5)
        child = OwnedChildProcess(replacement[0][1])
        main = replacement[0][0]
        wait_for(lambda: text(u.GetDlgItem(main, 101)) == "Language seed", "replacement process opens saved document", child)
        assert json.loads(preferences.read_text(encoding="utf-8")) == {"version": 1, "language": "ru"}
        assert u.GetMenuState(window_menu(main), 64008, 0) & 8
        result["checks"].append("Discard restarts into selected language and reopens unchanged saved source")
        u.PostMessageW(main, WM_CLOSE, 0, 0)
        child.wait(timeout=5)
        child.close_handle()
        child = None
        for app in ["DOC42", "XLS42", "PDF42", "IMG42", "PPT42", "SCN42"]:
            next_process = subprocess.Popen([str(bin_dir / (app + ".exe"))], env=environment)
            try:
                if app in START_ACTIONS:
                    main = enter_editor(next_process, app, language="ru", open_path=start_image(output) if app == "IMG42" else None)
                else:
                    main = modal(next_process, native_class="Suite42Native")
                wait_for(lambda: bool(u.GetMenuState(window_menu(main), 64008, 0) & 8), "shared language read on next app launch", next_process)
                label = c.create_unicode_buffer(256)
                assert u.GetMenuStringW(window_menu(main), 0, label, len(label), 0x400)
                assert label.value.replace("&", "") == "Файл", (app, label.value)
                u.PostMessageW(main, WM_CLOSE, 0, 0)
                next_process.wait(timeout=5)
            finally:
                if next_process.poll() is None:
                    next_process.terminate()
                    next_process.wait(timeout=5)
        result["checks"].append("all six apps read the shared saved language on their next launch (start windows and menus in Russian)")
        # The language moved off the start window into Settings (approved 2026-12-08): the start window shows none.
        next_process = subprocess.Popen([str(bin_dir / "DOC42.exe")], env=environment)
        restarted = None
        try:
            start = modal(next_process, native_class="Suite42Start")
            check_start_window(next_process, start, "DOC42", language="ru")
            u.PostMessageW(start, WM_CLOSE, 0, 0)
            next_process.wait(timeout=5)
            result["checks"].append("start window in the saved language has no Language button (Settings carries it)")
        finally:
            if next_process.poll() is None:
                next_process.terminate()
                next_process.wait(timeout=5)
            if restarted is not None:
                if restarted.poll() is None:
                    restarted.terminate()
                restarted.close_handle()
        assert source.read_bytes() == br"{\rtf1\ansi Language seed}"
        return result
    finally:
        if process.poll() is None:
            process.terminate()
            process.wait(timeout=5)
        if child is not None:
            if child.poll() is None:
                child.terminate()
                child.wait(timeout=5)
            child.close_handle()


def audit_virtual_rescan(binary,output):
    """Exercise STA/WIC acquisition and the real rescan UI with an explicit virtual source, not hardware."""
    root=output/'virtual-rescan-settings';root.mkdir(exist_ok=True)
    fixture=output/'virtual-rescan.png';width,height=40,20
    pixels=b''.join(bytes([255,220,0,255]if x<20 else[140,20,220,255])for y in range(height)for x in range(width))
    write_png(fixture,width,height,pixels)
    density=struct.pack('>IIB',round(300/0.0254),round(600/0.0254),1)
    chunk=struct.pack('>I',9)+b'pHYs'+density+struct.pack('>I',zlib.crc32(b'pHYs'+density)&0xffffffff)
    data=fixture.read_bytes();fixture.write_bytes(data[:33]+chunk+data[33:])
    source=output/'virtual-rescan-before.scn42';data=bytearray(b'SCN42\0\x04\0'+struct.pack('<I',3))
    for index,color in enumerate([[255,0,0,255],[0,160,40,255],[0,0,255,255]]):
        data.extend(struct.pack('<QIIII',index+1,32,24,150+index*50,200+index*50));data.extend(bytes(color)*(32*24))
        language=b'eng'if index==1 else b'';data.extend(struct.pack('<I',len(language)));data.extend(language)
        data.extend(struct.pack('<I',1 if index==1 else 0))
        if index==1:data.extend(struct.pack('<IIIII',1,1,10,5,3)+b'OLD')
    source.write_bytes(data);original=bytes(data)
    def pages(data):
        assert data[:8]==b'SCN42\0\x04\0';count=struct.unpack_from('<I',data,8)[0];position=12;result=[]
        for _ in range(count):
            identity,wid,hei,dx,dy=struct.unpack_from('<QIIII',data,position);position+=24
            samples=data[position:position+wid*hei*4];assert len(samples)==wid*hei*4;position+=len(samples)
            length=struct.unpack_from('<I',data,position)[0];position+=4;language=data[position:position+length];position+=length
            words=[];word_count=struct.unpack_from('<I',data,position)[0];position+=4
            for _ in range(word_count):
                x,y,wid_word,hei_word,length=struct.unpack_from('<IIIII',data,position);position+=20
                words.append((x,y,wid_word,hei_word,data[position:position+length]));position+=length
            result.append({'id':identity,'size':(wid,hei),'dpi':(dx,dy),'pixels':samples,'language':language,'words':words})
        assert position==len(data);return result
    before=pages(original);release=output/'virtual-rescan-release';release.unlink(missing_ok=True)
    environment=os.environ.copy();environment.update({'LOCALAPPDATA':str(root),'OFF42_AUDIT_OUTPUT':str(output),'OFF42_WIA_AUDIT_IMAGE':str(fixture),'OFF42_WIA_AUDIT_RELEASE':str(release)})
    process=subprocess.Popen([str(binary),'--language','en','--',str(source)],env=environment)
    try:
        main=modal(process,native_class='Suite42Native');wait_for(lambda:source.name in text(main)and u.IsWindowEnabled(main),'virtual rescan source opened',process)
        def select(index):
            u.SendMessageW(u.GetDlgItem(main,100),0x186,index,0);command(main,100|(1<<16))
        def status(part):return any(part in text(h)for h in windows(process.pid,main))
        def signal(mode):
            temporary=release.with_suffix('.tmp');temporary.write_text(mode,encoding='ascii');os.replace(temporary,release)
        def saved(name):
            path=output/name;save_as(main);choose_file(process,path);output_ready(process,main,path,b'SCN42\0\x04\0');return path.read_bytes()
        assert saved('virtual-rescan-loaded.scn42')==original,'Opening the fixture lost its original OCR or page metadata'
        select(1);wait_for(lambda:u.SendMessageW(u.GetDlgItem(main,100),0x188,0,0)==1,'rescan target selected',process)
        command(main,39);wait_for(lambda:u.GetMenuState(window_menu(main),39,0)&3,'rescan disables duplicate acquisition',process)
        assert not modified(main)and source.read_bytes()==original
        select(0);signal('acquire');wait_for(lambda:u.GetMenuState(window_menu(main),39,0)&3==0 and modified(main),'virtual WIC acquisition committed',process)
        after_bytes=saved('virtual-rescan-after.scn42');after=pages(after_bytes)
        assert len(after)==3 and after[0]==before[0]and after[2]==before[2]
        assert after[1]['id']!=before[1]['id']and after[1]['size']==(width,height)and after[1]['pixels']==pixels and after[1]['dpi']==(300,600)
        assert not after[1]['words']and not after[1]['language']
        capture_window(main,output/'SCN42-virtual-rescan.bmp')
        command(main,4);assert saved('virtual-rescan-undo.scn42')==original
        command(main,5);assert saved('virtual-rescan-redo.scn42')==after_bytes
        select(1);release.unlink();command(main,39);wait_for(lambda:u.GetMenuState(window_menu(main),39,0)&3,'virtual canceled rescan pending',process)
        signal('cancel');wait_for(lambda:status('Scan cancelled or no pages acquired')and u.GetMenuState(window_menu(main),39,0)&3==0,'virtual cancellation processed',process)
        assert not modified(main)and saved('virtual-rescan-canceled.scn42')==after_bytes
        release.unlink();command(main,39);wait_for(lambda:u.GetMenuState(window_menu(main),39,0)&3,'late virtual scan pending',process)
        open_fixture(process,main,output/'virtual-rescan-after.scn42');signal('acquire')
        wait_for(lambda:status('Scan result discarded because the project changed'),'late virtual acquisition discarded after reopen',process)
        assert not modified(main)and saved('virtual-rescan-late.scn42')==after_bytes and source.read_bytes()==original
        return{'app':'SCN42','scenario':'virtual WIA rescan','sha256':hashlib.sha256(binary.read_bytes()).hexdigest(),'checks':['explicit virtual source through Windows STA/WIC, physical scanner not exercised; captured target survives selection change; exact replacement pixels/DPI and new identity; other pages preserved; old OCR cleared; one-step Undo/Redo restores every original byte; virtual Cancel and late acquisition after reopening preserve model/source; saves and reopen use normal dialogs']}
    finally:
        if process.poll()is None:
            process.terminate();process.wait(timeout=5)


def audit_recovery(binary,output):
    """Kill only the isolated audit process and recover through the real file/menu UI."""
    app=binary.stem;root=output/('recovery-settings-'+app);root.mkdir(exist_ok=True)
    environment=os.environ.copy();environment['LOCALAPPDATA']=str(root);environment['OFF42_RECOVERY_INTERVAL_MS']='1000'
    marker='RECOVERED-'+app;extension={'DOC42':'doc42','XLS42':'xls42','PDF42':'pdf','PPT42':'json','SCN42':'scn42','IMG42':'png'}[app]
    source=None;process=None;child=None
    if app=='DOC42':
        source=output/'recovery-original.rtf';source.write_bytes(br'{\rtf1\ansi ORIGINAL-DOC}')
    elif app=='XLS42':
        source=output/'recovery-original.csv';source.write_text('ORIGINAL-XLS,SECOND\n',encoding='utf-8')
    elif app=='PDF42':
        source=output/'recovery-original.pdf';minimal_pdf(source,['ORIGINAL-PDF'])
    elif app in{'SCN42','IMG42'}:
        source=output/'recovery-original.png';rgba=b''.join(bytes([255,0,0,255]if x<32 else[0,0,255,255])for y in range(32)for x in range(64));write_png(source,64,32,rgba)
    def launch(path=None,recovering=False):
        process=subprocess.Popen([str(binary),'--language','en']+(['--',str(path)]if path else[]),env=environment)
        if path is None and not recovering and app in START_ACTIONS:
            return process,enter_editor(process,app)
        main=wait_for(lambda:next((h for h in windows(process.pid)if classname(h)=='Suite42Native'),None),'recovery main window (possibly behind startup dialog)',process)
        # Recovery data (or a file) opens the document window directly: the start window never covers it.
        assert not any(classname(h)=='Suite42Start'for h in windows(process.pid)),'start window shown instead of the document window'

        if path:
            if app=='SCN42':wait_for(lambda:any('1 pages |'in text(h)for h in windows(process.pid,main)),'scan recovery fixture imported',process)
            else:wait_for(lambda:path.name in text(main)and u.IsWindowEnabled(main),'recovery source opened',process)
        return process,main
    def check_latest(process,main):
        if app in {'DOC42','XLS42'}:assert marker in text(u.GetDlgItem(main,101))
        elif app=='PPT42':
            command(main,24);dialog=modal(process,title='Edit slide text',native_class='Suite42InputDialog')
            assert text(u.GetDlgItem(dialog,100))==marker and text(u.GetDlgItem(dialog,101))=='LATEST'
            click(dialog,2);wait_for(lambda:u.IsWindowEnabled(main),'recovered slide text inspected',process)
    def records():return list((root/'off42'/'Recovery'/app).glob('*/document.off42r'))
    def complete_record():
        for path in records():
            try:
                data=path.read_bytes()
                if data[:8]!=b'OFF42RC1'or len(data)<12:continue
                size=struct.unpack_from('<I',data,8)[0];header=json.loads(data[12:12+size]);payload=data[12+size:]
                if len(payload)==header['length']and hashlib.sha256(payload).hexdigest()==header['sha256']:return path
            except(OSError,ValueError,KeyError):pass
        return None
    try:
        process,main=launch(source)
        if app in {'PPT42','SCN42'}:
            source=output/('recovery-original-'+app+'.'+extension);save_as(main);choose_file(process,source);output_ready(process,main,source,b'SCN42\0\x04\0'if app=='SCN42'else b'{')
            wait_for(lambda:source.name in text(main) and not modified(main),'baseline saved before crash',process)
        original=source.read_bytes()
        if app in {'PDF42','SCN42'}:u.SendMessageW(main,WM_COMMAND,10,0)
        elif app=='IMG42':u.SendMessageW(main,WM_COMMAND,11,0)
        elif app=='PPT42':fill_prompt(process,main,24,'Edit slide text',[marker,'LATEST'])
        else:replace_editor_text(u.GetDlgItem(main,101),marker)
        wait_for(lambda: modified(main),'document edited before backup',process)
        backup=wait_for(complete_record,'atomic recovery backup written',process,timeout=15)
        assert source.read_bytes()==original,'Backup changed the source'
        child=subprocess.Popen([str(binary),'--language','en'],env=environment);kind,child_main=start_or_main(child);time.sleep(0.25)
        assert u.IsWindowEnabled(child_main)and not any(classname(h)=='Suite42InputDialog'for h in windows(child.pid)),'Live session offered for recovery'
        if app in START_ACTIONS:
            # The live session's copy is locked, so there is nothing to recover: the launch shows the start window.
            assert kind=='Suite42Start'and not any(classname(h)=='Suite42Native'for h in windows(child.pid)),'Live session copy treated as recovery data'
            check_start_window(child,child_main,app)
        else:assert kind=='Suite42Native'
        u.PostMessageW(child_main,WM_CLOSE,0,0);child.wait(timeout=10);child=None
        process.terminate();process.wait(timeout=5);assert backup.is_file()
        if app=='DOC42':source.write_bytes(br'{\rtf1\ansi EXTERNAL-CHANGE}');original=source.read_bytes()
        process,main=launch(recovering=True);picker=modal(process,title='Recover Unsaved Document',native_class='Suite42InputDialog')
        selected=text(u.GetDlgItem(picker,100));assert source.name in selected
        click(picker,2);wait_for(lambda:gone(picker) and u.IsWindowEnabled(main),'recovery Cancel',process);assert backup.is_file()
        command(main,65505);finish_prompt(process,'Recover Unsaved Document',[selected,'Recover'])
        wait_for(lambda:text(main) == f'Untitled — {app}' and modified(main) and u.IsWindowEnabled(main),'recovered independent dirty copy',process)
        assert source.read_bytes()==original
        check_latest(process,main)
        capture_window(main,output/(app+'-recovered.bmp'))
        u.PostMessageW(main,WM_CLOSE,0,0)
        confirmation=wait_for(lambda:next((h for h in windows(process.pid)if classname(h)=='#32770'and all(u.GetDlgItem(h,i)for i in(2,6,7))),None),'close recovered copy asks to save',process)
        click(confirmation,2);wait_for(lambda:u.IsWindowEnabled(main),'recovered close Cancel',process)
        command(main,2);dialog=modal(process,title='Save As',native_class='#32770');click(dialog,2)
        wait_for(lambda:u.IsWindowEnabled(main) and modified(main),'recovered Save Cancel stays dirty',process)
        saved=output/('recovery-saved-'+app+'.'+extension);command(main,2);choose_file(process,saved);output_ready(process,main,saved,b'%PDF-'if app=='PDF42'else(b'SCN42\0\x04\0'if app=='SCN42'else(b'\x89PNG\r\n\x1a\n'if app=='IMG42'else b'{')))
        wait_for(lambda:saved.name in text(main) and not modified(main),'recovery saved at the chosen destination',process)
        if app in {'DOC42','XLS42','PPT42'}:assert marker in saved.read_text(encoding='utf-8')
        elif app=='PDF42':
            pdf=c.WinDLL(str(binary.parent/'pdfium.dll'));pdf.FPDF_LoadDocument.argtypes,pdf.FPDF_LoadDocument.restype=[c.c_char_p,c.c_char_p],c.c_void_p
            pdf.FPDF_LoadPage.argtypes,pdf.FPDF_LoadPage.restype=[c.c_void_p,c.c_int],c.c_void_p;pdf.FPDFPage_GetRotation.argtypes=[c.c_void_p];pdf.FPDF_ClosePage.argtypes=[c.c_void_p];pdf.FPDF_CloseDocument.argtypes=[c.c_void_p]
            pdf.FPDF_InitLibrary();document=pdf.FPDF_LoadDocument(str(saved).encode(),None);assert document;page=pdf.FPDF_LoadPage(document,0);assert page
            try:assert pdf.FPDFPage_GetRotation(page)==1,'Recovered rotation lost'
            finally:pdf.FPDF_ClosePage(page);pdf.FPDF_CloseDocument(document)
        elif app in{'SCN42','IMG42'}:
            if app=='IMG42':png=saved
            else:
                png=output/'recovery-scan-rotated.png';command(main,31);choose_file(process,png);output_ready(process,main,png,b'\x89PNG\r\n\x1a\n')
            width,height,pixels=png_pixels(png);expected=b''.join(rgba[((31-x)*64+y)*4:((31-x)*64+y)*4+4]for y in range(64)for x in range(32))
            assert(width,height,pixels)==(32,64,expected),'Recovered scan pixels lost'
        wait_for(lambda:not records(),'saved backups removed',process);assert source.read_bytes()==original
        u.PostMessageW(main,WM_CLOSE,0,0);process.wait(timeout=10)
        process,main=launch(saved);assert not modified(main)and not records()
        check_latest(process,main)
        u.PostMessageW(main,WM_CLOSE,0,0);process.wait(timeout=10)
        if app=='DOC42':
            saved_bytes=saved.read_bytes();process,main=launch(saved)
            replace_editor_text(u.GetDlgItem(main,101),marker+' SECOND')
            damaged=wait_for(complete_record,'second recovery copy',process,timeout=15)
            process.terminate();process.wait(timeout=5)
            payload=bytearray(damaged.read_bytes());payload[-1]^=1;damaged.write_bytes(payload)
            process,main=launch(recovering=True);picker=modal(process,title='Recover Unsaved Document',native_class='Suite42InputDialog')
            selected=text(u.GetDlgItem(picker,100));finish_prompt(process,'Recover Unsaved Document',[selected,'Delete Recovery Copy'])
            wait_for(lambda:not records()and u.IsWindowEnabled(main),'damaged recovery copy deleted',process)
            assert saved.read_bytes()==saved_bytes and source.read_bytes()==original
            u.PostMessageW(main,WM_CLOSE,0,0);process.wait(timeout=10)
        checks=['normal backup path with a one-second audit interval, active-window exclusion, forced process loss, startup/menu recovery, Cancel, independent dirty copy, close/Save Cancel, latest persisted data, selected destination, cleanup and reopen preserve the original']
        if app=='DOC42':checks.append('damaged recovery copy can be deleted without loading it or modifying the saved document/source')
        return{'app':app,'scenario':'crash recovery','checks':checks}
    finally:
        for target in(process,child):
            if target and target.poll()is None:target.terminate();target.wait(timeout=5)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--bin-dir", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--extended", action="store_true")
    parser.add_argument("--pictures", action="store_true")
    parser.add_argument("--technical-objects", action="store_true")
    parser.add_argument("--languages", action="store_true")
    parser.add_argument("--recents", action="store_true")
    parser.add_argument("--multiwindow", action="store_true")
    parser.add_argument("--window-layout", action="store_true")
    parser.add_argument("--dark-mode", action="store_true")
    parser.add_argument("--rich-search", action="store_true")
    parser.add_argument("--preset-shapes", action="store_true")
    parser.add_argument("--pdf-decorations", action="store_true")
    parser.add_argument("--pdf-comparison", action="store_true")
    parser.add_argument("--pdf-merge", action="store_true")
    parser.add_argument("--pdf-batch-headers", action="store_true")
    parser.add_argument("--statistical-formulas", action="store_true")
    parser.add_argument("--array-formulas", action="store_true")
    parser.add_argument("--ocr", action="store_true")
    parser.add_argument("--ocr-only", action="store_true")
    parser.add_argument("--recovery",action="store_true")
    parser.add_argument("--native-print",action="store_true")
    parser.add_argument("--page-exports", action="store_true")
    parser.add_argument("--host-commands", action="store_true")
    parser.add_argument("--engineering", action="store_true")
    parser.add_argument("--text-exports", action="store_true")
    parser.add_argument("--extended-formulas", "--text-functions", dest="extended_formulas", action="store_true")
    parser.add_argument("--full", action="store_true", help="Run the packaged-app command suite")
    args = parser.parse_args()
    if args.full:
        if args.ocr_only:
            parser.error("--full and --ocr-only cannot be combined")
        # Keep packaged builds and repeat audits of the same artifact on one list.
        flags = (
            "--extended --pictures --technical-objects --languages --recents --page-exports --host-commands "
            "--engineering --text-exports --extended-formulas --multiwindow --window-layout --dark-mode "
            "--rich-search --preset-shapes --pdf-decorations --statistical-formulas --pdf-comparison --pdf-merge "
            "--pdf-batch-headers --array-formulas --ocr --recovery --native-print "
        ).split()
        args = parser.parse_args([*sys.argv[1:], *flags])
    args.bin_dir = args.bin_dir.resolve()
    args.output = args.output.resolve()
    args.output.mkdir(parents=True, exist_ok=True)
    results = []
    try:
        for app in (["PDF42","IMG42","SCN42"] if args.ocr_only else ["DOC42", "XLS42", "PDF42", "IMG42", "PPT42", "SCN42"]):
            try:
                results.append(audit(args.bin_dir / (app + ".exe"), args.output, args.extended, args.pictures, args.technical_objects, args.page_exports, args.host_commands, args.engineering, args.text_exports, args.extended_formulas, args.rich_search, args.preset_shapes, args.pdf_decorations, args.statistical_formulas, args.pdf_comparison, args.pdf_merge, args.pdf_batch_headers, args.array_formulas, args.ocr, args.ocr_only,args.native_print))
            except Exception as error:
                results.append({"app": app, "error": str(error), "traceback": traceback.format_exc()})
            print(json.dumps(results[-1]), flush=True)
    finally:
        (args.output / "results.json").write_text(json.dumps(results, indent=2), encoding="utf-8")
    if args.recovery:
        for app in['DOC42','XLS42','PDF42','PPT42','SCN42','IMG42']:
            try:results.append(audit_recovery(args.bin_dir/(app+'.exe'),args.output))
            except Exception as error:results.append({'app':app,'scenario':'crash recovery','error':str(error),'traceback':traceback.format_exc()})
            print(json.dumps(results[-1]),flush=True)
            (args.output/'results.json').write_text(json.dumps(results,indent=2),encoding='utf-8')
        try:results.append(audit_virtual_rescan(args.bin_dir/'SCN42.exe',args.output))
        except Exception as error:results.append({'app':'SCN42','scenario':'virtual WIA rescan','error':str(error),'traceback':traceback.format_exc()})
        print(json.dumps(results[-1]),flush=True)
        (args.output/'results.json').write_text(json.dumps(results,indent=2),encoding='utf-8')
    if args.languages:
        languages = ["en", "zh-Hans", "zh-Hant", "es", "ar", "fr", "pt", "id", "ru", "de", "ja", "vi", "tr", "fil", "ko", "th", "it", "pl", "ms", "hu"]
        for index, code in enumerate(languages):
            try:
                results.append(audit_language(args.bin_dir / "DOC42.exe", args.output, code, index))
            except Exception as error:
                results.append({"language": code, "error": str(error), "traceback": traceback.format_exc()})
            print(json.dumps(results[-1]), flush=True)
        (args.output / "results.json").write_text(json.dumps(results, indent=2), encoding="utf-8")
    if args.languages:
        try:
            results.append(audit_language_picker(args.bin_dir, args.output))
        except Exception as error:
            results.append({"scenario": "shared language picker", "error": str(error), "traceback": traceback.format_exc()})
        print(json.dumps(results[-1]), flush=True)
        (args.output / "results.json").write_text(json.dumps(results, indent=2), encoding="utf-8")
    if args.recents:
        try:
            results.append(audit_recents(args.bin_dir / "DOC42.exe", args.output))
        except Exception as error:
            results.append({"scenario": "recent documents", "error": str(error), "traceback": traceback.format_exc()})
        print(json.dumps(results[-1]), flush=True)
        (args.output / "results.json").write_text(json.dumps(results, indent=2), encoding="utf-8")
    if args.multiwindow:
        try:
            results.append(audit_multiple_windows(args.bin_dir,args.output))
        except Exception as error:
            results.append({"scenario":"independent document windows", "error":str(error), "traceback":traceback.format_exc()})
        print(json.dumps(results[-1]),flush=True)
        (args.output / "results.json").write_text(json.dumps(results,indent=2),encoding="utf-8")
    if args.window_layout:
        try:
            results.append(audit_window_layout(args.bin_dir,args.output))
        except Exception as error:
            results.append({"scenario":"native window placement", "error":str(error), "traceback":traceback.format_exc()})
        print(json.dumps(results[-1]),flush=True)
        (args.output/"results.json").write_text(json.dumps(results,indent=2),encoding="utf-8")
    if args.dark_mode:
        try:
            results.append(audit_dark_mode(args.bin_dir,args.output))
        except Exception as error:
            results.append({"scenario":"system dark mode", "error":str(error), "traceback":traceback.format_exc()})
        print(json.dumps(results[-1]),flush=True)
        (args.output/"results.json").write_text(json.dumps(results,indent=2),encoding="utf-8")
    assert all("error" not in result for result in results), results


if __name__ == "__main__":
    main()
