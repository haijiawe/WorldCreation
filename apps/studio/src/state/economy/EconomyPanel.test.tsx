/**
 * 经济层面板的测试。
 *
 * 这里钉的不是「渲染不崩」，而是几件读者会误解的事：
 *
 * - 空市场是**空**，不是读不出来（文案里不许出现「失败」「错误」）；
 * - `tax_bp` 是万分比：`250` → `2.5%`、`0` → `0%`、`10000` → `100%`；
 * - `chartered_at === null` 与有挂牌 tick 是两种状态，行上有 `data-chartered` 差异；
 * - `purses` 是截断窗口，表尾必须写「共 N 个钱包，这里列出前 M 个」；
 * - 钱包按金额降序（读者关心谁最富）；
 * - 死者钱包带标记；
 * - 空货架不崩，并说「这个市场没有货品」；
 * - `bigint` 与 `number` 两种运行时形状格式化成同一个字面量（这是 bigint 类型谎言的
 *   回归测试：跨边界算术会抛 TypeError，格式化不会）；
 * - 列头必须留「上一 tick」字样，否则读者会把上一 tick 的流量当累计。
 */
import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import type { EconomyView, GoodDefRow, GoodRow, MarketRow, PurseRow } from '@worldcreation/contracts';

import { EconomyPanel, formatQuantity, formatTaxBp, goodDisplayName } from './EconomyPanel';

/**
 * 契约把 i64 写成 `bigint`，但 Rust 是裸 i64、serde 发 JSON number，运行时其实是
 * `number`。这个转换把「真实的线上形状」带进测试，而不是只在类型上正确。
 */
const asWireNumber = (value: number): bigint => value as unknown as bigint;

function good(overrides: Partial<GoodRow> = {}): GoodRow {
  return {
    code: 0,
    name: 'grain',
    stock_g: 600n,
    produced_last_g: 40n,
    consumed_last_g: 10n,
    price: 20n,
    ...overrides,
  };
}

function market(overrides: Partial<MarketRow> = {}): MarketRow {
  return {
    location: 'MARKETAAAAAAAAAAAAAAAAAAAA',
    location_name: '河湾镇集市',
    region_name: '东境',
    tax_bp: 250,
    chartered_at: '7',
    goods: [good()],
    ...overrides,
  };
}

function purse(overrides: Partial<PurseRow> = {}): PurseRow {
  return {
    being: 'BEINGAAAAAAAAAAAAAAAAAAAAA',
    name: '某甲',
    money: 300n,
    alive: true,
    ...overrides,
  };
}

function goodDef(overrides: Partial<GoodDefRow> = {}): GoodDefRow {
  return {
    code: 0,
    name: 'grain',
    name_zh: '谷物',
    category: 'raw',
    base_price: 7n,
    min_price: 5n,
    max_price: 9n,
    base_price_per_tonne: 7_000n,
    nutrition_bp: 3_000,
    perish_ticks: 0,
    total_stock_g: 600n,
    market_count: 1,
    mass_kg_per_unit: 1,
    ...overrides,
  };
}

function economyView(overrides: Partial<EconomyView> = {}): EconomyView {
  return {
    treasury: 400n,
    money_supply: 1000n,
    purse_count: 2,
    purses: [
      purse({ being: 'BEING-A', name: '甲', money: 300n }),
      purse({ being: 'BEING-B', name: '乙', money: 300n }),
    ],
    markets: [market()],
    total_grain_stock_g: 600n,
    total_meal_stock_g: 120n,
    catalog: [],
    ...overrides,
  };
}

describe('经济面板：空态与语义边界', () => {
  it('没有市场时给出空态，并说明这是空、不是读不出来', () => {
    render(<EconomyPanel view={economyView({ markets: [] })} />);
    const empty = screen.getByTestId('economy-panel-empty');
    expect(empty.textContent).toContain('这个世界还没有任何市场');
    // 「空」和「读不出来」必须分得开：这一句就是这块区域存在的理由。
    expect(empty.textContent).toContain('不是读不出来');
    expect(empty.textContent).not.toContain('失败');
    expect(empty.textContent).not.toContain('错误');
    // 空态下不渲染市场表，避免出现一张零行的空表。
    expect(screen.queryByTestId('economy-market-table')).toBeNull();
  });

  it('tax_bp 按万分比换算：250 → 2.5%、0 → 0%、10000 → 100%', () => {
    render(
      <EconomyPanel
        view={economyView({
          markets: [
            market({ location: 'M-250', tax_bp: 250 }),
            market({ location: 'M-0', tax_bp: 0 }),
            market({ location: 'M-10000', tax_bp: 10000 }),
          ],
        })}
      />,
    );
    expect(screen.getByTestId('economy-market-tax-0').textContent).toBe('2.5%');
    expect(screen.getByTestId('economy-market-tax-1').textContent).toBe('0%');
    expect(screen.getByTestId('economy-market-tax-2').textContent).toBe('100%');
    // 纯函数也钉一遍：这两个数最容易在别处被写成 (bp * 100)。
    expect(formatTaxBp(250)).toBe('2.5%');
    expect(formatTaxBp(0)).toBe('0%');
    expect(formatTaxBp(10000)).toBe('100%');
    expect(formatTaxBp(333)).toBe('3.33%');
  });

  it('未挂牌（chartered_at 为 null）与已挂牌是两种状态，并且已挂牌排在前面', () => {
    render(
      <EconomyPanel
        view={economyView({
          // 故意把「未挂牌」放在输入的第一位：分组必须把它挪到后面。
          markets: [
            market({
              location: 'M-UNCHARTED',
              location_name: '野地账本',
              chartered_at: null,
            }),
            market({ location: 'M-CHARTED', location_name: '河湾镇集市', chartered_at: '12' }),
          ],
        })}
      />,
    );
    const chartered = screen.getByTestId('economy-market-row-0');
    const unchartered = screen.getByTestId('economy-market-row-1');
    expect(chartered.getAttribute('data-chartered')).toBe('true');
    expect(unchartered.getAttribute('data-chartered')).toBe('false');
    // 断言的是状态差异，不是颜色：样式可以改，语义不许改。
    expect(chartered.getAttribute('data-chartered')).not.toBe(
      unchartered.getAttribute('data-chartered'),
    );
    expect(screen.getByTestId('economy-market-chartered-0').textContent).toContain('已挂牌');
    expect(screen.getByTestId('economy-market-chartered-0').textContent).toContain('12');
    expect(screen.getByTestId('economy-market-chartered-1').textContent).toContain('未挂牌');
  });

  it('钱包表是截断窗口：表尾写明「共 60 … 前 50」', () => {
    const purses = Array.from({ length: 50 }, (_, index) =>
      purse({ being: `BEING-${index}`, name: `民${index}`, money: BigInt(50 - index) }),
    );
    render(<EconomyPanel view={economyView({ purse_count: 60, purses })} />);
    const footer = screen.getByTestId('economy-purses-truncated');
    expect(footer.textContent).toContain('共 60');
    expect(footer.textContent).toContain('50');
    // 窗口内的加总不许被说成全部——这句话是截断标注的另一半。
    expect(footer.textContent).toContain('不是全部');
    expect(screen.getByTestId('economy-card-purses-value').textContent).toBe('60');
  });

  it('钱包按金额降序：300 / 100 / 200 渲染成 300 / 200 / 100', () => {
    render(
      <EconomyPanel
        view={economyView({
          purse_count: 3,
          purses: [
            purse({ being: 'P-300', name: '丙', money: 300n }),
            purse({ being: 'P-100', name: '甲', money: 100n }),
            purse({ being: 'P-200', name: '乙', money: 200n }),
          ],
        })}
      />,
    );
    const order = [0, 1, 2].map((index) =>
      screen.getByTestId(`economy-purse-money-${index}`).textContent,
    );
    expect(order).toEqual(['300', '200', '100']);
  });

  it('死者钱包带标记，活人钱包不标', () => {
    render(
      <EconomyPanel
        view={economyView({
          purse_count: 2,
          purses: [
            purse({ being: 'ALIVE', name: '活人', money: 10n, alive: true }),
            purse({ being: 'DEAD', name: '死者', money: 5n, alive: false }),
          ],
        })}
      />,
    );
    expect(screen.getByTestId('economy-purse-row-0').getAttribute('data-alive')).toBe('true');
    expect(screen.getByTestId('economy-purse-row-1').getAttribute('data-alive')).toBe('false');
    expect(screen.getByTestId('economy-purse-dead-1').textContent).toContain('已故');
    expect(screen.queryByTestId('economy-purse-dead-0')).toBeNull();
  });

  it('空货架不崩，并说明这个市场没有货品', () => {
    render(<EconomyPanel view={economyView({ markets: [market({ goods: [] })] })} />);
    fireEvent.click(screen.getByTestId('economy-market-toggle-0'));
    expect(screen.getByTestId('economy-market-goods-empty-0').textContent).toContain(
      '这个市场没有货品',
    );
    expect(screen.queryByTestId('economy-goods-table-0')).toBeNull();
    expect(screen.getByTestId('economy-market-goods-count-0').textContent).toBe('0');
  });

  it('bigint 与 number 两种输入格式化成同一个字面量', () => {
    const fromBigint = render(
      <EconomyPanel
        view={economyView({
          treasury: 1250n,
          money_supply: 5000n,
          purses: [purse({ being: 'BIG', name: '甲', money: 3750n })],
          purse_count: 1,
        })}
      />,
    );
    const bigintTreasury = screen.getByTestId('economy-card-treasury-value').textContent;
    const bigintSupply = screen.getByTestId('economy-card-supply-value').textContent;
    const bigintResidents = screen.getByTestId('economy-flow-legend-residents').textContent;
    fromBigint.unmount();

    render(
      <EconomyPanel
        view={economyView({
          treasury: asWireNumber(1250),
          money_supply: asWireNumber(5000),
          purses: [purse({ being: 'NUM', name: '甲', money: asWireNumber(3750) })],
          purse_count: 1,
        })}
      />,
    );
    expect(screen.getByTestId('economy-card-treasury-value').textContent).toBe(bigintTreasury);
    expect(screen.getByTestId('economy-card-supply-value').textContent).toBe(bigintSupply);
    expect(screen.getByTestId('economy-flow-legend-residents').textContent).toBe(bigintResidents);

    // 线上形状（number）与契约形状（bigint）不能得出两个不同的字面量。
    expect(bigintTreasury).toBe('1,250');
    expect(bigintSupply).toBe('5,000');
    expect(formatQuantity(1250n)).toBe(formatQuantity(1250));
    expect(formatQuantity(1250n)).toBe('1,250');
  });

  it('货品明细的列头保留「上一 tick」，不会被改回歧义版本', () => {
    render(<EconomyPanel view={economyView({ markets: [market()] })} />);
    fireEvent.click(screen.getByTestId('economy-market-toggle-0'));
    const table = screen.getByTestId('economy-goods-table-0');
    const headers = Array.from(table.querySelectorAll('thead th')).map(
      (header) => header.textContent ?? '',
    );
    expect(headers).toContain('上一 tick 产出（克）');
    expect(headers).toContain('上一 tick 消耗（克）');
    // 出现两次以上：产出与消耗各一次，少一次就说明有人把某一列改名了。
    expect(headers.filter((header) => header.includes('上一 tick'))).toHaveLength(2);
  });
});

describe('经济面板：数字卡与货币流向', () => {
  it('三个数字卡分别显示国库、货币总量、钱包数', () => {
    render(<EconomyPanel view={economyView({ purse_count: 60 })} />);
    expect(screen.getByTestId('economy-card-treasury-value').textContent).toBe('400');
    expect(screen.getByTestId('economy-card-supply-value').textContent).toBe('1,000');
    // 钱包数用 purse_count（真实总数），不是 purses.length（窗口长度）。
    expect(screen.getByTestId('economy-card-purses-value').textContent).toBe('60');
  });

  it('货币流向把总量拆成国库与居民手中，并给出占比', () => {
    render(<EconomyPanel view={economyView({ treasury: 400n, money_supply: 1000n })} />);
    const treasuryRow = screen.getByTestId('economy-flow-legend-treasury');
    const residentsRow = screen.getByTestId('economy-flow-legend-residents');
    expect(treasuryRow.textContent).toContain('400');
    expect(treasuryRow.textContent).toContain('40%');
    expect(residentsRow.textContent).toContain('600');
    expect(residentsRow.textContent).toContain('60%');
    expect(screen.getByTestId('economy-flow-bar')).toBeTruthy();
  });

  it('货币总量为 0 时显示 — 并说明这个世界还没有货币', () => {
    render(<EconomyPanel view={economyView({ treasury: 0n, money_supply: 0n })} />);
    const dash = screen.getByTestId('economy-flow-dash');
    expect(dash.textContent).toContain('—');
    expect(dash.textContent).toContain('这个世界还没有货币');
    // 没有占比可画，就不画一根空条。
    expect(screen.queryByTestId('economy-flow-bar')).toBeNull();
  });
});

describe('经济面板：货架明细', () => {
  it('货品用中文显示名，同时保留后端的稳定码', () => {
    render(
      <EconomyPanel
        view={economyView({
          markets: [
            market({
              goods: [
                good({ code: 0, name: 'grain' }),
                good({ code: 1, name: 'meal', price: 50n }),
              ],
            }),
          ],
        })}
      />,
    );
    fireEvent.click(screen.getByTestId('economy-market-toggle-0'));
    const grainRow = screen.getByTestId('economy-good-row-0-0');
    expect(grainRow.textContent).toContain('谷物');
    expect(grainRow.textContent).toContain('grain');
    expect(screen.getByTestId('economy-good-row-0-1').textContent).toContain('熟食');
  });

  it('映射表里没有的货品码原样显示，不造假名', () => {
    render(
      <EconomyPanel
        view={economyView({
          markets: [market({ goods: [good({ code: 99, name: 'unknown-99' })] })],
        })}
      />,
    );
    fireEvent.click(screen.getByTestId('economy-market-toggle-0'));
    const row = screen.getByTestId('economy-good-row-0-0');
    expect(row.textContent).toContain('unknown-99');
    expect(row.textContent).not.toContain('未知');
    expect(goodDisplayName({ code: 99, name: 'unknown-99' }).label).toBe('unknown-99');
  });

  it('库存为 0 的货品行带 data-empty 标记', () => {
    render(
      <EconomyPanel
        view={economyView({
          markets: [
            market({
              goods: [
                good({ code: 0, name: 'grain', stock_g: 0n }),
                good({ code: 1, name: 'meal', stock_g: 5n }),
              ],
            }),
          ],
        })}
      />,
    );
    fireEvent.click(screen.getByTestId('economy-market-toggle-0'));
    expect(screen.getByTestId('economy-good-row-0-0').getAttribute('data-empty')).toBe('true');
    expect(screen.getByTestId('economy-good-row-0-1').getAttribute('data-empty')).toBe('false');
    expect(screen.getByTestId('economy-good-stock-0-0').textContent).toBe('0');
  });

  it('价格只显示当前刻度，并写明它不是货币单位', () => {
    render(<EconomyPanel view={economyView({ markets: [market()] })} />);
    fireEvent.click(screen.getByTestId('economy-market-toggle-0'));
    const panel = screen.getByTestId('economy-panel');
    expect(panel.textContent).toContain('价格是模型内部刻度，不是货币单位');
    // 模型里没有货币单位名，界面不许自己造一个。
    expect(panel.textContent).not.toContain('金币');
    expect(panel.textContent).not.toContain('元');
  });
});

describe('经济面板：展开是纯前端状态', () => {
  it('点行展开货架，再点一次收起', () => {
    render(<EconomyPanel view={economyView({ markets: [market()] })} />);
    expect(screen.queryByTestId('economy-goods-table-0')).toBeNull();

    fireEvent.click(screen.getByTestId('economy-market-toggle-0'));
    expect(screen.getByTestId('economy-goods-table-0')).toBeTruthy();
    expect(screen.getByTestId('economy-market-row-0').getAttribute('data-expanded')).toBe('true');

    fireEvent.click(screen.getByTestId('economy-market-row-0'));
    expect(screen.queryByTestId('economy-goods-table-0')).toBeNull();
    expect(screen.getByTestId('economy-market-row-0').getAttribute('data-expanded')).toBe('false');
  });

  it('两个市场各管各的展开状态', () => {
    render(
      <EconomyPanel
        view={economyView({
          markets: [market({ location: 'M-1' }), market({ location: 'M-2' })],
        })}
      />,
    );
    fireEvent.click(screen.getByTestId('economy-market-toggle-0'));
    expect(screen.getByTestId('economy-goods-table-0')).toBeTruthy();
    expect(screen.queryByTestId('economy-goods-table-1')).toBeNull();
  });

describe('经济面板：货物目录', () => {
  it('没有规格行时说「规格表里没有一种货」，不是读不出来', () => {
    render(<EconomyPanel view={economyView({ catalog: [] })} />);
    const empty = screen.getByTestId('economy-catalog-empty');
    expect(empty.textContent).toContain('规格表里没有一种货');
    expect(empty.textContent).toContain('不是读不出来');
    expect(screen.queryByTestId('economy-catalog-table')).toBeNull();
  });

  it('按类别分组，组内按 code 升序，七列都上屏', () => {
    render(
      <EconomyPanel
        view={economyView({
          catalog: [
            goodDef({ code: 1, name: 'bread', name_zh: '面包', category: 'food' }),
            goodDef({ code: 0, name: 'grain', name_zh: '谷物', category: 'raw' }),
            goodDef({ code: 2, name: 'plank', name_zh: '木板', category: 'material' }),
          ],
        })}
      />,
    );
    const table = screen.getByTestId('economy-catalog-table');
    // 组的顺序固定为 原料 / 食物 / 材料 / 成品，与目录到达顺序无关。
    const bodies = table.querySelectorAll('tbody');
    expect(bodies).toHaveLength(3);
    expect(bodies[0].textContent).toContain('原料');
    expect(bodies[1].textContent).toContain('食物');
    expect(bodies[2].textContent).toContain('材料');

    const grain = screen.getByTestId('economy-catalog-row-0').textContent ?? '';
    expect(grain).toContain('谷物');
    expect(grain).toContain('原料');
    expect(grain).toContain('7');
    expect(grain).toContain('7,000');
    expect(grain).toContain('300‰');
    expect(grain).toContain('不腐坏');
    expect(grain).toContain('1 千克/件');
  });

  it('质量未知时每吨价写「质量未知」，绝不写 0 元', () => {
    render(
      <EconomyPanel
        view={economyView({
          catalog: [
            goodDef({ code: 5, name_zh: '符纸', category: 'good', mass_kg_per_unit: 0, base_price_per_tonne: 0n }),
          ],
        })}
      />,
    );
    expect(screen.getByTestId('economy-catalog-tonne-5').textContent).toBe('质量未知');
    // 整行里也不许出现「0 元 / 0/吨」这种把未知当免费的读法。
    const row = screen.getByTestId('economy-catalog-row-5').textContent ?? '';
    expect(row).not.toContain('0 元');
    expect(row).not.toContain('0/吨');
    expect(screen.getByTestId('economy-catalog-note').textContent).toContain('未知不等于免费');
  });

  it('保质期与营养的 0 各有专门说法，不写成「0 天」「0‰ 能吃」', () => {
    render(
      <EconomyPanel
        view={economyView({
          catalog: [
            goodDef({ code: 0, perish_ticks: 0 }),
            goodDef({ code: 1, name: 'stone', name_zh: '石头', perish_ticks: 3, nutrition_bp: 0 }),
          ],
        })}
      />,
    );
    const first = screen.getByTestId('economy-catalog-row-0').textContent ?? '';
    expect(first).toContain('不腐坏');
    const second = screen.getByTestId('economy-catalog-row-1').textContent ?? '';
    expect(second).toContain('3 天');
    expect(second).toContain('0‰');
    expect(screen.getByTestId('economy-catalog-note').textContent).toContain('0‰ 表示不能吃');
  });

  it('表外类别不丢行，归到「未分类」', () => {
    render(
      <EconomyPanel
        view={economyView({ catalog: [goodDef({ code: 9, name_zh: '怪货', category: 'weird' })] })}
      />,
    );
    const table = screen.getByTestId('economy-catalog-table');
    expect(table.textContent).toContain('未分类');
    expect(screen.getByTestId('economy-catalog-row-9').textContent).toContain('怪货');
  });
});

});
