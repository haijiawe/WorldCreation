//! CAP-090: importing a novel, a text file or shared material.
//!
//! The acceptance column for CAP-090 is "large files, encodings, malicious content, partial
//! failure", and the tests below are grouped by exactly those four words. Everything here runs
//! against the public API only, on `&[u8]` — the importer never learns where the bytes came from,
//! which is what keeps `agent-runtime` IO-free and makes the decode/scan/chunk logic testable
//! without a filesystem.

use std::collections::BTreeSet;

use agent_runtime::{
    Chunk, ChunkId, DetectedEncoding, ImportErrorCode, ImportFinding, ImportPolicy,
    MAX_CHUNK_BYTES, MAX_CHUNKS, MAX_IMPORT_BYTES, MIN_CHUNK_BYTES, TextEncoding, chunk,
    count_control_characters, decode, detect, import, looks_like_gb18030, scan,
};

// ---------------------------------------------------------------------------------------------
// Encodings
// ---------------------------------------------------------------------------------------------

#[test]
fn a_plain_utf8_document_decodes_as_utf8_without_a_bom() {
    let decoded = decode("第一章 起风\n".as_bytes()).expect("plain UTF-8 decodes");

    assert_eq!(decoded.text, "第一章 起风\n");
    assert_eq!(decoded.encoding, TextEncoding::Utf8);
    assert!(!decoded.encoding.had_bom());
    assert_eq!(decoded.replaced_or_control_count, 0);
    assert_eq!(detect("第一章 起风\n".as_bytes()), DetectedEncoding::Utf8);
}

#[test]
fn a_utf8_bom_is_recognised_and_stripped_from_the_text() {
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice("hello".as_bytes());

    let decoded = decode(&bytes).expect("BOM-marked UTF-8 decodes");

    assert_eq!(decoded.text, "hello", "the BOM must not reach the text");
    assert_eq!(decoded.encoding, TextEncoding::Utf8Bom);
    assert!(decoded.encoding.had_bom());
    assert_eq!(detect(&bytes), DetectedEncoding::Utf8Bom);
}

#[test]
fn utf16le_and_utf16be_boms_are_both_decoded_and_ordered_correctly() {
    let text = "hej 世界";
    let mut little = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        little.extend_from_slice(&unit.to_le_bytes());
    }
    let mut big = vec![0xFE, 0xFF];
    for unit in text.encode_utf16() {
        big.extend_from_slice(&unit.to_be_bytes());
    }

    let le = decode(&little).expect("UTF-16LE decodes");
    let be = decode(&big).expect("UTF-16BE decodes");

    assert_eq!(le.text, text);
    assert_eq!(be.text, text);
    assert_eq!(le.encoding, TextEncoding::Utf16Le);
    assert_eq!(be.encoding, TextEncoding::Utf16Be);
    assert_eq!(detect(&little), DetectedEncoding::Utf16Le);
    assert_eq!(detect(&big), DetectedEncoding::Utf16Be);
}

#[test]
fn gb18030_is_detected_by_shape_but_refused_rather_than_guessed() {
    // "中文" in GB18030/GBK.
    let bytes = [0xD6, 0xD0, 0xCE, 0xC4];

    assert!(!bytes.is_ascii());
    assert_eq!(detect(&bytes), DetectedEncoding::Gb18030);
    assert!(looks_like_gb18030(&bytes));
    assert_eq!(DetectedEncoding::Gb18030.supported(), None);

    let error = decode(&bytes).expect_err("a GB18030 guess would corrupt the text");
    assert_eq!(error.code(), ImportErrorCode::UnsupportedEncoding);
    assert!(error.code().is_decoding_failure());
    assert!(
        error.detail().contains("no GB decoder"),
        "detail should name the missing decoder, got {:?}",
        error.detail()
    );
}

#[test]
fn a_four_byte_gb18030_sequence_still_satisfies_the_shape_check() {
    // 0x81 0x30 0x81 0x30 is the canonical GB18030 four-byte form.
    let bytes = [0x81, 0x30, 0x81, 0x30];

    assert!(looks_like_gb18030(&bytes));
    assert_eq!(detect(&bytes), DetectedEncoding::Gb18030);
}

#[test]
fn valid_utf8_wins_over_the_gb18030_shape_so_cjk_is_never_misread() {
    let bytes = "中文".as_bytes();

    // The GB18030 byte grammar and UTF-8 overlap: these bytes satisfy both shapes. Detection is
    // deterministic only because it tries strict UTF-8 *first*, which is the ordering this test
    // pins. GB18030 can therefore never steal a document that UTF-8 already accepts.
    assert!(
        looks_like_gb18030(bytes),
        "the shape check alone is ambiguous for this input — that is the point"
    );
    assert_eq!(detect(bytes), DetectedEncoding::Utf8);
    assert_eq!(decode(bytes).expect("UTF-8 decodes").text, "中文");
}

#[test]
fn bytes_that_are_neither_valid_utf8_nor_plausible_gb18030_are_rejected_as_invalid() {
    for bytes in [vec![0xFFu8], vec![0xFF, 0xFF, 0xFF], vec![0x80]] {
        assert_eq!(
            detect(&bytes),
            DetectedEncoding::Unknown,
            "{bytes:?} is neither UTF-8 nor GB-shaped"
        );
        let error = decode(&bytes).expect_err("unknown bytes do not decode");
        assert_eq!(error.code(), ImportErrorCode::InvalidEncoding);
        assert_eq!(error.code().as_str(), "import_invalid_encoding");
    }
}

#[test]
fn a_truncated_or_unpaired_utf16_body_is_rejected_with_the_utf16_code() {
    let odd = [0xFF, 0xFE, 0x41, 0x00, 0x42];
    let odd_error = decode(&odd).expect_err("an odd UTF-16 body cannot be code units");
    assert_eq!(odd_error.code(), ImportErrorCode::InvalidUtf16);

    // A lone high surrogate: 0xD800 in little-endian order.
    let unpaired = [0xFF, 0xFE, 0x00, 0xD8];
    let unpaired_error = decode(&unpaired).expect_err("an unpaired surrogate is not text");
    assert_eq!(unpaired_error.code(), ImportErrorCode::InvalidUtf16);
}

#[test]
fn a_document_over_the_byte_ceiling_is_refused_before_any_decoding() {
    let oversized = vec![b'a'; MAX_IMPORT_BYTES + 1];

    let error = decode(&oversized).expect_err("the import ceiling applies before decoding");

    assert_eq!(error.code(), ImportErrorCode::TooLarge);
    assert_eq!(error.code().as_str(), "import_too_large");
}

#[test]
fn an_empty_document_is_utf8_with_no_text_and_no_complaints() {
    let decoded = decode(b"").expect("empty input is valid UTF-8");

    assert_eq!(decoded.text, "");
    assert_eq!(decoded.encoding, TextEncoding::Utf8);
    assert_eq!(detect(b""), DetectedEncoding::Utf8);
    assert_eq!(decoded.replaced_or_control_count, 0);
}

#[test]
fn control_characters_are_counted_but_tab_newline_and_carriage_return_are_not() {
    assert_eq!(count_control_characters("a\tb\nc\rd"), 0);
    assert_eq!(count_control_characters("a\u{0}b\u{1}c"), 2);

    let decoded = decode("a\u{0}b".as_bytes()).expect("NUL is valid UTF-8");
    assert_eq!(
        decoded.text, "a\u{0}b",
        "the character is kept, not stripped"
    );
    assert_eq!(decoded.replaced_or_control_count, 1);
}

#[test]
fn a_utf16_document_without_a_bom_is_a_documented_misjudgement_not_a_guess() {
    // 0x00 is a legal UTF-8 byte, so BOM-less UTF-16LE satisfies strict UTF-8 and is taken as such.
    let body = [b'h', 0x00, b'i', 0x00];

    assert_eq!(detect(&body), DetectedEncoding::Utf8);
    let decoded = decode(&body).expect("it is valid UTF-8, if not the intended text");
    assert_eq!(decoded.text, "h\u{0}i\u{0}");
    assert_eq!(
        decoded.replaced_or_control_count, 2,
        "the NULs surface as counted control characters, which is how the caller notices"
    );
}

// ---------------------------------------------------------------------------------------------
// Malicious / dangerous content
// ---------------------------------------------------------------------------------------------

#[test]
fn the_finding_codes_are_closed_stable_and_ascii() {
    assert_eq!(ImportFinding::ALL.len(), 8);
    assert_eq!(ImportFinding::HARD.len(), 5);

    let mut spellings = BTreeSet::new();
    for finding in ImportFinding::ALL {
        let spelling = finding.as_str();
        assert!(
            spelling
                .chars()
                .all(|character| character.is_ascii_lowercase() || character == '_'),
            "{spelling} must be lowercase ASCII with underscores"
        );
        assert!(
            spellings.insert(spelling),
            "{spelling} is used by two findings"
        );
    }
    // Every spelling is pinned: a rename here is a breaking change to every stored report.
    assert_eq!(
        spellings,
        [
            "import_zero_width",
            "import_bidi_control",
            "import_control_character",
            "import_overlong_line",
            "import_script_injection",
            "import_data_uri",
            "import_suspicious_scheme",
            "import_replacement_character",
        ]
        .into_iter()
        .collect::<BTreeSet<_>>()
    );
    for finding in ImportFinding::HARD {
        assert!(finding.is_hard());
        assert!(ImportFinding::ALL.contains(&finding));
    }
}

#[test]
fn zero_width_and_bidi_characters_are_counted_separately() {
    let zero_width = scan("a\u{200B}b\u{200B}c");
    assert_eq!(zero_width.count(ImportFinding::ZeroWidth), 2);
    assert_eq!(zero_width.count(ImportFinding::BidiControl), 0);
    assert!(
        !zero_width.has_hard_finding(),
        "zero width is a soft finding"
    );

    let bidi = scan("a\u{202E}b");
    assert_eq!(bidi.count(ImportFinding::BidiControl), 1);
    assert_eq!(bidi.count(ImportFinding::ZeroWidth), 0);
    assert_with_hard_finding(&bidi);
}

#[test]
fn bidirectional_control_characters_are_flagged_as_hard() {
    // U+202A..=U+202E and U+2066..=U+2069 are the trojan-source reordering characters.
    for character in ['\u{202A}', '\u{202B}', '\u{202C}', '\u{202D}', '\u{202E}'] {
        let findings = scan(&format!("normal{character}text"));
        assert_eq!(
            findings.count(ImportFinding::BidiControl),
            1,
            "{character:?} must be reported as a bidi control"
        );
        assert!(findings.has_hard_finding());
    }
    for character in ['\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}'] {
        let findings = scan(&format!("normal{character}text"));
        assert_eq!(findings.count(ImportFinding::BidiControl), 1);
    }
}

#[test]
fn control_characters_and_replacement_characters_are_reported() {
    let control = scan("a\u{0}\u{1}b");
    assert_eq!(control.count(ImportFinding::ControlCharacter), 2);
    assert!(control.has_hard_finding());

    let replacement = scan("da\u{FFFD}mage");
    assert_eq!(replacement.count(ImportFinding::ReplacementCharacter), 1);
    assert!(
        !replacement.has_hard_finding(),
        "already-damaged text is shown, not refused"
    );
}

#[test]
fn a_line_longer_than_the_ceiling_is_reported_as_one_overlong_line() {
    let long = "a".repeat(4_096);
    let too_long = format!("{long}\nsecond line\n");
    let over = format!("{}a\n", long);

    assert_eq!(scan(&too_long).count(ImportFinding::OverlongLine), 0);
    assert_eq!(scan(&over).count(ImportFinding::OverlongLine), 1);
    assert!(!scan(&over).has_hard_finding(), "a long line is soft");
}

#[test]
fn script_shapes_data_uris_and_made_up_schemes_are_all_counted() {
    let script = scan("<script src=\"x\"></script>");
    assert_eq!(script.count(ImportFinding::ScriptInjection), 2);
    assert!(script.has_hard_finding());

    let active_data_uri = scan("![x](data:text/html;base64,AAAA)");
    assert_eq!(active_data_uri.count(ImportFinding::DataUri), 1);

    let inert_data_uri = scan("![x](data:image/png;base64,AAAA)");
    assert_eq!(
        inert_data_uri.count(ImportFinding::DataUri),
        0,
        "an inert media type is not an active data URI"
    );

    assert_eq!(
        scan("javascript:alert(1)").count(ImportFinding::SuspiciousScheme),
        1
    );
    assert_eq!(
        scan("ftp://example.com/file").count(ImportFinding::SuspiciousScheme),
        1
    );
    assert_eq!(
        scan("https://example.com/page").count(ImportFinding::SuspiciousScheme),
        0,
        "http and https are the two schemes a document may link"
    );
}

#[test]
fn the_scan_is_deterministic_and_ordered() {
    let text = "a\u{200B}\u{202E}<script>x</script>javascript:1 data:text/html,x ftp://h/";
    let first = scan(text);
    let second = scan(text);

    assert_eq!(first, second, "the same text must produce the same scan");
    let findings: Vec<ImportFinding> = first.findings().map(|(found, _)| found).collect();
    let mut sorted = findings.clone();
    sorted.sort_unstable();
    assert_eq!(findings, sorted, "findings come out in declaration order");
    assert!(!first.is_clean());
}

#[test]
fn clean_text_has_no_findings_at_all() {
    let findings = scan("第一章，风从北边来。\n“走吧。”他说。\n");

    assert!(findings.is_clean());
    assert_eq!(findings.total(), 0);
    assert!(!findings.has_hard_finding());
    assert_eq!(findings.findings().count(), 0);
    assert_eq!(findings.first_rejected(&ImportFinding::HARD), None);
}

// ---------------------------------------------------------------------------------------------
// Chunking: byte conservation and line boundaries
// ---------------------------------------------------------------------------------------------

#[test]
fn two_hundred_kibibytes_chunk_back_to_the_exact_original_bytes() {
    let mut text = String::new();
    let line = "line: the quick brown fox jumps over the lazy dog, and again.\n";
    while text.len() < 200 * 1024 {
        text.push_str(line);
    }
    text.truncate(200 * 1024);
    let original = text.clone();

    let chunks = chunk(&original, 64 * 1024).expect("200 KiB chunks at 64 KiB");

    assert_eq!(chunks.len(), 4, "204800 bytes at 64 KiB is four chunks");
    let mut rebuilt = String::new();
    for piece in &chunks {
        assert!(
            piece.byte_len() <= 64 * 1024,
            "chunk {} is {} bytes",
            piece.id,
            piece.byte_len()
        );
        rebuilt.push_str(&piece.text);
    }
    assert_eq!(rebuilt, original, "chunks must concatenate byte for byte");
    assert_eq!(
        rebuilt.as_bytes(),
        original.as_bytes(),
        "and byte for byte, not merely character for character"
    );
    let total: usize = chunks.iter().map(Chunk::byte_len).sum();
    assert_eq!(total, original.len());
}

#[test]
fn chunk_ids_are_zero_based_and_contiguous() {
    let text = "a\n".repeat(1000);

    let chunks = chunk(&text, 256).expect("chunks at the minimum size");

    assert!(chunks.len() > 1);
    for (index, piece) in chunks.iter().enumerate() {
        assert_eq!(piece.id, ChunkId::new(index as u32));
        assert_eq!(piece.id.get(), index as u32);
    }
}

#[test]
fn chunking_prefers_line_boundaries_so_no_line_is_split_needlessly() {
    let lines = "0123456789\n".repeat(30);

    let chunks = chunk(&lines, 256).expect("chunks at 256 bytes");

    assert!(chunks.len() > 1);
    for piece in &chunks {
        assert!(
            piece.text.ends_with('\n'),
            "chunk {} should end on a line boundary, got {:?}",
            piece.id,
            &piece.text[piece.text.len().saturating_sub(8)..]
        );
    }
}

#[test]
fn a_single_over_long_line_is_split_on_character_boundaries_never_inside_one() {
    let long_line = "中".repeat(400); // 1200 bytes, one line, no newline

    let chunks = chunk(&long_line, 256).expect("an over-long line is still importable");

    assert!(chunks.len() > 1);
    let mut rebuilt = String::new();
    for piece in &chunks {
        assert!(
            piece.byte_len() <= 256,
            "chunk {} is over the limit",
            piece.id
        );
        assert_eq!(
            piece.text.chars().count(),
            piece.byte_len() / 3,
            "a 3-byte character must never be split across chunks"
        );
        rebuilt.push_str(&piece.text);
    }
    assert_eq!(rebuilt, long_line);
}

#[test]
fn chunk_limits_are_enforced_at_both_ends() {
    let text = "hello\n";

    let too_small = chunk(text, MIN_CHUNK_BYTES - 1).expect_err("under the minimum");
    assert_eq!(too_small.code(), ImportErrorCode::ChunkLimitTooSmall);

    let too_large = chunk(text, MAX_CHUNK_BYTES + 1).expect_err("over the maximum");
    assert_eq!(too_large.code(), ImportErrorCode::ChunkLimitTooLarge);

    assert!(chunk(text, MIN_CHUNK_BYTES).is_ok());
    assert!(chunk(text, MAX_CHUNK_BYTES).is_ok());
}

#[test]
fn an_empty_document_yields_no_chunks_and_a_newline_only_document_yields_one() {
    assert_eq!(
        chunk("", DEFAULT)
            .expect("empty text chunks trivially")
            .len(),
        0
    );
    let newline = chunk("\n", DEFAULT).expect("a lone newline chunks");
    assert_eq!(newline.len(), 1);
    assert_eq!(newline[0].text, "\n");
}

/// A chunk size every test here can use: the default, spelled once.
const DEFAULT: usize = agent_runtime::DEFAULT_CHUNK_BYTES;

#[test]
fn the_chunk_ceiling_is_a_real_bound_not_a_suggestion() {
    // MAX_CHUNKS chunks of MIN_CHUNK_BYTES bytes is the smallest volume that exceeds the ceiling;
    // asking for exactly that many lines must still succeed, so the bound is not off by one.
    let line = "x".repeat(MIN_CHUNK_BYTES - 1) + "\n";
    let text = line.repeat(MAX_CHUNKS);

    let chunks = chunk(&text, MIN_CHUNK_BYTES).expect("exactly MAX_CHUNKS chunks is allowed");
    assert_eq!(chunks.len(), MAX_CHUNKS);
}

#[test]
fn the_chunk_ceiling_refuses_the_chunk_after_the_last_one() {
    // The bound is only half a guarantee unless the other side is real: one chunk past the
    // ceiling must be refused with its own closed code, not silently dropped.
    let line = "x".repeat(MIN_CHUNK_BYTES - 1) + "\n";
    let text = line.repeat(MAX_CHUNKS + 1);

    let error =
        chunk(&text, MIN_CHUNK_BYTES).expect_err("one chunk past the ceiling must be refused");
    assert_eq!(error.code(), ImportErrorCode::TooManyChunks);
    assert_eq!(error.code().as_str(), "import_too_many_chunks");
}

// ---------------------------------------------------------------------------------------------
// Partial failure
// ---------------------------------------------------------------------------------------------

#[test]
fn one_bad_chunk_does_not_lose_the_rest_of_the_document() {
    let policy = ImportPolicy::new(512).expect("512 is a legal chunk size");
    let mut text = String::new();
    for index in 0..8 {
        text.push_str(&format!(
            "clean line {index} with enough words to fill a chunk.\n"
        ));
    }
    text.push_str("<script>alert('injected')</script>\n");
    for index in 0..8 {
        text.push_str(&format!(
            "clean tail {index} with enough words to fill a chunk.\n"
        ));
    }

    let report = import(text.as_bytes(), &policy).expect("the document decodes and chunks");

    assert!(!report.is_complete(), "one chunk must have been refused");
    assert!(!report.accepted.is_empty(), "the clean chunks survive");
    assert!(!report.failed.is_empty(), "the script chunk is reported");
    assert_eq!(report.encoding, TextEncoding::Utf8);
    assert_eq!(report.total_bytes, text.len());
    assert_eq!(
        report.first_failure(),
        Some(ImportErrorCode::RejectedContent)
    );

    let failed = report.failed[0].1.code();
    assert_eq!(failed, ImportErrorCode::RejectedContent);
    assert_eq!(failed.as_str(), "import_rejected_content");

    let mut accepted_ids: Vec<u32> = report.accepted.iter().map(|piece| piece.id.get()).collect();
    accepted_ids.sort_unstable();
    let mut failed_ids: Vec<u32> = report.failed_ids().map(ChunkId::get).collect();
    failed_ids.sort_unstable();
    assert!(
        accepted_ids.iter().all(|id| !failed_ids.contains(id)),
        "a chunk is either accepted or failed, never both"
    );
    let mut all: Vec<u32> = accepted_ids
        .iter()
        .chain(failed_ids.iter())
        .copied()
        .collect();
    all.sort_unstable();
    for (index, id) in all.iter().enumerate() {
        assert_eq!(
            *id, index as u32,
            "every chunk id is accounted for exactly once"
        );
    }
    assert_eq!(report.accepted_bytes(), report.accepted_text().len());
}

#[test]
fn a_complete_import_reproduces_the_decoded_text_and_reports_its_encoding() {
    let policy = ImportPolicy::default();
    let text = "第一章\n风从北边来。\n";
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(text.as_bytes());

    let report = import(&bytes, &policy).expect("the BOM-marked document imports");

    assert!(report.is_complete());
    assert_eq!(report.encoding, TextEncoding::Utf8Bom);
    assert_eq!(report.accepted_text(), text);
    assert_eq!(report.accepted_bytes(), text.len());
    assert_eq!(report.total_bytes, bytes.len());
    assert_eq!(report.failed_ids().count(), 0);
    assert_eq!(report.first_failure(), None);
}

#[test]
fn the_default_policy_accepts_soft_findings_and_refuses_hard_ones() {
    let policy = ImportPolicy::default();

    let soft = import("zero\u{200B}width\n".as_bytes(), &policy).expect("soft findings import");
    assert!(
        soft.is_complete(),
        "a zero-width space is reported, not refused"
    );

    let hard = import("bidi\u{202E}text\n".as_bytes(), &policy).expect("the document still chunks");
    assert!(!hard.is_complete(), "a bidi override is refused by default");
    assert_eq!(hard.first_failure(), Some(ImportErrorCode::RejectedContent));
    assert!(
        hard.failed[0].1.detail().contains("import_bidi_control"),
        "the refusal names the finding, got {:?}",
        hard.failed[0].1.detail()
    );
}

#[test]
fn a_stricter_policy_can_refuse_the_soft_findings_too() {
    let strict = ImportPolicy::default().with_reject(ImportFinding::ALL);

    let report = import("zero\u{200B}width\n".as_bytes(), &strict).expect("still chunks");

    assert!(
        !report.is_complete(),
        "the strict policy refuses zero width"
    );
    assert_eq!(
        report.first_failure(),
        Some(ImportErrorCode::RejectedContent)
    );
}

#[test]
fn the_rejection_list_is_sorted_and_deduplicated_so_policies_compare_equal() {
    let first = ImportPolicy::default().with_reject([
        ImportFinding::ZeroWidth,
        ImportFinding::BidiControl,
        ImportFinding::ZeroWidth,
    ]);
    let second =
        ImportPolicy::default().with_reject([ImportFinding::BidiControl, ImportFinding::ZeroWidth]);

    assert_eq!(first, second);
    assert_eq!(
        first.rejects(),
        &[ImportFinding::ZeroWidth, ImportFinding::BidiControl]
    );
    assert_eq!(ImportPolicy::default().rejects(), ImportFinding::HARD);
}

// ---------------------------------------------------------------------------------------------
// Closed code tables
// ---------------------------------------------------------------------------------------------

#[test]
fn the_import_error_codes_are_closed_and_stable() {
    assert_eq!(ImportErrorCode::ALL.len(), 9);
    let mut spellings = BTreeSet::new();
    for code in ImportErrorCode::ALL {
        let spelling = code.as_str();
        assert!(
            spelling
                .chars()
                .all(|character| character.is_ascii_lowercase()
                    || character.is_ascii_digit()
                    || character == '_'),
            "{spelling} must be lowercase ASCII with underscores"
        );
        assert!(spellings.insert(spelling), "{spelling} is used twice");
    }
    assert_eq!(
        spellings,
        [
            "import_too_large",
            "import_unsupported_encoding",
            "import_invalid_encoding",
            "import_invalid_utf8",
            "import_invalid_utf16",
            "import_chunk_limit_too_small",
            "import_chunk_limit_too_large",
            "import_too_many_chunks",
            "import_rejected_content",
        ]
        .into_iter()
        .collect::<BTreeSet<_>>()
    );

    // Only the decoding stage aborts an import; a rejected chunk does not.
    assert!(ImportErrorCode::InvalidUtf8.is_decoding_failure());
    assert!(ImportErrorCode::UnsupportedEncoding.is_decoding_failure());
    assert!(!ImportErrorCode::RejectedContent.is_decoding_failure());
    assert!(!ImportErrorCode::TooManyChunks.is_decoding_failure());
}

#[test]
fn the_encoding_names_are_closed_and_stable() {
    assert_eq!(TextEncoding::ALL.len(), 4);
    assert_eq!(
        TextEncoding::ALL.map(TextEncoding::as_str),
        ["utf-8", "utf-8-bom", "utf-16le-bom", "utf-16be-bom"]
    );
    assert!(!TextEncoding::Utf8.had_bom());
    assert!(TextEncoding::Utf8Bom.had_bom());
    assert!(TextEncoding::Utf16Le.had_bom());
    assert!(TextEncoding::Utf16Be.had_bom());

    assert_eq!(DetectedEncoding::ALL.len(), 6);
    assert_eq!(
        DetectedEncoding::ALL.map(DetectedEncoding::as_str),
        [
            "utf-8",
            "utf-8-bom",
            "utf-16le-bom",
            "utf-16be-bom",
            "gb18030-heuristic",
            "unknown",
        ]
    );
    assert_eq!(DetectedEncoding::Utf8.supported(), Some(TextEncoding::Utf8));
    assert_eq!(DetectedEncoding::Unknown.supported(), None);
}

/// Assert a scan reports at least one hard finding, with a readable message when it does not.
fn assert_with_hard_finding(findings: &agent_runtime::ImportScan) {
    assert!(
        findings.has_hard_finding(),
        "expected a hard finding, got {:?}",
        findings.findings().collect::<Vec<_>>()
    );
}
