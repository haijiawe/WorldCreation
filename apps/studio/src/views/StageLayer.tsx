/**
 * Stage layer: the ambience currently in force and the anchors that fire — the
 * "what is the world doing today" view. All numbers are windowed: a fact can be
 * older than the window and still counted in coverage, so a shorter table here
 * is not evidence of a shorter history.
 *
 * Presentational only; absent fields print 未测量 and ids stay compact.
 */
import type { AmbianceRow, AnchorRow, StageView } from '@worldcreation/contracts';

import {
  EntityRef,
  Facts,
  LayerTables,
  formatBp,
  formatBool,
  formatValue,
  tableSpec,
} from './rows';
import { LayerNoFacts, layerIsEmpty } from './LayerEmpty';
import { LayerSummary, latestDayPhrase } from './LayerSummary';

export interface StageLayerProps {
  readonly view: StageView;
  /**
   * 去诊断页。空层时面板只提供入口，具体路由由上层决定；缺省时不画按钮。
   */
  readonly onOpenDiagnostics?: () => void;
}

export function StageLayer({ view, onOpenDiagnostics }: StageLayerProps) {
  const empty = layerIsEmpty(view.coverage);
  const summary =
    `折叠日第 ${formatValue(view.day)} 天：${formatValue(view.ambiance_active)} 个氛围仍覆盖今天` +
    `（窗口 ${formatValue(view.ambiance_window_days)} 天，表里 ${view.ambiance.length} 条），` +
    `${formatValue(view.anchors_fireable)} 个锚点可触发、${formatValue(view.anchors_lapsed)} 个已失效` +
    `（窗口 ${formatValue(view.anchor_window_days)} 天，表里 ${view.anchors.length} 条）` +
    latestDayPhrase([...view.ambiance, ...view.anchors]);

  const header = <LayerSummary layer="stage">{summary}</LayerSummary>;

  if (empty) {
    return (
      <div className="layer" data-testid="layer-stage">
        {header}
        <LayerNoFacts layer="stage" onOpenDiagnostics={onOpenDiagnostics} />
      </div>
    );
  }

  return (
    <div className="layer" data-testid="layer-stage">
      {header}
      <Facts
        testId="layer-stage-facts"
        rows={[
          ['当前天', formatValue(view.day)],
          ['仍生效的氛围', formatValue(view.ambiance_active)],
          ['氛围窗口', `${formatValue(view.ambiance_window_days)} 天`],
          ['可触发锚点', formatValue(view.anchors_fireable)],
          ['已失效锚点', formatValue(view.anchors_lapsed)],
          ['锚点窗口', `${formatValue(view.anchor_window_days)} 天`],
        ]}
      />
      <LayerTables
        specs={[
          tableSpec<AmbianceRow>({
            testId: 'layer-stage-ambiance',
            caption: '氛围',
            rows: view.ambiance,
            columns: [
              { key: 'kind', label: '种类', render: (row) => formatValue(row.kind) },
              { key: 'kind_code', label: '编码', render: (row) => formatValue(row.kind_code) },
              { key: 'lighting', label: '光照', render: (row) => formatValue(row.lighting) },
              { key: 'weight_bp', label: '权重', render: (row) => formatBp(row.weight_bp) },
              { key: 'intensity_bp', label: '强度', render: (row) => formatBp(row.intensity_bp) },
              { key: 'reason', label: '原因', render: (row) => formatValue(row.reason) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
              { key: 'expire_day', label: '截止天', render: (row) => formatValue(row.expire_day) },
              { key: 'covers_today', label: '覆盖今天', render: (row) => formatBool(row.covers_today) },
            ],
          }),
          tableSpec<AnchorRow>({
            testId: 'layer-stage-anchors',
            caption: '锚点',
            rows: view.anchors,
            columns: [
              {
                key: 'subject',
                label: '主体',
                render: (row) => <EntityRef name={row.subject_name} id={row.subject} />,
              },
              { key: 'kind_code', label: '类型编码', render: (row) => formatValue(row.kind_code) },
              { key: 'cause', label: '起因', render: (row) => formatValue(row.cause) },
              { key: 'cause_label', label: '起因标签', render: (row) => formatValue(row.cause_label) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
              { key: 'due_day', label: '到期天', render: (row) => formatValue(row.due_day) },
              { key: 'grace_day', label: '宽限天', render: (row) => formatValue(row.grace_day) },
              { key: 'resolved', label: '已处理', render: (row) => formatBool(row.resolved) },
              { key: 'missed', label: '已错过', render: (row) => formatBool(row.missed) },
              { key: 'years_left', label: '剩余年', render: (row) => formatValue(row.years_left) },
            ],
          }),
        ]}
      />
    </div>
  );
}
