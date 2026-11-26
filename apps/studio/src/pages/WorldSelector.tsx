/**
 * 世界选择器：`list_worlds`（contract §5.3 item 11）的结果与当前选中世界。
 *
 * 选中世界是整页可查询的前提：每个投影请求都带 `world_id`，面板又按 id 做 key，
 * 所以切换世界是重新发查询，而不是给另一个世界的行换个标签。
 *
 * 五个状态一律走共享的 `PanelStatus`（`pages/panelStates.tsx`）：
 * 加载 / 空 / 就绪 / 错误 / 背压，空世界列表就是这个空态，不另立一种。
 *
 * `variant`：
 * - `panel`（默认）：独立一节，带标题与说明，给单独使用选择器的场景；
 * - `bar`：只保留标签、下拉与已选世界事实，塞进世界条第一格。
 *   两种变体共用同一套 testid，避免同样的东西在测试里有两套名字。
 */
import type { ChangeEvent } from 'react';

import type { WorldSummary } from '@worldcreation/contracts';
import { PanelStatus, type StatusView } from './panelStates';

export interface WorldSelectorProps {
  readonly state: StatusView;
  /** Worlds from the last successful listing. */
  readonly worlds: readonly WorldSummary[];
  /** Currently selected world id, or `null` when none is selectable. */
  readonly selectedId: string | null;
  readonly onSelect: (worldId: string) => void;
  readonly onReload: () => void;
  /** 渲染形态：独立面板或世界条里的一格。默认 `panel`。 */
  readonly variant?: 'panel' | 'bar';
}

export function WorldSelector({
  state,
  worlds,
  selectedId,
  onSelect,
  onReload,
  variant = 'panel',
}: WorldSelectorProps) {
  const selected = worlds.find((world) => world.world_id === selectedId);

  const body = (
    <>
      <PanelStatus
        panel="world-list"
        state={state}
        loadingText="正在列出世界…"
        emptyText="还没有任何世界：list_worlds 返回了空列表，因此没有可查询的投影。"
        onReload={onReload}
      />

      {worlds.length > 0 ? (
        <>
          <label className="world-selector__label" htmlFor="world-selector">
            当前世界
          </label>
          <select
            id="world-selector"
            className="world-selector__select"
            data-testid="world-selector"
            value={selectedId ?? ''}
            disabled={state.status !== 'ready'}
            onChange={(event: ChangeEvent<HTMLSelectElement>) => {
              onSelect(event.target.value);
            }}
          >
            {worlds.map((world) => (
              <option key={world.world_id} value={world.world_id} data-testid={`world-option-${world.world_id}`}>
                {world.name}
              </option>
            ))}
          </select>
          {selected ? (
            <p className="hint world-selector__facts" data-testid="world-selected-facts">
              tick <span className="facts__u64" data-testid="world-selected-tick">{selected.tick}</span>
              {' · '}revision{' '}
              <span className="facts__u64" data-testid="world-selected-revision">{selected.revision}</span>
              {' · '}
              <code className="facts__path" data-testid="world-selected-id">{selected.world_id}</code>
            </p>
          ) : null}
        </>
      ) : null}
    </>
  );

  if (variant === 'bar') {
    return (
      <div className="world-bar__select" data-testid="panel-world-selector">
        {body}
      </div>
    );
  }

  return (
    <section className="panel" data-testid="panel-world-selector">
      <h2>世界选择</h2>
      <p className="panel__note">
        view <code>list_worlds</code> · 先列出所有世界，再按所选世界的 <code>world_id</code> 查询投影。
      </p>
      {body}
    </section>
  );
}
