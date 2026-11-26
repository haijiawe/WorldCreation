/**
 * **导出命盘**：给一个 26 位 base32 的人物 id，写一份派生物。
 *
 * 命盘不是存档里的一段，而是从世界状态算出来的派生物（`derive_birth_input(&state, being_id)`）。
 * 这一点决定了它的两个性质，也是这一块的全部内容：它必须指明「哪一个人」，以及它能被重复
 * 导出成同样的字节。
 */
import { useState } from 'react';

import { recordAction } from '../diagnostics/ActionLog';
import { explainProjectionError } from '../projection/errors';

import type { FateChartExportReport, WorldTransferClient } from './transferCommands';
import { IDLE, emptyFailure } from './transferFailures';
import type { Outcome } from './transferFailures';

export interface FateChartExportProps {
  readonly client: WorldTransferClient;
  readonly worldId: string;
}

export function FateChartExport({ client, worldId }: FateChartExportProps) {
  const [beingId, setBeingId] = useState('');
  const [chart, setChart] = useState<Outcome<FateChartExportReport>>(IDLE);

  const doChart = async () => {
    if (chart.kind === 'busy') {
      return;
    }
    if (beingId.trim().length === 0) {
      setChart({
        kind: 'failed',
        failure: emptyFailure(
          'beingId is empty',
          '还没填人物 id',
          '命盘是按“这个世界里的某一个人”导出的，所以要一个 26 位 base32 的人物 id。',
          '从人物列表里取那个 id 填进来再试。',
        ),
      });
      return;
    }
    setChart({ kind: 'busy' });
    try {
      const report = await client.exportFateChart({ worldId, beingId: beingId.trim() });
      setChart({ kind: 'done', report });
      recordAction({ scope: 'transfer', title: '导出命盘', detail: report.directory });
    } catch (error) {
      setChart({ kind: 'failed', failure: explainProjectionError(error) });
    }
  };

  return (
    <>
      <div className="world-transfer__row">
        <label>
          人物 id（导出命盘）
          <input
            data-testid="fate-chart-being"
            value={beingId}
            onChange={(event) => setBeingId(event.target.value)}
            placeholder={'A'.repeat(26)}
          />
        </label>
        <button
          type="button"
          data-testid="fate-chart-submit"
          onClick={doChart}
          disabled={chart.kind === 'busy'}
        >
          {chart.kind === 'busy' ? '正在导出命盘…' : '导出命盘'}
        </button>
      </div>

      {chart.kind === 'failed' ? (
        <p className="panel__error" data-testid="fate-chart-error" role="alert">
          {chart.failure?.title}：{chart.failure?.explanation}
        </p>
      ) : null}

      {chart.kind === 'done' && chart.report ? (
        <dl className="world-transfer__report" data-testid="fate-chart-report">
          <dt>目录</dt>
          <dd data-testid="fate-chart-directory" title={chart.report.directory}>
            {chart.report.directory}
          </dd>
          <dt>chart.json</dt>
          <dd data-testid="fate-chart-hash" title={chart.report.chart_hash}>
            {chart.report.chart_hash}
          </dd>
          <dt>文件集合</dt>
          <dd data-testid="fate-chart-content" title={chart.report.content_hash}>
            {chart.report.content_hash}
          </dd>
          <dt>来源 tick / revision</dt>
          <dd className="world-transfer__num" data-testid="fate-chart-source">
            {chart.report.source_tick} / {chart.report.source_revision}
          </dd>
        </dl>
      ) : null}
    </>
  );
}
