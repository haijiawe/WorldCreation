//! 把小说、笔记或共享文档导入 agent：解码、危险扫描、分块。
//!
//! # 为什么本模块不做任何 IO
//!
//! `agent-runtime` 在 `docs/dependency-rules.json` 中被声明为 `io_free`：本 crate 的每个文件
//! 都会被机器扫描是否出现文件系统、网络、进程、socket 与数据库驱动相关的路径，一旦命中
//! 构建就会失败。因此，从磁盘读取文件、监视目录、访问云盘以及渲染导入 UI，
//! 都属于上层（`app-api` 与 studio）的职责：本模块只接收
//! **bytes**——`&[u8]`——并返回**决策**。这种拆分与
//! `mcp-client` 一致：进程和管道留在那边，策略放在 [`crate::mcp`]。
//!
//! 因此一次导入是三个纯步骤，每一步都能独立使用：
//!
//! 1. [`decode`] 把字节流变成文本，并记录它不得不*假定*用的是哪种编码；
//! 2. [`scan`] 查找那些喂给模型或渲染出来会有危险的内容；
//! 3. [`chunk`] 把文本切成适合模型的大小，**一个字节也不改动**。
//!
//! [`import`] 在 [`ImportPolicy`] 之下运行这三步，并报告部分失败：某个文件即便
//! 第五十二块带有注入的 `<script`，它的前五十一块仍会导入，
//! 被拒绝的块则返回稳定的错误码，而不会中止整次导入。
//!
//! # 这里刻意不作决定的内容
//!
//! 编码检测是一种有界启发式，模块对此明说而不去猜：一个字节流
//! 若不是合法 UTF-8、只是*看起来*像 GB18030，就会返回
//! [`ImportErrorCode::UnsupportedEncoding`]，因为本 crate 没有 GB 解码器，猜错
//! 会悄悄损坏一部小说。另一种做法——拒绝所有非 UTF-8 文件——正是代码
//! 所表达的，调用方可以据此向用户提示“此文件需要一个 GB18030 解码器”。
//!
//! [`ImportFinding`] 中没有任何发现项是自由文本：每项都有稳定的字符串，因此 UI、trace 和
//! 测试用的都是同一套词汇。

use core::fmt;
use std::collections::BTreeMap;

/// [`decode`] 会查看的最大字节流。
///
/// 之所以需要这个上限，和本 crate 中其他每个上限的理由一样：调用方
/// 必须在发起调用前就知道单次调用的代价。8 MiB 是一章相当长的小说，远超
/// 单个模型请求所需，又足够小，可以在内存中解码而无需流式解码器。
pub const MAX_IMPORT_BYTES: usize = 8 * 1024 * 1024;

/// [`chunk`] 接受的最小分块大小，以字节计。
///
/// 低于此值，一个分块比一段中文散文还短，而每个分块的额外开销
/// （每块都要做一次发现项扫描）会占主导；这种请求是调用方的 bug，而非偏好。
pub const MIN_CHUNK_BYTES: usize = 256;

/// [`chunk`] 接受的最大分块大小，以字节计。
pub const MAX_CHUNK_BYTES: usize = 256 * 1024;

/// [`ImportPolicy::default`] 使用的分块大小。
pub const DEFAULT_CHUNK_BYTES: usize = 64 * 1024;

/// 单次调用 [`chunk`] 最多可产生的分块数。
///
/// 没有它，一个由纯换行组成的 8 MiB 文件会产生八百万个一字节分块，
/// 后面每一层都要分摊这笔内存开销。触到上限是错误，而非静默
/// 截断：一次悄悄丢字的导入，比一次直接拒绝的导入更糟。
pub const MAX_CHUNKS: usize = 65_536;

/// [`scan`] 在报告 [`ImportFinding::OverlongLine`] 之前可容忍的最长行，以字符计。
///
/// 一堵没有换行的文字墙，对阅读者是真实的风险，也是
/// 生成式垃圾内容的常见形态；它属于*软*发现项（会报告，但默认策略不拒绝）。
pub const MAX_LINE_CHARS: usize = 4_096;

/// [`ImportError`] 在截断前保留的最长 detail 字符串，以字节计。
pub const MAX_IMPORT_DETAIL_BYTES: usize = 160;

/// [`decode`] 实际能产出的编码。
///
/// 刻意保持简短：这里的名字意味着“本模块解码了这些字节”，那是对你此刻
/// 持有的文本的承诺，而非对磁盘上文件的承诺。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TextEncoding {
    /// 不带字节序标记的严格 UTF-8。
    Utf8,
    /// 前面带 `EF BB BF` 字节序标记的 UTF-8，该标记会从文本中剥离。
    Utf8Bom,
    /// UTF-16 小端，仅通过 `FF FE` 字节序标记来识别，该标记会被剥离。
    Utf16Le,
    /// UTF-16 大端，仅通过 `FE FF` 字节序标记来识别，该标记会被剥离。
    Utf16Be,
}

impl TextEncoding {
    /// 所有变体，按声明顺序。
    pub const ALL: [Self; 4] = [Self::Utf8, Self::Utf8Bom, Self::Utf16Le, Self::Utf16Be];

    /// 报告与审计文本中使用的稳定小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Utf8 => "utf-8",
            Self::Utf8Bom => "utf-8-bom",
            Self::Utf16Le => "utf-16le-bom",
            Self::Utf16Be => "utf-16be-bom",
        }
    }

    /// 解码该编码时是否丢弃了字节序标记。
    #[must_use]
    pub const fn had_bom(self) -> bool {
        !matches!(self, Self::Utf8)
    }
}

impl fmt::Display for TextEncoding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// [`detect`] 认为一个字节流是什么，包括本模块无法解码的形态。
///
/// [`TextEncoding`] 是*受支持的*子集；这个枚举是更宽泛的判断，因此调用方
/// 可以说“这看起来像 GB18030，需要一个解码器”，而不是“我不知道”。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DetectedEncoding {
    /// 严格 UTF-8，无字节序标记。
    Utf8,
    /// 带 `EF BB BF` 的 UTF-8。
    Utf8Bom,
    /// 带 `FF FE` 的 UTF-16 小端。
    Utf16Le,
    /// 带 `FE FF` 的 UTF-16 大端。
    Utf16Be,
    /// 能按 GB18030 通过校验但不是合法 UTF-8 的字节流：一个*猜测*，且是本
    /// crate 无法据以行动的猜测（见 [`ImportErrorCode::UnsupportedEncoding`]）。
    Gb18030,
    /// 既非合法 UTF-8，也非带字节序标记的 UTF-16 流，也不是像样的 GB18030。
    Unknown,
}

impl DetectedEncoding {
    /// 所有变体，按声明顺序。
    pub const ALL: [Self; 6] = [
        Self::Utf8,
        Self::Utf8Bom,
        Self::Utf16Le,
        Self::Utf16Be,
        Self::Gb18030,
        Self::Unknown,
    ];

    /// 报告与审计文本中使用的稳定小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Utf8 => "utf-8",
            Self::Utf8Bom => "utf-8-bom",
            Self::Utf16Le => "utf-16le-bom",
            Self::Utf16Be => "utf-16be-bom",
            Self::Gb18030 => "gb18030-heuristic",
            Self::Unknown => "unknown",
        }
    }

    /// 此检测映射到的受支持编码（如果有）。
    #[must_use]
    pub const fn supported(self) -> Option<TextEncoding> {
        match self {
            Self::Utf8 => Some(TextEncoding::Utf8),
            Self::Utf8Bom => Some(TextEncoding::Utf8Bom),
            Self::Utf16Le => Some(TextEncoding::Utf16Le),
            Self::Utf16Be => Some(TextEncoding::Utf16Be),
            Self::Gb18030 | Self::Unknown => None,
        }
    }
}

impl fmt::Display for DetectedEncoding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 导入失败的封闭集合。每个拼写都稳定，且属于公开契约的一部分。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ImportErrorCode {
    /// 字节流大于 [`MAX_IMPORT_BYTES`]。
    TooLarge,
    /// 字节看起来是某种本 crate 无法解码的编码（当前：GB18030）。
    UnsupportedEncoding,
    /// 字节既非合法 UTF-8，也非带 BOM 的 UTF-16，也不是像样的 GB18030。
    InvalidEncoding,
    /// 一个受支持的 UTF-8 流含有非法的字节序列。
    InvalidUtf8,
    /// 一个带 BOM 的 UTF-16 流格式错误（长度为奇数，或存在未配对的代理项）。
    InvalidUtf16,
    /// 请求的分块大小低于 [`MIN_CHUNK_BYTES`]。
    ChunkLimitTooSmall,
    /// 请求的分块大小高于 [`MAX_CHUNK_BYTES`]。
    ChunkLimitTooLarge,
    /// 在请求的大小下，文本需要的分块数超过 [`MAX_CHUNKS`]。
    TooManyChunks,
    /// 该块已解码，但带有策略拒绝导入的发现项。
    RejectedContent,
}

impl ImportErrorCode {
    /// 所有变体，按声明顺序。
    pub const ALL: [Self; 9] = [
        Self::TooLarge,
        Self::UnsupportedEncoding,
        Self::InvalidEncoding,
        Self::InvalidUtf8,
        Self::InvalidUtf16,
        Self::ChunkLimitTooSmall,
        Self::ChunkLimitTooLarge,
        Self::TooManyChunks,
        Self::RejectedContent,
    ];

    /// 存储在报告、trace 和 UI 状态中的稳定小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TooLarge => "import_too_large",
            Self::UnsupportedEncoding => "import_unsupported_encoding",
            Self::InvalidEncoding => "import_invalid_encoding",
            Self::InvalidUtf8 => "import_invalid_utf8",
            Self::InvalidUtf16 => "import_invalid_utf16",
            Self::ChunkLimitTooSmall => "import_chunk_limit_too_small",
            Self::ChunkLimitTooLarge => "import_chunk_limit_too_large",
            Self::TooManyChunks => "import_too_many_chunks",
            Self::RejectedContent => "import_rejected_content",
        }
    }

    /// 该错误码是否意味着“根本无法读取字节”，以区别于策略性拒绝。
    ///
    /// 这个区分正是 UI 需要的：解码失败会用另一种编码重试，
    /// 而 [`Self::RejectedContent`] 失败则展示给用户审阅。
    #[must_use]
    pub const fn is_decoding_failure(self) -> bool {
        matches!(
            self,
            Self::TooLarge
                | Self::UnsupportedEncoding
                | Self::InvalidEncoding
                | Self::InvalidUtf8
                | Self::InvalidUtf16
        )
    }
}

impl fmt::Display for ImportErrorCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 一次导入失败：一个封闭的错误码，加上一段简短的、已做过清理的 detail。
///
/// detail 有长度上限，并在字符边界处截断，因此由恶意输入构造的错误
/// 既不会撑爆一行日志，也不会切断一个 UTF-8 序列。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportError {
    code: ImportErrorCode,
    detail: String,
}

impl ImportError {
    /// 构造一个错误，detail 按 [`MAX_IMPORT_DETAIL_BYTES`] 截断。
    #[must_use]
    pub fn new(code: ImportErrorCode, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: truncate_detail(detail.into()),
        }
    }

    /// 错误码。
    #[must_use]
    pub const fn code(&self) -> ImportErrorCode {
        self.code
    }

    /// detail（若在截断后仍有保留）。
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl fmt::Display for ImportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code.as_str(), self.detail)
    }
}

impl std::error::Error for ImportError {}

/// 将 `text` 截断到至多 [`MAX_IMPORT_DETAIL_BYTES`] 字节，并落在字符边界上。
fn truncate_detail(text: String) -> String {
    if text.len() <= MAX_IMPORT_DETAIL_BYTES {
        return text;
    }
    let mut end = MAX_IMPORT_DETAIL_BYTES.saturating_sub('…'.len_utf8());
    while !text.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    let mut out = text;
    out.truncate(end);
    out.push('…');
    out
}

/// 解码后的文本，以及解码时不得不对它做的假定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedText {
    /// 文本，已移除任何字节序标记。
    pub text: String,
    /// 实际产出 [`Self::text`] 的编码。
    pub encoding: TextEncoding,
    /// 有多少字符是被替换的*或*是控制字符。
    ///
    /// 解码是严格的，因此替换计数恒为零：无法解码的流会成为一个
    /// [`ImportErrorCode::InvalidUtf16`] / [`ImportErrorCode::InvalidUtf8`] 错误，
    /// 而绝不会是悄悄填了 `U+FFFD` 的文本。这个字段真正计数的是除制表符、换行和
    /// 回车以外的 C0/C1 控制字符——那些会让一份记录不成立的字符
    /// （终端转义、`U+0000`）。它保留契约里的名字，是因为契约
    /// 需要用一个数字回答“这段文本里有多少其实不算真正的文本”。
    pub replaced_or_control_count: usize,
}

/// `text` 携带多少个控制字符，不含制表符、换行和回车。
#[must_use]
pub fn count_control_characters(text: &str) -> usize {
    text.chars()
        .filter(|character| is_control(*character))
        .count()
}

/// `character` 是否是会被计入的一个控制字符（制表符/换行/回车不算）。
fn is_control(character: char) -> bool {
    character.is_control() && !matches!(character, '\t' | '\n' | '\r')
}

/// 检测 `bytes` 的编码，而不解码它们。
///
/// 顺序是刻意且固定的，因此结果是确定的：
///
/// 1. 字节序标记优先，因为它是显式的声明；
/// 2. 严格 UTF-8；
/// 3. GB18030 形态启发式；
/// 4. 否则为 [`DetectedEncoding::Unknown`]。
///
/// 空输入是合法 UTF-8，报告 [`DetectedEncoding::Utf8`]；空文件没有
/// 可供误判的编码。
#[must_use]
pub fn detect(bytes: &[u8]) -> DetectedEncoding {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return DetectedEncoding::Utf8Bom;
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return DetectedEncoding::Utf16Le;
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return DetectedEncoding::Utf16Be;
    }
    if core::str::from_utf8(bytes).is_ok() {
        return DetectedEncoding::Utf8;
    }
    if looks_like_gb18030(bytes) {
        return DetectedEncoding::Gb18030;
    }
    DetectedEncoding::Unknown
}

/// `bytes` 是否能按 GB18030 通过校验，且至少含一个多字节序列。
///
/// 这是一次*形态*检查，既不是解码器，也不是统计猜测：GB18030 是一种面向字节、
/// 语法简单的编码（ASCII、第二字节为 `0x40..=0xFE`（`0x7F` 除外）的两字节形式，
/// 以及四字节形式 `0x81..=0xFE 0x30..=0x39 0x81..=0xFE 0x30..=0x39`），因此一个
/// 既满足该语法*又*通不过 UTF-8 的流，极可能就是 GB18030 文本。极有可能不等于
/// 确定，这正是为什么对它只拒绝解码、而不予尝试的原因。
#[must_use]
pub fn looks_like_gb18030(bytes: &[u8]) -> bool {
    let mut index = 0usize;
    let mut multi_byte = 0usize;
    while index < bytes.len() {
        let first = bytes[index];
        if first < 0x80 {
            index += 1;
            continue;
        }
        if !(0x81..=0xFE).contains(&first) {
            return false;
        }
        multi_byte += 1;
        let Some(&second) = bytes.get(index + 1) else {
            return false;
        };
        if (0x40..=0xFE).contains(&second) && second != 0x7F {
            index += 2;
            continue;
        }
        if (0x30..=0x39).contains(&second) {
            let (Some(&third), Some(&fourth)) = (bytes.get(index + 2), bytes.get(index + 3)) else {
                return false;
            };
            if (0x81..=0xFE).contains(&third) && (0x30..=0x39).contains(&fourth) {
                index += 4;
                continue;
            }
        }
        return false;
    }
    multi_byte > 0
}

/// 把 `bytes` 解码成文本，或准确说明为什么做不到。
///
/// # Errors
///
/// * [`ImportErrorCode::TooLarge`]：超过 [`MAX_IMPORT_BYTES`]；
/// * [`ImportErrorCode::UnsupportedEncoding`]：命中 GB18030 启发式——本 crate 没有
///   GB 解码器，硬猜会损坏文本；
/// * [`ImportErrorCode::InvalidEncoding`]：字节不属于任何受支持的形态；
/// * [`ImportErrorCode::InvalidUtf8`] / [`ImportErrorCode::InvalidUtf16`]：某个流的
///   声明编码并不成立。
pub fn decode(bytes: &[u8]) -> Result<ImportedText, ImportError> {
    if bytes.len() > MAX_IMPORT_BYTES {
        return Err(ImportError::new(
            ImportErrorCode::TooLarge,
            format!(
                "{} bytes, over the {MAX_IMPORT_BYTES}-byte limit",
                bytes.len()
            ),
        ));
    }
    let detected = detect(bytes);
    let Some(encoding) = detected.supported() else {
        return Err(match detected {
            DetectedEncoding::Gb18030 => ImportError::new(
                ImportErrorCode::UnsupportedEncoding,
                "bytes validate as GB18030, but this crate has no GB decoder; \
                 import through a layer that owns one",
            ),
            _ => ImportError::new(
                ImportErrorCode::InvalidEncoding,
                "not valid UTF-8, not BOM-marked UTF-16, and not plausible GB18030",
            ),
        });
    };
    match encoding {
        TextEncoding::Utf8 => decode_utf8(bytes, encoding),
        TextEncoding::Utf8Bom => decode_utf8(&bytes[3..], encoding),
        TextEncoding::Utf16Le | TextEncoding::Utf16Be => decode_utf16(bytes, encoding),
    }
}

/// 解码 UTF-8 正文。
fn decode_utf8(body: &[u8], encoding: TextEncoding) -> Result<ImportedText, ImportError> {
    match core::str::from_utf8(body) {
        Ok(text) => Ok(ImportedText {
            replaced_or_control_count: count_control_characters(text),
            text: text.to_owned(),
            encoding,
        }),
        Err(error) => Err(ImportError::new(
            ImportErrorCode::InvalidUtf8,
            format!("invalid UTF-8 at byte {}", error.valid_up_to()),
        )),
    }
}

/// 解码带 BOM 的 UTF-16 正文。
fn decode_utf16(bytes: &[u8], encoding: TextEncoding) -> Result<ImportedText, ImportError> {
    let body = &bytes[2..];
    if !body.len().is_multiple_of(2) {
        return Err(ImportError::new(
            ImportErrorCode::InvalidUtf16,
            format!(
                "{} body has an odd byte length ({})",
                encoding.as_str(),
                body.len()
            ),
        ));
    }
    let big_endian = matches!(encoding, TextEncoding::Utf16Be);
    let units: Vec<u16> = body
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            if big_endian {
                u16::from_be_bytes([pair[0], pair[1]])
            } else {
                u16::from_le_bytes([pair[0], pair[1]])
            }
        })
        .collect();
    let text = String::from_utf16(&units).map_err(|_| {
        ImportError::new(
            ImportErrorCode::InvalidUtf16,
            format!("{} body has an unpaired surrogate", encoding.as_str()),
        )
    })?;
    Ok(ImportedText {
        replaced_or_control_count: count_control_characters(&text),
        text,
        encoding,
    })
}

/// [`scan`] 可能报告的内容发现项的封闭集合。
///
/// 每个变体都有稳定的拼写和一个严重度类别（[`Self::is_hard`]）；这里没有任何
/// 自由文本消息，因此 UI 开关、策略列表和测试断言都能指向同一
/// 个东西。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ImportFinding {
    /// 用于隐藏文本的不可见字符（`U+200B..=U+200F`、`U+2060..=U+2064`、`U+FEFF`、
    /// `U+00AD`）。软：在真实文档中很常见，报告以供审阅。
    ZeroWidth,
    /// 双向覆盖与隔离字符（`U+202A..=U+202E`、`U+2066..=U+2069`）。硬：它们会
    /// 重排渲染后的文本，即经典的“特洛伊木马源码”手法。
    BidiControl,
    /// 除制表符、换行和回车以外的控制字符。硬：终端转义和
    /// `U+0000` 会让一份记录不成立。
    ControlCharacter,
    /// 超过 [`MAX_LINE_CHARS`] 的行。软：会报告，但不拒绝。
    OverlongLine,
    /// `<script` / `</script` 形态。硬：一旦文本被渲染，这种标记就会执行。
    ScriptInjection,
    /// `data:` URI，且其媒体类型是活跃的（HTML、SVG、XHTML、JavaScript、XML）。硬。
    DataUri,
    /// 不是 `http`/`https` 的协议，或显式的 `javascript:` / `vbscript:` URI。硬：
    /// 编造出的协议正是文档把本地处理器偷偷塞进链接的方式。
    SuspiciousScheme,
    /// `U+FFFD` 替换字符，说明某个更早的层做过有损解码。软
    /// （文本已经损坏；值得展示，不值得拒绝）。
    ReplacementCharacter,
}

impl ImportFinding {
    /// 所有变体，按声明顺序。
    pub const ALL: [Self; 8] = [
        Self::ZeroWidth,
        Self::BidiControl,
        Self::ControlCharacter,
        Self::OverlongLine,
        Self::ScriptInjection,
        Self::DataUri,
        Self::SuspiciousScheme,
        Self::ReplacementCharacter,
    ];

    /// 默认 [`ImportPolicy`] 拒绝导入的发现项。
    pub const HARD: [Self; 5] = [
        Self::BidiControl,
        Self::ControlCharacter,
        Self::ScriptInjection,
        Self::DataUri,
        Self::SuspiciousScheme,
    ];

    /// 存储在报告中并在 UI 展示的稳定小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ZeroWidth => "import_zero_width",
            Self::BidiControl => "import_bidi_control",
            Self::ControlCharacter => "import_control_character",
            Self::OverlongLine => "import_overlong_line",
            Self::ScriptInjection => "import_script_injection",
            Self::DataUri => "import_data_uri",
            Self::SuspiciousScheme => "import_suspicious_scheme",
            Self::ReplacementCharacter => "import_replacement_character",
        }
    }

    /// 默认策略是否会拒绝携带此发现项的文本。
    #[must_use]
    pub const fn is_hard(self) -> bool {
        matches!(
            self,
            Self::BidiControl
                | Self::ControlCharacter
                | Self::ScriptInjection
                | Self::DataUri
                | Self::SuspiciousScheme
        )
    }
}

impl fmt::Display for ImportFinding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 一段文本携带的发现项，以及各自出现的次数。
///
/// 计数存放在 [`BTreeMap`] 中，因此 [`Self::findings`] 按枚举声明顺序排列，且对同一文本的两次扫描
/// 比较相等：扫描是其输入的确定性函数。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportScan {
    counts: BTreeMap<ImportFinding, usize>,
}

impl ImportScan {
    /// `finding` 出现了多少次。
    #[must_use]
    pub fn count(&self, finding: ImportFinding) -> usize {
        self.counts.get(&finding).copied().unwrap_or(0)
    }

    /// 所有出现过至少一次的发现项，按声明顺序。
    pub fn findings(&self) -> impl Iterator<Item = (ImportFinding, usize)> + '_ {
        self.counts
            .iter()
            .map(|(finding, count)| (*finding, *count))
    }

    /// 总共记录了多少个发现项，重复也计入。
    #[must_use]
    pub fn total(&self) -> usize {
        self.counts.values().sum()
    }

    /// 是否什么都没发现。
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.counts.is_empty()
    }

    /// 是否记录了任何*硬*发现项。
    #[must_use]
    pub fn has_hard_finding(&self) -> bool {
        self.counts.keys().any(|finding| finding.is_hard())
    }

    /// 按声明顺序，第一个属于 `rejects` 且至少出现过一次的发现项。
    #[must_use]
    pub fn first_rejected(&self, rejects: &[ImportFinding]) -> Option<ImportFinding> {
        self.counts
            .keys()
            .find(|finding| rejects.contains(finding))
            .copied()
    }
}

/// 扫描 `text`，查找危险或非文本的内容。
///
/// 扫描是纯函数：相同输入，得到相同计数与相同顺序。它永不失败，
/// 也不会每次命中都分配一条消息——由调用方选择策略来决定一个发现项*意味着*
/// 什么。
#[must_use]
pub fn scan(text: &str) -> ImportScan {
    let mut counts: BTreeMap<ImportFinding, usize> = BTreeMap::new();
    let mut record = |finding: ImportFinding, times: usize| {
        if times > 0 {
            *counts.entry(finding).or_insert(0) += times;
        }
    };

    let mut zero_width = 0usize;
    let mut bidi = 0usize;
    let mut control = 0usize;
    let mut replacement = 0usize;
    for character in text.chars() {
        match character {
            '\u{200B}'..='\u{200F}' | '\u{2060}'..='\u{2064}' | '\u{FEFF}' | '\u{00AD}' => {
                zero_width += 1;
            }
            '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => bidi += 1,
            '\u{FFFD}' => replacement += 1,
            other if is_control(other) => control += 1,
            _ => {}
        }
    }
    record(ImportFinding::ZeroWidth, zero_width);
    record(ImportFinding::BidiControl, bidi);
    record(ImportFinding::ControlCharacter, control);
    record(ImportFinding::ReplacementCharacter, replacement);

    let overlong = text
        .split('\n')
        .filter(|line| line.trim_end_matches('\r').chars().count() > MAX_LINE_CHARS)
        .count();
    record(ImportFinding::OverlongLine, overlong);

    let lower = text.to_ascii_lowercase();
    record(
        ImportFinding::ScriptInjection,
        count_occurrences(&lower, "<script") + count_occurrences(&lower, "</script"),
    );
    record(ImportFinding::DataUri, count_data_uris(&lower));
    record(
        ImportFinding::SuspiciousScheme,
        count_suspicious_schemes(&lower),
    );

    ImportScan { counts }
}

/// `needle` 在 `haystack` 中出现了多少次，按不重叠出现计数。
fn count_occurrences(haystack: &str, needle: &str) -> usize {
    if needle.is_empty() {
        return 0;
    }
    haystack.matches(needle).count()
}

/// 使 `data:` URI 变为活跃（而非惰性）的媒体类型。
const ACTIVE_DATA_MEDIA: [&str; 5] = [
    "text/html",
    "image/svg",
    "application/xhtml",
    "javascript",
    "application/xml",
];

/// 统计媒体类型属于 [`ACTIVE_DATA_MEDIA`] 的 `data:` URI。
fn count_data_uris(lower: &str) -> usize {
    let mut count = 0usize;
    let mut rest = lower;
    while let Some(position) = rest.find("data:") {
        let after = &rest[position + "data:".len()..];
        let media_end = after
            .find([',', ';', ')', '"', '\'', ' ', '\n'])
            .unwrap_or(after.len())
            .min(64);
        let media = &after[..media_end];
        if ACTIVE_DATA_MEDIA
            .iter()
            .any(|active| media.contains(active))
        {
            count += 1;
        }
        rest = &after[media_end.min(after.len())..];
        if rest.is_empty() {
            break;
        }
    }
    count
}

/// 统计协议不是 `http`/`https` 的 URI，外加显式的 `javascript:`/`vbscript:` 文本。
fn count_suspicious_schemes(lower: &str) -> usize {
    let mut count = count_occurrences(lower, "javascript:") + count_occurrences(lower, "vbscript:");
    let mut rest = lower;
    while let Some(position) = rest.find("://") {
        let before = &rest[..position];
        let scheme: String = before
            .chars()
            .rev()
            .take_while(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '+' | '-' | '.')
            })
            .collect::<Vec<char>>()
            .into_iter()
            .rev()
            .collect();
        if !scheme.is_empty()
            && !scheme.eq_ignore_ascii_case("http")
            && !scheme.eq_ignore_ascii_case("https")
        {
            count += 1;
        }
        rest = &rest[position + "://".len()..];
        if rest.is_empty() {
            break;
        }
    }
    count
}

/// 一段导入文本中连续的一块。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    /// 本块在导入中的位置，从零开始并逐一递增。
    pub id: ChunkId,
    /// 本块的文本，与它来自的切片逐字节一致。
    pub text: String,
}

impl Chunk {
    /// 本块的字节长度。
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.text.len()
    }
}

/// [`Chunk`] 在一次导入中的身份标识。
///
/// 用 newtype 而非裸 `usize`：块 id 只相对于产生它的那次导入才有意义，
/// 该类型让混用两次导入的 id 成为编译错误，而不是查错地方。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChunkId(u32);

impl ChunkId {
    /// 由其索引构造一个块 id。
    #[must_use]
    pub const fn new(index: u32) -> Self {
        Self(index)
    }

    /// 索引。
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl fmt::Display for ChunkId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, formatter)
    }
}

/// 将 `text` 切成每块至多 `max_bytes` 字节的分块，优先在行边界处切。
///
/// 本函数遵守的契约是字节守恒：所有分块的文本拼接起来
/// 就是 `text`，逐字节一致，不改变、增加或丢弃任何换行。超过
/// `max_bytes` 的行会在字符边界处切分——绝不在 UTF-8 序列内部——因为拒绝
/// 一个长段落会让整部小说无法导入。
///
/// # Errors
///
/// * 当 `max_bytes` 超出 `[MIN_CHUNK_BYTES, MAX_CHUNK_BYTES]` 时为
///   [`ImportErrorCode::ChunkLimitTooSmall`] / [`ImportErrorCode::ChunkLimitTooLarge`]；
/// * 当文本需要的分块数超过 [`MAX_CHUNKS`] 时为 [`ImportErrorCode::TooManyChunks`]。
pub fn chunk(text: &str, max_bytes: usize) -> Result<Vec<Chunk>, ImportError> {
    if max_bytes < MIN_CHUNK_BYTES {
        return Err(ImportError::new(
            ImportErrorCode::ChunkLimitTooSmall,
            format!("{max_bytes} bytes is under the {MIN_CHUNK_BYTES}-byte minimum"),
        ));
    }
    if max_bytes > MAX_CHUNK_BYTES {
        return Err(ImportError::new(
            ImportErrorCode::ChunkLimitTooLarge,
            format!("{max_bytes} bytes is over the {MAX_CHUNK_BYTES}-byte maximum"),
        ));
    }

    let mut chunks: Vec<Chunk> = Vec::new();
    let mut current = String::new();
    for line in text.split_inclusive('\n') {
        if line.len() > max_bytes {
            push_text(&mut chunks, &current)?;
            current.clear();
            for piece in hard_split(line, max_bytes) {
                push_text(&mut chunks, piece)?;
            }
            continue;
        }
        if current.len() + line.len() > max_bytes {
            push_text(&mut chunks, &current)?;
            current.clear();
        }
        current.push_str(line);
    }
    push_text(&mut chunks, &current)?;
    Ok(chunks)
}

/// 把 `text` 作为下一块追加，除非 `text` 为空或分块预算已耗尽。
fn push_text(chunks: &mut Vec<Chunk>, text: &str) -> Result<(), ImportError> {
    if text.is_empty() {
        return Ok(());
    }
    if chunks.len() >= MAX_CHUNKS {
        return Err(ImportError::new(
            ImportErrorCode::TooManyChunks,
            format!("more than {MAX_CHUNKS} chunks at this size"),
        ));
    }
    let id = match u32::try_from(chunks.len()) {
        Ok(index) => ChunkId::new(index),
        Err(_) => {
            return Err(ImportError::new(
                ImportErrorCode::TooManyChunks,
                "chunk index does not fit in a u32",
            ));
        }
    };
    chunks.push(Chunk {
        id,
        text: text.to_owned(),
    });
    Ok(())
}

/// 把单个过长的行按字符边界切分成每段至多 `max_bytes` 的片段。
fn hard_split(line: &str, max_bytes: usize) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut start = 0usize;
    let mut bytes = 0usize;
    for (index, character) in line.char_indices() {
        let width = character.len_utf8();
        if bytes + width > max_bytes {
            pieces.push(&line[start..index]);
            start = index;
            bytes = 0;
        }
        bytes += width;
    }
    if start < line.len() {
        pieces.push(&line[start..]);
    }
    pieces
}

/// 一次导入被允许做些什么。
///
/// 策略是显式的，因为“本文档里 `U+200B` 是否可接受”是一个产品决定，
/// 而非解码器的决定。默认拒绝硬发现项、接受软发现项；调用方若要更严格的
/// 导入，可用 [`Self::with_reject`] 添加发现项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportPolicy {
    max_chunk_bytes: usize,
    reject: Vec<ImportFinding>,
}

impl ImportPolicy {
    /// 一个带 `max_chunk_bytes` 和默认拒绝列表（[`ImportFinding::HARD`]）的策略。
    ///
    /// # Errors
    ///
    /// 与 [`chunk`] 相同的输出：[`ImportErrorCode::ChunkLimitTooSmall`] /
    /// [`ImportErrorCode::ChunkLimitTooLarge`]。
    pub fn new(max_chunk_bytes: usize) -> Result<Self, ImportError> {
        if max_chunk_bytes < MIN_CHUNK_BYTES {
            return Err(ImportError::new(
                ImportErrorCode::ChunkLimitTooSmall,
                format!("{max_chunk_bytes} bytes is under the {MIN_CHUNK_BYTES}-byte minimum"),
            ));
        }
        if max_chunk_bytes > MAX_CHUNK_BYTES {
            return Err(ImportError::new(
                ImportErrorCode::ChunkLimitTooLarge,
                format!("{max_chunk_bytes} bytes is over the {MAX_CHUNK_BYTES}-byte maximum"),
            ));
        }
        Ok(Self {
            max_chunk_bytes,
            reject: ImportFinding::HARD.to_vec(),
        })
    }

    /// 替换拒绝列表。重复项会被合并、列表会被排序，因此由同一集合
    /// 构造的两个策略比较相等。
    #[must_use]
    pub fn with_reject(mut self, findings: impl IntoIterator<Item = ImportFinding>) -> Self {
        let mut reject: Vec<ImportFinding> = findings.into_iter().collect();
        reject.sort_unstable();
        reject.dedup();
        self.reject = reject;
        self
    }

    /// 本策略使用的分块大小。
    #[must_use]
    pub const fn max_chunk_bytes(&self) -> usize {
        self.max_chunk_bytes
    }

    /// 本策略拒绝的发现项，已排序。
    #[must_use]
    pub fn rejects(&self) -> &[ImportFinding] {
        &self.reject
    }
}

impl Default for ImportPolicy {
    fn default() -> Self {
        Self {
            max_chunk_bytes: DEFAULT_CHUNK_BYTES,
            reject: ImportFinding::HARD.to_vec(),
        }
    }
}

/// 一次导入的结果：接受了什么、拒绝了什么、以及基于哪种编码。
///
/// 部分失败是一等结果，而不是一个 `Err`：一部有一章
/// 带有注入脚本的小说，仍值得逐章导入，把出问题的
/// 那一块展示出来供审阅。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    /// 解码时不得不假定的编码。
    pub encoding: TextEncoding,
    /// 交给 [`import`] 的字节数。
    pub total_bytes: usize,
    /// 通过策略的分块，按顺序。
    pub accepted: Vec<Chunk>,
    /// 被策略拒绝的分块，每个都附有原因。
    pub failed: Vec<(ChunkId, ImportError)>,
}

impl ImportReport {
    /// 是否所有分块都被接受。
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.failed.is_empty()
    }

    /// 被接受的文本，分块拼接而成。仅在 [`Self::is_complete`] 为真时有意义。
    #[must_use]
    pub fn accepted_text(&self) -> String {
        let mut text = String::new();
        for chunk in &self.accepted {
            text.push_str(&chunk.text);
        }
        text
    }

    /// 被接受的字节数。
    #[must_use]
    pub fn accepted_bytes(&self) -> usize {
        self.accepted.iter().map(Chunk::byte_len).sum()
    }

    /// 被策略拒绝的 id，按顺序。
    pub fn failed_ids(&self) -> impl Iterator<Item = ChunkId> + '_ {
        self.failed.iter().map(|(id, _)| *id)
    }

    /// 第一个失败码（如果有）。
    #[must_use]
    pub fn first_failure(&self) -> Option<ImportErrorCode> {
        self.failed.first().map(|(_, error)| error.code())
    }
}

/// 在 `policy` 之下解码、扫描并分块一个文档。
///
/// # Errors
///
/// 解码失败（[`ImportErrorCode::is_decoding_failure`]）或分块失败会中止
/// 整次导入，因为此时还没有可谈的文本。被策略拒绝的分块*不会*中止：
/// 它落在 [`ImportReport::failed`] 里。
pub fn import(bytes: &[u8], policy: &ImportPolicy) -> Result<ImportReport, ImportError> {
    let decoded = decode(bytes)?;
    let chunks = chunk(&decoded.text, policy.max_chunk_bytes())?;
    let mut accepted = Vec::new();
    let mut failed = Vec::new();
    for piece in chunks {
        let findings = scan(&piece.text);
        match findings.first_rejected(policy.rejects()) {
            None => accepted.push(piece),
            Some(finding) => failed.push((
                piece.id,
                ImportError::new(
                    ImportErrorCode::RejectedContent,
                    format!(
                        "{} x{} at chunk {}",
                        finding.as_str(),
                        findings.count(finding),
                        piece.id
                    ),
                ),
            )),
        }
    }
    Ok(ImportReport {
        encoding: decoded.encoding,
        total_bytes: bytes.len(),
        accepted,
        failed,
    })
}
