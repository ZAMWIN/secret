//! Handshake tests: verify the init layout and both stream directions.

use super::{build, CipherStream, Handshake, TAG_INTERMEDIATE};

#[test]
fn init_decrypts_to_tag_and_dc() {
    let secret = [0x42; 16];
    let handshake = build(&secret, 4);
    let mut cipher = CipherStream::new(&handshake.init[8..56], &secret);
    let mut plain = handshake.init;
    cipher.apply(&mut plain);

    assert_eq!(&plain[56..60], &TAG_INTERMEDIATE);
    assert_eq!(i16::from_le_bytes(plain[60..62].try_into().unwrap()), 4);
}

#[test]
fn up_stream_can_be_reversed_by_the_proxy() {
    let secret = [7; 16];
    let handshake = build(&secret, 2);
    let init = handshake.init;
    let (mut up, _down) = handshake.into_streams();

    let mut wire = b"client payload".to_vec();
    up.apply(&mut wire);
    assert_ne!(wire, b"client payload");

    // The proxy derives the same key from the init it received and skips the
    // keystream consumed by those 64 bytes.
    let mut proxy_side = CipherStream::new(&init[8..56], &secret);
    proxy_side.skip_init();
    proxy_side.apply(&mut wire);
    assert_eq!(wire, b"client payload");
}

#[test]
fn down_stream_starts_at_offset_zero() {
    let secret = [9; 16];
    let handshake: Handshake = build(&secret, 1);
    let init = handshake.init;
    let (_up, mut down) = handshake.into_streams();

    let mut from_proxy = b"server payload".to_vec();
    // Simulate the proxy encrypting with the reversed-key cipher.
    let reversed: Vec<u8> = init[8..56].iter().rev().copied().collect();
    let mut proxy_side = CipherStream::new(&reversed, &secret);
    proxy_side.apply(&mut from_proxy);

    down.apply(&mut from_proxy);
    assert_eq!(from_proxy, b"server payload");
}
