//! Environment-driven configuration for the local proxy bridge.

use std::{ffi::OsStr, net::SocketAddr};

use anyhow::{Context as _, Result};

use super::{DEFAULT_SOCKS_LISTEN, DEFAULT_UPSTREAM};

/// Runtime configuration of the bridge. The secret is never logged.
pub struct Config {
    /// Where grammers connects with SOCKS5.
    pub listen: SocketAddr,
    /// Where the obfuscated2 handshake is sent.
    pub upstream: SocketAddr,
    /// 16-byte `MTProxy` secret (the `dd` link prefix is stripped).
    pub secret: [u8; 16],
}

/// Parse a Telegram proxy secret, accepting both `dd<hex>` and bare hex.
pub fn parse_secret(raw: &str) -> Result<[u8; 16]> {
    let hex = raw.trim();
    let hex = hex
        .strip_prefix("dd")
        .or_else(|| hex.strip_prefix("ee"))
        .unwrap_or(hex);
    anyhow::ensure!(hex.len() == 32, "MTProxy secret must be 32 hex characters");
    let mut secret = [0u8; 16];
    let (pairs, _) = hex.as_bytes().as_chunks::<2>();
    for (index, chunk) in pairs.iter().enumerate() {
        let hi = (chunk[0] as char)
            .to_digit(16)
            .context("secret is not hex")?;
        let lo = (chunk[1] as char)
            .to_digit(16)
            .context("secret is not hex")?;
        secret[index] = u8::try_from((hi << 4) | lo)?;
    }
    Ok(secret)
}

/// Build the bridge configuration from the environment.
///
/// Returns `None` when `TG_MT_PROXY_SECRET` is unset, which disables the
/// bridge for users connecting directly to Telegram.
///
/// # Errors
/// Fails for malformed proxy configuration.
pub fn from_env() -> Result<Option<Config>> {
    let Ok(raw) = std::env::var("TG_MT_PROXY_SECRET") else {
        return Ok(None);
    };
    if raw.trim().is_empty() {
        return Ok(None);
    }
    let listen = std::env::var("TG_PROXY_BRIDGE_LISTEN")
        .unwrap_or_else(|_| DEFAULT_SOCKS_LISTEN.into())
        .parse()
        .context("TG_PROXY_BRIDGE_LISTEN is not a socket address")?;
    let upstream = std::env::var("TG_MT_PROXY_ADDR")
        .unwrap_or_else(|_| DEFAULT_UPSTREAM.into())
        .parse()
        .context("TG_MT_PROXY_ADDR is not a socket address")?;
    Ok(Some(Config {
        listen,
        upstream,
        secret: parse_secret(&raw)?,
    }))
}

pub(super) fn tcp_nodelay_from_env() -> bool {
    parse_tcp_nodelay(std::env::var_os("TG_BRIDGE_NODELAY").as_deref())
}

pub(super) fn parse_tcp_nodelay(value: Option<&OsStr>) -> bool {
    value == Some(OsStr::new("1"))
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::{parse_secret, parse_tcp_nodelay};

    #[test]
    fn secret_prefix_is_stripped() {
        assert_eq!(
            parse_secret("dd000102030405060708090a0b0c0d0e0f").unwrap(),
            [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]
        );
    }

    #[test]
    fn malformed_secret_is_rejected() {
        assert!(parse_secret("dd1234").is_err());
        assert!(parse_secret("zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz").is_err());
    }

    #[test]
    fn tcp_nodelay_requires_the_exact_one_flag() {
        assert!(parse_tcp_nodelay(Some(OsStr::new("1"))));
        assert!(!parse_tcp_nodelay(None));
        assert!(!parse_tcp_nodelay(Some(OsStr::new("0"))));
        assert!(!parse_tcp_nodelay(Some(OsStr::new("true"))));
    }
}
