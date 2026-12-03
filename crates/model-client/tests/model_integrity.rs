//! [`model_client::integrity`] 的测试 —— CAP-111 中负责文件校验的那一半。
//!
//! 这里的每个 fixture 都是本测试自己在 `std::env::temp_dir()` 下写入的字节：
//! 不下载任何内容，不触碰 `apps/desktop/models/` 下的任何东西，每个临时目录在
//! drop 时都会被删除。摘要都是硬编码的已知答案，而不是被测代码自己产出的值，
//! 这样即便某个 bug 改变了哈希，它也无法自洽地蒙混过关。
//!
//! 唯一读取真实模型文件的测试带有 `#[ignore]`，其路径取自 `WC_MODEL_FILE`；
//! 它存在的意义是让流式路径能在真实的 500 MiB GGUF 上被测量，同时又不让门禁
//! 依赖一个只存在于本机的文件。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use model_client::integrity::{
    CODE_HASH_MISMATCH, CODE_INSUFFICIENT_SPACE, CODE_INVALID_EXPECTATION, CODE_MISSING,
    CODE_NO_EXPECTATION, CODE_NOT_A_FILE, CODE_OK, CODE_READ_FAILED, CODE_SIZE_MISMATCH,
    CODE_SPACE_QUERY_FAILED, CODE_TARGET_MISSING, ExpectedModelFile, HASH_BUFFER_BYTES,
    IntegrityError, ModelFileStatus, check_disk_space, hash_file_sha256, verify_model_file,
};

/// 空输入的 SHA-256，取自 FIPS 180-4 测试向量。
const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
/// ASCII 字节 `abc` 的 SHA-256，即经典的单块测试向量。
const ABC_SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
/// 3 MiB 的 `(index % 251) as u8` 的 SHA-256，在本 crate 之外用独立的
/// `sha2` 构建算出（见 `jobs/JOB-0016-model-integrity`）。
const PATTERN_3MIB_SHA256: &str =
    "a1feacf0d812ba4d0b0e463ed45bbd583cea1de55c54693116754b30b5794745";
/// 同一模式仅 *前* 1 MiB 的 SHA-256。特意保留，
/// 是为了让“流提前停止”这种失败有个明确的名字：一个 3 MiB 的文件若哈希成
/// 这个值，就说明读取循环读了一个缓冲区之后就退出了。
const PATTERN_FIRST_1MIB_SHA256: &str =
    "631b84027d6b9e52b539c4e8373622d23032dfadc64d60af87339c9037e4f769";

/// 系统临时目录下会自动删除自身的目录。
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

    /// 写入 `bytes` 并返回路径。
    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.path(name);
        fs::write(&path, bytes).expect("the fixture can be written");
        path
    }

    /// 多缓冲区测试所使用的重复字节模式。
    fn write_pattern(&self, name: &str, len: usize) -> PathBuf {
        let bytes: Vec<u8> = (0..len).map(|index| (index % 251) as u8).collect();
        self.write(name, &bytes)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Windows 在有句柄打开时会拒绝删除目录，而独占锁的 fixture
        // 会一直保持一个句柄打开直到其作用域结束；重试几次
        // 能让清理更稳健，同时又不会掩盖真正的失败。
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

/// 唯一需要操作系统拒绝（而非文件内容错误）的失败模式：
/// 另一个句柄以独占方式持有该文件。
#[cfg(windows)]
#[test]
fn a_file_that_cannot_be_opened_is_a_read_failure() {
    use std::os::windows::fs::OpenOptionsExt;

    let scratch = Scratch::new("read-failed");
    let path = scratch.write("model.gguf", b"abc");
    // 共享模式为 0 意味着句柄存活期间其他任何一方都不得打开该文件，
    // 因此校验自己的 `File::open` 会得到 ERROR_SHARING_VIOLATION。
    let exclusive = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .expect("the exclusive lock can be taken");

    // 必须给出摘要期望才会强制打开文件：仅检查大小的做法
    // 直接从元数据作答，根本不会打开文件。
    let error = verify_model_file(&path, &ExpectedModelFile::of_size_and_sha256(3, ABC_SHA256))
        .expect_err("a file nobody else may open cannot be hashed");
    assert_eq!(error.wire_code(), CODE_READ_FAILED);
    assert!(matches!(error, IntegrityError::ReadFailed { .. }));

    drop(exclusive);
    // 锁释放后同一个检查又能成功，这证明该 fixture 的问题在于锁
    // 而不在于路径。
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

    // `u64::MAX` 放不进任何真实卷；而且与“可用空间 + 1”不同，
    // 它不会因为另一个进程在两次调用之间删掉一个文件就恰好放得下，
    // 否则会让这个测试在繁忙的机器上变得不稳定。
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
    // 逐字固定：`app-api` 会把这些映射成诊断码，因此改动其中
    // 任何一个都属于破坏契约，绝不能无意中发生。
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

    // 同样的码必须由值本身产出，而不只是被声明。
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

/// 针对真实模型文件的一次实测，按需运行：
///
/// ```text
/// $env:WC_MODEL_FILE = '<legacy-repo>\apps\desktop\models\...\model.gguf'
/// cargo test -p model-client --test model_integrity -- --ignored --nocapture
/// ```
///
/// 它只报告而不断言某个具体摘要，因为本仓库并不拥有的模型，
/// 其摘要不是测试所能知道的。
#[test]
#[ignore = "reads a real model file named by WC_MODEL_FILE, which CI does not have"]
fn a_real_model_file_can_be_hashed_and_measured() {
    let Some(raw) = std::env::var_os("WC_MODEL_FILE") else {
        panic!("set WC_MODEL_FILE to the path of a real .gguf to run this measurement");
    };
    let path = Path::new(&raw);

    let digest = hash_file_sha256(path).expect("a real model file can be hashed");

    // 经过哈希器的字节数必须等于文件实际的字节数：
    // 否则一个在第一个缓冲区就停下的流会产出一个格式完美、
    // 却只覆盖了文件一部分字节的摘要。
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

    // 同一个文件，用它刚刚产出的摘要去校验，结果应为 ok。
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
