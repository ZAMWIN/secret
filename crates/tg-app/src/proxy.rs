//! Windows proxy selection and recovery policy for the TDLib adapter.

use crate::model::{ProxyCheck, ProxyInfo, ProxySpec, ProxySpecKind};
use serde::{Deserialize, Serialize};

/// Only the registered id is persisted. Each TDLib database has its own ids.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProxyMode {
    #[default]
    Environment,
    Direct,
    System,
    Custom(i32),
}

/// Transport choices stored separately for production and test DCs.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProxySettings {
    pub mode: ProxyMode,
    pub ipv6: bool,
    pub auto_switch: bool,
}

pub(crate) fn fallback(settings: ProxySettings, rows: &[ProxyInfo]) -> Option<i32> {
    let ProxyMode::Custom(id) = settings.mode else {
        return None;
    };
    if !settings.auto_switch
        || !rows
            .iter()
            .any(|p| p.id == id && p.enabled && p.check == ProxyCheck::Unavailable)
    {
        return None;
    }
    rows.iter()
        .filter_map(|p| match p.check {
            ProxyCheck::Available(delay) if !p.enabled => Some((delay, p.id)),
            _ => None,
        })
        .min()
        .map(|(_, id)| id)
}

pub(crate) async fn restore(
    client: &impl crate::TgClient,
    settings: ProxySettings,
) -> anyhow::Result<()> {
    client.prefer_ipv6(settings.ipv6).await?;
    match settings.mode {
        ProxyMode::Environment | ProxyMode::Direct => Ok(()), // TdSession owns these routes.
        ProxyMode::System => client.use_system_proxy().await.map_err(|_| {
            anyhow::anyhow!("Windows proxy unavailable. Configure a manual proxy and retry.")
        }),
        ProxyMode::Custom(id) => client.set_proxy_enabled(id, true).await.map_err(|_| {
            anyhow::anyhow!("Saved proxy unavailable. Choose a login route and retry.")
        }),
    }
}

#[cfg(any(windows, test))]
fn windows_proxy(value: &str) -> anyhow::Result<ProxySpec> {
    let entries = value.split(';').map(str::trim);
    let (kind, addr) = ["https", "http", "socks", ""]
        .into_iter()
        .find_map(|scheme| {
            entries.clone().find_map(|item| {
                let (key, addr) = item.split_once('=').unwrap_or(("", item));
                if !scheme.eq_ignore_ascii_case(key.trim()) {
                    return None;
                }
                let addr = addr.trim();
                let socks = scheme == "socks" || addr.starts_with("socks5://");
                Some(if socks {
                    (
                        ProxySpecKind::Socks5,
                        addr.strip_prefix("socks5://").unwrap_or(addr),
                    )
                } else {
                    (
                        ProxySpecKind::Http,
                        addr.strip_prefix("http://").unwrap_or(addr),
                    )
                })
            })
        })
        .ok_or_else(|| anyhow::anyhow!("no supported system proxy"))?;
    let (host, port) = addr
        .rsplit_once(':')
        .ok_or_else(|| anyhow::anyhow!("missing system proxy port"))?;
    let port = port.parse::<u16>()?;
    let host = if let Some(ip) = host.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        ip.parse::<std::net::Ipv6Addr>()?.to_string()
    } else {
        anyhow::ensure!(
            !host.is_empty()
                && host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')),
            "invalid system proxy"
        );
        host.to_owned()
    };
    anyhow::ensure!(port != 0, "invalid system proxy port");
    Ok(ProxySpec {
        kind,
        host,
        port,
        username: String::new(),
        password: String::new(),
        secret: String::new(),
    })
}

#[cfg(windows)]
pub(crate) fn system_proxy() -> anyhow::Result<ProxySpec> {
    use windows::Win32::{
        Foundation::{GlobalFree, HGLOBAL},
        Networking::WinHttp::{
            WinHttpGetIEProxyConfigForCurrentUser, WINHTTP_CURRENT_USER_IE_PROXY_CONFIG,
        },
    };
    let mut config = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG::default();
    // SAFETY: the output record is writable. On success WinHTTP owns the
    // allocation contract for three optional NUL-terminated UTF-16 strings.
    unsafe { WinHttpGetIEProxyConfigForCurrentUser(&mut config) }?;
    let value = if config.lpszProxy.is_null() {
        None
    } else {
        // SAFETY: copy the live NUL-terminated string before releasing it.
        unsafe { config.lpszProxy.to_string() }.ok()
    };
    for ptr in [
        config.lpszProxy,
        config.lpszProxyBypass,
        config.lpszAutoConfigUrl,
    ] {
        if !ptr.is_null() {
            // SAFETY: each returned allocation is released exactly once with GlobalFree.
            let _ = unsafe { GlobalFree(Some(HGLOBAL(ptr.0.cast()))) };
        }
    }
    windows_proxy(value.as_deref().unwrap_or_default())
}

#[cfg(not(windows))]
pub(crate) fn system_proxy() -> anyhow::Result<ProxySpec> {
    anyhow::bail!("Windows system proxy unavailable")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn restart_reselects_the_saved_id_or_fails_without_disabling_the_current_proxy() {
        use crate::TgClient;
        let client = crate::mock::MockTg::new();
        client
            .add_proxy(windows_proxy("localhost:1080").unwrap())
            .await
            .unwrap();
        client
            .add_proxy(windows_proxy("localhost:8080").unwrap())
            .await
            .unwrap();
        let mut settings = ProxySettings {
            mode: ProxyMode::Custom(1),
            ..Default::default()
        };
        restore(&client, settings).await.unwrap();
        assert!(client.proxies().await.unwrap()[0].enabled);
        settings.mode = ProxyMode::Custom(99);
        assert!(restore(&client, settings).await.is_err());
        assert!(client.proxies().await.unwrap()[0].enabled);
    }

    #[test]
    fn windows_proxy_uses_a_tunnel_and_rejects_unusable_routes() {
        let spec = windows_proxy("http=cache.example:80;https=[::1]:3128").unwrap();
        assert_eq!(
            (spec.kind, spec.host.as_str(), spec.port),
            (ProxySpecKind::Http, "::1", 3128)
        );
        let socks = windows_proxy("socks=localhost:1080").unwrap();
        assert_eq!(socks.kind, ProxySpecKind::Socks5);
        for invalid in [
            "",
            "DIRECT",
            "bad:0",
            "user@host:1080",
            "ftp=host:21",
            "https://unsupported:80",
        ] {
            assert!(windows_proxy(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn recovery_requires_an_unreachable_custom_route_and_a_checked_alternative() {
        use ProxyCheck::{Available, Checking, Unavailable};
        let mut rows: Vec<_> = [
            Unavailable,
            Checking,
            Available(std::time::Duration::from_millis(50)),
            Available(std::time::Duration::from_millis(5)),
        ]
        .into_iter()
        .zip(1..)
        .map(|(check, id)| ProxyInfo {
            id,
            kind: "HTTP".into(),
            host: "proxy.example".into(),
            port: 80,
            enabled: id == 1,
            check,
        })
        .collect();
        let mut prefs = ProxySettings {
            mode: ProxyMode::Custom(1),
            auto_switch: true,
            ..Default::default()
        };
        assert_eq!(fallback(prefs, &rows), Some(4));
        prefs.auto_switch = false;
        assert_eq!(fallback(prefs, &rows), None);
        prefs.auto_switch = true;
        prefs.mode = ProxyMode::System;
        assert_eq!(fallback(prefs, &rows), None);
        prefs.mode = ProxyMode::Custom(1);
        rows[0].check = Available(std::time::Duration::from_secs(1));
        assert_eq!(fallback(prefs, &rows), None);
        rows[0].check = Unavailable;
        assert_eq!(fallback(prefs, &rows[..2]), None);
    }
}
