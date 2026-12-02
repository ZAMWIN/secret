//! End-to-end test of the bridge handshakes using in-process byte streams.

use std::ffi::OsStr;

use tokio::{
    io::{duplex, AsyncReadExt as _, AsyncWriteExt as _, DuplexStream},
    net::{TcpListener, TcpStream},
};

use super::config::{parse_secret, parse_tcp_nodelay};
use super::obfuscated::{CipherStream, TAG_INTERMEDIATE};
use super::{relay, set_nodelay};

const REQUEST: &[u8] = b"ping-from-grammers";
const REPLY: &[u8] = b"pong-from-telegram";

#[tokio::test]
async fn nodelay_flag_configures_both_bridge_sockets() {
    let (client, client_peer) = tcp_pair().await;
    let (upstream, upstream_peer) = tcp_pair().await;
    let enabled = parse_tcp_nodelay(Some(OsStr::new("1")));

    set_nodelay(&client, enabled).expect("enable client TCP_NODELAY");
    set_nodelay(&upstream, enabled).expect("enable upstream TCP_NODELAY");

    assert!(client.nodelay().expect("read client TCP_NODELAY"));
    assert!(upstream.nodelay().expect("read upstream TCP_NODELAY"));

    drop((client, client_peer, upstream, upstream_peer));
}

async fn tcp_pair() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind local TCP pair");
    let address = listener.local_addr().expect("read local address");
    let client = TcpStream::connect(address)
        .await
        .expect("connect local TCP pair");
    let (server, _) = listener.accept().await.expect("accept local TCP pair");
    (client, server)
}

#[tokio::test]
async fn bytes_flow_both_ways_through_socks5_and_obfuscated2() {
    let secret = parse_secret("dd000102030405060708090a0b0c0d0e0f").unwrap();

    let (mut client, bridge_client) = duplex(1024);
    let (bridge_upstream, proxy) = duplex(1024);
    let proxy_task = tokio::spawn(fake_proxy(proxy, secret));
    let bridge = tokio::spawn(async move {
        relay(bridge_client, &secret, || async { Ok(bridge_upstream) }).await
    });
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
    drop(client);
    bridge.await.unwrap().unwrap();
}

/// Validates the handshake, decodes the client's bytes and echoes a reply.
async fn fake_proxy(mut stream: DuplexStream, secret: [u8; 16]) {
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
