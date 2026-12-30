//! Recognize Telegram proxy invitations before any external URL dispatch.

use tg_app::model::{ProxySpec, ProxySpecKind};

/// None means ordinary link. A malformed invitation must never reach the browser.
pub(crate) fn parse(url: &str) -> Option<Result<ProxySpec, ()>> {
    let (base, query) = url.trim().split_once('?').unwrap_or((url.trim(), ""));
    let lower = base.trim_end_matches('/').to_ascii_lowercase();
    let command = if let Some(command) = lower.strip_prefix("tg://") {
        command
    } else {
        let web = lower
            .strip_prefix("https://")
            .or_else(|| lower.strip_prefix("http://"))
            .unwrap_or(&lower);
        let (host, command) = web.split_once('/')?;
        let host = host
            .strip_suffix(":443")
            .or_else(|| host.strip_suffix(":80"))
            .unwrap_or(host);
        if !matches!(
            host.trim_end_matches('.'),
            "t.me" | "telegram.me" | "www.t.me" | "www.telegram.me" | "telegram.dog"
        ) {
            return None;
        }
        command
    };
    let kind = match command {
        "socks" => ProxySpecKind::Socks5,
        "proxy" => ProxySpecKind::Mtproto,
        _ => return None,
    };
    Some(fields(kind, query))
}

fn fields(kind: ProxySpecKind, query: &str) -> Result<ProxySpec, ()> {
    if query.len() > 4096 || query.contains('#') {
        return Err(());
    }
    let mut server = None;
    let mut port = None;
    let mut username = None;
    let mut password = None;
    let mut secret = None;
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').ok_or(())?;
        let slot = match key {
            "server" => &mut server,
            "port" => &mut port,
            "user" if kind == ProxySpecKind::Socks5 => &mut username,
            "pass" if kind == ProxySpecKind::Socks5 => &mut password,
            "secret" if kind == ProxySpecKind::Mtproto => &mut secret,
            _ => return Err(()),
        };
        if slot.replace(decode(value)?).is_some() {
            return Err(());
        }
    }
    let port = port.ok_or(())?;
    let host = server.ok_or(())?;
    let secret = secret.unwrap_or_default();
    if !port.bytes().all(|c| c.is_ascii_digit())
        || host.is_empty()
        || host.contains(char::is_whitespace)
        || (kind == ProxySpecKind::Mtproto && secret.is_empty())
    {
        return Err(());
    }
    Ok(ProxySpec {
        kind,
        host,
        port: port.parse().ok().filter(|&p| p > 0).ok_or(())?,
        username: username.unwrap_or_default(),
        password: password.unwrap_or_default(),
        secret,
    })
}

fn decode(raw: &str) -> Result<String, ()> {
    let mut bytes = raw.bytes();
    let mut value = Vec::with_capacity(raw.len());
    while let Some(c) = bytes.next() {
        value.push(match c {
            b'%' => {
                let mut digit = || {
                    char::from(bytes.next()?)
                        .to_digit(16)
                        .and_then(|v| u8::try_from(v).ok())
                };
                digit().ok_or(())? * 16 + digit().ok_or(())?
            }
            b'+' => b' ',
            _ => c,
        });
    }
    let value = String::from_utf8(value).map_err(|_| ())?;
    if value.contains(char::is_control) {
        return Err(());
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::{Message, ProxyInput};
    use crate::shell::{update, App};
    use std::sync::Arc;
    use tg_app::{delta::LoginStep, UserAction};

    #[test]
    fn no_dispatch_on_preview_cancel_or_invalid_url_and_double_submit_is_inert() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::default();
        let _ = app.actions.replace(Arc::new(tx));
        app.state.login = LoginStep::LoggedIn;
        let click = || {
            Message::OpenUrl(ProxyInput(
                "https://t.me/socks?server=example.org&port=1080&user=demo&pass=fixture".into(),
            ))
        };
        assert!(!format!("{:?}", click()).contains("fixture"));
        assert_eq!(update(&mut app, click()).units(), 0);
        assert!(rx.try_recv().is_err());
        let _ = update(&mut app, Message::ProxyCancel);
        let _ = update(&mut app, Message::ProxyAddSubmit);
        assert!(rx.try_recv().is_err());
        for bad in [
            "https://t.me/socks?server=example.org&port=0",
            "tg://proxy?server=example.org&port=123&secret=fixture",
        ] {
            assert_eq!(
                update(&mut app, Message::OpenUrl(ProxyInput(bad.into()))).units(),
                0
            );
            assert!(!app.notice.contains("fixture"));
            let _ = update(&mut app, Message::ProxyAddSubmit);
            assert!(rx.try_recv().is_err());
        }
        let _ = update(&mut app, click());
        let _ = update(&mut app, Message::ProxyAddSubmit);
        let _ = update(&mut app, Message::ProxyAddSubmit);
        assert!(
            matches!(rx.try_recv(), Ok(UserAction::AddProxy {spec}) if spec.kind == ProxySpecKind::Socks5 && spec.port == 1080 && spec.password == "fixture")
        );
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn accepts_telegram_links_and_decodes_each_value_once() {
        let spec =
            parse("https://t.me/socks?server=example.org&port=1080&user=a%26b&pass=x%2By%2521")
                .unwrap()
                .unwrap();
        assert_eq!(spec.kind, ProxySpecKind::Socks5);
        assert_eq!(spec.username, "a&b");
        assert_eq!(spec.password, "x+y%21");
        for prefix in ["tg://proxy", "https://TELEGRAM.ME/proxy/", "t.me/proxy"] {
            let link = format!(
                "{prefix}?port=443&server=%5B%3A%3A1%5D&secret={}",
                "ab".repeat(16)
            );
            let spec = parse(&link).unwrap().unwrap();
            assert_eq!(spec.kind, ProxySpecKind::Mtproto);
            assert_eq!(spec.host, "[::1]");
            assert!(!format!("{spec:?}").contains("abab"));
        }
    }

    #[test]
    fn invalid_invites_stay_local_and_unrelated_web_links_are_untouched() {
        for query in [
            "",
            "port=0",
            "port=65536",
            "port=80&port=81",
            "port=80&user=%XX",
            "port=80&pass=%00",
            "port=80&secret=x",
            "port=80&server=other",
        ] {
            assert!(matches!(
                parse(&format!("https://t.me/socks?server=example.org&{query}")),
                Some(Err(()))
            ));
        }
        for url in [
            "https://t.me/proxy",
            "tg://proxy?server=example.org&port=443",
            "tg://socks?port=123",
        ] {
            assert!(matches!(parse(url), Some(Err(()))));
        }
        for url in [
            "https://example.org/proxy",
            "https://t.me.example.org/socks",
            "https://t.me/proxynews",
            "tg://resolve?domain=proxy",
        ] {
            assert!(parse(url).is_none());
        }
    }
}
