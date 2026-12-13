# L002 — Pinned tdjson 1.8.61 stays; download URL overridable, hash pin not

Date: 2026-12-13 +04:00. Status: Auto.

## Context

vitlav's `download-tdlib` defaults to its own v1.5.0 release assets
(tdjson 1.8.71). This client pins tdjson 1.8.61 with a SHA-256-verified
cache (`tdjson.sha256`, windows-x86_64) and a runtime version gate in
td-core. Schema and binary must stay matched: the generated types are
built for 1.8.61.

## Decision

- The pin (version, hash file, verify-before-use, cache dir) is not
  changed in this pass. The release *tag* segment of the download URL
  is a constant (`v1.4.0`), decoupled from the crate version, so a
  future `1.4.0+td1.8.61.tg.N` version string cannot break the URL.
- `TDLIB_RS_DOWNLOAD_URL` (vitlav `c827e28`) may override the *base*
  URL only. Whatever archive arrives is still SHA-256-checked against
  the pin for its file name; a mismatch is fatal. The override is
  therefore useful for mirrors/fork assets of the **same** 1.8.61 zip,
  never a silent pin bypass.
- A tdjson 1.8.71 upgrade is a separate owner slice (L5 proposal,
  sha256 recorded in BACKLOG).

## Consequences

- Offline rebuilds keep working from the verified cache.
- Anyone setting the URL override to a 1.8.71 asset gets a loud hash
  failure, not a silent schema/binary mismatch.
