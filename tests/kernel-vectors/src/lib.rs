//! Cross-crate determinism harness.
//!
//! One golden file pins the observable output of the deterministic kernel across
//! crates: the RNG block function and key derivation, the deterministic math
//! wrappers and Q20 quantisation, entity id layout and the allocator, envelope
//! canonical JSON, and the snapshot container bytes.
//!
//! Why this exists: each crate has its own unit and golden tests, but nothing yet
//! proved *together* that the same inputs produce the same bytes. `D1` in
//! `docs/01-architecture.md` asks for exactly that, and `OPEN-17` requires the
//! snapshot hash to agree across platforms. A single committed text file that a
//! Linux CI can diff against the Windows-generated baseline is the cheapest
//! honest form of that evidence.
//!
//! The harness is a dev tool: it is not linked into the product, it never runs on
//! the simulation path, and it may read the filesystem.
//!
//! ```text
//! cargo run -p kernel-vectors -- --check     # verify the committed golden
//! cargo run -p kernel-vectors -- --write     # rewrite the golden (intentional change)
//! ```
//!
//! Line shape: every vector line is exactly `"{key} = {value}"`, produced by the
//! single formatting site [`Vectors::push`]. Nothing else may format a vector line.
//! The same [`KEY_VALUE_SEPARATOR`] constant is what the `--check` counter and the
//! `golden` tests split on, so a line can no longer be emitted in a shape the
//! parser misses. `push` also counts what it emits, which lets the tests assert
//! `emitted == parsed == EXPECTED_VECTOR_COUNT` instead of a loose floor.

#![forbid(unsafe_code)]

use core::fmt::{self, Write as _};

use world_domain::{
    Cadence, CommandEnvelope, CommandId, ContextHash, EntityId, EntityIdAllocator, EntityKind,
    KindId, Payload, ProposalEnvelope, ProposalId, Revision, SchemaVersion, Source, Stage,
    SystemId, SystemMetaDescriptor, Tick, WorldId,
};
use world_math::{dequantise, quantise};
use world_rng::{Purpose, RngKey};
use world_store::{Codec, Snapshot};

/// Committed golden file, relative to this crate's manifest directory.
pub const GOLDEN_RELATIVE_PATH: &str = "golden/kernel-vectors.txt";

/// Header line of the golden file. Bumping it invalidates every existing baseline.
pub const GOLDEN_HEADER: &str = "kernel-vectors v1";

/// The one and only separator of a vector line: `"{key} = {value}"`.
///
/// This constant is the single source of truth for the line shape: the renderer's
/// [`Vectors::push`] writes it, and the `--check` counter plus the `golden` tests
/// split on it. There is no second formatting site that could drift and emit a line
/// the parser silently skips.
pub const KEY_VALUE_SEPARATOR: &str = " = ";

/// Exact number of vector lines the committed golden must contain.
///
/// This is an equality, not a floor. It is asserted against the file on disk, the
/// parser ([`count_vectors`]) and the renderer's own emission counter, so a line the
/// parser overlooks can no longer hide behind a `>=` comparison.
pub const EXPECTED_VECTOR_COUNT: usize = 50;

/// Accumulates the golden document one `"{key} = {value}"` line at a time.
///
/// The render functions never format a vector line themselves: [`Self::push`] is the
/// only writer in the crate, which is what makes the line shape unforgeable.
struct Vectors {
    out: String,
    emitted: usize,
}

impl Vectors {
    fn new() -> Self {
        let mut out = String::new();
        out.push_str(GOLDEN_HEADER);
        out.push('\n');
        Self { out, emitted: 0 }
    }

    /// Append one vector line; the only place in the crate that formats one.
    fn push(&mut self, key: &str, value: impl fmt::Display) {
        let _ = writeln!(self.out, "{key}{KEY_VALUE_SEPARATOR}{value}");
        self.emitted += 1;
    }

    /// Finish the document and report how many vector lines were emitted.
    fn finish(self) -> (String, usize) {
        (self.out, self.emitted)
    }
}

/// Render the full golden document.
///
/// The output is a pure function of the crate versions in `Cargo.lock`; it must not
/// depend on the host, the clock, the locale or the iteration order of a hash map.
#[must_use]
pub fn render() -> String {
    render_with_count().0
}

/// Render the full golden document and report how many vector lines it emitted.
///
/// The count comes from the writer, not from re-parsing the finished text, so a test
/// comparing it with [`count_vectors`] proves the parser and the renderer agree on
/// what a vector is.
#[must_use]
pub fn render_with_count() -> (String, usize) {
    let mut vectors = Vectors::new();
    render_rng(&mut vectors);
    render_math(&mut vectors);
    render_domain(&mut vectors);
    render_store(&mut vectors);
    vectors.finish()
}

/// Split one vector line into its key and value.
///
/// Returns `None` for the header and for blank or malformed lines. A key is never
/// empty and neither is a value, so a malformed line cannot masquerade as a vector.
#[must_use]
pub fn parse_vector_line(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.split_once(KEY_VALUE_SEPARATOR)?;
    if key.is_empty() || value.is_empty() {
        return None;
    }
    Some((key, value))
}

/// Count the vector lines of a golden document.
///
/// Used by `--check` and by the tests, so both agree on the number that is reported.
#[must_use]
pub fn count_vectors(text: &str) -> usize {
    text.lines()
        .filter(|line| parse_vector_line(line).is_some())
        .count()
}

fn render_rng(vectors: &mut Vectors) {
    // The block function itself, at two fixed (counter, key) pairs.
    let zero = world_rng::philox::philox4x32_10([0, 0, 0, 0], [0, 0]);
    let mixed = world_rng::philox::philox4x32_10(
        [0x0123_4567, 0x89ab_cdef, 0xfedc_ba98, 0x7654_3210],
        [0x0f0e_0d0c, 0x0b0a_0908],
    );
    vectors.push("rng.philox4x32_10.zero", join_u32(&zero));
    vectors.push("rng.philox4x32_10.mixed", join_u32(&mixed));

    // Key derivation and every draw kind, from one fully specified key.
    let key = RngKey::from_parts(
        0x00c0_ffee_1234_5678,
        0x0011,
        EntityId::from_parts(EntityKind::Being, 7)
            .expect("valid id")
            .raw(),
        12_345,
        Purpose::Terrain,
        0,
    );
    vectors.push("rng.key.block", join_u32(&key.block_u32x4()));
    vectors.push("rng.key.u32", key.u32());
    vectors.push("rng.key.u64", key.u64());
    vectors.push(
        "rng.key.f32_unit",
        format_args!("{:08x}", key.f32_unit().to_bits()),
    );
    vectors.push(
        "rng.key.u32_below.1000",
        key.u32_below(1000).expect("bound is non zero"),
    );
    vectors.push(
        "rng.key.i64_in.neg50.50",
        key.i64_in(-50, 50).expect("range is non empty"),
    );

    // draw_index is part of the key, so consecutive draws must differ.
    let next = key.with_draw_index(1);
    vectors.push("rng.key.draw_index_1.u32", next.u32());

    // A different purpose must produce a different stream for the same tick.
    let other_purpose = key.with_purpose(Purpose::Biome);
    vectors.push("rng.key.purpose_biome.u32", other_purpose.u32());
}

fn render_math(vectors: &mut Vectors) {
    // Transcendental wrappers are reported as raw IEEE-754 bit patterns: a value that
    // differs in the last bit must be visible, and a decimal rendering could hide it.
    let cases: [(&str, f64); 6] = [
        ("sin.0.5", world_math::sin(0.5)),
        ("cos.0.5", world_math::cos(0.5)),
        ("ln.2", world_math::ln(2.0)),
        ("exp.1", world_math::exp(1.0)),
        ("atan2.1.1", world_math::atan2(1.0, 1.0)),
        ("powf.2.0.5", world_math::powf(2.0, 0.5)),
    ];
    for (name, value) in cases {
        vectors.push(
            &format!("math.{name}"),
            format_args!("{:016x}", value.to_bits()),
        );
    }

    // Q20 fixed point: the quantiser is the boundary between generation-time f64 and
    // the integer state, so its rounding must be pinned.
    let quantised: [(&str, f64); 4] = [
        ("0.1", 0.1),
        ("1.0", 1.0),
        ("neg1.0", -1.0),
        ("0.000000476837158203125", 0.000_000_476_837_158_203_125),
    ];
    for (name, value) in quantised {
        let units = quantise(value).expect("finite and in range");
        vectors.push(
            &format!("math.quantise.{name}"),
            format_args!("{units} (back {:016x})", dequantise(units).to_bits()),
        );
    }
}

fn render_domain(vectors: &mut Vectors) {
    // Every entity kind, at counter 1: the raw 128-bit layout and its text form.
    for kind in EntityKind::ALL.iter().copied() {
        let id = EntityId::from_parts(kind, 1).expect("valid id");
        vectors.push(
            &format!("domain.entity.kind_{:02}", kind.code()),
            format_args!("{:<15} raw={:032x} text={id}", kind.as_str(), id.raw()),
        );
    }

    // The allocator must issue the same sequence from the same starting state.
    let mut allocator = EntityIdAllocator::new();
    let sequence: Vec<String> = [
        EntityKind::Being,
        EntityKind::Planet,
        EntityKind::Being,
        EntityKind::Region,
    ]
    .into_iter()
    .map(|kind| {
        allocator
            .allocate(kind)
            .expect("counter space is not exhausted")
            .to_string()
    })
    .collect();
    vectors.push("domain.allocator.sequence", sequence.join(" "));
    vectors.push(
        "domain.allocator.json",
        serde_json::to_string(&allocator).expect("allocator serialises"),
    );

    // Canonical JSON of the two envelopes that cross the process boundary. The hash
    // pins field order, tag representation and every string escape at once.
    let command = CommandEnvelope::new(
        CommandId::new("cmd-0001").expect("valid id"),
        fixed_world_id(),
        Revision::new(41),
        Tick::new(7),
        Source::User,
        KindId::new("set_view_mode").expect("valid kind"),
        Payload::new(br#"{"view_mode":"studio"}"#.to_vec()),
    );
    let command_json = serde_json::to_string(&command).expect("command serialises");
    vectors.push("domain.envelope.command.json", &command_json);
    vectors.push(
        "domain.envelope.command.blake3",
        blake3::hash(command_json.as_bytes()).to_hex(),
    );

    let proposal = ProposalEnvelope::new(
        ProposalId::new("prop-0001").expect("valid id"),
        fixed_world_id(),
        Tick::new(7),
        Tick::new(67),
        ContextHash::from_bytes([0x11; 32]),
        Source::LocalFallback,
        EntityId::from_parts(EntityKind::Being, 7).expect("valid id"),
        KindId::new("narrative_beat").expect("valid kind"),
        Payload::new(b"{}".to_vec()),
    )
    .expect("valid proposal");
    let proposal_json = serde_json::to_string(&proposal).expect("proposal serialises");
    vectors.push("domain.envelope.proposal.json", &proposal_json);
    vectors.push(
        "domain.envelope.proposal.blake3",
        blake3::hash(proposal_json.as_bytes()).to_hex(),
    );

    // The registration descriptor of a system: stage and cadence are part of the
    // determinism contract, so their numeric form is pinned too.
    let meta = SystemMetaDescriptor::new(
        SystemId::new(1),
        Stage::Sense,
        &[],
        &[],
        Cadence::every(4).expect("non zero cadence"),
        SchemaVersion::CURRENT,
        false,
    );
    vectors.push(
        "domain.system_meta",
        format_args!(
            "id={} stage={:?} cadence={} parallel_safe={}",
            meta.id.get(),
            meta.stage,
            meta.cadence.ticks(),
            meta.parallel_safe
        ),
    );
}

fn render_store(vectors: &mut Vectors) {
    // A fixed payload with every byte value represented, so a codec or header change
    // cannot hide behind repetitive data.
    let payload: Vec<u8> = (0..=255u8).cycle().take(1024).collect();
    let snapshot = Snapshot::new(payload, 5, Codec::Postcard);
    let file = snapshot.encode_file();
    vectors.push(
        "store.snapshot.codec",
        format_args!("{:?}", snapshot.header().codec),
    );
    vectors.push("store.snapshot.header_len", world_store::HEADER_LEN);
    vectors.push("store.snapshot.payload_len", snapshot.payload().len());
    vectors.push("store.snapshot.file_len", file.len());
    vectors.push("store.snapshot.payload_hash", snapshot.payload_hash_hex());
    vectors.push("store.snapshot.file_blake3", blake3::hash(&file).to_hex());
}

fn join_u32(values: &[u32; 4]) -> String {
    let mut text = String::new();
    for (index, value) in values.iter().enumerate() {
        if index > 0 {
            text.push(' ');
        }
        let _ = write!(text, "{value:08x}");
    }
    text
}

fn fixed_world_id() -> WorldId {
    let mut bytes = [0u8; 16];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = index as u8;
    }
    WorldId::from_bytes(bytes)
}
