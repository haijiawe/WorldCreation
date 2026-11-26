//! The star-map read channel (`jobs/JOB-0006-universe-and-star-map/contract.md` §4.3).
//!
//! [`universe_map`] answers one page of the §4.3 star map: the systems of a
//! [`world_gen::Universe`] with their stars, plus one coarse row per planet. It is a
//! *read* projection: it composes the generator, it never mutates a world and never
//! opens a session (that is [`crate::projection`]'s job).
//!
//! # What must not cross this seam
//!
//! `PlanetRecord::detail` is a whole `WorldOutput` — seven layers, hundreds of
//! kilobytes for one planet. §4.3 is explicit that the map carries the map, not the
//! worlds, so [`PlanetRow`] copies the summary fields and nothing else, and
//! [`UniverseTotals`] answers "how many planets are there" without listing a byte of
//! content. `tests/universe_map.rs` pins both the field set and the encoded size.
//!
//! # Regenerate, never cache
//!
//! §4.3 requires every call to regenerate the universe, because no universe store
//! exists yet (that is a later slice). The default shape (8 systems × 4 planets) with
//! the default archetype keeps one call inside the §4.3 budget ("P95 < 50 ms at 64 ×
//! 12, generation and encoding included"); the shape is deliberately *not* a request
//! field, so a caller cannot ask for a slower universe than the contract measured.
//!
//! # Contract mapping
//!
//! | §4.3 rule | enforced by |
//! | --- | --- |
//! | `universe_seed` is a decimal `u64` and never `"0"` | [`parse_universe_seed`] |
//! | `limit` defaults to [`DEFAULT_LIMIT`]; `0` and `> `[`MAX_LIMIT`] are `INVALID_ARGUMENT` | [`effective_limit`] |
//! | `cursor` is an `s<system_index>` minted by the previous page | [`parse_cursor_index`], [`check_cursor_range`] |
//! | `next_cursor` only when a later system exists | [`build_page`] |
//! | `detail` never crosses IPC | [`planet_row`] |
//! | `mean_temperature_milli_c` is the Q20 raw value, never a float | [`planet_row`] |
//! | a page over the 256 KiB budget fails instead of dropping rows | [`enforce_payload_budget`] |
//! | `truncated_planets` stays honest | [`build_page`] (always `0`: nothing is dropped) |

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::error::{ApiError, ErrorCode};
use crate::projection::MAX_PAGE_BYTES;
use world_gen::{PlanetLod, PlanetRecord, StarSystem, Universe, UniverseSeed};

/// The default page size: §4.3 fixes it at 16 systems.
pub const DEFAULT_LIMIT: u32 = 16;

/// The largest page §4.3 allows: 64 systems. A larger `limit` is refused, never
/// silently clamped, because a silently clamped page looks like a short last page.
pub const MAX_LIMIT: u32 = 64;

/// Correlation id used by callers that have none (tests, and any non-host caller).
pub const UNBOUND_CORRELATION_ID: &str = "universe_map";

/// The view name this module reports in over-budget errors.
const VIEW: &str = "universe_map";

/// Prefix of every cursor this module mints: `s<system_index>`.
const CURSOR_PREFIX: &str = "s";

/// A star-map request (§4.3.1).
///
/// The request deliberately carries no shape parameter: §4.3 fixes the generated
/// shape to the default one, so a client cannot ask for a universe that is more
/// expensive than the budget the contract measured.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct UniverseMapRequest {
    /// The universe seed as a decimal `u64` string.
    ///
    /// Text, not a number: JSON numbers are doubles above 2^53 and would round a
    /// `u64` seed. `"0"` is refused — the generator has no universe at seed 0.
    pub universe_seed: String,
    /// The previous page's `next_cursor`, or `None` for the first page.
    #[serde(default)]
    pub cursor: Option<String>,
    /// Requested systems per page; `None` means [`DEFAULT_LIMIT`].
    #[serde(default)]
    pub limit: Option<u32>,
}

/// One page of the star map (§4.3.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct UniverseMapPage {
    /// The seed, echoed in canonical decimal so a client never has to normalise it.
    pub universe_seed: String,
    /// Generator version of the focused world this map was generated with.
    pub generator_version: u32,
    /// Content dataset version of the focused world.
    pub dataset_version: u32,
    /// Counts for the **whole** universe, not for this page.
    pub totals: UniverseTotals,
    /// This page's systems, `system_index` ascending and contiguous.
    pub systems: Vec<StarSystemRow>,
    /// Cursor for the next page. `None` when this page reaches the last system —
    /// including when the page happens to be exactly full.
    pub next_cursor: Option<String>,
    /// Planets dropped to fit the payload budget.
    ///
    /// Always `0` in this slice: an over-budget page fails with
    /// `PROJECTION_PAYLOAD_TOO_LARGE` instead of losing rows, so the count never has
    /// anything to report. The field exists because §4.3 freezes it.
    pub truncated_planets: u32,
}

/// Universe-wide counts (§4.3.1): the map's "how big is this" line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct UniverseTotals {
    /// Number of star systems.
    pub systems: u32,
    /// Number of planets across every system.
    pub planets: u32,
    /// Planets with a full `WorldOutput`.
    pub full: u32,
    /// Planets generated at reduced LOD.
    pub reduced: u32,
    /// Planets generated at aggregate LOD.
    pub aggregate: u32,
}

/// One star system of the map (§4.3.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct StarSystemRow {
    /// Position in the universe; equals the index into the generator's systems.
    pub system_index: u32,
    /// The system's world seed as a decimal string, for a later "open this world".
    pub world_seed: String,
    /// The star.
    pub star: StarRow,
    /// Planets in orbital order, `orbit_index` ascending.
    pub planets: Vec<PlanetRow>,
}

/// One star of the map (§4.3.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct StarRow {
    /// Display name.
    pub name: String,
    /// Spectral class as its one-letter symbol (`"O"`..`"M"`).
    pub spectral_class: String,
    /// Luminosity in thousandths of Sol (`1000` = Sol).
    pub luminosity_milli: u32,
    /// Age in thousandths of a gigayear.
    pub age_gyr_milli: u32,
}

/// One planet of the map (§4.3.1).
///
/// A summary, never a world: there is no `detail` here and there must not be one
/// (see the module docs).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PlanetRow {
    /// Stable identity, 26 uppercase base32 characters (§5.3.1).
    pub planet_id: String,
    /// Display name.
    pub name: String,
    /// 0-based orbital position inside its system.
    pub orbit_index: u8,
    /// `"full" | "reduced" | "aggregate"`.
    pub lod: String,
    /// `"rocky" | "gas_giant" | "ice" | "ocean" | "barren"`.
    pub kind: String,
    /// Mean surface temperature as the stored Q20 fixed-point raw value.
    ///
    /// Not degrees Celsius and not a float: the wire name is frozen by §4.3, the unit
    /// is the generator's `Fixed` raw integer, and converting to `f64` would round the
    /// stored value.
    pub mean_temperature_milli_c: i64,
    /// Mass in thousandths of an Earth mass.
    pub mass_earth_milli: u32,
    /// Whether the planet has a biosphere. Always `false` at aggregate LOD, where the
    /// generator has not looked.
    pub has_life: bool,
}

/// One page of the §4.3.1 star map.
///
/// # Errors
///
/// - `INVALID_ARGUMENT` for a seed that is not a canonical decimal `u64` or is `"0"`,
///   a `limit` of `0` or above [`MAX_LIMIT`], or a cursor this module did not mint
///   (wrong shape, leading zeros, `s0`, or one pointing past the last system).
/// - `INTERNAL` if the generator cannot build the universe, or the focused world is
///   missing (a generator invariant, not an input error).
/// - `PROJECTION_PAYLOAD_TOO_LARGE` if the encoded page exceeds [`MAX_PAGE_BYTES`];
///   the caller is expected to ask for fewer systems.
pub fn universe_map(request: &UniverseMapRequest) -> Result<UniverseMapPage, ApiError> {
    universe_map_with_correlation_id(request, UNBOUND_CORRELATION_ID)
}

/// [`universe_map`] with the host's correlation id.
///
/// Validation order is fixed so that a request with several defects always reports
/// the same one: seed, then `limit`, then the cursor's grammar, then (once the
/// universe exists and its size is known) the cursor's range, then the payload
/// budget. Only the first failure is reported.
pub fn universe_map_with_correlation_id(
    request: &UniverseMapRequest,
    correlation_id: &str,
) -> Result<UniverseMapPage, ApiError> {
    let seed = parse_universe_seed(&request.universe_seed, correlation_id)?;
    let limit = effective_limit(request.limit, correlation_id)?;

    // Grammar before generation: a malformed cursor is answerable without work.
    let cursor_text = request.cursor.as_deref();
    let cursor_index = match cursor_text {
        Some(text) => Some(parse_cursor_index(text, correlation_id)?),
        None => None,
    };

    let universe = Universe::generate_defaults(seed).map_err(|error| {
        ApiError::internal(
            format!(
                "the generator could not build universe seed {}: {error}",
                seed.get()
            ),
            correlation_id,
        )
    })?;

    let total_systems = saturating_u32(universe.system_count());
    let start = match (cursor_index, cursor_text) {
        (Some(index), Some(text)) => {
            check_cursor_range(index, total_systems, text, correlation_id)?
        }
        _ => 0,
    };

    let (generator_version, dataset_version) = versions_of(&universe, correlation_id)?;
    let page = build_page(&universe, start, limit, generator_version, dataset_version);

    enforce_payload_budget(page, limit, correlation_id)
}

// ---------------------------------------------------------------------------
// Request validation
// ---------------------------------------------------------------------------

/// Parses `universe_seed` (§4.3: a decimal `u64`, never `"0"`).
///
/// The accepted form is the canonical one — decimal digits only, no sign, no
/// whitespace, no leading zeros — the same discipline [`crate::projection`] applies to
/// every `u64` on the wire, so one seed has exactly one text form. `"0"` is refused by
/// [`UniverseSeed::new`], which is the generator's own rule.
fn parse_universe_seed(text: &str, correlation_id: &str) -> Result<UniverseSeed, ApiError> {
    let Some(raw) = parse_canonical_u64(text) else {
        return Err(ApiError::invalid_argument(
            format!(
                "universe_seed must be a canonical decimal u64 (digits only, no sign, no \
                 whitespace, no leading zeros), got \"{}\"",
                brief(text)
            ),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "field": "universe_seed",
            "value": brief(text),
        })));
    };

    UniverseSeed::new(raw).map_err(|_| {
        ApiError::invalid_argument(
            format!(
                "universe_seed must be at least 1: seed \"{}\" has no universe",
                brief(text)
            ),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "field": "universe_seed",
            "value": brief(text),
            "minimum": 1,
        }))
    })
}

/// Resolves `limit` to the page size this call uses (§4.3: default 16, max 64).
fn effective_limit(requested: Option<u32>, correlation_id: &str) -> Result<u32, ApiError> {
    let limit = requested.unwrap_or(DEFAULT_LIMIT);
    if limit == 0 {
        return Err(
            ApiError::invalid_argument("limit must be at least 1, got 0", correlation_id)
                .with_details(serde_json::json!({
                    "field": "limit",
                    "value": 0,
                    "minimum": 1,
                })),
        );
    }
    if limit > MAX_LIMIT {
        return Err(ApiError::invalid_argument(
            format!("limit {limit} exceeds the maximum page size {MAX_LIMIT}"),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "field": "limit",
            "value": limit,
            "maximum": MAX_LIMIT,
        })));
    }
    Ok(limit)
}

/// Parses the grammar of a cursor: `s<canonical decimal system index>`.
///
/// Range is checked separately ([`check_cursor_range`]) because it needs the universe.
fn parse_cursor_index(text: &str, correlation_id: &str) -> Result<u32, ApiError> {
    let Some(digits) = text.strip_prefix(CURSOR_PREFIX) else {
        return Err(bad_cursor(
            text,
            "does not start with 's' (a cursor is 's<system_index>' from the previous next_cursor)",
            correlation_id,
        ));
    };
    let Some(index) = parse_canonical_u32(digits) else {
        return Err(bad_cursor(
            text,
            "does not contain a canonical decimal system index (no sign, no leading zeros)",
            correlation_id,
        ));
    };
    Ok(index)
}

/// Checks that a parsed cursor names a system a previous page could have stopped at.
///
/// `0` is refused as well as `>= total`: no `next_cursor` this module mints can be
/// `s0` (page one needs no cursor), and accepting it would replay the first page,
/// which is exactly the duplicate the paging discipline forbids.
fn check_cursor_range(
    index: u32,
    total_systems: u32,
    text: &str,
    correlation_id: &str,
) -> Result<u32, ApiError> {
    let last_resume = total_systems.saturating_sub(1);
    if index == 0 || index > last_resume {
        return Err(bad_cursor(
            text,
            &format!(
                "points at system {index}, outside the resume range 1..={last_resume} of this \
                 universe's {total_systems} systems"
            ),
            correlation_id,
        ));
    }
    Ok(index)
}

fn bad_cursor(text: &str, why: &str, correlation_id: &str) -> ApiError {
    ApiError::invalid_argument(format!("cursor \"{}\" {why}", brief(text)), correlation_id)
        .with_details(serde_json::json!({
            "field": "cursor",
            "value": brief(text),
            "why": why,
        }))
}

// ---------------------------------------------------------------------------
// Page assembly
// ---------------------------------------------------------------------------

/// Builds one page from a generated universe.
fn build_page(
    universe: &Universe,
    start: u32,
    limit: u32,
    generator_version: u32,
    dataset_version: u32,
) -> UniverseMapPage {
    let total_systems = saturating_u32(universe.system_count());
    let start_index = start as usize;
    let end_index = start_index
        .saturating_add(limit as usize)
        .min(universe.systems.len());

    let systems: Vec<StarSystemRow> = universe.systems[start_index..end_index]
        .iter()
        .map(system_row)
        .collect();

    // Only a later system earns a cursor: a page that ends exactly on the last system
    // is the last page, and sending a cursor for it would hand the client a page it
    // must fetch and throw away.
    let next_cursor =
        (end_index < universe.systems.len()).then(|| encode_cursor(saturating_u32(end_index)));

    UniverseMapPage {
        universe_seed: universe.seed.get().to_string(),
        generator_version,
        dataset_version,
        totals: totals(universe, total_systems),
        systems,
        next_cursor,
        truncated_planets: 0,
    }
}

/// Universe-wide counts for [`UniverseMapPage::totals`].
fn totals(universe: &Universe, systems: u32) -> UniverseTotals {
    let mut full = 0u32;
    let mut reduced = 0u32;
    let mut aggregate = 0u32;

    for planet in universe.systems.iter().flat_map(|system| &system.planets) {
        match planet.lod {
            PlanetLod::Full => full += 1,
            PlanetLod::Reduced => reduced += 1,
            PlanetLod::Aggregate => aggregate += 1,
        }
    }

    UniverseTotals {
        systems,
        planets: full.saturating_add(reduced).saturating_add(aggregate),
        full,
        reduced,
        aggregate,
    }
}

fn system_row(system: &StarSystem) -> StarSystemRow {
    StarSystemRow {
        system_index: system.index,
        world_seed: system.world_seed.get().to_string(),
        star: StarRow {
            name: system.star.name.clone(),
            spectral_class: system.star.spectral_class.as_str().to_string(),
            luminosity_milli: system.star.luminosity_milli,
            age_gyr_milli: system.star.age_gyr_milli,
        },
        planets: system.planets.iter().map(planet_row).collect(),
    }
}

/// Copies the summary fields of one planet; [`PlanetRecord::detail`] is never read.
fn planet_row(planet: &PlanetRecord) -> PlanetRow {
    PlanetRow {
        planet_id: planet.id.to_string(),
        name: planet.name.clone(),
        orbit_index: planet.orbit_index,
        lod: planet.lod.as_str().to_string(),
        kind: planet.kind.as_str().to_string(),
        // The Q20 raw value, bit for bit. A `f64` Celsius reading would round it, and
        // §4.3 asks for the store's value, not a display approximation.
        mean_temperature_milli_c: planet.mean_temperature_c.raw(),
        mass_earth_milli: planet.mass_earth_milli,
        has_life: planet.has_life,
    }
}

/// Reads the two version fields from the one focused world of the universe.
///
/// §4.3 puts `generator_version`/`dataset_version` in the page but not in the
/// request, so the honest source is the output that was just generated: it says what
/// actually produced this map. No focused world means the generator broke its "exactly
/// one full planet" invariant, which is an `INTERNAL` failure, not an input error.
fn versions_of(universe: &Universe, correlation_id: &str) -> Result<(u32, u32), ApiError> {
    let detail = universe
        .focus_planet()
        .and_then(|planet| planet.detail())
        .ok_or_else(|| {
            ApiError::internal(
                "the generated universe has no focused world, so generator_version and \
                 dataset_version cannot be reported",
                correlation_id,
            )
        })?;

    Ok((detail.generator_version.get(), detail.dataset_version.get()))
}

// ---------------------------------------------------------------------------
// Budget
// ---------------------------------------------------------------------------

/// Refuses a page that encodes to more than [`MAX_PAGE_BYTES`].
///
/// §4.3 lets an implementation either report or drop planet rows. This one reports,
/// for two reasons: dropping rows would make the map silently incomplete (the one
/// thing a map must not be), and [`crate::projection`] already answers an oversized
/// page the same way, so a client has one recovery path — ask for fewer rows. That
/// choice is why [`UniverseMapPage::truncated_planets`] is always `0`.
fn enforce_payload_budget(
    page: UniverseMapPage,
    limit: u32,
    correlation_id: &str,
) -> Result<UniverseMapPage, ApiError> {
    let encoded = serde_json::to_vec(&page).map_err(|error| {
        ApiError::internal(
            format!("the universe map page could not be encoded: {error}"),
            correlation_id,
        )
    })?;
    let actual_bytes = encoded.len();

    if actual_bytes <= MAX_PAGE_BYTES {
        return Ok(page);
    }

    let systems_in_page = saturating_u32(page.systems.len());
    let suggested_limit = (limit / 2).max(1);

    Err(ApiError::new(
        ErrorCode::ProjectionPayloadTooLarge,
        format!(
            "the {VIEW} page with limit {limit} encodes to {actual_bytes} bytes, over the \
                 {MAX_PAGE_BYTES} byte budget; ask for fewer systems (for example limit \
                 {suggested_limit}) instead of truncating planets"
        ),
        correlation_id,
    )
    .with_details(serde_json::json!({
        "view": VIEW,
        "limit": limit,
        "max_bytes": MAX_PAGE_BYTES,
        "actual_bytes": actual_bytes,
        "systems_in_page": systems_in_page,
        "suggested_limit": suggested_limit,
    })))
}

// ---------------------------------------------------------------------------
// Small shared rules
// ---------------------------------------------------------------------------

fn encode_cursor(system_index: u32) -> String {
    format!("{CURSOR_PREFIX}{system_index}")
}

/// Parses a `u64` whose only accepted text form is `value.to_string()`.
///
/// That rejects a sign, surrounding whitespace and leading zeros in one comparison,
/// so `"01"` and `"1"` can never name two different cursors for the same page.
fn parse_canonical_u64(text: &str) -> Option<u64> {
    let value = text.parse::<u64>().ok()?;
    (value.to_string() == text).then_some(value)
}

fn parse_canonical_u32(text: &str) -> Option<u32> {
    let value = text.parse::<u32>().ok()?;
    (value.to_string() == text).then_some(value)
}

/// Shortens caller-controlled text before it goes into an error message or `details`.
///
/// A cursor or seed is attacker-controlled in the sense that it comes straight from a
/// webview; echoing kilobytes of it into a log line helps nobody.
fn brief(text: &str) -> String {
    const MAX: usize = 64;
    if text.len() <= MAX {
        return text.to_string();
    }
    let mut end = MAX;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &text[..end])
}

fn saturating_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests;
