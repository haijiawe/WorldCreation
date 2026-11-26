//! The card operations the host IPC layer exposes.
//!
//! Seven functions, each one command: create a character card, read one back, list the cards a
//! world holds, export one to a caller-chosen directory, import one from such a directory, write
//! the world card, import a world card. They all load the committed world state the same way the
//! fate-chart export does, and they all write through [`super::artifact`], so every write is
//! followed by a read-back that proves the artifact it just wrote verifies.
//!
//! Two semantics are worth stating plainly because they are choices, not obvious consequences:
//!
//! * **A character card is portable.** Importing one that was created in a different world is
//!   allowed and reported with the warning [`super::WARNING_FROM_ANOTHER_WORLD`]; importing one
//!   whose bound being does not exist in the target world is allowed and reported with
//!   [`super::WARNING_BEING_NOT_IN_WORLD`]. A character card is authored data, so moving it
//!   between worlds must not be a hard error — but the caller is told, and `being_bound` says
//!   whether the binding still resolves.
//! * **A world card is identity.** Importing one whose `world_id`, `seed` or `generator_version`
//!   disagrees with the target world is *refused* with `card-world-mismatch`. Accepting it would
//!   mean a world's identity card could describe a different world, which is exactly the failure
//!   the card exists to catch.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use world_domain::WorldId;
use world_sim::WorldState;

use super::artifact::{self, CardArtifact, CardManifest};
use super::schema::{
    CharacterCard, CharacterCardDraft, CharacterCardList, CharacterCardReport,
    CharacterCardSummary, CharacterCardView, WorldCard, WorldCardReport,
};
use super::{
    CARD_FILE, CARD_REASONS, CARDS_DIR, CHARACTER_CARD_DIR_PREFIX, CHARACTER_CARD_KIND,
    REASON_BEING_NOT_FOUND, REASON_CARD_ID_INVALID, REASON_CARD_ID_MISMATCH, REASON_CARD_NOT_FOUND,
    REASON_CARD_WORLD_MISMATCH, REASON_NOT_A_DIRECTORY, REASON_WORLD_NOT_FOUND,
    WARNING_BEING_NOT_IN_WORLD, WARNING_FROM_ANOTHER_WORLD, WORLD_CARD_DIR, WORLD_CARD_FILE,
    WORLD_CARD_KIND, is_card_id, reason_error, reason_error_with,
};
use crate::{ApiError, ErrorCode, catalog};

/// Creates a character card in `worlds/<world_id>/cards/character-<card_id>/`.
///
/// The card id is derived from the draft's content, so creating the same card twice is idempotent:
/// the second call finds an identical artifact and reports `created: false` instead of writing a
/// new directory. A draft naming a being the world does not hold is refused (`being-not-found`)
/// rather than silently stored as an unbound card — unbinding is what `being_id: None` is for.
pub fn create_character_card(
    data_dir: &Path,
    world_id_hex: &str,
    draft: &CharacterCardDraft,
    correlation_id: &str,
) -> Result<CharacterCardReport, ApiError> {
    let (world_id, state) = load_world(data_dir, world_id_hex, correlation_id)?;
    let card = CharacterCard::from_draft(draft, correlation_id)?;
    if let Some(being_id) = card.bound_being()
        && !state.society.beings.contains_key(&being_id)
    {
        return Err(reason_error(
            REASON_BEING_NOT_FOUND,
            format!(
                "world {} holds no being {}",
                world_id.to_hex(),
                being_id.to_base32()
            ),
            correlation_id,
        ));
    }

    let payload = card.to_bytes(correlation_id)?;
    let manifest = CardManifest::new(
        CHARACTER_CARD_KIND,
        state.meta.generator_version.to_string().as_str(),
        world_id.to_hex().as_str(),
        card.card_id.as_str(),
        CARD_FILE,
        payload.as_slice(),
    );
    let destination = character_card_dir(data_dir, world_id, card.card_id.as_str());
    ensure_cards_root(cards_dir_of(data_dir, world_id).as_path(), correlation_id)?;
    let created = artifact::publish(
        destination.as_path(),
        CARD_FILE,
        payload.as_slice(),
        &manifest,
        correlation_id,
    )?;

    Ok(character_report(
        &manifest,
        &card,
        destination.as_path(),
        &state,
        created,
        correlation_id,
    ))
}

/// Reads a stored character card back, verifying the artifact before returning it.
pub fn get_character_card(
    data_dir: &Path,
    world_id_hex: &str,
    card_id: &str,
    correlation_id: &str,
) -> Result<CharacterCardView, ApiError> {
    let (world_id, state, artifact, card) =
        read_character_card(data_dir, world_id_hex, card_id, correlation_id)?;
    let report = character_report(
        &artifact.manifest,
        &card,
        character_card_dir(data_dir, world_id, card.card_id.as_str()).as_path(),
        &state,
        false,
        correlation_id,
    );
    Ok(CharacterCardView { card, report })
}

/// Lists every character card stored in `world_id`, ordered by card id (CAP-079).
///
/// This is a *read*, in the strict sense: it never creates `cards/`, never writes, never repairs.
/// A world that has never exported a card has no `cards/` directory at all, and that is the
/// ordinary case — creating the directory to answer a query would make reading perturb the world
/// directory. So an absent `cards/` is an empty list, while an entry *in its place* that is not a
/// plain directory is a refusal (`not-a-directory`): a file where the card root belongs is a
/// damaged world directory, not a world without cards.
///
/// A card directory that is present and does not verify does **not** fail the call. Its row stays
/// in the list with `readable: false` and `problem` naming why, because one broken artifact must
/// not hide the readable cards beside it, and a UI that silently dropped the broken one would show
/// "no cards" over a card that is merely corrupt. See [`CharacterCardSummary::problem`] for the two
/// closed vocabularies that word comes from.
///
/// Ordering is `card_id` ascending — `str` order over the ASCII ids, which is the same as byte
/// order — so the result does not depend on the order `read_dir` happened to walk the directory,
/// and two calls over an unchanged directory return the same sequence.
pub fn list_character_cards(
    data_dir: &Path,
    world_id_hex: &str,
    correlation_id: &str,
) -> Result<CharacterCardList, ApiError> {
    let (world_id, state) = load_world(data_dir, world_id_hex, correlation_id)?;
    let cards_root = cards_dir_of(data_dir, world_id);

    let mut card_ids = character_card_ids(cards_root.as_path(), correlation_id)?;
    card_ids.sort_unstable();

    let mut cards = Vec::with_capacity(card_ids.len());
    for card_id in &card_ids {
        cards.push(character_card_summary(
            data_dir,
            world_id,
            card_id,
            &state,
            correlation_id,
        ));
    }
    let unreadable = cards.iter().filter(|card| !card.readable).count() as u64;

    Ok(CharacterCardList {
        world_id: world_id.to_hex(),
        total: cards.len() as u64,
        unreadable,
        cards,
        correlation_id: correlation_id.to_owned(),
    })
}

/// Exports a stored character card.
///
/// With a `destination`, the verified artifact is copied there (and the copy is read back before
/// the report is returned). Without one, the canonical directory is re-verified and reported —
/// which is what makes `export_character_card` usable as a "is my card still intact" check.
pub fn export_character_card(
    data_dir: &Path,
    world_id_hex: &str,
    card_id: &str,
    destination: Option<&Path>,
    correlation_id: &str,
) -> Result<CharacterCardReport, ApiError> {
    let (world_id, state, artifact, card) =
        read_character_card(data_dir, world_id_hex, card_id, correlation_id)?;
    let canonical = character_card_dir(data_dir, world_id, card.card_id.as_str());
    let (report_directory, created) = match destination {
        Some(target) if target != canonical.as_path() => {
            if let Some(parent) = target.parent()
                && !parent.as_os_str().is_empty()
                && !parent.is_dir()
            {
                return Err(reason_error(
                    super::REASON_CARD_DESTINATION_NOT_WRITABLE,
                    format!(
                        "the parent of card destination {} is not an existing directory",
                        target.display()
                    ),
                    correlation_id,
                ));
            }
            let created = artifact::publish(
                target,
                artifact.payload_path(),
                artifact.payload.as_slice(),
                &artifact.manifest,
                correlation_id,
            )?;
            (target.to_path_buf(), created)
        }
        _ => (canonical, false),
    };

    Ok(character_report(
        &artifact.manifest,
        &card,
        report_directory.as_path(),
        &state,
        created,
        correlation_id,
    ))
}

/// Imports a character card artifact from `source` into this world's card directory.
///
/// The source is verified in full first (digests, file set, content hash, document, id), so a
/// damaged or hand-edited card is refused before anything is written. The install is byte-exact:
/// the same `card.json` and `manifest.json` land in the target world, which is why re-importing the
/// same card produces the same bytes on disk.
pub fn import_character_card(
    data_dir: &Path,
    world_id_hex: &str,
    source: &Path,
    correlation_id: &str,
) -> Result<CharacterCardReport, ApiError> {
    let (world_id, state) = load_world(data_dir, world_id_hex, correlation_id)?;
    let artifact = artifact::read_verified(source, CHARACTER_CARD_KIND, correlation_id)?;
    let card = CharacterCard::from_bytes(artifact.payload.as_slice(), correlation_id)?;
    if card.card_id != artifact.manifest.card_id {
        return Err(reason_error(
            REASON_CARD_ID_MISMATCH,
            format!(
                "card.json declares card_id {} but manifest.json names {}",
                card.card_id, artifact.manifest.card_id
            ),
            correlation_id,
        ));
    }

    let destination = character_card_dir(data_dir, world_id, card.card_id.as_str());
    ensure_cards_root(cards_dir_of(data_dir, world_id).as_path(), correlation_id)?;
    let created = artifact::publish(
        destination.as_path(),
        CARD_FILE,
        artifact.payload.as_slice(),
        &artifact.manifest,
        correlation_id,
    )?;

    Ok(character_report(
        &artifact.manifest,
        &card,
        destination.as_path(),
        &state,
        created,
        correlation_id,
    ))
}

/// Writes the world card for a committed world.
///
/// The card is a pure function of the world's identity (id, seed, generator version) plus the
/// optional summary, so writing it twice — even with the world advanced in between — produces the
/// same bytes. An existing *different* world card is refused rather than replaced, because a world
/// card that changed silently would defeat the point of comparing it on import.
pub fn export_world_card(
    data_dir: &Path,
    world_id_hex: &str,
    summary: Option<&str>,
    correlation_id: &str,
) -> Result<WorldCardReport, ApiError> {
    let (world_id, state) = load_world(data_dir, world_id_hex, correlation_id)?;
    let card = WorldCard::from_state(&state, summary, correlation_id)?;
    let payload = card.to_bytes(correlation_id)?;
    let manifest = CardManifest::new(
        WORLD_CARD_KIND,
        card.generator_version.as_str(),
        card.world_id.as_str(),
        card.card_id.as_str(),
        WORLD_CARD_FILE,
        payload.as_slice(),
    );
    let destination = world_card_dir(data_dir, world_id);
    ensure_cards_root(cards_dir_of(data_dir, world_id).as_path(), correlation_id)?;
    let created = artifact::publish(
        destination.as_path(),
        WORLD_CARD_FILE,
        payload.as_slice(),
        &manifest,
        correlation_id,
    )?;

    Ok(world_report(
        &manifest,
        &card,
        destination.as_path(),
        created,
        correlation_id,
    ))
}

/// Imports a world card artifact into this world, refusing one that describes a different world.
///
/// Three comparisons have to agree before anything is written: the manifest against the document
/// (`card_id`, `world_id`, `generator_version`), and the document against the world loaded from the
/// save index (`world_id`, `seed`, `generator_version`). The last one is the interesting one — it is
/// what makes "this is not the same world" an observable, testable rejection rather than a
/// best-effort guess.
pub fn import_world_card(
    data_dir: &Path,
    world_id_hex: &str,
    source: &Path,
    correlation_id: &str,
) -> Result<WorldCardReport, ApiError> {
    let (world_id, state) = load_world(data_dir, world_id_hex, correlation_id)?;
    let artifact = artifact::read_verified(source, WORLD_CARD_KIND, correlation_id)?;
    let card = WorldCard::from_bytes(artifact.payload.as_slice(), correlation_id)?;

    if card.card_id != artifact.manifest.card_id {
        return Err(reason_error(
            REASON_CARD_ID_MISMATCH,
            format!(
                "world-card.json declares card_id {} but manifest.json names {}",
                card.card_id, artifact.manifest.card_id
            ),
            correlation_id,
        ));
    }
    if card.world_id != artifact.manifest.world_id
        || card.generator_version != artifact.manifest.generator_version
    {
        return Err(reason_error_with(
            REASON_CARD_WORLD_MISMATCH,
            "manifest.json and world-card.json disagree about which world this card describes",
            serde_json::json!({
                "found": {
                    "world_id": artifact.manifest.world_id,
                    "generator_version": artifact.manifest.generator_version,
                },
                "document": {
                    "world_id": card.world_id,
                    "generator_version": card.generator_version,
                },
            }),
            correlation_id,
        ));
    }
    if !card.describes(&state) {
        return Err(reason_error_with(
            REASON_CARD_WORLD_MISMATCH,
            format!(
                "world card {} describes a different world than {}",
                card.card_id,
                world_id.to_hex()
            ),
            card.mismatch_details(&state),
            correlation_id,
        ));
    }

    let destination = world_card_dir(data_dir, world_id);
    ensure_cards_root(cards_dir_of(data_dir, world_id).as_path(), correlation_id)?;
    let created = artifact::publish(
        destination.as_path(),
        WORLD_CARD_FILE,
        artifact.payload.as_slice(),
        &artifact.manifest,
        correlation_id,
    )?;

    Ok(world_report(
        &artifact.manifest,
        &card,
        destination.as_path(),
        created,
        correlation_id,
    ))
}

/// Reads and verifies the stored character card, together with the world it lives in.
fn read_character_card(
    data_dir: &Path,
    world_id_hex: &str,
    card_id: &str,
    correlation_id: &str,
) -> Result<(WorldId, WorldState, CardArtifact, CharacterCard), ApiError> {
    let (world_id, state) = load_world(data_dir, world_id_hex, correlation_id)?;
    if !is_card_id(card_id) {
        return Err(reason_error(
            REASON_CARD_NOT_FOUND,
            format!("{card_id:?} is not a card identifier"),
            correlation_id,
        ));
    }
    let directory = character_card_dir(data_dir, world_id, card_id);
    let (artifact, card) = read_verified_card(directory.as_path(), card_id, correlation_id)?;
    Ok((world_id, state, artifact, card))
}

/// Reads one card directory and proves the document matches the manifest *and* the name it was
/// found under.
///
/// The three names that have to agree — the directory suffix, `manifest.json`'s `card_id` and
/// `card.json`'s `card_id` — are checked here so `get` and `list` cannot drift into different
/// notions of "this card verifies".
fn read_verified_card(
    directory: &Path,
    card_id: &str,
    correlation_id: &str,
) -> Result<(CardArtifact, CharacterCard), ApiError> {
    let artifact = artifact::read_verified(directory, CHARACTER_CARD_KIND, correlation_id)?;
    let card = CharacterCard::from_bytes(artifact.payload.as_slice(), correlation_id)?;
    if card.card_id != artifact.manifest.card_id {
        return Err(reason_error(
            REASON_CARD_ID_MISMATCH,
            format!(
                "card.json declares card_id {} but manifest.json names {}",
                card.card_id, artifact.manifest.card_id
            ),
            correlation_id,
        ));
    }
    if card.card_id != card_id {
        return Err(reason_error(
            REASON_CARD_ID_MISMATCH,
            format!(
                "the directory is named {CHARACTER_CARD_DIR_PREFIX}{card_id} but the card inside it is {}",
                card.card_id
            ),
            correlation_id,
        ));
    }
    Ok((artifact, card))
}

/// The card ids present under `cards/`, in whatever order the directory yields them.
///
/// The caller sorts. An absent `cards/` is an empty vec; anything else in its place is refused.
/// Entries that are not `character-*` are not character cards and are left out — the world card
/// lives in `world-card/` and is reached through `export_world_card`, and a stray file is not a
/// card either. A directory name that is not UTF-8 cannot be a card id (they are ASCII), so it is
/// not a card entry; a *UTF-8* name whose suffix is not a card id is kept, and reported as an
/// unreadable row, because a hand-renamed card directory is exactly the case a silent skip would
/// hide.
fn character_card_ids(cards_root: &Path, correlation_id: &str) -> Result<Vec<String>, ApiError> {
    match fs::symlink_metadata(cards_root) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {}
        Ok(_) => {
            return Err(reason_error(
                REASON_NOT_A_DIRECTORY,
                format!(
                    "card root {} is not a plain directory",
                    cards_root.display()
                ),
                correlation_id,
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(ApiError::internal(
                format!("cannot inspect card root {}: {error}", cards_root.display()),
                correlation_id,
            ));
        }
    }

    let entries = fs::read_dir(cards_root).map_err(|error| {
        ApiError::internal(
            format!("cannot list card root {}: {error}", cards_root.display()),
            correlation_id,
        )
    })?;

    let mut card_ids = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| {
            ApiError::internal(
                format!(
                    "cannot read an entry of card root {}: {error}",
                    cards_root.display()
                ),
                correlation_id,
            )
        })?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(card_id) = name.strip_prefix(CHARACTER_CARD_DIR_PREFIX) else {
            continue;
        };
        if card_id.is_empty() {
            continue;
        }
        card_ids.push(card_id.to_owned());
    }
    Ok(card_ids)
}

/// Summarises one card directory, converting a failed read into an unreadable row instead of an
/// error.
fn character_card_summary(
    data_dir: &Path,
    world_id: WorldId,
    card_id: &str,
    state: &WorldState,
    correlation_id: &str,
) -> CharacterCardSummary {
    if !is_card_id(card_id) {
        return unreadable_summary(card_id, REASON_CARD_ID_INVALID);
    }

    let directory = character_card_dir(data_dir, world_id, card_id);
    match read_verified_card(directory.as_path(), card_id, correlation_id) {
        Ok((_artifact, card)) => {
            let being_bound = match card.bound_being() {
                Some(being_id) => state.society.beings.contains_key(&being_id),
                None => false,
            };
            CharacterCardSummary {
                card_id: card.card_id.clone(),
                readable: true,
                name: Some(card.name),
                epithet: card.epithet,
                created_by: Some(card.created_by),
                being_bound,
                problem: None,
            }
        }
        Err(error) => unreadable_summary(card_id, problem_of(&error).as_str()),
    }
}

/// The row of a card that does not read: no text fields, because there are none to show.
fn unreadable_summary(card_id: &str, problem: &str) -> CharacterCardSummary {
    CharacterCardSummary {
        card_id: card_id.to_owned(),
        readable: false,
        name: None,
        epithet: None,
        created_by: None,
        being_bound: false,
        problem: Some(problem.to_owned()),
    }
}

/// The word an unreadable row is marked with.
///
/// A card refusal carries its frozen [`CARD_REASONS`] word in `details.reason`. A failure with no
/// card reason at all (an IO error surfaced as `INTERNAL`) has no such word, and inventing one
/// would put a string outside the frozen vocabulary on the wire, so it is named by its
/// [`crate::ErrorCode`] instead: both vocabularies are already closed and public, and the UI can
/// tell them apart because a reason word is dashed lowercase while a code is upper snake case.
fn problem_of(error: &ApiError) -> String {
    error
        .details
        .as_ref()
        .and_then(|details| details.get("reason"))
        .and_then(|reason| reason.as_str())
        .filter(|reason| CARD_REASONS.contains(reason))
        .unwrap_or_else(|| error.code.as_str())
        .to_owned()
}

/// The `cards/` directory of a world.
fn cards_dir_of(data_dir: &Path, world_id: WorldId) -> PathBuf {
    catalog::world_paths(data_dir, world_id)
        .root()
        .join(CARDS_DIR)
}

/// The canonical directory of a character card.
fn character_card_dir(data_dir: &Path, world_id: WorldId, card_id: &str) -> PathBuf {
    cards_dir_of(data_dir, world_id).join(format!("{CHARACTER_CARD_DIR_PREFIX}{card_id}"))
}

/// The canonical directory of the world card.
fn world_card_dir(data_dir: &Path, world_id: WorldId) -> PathBuf {
    cards_dir_of(data_dir, world_id).join(WORLD_CARD_DIR)
}

/// Creates the cards directory if it is absent, refusing anything that is not a plain directory in
/// its place.
///
/// This is the only place card writing creates a directory; everything below it goes through
/// `write_artifact`, which stages and renames so a half-written card can never be observed.
fn ensure_cards_root(cards_root: &Path, correlation_id: &str) -> Result<(), ApiError> {
    match fs::symlink_metadata(cards_root) {
        Ok(metadata) => {
            if metadata.is_dir() && !metadata.file_type().is_symlink() {
                Ok(())
            } else {
                Err(reason_error(
                    super::REASON_CARD_DESTINATION_NOT_WRITABLE,
                    format!(
                        "card root {} is not a plain directory",
                        cards_root.display()
                    ),
                    correlation_id,
                ))
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => fs::create_dir_all(cards_root)
            .map_err(|error| {
                ApiError::internal(
                    format!("cannot create card root {}: {error}", cards_root.display()),
                    correlation_id,
                )
            }),
        Err(error) => Err(ApiError::internal(
            format!("cannot inspect card root {}: {error}", cards_root.display()),
            correlation_id,
        )),
    }
}

/// Loads the committed world state for a world id, exactly like the fate-chart export does.
fn load_world(
    data_dir: &Path,
    world_id_hex: &str,
    correlation_id: &str,
) -> Result<(WorldId, WorldState), ApiError> {
    let world_id = WorldId::from_hex(world_id_hex).map_err(|_| {
        reason_error(
            REASON_WORLD_NOT_FOUND,
            format!("world id {world_id_hex:?} is not a 32-hex world identifier"),
            correlation_id,
        )
    })?;

    let world_root = catalog::world_paths(data_dir, world_id)
        .root()
        .to_path_buf();
    match fs::symlink_metadata(&world_root) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {}
        Ok(_) => {
            return Err(reason_error(
                REASON_WORLD_NOT_FOUND,
                format!(
                    "world {} has an entry at {} that is not a directory",
                    world_id.to_hex(),
                    world_root.display()
                ),
                correlation_id,
            ));
        }
        Err(error) => {
            return Err(reason_error(
                REASON_WORLD_NOT_FOUND,
                format!(
                    "world {} has no directory at {}: {error}",
                    world_id.to_hex(),
                    world_root.display()
                ),
                correlation_id,
            ));
        }
    }

    let (latest, snapshot_path) =
        super::super::committed_snapshot(data_dir, world_id, correlation_id).map_err(|error| {
            if error.code == ErrorCode::InvalidArgument {
                reason_error(REASON_WORLD_NOT_FOUND, error.message, correlation_id)
            } else {
                error
            }
        })?;
    let snapshot_bytes = fs::read(&snapshot_path).map_err(|error| {
        ApiError::internal(
            format!(
                "cannot read the snapshot {} of world {}: {error}",
                snapshot_path.display(),
                world_id.to_hex()
            ),
            correlation_id,
        )
    })?;
    let snapshot = super::super::decode_snapshot(&snapshot_bytes, correlation_id)?;
    let header = snapshot.header();
    if header.payload_hash != latest.snapshot.payload_hash
        || header.payload_len != latest.snapshot.payload_len
        || header.schema_version != latest.snapshot.schema_version.get()
    {
        return Err(ApiError::internal(
            format!(
                "the save index of world {} disagrees with the snapshot header at {}; refusing to build a card from an unfaithful save",
                world_id.to_hex(),
                snapshot_path.display()
            ),
            correlation_id,
        ));
    }
    let state = super::super::decode_world_state(&snapshot, correlation_id)?;
    if state.meta.world_id != world_id {
        return Err(ApiError::internal(
            format!(
                "the committed snapshot of world {} holds world {}",
                world_id.to_hex(),
                state.meta.world_id.to_hex()
            ),
            correlation_id,
        ));
    }
    Ok((world_id, state))
}

/// Builds a character-card report, including the two portable-card warnings.
fn character_report(
    manifest: &CardManifest,
    card: &CharacterCard,
    directory: &Path,
    state: &WorldState,
    created: bool,
    correlation_id: &str,
) -> CharacterCardReport {
    let (being_bound, warnings) = character_warnings(manifest, card, state);
    CharacterCardReport {
        manifest_schema_version: manifest.schema_version,
        card_schema_version: card.schema_version,
        export_kind: manifest.export_kind.clone(),
        world_id: state.meta.world_id.to_hex(),
        card_id: card.card_id.clone(),
        directory: directory.to_string_lossy().into_owned(),
        content_hash: manifest.content_hash.clone(),
        created,
        being_bound,
        warnings,
        correlation_id: correlation_id.to_owned(),
    }
}

/// Whether the card's being resolves here, plus the warnings that follow from that.
///
/// `card-from-another-world` is decided by the *manifest*, not the document: after a cross-world
/// import the manifest still names the world the card was created in, and that is precisely the
/// fact worth surfacing.
fn character_warnings(
    manifest: &CardManifest,
    card: &CharacterCard,
    state: &WorldState,
) -> (bool, Vec<String>) {
    let mut warnings = Vec::new();
    if manifest.world_id != state.meta.world_id.to_hex() {
        warnings.push(WARNING_FROM_ANOTHER_WORLD.to_owned());
    }
    let being_bound = match card.bound_being() {
        Some(being_id) => state.society.beings.contains_key(&being_id),
        None => false,
    };
    if card.being_id.is_some() && !being_bound {
        warnings.push(WARNING_BEING_NOT_IN_WORLD.to_owned());
    }
    (being_bound, warnings)
}

/// Builds a world-card report.
fn world_report(
    manifest: &CardManifest,
    card: &WorldCard,
    directory: &Path,
    created: bool,
    correlation_id: &str,
) -> WorldCardReport {
    WorldCardReport {
        manifest_schema_version: manifest.schema_version,
        card_schema_version: card.schema_version,
        export_kind: manifest.export_kind.clone(),
        world_id: card.world_id.clone(),
        card_id: card.card_id.clone(),
        seed: card.seed.clone(),
        generator_version: card.generator_version.clone(),
        directory: directory.to_string_lossy().into_owned(),
        content_hash: manifest.content_hash.clone(),
        created,
        correlation_id: correlation_id.to_owned(),
    }
}
