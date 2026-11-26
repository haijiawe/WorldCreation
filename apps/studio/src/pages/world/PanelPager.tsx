/**
 * 投影面板共用的分页脚注。
 *
 * 和表格化之前的实现保持一致：只在 `ready` 时出现，数量用「已加载 N 条」，
 * 游标用完显示「已到末尾」，`wasReset`（后端游标过期、换成最新 revision 的第一页）
 * 单独提示 —— 这条提示必须留着，否则用户会把「行被替换」误读成「世界丢了事件」。
 */
import type { PanelState } from '../useProjectionPanel';

export interface PanelPagerProps<T> {
  /** testid 前缀与文案命名空间，例如 `being-list`。 */
  readonly panel: string;
  readonly state: PanelState<T>;
  readonly onLoadMore: () => void;
}

export function PanelPager<T>({ panel, state, onLoadMore }: PanelPagerProps<T>) {
  if (state.status !== 'ready') {
    return null;
  }
  return (
    <div className="pager">
      <span className="pager__count" data-testid={`${panel}-loaded-count`}>
        已加载 {state.rows.length} 条
      </span>
      {state.wasReset ? (
        <p className="pager__notice" data-testid={`${panel}-reset-notice`}>
          游标已过期：后端返回了最新 revision 的第一页，旧行已被替换（不是追加）。
        </p>
      ) : null}
      {state.nextCursor === null ? (
        <span className="pager__end" data-testid={`${panel}-all-loaded`}>
          已到末尾
        </span>
      ) : (
        <button
          type="button"
          className="button"
          data-testid={`${panel}-load-more`}
          onClick={onLoadMore}
          disabled={state.isLoadingMore}
        >
          {state.isLoadingMore ? '正在加载下一页…' : '加载更多'}
        </button>
      )}
    </div>
  );
}
