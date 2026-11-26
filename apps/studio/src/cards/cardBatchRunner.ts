// Batch export of character cards.
//
// Why a *directory* and not a file: `export_character_card` does not write one
// file, it publishes a card *artifact directory* — `card.json` plus the
// `manifest.json` that hashes it. The Rust side says so in three places:
//
//   * `crates/app-api/src/export/cards/ops.rs:175` takes `destination:
//     Option<&Path>` and requires `destination.parent()` to already be an
//     existing directory;
//   * `crates/app-api/src/export.rs:424` (`write_artifact`) stages
//     `<parent>/.<name>.tmp-<pid>-<seq>` and then renames it into place, so the
//     destination is a directory that appears atomically and is either complete
//     or absent;
//   * the host command at `apps/studio/src-tauri/src/lib.rs:1666` documents
//     "`destination` is the artifact directory itself, not a parent: the caller
//     picks the final name, and the API refuses to overwrite a different
//     directory that already exists."
//
// That last sentence drives the shape of this module. One destination shared by
// every selected card cannot work: the second card would be writing into a
// directory that already holds a different card, and
// `crates/app-api/src/export/cards/artifact.rs:505` refuses that with
// `card-destination-not-writable`. So the user picks a *root* directory that
// must already exist, and each card goes to `<root>/character-<card_id>/` —
// the same name the canonical layout uses, mirrored from `CHARACTER_CARD_DIR_
// PREFIX` in `crates/app-api/src/export/cards/mod.rs:91`.
//
// The runner is deliberately dumb: it walks the selection in order, awaits one
// card at a time, and turns each refusal into an entry instead of letting it
// escape. A failed card must not stop the cards behind it, and the caller must
// be able to say exactly which ones failed.

import type { CardsClient, CharacterCardSummary } from './client';
import type { ProjectionFailure } from '../projection/errors';
import { explainCardCreateError } from './errors';

/**
 * Mirrors `CHARACTER_CARD_DIR_PREFIX` (`crates/app-api/src/export/cards/mod.rs:
 * 91`). Kept as a literal rather than fetched from Rust because the frontend has
 * no channel for constants, and the name is part of the on-disk contract the
 * canonical export already uses.
 */
export const CARD_DIRECTORY_PREFIX = 'character-';

/**
 * The artifact directory for one card under a user-chosen root.
 *
 * Pure string work on purpose: the host creates nothing, so neither do we. A
 * root that does not exist surfaces as the host's own
 * `card-destination-not-writable` failure for that card, which is more honest
 * than us guessing at the filesystem.
 */
export function exportDirectoryFor(root: string, cardId: string): string {
  const trimmed = trimTrailingSeparators(root.trim());
  // Keep the separator the user typed. A Windows path ("D:\cards") and a POSIX
  // one ("/home/me/cards") both round-trip unchanged; the host resolves either.
  const separator = trimmed.includes('\\') && !trimmed.includes('/') ? '\\' : '/';
  // A bare root is the one case where the trimmed value still ends in a
  // separator ("/" or "\"), so adding ours would produce "//character-…".
  const joiner = /[\\/]$/.test(trimmed) ? '' : separator;
  return `${trimmed}${joiner}${CARD_DIRECTORY_PREFIX}${cardId}`;
}

function trimTrailingSeparators(value: string): string {
  // Keep a lone "/" (a POSIX root) intact; strip any deeper trailing separator.
  const stripped = value.replace(/[\\/]+$/, '');
  return stripped.length === 0 ? value.slice(0, 1) : stripped;
}

/** One card's outcome inside a batch. */
export type CardBatchEntry =
  | {
      readonly kind: 'exported';
      readonly cardId: string;
      /** What to call the card on screen: its name, else its id. */
      readonly label: string;
      readonly directory: string;
      readonly contentHash: string;
      /** False when the host re-verified an identical artifact instead of writing. */
      readonly created: boolean;
    }
  | {
      readonly kind: 'failed';
      readonly cardId: string;
      readonly label: string;
      readonly failure: ProjectionFailure;
    };

/** The whole batch, in selection order. */
export interface CardBatchOutcome {
  /** The root directory the user chose, trimmed. Per-card paths derive from it. */
  readonly destination: string;
  readonly total: number;
  readonly exported: number;
  readonly failed: number;
  readonly entries: readonly CardBatchEntry[];
}

export interface CardBatchExportOptions {
  readonly client: CardsClient;
  readonly worldId: string;
  /** Root directory, as typed. Trimmed before use; never created. */
  readonly destination: string;
  /** Already in selection order — this module does not reorder. */
  readonly cards: readonly CharacterCardSummary[];
}

/**
 * Export each card in turn, one host call at a time.
 *
 * Sequential and not `Promise.all` for two reasons: the brief's semantics (a
 * failure must not cancel its siblings, and the report order must be the
 * selection order), and the host itself — `write_artifact` stages a temp
 * directory per call, so overlapping calls into one root would pile up
 * non-deterministic `.tmp-*` siblings on failure rather than one clean refusal.
 *
 * Never throws for a per-card refusal. It only throws if something upstream is
 * broken badly enough that even the catch block cannot run (which would be a
 * bug here, not a card problem).
 */
export async function runCardBatchExport(
  options: CardBatchExportOptions,
): Promise<CardBatchOutcome> {
  const destination = options.destination.trim();
  const entries: CardBatchEntry[] = [];

  for (const card of options.cards) {
    const cardId = card.card_id;
    const label = card.name ?? card.card_id;
    try {
      // eslint-disable-next-line no-await-in-loop -- sequential by contract.
      const report = await options.client.exportCard({
        worldId: options.worldId,
        cardId,
        destination: exportDirectoryFor(destination, cardId),
      });
      entries.push({
        kind: 'exported',
        cardId,
        label,
        directory: report.directory,
        contentHash: report.content_hash,
        created: report.created,
      });
    } catch (error) {
      entries.push({
        kind: 'failed',
        cardId,
        label,
        failure: explainCardCreateError(error),
      });
    }
  }

  const exported = entries.filter((entry) => entry.kind === 'exported').length;
  return {
    destination,
    total: entries.length,
    exported,
    failed: entries.length - exported,
    entries,
  };
}

/** The one-line count the panel shows above the per-card list. */
export function batchSummaryText(outcome: CardBatchOutcome): string {
  const head = `共 ${outcome.total} 张，成功导出 ${outcome.exported} 张`;
  return outcome.failed === 0 ? `${head}。` : `${head}，失败 ${outcome.failed} 张。`;
}

/** Names of the cards that did not export, for the "exactly which" sentence. */
export function failedCardLabels(outcome: CardBatchOutcome): readonly string[] {
  return outcome.entries
    .filter((entry): entry is Extract<CardBatchEntry, { kind: 'failed' }> => entry.kind === 'failed')
    .map((entry) => entry.label);
}
