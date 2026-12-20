#!/usr/bin/env python3
"""Generates android/app/src/main/res/values*/strings.xml in the twenty languages of the site and the web app.

Most strings are the web app's (web/src/locales/<lang>.json, mapped below); Android-only strings live in
android/scripts/strings-android.json. Placeholders {name} become positional Android arguments (%1$s, %2$d).
Missing translations fall back to English and are reported. The generated files are committed; rerun this
script after changing either source:  python3 android/scripts/generate-strings.py
"""
import json
import pathlib
import re
import sys
from xml.sax.saxutils import escape

ROOT = pathlib.Path(__file__).resolve().parents[2]
WEB = ROOT / "web" / "src" / "locales"
EXTRA = ROOT / "android" / "scripts" / "strings-android.json"
IOS = ROOT / "ios" / "scripts" / "strings-ios.json"
RES = ROOT / "android" / "app" / "src" / "main" / "res"

LANGUAGES = ["en", "ar", "de", "es", "fil", "fr", "hu", "id", "it", "ja", "ko", "ms", "pl", "pt", "ru", "th", "tr",
             "vi", "zh-Hans", "zh-Hant"]

# Android resource folder qualifiers (Indonesian keeps Android's legacy "in"; BCP 47 tags for Filipino and Chinese).
FOLDERS = {"en": "values", "id": "values-in", "fil": "values-b+fil", "zh-Hans": "values-b+zh+Hans",
           "zh-Hant": "values-b+zh+Hant"}

# Android name -> (web key, [(placeholder, type)])
WEB_STRINGS = {
    # Typing on the page (DOC42), cell formats and sheets (XLS42), PDF markup (PDF42).
    "style_normal": ("format.normal", []),
    "style_heading": ("format.heading", [("level", "d")]),
    "style_bullet_list": ("format.bulletList", []),
    "style_numbered_list": ("format.numberedList", []),
    "paragraph_style": ("format.style", []),
    "align_left": ("format.alignLeft", []),
    "align_center": ("format.alignCenter", []),
    "align_right": ("format.alignRight", []),
    "align_justify": ("format.justify", []),
    "cell_format": ("xls.format", []),
    "number_format": ("format.numberFormats", []),
    "fmt_automatic": ("format.automatic", []),
    "fmt_number": ("xls.number", []),
    "fmt_currency": ("format.currency", []),
    "fmt_percent": ("format.percent", []),
    "fmt_date": ("xls.date", []),
    "fmt_time": ("xls.time", []),
    "fmt_scientific": ("xls.scientific", []),
    "fmt_text": ("xls.textFormat", []),
    "decimal_places": ("xls.decimalPlaces", []),
    "fewer_decimals": ("format.fewerDecimals", []),
    "more_decimals": ("format.moreDecimals", []),
    "thousands_separator": ("xls.thousands", []),
    "alignment": ("xls.alignment", []),
    "valign_top": ("xls.top", []),
    "valign_middle": ("xls.middle", []),
    "valign_bottom": ("xls.bottom", []),
    "wrap_text": ("xls.wrap", []),
    "fill_colour": ("xls.fillColour", []),
    "fill_none": ("lbl.fill.none", []),
    "borders": ("xls.borders", []),
    "borders_none": ("xls.bordersNone", []),
    "borders_all": ("xls.bordersOutline", []),
    "borders_top": ("xls.bordersTop", []),
    "borders_bottom": ("xls.bordersBottom", []),
    "borders_left": ("xls.bordersLeft", []),
    "borders_right": ("xls.bordersRight", []),
    "new_sheet": ("xls.newSheet", []),
    "rename_sheet": ("xls.renameSheet", []),
    "delete_sheet": ("xls.deleteSheet", []),
    "delete_sheet_ask": ("xls.deleteSheetAsk", [("name", "s")]),
    "sheet_base": ("xls.sheetBase", []),
    "pdf_tool_pen": ("pdf.tool.pen", []),
    "pdf_tool_textbox": ("pdf.tool.textbox", []),
    "pdf_tool_highlight": ("pdf.tool.highlight", []),
    "pdf_tool_rectangle": ("pdf.tool.rectangle", []),
    "place": ("images.placeMark", []),
    "about_off42": ("app.site", []),
    "developer_credit": ("app.developer", []),
    "close": ("files.close", []),
    "text_copied": ("pdf.copied", []),
    "nav_more": ("bar.more", []),
    "image_rotate": ("images.rotate", []),
    "image_rotate_left": ("images.rotateLeft", []),
    "image_flip_vertical": ("images.flipVertical", []),
    "image_flip": ("images.flip", []),
    "section_images": ("nav.images", []),
    "discard_edits": ("edit.discard", [("name", "s")]),
    "discard_button": ("edit.discardButton", []),
    "new_doc": ("menu.newDocument", []),
    "new_book": ("menu.newSpreadsheet", []),
    "new_deck": ("home.blankPresentation", []),
    "blank_doc_name": ("documents.untitled", []),
    "blank_book_name": ("spreadsheets.untitled", []),
    "blank_deck_name": ("presentations.untitled", []),
    "edit_office": ("menu.edit", []),
    "editor_body": ("doc.editor", []),
    "editor_paragraphs": ("stats.paragraphs", []),
    "editor_cell": ("sheet.cell", [("cell", "s")]),
    "editor_formula": ("sheet.formula", []),
    "editor_title": ("slides.title", []),
    "editor_slide_body": ("slides.body", []),
    "editor_add_slide": ("slides.add", []),
    "editor_previous": ("xls.findPrevious", []),
    "editor_next": ("xls.findNext", []),
    "editor_undo": ("edit.undo", []),
    "editor_redo": ("edit.redo", []),
    "section_marks": ("tab.marks", []),
    "new_impression": ("common.newImpression", []),
    "file_unsupported": ("files.unsupported", [("extension", "s")]),
    "slides_notes_title": ("slides.notesTitle", []),
    "doc_preview": ("doc.preview", []),
    "doc_convert_anyway": ("doc.convertAnyway", [("error", "s"), ("format", "s")]),
    "sheet_values_csv": ("sheet.valuesCsv", []),
    "sheet_signed_read_only": ("sheet.signedReadOnly", []),
    "sheet_read_only": ("sheet.readOnly", []),
    "sheet_truncated": ("sheet.truncated", [("rows", "d"), ("columns", "d")]),
    "slides_hidden": ("slides.hidden", []),
    "slides_untitled": ("slides.untitled", []),
    "slides_picture": ("slides.pictureLabel", []),

    "slides_outline_note": ("slides.outlineNote", []),
    "pdf_encrypted": ("pdf.encrypted", []),
    "pdf_extract_page": ("pdf.extractPage", []),
    "pdf_pages": ("pdf.pages", []),
    "pdf_bookmarks": ("pdf.bookmarks", []),
    "pdf_attachments": ("pdf.attachments", []),
    "pdf_form_fields": ("pdf.formFields", []),

    "sig_title": ("sig.title", []),
    "sig_name": ("sig.name", []),
    "sig_form": ("sig.form", []),
    "sig_pen": ("sig.pen", []),
    "sig_ink": ("sig.ink", []),
    "sig_generate": ("sig.newVariants", []),
    "sig_alt": ("sig.alt", [("name", "s")]),
    **{f"sig_form_{i}": (f"sig.form.{i}", []) for i in range(6)},
    **{f"sig_pen_{i}": (f"sig.pen.{i}", []) for i in range(4)},
    **{f"ink_{c}": (f"ink.{c}", []) for c in ["blue", "violet", "black", "red", "green"]},
    "stamp_title": ("stamp.title", []),
    "stamp_template": ("stamp.template", []),
    "stamp_default_ink": ("stamp.defaultInk", []),
    "save_loss_word97": ("doc.word97SavedAsDocx", []),
}

EXTRA_ARGS = {
    "comm_lookup_none": [("id", "s")],
    "comm_remove_confirm": [("name", "s")],
    "comm_ban_confirm": [("name", "s")],
    "comm_unban_confirm": [("name", "s")],
    "comm_member_removed": [("name", "s")],
    "comm_member_banned": [("name", "s")],
    "comm_member_unbanned": [("name", "s")],
    "sort_by_column": [("column", "s")],
    "filter_contains": [("column", "s")],
    "freeze_here": [("cell", "s")],
    "chart_of": [("range", "s")],
    "pdf_pages_count": [("count", "d")],
    "ppt_slides_count": [("count", "d")],
    "img_dimensions": [("width", "d"), ("height", "d")],
    "label_row": [("number", "d"), ("text", "s")],
    "label_field": [("name", "s")],
    "ppt_show_running": [("time", "s")],
    "ppt_next_up": [("number", "d")],
    "task_done": [("task", "s")],
    "comm_mail_in_outbox": [("error", "s")],
    "comm_reply_attribution": [("date", "s"), ("name", "s")],
    "task_open": [("task", "s")],
    "encoding_detected": [("encoding", "s")],
    "save_loss_pdf": [("name", "s")],
    "doc_stats": [("words", "s"), ("characters", "s"), ("paragraphs", "s")],
    "formats_hint": [("formats", "s")],
    "convert_title": [("format", "s")],
    "saved": [("name", "s")],
    "pdf_page": [("page", "d"), ("count", "d")],
    "pdf_pages_selected": [("count", "d")],
    "doc_cell_title": [("row", "d"), ("column", "d")],
    "label_import_used": [("columns", "s")],
    "label_check_ok": [("value", "s")],
    "label_use_code": [("value", "s")],
    "prov_signature_valid_by": [("signer", "s")],
    "prov_issuer": [("issuer", "s")],
    # Texts of the web labels screen, which the web app no longer has; kept in strings-android.json.
    "labels_status": [('labels', 'd'), ('pages', 'd')],
    # DOC42 text editor (Markdown/HTML markup view and plain-text/source files).
    "text_go_to_line_prompt": [("count", "d")],
    "text_line_column": [("line", "d"), ("column", "d")],
    "text_selected": [("count", "d")],
    # Mobile frame (approved 2026-12-08): start screen, editor top bar, SCN42 scanning.
    "scan_discard_text": [("count", "d")],
    "scan_pages_count": [("count", "d")],
    "slide_number": [("number", "d")],
    "slide_of": [("number", "d"), ("count", "d")],
    # Mobile v2 (2026-12-08): home screen, file management, editors.
    "opened_at": [("when", "s")],
    "delete_failed": [("names", "s")],
    "file_delete_one": [("name", "s")],
    "file_delete_many": [("count", "d")],
    "selected_count": [("count", "d")],
    "range_sum": [("value", "s")],
    "range_average": [("value", "s")],
    "range_count": [("count", "d")],
    "folder_items": [("count", "d")],
    "match_of": [("index", "d"), ("count", "d")],
    "settings_thumbnails_size": [("size", "s")],
    # IMG42 video player and editor.
    "video_subtitle": [("time", "s")],
    "video_fragment": [("time", "s")],
    "video_export_info": [("time", "s")],
    "video_no_track": [("name", "s")],
    "video_format_mismatch": [("name", "s")],
    "video_subtitle_shift": [("value", "s")],
    "video_subtitle_lines": [("count", "d")],
}


# The communication apps (EML42, COM42, CAL42, NOT42) use the iPhone/iPad app's texts under the same names
# (ios/scripts/strings-ios.json, all twenty languages): the list below is every one the Android screens use.
# printf placeholders (%@, %ld, %lld, %1$@ ...) become positional Android arguments.
IOS_STRINGS = (pathlib.Path(__file__).resolve().parent / "strings-ios-used.txt").read_text(encoding="utf-8").split()


def ios_text(text):
    counter = [0]

    def repl(match):
        counter[0] += 1
        index = int(match.group(1)) if match.group(1) else counter[0]
        return f"\u0000{index}${'s' if match.group(2) == '@' else 'd'}"
    return re.sub(r"%(?:(\d+)\$)?(@|lld|ld|d)", repl, text)


def android_text(text, args, where):
    for i, (name, kind) in enumerate(args, 1):
        if "{" + name + "}" not in text:
            sys.exit(f"{where}: placeholder {{{name}}} missing in {text!r}")
        text = text.replace("{" + name + "}", f"\u0000{i}${kind}")
    if re.search(r"\{\w+\}", text):
        sys.exit(f"{where}: unmapped placeholder in {text!r}")
    text = escape(text).replace("\\", "\\\\").replace("'", "\\'").replace('"', '\\"').replace("\n", "\\n")
    text = text.replace("%", "%%").replace("\u0000", "%")
    if text.startswith("@") or text.startswith("?"):
        text = "\\" + text
    return text


def main():
    extra = json.loads(EXTRA.read_text(encoding="utf-8"))
    web_en = json.loads((WEB / "en.json").read_text(encoding="utf-8"))
    missing = []
    for lang in LANGUAGES:
        web = json.loads((WEB / f"{lang}.json").read_text(encoding="utf-8"))
        lines = ['<?xml version="1.0" encoding="utf-8"?>',
                 "<!-- Generated by android/scripts/generate-strings.py from web/src/locales and "
                 "android/scripts/strings-android.json (comm texts from ios/scripts/strings-ios.json). Do not edit. -->",
                 '<resources xmlns:tools="http://schemas.android.com/tools" tools:ignore="MissingTranslation">']
        if lang == "en":
            lines.append('    <string name="app_name" translatable="false">OFF42</string>')
            lines.append('    <string name="section_pdf" translatable="false">PDF</string>')
            lines.append('    <string name="file_size" translatable="false">%1$s KB</string>')
        for name, (key, args) in WEB_STRINGS.items():
            text = web.get(key)
            if text is None:
                missing.append(f"{lang}: {key}")
                if lang != "en":
                    continue
                text = web_en[key]
            lines.append(f'    <string name="{name}">{android_text(text, args, f"{lang} {key}")}</string>')
        ios = json.loads(IOS.read_text(encoding="utf-8"))
        for name in IOS_STRINGS:
            text = ios[lang].get(name)
            if text is None:
                missing.append(f"{lang}: ios {name}")
                text = ios["en"][name]
            lines.append(f'    <string name="{name}">{android_text(ios_text(text), [], f"{lang} {name}")}</string>')
        for name, text in extra[lang].items():
            lines.append(f'    <string name="{name}">{android_text(text, EXTRA_ARGS.get(name, []), f"{lang} {name}")}</string>')
        for name in extra["en"]:
            if name not in extra[lang]:
                missing.append(f"{lang}: {name}")
        lines.append("</resources>")
        folder = RES / FOLDERS.get(lang, f"values-{lang}")
        folder.mkdir(parents=True, exist_ok=True)
        (folder / "strings.xml").write_text("\n".join(lines) + "\n", encoding="utf-8")
    if missing:
        print("Falling back to English for:\n  " + "\n  ".join(missing))
    print(f"Wrote strings.xml for {len(LANGUAGES)} languages.")


if __name__ == "__main__":
    main()
