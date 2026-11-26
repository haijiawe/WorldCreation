//! Importing a novel, a note or a shared document into the agent: decode, danger-scan, chunk.
//!
//! # Why this module performs no IO
//!
//! `agent-runtime` is declared `io_free` in `docs/dependency-rules.json`: every file in this crate
//! is machine-scanned for filesystem, network, process, socket and database-driver paths, and the
//! build fails on a hit. Reading the file from disk, watching a directory, talking to a cloud drive
//! and rendering the import UI therefore belong to the layer above (`app-api` and the studio): this
//! module receives **bytes** — `&[u8]` — and returns **decisions**. That split is the same one
//! `mcp-client` uses: the process and the pipes live there, the policy lives in [`crate::mcp`].
//!
//! So an import is three pure steps, each usable on its own:
//!
//! 1. [`decode`] turns a byte stream into text and records *which* encoding it had to assume;
//! 2. [`scan`] looks for content that is dangerous to feed to a model or to render;
//! 3. [`chunk`] cuts the text into model-sized pieces **without changing a byte**.
//!
//! [`import`] runs all three under an [`ImportPolicy`] and reports partial failure: a file whose
//! fifty-second chunk carries an injected `<script` still imports its first fifty-one chunks, and
//! the rejected ones come back with a stable code instead of aborting the whole import.
//!
//! # What is deliberately not decided here
//!
//! Encoding detection is a bounded heuristic, and the module says so instead of guessing: a stream
//! that is not valid UTF-8 and merely *looks* like GB18030 returns
//! [`ImportErrorCode::UnsupportedEncoding`], because this crate has no GB decoder and a wrong guess
//! corrupts a novel silently. The alternative — refusing every non-UTF-8 file — is what the code
//! says, and the caller can show "this file needs a GB18030 decoder" to the user.
//!
//! No finding in [`ImportFinding`] is free text: each has a stable string, so the UI, the trace and
//! the tests all speak one vocabulary.

use core::fmt;
use std::collections::BTreeMap;

/// Largest byte stream [`decode`] will look at.
///
/// A bound is required for the same reason every other bound in this crate exists: a caller must
/// know the cost of one call before making it. 8 MiB is one very long novel chapter, far past what
/// a single model request needs, and small enough to decode in memory without a streaming decoder.
pub const MAX_IMPORT_BYTES: usize = 8 * 1024 * 1024;

/// Smallest chunk size [`chunk`] accepts, in bytes.
///
/// Below this a chunk is smaller than a paragraph of Chinese prose, and the per-chunk overhead
/// (a finding scan each) dominates; such a request is a bug in the caller, not a preference.
pub const MIN_CHUNK_BYTES: usize = 256;

/// Largest chunk size [`chunk`] accepts, in bytes.
pub const MAX_CHUNK_BYTES: usize = 256 * 1024;

/// The chunk size an [`ImportPolicy::default`] uses.
pub const DEFAULT_CHUNK_BYTES: usize = 64 * 1024;

/// Most chunks one call to [`chunk`] may produce.
///
/// Without this, a 8 MiB file of bare newlines would produce eight million one-byte chunks and
/// every later layer would inherit the memory bill. Hitting the bound is an error, not a silent
/// truncation: an import that quietly dropped text would be worse than one that refused.
pub const MAX_CHUNKS: usize = 65_536;

/// Longest line [`scan`] tolerates before reporting [`ImportFinding::OverlongLine`], in characters.
///
/// A wall of text with no line break is a real hazard for the reader and a common shape of
/// generated spam; it is a *soft* finding (reported, not rejected by the default policy).
pub const MAX_LINE_CHARS: usize = 4_096;

/// Longest detail string an [`ImportError`] keeps, in bytes, before it is truncated.
pub const MAX_IMPORT_DETAIL_BYTES: usize = 160;

/// The encodings [`decode`] can actually produce.
///
/// Deliberately short: a name here means "this module decoded the bytes", which is a promise about
/// the text you now hold, not about the file on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TextEncoding {
    /// Strict UTF-8 with no byte-order mark.
    Utf8,
    /// UTF-8 preceded by a `EF BB BF` byte-order mark, which is stripped from the text.
    Utf8Bom,
    /// UTF-16 little endian, detected only through its `FF FE` byte-order mark, which is stripped.
    Utf16Le,
    /// UTF-16 big endian, detected only through its `FE FF` byte-order mark, which is stripped.
    Utf16Be,
}

impl TextEncoding {
    /// Every variant, in declaration order.
    pub const ALL: [Self; 4] = [Self::Utf8, Self::Utf8Bom, Self::Utf16Le, Self::Utf16Be];

    /// The stable lowercase name used in reports and audit text.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Utf8 => "utf-8",
            Self::Utf8Bom => "utf-8-bom",
            Self::Utf16Le => "utf-16le-bom",
            Self::Utf16Be => "utf-16be-bom",
        }
    }

    /// Whether decoding this encoding discarded a byte-order mark.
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

/// What [`detect`] thinks a byte stream is, including shapes this module cannot decode.
///
/// [`TextEncoding`] is the *supported* subset; this enum is the wider judgement, so a caller can
/// say "this looks like GB18030 and needs a decoder" rather than "I don't know".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DetectedEncoding {
    /// Strict UTF-8, no byte-order mark.
    Utf8,
    /// UTF-8 with `EF BB BF`.
    Utf8Bom,
    /// UTF-16 little endian with `FF FE`.
    Utf16Le,
    /// UTF-16 big endian with `FE FF`.
    Utf16Be,
    /// A byte stream that validates as GB18030 but is not valid UTF-8: a *guess*, and one this
    /// crate cannot act on (see [`ImportErrorCode::UnsupportedEncoding`]).
    Gb18030,
    /// Neither valid UTF-8, nor a byte-order-marked UTF-16 stream, nor plausible GB18030.
    Unknown,
}

impl DetectedEncoding {
    /// Every variant, in declaration order.
    pub const ALL: [Self; 6] = [
        Self::Utf8,
        Self::Utf8Bom,
        Self::Utf16Le,
        Self::Utf16Be,
        Self::Gb18030,
        Self::Unknown,
    ];

    /// The stable lowercase name used in reports and audit text.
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

    /// The supported encoding this detection maps to, if any.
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

/// Closed set of import failures. Each spelling is stable and is part of the public contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ImportErrorCode {
    /// The byte stream is larger than [`MAX_IMPORT_BYTES`].
    TooLarge,
    /// The bytes look like an encoding this crate cannot decode (today: GB18030).
    UnsupportedEncoding,
    /// The bytes are neither valid UTF-8, nor BOM-marked UTF-16, nor plausible GB18030.
    InvalidEncoding,
    /// A supported UTF-8 stream contained an invalid byte sequence.
    InvalidUtf8,
    /// A BOM-marked UTF-16 stream was malformed (odd length, or an unpaired surrogate).
    InvalidUtf16,
    /// The requested chunk size is below [`MIN_CHUNK_BYTES`].
    ChunkLimitTooSmall,
    /// The requested chunk size is above [`MAX_CHUNK_BYTES`].
    ChunkLimitTooLarge,
    /// The text needs more than [`MAX_CHUNKS`] chunks at the requested size.
    TooManyChunks,
    /// The chunk was decoded, but carries a finding the policy refuses to import.
    RejectedContent,
}

impl ImportErrorCode {
    /// Every variant, in declaration order.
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

    /// The stable lowercase name stored in reports, traces and UI state.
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

    /// Whether this code means "I could not read the bytes at all", as opposed to a policy refusal.
    ///
    /// The distinction is what the UI needs: a decoding failure is retried with a different
    /// encoding, a [`Self::RejectedContent`] failure is shown to the user for review.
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

/// One import failure: a closed code plus a short, already-sanitised detail.
///
/// The detail is bounded and truncated on a character boundary, so an error built from hostile
/// input cannot blow up a log line or split a UTF-8 sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportError {
    code: ImportErrorCode,
    detail: String,
}

impl ImportError {
    /// Build an error, truncating the detail at [`MAX_IMPORT_DETAIL_BYTES`].
    #[must_use]
    pub fn new(code: ImportErrorCode, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: truncate_detail(detail.into()),
        }
    }

    /// The code.
    #[must_use]
    pub const fn code(&self) -> ImportErrorCode {
        self.code
    }

    /// The detail, if one survived truncation.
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

/// Truncate `text` to at most [`MAX_IMPORT_DETAIL_BYTES`] bytes on a character boundary.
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

/// Decoded text plus what decoding had to assume about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedText {
    /// The text, with any byte-order mark removed.
    pub text: String,
    /// The encoding that actually produced [`Self::text`].
    pub encoding: TextEncoding,
    /// How many characters had to be replaced *or* are control characters.
    ///
    /// Decoding is strict, so the replacement count is always zero: a stream that cannot be
    /// decoded is an [`ImportErrorCode::InvalidUtf16`] / [`ImportErrorCode::InvalidUtf8`] error,
    /// never a text silently seeded with `U+FFFD`. What this field really counts is C0/C1 control
    /// characters other than tab, newline and carriage return — the ones that make a transcript
    /// unsound (terminal escapes, `U+0000`). It keeps the contract's name because the contract
    /// asks one number for "how much of this text is not really text".
    pub replaced_or_control_count: usize,
}

/// How many control characters `text` carries, excluding tab, newline and carriage return.
#[must_use]
pub fn count_control_characters(text: &str) -> usize {
    text.chars()
        .filter(|character| is_control(*character))
        .count()
}

/// Whether `character` is a control character that survives as a count (tab/newline/CR do not).
fn is_control(character: char) -> bool {
    character.is_control() && !matches!(character, '\t' | '\n' | '\r')
}

/// Detect the encoding of `bytes` without decoding them.
///
/// The order is deliberate and fixed, so the answer is deterministic:
///
/// 1. a byte-order mark wins, because it is an explicit declaration;
/// 2. strict UTF-8;
/// 3. the GB18030 shape heuristic;
/// 4. otherwise [`DetectedEncoding::Unknown`].
///
/// Empty input is valid UTF-8 and reports [`DetectedEncoding::Utf8`]; an empty file has no
/// encoding to misjudge.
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

/// Whether `bytes` validates as GB18030 and contains at least one multi-byte sequence.
///
/// This is a *shape* check, not a decoder and not a statistical guess: GB18030 is a byte-oriented
/// encoding with a simple grammar (ASCII, a two-byte form whose second byte is `0x40..=0xFE` except
/// `0x7F`, and a four-byte form `0x81..=0xFE 0x30..=0x39 0x81..=0xFE 0x30..=0x39`), so a stream
/// that satisfies the grammar *and* fails UTF-8 is very likely GB18030 text. Very likely is not
/// certain, which is exactly why decoding it is refused rather than attempted.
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

/// Decode `bytes` into text, or say precisely why that is not possible.
///
/// # Errors
///
/// * [`ImportErrorCode::TooLarge`] past [`MAX_IMPORT_BYTES`];
/// * [`ImportErrorCode::UnsupportedEncoding`] for the GB18030 heuristic match — this crate has no
///   GB decoder, and a guess would corrupt the text;
/// * [`ImportErrorCode::InvalidEncoding`] for bytes that are none of the supported shapes;
/// * [`ImportErrorCode::InvalidUtf8`] / [`ImportErrorCode::InvalidUtf16`] for a stream whose
///   declared encoding does not hold.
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

/// Decode a UTF-8 body.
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

/// Decode a BOM-marked UTF-16 body.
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
        .chunks_exact(2)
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

/// Closed set of content findings [`scan`] can report.
///
/// Every variant has a stable spelling and a severity class ([`Self::is_hard`]); nothing here is a
/// free-text message, so a UI toggle, a policy list and a test assertion can all name the same
/// thing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ImportFinding {
    /// Invisible characters used to hide text (`U+200B..=U+200F`, `U+2060..=U+2064`, `U+FEFF`,
    /// `U+00AD`). Soft: common in real documents, reported for review.
    ZeroWidth,
    /// Bidirectional overrides and isolates (`U+202A..=U+202E`, `U+2066..=U+2069`). Hard: they
    /// reorder rendered text, the classic "trojan source" trick.
    BidiControl,
    /// Control characters other than tab, newline and carriage return. Hard: terminal escapes and
    /// `U+0000` make a transcript unsound.
    ControlCharacter,
    /// A line longer than [`MAX_LINE_CHARS`]. Soft: reported, not rejected.
    OverlongLine,
    /// A `<script` / `</script` shape. Hard: markup that executes if the text is ever rendered.
    ScriptInjection,
    /// A `data:` URI whose media type is active (HTML, SVG, XHTML, JavaScript, XML). Hard.
    DataUri,
    /// A scheme that is not `http`/`https`, or an explicit `javascript:` / `vbscript:` URI. Hard:
    /// a made-up scheme is how a document smuggles a local handler into a link.
    SuspiciousScheme,
    /// A `U+FFFD` replacement character, evidence that some earlier layer decoded lossily. Soft
    /// (the text is already damaged; that is worth showing, not worth refusing).
    ReplacementCharacter,
}

impl ImportFinding {
    /// Every variant, in declaration order.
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

    /// The findings a default [`ImportPolicy`] refuses to import.
    pub const HARD: [Self; 5] = [
        Self::BidiControl,
        Self::ControlCharacter,
        Self::ScriptInjection,
        Self::DataUri,
        Self::SuspiciousScheme,
    ];

    /// The stable lowercase name stored in reports and shown in the UI.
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

    /// Whether the default policy rejects text carrying this finding.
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

/// The findings one piece of text carries, and how often.
///
/// Counts live in a [`BTreeMap`], so [`Self::findings`] is in enum declaration order and two scans
/// of the same text compare equal: the scan is a deterministic function of its input.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportScan {
    counts: BTreeMap<ImportFinding, usize>,
}

impl ImportScan {
    /// How often `finding` was seen.
    #[must_use]
    pub fn count(&self, finding: ImportFinding) -> usize {
        self.counts.get(&finding).copied().unwrap_or(0)
    }

    /// Every finding that was seen at least once, in declaration order.
    pub fn findings(&self) -> impl Iterator<Item = (ImportFinding, usize)> + '_ {
        self.counts
            .iter()
            .map(|(finding, count)| (*finding, *count))
    }

    /// How many findings were recorded in total, counting repeats.
    #[must_use]
    pub fn total(&self) -> usize {
        self.counts.values().sum()
    }

    /// Whether nothing was found.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.counts.is_empty()
    }

    /// Whether any *hard* finding was recorded.
    #[must_use]
    pub fn has_hard_finding(&self) -> bool {
        self.counts.keys().any(|finding| finding.is_hard())
    }

    /// The first finding, in declaration order, that is in `rejects` and was seen at least once.
    #[must_use]
    pub fn first_rejected(&self, rejects: &[ImportFinding]) -> Option<ImportFinding> {
        self.counts
            .keys()
            .find(|finding| rejects.contains(finding))
            .copied()
    }
}

/// Scan `text` for dangerous or non-textual content.
///
/// The scan is a pure function: same input, same counts, in the same order. It never fails and
/// never allocates a message per hit — the caller decides what a finding *means* by choosing a
/// policy.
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

/// How many times `needle` appears in `haystack`, counting non-overlapping occurrences.
fn count_occurrences(haystack: &str, needle: &str) -> usize {
    if needle.is_empty() {
        return 0;
    }
    haystack.matches(needle).count()
}

/// Media types that make a `data:` URI active rather than inert.
const ACTIVE_DATA_MEDIA: [&str; 5] = [
    "text/html",
    "image/svg",
    "application/xhtml",
    "javascript",
    "application/xml",
];

/// Count `data:` URIs whose media type is one of [`ACTIVE_DATA_MEDIA`].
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

/// Count URIs whose scheme is not `http`/`https`, plus explicit `javascript:`/`vbscript:` text.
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

/// One contiguous piece of an imported text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    /// Position of this chunk in the import, starting at zero and increasing by one.
    pub id: ChunkId,
    /// The chunk's text, byte-identical to the slice it came from.
    pub text: String,
}

impl Chunk {
    /// The chunk's length in bytes.
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.text.len()
    }
}

/// The identity of a [`Chunk`] inside one import.
///
/// A newtype, not a bare `usize`: a chunk id is meaningful only against the import that produced
/// it, and the type makes mixing two imports' ids a compile error rather than a wrong lookup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChunkId(u32);

impl ChunkId {
    /// Build a chunk id from its index.
    #[must_use]
    pub const fn new(index: u32) -> Self {
        Self(index)
    }

    /// The index.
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

/// Cut `text` into chunks of at most `max_bytes` bytes, preferring line boundaries.
///
/// The contract this function keeps is byte conservation: the concatenation of every chunk's text
/// is `text`, byte for byte, with no line ending changed, added or dropped. A line longer than
/// `max_bytes` is split at a character boundary — never inside a UTF-8 sequence — because refusing
/// a long paragraph would make a whole novel unimportable.
///
/// # Errors
///
/// * [`ImportErrorCode::ChunkLimitTooSmall`] / [`ImportErrorCode::ChunkLimitTooLarge`] when
///   `max_bytes` is outside `[MIN_CHUNK_BYTES, MAX_CHUNK_BYTES]`;
/// * [`ImportErrorCode::TooManyChunks`] when the text needs more than [`MAX_CHUNKS`] chunks.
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

/// Append `text` as the next chunk, unless `text` is empty or the chunk budget is spent.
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

/// Split a single over-long line into pieces of at most `max_bytes`, on character boundaries.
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

/// What one import is allowed to do.
///
/// The policy is explicit because "is `U+200B` acceptable in this document" is a product decision,
/// not a decoder's. The default rejects the hard findings and accepts the soft ones; a caller that
/// wants a stricter import adds findings with [`Self::with_reject`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportPolicy {
    max_chunk_bytes: usize,
    reject: Vec<ImportFinding>,
}

impl ImportPolicy {
    /// A policy with `max_chunk_bytes` and the default rejection list ([`ImportFinding::HARD`]).
    ///
    /// # Errors
    ///
    /// [`ImportErrorCode::ChunkLimitTooSmall`] / [`ImportErrorCode::ChunkLimitTooLarge`] as
    /// [`chunk`].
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

    /// Replace the rejection list. Duplicates are collapsed and the list is sorted, so two policies
    /// built from the same set compare equal.
    #[must_use]
    pub fn with_reject(mut self, findings: impl IntoIterator<Item = ImportFinding>) -> Self {
        let mut reject: Vec<ImportFinding> = findings.into_iter().collect();
        reject.sort_unstable();
        reject.dedup();
        self.reject = reject;
        self
    }

    /// The chunk size this policy uses.
    #[must_use]
    pub const fn max_chunk_bytes(&self) -> usize {
        self.max_chunk_bytes
    }

    /// The findings this policy refuses, sorted.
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

/// The outcome of one import: what was accepted, what was refused, and under which encoding.
///
/// Partial failure is a first-class result rather than an `Err`: a novel with one chapter that
/// carries an injected script is still worth importing, chapter by chapter, with the offending
/// chunk surfaced for review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    /// The encoding decoding had to assume.
    pub encoding: TextEncoding,
    /// How many bytes were handed to [`import`].
    pub total_bytes: usize,
    /// The chunks that passed the policy, in order.
    pub accepted: Vec<Chunk>,
    /// The chunks the policy refused, each with the reason.
    pub failed: Vec<(ChunkId, ImportError)>,
}

impl ImportReport {
    /// Whether every chunk was accepted.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.failed.is_empty()
    }

    /// The accepted text, chunks concatenated. Only meaningful when [`Self::is_complete`].
    #[must_use]
    pub fn accepted_text(&self) -> String {
        let mut text = String::new();
        for chunk in &self.accepted {
            text.push_str(&chunk.text);
        }
        text
    }

    /// How many bytes were accepted.
    #[must_use]
    pub fn accepted_bytes(&self) -> usize {
        self.accepted.iter().map(Chunk::byte_len).sum()
    }

    /// The ids the policy refused, in order.
    pub fn failed_ids(&self) -> impl Iterator<Item = ChunkId> + '_ {
        self.failed.iter().map(|(id, _)| *id)
    }

    /// The first failure code, if any.
    #[must_use]
    pub fn first_failure(&self) -> Option<ImportErrorCode> {
        self.failed.first().map(|(_, error)| error.code())
    }
}

/// Decode, scan and chunk one document under `policy`.
///
/// # Errors
///
/// A decoding failure ([`ImportErrorCode::is_decoding_failure`]) or a chunking failure aborts the
/// whole import, because there is no text to speak of yet. A chunk the policy refuses does *not*
/// abort: it lands in [`ImportReport::failed`].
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
