"""Check loader dependencies against the NT 5.2 x64 export table and local DLLs."""

from pathlib import Path
import sys

import pefile


def check(files, database, machine, max_version, required):
    exports = {}
    for line in database.read_text(encoding='utf-8-sig').splitlines():
        if line.startswith('['):
            names = exports.setdefault(line.strip('[]').lower(), set())
        elif '=' in line:
            ordinal, name = line.split('=', 1)
            names.update((name, '#' + ordinal))

    images = {}
    for file in files:
        pe = pefile.PE(str(file), fast_load=True)
        pe.parse_data_directories(directories=[0, 1, 13])
        images[file.name.lower()] = pe
        if hasattr(pe, 'DIRECTORY_ENTRY_EXPORT'):
            names = set()
            for symbol in pe.DIRECTORY_ENTRY_EXPORT.symbols:
                names.add('#' + str(symbol.ordinal))
                if symbol.name:
                    names.add(symbol.name.decode())
            exports[file.name.lower()] = names

    errors = []
    for name in required:
        if name not in images:
            errors.append(f'{name} missing')
    for name, pe in images.items():
        h = pe.OPTIONAL_HEADER
        if pe.FILE_HEADER.Machine != machine or (h.MajorSubsystemVersion, h.MinorSubsystemVersion) > max_version:
            errors.append(f'{name}: incompatible machine or subsystem')
        imports = 0
        for table in ('DIRECTORY_ENTRY_IMPORT', 'DIRECTORY_ENTRY_DELAY_IMPORT'):
            for module in getattr(pe, table, []):
                dll = module.dll.decode().lower()
                for item in module.imports:
                    symbol = item.name.decode() if item.name else '#' + str(item.ordinal)
                    if symbol not in exports.get(dll, set()):
                        errors.append(f'{name}: {dll}!{symbol}')
                    imports += 1
        print(f'{name}: {imports} imports, subsystem {h.MajorSubsystemVersion}.{h.MinorSubsystemVersion}')
        pe.close()
    if errors:
        raise SystemExit('\n'.join(errors))
    print(f'All static imports accounted for ({database.name} and local libraries).')


if __name__ == '__main__':
    payload, work, setup = map(Path, sys.argv[1:])
    database = work / 'yy/Config'
    files = [f for f in payload.iterdir() if f.suffix.lower() in ('.exe', '.dll')]
    check(files, database / 'x64/5.2.3790.txt', 0x8664, (5, 2),
          ('tg-rs.exe', 'tdjson.dll', 'msvcp140.dll', 'ucrtbase.dll'))
    # The NSIS bootstrapper runs under WOW64; check against XP's x86 API set.
    plugins = work / 'nsis/nsis-3.13/Plugins/x86-unicode'
    check([setup, plugins / 'System.dll', plugins / 'nsDialogs.dll'],
          database / 'x86/5.1.2600.txt', 0x14c, (5, 1), ())
