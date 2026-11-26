//! The validated, ordered set of systems the driver executes.
//!
//! Registration order is not a business rule. [`SystemRegistry::new`] sorts the systems
//! by `(stage, SystemId)` and rejects the configurations that would make execution
//! ambiguous or unsound:
//!
//! * two systems with the same [`world_domain::SystemId`];
//! * a descriptor [`world_domain::SystemMetaDescriptor::validate`] refuses;
//! * a cadence of zero ticks, which would never run;
//! * two systems of the same stage that conflict on a lens, when at least one of them
//!   declares `parallel_safe: true`.
//!
//! A system listing the same lens in both `reads` and `writes` is *not* an error: that is
//! what a read-modify-write system looks like, and [`world_domain::SystemMetaDescriptor::validate`]
//! allows it for the same reason. The soundness rule is about two *different* systems that a
//! parallel scheduler could run at the same time, which is exactly what
//! [`SystemRegistry::parallel_conflicts`] enumerates.
//!
//! Within a stage, systems run in ascending [`world_domain::SystemId`] order. All systems run serially
//! in this slice, which is why all six shipped systems declare `parallel_safe: false`.

use core::fmt;

use world_domain::{Stage, StateLens, SystemId, SystemMetaDescriptor};

use crate::error::RegistryError;
use crate::system::System;

/// One state lens two systems in the same stage disagree about.
///
/// A conflict only matters when at least one of the two systems is `parallel_safe`, because
/// a future scheduler may then run the pair concurrently. [`SystemRegistry::new`] turns that
/// case into [`RegistryError::ParallelUnsafe`]; serial pairs may conflict freely.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParallelConflict {
    /// The stage both systems belong to.
    pub stage: Stage,
    /// The lower [`SystemId`] of the pair.
    pub a: SystemId,
    /// The higher [`SystemId`] of the pair.
    pub b: SystemId,
    /// The lens whose access pattern conflicts.
    pub lens: StateLens,
    /// Which access pattern conflicts on `lens`.
    pub kind: ConflictKind,
}

/// The access pattern that makes two systems in one stage conflict on a lens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictKind {
    /// Both systems write the lens; the last writer would win non-deterministically.
    WriteWrite,
    /// One system writes the lens while the other reads it; the reader could observe a
    /// half-applied tick.
    WriteRead,
}

impl ConflictKind {
    /// Stable rank used to order conflicts that share a pair and a lens.
    const fn rank(self) -> u8 {
        match self {
            Self::WriteWrite => 0,
            Self::WriteRead => 1,
        }
    }
}

/// An ordered, validated collection of simulation systems.
pub struct SystemRegistry {
    systems: Vec<Box<dyn System>>,
}

impl SystemRegistry {
    /// Validates `systems` and orders them by stage, then by system id.
    ///
    /// # Errors
    ///
    /// Returns [`RegistryError`] for a duplicate id, an invalid descriptor, an impossible
    /// cadence, or a lens conflict between a `parallel_safe` system and a peer of its stage.
    pub fn new(mut systems: Vec<Box<dyn System>>) -> Result<Self, RegistryError> {
        for system in &systems {
            let meta = system.meta();
            meta.validate()
                .map_err(|source| RegistryError::InvalidDescriptor {
                    id: meta.id,
                    source,
                })?;
            if meta.cadence.ticks() == 0 {
                return Err(RegistryError::ZeroCadence { id: meta.id });
            }
        }

        let mut seen: Vec<u16> = Vec::with_capacity(systems.len());
        for system in &systems {
            let id = system.meta().id;
            if seen.contains(&id.get()) {
                return Err(RegistryError::DuplicateSystemId { id });
            }
            seen.push(id.get());
        }

        systems.sort_by_key(|system| (system.meta().stage, system.meta().id));

        // Systems are sorted by stage, so once a peer moves past `a`'s stage no later pair
        // can share it. Pairs are visited in `(stage, a, b)` order and their conflicts in
        // `(lens, kind)` order, so the reported error is the first conflict a reader would
        // find in `parallel_conflicts` (restricted to pairs involving a parallel-safe system).
        for (index, first) in systems.iter().enumerate() {
            let first_meta = first.meta();
            for second in &systems[index + 1..] {
                let second_meta = second.meta();
                if second_meta.stage != first_meta.stage {
                    break;
                }
                if !first_meta.parallel_safe && !second_meta.parallel_safe {
                    continue;
                }
                let Some((lens, _kind)) =
                    lens_conflicts(first_meta, second_meta).into_iter().next()
                else {
                    continue;
                };
                let (id, peer) = if first_meta.parallel_safe {
                    (first_meta.id, second_meta.id)
                } else {
                    (second_meta.id, first_meta.id)
                };
                return Err(RegistryError::ParallelUnsafe {
                    id,
                    stage: first_meta.stage,
                    peer,
                    lens,
                });
            }
        }

        Ok(Self { systems })
    }

    /// Iterates every system in execution order.
    pub fn systems(&self) -> impl Iterator<Item = &dyn System> + '_ {
        self.systems.iter().map(|system| system.as_ref())
    }

    /// Iterates the systems of one stage, in execution order.
    pub fn systems_at(&self, stage: Stage) -> impl Iterator<Item = &dyn System> + '_ {
        let start = self
            .systems
            .partition_point(|system| system.meta().stage < stage);
        let end = self
            .systems
            .partition_point(|system| system.meta().stage <= stage);
        self.systems[start..end]
            .iter()
            .map(|system| system.as_ref())
    }

    /// Lists every lens conflict between two systems of the same stage.
    ///
    /// The result is ordered by stage, then by the `(a, b)` system id pair, then by lens
    /// discriminant, and finally by `kind.rank()` — a [`ConflictKind::WriteWrite`] conflict
    /// sorts before a [`ConflictKind::WriteRead`] conflict on the same pair and lens. The
    /// order is total, so it is stable enough to assert on. A lens that both systems write is
    /// reported once as [`ConflictKind::WriteWrite`] even if one of them also reads it: the
    /// strongest conflict on that lens is the one a scheduler has to avoid.
    ///
    /// Conflicts are legal for serial systems. Only a conflict involving a system whose
    /// descriptor sets `parallel_safe` is rejected, and [`SystemRegistry::new`] does that.
    #[must_use]
    pub fn parallel_conflicts(&self) -> Vec<ParallelConflict> {
        let mut conflicts = Vec::new();
        for (index, first) in self.systems.iter().enumerate() {
            let first_meta = first.meta();
            for second in &self.systems[index + 1..] {
                let second_meta = second.meta();
                if second_meta.stage != first_meta.stage {
                    break;
                }
                for (lens, kind) in lens_conflicts(first_meta, second_meta) {
                    conflicts.push(ParallelConflict {
                        stage: first_meta.stage,
                        a: first_meta.id,
                        b: second_meta.id,
                        lens,
                        kind,
                    });
                }
            }
        }
        conflicts.sort_by_key(|conflict| {
            (
                conflict.stage,
                conflict.a.get(),
                conflict.b.get(),
                conflict.lens.code(),
                conflict.kind.rank(),
            )
        });
        conflicts
    }

    /// Number of registered systems.
    #[must_use]
    pub fn len(&self) -> usize {
        self.systems.len()
    }

    /// Returns `true` when no system is registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.systems.is_empty()
    }
}

/// Lists the lens conflicts between two descriptors, ordered by lens discriminant.
///
/// The pair is unordered: every rule is evaluated from both sides, so calling this with the
/// arguments swapped yields the same conflicts. A lens both systems write is reported once as
/// [`ConflictKind::WriteWrite`]; the cross read/write cases are reported as
/// [`ConflictKind::WriteRead`].
fn lens_conflicts(
    first: &SystemMetaDescriptor,
    second: &SystemMetaDescriptor,
) -> Vec<(StateLens, ConflictKind)> {
    let mut conflicts = Vec::new();
    for lens in first.writes {
        if second.writes.contains(lens) {
            conflicts.push((*lens, ConflictKind::WriteWrite));
        } else if second.reads.contains(lens) {
            conflicts.push((*lens, ConflictKind::WriteRead));
        }
    }
    for lens in first.reads {
        // A lens `first` also writes was already reported as `WriteWrite` above; the write
        // subsumes the read, so it is not reported twice.
        if second.writes.contains(lens) && !first.writes.contains(lens) {
            conflicts.push((*lens, ConflictKind::WriteRead));
        }
    }
    conflicts.sort_by_key(|(lens, kind)| (lens.code(), kind.rank()));
    conflicts
}

impl fmt::Debug for SystemRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut list = f.debug_list();
        for system in &self.systems {
            let meta = system.meta();
            list.entry(&(meta.id, meta.stage, meta.cadence.ticks()));
        }
        list.finish()
    }
}
