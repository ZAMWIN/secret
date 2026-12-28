# Repository cleanup report

## Step 1 root moves

Verified `git mv` renames currently staged (from `git diff --cached -M100% --name-status`):

```text
R100	ARCHITECTURE.md	docs/ARCHITECTURE.md
R100	FINAL_REPORT.md	docs/FINAL_REPORT.md
R100	MANUAL_TESTS.md	docs/MANUAL_TESTS.md
R100	PROGRESS.md	docs/PROGRESS.md
R100	FIX_PASS_3.md	docs/history/FIX_PASS_3.md
```

## Root listing before Step 1

`.agents/`, `.git/`, `assets/`, `bakeoff/`, `crates/`, `docs/`, `reference/`, `src/`, `target/`, `tests/`, `tools/`, `.env`, `.env.example`, `.gitignore`, `.gitleaks.toml`, `AGENTS.md`, `ARCHITECTURE.md`, `Cargo.lock`, `Cargo.toml`, `FINAL_REPORT.md`, `FIX_PASS_3.md`, `justfile`, `LICENSE`, `MANUAL_TESTS.md`, `NOTICE`, `opencode.json`, `PORTING.md`, `PROGRESS.md`, `README.md`.

## Root listing after Step 1

`.agents/`, `.git/`, `assets/`, `bakeoff/`, `crates/`, `docs/`, `reference/`, `src/`, `target/`, `tests/`, `tools/`, `.env`, `.env.example`, `.gitignore`, `.gitleaks.toml`, `AGENTS.md`, `Cargo.lock`, `Cargo.toml`, `justfile`, `LICENSE`, `NOTICE`, `opencode.json`, `PORTING.md`, `README.md`.

Ignored/expected at root: `.git/`, `target/`, and the ignored dotenv file.

## Not moved

- `PORTING.md` — Rust doc comments refer to it in `crates/layout-core/src/lib.rs` and `crates/tg-core/src/utils/mod.rs`. Proposed after an approved source-reference update: `git mv PORTING.md docs/PORTING.md`.
- `bakeoff/` — Rust doc comments refer to `bakeoff/hy4flash.rs` and `bakeoff/iceman.rs` in `crates/layout-core/src/lib.rs` and `crates/layout-core/src/wrap.rs`. Proposed after an approved source-reference update: `git mv bakeoff docs/history/bakeoff`.
- `.agents/` — not in the requested root layout; contents were not inspected. Proposed for owner review only: `git mv .agents docs/history/agents`.

OWNER DECISION: Review `.agents/` before deciding whether it belongs in the repository or should be moved.

## Step 2 tracked-junk check

`git ls-files` found no tracked dotenv, `*.sqlite`, `session*`, `*.log`, `*.patch`, `perf_runs/`, `target/`, or `out/` files (only `.env.example` is tracked, as intended). `.gitignore` already covers `target/`, dotenv patterns, `*.sqlite`, `session*`, `perf_runs/`, `*.patch`, and `*.log`; this pass added `out/` and `*.sqlite*`.

## Step 3 link checker

Added `tools/check-doc-links.ps1` and `justfile` recipe `docs-check`. The checker skips `reference/`, `target/`, `.git/`, and link targets; it ignores fenced/inline code, HTML comments, absolute/scheme/anchor links, and resolves relative links from the Markdown file's directory. `powershell -NoProfile -File tools/check-doc-links.ps1` reported `All relative Markdown links resolve to files.`

## Other new files

- `docs/AUDIT.md` — TIDY-1 code audit (analysis only).
- `docs/CLEANUP_REPORT.md` — this report.

OWNER DECISION: Line-ending normalization and `.gitattributes` were not changed; a repo-wide CRLF/LF policy is a separate owner decision.
