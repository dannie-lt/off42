#!/usr/bin/env python3
"""Check the packaged Android libraries and AGP's merged release manifest."""
import argparse
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile
import xml.etree.ElementTree as ET
from zipfile import ZipFile


def require(condition, message):
    if not condition:
        raise SystemExit(message)

def check_signature(bundle, certificate):
    """A public upload certificate suffices to verify the signed bundle."""
    java_home = os.environ.get('JAVA_HOME')
    def tool(name):
        return str(Path(java_home) / 'bin' / name) if java_home else shutil.which(name) or name

    with tempfile.TemporaryDirectory() as folder:
        trust = Path(folder) / 'public-certificate.p12'
        # This disposable truststore contains only the supplied public certificate.
        options = ['-keystore', str(trust), '-storetype', 'PKCS12', '-storepass', 'verification']
        subprocess.run([tool('keytool'), '-importcert', '-noprompt', '-alias', 'play-upload', '-file', str(certificate),
                        *options], check=True, stdout=subprocess.DEVNULL)
        result = subprocess.run([tool('jarsigner'), '-J-Duser.language=en', '-J-Duser.country=US', '-verify',
                                 '-strict', *options, str(bundle), 'play-upload'], check=True,
                                stdout=subprocess.PIPE, text=True)
        require('jar verified.' in result.stdout, 'The bundle has no valid upload signature')
        print('All bundle entries verified against the supplied public upload certificate.')


EDITOR_TYPES = {
    'doc42': {'application/vnd.openxmlformats-officedocument.wordprocessingml.document', 'application/vnd.oasis.opendocument.text',
              'application/rtf', 'text/rtf', 'application/msword', 'application/epub+zip', 'text/markdown',
              'text/x-markdown', 'text/html', 'text/plain', 'text/*', 'application/json', 'application/xml',
              'application/javascript', 'application/x-javascript', 'application/x-yaml', 'application/yaml',
              'application/x-sh', 'application/sql'},
    'xls42': {'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet', 'application/vnd.oasis.opendocument.spreadsheet',
              'application/vnd.ms-excel', 'text/csv', 'text/comma-separated-values'},
    'ppt42': {'application/vnd.openxmlformats-officedocument.presentationml.presentation', 'application/vnd.oasis.opendocument.presentation'},
    'pdf42': {'application/pdf'}, 'lbl42': set(),
    # IMG42 also plays and cuts videos (ui/VideoScreen.kt).
    'img42': {'image/png', 'image/jpeg', 'image/bmp', 'image/webp', 'image/gif', 'video/mp4', 'video/quicktime',
              'video/webm', 'video/3gpp', 'video/x-matroska'},
    'scn42': {'image/png', 'image/jpeg', 'image/bmp', 'image/webp', 'image/gif'},
}

# The communication apps: exactly these associations, permissions and (non-exported) receivers. WorkManager (mail check,
# calendar subscriptions) adds WAKE_LOCK, RECEIVE_BOOT_COMPLETED, FOREGROUND_SERVICE and ACCESS_NETWORK_STATE.
WORK = {'android.permission.WAKE_LOCK', 'android.permission.RECEIVE_BOOT_COMPLETED', 'android.permission.FOREGROUND_SERVICE',
        'android.permission.ACCESS_NETWORK_STATE'}
CONTACTS = {'android.permission.READ_CONTACTS', 'android.permission.WRITE_CONTACTS'}
CALENDAR = {'android.permission.READ_CALENDAR', 'android.permission.WRITE_CALENDAR', 'android.permission.USE_EXACT_ALARM',
            'android.permission.SCHEDULE_EXACT_ALARM', 'android.permission.RECEIVE_BOOT_COMPLETED'}
MEDIA = {'android.permission.CAMERA', 'android.permission.RECORD_AUDIO', 'android.permission.MODIFY_AUDIO_SETTINGS'}
NET = {'android.permission.INTERNET', 'android.permission.POST_NOTIFICATIONS'}
COMM = {
    'eml42': {'VIEW': {'message/rfc822', 'application/mbox'}, 'VIEW schemes': {'mailto'}, 'SENDTO schemes': {'mailto'},
              'SEND': {'*/*'}, 'SEND_MULTIPLE': {'*/*'}, 'permissions': NET | CONTACTS | WORK, 'receivers': set()},
    'cal42': {'VIEW': {'text/calendar', 'application/ics'}, 'VIEW schemes': {'webcal', 'webcals'},
              'SEND': {'text/calendar', 'application/ics'}, 'permissions': NET | CALENDAR | WORK,
              'receivers': {'cc.off42.office.comm.CalendarAlarmReceiver'}},
    'com42': {'VIEW schemes': {'com42', 'https'}, 'permissions': NET | MEDIA | CONTACTS,
              'receivers': {'cc.off42.office.comm.CallActionReceiver'}},
    'not42': {'VIEW': {'text/markdown', 'text/x-markdown', 'text/plain'}, 'SEND': {'text/plain', 'text/markdown', 'text/x-markdown'},
              'permissions': set(), 'receivers': set()},
}


def check(product, manifest, bundle):
    package = 'cc.off42.' + product
    root = ET.parse(manifest).getroot()
    attr = '{http://schemas.android.com/apk/res/android}'
    require(root.attrib.get('package') == package, f'Wrong application ID in {manifest}')
    sdk = root.find('uses-sdk')
    require(sdk is not None and int(sdk.get(attr + 'targetSdkVersion')) >= 36, 'Unexpected target SDK')
    require(sdk.get(attr + 'minSdkVersion') == '26', 'Unexpected minimum SDK')
    app = root.find('application')
    require(app is not None and app.get(attr + 'label') == product.upper(), 'Wrong app label')
    require(app.get(attr + 'allowBackup') == 'false', 'Android backup enabled')
    activity = app.find(f"activity[@{attr}name='cc.off42.office.MainActivity']")
    require(activity is not None, 'Missing main activity')
    handlers = {}
    schemes = {}
    for item in activity.findall('intent-filter'):
        actions = [action.get(attr + 'name') for action in item.findall('action')]
        types = {data.get(attr + 'mimeType') for data in item.findall('data')} - {None}
        links = {data.get(attr + 'scheme') for data in item.findall('data')} - {None, 'content'}
        for action in actions:
            handlers.setdefault(action, set()).update(types)
            schemes.setdefault(action, set()).update(links)
    require('android.intent.action.MAIN' in handlers, 'Missing launcher')
    permissions = {e.get(attr + 'name') for e in root if e.tag.startswith('uses-permission')}
    own = {package + '.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION'}
    if product in COMM:
        spec = COMM[product]
        for action in ('VIEW', 'SEND', 'SEND_MULTIPLE', 'SENDTO'):
            name = 'android.intent.action.' + action
            require(handlers.get(name, set()) == spec.get(action, set()), f'Unexpected {action} file associations: {handlers.get(name)}')
            require(schemes.get(name, set()) == spec.get(action + ' schemes', set()), f'Unexpected {action} link schemes: {schemes.get(name)}')
        require(permissions == own | spec['permissions'], f'Unexpected permissions: {sorted(permissions - own - spec["permissions"])}, '
                f'missing: {sorted(spec["permissions"] - permissions)}')
        receivers = {r.get(attr + 'name') for r in app.findall('receiver')}
        require(spec['receivers'] <= receivers, f'Missing receivers: {spec["receivers"] - receivers}')
        for receiver in app.findall('receiver'):
            if receiver.get(attr + 'name', '').startswith('cc.off42.'):
                require(receiver.get(attr + 'exported') == 'false', 'Exported receiver: ' + receiver.get(attr + 'name'))
    else:
        # The editors: files only, no network or other permissions, no link schemes.
        allowed = EDITOR_TYPES[product]
        for action in ('VIEW', 'SEND'):
            require(handlers.get('android.intent.action.' + action, set()) == allowed, 'Unexpected ' + action + ' file associations')
        require(not any(schemes.values()), 'Unexpected link schemes')
        require(permissions <= own, f'Unexpected permissions: {permissions}')
    with ZipFile(bundle) as archive:
        require(archive.testzip() is None, 'AAB CRC check failed')
        libraries = [entry for entry in archive.namelist() if entry.startswith('base/lib/') and entry.endswith('.so')]
        # ELF class and e_machine must match the install directory even for 32-bit ARM.
        machines = {'armeabi-v7a': (1, 40), 'arm64-v8a': (2, 183), 'x86_64': (2, 62)}
        for abi in machines:
            require('base/lib/' + abi + '/liboff42_mobile.so' in libraries, 'Missing engine for ' + abi)
        for entry in libraries:
            abi = entry.split('/')[2]
            require(abi in machines, 'Unexpected architecture: ' + entry)
            elf_class, machine = machines[abi]
            data = archive.read(entry)
            require(len(data) >= 64 and data[:6] == b'\x7fELF' + bytes([elf_class, 1]), 'Invalid ELF: ' + entry)
            require(struct.unpack_from('<HH', data, 16) == (3, machine), 'Wrong ELF type or CPU: ' + entry)
            if elf_class == 1:
                continue
            first, = struct.unpack_from('<Q', data, 32)
            size, count = struct.unpack_from('<HH', data, 54)
            require(size >= 56 and first + size * count <= len(data), 'Invalid program headers: ' + entry)
            loads = [first + size * i for i in range(count) if struct.unpack_from('<I', data, first + size * i)[0] == 1]
            require(bool(loads), 'Missing ELF load segments: ' + entry)
            for segment in loads:
                align, = struct.unpack_from('<Q', data, segment + 48)
                offset, address = struct.unpack_from('<QQ', data, segment + 8)
                require((address - offset) % 16384 == 0, 'Incompatible 16 KB load offset: ' + entry)
                require(align >= 16384 and align & (align - 1) == 0, '64-bit library lacks 16 KB alignment: ' + entry)
    print(f'{package}: {bundle.stat().st_size:,} bytes, {len(libraries)} native libraries, manifest and ELF checks passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('product', choices=('doc42', 'xls42', 'ppt42', 'pdf42', 'img42', 'scn42', 'lbl42', 'eml42', 'com42', 'cal42', 'not42'))
    parser.add_argument('manifest', type=Path)
    parser.add_argument('bundle', type=Path)
    parser.add_argument('--certificate', type=Path, help='PEM or DER upload certificate from Play Console')
    args = parser.parse_args()
    check(args.product, args.manifest, args.bundle)
    if args.certificate:
        check_signature(args.bundle, args.certificate)
