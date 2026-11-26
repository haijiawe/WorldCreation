//! Identifiers: world, entity (with a deterministic allocator) and opaque
//! externally supplied identifiers.
//!
//! Invariants (`docs/05-domain-runtime-contracts.md` §2.1, §11):
//!
//! - entity ids come from a stable counter plus a kind, never from a UUID, the wall
//!   clock, a pointer address or a hash of anything;
//! - an [`EntityId`] is unique within its kind and is never reused;
//! - `WorldId` may be created from a generic UUID at world creation, but once created
//!   it is frozen into the snapshot and never participates in simulation decisions.

use core::fmt;

use crate::{DomainError, InvalidEntityIdReason};

closed_enum! {
    /// Stable entity kind discriminator.
    ///
    /// The numeric code is part of the frozen id layout: it occupies the top eight
    /// bits of every [`EntityId`] (eight bits remain free above
    /// [`ENTITY_ID_COUNTER_BITS`]). Codes never change; new kinds are appended with the
    /// next unused code, up to 255.
    pub enum EntityKind {
        /// The root universe aggregate above any single world.
        Universe = 0 => "universe",
        /// A star in the universe index.
        Star = 1 => "star",
        /// A planet inside a star system.
        Planet = 2 => "planet",
        /// A non-sapient individual or population of a species.
        Creature = 3 => "creature",
        /// A sapient individual with cognition and narrative fields.
        Being = 4 => "being",
        /// An organised faction: polity, guild, religion, movement.
        Faction = 5 => "faction",
        /// A settlement or built-up location.
        Settlement = 6 => "settlement",
        /// A manufactured or recovered object with persistent identity.
        Artifact = 7 => "artifact",
        /// A named geographic region on a planet: biome, basin, range, ocean.
        Region = 8 => "region",
        /// A specific place inside a region or settlement: a building, a site.
        Location = 9 => "location",
        /// A species-level population aggregate, as opposed to one [`Self::Creature`].
        CreatureSpecies = 10 => "creature_species",
        /// A share of the land inside one location: who holds it, what it may be used for
        /// (JOB-0096).
        Parcel = 11 => "parcel",
        /// A built work standing on a parcel: a house, a granary, a workshop (JOB-0096).
        Structure = 12 => "structure",
        /// A sown field on an arable parcel: one crop growing on one parcel (JOB-0102).
        Field = 13 => "field",
        /// 一群家畜：一个品种的一份存栏，养在牧场地块上（JOB-0103）。
        Herd = 14 => "herd",
        /// 一条矿脉：一块矿地上可以采的储量（JOB-0104）。
        Deposit = 15 => "deposit",
        /// 一辆载具：板车、小船或飞机，按载重运货（JOB-0104）。
        Vehicle = 16 => "vehicle",
    }
}

/// Number of low bits of an [`EntityId`] reserved for the per-kind counter.
pub const ENTITY_ID_COUNTER_BITS: u32 = 120;

/// Largest counter value that fits in an [`EntityId`].
pub const ENTITY_ID_MAX_COUNTER: u128 = (1u128 << ENTITY_ID_COUNTER_BITS) - 1;

/// Length in characters of the fixed base32 text form of an [`EntityId`].
pub const ENTITY_ID_TEXT_LEN: usize = 26;

/// RFC 4648 base32 alphabet, uppercase, without padding.
const BASE32_ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// A stable entity identifier.
///
/// Frozen 128-bit layout: the top eight bits hold [`EntityKind::code`], the low
/// [`ENTITY_ID_COUNTER_BITS`] bits hold a per-kind counter that starts at 1 and never
/// repeats. Because kinds are disjoint bit patterns and each counter is issued once,
/// ids are collision free by construction.
///
/// Text form: exactly [`ENTITY_ID_TEXT_LEN`] uppercase RFC 4648 base32 characters
/// (130 bits, of which the top two are always zero for ids produced by this crate).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntityId(u128);

impl EntityId {
    /// Build an id from a kind and a counter.
    ///
    /// # Errors
    ///
    /// Rejects counter `0` and counters beyond [`ENTITY_ID_MAX_COUNTER`].
    pub fn from_parts(kind: EntityKind, counter: u128) -> Result<Self, DomainError> {
        if counter == 0 {
            return Err(DomainError::InvalidEntityId {
                raw: 0,
                reason: InvalidEntityIdReason::ZeroCounter,
            });
        }
        if counter > ENTITY_ID_MAX_COUNTER {
            return Err(DomainError::InvalidEntityId {
                raw: counter,
                reason: InvalidEntityIdReason::CounterTooLarge { counter },
            });
        }
        Ok(Self(
            ((kind.code() as u128) << ENTITY_ID_COUNTER_BITS) | counter,
        ))
    }

    /// Validate and wrap a raw 128-bit identifier, for example one read from a snapshot.
    ///
    /// # Errors
    ///
    /// Rejects a zero counter and an unknown kind code instead of guessing.
    pub fn from_raw(raw: u128) -> Result<Self, DomainError> {
        let counter = raw & ENTITY_ID_MAX_COUNTER;
        if counter == 0 {
            return Err(DomainError::InvalidEntityId {
                raw,
                reason: InvalidEntityIdReason::ZeroCounter,
            });
        }
        let code = (raw >> ENTITY_ID_COUNTER_BITS) as u8;
        if EntityKind::from_code(code).is_none() {
            return Err(DomainError::InvalidEntityId {
                raw,
                reason: InvalidEntityIdReason::UnknownKind { code },
            });
        }
        Ok(Self(raw))
    }

    /// The raw 128-bit identifier.
    pub const fn raw(self) -> u128 {
        self.0
    }

    /// The kind encoded in this id.
    ///
    /// Infallible because every constructed id validated its kind code.
    pub fn kind(self) -> EntityKind {
        EntityKind::from_code(self.kind_code())
            .expect("EntityId invariant: kind code was validated on construction")
    }

    /// The raw kind code encoded in this id.
    pub const fn kind_code(self) -> u8 {
        (self.0 >> ENTITY_ID_COUNTER_BITS) as u8
    }

    /// The per-kind counter encoded in this id.
    pub const fn counter(self) -> u128 {
        self.0 & ENTITY_ID_MAX_COUNTER
    }

    /// The fixed-width base32 text form.
    pub fn to_base32(self) -> String {
        let mut text = String::with_capacity(ENTITY_ID_TEXT_LEN);
        for index in 0..ENTITY_ID_TEXT_LEN {
            let shift = 125 - 5 * index as u32;
            let digit = ((self.0 >> shift) & 0x1f) as usize;
            text.push(BASE32_ALPHABET[digit] as char);
        }
        text
    }

    /// Parse the fixed-width base32 text form.
    ///
    /// Accepts uppercase or lowercase input. Rejects wrong lengths, characters outside
    /// the alphabet, ids whose leading bits overflow the 128-bit space, a zero counter
    /// and unknown kind codes.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::InvalidIdentifier`] or [`DomainError::InvalidEntityId`].
    pub fn from_base32(text: &str) -> Result<Self, DomainError> {
        let bytes = text.as_bytes();
        if bytes.len() != ENTITY_ID_TEXT_LEN {
            return Err(DomainError::InvalidIdentifier {
                field: "EntityId",
                reason: "must be exactly 26 base32 characters",
            });
        }
        let mut raw: u128 = 0;
        for (index, byte) in bytes.iter().enumerate() {
            let value = decode_base32(*byte).ok_or(DomainError::InvalidIdentifier {
                field: "EntityId",
                reason: "contains a character outside the base32 alphabet",
            })?;
            if index == 0 && value >= 8 {
                return Err(DomainError::InvalidIdentifier {
                    field: "EntityId",
                    reason: "leading base32 digit overflows the 128-bit id space",
                });
            }
            let shift = 125 - 5 * index as u32;
            raw |= u128::from(value) << shift;
        }
        Self::from_raw(raw)
    }
}

impl fmt::Display for EntityId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.to_base32())
    }
}

impl serde::Serialize for EntityId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if serializer.is_human_readable() {
            serializer.serialize_str(&self.to_base32())
        } else {
            serializer.serialize_u128(self.0)
        }
    }
}

impl<'de> serde::Deserialize<'de> for EntityId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        if deserializer.is_human_readable() {
            let text =
                <std::borrow::Cow<'de, str> as serde::Deserialize<'de>>::deserialize(deserializer)?;
            Self::from_base32(text.as_ref()).map_err(<D::Error as serde::de::Error>::custom)
        } else {
            let raw = <u128 as serde::Deserialize<'de>>::deserialize(deserializer)?;
            Self::from_raw(raw).map_err(<D::Error as serde::de::Error>::custom)
        }
    }
}

fn decode_base32(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a'),
        b'2'..=b'7' => Some(byte - b'2' + 26),
        _ => None,
    }
}

/// Deterministic entity id allocator.
///
/// Holds one counter per [`EntityKind`]. Allocation is a pure function of the
/// allocator state and the kind, so two runs that replay the same allocation sequence
/// produce identical ids. There is no global state, no clock and no randomness.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityIdAllocator {
    counters: [u128; EntityKind::COUNT],
}

impl EntityIdAllocator {
    /// An allocator that has issued nothing yet.
    pub const fn new() -> Self {
        Self {
            counters: [0; EntityKind::COUNT],
        }
    }

    /// Restore an allocator from persisted per-kind counters (snapshot load path).
    ///
    /// # Errors
    ///
    /// Rejects a counter beyond [`ENTITY_ID_MAX_COUNTER`].
    pub fn from_counters(counters: [u128; EntityKind::COUNT]) -> Result<Self, DomainError> {
        for (index, counter) in counters.iter().enumerate() {
            if *counter > ENTITY_ID_MAX_COUNTER {
                let kind = EntityKind::ALL[index];
                return Err(DomainError::AllocatorCounterTooLarge {
                    counter: *counter,
                    kind,
                });
            }
        }
        Ok(Self { counters })
    }

    /// The per-kind counters, in [`EntityKind`] code order.
    pub const fn counters(&self) -> [u128; EntityKind::COUNT] {
        self.counters
    }

    /// The next id of `kind`, or `None` when that kind's counter is exhausted.
    ///
    /// Exhaustion returns `None` instead of wrapping, panicking or reusing an id.
    pub fn allocate(&mut self, kind: EntityKind) -> Option<EntityId> {
        let index = kind.code() as usize;
        let next = self.counters[index].checked_add(1)?;
        if next > ENTITY_ID_MAX_COUNTER {
            return None;
        }
        let id = EntityId::from_parts(kind, next).ok()?;
        self.counters[index] = next;
        Some(id)
    }

    /// How many ids of `kind` this allocator has issued.
    pub const fn issued_count(&self, kind: EntityKind) -> u128 {
        self.counters[kind.code() as usize]
    }

    /// The counter that the next [`Self::allocate`] call would consume.
    pub const fn next_counter(&self, kind: EntityKind) -> u128 {
        self.counters[kind.code() as usize].saturating_add(1)
    }
}

impl Default for EntityIdAllocator {
    fn default() -> Self {
        Self::new()
    }
}

impl serde::Serialize for EntityIdAllocator {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        <[u128; EntityKind::COUNT] as serde::Serialize>::serialize(&self.counters, serializer)
    }
}

impl<'de> serde::Deserialize<'de> for EntityIdAllocator {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let counters =
            <[u128; EntityKind::COUNT] as serde::Deserialize<'de>>::deserialize(deserializer)?;
        Self::from_counters(counters).map_err(<D::Error as serde::de::Error>::custom)
    }
}

/// A world identifier: 16 opaque bytes, frozen at world creation.
///
/// Text form: exactly 32 lowercase hexadecimal characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorldId([u8; 16]);

impl WorldId {
    /// Length of the text form in characters.
    pub const TEXT_LEN: usize = 32;

    /// Wrap raw bytes. This is the only construction path; it never derives bytes
    /// from a clock, a random source or a hash.
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// The raw bytes.
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    /// The lowercase hexadecimal text form.
    pub fn to_hex(self) -> String {
        let mut text = String::with_capacity(Self::TEXT_LEN);
        for byte in self.0 {
            text.push(hex_digit(byte >> 4));
            text.push(hex_digit(byte & 0x0f));
        }
        text
    }

    /// Parse the lower- or uppercase hexadecimal text form.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::InvalidIdentifier`] for wrong lengths or non-hex input.
    pub fn from_hex(text: &str) -> Result<Self, DomainError> {
        let bytes = text.as_bytes();
        if bytes.len() != Self::TEXT_LEN {
            return Err(DomainError::InvalidIdentifier {
                field: "WorldId",
                reason: "must be exactly 32 hexadecimal characters",
            });
        }
        let mut out = [0u8; 16];
        for (index, slot) in out.iter_mut().enumerate() {
            let high = decode_hex(bytes[index * 2]).ok_or(DomainError::InvalidIdentifier {
                field: "WorldId",
                reason: "contains a non-hexadecimal character",
            })?;
            let low = decode_hex(bytes[index * 2 + 1]).ok_or(DomainError::InvalidIdentifier {
                field: "WorldId",
                reason: "contains a non-hexadecimal character",
            })?;
            *slot = (high << 4) | low;
        }
        Ok(Self(out))
    }
}

impl fmt::Display for WorldId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.to_hex())
    }
}

impl serde::Serialize for WorldId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if serializer.is_human_readable() {
            serializer.serialize_str(&self.to_hex())
        } else {
            <[u8; 16] as serde::Serialize>::serialize(&self.0, serializer)
        }
    }
}

impl<'de> serde::Deserialize<'de> for WorldId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        if deserializer.is_human_readable() {
            let text =
                <std::borrow::Cow<'de, str> as serde::Deserialize<'de>>::deserialize(deserializer)?;
            Self::from_hex(text.as_ref()).map_err(<D::Error as serde::de::Error>::custom)
        } else {
            let bytes = <[u8; 16] as serde::Deserialize<'de>>::deserialize(deserializer)?;
            Ok(Self(bytes))
        }
    }
}

pub(crate) fn hex_digit(nibble: u8) -> char {
    match nibble {
        0..=9 => char::from(b'0' + nibble),
        _ => char::from(b'a' + (nibble - 10)),
    }
}

pub(crate) fn decode_hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Shared validation for opaque, externally supplied identifiers.
///
/// Accepts 1 to 64 printable ASCII bytes without spaces or control characters.
/// Leading and trailing whitespace is therefore rejected rather than trimmed: silently
/// repairing an id would break snapshot and replay identity.
fn validate_opaque_identifier(field: &'static str, value: &str) -> Result<(), DomainError> {
    let bytes = value.as_bytes();
    if bytes.is_empty() {
        return Err(DomainError::InvalidIdentifier {
            field,
            reason: "must not be empty",
        });
    }
    if bytes.len() > 64 {
        return Err(DomainError::InvalidIdentifier {
            field,
            reason: "must be at most 64 bytes",
        });
    }
    if bytes.iter().any(|byte| !(0x21..=0x7e).contains(byte)) {
        return Err(DomainError::InvalidIdentifier {
            field,
            reason: "must contain only printable ASCII without spaces or control characters",
        });
    }
    Ok(())
}

opaque_identifier! {
    /// Identifier of a single command submitted to a world (idempotency key).
    pub struct CommandId,
    "CommandId",
}

opaque_identifier! {
    /// Identifier of a single proposal submitted by a model, fallback or user.
    pub struct ProposalId,
    "ProposalId",
}

opaque_identifier! {
    /// Identifier of a long-running operation (save, load, replay, export, model run).
    pub struct OperationId,
    "OperationId",
}

opaque_identifier! {
    /// Identifier of a committed world fact, unique within its world.
    pub struct EventId,
    "EventId",
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// A minimal non human readable deserialiser.
    ///
    /// The real binary codec (postcard or bincode, see `docs/09-open-decisions.md` OPEN-19)
    /// is not a dependency of this crate, so the binary branch of the `serde` impls is
    /// exercised with this stand-in instead.
    struct RawNumber {
        wide: Option<u128>,
        narrow: Option<u8>,
    }

    impl RawNumber {
        const fn wide(value: u128) -> Self {
            Self {
                wide: Some(value),
                narrow: None,
            }
        }

        const fn narrow(value: u8) -> Self {
            Self {
                wide: None,
                narrow: Some(value),
            }
        }
    }

    impl<'de> serde::Deserializer<'de> for RawNumber {
        type Error = serde::de::value::Error;

        fn is_human_readable(&self) -> bool {
            false
        }

        fn deserialize_any<V>(self, _visitor: V) -> Result<V::Value, Self::Error>
        where
            V: serde::de::Visitor<'de>,
        {
            Err(<Self::Error as serde::de::Error>::custom(
                "binary branch must name its integer width",
            ))
        }

        fn deserialize_u128<V>(self, visitor: V) -> Result<V::Value, Self::Error>
        where
            V: serde::de::Visitor<'de>,
        {
            match self.wide {
                Some(value) => visitor.visit_u128(value),
                None => Err(<Self::Error as serde::de::Error>::custom(
                    "expected 128 bits",
                )),
            }
        }

        fn deserialize_u8<V>(self, visitor: V) -> Result<V::Value, Self::Error>
        where
            V: serde::de::Visitor<'de>,
        {
            match self.narrow {
                Some(value) => visitor.visit_u8(value),
                None => Err(<Self::Error as serde::de::Error>::custom("expected 8 bits")),
            }
        }

        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u16 u32 u64 f32 f64 char str string bytes byte_buf option
            unit unit_struct newtype_struct seq tuple tuple_struct map struct enum identifier
            ignored_any
        }
    }

    #[test]
    fn entity_kind_codes_are_frozen() {
        assert_eq!(EntityKind::ALL.len(), 17);
        assert_eq!(EntityKind::COUNT, 17);
        let expected = [
            (EntityKind::Universe, 0, "universe"),
            (EntityKind::Star, 1, "star"),
            (EntityKind::Planet, 2, "planet"),
            (EntityKind::Creature, 3, "creature"),
            (EntityKind::Being, 4, "being"),
            (EntityKind::Faction, 5, "faction"),
            (EntityKind::Settlement, 6, "settlement"),
            (EntityKind::Artifact, 7, "artifact"),
            (EntityKind::Region, 8, "region"),
            (EntityKind::Location, 9, "location"),
            (EntityKind::CreatureSpecies, 10, "creature_species"),
            (EntityKind::Parcel, 11, "parcel"),
            (EntityKind::Structure, 12, "structure"),
            (EntityKind::Field, 13, "field"),
            (EntityKind::Herd, 14, "herd"),
            (EntityKind::Deposit, 15, "deposit"),
            (EntityKind::Vehicle, 16, "vehicle"),
        ];
        for (kind, code, text) in expected {
            assert_eq!(kind.code(), code, "kind code changed for {text}");
            assert_eq!(kind.as_str(), text);
            assert_eq!(EntityKind::from_code(code), Some(kind));
            assert_eq!(EntityKind::from_text(text), Some(kind));
        }
        assert_eq!(EntityKind::from_code(17), None);
        assert_eq!(EntityKind::from_text("hull"), None);
    }

    #[test]
    fn entity_id_round_trips_through_base32() {
        for kind in EntityKind::ALL.iter().copied() {
            for counter in [1u128, 2, 999, ENTITY_ID_MAX_COUNTER] {
                let id = EntityId::from_parts(kind, counter).expect("valid parts");
                let text = id.to_base32();
                assert_eq!(text.len(), ENTITY_ID_TEXT_LEN);
                assert!(
                    text.bytes().all(|byte| BASE32_ALPHABET.contains(&byte)),
                    "non-base32 character in {text}"
                );
                assert_eq!(EntityId::from_base32(&text), Ok(id));
                assert_eq!(EntityId::from_base32(&text.to_lowercase()), Ok(id));
                assert_eq!(id.kind(), kind);
                assert_eq!(id.counter(), counter);
                assert_eq!(EntityId::from_raw(id.raw()), Ok(id));
            }
        }
    }

    #[test]
    fn entity_id_rejects_invalid_parts() {
        assert!(matches!(
            EntityId::from_parts(EntityKind::Being, 0),
            Err(DomainError::InvalidEntityId {
                reason: InvalidEntityIdReason::ZeroCounter,
                ..
            })
        ));
        assert!(matches!(
            EntityId::from_parts(EntityKind::Being, ENTITY_ID_MAX_COUNTER + 1),
            Err(DomainError::InvalidEntityId {
                reason: InvalidEntityIdReason::CounterTooLarge { .. },
                ..
            })
        ));
        assert!(matches!(
            EntityId::from_raw(u128::from(EntityKind::COUNT as u8) << ENTITY_ID_COUNTER_BITS),
            Err(DomainError::InvalidEntityId {
                reason: InvalidEntityIdReason::ZeroCounter,
                ..
            })
        ));
        assert!(matches!(
            EntityId::from_raw((17u128 << ENTITY_ID_COUNTER_BITS) | 1),
            Err(DomainError::InvalidEntityId {
                reason: InvalidEntityIdReason::UnknownKind { code: 17 },
                ..
            })
        ));
    }

    #[test]
    fn entity_id_rejects_malformed_base32() {
        let id = EntityId::from_parts(EntityKind::Being, 1).expect("valid");
        let text = id.to_base32();
        assert!(EntityId::from_base32("").is_err());
        assert!(EntityId::from_base32(&text[..25]).is_err());
        assert!(EntityId::from_base32(&format!("{text}A")).is_err());
        assert!(EntityId::from_base32(&text.replace('A', "0")).is_err());
        // Leading digit above 'H' sets bits outside the 128-bit id space.
        assert!(EntityId::from_base32(&format!("Z{}", &text[1..])).is_err());
        // Valid characters but a zero counter and an unknown kind code.
        assert!(EntityId::from_base32(&"A".repeat(ENTITY_ID_TEXT_LEN)).is_err());
        assert!(EntityId::from_base32(&format!("I{}", "A".repeat(25))).is_err());
    }

    #[test]
    fn allocator_is_deterministic_and_kind_isolated() {
        let mut first = EntityIdAllocator::new();
        let mut second = EntityIdAllocator::new();
        let mut by_kind: Vec<EntityId> = Vec::new();
        for kind in EntityKind::ALL.iter().copied() {
            let a = first.allocate(kind).expect("first id");
            let b = second.allocate(kind).expect("first id");
            assert_eq!(a, b, "allocator is not deterministic for {kind}");
            assert_eq!(a.counter(), 1, "counter must start at 1");
            assert_eq!(a.kind(), kind);
            by_kind.push(a);
        }
        let unique: BTreeSet<EntityId> = by_kind.iter().copied().collect();
        assert_eq!(unique.len(), EntityKind::COUNT, "kinds must not collide");

        let mut allocator = EntityIdAllocator::new();
        for expected in 1..=3u128 {
            assert_eq!(
                allocator.allocate(EntityKind::Being).expect("id").counter(),
                expected
            );
        }
        assert_eq!(allocator.issued_count(EntityKind::Being), 3);
        assert_eq!(allocator.next_counter(EntityKind::Being), 4);
        assert_eq!(allocator.issued_count(EntityKind::Star), 0);
        assert_eq!(
            allocator.allocate(EntityKind::Star).expect("id").counter(),
            1,
            "counters are per kind"
        );
    }

    #[test]
    fn allocator_has_no_collisions_over_a_large_range() {
        const PER_KIND: u128 = 100_000;
        let mut allocator = EntityIdAllocator::new();
        let mut seen: BTreeSet<u128> = BTreeSet::new();
        for _ in 0..PER_KIND {
            for kind in EntityKind::ALL.iter().copied() {
                let id = allocator.allocate(kind).expect("id space is large");
                assert!(seen.insert(id.raw()), "duplicate id {id}");
            }
        }
        assert_eq!(seen.len(), (PER_KIND as usize) * EntityKind::COUNT);
    }

    #[test]
    fn allocator_exhaustion_returns_none() {
        let mut counters = [0u128; EntityKind::COUNT];
        counters[EntityKind::Being.code() as usize] = ENTITY_ID_MAX_COUNTER;
        let mut allocator = EntityIdAllocator::from_counters(counters).expect("valid counters");
        assert_eq!(allocator.allocate(EntityKind::Being), None);
        assert_eq!(
            allocator.issued_count(EntityKind::Being),
            ENTITY_ID_MAX_COUNTER,
            "a failed allocation must not consume a counter"
        );
        assert!(allocator.allocate(EntityKind::Star).is_some());
    }

    #[test]
    fn allocator_rejects_oversized_restored_counters() {
        let mut counters = [0u128; EntityKind::COUNT];
        counters[EntityKind::Star.code() as usize] = ENTITY_ID_MAX_COUNTER + 1;
        assert!(matches!(
            EntityIdAllocator::from_counters(counters),
            Err(DomainError::AllocatorCounterTooLarge {
                kind: EntityKind::Star,
                ..
            })
        ));
    }

    #[test]
    fn allocator_round_trips_through_json_and_rejects_corrupt_state() {
        let mut allocator = EntityIdAllocator::new();
        allocator.allocate(EntityKind::Being).expect("id");
        allocator.allocate(EntityKind::Being).expect("id");
        allocator.allocate(EntityKind::Planet).expect("id");
        let json = serde_json::to_string(&allocator).expect("serialize");
        let back: EntityIdAllocator = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, allocator);
        assert!(
            serde_json::from_str::<EntityIdAllocator>("[0,0,0,0,1,0,0,0,0,0,0,0,0,0,0,0,0]")
                .is_ok()
        );
        assert!(
            serde_json::from_str::<EntityIdAllocator>(
                "[0,0,0,0,0,0,0,1329227995784915872903807060280344576,0,0,0,0,0,0,0,0,0]"
            )
            .is_err(),
            "counter beyond the id space must be rejected on load"
        );
        assert!(
            serde_json::from_str::<EntityIdAllocator>("[0,0,0,0,1,0,0,0,0,0]").is_err(),
            "a counter array shorter than EntityKind::COUNT must be rejected on load"
        );
    }

    #[test]
    fn world_id_round_trips_through_hex_and_json() {
        let bytes: [u8; 16] = [
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee, 0xff,
        ];
        let id = WorldId::from_bytes(bytes);
        assert_eq!(id.to_hex(), "00112233445566778899aabbccddeeff");
        assert_eq!(id.to_string(), id.to_hex());
        assert_eq!(WorldId::from_hex(&id.to_hex()), Ok(id));
        assert_eq!(WorldId::from_hex(&id.to_hex().to_uppercase()), Ok(id));
        assert!(WorldId::from_hex("0011").is_err());
        assert!(WorldId::from_hex(&"g".repeat(32)).is_err());

        let json = serde_json::to_string(&id).expect("serialize");
        assert_eq!(json, "\"00112233445566778899aabbccddeeff\"");
        assert_eq!(
            serde_json::from_str::<WorldId>(&json).expect("deserialize"),
            id
        );
        assert!(serde_json::from_str::<WorldId>("\"not-hex\"").is_err());
    }

    #[test]
    fn opaque_identifiers_are_validated_and_preserved() {
        assert!(CommandId::new("").is_err());
        assert!(CommandId::new("has space").is_err());
        assert!(CommandId::new("has\ttab").is_err());
        assert!(CommandId::new("trailing ").is_err());
        assert!(CommandId::new("x".repeat(65)).is_err());
        let id = CommandId::new("cmd_0123456789abcdef0123456789abcdef").expect("valid id");
        assert_eq!(id.as_str(), "cmd_0123456789abcdef0123456789abcdef");
        assert_eq!(id.to_string(), id.as_str());
        let _: ProposalId = ProposalId::new("prp_1").expect("valid");
        let _: OperationId = OperationId::new("op.save.1").expect("valid");
        let _: EventId = EventId::new("evt_1").expect("valid");
    }

    #[test]
    fn opaque_identifiers_serialize_as_their_text_and_reject_invalid_json() {
        let id = OperationId::new("op_1").expect("valid");
        let json = serde_json::to_string(&id).expect("serialize");
        assert_eq!(json, "\"op_1\"");
        assert_eq!(
            serde_json::from_str::<OperationId>(&json).expect("deserialize"),
            id
        );
        assert!(serde_json::from_str::<OperationId>("\"\"").is_err());
        assert!(serde_json::from_str::<OperationId>("\"a b\"").is_err());
    }

    #[test]
    fn entity_kind_and_entity_id_use_text_in_json_and_codes_in_binary() {
        assert_eq!(
            serde_json::to_string(&EntityKind::Being).expect("serialize"),
            "\"being\""
        );
        assert!(serde_json::from_str::<EntityKind>("\"hull\"").is_err());
        assert!(serde_json::from_str::<EntityKind>("\"Being\"").is_err());

        let id = EntityId::from_parts(EntityKind::Being, 1).expect("valid");
        assert_eq!(
            serde_json::to_string(&id).expect("serialize"),
            format!("\"{id}\"")
        );
        assert_eq!(
            serde_json::from_str::<EntityId>(&format!("\"{id}\"")).expect("deserialize"),
            id
        );

        // Binary branch: a non human readable deserialiser must read the numeric form. A
        // minimal stand-in is used because the real binary codec (postcard/bincode) is not a
        // dependency of this crate (see OPEN-19 in docs/09-open-decisions.md).
        let raw: u128 = id.raw();
        let binary = <EntityId as serde::Deserialize>::deserialize(RawNumber::wide(raw));
        assert_eq!(binary.expect("binary id"), id);
        assert!(
            <EntityId as serde::Deserialize>::deserialize(RawNumber::wide(0)).is_err(),
            "counter zero must be rejected on the binary path too"
        );

        let kind_from_code = <EntityKind as serde::Deserialize>::deserialize(RawNumber::narrow(4));
        assert_eq!(kind_from_code.expect("kind"), EntityKind::Being);
        let unknown = <EntityKind as serde::Deserialize>::deserialize(RawNumber::narrow(17));
        assert!(unknown.is_err(), "unknown kind code must be rejected");

        // A human readable deserialiser must not accept the numeric form.
        assert!(serde_json::from_str::<EntityId>("5316911983139663491615228241121378305").is_err());
        assert!(serde_json::from_str::<EntityKind>("4").is_err());
    }
}
