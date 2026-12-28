# 0003 — security before code

Date: 2026-11-26. Status: accepted.

Build the secret-perimeter before writing any application logic.

- `envsitter-guard` blocks the agent from reading or editing `.env` files.
- `.gitignore` excludes `.env*`, sessions and local state; `.env.example` stays.
- A pre-commit hook runs `gitleaks protect --staged --redact --exit-code 1`.
- `.gitleaks.toml` adds rules for leaked `TG_API_ID` / `TG_API_HASH` values.
- A5 verification proved the hook rejects a fake secret and accepts clean work.
