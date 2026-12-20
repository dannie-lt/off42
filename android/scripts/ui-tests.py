#!/usr/bin/env python3
"""Emulator UI tests in levels: a quick smoke run first, deeper runs only where something failed.

  smoke  one representative test per area (home, doc, xls, ppt, pdf, image, label, scan, text, tablet, files,
         video, system, product, and the communication apps: mail, calendar, notes, contacts, calls)
  area   every test of the areas that failed (a test that fails in smoke and passes here is reported as flaky)
  full   every test; run when the area level still fails, to see how far the failure reaches

  python3 scripts/ui-tests.py                 # auto: smoke -> area of the failures -> full
  python3 scripts/ui-tests.py --level smoke   # only one level
  python3 scripts/ui-tests.py --areas xls,home --level area
  python3 scripts/ui-tests.py --list          # the areas and their tests

A run stops at the first level that passes. Exit code 0 only when the deepest level that ran has no failures.
Needs a device or emulator and the same environment as ./gradlew (JAVA_HOME, ANDROID_HOME). ProvCapture (a
screenshot helper, not a check) is never run.
"""
import argparse
import glob
import os
import re
import subprocess
import sys
import time
import xml.etree.ElementTree as ET

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SOURCES = os.path.join(ROOT, 'app/src/androidTest/java/cc/off42/office')
# The communication apps' tests (package cc.off42.office.comm; local fake mail servers and relay only).
COMM_SOURCES = os.path.join(ROOT, 'app/src/androidTestComm/java/cc/off42/office/comm')
RESULTS = os.path.join(ROOT, 'app/build/outputs/androidTest-results/connected')
PACKAGE = 'cc.off42.office'
SKIP_CLASSES = {'ProvCapture'}

# Area of a test: the first pattern that matches "Class#method". Order matters (tablet before doc, pdf before image).
AREAS = [
    ('mail', r'^CommUiTest#mail'),
    ('calendar', r'^CommUiTest#calendar'),
    ('notes', r'^CommUiTest#notes'),
    ('contacts', r'^CommUiTest#contacts'),
    ('calls', r'^CommUiTest#call'),
    ('video', r'^VideoTest#'),
    ('product', r'^(Product|CommProduct)'),
    ('tablet', r'#(tablet|widthSwitch)'),
    ('label', r'#(label|codes|changingLabel)'),
    ('scan', r'#savedScans'),
    ('pdf', r'#(pdf|chosenPictures|signatures)'),
    ('image', r'#(image|sharedGif|cropped)'),
    ('xls', r'#(xls|cell|spreadsheets|grid|range|worksheet|editsSelectedSlideAndWorksheet)'),
    ('ppt', r'#(ppt|newPresentation|presentations)'),
    ('text', r'#(markdown|markup|sourceFile|text)'),
    ('doc', r'#(word|doc|bookmarked|epub|pagesView|keyboard)'),
    ('home', r'#(home|folder|newCreates)'),
    ('system', r'#(settings|darkMode|otherScripts)'),
    ('files', r'.'),
]

# The smoke level: one test per area, chosen to pass through the area's main screen and its save path.
SMOKE = {
    'home': 'AppTest#homeRenamesCopiesAndDeletesFiles',
    'doc': 'AppTest#wordFileIsTypedOnThePageWithFormatsUndoAndSaving',
    'xls': 'AppTest#xlsPhoneToolsWriteTheWorkbook',
    'ppt': 'AppTest#pptToolsEditSlidesObjectsLayoutAndTheme',
    'pdf': 'AppTest#pdfPagesRender',
    'image': 'AppTest#imageEditTabsWriteCropSizeFilterLightAndMarkup',
    'label': 'AppTest#codesAndLabelSheetsGenerate',
    'scan': 'AppTest#savedScansCarryTheRecognisedTextInvisibly',
    'text': 'AppTest#markdownEditsInTheFormattedViewAreSavedAsMarkdown',
    'tablet': 'AppTest#tabletWordFormatsFromTheBarAndTheInspectorTabs',
    'files': 'AppTest#saveAsOffersFormatsWithTheLossLineAndOpensTheSavedFile',
    'video': 'VideoTest#trimsAndJoinsWithoutReencoding',
    'system': 'AppTest#darkModeFollowsTheSystem',
    'product': 'ProductArtworkTest#eachSectionDrawsItsFullColourProductIcon',
    'mail': 'CommUiTest#mailReadsBlocksRemoteContentAndReplies',
    'calendar': 'CommUiTest#calendarCreatesAnEventWithAnAlertAndDeletesIt',
    'notes': 'CommUiTest#notesWelcomeTasksAndWikiLinks',
    'contacts': 'CommUiTest#contactsAddSearchAndExport',
    'calls': 'CommUiTest#callsTermsChatReportBlockAndCallPage',
}

# Class -> package below PACKAGE, for the instrumentation's class filter.
QUALIFIED = {}


def discover():
    """Every Class#method with @Test in the androidTest sources."""
    tests = []
    paths = [(p, '') for p in sorted(glob.glob(os.path.join(SOURCES, '*.kt')))]
    paths += [(p, 'comm.') for p in sorted(glob.glob(os.path.join(COMM_SOURCES, '*.kt')))]
    for path, prefix in paths:
        cls = os.path.basename(path)[:-3]
        if cls in SKIP_CLASSES:
            continue
        QUALIFIED[cls] = prefix + cls
        text = open(path, encoding='utf-8').read()
        tests += [f'{cls}#{name}' for name in re.findall(r'@Test\b(?:\s*@\w+(?:\([^)]*\))?)*\s*fun\s+`?(\w+)', text)]
    return tests


def area_of(test):
    return next(name for name, pattern in AREAS if re.search(pattern, test))


def run(tests, label):
    """Runs the tests through Gradle; returns {test: 'passed' | 'failed' | 'skipped'}."""
    print(f'\n== {label}: {len(tests)} test(s)', flush=True)
    started = time.time()
    arg = ','.join(f'{PACKAGE}.{QUALIFIED.get(t.split("#")[0], t.split("#")[0])}#{t.split("#")[1]}' for t in tests)
    log = os.path.join(ROOT, 'app/build/ui-tests.log')
    with open(log, 'w') as out:
        code = subprocess.call(['./gradlew', '--no-daemon', 'connectedOfficeDebugAndroidTest',
                                f'-Pandroid.testInstrumentationRunnerArguments.class={arg}'],
                               cwd=ROOT, stdout=out, stderr=subprocess.STDOUT)
    results = {}
    for path in glob.glob(os.path.join(RESULTS, '**', 'TEST-*.xml'), recursive=True):
        if os.path.getmtime(path) < started:
            continue
        for case in ET.parse(path).getroot().iter('testcase'):
            name = f"{case.get('classname').rsplit('.', 1)[-1]}#{case.get('name')}"
            failure = case.find('failure')
            if failure is None:
                failure = case.find('error')
            if failure is not None:
                results[name] = 'failed'
                first = (failure.get('message') or failure.text or '').strip().splitlines()
                print(f'FAIL {name}\n     {first[0][:300] if first else ""}')
            else:
                results[name] = 'skipped' if case.find('skipped') is not None else 'passed'
    missing = [t for t in tests if t not in results]
    for t in missing:  # a crash or a Gradle failure before the test ran counts as a failure
        results[t] = 'failed'
        print(f'FAIL {t}\n     no result (see {os.path.relpath(log, ROOT)})')
    counts = {k: sum(v == k for v in results.values()) for k in ('passed', 'failed', 'skipped')}
    print(f'-- {label}: {counts["passed"]} passed, {counts["failed"]} failed, {counts["skipped"]} skipped '
          f'in {int(time.time() - started)} s (gradle exit {code})', flush=True)
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--level', choices=['auto', 'smoke', 'area', 'full'], default='auto')
    parser.add_argument('--areas', help='comma-separated areas for --level area (default: all)')
    parser.add_argument('--list', action='store_true', help='print the areas and their tests')
    args = parser.parse_args()

    tests = discover()
    by_area = {}
    for t in tests:
        by_area.setdefault(area_of(t), []).append(t)
    if args.list:
        for name, _ in AREAS:
            if name in by_area:
                print(f'{name} ({len(by_area[name])}): smoke {SMOKE.get(name, "-")}')
                for t in by_area[name]:
                    print(f'  {t}')
        return 0
    for name, test in SMOKE.items():
        assert test in tests, f'smoke test {test} of {name} no longer exists'

    if args.level == 'full':
        return int('failed' in run(tests, 'full').values())
    if args.level == 'area':
        areas = args.areas.split(',') if args.areas else list(by_area)
        unknown = [a for a in areas if a not in by_area]
        if unknown:
            parser.error(f'unknown area(s): {", ".join(unknown)}; see --list')
        return int('failed' in run([t for a in areas for t in by_area[a]], 'area ' + ','.join(areas)).values())

    smoke = run(list(SMOKE.values()), 'smoke')
    failed = [t for t, r in smoke.items() if r == 'failed']
    if not failed or args.level == 'smoke':
        return int(bool(failed))
    areas = sorted({area_of(t) for t in failed})
    deeper = run([t for a in areas for t in by_area[a]], 'area ' + ','.join(areas))
    flaky = [t for t in failed if deeper.get(t) == 'passed']
    if flaky:
        print('FLAKY (failed in smoke, passed in area): ' + ', '.join(flaky))
    if 'failed' not in deeper.values():
        return 0  # the smoke failures passed again: reported as flaky above, the area level decides
    return int('failed' in run(tests, 'full').values())


if __name__ == '__main__':
    sys.exit(main())
