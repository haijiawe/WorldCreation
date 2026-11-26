/**
 * Exploration layer: dungeons, routes, colonies, contacts, expeditions and
 * quests, plus the `*_full` flags (`ExplorationView` doc: "whether the … ceiling
 * is reached" — a property of the world, not of the read model: the simulation
 * stops adding that kind once `is_full()` holds).
 *
 * Presentational only; absent fields print 未测量 and ids stay compact.
 */
import type {
  ColonyRow,
  ContactRow,
  DungeonRow,
  ExpeditionRow,
  ExplorationView,
  QuestRow,
  RouteRow,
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

export interface ExplorationLayerProps {
  readonly view: ExplorationView;
  /**
   * 去诊断页。空层时面板只提供入口，具体路由由上层决定；缺省时不画按钮。
   */
  readonly onOpenDiagnostics?: () => void;
}

export function ExplorationLayer({ view, onOpenDiagnostics }: ExplorationLayerProps) {
  const empty = layerIsEmpty(view.coverage);
  const atCeiling =
    view.dungeons_full ||
    view.routes_full ||
    view.colonies_full ||
    view.contacts_full ||
    view.expeditions_full ||
    view.quests_full;
  const summary =
    `${view.dungeons.length} 座地下城、${view.routes.length} 条路线、` +
    `${view.colonies.length} 处殖民地、${view.contacts.length} 个接触种族、` +
    `${view.expeditions.length} 支远征、${view.quests.length} 份委托` +
    `（其中 ${formatValue(view.quests_open)} 份未结），共探索 ${formatValue(view.delve_count)} 次` +
    latestDayPhrase([
      ...view.dungeons,
      ...view.routes,
      ...view.colonies,
      ...view.contacts,
      ...view.expeditions,
      ...view.quests,
    ]);

  const header = <LayerSummary layer="exploration">{summary}</LayerSummary>;

  if (empty) {
    return (
      <div className="layer" data-testid="layer-exploration">
        {header}
        <LayerNoFacts layer="exploration" onOpenDiagnostics={onOpenDiagnostics} />
      </div>
    );
  }

  return (
    <div className="layer" data-testid="layer-exploration">
      {header}
      <Facts
        testId="layer-exploration-facts"
        rows={[
          ['探索次数', formatValue(view.delve_count)],
          ['未结委托', formatValue(view.quests_open)],
          ['殖民地人口', formatValue(view.colonial_population)],
          ['地下城已到上限', formatBool(view.dungeons_full)],
          ['路线已到上限', formatBool(view.routes_full)],
          ['殖民地已到上限', formatBool(view.colonies_full)],
          ['接触已到上限', formatBool(view.contacts_full)],
          ['远征已到上限', formatBool(view.expeditions_full)],
          ['委托已到上限', formatBool(view.quests_full)],
        ]}
      />
      {atCeiling ? (
        <p className="hint" data-testid="layer-exploration-ceiling">
          标了“已到上限”的那一类，是这个世界已经把该类的名额用满了（模拟不再新增），
          不是读模型截断了表格：表里画的就是日志里现有的全部。
        </p>
      ) : null}
      <LayerTables
        specs={[
          tableSpec<DungeonRow>({
            testId: 'layer-exploration-dungeons',
            caption: '地下城',
            rows: view.dungeons,
            columns: [
              { key: 'dungeon_id', label: '地下城', render: (row) => <IdChip value={row.dungeon_id} /> },
              { key: 'region', label: '区域', render: (row) => <EntityRef name={row.region_name} id={row.region} /> },
              { key: 'tier', label: '层级', render: (row) => formatValue(row.tier) },
              { key: 'tier_code', label: '层级编码', render: (row) => formatValue(row.tier_code) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
          tableSpec<RouteRow>({
            testId: 'layer-exploration-routes',
            caption: '路线',
            rows: view.routes,
            columns: [
              { key: 'route_id', label: '路线', render: (row) => <IdChip value={row.route_id} /> },
              { key: 'from', label: '从', render: (row) => <EntityRef name={row.from_name} id={row.from} /> },
              { key: 'to', label: '到', render: (row) => <EntityRef name={row.to_name} id={row.to} /> },
              { key: 'safety', label: '安全', render: (row) => formatValue(row.safety) },
              { key: 'kind', label: '类型', render: (row) => formatValue(row.kind) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
          tableSpec<ColonyRow>({
            testId: 'layer-exploration-colonies',
            caption: '殖民地',
            rows: view.colonies,
            columns: [
              { key: 'colony_id', label: '殖民地', render: (row) => <IdChip value={row.colony_id} /> },
              { key: 'mother', label: '母星', render: (row) => <EntityRef name={row.mother_name} id={row.mother} /> },
              { key: 'resource', label: '资源', render: (row) => formatValue(row.resource) },
              { key: 'population', label: '人口', render: (row) => formatValue(row.population) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
          tableSpec<ContactRow>({
            testId: 'layer-exploration-contacts',
            caption: '种族接触',
            rows: view.contacts,
            columns: [
              { key: 'race_id', label: '种族', render: (row) => <IdChip value={row.race_id} /> },
              { key: 'tech_level', label: '科技等级', render: (row) => formatValue(row.tech_level) },
              { key: 'stance', label: '立场', render: (row) => formatValue(row.stance) },
              { key: 'amicable', label: '友好', render: (row) => formatBool(row.amicable) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
          tableSpec<ExpeditionRow>({
            testId: 'layer-exploration-expeditions',
            caption: '远征',
            rows: view.expeditions,
            columns: [
              { key: 'expedition_id', label: '远征', render: (row) => <IdChip value={row.expedition_id} /> },
              { key: 'leader', label: '领队', render: (row) => <EntityRef name={row.leader_name} id={row.leader} /> },
              {
                key: 'destination',
                label: '目的地',
                render: (row) => <EntityRef name={row.destination_name} id={row.destination} />,
              },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
            ],
          }),
          tableSpec<QuestRow>({
            testId: 'layer-exploration-quests',
            caption: '委托',
            rows: view.quests,
            columns: [
              { key: 'quest_id', label: '委托', render: (row) => <IdChip value={row.quest_id} /> },
              { key: 'poster', label: '发布者', render: (row) => <EntityRef name={row.poster_name} id={row.poster} /> },
              { key: 'target', label: '目标', render: (row) => <IdChip value={row.target} /> },
              { key: 'reward', label: '报酬', render: (row) => formatValue(row.reward) },
              { key: 'kind', label: '类型', render: (row) => formatValue(row.kind) },
              { key: 'day', label: '第几天', render: (row) => formatValue(row.day) },
              {
                key: 'closed',
                label: '结案',
                render: (row) =>
                  row.closed == null
                    ? '未结'
                    : `${formatValue(row.closed.outcome)}（报酬 ${formatValue(row.closed.pays)}）`,
              },
            ],
          }),
        ]}
      />
    </div>
  );
}
