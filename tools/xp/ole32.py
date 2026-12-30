"""Use XP's original COM allocator in the unsigned packaging copy only."""

import sys

import pefile


def use_ole32(path):
    # windows-rs supplies its own combase import library inside the rlib.
    # Both functions have the same names and ABI in ole32 on NT 5.2.
    with pefile.PE(path, fast_load=True) as image:
        image.parse_data_directories(directories=[1])
        imports = image.DIRECTORY_ENTRY_IMPORT
        modules = [m for m in imports if m.dll.lower() == b'combase.dll']
        if not modules:
            return
        ole = next(m for m in imports if m.dll.lower() == b'ole32.dll')
        if image.OPTIONAL_HEADER.DATA_DIRECTORY[4].Size or image.OPTIONAL_HEADER.DATA_DIRECTORY[11].Size:
            raise SystemExit('Expected an unsigned executable without bound imports')
        for module in modules:
            if module.struct.TimeDateStamp or any(
                i.name not in (b'CoTaskMemAlloc', b'CoTaskMemFree') for i in module.imports
            ):
                raise SystemExit('Unexpected combase imports; review the Windows dependency')
            # Reuse the existing DLL name, preserving all IAT slots and RVAs.
            module.struct.Name = ole.struct.Name
        image.OPTIONAL_HEADER.CheckSum = image.generate_checksum()
        data = image.write()
    with open(path, 'wb') as output:
        output.write(data)


if __name__ == '__main__':
    use_ole32(sys.argv[1])
