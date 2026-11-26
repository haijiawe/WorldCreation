//! End-to-end tests of the snapshot container through its public API only.
//!
//! These exercise real files on disk: the same code path a save takes, including the atomic replace
//! and the failure modes the brief requires (`docs/10` §2.3, §2.4, §7).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use world_store::{
    AggregateBatch, Codec, Field, HEADER_LEN, MAGIC, SUPPORTED_SCHEMA_VERSIONS, Scale,
    SnapshotError, read_snapshot, read_snapshot_with_schemas, write_snapshot,
};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// The payload schema this build writes. Read from the crate so a schema bump does not require
/// touching every test: what the tests pin is "the current schema", not the literal `1`.
fn schema() -> u32 {
    SUPPORTED_SCHEMA_VERSIONS[0]
}

/// A fresh directory per test, under the OS temp dir.
struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(tag: &str) -> Self {
        let counter = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "world-store-it-{}-{counter}-{tag}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create scratch dir");
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Best effort: Windows refuses to remove read-only files, and one test deliberately sets
        // the attribute. The test clears it before dropping; this is just hygiene.
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn temp_entries(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .expect("read scratch dir")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains(".tmp-"))
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Container format
// ---------------------------------------------------------------------------------------------

#[test]
fn header_round_trips_through_a_real_file() {
    let scratch = Scratch::new("header");
    let path = scratch.path("world.wcsnap");

    let commit = write_snapshot(&path, b"payload bytes", schema(), Codec::DEFAULT).expect("write");
    assert_eq!(commit.format_version, 1);
    assert_eq!(commit.codec, Codec::DEFAULT);
    assert_eq!(commit.schema_version, schema());
    assert_eq!(commit.payload_len, 13);
    assert_eq!(commit.file_len, (HEADER_LEN + 13) as u64);

    let raw = fs::read(&path).expect("read raw");
    assert_eq!(&raw[..8], &MAGIC, "magic");
    assert_eq!(
        &raw[8..10],
        &[0x01, 0x00],
        "format_version = 1, little-endian"
    );
    assert_eq!(raw[10], Codec::DEFAULT.tag(), "codec tag");
    assert_eq!(
        &raw[11..15],
        &schema().to_le_bytes(),
        "schema_version is the header's own field, little-endian"
    );
    assert_eq!(&raw[47..55], &13u64.to_le_bytes(), "payload_len");
    assert_eq!(
        &raw[15..47],
        blake3::hash(b"payload bytes").as_bytes(),
        "hash"
    );

    let snapshot = read_snapshot(&path).expect("read");
    assert_eq!(snapshot.payload(), b"payload bytes");
    assert_eq!(snapshot.content_hash(), commit.content_hash);
    assert_eq!(snapshot.payload_hash_hex(), commit.content_hash_hex());
}

#[test]
fn payload_hash_mismatch_is_corrupt_and_never_repaired() {
    let scratch = Scratch::new("hash");
    let path = scratch.path("world.wcsnap");
    write_snapshot(&path, b"original payload", schema(), Codec::DEFAULT).expect("write");

    let mut raw = fs::read(&path).expect("read raw");
    raw[HEADER_LEN] ^= 0xFF;
    fs::write(&path, &raw).expect("tamper");

    let error = read_snapshot(&path).expect_err("tampered payload must fail");
    assert_eq!(error.field(), Field::PayloadHash, "{error}");
    assert!(matches!(error, SnapshotError::Corrupt { .. }), "{error}");
    // No repair: the file is exactly as the tamperer left it.
    assert_eq!(fs::read(&path).expect("read raw again"), raw);
}

#[test]
fn declared_length_longer_than_the_file_is_corrupt_not_a_panic() {
    let scratch = Scratch::new("truncated");
    let path = scratch.path("world.wcsnap");
    write_snapshot(&path, b"0123456789", schema(), Codec::DEFAULT).expect("write");

    let raw = fs::read(&path).expect("read raw");
    // Drop 3 payload bytes: the header still declares 10.
    fs::write(&path, &raw[..raw.len() - 3]).expect("truncate");

    let error = read_snapshot(&path).expect_err("truncated file must fail");
    assert_eq!(error.field(), Field::File, "{error}");
    assert!(matches!(error, SnapshotError::Corrupt { .. }), "{error}");
    assert!(error.to_string().contains("truncated"), "{error}");
}

#[test]
fn declared_length_shorter_than_the_file_is_a_length_mismatch() {
    let scratch = Scratch::new("length");
    let path = scratch.path("world.wcsnap");
    write_snapshot(&path, b"exactly ten", schema(), Codec::DEFAULT).expect("write");

    let mut raw = fs::read(&path).expect("read raw");
    raw.extend_from_slice(&[0xDE, 0xAD]);
    fs::write(&path, &raw).expect("append");

    let error = read_snapshot(&path).expect_err("lying header must fail");
    assert_eq!(error.field(), Field::PayloadLen, "{error}");
    match error {
        SnapshotError::LengthMismatch {
            expected, found, ..
        } => {
            assert_eq!(expected, 11);
            assert_eq!(found, 13);
        }
        other => panic!("expected LengthMismatch, got {other:?}"),
    }
}

#[test]
fn unknown_schema_version_is_version_unsupported() {
    let scratch = Scratch::new("schema");
    let path = scratch.path("world.wcsnap");
    // Hand-build a file whose schema version this build does not know: the writer refuses to
    // produce one, so patch the header of a valid file instead. The "unknown" version is derived
    // from the supported set rather than pinned, so a schema bump does not silently turn this
    // test into "the current version is rejected".
    let unknown = SUPPORTED_SCHEMA_VERSIONS
        .iter()
        .copied()
        .max()
        .expect("at least one supported version")
        + 1;
    write_snapshot(&path, b"payload", schema(), Codec::DEFAULT).expect("write");
    let mut raw = fs::read(&path).expect("read raw");
    raw[11..15].copy_from_slice(&unknown.to_le_bytes());
    fs::write(&path, &raw).expect("patch");

    let error = read_snapshot(&path).expect_err("an unknown schema must be rejected");
    match error {
        SnapshotError::VersionUnsupported {
            field,
            found,
            ref supported,
        } => {
            assert_eq!(field, Field::SchemaVersion);
            assert_eq!(found, u64::from(unknown));
            assert_eq!(
                supported,
                &SUPPORTED_SCHEMA_VERSIONS
                    .iter()
                    .copied()
                    .map(u64::from)
                    .collect::<Vec<_>>()
            );
        }
        other => panic!("expected VersionUnsupported, got {other:?}"),
    }
}

#[test]
fn a_reader_can_accept_an_explicit_schema_list() {
    let scratch = Scratch::new("schema-list");
    let path = scratch.path("world.wcsnap");
    write_snapshot(&path, b"payload", schema(), Codec::DEFAULT).expect("write");

    assert!(read_snapshot_with_schemas(&path, &[schema()]).is_ok());
    // 这里要的是「显式清单里没有写出来的那个版本」，不是「9」这个具体数字：JOB-0087 之后
    // 9 就是当前版本，写死它会让用例变成「读自己刚写的文件被拒」。
    let error = read_snapshot_with_schemas(&path, &[schema() + 1]).expect_err("must be refused");
    assert_eq!(error.field(), Field::SchemaVersion, "{error}");
}

#[test]
fn unknown_codec_tag_is_a_codec_mismatch() {
    let scratch = Scratch::new("codec");
    let path = scratch.path("world.wcsnap");
    write_snapshot(&path, b"payload", schema(), Codec::DEFAULT).expect("write");
    let mut raw = fs::read(&path).expect("read raw");
    raw[10] = 42;
    fs::write(&path, &raw).expect("patch");

    let error = read_snapshot(&path).expect_err("codec 42 must be rejected");
    match error {
        SnapshotError::CodecMismatch { field, found, .. } => {
            assert_eq!(field, Field::Codec);
            assert_eq!(found, 42);
        }
        other => panic!("expected CodecMismatch, got {other:?}"),
    }
}

#[test]
fn empty_payload_is_a_valid_snapshot() {
    let scratch = Scratch::new("empty");
    let path = scratch.path("world.wcsnap");
    let commit = write_snapshot(&path, b"", schema(), Codec::DEFAULT).expect("write");
    assert_eq!(commit.file_len, HEADER_LEN as u64);

    let snapshot = read_snapshot(&path).expect("read");
    assert!(snapshot.payload().is_empty());
    assert_eq!(snapshot.content_hash(), <[u8; 32]>::from(blake3::hash(b"")));
}

#[test]
fn write_read_write_is_byte_identical() {
    let scratch = Scratch::new("stable");
    let first = scratch.path("gen-1.wcsnap");
    let second = scratch.path("gen-2.wcsnap");

    write_snapshot(&first, b"the same world state", schema(), Codec::DEFAULT).expect("first write");
    let snapshot = read_snapshot(&first).expect("read back");
    write_snapshot(
        &second,
        snapshot.payload(),
        snapshot.schema_version(),
        snapshot.codec(),
    )
    .expect("second write");

    assert_eq!(
        fs::read(&first).expect("read first"),
        fs::read(&second).expect("read second"),
        "re-saving a read snapshot must reproduce the same bytes"
    );
}

#[test]
fn two_encodes_of_the_same_value_are_identical() {
    let scratch = Scratch::new("determinism");
    let batch = AggregateBatch::with_instances(Scale::Small, 3);

    for codec in Codec::ALL {
        let first = batch.payload(*codec);
        let second = batch.payload(*codec);
        assert_eq!(
            first, second,
            "codec {codec} encoded the same value differently"
        );

        let path_a = scratch.path(&format!("{}-a.wcsnap", codec.name()));
        let path_b = scratch.path(&format!("{}-b.wcsnap", codec.name()));
        let commit = write_snapshot(&path_a, &first, schema(), *codec).expect("write a");
        write_snapshot(&path_b, &second, schema(), *codec).expect("write b");

        assert_eq!(
            fs::read(&path_a).expect("read a"),
            fs::read(&path_b).expect("read b"),
            "codec {codec}: the two snapshot files must be byte-identical"
        );
        assert_eq!(commit.payload_len as usize, first.len());
        assert_eq!(commit.codec, *codec);
    }
}

#[test]
fn a_typed_payload_round_trips_through_the_container() {
    let scratch = Scratch::new("typed");
    let path = scratch.path("world.wcsnap");
    let batch = AggregateBatch::with_instances(Scale::Small, 2);

    for codec in Codec::ALL {
        let payload = batch.payload(*codec);
        write_snapshot(&path, &payload, schema(), *codec).expect("write");
        let snapshot = read_snapshot(&path).expect("read");
        let decoded: AggregateBatch = snapshot.decode_typed().expect("decode typed payload");
        assert_eq!(decoded, batch, "codec {codec}");
    }
}

#[test]
fn a_truncated_header_never_panics() {
    let scratch = Scratch::new("short");
    let path = scratch.path("world.wcsnap");
    write_snapshot(&path, b"payload", schema(), Codec::DEFAULT).expect("write");
    let raw = fs::read(&path).expect("read raw");

    for cut in [0usize, 1, 7, 8, 9, 10, 11, 14, 15, 46, 54] {
        fs::write(&path, &raw[..cut]).expect("truncate");
        let error = read_snapshot(&path).expect_err("short header must fail");
        assert_eq!(error.field(), Field::File, "cut {cut}: {error}");
    }
}

// ---------------------------------------------------------------------------------------------
// Atomic write and failure recovery
// ---------------------------------------------------------------------------------------------

#[cfg(windows)]
fn set_read_only(path: &Path, read_only: bool) {
    // Windows-only: clearing the attribute is required so the scratch directory can be removed.
    // The `permissions_set_readonly_false` lint targets Unix, where the same call would grant world
    // write access; that pitfall does not apply on Windows.
    #[allow(clippy::permissions_set_readonly_false)]
    fn apply(path: &Path, read_only: bool) {
        let mut permissions = fs::metadata(path).expect("metadata").permissions();
        permissions.set_readonly(read_only);
        fs::set_permissions(path, permissions).expect("set permissions");
    }

    apply(path, read_only);
}

#[cfg(windows)]
#[test]
fn a_failed_replace_leaves_the_previous_generation_readable() {
    let scratch = Scratch::new("readonly");
    let path = scratch.path("world.wcsnap");

    write_snapshot(&path, b"generation one", schema(), Codec::DEFAULT).expect("first write");
    let before = fs::read(&path).expect("read first generation");

    // Make the destination read-only: on Windows the rename fails with ERROR_ACCESS_DENIED, which
    // is classified non-retryable, so the save must fail fast and leave the old file alone.
    set_read_only(&path, true);

    let error = write_snapshot(&path, b"generation two", schema(), Codec::DEFAULT)
        .expect_err("replacing a read-only file must fail");
    assert!(matches!(error, SnapshotError::Io(_)), "{error}");
    assert!(
        !error.is_retryable(),
        "access denied is not retryable: {error}"
    );

    // The old generation is byte-identical and still loads.
    assert_eq!(fs::read(&path).expect("read after failure"), before);
    let snapshot = read_snapshot(&path).expect("old generation still loads");
    assert_eq!(snapshot.payload(), b"generation one");

    // No temp file leaked next to the destination.
    assert!(
        temp_entries(&scratch.dir).is_empty(),
        "temp files left behind: {:?}",
        temp_entries(&scratch.dir)
    );

    set_read_only(&path, false);
}

#[test]
fn overwriting_an_existing_snapshot_is_atomic_and_readable() {
    let scratch = Scratch::new("overwrite");
    let path = scratch.path("world.wcsnap");

    write_snapshot(&path, b"first", schema(), Codec::DEFAULT).expect("first write");
    let first = read_snapshot(&path).expect("read first");

    let commit = write_snapshot(&path, b"second", schema(), Codec::DEFAULT).expect("second write");
    let second = read_snapshot(&path).expect("read second");

    assert_eq!(second.payload(), b"second");
    assert_ne!(first.content_hash(), second.content_hash());
    assert_eq!(second.content_hash(), commit.content_hash);
    assert!(
        temp_entries(&scratch.dir).is_empty(),
        "temp files left behind: {:?}",
        temp_entries(&scratch.dir)
    );
}

#[test]
fn a_missing_directory_is_a_classified_io_error() {
    let scratch = Scratch::new("missing");
    let path = scratch.path("no-such-dir").join("world.wcsnap");
    let error = write_snapshot(&path, b"payload", schema(), Codec::DEFAULT)
        .expect_err("missing directory must fail");
    assert!(matches!(error, SnapshotError::Io(_)), "{error}");
    assert!(!error.is_retryable(), "{error}");
    assert!(
        error.to_string().contains("create temporary file"),
        "{error}"
    );
}

#[test]
fn reading_a_missing_file_is_a_classified_io_error() {
    let scratch = Scratch::new("absent");
    let error =
        read_snapshot(scratch.path("never-written.wcsnap")).expect_err("missing file must fail");
    assert!(matches!(error, SnapshotError::Io(_)), "{error}");
    assert!(error.to_string().contains("read snapshot"), "{error}");
}

#[test]
fn default_codec_is_postcard_and_bincode_is_debug_only() {
    assert_eq!(Codec::DEFAULT, Codec::Postcard);
    assert!(!Codec::DEFAULT.is_debug_only());
    assert!(Codec::Bincode.is_debug_only());
    assert_eq!(Codec::DEFAULT.tag(), 1);
}
