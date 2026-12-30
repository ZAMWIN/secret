/* The pinned TDLib handles ASCII (including Punycode) before calling
 * IdnToAscii. XP lacks Normaliz.dll; fail closed for other names there. */
#define WIN32_LEAN_AND_MEAN
#include <windows.h>

typedef int (WINAPI *ConvertIdn)(DWORD, LPCWSTR, int, LPWSTR, int);

static int WINAPI convert_idn(DWORD flags, LPCWSTR host, int size, LPWSTR out, int capacity) {
    HMODULE kernel = GetModuleHandleW(L"kernel32.dll");
    ConvertIdn convert = kernel ? (ConvertIdn)GetProcAddress(kernel, "IdnToAscii") : NULL;
    if (convert) {
        return convert(flags, host, size, out, capacity);
    }
    SetLastError(ERROR_NO_UNICODE_TRANSLATION);
    return 0;
}

ConvertIdn const __imp_IdnToAscii = convert_idn;
