//! Startup diagnostics and mode selection.
//!
//! `cargo run` must never exit silently: every launch prints a short banner
//! with the build version, selected mode, session path (never credentials) and
//! the configured proxy address. `--mock` keeps the fixture-only mode; every
//! other launch uses the real Telegram adapter.

use std::path::{Path, PathBuf};

/// Which protocol adapter the shell should construct.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// In-process fixtures; no network and no session file.
    Mock,
    /// A real Telegram backend with persisted sign-in.
    Real,
}

/// Protocol backend used by [`Mode::Real`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// grammers over the persisted SQLite session.
    Grammers,
    /// `TDLib` over its own database directory.
    Tdlib,
}

/// Select the backend from `TG_BACKEND`; `TDLib` is the default and
/// `grammers` keeps the old adapter available until the live check passes.
pub fn backend_from(value: Option<&str>) -> Backend {
    match value.map(str::trim) {
        Some("grammers") => Backend::Grammers,
        _ => Backend::Tdlib,
    }
}

/// Everything needed to print a safe startup banner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Startup {
    pub version: &'static str,
    pub mode: Mode,
    pub backend: Backend,
    pub session_path: PathBuf,
    /// `TDLib`'s own database and file directory.
    pub tdlib_path: PathBuf,
    pub proxy_addr: String,
    pub has_session: bool,
    /// Whether a SOCKS5 proxy URL is configured (value never printed).
    pub has_proxy_url: bool,
    /// Whether an `MTProto` bridge secret is configured (value never printed).
    pub has_bridge_secret: bool,
    /// Telegram test data centers (`TG_TD_USE_TEST_DC=1`): isolated
    /// environment with its own database directory under `tdlib-test`.
    pub use_test_dc: bool,
}

/// Parse the test-DC opt-in: exact `1` after trimming, like `TG_RS_PERF`.
#[must_use]
pub fn test_dc_from(value: Option<&str>) -> bool {
    value.is_some_and(|value| value.trim() == "1")
}

/// `TDLib` data directory for a data dir. Test DCs get their own tree so a
/// test session can never share (or lock) the production database.
#[must_use]
pub fn tdlib_dir(data_dir: &Path, use_test_dc: bool) -> PathBuf {
    tdlib_leaf_dir(&data_dir.join("tg-rs"), use_test_dc)
}

/// `TDLib` directory under an already-resolved `tg-rs` data dir
/// (e.g. `persist::data_dir()`), without appending `tg-rs` again.
/// Passing a `tg-rs`-suffixed dir to [`tdlib_dir`] doubled the
/// segment and measured nonexistent paths (About showed 0 B).
#[must_use]
pub fn tdlib_leaf_dir(tg_rs_data_dir: &Path, use_test_dc: bool) -> PathBuf {
    let leaf = if use_test_dc { "tdlib-test" } else { "tdlib" };
    tg_rs_data_dir.join(leaf)
}

/// Whether a `TDLib` directory is the isolated test tree (last component).
///
/// The connect path checks this when a test DC is requested so a wiring
/// mistake can never fall back to the production database/session.
#[must_use]
pub fn tdlib_path_is_test(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name == "tdlib-test")
}

/// Resolve credentials from the runtime environment and build a [`Startup`].
///
/// The `.env` file is read here, at the application boundary; neither the
/// agent nor any test reads it.
#[must_use]
pub fn detect(args: &[String]) -> Startup {
    let mode = if args.iter().any(|arg| arg == "--mock") {
        Mode::Mock
    } else {
        Mode::Real
    };
    if mode == Mode::Mock {
        return Startup {
            version: env!("CARGO_PKG_VERSION"),
            mode,
            backend: Backend::Grammers,
            session_path: PathBuf::from("<mock>"),
            tdlib_path: PathBuf::from("<mock>"),
            proxy_addr: "127.0.0.1:1443".to_owned(),
            has_session: false,
            has_proxy_url: false,
            has_bridge_secret: false,
            use_test_dc: false,
        };
    }
    if !cfg!(test) {
        dotenvy::dotenv().ok();
    }
    let backend = backend_from(std::env::var("TG_BACKEND").ok().as_deref());
    let env_path = std::env::var("TG_SESSION_PATH").ok();
    let data_dir = dirs::data_dir().unwrap_or_else(|| PathBuf::from("."));
    let session_path = tg_core::tg::auth::resolve_session_path(env_path.as_deref(), &data_dir);
    let use_test_dc = test_dc_from(std::env::var("TG_TD_USE_TEST_DC").ok().as_deref());
    let tdlib_path = tdlib_dir(&data_dir, use_test_dc);
    let has_session = match backend {
        Backend::Grammers => session_path.exists(),
        Backend::Tdlib => tdlib_path.join("db").exists(),
    };
    let proxy_addr = display_proxy_addr(std::env::var("TG_MT_PROXY_ADDR").ok().as_deref());
    Startup {
        version: env!("CARGO_PKG_VERSION"),
        mode,
        backend,
        has_session,
        has_proxy_url: std::env::var("TG_PROXY_URL").is_ok_and(|value| !value.trim().is_empty()),
        has_bridge_secret: std::env::var("TG_MT_PROXY_SECRET")
            .is_ok_and(|value| !value.trim().is_empty()),
        use_test_dc,
        session_path,
        tdlib_path,
        proxy_addr,
    }
}

/// Show a validated proxy address, or `invalid`, never the raw env value.
fn display_proxy_addr(raw: Option<&str>) -> String {
    match raw {
        Some(value) => value
            .trim()
            .parse::<std::net::SocketAddr>()
            .map_or_else(|_| "invalid".to_owned(), |addr| addr.to_string()),
        None => "127.0.0.1:1443".to_owned(),
    }
}

/// One-line-per-field banner with no secrets or credential values.
#[must_use]
pub fn banner(startup: &Startup) -> String {
    let proxy = format!(
        "{} (proxy_url={}, bridge={})",
        display_proxy_addr(Some(&startup.proxy_addr)),
        if startup.has_proxy_url { "on" } else { "off" },
        if startup.has_bridge_secret {
            "on"
        } else {
            "off"
        },
    );
    let session = match startup.mode {
        Mode::Mock => "mock",
        Mode::Real if startup.has_session => "present",
        Mode::Real => "absent",
    };
    let login = match startup.mode {
        Mode::Mock => "mock",
        Mode::Real if startup.has_session => "session",
        Mode::Real => "phone-code-2fa",
    };
    format!(
        "tg-rs {} | mode={} | backend={} | dc={} | session={} | proxy={} | login={}",
        startup.version,
        match startup.mode {
            Mode::Mock => "mock",
            Mode::Real => "real",
        },
        match startup.mode {
            Mode::Mock => "mock",
            Mode::Real => match startup.backend {
                Backend::Grammers => "grammers",
                Backend::Tdlib => "tdlib",
            },
        },
        match startup.mode {
            Mode::Mock => "mock",
            // Only the TDLib backend can be on the test DC; claiming
            // `test` for grammers would hide that its prod session ran.
            Mode::Real if startup.backend == Backend::Tdlib && startup.use_test_dc => "test",
            Mode::Real if startup.backend == Backend::Tdlib => "prod",
            Mode::Real => "grammers",
        },
        session,
        proxy,
        login,
    )
}

/// Session path for a given data dir (testable without touching the real one).
#[must_use]
pub fn session_path_for(data_dir: &Path) -> PathBuf {
    tg_core::tg::auth::resolve_session_path(None, data_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn startup(mode: Mode) -> Startup {
        Startup {
            version: "0.1.0",
            mode,
            backend: Backend::Grammers,
            session_path: PathBuf::from("C:/tmp/tg-rs/session.sqlite"),
            tdlib_path: PathBuf::from("C:/tmp/tg-rs/tdlib"),
            proxy_addr: "127.0.0.1:1443".into(),
            has_session: true,
            has_proxy_url: true,
            has_bridge_secret: true,
            use_test_dc: false,
        }
    }

    #[test]
    fn test_dc_opt_in_is_exact_one_and_uses_its_own_dir() {
        assert!(test_dc_from(Some("1")));
        assert!(test_dc_from(Some(" 1 ")));
        assert!(!test_dc_from(None));
        assert!(!test_dc_from(Some("true")));
        assert!(!test_dc_from(Some("0")));
        let base = PathBuf::from("C:/tmp/data");
        assert_eq!(
            tdlib_dir(&base, false),
            PathBuf::from("C:/tmp/data/tg-rs/tdlib")
        );
        assert_eq!(
            tdlib_dir(&base, true),
            PathBuf::from("C:/tmp/data/tg-rs/tdlib-test")
        );
        // Only the TDLib backend can be on the test DC: the banner must
        // not claim dc=test for grammers (whose prod session would run).
        let mut info = startup(Mode::Real);
        info.backend = Backend::Tdlib;
        info.use_test_dc = true;
        info.tdlib_path = tdlib_dir(&base, true);
        assert!(tdlib_path_is_test(&info.tdlib_path));
        assert!(!tdlib_path_is_test(&tdlib_dir(&base, false)));
        assert!(banner(&info).contains("dc=test"));
        info.use_test_dc = false;
        assert!(banner(&info).contains("dc=prod"));
        let grammers = startup(Mode::Real);
        assert_eq!(grammers.backend, Backend::Grammers);
        let mut grammers_test = grammers;
        grammers_test.use_test_dc = true;
        assert!(banner(&grammers_test).contains("dc=grammers"));
        assert!(!banner(&grammers_test).contains("dc=test"));
    }

    #[test]
    fn the_backend_defaults_to_tdlib_and_keeps_grammers_available() {
        assert_eq!(backend_from(None), Backend::Tdlib);
        assert_eq!(backend_from(Some("tdlib")), Backend::Tdlib);
        assert_eq!(backend_from(Some("grammers")), Backend::Grammers);
        assert_eq!(backend_from(Some("other")), Backend::Tdlib);
    }

    #[test]
    fn mock_flag_selects_fixture_mode() {
        let args = vec!["tg-rs".to_owned(), "--mock".to_owned()];
        assert_eq!(detect(&args).mode, Mode::Mock);
        assert_eq!(detect(&["tg-rs".to_owned()]).mode, Mode::Real);
    }

    #[test]
    fn mock_mode_does_not_expose_a_real_session_path() {
        let args = vec!["tg-rs".to_owned(), "--mock".to_owned()];
        let startup = detect(&args);

        assert_eq!(startup.session_path, PathBuf::from("<mock>"));
        assert!(!startup.has_session);
        assert!(!banner(&startup).contains("C:/"));
    }

    #[test]
    fn the_banner_never_echoes_an_unparsable_proxy_value() {
        assert_eq!(display_proxy_addr(Some("127.0.0.1:1443")), "127.0.0.1:1443");
        assert_eq!(display_proxy_addr(Some("user:pass@host:1")), "invalid");
        assert_eq!(display_proxy_addr(None), "127.0.0.1:1443");
    }

    #[test]
    fn banner_redacts_a_raw_proxy_addr_on_a_hand_built_startup() {
        let mut info = startup(Mode::Real);
        info.proxy_addr = "user:pass@127.0.0.1:1443".into();
        let text = banner(&info);
        assert!(text.contains("invalid"));
        assert!(!text.contains("user:pass"));
    }

    #[test]
    fn banner_reports_mode_without_credentials() {
        let text = banner(&startup(Mode::Real));
        assert!(text.contains("mode=real"));
        assert!(text.contains("session=present"));
        assert!(!text.contains("C:/tmp"));
        assert!(!text.to_lowercase().contains("api_hash"));
    }

    #[test]
    fn absent_session_selects_gui_login() {
        let mut info = startup(Mode::Real);
        info.has_session = false;
        assert!(banner(&info).contains("phone-code-2fa"));
    }

    #[test]
    fn leaf_dir_matches_tdlib_dir_without_doubling_tg_rs() {
        let raw = Path::new("data");
        assert_eq!(
            tdlib_leaf_dir(&raw.join("tg-rs"), true),
            tdlib_dir(raw, true),
            "persist::data_dir() already ends in tg-rs"
        );
        assert_eq!(
            tdlib_leaf_dir(&raw.join("tg-rs"), false),
            tdlib_dir(raw, false)
        );
    }

    #[test]
    fn session_path_is_under_data_dir() {
        let path = session_path_for(Path::new("C:/fixture-data"));
        assert!(path.to_string_lossy().contains("tg-rs"));
        assert!(path.to_string_lossy().ends_with("session.sqlite"));
    }
}
