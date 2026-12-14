//! Local SOCKS5-to-MTProto bridge.
//!
//! grammers-client speaks plain `MTProto` through a SOCKS5 proxy, while tools
//! like tg-ws-proxy expose an `MTProto` (obfuscated2 / `FakeTLS`) listener with a
//! `dd` secret. This module accepts SOCKS5 CONNECT on 127.0.0.1:1081, performs
//! the obfuscated2 handshake against the local proxy, and pipes ciphertext in
//! both directions. It is started automatically as a background tokio task.

mod config;
mod dc;
mod obfuscated;
mod socks5;

#[cfg(test)]
mod bridge_test;

use std::sync::Arc;

use anyhow::{Context as _, Result};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};

pub use config::{from_env, Config};

/// Default SOCKS5 listener consumed by `TG_PROXY_URL`.
pub const DEFAULT_SOCKS_LISTEN: &str = "127.0.0.1:1081";
/// Default address of the already-running `MTProto` proxy (tg-ws-proxy).
pub const DEFAULT_UPSTREAM: &str = "127.0.0.1:1443";

/// Bind the SOCKS5 listener and serve connections in the background.
///
/// # Errors
/// Fails if the local bridge cannot bind its listener.
pub async fn spawn(config: Config) -> Result<JoinHandle<()>> {
    let listener = TcpListener::bind(config.listen)
        .await
        .with_context(|| format!("bind SOCKS5 listener {}", config.listen))?;
    Ok(spawn_on(listener, config, config::tcp_nodelay_from_env()))
}

/// Serve an already-bound listener.
fn spawn_on(listener: TcpListener, config: Config, tcp_nodelay: bool) -> JoinHandle<()> {
    let config = Arc::new(config);

    tokio::spawn(async move {
        let mut connections = JoinSet::new();
        loop {
            tokio::select! {
                result = listener.accept() => match result {
                    Ok((stream, _)) => {
                        let config = Arc::clone(&config);
                        connections.spawn(async move {
                            handle(stream, config, tcp_nodelay).await
                        });
                    }
                    Err(err) => {
                        tracing::debug!(error = %err, "SOCKS5 accept failed");
                        break;
                    }
                },
                Some(result) = connections.join_next() => match result {
                    Ok(Ok(())) => {}
                    // Full chain: the context alone ("bridge pipe") cannot
                    // tell a reset from a timeout. Causes here are io errors
                    // and local socket contexts only, never payloads/secrets.
                    Ok(Err(err)) => tracing::debug!(error = format!("{err:#}"), "proxy bridge connection closed"),
                    Err(err) => tracing::debug!(error = %err, "proxy bridge task failed"),
                }
            }
        }
    })
}

/// Serve one SOCKS5 connection: handshake upstream, then pipe both directions.
async fn handle(stream: TcpStream, config: Arc<Config>, tcp_nodelay: bool) -> Result<()> {
    set_nodelay(&stream, tcp_nodelay).context("set TCP_NODELAY on bridge client")?;
    relay(stream, &config.secret, || async {
        let upstream = TcpStream::connect(config.upstream)
            .await
            .with_context(|| format!("connect MTProxy {}", config.upstream))?;
        set_nodelay(&upstream, tcp_nodelay).context("set TCP_NODELAY on bridge upstream")?;
        Ok(upstream)
    })
    .await
}

fn set_nodelay(stream: &TcpStream, enabled: bool) -> std::io::Result<()> {
    if enabled {
        stream.set_nodelay(true)?;
    }
    Ok(())
}

async fn relay<Client, Upstream, Connect>(
    mut client: Client,
    secret: &[u8; 16],
    connect: impl FnOnce() -> Connect,
) -> Result<()>
where
    Client: AsyncRead + AsyncWrite + Unpin,
    Upstream: AsyncRead + AsyncWrite + Unpin,
    Connect: std::future::Future<Output = Result<Upstream>>,
{
    let request = socks5::accept(&mut client).await?;
    let dc = dc::dc_id(request.destination.ip());
    tracing::debug!(destination = %request.destination, dc, "selected MTProxy DC");

    let mut upstream = connect().await?;
    let handshake = obfuscated::build(secret, dc);
    upstream.write_all(&handshake.init).await?;
    let (up, down) = handshake.into_streams();

    let (client_read, client_write) = tokio::io::split(client);
    let (upstream_read, upstream_write) = tokio::io::split(upstream);

    let outcome: std::io::Result<()> = tokio::select! {
        result = pipe(client_read, upstream_write, up) => result,
        result = pipe(upstream_read, client_write, down) => result,
    };
    outcome.context("bridge pipe")
}

/// Copy bytes from `reader` to `writer`, applying the stream cipher in place.
async fn pipe<R, W>(
    mut reader: R,
    mut writer: W,
    mut cipher: obfuscated::CipherStream,
) -> std::io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut buffer = vec![0u8; 16 * 1024];
    loop {
        let read = reader.read(&mut buffer).await?;
        if read == 0 {
            return Ok(());
        }
        cipher.apply(&mut buffer[..read]);
        writer.write_all(&buffer[..read]).await?;
    }
}
