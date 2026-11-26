/**
 * 中部：世界概览 + 关键指标卡网格。
 *
 * 数据源仍然只有一个 `world_overview` 查询（一层信息架构的第二层），
 * 但把它摊成可扫视的卡片网格：身份、时间、revision、生灵、地点各占一卡。
 * 五个状态照样交给共享的 `PanelStatus`，所以空态/错误码/退避文案与其它面板一致。
 *
 * 卡片下面挂两种「这不是加载中」的说明：
 * - tick 仍为 0：世界还没推进过（正常的新世界）；
 * - revision < tick：投影落后于世界（只读视图过期，世界本身没有丢 tick）。
 * 两者的 testid 与加载态不同，避免把状态塌成一句「加载中」。
 */
import type { ReactNode } from 'react';

import type { WorldOverviewRow } from '@worldcreation/contracts';

import { PanelStatus } from '../panelStates';
import type { PanelState } from '../useProjectionPanel';
import { formatCalendar } from './format';
import { projectionHealth, type ProjectionHealth } from './states';

export interface OverviewGridProps {
  readonly state: PanelState<WorldOverviewRow>;
  readonly onReload: () => void;
}

export function OverviewGrid({ state, onReload }: OverviewGridProps) {
  const ready = state.status === 'ready' ? state : null;
  const row = ready === null ? undefined : ready.rows[0];
  const pageRevision = ready === null ? '—' : ready.revision;
  const health = row === undefined ? null : projectionHealth(row);

  return (
    <section className="panel world-overview" data-testid="panel-world-overview">
      <h2>世界概览</h2>
      <p className="panel__note">
        view <code>world_overview</code> · 单个世界一行摘要，tick 与 revision 按 u64 十进制字符串原样显示。
      </p>

      <PanelStatus
        panel="world-overview"
        state={state}
        loadingText="正在加载世界概览…"
        emptyText="世界概览为空：app-api 还没有为该世界返回摘要行。"
        onReload={onReload}
      />

      {row === undefined ? null : (
        <>
          <ul className="world-metrics" data-testid="world-metrics">
            <MetricCard metric="identity" title="世界">
              <MetricFact label="名称" testId="world-overview-name" value={row.name} />
              <MetricFact label="世界 id" testId="world-overview-world-id" value={row.world_id} mono />
            </MetricCard>

            <MetricCard metric="time" title="时间">
              <MetricFact label="tick" testId="world-overview-tick" value={row.tick} u64 />
              <MetricFact
                label="世界日历"
                testId="world-overview-calendar"
                value={formatCalendar(row.calendar)}
              />
            </MetricCard>

            <MetricCard metric="revision" title="revision">
              <MetricFact label="世界 revision" testId="world-overview-revision" value={row.revision} u64 />
              <MetricFact
                label="投影 revision"
                testId="world-overview-page-revision"
                value={pageRevision}
              />
            </MetricCard>

            <MetricCard metric="beings" title="生灵">
              <MetricFact
                label="存活 / 总数"
                testId="world-overview-beings"
                value={`${row.alive_count} 存活 / 共 ${row.being_count}`}
              />
            </MetricCard>

            <MetricCard metric="locations" title="地点">
              <MetricFact label="地点数" testId="world-overview-locations" value={String(row.location_count)} />
            </MetricCard>
          </ul>

          <HealthNotes health={health} />

          <p className="panel__footer">
            <button type="button" className="button" data-testid="world-overview-reload" onClick={onReload}>
              刷新概览
            </button>
          </p>
        </>
      )}
    </section>
  );
}

function MetricCard({
  metric,
  title,
  children,
}: {
  readonly metric: string;
  readonly title: string;
  readonly children: ReactNode;
}) {
  return (
    <li className="world-metric" data-metric={metric}>
      <h3 className="world-metric__title">{title}</h3>
      <dl className="world-metric__facts">{children}</dl>
    </li>
  );
}

function MetricFact({
  label,
  testId,
  value,
  mono = false,
  u64 = false,
}: {
  readonly label: string;
  readonly testId: string;
  readonly value: string;
  readonly mono?: boolean;
  readonly u64?: boolean;
}) {
  const className = mono ? 'facts__path' : u64 ? 'facts__u64' : undefined;
  return (
    <div className="world-metric__row">
      <dt>{label}</dt>
      <dd className={className} data-testid={testId}>
        {value}
      </dd>
    </div>
  );
}

/** tick 为 0 / revision 落后 tick 的说明；正常时什么都不渲染。 */
function HealthNotes({ health }: { readonly health: ProjectionHealth | null }) {
  if (health === null || health.kind === 'fresh') {
    return null;
  }
  if (health.kind === 'tick-zero') {
    return (
      <p className="world-notice world-notice--info" data-testid="world-tick-zero-note" data-reason="tick-zero">
        世界还没有推进过：tick 仍为 0，模拟没有提交过任何一个 tick。事件流、叙事与成长记录除初始数据外
        都会是空的 —— 这不是加载中，也不是读取失败。
      </p>
    );
  }
  return (
    <p
      className="world-notice world-notice--warn"
      data-testid="world-stale-projection-note"
      data-reason="revision-behind"
    >
      投影落后于世界：概览 revision {health.revision} 小于 tick {health.tick}。revision 在每次成功提交
      tick 或外部 command 后至少加一，因此这份投影是较早的只读视图。点「刷新概览」重新读取即可；
      世界本身没有丢 tick，也不会被重置。
    </p>
  );
}
