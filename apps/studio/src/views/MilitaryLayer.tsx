/**
 * Military layer: wars, battles, peaces, ranks, sieges and armies, plus the
 * aggregate numbers that are not a row vector (promotions, siege tallies,
 * equipment level).
 *
 * Presentational only. Absent fields print 未测量; ids are shown compactly and
 * never turned into names.
 */
import type {
  ArmyRow,
  BattleRow,
  MilitaryView,
  PeaceRow,
  RankRow,
  SiegeRow,
  WarRow,
} from '@worldcreation/contracts';

import {
  EntityRef,
  Facts,
  IdChip,
  LayerTables,
  formatBp,
  formatBool,
  formatValue,
  tableSpec,
} from './rows';
import { LayerNoFacts, layerIsEmpty } from './LayerEmpty';
import { LayerSummary, latestDayPhrase } from './LayerSummary';

export interface MilitaryLayerProps {
  readonly view: MilitaryView;
  /**
   * 去诊断页。空层时面板只提供入口，具体路由由上层决定；缺省时不画按钮。
   */
  readonly onOpenDiagnostics?: () => void;
}

export function MilitaryLayer({ view, onOpenDiagnostics }: MilitaryLayerProps) {
  const empty = layerIsEmpty(view.coverage);
  const summary =
    `${view.wars.length} 场战争、${view.battles.length} 场战役、` +
    `${view.sieges.length} 次围城、${view.peaces.length} 份媾和；` +
    `累计晋升 ${formatValue(view.promotions)} 次，${formatValue(view.ranked_beings)} 人保有军衔，` +
    `攻城 ${formatValue(view.siege_count)} 次（攻下 ${formatValue(view.sieges_taken)}、守住 ${formatValue(view.sieges_held)}）` +
    latestDayPhrase([
      ...view.wars,
      ...view.battles,
      ...view.peaces,
      ...view.ranks,
      ...view.sieges,
    ]);

  const header = <LayerSummary layer="military">{summary}</LayerSummary>;

  if (empty) {
    return (
      <div className="layer" data-testid="layer-military">
        {header}
        <LayerNoFacts layer="military" onOpenDiagnostics={onOpenDiagnostics} />
      </div>
    );
  }

  return (
    <div className="layer" data-testid="layer-military">
      {header}
      <Facts
        testId="layer-military-facts"
        rows={[
          ['晋升次数', formatValue(view.promotions)],
          ['有军衔者', formatValue(view.ranked_beings)],
          ['攻城次数', formatValue(view.siege_count)],
          ['攻下城池', formatValue(view.sieges_taken)],
          ['守住城池', formatValue(view.sieges_held)],
          ['装备等级', formatValue(view.equipment_level)],
          ['装备加成', formatBp(view.equipment_bonus_bp)],
        ]}
      />
      <LayerTables
        specs={[
          tableSpec<WarRow>({
            testId: 'layer-military-wars',
            caption: '战争',
            rows: view.wars,
            columns: [
              {
                key: 'first',
                label: '一方',
                render: (row) => <EntityRef name={row.first_name} id={row.first} />,
              },
              {
                key: 'second',
                label: '另一方',
                render: (row) => <EntityRef name={row.second_name} id={row.second} />,
              },
              { key: 'cause', label: '缘由', render: (row) => formatValue(row.cause) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
          tableSpec<BattleRow>({
            testId: 'layer-military-battles',
            caption: '战役',
            rows: view.battles,
            columns: [
              { key: 'first', label: '一方', render: (row) => <IdChip value={row.first} /> },
              { key: 'second', label: '另一方', render: (row) => <IdChip value={row.second} /> },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
              { key: 'intensity', label: '强度', render: (row) => formatValue(row.intensity) },
              { key: 'siege', label: '攻城', render: (row) => formatBool(row.siege) },
              { key: 'casualties', label: '伤亡', render: (row) => formatValue(row.casualties) },
              {
                key: 'sides',
                label: '攻 / 守',
                render: (row) => (
                  <span>
                    攻 <IdChip value={row.attacker} /> · 守 <IdChip value={row.defender} />
                  </span>
                ),
              },
              { key: 'low_won', label: '弱方胜', render: (row) => formatBool(row.low_won) },
              { key: 'winner', label: '胜者', render: (row) => <IdChip value={row.winner} /> },
              { key: 'loser', label: '败者', render: (row) => <IdChip value={row.loser} /> },
            ],
          }),
          tableSpec<PeaceRow>({
            testId: 'layer-military-peaces',
            caption: '媾和',
            rows: view.peaces,
            columns: [
              { key: 'first', label: '一方', render: (row) => <IdChip value={row.first} /> },
              { key: 'second', label: '另一方', render: (row) => <IdChip value={row.second} /> },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
              { key: 'days', label: '持续天数', render: (row) => formatValue(row.days) },
            ],
          }),
          tableSpec<RankRow>({
            testId: 'layer-military-ranks',
            caption: '军衔',
            rows: view.ranks,
            columns: [
              {
                key: 'being',
                label: '人物',
                render: (row) => <EntityRef name={row.being_name} id={row.being} />,
              },
              { key: 'rung', label: '阶', render: (row) => formatValue(row.rung) },
              { key: 'rung_name', label: '军衔名', render: (row) => formatValue(row.rung_name) },
              { key: 'cause', label: '原因', render: (row) => formatValue(row.cause) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
          tableSpec<SiegeRow>({
            testId: 'layer-military-sieges',
            caption: '围城',
            rows: view.sieges,
            columns: [
              { key: 'first', label: '一方', render: (row) => <IdChip value={row.first} /> },
              { key: 'second', label: '另一方', render: (row) => <IdChip value={row.second} /> },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
              { key: 'outcome', label: '结果', render: (row) => formatValue(row.outcome) },
              { key: 'casualties', label: '伤亡', render: (row) => formatValue(row.casualties) },
              {
                key: 'sides',
                label: '攻 / 守',
                render: (row) => (
                  <span>
                    攻 <IdChip value={row.attacker} /> · 守 <IdChip value={row.defender} />
                  </span>
                ),
              },
            ],
          }),
          tableSpec<ArmyRow>({
            testId: 'layer-military-armies',
            caption: '军队',
            rows: view.armies,
            columns: [
              {
                key: 'faction',
                label: '派系',
                render: (row) => <EntityRef name={row.faction_name} id={row.faction} />,
              },
              { key: 'strength', label: '兵力', render: (row) => formatValue(row.strength) },
            ],
          }),
        ]}
      />
    </div>
  );
}
