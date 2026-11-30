// 角色卡的批量导出。
//
// 为什么是*目录*而不是文件：`export_character_card` 并不写一个
// 文件，它发布一个卡片*产物目录*——`card.json` 加上对其做哈希的
// `manifest.json`。Rust 侧在三处这么说：
//
//   * `crates/app-api/src/export/cards/ops.rs:175` 接收 `destination:
//     Option<&Path>`，并要求 `destination.parent()` 已是
//     一个存在的目录；
//   * `crates/app-api/src/export.rs:424`（`write_artifact`）先暂存
//     `<parent>/.<name>.tmp-<pid>-<seq>`，再重命名到位置，因此
//     目的地是一个原子出现的目录，要么完整要么不存在；
//     * `apps/studio/src-tauri/src/lib.rs:1666` 处的宿主命令写明
//   “`destination` 是产物目录本身，不是父目录：调用方
//     选定最终名称，而 API 拒绝覆盖已存在的其他
//     目录。”
//     已经存在的目录。”
//
// 最后一句话决定了本模块的形状。让每张选中的卡片共用一个目的地行
// 不通：第二张卡会写进一个已装着另一张卡的目录，而
// `crates/app-api/src/export/cards/artifact.rs:505` 会以
// `card-destination-not-writable` 拒绝。因此用户选一个*根*目录，
// 它必须已存在，每张卡落到 `<root>/character-<card_id>/`——
// 与规范布局所用相同的名字，镜像自 `CHARACTER_CARD_DIR_
// 规范布局所使用相同的名字，镜像自 `CHARACTER_CARD_DIR_
// PREFIX`（见 `crates/app-api/src/export/cards/mod.rs:91`）。
//
// 运行器刻意保持愚笨：它按顺序遍历所选，逐张等待，
// 并把每次拒绝变成一个条目，而不是任其外逸。一张失败的卡绝不能
// 挡住它后面的卡，而调用方必须能准确说出哪些失败了。
// 能准确说出哪些失败了。

import type { CardsClient, CharacterCardSummary } from './client';
import type { ProjectionFailure } from '../projection/errors';
import { explainCardCreateError } from './errors';

/**
 * 镜像 `CHARACTER_CARD_DIR_PREFIX`（`crates/app-api/src/export/cards/mod.rs:
 * 91`）。保留为字面量而不从 Rust 取，是因为前端
 * 没有常量的通道，而这个名字是规范导出已经在用的
 * 磁盘契约的一部分。
 */
export const CARD_DIRECTORY_PREFIX = 'character-';

/**
 * 在用户选定的根之下，一张卡的产物目录。
 *
 * 刻意只做字符串处理：宿主不创建任何东西，我们也不创建。不存在
 * 的根会以宿主自身针对该卡的 `card-destination-not-writable` 失败
 * 浮现，这比我们替文件系统猜测更诚实。
 * 我们替文件系统猜测。
 */
export function exportDirectoryFor(root: string, cardId: string): string {
  const trimmed = trimTrailingSeparators(root.trim());
  // 保留用户输入的分隔符。Windows 路径（"D:\cards"）与 POSIX
  // 路径（"/home/me/cards"）都能原样往返；由宿主解析任一形式。
  const separator = trimmed.includes('\\') && !trimmed.includes('/') ? '\\' : '/';
  // 裸根是唯一一种去空白后的值仍以分隔符结尾的情形（"/" 或 "\"），
  // 因此再加上我们的分隔符会产生 "//character-…"。
  const joiner = /[\\/]$/.test(trimmed) ? '' : separator;
  return `${trimmed}${joiner}${CARD_DIRECTORY_PREFIX}${cardId}`;
}

function trimTrailingSeparators(value: string): string {
  // 保留单独的 "/"（POSIX 根）不动；去掉更深的尾部分隔符。
  const stripped = value.replace(/[\\/]+$/, '');
  return stripped.length === 0 ? value.slice(0, 1) : stripped;
}

/** 批处理中一张卡的结果。 */
export type CardBatchEntry =
  | {
      readonly kind: 'exported';
      readonly cardId: string;
      /** 屏幕上如何称呼这张卡：用它的名字，否则用它的 id。 */
      readonly label: string;
      readonly directory: string;
      readonly contentHash: string;
      /** 当宿主重新核验了一份完全相同的产物而没有写入时为 false。 */
      readonly created: boolean;
    }
  | {
      readonly kind: 'failed';
      readonly cardId: string;
      readonly label: string;
      readonly failure: ProjectionFailure;
    };

/** 整个批，按选择顺序。 */
export interface CardBatchOutcome {
  /** 用户选定的根目录，已去空白。逐卡路径由它派生。 */
  readonly destination: string;
  readonly total: number;
  readonly exported: number;
  readonly failed: number;
  readonly entries: readonly CardBatchEntry[];
}

export interface CardBatchExportOptions {
  readonly client: CardsClient;
  readonly worldId: string;
  /** 根目录，按所输入的形式。使用前去空白；绝不创建。 */
  readonly destination: string;
  /** 已按选择顺序——本模块不重排。 */
  readonly cards: readonly CharacterCardSummary[];
}

/**
 * 依次导出每张卡，一次一个宿主调用。
 *
 * 串行而非 `Promise.all` 有两个原因：简报的语义（失败
 * 不得取消其兄弟，且报告顺序必须是选择顺序），以及宿主
 * 自身——`write_artifact` 每次调用都暂存一个临时
 * 目录，因此对同一根的重叠调用在失败时会堆起一堆非确定的
 * `.tmp-*` 兄弟文件，而不是一次干净利落的拒绝。
 *
 * 对单卡的拒绝绝不抛出。只有当上游坏到
 * 连 catch 块都跑不了时它才抛出（那会是我们这里的 bug，
 * 而不是卡片的问题）。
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
      // eslint-disable-next-line no-await-in-loop -- 按契约串行。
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

/** 面板在逐卡列表上方显示的一行计数。 */
export function batchSummaryText(outcome: CardBatchOutcome): string {
  const head = `共 ${outcome.total} 张，成功导出 ${outcome.exported} 张`;
  return outcome.failed === 0 ? `${head}。` : `${head}，失败 ${outcome.failed} 张。`;
}

/** 未导出成功的卡片名，用于“究竟是哪些”那句话。 */
export function failedCardLabels(outcome: CardBatchOutcome): readonly string[] {
  return outcome.entries
    .filter((entry): entry is Extract<CardBatchEntry, { kind: 'failed' }> => entry.kind === 'failed')
    .map((entry) => entry.label);
}
