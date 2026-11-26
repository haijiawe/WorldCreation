//! Tests for [`model_client::integrity`] — the CAP-111 file-verification half.
//!
//! Every fixture here is bytes this test wrote itself under
//! `std::env::temp_dir()`: nothing is downloaded, nothing under
//! `apps/desktop/models/` is touched, and each scratch directory is removed on
//! drop. The digests are hardcoded known answers rather than values the code
//! under test produced, so a bug that changes the hash cannot agree with itself
//! and pass.
//!
//! The one test that reads a real model file is `#[ignore]`d and takes its path
//! from `WC_MODEL_FILE`; it exists so the streaming path can be measured on a
//! real 500 MiB GGUF without making the gate depend on a file that only exists
//! on this machine.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use model_client::integrity::{
    CODE_HASH_MISMATCH, CODE_INSUFFICIENT_SPACE, CODE_INVALID_EXPECTATION, CODE_MISSING,
    CODE_NO_EXPECTATION, CODE_NOT_A_FILE, CODE_OK, CODE_READ_FAILED, CODE_SIZE_MISMATCH,
    CODE_SPACE_QUERY_FAILED, CODE_TARGET_MISSING, ExpectedModelFile, HASH_BUFFER_BYTES,
    IntegrityError, ModelFileStatus, check_disk_space, hash_file_sha256, verify_model_file,
};

/// SHA-256 of the empty input, from FIPS 180-4 test vectors.
const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
/// SHA-256 of the ASCII bytes `abc`, the classic one-block vector.
const ABC_SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
/// SHA-256 of 3 MiB of `(index % 251) as u8`, computed outside this crate with
/// an independent `sha2` build (see `jobs/JOB-0016-model-integrity`).
const PATTERN_3MIB_SHA256: &str =
    "a1feacf0d812ba4d0b0e463ed45bbd583cea1de55c54693116754b30b5794745";
/// SHA-256 of only the *first* 1 MiB of that same pattern. Deliberately present
/// so the "the stream stopped early" failure has a name: a 3 MiB file hashing to
/// this value means the read loop quit after one buffer.
const PATTERN_FIRST_1MIB_SHA256: &str =
    "631b84027d6b9e52b539c4e8373622d23032dfadc64d60af87339c9037e4f769";

/// A directory under the system temp dir that removes itself.
struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let unique = format!(
            "wc-model-integrity-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let dir = std::env::temp_dir().join(unique);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("the scratch directory can be created");
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// Writes `bytes` and returns the path.
    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.path(name);
        fs::write(&path, bytes).expect("the fixture can be written");
        path
    }

    /// The repeating byte pattern used for the multi-buffer tests.
    fn write_pattern(&self, name: &str, len: usize) -> PathBuf {
        let bytes: Vec<u8> = (0..len).map(|index| (index % 251) as u8).collect();
        self.write(name, &bytes)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Windows will refuse to remove a directory while a handle is open, and
        // the exclusive-lock fixture keeps one open until its scope ends; a few
        // retries make the cleanup robust without hiding a real failure.
        for _ in 0..5 {
            if fs::remove_dir_all(&self.dir).is_ok() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

#[test]
fn a_file_that_matches_both_expectations_is_ok() {
    let scratch = Scratch::new("ok");
    let path = scratch.write("model.gguf", b"abc");

    let report = verify_model_file(&path, &ExpectedModelFile::of_size_and_sha256(3, ABC_SHA256))
        .expect("verifying an ordinary file cannot fail");

    assert_eq!(report.status, ModelFileStatus::Ok, "3 bytes of abc match");
    assert_eq!(report.wire_code(), CODE_OK);
    assert_eq!(report.measured_size_bytes, Some(3));
    assert_eq!(report.measured_sha256.as_deref(), Some(ABC_SHA256));
    assert!(
        report.hash_elapsed.is_some(),
        "a hash that was computed must report how long it took"
    );
}

#[test]
fn a_file_that_is_not_there_is_missing_not_an_error() {
    let scratch = Scratch::new("missing");
    let path = scratch.path("absent.gguf");

    let report = verify_model_file(&path, &ExpectedModelFile::of_size(1024))
        .expect("a model that is not installed yet is not a failure of the check");

    assert_eq!(report.status, ModelFileStatus::Missing);
    assert_eq!(report.wire_code(), CODE_MISSING);
    assert_eq!(report.measured_size_bytes, None);
    assert_eq!(report.measured_sha256, None);
    assert_eq!(report.hash_elapsed, None);
}

#[test]
fn a_file_of_the_wrong_length_is_a_size_mismatch_and_is_not_hashed() {
    let scratch = Scratch::new("size");
    let path = scratch.write("model.gguf", &[0_u8; 40]);

    let report = verify_model_file(
        &path,
        &ExpectedModelFile::of_size_and_sha256(41, EMPTY_SHA256),
    )
    .expect("a size mismatch is a verdict, not an error");

    assert_eq!(
        report.status,
        ModelFileStatus::SizeMismatch {
            expected_bytes: 41,
            actual_bytes: 40,
        }
    );
    assert_eq!(report.wire_code(), CODE_SIZE_MISMATCH);
    assert_eq!(report.measured_size_bytes, Some(40));
    assert_eq!(
        report.measured_sha256, None,
        "a file already known to be the wrong length must not be hashed: that is the whole \
         point of checking the cheap thing first"
    );
    assert_eq!(report.hash_elapsed, None);
}

#[test]
fn a_file_of_the_right_length_with_the_wrong_contents_is_a_hash_mismatch() {
    let scratch = Scratch::new("hash");
    let path = scratch.write("model.gguf", b"abc");

    let report = verify_model_file(
        &path,
        &ExpectedModelFile::of_size_and_sha256(3, EMPTY_SHA256),
    )
    .expect("a hash mismatch is a verdict, not an error");

    match &report.status {
        ModelFileStatus::HashMismatch {
            expected_sha256,
            actual_sha256,
        } => {
            assert_eq!(expected_sha256, EMPTY_SHA256);
            assert_eq!(
                actual_sha256, ABC_SHA256,
                "the actual digest must be the file's"
            );
        }
        other => panic!("expected a hash mismatch, got {other:?}"),
    }
    assert_eq!(report.wire_code(), CODE_HASH_MISMATCH);
    assert_eq!(report.measured_sha256.as_deref(), Some(ABC_SHA256));
}

#[test]
fn a_file_larger_than_one_read_buffer_is_hashed_completely() {
    let scratch = Scratch::new("large");
    let len = 3 * HASH_BUFFER_BYTES;
    let path = scratch.write_pattern("model.gguf", len);

    let digest = hash_file_sha256(&path).expect("a readable file can be hashed");
    assert_eq!(
        digest.sha256, PATTERN_3MIB_SHA256,
        "3 MiB must hash to the digest of all 3 MiB; hashing only the first buffer would give \
         {PATTERN_FIRST_1MIB_SHA256}"
    );
    assert_eq!(digest.size_bytes, len as u64);

    let report = verify_model_file(
        &path,
        &ExpectedModelFile::of_size_and_sha256(len as u64, PATTERN_3MIB_SHA256),
    )
    .expect("the fixture matches its own expectation");
    assert_eq!(report.status, ModelFileStatus::Ok);
    assert_eq!(report.measured_size_bytes, Some(len as u64));
}

#[test]
fn a_size_only_expectation_passes_without_hashing() {
    let scratch = Scratch::new("size-only");
    let path = scratch.write_pattern("model.gguf", 2048);

    let report = verify_model_file(&path, &ExpectedModelFile::of_size(2048))
        .expect("a size-only check cannot fail on a file of that size");

    assert_eq!(report.status, ModelFileStatus::Ok);
    assert_eq!(report.wire_code(), CODE_OK);
    assert_eq!(report.measured_sha256, None);
    assert_eq!(report.hash_elapsed, None);
}

#[test]
fn a_digest_only_expectation_does_not_compare_the_length() {
    let scratch = Scratch::new("hash-only");
    let path = scratch.write("model.gguf", b"abc");

    let report = verify_model_file(&path, &ExpectedModelFile::of_sha256(ABC_SHA256))
        .expect("a digest-only check is answerable");

    assert_eq!(report.status, ModelFileStatus::Ok);
    assert_eq!(report.measured_size_bytes, Some(3));
}

#[test]
fn an_uppercase_digest_with_whitespace_is_accepted() {
    let scratch = Scratch::new("uppercase");
    let path = scratch.write("model.gguf", b"abc");

    let shouted = format!("  {}\n", ABC_SHA256.to_ascii_uppercase());
    let report = verify_model_file(&path, &ExpectedModelFile::of_sha256(shouted))
        .expect("an uppercase digest is still a digest");

    assert_eq!(report.status, ModelFileStatus::Ok);
    assert_eq!(report.measured_sha256.as_deref(), Some(ABC_SHA256));
}

#[test]
fn an_expectation_of_nothing_is_refused() {
    let scratch = Scratch::new("no-expectation");
    let path = scratch.write("model.gguf", b"abc");

    let error = verify_model_file(&path, &ExpectedModelFile::new())
        .expect_err("a check that cannot fail is not a check");

    assert_eq!(error.wire_code(), CODE_NO_EXPECTATION);
    assert!(matches!(error, IntegrityError::NoExpectation { .. }));
}

#[test]
fn a_malformed_digest_is_refused_before_the_file_is_touched() {
    let scratch = Scratch::new("bad-digest");
    let path = scratch.write("model.gguf", b"abc");

    let not_hex = "z".repeat(64);
    let too_short = "a".repeat(63);
    for malformed in ["", "abc", not_hex.as_str(), too_short.as_str()] {
        let error = verify_model_file(&path, &ExpectedModelFile::of_sha256(malformed))
            .expect_err("a malformed expectation must be refused");
        assert_eq!(error.wire_code(), CODE_INVALID_EXPECTATION);
    }
}

#[test]
fn a_directory_is_not_a_model_file() {
    let scratch = Scratch::new("directory");
    let path = scratch.path("not-a-model");
    fs::create_dir(&path).expect("the directory fixture can be created");

    let error = verify_model_file(&path, &ExpectedModelFile::of_size(0))
        .expect_err("a directory cannot be a model");
    assert_eq!(error.wire_code(), CODE_NOT_A_FILE);
    assert!(matches!(error, IntegrityError::NotAFile { .. }));

    let hash_error = hash_file_sha256(&path).expect_err("a directory cannot be hashed");
    assert_eq!(hash_error.wire_code(), CODE_NOT_A_FILE);
}

/// The one failure mode that needs an operating-system refusal rather than a
/// wrong file: another handle holding the file exclusively.
#[cfg(windows)]
#[test]
fn a_file_that_cannot_be_opened_is_a_read_failure() {
    use std::os::windows::fs::OpenOptionsExt;

    let scratch = Scratch::new("read-failed");
    let path = scratch.write("model.gguf", b"abc");
    // Share mode 0 means nobody else may open this file while the handle lives,
    // so the verification's own `File::open` gets ERROR_SHARING_VIOLATION.
    let exclusive = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .expect("the exclusive lock can be taken");

    // A digest expectation is required to force the open: a size-only check
    // answers from metadata and never opens the file at all.
    let error = verify_model_file(&path, &ExpectedModelFile::of_size_and_sha256(3, ABC_SHA256))
        .expect_err("a file nobody else may open cannot be hashed");
    assert_eq!(error.wire_code(), CODE_READ_FAILED);
    assert!(matches!(error, IntegrityError::ReadFailed { .. }));

    drop(exclusive);
    // And with the lock gone the same check succeeds, which proves the fixture
    // was about the lock and not about the path.
    let report = verify_model_file(&path, &ExpectedModelFile::of_size_and_sha256(3, ABC_SHA256))
        .expect("the file is readable again");
    assert!(report.is_ok());
}

#[test]
fn a_directory_with_room_reports_enough_space() {
    let scratch = Scratch::new("space-enough");

    let report = check_disk_space(&scratch.dir, 1).expect("the temp dir exists and is queryable");

    assert!(report.enough(), "one byte fits in any writable temp dir");
    assert_eq!(report.wire_code(), CODE_OK);
    assert_eq!(report.required_bytes, 1);
    assert_eq!(report.shortfall_bytes(), 0);
    assert!(
        report.available_bytes <= report.total_bytes,
        "available {} must not exceed the volume's {} bytes",
        report.available_bytes,
        report.total_bytes
    );
}

#[test]
fn a_directory_without_room_reports_the_shortfall() {
    let scratch = Scratch::new("space-short");

    // `u64::MAX` cannot fit on any real volume, and — unlike "available + 1" —
    // it cannot be made to fit by another process deleting a file between two
    // calls, which would make this test flaky on a busy machine.
    let report = check_disk_space(&scratch.dir, u64::MAX).expect("the temp dir is queryable");

    assert!(
        !report.enough(),
        "{} bytes cannot fit in {}",
        report.required_bytes,
        report.available_bytes
    );
    assert_eq!(report.wire_code(), CODE_INSUFFICIENT_SPACE);
    assert_eq!(report.required_bytes, u64::MAX);
    assert_eq!(
        report.shortfall_bytes(),
        u64::MAX - report.available_bytes,
        "the shortfall must be exactly what is missing"
    );
    assert!(
        report.shortfall_bytes() >= 1024,
        "the shortfall must be reported, got {}",
        report.shortfall_bytes()
    );
}

#[test]
fn a_missing_directory_cannot_be_checked_for_space() {
    let scratch = Scratch::new("space-missing");
    let absent = scratch.path("not-created");

    let error = check_disk_space(&absent, 1024)
        .expect_err("there is no volume to ask about a directory that does not exist");

    assert_eq!(error.wire_code(), CODE_TARGET_MISSING);
    assert!(matches!(error, IntegrityError::TargetMissing { .. }));
}

#[test]
fn the_wire_codes_are_stable() {
    // Pinned literally: `app-api` maps these onto diagnostic codes, so changing
    // one is a contract break and must not happen by accident.
    assert_eq!(CODE_OK, "ok");
    assert_eq!(CODE_MISSING, "missing");
    assert_eq!(CODE_SIZE_MISMATCH, "size_mismatch");
    assert_eq!(CODE_HASH_MISMATCH, "hash_mismatch");
    assert_eq!(CODE_NO_EXPECTATION, "no_expectation");
    assert_eq!(CODE_INVALID_EXPECTATION, "invalid_expectation");
    assert_eq!(CODE_NOT_A_FILE, "not_a_file");
    assert_eq!(CODE_READ_FAILED, "read_failed");
    assert_eq!(CODE_TARGET_MISSING, "target_missing");
    assert_eq!(
        CODE_SPACE_QUERY_FAILED, "space_query_failed",
        "a volume that refuses to answer must be distinguishable from one with no room"
    );
    assert_eq!(CODE_INSUFFICIENT_SPACE, "insufficient_space");

    // The same codes must come out of the values, not only be declared.
    assert_eq!(ModelFileStatus::Ok.wire_code(), CODE_OK);
    assert_eq!(ModelFileStatus::Missing.wire_code(), CODE_MISSING);
    assert_eq!(
        ModelFileStatus::SizeMismatch {
            expected_bytes: 1,
            actual_bytes: 2,
        }
        .wire_code(),
        CODE_SIZE_MISMATCH
    );
    assert_eq!(
        ModelFileStatus::HashMismatch {
            expected_sha256: EMPTY_SHA256.to_owned(),
            actual_sha256: ABC_SHA256.to_owned(),
        }
        .wire_code(),
        CODE_HASH_MISMATCH
    );
}

/// A real measurement against a real model file, run on demand:
///
/// ```text
/// $env:WC_MODEL_FILE = 'D:\NPC\apps\desktop\models\...\model.gguf'
/// cargo test -p model-client --test model_integrity -- --ignored --nocapture
/// ```
///
/// It reports rather than asserts a specific digest, because the digest of a
/// model this repository does not own is not something a test can know.
#[test]
#[ignore = "reads a real model file named by WC_MODEL_FILE, which CI does not have"]
fn a_real_model_file_can_be_hashed_and_measured() {
    let Some(raw) = std::env::var_os("WC_MODEL_FILE") else {
        panic!("set WC_MODEL_FILE to the path of a real .gguf to run this measurement");
    };
    let path = Path::new(&raw);

    let digest = hash_file_sha256(path).expect("a real model file can be hashed");

    // The number of bytes that went through the hasher must be the number of
    // bytes the file actually has: a stream that stopped at its first buffer
    // would otherwise produce a perfectly well-formed digest of the wrong
    // amount of the file.
    let on_disk = std::fs::metadata(path)
        .expect("the file can be stat'ed")
        .len();
    assert_eq!(
        digest.size_bytes, on_disk,
        "the digest covered {} of the file's {on_disk} bytes, so the stream stopped early",
        digest.size_bytes
    );
    assert_eq!(
        digest.sha256.len(),
        64,
        "a sha256 is 64 hex digits, got {:?}",
        digest.sha256
    );
    assert!(digest.size_bytes > 0, "a model file is not empty");
    println!(
        "MODEL-FILE path={} size_bytes={} elapsed_ms={} sha256={}",
        path.display(),
        digest.size_bytes,
        digest.elapsed.as_millis(),
        digest.sha256
    );

    // And the same file, verified against the digest it just produced, is ok.
    let report = verify_model_file(
        path,
        &ExpectedModelFile::of_size_and_sha256(digest.size_bytes, digest.sha256.clone()),
    )
    .expect("the file can be verified");
    assert!(report.is_ok(), "a file matches its own digest");
    println!(
        "MODEL-FILE verify_ms={}",
        report
            .hash_elapsed
            .map(|elapsed| elapsed.as_millis())
            .unwrap_or(0)
    );
}
