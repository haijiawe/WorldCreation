/**
 * Culture layer: buildings, works and festivals folded out of the fact log.
 *
 * ## 这一层能说什么、不能说什么
 *
 * 建筑只有四个字段（`building_id` / `location` / `level` / `day` 加上折出来的
 * `phase`）：**没有种类、没有名称、没有住户**。所以界面只写「某地有一栋 N 级
 * 建筑，处于哪一相」，绝不自造「民居 / 工坊 / 神殿」这类种类词——那不在模型里。
 *
 * 作品同理：真实字段是 `domain`（poetry/painting/music/martial/craft）与
 * `spread`，没有媒介、没有标题。`live` 为假表示已经退休：它曾经存在过，但不再
 * 可被引用，界面上要能看出这一区别，而不是把它当成「没有这件作品」。
 *
 * 节日只有到场人数，没有地点、没有主角。所以这里也不画「在哪里办的」。
 *
 * ## 与 coverage 的关系
 *
 * 账本只折 `LEDGER_WINDOW_YEARS = 12` 年内的日志，而 coverage 数的是整条日志。
 * 于是 `facts_matched` 可以大于三张表加起来的行数——这不是 bug，是「有事实、
 * 但在窗口外、没折进来」。这份差额交给覆盖说明（`CoverageLine`）去讲，本组件
 * 不重复解释，也不假装表格是全部。
 *
 * 纯展示件：缺席字段一律印 未测量，不猜 0。
 */
import type { BuildingRow, CultureView, FestivalRow, WorkRow } from '@worldcreation/contracts';

import {
  EntityRef,
  Facts,
  IdChip,
  LayerTables,
  formatBool,
  formatValue,
  tableSpec,
} from './rows';
import { LayerNoFacts, layerIsEmpty } from './LayerEmpty';
import { LayerSummary, latestDayPhrase } from './LayerSummary';

export interface CultureLayerProps {
  readonly view: CultureView;
  /**
   * 去诊断页。空层时面板只提供入口，具体路由由上层决定；缺省时不画按钮。
   */
  readonly onOpenDiagnostics?: () => void;
}

export function CultureLayer({ view, onOpenDiagnostics }: CultureLayerProps) {
  const empty = layerIsEmpty(view.coverage);
  const liveWorks = view.works.filter((work) => work.live).length;
  const standing = view.buildings.filter((building) => building.phase === 'done').length;
  const summary =
    `${view.buildings.length} 栋建筑（${standing} 栋已建成）、` +
    `${view.works.length} 件作品（${liveWorks} 件仍在流传）、` +
    `${view.festivals.length} 场节日` +
    latestDayPhrase([...view.buildings, ...view.works, ...view.festivals]);

  const header = <LayerSummary layer="culture">{summary}</LayerSummary>;

  if (empty) {
    return (
      <div className="layer" data-testid="layer-culture">
        {header}
        <LayerNoFacts layer="culture" onOpenDiagnostics={onOpenDiagnostics} />
      </div>
    );
  }

  return (
    <div className="layer" data-testid="layer-culture">
      {header}
      <Facts
        testId="layer-culture-facts"
        rows={[
          ['建筑', formatValue(view.buildings.length)],
          ['已建成', formatValue(standing)],
          ['作品', formatValue(view.works.length)],
          ['仍在流传', formatValue(liveWorks)],
          ['节日', formatValue(view.festivals.length)],
        ]}
      />
      <p className="hint" data-testid="layer-culture-caveat">
        建筑只记到「哪个地点、几级、处在规划/在建/建成/废弃哪一相」——模型里没有
        种类、没有名字、也没有住户；作品记门类与传播度，不记标题；节日只记年份、
        年内序号（从 0 起）与到场人数，不记地点与主角。这些字段不存在的地方，这里
        就不写。
      </p>
      <LayerTables
        specs={[
          tableSpec<BuildingRow>({
            testId: 'layer-culture-buildings',
            caption: '建筑',
            rows: view.buildings,
            columns: [
              { key: 'building_id', label: '建筑', render: (row) => <IdChip value={row.building_id} /> },
              {
                key: 'location',
                label: '地点',
                render: (row) => <EntityRef name={row.location_name} id={row.location} />,
              },
              { key: 'phase', label: '阶段', render: (row) => formatValue(row.phase) },
              { key: 'phase_code', label: '阶段编码', render: (row) => formatValue(row.phase_code) },
              { key: 'level', label: '等级', render: (row) => formatValue(row.level) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
          tableSpec<WorkRow>({
            testId: 'layer-culture-works',
            caption: '作品',
            rows: view.works,
            columns: [
              { key: 'work_id', label: '作品', render: (row) => <IdChip value={row.work_id} /> },
              {
                key: 'author',
                label: '作者',
                render: (row) => <EntityRef name={row.author_name} id={row.author} />,
              },
              { key: 'domain', label: '门类', render: (row) => formatValue(row.domain) },
              { key: 'domain_code', label: '门类编码', render: (row) => formatValue(row.domain_code) },
              { key: 'quality', label: '品第', render: (row) => formatValue(row.quality) },
              { key: 'spread', label: '传播', render: (row) => formatValue(row.spread) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
              { key: 'live', label: '仍在流传', render: (row) => formatBool(row.live) },
            ],
          }),
          tableSpec<FestivalRow>({
            testId: 'layer-culture-festivals',
            caption: '节日',
            // 序号从 0 起（`0..=3`）。写成「第 1 场」会与 wire 值差一，所以照实
            // 印原值，并在上面的说明段里点明「从 0 起」。
            rows: view.festivals,
            columns: [
              {
                key: 'festival_id',
                label: '节日',
                render: (row) => <IdChip value={row.festival_id} />,
              },
              { key: 'year', label: '年', render: (row) => formatValue(row.year) },
              { key: 'index', label: '年内序号', render: (row) => formatValue(row.index) },
              { key: 'attendance', label: '到场', render: (row) => formatValue(row.attendance) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
        ]}
      />
    </div>
  );
}
