/**
 * `state/StateViewPanel.tsx` 的行为测试。
 *
 * 这一族最容易出的三个错都在这里钉住：**一次只请求当前层**（四个 body 形状不同，
 * 预取等于读四份）、**读过的层切回来不再请求**、**晚到的响应必须丢弃**（否则先点地理
 * 再点经济，地理的 body 会盖住经济页签）。
 */
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import type {
  CivilizationView,
  EcologyView,
  EconomyView,
  GeographyView,
  MaterialView,
} from '@worldcreation/contracts';

import {
  createStubStateViewClient,
  type StateLayer,
  type StateStamp,
  type StateViewAnswer,
  type StateViewClient,
} from './client';
import { STAMP_POLL_INTERVAL_MS, StateViewPanel } from './StateViewPanel';

const WORLD = 'w-1';

// fixture 末尾的 `as unknown as` 见文件头注释：生成物把 i64 写成 bigint，运行时是 number，
// 而测试要测的正是 number 那条真实路径；overrides 因此按普通记录收，不做 Partial<View>。
function geographyView(overrides: Record<string, unknown> = {}): GeographyView {
  return {
    regions: [],
    locations: [],
    cities: [],
    grid_columns: 4,
    grid_rows: 3,
    total_food_capacity_g: 1000,
    total_food_stock_g: 250,
    ...overrides,
  } as unknown as GeographyView;
}

function economyView(overrides: Record<string, unknown> = {}): EconomyView {
  return {
    treasury: 7,
    money_supply: 12,
    purse_count: 1,
    purses: [],
    markets: [],
    total_grain_stock_g: 30,
    total_meal_stock_g: 5,
    ...overrides,
  } as unknown as EconomyView;
}

function ecologyView(): EcologyView {
  return {
    species_count: 0,
    species: [],
    total_biomass_g: 0,
    biomass_by_trophic: [],
  } as unknown as EcologyView;
}

function civilizationView(): CivilizationView {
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
 * 物质层的 fixture：一个地点、一块耕地、一栋住着人的茅屋。
 *
 * 数量字段故意用普通 number：宿主 serde 发的是 JSON number，`bigint` 只是生成物的
 * 声明——测试要压的是真实运行时形状。
 */
function materialView(overrides: Record<string, unknown> = {}): MaterialView {
  return {
    regions: [
      {
        region: 'r-1',
        region_name: '河谷',
        location_count: 1,
        parcel_count: 1,
        parcel_area_bp: 6000,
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
      },
    ],
    locations: [],
    parcels: [],
    structures: [],
    fields: [],
    herds: [],
    deposits: [],
    vehicles: [],
    total_parcel_count: 1,
    total_parcel_area_bp: 6000,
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
    ...overrides,
  } as unknown as MaterialView;
}

/** 一份回答了版本戳的 fixture：`revision` 是面板判断「世界变没变」的唯一依据。 */
function answer(layer: StateLayer, worldId = WORLD, revision = '3'): StateViewAnswer {
  const view =
    layer === 'geography'
      ? geographyView()
      : layer === 'economy'
        ? economyView()
        : layer === 'ecology'
          ? ecologyView()
          : layer === 'material'
            ? materialView()
            : civilizationView();
  return { layer, worldId, tick: '7', revision, view };
}

/** 用 `vi.fn` 造一个可控客户端，断言「请求了哪几层、带的是哪个世界」。 */
function makeClient(
  handler: (layer: StateLayer, worldId: string | undefined) => Promise<StateViewAnswer>,
  stampHandler?: (worldId: string) => StateStamp | Promise<StateStamp>,
) {
  const view = vi.fn(async (layer: StateLayer, options?: { worldId?: string }) =>
    handler(layer, options?.worldId),
  );
  const stamp =
    stampHandler === undefined
      ? undefined
      : vi.fn(async (worldId: string) => stampHandler(worldId));
  const client: StateViewClient = { view: view as unknown as StateViewClient['view'] };
  if (stamp !== undefined) {
    client.stamp = stamp as unknown as NonNullable<StateViewClient['stamp']>;
  }
  return { client, view, stamp };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

describe('世界未选中', () => {
  it('worldId 为 null 时不发请求，并提示先选世界', () => {
    const { client, view } = makeClient(async (layer) => answer(layer));

    render(<StateViewPanel client={client} worldId={null} />);

    expect(screen.getByTestId('state-view-no-world')).toBeTruthy();
    expect(screen.getByTestId('state-view-no-world').textContent).toContain('先选一个世界');
    expect(screen.queryByTestId('state-view-tabs')).toBeNull();
    expect(view).not.toHaveBeenCalled();
  });

  it('空字符串 worldId 不算「没选世界」：照常请求，由宿主错误路径拒绝', async () => {
    const client = createStubStateViewClient();

    render(<StateViewPanel client={client} worldId="" />);

    const error = await screen.findByTestId('state-view-error');
    expect(error.textContent).toContain('没有指定世界');
    expect(screen.queryByTestId('state-view-no-world')).toBeNull();
  });
});

describe('挂载与请求范围', () => {
  it('挂载时只请求 initialLayer（默认 geography）', async () => {
    const { client, view } = makeClient(async (layer) => answer(layer));

    render(<StateViewPanel client={client} worldId={WORLD} />);

    await screen.findByTestId('state-view-body');
    expect(view).toHaveBeenCalledTimes(1);
    expect(view).toHaveBeenCalledWith('geography', { worldId: WORLD });
  });

  it('initialLayer 可以换起始层', async () => {
    const { client, view } = makeClient(async (layer) => answer(layer));

    render(<StateViewPanel client={client} worldId={WORLD} initialLayer="ecology" />);

    await screen.findByTestId('state-view-body');
    expect(view).toHaveBeenCalledTimes(1);
    expect(view).toHaveBeenCalledWith('ecology', { worldId: WORLD });
    expect(screen.getByTestId('state-tab-ecology').getAttribute('aria-selected')).toBe('true');
  });

  it('三个状态块互斥：加载时没有 body / error', async () => {
    const pending = deferred<StateViewAnswer>();
    const { client } = makeClient(() => pending.promise);

    render(<StateViewPanel client={client} worldId={WORLD} />);

    expect(screen.getByTestId('state-view-loading')).toBeTruthy();
    expect(screen.queryByTestId('state-view-body')).toBeNull();
    expect(screen.queryByTestId('state-view-error')).toBeNull();

    await act(async () => {
      pending.resolve(answer('geography'));
      await pending.promise;
    });

    expect(screen.queryByTestId('state-view-loading')).toBeNull();
    expect(screen.getByTestId('state-view-body')).toBeTruthy();
    expect(screen.queryByTestId('state-view-error')).toBeNull();
  });
});

describe('层切换', () => {
  it('五个页签是可访问的 tablist / tab', async () => {
    const { client } = makeClient(async (layer) => answer(layer));

    render(<StateViewPanel client={client} worldId={WORLD} />);
    await screen.findByTestId('state-view-body');

    const tablist = screen.getByRole('tablist');
    expect(tablist).toBeTruthy();

    const tabs = screen.getAllByRole('tab');
    expect(tabs).toHaveLength(5);
    expect(screen.getByTestId('state-tab-geography').getAttribute('aria-selected')).toBe('true');
    expect(screen.getByTestId('state-tab-economy').getAttribute('aria-selected')).toBe('false');
    expect(screen.getByTestId('state-tab-geography').textContent).toBe('地理');
    expect(screen.getByTestId('state-tab-economy').textContent).toBe('经济');
    expect(screen.getByTestId('state-tab-ecology').textContent).toBe('生态');
    expect(screen.getByTestId('state-tab-civilization').textContent).toBe('文明');
    expect(screen.getByTestId('state-tab-material').textContent).toBe('物质');
  });

  it('切到经济只请求经济，不预取另外三层', async () => {
    const { client, view } = makeClient(async (layer) => answer(layer));

    render(<StateViewPanel client={client} worldId={WORLD} />);
    await screen.findByTestId('state-view-body');

    fireEvent.click(screen.getByTestId('state-tab-economy'));
    await waitFor(() => expect(view).toHaveBeenCalledTimes(2));

    expect(view.mock.calls.map((call) => call[0])).toEqual(['geography', 'economy']);
    await screen.findByTestId('state-view-body');
    expect(screen.getByTestId('state-tab-economy').getAttribute('aria-selected')).toBe('true');
  });

  it('切回已经读过的层不再请求（用缓存）', async () => {
    const { client, view } = makeClient(async (layer) => answer(layer));

    render(<StateViewPanel client={client} worldId={WORLD} />);
    await screen.findByTestId('state-view-body');

    fireEvent.click(screen.getByTestId('state-tab-economy'));
    await waitFor(() => expect(view).toHaveBeenCalledTimes(2));

    fireEvent.click(screen.getByTestId('state-tab-geography'));
    await waitFor(() =>
      expect(screen.getByTestId('state-tab-geography').getAttribute('aria-selected')).toBe('true'),
    );

    expect(view).toHaveBeenCalledTimes(2);
    expect(screen.getByTestId('state-view-body')).toBeTruthy();
  });

  it('重复点击当前层不重复请求', async () => {
    const { client, view } = makeClient(async (layer) => answer(layer));

    render(<StateViewPanel client={client} worldId={WORLD} />);
    await screen.findByTestId('state-view-body');

    fireEvent.click(screen.getByTestId('state-tab-geography'));
    fireEvent.click(screen.getByTestId('state-tab-geography'));
    await Promise.resolve();

    expect(view).toHaveBeenCalledTimes(1);
  });
});

describe('晚到的响应', () => {
  it('先点的层晚回来时不覆盖当前层的内容', async () => {
    const slowGeography = deferred<StateViewAnswer>();
    const quickEconomy = deferred<StateViewAnswer>();
    const { client } = makeClient((layer) =>
      layer === 'geography' ? slowGeography.promise : quickEconomy.promise,
    );

    render(<StateViewPanel client={client} worldId={WORLD} />);

    // 地理还在路上就切到经济。
    fireEvent.click(screen.getByTestId('state-tab-economy'));

    await act(async () => {
      quickEconomy.resolve(answer('economy'));
      await quickEconomy.promise;
    });

    expect(screen.getByTestId('state-tab-economy').getAttribute('aria-selected')).toBe('true');
    expect(screen.getByTestId('state-view-fallback-treasury')).toBeTruthy();

    // 现在地理才回来：必须被丢弃，页签与内容都还是经济。
    await act(async () => {
      slowGeography.resolve(answer('geography'));
      await slowGeography.promise;
    });

    expect(screen.getByTestId('state-tab-economy').getAttribute('aria-selected')).toBe('true');
    expect(screen.queryByTestId('state-view-fallback-treasury')).toBeTruthy();
    expect(screen.queryByTestId('state-view-fallback-regions')).toBeNull();
  });
});

describe('错误态', () => {
  it('渲染 title / explanation / recovery / 稳定码，并给重试按钮', async () => {
    const { client } = makeClient(async () => {
      throw { code: 'BACKPRESSURE', message: 'busy' };
    });

    render(<StateViewPanel client={client} worldId={WORLD} />);

    const error = await screen.findByTestId('state-view-error');
    expect(error).toBeTruthy();
    expect(screen.getByTestId('state-view-error-title').textContent).toContain('模拟正忙');
    expect(screen.getByTestId('state-view-error-code').textContent).toBe('BACKPRESSURE');
    expect(screen.getByTestId('state-view-error-explanation').textContent).not.toBe('');
    expect(screen.getByTestId('state-view-error-recovery').textContent).not.toBe('');
    expect(screen.getByTestId('state-view-retry').textContent).toContain('重试');
    expect(screen.queryByTestId('state-view-body')).toBeNull();
  });

  it('重试会重新请求同一层，成功后换成 body', async () => {
    const view = vi
      .fn()
      .mockRejectedValueOnce({ code: 'BACKPRESSURE', message: 'busy' })
      .mockResolvedValue(answer('geography'));
    const client: StateViewClient = { view: view as unknown as StateViewClient['view'] };

    render(<StateViewPanel client={client} worldId={WORLD} />);
    await screen.findByTestId('state-view-error');
    expect(view).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByTestId('state-view-retry'));

    await screen.findByTestId('state-view-body');
    expect(view).toHaveBeenCalledTimes(2);
    expect(view.mock.calls[1][0]).toBe('geography');
    expect(screen.queryByTestId('state-view-error')).toBeNull();
  });

  it('失败也按层缓存：切走再切回来仍显示原因，且不重复请求', async () => {
    const view = vi.fn(async (layer: StateLayer) => {
      if (layer === 'ecology') {
        throw { code: 'INTERNAL', message: 'boom' };
      }
      return answer(layer);
    });
    const client: StateViewClient = { view: view as unknown as StateViewClient['view'] };

    render(<StateViewPanel client={client} worldId={WORLD} />);
    await screen.findByTestId('state-view-body');

    fireEvent.click(screen.getByTestId('state-tab-ecology'));
    await screen.findByTestId('state-view-error');

    fireEvent.click(screen.getByTestId('state-tab-geography'));
    await waitFor(() =>
      expect(screen.getByTestId('state-tab-geography').getAttribute('aria-selected')).toBe('true'),
    );

    fireEvent.click(screen.getByTestId('state-tab-ecology'));
    await waitFor(() => expect(screen.getByTestId('state-view-error')).toBeTruthy());

    expect(view).toHaveBeenCalledTimes(2);
  });
});

describe('世界切换', () => {
  it('worldId 变化会清缓存并重新请求当前层', async () => {
    const { client, view } = makeClient(async (layer, worldId) => answer(layer, worldId));

    const { rerender } = render(<StateViewPanel client={client} worldId={WORLD} />);
    await screen.findByTestId('state-view-body');
    expect(view).toHaveBeenCalledTimes(1);

    rerender(<StateViewPanel client={client} worldId="w-2" />);

    await waitFor(() => expect(view).toHaveBeenCalledTimes(2));
    expect(view.mock.calls[1][1]).toEqual({ worldId: 'w-2' });
    await waitFor(() =>
      expect(screen.getByTestId('state-view-meta').textContent).toContain('w-2'),
    );
  });
});

describe('渲染器注入与兜底', () => {
  it('注入地理渲染器后不再用兜底 dl', async () => {
    const { client } = makeClient(async (layer) => answer(layer));
    const geographyRenderer = vi.fn((view: GeographyView) => (
      <p data-testid="real-geography">{`格子 ${view.grid_columns}×${view.grid_rows}`}</p>
    ));

    render(
      <StateViewPanel
        client={client}
        worldId={WORLD}
        renderers={{ geography: geographyRenderer }}
      />,
    );

    const injected = await screen.findByTestId('real-geography');
    expect(injected.textContent).toBe('格子 4×3');
    expect(geographyRenderer).toHaveBeenCalledTimes(1);
    expect(screen.queryByTestId('state-view-fallback')).toBeNull();
  });

  it('没注入渲染器的层仍走兜底：标量成列、数组只报条数', async () => {
    const { client } = makeClient(async (layer) => answer(layer));

    render(<StateViewPanel client={client} worldId={WORLD} />);

    const fallback = await screen.findByTestId('state-view-fallback');
    expect(fallback).toBeTruthy();
    expect(screen.getByTestId('state-view-fallback-note').textContent).toContain(
      '这块还没有专门的视图',
    );
    expect(screen.getByTestId('state-view-fallback-grid_columns').textContent).toContain('4');
    expect(screen.getByTestId('state-view-fallback-regions').textContent).toContain('0 条');
  });

  it('只注入一层时，其它层继续用兜底', async () => {
    const { client } = makeClient(async (layer) => answer(layer));

    render(
      <StateViewPanel
        client={client}
        worldId={WORLD}
        renderers={{ geography: () => <p data-testid="real-geography">地理</p> }}
      />,
    );
    await screen.findByTestId('real-geography');

    fireEvent.click(screen.getByTestId('state-tab-civilization'));

    await screen.findByTestId('state-view-fallback');
    expect(screen.getByTestId('state-view-fallback-stage')).toBeTruthy();
    expect(screen.queryByTestId('real-geography')).toBeNull();
  });
});

describe('stub 客户端整体串联', () => {
  it('可以为多层各自准备 fixture，切页签就换内容', async () => {
    const client = createStubStateViewClient({
      answers: {
        geography: geographyView({ grid_columns: 9 }),
        economy: economyView({ treasury: 1234 }),
      },
    });

    render(<StateViewPanel client={client} worldId={WORLD} />);

    expect((await screen.findByTestId('state-view-fallback-grid_columns')).textContent).toContain(
      '9',
    );

    fireEvent.click(screen.getByTestId('state-tab-economy'));
    expect((await screen.findByTestId('state-view-fallback-treasury')).textContent).toContain('1234');
    expect(screen.getByTestId('state-view-meta').textContent).toContain('tick');
  });
});

/**
 * 自动刷新（JOB-0122）。
 *
 * 这一组的共同前提：这个仓库没有推流通道，面板每 {@link STAMP_POLL_INTERVAL_MS} 毫秒
 * 读一次版本戳，只有版本戳变了才重拉整层。时间用假定时器推进，所以断言的是「推过去一个
 * 间隔之后发生了什么」，不依赖真实等待。
 */
describe('自动刷新（定时检查版本戳，不是推送）', () => {
  /** 放完首屏请求的异步（假定时器下不能靠 findBy*，那会等真实时钟）。 */
  async function settle() {
    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
      await Promise.resolve();
    });
  }

  /** 推过一个检查间隔，并把这次检查产生的异步全部放完。 */
  async function tickCheck() {
    await act(async () => {
      await vi.advanceTimersByTimeAsync(STAMP_POLL_INTERVAL_MS);
    });
  }

  it('版本戳没变就不重拉当前层', async () => {
    vi.useFakeTimers();
    try {
      const { client, view, stamp } = makeClient(
        async (layer) => answer(layer, WORLD, '3'),
        async (worldId) => ({ worldId, revision: '3' }),
      );

      render(<StateViewPanel client={client} worldId={WORLD} />);
      await settle();
      expect(view).toHaveBeenCalledTimes(1);

      await tickCheck();

      expect(stamp).toHaveBeenCalledTimes(1);
      // 关键断言：读数没变，就不该有第二次整层请求——否则「便宜地检查」就没有意义。
      expect(view).toHaveBeenCalledTimes(1);
      expect(screen.getByTestId('state-view-refresh-state').textContent).toContain('仍是第 3 版');
    } finally {
      vi.useRealTimers();
    }
  });

  it('版本戳变了才重拉，而且重拉期间保留旧数据、不闪 loading', async () => {
    vi.useFakeTimers();
    try {
      const pending = deferred<StateViewAnswer>();
      let calls = 0;
      const view = vi.fn(async (layer: StateLayer, options?: { worldId?: string }) => {
        calls += 1;
        // 第二次请求故意挂着：用来证明重拉在途中时旧数据没被清掉。
        return calls === 1 ? answer(layer, options?.worldId ?? WORLD, '3') : pending.promise;
      });
      const stamp = vi.fn(async (worldId: string) => ({ worldId, revision: '4' }));
      const client: StateViewClient = {
        view: view as unknown as StateViewClient['view'],
        stamp: stamp as unknown as NonNullable<StateViewClient['stamp']>,
      };

      render(<StateViewPanel client={client} worldId={WORLD} />);
      await settle();
      expect(view).toHaveBeenCalledTimes(1);
      // 首屏数据已经画出来了。
      expect(screen.getByTestId('state-view-meta')).toBeTruthy();

      await tickCheck();

      expect(stamp).toHaveBeenCalledTimes(1);
      expect(view).toHaveBeenCalledTimes(2);
      // 重拉在途中：旧数据还在，而且没有切到 loading 态（切了就是一次闪烁）。
      expect(screen.getByTestId('state-view-body')).toBeTruthy();
      expect(screen.queryByTestId('state-view-loading')).toBeNull();

      await act(async () => {
        pending.resolve(answer('geography', WORLD, '4'));
        await Promise.resolve();
      });

      expect(screen.getByTestId('state-view-refresh-state').textContent).toContain('已到第 4 版');
    } finally {
      vi.useRealTimers();
    }
  });

  it('页面隐藏时暂停检查', async () => {
    vi.useFakeTimers();
    Object.defineProperty(document, 'hidden', { configurable: true, get: () => true });
    try {
      const { client, view, stamp } = makeClient(
        async (layer) => answer(layer, WORLD, '3'),
        async (worldId) => ({ worldId, revision: '4' }),
      );

      render(<StateViewPanel client={client} worldId={WORLD} />);
      await settle();
      expect(view).toHaveBeenCalledTimes(1);
      expect(screen.getByTestId('state-view-refresh-state').textContent).toContain('页面已隐藏');

      await tickCheck();
      await tickCheck();

      // 隐藏的页面不读版本戳，更不会因为「看起来变了」去重拉。
      expect(stamp).not.toHaveBeenCalled();
      expect(view).toHaveBeenCalledTimes(1);
    } finally {
      delete (document as unknown as { hidden?: boolean }).hidden;
      vi.useRealTimers();
    }
  });

  it('关掉开关后不再读版本戳', async () => {
    vi.useFakeTimers();
    try {
      const { client, view, stamp } = makeClient(
        async (layer) => answer(layer, WORLD, '3'),
        async (worldId) => ({ worldId, revision: '4' }),
      );

      render(<StateViewPanel client={client} worldId={WORLD} />);
      await settle();

      fireEvent.click(screen.getByTestId('state-view-auto-refresh'));
      const toggle = screen.getByTestId('state-view-auto-refresh') as HTMLInputElement;
      expect(toggle.checked).toBe(false);
      expect(screen.getByTestId('state-view-refresh-state').textContent).toContain('已关闭');

      await tickCheck();
      await tickCheck();

      expect(stamp).not.toHaveBeenCalled();
      expect(view).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it('世界没在跑时不轮询（running=false）', async () => {
    vi.useFakeTimers();
    try {
      const { client, view, stamp } = makeClient(
        async (layer) => answer(layer, WORLD, '3'),
        async (worldId) => ({ worldId, revision: '4' }),
      );

      render(<StateViewPanel client={client} worldId={WORLD} running={false} />);
      await settle();
      expect(view).toHaveBeenCalledTimes(1);
      expect(screen.getByTestId('state-view-refresh-state').textContent).toContain('世界没在跑');

      await tickCheck();
      await tickCheck();

      // 世界停着的时候数字不会变，读版本戳纯属浪费。
      expect(stamp).not.toHaveBeenCalled();
      expect(view).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it('界面上写明这是定时检查、不是服务端推送，并给出间隔', async () => {
    const { client } = makeClient(async (layer) => answer(layer));

    render(<StateViewPanel client={client} worldId={WORLD} />);
    await settle();

    const note = screen.getByTestId('state-view-refresh-note').textContent ?? '';
    expect(note).toContain('定时检查');
    expect(note).toContain('不是服务端推送');
    expect(note).toContain('3 秒');
  });
});
