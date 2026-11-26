/**
 * 物资页：`world_state_view` 里 `layer = "material"` 的那一份。
 *
 * ## 纯展示
 *
 * 取数、加载态、错误态都在 `StateViewPanel` 容器里；这里只接一个已经解码好的
 * `MaterialView`，不发请求、不持有请求状态。
 *
 * ## 五件必须诚实的事
 *
 * 1. `area_bp` 是**面积份额**（基点，10_000 = 100%），不是亩、不是公顷。分母是
 *    **同一个地点自己的土地**：`crates/world-sim/src/applier.rs` 强制同一地点里各
 *    地块合计不超过 10_000，所以跨地点相加没有物理含义。界面上按基点显示，并把
 *    这句话写在页面上。
 * 2. 六张明细表是**全世界按 code 聚合**的（`MaterialView.parcels/structures/fields/
 *    `herds/deposits/vehicles`）。地点行另带 `structure_groups/field_groups/
 *    herd_groups`，只统计本地点，所以「这个地点里是哪几种建筑、作物、品种」由地点行
 *    自己回答。两种范围在界面上分开写清楚，谁都不冒充谁。
 * 3. `average_growth_bp` / `average_condition_bp` 是算术平均后四舍五入的整数，样本为 0
 *    时给 0。所以「0%」既可能是真的 0，也可能是没有样本；页面上把这条写出来，
 *    不让读者把两种 0 当成一件事。
 * 4. 认不出的 code 后端已经给了 `unknown` / `unknown-<id>`，界面**原样显示**，
 *    不编名字盖掉它。
 * 5. 生成物把数量声明成 `bigint`，Rust 侧是裸 `i64`、serde 发 JSON number，运行时
 *    实际是 number。所以数量一律经 `formatValue` 出字面量，绝不跨类型做算术。
 */
import type { ReactNode } from 'react';

import type {
  DepositGoodRow,
  FieldCropRow,
  HerdBreedRow,
  LocationMaterialRow,
  MaterialView,
  ParcelKindRow,
  RegionMaterialRow,
  StructureWorkRow,
  VehicleWorkRow,
} from '@worldcreation/contracts';

import { EntityRef, Facts, LayerTable, formatBp, formatValue, tableSpec } from '../../views/rows';
import type { LayerColumn } from '../../views/rows';
import { GroupEntities, entitiesOfGroup } from '../../views/groupEntities';

/**
 * 地块用途的中文名。
 *
 * 键来自 `crates/world-sim/src/material.rs` 的 `ParcelKind::as_str()`（0..5），
 * 表里没有的值原样显示——后端将来多一种用途，界面不会把它吞成「未知」。
 */
const PARCEL_KIND_LABELS: Readonly<Record<string, string>> = {
  urban: '宅地',
  arable: '耕地',
  pasture: '牧场',
  woodland: '林地',
  mine: '矿地',
  water: '水面',
};

/** 作品类别的中文名：dwelling 住房 / building 建筑 / vehicle 载具。 */
const STRUCTURE_KIND_LABELS: Readonly<Record<string, string>> = {
  dwelling: '住房',
  building: '建筑',
  vehicle: '载具',
};

/**
 * 后端给的数组，运行时可能整段缺席（旧宿主、旧 fixture）。
 *
 * 缺了就是「没有行」，不是「读不出来」——这里不给 `undefined` 造一个假的行出来。
 */
function rowsOf<T>(value: readonly T[] | null | undefined): readonly T[] {
  return Array.isArray(value) ? value : [];
}

/**
 * 面积份额的读法。
 *
 * 契约把这些字段声明成 `bigint`（合计可能很大），而 `formatBp` 只认 `number`。
 * 对 bigint 直接做整数除法，既不丢尾数，也不会被 `formatBp` 误判成「未测量」。
 */
function bpText(value: number | bigint | null | undefined): string {
  if (typeof value === 'bigint') {
    const whole = value / 100n;
    const tenth = (value % 100n) / 10n;
    return `${whole}.${tenth}%`;
  }
  return formatBp(value);
}

/** 两个计数并排成一个格子；缺值仍然由 `formatValue` 写「未测量」。 */
function pair(left: unknown, right: ReactNode): ReactNode {
  return (
    <>
      {formatValue(left)}
      <span className="material-pair__tail">{right}</span>
    </>
  );
}

/** 带中文名与 wire 名的名字格：中文名认不出来时退回 wire 名。 */
function named(nameZh: unknown, code: unknown): ReactNode {
  const label = typeof nameZh === 'string' ? nameZh.trim() : '';
  return (
    <>
      <span className="material-name">{label.length > 0 ? label : formatValue(code)}</span>
      <code className="material-code">{formatValue(code)}</code>
    </>
  );
}

/** 分组行的中文名：目录里查不到时退回 wire code，不编名字。 */
function groupName(nameZh: unknown, code: unknown): string {
  const label = typeof nameZh === 'string' ? nameZh.trim() : '';
  return label.length > 0 ? label : formatValue(code);
}

/**
 * 地点行上的一个分组。
 *
 * `summary` 是收起时那一句汇总文案，必须与加展开之前逐字一致；`kind` + `code` 是
 * 配对码，用来从 entities 里挑出这一组的个体。
 */
interface LocalGroup {
  /** 与 entities 里的 `entity_kind` 同一个词（structure / field / herd）。 */
  readonly kind: string;
  /** 组名，用作展开按钮的可达名。 */
  readonly name: string;
  /** 配对用的分组码：作品 id / 作物 id / 品种 id。 */
  readonly code: number;
  readonly summary: string;
}

/**
 * 把地点行的三份分组读成「摘要 + 配对码」。
 *
 * 读的是地点行上的 `structure_groups / field_groups / herd_groups`，它们只算本地点；
 * 全世界口径仍在下面六张明细表里。返回 null 表示三个数组整段缺席（旧宿主）：
 * 这与「三份空数组」是两件事，前者写「没有提供」，后者写「没有」，混成一句会把
 * 读不到说成空。
 */
function localGroups(row: LocationMaterialRow): readonly LocalGroup[] | null {
  const supplied =
    Array.isArray(row.structure_groups) ||
    Array.isArray(row.field_groups) ||
    Array.isArray(row.herd_groups);
  if (!supplied) {
    return null;
  }
  const groups: LocalGroup[] = [];
  for (const item of rowsOf<StructureWorkRow>(row.structure_groups)) {
    const name = groupName(item.name_zh, item.code);
    groups.push({
      kind: 'structure',
      name,
      code: item.work,
      summary: `建筑 ${name} ${formatValue(item.structure_count)} 栋（已建成 ${formatValue(item.built_count)}）`,
    });
  }
  for (const item of rowsOf<FieldCropRow>(row.field_groups)) {
    const name = groupName(item.name_zh, item.code);
    groups.push({
      kind: 'field',
      name,
      code: item.crop,
      summary: `田块 ${name} ${formatValue(item.field_count)} 块（面积份额 ${bpText(item.area_bp)}）`,
    });
  }
  for (const item of rowsOf<HerdBreedRow>(row.herd_groups)) {
    const name = groupName(item.name_zh, item.code);
    groups.push({
      kind: 'herd',
      name,
      code: item.breed,
      summary: `畜群 ${name} ${formatValue(item.herd_count)} 群（${formatValue(item.head_count)} 头）`,
    });
  }
  return groups;
}

/**
 * 地点行的「本地点分组」一格。
 *
 * 每条分组仍先念原来那一句汇总；点开才列出这一组里逐件的个体（label + note），
 * 个体来自同一次读口的 entities，按 entity_kind + group_code 配对，不另发请求。
 * 没有个体的分组保持原样、不渲染按钮：点不出东西的按钮比没有按钮更误导。
 */
function LocalGroups({ row }: { readonly row: LocationMaterialRow }) {
  const groups = localGroups(row);
  if (groups === null) {
    return (
      <span className="group-entities" data-testid="material-location-groups-missing">
        <span className="group-entities__summary">宿主没有提供本地点分组</span>
      </span>
    );
  }
  if (groups.length === 0) {
    return (
      <span className="group-entities" data-testid="material-location-groups-empty">
        <span className="group-entities__summary">这一地点没有建筑、田块与畜群</span>
      </span>
    );
  }
  return (
    <div className="material-groups">
      {groups.map((group) => (
        <GroupEntities
          key={`${group.kind}-${group.code}`}
          testId={`material-location-group-${group.kind}-${group.code}`}
          groupName={group.name}
          summary={group.summary}
          members={entitiesOfGroup(row.entities, group.kind, group.code)}
        />
      ))}
    </div>
  );
}

/** 表格规格：`LayerTable` 的表头、空态、截断提示都复用 `views/rows.tsx` 那一套。 */
function layer<T>(
  testId: string,
  caption: string,
  rows: readonly T[],
  columns: readonly LayerColumn<T>[],
) {
  return tableSpec({ testId, caption, rows, columns });
}

/** 不截断：物资盘点要把每一种都列出来，`LayerTable` 的默认 6 行会藏掉一半。 */
function all(rows: number): number {
  return rows === 0 ? 1 : rows;
}

export interface MaterialPanelProps {
  readonly view: MaterialView;
}

export function MaterialPanel({ view }: MaterialPanelProps) {
  const regions = rowsOf<RegionMaterialRow>(view.regions);
  const locations = rowsOf<LocationMaterialRow>(view.locations);
  const parcels = rowsOf<ParcelKindRow>(view.parcels);
  const structures = rowsOf<StructureWorkRow>(view.structures);
  const fields = rowsOf<FieldCropRow>(view.fields);
  const herds = rowsOf<HerdBreedRow>(view.herds);
  const deposits = rowsOf<DepositGoodRow>(view.deposits);
  const vehicles = rowsOf<VehicleWorkRow>(view.vehicles);

  // 「有没有物质实体」由总量判定：明细全空但某个 total_* 非 0（例如记录挂在已不存在
  // 的地点或区域上，后端仍计入总量）时，页面不能报「什么都没有」。
  const totals = [
    view.total_parcel_count,
    view.total_parcel_area_bp,
    view.total_structure_count,
    view.total_built_structure_count,
    view.total_field_count,
    view.total_field_area_bp,
    view.total_herd_count,
    view.total_head_count,
    view.total_deposit_count,
    view.total_deposit_remaining_g,
    view.total_deposit_mined_g,
    view.total_vehicle_count,
    view.total_vehicle_load_g,
  ];
  const hasAny =
    regions.length > 0 ||
    locations.length > 0 ||
    parcels.length > 0 ||
    structures.length > 0 ||
    fields.length > 0 ||
    herds.length > 0 ||
    deposits.length > 0 ||
    vehicles.length > 0 ||
    totals.some((value) => {
      if (typeof value === 'bigint') {
        return value !== 0n;
      }
      return typeof value === 'number' && Number.isFinite(value) && value !== 0;
    });

  const regionSpec = layer<RegionMaterialRow>('material-regions', '按区域汇总', regions, [
    {
      key: 'region',
      label: '区域',
      render: (row) => <EntityRef name={row.region_name} id={row.region} />,
    },
    { key: 'locations', label: '地点', render: (row) => formatValue(row.location_count) },
    {
      key: 'parcels',
      label: '地块（面积份额）',
      render: (row) => pair(row.parcel_count, <> · {bpText(row.parcel_area_bp)}</>),
    },
    {
      key: 'structures',
      label: '建筑（已建成）',
      render: (row) =>
        pair(row.structure_count, <> · 已建成 {formatValue(row.built_structure_count)}</>),
    },
    {
      key: 'fields',
      label: '田块（面积份额）',
      render: (row) => pair(row.field_count, <> · {bpText(row.field_area_bp)}</>),
    },
    {
      key: 'herds',
      label: '畜群（头数）',
      render: (row) => pair(row.herd_count, <> · {formatValue(row.head_count)} 头</>),
    },
    {
      key: 'deposits',
      label: '矿脉（剩余克）',
      render: (row) => pair(row.deposit_count, <> · {formatValue(row.deposit_remaining_g)} 克</>),
    },
    {
      key: 'vehicles',
      label: '载具（载重克）',
      render: (row) => pair(row.vehicle_count, <> · {formatValue(row.vehicle_load_g)} 克</>),
    },
  ]);

  const locationSpec = layer<LocationMaterialRow>('material-locations', '按地点汇总', locations, [
    {
      key: 'location',
      label: '地点',
      render: (row) => <EntityRef name={row.location_name} id={row.location} />,
    },
    {
      key: 'region',
      label: '区域',
      render: (row) => <EntityRef name={row.region_name} id={row.region} />,
    },
    {
      key: 'parcels',
      label: '地块（面积份额）',
      render: (row) => pair(row.parcel_count, <> · {bpText(row.parcel_area_bp)}</>),
    },
    {
      key: 'structures',
      label: '建筑（已建成）',
      render: (row) =>
        pair(row.structure_count, <> · 已建成 {formatValue(row.built_structure_count)}</>),
    },
    {
      key: 'fields',
      label: '田块（面积份额）',
      render: (row) => pair(row.field_count, <> · {bpText(row.field_area_bp)}</>),
    },
    {
      key: 'herds',
      label: '畜群（头数）',
      render: (row) => pair(row.herd_count, <> · {formatValue(row.head_count)} 头</>),
    },
    {
      key: 'deposits',
      label: '矿脉（剩余克）',
      render: (row) => pair(row.deposit_count, <> · {formatValue(row.deposit_remaining_g)} 克</>),
    },
    {
      key: 'vehicles',
      label: '载具（载重克）',
      render: (row) => pair(row.vehicle_count, <> · {formatValue(row.vehicle_load_g)} 克</>),
    },
    {
      key: 'groups',
      label: '本地点分组（建筑 / 田块 / 畜群，可展开）',
      render: (row) => <LocalGroups row={row} />,
    },
  ]);

  const parcelSpec = layer<ParcelKindRow>('material-parcels', '地块种类（全世界）', parcels, [
    {
      key: 'kind',
      label: '用途',
      render: (row) => (
        <>
          <span className="material-name">{PARCEL_KIND_LABELS[row.kind] ?? row.kind}</span>
          <code className="material-code">用途码 {formatValue(row.kind_code)}</code>
        </>
      ),
    },
    { key: 'count', label: '地块数', render: (row) => formatValue(row.parcel_count) },
    { key: 'area', label: '面积份额', render: (row) => bpText(row.area_bp) },
  ]);

  const structureSpec = layer<StructureWorkRow>(
    'material-structures',
    '作品种类（全世界）',
    structures,
    [
      { key: 'work', label: '作品', render: (row) => named(row.name_zh, row.code) },
      {
        key: 'kind',
        label: '类别',
        render: (row) => STRUCTURE_KIND_LABELS[row.kind] ?? row.kind,
      },
      { key: 'count', label: '总数', render: (row) => formatValue(row.structure_count) },
      { key: 'built', label: '已建成', render: (row) => formatValue(row.built_count) },
      { key: 'building', label: '其中建筑', render: (row) => formatValue(row.building_count) },
    ],
  );

  const fieldSpec = layer<FieldCropRow>('material-fields', '作物（全世界）', fields, [
    { key: 'crop', label: '作物', render: (row) => named(row.name_zh, row.code) },
    { key: 'count', label: '田块数', render: (row) => formatValue(row.field_count) },
    { key: 'area', label: '面积份额', render: (row) => bpText(row.area_bp) },
    { key: 'growth', label: '平均成长', render: (row) => formatBp(row.average_growth_bp) },
    { key: 'harvests', label: '累计收成', render: (row) => formatValue(row.harvests_total) },
  ]);

  const herdSpec = layer<HerdBreedRow>('material-herds', '品种（全世界）', herds, [
    { key: 'breed', label: '品种', render: (row) => named(row.name_zh, row.code) },
    { key: 'herds', label: '畜群数', render: (row) => formatValue(row.herd_count) },
    { key: 'heads', label: '头数', render: (row) => formatValue(row.head_count) },
    { key: 'condition', label: '平均体况', render: (row) => formatBp(row.average_condition_bp) },
  ]);

  const depositSpec = layer<DepositGoodRow>('material-deposits', '矿种（全世界）', deposits, [
    { key: 'good', label: '矿种', render: (row) => named(row.name_zh, row.code) },
    { key: 'count', label: '矿脉数', render: (row) => formatValue(row.deposit_count) },
    { key: 'remaining', label: '剩余（克）', render: (row) => formatValue(row.remaining_g) },
    { key: 'mined', label: '已采（克）', render: (row) => formatValue(row.mined_g) },
  ]);

  const vehicleSpec = layer<VehicleWorkRow>('material-vehicles', '载具种类（全世界）', vehicles, [
    { key: 'work', label: '种类', render: (row) => named(row.name_zh, row.code) },
    { key: 'count', label: '载具数', render: (row) => formatValue(row.vehicle_count) },
    { key: 'load', label: '载重（克）', render: (row) => formatValue(row.load_g) },
    { key: 'condition', label: '平均体况', render: (row) => formatBp(row.average_condition_bp) },
  ]);

  return (
    <section className="material-panel" data-testid="material-panel" aria-label="物质">
      <header className="material-panel__head">
        <h2 className="material-panel__title">物质</h2>
        <p className="material-panel__lead">
          地块、建筑、田块、畜群、矿脉与载具的盘点。面积一栏是<strong>面积份额</strong>：
          100.0% 表示占满某个地点的全部土地，分母是各地点自己的土地，所以跨地点相加没有物理含义。
          地点行最后一栏是<strong>本地点分组</strong>：只算这个地点自己的建筑、田块与畜群；
          下面六张明细表仍是全世界按种类聚合的，两种范围不要混读。
        </p>
      </header>

      <Facts
        testId="material-totals"
        rows={[
          ['地块数', formatValue(view.total_parcel_count)],
          ['地块面积份额合计', bpText(view.total_parcel_area_bp)],
          ['建筑数', formatValue(view.total_structure_count)],
          ['已建成建筑', formatValue(view.total_built_structure_count)],
          ['田块数', formatValue(view.total_field_count)],
          ['田块面积份额合计', bpText(view.total_field_area_bp)],
          ['畜群数', formatValue(view.total_herd_count)],
          ['牲畜头数', formatValue(view.total_head_count)],
          ['矿脉数', formatValue(view.total_deposit_count)],
          ['矿脉剩余（克）', formatValue(view.total_deposit_remaining_g)],
          ['已开采（克）', formatValue(view.total_deposit_mined_g)],
          ['载具数', formatValue(view.total_vehicle_count)],
          ['载具载重（克）', formatValue(view.total_vehicle_load_g)],
        ]}
      />

      {hasAny ? (
        <>
          {regions.length > 0 ? <LayerTable spec={regionSpec} limit={all(regions.length)} /> : null}
          {locations.length > 0 ? (
            <LayerTable spec={locationSpec} limit={all(locations.length)} />
          ) : null}
          <LayerTable spec={parcelSpec} limit={all(parcels.length)} />
          <LayerTable spec={structureSpec} limit={all(structures.length)} />
          <LayerTable spec={fieldSpec} limit={all(fields.length)} />
          <LayerTable spec={herdSpec} limit={all(herds.length)} />
          <LayerTable spec={depositSpec} limit={all(deposits.length)} />
          <LayerTable spec={vehicleSpec} limit={all(vehicles.length)} />

          <p className="material-panel__note" data-testid="material-averages-note">
            平均成长与平均体况是后端对样本做算术平均后四舍五入的整数：0% 既可能是「确实归零」，
            也可能是「这一类没有样本」。两种 0 在这里长得一样，不要读成全都没了。
          </p>
        </>
      ) : (
        <div className="material-empty" data-testid="material-empty">
          <p className="material-empty__title">这个世界还没有物质实体</p>
          <p className="material-empty__why">
            这是空，不是读不出来：地块、建筑、田块、畜群、矿脉、载具都还没有被创建，
            所以八个数组是空的、十三个合计是 0。
          </p>
        </div>
      )}
    </section>
  );
}
