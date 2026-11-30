//! 导出清单所用的 SHA-256 与小写十六进制。
//!
//! # 为何放在这里，而非来自某个 crate
//!
//! JOB-0013 §4.1 把 `files[].sha256` 冻结为清单中的 SHA-256 摘要，而
//! `a-export-import` 单元拥有 `crates/app-api/src/export/**` 与 `crates/app-api/src/lib.rs`，
//! 但*不*拥有 `crates/app-api/Cargo.toml`。`app-api` 现有的依赖都不计算
//! SHA-256（`world-store` 使用 BLAKE3 且未重新导出），因此摘要
//! 在此实现：一个自足、无依赖的 SHA-256（FIPS 180-4），
//! 并在下方钉住 NIST 测试向量。
//!
//! 这是对本进程已经写出或即将写出的字节做完整性摘要——
//! 不是机密、不是签名，也不用于认证对端。下面的单元测试
//! 钉住公开发表的向量，因此实现一坏就会让 `cargo test` 失败，而不是
//! 悄悄为被篡改的文件背书。
//!
//! # 为何状态是流式的
//!
//! §4.2 允许单个产物文件最大 512 MiB、总量 2 GiB。导入会在信任任何
//! 列出文件之前对其逐一求哈希，因此求哈希不能要求把整个
//! 文件放进内存：[`sha256_file_hex`] 以 64 KiB 分块读取，并返回摘要与
//! 它消耗的字节数。

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

/// 前 64 个质数的立方根小数部分的前 32 位
/// （FIPS 180-4 §4.2.2）。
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

/// 前 8 个质数的平方根小数部分的前 32 位
/// （FIPS 180-4 §5.3.3）。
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

/// [`sha256_file_hex`] 所用读取缓冲区的大小，以字节计。
const READ_CHUNK: usize = 64 * 1024;

/// 一个流式的 SHA-256 状态。
#[derive(Clone)]
pub(crate) struct Sha256 {
    /// 吸收迄今所有块之后的链接值。
    state: [u32; 8],
    /// 未完整的块：尚未压缩的字节。
    buffer: [u8; 64],
    /// [`Sha256::buffer`] 中有多少被数据占据。
    buffered: usize,
    /// 已吸收的总字节数，用于末尾块的长度字段。
    length: u64,
}

impl Sha256 {
    /// 一个新的哈希器。
    pub(crate) fn new() -> Self {
        Self {
            state: H0,
            buffer: [0u8; 64],
            buffered: 0,
            length: 0,
        }
    }

    /// 吸收 `data` 并更新累计字节数。
    pub(crate) fn update(&mut self, data: &[u8]) {
        self.length = self.length.wrapping_add(data.len() as u64);
        self.absorb(data);
    }

    /// 施加填充并返回 32 字节摘要。
    pub(crate) fn finish(mut self) -> [u8; 32] {
        // FIPS 180-4 §5.1.1：先一个 1 位，再补零，最后是 64 位大端
        // 消息长度（以位计），使结果恰为整数个块。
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

    /// 从 `data` 中压缩完整的块，把余数留在缓冲区。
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

/// 对单个 64 字节块做一轮 SHA-256 压缩（FIPS 180-4 §6.2.2）。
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

/// `bytes` 的 SHA-256，以 64 个小写十六进制数字表示。
///
/// 公开，是因为清单的 `files[].sha256` 与 `content_hash` 只能由
/// 能重新推导同一摘要的人校验：往返夹具与任何外部
/// 审计者都必须能在不信任本 crate 导入路径的情况下重算 `files[]`。
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    to_hex(&hasher.finish())
}

/// 单个文件的 SHA-256，以 [`READ_CHUNK`] 分块读取，并给出确切的哈希字节数。
///
/// # Errors
///
/// 打开或读取 `path` 时的 IO 错误。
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

/// 字节切片的小写十六进制。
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

    /// NIST FIPS 180-4 / RFC 6234 向量。其中每一条都是已发表的摘要，因此
    /// 此处的回归是真实的字节级缺陷，而不是我们自己输出的快照。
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

    /// 一百万个 `a` 字节跨越许多块边界与 512 位长度字段。
    #[test]
    fn sha256_handles_multi_block_input() {
        let payload = vec![b'a'; 1_000_000];
        assert_eq!(
            sha256_hex(&payload),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    /// 流式文件摘要必须等于同一批字节上的一次性摘要，包括
    /// 长度不是 64 KiB 读取块整数倍的情形。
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

    /// 流式切分必须无关紧要：同样的字节以不同块大小送入，哈希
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
