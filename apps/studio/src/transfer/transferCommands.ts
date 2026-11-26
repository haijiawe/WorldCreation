/**
 * 传输面板的 **wire 契约**：命令名、四个报告的形状、以及真正去 `invoke` 的那个客户端。
 *
 * 这一层里没有一行 JSX，也不认识 React。它存在的理由是这些名字和字段是**跨进程的契约**：
 * 命令名拼错只会在运行时变成「command not found」，字段名（`bytes_written`、`file_count`）
 * 拼错只会得到一个 `undefined`。把它们收在一个文件里，改动 Rust 侧的人只需要在一个地方对照。
 *
 * 英文设计说明（路径输入而非文件对话框、两条命令各做什么、世界卡为何在传输页）保留在
 * `WorldTransferPanel.tsx` 的文件头注释里。
 */
import { invoke } from '@tauri-apps/api/core';

import type { CharacterCardReport } from '../cards/client';

/** The command names, spelled once each. */
export const EXPORT_WORLD_COMMAND = 'export_world';
export const IMPORT_WORLD_COMMAND = 'import_world';
export const EXPORT_FATE_CHART_COMMAND = 'export_fate_chart';
/**
 * The command a fate-chart *import* control would call. It is **not registered** in the host —
 * kept as a name so the missing registration is greppable, and used by the disabled control below.
 * See `FateChartImportControl`'s comment for the check that established this.
 */
export const IMPORT_FATE_CHART_COMMAND = 'import_fate_chart';
export const EXPORT_CHARACTER_CARD_COMMAND = 'export_character_card';
export const IMPORT_CHARACTER_CARD_COMMAND = 'import_character_card';
export const EXPORT_WORLD_CARD_COMMAND = 'export_world_card';
export const IMPORT_WORLD_CARD_COMMAND = 'import_world_card';

/**
 * What `export_world_card` answers (`app_api::export::cards::WorldCardReport`).
 *
 * A world card describes the *world* — its seed and generator — not a being, which is why it lives
 * here rather than in the card panel: the card panel's artifacts are about people.
 */
export interface WorldCardReport {
  readonly manifest_schema_version: number;
  readonly card_schema_version: number;
  readonly export_kind: string;
  readonly world_id: string;
  readonly card_id: string;
  readonly seed: string;
  readonly generator_version: string;
  readonly directory: string;
  readonly content_hash: string;
  /** False when an identical world card already existed (`card_id` is content-derived). */
  readonly created: boolean;
  readonly correlation_id: string;
}

/**
 * What `export_fate_chart` answers (`app_api::export::fate::FateExportReport`).
 *
 * Both digests are kept: `content_hash` binds the file set and `chart_hash` binds `chart.json`
 * alone, and a support paste with only one of them cannot distinguish "the chart changed" from
 * "a file beside the chart changed".
 */
export interface FateChartExportReport {
  readonly schema_version: number;
  readonly export_kind: string;
  readonly world_id: string;
  readonly being_id: string;
  readonly chart_schema_version: number;
  readonly generator_version: string;
  readonly directory: string;
  readonly content_hash: string;
  readonly chart_hash: string;
  readonly file_count: number;
  readonly bytes_written: string;
  readonly source_tick: string;
  readonly source_revision: string;
  readonly correlation_id: string;
}

/** What `export_world` answers (`app_api::export::ExportReport`). */
export interface WorldExportReport {
  readonly schema_version: number;
  readonly export_kind: string;
  readonly world_id: string;
  readonly exported_at_tick: string | null;
  readonly directory: string;
  readonly content_hash: string;
  readonly state_hash: string;
  readonly file_count: number;
  readonly bytes_written: string;
  readonly correlation_id: string;
}

/** What `import_world` answers (`app_api::export::ImportReport`). */
export interface WorldImportReport {
  readonly schema_version: number;
  readonly export_kind: string;
  readonly world_id: string;
  readonly tick: string;
  readonly revision: string;
  readonly snapshot_schema_version: number;
  readonly state_hash: string;
  readonly json_mismatch: boolean;
  readonly file_count: number;
  readonly bytes_imported: string;
  readonly correlation_id: string;
}

/** The seam, so a panel test does not need a desktop runtime. */
export interface WorldTransferClient {
  exportWorld(options: { readonly worldId: string; readonly destination: string }): Promise<WorldExportReport>;
  importWorld(options: { readonly source: string }): Promise<WorldImportReport>;
  /** Exports one being's fate chart into `<worlds>/<world_id>/exports/fate-<being_id>/`. */
  exportFateChart(options: {
    readonly worldId: string;
    readonly beingId: string;
  }): Promise<FateChartExportReport>;
  /** Exports one card out of the world, to a caller-chosen directory. */
  exportCharacterCard(options: {
    readonly worldId: string;
    readonly cardId: string;
    readonly destination: string;
  }): Promise<CharacterCardReport>;
  /** Imports a card directory into the world's `cards/`. */
  importCharacterCard(options: {
    readonly worldId: string;
    readonly source: string;
  }): Promise<CharacterCardReport>;
  /** Writes the world's own card (seed, generator, summary) into its `cards/` directory. */
  exportWorldCard(options: {
    readonly worldId: string;
    readonly summary?: string;
  }): Promise<WorldCardReport>;
  /**
   * Copies a world-card directory back into the world it describes.
   *
   * `worldId` is the *target* world, exactly like `importCharacterCard`: the host verifies the
   * card against that world and refuses a card that describes a different one
   * (`details.reason = "card-world-mismatch"`). Unlike a character card, a world card is not
   * portable between worlds — it is the world's identity (id, seed, generator version).
   */
  importWorldCard(options: {
    readonly worldId: string;
    readonly source: string;
  }): Promise<WorldCardReport>;
}

/** Production client: two `invoke` calls, each passing the frozen snake_case arguments. */
export function createTauriWorldTransferClient(): WorldTransferClient {
  return {
    async exportWorld(options) {
      return invoke<WorldExportReport>(EXPORT_WORLD_COMMAND, {
        world_id: options.worldId,
        destination: options.destination,
      });
    },
    async importWorld(options) {
      return invoke<WorldImportReport>(IMPORT_WORLD_COMMAND, { source: options.source });
    },
    async exportFateChart(options) {
      return invoke<FateChartExportReport>(EXPORT_FATE_CHART_COMMAND, {
        world_id: options.worldId,
        being_id: options.beingId,
      });
    },
    async exportCharacterCard(options) {
      return invoke<CharacterCardReport>(EXPORT_CHARACTER_CARD_COMMAND, {
        world_id: options.worldId,
        card_id: options.cardId,
        destination: options.destination,
      });
    },
    async importCharacterCard(options) {
      return invoke<CharacterCardReport>(IMPORT_CHARACTER_CARD_COMMAND, {
        world_id: options.worldId,
        source: options.source,
      });
    },
    async exportWorldCard(options) {
      // `summary` is `Option<String>` on the host: omit it rather than sending `null`, which the
      // host's `deny_unknown_fields`/`Option` pair reads as a decode error rather than as "none".
      const request: Record<string, unknown> = { world_id: options.worldId };
      const summary = options.summary?.trim();
      if (summary !== undefined && summary.length > 0) {
        request['summary'] = summary;
      }
      return invoke<WorldCardReport>(EXPORT_WORLD_CARD_COMMAND, request);
    },
    async importWorldCard(options) {
      return invoke<WorldCardReport>(IMPORT_WORLD_CARD_COMMAND, {
        world_id: options.worldId,
        source: options.source,
      });
    },
  };
}
