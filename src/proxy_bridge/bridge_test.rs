//! End-to-end test of the bridge against a fake MTProxy. No Telegram network.

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};

use super::config::parse_secret;
use super::obfuscated::{CipherStream, TAG_INTERMEDIATE};
use super::{spawn_on, Config};

const REQUEST: &[u8] = b"ping-from-grammers";
const REPLY: &[u8] = b"pong-from-telegram";

#[tokio::test]
async fn bytes_flow_both_ways_through_socks5_and_obfuscated2() {
    let secret = parse_secret("dd000102030405060708090a0b0c0d0e0f").unwrap();

    let proxy_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy_addr = proxy_listener.local_addr().unwrap();
    let proxy_task = tokio::spawn(fake_proxy(proxy_listener, secret));

    let socks_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let socks_addr = socks_listener.local_addr().unwrap();
    let bridge = spawn_on(
        socks_listener,
        Config {
            listen: socks_addr,
            upstream: proxy_addr,
            secret,
        },
    );

    let mut client = TcpStream::connect(socks_addr).await.unwrap();
    client.write_all(&[5, 1, 0]).await.unwrap();
    let mut greeting = [0u8; 2];
    client.read_exact(&mut greeting).await.unwrap();
    assert_eq!(greeting, [5, 0]);

    // Ask for a known DC2 address; the bridge must announce DC2 upstream.
    let mut request = vec![5, 1, 0, 1];
    request.extend_from_slice(&[149, 154, 167, 41]);
    request.extend_from_slice(&443u16.to_be_bytes());
    client.write_all(&request).await.unwrap();
    let mut reply = [0u8; 10];
    client.read_exact(&mut reply).await.unwrap();
    assert_eq!(reply[1], 0);

    client.write_all(REQUEST).await.unwrap();
    let mut received = vec![0u8; REPLY.len()];
    client.read_exact(&mut received).await.unwrap();
    assert_eq!(received, REPLY);

    proxy_task.await.unwrap();
    bridge.abort();
}

/// Validates the handshake, decodes the client's bytes and echoes a reply.
async fn fake_proxy(listener: TcpListener, secret: [u8; 16]) {
    let (mut stream, _) = listener.accept().await.unwrap();
    let mut init = [0u8; 64];
    stream.read_exact(&mut init).await.unwrap();

    let mut plain_init = init;
    CipherStream::new(&init[8..56], &secret).apply(&mut plain_init);
    assert_eq!(&plain_init[56..60], &TAG_INTERMEDIATE);
    assert_eq!(
        i16::from_le_bytes(plain_init[60..62].try_into().unwrap()),
        2
    );

    let mut up = CipherStream::new(&init[8..56], &secret);
    up.skip_init();
    let reversed: Vec<u8> = init[8..56].iter().rev().copied().collect();
    let mut down = CipherStream::new(&reversed, &secret);

    let mut wire = vec![0u8; REQUEST.len()];
    stream.read_exact(&mut wire).await.unwrap();
    up.apply(&mut wire);
    assert_eq!(wire, REQUEST);

    let mut response = REPLY.to_vec();
    down.apply(&mut response);
    stream.write_all(&response).await.unwrap();
}
