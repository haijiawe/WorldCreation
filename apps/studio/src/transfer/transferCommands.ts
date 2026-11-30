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

/** 命令名，每个只拼写一次。 */
export const EXPORT_WORLD_COMMAND = 'export_world';
export const IMPORT_WORLD_COMMAND = 'import_world';
export const EXPORT_FATE_CHART_COMMAND = 'export_fate_chart';
/**
 * 命理图*导入*控件本会调用的命令。它**未在宿主注册**——
 * 留着这个名字是为了让缺失的注册能被 grep 到，下面的禁用控件也用它。
 * 关于确认这一点的检查，见 `FateChartImportControl` 的注释。
 */
export const IMPORT_FATE_CHART_COMMAND = 'import_fate_chart';
export const EXPORT_CHARACTER_CARD_COMMAND = 'export_character_card';
export const IMPORT_CHARACTER_CARD_COMMAND = 'import_character_card';
export const EXPORT_WORLD_CARD_COMMAND = 'export_world_card';
export const IMPORT_WORLD_CARD_COMMAND = 'import_world_card';

/**
 * `export_world_card` 的应答（`app_api::export::cards::WorldCardReport`）。
 *
 * 世界卡描述的是 *世界*——它的种子与生成器——而不是某个 being，这就是它
 * 放在这里而不是卡片面板的原因：卡片面板的产物是关于人的。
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
  /** 当一张相同的世界卡已存在时为 false（`card_id` 由内容派生）。 */
  readonly created: boolean;
  readonly correlation_id: string;
}

/**
 * `export_fate_chart` 的应答（`app_api::export::fate::FateExportReport`）。
 *
 * 两个摘要都保留：`content_hash` 绑定文件集，`chart_hash` 只绑定 `chart.json`，
 * 而只带其中一个的支持粘贴无法区分“图变了”与
 * “图旁边某个文件变了”。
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

/** `export_world` 的应答（`app_api::export::ExportReport`）。 */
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

/** `import_world` 的应答（`app_api::export::ImportReport`）。 */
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

/** 接缝，这样面板测试就不需要桌面运行时。 */
export interface WorldTransferClient {
  exportWorld(options: { readonly worldId: string; readonly destination: string }): Promise<WorldExportReport>;
  importWorld(options: { readonly source: string }): Promise<WorldImportReport>;
  /** 把某个 being 的命理图导出到 `<worlds>/<world_id>/exports/fate-<being_id>/`。 */
  exportFateChart(options: {
    readonly worldId: string;
    readonly beingId: string;
  }): Promise<FateChartExportReport>;
  /** 把一张卡从世界里导出到调用方指定的目录。 */
  exportCharacterCard(options: {
    readonly worldId: string;
    readonly cardId: string;
    readonly destination: string;
  }): Promise<CharacterCardReport>;
  /** 把卡片目录导入到世界的 `cards/`。 */
  importCharacterCard(options: {
    readonly worldId: string;
    readonly source: string;
  }): Promise<CharacterCardReport>;
  /** 把世界自己的卡（种子、生成器、摘要）写进它的 `cards/` 目录。 */
  exportWorldCard(options: {
    readonly worldId: string;
    readonly summary?: string;
  }): Promise<WorldCardReport>;
  /**
   * 把世界卡目录复制回它所描述的那个世界。
   *
   * `worldId` 是*目标* 世界，与 `importCharacterCard` 完全一样：宿主会拿那张卡
   * 对照该世界校验，并拒绝描述另一个世界的卡
   * （`details.reason = "card-world-mismatch"`）。与角色卡不同，世界卡不能
   * 在世界之间搬移——它就是世界的身份（id、种子、生成器版本）。
   */
  importWorldCard(options: {
    readonly worldId: string;
    readonly source: string;
  }): Promise<WorldCardReport>;
}

/** 生产客户端：两次 `invoke` 调用，各自传入冻结的 snake_case 参数。 */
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
      // `summary` 在宿主上是 `Option<String>`：省略它，而不是发送 `null`，后者会被
      // 宿主的 `deny_unknown_fields`/`Option` 组合读成解码错误，而不是“没有”。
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
