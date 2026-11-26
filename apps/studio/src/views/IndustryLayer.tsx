/**
 * Industry layer: workshops, inventions and the power ladder. `mean_efficiency_bp`
 * is nullable on the wire (no finished invention yet = no mean), which must read
 * as 未测量, not as 0% efficiency.
 *
 * Presentational only; absent fields print 未测量 and ids stay compact.
 */
import type { IndustryView, InventionRow, PowerRungRow, WorkshopRow } from '@worldcreation/contracts';

import {
  EntityRef,
  Facts,
  IdChip,
  LayerTables,
  NOT_MEASURED,
  formatBp,
  formatBool,
  formatValue,
  tableSpec,
} from './rows';
import { LayerNoFacts, layerIsEmpty } from './LayerEmpty';
import { LayerSummary, latestDayPhrase } from './LayerSummary';

export interface IndustryLayerProps {
  readonly view: IndustryView;
  /**
   * 去诊断页。空层时面板只提供入口，具体路由由上层决定；缺省时不画按钮。
   */
  readonly onOpenDiagnostics?: () => void;
}

export function IndustryLayer({ view, onOpenDiagnostics }: IndustryLayerProps) {
  const empty = layerIsEmpty(view.coverage);
  // A null `power_next` means one of two different things, and only
  // `power_complete` tells them apart: the ladder is finished, or the host did
  // not fill the field at all. Never collapse the second case into "finished".
  const nextPower =
    view.power_next == null
      ? view.power_complete === true
        ? '没有下一级（已到顶层）'
        : NOT_MEASURED
      : formatValue(view.power_next);
  // 摘要里的效率同样走 formatBp：null 印 未测量，绝不冒充 0.0%。
  const summary =
    `${view.workshops.length} 座工坊、${view.inventions.length} 项发明、` +
    `${view.power_rungs.length} 级动力已走过；动力停在「${formatValue(view.power_level)}」，` +
    `下一级 ${nextPower}，平均效率 ${formatBp(view.mean_efficiency_bp)}` +
    latestDayPhrase([...view.workshops, ...view.inventions, ...view.power_rungs]);

  const header = <LayerSummary layer="industry">{summary}</LayerSummary>;

  if (empty) {
    return (
      <div className="layer" data-testid="layer-industry">
        {header}
        <LayerNoFacts layer="industry" onOpenDiagnostics={onOpenDiagnostics} />
      </div>
    );
  }

  return (
    <div className="layer" data-testid="layer-industry">
      {header}
      <Facts
        testId="layer-industry-facts"
        rows={[
          ['平均效率', formatBp(view.mean_efficiency_bp)],
          ['动力等级', formatValue(view.power_level)],
          ['动力编码', formatValue(view.power_level_code)],
          ['动力已到顶层', formatBool(view.power_complete)],
          ['下一级', nextPower],
          ['工坊已到上限', formatBool(view.workshops_full)],
          ['发明已到上限', formatBool(view.inventions_full)],
        ]}
      />
      <LayerTables
        specs={[
          tableSpec<WorkshopRow>({
            testId: 'layer-industry-workshops',
            caption: '工坊',
            rows: view.workshops,
            columns: [
              { key: 'workshop_id', label: '工坊', render: (row) => <IdChip value={row.workshop_id} /> },
              {
                key: 'location',
                label: '地点',
                render: (row) => <EntityRef name={row.location_name} id={row.location} />,
              },
              {
                key: 'founder',
                label: '创建者',
                render: (row) => <EntityRef name={row.founder_name} id={row.founder} />,
              },
              { key: 'scale', label: '规模', render: (row) => formatValue(row.scale) },
              { key: 'scale_code', label: '规模编码', render: (row) => formatValue(row.scale_code) },
              { key: 'workforce', label: '人力', render: (row) => formatValue(row.workforce) },
              { key: 'specialty', label: '专长', render: (row) => formatValue(row.specialty) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
          tableSpec<InventionRow>({
            testId: 'layer-industry-inventions',
            caption: '发明',
            rows: view.inventions,
            columns: [
              { key: 'invention_id', label: '发明', render: (row) => <IdChip value={row.invention_id} /> },
              {
                key: 'inventor',
                label: '发明者',
                render: (row) => <EntityRef name={row.inventor_name} id={row.inventor} />,
              },
              { key: 'kind', label: '类型', render: (row) => formatValue(row.kind) },
              { key: 'level', label: '等级', render: (row) => formatValue(row.level) },
              { key: 'efficiency_bp', label: '效率', render: (row) => formatBp(row.efficiency_bp) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
          tableSpec<PowerRungRow>({
            testId: 'layer-industry-power-rungs',
            caption: '动力阶梯',
            rows: view.power_rungs,
            columns: [
              { key: 'level', label: '等级', render: (row) => formatValue(row.level) },
              { key: 'level_code', label: '编码', render: (row) => formatValue(row.level_code) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
        ]}
      />
    </div>
  );
}
