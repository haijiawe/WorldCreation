/**
 * 地点内部：从一个区域下钻到某个地点之后，这里就是「这一处」的全部已知面。
 *
 * ## 每一块都写清它的来源与缺口
 *
 * 这一层的读数是拼接出来的：地点本身来自地理层，市场来自经济层，作坊来自工业层，
 * 建筑来自文化层，路线来自探索层，居民来自 `being_list`，事件来自 `event_feed`，
 * 地块/田块/畜群/矿脉/载具来自物质层。哪一层没读到就只让那一块说「读不出来」，
 * 其余块照常显示——不因为一块坏了整页变错误态。
 *
 * ## 建筑的种类只到地点为止
 *
 * 文化层（`world_layer_view(culture)`）的 `BuildingRow` 只有
 * `building_id` / `location` / `location_name` / `phase` / `phase_code` / `level` / `day`，
 * **没有种类、没有名字、也没有住户**：`Being` 只挂在 location 上，不挂建筑。
 * 物质层（`world_state_view(material)`）的地点行自带
 * `structure_groups` / `field_groups` / `herd_groups`，只统计本地点，所以
 * 「这一地点有几栋、分别是哪几种」都能在这里说清。全世界口径留在物质页的总览里，
 * 这一页不借它冒充本地清单。
 *
 * 房子里面的住户仍然读不到：那是模型里不存在的东西，界面不编。
 */
import { useState, type ReactNode } from 'react';

import type {
  BeingRow,
  BuildingRow,
  EventRow,
  FieldCropRow,
  HerdBreedRow,
  LocationMaterialRow,
  LocationRow,
  MarketRow,
  MaterialView,
  RegionRow,
  StructureWorkRow,
  WorkshopRow,
} from '@worldcreation/contracts';

import type { EntityHistoryClient } from '../state/history/client';
import { EntityHistoryPanel } from './EntityHistoryPanel';
import { asLiteral, displayName, formatBp, type DrawableRoute } from './mapDrill';
import { GroupEntities, entitiesOfGroup } from '../views/groupEntities';
import type { GroupEntity } from '../views/groupEntities';
import './map.css';

/** 某一层的读取状态：读不出来与「真的没有」必须分开显示。 */
export type LayerReadState = 'loading' | 'ready' | 'error';

export interface LocationInteriorProps {
  readonly location: LocationRow;
  readonly region: RegionRow | null;
  /** 此刻在這一地点的活人；`null` 表示 `being_list` 没读到。 */
  readonly beings: readonly BeingRow[] | null;
  readonly economy: LayerReadState;
  /** 这一地点的市场；`null` 表示没有市场记录。 */
  readonly market: MarketRow | null;
  readonly industry: LayerReadState;
  /** 这一地点的作坊；`null` 表示工业层没读到。 */
  readonly workshops: readonly WorkshopRow[] | null;
  readonly culture: LayerReadState;
  /** 立在这一点上的建筑；`null` 表示文化层没读到。 */
  readonly buildings: readonly BuildingRow[] | null;
  /** 物质层的读取状态。 */
  readonly material: LayerReadState;
  /** 物质层视图；`null` 表示还没读到。 */
  readonly materialView: MaterialView | null;
  /**
   * 这一地点在物质层里的汇总行。
   *
   * `null` 有两种可能：整层没读到，或者这一地点上一个物质实体都没有（后端只
   * 给有实体的地点出行）。两种都在界面里分开说。
   */
  readonly materialRow: LocationMaterialRow | null;
  /** 至少一端在这一地点的路线。 */
  readonly routes: readonly DrawableRoute[];
  readonly regionNames: ReadonlyMap<string, string>;
  readonly locationNames: ReadonlyMap<string, string>;
  /** 归属到这一地点的事件；`null` 表示事件读不出来。 */
  readonly events: readonly EventRow[] | null;
  readonly onOpenEvents: () => void;
  /**
   * 所在地世界，查实体履历要用。
   *
   * 可选：没有它就点不出履历面板（面板按钮本身也不出现），这一块其余内容照常显示。
   */
  readonly worldId?: string | null;
  /**
   * 实体履历的读口（JOB-0109）。
   *
   * 可选——不给就退化成「只能看现在，不能看经历过什么」：居民行上不会有履历按钮。
   * 这样这一块仍能单独用在别的容器与测试里，不必造一个读口。
   */
  readonly historyClient?: EntityHistoryClient;
}

/** 一块：静音小标题 + 一句来源说明 + 内容。 */
function Section({
  title,
  note,
  testId,
  children,
}: {
  readonly title: string;
  readonly note?: ReactNode;
  readonly testId: string;
  readonly children: ReactNode;
}) {
  return (
    <section className="loc-block" data-testid={testId}>
      <h3 className="loc-block__title">{title}</h3>
      {note === undefined ? null : <p className="loc-block__note">{note}</p>}
      {children}
    </section>
  );
}

export function LocationInterior({
  location,
  region,
  beings,
  economy,
  market,
  industry,
  workshops,
  culture,
  buildings,
  material,
  // materialView 仍由父组件传入（全世界的总量在物质页读），这一页只用地点行。
  materialRow,
  routes,
  regionNames,
  locationNames,
  events,
  onOpenEvents,
  worldId = null,
  historyClient,
}: LocationInteriorProps) {
  const regionLabel =
    region === null ? location.region_name : displayName(region.name, region.id);

  // 三份分组读地点行自己的：只统计这一地点，所以块标题不必再写「（全世界）」。
  // 顶层那三张全世界表由物质页的总览读，这一页不借用。
  const works = rowsOf(materialRow?.structure_groups);
  const fieldCrops = rowsOf(materialRow?.field_groups);
  const herdBreeds = rowsOf(materialRow?.herd_groups);

  /*
   * 正在看履历的那个人。只存 id 与名字：换世界或换地点时这个面板会跟着父组件一起
   * 重挂载，不需要在这里额外清空。
   */
  const [historyFor, setHistoryFor] = useState<{ id: string; name: string } | null>(null);
  const canOpenHistory = historyClient !== undefined;

  // 分组展开后列出的个体来自同一次读口的 entities，按 entity_kind + group_code 配对。
  const locationEntities = rowsOf(materialRow?.entities);
  const pickEntity = canOpenHistory
    ? (entity: GroupEntity): void => {
        setHistoryFor((current) =>
          current?.id === entity.id ? null : { id: entity.id, name: entity.label },
        );
      }
    : undefined;

  return (
    <section
      className="location-interior"
      data-testid="location-interior"
      aria-label={`地点 ${displayName(location.name, location.id)} 的内部`}
    >
      <header className="location-interior__head">
        <h3 className="location-interior__title">
          {displayName(location.name, location.id)}
        </h3>
        <p className="location-interior__sub">
          属于「{regionLabel}」· 坐标由区域决定（地点自己没有坐标）
        </p>
      </header>

      <Section
        title="居民"
        testId="location-interior-beings"
        note="名单来自 being_list 里 location_id 指向这里、且 alive 为真的人。"
      >
        {beings === null ? (
          <p className="loc-block__gap" data-testid="location-interior-beings-unavailable">
            生灵名单没读到，所以这一块是空的——不是这里没人。
          </p>
        ) : beings.length === 0 ? (
          <p className="loc-block__gap" data-testid="location-interior-no-beings">
            此刻没有活人登记在这一地点。
          </p>
        ) : (
          <ul className="loc-people">
            {beings.map((being) => (
              <li
                className="loc-people__row"
                key={being.being_id}
                data-testid={`location-interior-being-${being.being_id}`}
              >
                <span className="loc-people__name">{displayName(being.name, being.being_id)}</span>
                <span className="loc-people__mood">
                  饥饿 {formatBp(being.hunger_bp)} · 精力 {formatBp(being.energy_bp)}
                </span>
                {canOpenHistory ? (
                  <button
                    type="button"
                    className="loc-people__open"
                    data-testid={`location-interior-being-history-${being.being_id}`}
                    aria-expanded={historyFor?.id === being.being_id}
                    onClick={() => {
                      setHistoryFor((current) =>
                        current?.id === being.being_id
                          ? null
                          : { id: being.being_id, name: displayName(being.name, being.being_id) },
                      );
                    }}
                  >
                    {historyFor?.id === being.being_id ? '收起履历' : '看履历'}
                  </button>
                ) : null}
              </li>
            ))}
          </ul>
        )}
      </Section>

      <Section
        title="市场"
        testId="location-interior-market"
        note="货架来自经济层的 market 记录：库存与最近一 tick 的产消都在同一行上。"
      >
        {economy === 'loading' ? (
          <p className="loc-block__gap">正在读经济层…</p>
        ) : economy === 'error' ? (
          <p className="loc-block__gap" data-testid="location-interior-market-unavailable">
            经济层没读到，所以这里既不能确认有市场、也不能确认没有。
          </p>
        ) : market === null ? (
          <p className="loc-block__gap" data-testid="location-interior-no-market">
            这一地点没有市场记录——它是「没有」而不是「读不到」。
          </p>
        ) : (
          <>
            <p className="loc-block__note" data-testid="location-interior-market-facts">
              税率 {formatBp(market.tax_bp)} ·{' '}
              {market.chartered_at === null
                ? '未经特许（无 charter）'
                : `特许于 tick ${market.chartered_at}`}
            </p>
            {market.goods.length === 0 ? (
              <p className="loc-block__gap" data-testid="location-interior-market-empty">
                市场在，但货架是空的：没有任何货品的账。
              </p>
            ) : (
              <table className="loc-goods" data-testid="location-interior-market-goods">
                <thead>
                  <tr>
                    <th scope="col">货品</th>
                    <th scope="col">库存（克）</th>
                    <th scope="col">上一 tick 产 / 消</th>
                    <th scope="col">价</th>
                  </tr>
                </thead>
                <tbody>
                  {market.goods.map((good) => (
                    <tr key={good.code} data-testid={`location-interior-good-${good.code}`}>
                      <td>{displayName(good.name, String(good.code))}</td>
                      <td className="loc-goods__num">{asLiteral(good.stock_g)}</td>
                      <td className="loc-goods__num">
                        {asLiteral(good.produced_last_g)} / {asLiteral(good.consumed_last_g)}
                      </td>
                      <td className="loc-goods__num">{asLiteral(good.price)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </>
        )}
      </Section>

      <Section
        title="作坊"
        testId="location-interior-workshops"
        note="来自工业层的 workshop 记录——作坊是「生产的地方」，与市场不是同一张表。"
      >
        {industry === 'loading' ? (
          <p className="loc-block__gap">正在读工业层…</p>
        ) : industry === 'error' || workshops === null ? (
          <p className="loc-block__gap" data-testid="location-interior-workshops-unavailable">
            工业层没读到，所以不能确认这里有没有作坊。
          </p>
        ) : workshops.length === 0 ? (
          <p className="loc-block__gap" data-testid="location-interior-no-workshops">
            这一地点没有登记作坊。
          </p>
        ) : (
          <ul className="loc-workshops">
            {workshops.map((workshop) => (
              <li
                className="loc-workshops__row"
                key={workshop.workshop_id}
                data-testid={`location-interior-workshop-${workshop.workshop_id}`}
              >
                <span className="loc-workshops__specialty">
                  {displayName(workshop.specialty, workshop.specialty)}
                </span>
                <span className="loc-workshops__meta">
                  {workshop.scale} · 用工 {workshop.workforce} · 建于 tick {workshop.day}
                  {workshop.founder_name === null ? '' : ` · 创办人 ${workshop.founder_name}`}
                </span>
              </li>
            ))}
          </ul>
        )}
      </Section>

      <Section
        title="路线"
        testId="location-interior-routes"
        note="这一地点作为任一端出现的已探明路线；对端名字按 id 查，查不到就写 id 前六位。"
      >
        {routes.length === 0 ? (
          <p className="loc-block__gap" data-testid="location-interior-no-routes">
            没有以这一地点为端点的路线记录。
          </p>
        ) : (
          <ul className="loc-routes">
            {routes.map((entry) => {
              const hereIsFrom = entry.fromLocation === location.id;
              const otherId = hereIsFrom ? entry.toLocation : entry.fromLocation;
              const otherRegion = hereIsFrom ? entry.toRegion : entry.fromRegion;
              const otherName = hereIsFrom
                ? entry.route.to_name
                : entry.route.from_name;
              return (
                <li
                  className="loc-routes__row"
                  key={entry.route.route_id}
                  data-testid={`location-interior-route-${entry.route.route_id}`}
                >
                  <span className="loc-routes__to">
                    {hereIsFrom ? '→' : '←'}{' '}
                    {displayName(
                      otherName ?? locationNames.get(otherId) ?? '',
                      otherId,
                    )}
                  </span>
                  <span className="loc-routes__meta">
                    {entry.route.kind === 'treaty' ? '条约' : entry.route.kind === 'voyage' ? '航行' : entry.route.kind}
                    {' · '}安全 {entry.route.safety}/5{' · '}tick {entry.route.day}
                    {' · '}
                    {displayName(regionNames.get(otherRegion) ?? '', otherRegion)}
                  </span>
                </li>
              );
            })}
          </ul>
        )}
      </Section>

      <Section
        title="建筑"
        testId="location-interior-buildings"
        note="建筑有两个来源：文化层（world_layer_view 的 culture 层）给逐栋的等级与生命周期阶段；物质层（world_state_view 的 material 层）给这一地点有几栋、几栋建成。"
      >
        {material === 'loading' ? (
          <p className="loc-block__gap">正在读物质层…</p>
        ) : material === 'error' || materialRow === null ? (
          <p className="loc-block__gap" data-testid="location-interior-material-unavailable">
            物质层没读到，或者这一地点上一个物质实体都没有，所以给不出建筑与地块的数目。
          </p>
        ) : (
          <p className="loc-block__note" data-testid="location-interior-material-counts">
            这一地点：建筑 {asLiteral(materialRow.structure_count)} 栋（已建成{' '}
            {asLiteral(materialRow.built_structure_count)}）· 地块{' '}
            {asLiteral(materialRow.parcel_count)} 块（面积份额{' '}
            {bpText(materialRow.parcel_area_bp)}）· 田块{' '}
            {asLiteral(materialRow.field_count)} 块（面积份额{' '}
            {bpText(materialRow.field_area_bp)}）· 畜群 {asLiteral(materialRow.herd_count)} 群（{asLiteral(materialRow.head_count)}{' '}
            头）· 矿脉{' '}
            {asLiteral(materialRow.deposit_count)} 处（剩余{' '}
            {asLiteral(materialRow.deposit_remaining_g)} 克）· 载具{' '}
            {asLiteral(materialRow.vehicle_count)} 辆（载重{' '}
            {asLiteral(materialRow.vehicle_load_g)} 克）
          </p>
        )}
        {culture === 'loading' ? (
          <p className="loc-block__gap">正在读文化层…</p>
        ) : culture === 'error' || buildings === null ? (
          <p className="loc-block__gap" data-testid="location-interior-buildings-unavailable">
            文化层没读到，所以不能确认这里有没有建筑。
          </p>
        ) : buildings.length === 0 ? (
          <p className="loc-block__gap" data-testid="location-interior-no-buildings">
            这一地点还没有登记建筑。
          </p>
        ) : (
          <>
            <ul className="loc-buildings">
              {buildings.map((building) => (
                <li
                  className="loc-buildings__row"
                  key={building.building_id}
                  data-testid={`location-interior-building-${building.building_id}`}
                  data-phase={building.phase}
                  data-level={building.level}
                >
                  <span className="loc-buildings__level">
                    {building.level} 级
                  </span>
                  <span className="loc-buildings__meta">
                    {buildingPhaseLabel(building.phase, building.phase_code)}
                    {' · '}定址于第 {building.day} 天
                  </span>
                </li>
              ))}
            </ul>
            <p className="loc-block__gap" data-testid="location-interior-buildings-caveat">
              逐栋这几条没有种类、也没有名字：种类在下一块按地点分组里。
              也没有住户字段——生灵只挂在地点上，所以「房子里面的」在这个模型里读不到。
            </p>
          </>
        )}
      </Section>

      <Section
        title="器物"
        testId="location-interior-entities"
        note="这一地点上的每一件器物：地块、建筑、田块、畜群、矿脉、载具。点「看履历」查它自己经历过什么。"
      >
        {material === 'loading' ? (
          <p className="loc-block__gap">正在读物质层…</p>
        ) : material === 'error' || materialRow === null ? (
          <p className="loc-block__gap" data-testid="location-interior-entities-unavailable">
            物质层没读到，所以列不出这一地点上的器物。
          </p>
        ) : rowsOf(materialRow.entities).length === 0 ? (
          <p className="loc-block__gap" data-testid="location-interior-no-entities">
            这一地点上还没有任何一件器物。
          </p>
        ) : (
          <ul className="loc-pieces">
            {rowsOf(materialRow.entities).map((piece) => (
              <li
                className="loc-pieces__row"
                key={piece.entity_id}
                data-testid={`location-interior-entity-${piece.entity_id}`}
              >
                <span className="loc-pieces__label">{piece.label}</span>
                <span className="loc-pieces__note">
                  {piece.entity_kind_name} · {piece.note}
                </span>
                {canOpenHistory ? (
                  <button
                    type="button"
                    className="loc-people__open"
                    data-testid={`location-interior-entity-history-${piece.entity_id}`}
                    aria-expanded={historyFor?.id === piece.entity_id}
                    onClick={() => {
                      setHistoryFor((current) =>
                        current?.id === piece.entity_id
                          ? null
                          : {
                              id: piece.entity_id,
                              name: `${piece.label}（${piece.entity_kind_name}）`,
                            },
                      );
                    }}
                  >
                    {historyFor?.id === piece.entity_id ? '收起履历' : '看履历'}
                  </button>
                ) : null}
              </li>
            ))}
          </ul>
        )}
      </Section>

      <Section
        title="作品种类"
        testId="location-interior-works"
        note="作品种类是本模型给建筑分类的地方（住房、粮仓、工坊……）。这一块只列这一地点上的建筑，按种类折起来；全世界的总览在物质页。认不出的种类照实印目录 code。"
      >
        {material === 'loading' ? (
          <p className="loc-block__gap">正在读物质层…</p>
        ) : material === 'error' || materialRow === null ? (
          <p className="loc-block__gap" data-testid="location-interior-works-unavailable">
            物质层没读到，所以列不出这一地点的作品种类。
          </p>
        ) : works.length === 0 ? (
          <p className="loc-block__gap" data-testid="location-interior-no-works">
            这一地点还没有任何建筑作品。
          </p>
        ) : (
          <table className="loc-goods" data-testid="location-interior-works-table">
            <thead>
              <tr>
                <th scope="col">种类</th>
                <th scope="col">类别</th>
                <th scope="col">总数</th>
                <th scope="col">已建成</th>
                <th scope="col">在建</th>
              </tr>
            </thead>
            <tbody>
              {works.map((row) => (
                <tr key={row.work} data-testid={`location-interior-work-${row.work}`}>
                  <td>
                    <GroupEntities
                      testId={`location-interior-work-group-${row.work}`}
                      groupName={workLabel(row)}
                      summary={workLabel(row)}
                      members={entitiesOfGroup(locationEntities, 'structure', row.work)}
                      onPick={pickEntity}
                    />
                  </td>
                  <td>{workKindLabel(row.kind)}</td>
                  <td className="loc-goods__num">{asLiteral(row.structure_count)}</td>
                  <td className="loc-goods__num">{asLiteral(row.built_count)}</td>
                  <td className="loc-goods__num">{asLiteral(row.building_count)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Section>

      <Section
        title="田块（按作物）"
        testId="location-interior-fields"
        note="这一地点的田块，按作物折起来；平均成熟度与累计收成也只算这一地点。面积是面积份额：同一地点的地块合计 100%，所以它不是亩数。"
      >
        {material === 'loading' ? (
          <p className="loc-block__gap">正在读物质层…</p>
        ) : material === 'error' ? (
          <p className="loc-block__gap" data-testid="location-interior-fields-unavailable">
            物质层没读到，所以列不出田块与作物。
          </p>
        ) : (
          <>
            {materialRow === null ? (
              <p className="loc-block__gap" data-testid="location-interior-no-fields">
                这一地点没有田块记录——它是「没有」而不是「读不到」。
              </p>
            ) : (
              <p className="loc-block__note" data-testid="location-interior-field-counts">
                这一地点：田块 {asLiteral(materialRow.field_count)} 块 · 面积份额
                {bpText(materialRow.field_area_bp)}
              </p>
            )}
            {fieldCrops.length === 0 ? (
              <p className="loc-block__gap" data-testid="location-interior-no-crops">
                这一地点还没有种任何作物。
              </p>
            ) : (
              <table className="loc-goods" data-testid="location-interior-fields-table">
                <thead>
                  <tr>
                    <th scope="col">作物</th>
                    <th scope="col">田块数</th>
                    <th scope="col">面积份额</th>
                    <th scope="col">平均成熟度</th>
                    <th scope="col">累计收成</th>
                  </tr>
                </thead>
                <tbody>
                  {fieldCrops.map((row) => (
                    <tr key={row.crop} data-testid={`location-interior-crop-${row.crop}`}>
                      <td>
                        <GroupEntities
                          testId={`location-interior-crop-group-${row.crop}`}
                          groupName={cropLabel(row)}
                          summary={cropLabel(row)}
                          members={entitiesOfGroup(locationEntities, 'field', row.crop)}
                          onPick={pickEntity}
                        />
                      </td>
                      <td className="loc-goods__num">{asLiteral(row.field_count)}</td>
                      <td className="loc-goods__num">{bpText(row.area_bp)}</td>
                      <td className="loc-goods__num">{formatBp(row.average_growth_bp)}</td>
                      <td className="loc-goods__num">{asLiteral(row.harvests_total)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </>
        )}
      </Section>

      <Section
        title="畜群（按品种）"
        testId="location-interior-herds"
        note="这一地点的畜群，按品种折起来，头数与平均体况也只算这一地点。体况是千分制（10 000 为最好），与面积份额不是同一个单位。"
      >
        {material === 'loading' ? (
          <p className="loc-block__gap">正在读物质层…</p>
        ) : material === 'error' ? (
          <p className="loc-block__gap" data-testid="location-interior-herds-unavailable">
            物质层没读到，所以列不出畜群与品种。
          </p>
        ) : (
          <>
            {materialRow === null ? (
              <p className="loc-block__gap" data-testid="location-interior-no-herds">
                这一地点没有畜群记录——它是「没有」而不是「读不到」。
              </p>
            ) : (
              <p className="loc-block__note" data-testid="location-interior-herd-counts">
                这一地点：畜群 {asLiteral(materialRow.herd_count)} 群 · 牲畜
                {asLiteral(materialRow.head_count)} 头
              </p>
            )}
            {herdBreeds.length === 0 ? (
              <p className="loc-block__gap" data-testid="location-interior-no-breeds">
                这一地点还没有养任何牲畜。
              </p>
            ) : (
              <table className="loc-goods" data-testid="location-interior-herds-table">
                <thead>
                  <tr>
                    <th scope="col">品种</th>
                    <th scope="col">畜群数</th>
                    <th scope="col">头数</th>
                    <th scope="col">平均体况</th>
                  </tr>
                </thead>
                <tbody>
                  {herdBreeds.map((row) => (
                    <tr key={row.breed} data-testid={`location-interior-breed-${row.breed}`}>
                      <td>
                        <GroupEntities
                          testId={`location-interior-breed-group-${row.breed}`}
                          groupName={breedLabel(row)}
                          summary={breedLabel(row)}
                          members={entitiesOfGroup(locationEntities, 'herd', row.breed)}
                          onPick={pickEntity}
                        />
                      </td>
                      <td className="loc-goods__num">{asLiteral(row.herd_count)}</td>
                      <td className="loc-goods__num">{asLiteral(row.head_count)}</td>
                      <td className="loc-goods__num">{formatBp(row.average_condition_bp)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </>
        )}
      </Section>

      <Section
        title="事件"
        testId="location-interior-events"
        note="事件本身没有地点字段：这里的归属按「subject 此刻在这一地点」推算，不是事件自带的位置。"
      >
        {events === null ? (
          <p className="loc-block__gap" data-testid="location-interior-events-unavailable">
            事件没读到（可能这一层读取失败）。
          </p>
        ) : events.length === 0 ? (
          <p className="loc-block__gap" data-testid="location-interior-no-events">
            按这个口径，这一地点此刻没有可归属的事件。
          </p>
        ) : (
          <ul className="loc-events">
            {events.map((event) => (
              <li
                className="loc-events__row"
                key={event.sequence}
                data-testid={`location-interior-event-${event.sequence}`}
              >
                <span className="loc-events__tick">tick {event.tick}</span>
                <span className="loc-events__kind">{event.kind}</span>
                <span className="loc-events__summary">{event.summary}</span>
              </li>
            ))}
          </ul>
        )}
        <button type="button" className="loc-block__link" onClick={onOpenEvents}>
          在事件分区看全部 ›
        </button>
      </Section>

      {historyFor === null || historyClient === undefined ? null : (
        <EntityHistoryPanel
          worldId={worldId ?? ''}
          entityId={historyFor.id}
          entityName={historyFor.name}
          client={historyClient}
          onClose={() => {
            setHistoryFor(null);
          }}
        />
      )}
    </section>
  );
}

/**
 * 面积份额的中文读法。
 *
 * 物质层的面积合计在 wire 上是 `bigint`（合计可能很大），而 `formatBp` 只收
 * `number`。这里对 bigint 直接做整数除法，避免先转 `number` 再算丢掉尾数。
 */
function bpText(value: number | bigint | null | undefined): string {
  if (typeof value === 'bigint') {
    const whole = value / 100n;
    const tenth = (value % 100n) / 10n;
    return `${whole}.${tenth}%`;
  }
  return formatBp(value);
}

/** 视图里的数组可能整段缺席（旧宿主），缺了就当作没有行，而不是崩。 */
function rowsOf<T>(value: readonly T[] | null | undefined): readonly T[] {
  return Array.isArray(value) ? value : [];
}

/**
 * 目录词的显示名：查得到就给中文名，查不到就是后端给的 `unknown-<id>`，照实印。
 *
 * 空串也是「查不到」——后端在目录里找不到作品/作物/品种时把 `name_zh` 给空串，
 * 这时 `code` 是唯一诚实的名字。
 */
function catalogLabel(nameZh: string, code: string): string {
  return nameZh.trim() === '' ? code : nameZh;
}

/** 作品种类的显示名。 */
export function workLabel(row: StructureWorkRow): string {
  return catalogLabel(row.name_zh, row.code);
}

/** 作品类别（dwelling/building/vehicle）的中文名；认不出就说类别未知。 */
export function workKindLabel(kind: string): string {
  switch (kind) {
    case 'dwelling':
      return '住房';
    case 'building':
      return '建筑';
    case 'vehicle':
      return '载具';
    default:
      return '类别未知';
  }
}

/** 作物的显示名。 */
export function cropLabel(row: FieldCropRow): string {
  return catalogLabel(row.name_zh, row.code);
}

/** 品种的显示名。 */
export function breedLabel(row: HerdBreedRow): string {
  return catalogLabel(row.name_zh, row.code);
}

/** 建筑的四个生命周期相，wire 名与中文对照；认不出的名字照实印，不猜。 */
const BUILDING_PHASE_LABELS: Readonly<Record<string, string>> = {
  planned: '规划中',
  building: '在建',
  done: '已建成',
  derelict: '已废弃',
};

/**
 * 阶段的中文名。
 *
 * `phase_code` 是同一阶段的数字码（0..=3）。名字认不出来时退回「阶段码 N」，
 * 而不是挑一个看得过去的中文——猜错一个相就是把废弃写成建成。
 */
export function buildingPhaseLabel(phase: string, phaseCode: number): string {
  const label = BUILDING_PHASE_LABELS[phase];
  if (label !== undefined) {
    return label;
  }
  return `阶段码 ${phaseCode}`;
}
