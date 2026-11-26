/**
 * Politics layer: offices, exams, reviews, corruption, factions, envoys,
 * marriages, treaties, dynasties and successions — eighteen row vectors plus the
 * window they were cut from.
 *
 * Presentational only: the container fetches, this renders. Every scalar goes
 * through `formatValue`, so a field the wire did not carry prints 未测量 rather
 * than a fabricated 0, and every id goes through `IdChip`/`EntityRef`, so an
 * unnamed being shows a compact id instead of an invented name.
 */
import type {
  AscensionRow,
  CivilWarRow,
  CorruptionRow,
  EnvoyOutcomeRow,
  EnvoyRow,
  ExamRow,
  FactionalismRow,
  FallRow,
  MandateRow,
  MarriageRow,
  OfficeRow,
  PoliticsView,
  RelationRow,
  RemovalRow,
  ReviewRow,
  StandingRow,
  SuccessionRow,
  TreatyRow,
  TurnRow,
} from '@worldcreation/contracts';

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

export interface PoliticsLayerProps {
  readonly view: PoliticsView;
  /**
   * 去诊断页。空层时面板只提供入口，具体路由由上层决定；缺省时不画按钮。
   */
  readonly onOpenDiagnostics?: () => void;
}

export function PoliticsLayer({ view, onOpenDiagnostics }: PoliticsLayerProps) {
  const empty = layerIsEmpty(view.coverage);
  // 摘要只数这一层真实有的记录与窗口，不写“若干”：没有的事就不提。
  const summary =
    `朝中 ${view.offices.length} 位在任职官、${view.exams.length} 场科举、` +
    `${view.reviews.length} 次考绩、${view.corruption.length} 桩贪腐、` +
    `${view.removals.length} 次罢免、${view.factionalism.length} 起党争、` +
    `${view.treaties.length} 份条约、${view.civil_wars.length} 场内战` +
    `；统计窗口从第 ${formatValue(view.window_start_day)} 天起，共 ${formatValue(view.window_days)} 天` +
    latestDayPhrase([
      ...view.offices,
      ...view.exams,
      ...view.reviews,
      ...view.corruption,
      ...view.removals,
      ...view.factionalism,
      ...view.treaties,
      ...view.civil_wars,
    ]);

  const header = <LayerSummary layer="politics">{summary}</LayerSummary>;

  // 空层只留摘要与说明：表格一张都不画，避免“0 行”被读成“世界什么都没有”。
  if (empty) {
    return (
      <div className="layer" data-testid="layer-politics">
        {header}
        <LayerNoFacts layer="politics" onOpenDiagnostics={onOpenDiagnostics} />
      </div>
    );
  }

  return (
    <div className="layer" data-testid="layer-politics">
      {header}
      <Facts
        testId="layer-politics-facts"
        rows={[
          [
            '统计窗口',
            `第 ${formatValue(view.window_start_day)} 天起，共 ${formatValue(view.window_days)} 天`,
          ],
          [
            '当前王朝',
            <EntityRef name={view.current_dynasty_name} id={view.current_dynasty} />,
          ],
        ]}
      />
      <LayerTables
        specs={[
          tableSpec<OfficeRow>({
            testId: 'layer-politics-offices',
            caption: '在任职官',
            rows: view.offices,
            columns: [
              { key: 'being', label: '人物', render: (row) => <EntityRef name={row.being_name} id={row.being} /> },
              { key: 'grade', label: '品级', render: (row) => formatValue(row.grade) },
              { key: 'path', label: '入仕路径', render: (row) => formatValue(row.path) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
          tableSpec<ExamRow>({
            testId: 'layer-politics-exams',
            caption: '科举',
            rows: view.exams,
            columns: [
              { key: 'being', label: '人物', render: (row) => <EntityRef name={row.being_name} id={row.being} /> },
              { key: 'grade', label: '品级', render: (row) => formatValue(row.grade) },
              { key: 'score', label: '分数', render: (row) => formatValue(row.score) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
          tableSpec<ReviewRow>({
            testId: 'layer-politics-reviews',
            caption: '考绩',
            rows: view.reviews,
            columns: [
              { key: 'being', label: '人物', render: (row) => <EntityRef name={row.being_name} id={row.being} /> },
              { key: 'before', label: '之前', render: (row) => formatValue(row.before) },
              { key: 'after', label: '之后', render: (row) => formatValue(row.after) },
              { key: 'unchanged', label: '未变', render: (row) => formatBool(row.unchanged) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
          tableSpec<CorruptionRow>({
            testId: 'layer-politics-corruption',
            caption: '贪腐',
            rows: view.corruption,
            columns: [
              { key: 'being', label: '人物', render: (row) => <EntityRef name={row.being_name} id={row.being} /> },
              { key: 'amount', label: '金额', render: (row) => formatValue(row.amount) },
              { key: 'caught', label: '被查', render: (row) => formatBool(row.caught) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
          tableSpec<RemovalRow>({
            testId: 'layer-politics-removals',
            caption: '罢免',
            rows: view.removals,
            columns: [
              { key: 'being', label: '人物', render: (row) => <EntityRef name={row.being_name} id={row.being} /> },
              { key: 'cause', label: '原因', render: (row) => formatValue(row.cause) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
          tableSpec<FactionalismRow>({
            testId: 'layer-politics-factionalism',
            caption: '党争',
            rows: view.factionalism,
            columns: [
              { key: 'faction', label: '派系', render: (row) => <EntityRef name={row.faction_name} id={row.faction} /> },
              { key: 'casualties', label: '伤亡', render: (row) => formatValue(row.casualties) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
          tableSpec<StandingRow>({
            testId: 'layer-politics-standings',
            caption: '势力',
            rows: view.standings,
            columns: [
              { key: 'faction', label: '派系', render: (row) => <EntityRef name={row.faction_name} id={row.faction} /> },
              { key: 'power', label: '实力分', render: (row) => formatValue(row.power_score) },
            ],
          }),
          tableSpec<RelationRow>({
            testId: 'layer-politics-relations',
            caption: '关系',
            rows: view.relations,
            columns: [
              { key: 'first', label: '一方', render: (row) => <IdChip value={row.first} /> },
              { key: 'second', label: '另一方', render: (row) => <IdChip value={row.second} /> },
              { key: 'points', label: '点数', render: (row) => formatValue(row.points) },
              { key: 'standing', label: '立场', render: (row) => formatValue(row.standing) },
            ],
          }),
          tableSpec<EnvoyRow>({
            testId: 'layer-politics-envoys',
            caption: '使节',
            rows: view.envoys,
            columns: [
              { key: 'from', label: '来自', render: (row) => <IdChip value={row.from} /> },
              { key: 'to', label: '前往', render: (row) => <IdChip value={row.to} /> },
              { key: 'action', label: '行动', render: (row) => formatValue(row.action) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
          tableSpec<EnvoyOutcomeRow>({
            testId: 'layer-politics-envoy-outcomes',
            caption: '使节结果',
            rows: view.envoy_outcomes,
            columns: [
              { key: 'first', label: '一方', render: (row) => <IdChip value={row.first} /> },
              { key: 'second', label: '另一方', render: (row) => <IdChip value={row.second} /> },
              { key: 'result', label: '结果', render: (row) => formatValue(row.result) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
          tableSpec<MarriageRow>({
            testId: 'layer-politics-marriages',
            caption: '联姻',
            rows: view.marriages,
            columns: [
              { key: 'first', label: '一方', render: (row) => <IdChip value={row.first} /> },
              { key: 'second', label: '另一方', render: (row) => <IdChip value={row.second} /> },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
          tableSpec<TreatyRow>({
            testId: 'layer-politics-treaties',
            caption: '条约',
            rows: view.treaties,
            columns: [
              { key: 'first', label: '一方', render: (row) => <IdChip value={row.first} /> },
              { key: 'second', label: '另一方', render: (row) => <IdChip value={row.second} /> },
              { key: 'action', label: '行动', render: (row) => formatValue(row.action) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
          tableSpec<AscensionRow>({
            testId: 'layer-politics-ascensions',
            caption: '登基',
            rows: view.ascensions,
            columns: [
              { key: 'faction', label: '派系', render: (row) => <EntityRef name={row.faction_name} id={row.faction} /> },
              { key: 'era', label: '年号', render: (row) => formatValue(row.era) },
              { key: 'era_name', label: '年号名', render: (row) => formatValue(row.era_name) },
              { key: 'power', label: '实力', render: (row) => formatValue(row.power) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
          tableSpec<TurnRow>({
            testId: 'layer-politics-turns',
            caption: '更替',
            rows: view.turns,
            columns: [
              { key: 'faction', label: '派系', render: (row) => <EntityRef name={row.faction_name} id={row.faction} /> },
              { key: 'from', label: '自', render: (row) => formatValue(row.from) },
              { key: 'to', label: '至', render: (row) => formatValue(row.to) },
              { key: 'power', label: '实力', render: (row) => formatValue(row.power) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
          tableSpec<MandateRow>({
            testId: 'layer-politics-mandates',
            caption: '天命',
            rows: view.mandates,
            columns: [
              { key: 'faction', label: '派系', render: (row) => <IdChip value={row.faction} /> },
              { key: 'points', label: '点数', render: (row) => formatValue(row.points) },
              { key: 'cause', label: '原因', render: (row) => formatValue(row.cause) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
          tableSpec<FallRow>({
            testId: 'layer-politics-falls',
            caption: '失势',
            rows: view.falls,
            columns: [
              { key: 'faction', label: '派系', render: (row) => <IdChip value={row.faction} /> },
              { key: 'cause', label: '原因', render: (row) => formatValue(row.cause) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
          tableSpec<SuccessionRow>({
            testId: 'layer-politics-successions',
            caption: '继承',
            rows: view.successions,
            columns: [
              { key: 'from', label: '自', render: (row) => <IdChip value={row.from} /> },
              { key: 'to', label: '至', render: (row) => <IdChip value={row.to} /> },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
          tableSpec<CivilWarRow>({
            testId: 'layer-politics-civil-wars',
            caption: '内战',
            rows: view.civil_wars,
            columns: [
              { key: 'winner', label: '胜者', render: (row) => <IdChip value={row.winner} /> },
              { key: 'loser', label: '败者', render: (row) => <IdChip value={row.loser} /> },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
        ]}
      />
    </div>
  );
}
