# Rust review: `tg-rs` (`src/` and `ui/`)

This is an application (binary-only crate, edition 2021, MSRV 1.75), not a library:
`anyhow` at the boundary and concrete types are appropriate, so API-design rules are
applied in their "application" form. Overall the code is in good shape after the
recent concurrency fixes: no `unsafe`, no `std::sync::Mutex` in async code, no lock
held across `.await`, and Slint models are updated incrementally. The single most
important thing to fix is the reachable `expect("no data dir")` panic in the login
CLI; the second is that `cargo clippy --all-targets --all-features -- -D warnings`
currently fails. `cargo fmt --check` also reports formatting drift. Both `cargo test`
and the toolchain checks were run; clippy grouped findings appear below.

## Must-fix

### 1. Reachable panic when the platform has no data directory (`src/tg/auth.rs:142`)
**Rule:** Panics are not exceptions; use `Result` for caller-actionable failures
(rust-best-practices §5; Microsoft `M-PANIC-ON-BUG`).

**Problem:** `login_interactive` unwraps `dirs::data_dir()` with `expect`. On a
platform where the directory cannot be resolved, `--login` aborts with a panic
instead of returning the `anyhow::Result` its signature promises.

**Fix:**
```rust
// before
let session_path = resolve_session_path(
    std::env::var("TG_SESSION_PATH").ok().as_deref(),
    &dirs::data_dir().expect("no data dir"),
);
// after
let data_dir = dirs::data_dir().context("no data dir")?;
let session_path = resolve_session_path(
    std::env::var("TG_SESSION_PATH").ok().as_deref(),
    &data_dir,
);
```

### 2. Background update task is detached and never aborted (`src/app.rs:298-314`)
**Rule:** Resources are released by ownership/`Drop`; keep a handle to a spawned
task if it must be stopped (rust-best-practices §3, §7).

**Problem:** `spawn_updates_once` calls `tokio::spawn` and discards the
`JoinHandle`. `run()` aborts only the login worker, so the update stream keeps
running after the window closes until the whole runtime is torn down.

**Fix:**
```rust
// AppState
updates_task: Option<tokio::task::JoinHandle<()>>,

fn set_updates_task(&mut self, handle: tokio::task::JoinHandle<()>) {
    self.updates_task = Some(handle);
}

// spawn_updates_once
let handle = tokio::spawn(async move {
    updates_loop(api_id, &api_hash, &session_path, task_state, live).await;
});
state.write().await.set_updates_task(handle);

// run(), after window.run()
worker.abort();
if let Some(handle) = state.write().await.updates_task.take() {
    handle.abort();
}
```

### 3. Quality gate fails: `clippy -D warnings` and `cargo fmt --check`
**Rule:** Let the tools do the work (rust-best-practices §2).

**Problem:** Four distinct mechanical findings make the requested CI command fail:
dead code in `src/error.rs:7`, `clippy::field_reassign_with_default` in
`src/tg/auth.rs:68`, `clippy::needless_update` in `src/tg/updates.rs:70`, and
`clippy::too_many_arguments` in `src/app.rs:204`. Formatting drift is spread across
`src/app.rs`, `src/tg/auth.rs`, `src/tg/auth_session.rs`, `src/tg/updates.rs`,
`src/ui/mod.rs` and `src/proxy_bridge/`. Fixes are listed under Should-fix and
applied together with `cargo fmt`.

**Fix:** see findings 4-7 below; delete the unused scaffold type and run `cargo fmt`.

## Should-fix

### 4. `ConnectionParams` built via default-plus-reassignment (`src/tg/auth.rs:68-70`)
**Rule:** `clippy::field_reassign_with_default`.

**Fix:**
```rust
ConnectionParams {
    proxy_url: normalize_proxy_url(std::env::var("TG_PROXY_URL").ok()),
    transport: Box::new(|| {
        let mut transport = Intermediate::new();
        let _ = transport.init_tag();
        Box::new(transport) as Box<dyn Transport + Send>
    }),
    ..Default::default()
}
```

### 5. `..Default::default()` with every field already set (`src/tg/updates.rs:70-73`)
**Rule:** `clippy::needless_update`. `UpdatesConfiguration` has exactly one field.

**Fix:**
```rust
UpdatesConfiguration {
    catch_up: true,
}
```

### 6. Eight-parameter worker function (`src/app.rs:204-213`)
**Rule:** `clippy::too_many_arguments`; group related context into a struct
(rust-best-practices §4).

**Fix:** group the connection inputs:
```rust
struct WorkerContext<'a> {
    api_id: i32,
    api_hash: &'a str,
    session_path: &'a Path,
}
// drive_login(ctx: WorkerContext<'_>, actions, live, live_tx, events, state)
```

### 7. Dead `AppError` scaffold and dead functions in the auth test target
(`src/error.rs:7`, `tests/auth.rs:6-10`)
**Rule:** fix a lint rather than silencing it; keep suppression on the narrowest
item (rust-best-practices §2).

**Problem:** `AppError` is never constructed; `connection_params`/`login`/
`login_interactive` are used by the binary but not by `tests/auth.rs`, which
includes `src/tg/auth.rs` as a separate test crate.

**Fix:** remove `mod error;` and `src/error.rs`; in `tests/auth.rs` put the
suppression on the module declaration, with a comment explaining why:
```rust
// These helpers are exercised through the binary, not this test crate.
#[allow(dead_code)]
#[path = "../src/tg/auth.rs"]
mod auth;
```

### 8. Clone only to satisfy ownership (`src/main.rs:76`)
**Rule:** Don't clone to make the borrow checker stop complaining
(rust-best-practices §3).

**Problem:** the `--phone` argument is cloned into a `String` although the value is
only read afterwards.

**Fix:**
```rust
let phone = match args.iter().position(|arg| arg == "--phone") {
    Some(index) => args
        .get(index + 1)
        .map(String::as_str)
        .ok_or_else(|| anyhow::anyhow!("--phone requires a phone number"))?
        .to_owned(),
    // ...
};
```

### 9. Intentional clones that should be documented, not removed
(`src/app/requests.rs:29`, `:63`, `:132`)
**Rule:** Clone small immutable data deliberately and say so when it is not obvious
(rust-best-practices §3).

**Problem:** a dialog snapshot and a message are cloned because one copy goes into
`AppState` and one goes through the channel; each consumer needs ownership. The
same applies to `api_hash`/`session_path` copies for `'static` tasks.

**Fix:** keep the clones and add short comments such as
`// one copy for the cache, one for the UI channel`. Do **not** replace them with
shared `Arc`s: that would put Rust pointers into the state model for no benefit.

## Nice-to-have

### 10. `unwrap()`/`expect()` without a reason in tests (`src/ui/mod.rs:285,375,379,345`)
**Rule:** assertions get context (rust-best-practices §11). Tests never run in
production, but a bare `unwrap()` hides which row was expected. Replace with
`expect("first bubble")` etc.; this is cosmetic and can follow the refactor.

### 11. Tests that only restate constants (`src/main.rs:108-114`, `src/tg/mod.rs:14-19`)
**Rule:** test observable behaviour, not compilation (rust-best-practices §11).
`binary_compiles` and `protocol_modules_are_compiled` are harmless but carry no
information; replace with a `load_config` test driven by a mocked environment, or
delete them.

### 12. Slint layout and markup (`ui/app.slint`, `ui/widgets.slint`, `ui/theme.slint`)
No findings: the feed uses `vertical-stretch: 1`, the composer uses `min-height`,
model rows are moved with `remove_row`/`insert_row` instead of rebuilding, and text
bubbles use `wrap: word-wrap`. Nothing to change here.

## What's already good

- All async interior mutability uses `tokio::sync::Mutex`/`RwLock` (`src/tg/auth_session.rs:100,103`); no `std::sync::Mutex` on an async path.
- The state lock is never held across `.await`: `client_and_updates` was replaced by an `Arc` clone under a short read guard (`src/app.rs:378-394`).
- No `unsafe` blocks, no `transmute`, no hand-written `Ord`/`Hash` contracts anywhere in `src/`.
- Live updates never issue RPCs; `stream_updates` runs in its own tokio task with a five-second reconnect backoff, and UI actions are drained before live events.

## Suggested lint configuration

This crate has no `[lints]` table. The BeautifulRust configs
(`lints/lints.toml` and `lints/clippy.toml` from
https://github.com/morganlinton/BeautifulRust) would have caught findings 4, 5 and
6 automatically (`field_reassign_with_default`, `needless_update`,
`too_many_arguments`). They also enforce the no-`unwrap`-in-production rule behind
the `expect`/`reason` suppressions available from Rust 1.81; this project's MSRV is
1.75, so adopt them when the MSRV moves.
