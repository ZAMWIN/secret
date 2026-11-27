//! Minimal SOCKS5 no-auth CONNECT handshake, sufficient for `tokio-socks`
//! (used by grammers-client). UDP/BIND are intentionally unsupported.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use anyhow::{bail, ensure, Context as _, Result};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};

/// Destination requested by the SOCKS client (a Telegram DC address).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectRequest {
    /// IP the client wants to reach. The bridge uses it only to pick a DC id.
    pub destination: SocketAddr,
}

/// Perform greeting, method selection and a single CONNECT request.
pub async fn accept<S: AsyncRead + AsyncWrite + Unpin>(stream: &mut S) -> Result<ConnectRequest> {
    let mut greeting = [0u8; 2];
    stream
        .read_exact(&mut greeting)
        .await
        .context("read SOCKS greeting")?;
    ensure!(
        greeting[0] == 5,
        "unsupported SOCKS version {}",
        greeting[0]
    );

    let mut methods = vec![0u8; greeting[1] as usize];
    stream
        .read_exact(&mut methods)
        .await
        .context("read SOCKS methods")?;
    if !methods.contains(&0) {
        stream.write_all(&[5, 0xff]).await.context("reject auth")?;
        bail!("client offers no supported SOCKS auth method");
    }
    stream
        .write_all(&[5, 0])
        .await
        .context("send SOCKS greeting reply")?;

    let mut header = [0u8; 4];
    stream
        .read_exact(&mut header)
        .await
        .context("read SOCKS request")?;
    ensure!(header[0] == 5, "bad SOCKS request version");
    ensure!(header[1] == 1, "only SOCKS CONNECT is supported");

    let ip = match header[3] {
        1 => {
            let mut octets = [0u8; 4];
            stream.read_exact(&mut octets).await.context("read IPv4")?;
            IpAddr::V4(Ipv4Addr::from(octets))
        }
        3 => {
            let mut len = [0u8; 1];
            stream
                .read_exact(&mut len)
                .await
                .context("read domain length")?;
            let mut name = vec![0u8; len[0] as usize];
            stream.read_exact(&mut name).await.context("read domain")?;
            let name = std::str::from_utf8(&name).context("SOCKS domain is not UTF-8")?;
            name.parse().context("SOCKS domain is not an IP literal")?
        }
        4 => {
            let mut octets = [0u8; 16];
            stream.read_exact(&mut octets).await.context("read IPv6")?;
            IpAddr::V6(octets.into())
        }
        other => bail!("unsupported SOCKS address type {other}"),
    };

    let mut port = [0u8; 2];
    stream
        .read_exact(&mut port)
        .await
        .context("read SOCKS port")?;
    // Reply with an unspecified IPv4 bind address; tokio-socks only checks
    // the status byte before handing the stream to the MTProto transport.
    stream
        .write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0])
        .await
        .context("send SOCKS CONNECT reply")?;

    Ok(ConnectRequest {
        destination: SocketAddr::new(ip, u16::from_be_bytes(port)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn accepts_ipv4_connect() {
        let (mut client, mut server) = tokio::io::duplex(128);
        let expected = SocketAddr::from(([149, 154, 167, 41], 443));

        let server_task = tokio::spawn(async move { accept(&mut server).await.unwrap() });
        client.write_all(&[5, 1, 0]).await.unwrap();
        let mut request = vec![5, 1, 0, 1];
        request.extend_from_slice(&[149, 154, 167, 41]);
        request.extend_from_slice(&443u16.to_be_bytes());
        client.write_all(&request).await.unwrap();

        let mut reply = [0u8; 10];
        client.read_exact(&mut reply).await.unwrap();
        assert_eq!(&reply[..2], &[5, 0]);
        assert_eq!(server_task.await.unwrap().destination, expected);
    }

    #[tokio::test]
    async fn rejects_password_only_client() {
        let (mut client, mut server) = tokio::io::duplex(64);
        let server_task = tokio::spawn(async move { accept(&mut server).await.is_err() });
        client.write_all(&[5, 1, 2]).await.unwrap();
        let mut reply = [0u8; 2];
        client.read_exact(&mut reply).await.unwrap();
        assert_eq!(reply, [5, 0xff]);
        assert!(server_task.await.unwrap());
    }
}
