//! The technology ladder, defined once.
//!
//! # Why this lives here
//!
//! The ladder crosses the generator/simulation boundary: `world-gen` decides which rungs a
//! freshly generated world starts with, and `world-sim` decides which rung may be discovered
//! next. Neither crate may depend on the other (`docs/dependency-rules.json`), so each used to
//! declare the ladder itself — `world_gen::layers::civilization::TechId` and
//! `world_sim::society::TechNode`. Two declarations of one vocabulary is one declaration too
//! many, and they had already drifted: `TechNode::as_str` returned `"Fire"`/`"SteamPower"`
//! while `TechId`'s returned `"fire"`/`"steam_power"`, so a conversion that matched the two by
//! name — the conversion their own documentation described — failed on all eight rungs.
//!
//! The ladder now lives here, where both crates can reach it, and both re-export it under
//! their own name:
//!
//! - `world_sim::society::TechNode`
//! - `world_gen::layers::civilization::TechId`
//!
//! They are the same type, so a spelling or an ordering can no longer disagree: any change
//! here is seen by both sides, and a side that reintroduces a private copy fails to compile
//! against the shared one.
//!
//! # Wire format
//!
//! This is a `closed_enum!` vocabulary like the rest of the crate: human-readable formats
//! store the stable text name (`"fire"` .. `"spaceflight"`), binary formats store the
//! declared `u8` code (`0` .. `7`). The text names are the ones `world-gen` has been writing
//! into generated worlds since JOB-0008, so the generator's bytes do not move.

closed_enum! {
    /// One rung of the technology ladder.
    ///
    /// The ladder is **prefix-closed**: a node can only be discovered once every earlier
    /// node has been, so "the world knows `Writing`" really does imply "the world knows
    /// `Fire`". [`TechNode::prerequisites`] is the slice that makes the rule visible, and
    /// the simulation refuses a discovery that skips a rung.
    ///
    /// The declaration order *is* the ladder order, and the code is the position: append new
    /// rungs with the next unused code, never renumber an existing one.
    pub enum TechNode {
        /// Controlled fire.
        Fire = 0 => "fire",
        /// Deliberate cultivation.
        Agriculture = 1 => "agriculture",
        /// Smelting and working metal.
        Metallurgy = 2 => "metallurgy",
        /// Recording language outside a head.
        Writing = 3 => "writing",
        /// Turning heat into motion.
        SteamPower = 4 => "steam_power",
        /// Turning motion into current.
        Electricity = 5 => "electricity",
        /// Programmable calculation.
        Computing = 6 => "computing",
        /// Leaving the world.
        Spaceflight = 7 => "spaceflight",
    }
}

impl TechNode {
    /// Every rung that must be discovered before this one.
    ///
    /// Sliced from [`TechNode::ALL`], so the prefix is defined once, in one order, and the
    /// length is the node's own code rather than a second table.
    #[must_use]
    pub fn prerequisites(self) -> &'static [Self] {
        let end = usize::from(self.code());
        &Self::ALL[..end]
    }

    /// The rung after this one, or `None` at [`TechNode::Spaceflight`].
    #[must_use]
    pub fn next(self) -> Option<Self> {
        Self::from_code(self.code().checked_add(1)?)
    }
}

impl Default for TechNode {
    /// The ladder starts at [`TechNode::Fire`], the one rung a fresh world is assumed to know.
    fn default() -> Self {
        Self::Fire
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// The eight text names, written out once, as the frozen wire contract.
    ///
    /// This list is deliberately hand-written: it is the *pin*, not a second definition. A
    /// new rung, a renamed rung or a reordered rung makes this test fail instead of silently
    /// changing the bytes of every stored world.
    const FROZEN_TEXT: [&str; 8] = [
        "fire",
        "agriculture",
        "metallurgy",
        "writing",
        "steam_power",
        "electricity",
        "computing",
        "spaceflight",
    ];

    #[test]
    fn every_code_is_its_position_in_all() {
        assert_eq!(TechNode::ALL.len(), TechNode::COUNT);
        for (position, tech) in TechNode::ALL.iter().enumerate() {
            assert_eq!(
                usize::from(tech.code()),
                position,
                "{} is not at ladder position {position}",
                tech.as_str()
            );
            assert_eq!(TechNode::from_code(tech.code()), Some(*tech));
            assert_eq!(TechNode::from_text(tech.as_str()), Some(*tech));
        }

        // One past the last rung is rejected on both decode paths: a payload from a newer
        // build fails loudly instead of aliasing an older rung.
        let past_the_end = u8::try_from(TechNode::COUNT).expect("eight rungs fit in a u8");
        assert_eq!(TechNode::from_code(past_the_end), None);
        assert_eq!(TechNode::from_code(u8::MAX), None);
        assert_eq!(TechNode::from_text("steamPower"), None);
        assert_eq!(TechNode::from_text("SteamPower"), None);
    }

    #[test]
    fn the_text_names_are_frozen_and_unique() {
        let actual: Vec<&str> = TechNode::ALL.iter().map(|tech| tech.as_str()).collect();
        assert_eq!(
            actual,
            FROZEN_TEXT.to_vec(),
            "the human-readable text names are part of the wire format"
        );

        let unique: BTreeSet<&str> = TechNode::ALL.iter().map(|tech| tech.as_str()).collect();
        assert_eq!(unique.len(), TechNode::COUNT, "two rungs share a text name");
    }

    #[test]
    fn the_ladder_is_prefix_closed_and_walks_from_bottom_to_top() {
        for (position, tech) in TechNode::ALL.iter().enumerate() {
            assert_eq!(tech.prerequisites().len(), position);
            assert_eq!(tech.prerequisites(), &TechNode::ALL[..position]);
        }
        assert_eq!(TechNode::Fire.prerequisites(), &[]);

        let mut walked = vec![TechNode::Fire];
        while let Some(next) = walked.last().copied().and_then(TechNode::next) {
            walked.push(next);
        }
        assert_eq!(walked, TechNode::ALL.to_vec());
        assert_eq!(TechNode::Spaceflight.next(), None);
    }

    #[test]
    fn the_default_is_the_first_rung() {
        assert_eq!(TechNode::default(), TechNode::Fire);
        assert_eq!(TechNode::ALL.first().copied(), Some(TechNode::default()));
    }
}
