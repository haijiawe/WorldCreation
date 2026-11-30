/**
 * `state/client.ts` 的传输层测试。
 *
 * 重点不是「能拿到数据」，而是**六类解码校验各自会抛**：响应不是对象、封套 layer 与请求
 * 不一致、body 不是对象、每层必需键缺失或类型不对、tick 不是十进制字符串、worldId 取自
 * snake_case 的 `world_id`。缺少任何一条，都可能把别的层 / 别的世界的数据画到当前页签下。
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

import { invoke } from '@tauri-apps/api/core';
import { ErrorCode } from '@worldcreation/contracts';
import type {
  CivilizationView,
  EcologyView,
  EconomyView,
  GeographyView,
  MaterialView,
} from '@worldcreation/contracts';

import {
  STATE_LAYERS,
  STATE_LAYER_LABELS,
  STATE_VIEW_COMMAND,
  StateViewDecodeError,
  StateViewError,
  createStubStateViewClient,
  createTauriStateViewClient,
  decodeStateViewAnswer,
  formatQuantity,
} from './client';

const invokeMock = vi.mocked(invoke);

const WORLD = 'w-1';

/*
 * 下面四份 fixture 末尾都带一次 `as unknown as`：生成物把 i64 写成 `bigint`，但宿主
 * serde 发的是 JSON number，运行时拿到的是 number。测试要测的是真实运行时形状，所以
 * 断言压在整份字面量的末尾，而不是把每个数字都写成 BigInt(…)——那样反而测不到
 * 「number 也能通过解码」这件最要紧的事。
 */

function geographyBody(): GeographyView {
  return {
    regions: [],
    locations: [],
    cities: [],
    grid_columns: 4,
    grid_rows: 3,
    total_food_capacity_g: 1000,
    total_food_stock_g: 250,
  } as unknown as GeographyView;
}

function economyBody(): EconomyView {
  return {
    treasury: 7,
    money_supply: 12,
    purse_count: 1,
    purses: [],
    markets: [],
    total_grain_stock_g: 30,
    total_meal_stock_g: 5,
  } as unknown as EconomyView;
}

function ecologyBody(): EcologyView {
  return {
    species_count: 0,
    species: [],
    total_biomass_g: 0,
    biomass_by_trophic: [],
  } as unknown as EcologyView;
}

function civilizationBody(): CivilizationView {
  return {
    stage: 'band',
    stage_since_tick: '0',
    stage_ordinal: 0,
    discovered: [],
    next_tech: null,
    population: 0,
  } as unknown as CivilizationView;
}

/**
 * 物质层的空世界：八个数组全空、十三个合计全 0。
 *
 * 这不是「读不出来」，而是「还没有实体」——解码器必须接受它，物资页才有空态可画。
 */
function materialBody(): MaterialView {
  return {
    regions: [],
    locations: [],
    parcels: [],
    structures: [],
    fields: [],
    herds: [],
    deposits: [],
    vehicles: [],
    total_parcel_count: 0,
    total_parcel_area_bp: 0,
    total_structure_count: 0,
    total_built_structure_count: 0,
    total_field_count: 0,
    total_field_area_bp: 0,
    total_herd_count: 0,
    total_head_count: 0,
    total_deposit_count: 0,
    total_deposit_remaining_g: 0,
    total_deposit_mined_g: 0,
    total_vehicle_count: 0,
    total_vehicle_load_g: 0,
  } as unknown as MaterialView;
}


/**
 * 物质层的「有实体」载荷（JOB-0119）：一条区域、一条地点、一件建筑、一块田、一条器物。
 *
 * 它同时是下面几条缺字段用例的底板：先确认整份齐全的载荷能解出来，再逐条抠掉一个
 * 字段，才说明失败是那个字段造成的，而不是 fixture 本身不成立。
 */
function materialWithRows(): Record<string, unknown> {
  const tally = {
    parcel_count: 1,
    parcel_area_bp: 4000,
    structure_count: 1,
    built_structure_count: 1,
    field_count: 1,
    field_area_bp: 4000,
    herd_count: 0,
    head_count: 0,
    deposit_count: 0,
    deposit_remaining_g: 0,
    vehicle_count: 0,
    vehicle_load_g: 0,
  };
  const work = {
    work: 3,
    code: 'granary',
    name_zh: '粮仓',
    kind: 'building',
    structure_count: 1,
    built_count: 1,
    building_count: 0,
  };
  const crop = {
    crop: 1,
    code: 'wheat',
    name_zh: '小麦',
    field_count: 1,
    area_bp: 4000,
    average_growth_bp: 6500,
    harvests_total: 3,
  };
  return {
    regions: [{ region: 'r-1', region_name: '开封', location_count: 1, ...tally }],
    locations: [
      {
        location: 'l-1',
        location_name: '开封城',
        region: 'r-1',
        region_name: '开封',
        ...tally,
        structure_groups: [work],
        field_groups: [crop],
        herd_groups: [],
        entities: [
          {
            entity_id: 'STRUCTUREX',
            entity_kind: 'structure',
            entity_kind_name: '建筑',
            label: '粮仓',
            note: '已落成 · 完好度 100.0%',
            group_code: 3,
          },
        ],
      },
    ],
    parcels: [{ kind_code: 1, kind: 'arable', parcel_count: 1, area_bp: 4000 }],
    structures: [work],
    fields: [crop],
    herds: [],
    deposits: [],
    vehicles: [],
    total_parcel_count: 1,
    total_parcel_area_bp: 4000,
    total_structure_count: 1,
    total_built_structure_count: 1,
    total_field_count: 1,
    total_field_area_bp: 4000,
    total_herd_count: 0,
    total_head_count: 0,
    total_deposit_count: 0,
    total_deposit_remaining_g: 0,
    total_deposit_mined_g: 0,
    total_vehicle_count: 0,
    total_vehicle_load_g: 0,
  };
}
function envelope(layer: string, view: unknown, overrides: Record<string, unknown> = {}) {
  // revision 是封套的一部分（JOB-0122 的版本戳）：解码器会像校验 tick 一样校验它，
  // 所以默认值要让绝大多数用例只管 body。
  return { layer, world_id: WORLD, tick: '42', revision: '3', view, ...overrides };
}

beforeEach(() => {
  invokeMock.mockReset();
});

describe('冻结面', () => {
  it('命令名与五层顺序是契约的一部分', () => {
    expect(STATE_VIEW_COMMAND).toBe('world_state_view');
    expect([...STATE_LAYERS]).toEqual([
      'geography',
      'economy',
      'ecology',
      'civilization',
      'material',
    ]);
  });

  it('每层都有中文页签名', () => {
    expect(STATE_LAYER_LABELS).toEqual({
      geography: '地理',
      economy: '经济',
      ecology: '生态',
      civilization: '文明',
      material: '物质',
    });
  });

  it('formatQuantity 只做字面量转换，number 与 bigint 都不做算术', () => {
    expect(formatQuantity(0)).toBe('0');
    expect(formatQuantity(-12)).toBe('-12');
    expect(formatQuantity(1_000_000_000_000)).toBe('1000000000000');
    expect(formatQuantity(BigInt('9007199254740993'))).toBe('9007199254740993');
  });
});

describe('请求形状', () => {
  it('发 snake_case 的 world_id 与 layer，不发 camelCase', async () => {
    invokeMock.mockResolvedValue(envelope('economy', economyBody()));

    await createTauriStateViewClient().view('economy', { worldId: WORLD });

    expect(invokeMock).toHaveBeenCalledTimes(1);
    const [command, request] = invokeMock.mock.calls[0] as [string, Record<string, unknown>];
    expect(command).toBe(STATE_VIEW_COMMAND);
    expect(request).toEqual({ world_id: WORLD, layer: 'economy' });
    expect(Object.keys(request).sort()).toEqual(['layer', 'world_id']);
    expect(request).not.toHaveProperty('worldId');
  });

  it('world_id 前后的空白会被去掉，免得宿主把它当成另一个世界', async () => {
    invokeMock.mockResolvedValue(envelope('geography', geographyBody()));

    await createTauriStateViewClient().view('geography', { worldId: '  w-1  ' });

    expect(invokeMock).toHaveBeenCalledWith(STATE_VIEW_COMMAND, {
      world_id: WORLD,
      layer: 'geography',
    });
  });

  it('空 worldId 本地就拒绝：不复用当前世界、也不发请求', async () => {
    const client = createTauriStateViewClient();

    await expect(client.view('geography', { worldId: '' })).rejects.toBeInstanceOf(StateViewError);
    await expect(client.view('geography', {})).rejects.toMatchObject({
      code: ErrorCode.InvalidArgument,
      reason: 'missing world_id; the request must name the world to project',
    });
    await expect(client.view('geography', { worldId: '   ' })).rejects.toBeInstanceOf(
      StateViewError,
    );
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('未知层名在本地就被标成 unknown-layer，不浪费一次 IPC', async () => {
    const client = createTauriStateViewClient();

    await expect(
      // @ts-expect-error 故意传一个不在联合类型里的层名
      client.view('weather', { worldId: WORLD }),
    ).rejects.toMatchObject({
      code: ErrorCode.InvalidArgument,
      reason: 'unknown-layer: "weather"',
    });
    expect(invokeMock).not.toHaveBeenCalled();
  });
});

describe('解码校验 1：响应不是对象', () => {
  it('null 响应抛 StateViewDecodeError', async () => {
    invokeMock.mockResolvedValue(null);
    await expect(createTauriStateViewClient().view('geography', { worldId: WORLD })).rejects.toBeInstanceOf(
      StateViewDecodeError,
    );
  });

  it('字符串与数组响应都抛 StateViewDecodeError', async () => {
    const client = createTauriStateViewClient();

    invokeMock.mockResolvedValue('nope');
    await expect(client.view('geography', { worldId: WORLD })).rejects.toThrow(/对象/);

    invokeMock.mockResolvedValue([envelope('geography', geographyBody())]);
    await expect(client.view('geography', { worldId: WORLD })).rejects.toBeInstanceOf(
      StateViewDecodeError,
    );
  });
});

describe('解码校验 2：封套 layer 与请求的层不一致', () => {
  it('请求经济却回了地理：直接抛（untagged body 无法自证是哪一层）', async () => {
    invokeMock.mockResolvedValue(envelope('geography', geographyBody()));

    await expect(createTauriStateViewClient().view('economy', { worldId: WORLD })).rejects.toThrow(
      /layer/,
    );
  });

  it('layer 不是四个层名之一也抛', async () => {
    invokeMock.mockResolvedValue(envelope('weather', geographyBody()));

    await expect(
      createTauriStateViewClient().view('geography', { worldId: WORLD }),
    ).rejects.toBeInstanceOf(StateViewDecodeError);
  });
});

describe('解码校验 3：view 不是对象', () => {
  it('view 为 null 抛', async () => {
    invokeMock.mockResolvedValue(envelope('geography', null));
    await expect(
      createTauriStateViewClient().view('geography', { worldId: WORLD }),
    ).rejects.toThrow(/view/);
  });

  it('view 是数组或字符串也抛', async () => {
    const client = createTauriStateViewClient();

    invokeMock.mockResolvedValue(envelope('economy', []));
    await expect(client.view('economy', { worldId: WORLD })).rejects.toBeInstanceOf(
      StateViewDecodeError,
    );

    invokeMock.mockResolvedValue(envelope('economy', 'treasury'));
    await expect(client.view('economy', { worldId: WORLD })).rejects.toBeInstanceOf(
      StateViewDecodeError,
    );
  });
});

describe('解码校验 4：按层校验必需键与类型', () => {
  it('geography 缺 regions 抛', async () => {
    const body = geographyBody() as unknown as Record<string, unknown>;
    delete body.regions;
    invokeMock.mockResolvedValue(envelope('geography', body));

    await expect(
      createTauriStateViewClient().view('geography', { worldId: WORLD }),
    ).rejects.toThrow(/regions/);
  });

  it('geography 的 grid_columns 不是非负整数抛', async () => {
    invokeMock.mockResolvedValue(
      envelope('geography', { ...geographyBody(), grid_columns: '4' }),
    );

    await expect(
      createTauriStateViewClient().view('geography', { worldId: WORLD }),
    ).rejects.toThrow(/grid_columns/);
  });

  it('economy 缺 treasury 抛', async () => {
    const body = economyBody() as unknown as Record<string, unknown>;
    delete body.treasury;
    invokeMock.mockResolvedValue(envelope('economy', body));

    await expect(
      createTauriStateViewClient().view('economy', { worldId: WORLD }),
    ).rejects.toThrow(/treasury/);
  });

  it('economy 的 purses 不是数组抛', async () => {
    invokeMock.mockResolvedValue(envelope('economy', { ...economyBody(), purses: {} }));

    await expect(createTauriStateViewClient().view('economy', { worldId: WORLD })).rejects.toThrow(
      /purses/,
    );
  });

  it('ecology 缺 biomass_by_trophic 抛', async () => {
    const body = ecologyBody() as unknown as Record<string, unknown>;
    delete body.biomass_by_trophic;
    invokeMock.mockResolvedValue(envelope('ecology', body));

    await expect(createTauriStateViewClient().view('ecology', { worldId: WORLD })).rejects.toThrow(
      /biomass_by_trophic/,
    );
  });

  it('civilization 的 stage 不是字符串抛', async () => {
    invokeMock.mockResolvedValue(envelope('civilization', { ...civilizationBody(), stage: 3 }));

    await expect(
      createTauriStateViewClient().view('civilization', { worldId: WORLD }),
    ).rejects.toThrow(/stage/);
  });

  it('civilization 的 next_tech 既不是 null 也不是对象时抛', async () => {
    invokeMock.mockResolvedValue(
      envelope('civilization', { ...civilizationBody(), next_tech: 'writing' }),
    );

    await expect(
      createTauriStateViewClient().view('civilization', { worldId: WORLD }),
    ).rejects.toThrow(/next_tech/);
  });

  it('civilization 的 next_tech 允许是对象（下一项科技存在时）', async () => {
    const nextTech = {
      tech: 'writing',
      ordinal: 1,
      population_requirement: 10,
      population_now: 12,
      contact_ok: true,
      blocked_by: null,
    };
    invokeMock.mockResolvedValue(
      envelope('civilization', { ...civilizationBody(), next_tech: nextTech }),
    );

    const answer = await createTauriStateViewClient().view('civilization', { worldId: WORLD });
    expect(answer.view.next_tech).toEqual(nextTech);
  });
});


describe('解码校验 7：物质层逐行核对字段（JOB-0119）', () => {
  it('一行齐全的物质载荷整份解出来，行字段原样保留', async () => {
    invokeMock.mockResolvedValue(envelope('material', materialWithRows()));

    const answer = await createTauriStateViewClient().view('material', { worldId: WORLD });
    expect(answer.view.locations).toHaveLength(1);
    // 分组数组与器物行是下钻的依据，解出来必须一字不差。
    expect(answer.view.locations[0].structure_groups[0].work).toBe(3);
    expect(answer.view.locations[0].entities[0].group_code).toBe(3);
  });

  it('地点行缺 structure_groups 抛，错误信息点明这张表这一行', async () => {
    const body = materialWithRows();
    const locations = body.locations as Record<string, unknown>[];
    delete locations[0].structure_groups;
    invokeMock.mockResolvedValue(envelope('material', body));

    // 缺数组时界面会安静地念成「这一地点没有建筑」，所以必须当场抛。
    await expect(
      createTauriStateViewClient().view('material', { worldId: WORLD }),
    ).rejects.toThrow(/world_state_view\.view\(material\)\.locations\[0\]\.structure_groups/);
  });

  it('器物行的 group_code 不是 number 抛', async () => {
    const body = materialWithRows();
    const locations = body.locations as Record<string, unknown>[];
    const entities = locations[0].entities as Record<string, unknown>[];
    entities[0].group_code = '3';
    invokeMock.mockResolvedValue(envelope('material', body));

    // 字符串 '3' 与数字 3 不相等，放过去会让「展开这一组」永远看不见任何个体。
    await expect(
      createTauriStateViewClient().view('material', { worldId: WORLD }),
    ).rejects.toThrow(/entities\[0\]\.group_code/);
  });

  it('空世界照样通过：没有行就没有行内断言', async () => {
    invokeMock.mockResolvedValue(envelope('material', materialBody()));

    const answer = await createTauriStateViewClient().view('material', { worldId: WORLD });
    expect(answer.view.locations).toEqual([]);
    expect(answer.view.total_parcel_count).toBe(0);
  });

  it('别的层不做行内核对：地理层的行原样放行', async () => {
    // 严格校验只对物质层生效，这条用例把「只改了物质层」钉在测试里。
    invokeMock.mockResolvedValue(
      envelope('geography', { ...geographyBody(), regions: [{ anything: 'goes' }] }),
    );

    await expect(
      createTauriStateViewClient().view('geography', { worldId: WORLD }),
    ).resolves.toBeTruthy();
  });
});
describe('解码校验 5：tick 必须是十进制字符串', () => {
  it('缺少 tick 抛', async () => {
    invokeMock.mockResolvedValue(envelope('geography', geographyBody(), { tick: undefined } as never));

    await expect(
      createTauriStateViewClient().view('geography', { worldId: WORLD }),
    ).rejects.toThrow(/tick/);
  });

  it('tick 是 number 而不是字符串时抛（不做隐式转换）', async () => {
    invokeMock.mockResolvedValue(envelope('geography', geographyBody(), { tick: 42 }));

    await expect(
      createTauriStateViewClient().view('geography', { worldId: WORLD }),
    ).rejects.toThrow(/十进制字符串/);
  });

  it('tick 带符号或小数点时抛', async () => {
    const client = createTauriStateViewClient();

    for (const tick of ['-1', '1.5', '1e9', '0x10', '']) {
      invokeMock.mockResolvedValue(envelope('geography', geographyBody(), { tick }));
      await expect(client.view('geography', { worldId: WORLD })).rejects.toBeInstanceOf(
        StateViewDecodeError,
      );
    }
  });

  it('超过 2^53 的 tick 仍然按字符串原样保留', async () => {
    invokeMock.mockResolvedValue(
      envelope('geography', geographyBody(), { tick: '18446744073709551615' }),
    );

    const answer = await createTauriStateViewClient().view('geography', { worldId: WORLD });
    expect(answer.tick).toBe('18446744073709551615');
  });
});

describe('解码校验 6：worldId 取自 snake_case 的 world_id', () => {
  it('成功时 worldId / tick / layer / view 都按契约回填', async () => {
    const body = economyBody();
    invokeMock.mockResolvedValue(envelope('economy', body));

    const answer = await createTauriStateViewClient().view('economy', { worldId: WORLD });

    expect(answer.layer).toBe('economy');
    expect(answer.worldId).toBe(WORLD);
    expect(answer.tick).toBe('42');
    expect(answer.view).toEqual(body);
  });

  it('缺 world_id 抛', async () => {
    invokeMock.mockResolvedValue(envelope('economy', economyBody(), { world_id: undefined } as never));

    await expect(
      createTauriStateViewClient().view('economy', { worldId: WORLD }),
    ).rejects.toThrow(/world_id/);
  });

  it('world_id 与请求的世界不一致时抛（防止串世界）', async () => {
    invokeMock.mockResolvedValue(envelope('economy', economyBody(), { world_id: 'w-2' }));

    await expect(
      createTauriStateViewClient().view('economy', { worldId: WORLD }),
    ).rejects.toThrow(/world_id/);
  });
});

describe('数量字段：运行时是 number，契约写的是 bigint', () => {
  it('number 原样透传', async () => {
    invokeMock.mockResolvedValue(envelope('economy', economyBody()));

    const answer = await createTauriStateViewClient().view('economy', { worldId: WORLD });
    expect(answer.view.treasury).toBe(7);
    expect(typeof answer.view.treasury).toBe('number');
  });

  it('bigint 也接受，且不被归一化', async () => {
    invokeMock.mockResolvedValue(
      envelope('economy', { ...economyBody(), treasury: BigInt('9007199254740993') }),
    );

    const answer = await createTauriStateViewClient().view('economy', { worldId: WORLD });
    expect(answer.view.treasury).toBe(BigInt('9007199254740993'));
    expect(typeof answer.view.treasury).toBe('bigint');
    expect(formatQuantity(answer.view.treasury as number | bigint)).toBe('9007199254740993');
  });

  it('不是数字的数量抛（字符串 "7" 不算数量）', async () => {
    invokeMock.mockResolvedValue(envelope('economy', { ...economyBody(), treasury: '7' }));

    await expect(createTauriStateViewClient().view('economy', { worldId: WORLD })).rejects.toThrow(
      /treasury/,
    );
  });
});

describe('decodeStateViewAnswer 单独可用', () => {
  it('五层都能各自解出一份 body', () => {
    expect(
      decodeStateViewAnswer(envelope('geography', geographyBody()), {
        world_id: WORLD,
        layer: 'geography',
      }).view,
    ).toEqual(geographyBody());
    expect(
      decodeStateViewAnswer(envelope('economy', economyBody()), {
        world_id: WORLD,
        layer: 'economy',
      }).view,
    ).toEqual(economyBody());
    expect(
      decodeStateViewAnswer(envelope('ecology', ecologyBody()), {
        world_id: WORLD,
        layer: 'ecology',
      }).view,
    ).toEqual(ecologyBody());
    expect(
      decodeStateViewAnswer(envelope('civilization', civilizationBody()), {
        world_id: WORLD,
        layer: 'civilization',
      }).view,
    ).toEqual(civilizationBody());
    expect(
      decodeStateViewAnswer(envelope('material', materialBody()), {
        world_id: WORLD,
        layer: 'material',
      }).view,
    ).toEqual(materialBody());
  });
});

describe('stub 客户端', () => {
  it('没有 fixture 时给出自洽的空世界', async () => {
    const client = createStubStateViewClient();

    const economy = await client.view('economy', { worldId: WORLD });
    expect(economy.view.purses).toEqual([]);
    expect(economy.view.markets).toEqual([]);
    expect(economy.view.purse_count).toBe(economy.view.purses.length);
    // 空世界的自洽性：money_supply = treasury + Σ purses。跨线的数量可能是 number 也可能是
    // bigint，所以先逐个 Number() 再相加（这里量级是 0，远小于 2^53）。
    const purseTotal = economy.view.purses.reduce((sum, purse) => sum + Number(purse.money), 0);
    expect(Number(economy.view.money_supply)).toBe(Number(economy.view.treasury) + purseTotal);
    expect(economy.tick).toBe('0');

    const civilization = await client.view('civilization', { worldId: WORLD });
    expect(typeof civilization.view.stage).toBe('string');
    expect(civilization.view.stage_since_tick).toBe('0');
    expect(civilization.view.discovered).toEqual([]);
    expect(civilization.view.next_tech).toBeNull();

    const geography = await client.view('geography', { worldId: WORLD });
    expect(geography.view.regions).toEqual([]);
    expect(geography.view.locations).toEqual([]);

    const ecology = await client.view('ecology', { worldId: WORLD });
    expect(ecology.view.species).toEqual([]);
    expect(ecology.view.biomass_by_trophic).toEqual([]);
    expect(ecology.view.species_count).toBe(ecology.view.species.length);
  });

  it('answers 里的 body 原样返回', async () => {
    const body = { ...economyBody(), treasury: 99, money_supply: 99 };
    const client = createStubStateViewClient({ answers: { economy: body } });

    const answer = await client.view('economy', { worldId: WORLD });
    expect(answer.view).toBe(body);
    expect(answer.worldId).toBe(WORLD);
    expect(answer.layer).toBe('economy');
  });

  it('answers 里可以放带 tick 的完整答案 fixture', async () => {
    const client = createStubStateViewClient({
      answers: { geography: { view: geographyBody(), tick: '1234' } },
    });

    const answer = await client.view('geography', { worldId: WORLD });
    expect(answer.tick).toBe('1234');
    expect(answer.view).toEqual(geographyBody());
  });

  it('onView 记录每一次请求（层 + 世界）', async () => {
    const seen: Array<[string, string | undefined]> = [];
    const client = createStubStateViewClient({ onView: (layer, worldId) => seen.push([layer, worldId]) });

    await client.view('ecology', { worldId: WORLD });
    await client.view('geography', { worldId: 'w-2' });

    expect(seen).toEqual([
      ['ecology', WORLD],
      ['geography', 'w-2'],
    ]);
  });

  it('data.error 原样抛出，交给错误层分类', async () => {
    const failure = { code: ErrorCode.Backpressure, message: 'busy' };
    const client = createStubStateViewClient({ error: failure });

    await expect(client.view('economy', { worldId: WORLD })).rejects.toBe(failure);
  });

  it('stub 也拒绝空 worldId（与真客户端同一条路径）', async () => {
    const client = createStubStateViewClient();

    await expect(client.view('economy', { worldId: '' })).rejects.toMatchObject({
      code: ErrorCode.InvalidArgument,
      reason: 'missing world_id; the request must name the world to project',
    });
  });
});

/**
 * 版本戳（JOB-0122）。
 *
 * 版本戳不是新命令：真客户端用既有的 `projection_query` + `world_overview` 读。
 * 这一组钉住两件事——**读的是那条单行投影**（不是整层），以及**桩传输只有在显式给了
 * 读数时才「有」版本戳**（否则自动刷新会在老测试里凭空开始轮询）。
 */
describe('版本戳读数（StateStamp）', () => {
  /** `world_overview` 的封套；版本戳只看 world_id 与 revision，所以 rows 留空。 */
  function overviewPage(revision = '7', worldId = WORLD) {
    return {
      world_id: worldId,
      view: 'world_overview',
      revision,
      reset: false,
      rows: [],
      next_cursor: null,
      projection_hash: null,
    };
  }

  it('真客户端的 stamp 读 world_overview 单行投影，不读整层', async () => {
    invokeMock.mockResolvedValue(overviewPage('7'));

    const stamp = await createTauriStateViewClient().stamp?.(WORLD);

    expect(invokeMock).toHaveBeenCalledTimes(1);
    const [command, request] = invokeMock.mock.calls[0] as [string, Record<string, unknown>];
    // 走的是现成的投影命令，没有为版本戳新开一条通道。
    expect(command).toBe('projection_query');
    expect(request).toEqual({ world_id: WORLD, view: 'world_overview', cursor: null, limit: 1 });
    expect(stamp).toEqual({ worldId: WORLD, revision: '7' });
  });

  it('桩传输只有显式给了 stamp 才带版本戳（否则面板不会轮询）', async () => {
    const bare = createStubStateViewClient();
    expect(bare.stamp).toBeUndefined();

    const seen: string[] = [];
    const stamped = createStubStateViewClient({
      stamp: (worldId) => ({ worldId, revision: '9' }),
      onStamp: (worldId) => seen.push(worldId),
    });
    expect(await stamped.stamp?.(WORLD)).toEqual({ worldId: WORLD, revision: '9' });
    expect(seen).toEqual([WORLD]);
  });
});
