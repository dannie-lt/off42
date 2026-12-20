#!/usr/bin/env python3
"""DOC42 headless format routing regression (requires pdfinfo and pdftotext from Poppler)."""
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import zipfile
import xml.etree.ElementTree as ET
import struct
import zlib


if not __debug__:
    raise SystemExit("This audit requires Python assertions. Disable -O and PYTHONOPTIMIZE.")


def require_rejected(source):
    dest = source.with_suffix(".rejected.txt")
    result = subprocess.run([str(binary), "--export", str(source), str(dest)], capture_output=True, timeout=30)
    assert result.returncode == 2 and b"DOC42 input error:" in result.stderr, (source, result.returncode, result.stderr[-500:])
    assert not dest.exists(), f"Rejected input produced {dest}"


binary = Path(sys.argv[1] if len(sys.argv) > 1 else ".build/debug/DOC42").resolve()


def run(*arguments):
    result = subprocess.run([str(binary), *map(str, arguments)], capture_output=True, timeout=30, check=True)
    return result.stdout.decode(errors="replace")


def stats(path):
    return {key: int(value) for key, value in re.findall(r"^([\w-]+) (\d+)$", run("--stats", path), re.MULTILINE)}


with tempfile.TemporaryDirectory(prefix="suite42-document-cli-") as directory:
    root = Path(directory)
    source, document, restored = root / "source.txt", root / "document.docx", root / "restored.txt"
    text = "Headless document round trip\nРусский текст и Türkçe metin."
    source.write_text(text, encoding="utf-8")
    run("--export", source, document)
    run("--export", document, restored)
    assert restored.read_text(encoding="utf-8").strip() == text
    assert stats(document)["pages"] == 1
    print("PASS --export opens DOCX as a document and preserves Unicode text")

    demo = root / "demo.docx"
    run("--demo", demo)
    information = stats(demo)
    assert 1 <= information["pages"] < 20 and 1000 < information["characters"] < 15000, information
    run("--export", demo, root / "demo.txt")
    plain = (root / "demo.txt").read_text(encoding="utf-8")
    assert all(heading in plain for heading in ["Feature Test", "Introduction", "Conclusion"])
    print(f"PASS --stats reopens the real demo: {information['pages']} pages, {information['characters']} characters")

    # Headings numbered through their styles (as Word saves outline numbering): Heading 2 gives only the level,
    # its base Heading 1 the list; the levels name their styles. Regression 2026-12-08: every heading showed "•".
    w = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"'
    outline = root / "outline.docx"
    def para(style, words):
        return f'<w:p><w:pPr><w:pStyle w:val="{style}"/></w:pPr><w:r><w:t>{words}</w:t></w:r></w:p>'
    with zipfile.ZipFile(outline, "w") as z:
        z.writestr("[Content_Types].xml", '<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/></Types>')
        z.writestr("_rels/.rels", '<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>')
        z.writestr("word/_rels/document.xml.rels", '<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering" Target="numbering.xml"/></Relationships>')
        z.writestr("word/styles.xml", f'<?xml version="1.0"?><w:styles {w}><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>'
                   '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr><w:outlineLvl w:val="0"/></w:pPr></w:style>'
                   '<w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Heading1"/><w:pPr><w:numPr><w:ilvl w:val="1"/></w:numPr><w:outlineLvl w:val="1"/></w:pPr></w:style></w:styles>')
        z.writestr("word/numbering.xml", f'<?xml version="1.0"?><w:numbering {w}><w:abstractNum w:abstractNumId="0"><w:multiLevelType w:val="multilevel"/>'
                   '<w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:pStyle w:val="Heading1"/><w:lvlText w:val="%1."/></w:lvl>'
                   '<w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:pStyle w:val="Heading2"/><w:lvlText w:val="%1.%2."/></w:lvl>'
                   '</w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>')
        z.writestr("word/document.xml", f'<?xml version="1.0"?><w:document {w}><w:body>' + para("Heading1", "Results") + para("Heading2", "Regions")
                   + para("Heading2", "Channels") + para("Normal", "Body text.") + para("Heading1", "Costs") + '</w:body></w:document>')
    run("--export", outline, root / "outline.txt")
    numbered = [line.strip() for line in (root / "outline.txt").read_text(encoding="utf-8").splitlines() if line.strip()]
    assert numbered == ["1.\tResults", "1.1.\tRegions", "1.2.\tChannels", "Body text.", "2.\tCosts"], numbered
    print("PASS headings numbered through their styles show 1. / 1.1. / 1.2. / 2., not bullets")

    # Independent EPUB fixture: the package is produced by Python, not DOC42.
    epub = root / "external.epub"
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xffffffff)
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 1, 1, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(b"\x00\xff\x00\x00")) + chunk(b"IEND", b"")
    container = '<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0"><rootfiles><rootfile full-path="OPS/book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>'
    opf = '<package xmlns="http://www.idpf.org/2007/opf" version="3.0"><manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/><item id="b" href="b.xhtml" media-type="application/xhtml+xml"/><item id="img" href="pic.png" media-type="image/png"/></manifest><spine><itemref idref="a"/><itemref idref="b"/></spine></package>'
    a = '<html xmlns="http://www.w3.org/1999/xhtml"><head><title>A</title></head><body><h1>Heading 世界</h1><p>Link <a href="https://example.com/">example</a>.</p><ul><li>First</li><li>Second</li></ul><table><tr><td>Alpha</td>\n<td>Beta</td></tr><tr><td>Gamma</td><td>Delta</td></tr></table><pre>  code  x\n    next</pre><p><img src="pic.png" alt="picture"/></p></body></html>'
    b = '<html xmlns="http://www.w3.org/1999/xhtml"><head><title>B</title></head><body><p>Second chapter Türkçe</p></body></html>'
    def fixture(path, package=opf, chapter=a, extra=None):
        with zipfile.ZipFile(path, "w") as z:
            z.writestr("mimetype", "application/epub+zip", compress_type=zipfile.ZIP_STORED)
            z.writestr("META-INF/container.xml", container)
            z.writestr("OPS/book.opf", package)
            z.writestr("OPS/a.xhtml", chapter)
            z.writestr("OPS/b.xhtml", b)
            z.writestr("OPS/pic.png", png)
            if extra: z.writestr(*extra)
    fixture(epub)
    imported = root / "epub.txt"
    run("--export", epub, imported)
    value = imported.read_text(encoding="utf-8")
    assert all(t in value for t in ["Heading 世界", "• First", "• Second", "Alpha\tBeta", "Gamma\tDelta", "  code  x\n    next", "Second chapter Türkçe"]), repr(value)
    assert value.index("Heading 世界") < value.index("Second chapter Türkçe")
    assert 'link "example"' in run("--dump", epub)
    exported = root / "exported.epub"
    run("--export", epub, exported)
    with zipfile.ZipFile(exported) as z:
        entries = z.infolist()
        assert entries[0].filename == "mimetype" and entries[0].compress_type == zipfile.ZIP_STORED
        assert z.read("mimetype") == b"application/epub+zip"
        for name in ["META-INF/container.xml", "OEBPS/package.opf", "OEBPS/nav.xhtml", "OEBPS/content.xhtml"]: ET.fromstring(z.read(name))
        assert any(name.startswith("OEBPS/image") and name.endswith(".png") for name in z.namelist())
    run("--export", exported, root / "epub-reopened.txt")
    assert "Second chapter Türkçe" in (root / "epub-reopened.txt").read_text(encoding="utf-8")
    print("PASS independently authored EPUB chapters, links, lists, table, preformatted text and image; exported package reopens")
    for name, options in [
        ("script", {"chapter": a.replace("</body>", "<script>bad()</script></body>")}),
        ("fixed", {"package": opf.replace("<manifest>", '<metadata><meta property="rendition:layout">pre-paginated</meta></metadata><manifest>')}),
        ("traversal", {"package": opf.replace('href="a.xhtml"', 'href="../../escape.xhtml"')}),
        ("encrypted", {"extra": ("META-INF/encryption.xml", "<encryption/>")}),
        ("oversized", {"extra": ("large.bin", b"x" * (32 * 1024 * 1024 + 1))}),
    ]:
        bad = root / (name + ".epub")
        fixture(bad, **options)
        require_rejected(bad)
    for name, options in [
        ("deep-xml", {"chapter": '<html xmlns="http://www.w3.org/1999/xhtml"><body>' + '<div>' * 70 + 'deep' + '</div>' * 70 + '</body></html>'}),
        ("repeated-spine", {"package": opf.replace('<itemref idref="a"/><itemref idref="b"/>', '<itemref idref="a"/>' * 1025)}),
    ]:
        bad = root / (name + ".epub")
        fixture(bad, **options)
        require_rejected(bad)
    print("PASS EPUB excessive nesting and repeated spine limits")
    malformed = root / "malformed.epub"
    malformed.write_bytes(b"not an epub")
    require_rejected(malformed)
    print("PASS malformed, oversized, traversal, encrypted, fixed-layout and script EPUB rejection")

    # Markup files keep their own text: unedited blocks byte for byte, edited words only, container tags on deletion.
    markdown = (
        "---\ntitle: Front matter\n---\n\n"
        "Intro with _underscore emphasis_, a [reference][r] and snake_case.\n\n"
        "* star bullet one\n* star bullet two with **bold**\n    * nested item\n\n"
        "Setext Heading\n==============\n\n1) first\n2) second\n\n"
        "| A | B |\n|:--|--:|\n| x | y |\n\n<!-- keep me -->\n\n"
        "```swift\nlet value = 1\n```\n\n"
        "Last &amp; more   \nwith hard break.\n\n[r]: https://example.com \"Title\"\n"
    )
    html = (
        "<!DOCTYPE html>\n<html lang=\"ru\">\n<head>\n  <meta charset=\"utf-8\">\n  <title>Page</title>\n"
        "  <style>.note { color: #c00; }</style>\n</head>\n<body>\n"
        "  <header class=\"top\"><h1 id=\"t\">Main  Title</h1></header>\n  <!-- comment -->\n"
        "  <p class=\"note\">First paragraph with <b>bold</b> &amp; <a href=\"https://e.com\">link</a>.</p>\n"
        "  <div class=\"wrap\">\n    <p>Inside a div,\n       wrapped over lines.</p>\n"
        "    <ul class=\"list\">\n      <li>One</li>\n      <li data-x=\"1\">Two &mdash; more</li>\n    </ul>\n  </div>\n"
        "  <table border=\"1\"><tr><td>a1</td><td>b1</td></tr><tr><td>a2</td><td>b2</td></tr></table>\n"
        "  <script>var x = \"<p>not text</p>\";</script>\n  <p>Last</p>\n</body>\n</html>\n"
    )
    def edited(name, data, *replace):
        original = root / name
        original.write_bytes(data)
        result = root / ("edited-" + name)
        run("--replace", original, result, *replace)
        return result.read_bytes()
    for name, data in [("page.md", markdown.encode()), ("page.html", html.encode()),
                       ("bom-crlf.md", b"\xef\xbb\xbf# \xd0\x9f\xd1\x80\xd0\xb8\xd0\xb2\xd0\xb5\xd1\x82\r\n\r\nText.\r\n"),
                       ("cp1251.md", "# Привет\n\nТекст.\n".encode("cp1251"))]:
        assert edited(name, data, "nothing-matches", "x") == data, name
    expectations = [
        ("page.md", markdown, ["bullet two", "bullet 2"], "* star bullet two with", "* star bullet 2 with"),
        ("page.md", markdown, ["Intro", "Opening"], "Intro with _underscore", "Opening with _underscore"),
        ("page.md", markdown, ["x", "z", "--case", "--words"], "| x | y |", "| z | y |"),
        ("page.md", markdown, ["value", "total"], "let value = 1", "let total = 1"),
        ("page.md", markdown, ["snake_case", "a*b"], "and snake_case.", "and a\\*b."),
        ("page.md", markdown, ["Setext Heading\n", "", "--regex"], "Setext Heading\n==============\n\n", ""),
        ("page.html", html, ["First", "Opening"], ">First paragraph", ">Opening paragraph"),
        ("page.html", html, ["bold", "heavy"], "<b>bold</b>", "<b>heavy</b>"),
        ("page.html", html, ["more", "less"], "Two &mdash; more", "Two &mdash; less"),
        ("page.html", html, ["b2", "B2"], "<td>b2</td>", "<td>B2</td>"),
        ("page.html", html, ["wrapped", "folded"], "       wrapped over", "       folded over"),
        ("page.html", html, ["\t•\tOne\n", "", "--regex"], "      <li>One</li>\n", ""),
    ]
    for name, data, replace, before, after in expectations:
        result = edited(name, data.encode(), *replace).decode()
        assert result == data.replace(before, after, 1), (name, replace, result)
    print(f"PASS Markdown/HTML keep unedited source byte for byte; {len(expectations)} edits change only their own text")

    # Text and source files: encoding, BOM and CRLF line endings survive an edit; tabs and indentation stay.
    sources = [
        ("crlf.py", b"\xef\xbb\xbfdef f(x):\r\n\treturn x  # one\r\n", ["one", "two"]),
        ("data.json", b"{\n  \"name\": \"off42\"\n}\n", ["off42", "doc42"]),
        ("cp1251.txt", "Привет\r\nмир\r\n".encode("cp1251"), ["мир", "всем"]),
        ("mixed.txt", b"a\r\nb\nc\r\n", ["b", "B"]),
    ]
    for name, data, (find, change) in sources:
        assert edited(name, data, "nothing-matches", "x") == data, name
        decoded = data.decode("cp1251" if "1251" in name else "utf-8")
        expected = decoded.replace(find, change, 1).encode("cp1251" if "1251" in name else "utf-8")
        assert edited(name, data, find, change) == expected, (name, edited(name, data, find, change))
    print(f"PASS {len(sources)} text/source files keep encoding, BOM and line endings unedited and edited")

    for command in ["--pdf", "--export"]:
        pdf = root / (command[2:] + ".pdf")
        run(command, demo, pdf)
        metadata = subprocess.check_output(["pdfinfo", str(pdf)], text=True)
        pages = int(re.search(r"^Pages:\s+(\d+)", metadata, re.MULTILINE).group(1))
        extracted = subprocess.check_output(["pdftotext", str(pdf), "-"], text=True)
        assert pages == information["pages"], (command, pages, information)
        assert all(heading in extracted for heading in ["Feature Test", "Introduction", "Conclusion"])
        print(f"PASS {command} produces {pages} PDF pages containing document text")

    # A single wrapped link crosses page boundaries. Short neighbours must stay on their own pages.
    source, linked = root / "links.md", root / "links.pdf"
    base = "https://example.org/"
    source.write_text(f"# Links\n\n[first]({base}first)\n\n[{'text ' * 2300}end]({base}long)\n\n[last]({base}last)\n", encoding="utf-8")
    run("--export", source, linked)

    def link_pages(path):
        urls = subprocess.check_output(["pdfinfo", "-url", str(path)], text=True)
        return [(int(n), url) for n, url in re.findall(r"^\s*(\d+)\s+Annotation\s+(\S+)", urls, re.MULTILINE)]

    links = link_pages(linked)
    metadata = subprocess.check_output(["pdfinfo", str(linked)], text=True)
    count = int(re.search(r"^Pages:\s+(\d+)", metadata, re.MULTILINE).group(1))
    assert count > 2 and links[0] == (1, base + "first") and links[-1] == (count, base + "last"), links
    assert {n for n, url in links if url == base + "long"} == set(range(1, count + 1)), links
    subset = root / "subset.pdf"
    run("--pdf", source, subset, "--pages", "2")
    assert set(link_pages(subset)) == {(1, base + "long")}
    print(f"PASS wrapped hyperlink spans {count} pages and stays clickable after extracting page 2")
print("All document CLI checks passed")
