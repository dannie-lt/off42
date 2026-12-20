#!/usr/bin/env python3
"""Independent PDF42 output regressions (pypdf, Pillow for OCR and openssl for optional signing).

All fixtures and signing keys are generated locally. No Keychain changes or timestamp/network requests.
"""
from __future__ import annotations
import argparse
from datetime import datetime, timezone
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import time
from zipfile import ZipFile

from audit_cases import add_case_option, select_cases
from pypdf import PdfReader, PdfWriter


def require(value, message):
    if not value:
        raise AssertionError(message)


def fixture(path: Path):
    objects = [b'<< /Type /Catalog /Pages 2 0 R >>', b'', b'<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>']
    pages = []
    for text in ['SECRET-ONE', 'VISIBLE-TWO', 'VISIBLE-THREE']:
        page, stream = len(objects) + 1, len(objects) + 2
        pages.append(f'{page} 0 R')
        objects.append(f'<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 500] /Resources << /Font << /F1 3 0 R >> >> /Contents {stream} 0 R >>'.encode())
        commands = f'BT /F1 20 Tf 40 420 Td ({text}) Tj ET'.encode()
        objects.append(f'<< /Length {len(commands)} >>\nstream\n'.encode() + commands + b'\nendstream')
    objects[1] = f'<< /Type /Pages /Count 3 /Kids [{" ".join(pages)}] >>'.encode()
    output, offsets = bytearray(b'%PDF-1.4\n'), [0]
    for index, obj in enumerate(objects, 1):
        offsets.append(len(output))
        output.extend(f'{index} 0 obj\n'.encode() + obj + b'\nendobj\n')
    xref = len(output)
    output.extend(f'xref\n0 {len(objects) + 1}\n0000000000 65535 f \n'.encode())
    for offset in offsets[1:]:
        output.extend(f'{offset:010d} 00000 n \n'.encode())
    output.extend(f'trailer\n<< /Size {len(objects) + 1} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n'.encode())
    path.write_bytes(output)


def main():
    repo = Path(__file__).resolve().parent.parent
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, default=repo / '.build/debug/PDF42')
    parser.add_argument('--output-dir', type=Path, default=repo / 'build/pdf-cli-audit')
    parser.add_argument('--skip-signing', action='store_true', help='Explicitly skip isolated self-signed signature checks')
    add_case_option(parser)
    args = parser.parse_args()
    if args.skip_signing and 'signatures' in (args.cases or []):
        parser.error('--case signatures conflicts with --skip-signing')

    def run(*arguments, success=True):
        result = subprocess.run([str(binary), *map(str, arguments)], capture_output=True, timeout=90)
        text = (result.stdout + result.stderr).decode(errors='replace')
        require(result.returncode >= 0 and (result.returncode == 0) == success, f'{arguments[0]} exit {result.returncode}: {text[-1800:]}')
        return text

    def text(path):
        return '\n'.join(page.extract_text() or '' for page in PdfReader(path).pages)

    def check(name, operation):
        start = time.monotonic()
        try:
            detail = operation()
            status = 'PASS'
        except Exception as error:
            status, detail = 'FAIL', str(error)
        report['checks'].append({'name': name, 'status': status, 'detail': detail, 'seconds': round(time.monotonic() - start, 3)})
        print(status, name + ':', detail, flush=True)

    def forms():
        fields, filled, cleared = [out / name for name in ['fields.pdf', 'filled.pdf', 'cleared.pdf']]
        run('--add-field', source, fields)
        run('--fill', fields, filled, 'Name=A=B', 'Agree=yes', 'Colour=Green')
        def field_values(path):
            pdf = PdfReader(path)
            catalog = pdf.trailer['/Root']['/AcroForm']['/Fields']
            widgets = [ref for page in pdf.pages for ref in page.get('/Annots', [])
                       if ref.get_object().get('/Subtype') == '/Widget']
            require(sorted(ref.idnum for ref in catalog) == sorted(ref.idnum for ref in widgets),
                    f'{path.name}: catalog fields {[ref.idnum for ref in catalog]}, page widgets {[ref.idnum for ref in widgets]}')
            return pdf.get_fields()

        values = field_values(filled)
        require(len(values) == 3, 'expected three catalog form fields')
        require(str(values['Name']['/V']) == 'A=B' and str(values['Agree']['/V']) == '/Yes' and str(values['Colour']['/V']) == 'Green', values)
        run('--fill', filled, cleared, 'Name=', 'Agree=off')
        values = field_values(cleared)
        require(str(values['Name'].get('/V', '')) == '' and str(values['Agree']['/V']) == '/Off', values)
        return 'text/checkbox/choice values and explicit empty text survive reopen'

    def redaction():
        target = out / 'redacted.pdf'
        run('--redact', source, target, '35,410,170,40@1')
        content = text(target)
        require('SECRET-ONE' not in content and 'VISIBLE-TWO' in content and 'VISIBLE-THREE' in content, content)
        require(b'SECRET-ONE' not in target.read_bytes(), 'old literal retained in output bytes')
        reader = PdfReader(target)
        require(len(reader.pages) == 3 and b'SECRET-ONE' not in reader.pages[0].get_contents().get_data(), 'old content stream retained')
        partial = out / 'partially-redacted-field.pdf'
        run('--redact', out / 'filled.pdf', partial, '72,380,4,4@1')
        fields = PdfReader(partial).get_fields() or {}
        require('Name' not in fields and set(fields) == {'Agree', 'Colour'}, fields)
        require(all(ref.get_object().get('/T') != 'Name' for ref in PdfReader(partial).pages[0].get('/Annots', [])), 'partial-overlap widget remained on page')
        return 'source glyphs removed; a <1% overlap removes the whole widget and its catalog field without deleting other fields'

    def edited():
        target = out / 'edited.pdf'
        run('--edit-text', source, target, 'SECRET-ONE', 'REPLACED')
        content = text(target)
        require('REPLACED' in content and 'SECRET-ONE' not in content and 'VISIBLE-TWO' in content, content)
        return 'replacement is searchable and the replaced source text is absent'

    def document_parts():
        properties, bookmarks, labeled, attached, detached = [out / name for name in ['properties.pdf', 'bookmarks.pdf', 'labels.pdf', 'attached.pdf', 'detached.pdf']]
        run('--props', source, properties, 'title=Audit Title', 'author=sfzorin', 'openpage=2', 'zoom=FitH')
        run('--bookmarks', properties, bookmarks, 'First@1:b', '>Child@2', 'Third@3')
        run('--labels', bookmarks, labeled, '1-2:r;3-:D:A-:10')
        attachment = out / 'payload.txt'; attachment.write_text('attachment bytes\nРусский Türkçe', encoding='utf-8')
        run('--attach', labeled, attached, attachment, 'desc=Audit attachment')
        reader = PdfReader(attached)
        require(reader.metadata.title == 'Audit Title' and reader.metadata.author == 'sfzorin', reader.metadata)
        require(reader.page_labels == ['i', 'ii', 'A-10'], reader.page_labels)
        outline = reader.outline
        require(outline[0].title == 'First' and outline[1][0].title == 'Child' and outline[2].title == 'Third', outline)
        require(reader.get_destination_page_number(outline[1][0]) == 1, 'child bookmark destination changed')
        require(reader.attachments['payload.txt'][0] == attachment.read_bytes(), 'attachment bytes changed')
        extraction = out / 'extracted'; extraction.mkdir(exist_ok=True)
        existing = extraction / 'payload.txt'; existing.write_bytes(b'KEEP')
        run('--attachments', attached, extraction)
        require(existing.read_bytes() == b'KEEP', 'attachment extraction overwrote existing file')
        require(any(path.read_bytes() == attachment.read_bytes() for path in extraction.glob('payload*.txt')), 'attachment was not extracted')
        run('--detach', attached, detached, 'all')
        require(not PdfReader(detached).attachments, 'detached files remain')
        return 'metadata, nested bookmark destination, labels and attachment bytes preserved; extraction avoids overwrite'

    def crop_size():
        cropped, sized = out / 'cropped.pdf', out / 'sized.pdf'
        run('--crop', source, cropped, '10,20,30,40', '2')
        reader = PdfReader(cropped)
        require(list(reader.pages[0].cropbox) == [0, 0, 400, 500], 'unselected page was cropped')
        require(list(reader.pages[1].cropbox) == [10, 40, 370, 480], list(reader.pages[1].cropbox))
        run('--page-size', source, sized, '210x297', 'extend', '1')
        reader = PdfReader(sized)
        require(abs(float(reader.pages[0].mediabox.width) - 210 * 72 / 25.4) < 0.1, 'page width incorrect')
        require('SECRET-ONE' in text(sized) and float(reader.pages[1].mediabox.width) == 400, 'resizing changed content/scope')
        return 'crop margins and page-size scope verified from PDF boxes'

    def links():
        linked = out / 'linked.pdf'
        run('--link', source, linked, '40,100,90,30@1', 'https://example.com/a', '150,100,90,30@1', '3:FitH')
        reader = PdfReader(linked)
        links = [ref.get_object() for ref in reader.pages[0]['/Annots']]
        require(len(links) == 2, 'missing links')
        require(str(links[0]['/A']['/URI']) == 'https://example.com/a', links[0])
        destination = links[1]['/A']['/D']
        require(destination[0] == reader.pages[2].indirect_reference and str(destination[1]) == '/FitH', destination)
        return 'URI and internal FitH destination point at the expected targets'

    def split_merge():
        # The CLI refuses to overwrite a split job. Keep prior evidence intact on reruns.
        import tempfile
        directory = Path(tempfile.mkdtemp(prefix='split-', dir=out))
        run('--split', source, directory, '1-2,3')
        first, second = directory / 'fixture — 1-2.pdf', directory / 'fixture — 3.pdf'
        require(len(PdfReader(first).pages) == 2 and len(PdfReader(second).pages) == 1, 'split page counts')
        merged = out / 'merged.pdf'; run('--merge', merged, second, first)
        reader = PdfReader(merged)
        require([page.extract_text().strip() for page in reader.pages] == ['VISIBLE-THREE', 'SECRET-ONE', 'VISIBLE-TWO'], 'merged page order')
        return 'split scopes and reordered merge retain all selected pages'

    def overlays():
        numbered, header, bates, marked = [out / name for name in ['numbers.pdf', 'headers.pdf', 'bates.pdf', 'watermark.pdf']]
        run('--number-pages', source, numbered, '1', '0')
        require('Page 1 of 3' in text(numbered), text(numbered))
        run('--header-footer', source, header, '|AUDIT HEADER|', '||<<page>>', '2')
        reader = PdfReader(header)
        require('AUDIT HEADER' not in reader.pages[0].extract_text() and 'AUDIT HEADER' in reader.pages[1].extract_text(), 'header page scope')
        run('--bates', source, bates, 'CASE-', '7', '4')
        require(all(token in text(bates) for token in ['CASE-0007', 'CASE-0008', 'CASE-0009']), text(bates))
        run('--watermark', source, marked, 'AUDIT', '2')
        require(len(PdfReader(marked).pages) == 3 and 'VISIBLE-TWO' in text(marked), 'watermark lost content')
        require(PdfReader(marked).pages[1].get_contents().get_data() != PdfReader(source).pages[1].get_contents().get_data(), 'watermark did not add page drawing commands')
        return 'page numbering, scoped header, sequential Bates and watermark drawing commands verified'

    def exports():
        for suffix in ['txt', 'rtf', 'html', 'docx']:
            target = out / ('export.' + suffix)
            run('--export', source, target)
            if suffix == 'txt':
                require(target.read_bytes() == b'SECRET-ONE\x0cVISIBLE-TWO\x0cVISIBLE-THREE', 'wrong text or page separators')
            if suffix == 'docx':
                with ZipFile(target) as archive: content = archive.read('word/document.xml').decode()
            else: content = target.read_text(errors='replace')
            require(all(token in content for token in ['SECRET-ONE', 'VISIBLE-TWO', 'VISIBLE-THREE']), suffix + ' lost text')
        return 'TXT, RTF, HTML and DOCX contain all three pages of source text'

    def image_batch():
        from PIL import Image
        sources, target = [], out / 'image-batch.pdf'
        colors = [(21, 40, 185), (194, 88, 33), (69, 142, 17)]
        for n, color in enumerate(colors):
            path = out / f'page-{3-n}.png'
            Image.new('RGB', (240, 120) if n == 1 else (120, 240), color).save(path)
            sources.append(path)
        run('--images-to-pdf', target, *sources)
        reader = PdfReader(target)
        require(len(reader.pages) == len(sources), 'missing image page')
        for n, page in enumerate(reader.pages):
            size = (page.mediabox.width, page.mediabox.height)
            require(size == ((842, 595) if n == 1 else (595, 842)), f'wrong A4 orientation on page {n+1}')
            pixel = page.images[0].image.convert('RGB').getpixel((60, 60))
            require(max(abs(a-b) for a, b in zip(pixel, colors[n])) < 10, f'wrong image on page {n+1}')
        before = target.read_bytes()
        damaged = out / 'bad-page.png'
        damaged.write_bytes(b'broken image')
        run('--images-to-pdf', target, sources[0], damaged, sources[2], success=False)
        require(target.read_bytes() == before, 'a partial batch replaced the previous PDF')
        absent = out / 'partial.pdf'
        run('--images-to-pdf', absent, sources[0], damaged, success=False)
        require(not absent.exists(), 'a partial PDF was written')
        return 'A4 size, order and pixel values after reopening. Invalid middle and final inputs leave no partial output.'

    def compression():
        target = out / 'compressed.pdf'
        run('--compress', source, target, 'balanced')
        require(target.stat().st_size <= source.stat().st_size and text(target) == text(source), 'compression changed text or enlarged file')
        return 'compressed/no-gain output is written, readable, complete and no larger than the source'

    def ocr_failure():
        invalid, target = out / 'oversize.pdf', out / 'preserved-ocr.pdf'
        writer = PdfWriter()
        writer.add_page(PdfReader(source).pages[0])
        writer.add_blank_page(width=10000, height=400)
        writer.write(str(invalid))
        target.write_bytes(b'KEEP')
        message = run('--ocr', invalid, target, success=False)
        require('OCR failed on page 2' in message and target.read_bytes() == b'KEEP', message)
        return 'Oversized second page aborts OCR and preserves the existing destination'

    def ocr():
        from PIL import Image, ImageDraw, ImageFont
        scans, linked, marked, result = [out / name for name in ('scan.pdf', 'scan-link.pdf', 'scan-mark.pdf', 'searchable.pdf')]
        images = [Image.new('RGB', (880, 250), 'white') for _ in range(2)]
        font = ImageFont.truetype('/System/Library/Fonts/Helvetica.ttc', 62)
        labels = ['ALPHA INVOICE 4217', 'BETA ORDER 5273']
        for page, label in zip(images, labels):
            ImageDraw.Draw(page).text((45, 75), label, fill='black', font=font)
        images[0].save(scans, resolution=180, save_all=True, append_images=images[1:])
        run('--link', scans, linked, '10,10,40,20@1', '2')
        run('--bookmarks', linked, marked, 'Order@2')
        require(not text(marked).strip(), 'fixture already contains searchable text')
        run('--ocr', marked, result)
        reader = PdfReader(result)
        require(len(reader.pages) == 2, 'bad OCR page count')
        for page, label in zip(reader.pages, labels):
            require(label in page.extract_text(), page.extract_text())
        require(reader.get_destination_page_number(reader.outline[0]) == 1, 'lost bookmark target')
        link = reader.pages[0]['/Annots'][0].get_object()
        dest = link['/A']['/D'] if '/A' in link else link['/Dest']
        require(dest[0] == reader.pages[1].indirect_reference, 'lost link target')
        return 'Two raster pages gained searchable text with working bookmark and internal link'

    def failures():
        target = out / 'preserved.pdf'
        cases = [('--watermark', source, target, 'AUDIT', '0'), ('--split', source, out / 'invalid-split', 'every:0'),
                 ('--merge', target, source, out / 'missing.pdf'), ('--redact', source, target, 'nan,1,2,3'),
                 ('--redact', source, target, '1,2,3,4@-9223372036854775808'),
                 ('--crop', source, target, 'nan,0,0,0'), ('--page-size', source, target, '1e100x297'),
                 ('--link', source, target, '1,2,3,4@0', 'https://example.com'),
                 ('--props', source, target, 'openpage=-9223372036854775808'),
                 ('--bates', source, target, 'CASE-', '9223372036854775807'),
                 ('--export', source, target.with_suffix('.unsupported')), ('--compress', source, target, 'unknown')]
        for arguments in cases:
            target.write_bytes(b'KEEP EXISTING DESTINATION')
            run(*arguments, success=False)
            require(target.read_bytes() == b'KEEP EXISTING DESTINATION', f'{arguments[0]} changed existing destination')
        run('--merge', out, source, success=False)
        return f'{len(cases)} invalid operations reject input without replacing an existing destination; directory write fails'

    def signatures():
        openssl = shutil.which('openssl')
        require(openssl, 'openssl is required; pass --skip-signing to record an explicit skip')
        key, certificate, identity = [out / name for name in ['audit-key.pem', 'audit-cert.pem', 'audit-identity.p12']]
        try:
            subprocess.run([openssl, 'req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-keyout', str(key), '-out', str(certificate), '-days', '1', '-subj', '/CN=PDF42 Local Audit'], check=True, capture_output=True, timeout=30)
            key.chmod(0o600)
            subprocess.run([openssl, 'pkcs12', '-export', '-out', str(identity), '-inkey', str(key), '-in', str(certificate), '-passout', 'pass:audit-password', '-keypbe', 'PBE-SHA1-3DES', '-certpbe', 'PBE-SHA1-3DES', '-macalg', 'sha1'], check=True, capture_output=True, timeout=30)
            identity.chmod(0o600)
            signed, twice, tampered = [out / name for name in ['signed.pdf', 'twice-signed.pdf', 'tampered.pdf']]
            run('--sign', source, identity, 'audit-password', signed, 'visible')
            first = run('--verify', signed)
            require('invalid' not in first.lower() and 'whole=true' in first and 'PDF42 Local Audit' in first, first)
            run('--sign', signed, identity, 'audit-password', twice)
            second = run('--verify', twice)
            rows = [line for line in second.splitlines() if ' | whole=' in line]
            require(len(rows) == 2 and all('invalid' not in row.lower() for row in rows) and 'whole=true' in rows[-1], second)
            changed = bytearray(twice.read_bytes()); changed[7] = ord('7') if changed[7] != ord('7') else ord('6'); tampered.write_bytes(changed)
            detected = run('--verify', tampered)
            require('invalid' in detected.lower(), detected)
            return 'temporary self-signed CMS, visible appearance, incremental second signature and same-length tamper detection verified; no TSA/Keychain'
        finally:
            for path in [key, certificate, identity]: path.unlink(missing_ok=True)

    def printer_files():
        # Fixed, independently specified asymmetric pixels: row 0 has dots 0 and 8; row 1 dot 1.
        raw = bytes([0x80, 0x80, 0x40, 0])
        zpl = b'^XA^MNY^PW9^LL2^LH0,0^FO0,0^GFA,4,4,2,80804000^FS^XZ'
        tspl = b'SIZE 1.13,0.25 mm\r\nGAP 3 mm,0 mm\r\nDENSITY 8\r\nCLS\r\nBITMAP 0,0,2,2,0,' + raw + b'\r\nPRINT 1,1\r\n'
        ezpl = b'^Q0.25,3,0\r\n^W1.13\r\n^P1\r\n^R0\r\n~GG14' + raw + b'E\r\n'
        esc = b'\x1b'
        sbpl = esc+b'A'+esc+b'IG1'+esc+b'H0000'+esc+b'V0000'+esc+b'GH002001'+b'80400000000000008000000000000000'+esc+b'Q1'+esc+b'Z'
        header = bytes([27,64,27,105,97,1,27,105,33,0,27,105,122,142,10,62,0,180,0,0,0,0,0,27,105,77,0,27,105,100,35,0,77,0])
        line = bytearray(90); line[1] = 8; line[2] = 4
        brother = header + bytes([103,0,90]) + line + bytes([103,0,90]) + bytes(90) + bytes([26])
        for fmt, content, stock, size in [('zpl',zpl,[],(9/8,2/8)), ('tspl',tspl,[],(1.13,0.25)), ('ezpl',ezpl,[],(1.13,0.25)), ('sbpl',sbpl,[],(16/8,8/8)), ('brother',brother,['continuous'],(696/(300/25.4),2/(300/25.4)))]:
            job, pdf, again = [out / ('printer-'+fmt+ext) for ext in ('.in','.pdf','.out')]
            job.write_bytes(content)
            run('--printer-to-pdf', job, pdf, fmt, *stock)
            doc = PdfReader(pdf); require(len(doc.pages) == 1, fmt+' page count')
            box = doc.pages[0].mediabox
            require(abs(float(box.width)*25.4/72-size[0]) < .001 and abs(float(box.height)*25.4/72-size[1]) < .001, fmt+' page size')
            run('--pdf-to-printer', pdf, again, fmt, *stock)
            require(again.read_bytes() == content, fmt+' pixel or framing mismatch after PDF reopen')
        # A real 9 x 2 printer job is smaller than Vision's minimum at 180 dpi.
        # OCR must keep that page and all its dots intact.
        tiny = out / 'printer-tiny-ocr.pdf'
        log = run('--ocr', out / 'printer-zpl.pdf', tiny)
        require('image is too small' not in log.lower(), 'tiny label reached Vision')
        tiny_job = out / 'printer-tiny-ocr.zpl'
        run('--pdf-to-printer', tiny, tiny_job, 'zpl')
        require(tiny_job.read_bytes() == zpl, 'OCR changed the tiny label')
        invalid = out / 'printer-invalid.zpl'; invalid.write_bytes(zpl+b'^BAD')
        run('--printer-to-pdf', invalid, out/'invalid.pdf', 'zpl', success=False)
        run('--pdf-to-printer', source, out/'too-wide.zpl', 'zpl', success=False)
        return 'five explicit printer profiles, exact asymmetric raster after PDF reopen, page geometry, malformed and oversized input'

    scenarios = [
        ('Fillable form fields', forms),
        ('Redaction removes source content', redaction),
        ('Edit page text', edited),
        ('Document parts and attachments', document_parts),
        ('Crop and page size', crop_size),
        ('Link destinations', links),
        ('Split and merge pages', split_merge),
        ('Page overlays', overlays),
        ('Text exports', exports),
        ('Image batch to PDF', image_batch),
        ('Compression output', compression),
        ('OCR batch failure', ocr_failure),
        ('Searchable PDF and destinations', ocr),
        ('Failure preservation and numeric bounds', failures),
        ('Isolated digital signatures', signatures),
        ('Printer file conversion', printer_files),
    ]
    out, selected = select_cases(parser, args, scenarios)
    binary = args.binary.resolve()
    source = out / 'fixture.pdf'
    fixture(source)
    report = {'started_at': datetime.now(timezone.utc).isoformat(), 'binary': str(binary),
              'binary_sha256': hashlib.sha256(binary.read_bytes()).hexdigest(), 'checks': []}

    for name, operation in scenarios:
        if (name, operation) not in selected or (operation is signatures and args.skip_signing):
            reason = '--skip-signing' if operation is signatures and args.skip_signing else 'not selected'
            report['checks'].append({'name': name, 'status': 'SKIP', 'detail': reason})
        else:
            check(name, operation)
    report['unchanged_during_audit'] = hashlib.sha256(binary.read_bytes()).hexdigest() == report['binary_sha256']
    report['finished_at'] = datetime.now(timezone.utc).isoformat()
    (out / 'result.json').write_text(json.dumps(report, ensure_ascii=False, indent=2) + '\n')
    totals = {status: sum(item['status'] == status for item in report['checks']) for status in ['PASS', 'FAIL', 'SKIP']}
    print(f"{totals['PASS']} passed, {totals['FAIL']} failed, {totals['SKIP']} skipped; {out / 'result.json'}", flush=True)
    return 1 if totals['FAIL'] or not report['unchanged_during_audit'] else 0


if __name__ == '__main__':
    raise SystemExit(main())
