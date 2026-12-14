//! `TDLib` adapter for tg-rs.
//!
//! `TDLib` delivers everything as JSON updates, so one [`TdClient`] owns a
//! `tdjson` instance and republishes its update stream to the application.

mod auth;
mod session;
pub use auth::AuthStep;
pub use session::TdSession;

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

use tdlib_rs::enums::Update;
use tokio::sync::broadcast;

/// Update buffer for slow subscribers; `TDLib` updates are small but frequent.
/// Sized for a startup sync burst after days offline (owner log
/// 2026-12-13: 833 events skipped at 256 while bootstrap ran); the
/// `Err(Lagged)` resync signal remains the safety net beyond it.
const UPDATE_BUFFER: usize = 8192;

/// The process-wide `TDLib` update fan-out.
///
/// `td_receive` is global and blocking, so exactly one thread drains it and
/// every client filters the stream by its own client id. Starting a second
/// client (for example after a reconnect) cannot steal another's updates.
/// Run `run` and report whether it panicked. The forwarding thread is
/// unsupervised by design (it must outlive clients); a panic there must
/// at least close the broadcast so subscribers see `Closed` instead of
/// a silently frozen stream.
fn panic_guard<F: FnOnce()>(run: F) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).is_err()
}

fn updates() -> &'static broadcast::Sender<(Update, i32)> {
    static UPDATES: OnceLock<broadcast::Sender<(Update, i32)>> = OnceLock::new();
    UPDATES.get_or_init(|| {
        let (sender, _) = broadcast::channel(UPDATE_BUFFER);
        let forward = sender.clone();
        std::thread::spawn(move || {
            let panicked = panic_guard(move || loop {
                let Some((update, client)) = tdlib_rs::receive() else {
                    continue;
                };
                let _ = forward.send((update, client));
            });
            if panicked {
                tracing::error!("TDLib update forwarding thread died; update stream closed");
            }
        });
        sender
    })
}

/// Updates addressed to one `TDLib` client.
pub struct UpdateStream {
    client_id: i32,
    updates: broadcast::Receiver<(Update, i32)>,
}

impl UpdateStream {
    /// Next update for this client, skipping the other clients' updates.
    ///
    /// A lagging subscriber gets one `Err(Lagged(_))` instead of a
    /// silent skip: dropped updates are unrecoverable from the stream,
    /// so the caller must resync (refetch) rather than trust partial
    /// state. The stream itself stays open after a lag; it ends only
    /// when the forwarding thread ends (`Err(Closed)`).
    ///
    /// # Errors
    /// Returns lag when updates were lost or closed when the producer stops.
    pub async fn recv(&mut self) -> Result<Update, broadcast::error::RecvError> {
        loop {
            match self.updates.recv().await {
                Ok((update, client)) if client == self.client_id => return Ok(update),
                Ok(_) => continue,
                Err(error) => return Err(error),
            }
        }
    }
}

/// Everything `TDLib` needs before it can talk to Telegram.
#[derive(Debug, Clone)]
pub struct TdlibParameters {
    /// `TDLib`'s own database directory (not the grammers session).
    pub database_directory: PathBuf,
    /// Where downloaded files are stored.
    pub files_directory: PathBuf,
    /// Telegram application id.
    pub api_id: i32,
    /// Telegram application hash.
    pub api_hash: String,
    /// Use Telegram's isolated test data centers instead of production.
    /// Test accounts there cannot see production chats and vice versa;
    /// callers must pair this with a separate database directory.
    pub use_test_dc: bool,
}

/// One `TDLib` client with its update fan-out.
///
/// The blocking `td_receive` loop runs on its own thread; subscribers consume
/// updates on the async side. Dropping the client does not stop the loop, which
/// ends with the process. Clones share the same client id and update stream.
#[derive(Clone)]
pub struct TdClient {
    id: i32,
}

/// The client reused across reconnects: one `TDLib` instance per process keeps
/// the database lock while the app is running.
static SHARED: tokio::sync::Mutex<Option<TdClient>> = tokio::sync::Mutex::const_new(None);

/// A `TDLib` failure with its typed server code, so callers can classify it
/// (for example the silent 406) instead of parsing the message text.
#[derive(Debug)]
pub struct TdError {
    /// Telegram error code (406 means "show nothing to the user").
    pub code: i32,
    /// Server-provided description; carries no credentials by construction.
    pub message: String,
}

impl std::fmt::Display for TdError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TDLib error {}: {}", self.code, self.message)
    }
}

impl std::error::Error for TdError {}

/// Whether an error chain contains the silent `TDLib` code 406.
#[must_use]
pub fn is_ignored(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<TdError>()
            .is_some_and(|td| td.code == 406)
    })
}

/// An `MTProto` proxy secret as `TDLib` expects it: `dd`/`ee` prefix optional,
/// then exactly 32 hex characters. The secret itself is never logged.
fn valid_mtproto_secret(secret: &str) -> bool {
    let hex = secret.trim();
    let hex = hex
        .strip_prefix("dd")
        .or_else(|| hex.strip_prefix("ee"))
        .unwrap_or(hex);
    hex.len() == 32 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Upper bound for one `TDLib` request. Local database calls answer in
/// milliseconds; network-backed ones (a cold chat's history) can take
/// seconds on a slow link, but never minutes. The bound exists because
/// the worker awaits `history` inline: without it, a single tdjson
/// response that never arrives wedges the worker — and every live
/// event queued behind it — forever (owner report 2026-12-13: clicking
/// a chat froze the client). A timeout is a recoverable error the
/// caller surfaces; the user can simply click again.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Run one typed **read** request on its own task, time-bounded.
///
/// The generated tdlib-rs functions `unwrap()` their response
/// deserialization; when the tdjson binary is ahead of the generated
/// schema (e.g. a new `gift.background` field), that panics inside the
/// calling task and would kill the worker. Isolating the call turns the
/// panic into a plain `Err` the caller can skip or surface. Reads are
/// also time-bounded (see [`REQUEST_TIMEOUT`]): on expiry the spawned
/// task is detached, so its eventual tdjson response is still consumed
/// by the observer instead of leaking a dispatch entry. A timed-out
/// read is safe to retry — it changed nothing.
///
/// Mutating requests must NOT use this entry point: a send that
/// actually reached the server but times out locally would surface as
/// an error and invite a duplicate retry. Use [`call_mutating`] for
/// those; their confirmation arrives via tdjson send succeeded/failed
/// events.
///
/// # Errors
/// Returns a protocol error, a task failure, or a read timeout.
pub async fn call<F, T>(future: F) -> anyhow::Result<T>
where
    F: std::future::Future<Output = Result<T, tdlib_rs::types::Error>> + Send + 'static,
    T: Send + 'static,
{
    call_with_timeout(future, REQUEST_TIMEOUT).await
}

/// Run one typed **mutating** request on its own task, without a
/// timeout. Panic containment is identical to [`call`]; only the
/// clock is missing (see there for why mutations must not time out).
///
/// # Errors
/// Returns a protocol error or failure of the isolated request task.
pub async fn call_mutating<F, T>(future: F) -> anyhow::Result<T>
where
    F: std::future::Future<Output = Result<T, tdlib_rs::types::Error>> + Send + 'static,
    T: Send + 'static,
{
    match tokio::spawn(future).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(td_error(error)),
        Err(_join_error) => {
            // No payload: a panic message could embed a tdjson response.
            tracing::warn!("TDLib request task failed");
            Err(anyhow::anyhow!("TDLib request task failed"))
        }
    }
}

async fn call_with_timeout<F, T>(future: F, timeout: Duration) -> anyhow::Result<T>
where
    F: std::future::Future<Output = Result<T, tdlib_rs::types::Error>> + Send + 'static,
    T: Send + 'static,
{
    match tokio::time::timeout(timeout, tokio::spawn(future)).await {
        Ok(Ok(Ok(value))) => Ok(value),
        Ok(Ok(Err(error))) => Err(td_error(error)),
        Ok(Err(_join_error)) => {
            // No payload: a panic message could embed a tdjson response.
            tracing::warn!("TDLib request task failed");
            Err(anyhow::anyhow!("TDLib request task failed"))
        }
        Err(_elapsed) => {
            tracing::warn!("TDLib request timed out");
            Err(anyhow::anyhow!("TDLib request timed out"))
        }
    }
}

fn td_error(error: tdlib_rs::types::Error) -> anyhow::Error {
    anyhow::Error::new(TdError {
        code: error.code,
        message: error.message,
    })
}

/// The tdjson version this build's generated schema is pinned to
/// (mirrors `TDLIB_VERSION` in vendor/tdlib-rs/build.rs).
pub const PINNED_TDLIB_VERSION: &str = "1.8.61";

fn version_blocked(expected: &str, actual: &str, allow_override: bool) -> bool {
    expected != actual && !allow_override
}

fn version_override_allowed() -> bool {
    std::env::var("TG_RS_ALLOW_TD_VERSION_MISMATCH")
        .ok()
        .as_deref()
        == Some("1")
}

impl TdClient {
    /// Compare the runtime tdjson version with the pinned schema
    /// version. A mismatch almost always means a foreign DLL and would
    /// otherwise surface later as decode panics; refuse to start
    /// unless `TG_RS_ALLOW_TD_VERSION_MISMATCH=1` is set.
    ///
    /// # Errors
    /// Fails when the runtime version is unavailable or differs from the schema pin.
    pub async fn check_version(&self) -> anyhow::Result<()> {
        let value = call(tdlib_rs::functions::get_option(
            "version".to_owned(),
            self.id,
        ))
        .await?;
        let actual = match value {
            tdlib_rs::enums::OptionValue::String(text) => text.value,
            _ => anyhow::bail!("TDLib version option has an unexpected shape"),
        };
        if version_blocked(PINNED_TDLIB_VERSION, &actual, version_override_allowed()) {
            anyhow::bail!(
                "TDLib version mismatch: runtime reports {actual}, this build pins \
                 {PINNED_TDLIB_VERSION}; refusing to continue \
                 (set TG_RS_ALLOW_TD_VERSION_MISMATCH=1 to override)"
            );
        }
        if actual != PINNED_TDLIB_VERSION {
            tracing::warn!(
                expected = PINNED_TDLIB_VERSION,
                actual = %actual,
                "TDLib version mismatch tolerated by TG_RS_ALLOW_TD_VERSION_MISMATCH"
            );
        }
        Ok(())
    }

    /// Create a `TDLib` client and join the update fan-out.
    #[must_use]
    pub fn new() -> Self {
        Self {
            id: tdlib_rs::create_client(),
        }
    }

    /// The process-wide client, created once and reused by reconnects.
    pub async fn shared() -> Self {
        let mut shared = SHARED.lock().await;
        if let Some(client) = shared.as_ref() {
            client.clone()
        } else {
            let client = Self::new();
            *shared = Some(client.clone());
            client
        }
    }

    /// Forget the shared client once `TDLib` has closed it (after logout).
    pub async fn reset_shared() {
        *SHARED.lock().await = None;
    }

    /// The `TDLib` client id used by every request.
    #[must_use]
    pub const fn id(&self) -> i32 {
        self.id
    }

    /// Subscribe to this client's updates.
    #[must_use]
    pub fn subscribe(&self) -> UpdateStream {
        UpdateStream {
            client_id: self.id,
            updates: updates().subscribe(),
        }
    }

    /// Submit `TDLib` parameters; call once the state is [`AuthStep::Parameters`].
    ///
    /// # Errors
    /// Fails if the client rejects its startup parameters.
    pub async fn configure(&self, parameters: &TdlibParameters) -> anyhow::Result<()> {
        tdlib_rs::functions::set_tdlib_parameters(
            parameters.use_test_dc,
            parameters.database_directory.to_string_lossy().into_owned(),
            parameters.files_directory.to_string_lossy().into_owned(),
            String::new(),
            true,
            true,
            true,
            false,
            parameters.api_id,
            parameters.api_hash.clone(),
            "en".to_owned(),
            "tg-rs".to_owned(),
            std::env::consts::OS.to_owned(),
            env!("CARGO_PKG_VERSION").to_owned(),
            self.id,
        )
        .await
        .map_err(td_error)?;
        Ok(())
    }

    /// Route traffic through a SOCKS5 proxy (the local `MTProto` bridge).
    ///
    /// # Errors
    /// Fails if the proxy cannot be added or enabled.
    pub async fn set_socks5_proxy(
        &self,
        server: &str,
        port: u16,
        username: &str,
        password: &str,
    ) -> anyhow::Result<()> {
        let proxy = tdlib_rs::types::Proxy {
            server: server.to_owned(),
            port: i32::from(port),
            r#type: tdlib_rs::enums::ProxyType::Socks5(tdlib_rs::types::ProxyTypeSocks5 {
                username: username.to_owned(),
                password: password.to_owned(),
            }),
        };
        tdlib_rs::functions::add_proxy(proxy, true, self.id)
            .await
            .map_err(td_error)?;
        Ok(())
    }

    /// Route traffic through an `MTProto` proxy natively (for example a local
    /// tg-ws-proxy `FakeTLS` listener), without the SOCKS5 bridge. The secret
    /// is handed to `TDLib` in the shape the user configured (`dd<hex>` or
    /// bare hex); it is never logged here.
    ///
    /// # Errors
    /// Fails if the proxy cannot be added or enabled.
    pub async fn set_mtproto_proxy(
        &self,
        server: &str,
        port: u16,
        secret: &str,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            valid_mtproto_secret(secret),
            "MTProxy secret must be dd<32 hex> or 32 hex characters"
        );
        let proxy = tdlib_rs::types::Proxy {
            server: server.to_owned(),
            port: i32::from(port),
            r#type: tdlib_rs::enums::ProxyType::Mtproto(tdlib_rs::types::ProxyTypeMtproto {
                secret: secret.trim().to_owned(),
            }),
        };
        tdlib_rs::functions::add_proxy(proxy, true, self.id)
            .await
            .map_err(td_error)?;
        Ok(())
    }

    /// Forget every proxy previously added to this client. Needed when a
    /// reconnect on the shared client switches to a direct connection: the
    /// old proxy would otherwise stay registered in `TDLib`.
    ///
    /// # Errors
    /// Fails if the client rejects the change of route.
    pub async fn disable_all_proxies(&self) -> anyhow::Result<()> {
        tdlib_rs::functions::disable_proxy(self.id)
            .await
            .map_err(td_error)?;
        Ok(())
    }

    /// Sign out and destroy the local `TDLib` data.
    ///
    /// # Errors
    /// Returns the error from the logout request.
    pub async fn log_out(&self) -> anyhow::Result<()> {
        tdlib_rs::functions::log_out(self.id)
            .await
            .map_err(td_error)?;
        Ok(())
    }
}

impl Default for TdClient {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    #[test]
    fn panic_guard_reports_panics_without_propagating() {
        assert!(!super::panic_guard(|| {}));
        assert!(super::panic_guard(|| panic!("boom")));
    }

    #[test]
    fn version_mismatch_blocks_unless_overridden() {
        assert!(super::version_blocked("1.8.61", "1.8.0", false));
        assert!(!super::version_blocked("1.8.61", "1.8.0", true));
        assert!(!super::version_blocked("1.8.61", "1.8.61", false));
    }

    #[test]
    fn a_gift_without_background_deserializes() {
        // Verbatim tdjson 1.8.61 gift payload (owner live log): no
        // `background` key. The generated Gift type used to require it
        // and panicked every getter returning a chat/message with one.
        const GIFT_JSON: &str = r#"{"@type":"gift","id":"5170250947678437525","publisher_chat_id":0,"sticker":{"@type":"sticker","id":"5203996991054432397","set_id":"778160933443731507","width":512,"height":512,"emoji":"🎁","format":{"@type":"stickerFormatTgs"},"full_type":{"@type":"stickerFullTypeCustomEmoji","custom_emoji_id":"5203996991054432397","needs_repainting":false},"thumbnail":{"@type":"thumbnail","format":{"@type":"thumbnailFormatWebp"},"width":128,"height":128,"file":{"@type":"file","id":1709,"size":5010,"expected_size":5010,"local":{"@type":"localFile","path":"","can_be_downloaded":true,"can_be_deleted":false,"is_downloading_active":false,"is_downloading_completed":false,"download_offset":0,"downloaded_prefix_size":0,"downloaded_size":0},"remote":{"@type":"remoteFile","id":"AAMCAgADFQABaxrwrS_8Xj84g0rgq3tAl7N9q8UAAo1IAAKxTzhIy4HiB7tX_AYBAAdtAAM6BA","unique_id":"AQADjUgAArFPOEhy","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":5010}}},"sticker":{"@type":"file","id":1710,"size":10199,"expected_size":10199,"local":{"@type":"localFile","path":"","can_be_downloaded":true,"can_be_deleted":false,"is_downloading_active":false,"is_downloading_completed":false,"download_offset":0,"downloaded_prefix_size":0,"downloaded_size":0},"remote":{"@type":"remoteFile","id":"AgADjUgAArFPOEg","unique_id":"AgADjUgAArFPOEg","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":10199}}},"star_count":25,"default_sell_star_count":21,"upgrade_star_count":0,"upgrade_variant_count":0,"has_colors":false,"is_for_birthday":true,"is_premium":false,"next_send_date":0,"first_send_date":0,"last_send_date":0}"#;
        let gift: tdlib_rs::types::Gift =
            serde_json::from_str(GIFT_JSON).expect("gift without background parses");
        assert_eq!(gift.id, 5_170_250_947_678_437_525);
    }

    #[test]
    fn mtproto_secret_shape_is_checked_without_logging_it() {
        assert!(super::valid_mtproto_secret(
            "dd000102030405060708090a0b0c0d0e0f"
        ));
        assert!(super::valid_mtproto_secret(
            "000102030405060708090a0b0c0d0e0f"
        ));
        assert!(!super::valid_mtproto_secret("dd1234"));
        assert!(!super::valid_mtproto_secret(
            "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz"
        ));
        assert!(!super::valid_mtproto_secret(""));
    }

    #[tokio::test]
    async fn a_request_that_never_answers_times_out_instead_of_hanging_forever() {
        // Owner report 2026-12-13: clicking a chat froze the client. The
        // worker awaits history/pinned/media/avatars inline, so one
        // tdjson response that never arrives (lost @extra dispatch, a
        // chat still loading) wedged the whole worker — and with it every
        // live event queued behind it. A timeout turns that into a plain
        // error the caller can surface and retry.
        let result: anyhow::Result<i32> = super::call_with_timeout(
            std::future::pending::<Result<i32, tdlib_rs::types::Error>>(),
            Duration::from_millis(50),
        )
        .await;
        let error = result.expect_err("a pending request must time out");
        assert!(format!("{error}").contains("timed out"), "{error}");
    }

    #[tokio::test]
    async fn call_timeouts_deliver_values_and_panics_as_errors() {
        let value: anyhow::Result<i32> =
            super::call_with_timeout(async { Ok(7) }, Duration::from_secs(5)).await;
        assert_eq!(value.expect("completed request delivers"), 7);

        let panicked: anyhow::Result<i32> =
            super::call_with_timeout(async { panic!("boom") }, Duration::from_secs(5)).await;
        assert!(panicked.is_err(), "a panic stays a plain error");
    }

    #[tokio::test]
    async fn mutating_calls_deliver_values_and_panics_without_a_clock() {
        // Mutations share the panic containment but must never be cut
        // off by a timer: a server-side-successful send would look
        // like a failure and invite a duplicate retry.
        let value: anyhow::Result<i32> = super::call_mutating(async { Ok(9) }).await;
        assert_eq!(value.expect("completed mutation delivers"), 9);

        let panicked: anyhow::Result<i32> = super::call_mutating(async { panic!("boom") }).await;
        assert!(panicked.is_err(), "a panic stays a plain error");
    }

    #[test]
    #[allow(clippy::assertions_on_constants)]
    fn update_buffer_covers_a_startup_sync_burst() {
        assert!(
            super::UPDATE_BUFFER >= 8192,
            "buffer {}",
            super::UPDATE_BUFFER
        );
    }

    use tdlib_rs::enums::Update;

    use super::TdClient;

    #[tokio::test]
    #[ignore = "starts a real TDLib instance; run with --ignored"]
    async fn a_fresh_client_reports_the_parameters_state() {
        let client = TdClient::new();
        let mut updates = client.subscribe();
        let id = client.id();
        // A request starts the update stream; its own response is not awaited
        // because TDLib delivers the authorization state as an update.
        tokio::spawn(async move {
            let _ = tdlib_rs::functions::get_authorization_state(id).await;
        });

        loop {
            let update = tokio::time::timeout(Duration::from_secs(15), updates.recv())
                .await
                .expect("an update arrives")
                .expect("the stream stays open");
            if matches!(update, Update::AuthorizationState(_)) {
                return;
            }
        }
    }

    #[tokio::test]
    #[ignore = "starts a real TDLib instance; run with --ignored --test-threads=1"]
    async fn a_proxy_is_added_after_the_parameters() {
        use std::time::{SystemTime, UNIX_EPOCH};

        use tdlib_rs::enums::Update;

        use super::TdlibParameters;

        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or_default();
        let directory = std::env::temp_dir().join(format!("td-proxy-{stamp}"));
        let client = TdClient::new();
        let mut updates = client.subscribe();
        let id = client.id();
        tokio::spawn(async move {
            let _ = tdlib_rs::functions::get_authorization_state(id).await;
        });
        loop {
            let update = tokio::time::timeout(Duration::from_secs(15), updates.recv())
                .await
                .expect("an update arrives")
                .expect("the stream stays open");
            if matches!(update, Update::AuthorizationState(_)) {
                break;
            }
        }

        let parameters = TdlibParameters {
            database_directory: directory.join("db"),
            files_directory: directory.join("files"),
            api_id: 1,
            api_hash: "0".repeat(32),
            use_test_dc: false,
        };
        tokio::time::timeout(Duration::from_secs(30), client.configure(&parameters))
            .await
            .expect("setTdlibParameters answers")
            .expect("TDLib accepts the parameters");

        let proxy = tokio::time::timeout(
            Duration::from_secs(10),
            client.set_socks5_proxy("127.0.0.1", 9, "", ""),
        )
        .await;
        assert!(
            proxy.expect("addProxy answers within ten seconds").is_ok(),
            "addProxy succeeds"
        );
        let _ = std::fs::remove_dir_all(directory);
    }
}
