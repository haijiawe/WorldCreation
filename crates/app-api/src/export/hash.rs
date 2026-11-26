//! SHA-256 and lowercase hex for the export manifest.
//!
//! # Why this lives here instead of coming from a crate
//!
//! JOB-0013 §4.1 freezes `files[].sha256` as a SHA-256 digest in the manifest, and the
//! `a-export-import` unit owns `crates/app-api/src/export/**` and `crates/app-api/src/lib.rs`
//! but *not* `crates/app-api/Cargo.toml`. No existing dependency of `app-api` computes
//! SHA-256 (`world-store` uses BLAKE3 and does not re-export it), so the digest is
//! implemented here: a self-contained, dependency-free SHA-256 (FIPS 180-4) with the NIST
//! test vectors pinned below.
//!
//! This is an integrity digest over bytes this process already wrote or is about to write —
//! not a secret, not a signature, and not used to authenticate a peer. The unit tests below
//! pin the published vectors, so a broken implementation fails `cargo test` rather than
//! silently blessing a tampered file.
//!
//! # Why the state is streaming
//!
//! §4.2 allows a single artifact file up to 512 MiB and 2 GiB in total. Import hashes every
//! listed file before it trusts any of them, so hashing must not require holding a whole
//! file in memory: [`sha256_file_hex`] reads in 64 KiB chunks and returns the digest with the
//! byte count it consumed.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

/// First 32 bits of the fractional parts of the cube roots of the first 64 primes
/// (FIPS 180-4 §4.2.2).
const K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

/// First 32 bits of the fractional parts of the square roots of the first 8 primes
/// (FIPS 180-4 §5.3.3).
const H0: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

/// Size of the read buffer [`sha256_file_hex`] uses, in bytes.
const READ_CHUNK: usize = 64 * 1024;

/// A streaming SHA-256 state.
#[derive(Clone)]
pub(crate) struct Sha256 {
    /// Chaining value after the blocks absorbed so far.
    state: [u32; 8],
    /// Partial block: bytes not yet compressed.
    buffer: [u8; 64],
    /// How much of [`Sha256::buffer`] holds data.
    buffered: usize,
    /// Total bytes absorbed, used for the length field of the final block.
    length: u64,
}

impl Sha256 {
    /// A fresh hasher.
    pub(crate) fn new() -> Self {
        Self {
            state: H0,
            buffer: [0u8; 64],
            buffered: 0,
            length: 0,
        }
    }

    /// Absorbs `data` and updates the running byte count.
    pub(crate) fn update(&mut self, data: &[u8]) {
        self.length = self.length.wrapping_add(data.len() as u64);
        self.absorb(data);
    }

    /// Applies padding and returns the 32-byte digest.
    pub(crate) fn finish(mut self) -> [u8; 32] {
        // FIPS 180-4 §5.1.1: a single 1 bit, then zeros, then the 64-bit big-endian
        // message length in bits, so that the result is a whole number of blocks.
        let bits = self.length.wrapping_mul(8);
        self.absorb(&[0x80]);
        let zeros = [0u8; 128];
        let need = if self.buffered <= 56 {
            56 - self.buffered
        } else {
            120 - self.buffered
        };
        self.absorb(&zeros[..need]);
        self.absorb(&bits.to_be_bytes());

        let mut digest = [0u8; 32];
        for (index, word) in self.state.iter().enumerate() {
            digest[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        digest
    }

    /// Compresses whole blocks out of `data`, keeping the remainder buffered.
    fn absorb(&mut self, mut data: &[u8]) {
        if self.buffered > 0 {
            let needed = 64 - self.buffered;
            let taken = needed.min(data.len());
            self.buffer[self.buffered..self.buffered + taken].copy_from_slice(&data[..taken]);
            self.buffered += taken;
            data = &data[taken..];
            if self.buffered == 64 {
                let block = self.buffer;
                compress(&mut self.state, &block);
                self.buffered = 0;
            }
        }

        let mut blocks = data.chunks_exact(64);
        for chunk in &mut blocks {
            let mut block = [0u8; 64];
            block.copy_from_slice(chunk);
            compress(&mut self.state, &block);
        }

        let remainder = blocks.remainder();
        if !remainder.is_empty() {
            self.buffer[..remainder.len()].copy_from_slice(remainder);
            self.buffered = remainder.len();
        }
    }
}

/// One SHA-256 compression round over a single 64-byte block (FIPS 180-4 §6.2.2).
fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut schedule = [0u32; 64];
    for (index, word) in block.chunks_exact(4).enumerate() {
        schedule[index] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
    }
    for index in 16..64 {
        let s0 = schedule[index - 15].rotate_right(7)
            ^ schedule[index - 15].rotate_right(18)
            ^ (schedule[index - 15] >> 3);
        let s1 = schedule[index - 2].rotate_right(17)
            ^ schedule[index - 2].rotate_right(19)
            ^ (schedule[index - 2] >> 10);
        schedule[index] = schedule[index - 16]
            .wrapping_add(s0)
            .wrapping_add(schedule[index - 7])
            .wrapping_add(s1);
    }

    let mut a = state[0];
    let mut b = state[1];
    let mut c = state[2];
    let mut d = state[3];
    let mut e = state[4];
    let mut f = state[5];
    let mut g = state[6];
    let mut h = state[7];

    for index in 0..64 {
        let big_s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let choice = (e & f) ^ (!e & g);
        let temp1 = h
            .wrapping_add(big_s1)
            .wrapping_add(choice)
            .wrapping_add(K[index])
            .wrapping_add(schedule[index]);
        let big_s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let majority = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = big_s0.wrapping_add(majority);

        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }

    state[0] = state[0].wrapping_add(a);
    state[1] = state[1].wrapping_add(b);
    state[2] = state[2].wrapping_add(c);
    state[3] = state[3].wrapping_add(d);
    state[4] = state[4].wrapping_add(e);
    state[5] = state[5].wrapping_add(f);
    state[6] = state[6].wrapping_add(g);
    state[7] = state[7].wrapping_add(h);
}

/// SHA-256 of `bytes`, as 64 lowercase hex digits.
///
/// Public because the manifest's `files[].sha256` and `content_hash` are only checkable by
/// someone who can re-derive the same digest: the round-trip harness and any external
/// auditor must be able to recompute `files[]` without trusting this crate's import path.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    to_hex(&hasher.finish())
}

/// SHA-256 of one file, read in [`READ_CHUNK`] chunks, with the exact byte count hashed.
///
/// # Errors
///
/// The IO error from opening or reading `path`.
pub(crate) fn sha256_file_hex(path: &Path) -> io::Result<(String, u64)> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; READ_CHUNK];
    let mut total: u64 = 0;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        total = total.wrapping_add(read as u64);
    }
    Ok((to_hex(&hasher.finish()), total))
}

/// Lowercase hex for a byte slice.
pub(crate) fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// NIST FIPS 180-4 / RFC 6234 vectors. Every one of these is a published digest, so a
    /// regression here is a real byte-level defect, not a snapshot of our own output.
    #[test]
    fn sha256_matches_the_published_vectors() {
        let cases: [(&[u8], &str); 5] = [
            (
                b"",
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            ),
            (
                b"abc",
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
                "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
            ),
            (
                b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu",
                "cf5b16a778af8380036ce59e7b0492370b249b11e8f07a51afac45037afee9d1",
            ),
            (
                b"The quick brown fox jumps over the lazy dog",
                "d7a8fbb307d7809469ca9abcb0082e4f8d5651e46d3cdb762d02d0bf37c9e592",
            ),
        ];

        for (input, expected) in cases {
            assert_eq!(
                sha256_hex(input),
                expected,
                "digest of {} bytes",
                input.len()
            );
        }
    }

    /// A million `a` bytes crosses many block boundaries and the 512-bit length field.
    #[test]
    fn sha256_handles_multi_block_input() {
        let payload = vec![b'a'; 1_000_000];
        assert_eq!(
            sha256_hex(&payload),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    /// The streaming file digest must equal the one-shot digest on the same bytes, including
    /// a size that is not a multiple of the 64 KiB read chunk.
    #[test]
    fn file_digest_equals_the_in_memory_digest() {
        let mut payload = Vec::new();
        for index in 0..(READ_CHUNK + 7) {
            payload.push((index % 251) as u8);
        }

        let path = std::env::temp_dir().join(format!(
            "app-api-export-hash-{}-{}.bin",
            std::process::id(),
            payload.len()
        ));
        std::fs::write(&path, &payload).expect("write probe file");
        let (digest, bytes) = sha256_file_hex(&path).expect("hash probe file");
        let _ = std::fs::remove_file(&path);

        assert_eq!(digest, sha256_hex(&payload));
        assert_eq!(bytes, payload.len() as u64);
    }

    /// The streaming split must not matter: the same bytes fed in different chunk sizes hash
    /// identically.
    #[test]
    fn streaming_in_arbitrary_chunks_matches_one_shot() {
        let payload: Vec<u8> = (0..300u32).map(|value| (value % 256) as u8).collect();
        let expected = sha256_hex(&payload);

        for chunk in [1usize, 7, 55, 63, 64, 65, 127, 128] {
            let mut hasher = Sha256::new();
            for piece in payload.chunks(chunk) {
                hasher.update(piece);
            }
            assert_eq!(to_hex(&hasher.finish()), expected, "chunk size {chunk}");
        }
    }
}
