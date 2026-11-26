/**
 * 审批页的筛选栏：状态、工具、时间窗。
 *
 * 三个下拉都是闭集（状态用 `APPROVAL_STATES`、时间窗用 `WINDOW_FILTERS`、工具用宿主闭集 + 本页出现过的名字），
 * 没有自由文本输入：手打一个不存在的状态只会让人以为筛到了东西，而实际什么都没筛到。
 */
import type { ApprovalRequest } from './client';
import {
  ALL,
  STATUS_FILTERS,
  STATUS_FILTER_LABELS,
  WINDOW_FILTERS,
  WINDOW_FILTER_LABELS,
  isStatusFilter,
  isWindowFilter,
  isFiltering,
  type ApprovalsFilter,
  type StatusFilter,
  type ToolFilter,
  type WindowFilter,
} from './filters';

export interface ApprovalsFiltersProps {
  readonly filter: ApprovalsFilter;
  /** 工具下拉的取值（含本页出现过的未知工具名）。 */
  readonly tools: readonly string[];
  /** 通过筛选的行数。 */
  readonly shown: number;
  /** 本页读到的行数（筛选的分母）。 */
  readonly read: readonly ApprovalRequest[];
  /** 被当前筛选藏起来的待批行数：>0 时报警，这些请求仍在队列里等裁决。 */
  readonly hiddenPending: number;
  readonly onStatus: (status: StatusFilter) => void;
  readonly onTool: (tool: ToolFilter) => void;
  readonly onWindow: (window: WindowFilter) => void;
  readonly onReset: () => void;
}

export function ApprovalsFilters({
  filter,
  tools,
  shown,
  read,
  hiddenPending,
  onStatus,
  onTool,
  onWindow,
  onReset,
}: ApprovalsFiltersProps) {
  return (
    <section className="apx__filters apx__block" data-testid="approvals-filters" aria-label="筛选">
      <h2 className="apx__block-title">筛选</h2>
      <div className="apx__filter-grid">
        <label className="apx__field">
          <span>状态</span>
          <select
            data-testid="approvals-filter-status"
            value={filter.status}
            onChange={(event) => {
              const next = event.target.value;
              if (isStatusFilter(next)) onStatus(next);
            }}
          >
            {STATUS_FILTERS.map((value) => (
              <option key={value} value={value}>
                {STATUS_FILTER_LABELS[value]}
              </option>
            ))}
          </select>
        </label>
        <label className="apx__field">
          <span>工具</span>
          <select
            data-testid="approvals-filter-tool"
            value={filter.tool}
            onChange={(event) => onTool(event.target.value)}
          >
            <option value={ALL}>全部工具</option>
            {tools.map((tool) => (
              <option key={tool} value={tool}>
                {tool}
              </option>
            ))}
          </select>
        </label>
        <label className="apx__field">
          <span>时间窗</span>
          <select
            data-testid="approvals-filter-window"
            value={filter.window}
            onChange={(event) => {
              const next = event.target.value;
              if (isWindowFilter(next)) onWindow(next);
            }}
          >
            {WINDOW_FILTERS.map((value) => (
              <option key={value} value={value}>
                {WINDOW_FILTER_LABELS[value]}
              </option>
            ))}
          </select>
        </label>
        <button
          type="button"
          className="button"
          data-testid="approvals-filter-reset"
          onClick={onReset}
          disabled={!isFiltering(filter)}
        >
          清除筛选
        </button>
      </div>
      <p className="hint" data-testid="approvals-filter-summary">
        筛选后 {shown} / {read.length} 条（只作用于本页已读到的 {read.length} 条，不是整条队列）。
      </p>
      <p className="hint" data-testid="approvals-filter-tick">
        时间窗按 tick {filter.tick} 判断（与裁决用的 tick 是同一个值）：窗口是半开区间 [granted_at, expires_at)。
      </p>
      {hiddenPending > 0 ? (
        <p className="hint apx__warn" data-testid="approvals-filter-hides-pending">
          注意：当前筛选藏起了 {hiddenPending} 条待批请求。它们仍然在队列里等裁决，只是不显示在这个视图里。
        </p>
      ) : null}
    </section>
  );
}
