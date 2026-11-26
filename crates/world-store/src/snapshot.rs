//! The snapshot file: container bytes, atomic write, and verified read.
//!
//! Layout (`docs/10-performance-budgets-and-transport.md` §2.3):
//!
//! ```text
//! magic("WCSNAP\0\0") | format_version(u16) | codec(u8) | schema_version(u32)
//! | payload_hash(32) | payload_len(u64) | payload
//! ```
//!
//! Format v1 stores the payload uncompressed, so the file is exactly the 55-byte header plus
//! `payload_len` bytes. `payload_hash` is blake3 over the uncompressed payload, so the encoding is
//! not part of content identity: if a future codec ever compresses the payload, two encodings of
//! the same world state would still hash equal, which is what SQLite pointers and determinism
//! checks compare (`docs/05` §9.2, `docs/10` §2.3).
//!
//! # Write protocol (`docs/10` §2.3, §7)
//!
//! 1. serialise the container into memory, with the header derived from the payload;
//! 2. write a uniquely named temporary file **in the same directory** as the target
//!    (same volume, so the replace is a rename rather than a copy);
//! 3. `flush` + `sync_all` so the bytes are durable before anything points at them;
//! 4. re-open and re-verify the temporary file (magic, versions, length, hash) — a file that
//!    cannot be read back is never allowed to become the committed snapshot;
//! 5. atomically replace the target, retrying bounded times on retryable sharing/lock failures;
//! 6. re-read the target and verify its hash, then report [`SnapshotCommit`].
//!
//! The previous generation is never deleted first: it stays the committed file until step 5
//! succeeds, and a failure anywhere before that leaves it untouched, so "save failed" can never
//! mean "the last good snapshot is gone".
//!
//! # Platform note
//!
//! `std::fs::rename` on Windows is `MoveFileExW` with `MOVEFILE_REPLACE_EXISTING` — the documented
//! *fallback* in `docs/10` §7. The primary `ReplaceFileW` path needs `windows-sys` and `unsafe`,
//! which this crate forbids, so v1 uses the fallback; see `README.md` for the trade-off.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use serde::de::DeserializeOwned;

use crate::codec::{Codec, CodecError};
use crate::error::{Field, IoFailure, SnapshotError};
use crate::header::{HEADER_LEN, SnapshotHeader, decode_header};

/// Payload schema versions this build writes and reads.
///
/// A schema change is a migration (`docs/10` §2.4): bump the version, keep the old reader or add a
/// migrator, and prove `N → N+1` round-trips before shipping. Never reuse a number.
///
/// Only the current one is listed. `1` was the layout before `world-sim`'s `Society.intents`
/// (JOB-0005); the current reader would misparse those bytes, so the container refuses
/// them at the header instead of letting a decode produce plausible garbage. `6` was the
/// layout before `Narrative.archived_through`/`archive_digest` (JOB-0073), refused for the
/// same reason: a snapshot that does not say how far the log was archived cannot be read as
/// one whose log is complete.
///
/// `7` was the layout before CAP-044 gave each being a wallet (`Economy::purses`) and each
/// market a charter tick (`Market::chartered_at`); refused for the same reason as the others —
/// a snapshot whose money is only in the treasury is not the same world as one where every
/// being can hold coin, and reading it as `8` would silently mint purses.
///
/// `8` was the layout before every event carried the place it happened at (JOB-0087,
/// `Narrative.events` gained `EventEnvelope.place`); refused for the same reason as the
/// others — an event log that cannot say where something happened is not the same log as one
/// that can, and reading the old bytes as `9` would shift every field after `caused_by`.
///
/// `17` was the layout before `WorldState` gained `rules` (JOB-0114, `WorldRules`), and it is
/// refused for the same reason as the rest: a world whose day length, hunger thresholds and
/// tax rate are implicit in the code that happens to be running is not the same world as one
/// that carries them, and reading the old bytes as `18` would shift the field after `material`.
///
/// `18` was the layout before `Vehicle` gained `in_transit` (JOB-0116, `Option<Transit>`), and it
/// is refused for the same reason as the rest: a world where a cart crosses a region in the same
/// tick is not the same world as one where the road takes days, and reading the old bytes as `19`
/// would decode every vehicle as permanently parked.
///
/// `21` 是 `WorldState` 追加 `hydro`（R4，水文段：10 km² 流域的网格常数、产流系数与
/// 1,000 格土壤含水量）之前的布局，照例拒绝：一个水只存在于代码里、跑完就丢的世界不是
/// 同一个世界，而按 `22` 去读 `21` 的字节会把 `hydro` 的长度前缀吃成后面字段的值。
///
/// `22` 是 `WorldMeta` 追加 `calibration_digest`（R5a，这个世界用的是哪一套水文校准数据）
/// 之前的布局，照例拒绝：一个不记自己用哪套校准参数的世界，重放时只能拿**当前**常数去解释
/// 它，而「参数包变更会让回放拒绝」正是这一项存在的理由。按 `23` 去读 `22` 的字节，会把
/// 摘要的 32 字节读成紧随其后的字段。
///
/// `23` 是 `WorldState` 追加 `water`（R6，供水账：水源/水厂/管网/用户四段的日账与年账）
/// 之前的布局，照例拒绝：一个取了多少水、漏了多少、有多少人没喝上水都算不出来的世界，不是
/// 同一个世界；而按 `24` 去读 `23` 的字节，会把 `water` 的长度前缀吃成后面字段的值。
///
/// `24` 是 `WaterNet` 追加 `stored_ml` / `storage_capacity_ml`（R8，跨日蓄水）之前的布局，
/// 照例拒绝：一个水账里没有水库的世界不是同一个世界——它的每一天都只能花当天降下来的雨，
/// 而按 `25` 去读 `24` 的字节会把 `stored_ml` 的长度前缀读成 `storage_capacity_ml` 的第一个数。
pub const SUPPORTED_SCHEMA_VERSIONS: &[u32] = &[25];

/// How many times the atomic replace is attempted before giving up.
const REPLACE_ATTEMPTS: u32 = 6;

/// First backoff between replace attempts, doubled per attempt (5, 10, 20, 40, 80 ms).
const REPLACE_BACKOFF_FIRST_MILLIS: u64 = 5;

/// Upper bound on a single backoff, so a pathological lock cannot stall a save for long.
const REPLACE_BACKOFF_MAX_MILLIS: u64 = 200;

/// Distinguishes temporary files created within one process.
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A verified snapshot: the header plus the (uncompressed) payload bytes.
///
/// A `Snapshot` returned by [`read_snapshot`] has already had its magic, format version, codec tag,
/// length and blake3 hash checked; nothing about it is guessed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    header: SnapshotHeader,
    payload: Vec<u8>,
}

impl Snapshot {
    /// Build a snapshot from payload bytes, deriving hash and length.
    #[must_use]
    pub fn new(payload: impl Into<Vec<u8>>, schema_version: u32, codec: Codec) -> Self {
        let payload = payload.into();
        let header = SnapshotHeader::new(codec, schema_version, &payload);
        Self { header, payload }
    }

    /// Decoded header.
    #[must_use]
    pub fn header(&self) -> &SnapshotHeader {
        &self.header
    }

    /// Container format version stored in the header.
    #[must_use]
    pub fn format_version(&self) -> u16 {
        self.header.format_version
    }

    /// Codec tag from the header.
    #[must_use]
    pub fn codec(&self) -> Codec {
        self.header.codec
    }

    /// Payload schema version from the header.
    #[must_use]
    pub fn schema_version(&self) -> u32 {
        self.header.schema_version
    }

    /// Uncompressed payload bytes.
    #[must_use]
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    /// Consume the snapshot, yielding the payload.
    #[must_use]
    pub fn into_payload(self) -> Vec<u8> {
        self.payload
    }

    /// blake3 content identity of the payload — the value SQLite pointers and replay compare.
    #[must_use]
    pub fn content_hash(&self) -> [u8; 32] {
        self.header.payload_hash
    }

    /// Content identity as lowercase hex.
    #[must_use]
    pub fn payload_hash_hex(&self) -> String {
        self.header.payload_hash_hex()
    }

    /// Decode the payload with its own codec tag.
    ///
    /// Errors are codec-level: a well-formed container whose payload does not match `T` is a
    /// programming error (wrong schema), not file corruption.
    pub fn decode_typed<T>(&self) -> Result<T, CodecError>
    where
        T: DeserializeOwned,
    {
        self.header.codec.deserialize(&self.payload)
    }

    /// Encode the container into its on-disk bytes.
    #[must_use]
    pub fn encode_file(&self) -> Vec<u8> {
        let header = self.header.encode();
        let mut bytes = Vec::with_capacity(HEADER_LEN + self.payload.len());
        bytes.extend_from_slice(&header);
        bytes.extend_from_slice(&self.payload);
        bytes
    }

    /// Parse and fully validate container bytes.
    ///
    /// Order matters for useful errors: structure first (truncation, magic, versions), then the
    /// declared length against the bytes present, then the hash. A payload that is shorter than
    /// `payload_len` is *truncation* (`Corrupt`); a payload longer than `payload_len` means the
    /// header lies (`LengthMismatch`).
    pub fn decode_file(bytes: &[u8]) -> Result<Self, SnapshotError> {
        let header = decode_header(bytes)?;
        let body = &bytes[HEADER_LEN..];
        let found = body.len() as u64;

        if found < header.payload_len {
            return Err(SnapshotError::corrupt(
                Field::File,
                format!(
                    "file truncated: header declares {} payload bytes, only {} present",
                    header.payload_len, found
                ),
            ));
        }
        if found > header.payload_len {
            return Err(SnapshotError::length_mismatch(
                Field::PayloadLen,
                header.payload_len,
                found,
            ));
        }

        let payload = body.to_vec();
        let actual = blake3::hash(&payload);
        if actual.as_bytes() != &header.payload_hash {
            return Err(SnapshotError::corrupt(
                Field::PayloadHash,
                format!(
                    "header declares {}, actual payload is {}",
                    header.payload_hash_hex(),
                    actual.to_hex()
                ),
            ));
        }

        Ok(Self { header, payload })
    }

    /// Decode only the header, without touching the payload.
    ///
    /// Used to refuse an unsupported `schema_version` before hashing a possibly gigabyte payload.
    pub fn inspect_header(bytes: &[u8]) -> Result<SnapshotHeader, SnapshotError> {
        decode_header(bytes)
    }
}

/// What a successful [`write_snapshot`] actually committed.
///
/// The caller (world-sim / the SQLite pointer transaction) records `content_hash` and
/// `schema_version`; it never needs to re-read the file to learn what it wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotCommit {
    /// Final snapshot path (the temporary file is gone by now).
    pub path: PathBuf,
    /// Container format version written.
    pub format_version: u16,
    /// Codec tag written.
    pub codec: Codec,
    /// Payload schema version written.
    pub schema_version: u32,
    /// blake3 of the uncompressed payload.
    pub content_hash: [u8; 32],
    /// Uncompressed payload length.
    pub payload_len: u64,
    /// Total bytes on disk (55-byte header + payload; v1 stores the payload uncompressed).
    pub file_len: u64,
}

impl SnapshotCommit {
    /// Content identity as lowercase hex.
    #[must_use]
    pub fn content_hash_hex(&self) -> String {
        blake3::Hash::from(self.content_hash).to_hex().to_string()
    }
}

/// Write `payload` to `path` as a snapshot, atomically and durably.
///
/// `schema_version` must be one this build can read back ([`SUPPORTED_SCHEMA_VERSIONS`]);
/// writing a schema the reader would refuse is a bug, so it is rejected here rather than finding
/// out at load time.
pub fn write_snapshot(
    path: impl AsRef<Path>,
    payload: &[u8],
    schema_version: u32,
    codec: Codec,
) -> Result<SnapshotCommit, SnapshotError> {
    write_snapshot_with(path.as_ref(), payload, schema_version, codec, &StdRename)
}

/// Read and fully verify the snapshot at `path`.
///
/// Accepts only [`SUPPORTED_SCHEMA_VERSIONS`]; use [`read_snapshot_with_schemas`] when a migrator
/// is in play.
pub fn read_snapshot(path: impl AsRef<Path>) -> Result<Snapshot, SnapshotError> {
    read_snapshot_with_schemas(path.as_ref(), SUPPORTED_SCHEMA_VERSIONS)
}

/// Read and verify a snapshot, accepting an explicit set of payload schema versions.
///
/// This is the seam for `N → N+1` migration: a migrator reads the old schema with
/// `read_snapshot_with_schemas(path, &[old])`, converts the value, and writes the new schema.
/// The hash and length checks are identical regardless of the accepted versions.
pub fn read_snapshot_with_schemas(
    path: impl AsRef<Path>,
    supported_schema_versions: &[u32],
) -> Result<Snapshot, SnapshotError> {
    let path = path.as_ref();
    let bytes = read_all(path, "read snapshot")?;

    // Refuse an unknown schema before hashing: a 1 GiB payload of an unknown schema is not worth
    // reading past the header to learn that we cannot interpret it.
    let header = Snapshot::inspect_header(&bytes)?;
    check_schema_version(header.schema_version, supported_schema_versions)?;

    Snapshot::decode_file(&bytes)
}

/// The replacement step of the atomic write, injectable for failure tests.
///
/// Production code uses [`StdRename`]; tests use a counter that injects Windows sharing violations
/// to prove the retry loop and the error classification without depending on timing luck.
trait ReplaceFile {
    fn replace(&self, temp: &Path, target: &Path) -> io::Result<()>;
}

/// `std::fs::rename` — on Windows `MoveFileExW(MOVEFILE_REPLACE_EXISTING)`.
struct StdRename;

impl ReplaceFile for StdRename {
    fn replace(&self, temp: &Path, target: &Path) -> io::Result<()> {
        fs::rename(temp, target)
    }
}

fn write_snapshot_with(
    path: &Path,
    payload: &[u8],
    schema_version: u32,
    codec: Codec,
    replacer: &dyn ReplaceFile,
) -> Result<SnapshotCommit, SnapshotError> {
    check_schema_version(schema_version, SUPPORTED_SCHEMA_VERSIONS)?;

    let file_name = path.file_name().ok_or_else(|| {
        SnapshotError::corrupt(
            Field::File,
            format!("snapshot path {} has no file name", path.display()),
        )
    })?;
    // Empty parent means "current directory"; `Path::new("")` would make `join` produce a
    // relative-only name, which is what we want, but be explicit about it.
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };

    let snapshot = Snapshot::new(payload, schema_version, codec);
    let bytes = snapshot.encode_file();

    let temp_path = temp_path_for(parent, file_name);

    // Steps 2-3: create, write, flush, fsync. Any failure here leaves the target untouched.
    write_all_synced(&temp_path, &bytes).inspect_err(|_| {
        // Best effort: a stale temp file is noise, not a correctness problem.
        let _ = fs::remove_file(&temp_path);
    })?;

    // Step 4: prove the bytes on disk are the bytes we meant to commit.
    verify_file(&temp_path, &snapshot, "verify temporary snapshot file").inspect_err(|_| {
        let _ = fs::remove_file(&temp_path);
    })?;

    // Step 5: atomic replace, retrying only classified-retryable failures.
    replace_with_retry(replacer, &temp_path, path)?;

    // Step 6: the committed file must read back to the same content identity.
    let committed = verify_file(path, &snapshot, "verify committed snapshot file")?;

    Ok(SnapshotCommit {
        path: path.to_path_buf(),
        format_version: snapshot.format_version(),
        codec: snapshot.codec(),
        schema_version: snapshot.schema_version(),
        content_hash: snapshot.content_hash(),
        payload_len: snapshot.header().payload_len,
        file_len: committed as u64,
    })
}

/// Re-read `path` and require it to be byte-identical in content identity to `expected`.
///
/// Returns the file length, so the caller can report what actually landed on disk.
fn verify_file(
    path: &Path,
    expected: &Snapshot,
    operation: &'static str,
) -> Result<usize, SnapshotError> {
    let bytes = read_all(path, operation)?;
    let actual = Snapshot::decode_file(&bytes)
        .map_err(|error| SnapshotError::corrupt(Field::File, format!("{operation}: {error}")))?;
    if actual.header.payload_hash != expected.header.payload_hash {
        return Err(SnapshotError::corrupt(
            Field::PayloadHash,
            format!(
                "{operation}: expected {}, found {}",
                expected.header.payload_hash_hex(),
                actual.header.payload_hash_hex()
            ),
        ));
    }
    if actual.payload != expected.payload {
        return Err(SnapshotError::corrupt(
            Field::Payload,
            format!(
                "{operation}: payload bytes differ despite matching length {}",
                expected.payload.len()
            ),
        ));
    }
    Ok(bytes.len())
}

fn write_all_synced(path: &Path, bytes: &[u8]) -> Result<(), SnapshotError> {
    let mut file = File::create(path).map_err(|e| io_failure("create temporary file", path, e))?;
    file.write_all(bytes)
        .map_err(|e| io_failure("write temporary file", path, e))?;
    file.flush()
        .map_err(|e| io_failure("flush temporary file", path, e))?;
    file.sync_all()
        .map_err(|e| io_failure("fsync temporary file", path, e))?;
    Ok(())
}

fn replace_with_retry(
    replacer: &dyn ReplaceFile,
    temp: &Path,
    target: &Path,
) -> Result<(), SnapshotError> {
    let mut attempt = 0u32;
    loop {
        attempt += 1;
        match replacer.replace(temp, target) {
            Ok(()) => return Ok(()),
            Err(error) => {
                let failure = IoFailure::new("replace snapshot", target, error);
                let give_up = !failure.is_retryable() || attempt >= REPLACE_ATTEMPTS;
                if give_up {
                    // The target still holds the previous generation; only the temp file is lost.
                    let _ = fs::remove_file(temp);
                    return Err(SnapshotError::Io(failure));
                }
                let backoff = REPLACE_BACKOFF_FIRST_MILLIS
                    .saturating_mul(1u64 << (attempt - 1).min(16))
                    .min(REPLACE_BACKOFF_MAX_MILLIS);
                thread::sleep(Duration::from_millis(backoff));
            }
        }
    }
}

fn read_all(path: &Path, operation: &'static str) -> Result<Vec<u8>, SnapshotError> {
    let mut file = OpenOptions::new()
        .read(true)
        .open(path)
        .map_err(|e| io_failure(operation, path, e))?;
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut file, &mut bytes)
        .map_err(|e| io_failure(operation, path, e))?;
    Ok(bytes)
}

fn io_failure(operation: &'static str, path: &Path, error: io::Error) -> SnapshotError {
    SnapshotError::Io(IoFailure::new(operation, path, error))
}

fn check_schema_version(schema_version: u32, supported: &[u32]) -> Result<(), SnapshotError> {
    if supported.contains(&schema_version) {
        return Ok(());
    }
    let supported_u64: Vec<u64> = supported.iter().map(|v| u64::from(*v)).collect();
    Err(SnapshotError::version_unsupported(
        Field::SchemaVersion,
        u64::from(schema_version),
        &supported_u64,
    ))
}

/// A unique temporary sibling of `file_name` in `parent`.
///
/// Same directory, hidden-ish dot prefix, process id and a counter so two writers (or two saves in
/// one process) can never collide. Deliberately not `NamedTempFile`: the file must have a stable
/// name we can `fsync` and rename ourselves, and deleting it is already handled on every error path.
fn temp_path_for(parent: &Path, file_name: &OsStr) -> PathBuf {
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut name = OsString::from(".");
    name.push(file_name);
    name.push(format!(".tmp-{}-{counter}", std::process::id()));
    parent.join(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The schema this build writes. Tests read it from the constant instead of pinning a
    /// literal, so a version bump does not leave a pile of stale `2`s behind: only the
    /// constant and the deliberate frozen-wire tests may name a number.
    fn schema() -> u32 {
        SUPPORTED_SCHEMA_VERSIONS[0]
    }
    use std::sync::atomic::AtomicU32;

    fn scratch_dir(tag: &str) -> PathBuf {
        let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "world-store-unit-{}-{counter}-{tag}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create scratch dir");
        dir
    }

    fn container_bytes(payload: &[u8], schema_version: u32) -> Vec<u8> {
        Snapshot::new(payload, schema_version, Codec::Postcard).encode_file()
    }

    /// A replacer that fails `failures` times with a Windows sharing violation, then succeeds.
    struct FlakyRename {
        failures: u32,
        attempts: AtomicU32,
    }

    impl FlakyRename {
        fn new(failures: u32) -> Self {
            Self {
                failures,
                attempts: AtomicU32::new(0),
            }
        }

        fn attempts(&self) -> u32 {
            self.attempts.load(Ordering::Relaxed)
        }
    }

    impl ReplaceFile for FlakyRename {
        fn replace(&self, temp: &Path, target: &Path) -> io::Result<()> {
            let attempt = self.attempts.fetch_add(1, Ordering::Relaxed);
            if attempt < self.failures {
                return Err(io::Error::from_raw_os_error(32)); // ERROR_SHARING_VIOLATION
            }
            fs::rename(temp, target)
        }
    }

    /// A replacer that always fails with a non-retryable access denial.
    struct DeniedRename;

    impl ReplaceFile for DeniedRename {
        fn replace(&self, _temp: &Path, _target: &Path) -> io::Result<()> {
            Err(io::Error::from_raw_os_error(5)) // ERROR_ACCESS_DENIED
        }
    }

    #[test]
    fn encode_and_decode_round_trip_without_a_file() {
        let payload = b"the world, serialised".to_vec();
        let bytes = container_bytes(&payload, 1);
        let snapshot = Snapshot::decode_file(&bytes).expect("decode");
        assert_eq!(snapshot.payload(), payload.as_slice());
        assert_eq!(snapshot.codec(), Codec::Postcard);
        assert_eq!(snapshot.schema_version(), 1);
        assert_eq!(snapshot.encode_file(), bytes);
    }

    #[test]
    fn truncated_header_is_corrupt_not_a_panic() {
        let bytes = container_bytes(b"abc", 1);
        for cut in [0, 1, 8, 20, HEADER_LEN - 1] {
            let error = Snapshot::decode_file(&bytes[..cut]).expect_err("must fail");
            assert_eq!(error.field(), Field::File, "cut {cut}: {error}");
        }
    }

    #[test]
    fn truncated_body_is_corrupt_and_names_the_file() {
        let mut bytes = container_bytes(b"0123456789", 1);
        bytes.pop();
        let error = Snapshot::decode_file(&bytes).expect_err("must fail");
        assert_eq!(error.field(), Field::File);
        assert!(error.to_string().contains("truncated"), "{error}");
    }

    #[test]
    fn longer_body_than_declared_is_a_length_mismatch() {
        let mut bytes = container_bytes(b"0123456789", 1);
        bytes.extend_from_slice(&[0xAA, 0xBB]);
        let error = Snapshot::decode_file(&bytes).expect_err("must fail");
        match error {
            SnapshotError::LengthMismatch {
                field,
                expected,
                found,
            } => {
                assert_eq!(field, Field::PayloadLen);
                assert_eq!(expected, 10);
                assert_eq!(found, 12);
            }
            other => panic!("expected LengthMismatch, got {other:?}"),
        }
    }

    #[test]
    fn empty_payload_is_a_valid_snapshot() {
        let bytes = container_bytes(b"", 1);
        assert_eq!(bytes.len(), HEADER_LEN);
        let snapshot = Snapshot::decode_file(&bytes).expect("decode");
        assert!(snapshot.payload().is_empty());
        assert_eq!(snapshot.content_hash(), <[u8; 32]>::from(blake3::hash(b"")));
    }

    #[test]
    fn hash_mismatch_is_corrupt() {
        let mut bytes = container_bytes(b"payload", 1);
        bytes[HEADER_LEN] ^= 0xFF;
        let error = Snapshot::decode_file(&bytes).expect_err("must fail");
        assert_eq!(error.field(), Field::PayloadHash);
        assert!(error.to_string().contains("actual payload is"), "{error}");
    }

    #[test]
    fn unknown_schema_version_is_version_unsupported() {
        // 版本号要挑一个**当前不支持**的：JOB-0087 把 9、JOB-0095 把 10、JOB-0096 把 11、
        // JOB-0098 把 13、JOB-0101 把 14、JOB-0102 把 15、JOB-0103 把 16、JOB-0104 把 17、
        // JOB-0114 把 18、JOB-0116 把 19、JOB-0120 把 20、JOB-0121 把 21、R4 把 22、R5a 把 23、
        // R6 把 24、R8 把 25 变成了自己支持的版本。这条用例原本钉的是 9（后来是 10、11），于是它
        // 跟着变成「支持 11 却断言被拒」。往后每次升版本都必须同步挪这个数字，否则这里会先于
        // 真实缺陷变红/变绿。
        let bytes = container_bytes(b"payload", 26);
        let header = Snapshot::inspect_header(&bytes).expect("header");
        let error = check_schema_version(header.schema_version, SUPPORTED_SCHEMA_VERSIONS)
            .expect_err("schema 26 must be rejected");
        match error {
            SnapshotError::VersionUnsupported {
                field,
                found,
                supported,
            } => {
                assert_eq!(field, Field::SchemaVersion);
                assert_eq!(found, 26);
                let expected: Vec<u64> = SUPPORTED_SCHEMA_VERSIONS
                    .iter()
                    .map(|version| u64::from(*version))
                    .collect();
                assert_eq!(supported, expected);
            }
            other => panic!("expected VersionUnsupported, got {other:?}"),
        }
    }

    /// R5a：`22` 是 `WorldMeta` 追加 `calibration_digest` 之前的布局，必须在**容器头部**就被拒。
    ///
    /// 这一条与上面那条分工不同：上面钉的是「任何未知版本都被拒」，这条钉的是
    /// **具体某一个旧版本**会被拒。将来若有人把 `22` 加回 `SUPPORTED_SCHEMA_VERSIONS`
    /// 去「兼容旧存档」，上面那条仍然绿（24 依旧未知），只有这一条会红。
    ///
    /// 为什么必须拒而不是尽力解码：postcard 是位置编码，多 32 字节摘要的新布局去读旧字节
    /// 不会报错，只会把摘要读成紧随其后的字段——**错位，而不是失败**。而不记校准参数的世界
    /// 被当成「用当前参数的世界」读进来，正是 `docs/14:237` 要禁的那件事。
    ///
    /// 同一条用例也钉住 `21`（R4 之前的布局）：两个旧版本都必须被拒，且支持集里只有当前版本。
    #[test]
    fn the_schema_22_layout_is_refused_at_the_header() {
        for stale in [21u32, 22, 23, 24] {
            let bytes = container_bytes(b"payload", stale);
            let header = Snapshot::inspect_header(&bytes).expect("header");
            assert_eq!(
                header.schema_version, stale,
                "fixture declares the old layout"
            );
            let error = check_schema_version(header.schema_version, SUPPORTED_SCHEMA_VERSIONS)
                .expect_err("a stale snapshot must be refused");
            match error {
                SnapshotError::VersionUnsupported { field, found, .. } => {
                    assert_eq!(field, Field::SchemaVersion);
                    assert_eq!(found, u64::from(stale));
                }
                other => panic!("expected VersionUnsupported, got {other:?}"),
            }
        }
        // 支持集里只应有当前版本，且它绝不是 21、22、23 或 24。
        assert_eq!(SUPPORTED_SCHEMA_VERSIONS, &[25]);
        assert!(!SUPPORTED_SCHEMA_VERSIONS.contains(&21));
        assert!(!SUPPORTED_SCHEMA_VERSIONS.contains(&22));
        assert!(!SUPPORTED_SCHEMA_VERSIONS.contains(&23));
        assert!(!SUPPORTED_SCHEMA_VERSIONS.contains(&24));
    }

    /// R5a：`22` 的旧快照必须被 **`read_snapshot` 这条真实入口**拒绝，而不是只被
    /// `check_schema_version` 这个内部函数拒绝——契约 §6 要求的是「实测证据」，
    /// 真实入口拒绝才算数，错误变体是 `SnapshotError::VersionUnsupported`。
    #[test]
    fn a_written_schema_22_file_is_refused_by_the_public_reader() {
        // R6 加了 23（R6 之前、没有 water 段），R8 再加 24（没有蓄水的布局）：都必须被真实入口拒绝。
        for stale in [22u32, 23, 24] {
            let dir = scratch_dir("stale-schema");
            let target = dir.join("stale.wcsnap");
            // 手工写一份声明旧布局的容器：这正是旧构建留下的字节布局。
            fs::write(&target, container_bytes(b"old layout payload", stale))
                .expect("write fixture");
            let error =
                read_snapshot(&target).expect_err("a stale snapshot must not be read as 25");
            match error {
                SnapshotError::VersionUnsupported {
                    field,
                    found,
                    supported,
                } => {
                    assert_eq!(field, Field::SchemaVersion);
                    assert_eq!(found, u64::from(stale));
                    assert_eq!(supported, vec![25]);
                }
                other => panic!("expected VersionUnsupported, got {other:?}"),
            }
            fs::remove_dir_all(&dir).expect("cleanup");
        }
    }

    /// R6 的实测证据：**真实入口** `read_snapshot` 拒绝一份 schema 23 的快照。
    ///
    /// 与上面的循环分开写一条，是因为契约 §6 要的正是「23 被拒」这个具体事实；写成循环时
    /// 一旦有人把 23 加回支持集，循环仍会因为 22 而被拒、上面那条测试也仍会红，但红的理由
    /// 指向的是 22。这一条只钉 23。
    #[test]
    fn a_written_schema_23_file_is_refused_by_the_public_reader() {
        let dir = scratch_dir("stale-schema-23");
        let target = dir.join("stale23.wcsnap");
        fs::write(&target, container_bytes(b"pre-water payload", 23)).expect("write fixture");
        let error = read_snapshot(&target).expect_err("a 23 snapshot must not be read as 25");
        match error {
            SnapshotError::VersionUnsupported {
                field,
                found,
                supported,
            } => {
                assert_eq!(
                    field,
                    Field::SchemaVersion,
                    "拒绝理由必须是版本，而不是别处"
                );
                assert_eq!(found, 23);
                assert_eq!(supported, vec![25]);
            }
            other => panic!("expected VersionUnsupported, got {other:?}"),
        }
        fs::remove_dir_all(&dir).expect("cleanup");
    }

    /// R8 的实测证据：**真实入口** `read_snapshot` 拒绝一份 schema 24 的快照。
    ///
    /// `24` 是 `WaterNet` 加上 `stored_ml` / `storage_capacity_ml` 之前的布局。
    /// 与上面几条分写，是因为契约要的正是「24 被拒」这个具体事实：写成循环时一旦有人把 24
    /// 加回支持集，循环里仍然会有人被拒、上面几条也仍会红，但红的理由指向的不是 24。
    #[test]
    fn a_written_schema_24_file_is_refused_by_the_public_reader() {
        let dir = scratch_dir("stale-schema-24");
        let target = dir.join("stale24.wcsnap");
        fs::write(&target, container_bytes(b"pre-storage payload", 24)).expect("write fixture");
        let error = read_snapshot(&target).expect_err("a 24 snapshot must not be read as 25");
        match error {
            SnapshotError::VersionUnsupported {
                field,
                found,
                supported,
            } => {
                assert_eq!(
                    field,
                    Field::SchemaVersion,
                    "拒绝理由必须是版本，而不是别处"
                );
                assert_eq!(found, 24);
                assert_eq!(supported, vec![25]);
            }
            other => panic!("expected VersionUnsupported, got {other:?}"),
        }
        fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn replace_retries_retryable_failures_then_succeeds() {
        let dir = scratch_dir("retry");
        let target = dir.join("world.wcsnap");
        let replacer = FlakyRename::new(2);
        let commit = write_snapshot_with(&target, b"second", schema(), Codec::Postcard, &replacer)
            .expect("write must succeed after retries");
        assert_eq!(replacer.attempts(), 3);
        assert_eq!(commit.payload_len, 6);
        let read = read_snapshot(&target).expect("read");
        assert_eq!(read.payload(), b"second");
        fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn non_retryable_replace_failure_keeps_previous_generation() {
        let dir = scratch_dir("denied");
        let target = dir.join("world.wcsnap");
        write_snapshot(&target, b"first", schema(), Codec::Postcard).expect("first write");
        let before = fs::read(&target).expect("read first");

        let error =
            write_snapshot_with(&target, b"second", schema(), Codec::Postcard, &DeniedRename)
                .expect_err("denied replace must fail");
        assert!(matches!(error, SnapshotError::Io(_)), "{error}");
        assert!(!error.is_retryable(), "{error}");

        // The old generation is intact, byte for byte, and no temp file was left behind.
        assert_eq!(fs::read(&target).expect("read again"), before);
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name())
            .filter(|name| name.to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "temp files left behind: {leftovers:?}"
        );
        fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn exhausted_retries_surface_a_retryable_error() {
        let dir = scratch_dir("exhausted");
        let target = dir.join("world.wcsnap");
        let replacer = FlakyRename::new(u32::MAX);
        let error = write_snapshot_with(&target, b"payload", schema(), Codec::Postcard, &replacer)
            .expect_err("must give up");
        assert!(error.is_retryable(), "{error}");
        assert_eq!(replacer.attempts(), REPLACE_ATTEMPTS);
        assert!(!target.exists(), "target must not be created");
        fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn writer_refuses_a_schema_its_reader_would_reject() {
        let dir = scratch_dir("schema");
        let target = dir.join("world.wcsnap");
        let refused = schema() + 1;
        let error = write_snapshot(&target, b"payload", refused, Codec::Postcard)
            .expect_err("a schema this build does not read must be refused");
        assert_eq!(error.field(), Field::SchemaVersion);
        assert!(!target.exists());
        fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn temp_names_are_unique_and_share_the_target_directory() {
        let dir = Path::new("C:/world/snapshots");
        let first = temp_path_for(dir, OsStr::new("gen.wcsnap"));
        let second = temp_path_for(dir, OsStr::new("gen.wcsnap"));
        assert_ne!(first, second);
        assert_eq!(first.parent(), Some(dir));
        assert_eq!(second.parent(), Some(dir));
    }
}
