//! A representative synthetic world-state aggregate, used only for codec measurement.
//!
//! This is deliberately **not** `world-domain`'s snapshot schema: `world-store` may not depend on
//! `world-domain` (see `docs/dependency-rules.json`), and the codec comparison needs a payload whose
//! *shape* matches real world state rather than a byte buffer of noise. The shape below mirrors the
//! aggregate described in `docs/05-domain-runtime-contracts.md` §9.2:
//!
//! * a world header with calendar and RNG state,
//! * LOD-indexed regions,
//! * `being`s with needs, traits, and a bounded memory list,
//! * non-sentient `creature`s,
//! * an append-only event log with tagged enum payloads,
//! * aggregate indexes as sorted `Vec` pairs (never `HashMap`; iteration order must not encode),
//! * floats as [`F32Bits`]/[`F64Bits`] so no decimal formatting is involved.
//!
//! That mixture is what makes a codec comparison meaningful: fixed-width integers, varint-friendly
//! small integers, length-prefixed strings, `Option` tags, enum variant tags, nested structs and
//! fixed byte arrays all appear. A payload of random bytes would flatter whichever codec happens to
//! pick a fixed width.
//!
//! Two instance scales are provided, matching the measurement brief: [`Scale::Small`] is a ~1 KiB
//! world and [`Scale::Large`] the same world with 1024× the entities (~1 MiB). [`AggregateBatch`]
//! repeats instances until a requested total payload size is reached, so the benchmark can run at
//! 1 MiB and 64 MiB of payload with the same schema.

use serde::{Deserialize, Serialize};

use crate::bits::{F32Bits, F64Bits};
use crate::codec::Codec;

/// Entity-count multiplier for the two synthetic instance shapes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scale {
    /// A ~1 KiB world (handful of entities).
    Small,
    /// A ~1 MiB world (the same schema with 1024× the entities).
    Large,
}

impl Scale {
    /// Entity multiplier relative to [`Scale::Small`].
    #[must_use]
    pub fn multiplier(self) -> usize {
        match self {
            Self::Small => 1,
            Self::Large => 1024,
        }
    }

    /// Stable name for benchmark output.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Small => "small(1 KiB)",
            Self::Large => "large(1 MiB)",
        }
    }
}

/// One world state snapshot, shaped like the aggregate `world-sim` hands to `world-store`.
///
/// Field order is the encoding order and must not be shuffled casually: reordering fields changes
/// every byte of every existing snapshot (`docs/10` §2.2 rule 1). Append new fields at the end and
/// bump the schema version.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldSnapshotV1 {
    /// Payload schema version, redundant with the container header on purpose: a payload that is
    /// decoded with the wrong `T` still says which schema it believes it is.
    pub schema_version: u32,
    /// World identity and static configuration.
    pub world: WorldMeta,
    /// Integer logical calendar (`docs/01` §3.2: no wall clock in world time).
    pub calendar: Calendar,
    /// Regions with their LOD index entries.
    pub regions: Vec<Region>,
    /// Sentient beings.
    pub beings: Vec<Being>,
    /// Non-sentient creatures.
    pub creatures: Vec<Creature>,
    /// Append-only committed event log tail.
    pub events: Vec<WorldEvent>,
    /// Aggregate indexes, stored as ordered pairs.
    pub indexes: Indexes,
    /// Deterministic RNG state after the tick.
    pub rng: RngState,
    /// blake3 of the canonical projection, carried in the payload for cross-checking.
    pub projection_hash: [u8; 32],
}

/// Static world identity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldMeta {
    /// World id, stable across saves.
    pub world_id: u64,
    /// Universe this world belongs to.
    pub universe_id: u64,
    /// Save generation, incremented per committed snapshot.
    pub generation: u32,
    /// Human-readable world name (deterministic UTF-8; no locale-dependent formatting).
    pub name: String,
    /// Schema tags the world was created with, in declaration order.
    pub schema_tags: [u16; 4],
    /// Whether the world runs in a headless (simulation-only) session.
    pub headless: bool,
}

/// Integer logical calendar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Calendar {
    /// Absolute tick since world creation (integer, never wall clock).
    pub tick: i64,
    /// Day index within the current year.
    pub day: u16,
    /// Year index.
    pub year: u32,
    /// Tick within the day.
    pub tick_of_day: u32,
}

/// A world region and its LOD index entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Region {
    /// Stable region id.
    pub id: u32,
    /// Parent region, if the region is nested.
    pub parent: Option<u32>,
    /// LOD level (`0` = full simulation).
    pub lod: u8,
    /// Centre position in world units (integer-scaled, no floating drift).
    pub centre: [i32; 3],
    /// Radius in world units.
    pub radius: u32,
    /// Population estimate used by the scheduler.
    pub population_hint: u32,
    /// Last tick this region was simulated at its current LOD.
    pub last_simulated_tick: i64,
}

/// A sentient being.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Being {
    /// Stable being id.
    pub id: u64,
    /// Region the being is in.
    pub region: u32,
    /// Fine-grained position inside the region.
    pub position: [F32Bits; 3],
    /// Current needs, each in `0.0..=1.0` as canonical bits.
    pub needs: [F32Bits; 4],
    /// Stable personality traits.
    pub traits: [F32Bits; 5],
    /// Sentience/awakening stage.
    pub stage: Stage,
    /// Bounded working memory; newest last.
    pub memory: Vec<MemoryRecord>,
    /// Tick the being was created at.
    pub born_tick: i64,
    /// Bit flags (alive, asleep, in-dialogue, …).
    pub flags: u16,
    /// Accumulated experience; `f64` because it integrates over a lifetime.
    pub experience: F64Bits,
}

/// Awakening stages of a being (explicit tags; never rely on discriminants beyond declaration order).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stage {
    /// Reactive only.
    Reactive,
    /// Can form simple plans.
    Planning,
    /// Can reflect on its own state.
    Reflective,
    /// Fully narrator-visible agent.
    Awakened,
}

/// One memory entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryRecord {
    /// Tick the memory was formed.
    pub tick: i64,
    /// Salience in `0.0..=1.0`.
    pub salience: F32Bits,
    /// What kind of thing is remembered.
    pub subject: SubjectRef,
}

/// A reference to the subject of a memory, tagged by kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SubjectRef {
    /// Another being.
    Being(u64),
    /// A creature.
    Creature(u32),
    /// A region.
    Region(u32),
    /// An event.
    Event(u32),
    /// Nothing external (a thought about the self).
    SelfOnly,
}

/// A non-sentient creature or population.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Creature {
    /// Stable creature id.
    pub id: u32,
    /// Species id.
    pub species: u32,
    /// Region the creature occupies.
    pub region: u32,
    /// Population count for herd-style creatures (`1` for individuals).
    pub population: u32,
    /// Health in `0.0..=1.0`.
    pub health: F32Bits,
    /// Aggression in `0.0..=1.0`.
    pub aggression: F32Bits,
}

/// A committed world event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldEvent {
    /// Monotonic event id (also the log sequence number).
    pub id: u32,
    /// Tick the event was committed at.
    pub tick: i64,
    /// Who or what caused it.
    pub actor: Option<u32>,
    /// Tagged event body.
    pub kind: EventKind,
}

/// Event bodies: a tagged union, so the codec writes an explicit variant index.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum EventKind {
    /// A being moved between regions.
    Moved {
        /// Origin region.
        from: u32,
        /// Destination region.
        to: u32,
    },
    /// A being spoke.
    Spoke {
        /// Token count of the utterance (the text itself lives in the narration log).
        tokens: u16,
        /// Whether the utterance was addressed to a listener.
        addressed: bool,
    },
    /// A proposal was accepted and became fact.
    ProposalAccepted {
        /// Proposal kind tag.
        proposal_kind: u8,
        /// Budget consumed, in millis of the allowance.
        budget_millis: u32,
    },
    /// A being died.
    Died {
        /// Cause tag.
        cause: Cause,
    },
    /// An external input (import, user command) was applied.
    InputApplied {
        /// Input sequence number.
        sequence: u64,
        /// Sender tag.
        origin: InputOrigin,
    },
}

/// Cause of death, as a tagged enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cause {
    /// Old age.
    Age,
    /// Predation.
    Predation,
    /// Simulation of an injury.
    Injury,
    /// Scripted or narrated cause.
    Scripted,
}

/// Where an external input came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputOrigin {
    /// The studio UI.
    Studio,
    /// A CLI or automation script.
    Script,
    /// An imported save.
    Import,
}

/// Aggregate indexes, as ordered pairs.
///
/// Deliberately a `Vec`, not a `HashMap`: hash iteration order is not deterministic across
/// processes and must never reach encoded bytes (`docs/10` §2.2 rule 2).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Indexes {
    /// Region → population count, sorted by region id.
    pub population_by_region: Vec<(u32, u32)>,
    /// Species → individual count, sorted by species id.
    pub creatures_by_species: Vec<(u32, u32)>,
    /// Stage → number of beings, in stage declaration order.
    pub beings_by_stage: [u32; 4],
}

/// Deterministic RNG state (`world-rng` owns the real algorithm; this is only a state bag).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RngState {
    /// Stream selector.
    pub stream: u16,
    /// Counter/position in the stream.
    pub counter: u64,
    /// Opaque state words.
    pub words: [u64; 2],
}

/// A batch of world snapshots, repeated until it reaches a requested payload size.
///
/// Real saves are one world snapshot; the batch exists so the benchmark can reach 64 MiB without
/// inventing a different schema at a different scale.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AggregateBatch {
    /// Batch format tag (not the snapshot schema version).
    pub batch_version: u32,
    /// Number of instances below.
    pub instance_count: u32,
    /// First instance's tick, for sanity checks.
    pub first_tick: i64,
    /// Last instance's tick.
    pub last_tick: i64,
    /// The instances themselves.
    pub instances: Vec<WorldSnapshotV1>,
}

impl AggregateBatch {
    /// Build a batch at `scale` whose encoded payload is as close to `target_bytes` as the instance
    /// granularity allows.
    ///
    /// Sizing is done by encoding with [`Codec::Postcard`] — the frozen default — so the *value* is
    /// identical for every codec under test and only the encoder differs. The loop converges in a
    /// few iterations because instance count is adjusted by the measured size ratio.
    #[must_use]
    pub fn synthetic(scale: Scale, target_bytes: usize) -> Self {
        let mut count = 1usize;
        let mut best = Self::with_instances(scale, count);
        for _ in 0..8 {
            let size = best.encoded_len(Codec::Postcard).max(1);
            if size >= target_bytes {
                // Granularity reached: one fewer instance would undershoot too much to bother.
                if count == 1 || size <= target_bytes + target_bytes / 20 {
                    break;
                }
                count = (count / 2).max(1);
                best = Self::with_instances(scale, count);
                continue;
            }
            let ratio = target_bytes as f64 / size as f64;
            let next = ((count as f64) * ratio).ceil() as usize;
            if next <= count {
                break;
            }
            count = next;
            best = Self::with_instances(scale, count);
        }
        best
    }

    /// Build a batch with an exact number of instances.
    #[must_use]
    pub fn with_instances(scale: Scale, instances: usize) -> Self {
        let instances: Vec<WorldSnapshotV1> = (0..instances)
            .map(|index| synthesize_world(scale, index as u64))
            .collect();
        let first_tick = instances.first().map_or(0, |world| world.calendar.tick);
        let last_tick = instances.last().map_or(0, |world| world.calendar.tick);
        Self {
            batch_version: 1,
            instance_count: u32::try_from(instances.len()).unwrap_or(u32::MAX),
            first_tick,
            last_tick,
            instances,
        }
    }

    /// Encode the batch with `codec`, for size measurement.
    #[must_use]
    pub fn payload(&self, codec: Codec) -> Vec<u8> {
        codec
            .serialize(self)
            .expect("the synthetic aggregate must serialise with every codec")
    }

    /// Encoded payload length under `codec`.
    #[must_use]
    pub fn encoded_len(&self, codec: Codec) -> usize {
        self.payload(codec).len()
    }
}

/// Deterministic, dependency-free filler so the synthetic payload has no runtime entropy.
///
/// SplitMix64: tiny, stateless-seedable, identical on every platform. Only used to populate the
/// synthetic schema; it is not the world RNG and is not part of the snapshot format.
struct SplitMix64(u64);

impl SplitMix64 {
    const fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
    }

    fn next_u16(&mut self) -> u16 {
        (self.next_u64() >> 48) as u16
    }

    fn next_u8(&mut self) -> u8 {
        (self.next_u64() >> 56) as u8
    }

    /// A value in `0.0..=1.0`, built from integer bits (no transcendental functions).
    fn next_unit_f32(&mut self) -> F32Bits {
        let raw = self.next_u32() >> 8; // 24 significant bits
        F32Bits::from_f32(raw as f32 / 16_777_216.0).expect("0..=1 is finite")
    }

    fn next_unit_f64(&mut self) -> F64Bits {
        let raw = self.next_u64() >> 11; // 53 significant bits
        F64Bits::from_f64(raw as f64 / 9_007_199_254_740_992.0).expect("0..=1 is finite")
    }

    fn below(&mut self, bound: u32) -> u32 {
        if bound == 0 {
            return 0;
        }
        self.next_u32() % bound
    }

    fn pick<T: Copy>(&mut self, options: &[T]) -> T {
        let index = (self.next_u32() as usize) % options.len();
        options[index]
    }
}

/// Build one deterministic synthetic world.
fn synthesize_world(scale: Scale, index: u64) -> WorldSnapshotV1 {
    let multiplier = scale.multiplier();
    let mut rng = SplitMix64::new(0x5EED_0000 ^ index.wrapping_mul(0x9E37_79B9));
    let tick = 1_000_i64 + (index as i64) * 37;

    let region_count = 3 * multiplier;
    let being_count = 6 * multiplier;
    let creature_count = 4 * multiplier;
    let event_count = 12 * multiplier;

    let regions: Vec<Region> = (0..region_count)
        .map(|region_index| Region {
            id: region_index as u32,
            parent: if region_index == 0 { None } else { Some(0) },
            lod: (region_index % 3) as u8,
            centre: [
                rng.next_u32() as i32 % 4096,
                rng.next_u32() as i32 % 4096,
                rng.next_u32() as i32 % 64,
            ],
            radius: 32 + rng.below(512),
            population_hint: rng.below(50_000),
            last_simulated_tick: tick - (rng.below(600) as i64),
        })
        .collect();

    let beings: Vec<Being> = (0..being_count)
        .map(|being_index| Being {
            id: (index << 32) | being_index as u64,
            region: rng.below(region_count as u32),
            position: [
                rng.next_unit_f32(),
                rng.next_unit_f32(),
                rng.next_unit_f32(),
            ],
            needs: [
                rng.next_unit_f32(),
                rng.next_unit_f32(),
                rng.next_unit_f32(),
                rng.next_unit_f32(),
            ],
            traits: [
                rng.next_unit_f32(),
                rng.next_unit_f32(),
                rng.next_unit_f32(),
                rng.next_unit_f32(),
                rng.next_unit_f32(),
            ],
            stage: rng.pick(&[
                Stage::Reactive,
                Stage::Planning,
                Stage::Reflective,
                Stage::Awakened,
            ]),
            memory: (0..2)
                .map(|memory_index| MemoryRecord {
                    tick: tick - (memory_index as i64) * 11,
                    salience: rng.next_unit_f32(),
                    subject: match rng.below(5) {
                        0 => SubjectRef::Being(rng.next_u64()),
                        1 => SubjectRef::Creature(rng.next_u32()),
                        2 => SubjectRef::Region(rng.below(region_count as u32)),
                        3 => SubjectRef::Event(rng.below(event_count as u32)),
                        _ => SubjectRef::SelfOnly,
                    },
                })
                .collect(),
            born_tick: tick - (rng.below(100_000) as i64),
            flags: rng.next_u16() & 0x00FF,
            experience: rng.next_unit_f64(),
        })
        .collect();

    let creatures: Vec<Creature> = (0..creature_count)
        .map(|creature_index| Creature {
            id: creature_index as u32,
            species: rng.below(64),
            region: rng.below(region_count as u32),
            population: 1 + rng.below(500),
            health: rng.next_unit_f32(),
            aggression: rng.next_unit_f32(),
        })
        .collect();

    let events: Vec<WorldEvent> = (0..event_count)
        .map(|event_index| WorldEvent {
            id: event_index as u32,
            tick: tick - (rng.below(200) as i64),
            actor: if rng.below(2) == 0 {
                None
            } else {
                Some(rng.below(being_count as u32))
            },
            kind: match rng.below(5) {
                0 => EventKind::Moved {
                    from: rng.below(region_count as u32),
                    to: rng.below(region_count as u32),
                },
                1 => EventKind::Spoke {
                    tokens: rng.next_u16() % 512,
                    addressed: rng.below(2) == 0,
                },
                2 => EventKind::ProposalAccepted {
                    proposal_kind: rng.next_u8() % 8,
                    budget_millis: rng.below(5_000),
                },
                3 => EventKind::Died {
                    cause: rng.pick(&[
                        Cause::Age,
                        Cause::Predation,
                        Cause::Injury,
                        Cause::Scripted,
                    ]),
                },
                _ => EventKind::InputApplied {
                    sequence: rng.next_u64(),
                    origin: rng.pick(&[
                        InputOrigin::Studio,
                        InputOrigin::Script,
                        InputOrigin::Import,
                    ]),
                },
            },
        })
        .collect();

    let mut population_by_region: Vec<(u32, u32)> = (0..region_count as u32)
        .map(|region| {
            let population = beings.iter().filter(|being| being.region == region).count() as u32;
            (region, population)
        })
        .collect();
    population_by_region.sort_unstable_by_key(|(region, _)| *region);

    let mut beings_by_stage = [0u32; 4];
    for being in &beings {
        let slot = match being.stage {
            Stage::Reactive => 0,
            Stage::Planning => 1,
            Stage::Reflective => 2,
            Stage::Awakened => 3,
        };
        beings_by_stage[slot] += 1;
    }

    // Sorted by species id: `Vec` order is the encoding order, so it must be a stable key order.
    let mut creatures_by_species: Vec<(u32, u32)> = creatures
        .iter()
        .map(|creature| (creature.species, creature.population))
        .collect();
    creatures_by_species.sort_unstable_by_key(|(species, _)| *species);

    let mut projection_hasher = blake3::Hasher::new();
    projection_hasher.update(&tick.to_le_bytes());
    projection_hasher.update(&(index as u32).to_le_bytes());
    let projection_hash: [u8; 32] = projection_hasher.finalize().into();

    WorldSnapshotV1 {
        schema_version: 1,
        world: WorldMeta {
            world_id: 0x5EED_0000_0000_0000_u64 ^ index,
            universe_id: 7,
            generation: index as u32,
            name: format!("synthetic-world-{index}"),
            schema_tags: [1, 0, 0, 0],
            headless: true,
        },
        calendar: Calendar {
            tick,
            day: (tick % 360) as u16,
            year: 1 + (tick / 360) as u32,
            tick_of_day: (tick % 360) as u32,
        },
        regions,
        beings,
        creatures,
        events,
        indexes: Indexes {
            population_by_region,
            creatures_by_species,
            beings_by_stage,
        },
        rng: RngState {
            stream: 1,
            counter: tick as u64,
            words: [rng.next_u64(), rng.next_u64()],
        },
        projection_hash,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_worlds_are_deterministic() {
        let first = synthesize_world(Scale::Small, 3);
        let second = synthesize_world(Scale::Small, 3);
        assert_eq!(first, second);

        let other = synthesize_world(Scale::Small, 4);
        assert_ne!(first, other, "different instance indices must differ");
    }

    #[test]
    fn small_instance_is_about_a_kilobyte() {
        let batch = AggregateBatch::with_instances(Scale::Small, 1);
        let size = batch.encoded_len(Codec::Postcard);
        assert!(
            (600..=2_500).contains(&size),
            "small instance should be ~1 KiB, measured {size} bytes"
        );
    }

    #[test]
    fn large_instance_is_about_a_megabyte() {
        let batch = AggregateBatch::with_instances(Scale::Large, 1);
        let size = batch.encoded_len(Codec::Postcard);
        assert!(
            (500_000..=3_000_000).contains(&size),
            "large instance should be ~1 MiB, measured {size} bytes"
        );
    }

    #[test]
    fn sized_batches_reach_their_target_within_granularity() {
        let target = 1_000_000;
        let batch = AggregateBatch::synthetic(Scale::Small, target);
        let size = batch.encoded_len(Codec::Postcard);
        assert!(
            size >= target * 9 / 10 && size <= target * 6 / 5,
            "expected ~{target} bytes, measured {size}"
        );
    }

    #[test]
    fn every_codec_round_trips_the_synthetic_payload() {
        let batch = AggregateBatch::with_instances(Scale::Small, 2);
        for codec in Codec::ALL {
            let bytes = batch.payload(*codec);
            let decoded: AggregateBatch = codec.deserialize(&bytes).expect("decode");
            assert_eq!(decoded, batch, "codec {codec}");
        }
    }

    #[test]
    fn encoded_payloads_are_byte_stable_across_runs() {
        let batch = AggregateBatch::with_instances(Scale::Small, 2);
        for codec in Codec::ALL {
            assert_eq!(batch.payload(*codec), batch.payload(*codec), "{codec}");
        }
    }
}
