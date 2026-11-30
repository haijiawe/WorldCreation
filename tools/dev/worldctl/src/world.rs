//! Exit codes for world building — the bridge itself lives in [`app_api::materialise`].
//!
//! Generating an archetype from a seed, digesting it and materialising it into a
//! [`world_sim::state::WorldState`] used to be implemented here, which meant the desktop app
//! could not create a world without shelling out to this CLI. The implementation moved to
//! [`app_api::materialise`]; what is left in this module is the one thing that is genuinely
//! this CLI's: the §5.4 rule 6 exit-code split (`2` for unusable input, `1` for a world that
//! contradicts itself).
//!
//! Nothing is duplicated: every function below forwards to `app-api` and translates its
//! [`ApiError`] into a [`ToolError`] whose *message* is the library's message verbatim, so the
//! CLI prints exactly what it printed before the move.

pub use app_api::materialise::{
    BEINGS_PER_LOCATION, GeneratedWorld, LOCATIONS_PER_REGION, StartPopulation, digest_hex,
    legal_archetypes,
};

use app_api::error::{ApiError, ErrorCode};
use world_gen::Archetype;
use world_sim::state::WorldState;

use crate::error::ToolError;

/// The `correlation_id` every materialisation call from this CLI is attributed to.
const CORRELATION_ID: &str = "worldctl";

/// Resolves an archetype name against [`Archetype::ALL`], as a §5.4 usage error when unknown.
///
/// # Errors
///
/// [`ToolError`] with exit code `2` naming the legal set.
pub fn parse_archetype(name: &str) -> Result<Archetype, ToolError> {
    app_api::materialise::parse_archetype(name, CORRELATION_ID).map_err(|error| tool_error(&error))
}

/// Generates a world for `archetype`/`seed`, optionally overriding the world name.
///
/// # Errors
///
/// [`ToolError`] with exit code `2` for a seed the generator rejects (`0`), a name the
/// generator rejects, or any generation failure.
pub fn generate(
    archetype: Archetype,
    seed: u64,
    name: Option<&str>,
) -> Result<GeneratedWorld, ToolError> {
    app_api::materialise::generate(archetype, seed, name, CORRELATION_ID)
        .map_err(|error| tool_error(&error))
}

/// Builds the initial [`WorldState`] for a generated world.
///
/// # Errors
///
/// [`ToolError`] with exit code `1` if an entity id cannot be minted, which would mean the
/// generated world has more than `ENTITY_ID_MAX_COUNTER` zones.
pub fn materialise(generated: &GeneratedWorld) -> Result<WorldState, ToolError> {
    app_api::materialise::materialise(generated, CORRELATION_ID).map_err(|error| tool_error(&error))
}

/// Builds the initial [`WorldState`] with an explicit start population (R20).
///
/// # Errors
///
/// [`ToolError`] with exit code `2` for a rejected `StartPopulation` (0, over cap, unknown
/// region) and `1` if the generated world cannot mint entity ids.
pub fn materialise_with_population(
    generated: &GeneratedWorld,
    start: &StartPopulation,
) -> Result<WorldState, ToolError> {
    app_api::materialise::materialise_with_population(generated, Some(start), CORRELATION_ID)
        .map_err(|error| tool_error(&error))
}

/// Maps an [`ApiError`] onto the §5.4 exit-code split.
///
/// A rejected argument is the invocation's fault, so the process exits `2`; anything else
/// means the world could not be built from input the CLI accepted, which is `1`. The message
/// is copied, not reformatted: [`ApiError`]'s `Display` prefixes the code and the correlation
/// id, and a CLI diagnostic that suddenly grew `INVALID_ARGUMENT [worldctl]:` would be a
/// behaviour change with no benefit to the reader.
#[must_use]
pub fn tool_error(error: &ApiError) -> ToolError {
    if error.code == ErrorCode::InvalidArgument {
        ToolError::usage(error.message.clone())
    } else {
        ToolError::contradiction(error.message.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_archetype_name_round_trips_through_the_parser() {
        for archetype in Archetype::ALL {
            let parsed = parse_archetype(archetype.as_str()).expect("a legal name parses");
            assert_eq!(parsed, archetype);
        }
    }

    #[test]
    fn an_unknown_archetype_lists_the_legal_set() {
        let error = parse_archetype("realistic_mars").expect_err("refused");
        assert_eq!(error.exit(), crate::Exit::Usage);
        for archetype in Archetype::ALL {
            assert!(
                error.message().contains(archetype.as_str()),
                "{} does not mention {}",
                error.message(),
                archetype.as_str()
            );
        }
    }

    #[test]
    fn generation_is_deterministic_for_a_seed_and_archetype() {
        let first = generate(Archetype::RealisticEarth, 1, None).expect("generates");
        let second = generate(Archetype::RealisticEarth, 1, None).expect("generates");
        assert_eq!(first.digest, second.digest);
        assert_eq!(first.world_id, second.world_id);

        let left = materialise(&first).expect("materialises");
        let right = materialise(&second).expect("materialises");
        assert_eq!(
            world_sim::projection::state_hash(&left),
            world_sim::projection::state_hash(&right)
        );
    }

    #[test]
    fn a_zero_seed_is_refused_as_a_usage_error() {
        let error = generate(Archetype::RealisticEarth, 0, None).expect_err("refused");
        assert_eq!(error.exit(), crate::Exit::Usage);
        assert!(error.message().contains("--seed"), "{}", error.message());
    }

    #[test]
    fn materialised_state_has_regions_locations_and_a_clock() {
        let generated = generate(Archetype::RealisticEarth, 1, None).expect("generates");
        let state = materialise(&generated).expect("materialises");
        assert!(!state.physical.regions.is_empty());
        assert_eq!(
            state.physical.locations.len(),
            state.physical.regions.len() * LOCATIONS_PER_REGION
        );
        assert_eq!(state.meta.world_id, generated.world_id);
        assert_eq!(state.meta.world_seed, 1);
        assert_eq!(state.meta.tick, world_domain::Tick::ZERO);
        assert_eq!(state.meta.revision, world_domain::Revision::ZERO);
        assert!(state.meta.clock.validate().is_ok());
        for location in state.physical.locations.values() {
            assert!(location.food_capacity.get() > 0);
            assert!(location.food_stock.get() > 0);
        }
        for region in state.physical.regions.values() {
            assert!(region.climate_code <= world_sim::state::CLIMATE_CODE_MAX);
        }
    }

    #[test]
    fn a_named_world_carries_the_name_into_the_state() {
        let generated = generate(Archetype::HighFantasy, 7, Some("Vespera")).expect("generates");
        let state = materialise(&generated).expect("materialises");
        assert_eq!(state.meta.name, "Vespera");
    }

    #[test]
    fn an_invalid_argument_maps_to_usage_and_an_internal_failure_to_contradiction() {
        let invalid = tool_error(&ApiError::invalid_argument("bad input", CORRELATION_ID));
        assert_eq!(invalid.exit(), crate::Exit::Usage);
        assert_eq!(invalid.message(), "bad input");

        let internal = tool_error(&ApiError::internal("broken world", CORRELATION_ID));
        assert_eq!(internal.exit(), crate::Exit::Contradiction);
        assert_eq!(internal.message(), "broken world");
    }

    #[test]
    fn the_legal_archetype_list_names_every_archetype() {
        let listed = legal_archetypes();
        for archetype in Archetype::ALL {
            assert!(listed.contains(archetype.as_str()), "{listed}");
        }
    }

    #[test]
    fn a_digest_is_printed_as_sixty_four_lowercase_hex_digits() {
        let digest = [0xab_u8; 32];
        let text = digest_hex(&digest);
        assert_eq!(text.len(), 64);
        assert_eq!(text, "ab".repeat(32));
    }
}
