/**
 * 审批页的筛选与排序规则（纯函数，不含 React）。
 *
 * 为什么这些规则必须留在客户端：`approval_list` 只回答「这一页有哪些行」，既没有按状态/工具/时间窗
 * 过滤的参数，也没有排序参数。所以这里的筛选不是「向宿主查询」，而是「对本页已读到的行做投影」。
 * 这个差别必须由 UI 说出来（见 `ApprovalsFilters` 的 `approvals-filter-summary`），否则操作员会以为
 * 筛选掉的 20 条待批请求不存在——那正好是审批界面最不能犯的错。
 */
import { APPROVAL_STATES, APPROVAL_TOOLS, type ApprovalRequest, type ApprovalState } from './client';

/** `all` 表示不筛状态。 */
export type StatusFilter = ApprovalState | 'all';

/** 时间窗筛选：`all` 不筛，其余与 `windowPhaseOf` 的三个相位一一对应。 */
export type WindowFilter = 'all' | 'open' | 'not_started' | 'ended';

/**
 * 工具筛选。**故意不是闭集窄类型**：`ApprovalRequest.tool` 在契约里是裸 `string`
 * （宿主可能回一个本版本不认识的工具名），用闭集类型会把这种行从筛选器里抹掉。
 * `'all'` 是唯一保留值；闭环的真实取值范围由 `toolChoices` 现场算出来。
 */
export type ToolFilter = string;

/** 不被任何筛选命中的哨兵值（「全部」）。 */
export const ALL = 'all';

export const STATUS_FILTERS: readonly StatusFilter[] = [ALL, ...APPROVAL_STATES];

export const STATUS_FILTER_LABELS: Readonly<Record<StatusFilter, string>> = {
  all: '全部状态',
  pending: '待裁决',
  approved: '已批准',
  denied: '已拒绝',
  expired: '已过期',
};

export const WINDOW_FILTERS: readonly WindowFilter[] = [ALL, 'open', 'not_started', 'ended'];

export const WINDOW_FILTER_LABELS: Readonly<Record<WindowFilter, string>> = {
  all: '全部时间窗',
  open: '窗口仍开着',
  not_started: '窗口还没开始',
  ended: '窗口已关闭',
};

/** 时间窗的三个相位（不含 `all`）。 */
export type WindowPhase = Exclude<WindowFilter, 'all'>;

/**
 * 窗口是半开区间 `[granted_at, expires_at)`：宿主在 tick ≥ `expires_at` 时判过期，
 * 在 tick < `granted_at` 时请求还没有生效。两端都不猜——用同一个参照 tick 判断。
 */
export function windowPhaseOf(row: ApprovalRequest, tick: number): WindowPhase {
  if (tick < row.granted_at) return 'not_started';
  if (tick >= row.expires_at) return 'ended';
  return 'open';
}

export interface ApprovalsFilter {
  readonly status: StatusFilter;
  readonly tool: ToolFilter;
  readonly window: WindowFilter;
  /** 时间窗的参照 tick。页面只有一个「现在是第几 tick」，就是裁决用的那个 tick。 */
  readonly tick: number;
}

/** 没有任何筛选条件（时间窗仍是 `all`，所以 `tick` 不参与判断）。 */
export function noFilter(tick: number): ApprovalsFilter {
  return { status: ALL, tool: ALL, window: ALL, tick };
}

export function isFiltering(filter: ApprovalsFilter): boolean {
  return filter.status !== ALL || filter.tool !== ALL || filter.window !== ALL;
}

export function matchesFilter(row: ApprovalRequest, filter: ApprovalsFilter): boolean {
  if (filter.status !== ALL && row.state !== filter.status) return false;
  if (filter.tool !== ALL && row.tool !== filter.tool) return false;
  if (filter.window !== ALL && windowPhaseOf(row, filter.tick) !== filter.window) return false;
  return true;
}

/** 通过筛选的行，保持宿主给的顺序（不在客户端重排待批队列）。 */
export function selectRows(
  rows: readonly ApprovalRequest[],
  filter: ApprovalsFilter,
): ApprovalRequest[] {
  return rows.filter((row) => matchesFilter(row, filter));
}

/** 待批队列：筛选后仍为 `pending` 的行。 */
export function pendingRows(rows: readonly ApprovalRequest[]): ApprovalRequest[] {
  return rows.filter((row) => row.state === 'pending');
}

/**
 * 已决审计：筛选后的终态行，按 `decided_at` 倒序；同刻按 id 倒序。
 *
 * 倒序的理由是审计的用途——刚发生的事在最上面。加 id 作次序键是为了让同 tick 的多条裁决有稳定顺序，
 * 否则列表顺序会随宿主返回顺序漂移，操作员读到的「历史」就不唯一。
 */
export function auditRows(rows: readonly ApprovalRequest[]): ApprovalRequest[] {
  return rows
    .filter((row) => row.state !== 'pending')
    .slice()
    .sort((left, right) => {
      const leftAt = left.decided_at ?? 0;
      const rightAt = right.decided_at ?? 0;
      if (leftAt !== rightAt) return rightAt - leftAt;
      return right.id - left.id;
    });
}

/** 筛选器里「工具」下拉的取值：闭集里的七个工具，加上本页实际出现过的未知工具名。 */
export function toolChoices(rows: readonly ApprovalRequest[]): string[] {
  const choices: string[] = [...APPROVAL_TOOLS];
  for (const row of rows) {
    if (!choices.includes(row.tool)) choices.push(row.tool);
  }
  return choices;
}

export function isStatusFilter(value: string): value is StatusFilter {
  return (STATUS_FILTERS as readonly string[]).includes(value);
}

export function isWindowFilter(value: string): value is WindowFilter {
  return (WINDOW_FILTERS as readonly string[]).includes(value);
}
