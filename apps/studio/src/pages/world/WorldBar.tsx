/**
 * 顶部世界条：第一层信息架构。
 *
 * 一句话职责：让用户在任何页签下都能看见「我在哪个世界、世界走到什么时候了、
 * 有多少生灵和地点」，并且有一个稳定的位置放「推进/暂停」这类世界级动作。
 *
 * 数据全部来自 `list_worlds` 与 `world_overview` 两个已存在的只读投影，
 * 没有新增查询、没有本地估算：概览没就绪时显示破折号并说明原因，
 * 不拿世界选择器里那份 `list_worlds` 的 tick 冒充概览值 —— 两者可能不是同一 revision。
 *
 * `advanceSlot` 是留给推进单元（世界级 command）的挂载点：本页不实现推进，
 * 也不伪造按钮，槽位为空时明确写成「未接入」。
 */
import type { ReactNode } from 'react';

import type { WorldOverviewRow, WorldSummary } from '@worldcreation/contracts';

import type { StatusView } from '../panelStates';
import type { PanelState } from '../useProjectionPanel';
import { WorldSelector } from '../WorldSelector';
import { formatCalendar } from './format';
import { projectionHealth, type ProjectionHealth } from './states';

export interface WorldBarProps {
  readonly listState: StatusView;
  readonly worlds: readonly WorldSummary[];
  readonly selectedId: string | null;
  readonly onSelect: (worldId: string) => void;
  readonly onReloadList: () => void;
  /** 概览面板状态；尚未选中世界时为 `undefined`（区别于「加载中」）。 */
  readonly overview?: PanelState<WorldOverviewRow>;
  /** 推进单元的挂载点；未接入时留空，由本组件渲染明确的占位说明。 */
  readonly advanceSlot?: ReactNode;
}

/** 一份世界条事实的显示值 + 它为什么是这个值。 */
interface FactView {
  readonly text: string;
  readonly state: 'ready' | 'loading' | 'empty' | 'error' | 'backpressure' | 'no-world';
}

const DASH = '—';

function factFrom(state: PanelState<WorldOverviewRow> | undefined, read: (row: WorldOverviewRow) => string): FactView {
  if (state === undefined) {
    return { text: DASH, state: 'no-world' };
  }
  if (state.status !== 'ready') {
    return { text: DASH, state: state.status };
  }
  const row = state.rows[0];
  if (row === undefined) {
    return { text: DASH, state: 'empty' };
  }
  return { text: read(row), state: 'ready' };
}

/** 事实缺值时的解释：一句话说清是「没选世界」还是「概览没读到」。 */
function factNote(state: PanelState<WorldOverviewRow> | undefined): string | null {
  if (state === undefined) {
    return null;
  }
  switch (state.status) {
    case 'ready':
      return null;
    case 'loading':
      return '概览正在加载：tick / 日历 / 生灵数先从概览读取，读到之前不显示估值。';
    case 'empty':
      return '概览为空：后端没有返回这个世界的摘要行，因此没有可显示的 tick 与计数。';
    case 'error':
      return '概览读取失败：见下方指标卡里的错误码与恢复建议。';
    case 'backpressure':
      return '模拟正在背压：概览暂时不可读，见下方指标卡的退避说明。';
  }
}

/** 健康芯片：只给结论（未推进 / 落后 / 正常），完整解释放在指标卡里。 */
function healthChip(health: ProjectionHealth | null): { text: string; kind: string } {
  if (health === null) {
    return { text: '概览未就绪', kind: 'unknown' };
  }
  switch (health.kind) {
    case 'tick-zero':
      return { text: '还没推进过', kind: 'tick-zero' };
    case 'revision-behind':
      return { text: '投影落后', kind: 'revision-behind' };
    case 'fresh':
      return { text: '投影正常', kind: 'fresh' };
  }
}

export function WorldBar({
  listState,
  worlds,
  selectedId,
  onSelect,
  onReloadList,
  overview,
  advanceSlot,
}: WorldBarProps) {
  const row = overview !== undefined && overview.status === 'ready' ? overview.rows[0] ?? null : null;
  const health = row === null ? null : projectionHealth(row);
  const chip = healthChip(health);
  const tick = factFrom(overview, (value) => value.tick);
  const calendar = factFrom(overview, (value) => formatCalendar(value.calendar));
  const beings = factFrom(overview, (value) => `${value.alive_count} 存活 / 共 ${value.being_count}`);
  const locations = factFrom(overview, (value) => String(value.location_count));
  const note = factNote(overview);

  return (
    <section className="world-bar" data-testid="world-bar" aria-label="世界条">
      <div className="world-bar__selector">
        <WorldSelector
          state={listState}
          worlds={worlds}
          selectedId={selectedId}
          onSelect={onSelect}
          onReload={onReloadList}
          variant="bar"
        />
      </div>

      <dl className="world-bar__facts">
        <div className="world-bar__fact" data-testid="world-bar-fact-tick" data-state={tick.state}>
          <dt>tick</dt>
          <dd className="facts__u64" data-testid="world-bar-tick">
            {tick.text}
          </dd>
        </div>
        <div className="world-bar__fact" data-testid="world-bar-fact-calendar" data-state={calendar.state}>
          <dt>日历</dt>
          <dd data-testid="world-bar-calendar">{calendar.text}</dd>
        </div>
        <div className="world-bar__fact" data-testid="world-bar-fact-beings" data-state={beings.state}>
          <dt>生灵</dt>
          <dd data-testid="world-bar-beings">{beings.text}</dd>
        </div>
        <div className="world-bar__fact" data-testid="world-bar-fact-locations" data-state={locations.state}>
          <dt>地点数</dt>
          <dd data-testid="world-bar-locations">{locations.text}</dd>
        </div>
        <div className="world-bar__fact" data-testid="world-bar-fact-health">
          <dt>投影</dt>
          <dd>
            <span className="world-bar__chip" data-testid="world-bar-health" data-health={chip.kind}>
              {chip.text}
            </span>
          </dd>
        </div>
      </dl>

      <div className="world-bar__advance" data-testid="world-bar-advance">
        {advanceSlot ?? (
          <p className="world-bar__placeholder" data-testid="world-bar-advance-placeholder">
            推进动作未接入：本页只读，推进由世界级 command 负责，接入后挂在这个槽位。
          </p>
        )}
      </div>

      {note === null ? null : (
        <p className="world-bar__note" data-testid="world-bar-note">
          {note}
        </p>
      )}
    </section>
  );
}
