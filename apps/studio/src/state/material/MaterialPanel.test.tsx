/**
 * 物资页（MaterialPanel）的测试。
 *
 * 钉的是读者最容易读错的四件事：
 *
 * - 空世界是**空**，不是读不出来：八个数组为空、十三个合计为 0 时要说「还没有物质实体」；
 * - 面积是**面积份额**（10_000 = 100%），不是亩；bigint 与 number 两种线上形状都要出同一个字面量；
 * - 认不出的 code（`unknown` / `unknown-<id>`）原样显示，不编中文名盖掉它；
 * - 地点行自带本地点分组（structure_groups / field_groups / herd_groups），下面六表是全世界口径：
 *   两种范围要分开念，缺字段时说「宿主没提供」而不是「没有」。
 */
import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import type {
  DepositGoodRow,
  FieldCropRow,
  HerdBreedRow,
  LocationMaterialRow,
  MaterialEntityRow,
  MaterialView,
  ParcelKindRow,
  RegionMaterialRow,
  StructureWorkRow,
  VehicleWorkRow,
} from '@worldcreation/contracts';

import { MaterialPanel } from './MaterialPanel';

/** 契约把 i64 写成 bigint，运行时其实是 JSON number；这里两种形状都要能过。 */
const asWireNumber = (value: number): bigint => value as unknown as bigint;

function regionRow(overrides: Partial<RegionMaterialRow> = {}): RegionMaterialRow {
  return {
    region: 'REGIONAAAAAAAAAAAAAAAAAAAA',
    region_name: '河谷',
    location_count: 1,
    parcel_count: 3,
    parcel_area_bp: 10_000n,
    structure_count: 2,
    built_structure_count: 1,
    field_count: 1,
    field_area_bp: 4_000n,
    herd_count: 1,
    head_count: 5,
    deposit_count: 1,
    deposit_remaining_g: 900n,
    vehicle_count: 1,
    vehicle_load_g: 30n,
    ...overrides,
  };
}

function locationRow(overrides: Partial<LocationMaterialRow> = {}): LocationMaterialRow {
  return {
    location: 'LOCATIONAAAAAAAAAAAAAAAAAA',
    location_name: '渡口',
    region: 'REGIONAAAAAAAAAAAAAAAAAAAA',
    region_name: '河谷',
    parcel_count: 3,
    parcel_area_bp: 10_000n,
    structure_count: 2,
    built_structure_count: 1,
    field_count: 1,
    field_area_bp: 4_000n,
    herd_count: 1,
    head_count: 5,
    deposit_count: 1,
    deposit_remaining_g: 900n,
    vehicle_count: 1,
    vehicle_load_g: 30n,
    structure_groups: [workRow()],
    field_groups: [cropRow()],
    herd_groups: [breedRow()],
    entities: [],
    ...overrides,
  };
}

function parcelRow(overrides: Partial<ParcelKindRow> = {}): ParcelKindRow {
  return { kind_code: 1, kind: 'arable', parcel_count: 2, area_bp: 4_000n, ...overrides };
}

function workRow(overrides: Partial<StructureWorkRow> = {}): StructureWorkRow {
  return {
    work: 3,
    code: 'granary',
    name_zh: '粮仓',
    kind: 'building',
    structure_count: 2,
    built_count: 1,
    building_count: 1,
    ...overrides,
  };
}

function cropRow(overrides: Partial<FieldCropRow> = {}): FieldCropRow {
  return {
    crop: 1,
    code: 'wheat',
    name_zh: '小麦',
    field_count: 1,
    area_bp: 4_000n,
    average_growth_bp: 6_500,
    harvests_total: 2,
    ...overrides,
  };
}

function breedRow(overrides: Partial<HerdBreedRow> = {}): HerdBreedRow {
  return {
    breed: 2,
    code: 'cattle',
    name_zh: '黄牛',
    herd_count: 1,
    head_count: 5,
    average_condition_bp: 8_000,
    ...overrides,
  };
}

function depositRow(overrides: Partial<DepositGoodRow> = {}): DepositGoodRow {
  return {
    good: 4,
    code: 'iron',
    name_zh: '铁',
    deposit_count: 1,
    remaining_g: 900n,
    mined_g: 100n,
    ...overrides,
  };
}

function vehicleRow(overrides: Partial<VehicleWorkRow> = {}): VehicleWorkRow {
  return {
    work: 9,
    code: 'cart',
    name_zh: '大车',
    vehicle_count: 1,
    load_g: 30n,
    average_condition_bp: 7_000,
    ...overrides,
  };
}

/**
 * 一件逐件明细（JOB-0119）。group_code 是配对码：默认 3 = 粮仓那件作品，
 * 默认的 locationRow() 里结构分组正是 work 3。
 */
function materialPiece(overrides: Partial<MaterialEntityRow> = {}): MaterialEntityRow {
  return {
    entity_id: 'STRUCTUREAAAAAAAAAAAAAAAAA',
    entity_kind: 'structure',
    entity_kind_name: '建筑',
    label: '谷仓',
    note: '已落成 · 完好度 100.0%',
    group_code: 3,
    ...overrides,
  };
}

function materialView(overrides: Partial<MaterialView> = {}): MaterialView {
  return {
    regions: [regionRow()],
    locations: [locationRow()],
    parcels: [parcelRow()],
    structures: [workRow()],
    fields: [cropRow()],
    herds: [breedRow()],
    deposits: [depositRow()],
    vehicles: [vehicleRow()],
    total_parcel_count: 3,
    total_parcel_area_bp: 10_000n,
    total_structure_count: 2,
    total_built_structure_count: 1,
    total_field_count: 1,
    total_field_area_bp: 4_000n,
    total_herd_count: 1,
    total_head_count: 5,
    total_deposit_count: 1,
    total_deposit_remaining_g: 900n,
    total_deposit_mined_g: 100n,
    total_vehicle_count: 1,
    total_vehicle_load_g: 30n,
    ...overrides,
  };
}

describe('物资页：空态与口径', () => {
  it('没有任何物质实体时说明是空、不是读不出来，并给齐全零合计', () => {
    render(
      <MaterialPanel
        view={materialView({
          regions: [],
          locations: [],
          parcels: [],
          structures: [],
          fields: [],
          herds: [],
          deposits: [],
          vehicles: [],
          total_parcel_count: 0,
          total_parcel_area_bp: 0n,
          total_structure_count: 0,
          total_built_structure_count: 0,
          total_field_count: 0,
          total_field_area_bp: 0n,
          total_herd_count: 0,
          total_head_count: 0,
          total_deposit_count: 0,
          total_deposit_remaining_g: 0n,
          total_deposit_mined_g: 0n,
          total_vehicle_count: 0,
          total_vehicle_load_g: 0n,
        })}
      />,
    );
    const empty = screen.getByTestId('material-empty');
    expect(empty.textContent).toContain('这个世界还没有物质实体');
    expect(empty.textContent).toContain('这是空，不是读不出来');
    expect(empty.textContent).not.toContain('失败');
    expect(empty.textContent).not.toContain('错误');
    // 空态不铺八张零行表，只留合计。
    expect(screen.queryByTestId('material-regions')).toBeNull();
    expect(screen.getByTestId('material-totals')).toBeTruthy();
  });

  it('十三个合计都上屏，且面积按面积份额念', () => {
    render(<MaterialPanel view={materialView()} />);
    const totals = screen.getByTestId('material-totals').textContent ?? '';
    expect(totals).toContain('地块数');
    expect(totals).toContain('地块面积份额合计');
    expect(totals).toContain('100.0%');
    expect(totals).toContain('矿脉剩余（克）');
    expect(totals).toContain('载具载重（克）');
    expect(totals).toContain('已开采（克）');
  });

  it('面积字段是 bigint 时也按百分比念，不落成「未测量」', () => {
    render(<MaterialPanel view={materialView({ total_parcel_area_bp: asWireNumber(10_000) })} />);
    expect(screen.getByTestId('material-totals').textContent).toContain('100.0%');
    expect(screen.getByTestId('material-totals').textContent).not.toContain('未测量');
  });

  it('页面写明面积是份额、本地点分组与全世界明细是两回事', () => {
    render(<MaterialPanel view={materialView()} />);
    const panel = screen.getByTestId('material-panel').textContent ?? '';
    expect(panel).toContain('面积份额');
    expect(panel).toContain('分母是各地点自己的土地');
    expect(panel).toContain('本地点分组');
    expect(panel).toContain('下面六张明细表仍是全世界按种类聚合的');
  });
});

describe('物资页：地区与地点', () => {
  it('按区域给出地块、建筑、田块、畜群、矿脉、载具的计数', () => {
    render(<MaterialPanel view={materialView()} />);
    const row = screen.getByTestId('material-regions-row-0');
    expect(row.textContent).toContain('河谷');
    expect(row.textContent).toContain('3');
    expect(row.textContent).toContain('已建成 1');
    expect(row.textContent).toContain('5 头');
    expect(row.textContent).toContain('900 克');
  });

  it('按地点给出同一套计数，并把所在地点标出来', () => {
    render(<MaterialPanel view={materialView()} />);
    const row = screen.getByTestId('material-locations-row-0');
    expect(row.textContent).toContain('渡口');
    expect(row.textContent).toContain('河谷');
    expect(row.textContent).toContain('已建成 1');
  });

  it('地点行只列这一地点自己的分组，不借用全世界的表', () => {
    render(
      <MaterialPanel
        view={materialView({
          // 全世界的表里另有一种作品，地点行不该跟着它多出来。
          structures: [workRow(), workRow({ work: 9, code: 'mill', name_zh: '磨坊' })],
          locations: [locationRow()],
        })}
      />,
    );
    const row = screen.getByTestId('material-locations-row-0').textContent ?? '';
    expect(row).toContain('建筑 粮仓 2 栋（已建成 1）');
    expect(row).toContain('田块 小麦 1 块');
    expect(row).toContain('畜群 黄牛 1 群（5 头）');
    expect(row).not.toContain('磨坊');
  });

  it('地点分组整段缺席时说宿主没提供，不说这一地点没有', () => {
    render(
      <MaterialPanel
        view={materialView({
          locations: [
            locationRow({
              structure_groups: undefined,
              field_groups: undefined,
              herd_groups: undefined,
            } as unknown as Partial<LocationMaterialRow>),
          ],
        })}
      />,
    );
    const row = screen.getByTestId('material-locations-row-0').textContent ?? '';
    expect(row).toContain('宿主没有提供本地点分组');
    expect(row).not.toContain('这一地点没有建筑、田块与畜群');
  });

  it('三个分组都是空数组时说这一地点没有，而不是没提供', () => {
    render(
      <MaterialPanel
        view={materialView({
          locations: [locationRow({ structure_groups: [], field_groups: [], herd_groups: [] })],
        })}
      />,
    );
    const row = screen.getByTestId('material-locations-row-0').textContent ?? '';
    expect(row).toContain('这一地点没有建筑、田块与畜群');
  });
});

describe('物资页：按 code 分组的明细', () => {
  it('地块用途给中文名与用途码', () => {
    render(<MaterialPanel view={materialView()} />);
    const row = screen.getByTestId('material-parcels-row-0');
    expect(row.textContent).toContain('耕地');
    expect(row.textContent).toContain('用途码 1');
    expect(row.textContent).toContain('40.0%');
  });

  it('认不出的用途码原样显示，不编一个中文名', () => {
    render(
      <MaterialPanel
        view={materialView({ parcels: [parcelRow({ kind_code: 99, kind: 'unknown' })] })}
      />,
    );
    const row = screen.getByTestId('material-parcels-row-0');
    expect(row.textContent).toContain('unknown');
    expect(row.textContent).toContain('用途码 99');
  });

  it('作品种类、作物、品种、矿种、载具各自成表并带中文名', () => {
    render(<MaterialPanel view={materialView()} />);
    expect(screen.getByTestId('material-structures-row-0').textContent).toContain('粮仓');
    expect(screen.getByTestId('material-fields-row-0').textContent).toContain('小麦');
    expect(screen.getByTestId('material-herds-row-0').textContent).toContain('黄牛');
    expect(screen.getByTestId('material-deposits-row-0').textContent).toContain('铁');
    expect(screen.getByTestId('material-vehicles-row-0').textContent).toContain('大车');
  });

  it('目录里查不到的作品照实印 unknown-<id>，不装成有名字', () => {
    render(
      <MaterialPanel
        view={materialView({
          structures: [workRow({ work: 7, code: 'unknown-7', name_zh: '', kind: '' })],
        })}
      />,
    );
    const row = screen.getByTestId('material-structures-row-0');
    expect(row.textContent).toContain('unknown-7');
    expect(row.textContent).not.toContain('未知作品');
  });

  it('平均成长与平均体况的 0% 有专门说明：可能是没样本', () => {
    render(
      <MaterialPanel
        view={materialView({ fields: [cropRow({ average_growth_bp: 0 })], herds: [] })}
      />,
    );
    expect(screen.getByTestId('material-averages-note').textContent).toContain('没有样本');
  });
});
/*
 * 分组行可展开（JOB-0119）。
 *
 * 钉四件事：默认收起且文案与原来一致；展开只列这一组、不串组；再点能收回去；
 * 一个个体都没有的分组不给按钮（点不出东西的按钮比没有按钮更误导）。
 */
describe('物资页：分组行可展开个体（JOB-0119）', () => {
  const withPieces = (pieces: MaterialEntityRow[]): MaterialView =>
    materialView({ locations: [locationRow({ entities: pieces })] });

  it('默认收起：只念汇总文案，不提前列出个体', () => {
    render(<MaterialPanel view={withPieces([materialPiece()])} />);
    const group = screen.getByTestId('material-location-group-structure-3');
    expect(group.textContent).toContain('建筑 粮仓 2 栋（已建成 1）');
    expect(group.textContent).toContain('1 个个体');
    expect(screen.queryByTestId('material-location-group-structure-3-members')).toBeNull();
    expect(group.textContent).not.toContain('谷仓');
  });

  it('展开后列出这一组的个体：label 与 note 各一行，note 外面带括号', () => {
    render(<MaterialPanel view={withPieces([materialPiece()])} />);
    fireEvent.click(screen.getByTestId('material-location-group-structure-3-toggle'));
    const members = screen.getByTestId('material-location-group-structure-3-members');
    expect(members.textContent).toContain('谷仓');
    expect(members.textContent).toContain('（已落成 · 完好度 100.0%）');
  });

  it('note 为空时不印一对空括号', () => {
    render(<MaterialPanel view={withPieces([materialPiece({ note: '' })])} />);
    fireEvent.click(screen.getByTestId('material-location-group-structure-3-toggle'));
    const members = screen.getByTestId('material-location-group-structure-3-members');
    expect(members.textContent).toContain('谷仓');
    expect(members.textContent).not.toContain('（）');
  });

  it('只列这一组的个体，别的组的个体不会串进来', () => {
    render(
      <MaterialPanel
        view={withPieces([
          materialPiece(),
          materialPiece({
            entity_id: 'FIELDAAAAAAAAAAAAAAAAAAAAA',
            entity_kind: 'field',
            entity_kind_name: '田块',
            label: '东坡田',
            note: '',
            group_code: 1,
          }),
        ])}
      />,
    );
    fireEvent.click(screen.getByTestId('material-location-group-structure-3-toggle'));
    const members = screen.getByTestId('material-location-group-structure-3-members');
    expect(members.textContent).toContain('谷仓');
    expect(members.textContent).not.toContain('东坡田');
    expect(screen.queryByTestId('material-location-group-field-1-members')).toBeNull();
  });

  it('再点一次收起，aria-expanded 跟着状态走', () => {
    render(<MaterialPanel view={withPieces([materialPiece()])} />);
    const toggle = screen.getByTestId('material-location-group-structure-3-toggle');
    expect(toggle.getAttribute('aria-expanded')).toBe('false');
    fireEvent.click(toggle);
    expect(toggle.getAttribute('aria-expanded')).toBe('true');
    fireEvent.click(toggle);
    expect(toggle.getAttribute('aria-expanded')).toBe('false');
    expect(screen.queryByTestId('material-location-group-structure-3-members')).toBeNull();
  });

  it('一个个体都没有的分组仍显示汇总，但不渲染按钮', () => {
    render(<MaterialPanel view={withPieces([])} />);
    const group = screen.getByTestId('material-location-group-structure-3');
    expect(group.textContent).toContain('建筑 粮仓 2 栋（已建成 1）');
    expect(screen.queryByTestId('material-location-group-structure-3-toggle')).toBeNull();
  });
});

