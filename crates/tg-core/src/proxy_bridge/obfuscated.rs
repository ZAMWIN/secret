//! Client side of Telegram's obfuscated2 handshake with an `MTProxy` `dd` secret.
//!
//! The layout and key derivation mirror Flowseal/tg-ws-proxy v1.10
//! (`proxy/tg_ws_proxy.py`), so the bytes we send are accepted by the local
//! `MTProto` listener. No cryptography is implemented by hand here: AES-256-CTR
//! comes from `aes`/`ctr`, hashing from `sha2`, randomness from `rand`.

#[cfg(test)]
#[path = "obfuscated_tests.rs"]
mod obfuscated_tests;

use aes::Aes256;
use ctr::cipher::{KeyIvInit, StreamCipher};
use ctr::Ctr128BE;
use rand::RngCore;
use sha2::{Digest, Sha256};

/// Transport tag placed in the init: `intermediate` (0xeeeeeeee).
pub const TAG_INTERMEDIATE: [u8; 4] = [0xee; 4];

const INIT_LEN: usize = 64;
const TAG_OFFSET: usize = 56;

/// One direction of the obfuscated stream. CTR mode is symmetric, so the same
/// type both encrypts and decrypts; callers just pick the right instance.
pub struct CipherStream {
    inner: Ctr128BE<Aes256>,
}

impl CipherStream {
    /// Derive AES-256-CTR from the 48-byte `prekey || iv` slice and the secret.
    pub(crate) fn new(prekey_and_iv: &[u8], secret: &[u8; 16]) -> Self {
        let mut material = Vec::with_capacity(48);
        material.extend_from_slice(&prekey_and_iv[..32]);
        material.extend_from_slice(secret);
        let key = Sha256::digest(material);
        // INVARIANT: callers pass the 48-byte handshake init (32-byte prekey +
        // 16-byte IV), so this slice is always exactly 16 bytes.
        let iv: [u8; 16] = prekey_and_iv[32..48]
            .try_into()
            .expect("prekey and iv are 48 bytes");
        Self {
            inner: Ctr128BE::<Aes256>::new(&key, iv.as_slice().into()),
        }
    }

    /// Apply the stream to `buf` in place.
    pub fn apply(&mut self, buf: &mut [u8]) {
        self.inner.apply_keystream(buf);
    }

    /// Advance the stream past the 64-byte init (client-to-proxy only).
    pub(crate) fn skip_init(&mut self) {
        self.apply(&mut [0u8; INIT_LEN]);
    }
}

/// The 64-byte init and the two stream ciphers for the established tunnel.
pub struct Handshake {
    /// Bytes to write to the `MTProxy` before any tunneled data.
    pub init: [u8; INIT_LEN],
    up: CipherStream,
    down: CipherStream,
}

impl Handshake {
    /// Split the cipher pair so the two pipe directions can be spawned separately.
    pub fn into_streams(self) -> (CipherStream, CipherStream) {
        (self.up, self.down)
    }
}

/// Build an obfuscated2 init announcing `dc_id` and the intermediate transport.
pub fn build(secret: &[u8; 16], dc_id: i16) -> Handshake {
    let mut rng = rand::thread_rng();
    let mut init = [0u8; INIT_LEN];

    // Telegram clients avoid byte patterns that look like HTTP/TLS probes.
    loop {
        rng.fill_bytes(&mut init);
        if init[0] != 0xef && init[4..8] != [0; 4] && !looks_like_probe(&init) {
            break;
        }
    }

    // Fresh cipher used only to learn the keystream covering the init tail.
    let mut keystream = CipherStream::new(&init[8..56], secret);
    let mut encrypted = init;
    keystream.apply(&mut encrypted);

    let mut tail = [0u8; 8];
    tail[..4].copy_from_slice(&TAG_INTERMEDIATE);
    tail[4..6].copy_from_slice(&dc_id.to_le_bytes());
    rng.fill_bytes(&mut tail[6..]);
    for (offset, byte) in tail.iter().enumerate() {
        let index = TAG_OFFSET + offset;
        // `encrypted ^ init` is the raw keystream; the proxy XORs the sent
        // byte with it to recover `byte`.
        let keystream = encrypted[index] ^ init[index];
        init[index] = keystream ^ byte;
    }

    // Client -> proxy: same key/iv, but the first 64 keystream bytes were used
    // by the init and must be discarded. Proxy -> client starts at byte zero.
    let mut up = CipherStream::new(&init[8..56], secret);
    up.skip_init();
    let reversed: Vec<u8> = init[8..56].iter().rev().copied().collect();
    let down = CipherStream::new(&reversed, secret);

    Handshake { init, up, down }
}

/// True when the first four bytes could be mistaken for a probe by a censor.
fn looks_like_probe(init: &[u8; INIT_LEN]) -> bool {
    const PREFIXES: [&[u8; 4]; 7] = [
        b"HEAD",
        b"POST",
        b"GET ",
        b"OPTI",
        b"\xee\xee\xee\xee",
        b"\xdd\xdd\xdd\xdd",
        b"\x16\x03\x01\x02",
    ];
    // INVARIANT: `init` is the fixed-size handshake buffer, so the first four
    // bytes always convert to a `[u8; 4]`.
    let head: &[u8; 4] = init[..4].try_into().expect("four bytes");
    PREFIXES.iter().any(|prefix| prefix == &head)
}
