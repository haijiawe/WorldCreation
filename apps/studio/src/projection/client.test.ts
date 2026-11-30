/**
 * 投影适配器的契约守卫。
 *
 * 线上参数必须保持冻结的 `{ world_id, view, cursor, limit }`
 * 形状（contract §5.3 规则 1），不带 `world_id` 的请求绝不能到达
 * 传输层，每个 u64 都必须以十进制字符串到达（一旦变成
 * JS number，精度就已经丢了），`next_cursor`/`projection_hash` 必须存在
 * 且可为空（§5.3 规则 5/10），成功的一页必须带 `reset: false`
 * （§5.3 规则 6/7），并且 mock 客户端必须确定性分页，使组件
 * 测试可复现。
 *
 * 行与信封的 fixture 由生成的 DTO 构造
 * （`@worldcreation/contracts`），绝不用手写副本：实体 id 是
 * 贴近真实的 26 字符大写 base32，世界 id 是 32 字符小写十六进制，因此
 * 把 id 误当成数字的测试会在这里失败。
 */
import { invoke } from '@tauri-apps/api/core';
import { ErrorCode } from '@worldcreation/contracts';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import {
  createMockClient,
  createTauriClient,
  LIST_WORLDS_COMMAND,
  PROJECTION_QUERY_COMMAND,
  ProjectionDecodeError,
  ProjectionRequestError,
} from './client';
import type { BeingRow, EventRow, WorldOverviewRow, WorldSummary } from '@worldcreation/contracts';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const invokeMock = vi.mocked(invoke);

/** 32 字符小写十六进制，世界 id 的 wire 格式。 */
const WORLD_ID = '0123456789abcdef0123456789abcdef';
const OTHER_WORLD_ID = 'fedcba9876543210fedcba9876543210';
/** * 26 字符大写 base32，即实体 id 的线上格式。 */
const BEING_A = 'CPTAAAAAAAAAAAAAAAAAAAAAAA';
const BEING_B = 'CPTBBBBBBBBBBBBBBBBBBBBBBB';
const BEING_C = 'CPTCCCCCCCCCCCCCCCCCCCCCCC';
const LOCATION_A = 'LOCAAAAAAAAAAAAAAAAAAAAAAA';
const LOCATION_B = 'LOCBBBBBBBBBBBBBBBBBBBBBBB';
const SUBJECT_A = 'ENTAAAAAAAAAAAAAAAAAAAAAAA';

const OVERVIEW: WorldOverviewRow = {
  world_id: WORLD_ID,
  name: '河谷世界',
  tick: '9007199254740993',
  revision: '9007199254740995',
  being_count: 3,
  alive_count: 2,
  location_count: 4,
  calendar: { year: 3, day_of_year: 41, hour: 7, minute: 5 },
};

const BEINGS: BeingRow[] = [
  {
    being_id: BEING_A,
    name: '阿灰',
    location_id: LOCATION_A,
    location_name: '河湾',
    hunger_bp: 1200,
    energy_bp: 8800,
    alive: true,
    birth: null,
  },
  {
    being_id: BEING_B,
    name: '小满',
    location_id: LOCATION_B,
    location_name: '林间',
    hunger_bp: 4400,
    energy_bp: 6100,
    alive: true,
    birth: null,
  },
  {
    being_id: BEING_C,
    name: '石生',
    location_id: LOCATION_A,
    location_name: '旧营地',
    hunger_bp: 9900,
    energy_bp: 200,
    alive: false,
    birth: null,
  },
];

const EVENTS: EventRow[] = [
  {
    sequence: '41',
    tick: '9007199254740993',
    kind: 'being.contact',
    subject_id: SUBJECT_A,
    place_id: LOCATION_A,
    place_name: '渡口',
    summary: 'being.contact by entity:CPTAAAAAAAAAAAAAAAAAAAAAAA',
  },
];

const WORLDS: WorldSummary[] = [
  { world_id: WORLD_ID, name: '河谷世界', tick: '0', revision: '1' },
  { world_id: OTHER_WORLD_ID, name: '盐原世界', tick: '9007199254740993', revision: '9007199254740995' },
];

/**
 * 一个完整、符合契约形状的 `ProjectionPage` 信封。
 *
 * 默认值即一个合法的首页，因此测试只覆盖它想要
 * 严格校验的那个字段。
 */
function envelope(
  view: 'world_overview' | 'being_list' | 'event_feed',
  rows: unknown[],
  overrides: Record<string, unknown> = {},
): Record<string, unknown> {
  return {
    world_id: WORLD_ID,
    view,
    revision: '7',
    reset: false,
    rows,
    next_cursor: null,
    projection_hash: null,
    ...overrides,
  };
}

beforeEach(() => {
  invokeMock.mockReset();
});

describe('createTauriClient / projection_query', () => {
  it('calls projection_query with the frozen argument shape (world_id included) and decodes the page', async () => {
    invokeMock.mockResolvedValue(
      envelope('world_overview', [OVERVIEW], { next_cursor: 'cursor-1' }),
    );

    const client = createTauriClient();
    const result = await client.queryWorldOverview({ worldId: WORLD_ID, cursor: null, limit: 25 });

    expect(invokeMock).toHaveBeenCalledTimes(1);
    expect(invokeMock).toHaveBeenCalledWith(PROJECTION_QUERY_COMMAND, {
      world_id: WORLD_ID,
      view: 'world_overview',
      cursor: null,
      limit: 25,
    });
    // 每个 u64 都保持为十进制字符串（contract §5.3 规则 3）。
    expect(result.revision).toBe('7');
    expect(result.rows[0]?.tick).toBe('9007199254740993');
    expect(result.rows[0]?.revision).toBe('9007199254740995');
    expect(result.next_cursor).toBe('cursor-1');
    expect(result.projection_hash).toBeNull();
  });

  it('maps each explicit method to its own view, carrying the same world_id', async () => {
    invokeMock.mockResolvedValueOnce(envelope('being_list', []));
    invokeMock.mockResolvedValueOnce(envelope('event_feed', []));
    const client = createTauriClient();

    await client.queryBeings({ worldId: WORLD_ID, cursor: 'c-9', limit: 5 });
    await client.queryEvents({ worldId: WORLD_ID, cursor: null, limit: 50 });

    expect(invokeMock).toHaveBeenNthCalledWith(1, PROJECTION_QUERY_COMMAND, {
      world_id: WORLD_ID,
      view: 'being_list',
      cursor: 'c-9',
      limit: 5,
    });
    expect(invokeMock).toHaveBeenNthCalledWith(2, PROJECTION_QUERY_COMMAND, {
      world_id: WORLD_ID,
      view: 'event_feed',
      cursor: null,
      limit: 50,
    });
  });

  it('sends a null limit when the caller omits it, leaving the default to the backend', async () => {
    invokeMock.mockResolvedValue(envelope('event_feed', []));
    const client = createTauriClient();

    await client.queryEvents({ worldId: WORLD_ID });

    expect(invokeMock).toHaveBeenCalledWith(PROJECTION_QUERY_COMMAND, {
      world_id: WORLD_ID,
      view: 'event_feed',
      cursor: null,
      limit: null,
    });
  });

  it('rejects a request without world_id before it reaches the transport', async () => {
    const client = createTauriClient();

    const failure = client.queryWorldOverview({ worldId: '', cursor: null, limit: 25 });

    await expect(failure).rejects.toBeInstanceOf(ProjectionRequestError);
    await expect(failure).rejects.toMatchObject({ code: ErrorCode.InvalidArgument });
    // 守卫的全部意义：坏请求绝不能发出。
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('rejects a whitespace-only world_id as well', async () => {
    const client = createTauriClient();

    await expect(
      client.queryBeings({ worldId: '   ', cursor: null, limit: 25 }),
    ).rejects.toMatchObject({ name: 'ProjectionRequestError', code: ErrorCode.InvalidArgument });
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('sends the world_id trimmed and verbatim otherwise', async () => {
    invokeMock.mockResolvedValue(envelope('event_feed', []));
    const client = createTauriClient();

    await client.queryEvents({ worldId: ` ${WORLD_ID} `, cursor: null, limit: 5 });

    expect(invokeMock).toHaveBeenCalledWith(PROJECTION_QUERY_COMMAND, {
      world_id: WORLD_ID,
      view: 'event_feed',
      cursor: null,
      limit: 5,
    });
  });

  it('refuses a cursor for world_overview, which is the single-row view', async () => {
    const client = createTauriClient();

    await expect(
      client.queryWorldOverview({ worldId: WORLD_ID, cursor: 'cursor-1', limit: 10 }),
    ).rejects.toBeInstanceOf(ProjectionRequestError);
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('decodes the being and event row shapes with verbatim ids, never numbers', async () => {
    invokeMock.mockResolvedValueOnce(envelope('being_list', BEINGS));
    invokeMock.mockResolvedValueOnce(envelope('event_feed', EVENTS));
    const client = createTauriClient();

    const beings = await client.queryBeings({ worldId: WORLD_ID, limit: 10 });
    const events = await client.queryEvents({ worldId: WORLD_ID, limit: 10 });

    expect(beings.rows).toEqual(BEINGS);
    // 26 字符的 base32 id 原样保留；数值转换会毁掉它们。
    expect(beings.rows[0]?.being_id).toBe(BEING_A);
    expect(beings.rows[0]?.location_id).toBe(LOCATION_A);
    expect(events.rows).toEqual(EVENTS);
    expect(events.rows[0]?.subject_id).toBe(SUBJECT_A);
    expect(events.rows[0]?.sequence).toBe('41');

    // 地点（JOB-0087）：id 原样保留，名字是给人看的；不在这里判定它是地点还是区域。
    expect(events.rows[0]?.place_id).toBe(LOCATION_A);
    expect(events.rows[0]?.place_name).toBe('渡口');
  });

  it('decodes a birth ledger without turning a missing one into a fake person', async () => {
    const birth = {
      birth_day: -11896,
      birth_hour: 3,
      birth_minute: 51,
      sex: 'male' as const,
      father_id: null,
      mother_id: null,
      ancestral_virtue: 0,
      pillars: ['甲子', '乙丑', '丙寅', '丁卯'] as [string, string, string, string],
      element_counts: [2, 2, 2, 1, 1] as [number, number, number, number, number],
      age_days: 12000,
      age_years: 32,
      household_id: 7,
      household_size: 2,
      household: {
        head_id: BEING_A,
        head_name: '阿灰',
        head_age_years: 32,
        member_count: 2,
        alive_count: 2,
        current_location_id: LOCATION_A,
        current_location_name: '河湾',
      },
    };
    invokeMock.mockResolvedValue(
      envelope('being_list', [{ ...BEINGS[0], birth }]),
    );

    const page = await createTauriClient().queryBeings({ worldId: WORLD_ID, limit: 10 });

    expect(page.rows[0]?.birth).toEqual(birth);
    expect(page.rows[0]?.birth?.sex).toBe('male');
    expect(page.rows[0]?.birth?.pillars).toEqual(['甲子', '乙丑', '丙寅', '丁卯']);
    expect(page.rows[0]?.birth?.household?.head_name).toBe('阿灰');
  });

  it('rejects a row that omits birth rather than silently calling it unregistered', async () => {
    const { birth: _birth, ...withoutBirth } = BEINGS[0] ?? {};
    invokeMock.mockResolvedValue(envelope('being_list', [withoutBirth]));

    await expect(
      createTauriClient().queryBeings({ worldId: WORLD_ID, limit: 10 }),
    ).rejects.toThrow(/birth/);
  });

  it('rejects a birth row without household fields instead of showing a fake household', async () => {
    invokeMock.mockResolvedValue(
      envelope('being_list', [
        {
          ...BEINGS[0],
          birth: {
            birth_day: -11896,
            birth_hour: 3,
            birth_minute: 51,
            sex: 'male',
            father_id: null,
            mother_id: null,
            ancestral_virtue: 0,
            pillars: ['甲子', '乙丑', '丙寅', '丁卯'],
            element_counts: [2, 2, 2, 1, 1],
            age_days: 12000,
            age_years: 32,
            household_id: 7,
          },
        },
      ]),
    );

    await expect(
      createTauriClient().queryBeings({ worldId: WORLD_ID, limit: 10 }),
    ).rejects.toThrow(/household_size/);
  });

  it('rejects a birth row with the wrong pillar count instead of rendering a partial chart', async () => {
    invokeMock.mockResolvedValue(
      envelope('being_list', [
        {
          ...BEINGS[0],
          birth: {
            birth_day: -11896,
            birth_hour: 3,
            birth_minute: 51,
            sex: 'male',
            father_id: null,
            mother_id: null,
            ancestral_virtue: 0,
            pillars: ['甲子', '乙丑', '丙寅'],
            element_counts: [2, 2, 2, 1, 1],
            age_days: 12000,
            age_years: 32,
            household_id: 7,
            household_size: 2,
          },
        },
      ]),
    );

    await expect(
      createTauriClient().queryBeings({ worldId: WORLD_ID, limit: 10 }),
    ).rejects.toThrow(/pillars/);
  });

  it('keeps a placeless event placeless instead of inventing a place', async () => {
    invokeMock.mockResolvedValue(
      envelope('event_feed', [{ ...EVENTS[0], place_id: null, place_name: null }]),
    );

    const page = await createTauriClient().queryEvents({ worldId: WORLD_ID, limit: 10 });

    expect(page.rows[0]?.place_id).toBeNull();
    expect(page.rows[0]?.place_name).toBeNull();
  });

  it('rejects a row that omits place_id rather than treating it as placeless', async () => {
    const { place_id: _placeId, ...withoutPlace } = EVENTS[0] ?? {};
    invokeMock.mockResolvedValue(envelope('event_feed', [withoutPlace]));

    await expect(
      createTauriClient().queryEvents({ worldId: WORLD_ID, limit: 10 }),
    ).rejects.toThrow(/place_id/);
  });

  it('rejects a u64 tick that arrived as a number instead of a decimal string', async () => {
    invokeMock.mockResolvedValue(
      // 模拟一个在 2^53 之上已丢失精度的 payload。
      envelope('world_overview', [{ ...OVERVIEW, tick: 9007199254740992 }]),
    );

    const client = createTauriClient();

    await expect(
      client.queryWorldOverview({ worldId: WORLD_ID, cursor: null, limit: 10 }),
    ).rejects.toBeInstanceOf(ProjectionDecodeError);
    await expect(
      client.queryWorldOverview({ worldId: WORLD_ID, cursor: null, limit: 10 }),
    ).rejects.toThrow(/tick/);
  });

  it('rejects an envelope revision that arrived as a number (strict, no coercion)', async () => {
    // 契约决定（§5.3 规则 3）：信封的 `revision` 是 u64 十进制
    // 字符串，如同 wire 上其他每个 u64。此处拒绝数字而不是
    // 把它转成字符串：强制转换会掩盖一个在 2^53 之上已经丢失
    // 精度的发送方，并把它洗成“合法”页面。
    invokeMock.mockResolvedValue(
      envelope('world_overview', [OVERVIEW], { revision: 9007199254740995 }),
    );

    const client = createTauriClient();

    await expect(
      client.queryWorldOverview({ worldId: WORLD_ID, cursor: null, limit: 10 }),
    ).rejects.toBeInstanceOf(ProjectionDecodeError);
    await expect(
      client.queryWorldOverview({ worldId: WORLD_ID, cursor: null, limit: 10 }),
    ).rejects.toThrow(/revision/);
  });

  it('keeps an envelope revision above 2^53 verbatim as a decimal string', async () => {
    invokeMock.mockResolvedValue(envelope('event_feed', [], { revision: '9007199254740995' }));

    const client = createTauriClient();

    const page = await client.queryEvents({ worldId: WORLD_ID, cursor: null, limit: 10 });

    expect(page.revision).toBe('9007199254740995');
    // 守卫：经由 `number` 转换早已改变了该值。
    expect(String(Number(page.revision))).not.toBe(page.revision);
  });

  it('accepts a page whose next_cursor is explicitly null (§5.3 rule 5)', async () => {
    invokeMock.mockResolvedValue(envelope('world_overview', [OVERVIEW], { next_cursor: null }));

    const client = createTauriClient();

    const page = await client.queryWorldOverview({ worldId: WORLD_ID, cursor: null, limit: 10 });

    expect(page.next_cursor).toBeNull();
  });

  it('rejects a page that omits next_cursor instead of serializing it as null (§5.3 rule 5)', async () => {
    // 生成的契约让两个可空字段都是裸 `Option`，没有
    // `skip_serializing_if`，因此“缺失”是契约不匹配，而不是 null 的
    // 别名。这是严格的读法，此处刻意钉住。
    const payload = envelope('world_overview', [OVERVIEW]);
    delete payload['next_cursor'];
    invokeMock.mockResolvedValue(payload);

    const client = createTauriClient();

    await expect(
      client.queryWorldOverview({ worldId: WORLD_ID, cursor: null, limit: 10 }),
    ).rejects.toThrow(/next_cursor/);
  });

  it('rejects a page that omits projection_hash, and decodes a future string hash', async () => {
    const missing = envelope('event_feed', []);
    delete missing['projection_hash'];
    invokeMock.mockResolvedValueOnce(missing);
    invokeMock.mockResolvedValueOnce(envelope('event_feed', [], { projection_hash: 'sha256:abc' }));

    const client = createTauriClient();

    await expect(client.queryEvents({ worldId: WORLD_ID, limit: 10 })).rejects.toThrow(
      /projection_hash/,
    );
    // 规则 10 说本批次中该字段恒为 null；现在就接受字符串
    // 意味着指纹可在不改写客户端的情况下落地。
    await expect(client.queryEvents({ worldId: WORLD_ID, limit: 10 })).resolves.toMatchObject({
      projection_hash: 'sha256:abc',
    });
  });

  it('rejects a successful page that claims reset: true (§5.3 rules 6/7)', async () => {
    // 重置页是在 STALE_REVISION 错误的 details.page 中送达的，而不是
    // 作为成功的信封，因此在这里接受它会信任一个与
    // 契约相矛盾的页面。
    invokeMock.mockResolvedValue(envelope('event_feed', EVENTS, { reset: true }));

    const client = createTauriClient();

    await expect(client.queryEvents({ worldId: WORLD_ID, limit: 10 })).rejects.toThrow(/reset/);
  });

  it('rejects a page whose envelope names a different view than the one requested', async () => {
    invokeMock.mockResolvedValue(envelope('event_feed', EVENTS));

    const client = createTauriClient();

    // being_list 解析器不得解码 event_feed 页面。
    await expect(client.queryBeings({ worldId: WORLD_ID, limit: 10 })).rejects.toThrow(/view/);
  });

  it('rejects a page whose world_id differs from the requested world (§5.3 rule 1)', async () => {
    invokeMock.mockResolvedValue(envelope('event_feed', [], { world_id: OTHER_WORLD_ID }));

    const client = createTauriClient();

    await expect(client.queryEvents({ worldId: WORLD_ID, limit: 10 })).rejects.toBeInstanceOf(
      ProjectionDecodeError,
    );
    await expect(client.queryEvents({ worldId: WORLD_ID, limit: 10 })).rejects.toThrow(
      /world_id/,
    );
  });

  it('rejects a world_overview page carrying more than one row (§5.3 rule 4)', async () => {
    invokeMock.mockResolvedValue(envelope('world_overview', [OVERVIEW, OVERVIEW]));

    const client = createTauriClient();

    await expect(
      client.queryWorldOverview({ worldId: WORLD_ID, limit: 10 }),
    ).rejects.toThrow(/at most one row/);
  });

  it('rejects an empty id instead of rendering a blank entity', async () => {
    invokeMock.mockResolvedValue(
      envelope('being_list', [{ ...BEINGS[0], being_id: '' }]),
    );

    const client = createTauriClient();

    await expect(client.queryBeings({ worldId: WORLD_ID, limit: 10 })).rejects.toThrow(
      /being_id/,
    );
  });

  it('rejects a page whose rows field is not an array', async () => {
    invokeMock.mockResolvedValue(envelope('event_feed', [], { rows: null }));

    const client = createTauriClient();

    await expect(client.queryEvents({ worldId: WORLD_ID, limit: 10 })).rejects.toBeInstanceOf(
      ProjectionDecodeError,
    );
  });
});

describe('createTauriClient / list_worlds', () => {
  it('calls list_worlds with no arguments and decodes the world summaries', async () => {
    invokeMock.mockResolvedValue(WORLDS);

    const client = createTauriClient();
    const worlds = await client.listWorlds();

    expect(invokeMock).toHaveBeenCalledWith(LIST_WORLDS_COMMAND);
    expect(worlds).toEqual(WORLDS);
    // u64 字段保持十进制字符串，绝不是数字。
    expect(worlds[1]?.tick).toBe('9007199254740993');
    expect(worlds[1]?.revision).toBe('9007199254740995');
  });

  it('returns an empty list without inventing a world', async () => {
    invokeMock.mockResolvedValue([]);

    const client = createTauriClient();

    await expect(client.listWorlds()).resolves.toEqual([]);
  });

  it('rejects a list_worlds payload that is not an array', async () => {
    invokeMock.mockResolvedValue({ worlds: WORLDS });

    const client = createTauriClient();

    await expect(client.listWorlds()).rejects.toBeInstanceOf(ProjectionDecodeError);
  });

  it('rejects a world summary whose revision arrived as a number', async () => {
    invokeMock.mockResolvedValue([{ ...WORLDS[0], revision: 1 }]);

    const client = createTauriClient();

    await expect(client.listWorlds()).rejects.toThrow(/revision/);
  });

  it('rejects a world summary with a blank world_id', async () => {
    invokeMock.mockResolvedValue([{ ...WORLDS[0], world_id: '  ' }]);

    const client = createTauriClient();

    await expect(client.listWorlds()).rejects.toThrow(/world_id/);
  });
});

describe('createMockClient', () => {
  it('pages deterministically and returns an opaque cursor for the next page', async () => {
    const client = createMockClient({ beings: BEINGS, pageSize: 2, revision: '3' });

    const first = await client.queryBeings({ worldId: WORLD_ID, cursor: null, limit: 10 });
    expect(first.rows.map((row) => row.being_id)).toEqual([BEING_A, BEING_B]);
    expect(first.next_cursor).toBe('2');
    expect(first.reset).toBe(false);
    expect(first.revision).toBe('3');
    expect(first.projection_hash).toBeNull();

    const second = await client.queryBeings({ worldId: WORLD_ID, cursor: '2', limit: 10 });
    expect(second.rows.map((row) => row.being_id)).toEqual([BEING_C]);
    expect(second.next_cursor).toBeNull();
  });

  it('returns an empty page (not null) for a view with no data', async () => {
    const client = createMockClient();

    const page = await client.queryEvents({ worldId: WORLD_ID, cursor: null, limit: 10 });

    expect(page.rows).toEqual([]);
    expect(page.next_cursor).toBeNull();
    expect(page.reset).toBe(false);
  });

  it('clamps world_overview to its single row and never offers a cursor', async () => {
    const client = createMockClient({ overview: [OVERVIEW, OVERVIEW] });

    const page = await client.queryWorldOverview({ worldId: WORLD_ID, limit: 10 });

    expect(page.rows).toHaveLength(1);
    expect(page.rows[0]?.world_id).toBe(WORLD_ID);
    expect(page.next_cursor).toBeNull();
  });

  it('scopes every page it serves to the requested world_id', async () => {
    const client = createMockClient();

    const page = await client.queryEvents({ worldId: OTHER_WORLD_ID, limit: 10 });

    expect(page.world_id).toBe(OTHER_WORLD_ID);
  });

  it('lists no worlds unless the test declared some', async () => {
    await expect(createMockClient().listWorlds()).resolves.toEqual([]);
    await expect(createMockClient({ worlds: WORLDS }).listWorlds()).resolves.toEqual(WORLDS);
  });

  it('hands out a copy of the world list so a caller cannot mutate the fixture', async () => {
    const client = createMockClient({ worlds: WORLDS });

    const listed = await client.listWorlds();
    listed.push({ world_id: OTHER_WORLD_ID, name: '伪造', tick: '0', revision: '0' });

    await expect(client.listWorlds()).resolves.toHaveLength(WORLDS.length);
  });

  it('enforces the same world_id guard as the real transport', async () => {
    const client = createMockClient({ beings: BEINGS });

    await expect(
      client.queryBeings({ worldId: '', cursor: null, limit: 10 }),
    ).rejects.toBeInstanceOf(ProjectionRequestError);
  });
});