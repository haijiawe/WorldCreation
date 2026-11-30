/**
 * AI 面板“最近被拒绝的 proposal”列表的数据来源。
 *
 * 冻结的 `AiStatusDto`（契约 §4.6）携带拒绝*计数*
 * （`proposals_rejected`、`proposals_expired`），没有列表：不存在
 * `recent_rejections` 字段，在这里发明一个正是 §4.6/§4.7 所禁止的。
 * forbid ("按契约字段原样，不要自创字段"). The rejection rows that DO exist on
 * wire 上传的是 §4.2 的 `proposal.*` 事件，既有的 `event_feed`
 * 投影已经暴露它们——每个事件的 `kind` 就是稳定的拒绝码
 * （`proposal.stale`、`proposal.unknown_kind`、`proposal.malformed`），其
 * `summary` 是不透明的展示文本。
 *
 * 因此本模块是把只读事件流纯投影成 AI
 * 面板列表。它不新增 wire 字段、不新增命令、也不新增第二份 DTO：
 *
 *   proposal.stale        -> 拒绝：proposal 基于过期的 revision
 *   proposal.unknown_kind -> 拒绝：proposal 的类型不是这个世界认识的
 *   proposal.malformed    -> 拒绝：proposal 正文未通过校验
 *
 * `proposal.expired` 与 `proposal.accepted` 刻意**不**在列表中：
 * 它们是各自独立的结果、各有计数器（§4.6），把它们折叠进
 * “rejected”会让徽章已经显示的数字被重复统计。
 *
 * 这里不解析 `summary`；kind 是代码，summary 是文本。
 */
import type { EventRow } from '@worldcreation/contracts';

import type { ProjectionQueryOptions, WorldProjectionClient } from '../projection/client';

/** §4.2 中表示“该 proposal 被拒绝”的三个事件类型。 */
export const REJECTION_KINDS = [
  'proposal.stale',
  'proposal.unknown_kind',
  'proposal.malformed',
] as const;

export type RejectionKind = (typeof REJECTION_KINDS)[number];

/** 每个拒绝码对应的简短中文标签；原始 kind 仍原样显示。 */
export const REJECTION_LABELS: Record<RejectionKind, string> = {
  'proposal.stale': '提案基于过期 revision 被拒绝',
  'proposal.unknown_kind': '未知提案类型被拒绝',
  'proposal.malformed': '提案格式不合法被拒绝',
};

/** 一条被拒绝的 proposal，按面板展示的样子。 */
export interface RejectedProposal {
  /** u64 十进制字符串，原样保留（同时也是排序键）。 */
  readonly sequence: string;
  /** u64 十进制字符串，原样保留。 */
  readonly tick: string;
  /** 拒绝码：事件 `kind`，原样显示（例如 `proposal.stale`）。 */
  readonly code: RejectionKind;
  /** 该码的人读标签；仅供展示。 */
  readonly label: string;
  /** 不透明的事件摘要（§5.3）：原样呈现，从不解析。 */
  readonly detail: string;
  /** proposal 主体的实体 id，不透明文本。 */
  readonly subjectId: string;
}

/** 某个事件类型是否属于这三个拒绝码之一。 */
export function isRejectionKind(kind: string): kind is RejectionKind {
  return (REJECTION_KINDS as readonly string[]).includes(kind);
}

/**
 * 已为事件流取回的拒绝行中最新优先的切片。
 *
 * `limit` 会被钳制，绝不被信任：面板要 5 条，而调用方要负数
 * 或小数时，得到的是空列表而不是切片的意外。排序按 `sequence`
 * 以 u64 十进制字符串（BigInt）而非 `number` 进行，因此超过 2^53 的流仍能正确排序。
 * `number`，因此超过 2^53 的事件流仍能正确排序。
 */
export function selectRecentRejections(
  rows: readonly EventRow[],
  limit = 5,
): RejectedProposal[] {
  const cap = Number.isFinite(limit) ? Math.max(0, Math.floor(limit)) : 0;
  if (cap === 0) {
    return [];
  }
  return rows
    .filter((row): row is EventRow & { kind: RejectionKind } => isRejectionKind(row.kind))
    .map((row) => ({
      sequence: row.sequence,
      tick: row.tick,
      code: row.kind,
      label: REJECTION_LABELS[row.kind],
      detail: row.summary,
      subjectId: row.subject_id,
    }))
    .sort((left, right) => compareU64(right.sequence, left.sequence))
    .slice(0, cap);
}

/**
 * 面板消费的只读事件流，通过注入，使面板自身从不
 * 持有 `WorldProjectionClient`（其测试也就不需要投影 fixture）。
 */
export interface AiRejectionSource {
  recentRejections(limit: number): Promise<readonly RejectedProposal[]>;
}

/**
 * 对既有 `event_feed` 投影的适配器。
 *
 * `scanLimit` 是检查多少条最新事件：拒绝码很
 * 稀疏（大多数事件是世界事件），因此扫描事件流的一页并
 * 保留其中最新的拒绝。比这一页更旧的拒绝
 * 就是不显示——面板在自己的文案里说明，而不是假装
 * 列表完整；而从一个侧面板分页整个事件流会带来
 * 第二套独立的翻页状态，却换不来任何展示收益。
 */
export function createEventFeedRejectionSource(
  client: WorldProjectionClient,
  worldId: string,
  scanLimit = 100,
): AiRejectionSource {
  return {
    async recentRejections(limit: number) {
      const options: ProjectionQueryOptions = { worldId, cursor: null, limit: scanLimit };
      const page = await client.queryEvents(options);
      return selectRecentRejections(page.rows, limit);
    },
  };
}

/** 比较两个 u64 十进制字符串，不经过 `number`。 */
function compareU64(left: string, right: string): number {
  const a = BigInt(left);
  const b = BigInt(right);
  if (a < b) {
    return -1;
  }
  return a > b ? 1 : 0;
}