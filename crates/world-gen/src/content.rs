//! The bridge between the content data pack and generation.
//!
//! [`crate::layers`] must not read `assets/content` itself: a layer that reached
//! into JSON would make "which numbers came from data and which from code"
//! unanswerable, and would let a content edit silently change a frozen output.
//! Instead [`ResolvedContent`] is built once per generation, from the archetype
//! the recipe names, and handed to the layers that need data.
//!
//! Everything here borrows out of one [`ContentPack`], so resolution allocates
//! nothing and cannot drift from the pack the process loaded.

use world_content::{
    ArchetypeTemplate, BiosphereRules, ContentPack, NamePattern, NamingRules, SpeciesTemplate,
    Syllables,
};

use crate::config::Archetype;
use crate::error::GenError;

/// The slice of the content pack one generation needs, resolved for its archetype.
#[derive(Debug, Clone, Copy)]
pub struct ResolvedContent<'a> {
    /// The archetype's template: climate bias, meta-physics bias and defaults.
    pub archetype: &'a ArchetypeTemplate,
    /// The archetype being generated.
    ///
    /// Kept alongside the template because the template only carries the JSON id
    /// (`template.archetype: String`), while code that must branch on the
    /// archetype — the naming resolver, for one — needs the typed variant.
    pub archetype_id: Archetype,
    /// Food-web and habitat rules (L4).
    pub biosphere: &'a BiosphereRules,
    /// Naming channels and per-archetype pattern preferences (L5).
    pub naming: &'a NamingRules,
    /// Every species template the biosphere may draw from (L4).
    pub species: &'a [SpeciesTemplate],
    /// Every naming pattern, for the resolver that turns a channel into a name.
    pub patterns: &'a [NamePattern],
    /// The syllable inventory that resolver consumes (L5).
    pub syllables: &'a Syllables,
}

impl<'a> ResolvedContent<'a> {
    /// Resolves the content for `archetype`.
    ///
    /// # Errors
    ///
    /// [`GenError::Content`] when the pack has no template for `archetype`. The pack
    /// ships all eleven archetypes and [`ContentPack::embedded`] already validates
    /// their ids, so this firing means content and code disagree — an authoring bug,
    /// not a recipe bug.
    pub fn resolve(pack: &'a ContentPack, archetype: Archetype) -> Result<Self, GenError> {
        let id = archetype.as_str();
        let template = pack.archetype(id).ok_or_else(|| {
            GenError::content(
                "templates/world.json",
                format!("no archetype template for `{id}`"),
            )
        })?;
        Ok(Self {
            archetype: template,
            archetype_id: archetype,
            biosphere: pack.biosphere_rules(),
            naming: pack.naming_rules(),
            species: pack.species_templates(),
            patterns: pack.patterns(),
            syllables: pack.syllables(),
        })
    }

    /// The naming patterns this archetype prefers, in content order.
    ///
    /// The pack lists per-archetype pattern preferences in `rules/naming.json`; a
    /// pattern id that names no pattern is an authoring bug the pack loader already
    /// rejects, so missing patterns are simply skipped here.
    #[must_use]
    pub fn archetype_patterns(&self) -> Vec<&'a NamePattern> {
        let Some(ids) = self
            .naming
            .archetype_patterns
            .get(self.archetype_id.as_str())
        else {
            return Vec::new();
        };
        ids.iter()
            .filter_map(|id| self.patterns.iter().find(|pattern| &pattern.id == id))
            .collect()
    }
}
