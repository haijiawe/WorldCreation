//! A dependency-free BLAKE3, used by [`trace_hash`](crate::trace_hash).
//!
//! `jobs/JOB-0011-agent-runtime/contract.md` §4 freezes the trace digest as "blake3 over a
//! canonical encoding" while §3 freezes this crate's dependency list to `world-domain`,
//! `model-client`, `serde`, `serde_json` and `thiserror` — the `blake3` crate itself cannot
//! be added. This module therefore implements the unkeyed BLAKE3 hash function of a byte
//! string from the published specification, with no dependencies and no `unsafe`.
//!
//! Scope, stated so a later slice does not over-trust it:
//!
//! * only the plain hash mode is implemented (`CHUNK_START`, `CHUNK_END`, `PARENT`, `ROOT`);
//!   keyed hashing and derive-key mode are not, because nothing in this slice needs them;
//! * the digest is used as *tamper evidence* for the audit log — it is not a MAC, not a
//!   signature and not a password hash, and it protects nothing against an attacker who can
//!   rewrite both the events and the digest;
//! * known-answer tests below pin the implementation against the official BLAKE3 vectors,
//!   including multi-chunk inputs, so a refactor that "looks right" fails loudly.
//!
//! If the dependency freeze is ever widened, replacing this module with the `blake3` crate
//! is a one-line call-site change: [`hash`] has the same semantics as `blake3::hash`.

/// Length of the digest in bytes.
const OUT_LEN: usize = 32;

/// Length of one compression block in bytes.
const BLOCK_LEN: usize = 64;

/// Length of one chunk in bytes; a chunk is the unit of the BLAKE3 tree.
const CHUNK_LEN: usize = 1024;

/// First block of a message is flagged so a zero-length block cannot alias a continuation.
const CHUNK_START: u32 = 1 << 0;

/// Last block of a chunk.
const CHUNK_END: u32 = 1 << 1;

/// A parent node of two chaining values.
const PARENT: u32 = 1 << 2;

/// The root node, whose output is the digest itself rather than a chaining value.
const ROOT: u32 = 1 << 3;

/// The BLAKE3 initialization vector (the same constants as SHA-256).
const IV: [u32; 8] = [
    0x6A09_E667,
    0xBB67_AE85,
    0x3C6E_F372,
    0xA54F_F53A,
    0x510E_527F,
    0x9B05_688C,
    0x1F83_D9AB,
    0x5BE0_CD19,
];

/// Message word permutation applied between rounds.
const MSG_PERMUTATION: [usize; 16] = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8];

/// Number of rounds in the BLAKE3 compression function.
const ROUNDS: usize = 7;

/// The 32-byte unkeyed BLAKE3 digest of `input`.
///
/// The tree is built with the reference structure: one chunk for inputs up to 1024 bytes,
/// otherwise a left subtree of the largest power-of-two number of whole chunks that still
/// leaves something on the right, recursively.
pub(crate) fn hash(input: &[u8]) -> [u8; OUT_LEN] {
    hash_subtree(input, 0).root_hash()
}

/// A node whose output is either a chaining value (inner node) or the digest (root).
struct Output {
    input_chaining_value: [u32; 8],
    block_words: [u32; 16],
    counter: u64,
    block_len: u32,
    flags: u32,
}

impl Output {
    /// The chaining value an inner node hands to its parent.
    fn chaining_value(&self) -> [u32; 8] {
        let words = compress(
            &self.input_chaining_value,
            &self.block_words,
            self.counter,
            self.block_len,
            self.flags,
        );
        let mut out = [0u32; 8];
        out.copy_from_slice(&words[..8]);
        out
    }

    /// The 32-byte digest of the root node.
    fn root_hash(&self) -> [u8; OUT_LEN] {
        let words = compress(
            &self.input_chaining_value,
            &self.block_words,
            self.counter,
            self.block_len,
            self.flags | ROOT,
        );
        let mut out = [0u8; OUT_LEN];
        for (bytes, word) in out.chunks_exact_mut(4).zip(words.iter()) {
            bytes.copy_from_slice(&word.to_le_bytes());
        }
        out
    }
}

/// Hash one subtree of the input, whose first chunk has index `chunk_counter`.
fn hash_subtree(input: &[u8], chunk_counter: u64) -> Output {
    if input.len() <= CHUNK_LEN {
        return chunk_output(input, chunk_counter);
    }
    let left_len = left_subtree_len(input.len());
    let left = hash_subtree(&input[..left_len], chunk_counter).chaining_value();
    let right_chunk_offset = (left_len / CHUNK_LEN) as u64;
    let right =
        hash_subtree(&input[left_len..], chunk_counter + right_chunk_offset).chaining_value();
    let mut block_words = [0u32; 16];
    block_words[..8].copy_from_slice(&left);
    block_words[8..].copy_from_slice(&right);
    Output {
        input_chaining_value: IV,
        block_words,
        counter: 0,
        block_len: BLOCK_LEN as u32,
        flags: PARENT,
    }
}

/// Byte length of the left subtree of an input of `content_len` bytes.
///
/// The largest power-of-two number of whole chunks strictly below `content_len`, in bytes:
/// this keeps the tree balanced and is what makes the digest independent of how the caller
/// slices its input.
fn left_subtree_len(content_len: usize) -> usize {
    debug_assert!(content_len > CHUNK_LEN);
    let full_chunks = (content_len - 1) / CHUNK_LEN;
    let mut power = 1usize;
    while power * 2 <= full_chunks {
        power *= 2;
    }
    power * CHUNK_LEN
}

/// The output node of a single chunk (1..=1024 bytes, or zero bytes at the root).
fn chunk_output(chunk: &[u8], chunk_counter: u64) -> Output {
    debug_assert!(chunk.len() <= CHUNK_LEN);
    let mut chaining_value = IV;
    let block_count = chunk.len().div_ceil(BLOCK_LEN).max(1);
    for index in 0..block_count {
        let start = (index * BLOCK_LEN).min(chunk.len());
        let end = (start + BLOCK_LEN).min(chunk.len());
        let bytes = &chunk[start..end];
        let mut flags = 0;
        if index == 0 {
            flags |= CHUNK_START;
        }
        let is_last = index + 1 == block_count;
        if is_last {
            flags |= CHUNK_END;
        }
        let words = block_words(bytes);
        let block_len = bytes.len() as u32;
        if is_last {
            return Output {
                input_chaining_value: chaining_value,
                block_words: words,
                counter: chunk_counter,
                block_len,
                flags,
            };
        }
        let compressed = compress(&chaining_value, &words, chunk_counter, block_len, flags);
        chaining_value.copy_from_slice(&compressed[..8]);
    }
    unreachable!("a chunk always produces at least one block")
}

/// Load up to 64 bytes into 16 little-endian words, zero padding the remainder.
fn block_words(bytes: &[u8]) -> [u32; 16] {
    debug_assert!(bytes.len() <= BLOCK_LEN);
    let mut words = [0u32; 16];
    for (index, word) in words.iter_mut().enumerate() {
        let start = index * 4;
        if start >= bytes.len() {
            break;
        }
        let end = (start + 4).min(bytes.len());
        let mut buf = [0u8; 4];
        buf[..end - start].copy_from_slice(&bytes[start..end]);
        *word = u32::from_le_bytes(buf);
    }
    words
}

/// The BLAKE3 compression function.
fn compress(
    chaining_value: &[u32; 8],
    block: &[u32; 16],
    counter: u64,
    block_len: u32,
    flags: u32,
) -> [u32; 16] {
    let mut state = [
        chaining_value[0],
        chaining_value[1],
        chaining_value[2],
        chaining_value[3],
        chaining_value[4],
        chaining_value[5],
        chaining_value[6],
        chaining_value[7],
        IV[0],
        IV[1],
        IV[2],
        IV[3],
        counter as u32,
        (counter >> 32) as u32,
        block_len,
        flags,
    ];
    let mut message = *block;
    for round in 0..ROUNDS {
        mix(&mut state, 0, 4, 8, 12, message[0], message[1]);
        mix(&mut state, 1, 5, 9, 13, message[2], message[3]);
        mix(&mut state, 2, 6, 10, 14, message[4], message[5]);
        mix(&mut state, 3, 7, 11, 15, message[6], message[7]);
        mix(&mut state, 0, 5, 10, 15, message[8], message[9]);
        mix(&mut state, 1, 6, 11, 12, message[10], message[11]);
        mix(&mut state, 2, 7, 8, 13, message[12], message[13]);
        mix(&mut state, 3, 4, 9, 14, message[14], message[15]);
        if round + 1 < ROUNDS {
            permute(&mut message);
        }
    }
    let mut output = [0u32; 16];
    for (index, cv_word) in chaining_value.iter().enumerate() {
        output[index] = state[index] ^ state[index + 8];
        output[index + 8] = state[index + 8] ^ cv_word;
    }
    output
}

/// The BLAKE3 quarter-round `G`, in place.
fn mix(state: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize, mx: u32, my: u32) {
    state[a] = state[a].wrapping_add(state[b]).wrapping_add(mx);
    state[d] = (state[d] ^ state[a]).rotate_right(16);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] = (state[b] ^ state[c]).rotate_right(12);
    state[a] = state[a].wrapping_add(state[b]).wrapping_add(my);
    state[d] = (state[d] ^ state[a]).rotate_right(8);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] = (state[b] ^ state[c]).rotate_right(7);
}

/// Apply [`MSG_PERMUTATION`] to the message words.
fn permute(message: &mut [u32; 16]) {
    let mut permuted = [0u32; 16];
    for (slot, source) in permuted.iter_mut().zip(MSG_PERMUTATION) {
        *slot = message[source];
    }
    *message = permuted;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lowercase hexadecimal, so a failing known-answer test prints a diffable digest.
    fn hex(bytes: &[u8]) -> String {
        let mut text = String::with_capacity(bytes.len() * 2);
        for byte in bytes {
            text.push(char::from(b"0123456789abcdef"[usize::from(byte >> 4)]));
            text.push(char::from(b"0123456789abcdef"[usize::from(byte & 0x0f)]));
        }
        text
    }

    #[test]
    fn known_answers_match_the_official_blake3_vectors() {
        // (input, blake3 digest), cross-checked against the reference `blake3` crate.
        let pattern: Vec<u8> = (0..4096u32).map(|index| (index % 251) as u8).collect();
        let vectors: [(&[u8], &str); 7] = [
            (
                b"",
                "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262",
            ),
            (
                b"abc",
                "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85",
            ),
            (
                b"worldcreation",
                "1982d1e1fb308fbbc7569598eea02f2aa98451f4387adcfc8ddba0a7d10c35da",
            ),
            (
                &[b'a'; 1024],
                "5a1c9e5d85d9898297037e8e24f69bb0e604a84c91c3b3ef4784a374812900d9",
            ),
            (
                &[b'a'; 1025],
                "c59d2e12583df14d951e757a42f1734d355c8c5b1db6b6a33ab2bfabeed40c7d",
            ),
            (
                &[0x00u8; 2048],
                "be2a8de3dcf46c94ce85cdc8e07ac308f4d8a95490d956c38d780fd610db0813",
            ),
            (
                &pattern,
                "015094013f57a5277b59d8475c0501042c0b642e531b0a1c8f58d2163229e969",
            ),
        ];
        for (input, expected) in vectors {
            assert_eq!(
                hex(&hash(input)),
                expected,
                "blake3 mismatch for {} bytes",
                input.len()
            );
        }
    }

    #[test]
    fn digest_is_stable_and_length_sensitive() {
        assert_eq!(
            hash(b"trace"),
            hash(b"trace"),
            "hashing must be deterministic"
        );
        assert_ne!(
            hash(b"trace"),
            hash(b"trace "),
            "a trailing byte must change the digest"
        );
        assert_ne!(
            hash(b"trace"),
            hash(b"trace\0"),
            "a NUL must change the digest"
        );
    }

    #[test]
    fn multi_chunk_tree_covers_every_length_around_chunk_boundaries() {
        // The tree shape changes at every multiple of the 1024-byte chunk: every length that
        // straddles a boundary must produce a distinct digest, and every length must be
        // reproducible across two independent calls.
        let data: Vec<u8> = (0..4096u32).map(|index| (index % 251) as u8).collect();
        let mut seen = std::collections::BTreeSet::new();
        for len in [
            0usize, 1, 63, 64, 65, 1023, 1024, 1025, 2047, 2048, 2049, 3072, 4095, 4096,
        ] {
            let digest = hash(&data[..len]);
            assert_eq!(digest, hash(&data[..len]), "unstable at {len} bytes");
            assert!(seen.insert(digest), "digest collided at {len} bytes");
        }
    }
}
