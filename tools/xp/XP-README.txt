tg-rs for Windows XP Professional x64 Edition SP2 (NT 5.2)
Experimental local build. Native XP execution remains unverified.

Take a VM snapshot before installing. No extra DLL downloads are required.
Open Start > Programs > tg-rs XP x64 (experimental) > Demo (offline).
This launches tg-rs.exe --mock with sample dialogs. No login is required.
Use the default tiny-skia renderer. GPU mode is untested on XP.
Check that chats open, text appears, and the window closes after resizing.
If startup fails, note the error code, DLL or function name and XP service
pack. Exclude names, local paths and account information from reports.

XP no longer receives security updates. Test in an isolated virtual machine
without personal data. Avoid entering real Telegram credentials on XP.
The regular shortcut starts the client and uses its normal local data.
The uninstaller leaves account data and settings in place.

Use IP addresses or ASCII hostnames (including Punycode) for proxy servers.
Windows XP lacks the native Unicode hostname converter. Some system dialogs,
notifications and graphics features may depend on newer Windows versions.

Local build components:
  TDLib 1.8.61, relinked from the pinned tdlib-rs package (OpenSSL and zlib
  linked into tdjson.dll). https://github.com/FedericoBruzzone/tdlib-rs
  YY-Thunks 1.2.3: https://github.com/Chuyu-Team/YY-Thunks/tree/v1.2.3
  VC-LTL 5.3.1 and app-local runtime: https://github.com/Chuyu-Team/VC-LTL5/releases/tag/v5.3.1
  Installer built with NSIS 3.13. See the included notices.
