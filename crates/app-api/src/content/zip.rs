//! 只支持 STORED（不压缩）的 zip 读写（JOB-0105）。
//!
//! # 为什么手写而不是引一个 zip crate
//!
//! 内容包只有十几份 JSON，压缩省下的字节远小于"多一个解压实现"带来的风险：deflate 意味着
//! 解压后的字节数由压缩流自己说，任何一处长度算错都是"解到一半才炸"或者"解出一个比声明
//! 更大的文件"。这里只认 STORED——每个条目在归档里就是原样字节，长度、CRC、内容三者可以
//! 互相校验——于是"归档声称的大小"和"实际写出的大小"永远是同一个数。遇到 deflate 条目一律
//! 明确拒绝，而不是悄悄跳过一个看起来能用的包。
//!
//! # 为什么写入是确定的
//!
//! 同一份内容必须写出同一串字节，否则"导出再导入"的往返测试会退化成"两次导出不一致"，
//! 而且任何一次导出都无法用来对比。所以时间戳、外部属性、版本号全部是常量，条目按 name
//! 升序写出，中央目录顺序与本地头顺序一致。
//!
//! # 这个模块不做的判断
//!
//! 它只负责"这串字节是不是一个结构完整的 STORED 归档"，**不**判断条目名能不能落到盘上：
//! 路径逃逸、大小写冲突、大小预算这些规则属于 crate::export::paths，由调用方
//! （crate::content::store）逐条过一遍。这里重复一份只会变成第二份会漂移的定义。唯一在
//! 结构层就拒绝的是"两条同名条目"——一旦允许，解出来的目录取决于读取顺序，而 zip 并没有
//! 规定顺序。

use std::collections::BTreeSet;

/// zip 本地文件头的签名（PK 后跟 03 04）。
const LOCAL_HEADER_SIGNATURE: u32 = 0x0403_4b50;
/// zip 中央目录条的签名（PK 后跟 01 02）。
const CENTRAL_HEADER_SIGNATURE: u32 = 0x0201_4b50;
/// zip 中央目录结束记录的签名（PK 后跟 05 06）。
const END_OF_CENTRAL_DIR_SIGNATURE: u32 = 0x0605_4b50;

/// 本地文件头固定部分长度。
const LOCAL_HEADER_LEN: usize = 30;
/// 中央目录条固定部分长度。
const CENTRAL_HEADER_LEN: usize = 46;
/// 中央目录结束记录固定部分长度。
const END_OF_CENTRAL_DIR_LEN: usize = 22;
/// 中央目录结束记录后面最多还能跟多少字节注释。
const MAX_COMMENT_LEN: usize = 0xffff;

/// 存储方式：原样字节，不压缩。
const METHOD_STORED: u16 = 0;

/// 通用标志位里的"文件名是 UTF-8"那一位。写出时总是置上：内容包的路径是作者写的，
/// 没有理由把名字限制成 ASCII。
const FLAG_UTF8_NAME: u16 = 0x0800;

/// 通用标志位里的"条目已加密"那一位：加密条目一律拒绝。
const FLAG_ENCRYPTED: u16 = 0x0001;

/// 常量时间：0 点 0 分 0 秒，zip 的纪元 1980-01-01。
///
/// 真正的时间戳会让同一份内容每次导出都不同，也就毁掉了"两次导出逐字节相同"这条可以被
/// 测试钉住的属性。
const FIXED_DOS_TIME: u16 = 0;
/// 常量日期：1980-01-01。
const FIXED_DOS_DATE: u16 = 0x0021;

/// "解压这个条目需要什么版本"：2.0，STORED 所需的最低版本。
const VERSION_NEEDED: u16 = 20;
/// "写这个包的是什么系统/版本"：0x0014 = 版本 2.0、MS-DOS 兼容。
const VERSION_MADE_BY: u16 = 0x0014;

/// 归档里的一个条目：解出来的原样字节和它在归档里的名字。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    /// 条目名，用斜杠分隔，取自中央目录。
    pub name: String,
    /// 条目的原样字节。STORED 下长度就等于归档里声明的长度。
    pub data: Vec<u8>,
}

/// 读写归档时的失败原因。
///
/// 每个变体都带一条给人看的中文说明：内容包是作者手写的产物，"打不开"必须说清是哪一步
/// 打不开，否则作者只能猜。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ZipError {
    /// 归档结构不成立（签名、偏移、长度任一不对）。
    Malformed(String),
    /// 条目用了 STORED 以外的压缩方式。
    ///
    /// 单独一个变体而不是并进 Malformed：这不是"文件坏了"，而是"这个实现不支持"，调用方
    /// 需要给出不同的建议（重新用不压缩方式打包）。
    UnsupportedCompression {
        /// 出问题的条目名。
        name: String,
        /// 归档里声明的方式编号。
        method: u16,
    },
    /// 条目声明需要 zip64 扩展字段。
    Zip64 {
        /// 出问题的条目名。
        name: String,
    },
    /// 条目已加密。
    Encrypted {
        /// 出问题的条目名。
        name: String,
    },
    /// 两条条目同名。
    DuplicateEntry {
        /// 重复的名字。
        name: String,
    },
    /// 条目字节与归档记录的 CRC-32 不符。
    CrcMismatch {
        /// 出问题的条目名。
        name: String,
    },
}

impl ZipError {
    /// 稳定的短原因码，出现在 ApiError 的 details.reason 里。
    pub(crate) fn reason(&self) -> &'static str {
        match self {
            Self::Malformed(_) => "malformed-archive",
            Self::UnsupportedCompression { .. } => "unsupported-compression",
            Self::Zip64 { .. } => "zip64-unsupported",
            Self::Encrypted { .. } => "encrypted-archive",
            Self::DuplicateEntry { .. } => "duplicate-entry",
            Self::CrcMismatch { .. } => "crc-mismatch",
        }
    }
}

impl std::fmt::Display for ZipError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed(message) => write!(formatter, "内容包归档格式错误：{message}"),
            Self::UnsupportedCompression { name, method } => write!(
                formatter,
                "内容包归档的条目 {name:?} 使用了压缩方式 {method}，只支持 STORED（不压缩）；\
                 请用不压缩方式重新打包"
            ),
            Self::Zip64 { name } => write!(
                formatter,
                "内容包归档的条目 {name:?} 需要 zip64 扩展，本实现不支持"
            ),
            Self::Encrypted { name } => {
                write!(formatter, "内容包归档的条目 {name:?} 已加密，本实现不支持")
            }
            Self::DuplicateEntry { name } => {
                write!(formatter, "内容包归档里出现了两条同名条目 {name:?}")
            }
            Self::CrcMismatch { name } => write!(
                formatter,
                "内容包归档的条目 {name:?} 的 CRC-32 与归档记录不一致，文件已损坏"
            ),
        }
    }
}

/// CRC-32（IEEE 802.3，多项式 0xEDB88320），zip 记录的就是这个值。
///
/// 逐位算而不是查表：这里一次最多过几 MB 的内容包，代码少一份静态表就少一处可能写错的
/// 常量。
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

/// 把一个条目序列写成 STORED 归档。
///
/// 条目按 name 升序写出，所以同样的输入永远得到同样的字节；调用方不需要先排序。
///
/// 名字超过 u16::MAX、条目数超过 u16::MAX 或偏移超过 u32::MAX 时，zip 需要 zip64 扩展
/// 字段；本实现不写 zip64，所以这些边界在调用方（crate::content::store）之前就被大小预算
/// 挡住了。这里仍用 expect 把它们写成显式前提，避免静默截断。
pub(crate) fn write(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut ordered: Vec<&(String, Vec<u8>)> = entries.iter().collect();
    ordered.sort_by(|left, right| left.0.cmp(&right.0));

    let mut body: Vec<u8> = Vec::new();
    let mut directory: Vec<u8> = Vec::new();
    // 每条目的（本地头偏移, 名字, 字节数, crc），中央目录要用。
    let mut placed: Vec<(u32, &str, u32, u32)> = Vec::with_capacity(ordered.len());

    for (name, data) in &ordered {
        let name_bytes = name.as_bytes();
        let offset = body.len();
        let crc = crc32(data);
        let size = u32::try_from(data.len()).expect("条目大小必须放得进 u32");
        let name_len = u16::try_from(name_bytes.len()).expect("条目名长度必须放得进 u16");
        let offset_u32 = u32::try_from(offset).expect("本地头偏移必须放得进 u32");

        body.extend_from_slice(&LOCAL_HEADER_SIGNATURE.to_le_bytes());
        body.extend_from_slice(&VERSION_NEEDED.to_le_bytes());
        body.extend_from_slice(&FLAG_UTF8_NAME.to_le_bytes());
        body.extend_from_slice(&METHOD_STORED.to_le_bytes());
        body.extend_from_slice(&FIXED_DOS_TIME.to_le_bytes());
        body.extend_from_slice(&FIXED_DOS_DATE.to_le_bytes());
        body.extend_from_slice(&crc.to_le_bytes());
        // STORED：压缩后长度与原始长度是同一个数，这正是"长度不可撒谎"的来源。
        body.extend_from_slice(&size.to_le_bytes());
        body.extend_from_slice(&size.to_le_bytes());
        body.extend_from_slice(&name_len.to_le_bytes());
        body.extend_from_slice(&0u16.to_le_bytes());
        body.extend_from_slice(name_bytes);
        body.extend_from_slice(data);

        placed.push((offset_u32, name.as_str(), size, crc));
    }

    let directory_offset = u32::try_from(body.len()).expect("中央目录偏移必须放得进 u32");

    for (offset, name, size, crc) in &placed {
        let name_bytes = name.as_bytes();
        let name_len = u16::try_from(name_bytes.len()).expect("条目名长度必须放得进 u16");

        directory.extend_from_slice(&CENTRAL_HEADER_SIGNATURE.to_le_bytes());
        directory.extend_from_slice(&VERSION_MADE_BY.to_le_bytes());
        directory.extend_from_slice(&VERSION_NEEDED.to_le_bytes());
        directory.extend_from_slice(&FLAG_UTF8_NAME.to_le_bytes());
        directory.extend_from_slice(&METHOD_STORED.to_le_bytes());
        directory.extend_from_slice(&FIXED_DOS_TIME.to_le_bytes());
        directory.extend_from_slice(&FIXED_DOS_DATE.to_le_bytes());
        directory.extend_from_slice(&crc.to_le_bytes());
        directory.extend_from_slice(&size.to_le_bytes());
        directory.extend_from_slice(&size.to_le_bytes());
        directory.extend_from_slice(&name_len.to_le_bytes());
        // 扩展字段、注释、分卷号、内部属性、外部属性全部是 0：它们只会让同一份内容
        // 写出不同的字节。
        directory.extend_from_slice(&0u16.to_le_bytes());
        directory.extend_from_slice(&0u16.to_le_bytes());
        directory.extend_from_slice(&0u16.to_le_bytes());
        directory.extend_from_slice(&0u16.to_le_bytes());
        directory.extend_from_slice(&0u32.to_le_bytes());
        directory.extend_from_slice(&offset.to_le_bytes());
        directory.extend_from_slice(name_bytes);
    }

    let mut archive = body;
    archive.extend_from_slice(&directory);
    let directory_size = u32::try_from(directory.len()).expect("中央目录长度必须放得进 u32");
    let entry_count = u16::try_from(placed.len()).expect("条目数必须放得进 u16");

    archive.extend_from_slice(&END_OF_CENTRAL_DIR_SIGNATURE.to_le_bytes());
    archive.extend_from_slice(&0u16.to_le_bytes());
    archive.extend_from_slice(&0u16.to_le_bytes());
    archive.extend_from_slice(&entry_count.to_le_bytes());
    archive.extend_from_slice(&entry_count.to_le_bytes());
    archive.extend_from_slice(&directory_size.to_le_bytes());
    archive.extend_from_slice(&directory_offset.to_le_bytes());
    archive.extend_from_slice(&0u16.to_le_bytes());

    archive
}

/// 从一串字节里读出全部条目。
///
/// 顺序是"先信中央目录，再用本地头复核"：中央目录是唯一记录了口径（路径、CRC、长度）的
/// 地方，而本地头是解压时真正被读到的字节。两者对不上就说明归档被改过，直接拒绝。
pub(crate) fn read(bytes: &[u8]) -> Result<Vec<Entry>, ZipError> {
    let end = find_end_of_central_dir(bytes)?;
    let (entry_count, directory_offset, directory_size) = parse_end_of_central_dir(bytes, end)?;

    let directory_start = directory_offset as usize;
    let directory_end = directory_start
        .checked_add(directory_size as usize)
        .ok_or_else(|| ZipError::Malformed("中央目录长度溢出".to_owned()))?;
    if directory_end > bytes.len() {
        return Err(ZipError::Malformed(
            "中央目录长度超过了归档本身的长度".to_owned(),
        ));
    }

    let mut entries = Vec::with_capacity(usize::from(entry_count));
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut cursor = directory_start;

    for index in 0..usize::from(entry_count) {
        let header = read_slice(bytes, cursor, CENTRAL_HEADER_LEN)
            .ok_or_else(|| ZipError::Malformed(format!("第 {} 条中央目录记录被截断", index + 1)))?;
        if u32::from_le_bytes(four(header, 0)) != CENTRAL_HEADER_SIGNATURE {
            return Err(ZipError::Malformed(format!(
                "第 {} 条中央目录记录的签名不对",
                index + 1
            )));
        }

        let flags = u16::from_le_bytes(two(header, 8));
        let method = u16::from_le_bytes(two(header, 10));
        let crc = u32::from_le_bytes(four(header, 16));
        let compressed = u32::from_le_bytes(four(header, 20));
        let uncompressed = u32::from_le_bytes(four(header, 24));
        let name_len = usize::from(u16::from_le_bytes(two(header, 28)));
        let extra_len = usize::from(u16::from_le_bytes(two(header, 30)));
        let comment_len = usize::from(u16::from_le_bytes(two(header, 32)));
        let local_offset = u32::from_le_bytes(four(header, 42));

        if compressed == u32::MAX || uncompressed == u32::MAX || local_offset == u32::MAX {
            return Err(ZipError::Zip64 {
                name: format!("第 {} 条目录记录", index + 1),
            });
        }

        let name_start = cursor + CENTRAL_HEADER_LEN;
        let name_bytes = read_slice(bytes, name_start, name_len)
            .ok_or_else(|| ZipError::Malformed(format!("第 {} 条记录的条目名被截断", index + 1)))?;
        let name = std::str::from_utf8(name_bytes)
            .map_err(|_| ZipError::Malformed(format!("第 {} 条记录的条目名不是 UTF-8", index + 1)))?
            .to_owned();

        if flags & FLAG_ENCRYPTED != 0 {
            return Err(ZipError::Encrypted { name });
        }
        if method != METHOD_STORED {
            return Err(ZipError::UnsupportedCompression { name, method });
        }
        if compressed != uncompressed {
            return Err(ZipError::Malformed(format!(
                "条目 {name:?} 在 STORED 方式下却声明了两个不同的长度（{compressed} 与 \
                 {uncompressed}）"
            )));
        }
        if !seen.insert(name.clone()) {
            return Err(ZipError::DuplicateEntry { name });
        }

        let data = read_local_data(bytes, local_offset as usize, &name, uncompressed)?;
        if crc32(&data) != crc {
            return Err(ZipError::CrcMismatch { name });
        }

        entries.push(Entry { name, data });

        cursor = name_start
            .checked_add(name_len)
            .and_then(|next| next.checked_add(extra_len))
            .and_then(|next| next.checked_add(comment_len))
            .ok_or_else(|| ZipError::Malformed("中央目录记录长度溢出".to_owned()))?;
    }

    Ok(entries)
}

/// 在归档尾部找中央目录结束记录。
fn find_end_of_central_dir(bytes: &[u8]) -> Result<usize, ZipError> {
    if bytes.len() < END_OF_CENTRAL_DIR_LEN {
        return Err(ZipError::Malformed(
            "文件太短，放不下中央目录结束记录".to_owned(),
        ));
    }

    // 结束记录最多后面跟 65535 字节注释，所以只能从尾部往回找。
    let earliest = bytes
        .len()
        .saturating_sub(END_OF_CENTRAL_DIR_LEN + MAX_COMMENT_LEN);
    let mut position = bytes.len() - END_OF_CENTRAL_DIR_LEN;

    loop {
        if u32::from_le_bytes(four(&bytes[position..], 0)) == END_OF_CENTRAL_DIR_SIGNATURE {
            let comment_len = usize::from(u16::from_le_bytes(two(&bytes[position..], 20)));
            // 注释长度必须刚好把剩下的字节解释干净：否则这是数据里一处巧合的签名。
            if position + END_OF_CENTRAL_DIR_LEN + comment_len == bytes.len() {
                return Ok(position);
            }
        }
        if position == earliest {
            break;
        }
        position -= 1;
    }

    Err(ZipError::Malformed(
        "找不到中央目录结束记录，这不像一个 zip 归档".to_owned(),
    ))
}

/// 解出结束记录里的（条目数，中央目录偏移，中央目录长度）。
fn parse_end_of_central_dir(bytes: &[u8], end: usize) -> Result<(u16, u32, u32), ZipError> {
    let record = read_slice(bytes, end, END_OF_CENTRAL_DIR_LEN)
        .ok_or_else(|| ZipError::Malformed("中央目录结束记录被截断".to_owned()))?;

    let disk = u16::from_le_bytes(two(record, 4));
    let directory_disk = u16::from_le_bytes(two(record, 6));
    let entries_on_disk = u16::from_le_bytes(two(record, 8));
    let entry_count = u16::from_le_bytes(two(record, 10));
    let directory_size = u32::from_le_bytes(four(record, 12));
    let directory_offset = u32::from_le_bytes(four(record, 16));

    if disk != 0 || directory_disk != 0 {
        return Err(ZipError::Malformed(
            "分卷归档不受支持，内容包必须是单个文件".to_owned(),
        ));
    }
    if entry_count == u16::MAX || directory_offset == u32::MAX || directory_size == u32::MAX {
        return Err(ZipError::Zip64 {
            name: "中央目录".to_owned(),
        });
    }
    if entries_on_disk != entry_count {
        return Err(ZipError::Malformed(
            "结束记录里两条条目数互相矛盾".to_owned(),
        ));
    }

    Ok((entry_count, directory_offset, directory_size))
}

/// 顺着中央目录给的偏移读本地头，再取出条目字节。
fn read_local_data(
    bytes: &[u8],
    start: usize,
    name: &str,
    declared_len: u32,
) -> Result<Vec<u8>, ZipError> {
    let header = read_slice(bytes, start, LOCAL_HEADER_LEN)
        .ok_or_else(|| ZipError::Malformed(format!("条目 {name:?} 的本地头被截断")))?;

    if u32::from_le_bytes(four(header, 0)) != LOCAL_HEADER_SIGNATURE {
        return Err(ZipError::Malformed(format!(
            "条目 {name:?} 指向的本地头签名不对"
        )));
    }
    let method = u16::from_le_bytes(two(header, 8));
    if method != METHOD_STORED {
        return Err(ZipError::UnsupportedCompression {
            name: name.to_owned(),
            method,
        });
    }
    let local_name_len = usize::from(u16::from_le_bytes(two(header, 26)));
    let local_extra_len = usize::from(u16::from_le_bytes(two(header, 28)));

    let local_name = read_slice(bytes, start + LOCAL_HEADER_LEN, local_name_len)
        .ok_or_else(|| ZipError::Malformed(format!("条目 {name:?} 的本地头名字被截断")))?;
    // 本地头名字与中央目录名字必须是同一个：两者被改成不同内容时，解出来的路径取决于
    // 读的是哪一份，这是差一步的路径穿越。
    if local_name != name.as_bytes() {
        return Err(ZipError::Malformed(format!(
            "条目 {name:?} 的名字在本地头与中央目录里不一致"
        )));
    }

    let data_start = start
        .checked_add(LOCAL_HEADER_LEN)
        .and_then(|value| value.checked_add(local_name_len))
        .and_then(|value| value.checked_add(local_extra_len))
        .ok_or_else(|| ZipError::Malformed(format!("条目 {name:?} 的数据偏移溢出")))?;

    let data = read_slice(bytes, data_start, declared_len as usize)
        .ok_or_else(|| ZipError::Malformed(format!("条目 {name:?} 的数据被截断")))?;

    Ok(data.to_vec())
}

/// 取 start 起 len 字节；越界返回 None 而不是 panic。
fn read_slice(bytes: &[u8], start: usize, len: usize) -> Option<&[u8]> {
    let end = start.checked_add(len)?;
    bytes.get(start..end)
}

/// 取头部的四个字节。调用方永远先确认过切片长度，所以这里的下标不会越界。
fn four(bytes: &[u8], offset: usize) -> [u8; 4] {
    let mut out = [0u8; 4];
    out.copy_from_slice(&bytes[offset..offset + 4]);
    out
}

/// 取头部的两个字节。
fn two(bytes: &[u8], offset: usize) -> [u8; 2] {
    let mut out = [0u8; 2];
    out.copy_from_slice(&bytes[offset..offset + 2]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 一份两点内容：一个子目录文件、一个根文件。
    fn sample() -> Vec<(String, Vec<u8>)> {
        vec![
            (
                "templates/world.json".to_owned(),
                b"{\"dataset_version\":1}\n".to_vec(),
            ),
            ("manifest.json".to_owned(), b"{}\n".to_vec()),
        ]
    }

    #[test]
    fn a_written_archive_reads_back_with_the_same_entries() {
        let archive = write(&sample());

        let entries = read(&archive).expect("自己写的归档必须能自己读回");

        // 写出时按名字升序排过，读回的顺序就是中央目录顺序。
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name, "manifest.json");
        assert_eq!(entries[0].data, b"{}\n");
        assert_eq!(entries[1].name, "templates/world.json");
        assert_eq!(entries[1].data, b"{\"dataset_version\":1}\n");
    }

    #[test]
    fn two_writes_of_the_same_entries_are_byte_identical() {
        let first = write(&sample());
        let mut shuffled = sample();
        shuffled.reverse();
        let second = write(&shuffled);

        assert_eq!(first, second, "同样的内容必须写出同样的字节");
    }

    #[test]
    fn an_entry_that_is_not_stored_is_refused_by_name() {
        let mut archive = write(&sample());

        // 把本地头与中央目录里的方式字段都改成 deflate（8），模拟一个压缩过的归档。
        // 长度、CRC 都不动：拒绝必须由"方式"本身触发，而不是靠长度对不上碰巧失败。
        for (signature, method_offset) in [
            (LOCAL_HEADER_SIGNATURE, 8usize),
            (CENTRAL_HEADER_SIGNATURE, 10usize),
        ] {
            let needle = signature.to_le_bytes();
            let mut cursor = 0usize;
            while let Some(found) = archive[cursor..]
                .windows(4)
                .position(|window| window == needle)
            {
                let at = cursor + found + method_offset;
                archive[at..at + 2].copy_from_slice(&8u16.to_le_bytes());
                cursor = at + 2;
            }
        }

        let error = read(&archive).expect_err("deflate 条目必须被拒绝");
        assert_eq!(error.reason(), "unsupported-compression");
        assert!(
            matches!(error, ZipError::UnsupportedCompression { method: 8, .. }),
            "错误必须说清是什么方式，实际是 {error:?}"
        );
        assert!(
            error.to_string().contains("只支持 STORED"),
            "错误文案必须给出可执行的建议，实际是 {error}"
        );
    }

    #[test]
    fn a_truncated_archive_is_refused_instead_of_panicking() {
        let archive = write(&sample());

        for cut in [0usize, 1, 20, archive.len() / 2, archive.len() - 1] {
            let error = read(&archive[..cut]).expect_err("截断的归档必须被拒绝");
            assert_eq!(
                error.reason(),
                "malformed-archive",
                "长度 {cut} 处应该报结构错误，实际是 {error}"
            );
        }
    }

    #[test]
    fn an_archive_claiming_zip64_is_refused() {
        let mut archive = write(&sample());
        let end = find_end_of_central_dir(&archive).expect("找到结束记录");
        // 把"中央目录偏移"改成 0xFFFFFFFF，即 zip64 的占位值。
        archive[end + 16..end + 20].copy_from_slice(&u32::MAX.to_le_bytes());

        let error = read(&archive).expect_err("zip64 占位必须被拒绝");
        assert_eq!(error.reason(), "zip64-unsupported");
    }

    #[test]
    fn a_corrupted_payload_fails_the_crc_check() {
        let mut archive = write(&sample());
        // manifest.json 是第一条，数据紧跟在本地头与名字之后。
        let name = b"manifest.json";
        let at = archive
            .windows(name.len())
            .position(|window| window == name)
            .expect("本地头里的名字");
        archive[at + name.len()] ^= 0xff;

        let error = read(&archive).expect_err("字节被改过必须被拒绝");
        assert_eq!(error.reason(), "crc-mismatch");
    }

    #[test]
    fn duplicate_names_are_refused_even_though_zip_allows_them() {
        // 手写两条等长名字的条目，再把第二条的名字（本地头与中央目录各一份）改成第一条
        // 的名字：长度和 CRC 都不变，只有名字重复，所以拒绝必须来自同名检查本身。
        let entries = vec![
            ("a.json".to_owned(), b"first\n".to_vec()),
            ("b.json".to_owned(), b"second\n".to_vec()),
        ];
        let mut archive = write(&entries);
        let needle = b"b.json";
        let mut cursor = 0usize;
        let mut patched = 0usize;
        while let Some(found) = archive[cursor..]
            .windows(needle.len())
            .position(|window| window == needle)
        {
            let at = cursor + found;
            archive[at..at + needle.len()].copy_from_slice(b"a.json");
            cursor = at + needle.len();
            patched += 1;
        }
        assert_eq!(patched, 2, "本地头与中央目录各有一份名字");

        let error = read(&archive).expect_err("同名条目必须被拒绝");
        assert_eq!(error.reason(), "duplicate-entry");
    }

    #[test]
    fn an_empty_archive_reads_back_as_no_entries() {
        let archive = write(&[]);
        assert_eq!(read(&archive).expect("空归档是合法的"), Vec::new());
    }
}
