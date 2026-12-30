//! `TDLib` implementation of the app client boundary.
//!
//! This is the migration target for [`crate::real::RealTg`]. It drives the
//! sign-in session from `td-core` and then translates `TDLib` objects into the
//! plain app models.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use td_core::TdClient;
use tdlib_rs::enums::{ChatList, ChatType, MessageContent, MessageSender};
use tdlib_rs::types::{Chat as TdChat, File as TdFile, Message as TdMessage};

use crate::client::{Acknowledgement, LiveEvent, TgClient};
use crate::delta::{LoginStep, Me, Profile};
use crate::model::{
    initials, sender_color, AvatarTarget, Chat, ChatId, ChatKind, DeleteScope, Folder, MediaKind,
    Message, MsgId, Preview, RasterImage, Reaction, SearchHit, SendState,
};
use crate::proxy::{ProxyMode, ProxySettings};
use crate::td_live::{error_class, Download, LiveBridge};

/// Upper bound for one dialog fetch, matching the app's dialog cap.
const DIALOG_LIMIT: i32 = 1_000;
/// Dialogs fetched from `TDLib` at once during `chats()` bootstrap; the rest
/// wait on the semaphore, so round-trips overlap without unbounded tasks
/// in flight.
const DIALOG_FETCH_CONCURRENCY: usize = 8;
/// Page size for search results.
const SEARCH_LIMIT: i32 = 50;
/// Per-request ceiling for `getChatHistory`: the generated API states
/// the limit "can't be greater than 100" per call. Totals above that
/// (worker paging asks for 500) are collected by the history loop in
/// successive pages, never by violating the per-call bound.
const HISTORY_PAGE_MAX: usize = 100;

/// The limit sent on one `getChatHistory` page for a total of `limit`.
fn history_page_limit(limit: usize) -> i32 {
    i32::try_from(limit.min(HISTORY_PAGE_MAX)).unwrap_or(i32::MAX)
}
/// Custom folders are offset past the reserved ids 0 (All) and 1 (Archived).
pub const FOLDER_OFFSET: i64 = 1_000;

/// TDLib-backed [`TgClient`].
pub struct TdTg {
    proxy_settings: ProxySettings,
    client: TdClient,
    session: tokio::sync::Mutex<td_core::TdSession>,
    bridge: Arc<LiveBridge>,
    /// Chat currently opened in `TDLib` (`openChat`/`closeChat` tracking).
    open_chat: std::sync::Mutex<Option<ChatId>>,
    picker_files: tokio::sync::Mutex<PickerFiles>,
}

impl TdTg {
    /// Wrap a sign-in session; the adapter drives login and then the account.
    ///
    /// Must be constructed inside a Tokio runtime: the update bridge starts
    /// immediately so no live event is missed during sign-in.
    #[must_use]
    pub fn from_session(session: td_core::TdSession) -> Self {
        let client = session.client().clone();
        let bridge = Arc::new(LiveBridge::new());
        bridge.spawn(&client);
        Self {
            client,
            proxy_settings: ProxySettings::default(),
            session: tokio::sync::Mutex::new(session),
            bridge,
            open_chat: std::sync::Mutex::new(None),
            picker_files: tokio::sync::Mutex::default(),
        }
    }

    /// Receiver for app-level live events.
    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<LiveEvent> {
        self.bridge.subscribe()
    }

    /// Current sign-in step, submitting `TDLib` parameters first if needed.
    ///
    /// # Errors
    /// Fails if setup or waiting for the next authorization update fails.
    pub async fn current_step(&self) -> Result<td_core::AuthStep> {
        let mut restore = true;
        loop {
            let step = {
                let mut session = self.session.lock().await;
                next_step(&mut session).await?
            };
            // The first step has submitted parameters, including on a shared-client reconnect.
            if restore {
                crate::proxy::restore(self, self.proxy_settings).await?;
                restore = false;
            }
            if step != td_core::AuthStep::Parameters {
                return Ok(step);
            }
        }
    }

    /// Chat ids of one list, loading the list first when needed.
    async fn chat_ids(&self, list: Option<ChatList>) -> Result<Vec<i64>> {
        // TDLib reports an error once every chat is loaded; ignore it.
        let _ = td_core::call(tdlib_rs::functions::load_chats(
            list.clone(),
            DIALOG_LIMIT,
            self.client.id(),
        ))
        .await;
        match td_core::call(tdlib_rs::functions::get_chats(
            list,
            DIALOG_LIMIT,
            self.client.id(),
        ))
        .await?
        {
            tdlib_rs::enums::Chats::Chats(chats) => Ok(chats.chat_ids),
        }
    }

    /// A queued send is still pending. Only the terminal event assigns the server id.
    async fn accepted(&self, sent: &TdMessage, random_id: i64) -> Result<Acknowledgement> {
        let id = match &sent.sending_state {
            Some(tdlib_rs::enums::MessageSendingState::Failed(failed)) => {
                return Err(td_error(failed.error.clone()))
            }
            Some(tdlib_rs::enums::MessageSendingState::Pending(_)) => {
                self.bridge
                    .register_ack(sent.chat_id, sent.id, random_id)
                    .await;
                -random_id
            }
            None => sent.id,
        };
        Ok(Acknowledgement {
            id,
            date: i64::from(sent.date),
        })
    }

    /// Ask `TDLib` for one file and route its completion to `target`.
    async fn start_download(&self, file_id: i32, target: Download) -> Result<()> {
        // Register before the request so a fast completion update is not lost.
        let pending = self.bridge.pending();
        pending.lock().await.insert(file_id, target);
        let file =
            match tdlib_rs::functions::download_file(file_id, 1, 0, 0, false, self.client.id())
                .await
            {
                Ok(tdlib_rs::enums::File::File(file)) => file,
                Err(error) => {
                    pending.lock().await.remove(file_id, target);
                    return Err(td_error(error));
                }
            };
        self.bridge.complete_download(&file).await;
        Ok(())
    }

    /// The sign-in screen for the current state, or `None` when signed in.
    ///
    /// # Errors
    /// Fails if the current authorization step cannot be determined.
    pub async fn login_prompt(&self) -> Result<Option<LoginStep>> {
        match self.current_step().await? {
            td_core::AuthStep::Ready => Ok(None),
            step => Ok(Some(login_step(step))),
        }
    }
}

/// A silent 406 must not mask a later reportable error in the same batch.
async fn request_batch<T, F: std::future::Future<Output = Result<()>>>(
    targets: impl IntoIterator<Item = T>,
    mut request: impl FnMut(T) -> F,
) -> Result<()> {
    let mut failure = None;
    for target in targets {
        let Err(error) = request(target).await else {
            continue;
        };
        if failure.as_ref().is_none_or(td_core::is_ignored) {
            failure = Some(error);
        }
    }
    failure.map_or(Ok(()), Err)
}

fn preview_targets(message_ids: Vec<MsgId>) -> impl Iterator<Item = MsgId> {
    message_ids.into_iter().take(32)
}

/// Wait for one sign-in step, giving `TDLib` time to answer.
async fn next_step(session: &mut td_core::TdSession) -> Result<td_core::AuthStep> {
    match Box::pin(tokio::time::timeout(
        std::time::Duration::from_secs(30),
        session.next_step(),
    ))
    .await
    {
        Ok(result) => result,
        Err(_) => Err(anyhow::anyhow!(
            "TDLib did not report a sign-in state after {:?}; check the network/proxy \
             (enable RUST_LOG=debug for connection-state details)",
            session.step()
        )),
    }
}

/// How `TDLib` reaches Telegram: directly (e.g. through a VPN), via a native
/// `MTProto` proxy (tg-ws-proxy), or via the local SOCKS5 bridge. SELECTED at
/// connect time from the UI override, else from the environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyRoute {
    /// No proxy; any proxy from a previous session is disabled in `TDLib`.
    Direct,
    /// `addProxy` with `ProxyTypeMtproto` straight to tg-ws-proxy.
    Native,
    /// `addProxy` SOCKS5 to the local bridge, which dials tg-ws-proxy.
    Socks,
}

impl ProxyRoute {
    /// Short label for startup diagnostics.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Direct => "Proxy: Direct (VPN)",
            Self::Native => "Proxy: MTProto (1443)",
            Self::Socks => "Proxy: SOCKS bridge",
        }
    }

    /// Next route in the Direct / `MTProto` / SOCKS sequence.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Direct => Self::Native,
            Self::Native => Self::Socks,
            Self::Socks => Self::Direct,
        }
    }
}

/// UI-selected route for the next connect; 0 means "follow the environment".
static PROXY_ROUTE_OVERRIDE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Pick the route for the next reconnect from the login screen.
pub fn set_proxy_route_override(route: ProxyRoute) {
    let value = match route {
        ProxyRoute::Direct => 1,
        ProxyRoute::Native => 2,
        ProxyRoute::Socks => 3,
    };
    PROXY_ROUTE_OVERRIDE.store(value, std::sync::atomic::Ordering::Relaxed);
}

/// Let an explicit proxy selection supersede the login route on reconnect.
pub fn clear_proxy_route_override() {
    PROXY_ROUTE_OVERRIDE.store(0, std::sync::atomic::Ordering::Relaxed);
}

fn proxy_route_override() -> Option<ProxyRoute> {
    match PROXY_ROUTE_OVERRIDE.load(std::sync::atomic::Ordering::Relaxed) {
        1 => Some(ProxyRoute::Direct),
        2 => Some(ProxyRoute::Native),
        3 => Some(ProxyRoute::Socks),
        _ => None,
    }
}

/// The route the environment alone selects: SOCKS URL wins, then an
/// `MTProxy` secret, else direct.
pub fn configured_proxy_route() -> ProxyRoute {
    resolve_proxy_route(
        None,
        std::env::var("TG_PROXY_URL")
            .ok()
            .as_deref()
            .and_then(socks5_addr)
            .is_some(),
        std::env::var("TG_MT_PROXY_SECRET").is_ok_and(|secret| !secret.trim().is_empty()),
    )
}

const fn resolve_proxy_route(
    override_route: Option<ProxyRoute>,
    socks_configured: bool,
    secret_configured: bool,
) -> ProxyRoute {
    if let Some(route) = override_route {
        return route;
    }
    if socks_configured {
        ProxyRoute::Socks
    } else if secret_configured {
        ProxyRoute::Native
    } else {
        ProxyRoute::Direct
    }
}

/// Start the shared SOCKS5 bridge once; reconnects reuse it.
static PROXY_BRIDGE: tokio::sync::OnceCell<()> = tokio::sync::OnceCell::const_new();

/// Build a `TDLib` adapter for `startup`, routed through the proxy if configured.
///
/// # Errors
/// Fails if local storage or the protocol client cannot be initialized.
pub async fn connect(
    startup: &crate::startup::Startup,
    api_id: i32,
    api_hash: &str,
) -> Result<TdTg> {
    // A test DC must never use the production database or session.
    if startup.use_test_dc && !crate::startup::tdlib_path_is_test(&startup.tdlib_path) {
        anyhow::bail!(
            "TG_TD_USE_TEST_DC is set but the TDLib directory is not tdlib-test; refusing to use the production database"
        );
    }
    let socks5 = std::env::var("TG_PROXY_URL")
        .ok()
        .as_deref()
        .and_then(socks5_addr);
    let secret = std::env::var("TG_MT_PROXY_SECRET")
        .ok()
        .filter(|secret| !secret.trim().is_empty());
    let prefs = tokio::task::spawn_blocking(crate::persist::load_preferences).await?;
    let mut settings = if startup.use_test_dc {
        prefs.test_proxy
    } else {
        prefs.proxy
    };
    if proxy_route_override().is_some() {
        settings.mode = ProxyMode::Environment;
    }
    let route = resolve_proxy_route(proxy_route_override(), socks5.is_some(), secret.is_some());
    let route_label = match settings.mode {
        ProxyMode::Environment => route.label(),
        ProxyMode::Direct => "Direct",
        ProxyMode::System => "Windows system proxy",
        ProxyMode::Custom(_) => "Custom proxy",
    };
    tracing::info!(
        route = %route_label,
        override_applied = proxy_route_override().is_some(),
        "connecting TDLib"
    );
    // The local SOCKS5->obfuscated2 bridge only serves the SOCKS5 path; the
    // native MTProto path below talks to tg-ws-proxy directly, no bridge.
    if route == ProxyRoute::Socks
        && matches!(settings.mode, ProxyMode::Environment | ProxyMode::Custom(_))
    {
        PROXY_BRIDGE
            .get_or_try_init(|| async {
                if let Some(config) = tg_core::proxy_bridge::from_env()? {
                    tg_core::proxy_bridge::spawn(config).await?;
                }
                Ok::<(), anyhow::Error>(())
            })
            .await?;
    }
    let mut session = td_core::TdSession::shared(td_core::TdlibParameters {
        database_directory: startup.tdlib_path.join("db"),
        files_directory: startup.tdlib_path.join("files"),
        api_id,
        api_hash: api_hash.to_owned(),
        use_test_dc: startup.use_test_dc,
    })
    .await;
    if settings.mode == ProxyMode::Environment {
        match route {
            ProxyRoute::Socks => {
                let Some((server, port, username, password)) = socks5 else {
                    anyhow::bail!("SOCKS route selected but TG_PROXY_URL is not set");
                };
                session.set_proxy_with_auth(server, port, username, password);
            }
            ProxyRoute::Native => {
                let Some(secret) = secret else {
                    anyhow::bail!("MTProto route selected but TG_MT_PROXY_SECRET is not set");
                };
                let (server, port) = mtproto_addr()?;
                session.set_mtproto_proxy(server, port, secret);
            }
            ProxyRoute::Direct => session.set_direct(),
        }
    } else if settings.mode == ProxyMode::Direct {
        session.set_direct();
    }
    let mut adapter = TdTg::from_session(session);
    adapter.proxy_settings = settings;
    Ok(adapter)
}

/// `MTProxy` listener address from `TG_MT_PROXY_ADDR`, defaulting to the
/// local tg-ws-proxy port. A configured but unparsable value is an error,
/// never a silent fallback to direct connection.
fn mtproto_addr() -> Result<(String, u16)> {
    match std::env::var("TG_MT_PROXY_ADDR") {
        Ok(raw) if !raw.trim().is_empty() => {
            let addr: std::net::SocketAddr = raw
                .trim()
                .parse()
                .map_err(|_| anyhow::anyhow!("TG_MT_PROXY_ADDR is not a socket address"))?;
            Ok((addr.ip().to_string(), addr.port()))
        }
        _ => Ok(("127.0.0.1".to_owned(), 1443)),
    }
}

/// Host, port and credentials of a SOCKS5 URL such as
/// `socks5://user:pass@proxy.example:9050`. Userinfo is optional; a
/// user-only authority yields an empty password. Credentials are
/// percent-decoded and never logged.
fn socks5_addr(raw: &str) -> Option<(String, u16, String, String)> {
    let raw = raw.trim();
    let authority = raw.strip_prefix("socks5://").unwrap_or(raw);
    // The last '@' separates userinfo from the host, so an unencoded '@'
    // inside a password stays part of the credentials.
    let (userinfo, authority) = match authority.rsplit_once('@') {
        Some((userinfo, authority)) => (Some(userinfo), authority),
        None => (None, authority),
    };
    let (username, password) = match userinfo {
        Some(userinfo) => match userinfo.split_once(':') {
            Some((user, pass)) => (percent_decode_userinfo(user), percent_decode_userinfo(pass)),
            None => (percent_decode_userinfo(userinfo), String::new()),
        },
        None => (String::new(), String::new()),
    };
    let (host, port) = authority.rsplit_once(':')?;
    let host = host.trim_matches(['[', ']']);
    let port = port.parse().ok()?;
    (!host.is_empty()).then(|| (host.to_owned(), port, username, password))
}

/// Minimal percent-decoding for URL userinfo: a valid `%XX` becomes the
/// byte it names, a malformed `%` is kept literally. The decoded bytes are
/// read as lossy UTF-8, so non-UTF-8 escapes never panic.
fn percent_decode_userinfo(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        let escaped = if byte == b'%' && index + 2 < bytes.len() {
            match (hex_value(bytes[index + 1]), hex_value(bytes[index + 2])) {
                (Some(high), Some(low)) => Some((high << 4) | low),
                _ => None,
            }
        } else {
            None
        };
        if let Some(escaped) = escaped {
            decoded.push(escaped);
            index += 3;
        } else {
            decoded.push(byte);
            index += 1;
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

/// Value of one ASCII hex digit, or `None` for any other byte.
const fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn td_error(error: tdlib_rs::types::Error) -> anyhow::Error {
    anyhow::Error::new(td_core::TdError {
        code: error.code,
        message: error.message,
    })
}

/// Display name for a sender id (`TDLib` users are positive, chats negative).
pub(crate) async fn resolve_sender(id: i64, client: &TdClient) -> String {
    if id > 0 {
        match td_core::call(tdlib_rs::functions::get_user(id, client.id())).await {
            Ok(tdlib_rs::enums::User::User(user)) => {
                let name = format!("{} {}", user.first_name, user.last_name);
                let name = name.trim();
                if name.is_empty() {
                    "User".into()
                } else {
                    name.to_owned()
                }
            }
            _ => "User".into(),
        }
    } else {
        match td_core::call(tdlib_rs::functions::get_chat(id, client.id())).await {
            Ok(tdlib_rs::enums::Chat::Chat(chat)) => chat.title,
            _ => "Chat".into(),
        }
    }
}

/// Map a `TDLib` sign-in step to the login screen.
fn login_step(step: td_core::AuthStep) -> LoginStep {
    match step {
        td_core::AuthStep::Parameters | td_core::AuthStep::Phone => LoginStep::Phone,
        td_core::AuthStep::Code => LoginStep::Code {
            hint: "code".into(),
        },
        td_core::AuthStep::Password => LoginStep::Password { hint: "2FA".into() },
        td_core::AuthStep::QrCode(link) => LoginStep::QrCode(link),
        td_core::AuthStep::Ready => LoginStep::LoggedIn,
        td_core::AuthStep::Closed => LoginStep::Failed("TDLib closed the session".into()),
        td_core::AuthStep::Other(state) => {
            LoginStep::Failed(format!("unsupported sign-in state: {state}"))
        }
    }
}

/// Fetch and map one dialog behind the concurrency semaphore.
///
/// Returns `None` when the dialog must be skipped: the semaphore closed
/// (logged here) or `getChat` failed (logged with the original warning,
/// including the parse-failure panic `td_core::call` turns into an error).
/// A failed `getUser` enrichment never drops the dialog.
async fn fetch_dialog(
    client: TdClient,
    id: i64,
    semaphore: Arc<tokio::sync::Semaphore>,
) -> Option<Chat> {
    // Held across the awaits below on purpose: the permit is the bound.
    let Ok(_permit) = semaphore.acquire().await else {
        tracing::warn!(
            chat_id = id,
            "skipping dialog after failed semaphore acquire"
        );
        return None;
    };
    // A chat whose payload the generated types cannot parse (schema drift
    // in tdjson) is skipped instead of killing the bootstrap.
    let tdlib_rs::enums::Chat::Chat(chat) =
        match td_core::call(tdlib_rs::functions::get_chat(id, client.id())).await {
            Ok(chat) => chat,
            Err(error) => {
                tracing::warn!(
                    chat_id = id,
                    class = error_class(&error),
                    "skipping dialog after failed getChat"
                );
                return None;
            }
        };
    let mut mapped = map_chat(&chat);
    if let ChatType::Private(private) = &chat.r#type {
        if let Ok(tdlib_rs::enums::User::User(user)) =
            td_core::call(tdlib_rs::functions::get_user(private.user_id, client.id())).await
        {
            mapped.is_contact = user.is_contact;
            mapped.verified = user.verification_status.is_some();
            mapped.is_bot = matches!(user.r#type, tdlib_rs::enums::UserType::Bot(_));
            mapped.online = matches!(user.status, tdlib_rs::enums::UserStatus::Online(_));
        }
    }
    Some(mapped)
}

/// Map a `TDLib` folder icon name ("Groups", "Bots", …) to the
/// generated tinted-icon base name in `assets/icons-td/` (port 2.2;
/// the rail falls back to the generic folder glyph when absent).
fn folder_icon_name(icon_name: &str) -> String {
    match icon_name.to_lowercase().as_str() {
        "groups" | "group" => "folders_folders_group".into(),
        "channels" | "channel" => "folders_folders_channels".into(),
        other => format!("folders_folders_{other}"),
    }
}

/// Fetch one folder definition behind the concurrency semaphore.
async fn fetch_one_folder(
    client: TdClient,
    info: tdlib_rs::types::ChatFolderInfo,
    semaphore: Arc<tokio::sync::Semaphore>,
) -> Option<Folder> {
    let _permit = semaphore.acquire().await.ok()?;
    let tdlib_rs::enums::ChatFolder::ChatFolder(folder) =
        match td_core::call(tdlib_rs::functions::get_chat_folder(info.id, client.id())).await {
            Ok(folder) => folder,
            Err(error) => {
                tracing::warn!(
                    folder_id = info.id,
                    class = error_class(&error),
                    "skipping folder after failed fetch"
                );
                return None;
            }
        };
    Some(Folder {
        id: FOLDER_OFFSET + i64::from(info.id),
        title: info.name.text.text,
        icon: folder_icon_name(&info.icon.name),
        include_peers: folder.included_chat_ids,
        exclude_peers: folder.excluded_chat_ids,
        contacts: folder.include_contacts,
        non_contacts: folder.include_non_contacts,
        bots: folder.include_bots,
        groups: folder.include_groups,
        broadcasts: folder.include_channels,
        exclude_muted: folder.exclude_muted,
        exclude_read: folder.exclude_read,
        exclude_archived: folder.exclude_archived,
        ..Folder::default()
    })
}

/// Fetch one folder definition by its info (create/edit follow-up).
async fn fetch_folder_info(
    client: &TdClient,
    info: tdlib_rs::types::ChatFolderInfo,
) -> Result<Folder> {
    let semaphore = Arc::new(tokio::sync::Semaphore::new(1));
    fetch_one_folder(client.clone(), info, semaphore)
        .await
        .ok_or_else(|| anyhow::anyhow!("folder definition unavailable after save"))
}

/// Build the `TDLib` `ChatFolder` object for create/edit requests.
fn folder_spec_to_td(spec: &crate::model::FolderSpec) -> tdlib_rs::types::ChatFolder {
    tdlib_rs::types::ChatFolder {
        name: tdlib_rs::types::ChatFolderName {
            text: tdlib_rs::types::FormattedText {
                text: spec.title.clone(),
                entities: Vec::new(),
            },
            animate_custom_emoji: false,
        },
        icon: (!spec.icon_name.is_empty()).then(|| tdlib_rs::types::ChatFolderIcon {
            name: spec.icon_name.clone(),
        }),
        color_id: spec.color_id,
        is_shareable: false,
        pinned_chat_ids: spec.pinned_chat_ids.clone(),
        included_chat_ids: spec.included_chat_ids.clone(),
        excluded_chat_ids: spec.excluded_chat_ids.clone(),
        exclude_muted: spec.exclude_muted,
        exclude_read: spec.exclude_read,
        exclude_archived: spec.exclude_archived,
        include_contacts: spec.include_contacts,
        include_non_contacts: spec.include_non_contacts,
        include_bots: spec.include_bots,
        include_groups: spec.include_groups,
        include_channels: spec.include_channels,
    }
}

/// Folder list with the built-in All/Archived rows plus one entry per
/// server folder, fetched with bounded concurrency (order preserved).
/// A folder whose definition cannot be fetched is skipped with a warning
/// instead of failing the whole list.
pub(crate) async fn fetch_folders(
    infos: Vec<tdlib_rs::types::ChatFolderInfo>,
    client: &TdClient,
) -> Vec<Folder> {
    let mut folders = vec![
        Folder {
            id: 0,
            title: "All Chats".into(),
            icon: "chats".into(),
            ..Folder::default()
        },
        Folder {
            id: 1,
            title: "Archived".into(),
            icon: "archive".into(),
            archived: true,
            ..Folder::default()
        },
    ];
    let semaphore = Arc::new(tokio::sync::Semaphore::new(DIALOG_FETCH_CONCURRENCY));
    let mut handles = Vec::with_capacity(infos.len());
    for info in infos {
        let client = client.clone();
        let semaphore = Arc::clone(&semaphore);
        handles.push(tokio::spawn(async move {
            fetch_one_folder(client, info, semaphore).await
        }));
    }
    for handle in handles {
        if let Ok(Some(folder)) = handle.await {
            folders.push(folder);
        }
    }
    folders
}

impl TgClient for TdTg {
    fn proxy_settings(&self) -> ProxySettings {
        self.proxy_settings
    }
    fn connected(&self) -> bool {
        self.bridge.connected()
    }

    async fn prefer_ipv6(&self, enabled: bool) -> Result<()> {
        let value = tdlib_rs::enums::OptionValue::Boolean(tdlib_rs::types::OptionValueBoolean {
            value: enabled,
        });
        td_core::call_mutating(tdlib_rs::functions::set_option(
            "prefer_ipv6".into(),
            Some(value),
            self.client.id(),
        ))
        .await
    }

    async fn use_system_proxy(&self) -> Result<()> {
        let spec = tokio::task::spawn_blocking(crate::proxy::system_proxy).await??;
        self.add_proxy(spec).await.map(|_| ())
    }
    async fn chats(&self) -> Result<Vec<Chat>> {
        let mut ids = self.chat_ids(None).await?;
        // Archived chats live in their own list; the sidebar shows both.
        if let Ok(archived) = self.chat_ids(Some(ChatList::Archive)).await {
            extend_unique(&mut ids, archived);
        }
        // Chats filed only into a custom folder may have no Main list
        // position (and their folder pin rides the folder position),
        // so pull every announced folder list too and dedupe.
        for info in self.bridge.folder_infos_snapshot().await {
            let list = ChatList::Folder(tdlib_rs::types::ChatListFolder {
                chat_folder_id: info.id,
            });
            if let Ok(folder_ids) = self.chat_ids(Some(list)).await {
                extend_unique(&mut ids, folder_ids);
            }
        }
        // Fetch dialogs concurrently, bounded by a semaphore: each spawned
        // task maps one id behind a permit, so at most
        // DIALOG_FETCH_CONCURRENCY getChat/getUser round-trips are in flight.
        // Handles stay in `ids` order and are awaited in that order, which
        // preserves the original ordering regardless of completion order.
        let semaphore = Arc::new(tokio::sync::Semaphore::new(DIALOG_FETCH_CONCURRENCY));
        let mut handles = Vec::with_capacity(ids.len());
        for id in ids.iter().copied() {
            let client = self.client.clone();
            let semaphore = Arc::clone(&semaphore);
            handles.push(tokio::spawn(async move {
                fetch_dialog(client, id, semaphore).await
            }));
        }
        let mut result = Vec::with_capacity(handles.len());
        for (handle, id) in handles.into_iter().zip(ids.iter().copied()) {
            match handle.await {
                Ok(Some(chat)) => result.push(chat),
                // fetch_dialog already logged the failed getChat.
                Ok(None) => {}
                Err(_) => {
                    // JoinError payload dropped (may embed a tdjson response).
                    tracing::warn!(chat_id = id, "skipping dialog after failed mapping");
                }
            }
        }
        Ok(result)
    }

    async fn me(&self) -> Result<Option<Me>> {
        let tdlib_rs::enums::User::User(user) =
            td_core::call(tdlib_rs::functions::get_me(self.client.id())).await?;
        let username = user
            .usernames
            .as_ref()
            .and_then(|names| names.active_usernames.first())
            .cloned()
            .unwrap_or_default();
        Ok(Some(map_me_fields(
            user.id,
            &user.first_name,
            &user.last_name,
            &username,
            &user.phone_number,
        )))
    }

    async fn pinned_message(&self, chat_id: ChatId) -> Result<Option<Message>> {
        match td_core::call(tdlib_rs::functions::get_chat_pinned_message(
            chat_id,
            self.client.id(),
        ))
        .await
        {
            Ok(tdlib_rs::enums::Message::Message(message)) => Ok(Some(map_message(&message))),
            // TDLib answers a plain 400 when the chat has no pin.
            Err(error)
                if error
                    .downcast_ref::<td_core::TdError>()
                    .is_some_and(|td| td.code == 400) =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    async fn pin_message(&self, chat_id: ChatId, id: MsgId) -> Result<()> {
        td_core::call_mutating(tdlib_rs::functions::pin_chat_message(
            chat_id,
            id,
            false,
            false,
            self.client.id(),
        ))
        .await
    }

    async fn unpin_message(&self, chat_id: ChatId, id: MsgId) -> Result<()> {
        td_core::call_mutating(tdlib_rs::functions::unpin_chat_message(
            chat_id,
            id,
            self.client.id(),
        ))
        .await
    }

    async fn proxies(&self) -> Result<Vec<crate::model::ProxyInfo>> {
        let tdlib_rs::enums::AddedProxies::AddedProxies(added) =
            td_core::call(tdlib_rs::functions::get_proxies(self.client.id())).await?;
        Ok(added.proxies.iter().map(map_proxy).collect())
    }

    async fn ping_proxy(&self, id: i32) -> Result<std::time::Duration> {
        let tdlib_rs::enums::AddedProxies::AddedProxies(added) =
            td_core::call(tdlib_rs::functions::get_proxies(self.client.id())).await?;
        let endpoint = added
            .proxies
            .into_iter()
            .find(|entry| entry.id == id)
            .ok_or_else(|| anyhow::anyhow!("proxy no longer registered"))?;
        let tdlib_rs::enums::Seconds::Seconds(sample) = td_core::call(
            tdlib_rs::functions::ping_proxy(Some(endpoint.proxy), self.client.id()),
        )
        .await?;
        Ok(std::time::Duration::try_from_secs_f64(sample.seconds)?)
    }

    async fn add_proxy(&self, spec: crate::model::ProxySpec) -> Result<i32> {
        let tdlib_rs::enums::AddedProxy::AddedProxy(added) = td_core::call_mutating(
            tdlib_rs::functions::add_proxy(proxy_spec_to_td(&spec), true, self.client.id()),
        )
        .await?;
        Ok(added.id)
    }

    async fn edit_proxy(
        &self,
        id: i32,
        spec: crate::model::ProxySpec,
        keep_auth: bool,
    ) -> Result<()> {
        let tdlib_rs::enums::AddedProxies::AddedProxies(added) =
            td_core::call(tdlib_rs::functions::get_proxies(self.client.id())).await?;
        let current = added
            .proxies
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| anyhow::anyhow!("proxy no longer registered"))?;
        let mut endpoint = proxy_spec_to_td(&spec);
        if keep_auth {
            keep_proxy_auth(&mut endpoint, current.proxy.clone())?;
        }
        anyhow::ensure!(
            !added
                .proxies
                .iter()
                .any(|p| p.id != id && p.proxy == endpoint),
            "duplicate proxy"
        );
        td_core::call_mutating(tdlib_rs::functions::edit_proxy(
            id,
            endpoint,
            current.is_enabled,
            self.client.id(),
        ))
        .await
        .map(|_| ())
    }

    async fn set_proxy_enabled(&self, id: i32, enabled: bool) -> Result<()> {
        if enabled {
            td_core::call_mutating(tdlib_rs::functions::enable_proxy(id, self.client.id())).await
        } else {
            self.disable_proxies().await
        }
    }

    async fn disable_proxies(&self) -> Result<()> {
        td_core::call_mutating(tdlib_rs::functions::disable_proxy(self.client.id())).await
    }

    async fn remove_proxy(&self, id: i32) -> Result<()> {
        td_core::call_mutating(tdlib_rs::functions::remove_proxy(id, self.client.id())).await
    }

    async fn set_blocked(&self, chat_id: ChatId, blocked: bool) -> Result<()> {
        let tdlib_rs::enums::Chat::Chat(chat) =
            td_core::call(tdlib_rs::functions::get_chat(chat_id, self.client.id())).await?;
        let sender = match &chat.r#type {
            ChatType::Private(private) => {
                tdlib_rs::enums::MessageSender::User(tdlib_rs::types::MessageSenderUser {
                    user_id: private.user_id,
                })
            }
            _ => {
                tdlib_rs::enums::MessageSender::Chat(tdlib_rs::types::MessageSenderChat { chat_id })
            }
        };
        let list = blocked.then_some(tdlib_rs::enums::BlockList::Main);
        td_core::call_mutating(tdlib_rs::functions::set_message_sender_block_list(
            sender,
            list,
            self.client.id(),
        ))
        .await
    }

    async fn clear_history(&self, chat_id: ChatId) -> Result<()> {
        td_core::call_mutating(tdlib_rs::functions::delete_chat_history(
            chat_id,
            false,
            true,
            self.client.id(),
        ))
        .await
    }

    async fn delete_chat(&self, chat_id: ChatId) -> Result<()> {
        td_core::call_mutating(tdlib_rs::functions::delete_chat(chat_id, self.client.id())).await
    }

    async fn create_folder(&self, spec: crate::model::FolderSpec) -> Result<Folder> {
        let tdlib_rs::enums::ChatFolderInfo::ChatFolderInfo(info) = td_core::call_mutating(
            tdlib_rs::functions::create_chat_folder(folder_spec_to_td(&spec), self.client.id()),
        )
        .await?;
        fetch_folder_info(&self.client, info).await
    }

    async fn edit_folder(&self, server_id: i32, spec: crate::model::FolderSpec) -> Result<Folder> {
        let tdlib_rs::enums::ChatFolderInfo::ChatFolderInfo(info) =
            td_core::call_mutating(tdlib_rs::functions::edit_chat_folder(
                server_id,
                folder_spec_to_td(&spec),
                self.client.id(),
            ))
            .await?;
        fetch_folder_info(&self.client, info).await
    }

    async fn delete_folder(&self, server_id: i32) -> Result<()> {
        td_core::call_mutating(tdlib_rs::functions::delete_chat_folder(
            server_id,
            Vec::new(),
            self.client.id(),
        ))
        .await
    }

    async fn reorder_folders(&self, server_ids: Vec<i32>) -> Result<()> {
        // Main list stays first (non-Premium position rule).
        td_core::call_mutating(tdlib_rs::functions::reorder_chat_folders(
            server_ids,
            0,
            self.client.id(),
        ))
        .await
    }

    async fn folders(&self) -> Result<Vec<Folder>> {
        let infos = self
            .bridge
            .folder_infos(std::time::Duration::from_secs(5))
            .await;
        Ok(fetch_folders(infos, &self.client).await)
    }

    async fn history(
        &self,
        chat_id: ChatId,
        offset_id: MsgId,
        limit: usize,
    ) -> Result<Vec<Message>> {
        // TDLib expects openChat/closeChat pairing as the user moves
        // between chats; it also drives chat loading for the opened chat.
        // History loads for the already-open chat (older/newer pages,
        // jump-to) are no-ops here.
        let changed_from = {
            let mut open = match self.open_chat.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            if *open == Some(chat_id) {
                None
            } else {
                Some(open.replace(chat_id))
            }
        };
        if let Some(previous) = changed_from {
            if let Some(previous_id) = previous {
                let _ = td_core::call(tdlib_rs::functions::close_chat(
                    previous_id,
                    self.client.id(),
                ))
                .await;
            }
            if let Err(error) =
                td_core::call(tdlib_rs::functions::open_chat(chat_id, self.client.id())).await
            {
                tracing::warn!(chat_id, class = error_class(&error), "openChat failed");
            }
        }
        // TDLib chooses how many messages to return ("can be smaller than
        // the specified limit") and a just-opened chat may only have its
        // local tail ready. Page backwards until the requested limit is
        // collected or a page adds nothing new — this is what makes the
        // first open show a full page instead of only the last rows, so
        // reopening the chat is no longer needed to see history.
        let limit_i32 = history_page_limit(limit);
        let mut raw: Vec<TdMessage> = Vec::new();
        let mut seen: std::collections::HashSet<i64> = std::collections::HashSet::new();
        let mut from = if offset_id == i64::MAX { 0 } else { offset_id };
        loop {
            let response = td_core::call(tdlib_rs::functions::get_chat_history(
                chat_id,
                from,
                0,
                limit_i32,
                false,
                self.client.id(),
            ))
            .await?;
            let tdlib_rs::enums::Messages::Messages(messages) = response;
            let mut added = 0;
            for message in messages.messages.into_iter().flatten() {
                if seen.insert(message.id) {
                    raw.push(message);
                    added += 1;
                }
            }
            if raw.len() >= limit || added == 0 {
                break;
            }
            let Some(oldest) = raw.iter().map(|message| message.id).min() else {
                break;
            };
            if oldest <= 0 {
                break;
            }
            // Inclusive anchor: TDLib returns the from-message itself;
            // the dedupe above absorbs the overlap.
            from = oldest;
        }
        raw.sort_by_key(|message| std::cmp::Reverse(message.id));
        raw.truncate(limit);
        let mut rows: Vec<Message> = raw
            .iter()
            // TDLib includes the anchor message; the app pages strictly older.
            .filter(|message| offset_id == i64::MAX || message.id != offset_id)
            .map(map_message)
            .collect();
        // TDLib returns newest first; the feed renders oldest first.
        rows.reverse();
        // Sender names are not part of a message; resolve each once per page.
        let mut names: std::collections::HashMap<i64, String> = std::collections::HashMap::new();
        for message in &mut rows {
            if message.outgoing {
                continue;
            }
            if let std::collections::hash_map::Entry::Vacant(entry) = names.entry(message.sender_id)
            {
                let name = resolve_sender(message.sender_id, &self.client).await;
                entry.insert(name);
            }
            if let Some(name) = names.get(&message.sender_id) {
                message.sender_name.clone_from(name);
            }
        }
        // Replies without a quote/content payload carry only a placeholder.
        // Resolve them without new RPCs when the original is in this page,
        // and fetch each distinct missing original at most once (bounded),
        // so the quote shows the real sender and text.
        let unresolved = |reply: &crate::model::Reply| {
            reply.sender == "Message" && reply.snippet == "Original message"
        };
        let mut resolved: std::collections::HashMap<i64, crate::model::Reply> =
            std::collections::HashMap::new();
        for target in &rows {
            if let Some(reply) = &target.reply {
                if unresolved(reply) && !resolved.contains_key(&reply.id) {
                    if let Some(original) = rows.iter().find(|row| row.id == reply.id) {
                        resolved.insert(reply.id, crate::model::Reply::from_message(original));
                    }
                }
            }
        }
        let mut missing: Vec<i64> = Vec::new();
        for message in &rows {
            if let Some(reply) = &message.reply {
                if unresolved(reply)
                    && !resolved.contains_key(&reply.id)
                    && !missing.contains(&reply.id)
                {
                    missing.push(reply.id);
                }
            }
        }
        for reply_id in missing.into_iter().take(20) {
            if let Ok(tdlib_rs::enums::Message::Message(original)) = td_core::call(
                tdlib_rs::functions::get_message(chat_id, reply_id, self.client.id()),
            )
            .await
            {
                let mut original = map_message(&original);
                if !original.outgoing && original.sender_name.is_empty() {
                    original.sender_name = resolve_sender(original.sender_id, &self.client).await;
                }
                resolved.insert(reply_id, crate::model::Reply::from_message(&original));
            }
        }
        for message in &mut rows {
            if let Some(reply) = &message.reply {
                if unresolved(reply) {
                    if let Some(resolved_reply) = resolved.get(&reply.id) {
                        message.reply = Some(resolved_reply.clone());
                    }
                }
            }
        }
        Ok(rows)
    }

    async fn send(&self, message: Message) -> Result<Acknowledgement> {
        let random_id = message.random_id;
        let content = text_content(outgoing_text(message.text));
        let reply = message.reply.map(|reply| {
            tdlib_rs::enums::InputMessageReplyTo::Message(
                tdlib_rs::types::InputMessageReplyToMessage {
                    message_id: reply.id,
                    quote: None,
                    checklist_task_id: 0,
                },
            )
        });
        let sent = td_core::call_mutating(tdlib_rs::functions::send_message(
            message.chat_id,
            None,
            reply,
            None,
            content,
            self.client.id(),
        ))
        .await?;
        let tdlib_rs::enums::Message::Message(sent) = sent;
        self.accepted(&sent, random_id).await
    }

    async fn stickers(&self) -> Result<Vec<crate::model::StickerRef>> {
        let response = td_core::call(tdlib_rs::functions::get_stickers(
            tdlib_rs::enums::StickerType::Regular,
            String::new(),
            60,
            0,
            self.client.id(),
        ))
        .await?;
        let tdlib_rs::enums::Stickers::Stickers(stickers) = response;
        *self.picker_files.lock().await = picker_files(&stickers.stickers);
        Ok(sticker_refs(&stickers.stickers))
    }

    async fn sticker_thumbnail(
        &self,
        original: &str,
        auto_download: bool,
    ) -> Option<Arc<RasterImage>> {
        let ids = self.picker_files.lock().await.get(original).cloned()?;
        let client = self.client.id();
        load_picker_still(&ids, auto_download, |id, download| async move {
            let tdlib_rs::enums::File::File(file) = if download {
                td_core::call(tdlib_rs::functions::download_file(
                    id, 1, 0, 0, true, client,
                ))
                .await
                .ok()?
            } else {
                td_core::call(tdlib_rs::functions::get_file(id, client))
                    .await
                    .ok()?
            };
            cached_path(&file).map(PathBuf::from)
        })
        .await
    }

    async fn send_sticker(
        &self,
        message: Message,
        sticker: crate::model::StickerRef,
    ) -> Result<Acknowledgement> {
        let random_id = message.random_id;
        let content = tdlib_rs::enums::InputMessageContent::InputMessageSticker(
            tdlib_rs::types::InputMessageSticker {
                sticker: tdlib_rs::enums::InputFile::Remote(tdlib_rs::types::InputFileRemote {
                    id: sticker.remote_id,
                }),
                thumbnail: None,
                width: i32::try_from(sticker.width).unwrap_or(i32::MAX),
                height: i32::try_from(sticker.height).unwrap_or(i32::MAX),
                emoji: sticker.emoji,
            },
        );
        let sent = td_core::call_mutating(tdlib_rs::functions::send_message(
            message.chat_id,
            None,
            None,
            None,
            content,
            self.client.id(),
        ))
        .await?;
        let tdlib_rs::enums::Message::Message(sent) = sent;
        self.accepted(&sent, random_id).await
    }

    async fn edit(&self, chat_id: ChatId, id: MsgId, text: String) -> Result<()> {
        td_core::call_mutating(tdlib_rs::functions::edit_message_text(
            chat_id,
            id,
            text_content(outgoing_text(text)),
            self.client.id(),
        ))
        .await?;
        Ok(())
    }

    async fn delete(&self, chat_id: ChatId, ids: Vec<MsgId>, revoke: bool) -> Result<()> {
        td_core::call_mutating(tdlib_rs::functions::delete_messages(
            chat_id,
            ids,
            revoke,
            self.client.id(),
        ))
        .await
    }

    async fn read(&self, chat_id: ChatId, id: MsgId) -> Result<()> {
        td_core::call_mutating(tdlib_rs::functions::view_messages(
            chat_id,
            vec![id],
            None,
            true,
            self.client.id(),
        ))
        .await
    }

    async fn typing(&self, chat_id: ChatId) -> Result<()> {
        tdlib_rs::functions::send_chat_action(
            chat_id,
            None,
            Some(tdlib_rs::enums::ChatAction::Typing),
            self.client.id(),
        )
        .await
        .map_err(td_error)
    }

    async fn search(&self, query: String) -> Result<Vec<SearchHit>> {
        let response = td_core::call(tdlib_rs::functions::search_messages(
            None,
            query,
            String::new(),
            SEARCH_LIMIT,
            None,
            None,
            0,
            0,
            self.client.id(),
        ))
        .await?;
        let tdlib_rs::enums::FoundMessages::FoundMessages(found) = response;
        self.search_hits(found.messages).await
    }

    async fn search_in_chat(&self, chat: ChatId, query: String) -> Result<Vec<SearchHit>> {
        let response = td_core::call(tdlib_rs::functions::search_chat_messages(
            chat,
            None,
            query,
            None,
            0,
            0,
            SEARCH_LIMIT,
            None,
            self.client.id(),
        ))
        .await?;
        let tdlib_rs::enums::FoundChatMessages::FoundChatMessages(found) = response;
        self.search_hits(found.messages).await
    }

    async fn profile_photo(&self, chat_id: ChatId) -> Option<Arc<RasterImage>> {
        let client = self.client.id();
        let tdlib_rs::enums::Chat::Chat(chat) =
            td_core::call(tdlib_rs::functions::get_chat(chat_id, client))
                .await
                .ok()?;
        let photo = chat.photo?;
        let file = if cached_path(&photo.big).is_some() {
            photo.big
        } else {
            let tdlib_rs::enums::File::File(file) = td_core::call(
                tdlib_rs::functions::download_file(photo.big.id, 1, 0, 0, true, client),
            )
            .await
            .ok()?;
            file
        };
        // Twice the logical diameter for displays scaled up to 200%.
        let pixels = tg_core::tg::pixels::load(PathBuf::from(cached_path(&file)?), 224)
            .await
            .ok()?;
        Some(Arc::new(RasterImage {
            width: pixels.width,
            height: pixels.height,
            rgba: Arc::from(pixels.bytes),
        }))
    }

    async fn profile(&self, chat_id: ChatId) -> Result<Profile> {
        let tdlib_rs::enums::Chat::Chat(chat) =
            td_core::call(tdlib_rs::functions::get_chat(chat_id, self.client.id())).await?;
        let title = chat.title;
        let mut profile = Profile {
            chat_id,
            initials: initials(&title),
            color: accent_color(chat.accent_color_id),
            name: title,
            username: String::new(),
            phone: String::new(),
            bio: String::new(),
            online: false,
            blocked: matches!(chat.block_list, Some(tdlib_rs::enums::BlockList::Main)),
        };
        let tdlib_rs::enums::ChatType::Private(private) = chat.r#type else {
            return Ok(profile);
        };
        let tdlib_rs::enums::User::User(user) = td_core::call(tdlib_rs::functions::get_user(
            private.user_id,
            self.client.id(),
        ))
        .await?;
        let name = format!("{} {}", user.first_name, user.last_name);
        let name = name.trim();
        if !name.is_empty() {
            profile.name = name.to_owned();
        }
        profile.initials = initials(&profile.name);
        profile.username = user
            .usernames
            .map(|usernames| usernames.editable_username)
            .unwrap_or_default();
        profile.phone = user.phone_number;
        profile.online = matches!(user.status, tdlib_rs::enums::UserStatus::Online(_));
        if let Ok(tdlib_rs::enums::UserFullInfo::UserFullInfo(full)) = td_core::call(
            tdlib_rs::functions::get_user_full_info(private.user_id, self.client.id()),
        )
        .await
        {
            profile.bio = full.bio.map(|bio| bio.text).unwrap_or_default();
        }
        Ok(profile)
    }

    async fn login_phone(&self, phone: String) -> Result<LoginStep> {
        let mut session = self.session.lock().await;
        session.submit_phone(&phone);
        Ok(login_step(next_step(&mut session).await?))
    }

    async fn login_code(&self, code: String) -> Result<LoginStep> {
        let mut session = self.session.lock().await;
        session.submit_code(&code);
        Ok(login_step(next_step(&mut session).await?))
    }

    async fn login_password(&self, password: String) -> Result<LoginStep> {
        let mut session = self.session.lock().await;
        session.submit_password(&password);
        Ok(login_step(next_step(&mut session).await?))
    }

    async fn login_qr(&self) -> Result<LoginStep> {
        let mut session = self.session.lock().await;
        session.request_qr_code();
        Ok(login_step(next_step(&mut session).await?))
    }

    async fn login_qr_wait(&self) -> Result<LoginStep> {
        // Poll the authorization state until it leaves the QR step (the
        // user scanned and confirmed, or 2FA is next). A fresh QR link
        // (or a timeout with the QR still pending) returns the current
        // QrCode step so the shell re-renders and waits again; the link
        // rotates server-side, it is never logged here.
        let mut session = self.session.lock().await;
        let mut last_link = String::new();
        for _ in 0..10 {
            if let Ok(step) =
                tokio::time::timeout(std::time::Duration::from_secs(10), session.next_step()).await
            {
                match step? {
                    td_core::AuthStep::QrCode(link) => last_link = link,
                    other => return Ok(login_step(other)),
                }
            } else {
                let current = session.step().clone();
                return Ok(match current {
                    td_core::AuthStep::QrCode(link) => LoginStep::QrCode(link),
                    other => login_step(other),
                });
            }
        }
        Ok(LoginStep::QrCode(last_link))
    }

    async fn sign_out(&self) -> Result<()> {
        let mut session = self.session.lock().await;
        session.sign_out().await
    }

    async fn request_media(&self, chat_id: ChatId, message_ids: Vec<MsgId>) -> Result<()> {
        request_batch(preview_targets(message_ids), |id| async move {
            let failed = || {
                self.bridge.emit(crate::client::LiveEvent::MediaFailed {
                    chat_id,
                    message_id: id,
                })
            };
            // One unparsable message (schema drift) skips its preview only.
            let tdlib_rs::enums::Message::Message(message) = match td_core::call(
                tdlib_rs::functions::get_message(chat_id, id, self.client.id()),
            )
            .await
            {
                Ok(message) => message,
                Err(error) => {
                    tracing::warn!(class = error_class(&error), "skipping media request");
                    failed();
                    return Ok(());
                }
            };
            let Some(file) = preview_file(&message.content) else {
                failed();
                return Ok(());
            };
            if file.id == 0 {
                failed();
                return Ok(());
            }
            let target = Download::Media {
                chat_id,
                message_id: id,
            };
            if cached_path(file).is_some() {
                self.bridge.expect(file, target).await;
                Ok(())
            } else {
                self.start_download(file.id, target)
                    .await
                    .inspect_err(|_| failed())
            }
        })
        .await
    }

    async fn request_attachment(&self, chat_id: ChatId, message_id: MsgId) -> Result<()> {
        let result = async {
            let tdlib_rs::enums::Message::Message(message) = td_core::call(
                tdlib_rs::functions::get_message(chat_id, message_id, self.client.id()),
            )
            .await?;
            let file = attachment_file(&message.content)
                .filter(|file| file.id != 0)
                .ok_or_else(|| anyhow::anyhow!("attachment unavailable"))?;
            self.start_download(
                file.id,
                Download::Media {
                    chat_id,
                    message_id,
                },
            )
            .await
        }
        .await;
        if result.is_err() {
            self.bridge.emit(crate::client::LiveEvent::MediaFailed {
                chat_id,
                message_id,
            });
        }
        result
    }

    async fn request_full_photo(&self, chat_id: ChatId, message_id: MsgId) -> Result<()> {
        let tdlib_rs::enums::Message::Message(message) = td_core::call(
            tdlib_rs::functions::get_message(chat_id, message_id, self.client.id()),
        )
        .await?;
        let Some(file) = full_file(&message.content) else {
            return Ok(());
        };
        if file.id == 0 {
            return Ok(());
        }
        self.start_download(
            file.id,
            Download::FullPhoto {
                chat_id,
                message_id,
            },
        )
        .await
    }

    async fn request_avatars(&self, targets: Vec<AvatarTarget>) -> Result<()> {
        request_batch(targets, |target| async move {
            let file_id = match target {
                AvatarTarget::Chat(chat_id) => {
                    match td_core::call(tdlib_rs::functions::get_chat(chat_id, self.client.id()))
                        .await?
                    {
                        tdlib_rs::enums::Chat::Chat(chat) => chat.photo.map(|photo| photo.small.id),
                    }
                }
                AvatarTarget::Sender(user_id) => {
                    match td_core::call(tdlib_rs::functions::get_user(user_id, self.client.id()))
                        .await?
                    {
                        tdlib_rs::enums::User::User(user) => {
                            user.profile_photo.map(|photo| photo.small.id)
                        }
                    }
                }
            };
            if let Some(file_id) = file_id.filter(|id| *id != 0) {
                self.start_download(file_id, Download::Avatar(target))
                    .await?;
            }
            Ok(())
        })
        .await
    }

    async fn send_photo(
        &self,
        chat: ChatId,
        path: PathBuf,
        (width, height): (i32, i32),
        caption: String,
        token: i64,
    ) -> Result<Message> {
        self.send_attachment(chat, token, photo_content(path, width, height, caption))
            .await
    }

    async fn send_file(&self, chat_id: ChatId, path: PathBuf, random_id: i64) -> Result<Message> {
        let content = tdlib_rs::enums::InputMessageContent::InputMessageDocument(
            tdlib_rs::types::InputMessageDocument {
                document: tdlib_rs::enums::InputFile::Local(tdlib_rs::types::InputFileLocal {
                    path: path.to_string_lossy().into_owned(),
                }),
                thumbnail: None,
                // Let TDLib detect images, videos and animations by content.
                disable_content_type_detection: false,
                caption: None,
            },
        );
        self.send_attachment(chat_id, random_id, content).await
    }

    async fn forward(&self, from: ChatId, ids: Vec<MsgId>, to: ChatId) -> Result<Vec<Message>> {
        let response = td_core::call_mutating(tdlib_rs::functions::forward_messages(
            to,
            None,
            from,
            ids,
            None,
            false,
            false,
            self.client.id(),
        ))
        .await?;
        let tdlib_rs::enums::Messages::Messages(messages) = response;
        Ok(messages
            .messages
            .into_iter()
            .flatten()
            .map(|message| map_message(&message))
            .collect())
    }

    async fn vote(&self, chat: ChatId, id: MsgId, options: Vec<i32>) -> Result<()> {
        td_core::call_mutating(tdlib_rs::functions::set_poll_answer(
            chat,
            id,
            options,
            self.client.id(),
        ))
        .await
    }

    async fn set_task(&self, chat: ChatId, id: MsgId, task: i32, done: bool) -> Result<()> {
        let (completed, reopened) = task_change(task, done);
        td_core::call_mutating(tdlib_rs::functions::mark_checklist_tasks_as_done(
            chat,
            id,
            completed,
            reopened,
            self.client.id(),
        ))
        .await
    }

    async fn react(&self, chat_id: ChatId, id: MsgId, emoji: String) -> Result<()> {
        let tdlib_rs::enums::Message::Message(message) = td_core::call(
            tdlib_rs::functions::get_message(chat_id, id, self.client.id()),
        )
        .await?;
        let chosen = message
            .interaction_info
            .and_then(|info| info.reactions)
            .is_some_and(|reactions| {
                reactions.reactions.iter().any(|row| {
                    row.is_chosen
                        && matches!(
                            &row.r#type,
                            tdlib_rs::enums::ReactionType::Emoji(emoji_type)
                                if emoji_type.emoji == emoji
                        )
                })
            });
        let reaction =
            tdlib_rs::enums::ReactionType::Emoji(tdlib_rs::types::ReactionTypeEmoji { emoji });
        if chosen {
            td_core::call_mutating(tdlib_rs::functions::remove_message_reaction(
                chat_id,
                id,
                reaction,
                self.client.id(),
            ))
            .await
        } else {
            td_core::call_mutating(tdlib_rs::functions::add_message_reaction(
                chat_id,
                id,
                reaction,
                false,
                true,
                self.client.id(),
            ))
            .await
        }
    }

    async fn menu_rights(&self, chat: ChatId, id: MsgId) -> Result<crate::model::MenuRights> {
        let tdlib_rs::enums::MessageProperties::MessageProperties(properties) = td_core::call(
            tdlib_rs::functions::get_message_properties(chat, id, self.client.id()),
        )
        .await?;
        Ok(menu_rights(&properties))
    }

    async fn message_link(&self, chat: ChatId, id: MsgId) -> Result<String> {
        let tdlib_rs::enums::MessageLink::MessageLink(link) = td_core::call(
            tdlib_rs::functions::get_message_link(chat, id, 0, false, false, self.client.id()),
        )
        .await?;
        anyhow::ensure!(!link.link.is_empty(), "empty message link");
        Ok(link.link)
    }

    async fn available_reactions(&self, chat_id: ChatId, id: MsgId) -> Result<Vec<String>> {
        let response = td_core::call(tdlib_rs::functions::get_message_available_reactions(
            chat_id,
            id,
            8,
            self.client.id(),
        ))
        .await?;
        let tdlib_rs::enums::AvailableReactions::AvailableReactions(list) = response;
        Ok(available_emoji_glyphs(&list))
    }

    async fn pin(&self, chat_id: ChatId, pin: bool) -> Result<()> {
        // A chat is pinned inside the list it belongs to.
        let list =
            match td_core::call(tdlib_rs::functions::get_chat(chat_id, self.client.id())).await? {
                tdlib_rs::enums::Chat::Chat(chat)
                    if chat
                        .chat_lists
                        .iter()
                        .any(|list| matches!(list, ChatList::Archive)) =>
                {
                    ChatList::Archive
                }
                tdlib_rs::enums::Chat::Chat(_) => ChatList::Main,
            };
        td_core::call_mutating(tdlib_rs::functions::toggle_chat_is_pinned(
            list,
            chat_id,
            pin,
            self.client.id(),
        ))
        .await
    }

    async fn archive(&self, chat_id: ChatId, archive: bool) -> Result<()> {
        let list = if archive {
            ChatList::Archive
        } else {
            ChatList::Main
        };
        td_core::call_mutating(tdlib_rs::functions::add_chat_to_list(
            chat_id,
            list,
            self.client.id(),
        ))
        .await
    }

    async fn mute(&self, chat_id: ChatId, muted: bool) -> Result<()> {
        // Read-modify-write: toggling mute_for must not clobber the
        // chat's sound/preview choices.
        let tdlib_rs::enums::Chat::Chat(chat) =
            td_core::call(tdlib_rs::functions::get_chat(chat_id, self.client.id())).await?;
        let settings = muted_settings(&chat.notification_settings, muted);
        td_core::call_mutating(tdlib_rs::functions::set_chat_notification_settings(
            chat_id,
            settings,
            self.client.id(),
        ))
        .await?;
        Ok(())
    }

    async fn estimated_file_bytes(&self) -> Result<Option<i64>> {
        let tdlib_rs::enums::StorageStatisticsFast::StorageStatisticsFast(stats) = td_core::call(
            tdlib_rs::functions::get_storage_statistics_fast(self.client.id()),
        )
        .await?;
        Ok(estimated_file_bytes(&stats))
    }

    async fn optimize_storage(&self, limit: crate::persist::StorageLimit) -> Result<i64> {
        let plan = storage_plan(limit);
        let stats = td_core::call_mutating(tdlib_rs::functions::optimize_storage(
            plan.size_bytes,
            plan.ttl_seconds,
            plan.count,
            plan.immunity_delay,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            true,
            100,
            self.client.id(),
        ))
        .await?;
        let tdlib_rs::enums::StorageStatistics::StorageStatistics(stats) = stats;
        Ok(stats.size.max(0))
    }

    async fn clear_cache(&self) -> Result<usize> {
        // Request cleanup of eligible files and return the deletion count.
        let stats = td_core::call_mutating(tdlib_rs::functions::optimize_storage(
            1,
            0,
            0,
            0,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            true,
            100,
            self.client.id(),
        ))
        .await?;
        let tdlib_rs::enums::StorageStatistics::StorageStatistics(stats) = stats;
        Ok(usize::try_from(stats.count).unwrap_or_default())
    }
}

fn photo_content(
    path: PathBuf,
    width: i32,
    height: i32,
    caption: String,
) -> tdlib_rs::enums::InputMessageContent {
    tdlib_rs::enums::InputMessageContent::InputMessagePhoto(tdlib_rs::types::InputMessagePhoto {
        photo: tdlib_rs::enums::InputFile::Local(tdlib_rs::types::InputFileLocal {
            path: path.to_string_lossy().into_owned(),
        }),
        thumbnail: None,
        added_sticker_file_ids: Vec::new(),
        width,
        height,
        caption: (!caption.trim().is_empty()).then(|| outgoing_text(caption)),
        show_caption_above_media: false,
        self_destruct_type: None,
        has_spoiler: false,
    })
}

impl TdTg {
    async fn send_attachment(
        &self,
        chat_id: ChatId,
        random_id: i64,
        content: tdlib_rs::enums::InputMessageContent,
    ) -> Result<Message> {
        let sent = td_core::call_mutating(tdlib_rs::functions::send_message(
            chat_id,
            None,
            None,
            None,
            content,
            self.client.id(),
        ))
        .await?;
        let tdlib_rs::enums::Message::Message(sent) = sent;
        let ack = self.accepted(&sent, random_id).await?;
        let mut row = map_message(&sent);
        row.id = ack.id;
        Ok(row)
    }

    async fn search_hits(&self, messages: Vec<tdlib_rs::types::Message>) -> Result<Vec<SearchHit>> {
        let mut hits = Vec::with_capacity(messages.len());
        let mut titles = std::collections::HashMap::new();
        for message in messages {
            if let std::collections::hash_map::Entry::Vacant(entry) = titles.entry(message.chat_id)
            {
                let tdlib_rs::enums::Chat::Chat(chat) = td_core::call(
                    tdlib_rs::functions::get_chat(message.chat_id, self.client.id()),
                )
                .await?;
                entry.insert(chat.title);
            }
            let title = titles[&message.chat_id].clone();
            hits.push(SearchHit {
                chat_id: message.chat_id,
                message_id: Some(message.id),
                title,
                snippet: content_text(&message.content),
            });
        }
        Ok(hits)
    }
}

const fn text_content(
    text: tdlib_rs::types::FormattedText,
) -> tdlib_rs::enums::InputMessageContent {
    tdlib_rs::enums::InputMessageContent::InputMessageText(tdlib_rs::types::InputMessageText {
        text,
        link_preview_options: None,
        clear_draft: false,
    })
}

/// Convert the app's inline markup into `TDLib` text and entities.
///
/// Offsets are UTF-16 code units, matching `TDLib`'s convention.
fn outgoing_text(markup: String) -> tdlib_rs::types::FormattedText {
    let mut text = String::new();
    let mut entities = Vec::new();
    let mut offset = 0i32;
    for span in crate::text::parse(&markup) {
        let length = i32::try_from(span.text.encode_utf16().count()).unwrap_or(i32::MAX);
        let r#type = match &span.kind {
            crate::text::SpanKind::Bold => Some(tdlib_rs::enums::TextEntityType::Bold),
            crate::text::SpanKind::Italic => Some(tdlib_rs::enums::TextEntityType::Italic),
            crate::text::SpanKind::Underline => Some(tdlib_rs::enums::TextEntityType::Underline),
            crate::text::SpanKind::Strike => Some(tdlib_rs::enums::TextEntityType::Strikethrough),
            crate::text::SpanKind::Code | crate::text::SpanKind::Pre => {
                Some(tdlib_rs::enums::TextEntityType::Code)
            }
            crate::text::SpanKind::Mention => Some(tdlib_rs::enums::TextEntityType::Mention),
            crate::text::SpanKind::Link(url) => Some(tdlib_rs::enums::TextEntityType::TextUrl(
                tdlib_rs::types::TextEntityTypeTextUrl { url: url.clone() },
            )),
            crate::text::SpanKind::Plain => None,
        };
        if let Some(r#type) = r#type {
            if length > 0 {
                entities.push(tdlib_rs::types::TextEntity {
                    offset,
                    length,
                    r#type,
                });
            }
        }
        offset = offset.saturating_add(length);
        text.push_str(&span.text);
    }
    tdlib_rs::types::FormattedText { text, entities }
}

/// Pure `getMe` field mapping for the own-profile snapshot.
fn map_me_fields(
    user_id: i64,
    first_name: &str,
    last_name: &str,
    username: &str,
    phone: &str,
) -> Me {
    let name = format!("{first_name} {last_name}").trim().to_owned();
    Me {
        user_id,
        initials: initials(&name),
        name,
        username: username.to_owned(),
        phone: phone.to_owned(),
    }
}

/// Map one registered proxy for the Settings page; credentials are
/// deliberately dropped (the page never renders secrets).
fn map_proxy(added: &tdlib_rs::types::AddedProxy) -> crate::model::ProxyInfo {
    let kind = match &added.proxy.r#type {
        tdlib_rs::enums::ProxyType::Mtproto(_) => "MTProto",
        tdlib_rs::enums::ProxyType::Socks5(_) => "SOCKS5",
        tdlib_rs::enums::ProxyType::Http(_) => "HTTP",
    };
    crate::model::ProxyInfo {
        id: added.id,
        kind: kind.to_owned(),
        host: added.proxy.server.clone(),
        port: u16::try_from(added.proxy.port).unwrap_or(0),
        enabled: added.is_enabled,
        check: crate::model::ProxyCheck::Checking,
    }
}

fn keep_proxy_auth(
    endpoint: &mut tdlib_rs::types::Proxy,
    original: tdlib_rs::types::Proxy,
) -> Result<()> {
    anyhow::ensure!(
        std::mem::discriminant(&endpoint.r#type) == std::mem::discriminant(&original.r#type),
        "proxy type changed"
    );
    endpoint.r#type = original.r#type;
    Ok(())
}

/// Build the `TDLib` proxy object for a Settings-page add request.
fn proxy_spec_to_td(spec: &crate::model::ProxySpec) -> tdlib_rs::types::Proxy {
    let r#type = match spec.kind {
        crate::model::ProxySpecKind::Mtproto => {
            tdlib_rs::enums::ProxyType::Mtproto(tdlib_rs::types::ProxyTypeMtproto {
                secret: spec.secret.clone(),
            })
        }
        crate::model::ProxySpecKind::Http => {
            tdlib_rs::enums::ProxyType::Http(tdlib_rs::types::ProxyTypeHttp {
                username: spec.username.clone(),
                password: spec.password.clone(),
                http_only: false,
            })
        }
        crate::model::ProxySpecKind::Socks5 => {
            tdlib_rs::enums::ProxyType::Socks5(tdlib_rs::types::ProxyTypeSocks5 {
                username: spec.username.clone(),
                password: spec.password.clone(),
            })
        }
    };
    tdlib_rs::types::Proxy {
        server: spec.host.clone(),
        port: i32::from(spec.port),
        r#type,
    }
}

/// Append ids not already present, preserving first-seen order.
fn extend_unique(ids: &mut Vec<i64>, more: Vec<i64>) {
    let mut seen: std::collections::HashSet<i64> = ids.iter().copied().collect();
    ids.extend(more.into_iter().filter(|id| seen.insert(*id)));
}

/// Map one `TDLib` chat into the sidebar model.
#[must_use]
pub fn map_chat(chat: &TdChat) -> Chat {
    let title = chat.title.clone();
    // Server order (descending) from the main list position, falling back
    // to the archive position for archived-only chats. Pinned chats carry
    // the largest orders in TDLib, so order alone sorts them first there.
    let order = chat
        .positions
        .iter()
        .find(|position| matches!(position.list, ChatList::Main))
        .or_else(|| {
            chat.positions
                .iter()
                .find(|position| matches!(position.list, ChatList::Archive))
        })
        .map_or(0, |position| position.order);
    let archived = chat
        .chat_lists
        .iter()
        .any(|list| matches!(list, ChatList::Archive));
    // Folder membership comes from the chat's own list positions, so one
    // chat legitimately appears in several folders (All + a custom one).
    let mut folders: Vec<i64> = Vec::new();
    for position in &chat.positions {
        let folder_id = match &position.list {
            ChatList::Main => 0,
            ChatList::Archive => 1,
            ChatList::Folder(folder) => FOLDER_OFFSET + i64::from(folder.chat_folder_id),
        };
        if !folders.contains(&folder_id) {
            folders.push(folder_id);
        }
    }
    if folders.is_empty() {
        folders.push(i64::from(archived));
    }
    // Sidebar preview ticks: last message ours + outbox read cursor.
    let preview_outgoing = chat
        .last_message
        .as_ref()
        .is_some_and(|message| message.is_outgoing);
    let preview_read = chat.last_message.as_ref().is_some_and(|message| {
        message.is_outgoing && chat.last_read_outbox_message_id >= message.id
    });
    Chat {
        id: chat.id,
        initials: initials(&title),
        color: accent_color(chat.accent_color_id),
        avatar: None,
        title,
        kind: chat_kind(&chat.r#type),
        private_user_id: private_user_id(&chat.r#type),
        is_contact: false,
        is_bot: false,
        preview: chat
            .last_message
            .as_ref()
            .map_or(Preview::Empty, |message| preview_of(&message.content)),
        preview_outgoing,
        preview_read,
        // Only private chats receive a verification flag from get_user in fetch_dialog.
        verified: false,
        date: chat.last_message.as_ref().map_or(0, |m| i64::from(m.date)),
        unread: u32::try_from(chat.unread_count.max(0)).unwrap_or(u32::MAX),
        pinned: chat.positions.iter().any(|position| position.is_pinned),
        order,
        muted: chat.notification_settings.mute_for > 0,
        archived,
        unread_mark: chat.is_marked_as_unread,
        online: false,
        draft: chat
            .draft_message
            .as_ref()
            .and_then(|draft| match &draft.input_message_text {
                tdlib_rs::enums::InputMessageContent::InputMessageText(text) => {
                    Some(text.text.text.clone())
                }
                _ => None,
            })
            .unwrap_or_default(),
        server_folders: folders.clone(),
        has_photo: chat.photo.is_some(),
        folders,
    }
}

const fn private_user_id(chat_type: &ChatType) -> Option<i64> {
    match chat_type {
        ChatType::Private(peer) if peer.user_id > 0 => Some(peer.user_id),
        _ => None,
    }
}

const fn chat_kind(chat_type: &ChatType) -> ChatKind {
    match chat_type {
        ChatType::Private(_) | ChatType::Secret(_) => ChatKind::Private,
        ChatType::Supergroup(group) if group.is_channel => ChatKind::Channel,
        ChatType::BasicGroup(_) | ChatType::Supergroup(_) => ChatKind::Group,
    }
}

fn accent_color(accent_color_id: i32) -> u32 {
    let count = i32::try_from(crate::model::SENDER_COLORS.len()).unwrap_or(1);
    let index = usize::try_from(accent_color_id.rem_euclid(count)).unwrap_or_default();
    crate::model::SENDER_COLORS[index]
}

/// Short sidebar preview for one message content.
fn preview_of(content: &MessageContent) -> Preview {
    match attachment(content) {
        Some((_, MediaKind::VideoNote, _, duration)) => Preview::Media {
            kind: MediaKind::VideoNote,
            caption: crate::model::format_duration(duration),
        },
        Some((caption, kind, _, _)) => Preview::Media { kind, caption },
        None => Preview::Text(content_text(content)),
    }
}

fn labelled(label: &str, detail: &str) -> String {
    if detail.trim().is_empty() {
        label.to_owned()
    } else {
        format!("{label}: {}", detail.trim())
    }
}

fn call_label(kind: &str, duration: i32) -> String {
    if duration > 0 {
        format!(
            "{kind} · {}",
            crate::model::format_duration(i64::from(duration))
        )
    } else {
        kind.to_owned()
    }
}

/// Compact text for search, reply quotes and dialog rows. Keep this match
/// exhaustive so that a schema bump cannot introduce silent empty messages.
fn content_text(content: &MessageContent) -> String {
    use tdlib_rs::enums::{CallDiscardReason, MessageContent::*};
    match content {
        MessageText(m) => [
            Some(m.text.text.as_str()),
            m.link_preview.as_ref().map(|p| p.url.as_str()),
        ]
        .into_iter()
        .flatten()
        .find(|s| !s.trim().is_empty())
        .unwrap_or("Empty message")
        .to_owned(),
        MessagePhoto(_) | MessageDocument(_) | MessageVideo(_) | MessageAnimation(_)
        | MessageVoiceNote(_) | MessageVideoNote(_) | MessageSticker(_) | MessageAudio(_) => {
            match attachment(content) {
                Some((caption, kind, _, _)) if caption.trim().is_empty() => kind.label().into(),
                Some((caption, _, _, _)) => caption,
                None => "Attachment".into(),
            }
        }
        MessagePaidMedia(m) => labelled("Paid media", &m.caption.text),
        MessageExpiredPhoto => "Photo expired".into(),
        MessageExpiredVideo => "Video expired".into(),
        MessageExpiredVideoNote => "Video message expired".into(),
        MessageExpiredVoiceNote => "Voice message expired".into(),
        MessageLocation(m) if m.expires_in > 0 => "Live location".into(),
        MessageLocation(m) if m.live_period > 0 => "Live location ended".into(),
        MessageLocation(_) => "Location".into(),
        MessageVenue(m) => labelled("Location", &m.venue.title),
        MessageContact(m) => labelled(
            "Contact",
            &format!("{} {}", m.contact.first_name, m.contact.last_name),
        ),
        MessageCall(m) => {
            let kind = if m.is_video {
                "video call"
            } else {
                "voice call"
            };
            match m.discard_reason {
                CallDiscardReason::Missed => format!("Missed {kind}"),
                CallDiscardReason::Declined => format!("Declined {kind}"),
                CallDiscardReason::Disconnected => format!("Disconnected {kind}"),
                CallDiscardReason::UpgradeToGroupCall(_) => "Switched to group call".into(),
                CallDiscardReason::Empty | CallDiscardReason::HungUp => call_label(
                    if m.is_video {
                        "Video call"
                    } else {
                        "Voice call"
                    },
                    m.duration,
                ),
            }
        }
        MessageGroupCall(m) if m.is_active => "Group call in progress".into(),
        MessageGroupCall(m) if m.was_missed => "Missed group call".into(),
        MessageGroupCall(m) => call_label("Group call", m.duration),
        MessagePoll(m) => labelled(
            if matches!(m.poll.r#type, tdlib_rs::enums::PollType::Quiz(_)) {
                "Quiz"
            } else {
                "Poll"
            },
            &m.poll.question.text,
        ),
        MessageChecklist(m) => labelled("Checklist", &m.list.title.text),
        MessageDice(m) if m.value > 0 => format!("{} {}", m.emoji, m.value),
        MessageDice(m) if m.emoji.trim().is_empty() => "Dice".into(),
        MessageDice(m) => m.emoji.clone(),
        MessageStakeDice(m) => format!("Dice · {}", m.value),
        MessageGame(m) => labelled("Game", &m.game.title),
        MessageStory(m) if m.via_mention => "Story mention".into(),
        MessageStory(_) => "Story".into(),
        MessageAnimatedEmoji(m) if m.emoji.trim().is_empty() => "Emoji".into(),
        MessageAnimatedEmoji(m) => m.emoji.clone(),
        MessageInvoice(m) => labelled(
            if m.is_test { "Test invoice" } else { "Invoice" },
            &m.product_info.title,
        ),
        MessageVideoChatScheduled(_) => "Video chat scheduled".into(),
        MessageVideoChatStarted(_) => "Video chat started".into(),
        MessageVideoChatEnded(m) => call_label("Video chat ended", m.duration),
        MessageInviteVideoChatParticipants(_) => "Participants invited to video chat".into(),
        MessagePinMessage(_) => "Message pinned".into(),
        MessageChatChangeTitle(m) => labelled("Chat renamed", &m.title),
        MessageBasicGroupChatCreate(m) => labelled("Group created", &m.title),
        MessageSupergroupChatCreate(m) => labelled("Chat created", &m.title),
        MessageChatChangePhoto(_) => "Chat photo changed".into(),
        MessageChatDeletePhoto => "Chat photo removed".into(),
        MessageChatOwnerLeft(_) => "Owner left the chat".into(),
        MessageChatOwnerChanged(_) => "Chat owner changed".into(),
        MessageChatAddMembers(m) => format!("Members added: {}", m.member_user_ids.len()),
        MessageChatJoinByLink => "Joined via invite link".into(),
        MessageChatJoinByRequest => "Join request approved".into(),
        MessageChatDeleteMember(_) => "Member left or was removed".into(),
        MessageChatUpgradeTo(_) | MessageChatUpgradeFrom(_) => "Group upgraded".into(),
        MessageScreenshotTaken => "Screenshot taken".into(),
        MessageChatSetBackground(_) => "Chat wallpaper changed".into(),
        MessageChatSetTheme(m) if m.theme.is_none() => "Chat theme reset".into(),
        MessageChatSetTheme(_) => "Chat theme changed".into(),
        MessageChatSetMessageAutoDeleteTime(m) if m.message_auto_delete_time == 0 => {
            "Auto-delete disabled".into()
        }
        MessageChatSetMessageAutoDeleteTime(m) => {
            format!("Auto-delete after {} seconds", m.message_auto_delete_time)
        }
        MessageChatBoost(m) => format!("Chat boosted ×{}", m.boost_count),
        MessageForumTopicCreated(m) => labelled("Topic created", &m.name),
        MessageForumTopicEdited(m) => labelled("Topic edited", &m.name),
        MessageForumTopicIsClosedToggled(m) => if m.is_closed {
            "Topic closed"
        } else {
            "Topic reopened"
        }
        .into(),
        MessageForumTopicIsHiddenToggled(m) => if m.is_hidden {
            "Topic hidden"
        } else {
            "Topic visible"
        }
        .into(),
        MessageSuggestProfilePhoto(_) => "Profile photo suggested".into(),
        MessageSuggestBirthdate(_) => "Birthday suggested".into(),
        MessageCustomServiceAction(m) if !m.text.trim().is_empty() => m.text.clone(),
        MessageCustomServiceAction(_) => "Service message".into(),
        MessageGameScore(m) => format!("Game score: {}", m.score),
        MessagePaymentSuccessful(m) => labelled("Payment successful", &m.invoice_name),
        MessagePaymentSuccessfulBot(_) => "Payment received".into(),
        MessagePaymentRefunded(_) => "Payment refunded".into(),
        MessageGiftedPremium(m) => labelled("Telegram Premium gift", &m.text.text),
        MessagePremiumGiftCode(m) => labelled("Premium gift code", &m.text.text),
        MessageGiveawayCreated(_) => "Giveaway created".into(),
        MessageGiveaway(m) => format!("Giveaway · {} winners", m.winner_count),
        MessageGiveawayCompleted(m) => format!("Giveaway ended · {} winners", m.winner_count),
        MessageGiveawayWinners(m) => format!("Giveaway winners: {}", m.winner_count),
        MessageGiftedStars(m) => format!("Gift of {} Stars", m.star_count),
        MessageGiftedTon(_) => "Toncoin gift".into(),
        MessageGiveawayPrizeStars(m) => format!("Giveaway prize · {} Stars", m.star_count),
        MessageGift(m) => labelled("Gift", &m.text.text),
        MessageUpgradedGift(m) => labelled("Collectible gift", &m.gift.title),
        MessageRefundedUpgradedGift(_) => "Collectible gift refunded".into(),
        MessageUpgradedGiftPurchaseOffer(m) => labelled("Gift offer", &m.gift.title),
        MessageUpgradedGiftPurchaseOfferRejected(m) => labelled(
            if m.was_expired {
                "Gift offer expired"
            } else {
                "Gift offer declined"
            },
            &m.gift.title,
        ),
        MessagePaidMessagesRefunded(m) => format!("Refunded {} Stars", m.star_count),
        MessagePaidMessagePriceChanged(m) => {
            format!("Message price: {} Stars", m.paid_message_star_count)
        }
        MessageDirectMessagePriceChanged(m) if !m.is_enabled => "Direct messages disabled".into(),
        MessageDirectMessagePriceChanged(m) => {
            format!("Direct message price: {} Stars", m.paid_message_star_count)
        }
        MessageChecklistTasksDone(m) => format!(
            "Tasks completed: {} · reopened: {}",
            m.marked_as_done_task_ids.len(),
            m.marked_as_not_done_task_ids.len()
        ),
        MessageChecklistTasksAdded(m) => format!("Tasks added: {}", m.tasks.len()),
        MessageSuggestedPostApprovalFailed(_) => "Post approval failed".into(),
        MessageSuggestedPostApproved(_) => "Suggested post approved".into(),
        MessageSuggestedPostDeclined(m) => labelled("Suggested post declined", &m.comment),
        MessageSuggestedPostPaid(_) => "Suggested post paid".into(),
        MessageSuggestedPostRefunded(_) => "Suggested post refunded".into(),
        MessageContactRegistered => "Contact joined Telegram".into(),
        MessageUsersShared(m) => format!("Users shared: {}", m.users.len()),
        MessageChatShared(_) => "Chat shared".into(),
        MessageBotWriteAccessAllowed(_) => "Bot allowed to send messages".into(),
        MessageWebAppDataSent(_) => "Mini App data sent".into(),
        MessagePassportDataSent(_) => "Passport data sent".into(),
        MessageProximityAlertTriggered(m) => format!("Proximity alert · {} m", m.distance),
        MessageUnsupported => "Unsupported message".into(),
    }
}

/// The formatted text carried by one message content, when it has any.
const fn formatted(content: &MessageContent) -> Option<&tdlib_rs::types::FormattedText> {
    match content {
        MessageContent::MessageText(text) => Some(&text.text),
        MessageContent::MessagePhoto(photo) => Some(&photo.caption),
        MessageContent::MessageDocument(document) => Some(&document.caption),
        MessageContent::MessageVideo(video) => Some(&video.caption),
        MessageContent::MessageAnimation(animation) => Some(&animation.caption),
        MessageContent::MessageVoiceNote(note) => Some(&note.caption),
        MessageContent::MessageAudio(audio) => Some(&audio.caption),
        _ => None,
    }
}

fn menu_rights(p: &tdlib_rs::types::MessageProperties) -> crate::model::MenuRights {
    crate::model::MenuRights {
        reply: p.can_be_replied,
        edit: p.can_be_edited,
        pin: p.can_be_pinned,
        copy: p.can_be_copied,
        link: p.can_get_link,
        forward: p.can_be_forwarded,
        delete_self: p.can_be_deleted_only_for_self,
        revoke: p.can_be_deleted_for_all_users,
    }
}

fn task_change(task: i32, done: bool) -> (Vec<i32>, Vec<i32>) {
    if done {
        (vec![task], vec![])
    } else {
        (vec![], vec![task])
    }
}

fn message_detail(content: &MessageContent) -> Option<crate::model::MessageDetail> {
    use crate::model::{ChecklistItem, MessageDetail as Detail, Poll, PollOption};
    use tdlib_rs::enums::{MessageContent::*, PollType};
    let info = |s: &str| (!s.trim().is_empty()).then(|| Detail::Info { body: s.to_owned() });
    match content {
        MessageSticker(m) => Some(Detail::Sticker {
            emoji: m.sticker.emoji.clone(),
            preview: if sticker_preview(&m.sticker).is_some() {
                crate::model::StickerPreview::Available
            } else {
                crate::model::StickerPreview::Missing
            },
        }),
        MessageText(m) => {
            let link = m.link_preview.as_ref()?;
            Some(Detail::Link {
                site: if link.site_name.is_empty() {
                    link.display_url.clone()
                } else {
                    link.site_name.clone()
                },
                title: link.title.clone(),
                description: link.description.text.clone(),
                url: link.url.clone(),
                above: link.show_above_text,
            })
        }
        MessagePoll(m) => {
            let p = &m.poll;
            let show = p.is_closed || p.options.iter().any(|o| o.is_chosen);
            let (multiple, correct, explanation) = match &p.r#type {
                PollType::Regular(r) => (r.allow_multiple_answers, None, String::new()),
                PollType::Quiz(q) if show => (
                    false,
                    usize::try_from(q.correct_option_id).ok(),
                    q.explanation.text.clone(),
                ),
                PollType::Quiz(_) => (false, None, String::new()),
            };
            Some(Detail::Poll(Poll {
                options: p
                    .options
                    .iter()
                    .map(|o| PollOption {
                        text: o.text.text.clone(),
                        chosen: o.is_chosen,
                        percent: show.then_some(o.vote_percentage.clamp(0, 100)),
                        voters: show.then_some(o.voter_count.max(0)),
                    })
                    .collect(),
                voters: p.total_voter_count,
                anonymous: p.is_anonymous,
                multiple,
                closed: p.is_closed,
                pending: p.options.iter().any(|o| o.is_being_chosen),
                quiz: matches!(p.r#type, PollType::Quiz(_)),
                correct,
                explanation,
            }))
        }
        MessageChecklist(m) => Some(Detail::Checklist {
            editable: m.list.can_mark_tasks_as_done,
            tasks: m
                .list
                .tasks
                .iter()
                .map(|task| ChecklistItem {
                    id: task.id,
                    text: task.text.text.clone(),
                    done: task.completion_date > 0 || task.completed_by.is_some(),
                })
                .collect(),
        }),
        MessageContact(m) => info(&m.contact.phone_number),
        MessageVenue(m) => info(&m.venue.address),
        MessageLocation(m) => info(&format!(
            "{:.6}, {:.6}",
            m.location.latitude, m.location.longitude
        )),
        MessageInvoice(m) => info(&m.product_info.description.text),
        MessageGame(m) => info(if m.game.text.text.is_empty() {
            &m.game.description
        } else {
            &m.game.text.text
        }),
        MessagePaidMedia(m) => info(&format!("{} Stars", m.star_count)),
        MessagePinMessage(m) => Some(Detail::Pin {
            target: m.message_id,
        }),
        MessageVideoChatScheduled(_)
        | MessageVideoChatStarted(_)
        | MessageVideoChatEnded(_)
        | MessageInviteVideoChatParticipants(_)
        | MessageBasicGroupChatCreate(_)
        | MessageSupergroupChatCreate(_)
        | MessageChatChangeTitle(_)
        | MessageChatChangePhoto(_)
        | MessageChatDeletePhoto
        | MessageChatOwnerLeft(_)
        | MessageChatOwnerChanged(_)
        | MessageChatAddMembers(_)
        | MessageChatJoinByLink
        | MessageChatJoinByRequest
        | MessageChatDeleteMember(_)
        | MessageChatUpgradeTo(_)
        | MessageChatUpgradeFrom(_)
        | MessageScreenshotTaken
        | MessageChatSetBackground(_)
        | MessageChatSetTheme(_)
        | MessageChatSetMessageAutoDeleteTime(_)
        | MessageChatBoost(_)
        | MessageForumTopicCreated(_)
        | MessageForumTopicEdited(_)
        | MessageForumTopicIsClosedToggled(_)
        | MessageForumTopicIsHiddenToggled(_)
        | MessageCustomServiceAction(_)
        | MessageContactRegistered
        | MessageBotWriteAccessAllowed(_)
        | MessageProximityAlertTriggered(_)
        | MessageChecklistTasksDone(_)
        | MessageChecklistTasksAdded(_) => Some(Detail::Service),
        _ => None,
    }
}

/// Map one `TDLib` message into the feed model.
pub fn map_message(message: &TdMessage) -> Message {
    let sender_id = match &message.sender_id {
        MessageSender::User(user) => user.user_id,
        MessageSender::Chat(chat) => chat.chat_id,
    };
    let (text, media, media_dimensions, media_duration) = message_media_full(&message.content);
    let state = match &message.sending_state {
        Some(tdlib_rs::enums::MessageSendingState::Failed(_)) => SendState::Failed,
        Some(tdlib_rs::enums::MessageSendingState::Pending(_)) => SendState::Sending,
        None => SendState::Sent,
    };
    Message {
        id: message.id,
        chat_id: message.chat_id,
        sender_id,
        sender_name: if message.is_outgoing {
            "Me".into()
        } else {
            String::new()
        },
        sender_color: sender_color(sender_id),
        text,
        rich_text: formatted(&message.content)
            .and_then(|text| crate::td_markup::rich_text(&text.text, &text.entities)),
        detail: message_detail(&message.content).map(Arc::new),
        date: i64::from(message.date),
        outgoing: message.is_outgoing,
        state,
        reply: message.reply_to.as_ref().and_then(|source| {
            let mut reply = map_reply(source)?;
            if matches!(source, tdlib_rs::enums::MessageReplyTo::Message(m) if m.chat_id != 0 && m.chat_id != message.chat_id) {
                // Message ids are local to a chat. Preserve the supplied quote only.
                reply.id = 0;
                reply.sender = "Another chat".into();
            }
            Some(reply)
        }),
        media,
        media_duration,
        media_dimensions,
        media_path: preview_file(&message.content)
            .or_else(|| attachment_file(&message.content))
            .and_then(cached_path)
            .map(PathBuf::from),
        media_image: None,
        edited: message.edit_date > 0,
        reactions: message
            .interaction_info
            .as_ref()
            .and_then(|info| info.reactions.as_ref())
            .map(map_reactions)
            .unwrap_or_default(),
        views: message
            .interaction_info
            .as_ref()
            .map_or(0, |info| i64::from(info.view_count)),
        author_signature: message.author_signature.clone(),
        random_id: 0,
    }
}

/// Reply reference of one message, without fetching the original.
///
/// Snippet priority mirrors `TDLib`'s payload: an explicit quote first,
/// then the replied message's own content when `TDLib` carries it (media
/// and cross-chat replies), else the placeholder below. The placeholder
/// sender/snippet pair marks the reply as unresolved; history and live
/// paths replace it by fetching the original message.
fn map_reply(reply: &tdlib_rs::enums::MessageReplyTo) -> Option<crate::model::Reply> {
    match reply {
        tdlib_rs::enums::MessageReplyTo::Message(original) if original.message_id != 0 => {
            let quoted = original
                .quote
                .as_ref()
                .map(|quote| quote.text.text.clone())
                .filter(|text| !text.is_empty());
            let from_content = original
                .content
                .as_ref()
                .map(content_text)
                .filter(|text| !text.is_empty());
            Some(crate::model::Reply {
                id: original.message_id,
                sender: "Message".into(),
                snippet: quoted
                    .or(from_content)
                    .unwrap_or_else(|| "Original message".into()),
            })
        }
        _ => None,
    }
}

type PickerFiles = std::collections::HashMap<String, Vec<i32>>;

/// A catalogue snapshot may predate a download or cache eviction. Try all
/// current local copies before requesting any remote bytes.
async fn load_picker_still<F: std::future::Future<Output = Option<PathBuf>>>(
    ids: &[i32],
    auto_download: bool,
    mut path_for: impl FnMut(i32, bool) -> F,
) -> Option<Arc<RasterImage>> {
    for download in [false, true] {
        if download && !auto_download {
            break;
        }
        for &id in ids {
            let Some(path) = path_for(id, download).await else {
                continue;
            };
            if let Ok(pixels) = tg_core::tg::pixels::load(path, 96).await {
                return Some(Arc::new(RasterImage {
                    width: pixels.width,
                    height: pixels.height,
                    rgba: Arc::from(pixels.bytes),
                }));
            }
        }
    }
    None
}

fn picker_files(stickers: &[tdlib_rs::types::Sticker]) -> PickerFiles {
    stickers
        .iter()
        .filter(|s| !s.sticker.remote.id.is_empty())
        .filter_map(|s| {
            let (thumbnail, original) = sticker_stills(s);
            let ids: Vec<_> = thumbnail
                .into_iter()
                .chain(original)
                .map(|file| file.id)
                .collect();
            (!ids.is_empty()).then(|| (s.sticker.remote.id.clone(), ids))
        })
        .collect()
}

/// Sendable sticker references, skipping entries `TDLib` cannot resolve
/// remotely (no remote file id). Unknown dimensions fall back to 512.
fn sticker_refs(stickers: &[tdlib_rs::types::Sticker]) -> Vec<crate::model::StickerRef> {
    stickers
        .iter()
        .filter(|sticker| !sticker.sticker.remote.id.is_empty())
        .map(|sticker| crate::model::StickerRef {
            emoji: sticker.emoji.clone(),
            has_preview: sticker_preview(sticker).is_some(),
            remote_id: sticker.sticker.remote.id.clone(),
            width: u32::try_from(sticker.width)
                .ok()
                .filter(|width| *width > 0)
                .unwrap_or(512),
            height: u32::try_from(sticker.height)
                .ok()
                .filter(|height| *height > 0)
                .unwrap_or(512),
        })
        .collect()
}

/// `mute_for` value for a mute toggle: indefinite mute uses the
/// largest int32; unmuting is zero.
const fn mute_for_seconds(muted: bool) -> i32 {
    if muted {
        i32::MAX
    } else {
        0
    }
}

/// The chat's notification settings with only the mute flag changed.
fn muted_settings(
    current: &tdlib_rs::types::ChatNotificationSettings,
    muted: bool,
) -> tdlib_rs::types::ChatNotificationSettings {
    let mut settings = current.clone();
    settings.use_default_mute_for = false;
    settings.mute_for = mute_for_seconds(muted);
    settings
}

fn estimated_file_bytes(stats: &tdlib_rs::types::StorageStatisticsFast) -> Option<i64> {
    (stats.files_size >= 0).then_some(stats.files_size)
}

/// Arguments for one periodic `optimizeStorage` run: the selected size
/// target, a 14-day idle TTL, the default count limit and one hour of
/// protection for newly downloaded files.
pub(crate) struct StoragePlan {
    pub size_bytes: i64,
    pub ttl_seconds: i32,
    pub count: i32,
    pub immunity_delay: i32,
}

pub(crate) const fn storage_plan(limit: crate::persist::StorageLimit) -> StoragePlan {
    StoragePlan {
        size_bytes: limit.bytes(),
        ttl_seconds: 14 * 24 * 60 * 60,
        count: -1,
        immunity_delay: 3600,
    }
}

/// Map `TDLib` reaction counters, skipping kinds the client cannot draw.
pub(crate) fn map_reactions(reactions: &tdlib_rs::types::MessageReactions) -> Vec<Reaction> {
    reactions
        .reactions
        .iter()
        .filter_map(|row| {
            let tdlib_rs::enums::ReactionType::Emoji(emoji) = &row.r#type else {
                return None;
            };
            Some(Reaction {
                emoji: emoji.emoji.clone(),
                count: row.total_count,
                chosen: row.is_chosen,
            })
        })
        .collect()
}

/// Emoji glyphs the picker may offer for one message, in display order:
/// top, then recent, then popular; premium-gated and non-emoji kinds
/// (custom/paid) are skipped and duplicates collapse to first sighting.
pub(crate) fn available_emoji_glyphs(list: &tdlib_rs::types::AvailableReactions) -> Vec<String> {
    let mut glyphs: Vec<String> = Vec::new();
    let rows = list
        .top_reactions
        .iter()
        .chain(&list.recent_reactions)
        .chain(&list.popular_reactions);
    for row in rows {
        if row.needs_premium {
            continue;
        }
        let tdlib_rs::enums::ReactionType::Emoji(emoji) = &row.r#type else {
            continue;
        };
        if !glyphs.contains(&emoji.emoji) {
            glyphs.push(emoji.emoji.clone());
        }
    }
    glyphs
}

/// Caption text for a document, falling back to the file name so tiles
/// and previews name the attachment instead of showing a bare "File".
fn document_caption(caption: &str, file_name: &str) -> String {
    if caption.is_empty() {
        file_name.to_owned()
    } else {
        caption.to_owned()
    }
}

/// "Title — Performer" (or whichever parts exist) for an audio file.
fn track_label(audio: &tdlib_rs::types::Audio) -> String {
    let title = audio.title.trim();
    let performer = audio.performer.trim();
    match (title.is_empty(), performer.is_empty()) {
        (false, false) => format!("{title} — {performer}"),
        (false, true) => title.to_owned(),
        (true, false) => performer.to_owned(),
        (true, true) => audio.file_name.clone(),
    }
}

/// Text, media kind, dimensions and playback duration (0 when the
/// content has none or it is unknown) of one message content.
fn message_media_full(
    content: &MessageContent,
) -> (String, Option<MediaKind>, Option<(u32, u32)>, i64) {
    match attachment(content) {
        Some((caption, kind, size, duration)) => (caption, Some(kind), size, duration),
        None => (content_text(content), None, None, 0),
    }
}

type Attachment = (String, MediaKind, Option<(u32, u32)>, i64);

fn attachment(content: &MessageContent) -> Option<Attachment> {
    Some(match content {
        MessageContent::MessagePhoto(photo) => (
            photo.caption.text.clone(),
            MediaKind::Photo,
            largest_photo(&photo.photo).and_then(|size| dimensions_of(size.width, size.height)),
            0,
        ),
        MessageContent::MessageSticker(sticker) => (
            String::new(),
            MediaKind::Sticker,
            dimensions_of(sticker.sticker.width, sticker.sticker.height),
            0,
        ),
        MessageContent::MessageDocument(document) => (
            document_caption(&document.caption.text, &document.document.file_name),
            MediaKind::File,
            None,
            0,
        ),
        MessageContent::MessageVideo(video) => (
            video.caption.text.clone(),
            MediaKind::Video,
            dimensions_of(video.video.width, video.video.height),
            i64::from(video.video.duration),
        ),
        MessageContent::MessageAnimation(animation) => (
            animation.caption.text.clone(),
            MediaKind::Gif,
            dimensions_of(animation.animation.width, animation.animation.height),
            i64::from(animation.animation.duration),
        ),
        MessageContent::MessageVoiceNote(note) => (
            note.caption.text.clone(),
            MediaKind::Voice,
            None,
            i64::from(note.voice_note.duration),
        ),
        MessageContent::MessageVideoNote(note) => (
            String::new(),
            MediaKind::VideoNote,
            dimensions_of(note.video_note.length, note.video_note.length),
            i64::from(note.video_note.duration),
        ),
        MessageContent::MessageAudio(audio) => (
            if audio.caption.text.is_empty() {
                track_label(&audio.audio)
            } else {
                audio.caption.text.clone()
            },
            MediaKind::Audio,
            None,
            i64::from(audio.audio.duration),
        ),
        _ => return None,
    })
}

fn dimensions_of(width: i32, height: i32) -> Option<(u32, u32)> {
    Some((u32::try_from(width).ok()?, u32::try_from(height).ok()?))
}

/// Reuse a cached display size. Reserve the largest remote file for the
/// viewer when a separate usable preview is available.
fn preview_photo(sizes: &[tdlib_rs::types::PhotoSize]) -> Option<&TdFile> {
    let mut candidates: Vec<_> = sizes
        .iter()
        .filter(|s| s.photo.id != 0 && s.width > 0 && s.height > 0)
        .collect();
    if candidates.iter().any(|s| cached_path(&s.photo).is_some()) {
        candidates.retain(|s| cached_path(&s.photo).is_some());
    } else if let Some(max) = candidates.iter().map(|s| s.width.max(s.height)).max() {
        if candidates
            .iter()
            .any(|s| (320..max).contains(&s.width.max(s.height)))
        {
            candidates.retain(|s| s.width.max(s.height) < max);
        }
    }
    let dims: Vec<_> = candidates.iter().map(|s| s.width.max(s.height)).collect();
    preview_choice(&dims)
        .and_then(|index| candidates.get(index))
        .map(|size| &size.photo)
}

fn preview_choice(max_dims: &[i32]) -> Option<usize> {
    if let Some((index, _)) = max_dims
        .iter()
        .enumerate()
        .filter(|(_, dim)| **dim >= 720)
        .min_by_key(|(_, dim)| **dim)
    {
        return Some(index);
    }
    max_dims
        .iter()
        .enumerate()
        .max_by_key(|(_, dim)| **dim)
        .map(|(index, _)| index)
}

/// Largest photo variant, for the lightbox.
fn largest_photo(photo: &tdlib_rs::types::Photo) -> Option<&tdlib_rs::types::PhotoSize> {
    photo
        .sizes
        .iter()
        .max_by_key(|size| size.width.max(size.height))
}

fn cached_path(file: &TdFile) -> Option<&str> {
    let local = &file.local;
    (local.is_downloading_completed && !local.path.is_empty()).then_some(local.path.as_str())
}

/// Only a still image can enter the raster decoder. TDLib may already have
/// the thumbnail locally even when a new download is unavailable.
fn sticker_preview(sticker: &tdlib_rs::types::Sticker) -> Option<&TdFile> {
    let (thumbnail, original) = sticker_stills(sticker);
    original.or(thumbnail)
}

fn sticker_stills(sticker: &tdlib_rs::types::Sticker) -> (Option<&TdFile>, Option<&TdFile>) {
    use tdlib_rs::enums::{StickerFormat, ThumbnailFormat};
    let available = |file: &&TdFile| {
        file.id != 0
            && (cached_path(file).is_some()
                || file.local.can_be_downloaded
                || file.local.is_downloading_active)
    };
    let thumbnail = sticker
        .thumbnail
        .as_ref()
        .filter(|thumb| {
            thumb.file.id != sticker.sticker.id
                && matches!(thumb.format, ThumbnailFormat::Webp | ThumbnailFormat::Jpeg)
        })
        .map(|thumb| &thumb.file)
        .filter(available);
    let original = matches!(sticker.format, StickerFormat::Webp)
        .then_some(&sticker.sticker)
        .filter(available);
    (thumbnail, original)
}

/// The file to download for an inline media preview.
fn preview_file(content: &MessageContent) -> Option<&TdFile> {
    match content {
        MessageContent::MessagePhoto(photo) => preview_photo(&photo.photo.sizes),
        MessageContent::MessageSticker(sticker) => sticker_preview(&sticker.sticker),
        _ => None,
    }
}

/// Full attachments are only downloaded in response to an explicit click.
fn attachment_file(content: &MessageContent) -> Option<&TdFile> {
    match content {
        MessageContent::MessageAnimation(animation) => Some(&animation.animation.animation),
        MessageContent::MessageVideo(video) => Some(&video.video.video),
        MessageContent::MessageDocument(document) => Some(&document.document.document),
        MessageContent::MessageVoiceNote(note) => Some(&note.voice_note.voice),
        MessageContent::MessageVideoNote(note) => Some(&note.video_note.video),
        MessageContent::MessageAudio(audio) => Some(&audio.audio.audio),
        _ => None,
    }
}

/// The file to download for the full-size lightbox view.
fn full_file(content: &MessageContent) -> Option<&TdFile> {
    match content {
        MessageContent::MessagePhoto(photo) => largest_photo(&photo.photo).map(|size| &size.photo),
        _ => None,
    }
}

// Keep the delete scope and raster types reachable from this module's docs.
const _: fn() = || {
    let _ = std::mem::size_of::<DeleteScope>();
    let _ = std::mem::size_of::<RasterImage>();
    let _ = std::mem::size_of::<Reaction>();
};

#[cfg(test)]
pub(crate) use tests::wire_message;

#[cfg(test)]
mod tests {
    use tdlib_rs::enums::ChatType;
    use tdlib_rs::types::{
        ChatTypeBasicGroup, ChatTypePrivate, ChatTypeSecret, ChatTypeSupergroup,
    };

    use super::{
        chat_kind, content_text, extend_unique, folder_icon_name, map_me_fields, preview_of,
    };

    #[tokio::test]
    async fn avatar_batch_keeps_later_targets_after_a_lookup_failure() {
        use crate::model::AvatarTarget::{Chat, Sender};

        let targets = [Chat(-10), Sender(2), Chat(7)];
        let mut attempted = Vec::new();
        let result = super::request_batch(targets, |target| {
            attempted.push(target);
            async move {
                anyhow::ensure!(target != Sender(2), "lookup failed");
                Ok(())
            }
        })
        .await;
        assert!(result.is_err());
        assert_eq!(attempted, targets);
    }

    #[tokio::test]
    async fn preview_batch_continues_after_errors_and_limits_attempts_to_32() {
        let mut attempted = Vec::new();
        let result = super::request_batch(super::preview_targets((1..=35).collect()), |id| {
            attempted.push(id);
            async move {
                let code = match id {
                    12 => 406,
                    16 => 400,
                    20 => 500,
                    _ => return Ok(()),
                };
                Err(td_core::TdError {
                    code,
                    message: "download failed".into(),
                }
                .into())
            }
        })
        .await;

        assert_eq!(attempted, (1..=32).collect::<Vec<_>>());
        let error = result.expect_err("the first reportable error must reach the worker");
        assert_eq!(
            error.downcast_ref::<td_core::TdError>().map(|e| e.code),
            Some(400)
        );
    }

    #[tokio::test]
    async fn preview_batch_preserves_a_lone_406_for_the_worker_silence_filter() {
        let mut attempted = Vec::new();
        let result = super::request_batch([1, 2, 3], |id| {
            attempted.push(id);
            async move {
                if id == 2 {
                    return Err(td_core::TdError {
                        code: 406,
                        message: "silent".into(),
                    }
                    .into());
                }
                Ok(())
            }
        })
        .await;

        assert_eq!(attempted, [1, 2, 3]);
        assert!(result.as_ref().is_err_and(crate::worker::is_ignored_error));
    }

    #[test]
    fn history_page_limit_clamps_to_the_tdlib_maximum() {
        // Generated getChatHistory docs: limit "can't be greater than
        // 100". Worker paging passes totals of 500 (HISTORY_CAP) for
        // jump/load; those totals must reach tdjson only as <=100 pages.
        assert_eq!(super::history_page_limit(500), 100);
        assert_eq!(super::history_page_limit(101), 100);
        assert_eq!(super::history_page_limit(100), 100);
        assert_eq!(super::history_page_limit(30), 30);
        assert_eq!(super::history_page_limit(1), 1);
    }

    #[test]
    fn folder_icon_names_map_to_generated_bases() {
        assert_eq!(folder_icon_name("Groups"), "folders_folders_group");
        assert_eq!(folder_icon_name("Channels"), "folders_folders_channels");
        assert_eq!(folder_icon_name("Bots"), "folders_folders_bots");
        assert_eq!(folder_icon_name("Cat"), "folders_folders_cat");
        assert_eq!(folder_icon_name(""), "folders_folders_");
    }

    #[test]
    fn folder_spec_builds_td_folder_object() {
        let spec = crate::model::FolderSpec {
            title: "Work".into(),
            icon_name: "Work".into(),
            color_id: -1,
            pinned_chat_ids: vec![5],
            included_chat_ids: vec![6],
            excluded_chat_ids: vec![7],
            exclude_muted: true,
            exclude_read: false,
            exclude_archived: false,
            include_contacts: false,
            include_non_contacts: false,
            include_bots: false,
            include_groups: true,
            include_channels: false,
        };
        let folder = super::folder_spec_to_td(&spec);
        assert_eq!(folder.name.text.text, "Work");
        assert_eq!(
            folder.icon.as_ref().map(|icon| icon.name.as_str()),
            Some("Work")
        );
        assert_eq!(folder.pinned_chat_ids, vec![5]);
        assert!(folder.exclude_muted);
        assert!(folder.include_groups);
        let blank = super::folder_spec_to_td(&crate::model::FolderSpec {
            icon_name: String::new(),
            ..spec
        });
        assert!(blank.icon.is_none(), "empty icon name stays null");
    }

    #[test]
    fn proxy_mapping_drops_credentials_and_builds_specs() {
        let added = tdlib_rs::types::AddedProxy {
            id: 7,
            last_used_date: 0,
            is_enabled: true,
            proxy: tdlib_rs::types::Proxy {
                server: "127.0.0.1".into(),
                port: 1443,
                r#type: tdlib_rs::enums::ProxyType::Mtproto(tdlib_rs::types::ProxyTypeMtproto {
                    secret: "ddsecret".into(),
                }),
            },
        };
        let info = super::map_proxy(&added);
        assert_eq!(info.id, 7);
        assert_eq!(info.kind, "MTProto");
        assert_eq!(info.host, "127.0.0.1");
        assert_eq!(info.port, 1443);
        assert!(info.enabled);

        let spec = crate::model::ProxySpec {
            kind: crate::model::ProxySpecKind::Socks5,
            host: "localhost".into(),
            port: 1080,
            secret: String::new(),
            username: "u".into(),
            password: "p".into(),
        };
        let td_proxy = super::proxy_spec_to_td(&spec);
        assert_eq!(td_proxy.server, "localhost");
        assert_eq!(td_proxy.port, 1080);
        assert!(matches!(
            td_proxy.r#type,
            tdlib_rs::enums::ProxyType::Socks5(ref socks) if socks.username == "u"
        ));
        let http = crate::model::ProxySpec {
            kind: crate::model::ProxySpecKind::Http,
            ..spec
        };
        let endpoint = super::proxy_spec_to_td(&http);
        assert!(
            matches!(&endpoint.r#type,tdlib_rs::enums::ProxyType::Http(h) if !h.http_only && h.password=="p")
        );
        assert!(!format!("{http:?}").contains("password"));
        let mut replacement = super::proxy_spec_to_td(&crate::model::ProxySpec {
            password: String::new(),
            ..http
        });
        super::keep_proxy_auth(&mut replacement, endpoint).unwrap();
        assert!(
            matches!(&replacement.r#type,tdlib_rs::enums::ProxyType::Http(h) if h.password=="p")
        );
        assert!(super::keep_proxy_auth(&mut replacement, added.proxy).is_err());
    }

    #[test]
    fn me_fields_map_to_own_profile_snapshot() {
        let me = map_me_fields(42, "Ada", "Lovelace", "ada", "+1000");
        assert_eq!(me.user_id, 42);
        assert_eq!(me.name, "Ada Lovelace");
        assert_eq!(me.initials, "AL");
        assert_eq!(me.username, "ada");
        assert_eq!(me.phone, "+1000");
        let blank = map_me_fields(42, "", "", "", "");
        assert_eq!(blank.name.len(), 0);
        assert_eq!(blank.initials.len(), 0);
    }
    use crate::model::{ChatKind, MediaKind, Preview};

    #[test]
    fn extend_unique_keeps_first_seen_order_without_duplicates() {
        let mut ids = vec![1, 2, 3];
        extend_unique(&mut ids, vec![3, 4, 2, 5]);
        assert_eq!(ids, vec![1, 2, 3, 4, 5]);
    }

    #[test]
    fn unknown_reaction_kinds_are_skipped() {
        let reactions = tdlib_rs::types::MessageReactions {
            reactions: vec![
                tdlib_rs::types::MessageReaction {
                    r#type: tdlib_rs::enums::ReactionType::Emoji(
                        tdlib_rs::types::ReactionTypeEmoji {
                            emoji: "👍".into()
                        },
                    ),
                    total_count: 2,
                    is_chosen: true,
                    used_sender_id: None,
                    recent_sender_ids: Vec::new(),
                },
                tdlib_rs::types::MessageReaction {
                    r#type: tdlib_rs::enums::ReactionType::CustomEmoji(
                        tdlib_rs::types::ReactionTypeCustomEmoji { custom_emoji_id: 5 },
                    ),
                    total_count: 1,
                    is_chosen: false,
                    used_sender_id: None,
                    recent_sender_ids: Vec::new(),
                },
            ],
            are_tags: false,
            paid_reactors: Vec::new(),
            can_get_added_reactions: false,
        };

        let mapped = super::map_reactions(&reactions);

        assert_eq!(mapped.len(), 1);
        assert_eq!(
            mapped[0],
            crate::model::Reaction {
                emoji: "👍".into(),
                count: 2,
                chosen: true
            }
        );
    }

    #[test]
    fn paid_and_custom_kinds_between_emojis_are_skipped_preserving_order() {
        fn reaction(
            kind: tdlib_rs::enums::ReactionType,
            total_count: i32,
            is_chosen: bool,
        ) -> tdlib_rs::types::MessageReaction {
            tdlib_rs::types::MessageReaction {
                r#type: kind,
                total_count,
                is_chosen,
                used_sender_id: None,
                recent_sender_ids: Vec::new(),
            }
        }
        let reactions = tdlib_rs::types::MessageReactions {
            reactions: vec![
                reaction(
                    tdlib_rs::enums::ReactionType::Emoji(tdlib_rs::types::ReactionTypeEmoji {
                        emoji: "👍".into(),
                    }),
                    2,
                    true,
                ),
                reaction(tdlib_rs::enums::ReactionType::Paid, 7, false),
                reaction(
                    tdlib_rs::enums::ReactionType::CustomEmoji(
                        tdlib_rs::types::ReactionTypeCustomEmoji { custom_emoji_id: 5 },
                    ),
                    1,
                    false,
                ),
                reaction(
                    tdlib_rs::enums::ReactionType::Emoji(tdlib_rs::types::ReactionTypeEmoji {
                        emoji: "❤️".into(),
                    }),
                    3,
                    false,
                ),
            ],
            are_tags: false,
            paid_reactors: Vec::new(),
            can_get_added_reactions: false,
        };

        assert_eq!(
            super::map_reactions(&reactions),
            vec![
                crate::model::Reaction {
                    emoji: "👍".into(),
                    count: 2,
                    chosen: true
                },
                crate::model::Reaction {
                    emoji: "❤️".into(),
                    count: 3,
                    chosen: false
                },
            ]
        );
    }

    #[test]
    fn available_glyphs_skip_premium_custom_paid_and_duplicates() {
        fn row(
            kind: tdlib_rs::enums::ReactionType,
            needs_premium: bool,
        ) -> tdlib_rs::types::AvailableReaction {
            tdlib_rs::types::AvailableReaction {
                r#type: kind,
                needs_premium,
            }
        }
        fn emoji(glyph: &str) -> tdlib_rs::enums::ReactionType {
            tdlib_rs::enums::ReactionType::Emoji(tdlib_rs::types::ReactionTypeEmoji {
                emoji: glyph.into(),
            })
        }
        let list = tdlib_rs::types::AvailableReactions {
            top_reactions: vec![row(emoji("👍"), false), row(emoji("🔥"), true)],
            recent_reactions: vec![
                row(
                    tdlib_rs::enums::ReactionType::CustomEmoji(
                        tdlib_rs::types::ReactionTypeCustomEmoji { custom_emoji_id: 5 },
                    ),
                    false,
                ),
                row(emoji("👍"), false),
            ],
            popular_reactions: vec![
                row(emoji("❤️"), false),
                row(tdlib_rs::enums::ReactionType::Paid, false),
            ],
            allow_custom_emoji: false,
            are_tags: false,
            unavailability_reason: None,
        };

        assert_eq!(super::available_emoji_glyphs(&list), vec!["👍", "❤️"]);
    }

    #[test]
    fn outgoing_markup_becomes_plain_text_with_entities() {
        let formatted = super::outgoing_text("hi **bold** @ada".into());

        assert_eq!(formatted.text, "hi bold @ada");
        let bold = formatted
            .entities
            .iter()
            .find(|entity| matches!(entity.r#type, tdlib_rs::enums::TextEntityType::Bold))
            .expect("a bold entity");
        assert_eq!((bold.offset, bold.length), (3, 4));
        assert!(formatted
            .entities
            .iter()
            .any(|entity| matches!(entity.r#type, tdlib_rs::enums::TextEntityType::Mention)));
    }

    #[test]
    fn proxy_route_resolution_prefers_override_then_socks_then_secret() {
        use super::{resolve_proxy_route, ProxyRoute};
        // Environment only: SOCKS URL wins over a secret, secret over direct.
        assert_eq!(resolve_proxy_route(None, true, true), ProxyRoute::Socks);
        assert_eq!(resolve_proxy_route(None, true, false), ProxyRoute::Socks);
        assert_eq!(resolve_proxy_route(None, false, true), ProxyRoute::Native);
        assert_eq!(resolve_proxy_route(None, false, false), ProxyRoute::Direct);
        // An explicit retry route beats every environment combination.
        assert_eq!(
            resolve_proxy_route(Some(ProxyRoute::Direct), true, true),
            ProxyRoute::Direct
        );
        assert_eq!(
            resolve_proxy_route(Some(ProxyRoute::Native), true, false),
            ProxyRoute::Native
        );
        assert_eq!(
            resolve_proxy_route(Some(ProxyRoute::Socks), false, false),
            ProxyRoute::Socks
        );
        // The sequence covers all three routes and wraps around.
        assert_eq!(ProxyRoute::Direct.next(), ProxyRoute::Native);
        assert_eq!(ProxyRoute::Native.next(), ProxyRoute::Socks);
        assert_eq!(ProxyRoute::Socks.next(), ProxyRoute::Direct);
    }

    #[test]
    fn socks5_urls_yield_host_port_and_credentials() {
        // No userinfo: empty credentials.
        assert_eq!(
            super::socks5_addr("socks5://127.0.0.1:1081"),
            Some(("127.0.0.1".into(), 1081, String::new(), String::new()))
        );
        // User and password.
        assert_eq!(
            super::socks5_addr("socks5://user:pass@proxy.example:9050"),
            Some(("proxy.example".into(), 9050, "user".into(), "pass".into()))
        );
        // User only: empty password.
        assert_eq!(
            super::socks5_addr("socks5://user@proxy.example:9050"),
            Some(("proxy.example".into(), 9050, "user".into(), String::new()))
        );
        // Percent-encoded userinfo (%40 is '@', %3A is ':').
        assert_eq!(
            super::socks5_addr("socks5://u%73er:p%40ss%3Aword@proxy.example:9050"),
            Some((
                "proxy.example".into(),
                9050,
                "user".into(),
                "p@ss:word".into()
            ))
        );
        // A malformed escape stays literal instead of failing.
        assert_eq!(
            super::socks5_addr("socks5://user:p%zz@proxy.example:9050"),
            Some(("proxy.example".into(), 9050, "user".into(), "p%zz".into()))
        );
        // Bare host:port without a scheme or userinfo.
        assert_eq!(
            super::socks5_addr("127.0.0.1:1080"),
            Some(("127.0.0.1".into(), 1080, String::new(), String::new()))
        );
        // Missing or unparsable port.
        assert_eq!(super::socks5_addr("socks5://host"), None);
        assert_eq!(super::socks5_addr("socks5://host:notaport"), None);
        // Empty host, with and without credentials.
        assert_eq!(super::socks5_addr("socks5://:1080"), None);
        assert_eq!(super::socks5_addr("socks5://user:pass@:9050"), None);
    }

    #[test]
    fn pasted_photo_carries_one_formatted_caption_below_the_image() {
        let content = super::photo_content("fixture.png".into(), 2, 3, "📷 **тест**".into());
        let tdlib_rs::enums::InputMessageContent::InputMessagePhoto(photo) = content else {
            panic!("expected photo")
        };
        let caption = photo.caption.expect("photo caption");
        assert_eq!(caption.text, "📷 тест");
        assert_eq!(caption.entities.len(), 1);
        assert_eq!(
            (caption.entities[0].offset, caption.entities[0].length),
            (3, 4)
        );
        assert!(!photo.show_caption_above_media);
    }

    #[test]
    fn clipboard_uses_a_photo_without_a_filename_caption() {
        let content = super::photo_content("fixture.png".into(), 2, 3, String::new());
        let tdlib_rs::enums::InputMessageContent::InputMessagePhoto(photo) = content else {
            panic!("expected photo")
        };
        assert!(matches!(photo.photo, tdlib_rs::enums::InputFile::Local(_)));
        assert_eq!((photo.width, photo.height), (2, 3));
        assert!(photo.caption.is_none());
    }

    #[test]
    fn photos_pick_the_display_preview_and_largest_full() {
        let size = |width: i32, id: i32| tdlib_rs::types::PhotoSize {
            r#type: String::new(),
            photo: tdlib_rs::types::File {
                id,
                ..Default::default()
            },
            width,
            height: width,
            progressive_sizes: Vec::new(),
        };
        let photo = tdlib_rs::types::Photo {
            has_stickers: false,
            minithumbnail: None,
            sizes: vec![size(320, 2), size(90, 1), size(1280, 3)],
        };

        assert_eq!(
            super::largest_photo(&photo).map(|size| size.photo.id),
            Some(3)
        );

        let content =
            tdlib_rs::enums::MessageContent::MessagePhoto(tdlib_rs::types::MessagePhoto {
                photo,
                caption: tdlib_rs::types::FormattedText::default(),
                show_caption_above_media: false,
                has_spoiler: false,
                is_secret: false,
            });
        // Use the available smaller preview instead of fetching the original.
        assert_eq!(super::preview_file(&content).map(|file| file.id), Some(2));
        assert_eq!(super::full_file(&content).map(|file| file.id), Some(3));
        let mut cached = size(200, 4);
        cached.photo.local.is_downloading_completed = true;
        cached.photo.local.path = "cached.jpg".into();
        assert_eq!(
            super::preview_photo(&[cached, size(800, 5), size(1280, 6)])
                .and_then(super::cached_path),
            Some("cached.jpg")
        );
    }

    #[test]
    fn only_ordinary_private_chats_can_be_saved_messages() {
        let private = ChatType::Private(ChatTypePrivate { user_id: 42 });
        let secret = ChatType::Secret(ChatTypeSecret {
            user_id: 42,
            secret_chat_id: 12,
        });
        assert_eq!(super::private_user_id(&private), Some(42));
        assert_eq!(super::private_user_id(&secret), None);
        assert_eq!(
            super::private_user_id(&ChatType::Private(ChatTypePrivate::default())),
            None
        );
    }

    #[test]
    fn chat_types_map_to_the_sidebar_kinds() {
        assert_eq!(
            chat_kind(&ChatType::Private(ChatTypePrivate { user_id: 1 })),
            ChatKind::Private
        );
        assert_eq!(
            chat_kind(&ChatType::Secret(ChatTypeSecret {
                user_id: 1,
                secret_chat_id: 2,
            })),
            ChatKind::Private
        );
        assert_eq!(
            chat_kind(&ChatType::BasicGroup(ChatTypeBasicGroup {
                basic_group_id: 3,
            })),
            ChatKind::Group
        );
        assert_eq!(
            chat_kind(&ChatType::Supergroup(ChatTypeSupergroup {
                supergroup_id: 4,
                is_channel: true,
            })),
            ChatKind::Channel
        );
        assert_eq!(
            chat_kind(&ChatType::Supergroup(ChatTypeSupergroup {
                supergroup_id: 5,
                is_channel: false,
            })),
            ChatKind::Group
        );
    }

    #[test]
    fn text_and_media_previews_stay_distinct() {
        let text = tdlib_rs::types::MessageText {
            text: tdlib_rs::types::FormattedText {
                text: "hello".into(),
                entities: Vec::new(),
            },
            link_preview: None,
            link_preview_options: None,
        };
        assert_eq!(
            preview_of(&tdlib_rs::enums::MessageContent::MessageText(text)),
            Preview::Text("hello".into())
        );
        let photo = tdlib_rs::types::MessagePhoto {
            photo: tdlib_rs::types::Photo::default(),
            caption: tdlib_rs::types::FormattedText {
                text: "caption".into(),
                entities: Vec::new(),
            },
            show_caption_above_media: false,
            has_spoiler: false,
            is_secret: false,
        };
        let content = tdlib_rs::enums::MessageContent::MessagePhoto(photo);
        assert!(matches!(
            preview_of(&content),
            Preview::Media {
                kind: MediaKind::Photo,
                ..
            }
        ));
        assert_eq!(content_text(&content), "caption");
    }

    #[test]
    fn voice_video_note_and_audio_map_to_durations_and_media() {
        use tdlib_rs::types as t;

        let file = |id: i32| t::File {
            id,
            ..Default::default()
        };
        let caption = |text: &str| t::FormattedText {
            text: text.into(),
            entities: Vec::new(),
        };

        let voice = tdlib_rs::enums::MessageContent::MessageVoiceNote(t::MessageVoiceNote {
            voice_note: t::VoiceNote {
                duration: 42,
                waveform: String::new(),
                mime_type: "audio/ogg".into(),
                speech_recognition_result: None,
                voice: file(11),
            },
            caption: caption("listen"),
            is_listened: false,
        });
        let (text, kind, dims, duration) = super::message_media_full(&voice);
        assert_eq!(text, "listen");
        assert_eq!(kind, Some(MediaKind::Voice));
        assert_eq!(duration, 42);
        assert_eq!(dims, None);
        assert!(super::preview_file(&voice).is_none());
        assert_eq!(super::attachment_file(&voice).map(|f| f.id), Some(11));
        assert!(matches!(
            preview_of(&voice),
            Preview::Media {
                kind: MediaKind::Voice,
                ..
            }
        ));

        let note = tdlib_rs::enums::MessageContent::MessageVideoNote(t::MessageVideoNote {
            video_note: t::VideoNote {
                duration: 7,
                waveform: String::new(),
                length: 30,
                minithumbnail: None,
                thumbnail: None,
                speech_recognition_result: None,
                video: file(12),
            },
            is_viewed: false,
            is_secret: false,
        });
        let (_, kind, dims, duration) = super::message_media_full(&note);
        assert_eq!(kind, Some(MediaKind::VideoNote));
        assert_eq!((dims, duration), (Some((30, 30)), 7));
        assert!(super::preview_file(&note).is_none());
        assert_eq!(super::attachment_file(&note).map(|f| f.id), Some(12));

        let audio = tdlib_rs::enums::MessageContent::MessageAudio(t::MessageAudio {
            audio: t::Audio {
                duration: 180,
                title: "Song".into(),
                performer: "Band".into(),
                file_name: "song.mp3".into(),
                mime_type: "audio/mpeg".into(),
                album_cover_minithumbnail: None,
                album_cover_thumbnail: None,
                external_album_covers: Vec::new(),
                audio: file(13),
            },
            caption: caption(""),
        });
        let (text, kind, _, duration) = super::message_media_full(&audio);
        assert_eq!(kind, Some(MediaKind::Audio));
        assert_eq!(duration, 180);
        assert_eq!(text, "Song — Band", "uncaptioned audio carries its title");
        assert!(super::preview_file(&audio).is_none());
        assert_eq!(super::attachment_file(&audio).map(|f| f.id), Some(13));
        // The sidebar names the track when there is no caption.
        assert!(matches!(
            preview_of(&audio),
            Preview::Media {
                kind: MediaKind::Audio,
                caption,
            } if caption.contains("Song")
        ));
    }

    #[test]
    fn reply_snippet_prefers_quote_then_content_then_placeholder() {
        fn reply_to(
            quote: Option<tdlib_rs::types::TextQuote>,
            content: Option<tdlib_rs::enums::MessageContent>,
        ) -> tdlib_rs::enums::MessageReplyTo {
            tdlib_rs::enums::MessageReplyTo::Message(tdlib_rs::types::MessageReplyToMessage {
                chat_id: 10,
                message_id: 42,
                quote,
                checklist_task_id: 0,
                origin: None,
                origin_send_date: 0,
                content,
            })
        }
        let quote = tdlib_rs::types::TextQuote {
            text: tdlib_rs::types::FormattedText {
                text: "quoted words".into(),
                entities: Vec::new(),
            },
            position: 0,
            is_manual: true,
        };
        let text_content =
            tdlib_rs::enums::MessageContent::MessageText(tdlib_rs::types::MessageText {
                text: tdlib_rs::types::FormattedText {
                    text: "answered text".into(),
                    entities: Vec::new(),
                },
                link_preview: None,
                link_preview_options: None,
            });

        let mapped = super::map_reply(&reply_to(Some(quote), Some(text_content.clone())));
        assert_eq!(mapped.expect("reply").snippet, "quoted words");

        let mut raw = wire_message();
        raw.chat_id = 11;
        raw.reply_to = Some(reply_to(None, Some(text_content.clone())));
        let external = super::map_message(&raw).reply.unwrap();
        assert_eq!(external.id, 0, "never jump to a colliding local id");
        assert_eq!(external.snippet, "answered text");
        let mapped = super::map_reply(&reply_to(None, Some(text_content)));
        assert_eq!(mapped.expect("reply").snippet, "answered text");

        let mapped = super::map_reply(&reply_to(None, None));
        let mapped = mapped.expect("reply");
        assert_eq!(mapped.snippet, "Original message");
        assert_eq!(mapped.sender, "Message");
    }

    #[test]
    fn preview_choice_covers_the_display_slot_with_headroom() {
        assert_eq!(super::preview_choice(&[90, 320, 800, 1280]), Some(2));
        assert_eq!(super::preview_choice(&[90, 320]), Some(1));
        assert_eq!(super::preview_choice(&[720]), Some(0));
        assert_eq!(super::preview_choice(&[1280]), Some(0));
        assert_eq!(super::preview_choice(&[]), None);
    }

    fn sticker(id: i64, remote: &str, emoji: &str) -> tdlib_rs::types::Sticker {
        use tdlib_rs::types as t;

        t::Sticker {
            id,
            set_id: 1,
            width: 512,
            height: 512,
            emoji: emoji.into(),
            format: tdlib_rs::enums::StickerFormat::Webp,
            full_type: tdlib_rs::enums::StickerFullType::CustomEmoji(
                t::StickerFullTypeCustomEmoji {
                    custom_emoji_id: id,
                    needs_repainting: false,
                },
            ),
            thumbnail: None,
            sticker: t::File {
                remote: t::RemoteFile {
                    id: remote.into(),
                    ..Default::default()
                },
                ..Default::default()
            },
        }
    }

    #[test]
    fn picker_prefers_a_small_still_and_keeps_the_sendable_original() {
        use tdlib_rs::{enums::ThumbnailFormat, types as t};
        let mut entry = sticker(1, "original", "🎈");
        entry.sticker.id = 11;
        entry.sticker.local.can_be_downloaded = true;
        entry.thumbnail = Some(t::Thumbnail {
            format: ThumbnailFormat::Webp,
            width: 96,
            height: 96,
            file: t::File {
                id: 22,
                local: t::LocalFile {
                    can_be_downloaded: true,
                    ..Default::default()
                },
                ..Default::default()
            },
        });
        assert_eq!(super::sticker_preview(&entry).map(|file| file.id), Some(11));
        let files = super::picker_files(std::slice::from_ref(&entry));
        assert_eq!(files["original"], [22, 11]);
        entry.sticker.local.can_be_downloaded = false;
        assert_eq!(
            super::picker_files(std::slice::from_ref(&entry))["original"],
            [22]
        );
        let refs = super::sticker_refs(&[entry]);
        assert_eq!(refs[0].remote_id, "original");
        assert!(refs[0].has_preview);
    }

    #[tokio::test]
    async fn picker_checks_current_local_files_before_downloading_and_skips_stale_paths() {
        let photo = crate::paste::Photo::from_rgba(2, 2, vec![91; 16]).expect("fixture");
        let cached = photo.write().expect("cached pixels");
        let path = cached.path.clone();
        let missing = path.with_extension("missing");
        for auto in [false, true] {
            let mut requests = Vec::new();
            let image = super::load_picker_still(&[22, 11], auto, |id, download| {
                requests.push((id, download));
                std::future::ready(Some(if id == 11 {
                    path.clone()
                } else {
                    missing.clone()
                }))
            })
            .await
            .expect("cached WebP alternative");
            assert_eq!((image.width, image.height), (2, 2));
            assert_eq!(requests, [(22, false), (11, false)]);
        }
        let mut requests = Vec::new();
        let image = super::load_picker_still(&[22], true, |id, download| {
            requests.push((id, download));
            std::future::ready(Some(if download {
                path.clone()
            } else {
                missing.clone()
            }))
        })
        .await;
        assert!(image.is_some());
        assert_eq!(requests, [(22, false), (22, true)]);
    }

    #[test]
    fn sticker_previews_choose_only_static_files() {
        use tdlib_rs::enums::{MessageContent, StickerFormat as S, ThumbnailFormat as T};
        use tdlib_rs::types as t;

        for (format, thumbnail, expected) in [
            (S::Webp, Some(T::Jpeg), Some(11)),
            (S::Tgs, Some(T::Webp), Some(22)),
            (S::Webm, Some(T::Jpeg), Some(22)),
            (S::Tgs, None, None),
            (S::Webm, Some(T::Webm), None),
        ] {
            let mut sticker = sticker(1, "cat", "🐱");
            sticker.format = format;
            sticker.sticker.id = 11;
            sticker.sticker.local.can_be_downloaded = true;
            sticker.thumbnail = thumbnail.map(|format| t::Thumbnail {
                format,
                width: 64,
                height: 64,
                file: t::File {
                    id: 22,
                    local: t::LocalFile {
                        can_be_downloaded: true,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            });
            let content = MessageContent::MessageSticker(t::MessageSticker {
                sticker,
                is_premium: false,
            });
            assert_eq!(super::preview_file(&content).map(|f| f.id), expected);
            if let MessageContent::MessageSticker(s) = &content {
                let files = super::picker_files(std::slice::from_ref(&s.sticker));
                assert_eq!(
                    files.get("cat").and_then(|ids| ids.last()).copied(),
                    expected
                );
            }
            assert!(super::message_media_full(&content).0.is_empty());
            let preview = match expected {
                Some(_) => crate::model::StickerPreview::Available,
                None => crate::model::StickerPreview::Missing,
            };
            assert_eq!(
                super::message_detail(&content),
                Some(crate::model::MessageDetail::Sticker {
                    emoji: "🐱".into(),
                    preview
                })
            );
        }
    }

    #[test]
    fn sticker_previews_reject_unavailable_thumbnails_but_keep_cached_ones() {
        use tdlib_rs::enums::{MessageContent, StickerFormat, ThumbnailFormat};
        use tdlib_rs::types as t;

        for (id, cached, expected) in [
            (0, true, None),
            (11, true, None),
            (22, false, None),
            (22, true, Some(22)),
        ] {
            let mut sticker = sticker(1, "cat", "🐱");
            sticker.format = StickerFormat::Tgs;
            sticker.sticker.id = 11;
            sticker.sticker.local.path = "animation.tgs".into();
            sticker.sticker.local.is_downloading_completed = true;
            sticker.thumbnail = Some(t::Thumbnail {
                format: ThumbnailFormat::Webp,
                width: 64,
                height: 64,
                file: t::File {
                    id,
                    local: t::LocalFile {
                        path: "preview.webp".into(),
                        is_downloading_completed: cached,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            });
            let refs = super::sticker_refs(std::slice::from_ref(&sticker));
            assert_eq!(refs[0].remote_id, "cat");
            assert_eq!(refs[0].has_preview, expected.is_some());
            let content = MessageContent::MessageSticker(t::MessageSticker {
                sticker,
                is_premium: false,
            });
            assert_eq!(super::preview_file(&content).map(|f| f.id), expected);
            assert_eq!(
                super::preview_file(&content).and_then(super::cached_path),
                expected.map(|_| "preview.webp")
            );
        }
    }

    #[test]
    fn sticker_refs_skip_entries_without_a_remote_id() {
        let refs = super::sticker_refs(&[
            sticker(1, "remote-cat", "🐱"),
            sticker(2, "", "🐶"),
            sticker(3, "remote-dog", "🐶"),
        ]);
        assert_eq!(refs.len(), 2);
        assert_eq!(refs[0].emoji, "🐱");
        assert_eq!(refs[0].remote_id, "remote-cat");
        assert_eq!((refs[1].width, refs[1].height), (512, 512));
    }

    #[test]
    fn documents_without_a_caption_show_their_file_name() {
        use tdlib_rs::types as t;

        let document = tdlib_rs::enums::MessageContent::MessageDocument(t::MessageDocument {
            document: t::Document {
                file_name: "report.pdf".into(),
                mime_type: "application/pdf".into(),
                minithumbnail: None,
                thumbnail: None,
                document: t::File::default(),
            },
            caption: t::FormattedText::default(),
        });
        let (text, kind, _, _) = super::message_media_full(&document);
        assert_eq!(kind, Some(MediaKind::File));
        assert_eq!(text, "report.pdf");
        assert!(super::preview_file(&document).is_none());
        assert!(super::full_file(&document).is_none());
        assert!(super::attachment_file(&document).is_some());
        assert!(matches!(
            preview_of(&document),
            Preview::Media { caption, .. } if caption == "report.pdf"
        ));
    }

    #[test]
    fn storage_estimate_excludes_the_database_and_logs() {
        let mut stats = tdlib_rs::types::StorageStatisticsFast {
            files_size: 42,
            file_count: 3,
            database_size: 4_000_000_000,
            language_pack_database_size: 20,
            log_size: 60,
        };
        assert_eq!(super::estimated_file_bytes(&stats), Some(42));
        stats.files_size = -1;
        assert_eq!(super::estimated_file_bytes(&stats), None);
    }

    #[test]
    fn storage_plan_matches_the_limit_enum() {
        use crate::persist::StorageLimit;

        let plan = super::storage_plan(StorageLimit::MiB500);
        assert_eq!(plan.size_bytes, 500 * 1024 * 1024);
        assert_eq!(
            plan.ttl_seconds, 1_209_600,
            "TDLib expects 14 days in seconds"
        );
        assert_eq!(plan.count, -1, "use TDLib's default count limit");
        assert_eq!(plan.immunity_delay, 3600);

        assert_eq!(
            super::storage_plan(StorageLimit::Gib1).size_bytes,
            1024 * 1024 * 1024
        );
        assert_eq!(
            super::storage_plan(StorageLimit::Gib2).size_bytes,
            2 * 1024 * 1024 * 1024
        );
        assert_eq!(
            super::storage_plan(StorageLimit::Gib5).size_bytes,
            5 * 1024 * 1024 * 1024
        );
    }

    #[test]
    fn mute_for_seconds_is_indefinite_when_muted_and_zero_when_not() {
        assert_eq!(super::mute_for_seconds(true), i32::MAX);
        assert_eq!(super::mute_for_seconds(false), 0);

        // The rest of the chat's notification settings survive a mute toggle.
        let current = tdlib_rs::types::ChatNotificationSettings {
            sound_id: 7,
            show_preview: false,
            ..Default::default()
        };
        let muted = super::muted_settings(&current, true);
        assert_eq!(muted.mute_for, i32::MAX);
        assert!(!muted.use_default_mute_for);
        assert_eq!(muted.sound_id, 7);
        assert!(!muted.show_preview);
        let unmuted = super::muted_settings(&current, false);
        assert_eq!(unmuted.mute_for, 0);
        assert_eq!(unmuted.sound_id, 7);
    }

    pub(crate) fn wire_message() -> super::TdMessage {
        // TdMessage has no Default; deserialize a minimal wire payload.
        serde_json::from_str(
            r#"{"id":5,"sender_id":{"@type":"messageSenderUser","user_id":2},"chat_id":13,"sending_state":null,"scheduling_state":null,"is_outgoing":false,"is_pinned":false,"is_from_offline":false,"can_be_saved":true,"has_timestamped_media":false,"is_channel_post":true,"is_paid_star_suggested_post":false,"is_paid_ton_suggested_post":false,"contains_unread_mention":false,"date":1,"edit_date":0,"forward_info":null,"import_info":null,"interaction_info":null,"unread_reactions":[],"fact_check":null,"suggested_post_info":null,"reply_to":null,"topic_id":null,"self_destruct_type":null,"self_destruct_in":0.0,"auto_delete_in":0.0,"via_bot_user_id":0,"sender_business_bot_user_id":0,"sender_boost_count":0,"paid_message_star_count":0,"author_signature":"Alice (admin)","media_album_id":"0","effect_id":"0","restriction_info":null,"summary_language_code":"","content":{"@type":"messageText","text":{"@type":"formattedText","text":"post","entities":[]},"link_preview":null,"link_preview_options":null},"reply_markup":null}"#,
        )
        .expect("wire message parses")
    }

    #[test]
    fn channel_post_author_signature_maps_to_the_model() {
        let raw = wire_message();
        assert_eq!(super::map_message(&raw).author_signature, "Alice (admin)");
    }

    #[test]
    fn menu_rights_keep_local_delete_separate_from_revoke() {
        let props = tdlib_rs::types::MessageProperties {
            can_be_deleted_only_for_self: true,
            can_get_link: true,
            can_be_replied: true,
            ..Default::default()
        };
        let rights = super::menu_rights(&props);
        assert!(rights.delete_self && rights.link && rights.reply);
        assert!(!rights.revoke && !rights.edit && !rights.copy && !rights.forward && !rights.pin);
    }

    #[test]
    fn checklist_changes_keep_the_server_task_id_in_exactly_one_list() {
        assert_eq!(super::task_change(42, true), (vec![42], vec![]));
        assert_eq!(super::task_change(42, false), (vec![], vec![42]));
    }

    #[test]
    fn message_details_preserve_option_order_and_hide_unavailable_results() {
        use crate::model::MessageDetail;
        use tdlib_rs::{enums as e, types as t};
        let mut poll = t::Poll {
            id: 1,
            question: t::FormattedText {
                text: "When?".into(),
                entities: vec![],
            },
            options: ["Now", "Tomorrow"]
                .into_iter()
                .map(|s| t::PollOption {
                    text: t::FormattedText {
                        text: s.into(),
                        entities: vec![],
                    },
                    vote_percentage: 50,
                    voter_count: 1,
                    ..Default::default()
                })
                .collect(),
            total_voter_count: 2,
            recent_voter_ids: vec![],
            is_anonymous: true,
            r#type: e::PollType::Regular(t::PollTypeRegular {
                allow_multiple_answers: true,
            }),
            open_period: 0,
            close_date: 0,
            is_closed: false,
        };
        for closed in [false, true] {
            poll.is_closed = closed;
            let content = e::MessageContent::MessagePoll(t::MessagePoll { poll: poll.clone() });
            let Some(MessageDetail::Poll(card)) = super::message_detail(&content) else {
                panic!("missing poll")
            };
            assert_eq!(card.options[1].text, "Tomorrow");
            assert_eq!(card.options[1].percent, closed.then_some(50));
            assert_eq!(card.options[1].voters, closed.then_some(1));
            assert_eq!(card.can_submit(&[0, 1]), !closed);
            assert!(!card.can_submit(&[2]));
            assert!(!card.can_submit(&[0, 0]));
        }
    }

    #[test]
    fn message_details_preserve_link_position_and_service_identity() {
        use crate::model::MessageDetail;
        use tdlib_rs::{enums as e, types as t};
        let content = e::MessageContent::MessageText(t::MessageText {
            text: t::FormattedText {
                text: "Read this".into(),
                entities: vec![],
            },
            link_preview_options: None,
            link_preview: Some(t::LinkPreview {
                url: "https://example.org".into(),
                display_url: String::new(),
                site_name: "Site".into(),
                title: "An article".into(),
                author: String::new(),
                description: t::FormattedText::default(),
                r#type: e::LinkPreviewType::Article(t::LinkPreviewTypeArticle::default()),
                has_large_media: false,
                show_large_media: false,
                show_media_above_description: false,
                skip_confirmation: false,
                show_above_text: true,
                instant_view_version: 0,
            }),
        });
        assert!(
            matches!(super::message_detail(&content), Some(MessageDetail::Link { above: true, title, .. }) if title == "An article")
        );
        assert!(matches!(
            super::message_detail(&e::MessageContent::MessageScreenshotTaken),
            Some(MessageDetail::Service)
        ));
        let pin = e::MessageContent::MessagePinMessage(t::MessagePinMessage { message_id: 42 });
        assert_eq!(
            super::message_detail(&pin),
            Some(MessageDetail::Pin { target: 42 })
        );
    }

    #[test]
    fn content_previews_cover_non_media_and_service_messages() {
        use tdlib_rs::{enums::MessageContent as C, types as t};
        let cases = [
            (C::MessageExpiredPhoto, "Photo expired"),
            (C::MessageScreenshotTaken, "Screenshot taken"),
            (C::MessageUnsupported, "Unsupported message"),
            (
                C::MessageForumTopicIsClosedToggled(t::MessageForumTopicIsClosedToggled {
                    is_closed: false,
                }),
                "Topic reopened",
            ),
            (
                C::MessageCall(t::MessageCall {
                    is_video: true,
                    discard_reason: tdlib_rs::enums::CallDiscardReason::Missed,
                    duration: 0,
                }),
                "Missed video call",
            ),
            (
                C::MessageContact(t::MessageContact {
                    contact: t::Contact {
                        first_name: "Ada".into(),
                        last_name: "Lovelace".into(),
                        phone_number: "+123".into(),
                        vcard: "private".into(),
                        user_id: 9,
                    },
                }),
                "Contact: Ada Lovelace",
            ),
        ];
        for (content, expected) in cases {
            assert_eq!(content_text(&content), expected);
            assert_eq!(preview_of(&content).label(), expected);
            assert_eq!(super::message_media_full(&content).0, expected);
        }
    }

    #[test]
    fn content_previews_keep_the_text_when_tdlib_omits_a_link_preview() {
        let content = tdlib_rs::enums::MessageContent::MessageText(tdlib_rs::types::MessageText {
            text: tdlib_rs::types::FormattedText {
                text: "More https://example.org".into(),
                entities: vec![],
            },
            link_preview: None,
            link_preview_options: None,
        });
        assert_eq!(preview_of(&content).label(), "More https://example.org");
        assert_eq!(
            super::message_media_full(&content).0,
            "More https://example.org"
        );
    }

    #[test]
    fn content_previews_keep_paid_captions_and_hide_mini_app_fields() {
        use tdlib_rs::{enums::MessageContent as C, types as t};
        let paid = C::MessagePaidMedia(t::MessagePaidMedia {
            star_count: 8,
            media: vec![],
            caption: t::FormattedText {
                text: "Concert".into(),
                entities: vec![],
            },
            show_caption_above_media: false,
        });
        assert_eq!(preview_of(&paid).label(), "Paid media: Concert");
        let data = C::MessageWebAppDataSent(t::MessageWebAppDataSent {
            button_text: "Choose".into(),
        });
        assert_eq!(content_text(&data), "Mini App data sent");
    }

    #[test]
    fn animated_emoji_messages_show_the_emoji_not_a_placeholder() {
        let content = tdlib_rs::enums::MessageContent::MessageAnimatedEmoji(
            tdlib_rs::types::MessageAnimatedEmoji {
                animated_emoji: tdlib_rs::types::AnimatedEmoji {
                    sticker: None,
                    sticker_width: 0,
                    sticker_height: 0,
                    fitzpatrick_type: 0,
                    sound: None,
                },
                emoji: "🔥".into(),
            },
        );
        assert_eq!(content_text(&content), "🔥");
        let (text, media, _, _) = super::message_media_full(&content);
        assert_eq!(text, "🔥");
        assert_eq!(media, None);
    }
}
