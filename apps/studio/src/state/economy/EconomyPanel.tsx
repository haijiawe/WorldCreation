/**
 * 经济层面板：`world_state_view` 一次返回一层的 economy 层。
 *
 * 纯展示：不发请求、不管加载与错误、不持有除「哪个市场摊开着」以外的状态。所有数字
 * 都来自宿主这一次返回的 `EconomyView`；本文件只做两种换算，别的一概不推算：
 *
 * 1. `tax_bp`（万分比）→ 百分比（`250` → `2.5%`）；
 * 2. `money_supply` 拆成「国库 / 居民手中」的占比，只用于画那根横向条。
 *
 * ## `bigint` 是类型谎言
 *
 * 契约把 i64 写成 `bigint`，但 Rust 是裸 `i64`、serde 发 JSON number，运行时拿到的
 * 其实是 `number`。所以数量字段一律按 `number | bigint` 处理，出字面量只走
 * `String()`（见 `formatQuantity`），**绝不把两种类型放进同一个 `+`**——`bigint + number`
 * 会直接抛 TypeError。只有需要占比/差值时先 `Number()` 收敛（钱的上界远小于 2^53），
 * 并且每一处除零都单独处理。
 *
 * ## 两处必须说清楚的语义
 *
 * - `purses` 是**被截断的窗口**（后端只给前 50 条），`purse_count` 才是真实总数。
 *   所以钱包表只展示窗口内的明细并标注「共 N 个钱包，这里列出前 M 个」，而
 *   「居民手中的钱」用的是 `money_supply - treasury` 这个全量差值，不是窗口内加总。
 * - `produced_last_g` / `consumed_last_g` 是**上一 tick**的量，不是累计；列头必须写明，
 *   否则读者会把它当累计账。
 *
 * 价格是模型内部刻度，不是货币单位：本文件只显示当前 `price`，不画区间条——DTO 里
 * 没有 min/max，画出来就是编数据。
 */
import { Fragment, useCallback, useMemo, useState } from 'react';

import type {
  EconomyView,
  GoodDefRow,
  GoodRow,
  MarketRow,
  PurseRow,
} from '@worldcreation/contracts';

import { EntityRef, NOT_MEASURED } from '../../views/rows';

import './economy.css';

/**
 * 数量字段可能出现的三种形状。
 *
 * 契约写 `bigint`，Rust 是裸 `i64`、serde 发 JSON number，所以运行时最常见的是
 * `number`；`string` 是给「宿主在别处把 i64 序列化成字符串」留的退路。三者在
 * `formatQuantity` 里走同一条字符串路径，出字面量不会因为形状不同而变。
 */
type QuantitySource = number | bigint | string;

/** 只把「看起来像十进制数字的字符串」当数量，其他一律当未测量。 */
const DECIMAL_PATTERN = /^-?\d+(?:\.\d+)?$/;

/**
 * 收敛成一个可比较的数字，或者 `null`（= 这个字段没有值）。
 *
 * 只在算占比、求差、比较金额大小时用；出字面量永远走 `formatQuantity`。
 * 钱的上界远小于 2^53，所以这里转 double 是安全的。
 */
export function toFiniteNumber(value: unknown): number | null {
  const source = asQuantitySource(value);
  if (source === null) {
    return null;
  }
  const asNumber = typeof source === 'number' ? source : Number(source);
  return Number.isFinite(asNumber) ? asNumber : null;
}

function asQuantitySource(value: unknown): QuantitySource | null {
  if (typeof value === 'number') {
    return Number.isFinite(value) ? value : null;
  }
  if (typeof value === 'bigint') {
    return value;
  }
  // 有的宿主要么把 i64 序列化成字符串，要么在 worker 边界上已经 string 化；两种都能读。
  if (typeof value === 'string') {
    const trimmed = value.trim();
    return DECIMAL_PATTERN.test(trimmed) ? trimmed : null;
  }
  return null;
}

/**
 * 十进制字符串按三位分组。
 *
 * 纯字符串操作，不经过 `Number`：`bigint` 再大也不会因为转 double 而失真，`number`
 * 走同一条路径，所以两种输入出来的字面量必然一致（这是测试钉住的性质之一）。
 */
function groupDigits(decimal: string): string {
  const negative = decimal.startsWith('-');
  const body = negative ? decimal.slice(1) : decimal;
  const [integerPart = '', fractionPart] = body.split('.');
  const grouped = integerPart.replace(/\B(?=(\d{3})+$)/g, ',');
  const withFraction = fractionPart === undefined ? grouped : `${grouped}.${fractionPart}`;
  return negative ? `-${withFraction}` : withFraction;
}

/**
 * 数量 / 金额的字面量。缺值给 `未测量`——缺值和测得 0 不能长得一样。
 */
export function formatQuantity(value: unknown): string {
  const source = asQuantitySource(value);
  if (source === null) {
    return NOT_MEASURED;
  }
  // 只取字面量：`toString()` 对 number 与 bigint 都是十进制的，不经过任何算术。
  return groupDigits(typeof source === 'string' ? source : source.toString());
}

/**
 * 万分比 → 百分比。
 *
 * `250` → `2.5%`，`0` → `0%`，`10000` → `100%`。四舍五入到 0.01 个百分点再去掉尾随
 * 零，所以整数百分比不会写成 `100.0%`，而 0 就是 `0%`。
 */
export function formatTaxBp(value: unknown): string {
  const source = asQuantitySource(value);
  if (source === null) {
    return NOT_MEASURED;
  }
  const basisPoints = typeof source === 'number' ? source : Number(source);
  if (!Number.isFinite(basisPoints)) {
    return NOT_MEASURED;
  }
  const percent = Math.round((basisPoints / 100) * 100) / 100;
  const fixed = percent.toFixed(2);
  const trimmed = fixed.replace(/0+$/, '').replace(/\.$/, '');
  return `${trimmed === '' || trimmed === '-' ? '0' : trimmed}%`;
}

/** 占比（0..100 的百分数）→ `62.5%`；整数百分比去掉 `.0`。 */
function formatSharePercent(percent: number): string {
  const rounded = Math.round(percent * 10) / 10;
  const fixed = rounded.toFixed(1);
  return `${fixed.endsWith('.0') ? fixed.slice(0, -2) : fixed}%`;
}

/**
 * 商品稳定码 → 界面显示名。
 *
 * 这是**界面层的显示约定**：模型里只有 `grain` / `meal` 这样的稳定码，没有任何中文名，
 * 所以翻译只发生在这里。码是身份，名字是显示——改这张表不会影响世界状态。
 *
 * 表里没有的码（后端给的 `unknown-<code>`，或将来新增的货品）**原样显示**，不造一个
 * 「未知货品」把它盖掉：读者需要看到宿主到底给了什么。
 */
const GOOD_LABELS: Readonly<Record<string, string>> = {
  grain: '谷物',
  meal: '熟食',
};

/** 一个货品的显示名，以及它是否走的是映射表（决定要不要把原始码再显示一遍）。 */
export function goodDisplayName(good: Pick<GoodRow, 'code' | 'name'>): {
  readonly label: string;
  readonly mapped: boolean;
  readonly raw: string;
} {
  const raw = typeof good.name === 'string' ? good.name.trim() : '';
  if (raw.length === 0) {
    // 后端保证 name 非空；这里只是不让格子空着（也没有任何名字可编）。
    return { label: `编号 ${formatQuantity(good.code)}`, mapped: false, raw: '' };
  }
  const mapped = GOOD_LABELS[raw];
  return mapped === undefined
    ? { label: raw, mapped: false, raw }
    : { label: mapped, mapped: true, raw };
}

interface MarketGroup {
  readonly key: string;
  readonly title: string;
  readonly chartered: boolean;
  /** 这一组第一行在**整个渲染顺序**里的下标，用来生成稳定的 testid。 */
  readonly offset: number;
  readonly rows: readonly MarketRow[];
}

/**
 * 市场按挂牌状态分组，已挂牌在前。
 *
 * 为什么分组而不是混排：`chartered_at === null` 是「有账本、还没有正式挂牌」的真实
 * 状态（JOB-0077 的 `Mutation::OpenMarket` 才会写入挂牌 tick），把两者混在一张按
 * 地点排序的表里，会让「挂牌与否」看起来只是某一列的装饰。组内保持后端给的顺序
 * （location id 升序），不重新排——面板没有理由和能力去改这个顺序。
 */
function groupMarkets(markets: readonly MarketRow[]): readonly MarketGroup[] {
  const chartered = markets.filter((market) => market.chartered_at !== null);
  const unchartered = markets.filter((market) => market.chartered_at === null);
  const groups: MarketGroup[] = [
    { key: 'chartered', title: '已挂牌', chartered: true, offset: 0, rows: chartered },
    {
      key: 'unchartered',
      title: '未挂牌',
      chartered: false,
      offset: chartered.length,
      rows: unchartered,
    },
  ];
  return groups.filter((group) => group.rows.length > 0);
}

/**
 * 钱包按余额降序。
 *
 * 这是这张表**唯一**有意义的顺序：读者看钱包表是想知道「谁最富」，不是想知道 id 的
 * 字典序。后端契约本来就承诺降序，面板仍然自己排一次——面板不该依赖一个没有测试
 * 钉住的隐含顺序；同额时按 id 升序，保证同一份数据每次渲染都一样。
 */
function sortPurses(purses: readonly PurseRow[]): readonly PurseRow[] {
  return [...purses].sort((left, right) => {
    const byMoney = (toFiniteNumber(right.money) ?? 0) - (toFiniteNumber(left.money) ?? 0);
    return byMoney !== 0 ? byMoney : left.being.localeCompare(right.being);
  });
}

/**
 * 货物类别 → 中文名。
 *
 * 与 `GOOD_LABELS` 同理：类别只是目录里的一个稳定码（raw/food/material/good），
 * 中文名只发生在这里。表里没有的类别**原样显示**，不造「未知类别」把它盖掉。
 */
const CATEGORY_LABELS: Readonly<Record<string, string>> = {
  raw: '原料',
  food: '食物',
  material: '材料',
  good: '成品',
};

/** 类别的固定顺序：先原料，再食物、材料，最后成品。表外类别排在后面，按首次出现顺序。 */
const CATEGORY_ORDER: readonly string[] = ['raw', 'food', 'material', 'good'];

interface CatalogGroup {
  readonly key: string;
  readonly title: string;
  readonly rows: readonly GoodDefRow[];
}

/**
 * 货物目录按类别分组，组内按 code 升序。
 *
 * 目录可能**不在**这一次响应里（旧宿主、旧 fixture），所以入参允许 undefined：
 * 那种情况返回空数组，面板画「没有目录」的空态，而不是抛异常。
 *
 * 组内顺序不信任后端的排列：面板自己按 `code` 数字升序排一次，同一份数据每次
 * 渲染的顺序都一样；`code` 相同（不该发生）时按稳定名兜底。
 */
function groupCatalog(catalog: readonly GoodDefRow[] | undefined): readonly CatalogGroup[] {
  if (!Array.isArray(catalog) || catalog.length === 0) {
    return [];
  }
  const byCategory = new Map<string, GoodDefRow[]>();
  for (const row of catalog) {
    const category = typeof row.category === 'string' ? row.category.trim() : '';
    const bucket = byCategory.get(category);
    if (bucket === undefined) {
      byCategory.set(category, [row]);
    } else {
      bucket.push(row);
    }
  }
  const order: string[] = [
    ...CATEGORY_ORDER.filter((category) => byCategory.has(category)),
    ...[...byCategory.keys()].filter((category) => !CATEGORY_ORDER.includes(category)),
  ];
  return order.map((category) => ({
    key: category.length === 0 ? 'uncategorised' : category,
    title:
      CATEGORY_LABELS[category] ??
      (category.length === 0 ? '未分类' : `未分类（${category}）`),
    rows: [...(byCategory.get(category) ?? [])].sort((left, right) => {
      const byCode = Number(left.code) - Number(right.code);
      return byCode !== 0 ? byCode : left.name.localeCompare(right.name);
    }),
  }));
}

/**
 * 营养千分比。
 *
 * 契约里 `nutrition_bp` 的单位是「每克营养，基点」（万分比），表头要的是千分比，
 * 所以这里做一次 ÷10 的换算并保留一位小数：`2500` 基点 → `250‰`。0 是真实值
 * （不能吃），照写 0‰；缺值才写「未测量」。
 */
function formatNutritionPerMille(value: unknown): string {
  const basisPoints = toFiniteNumber(value);
  if (basisPoints === null) {
    return NOT_MEASURED;
  }
  const perMille = Math.round((basisPoints / 10) * 10) / 10;
  const fixed = perMille.toFixed(1);
  return `${fixed.endsWith('.0') ? fixed.slice(0, -2) : fixed}‰`;
}

/**
 * 一件货的单位质量。
 *
 * `mass_kg_per_unit === 0` 不是「0 千克」，而是「按份计，一克就是一份」——这两种
 * 意思差得很远，所以分开写。
 */
function formatUnitMass(value: unknown): string {
  const kilograms = toFiniteNumber(value);
  if (kilograms === null) {
    return NOT_MEASURED;
  }
  if (kilograms === 0) {
    return '按份计';
  }
  return `${formatQuantity(kilograms)} 千克/件`;
}

/** 保质期：契约单位是「天」，0 表示不腐坏。 */
function formatShelfLife(value: unknown): string {
  const days = toFiniteNumber(value);
  if (days === null) {
    return NOT_MEASURED;
  }
  return days === 0 ? '不腐坏' : `${formatQuantity(days)} 天`;
}

/** 「钱袋子是怎么分的」这一块的判定，四种状态各有各的文案。 */
type FlowState = 'split' | 'zero' | 'unmeasured' | 'inconsistent';

interface FlowSplit {
  readonly state: FlowState;
  readonly treasury: number | null;
  readonly residents: number | null;
  readonly treasuryPercent: number | null;
  readonly residentsPercent: number | null;
}

function splitMoneySupply(view: EconomyView): FlowSplit {
  const supply = toFiniteNumber(view.money_supply);
  const treasury = toFiniteNumber(view.treasury);
  if (supply === null || treasury === null) {
    return {
      state: 'unmeasured',
      treasury,
      residents: null,
      treasuryPercent: null,
      residentsPercent: null,
    };
  }
  if (supply === 0) {
    return { state: 'zero', treasury, residents: 0, treasuryPercent: null, residentsPercent: null };
  }
  // 契约说 money_supply = treasury + Σ purses，所以居民手中 = 差。差为负说明宿主给的
  // 两个数不自洽——那要明说，不能靠 clamp 把负数藏成 0。
  if (treasury < 0 || treasury > supply) {
    return {
      state: 'inconsistent',
      treasury,
      residents: supply - treasury,
      treasuryPercent: null,
      residentsPercent: null,
    };
  }
  const percent = (treasury / supply) * 100;
  return {
    state: 'split',
    treasury,
    residents: supply - treasury,
    treasuryPercent: percent,
    residentsPercent: 100 - percent,
  };
}

export interface EconomyPanelProps {
  readonly view: EconomyView;
}

export function EconomyPanel({ view }: EconomyPanelProps) {
  // 唯一的状态：哪些市场摊开着。纯前端、不落库、不影响宿主。
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(() => new Set<string>());
  const toggle = useCallback((location: string) => {
    setExpanded((previous) => {
      const next = new Set(previous);
      if (next.has(location)) {
        next.delete(location);
      } else {
        next.add(location);
      }
      return next;
    });
  }, []);

  const purses = useMemo(() => sortPurses(view.purses), [view.purses]);
  const groups = useMemo(() => groupMarkets(view.markets), [view.markets]);
  const flow = useMemo(() => splitMoneySupply(view), [view]);
  // 目录在旧宿主上可能整段缺席，groupCatalog 已经把 undefined 当成空目录。
  const catalogGroups = useMemo(() => groupCatalog(view.catalog), [view.catalog]);
  const catalogCount = formatQuantity(
    catalogGroups.reduce((sum, group) => sum + group.rows.length, 0),
  );
  const purseCount = formatQuantity(view.purse_count);
  const truncated = view.purse_count > purses.length;

  return (
    <section className="economy-panel" data-testid="economy-panel">
      <header className="economy-panel__head">
        <h2 className="economy-panel__title">经济</h2>
        <p className="economy-panel__lead">
          国库与货币总量来自同一个状态投影；金额单位是模型的货币最小单位，本面板不替它
          命名。
        </p>
      </header>

      {/* ------------------------------------------------------- 1. 三个数字卡 */}
      <ul className="economy-cards" data-testid="economy-cards">
        <li className="economy-card" data-testid="economy-card-treasury">
          <span className="economy-card__label">国库</span>
          <span className="economy-card__value" data-testid="economy-card-treasury-value">
            {formatQuantity(view.treasury)}
          </span>
          <span className="economy-card__note">货币最小单位 · Polity.treasury</span>
        </li>
        <li className="economy-card" data-testid="economy-card-supply">
          <span className="economy-card__label">货币总量</span>
          <span className="economy-card__value" data-testid="economy-card-supply-value">
            {formatQuantity(view.money_supply)}
          </span>
          <span className="economy-card__note">国库 + 全部钱包之和</span>
        </li>
        <li className="economy-card" data-testid="economy-card-purses">
          <span className="economy-card__label">钱包数</span>
          <span className="economy-card__value" data-testid="economy-card-purses-value">
            {purseCount}
          </span>
          <span className="economy-card__note">真实总数；钱包表只列前 {purses.length} 个</span>
        </li>
      </ul>

      {/* --------------------------------------------------- 2. 货币流向条 */}
      <div className="economy-flow" data-testid="economy-flow" data-state={flow.state}>
        <div className="economy-flow__head">
          <h3 className="economy-panel__caption">货币流向</h3>
          <span className="economy-panel__note">国库 vs 居民手中</span>
        </div>

        {flow.state === 'split' && flow.treasuryPercent !== null && flow.residentsPercent !== null ? (
          <>
            <div className="economy-flow__bar" data-testid="economy-flow-bar" aria-hidden="true">
              <span
                className="economy-flow__segment economy-flow__segment--treasury"
                style={{ width: `${flow.treasuryPercent}%` }}
                data-testid="economy-flow-treasury-segment"
              />
              <span
                className="economy-flow__segment economy-flow__segment--residents"
                style={{ width: `${flow.residentsPercent}%` }}
                data-testid="economy-flow-residents-segment"
              />
            </div>
            <ul className="economy-flow__legend">
              <li className="economy-flow__legend-row" data-testid="economy-flow-legend-treasury">
                <span className="economy-flow__swatch economy-flow__swatch--treasury" />
                <span className="economy-flow__legend-label">国库</span>
                <span className="economy-flow__legend-value">
                  {formatQuantity(flow.treasury)}
                </span>
                <span className="economy-flow__legend-share">
                  {formatSharePercent(flow.treasuryPercent)}
                </span>
              </li>
              <li className="economy-flow__legend-row" data-testid="economy-flow-legend-residents">
                <span className="economy-flow__swatch economy-flow__swatch--residents" />
                <span className="economy-flow__legend-label">居民手中</span>
                <span className="economy-flow__legend-value">
                  {formatQuantity(flow.residents)}
                </span>
                <span className="economy-flow__legend-share">
                  {formatSharePercent(flow.residentsPercent)}
                </span>
              </li>
            </ul>
            <p className="economy-flow__hint">
              「居民手中」是 <code className="economy-mono">货币总量 − 国库</code>
              ，来自后端对<strong>全部</strong>钱包的求和；下面的钱包表只是前 {purses.length}{' '}
              个的窗口，两者不要互相加总。
            </p>
          </>
        ) : (
          <p className="economy-flow__empty" data-testid="economy-flow-dash">
            <span className="economy-flow__dash">—</span>
            <span className="economy-flow__empty-why">
              {flow.state === 'zero'
                ? '这个世界还没有货币。'
                : flow.state === 'inconsistent'
                  ? '这两个数不自洽：国库大于货币总量。这是宿主数据的问题，不是界面算错，所以不画占比。'
                  : '货币总量或国库没有被读出来，所以不画占比。'}
            </span>
          </p>
        )}
      </div>

      {/* ------------------------------------------------------- 3. 市场表 */}
      <div className="economy-panel__section" data-testid="economy-markets">
        <div className="economy-flow__head">
          <h3 className="economy-panel__caption">市场</h3>
          <span className="economy-panel__count" data-testid="economy-markets-count">
            {view.markets.length}
          </span>
        </div>

        {view.markets.length === 0 ? (
          <div className="economy-panel-empty" data-testid="economy-panel-empty">
            <p className="economy-panel-empty__title">这个世界还没有任何市场</p>
            <p className="economy-panel-empty__why">
              这是空，不是读不出来：经济层已经完整返回，只是它的市场列表是空的。JOB-0077 的
              <code className="economy-mono"> Mutation::OpenMarket </code>
              才会开出第一个市场。
            </p>
          </div>
        ) : (
          <>
            <div className="economy-table-scroll">
              <table className="economy-table" data-testid="economy-market-table">
                <caption className="economy-table__caption">
                  已挂牌在前、未挂牌在后；点一行（或行首的按钮）展开这个市场的货架。
                </caption>
                <thead>
                  <tr>
                    <th scope="col">地点</th>
                    <th scope="col">所属区域</th>
                    <th scope="col">挂牌</th>
                    <th scope="col" className="economy-table__num">
                      税率
                    </th>
                    <th scope="col" className="economy-table__num">
                      货品
                    </th>
                  </tr>
                </thead>
                {groups.map((group) => (
                  <tbody
                    key={group.key}
                    data-chartered-group={group.chartered ? 'true' : 'false'}
                  >
                    <tr className="economy-table__group-row">
                      <th scope="colgroup" colSpan={5}>
                        {group.title}
                        <span className="economy-panel__count">{group.rows.length}</span>
                      </th>
                    </tr>
                    {group.rows.map((market, offsetInGroup) => {
                      const index = group.offset + offsetInGroup;
                      const chartered = market.chartered_at !== null;
                      const open = expanded.has(market.location);
                      const tax = formatTaxBp(market.tax_bp);
                      return (
                        <Fragment key={market.location}>
                          <tr
                            className="economy-market"
                            data-testid={`economy-market-row-${index}`}
                            data-chartered={chartered ? 'true' : 'false'}
                            data-expanded={open ? 'true' : 'false'}
                            onClick={() => {
                              toggle(market.location);
                            }}
                          >
                            <td>
                              <button
                                type="button"
                                className="economy-market__toggle"
                                aria-expanded={open}
                                data-testid={`economy-market-toggle-${index}`}
                                onClick={(event) => {
                                  // 行本身也切换；按钮自己再冒泡一次会变成「点了两下」，所以拦在这里。
                                  event.stopPropagation();
                                  toggle(market.location);
                                }}
                              >
                                <span className="economy-market__caret" aria-hidden="true">
                                  {open ? '▾' : '▸'}
                                </span>
                                <EntityRef name={market.location_name} id={market.location} />
                              </button>
                            </td>
                            <td>
                              {market.region_name.trim().length === 0 ? (
                                <span className="economy-panel__note">{NOT_MEASURED}</span>
                              ) : (
                                market.region_name
                              )}
                            </td>
                            <td
                              className="economy-market__chartered"
                              data-testid={`economy-market-chartered-${index}`}
                            >
                              {chartered ? (
                                <>
                                  已挂牌{' '}
                                  {/* tick 是机器值：原样输出十进制字符串，不做三位分组。 */}
                                  <code className="economy-mono">{market.chartered_at}</code>
                                </>
                              ) : (
                                <span className="economy-market__unchartered">未挂牌</span>
                              )}
                            </td>
                            <td
                              className="economy-table__num"
                              data-testid={`economy-market-tax-${index}`}
                            >
                              {tax}
                            </td>
                            <td
                              className="economy-table__num"
                              data-testid={`economy-market-goods-count-${index}`}
                            >
                              {market.goods.length}
                            </td>
                          </tr>
                          {open ? (
                            <tr className="economy-goods-row">
                              <td colSpan={5} data-testid={`economy-market-goods-${index}`}>
                                <GoodsLedger market={market} index={index} />
                              </td>
                            </tr>
                          ) : null}
                        </Fragment>
                      );
                    })}
                  </tbody>
                ))}
              </table>
            </div>

            <div className="economy-stock" data-testid="economy-stock-totals">
              <span className="economy-stock__item">
                <span className="economy-panel__note">全市场粮食库存</span>
                <span className="economy-stock__value" data-testid="economy-stock-grain">
                  {formatQuantity(view.total_grain_stock_g)}
                </span>
                <span className="economy-panel__note">克</span>
              </span>
              <span className="economy-stock__item">
                <span className="economy-panel__note">全市场成品餐库存</span>
                <span className="economy-stock__value" data-testid="economy-stock-meal">
                  {formatQuantity(view.total_meal_stock_g)}
                </span>
                <span className="economy-panel__note">克</span>
              </span>
            </div>
          </>
        )}
      </div>

      {/* ------------------------------------------------------- 4. 货物目录 */}
      <div className="economy-panel__section" data-testid="economy-catalog">
        <div className="economy-flow__head">
          <h3 className="economy-panel__caption">货物目录</h3>
          <span className="economy-panel__count" data-testid="economy-catalog-count">
            {catalogCount}
          </span>
        </div>

        {catalogGroups.length === 0 ? (
          <div className="economy-panel-empty" data-testid="economy-catalog-empty">
            <p className="economy-panel-empty__title">规格表里没有一种货</p>
            <p className="economy-panel-empty__why">
              这是空，不是读不出来：目录由资产表编译进来，空目录说明这一版内容里没有货物定义。
            </p>
          </div>
        ) : (
          <div className="economy-table-scroll">
            <table className="economy-table" data-testid="economy-catalog-table">
              <caption className="economy-table__caption">
                按类别分组、组内按 code 升序。基准价是库存正好等于目标库存时的每克价格；每吨价把不同质量的货折到同一把尺子上，只在同一货币下可比。
              </caption>
              <thead>
                <tr>
                  <th scope="col">名称</th>
                  <th scope="col">类别</th>
                  <th scope="col" className="economy-table__num">基准价（每克）</th>
                  <th scope="col" className="economy-table__num">每吨价</th>
                  <th scope="col" className="economy-table__num">营养千分比</th>
                  <th scope="col" className="economy-table__num">保质（天）</th>
                  <th scope="col" className="economy-table__num">单位质量</th>
                </tr>
              </thead>
              {catalogGroups.map((group) => (
                <tbody key={group.key}>
                  <tr className="economy-table__group-row">
                    <th scope="colgroup" colSpan={7}>
                      {group.title}
                      <span className="economy-panel__count">{formatQuantity(group.rows.length)}</span>
                    </th>
                  </tr>
                  {group.rows.map((row) => (
                    <tr
                      key={`${group.key}-${row.code}`}
                      data-testid={`economy-catalog-row-${row.code}`}
                      data-mass-known={toFiniteNumber(row.mass_kg_per_unit) === 0 ? 'false' : 'true'}
                    >
                      <td>
                        <span className="economy-good__name">
                          {row.name_zh.length > 0 ? row.name_zh : row.name}
                        </span>
                        <code className="economy-mono economy-good__code">{row.name}</code>
                      </td>
                      <td>
                        {CATEGORY_LABELS[row.category] ??
                          (row.category.length > 0 ? row.category : '未分类')}
                      </td>
                      <td className="economy-table__num">{formatQuantity(row.base_price)}</td>
                      <td className="economy-table__num" data-testid={`economy-catalog-tonne-${row.code}`}>
                        {toFiniteNumber(row.mass_kg_per_unit) === 0 ? (
                          <span className="economy-catalog__unknown-mass">质量未知</span>
                        ) : (
                          <>
                            {formatQuantity(row.base_price_per_tonne)}
                            <span className="economy-panel__note"> /吨</span>
                          </>
                        )}
                      </td>
                      <td className="economy-table__num">{formatNutritionPerMille(row.nutrition_bp)}</td>
                      <td className="economy-table__num">{formatShelfLife(row.perish_ticks)}</td>
                      <td className="economy-table__num">{formatUnitMass(row.mass_kg_per_unit)}</td>
                    </tr>
                  ))}
                </tbody>
              ))}
            </table>
          </div>
        )}

        <p className="economy-panel__note economy-good__unit-note" data-testid="economy-catalog-note">
          营养千分比由契约的「每克营养，基点」换算而来（基点 ÷ 10），0‰ 表示不能吃；保质期单位是天，0 天表示不腐坏。
          「每吨价」只在质量已知时才有意义：单位质量为 0 表示这件货按「份」计，这一栏写「质量未知」——
          <strong>未知不等于免费</strong>，所以不写 0。
        </p>
      </div>

      {/* ------------------------------------------------------- 5. 钱包表 */}
      <div className="economy-panel__section" data-testid="economy-purses">
        <div className="economy-flow__head">
          <h3 className="economy-panel__caption">钱包（按余额降序）</h3>
          <span className="economy-panel__count" data-testid="economy-purses-count">
            {purseCount}
          </span>
        </div>

        {purses.length === 0 ? (
          <p className="economy-panel__note" data-testid="economy-purses-empty">
            这个世界的账本上还没有任何钱包。
          </p>
        ) : (
          <div className="economy-table-scroll">
            <table className="economy-table" data-testid="economy-purse-table">
              <caption className="economy-table__caption">
                余额高的在前；死者不删钱包，所以「已故」也是一行。
              </caption>
              <thead>
                <tr>
                  <th scope="col">名称</th>
                  <th scope="col" className="economy-table__num">
                    金额
                  </th>
                  <th scope="col">存活</th>
                </tr>
              </thead>
              <tbody>
                {purses.map((purse, index) => (
                  <tr
                    key={purse.being}
                    className="economy-purse"
                    data-testid={`economy-purse-row-${index}`}
                    data-alive={purse.alive ? 'true' : 'false'}
                  >
                    <td>
                      <span className="economy-purse__rank">{index + 1}</span>
                      <EntityRef name={purse.name} id={purse.being} />
                    </td>
                    <td
                      className="economy-table__num"
                      data-testid={`economy-purse-money-${index}`}
                    >
                      {formatQuantity(purse.money)}
                    </td>
                    <td>
                      {purse.alive ? (
                        <span className="economy-purse__alive">在世</span>
                      ) : (
                        <span
                          className="economy-purse__dead"
                          data-testid={`economy-purse-dead-${index}`}
                        >
                          已故
                        </span>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}

        {/* 截断必须写在表尾：窗口内的数字不能被当成全部。 */}
        <p
          className="economy-purses__window"
          data-testid={truncated ? 'economy-purses-truncated' : 'economy-purses-complete'}
        >
          {truncated ? (
            <>
              共 {purseCount} 个钱包，这里列出前 {purses.length} 个。这是后端截断后的窗口，
              不是全部；上面列出的金额之和不等于「居民手中的钱」。
            </>
          ) : (
            <>共 {purseCount} 个钱包，这里全部列出。</>
          )}
        </p>
      </div>
    </section>
  );
}

interface GoodsLedgerProps {
  readonly market: MarketRow;
  readonly index: number;
}

/**
 * 一个市场的货架。
 *
 * 列头写「上一 tick」是硬要求：这两个量是上一 tick 的流量，不是累计库存的另一种写法。
 */
function GoodsLedger({ market, index }: GoodsLedgerProps) {
  if (market.goods.length === 0) {
    return (
      <p className="economy-panel__note" data-testid={`economy-market-goods-empty-${index}`}>
        这个市场没有货品。
      </p>
    );
  }
  return (
    <>
      <div className="economy-table-scroll">
        <table
          className="economy-table economy-table--goods"
          data-testid={`economy-goods-table-${index}`}
        >
          <caption className="economy-table__caption">
            产出与消耗是上一 tick 的流量，不是累计；价格是模型内部刻度，不是货币单位。
          </caption>
          <thead>
            <tr>
              <th scope="col">货品</th>
              <th scope="col" className="economy-table__num">
                库存（克）
              </th>
              <th scope="col" className="economy-table__num">
                上一 tick 产出（克）
              </th>
              <th scope="col" className="economy-table__num">
                上一 tick 消耗（克）
              </th>
              <th scope="col" className="economy-table__num">
                价格（内部刻度）
              </th>
            </tr>
          </thead>
          <tbody>
            {market.goods.map((good, goodIndex) => {
              const stock = toFiniteNumber(good.stock_g);
              const price = toFiniteNumber(good.price);
              const display = goodDisplayName(good);
              return (
                <tr
                  key={`${good.code}-${good.name}`}
                  className="economy-good"
                  data-testid={`economy-good-row-${index}-${goodIndex}`}
                  data-empty={stock === 0 ? 'true' : 'false'}
                >
                  <td>
                    <span className="economy-good__name">{display.label}</span>
                    {display.mapped ? (
                      <code className="economy-mono economy-good__code">{display.raw}</code>
                    ) : null}
                  </td>
                  <td
                    className="economy-table__num"
                    data-testid={`economy-good-stock-${index}-${goodIndex}`}
                  >
                    {formatQuantity(good.stock_g)}
                  </td>
                  <td className="economy-table__num">{formatQuantity(good.produced_last_g)}</td>
                  <td className="economy-table__num">{formatQuantity(good.consumed_last_g)}</td>
                  <td className="economy-table__num">
                    {formatQuantity(good.price)}
                    {price === 0 ? (
                      <span className="economy-good__never-quoted">从未报价</span>
                    ) : null}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
      <p className="economy-panel__note economy-good__unit-note">
        价格是模型内部刻度，不是货币单位：模型里没有货币单位名，所以这一列只写刻度数字。
      </p>
    </>
  );
}
