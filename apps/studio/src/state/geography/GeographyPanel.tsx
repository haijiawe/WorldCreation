/**
 * 地理层面板：`world_state_view`（宿主第 31 条命令）里 `layer = "geography"` 的那一份。
 *
 * ## 纯展示
 *
 * 容器负责取数、加载态、错误态；这里只接一个已经解码好的 `view`，不发请求、
 * 不持有请求状态。唯一的本地状态是「格子怎么画」这类纯视觉计算，没有 useState。
 *
 * ## 四件必须诚实的事
 *
 * 1. `climate_code` 是 `u8` 编号，**模型里没有名字表**。界面上只写「气候 3」，
 *    绝不翻译成「热带雨林」——那是编的。对照表要写就必须标明是界面约定，这里
 *    干脆不做对照，只回显编号。
 * 2. `x` / `y` 是**栅格坐标**，不是经纬度。栅格图只是把 `(x, y)` 摆成
 *    `grid_rows` × `grid_columns` 的方格，坐标原点在左上角，除此之外没有地理含义。
 * 3. `regen_per_tick_g` 的字面意思是「每 tick」，但资源系统实际
 *    `RUN_EVERY_TICKS = 6`（见 `crates/world-sim/src/systems/resource_system.rs:29`），
 *    所以列头写「每 6 tick 再生」，不写「每 tick」。
 * 4. 生成物把 i64 声明成 `bigint`，但 Rust 侧是裸 `i64`、serde 发 JSON number，
 *    **运行时实际是 number**。数量字段一律按 `number | bigint` 处理，并且只经
 *    `String(value)` 出字面量：跨类型算术（`bigint + number`）会抛 TypeError。
 *
 * ## 无障碍：栅格图整体 aria-hidden
 *
 * 下面两张表已经是完整信息（每一条 region / location 都在表里），栅格图只是
 * 「一眼看出疏密」的视觉辅助。把每格做成真按钮会往 Tab 链里塞进几十个停靠点，
 * 而读屏用户从按钮里也得不到比表格更多的信息，所以整块栅格 `aria-hidden`，
 * 由表格承担可读性。
 */
import type { ReactNode } from 'react';

import type { GeographyView, RegionRow } from '@worldcreation/contracts';

import './geo.css';

/** 宿主没给值时的占位：与「测量到的 0」必须长得不一样。 */
export const NOT_MEASURED = '未测量';

/**
 * 数量字段的运行时类型。
 *
 * 契约里是 `bigint`，而 serde 发的是 JSON number；两个都得能接受，所以这里
 * 显式列出联合类型，读代码的人一眼能看到这层谎言。
 */
export type WireInt = number | bigint;

/**
 * 数字字面量。**只用 `String()`**：`${1n}` 与 `${1}` 都得到 `"1"`，而一旦
 * 混进算术（`a + b`），bigint 与 number 混用就会抛 TypeError。
 * 非有限数（NaN / Infinity）不当成读数，显示「未测量」。
 */
export function asLiteral(value: WireInt | null | undefined): string {
  if (typeof value === 'bigint') {
    return value.toString();
  }
  if (typeof value === 'number') {
    return Number.isFinite(value) ? String(value) : NOT_MEASURED;
  }
  return NOT_MEASURED;
}

/**
 * 只有算占比时才把值转成 number。克的数量级上界是 1e12，远小于 2^53，
 * 所以这条转换在本层的取值范围内不丢精度；转不成有限数就是「算不出来」。
 */
function asRatioNumber(value: WireInt | null | undefined): number | null {
  if (typeof value === 'number') {
    return Number.isFinite(value) ? value : null;
  }
  if (typeof value === 'bigint') {
    const converted = Number(value);
    return Number.isFinite(converted) ? converted : null;
  }
  return null;
}

/**
 * 占比（0..100 的普通 number）。分母为 0、为负或缺失时返回 `null`，
 * 界面据此显示 `—`：容量为 0 的占比不是 0%，是「算不出来」。
 */
export function ratioPercent(
  part: WireInt | null | undefined,
  whole: WireInt | null | undefined,
): number | null {
  const numerator = asRatioNumber(part);
  const denominator = asRatioNumber(whole);
  if (numerator === null || denominator === null || denominator <= 0) {
    return null;
  }
  return (numerator / denominator) * 100;
}

/** 一位小数的百分比；`null`（算不出来）显示 `—`。 */
export function formatPercent(percent: number | null): string {
  return percent === null ? '—' : `${percent.toFixed(1)}%`;
}

/** 表格里 id 保留的尾部长度。
 *
 * 取尾部而不是头部：base32 的 `EntityId` 把实体种类放在高 8 位，所以同一张表里
 * 所有 region 的 id 前几位一模一样（实测 9 个区域全是 `AIAAAA…`、18 个地点全是
 * `AJAAAA…`）。截头部等于把唯一能区分的计数器丢掉，读者看到的是 9 个同一个词。 */
const ID_TAIL = 6;

/** 26 字符的 id → `…` + 后 6 位；短 id 原样返回。完整 id 在 `title` 与表格里。 */
export function shortId(value: string): string {
  const trimmed = value.trim();
  if (trimmed.length <= ID_TAIL) {
    return trimmed;
  }
  return `…${trimmed.slice(-ID_TAIL)}`;
}

/**
 * 一格最多画多少格。region 坐标是生成器给的小整数，正常世界只有几十格；
 * 万一某份数据把坐标写成 200×200，画四万个 div 会把窗口卡死。超预算时只留
 * 表格并明说不画图——表格是完整的，所以这不是隐瞒。
 */
const GRID_CELL_BUDGET = 1024;

/** 栅格格子里的名字：格子放得下就不用截。
 *
 * 上一版一律取前 3 字，于是「tropical_rainforest 1」全变成「tro…」，同一格里
 * 三行看着像同一个地方。这里只在真的超过 22 字时才截，且保留尾部（区域名尾部
 * 通常是序号，那是区分点）。 */
const CELL_LABEL_MAX = 22;

function cellLabel(name: string): string {
  const trimmed = name.trim();
  if (trimmed.length === 0) {
    return '无名字';
  }
  if (trimmed.length <= CELL_LABEL_MAX) {
    return trimmed;
  }
  const head = trimmed.slice(0, CELL_LABEL_MAX - 7);
  const tail = trimmed.slice(-6);
  return `${head}…${tail}`;
}

/** 栅格格子的 `title`：悬停时给出这一格的全部信息。 */
function describeRegion(region: RegionRow): string {
  const name = region.name.trim() || shortId(region.id);
  return (
    `${name}（坐标 ${asLiteral(region.x)}, ${asLiteral(region.y)}）` +
    ` · 气候 ${asLiteral(region.climate_code)}` +
    ` · 地点 ${asLiteral(region.location_count)}` +
    ` · 活人 ${asLiteral(region.alive_beings)}` +
    ` · 容量 ${asLiteral(region.food_capacity_g)} 克`
  );
}

/**
 * 声明的栅格尺寸与实际坐标取大者。
 *
 * 正常情况下 `grid_columns === max(x) + 1`（契约保证）。万一 payload 不自洽，
 * 以声明值画会把真实存在的 region 藏到图外——那是撒谎；所以取两者最大值，
 * 保证「有 region 就一定有格子」。
 */
function gridSize(declared: number, maxCoordinate: number): number {
  const fromDeclared = Number.isFinite(declared) ? Math.max(0, Math.trunc(declared)) : 0;
  return Math.max(fromDeclared, maxCoordinate + 1);
}

interface IdCellProps {
  readonly id: string;
  readonly testId: string;
}

/** 表格里的 id 格：显示 6 位前缀，`title` 里是完整值。 */
function IdCell({ id, testId }: IdCellProps) {
  const full = id.trim();
  if (full.length === 0) {
    return <span className="geo-muted">{NOT_MEASURED}</span>;
  }
  return (
    <code className="geo-id" title={full} data-testid={testId}>
      {shortId(full)}
    </code>
  );
}

interface StockCellProps {
  readonly stock: WireInt | null | undefined;
  readonly capacity: WireInt | null | undefined;
  readonly pctTestId: string;
}

/** 「库存 / 容量（占比）」；容量为 0 时占比是 `—`，不是 `0%`。 */
function StockCell({ stock, capacity, pctTestId }: StockCellProps) {
  const percent = ratioPercent(stock, capacity);
  return (
    <>
      <span className="geo-num">{asLiteral(stock)}</span>
      <span className="geo-sep"> / </span>
      <span className="geo-num">{asLiteral(capacity)}</span>
      <span className="geo-pct" data-testid={pctTestId}>
        （{formatPercent(percent)}）
      </span>
    </>
  );
}

export interface GeographyPanelProps {
  readonly view: GeographyView;
}

export function GeographyPanel({ view }: GeographyPanelProps) {
  const { regions, locations, cities } = view;
  // 只在算占比处转 number；出字面量一律走 asLiteral。
  const totalPercent = ratioPercent(view.total_food_stock_g, view.total_food_capacity_g);

  // 先按 (x, y) 分桶：同一格可能有多个 region，任务要求它们都出现。
  const byCell = new Map<string, RegionRow[]>();
  let maxX = -1;
  let maxY = -1;
  for (const region of regions) {
    const key = `${region.x},${region.y}`;
    const bucket = byCell.get(key);
    if (bucket === undefined) {
      byCell.set(key, [region]);
    } else {
      bucket.push(region);
    }
    if (Number.isFinite(region.x)) {
      maxX = Math.max(maxX, region.x);
    }
    if (Number.isFinite(region.y)) {
      maxY = Math.max(maxY, region.y);
    }
  }

  const columns = gridSize(view.grid_columns, maxX);
  const rows = gridSize(view.grid_rows, maxY);
  const cellCount = columns * rows;

  const cells: ReactNode[] = [];
  for (let y = 0; y < rows; y += 1) {
    for (let x = 0; x < columns; x += 1) {
      const bucket = byCell.get(`${x},${y}`) ?? [];
      const hasRegion = bucket.length > 0;
      cells.push(
        <div
          key={`${x}-${y}`}
          className={hasRegion ? 'geo-grid__cell' : 'geo-grid__cell geo-grid__cell--empty'}
          data-testid={`geography-grid-cell-${x}-${y}`}
          data-has-region={hasRegion ? 'true' : 'false'}
          data-region-count={bucket.length}
          title={hasRegion ? bucket.map(describeRegion).join('\n') : `这里没有区域（${x}, ${y}）`}
        >
          {hasRegion ? (
            bucket.map((region) => (
              <span className="geo-grid__entry" key={region.id}>
                <span className="geo-grid__name">{cellLabel(region.name)}</span>
                <span className="geo-grid__beings">{asLiteral(region.alive_beings)}</span>
              </span>
            ))
          ) : (
            <span className="geo-grid__none">·</span>
          )}
        </div>,
      );
    }
  }

  return (
    <section className="panel geo-panel" data-testid="geography-panel">
      <h2>地理层</h2>
      <p className="panel__note">
        command <code>world_state_view</code> · layer <code>geography</code>。坐标是
        <strong>栅格坐标</strong>（原点左上、一格一个 region），不是经纬度；气候是模型里的
        <code>u8</code> 编号，没有名字表，所以这里只显示编号，不翻译成气候类型。
        城市是独立的 <code>City</code> 实体，地点仍只挂区域；「现实参照」只是气候带的
        现实城市类比，不是世界坐标。
      </p>

      {/* 四个数字卡：城市数、区域数、地点数、总库存 / 总容量（占比）。 */}
      <ul className="geo-metrics" data-testid="geography-metrics">
        <li className="geo-metric" data-testid="geography-metric-cities">
          <p className="geo-metric__title">城市数</p>
          <p className="geo-metric__value">{asLiteral(cities.length)}</p>
        </li>
        <li className="geo-metric" data-testid="geography-metric-regions">
          <p className="geo-metric__title">区域数</p>
          <p className="geo-metric__value">{asLiteral(regions.length)}</p>
        </li>
        <li className="geo-metric" data-testid="geography-metric-locations">
          <p className="geo-metric__title">地点数</p>
          <p className="geo-metric__value">{asLiteral(locations.length)}</p>
        </li>
        <li className="geo-metric" data-testid="geography-metric-food">
          <p className="geo-metric__title">总库存 / 总容量（克）</p>
          <p className="geo-metric__value" data-testid="geography-metric-food-value">
            {asLiteral(view.total_food_stock_g)}
            <span className="geo-sep"> / </span>
            {asLiteral(view.total_food_capacity_g)}
            <span className="geo-pct" data-testid="geography-metric-food-pct">
              （{formatPercent(totalPercent)}）
            </span>
          </p>
        </li>
      </ul>

      {/*
       * 空态：regions 为空。这里必须把「空」和「读不出来」分开写清楚——
       * 容器那边才有错误态，本面板只负责不把「没有记录」渲染成故障。
       */}
      {regions.length === 0 ? (
        <div className="geo-empty" data-testid="geography-panel-empty">
          <p className="geo-empty__title">这个世界还没有区域</p>
          <p className="geo-empty__why">
            这是空，不是读不出来：宿主已经回答了这个世界的地理层，只是模型里还没有任何区域。
            {locations.length > 0
              ? ` 但已经登记了 ${asLiteral(locations.length)} 个地点，见下面的地点表。`
              : ''}
          </p>
        </div>
      ) : null}

      {/* 栅格图：视觉辅助，整块 aria-hidden；信息由下面的表格承担。 */}
      {columns > 0 && rows > 0 ? (
        <>
          <h3 className="geo-section-title">栅格图（{asLiteral(rows)} 行 × {asLiteral(columns)} 列）</h3>
          {cellCount > GRID_CELL_BUDGET ? (
            <p className="hint" data-testid="geography-grid-capped">
              栅格是 {asLiteral(rows)} 行 × {asLiteral(columns)} 列（共 {asLiteral(cellCount)} 格），
              超过 {asLiteral(GRID_CELL_BUDGET)} 格就不再画方格图；下面的表格仍然是完整的。
            </p>
          ) : (
            <div className="geo-grid-wrap" data-testid="geography-grid-wrap">
              {/*
               * aria-hidden 的理由见文件头：每格不是可聚焦控件，表格才是信息载体。
               * 列数内联给出（repeat(N, ...)），因为 CSS 变量不能在 repeat() 的
               * 计数位置稳定解析。
               */}
              <div
                className="geo-grid"
                data-testid="geography-grid"
                data-columns={columns}
                data-rows={rows}
                aria-hidden="true"
                style={{ gridTemplateColumns: `repeat(${columns}, minmax(4.5rem, 1fr))` }}
              >
                {cells}
              </div>
            </div>
          )}
          <p className="hint geo-grid-narrow" data-testid="geography-grid-narrow">
            窗口太窄，不画栅格图：下面的表格是同一份数据的完整形式。
          </p>
        </>
      ) : null}

      {/* 城市表：先讲清层级 Region → City → Location，再给每个城市的地点集合。 */}
      {cities.length > 0 ? (
        <>
          <h3 className="geo-section-title">城市</h3>
          <div className="geo-table-wrap">
            <table className="facts__table geo-table__grid" data-testid="geography-cities-table">
              <caption className="geo-table__caption">
                共 {asLiteral(cities.length)} 个城市，顺序与宿主返回一致（按 id 升序）。
                城市是独立实体，地点仍只挂区域；现实参照不是世界坐标。
              </caption>
              <thead>
                <tr>
                  <th scope="col">城市 id</th>
                  <th scope="col">名称</th>
                  <th scope="col">所属区域</th>
                  <th scope="col">地点数</th>
                  <th scope="col">活人</th>
                  <th scope="col">现实参照（国家 / 纬度 / 经度）</th>
                </tr>
              </thead>
              <tbody>
                {cities.map((city, index) => (
                  <tr key={`${city.id}-${index}`} data-testid={`geography-cities-row-${index}`}>
                    <td>
                      <IdCell id={city.id} testId={`geography-city-id-${index}`} />
                    </td>
                    <td data-testid={`geography-city-name-${index}`}>{city.name}</td>
                    <td data-testid={`geography-city-region-${index}`}>{city.region_name}</td>
                    <td data-testid={`geography-city-location-count-${index}`}>
                      {asLiteral(city.location_count)}
                    </td>
                    <td data-testid={`geography-city-beings-${index}`}>
                      {asLiteral(city.alive_beings)}
                    </td>
                    <td data-testid={`geography-city-reference-${index}`}>
                      {city.reference_name === null ? (
                        <span className="geo-muted">无现实参照</span>
                      ) : (
                        <>
                          {city.reference_name}（{city.reference_country_code ?? '—'}，
                          {city.reference_latitude_micro_deg === null
                            ? '—'
                            : (city.reference_latitude_micro_deg / 1_000_000).toFixed(2)}
                          °，
                          {city.reference_longitude_micro_deg === null
                            ? '—'
                            : (city.reference_longitude_micro_deg / 1_000_000).toFixed(2)}
                          °）
                        </>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </>
      ) : null}

      {/* 区域表：名称、坐标、气候编号、地点数、活人数、容量。 */}
      {regions.length > 0 ? (
        <>
          <h3 className="geo-section-title">区域</h3>
          <div className="geo-table-wrap">
            <table className="facts__table geo-table__grid" data-testid="geography-regions-table">
              <caption className="geo-table__caption">
                共 {asLiteral(regions.length)} 个区域，顺序与宿主返回一致（按 id 升序）
              </caption>
              <thead>
                <tr>
                  <th scope="col">区域 id</th>
                  <th scope="col">名称</th>
                  <th scope="col">坐标</th>
                  <th scope="col">气候</th>
                  <th scope="col">地点数</th>
                  <th scope="col">活人</th>
                  <th scope="col">容量（克）</th>
                </tr>
              </thead>
              <tbody>
                {regions.map((region, index) => (
                  <tr key={`${region.id}-${index}`} data-testid={`geography-regions-row-${index}`}>
                    <td>
                      <IdCell id={region.id} testId={`geography-region-id-${index}`} />
                    </td>
                    <td data-testid={`geography-region-name-${index}`}>
                      {region.name.trim().length > 0 ? (
                        region.name
                      ) : (
                        <span className="geo-muted">无名字</span>
                      )}
                    </td>
                    <td data-testid={`geography-region-coords-${index}`}>
                      <code className="geo-coords">
                        ({asLiteral(region.x)}, {asLiteral(region.y)})
                      </code>
                    </td>
                    <td data-testid={`geography-region-climate-${index}`}>
                      气候 {asLiteral(region.climate_code)}
                    </td>
                    <td data-testid={`geography-region-location-count-${index}`}>
                      {asLiteral(region.location_count)}
                    </td>
                    <td data-testid={`geography-region-beings-${index}`}>
                      {asLiteral(region.alive_beings)}
                    </td>
                    <td data-testid={`geography-region-capacity-${index}`}>
                      <span className="geo-num">{asLiteral(region.food_capacity_g)}</span>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </>
      ) : null}

      {/* 地点表：活人/座位、库存/容量、市场、挂牌 tick。 */}
      {locations.length > 0 ? (
        <>
          <h3 className="geo-section-title">地点</h3>
          <div className="geo-table-wrap">
            <table className="facts__table geo-table__grid" data-testid="geography-locations-table">
              <caption className="geo-table__caption">
                共 {asLiteral(locations.length)} 个地点，顺序与宿主返回一致（按 id 升序）
              </caption>
              <thead>
                <tr>
                  <th scope="col">地点 id</th>
                  <th scope="col">名称</th>
                  <th scope="col">所属区域</th>
                  <th scope="col">所属城市</th>
                  <th scope="col">活人 / 座位</th>
                  <th scope="col">库存 / 容量（克，占比）</th>
                  {/*
                   * 列头必须写清周期：字段名叫 regen_per_tick_g，但资源系统是
                   * 每 6 tick 跑一次（RUN_EVERY_TICKS = 6），写「每 tick」会让人
                   * 把再生量算成 6 倍。
                   */}
                  <th scope="col">每 6 tick 再生（克）</th>
                  <th scope="col">市场</th>
                  <th scope="col">挂牌 tick</th>
                </tr>
              </thead>
              <tbody>
                {locations.map((location, index) => {
                  const regionLabel = location.region_name.trim();
                  return (
                    <tr
                      key={`${location.id}-${index}`}
                      data-testid={`geography-locations-row-${index}`}
                      /* 颜色只是辅助，断言与读屏都靠这个属性：有市场 / 没市场。 */
                      data-has-market={location.has_market ? 'true' : 'false'}
                    >
                      <td>
                        <IdCell id={location.id} testId={`geography-location-id-${index}`} />
                      </td>
                      <td data-testid={`geography-location-name-${index}`}>
                        {location.name.trim().length > 0 ? (
                          location.name
                        ) : (
                          <span className="geo-muted">无名字</span>
                        )}
                      </td>
                      <td
                        data-testid={`geography-location-region-${index}`}
                        title={location.region}
                      >
                        {regionLabel.length > 0 ? (
                          regionLabel
                        ) : (
                          <code className="geo-id">{shortId(location.region)}</code>
                        )}
                      </td>
                      <td
                        data-testid={`geography-location-city-${index}`}
                        title={location.city ?? undefined}
                      >
                        {location.city_name === null ? (
                          <span className="geo-muted">未归属城市</span>
                        ) : (
                          location.city_name
                        )}
                      </td>
                      <td data-testid={`geography-location-beings-${index}`}>
                        <span className="geo-num">{asLiteral(location.alive_beings)}</span>
                        <span className="geo-sep"> / </span>
                        <span className="geo-num">{asLiteral(location.seats)}</span>
                      </td>
                      <td data-testid={`geography-location-stock-${index}`}>
                        <StockCell
                          stock={location.food_stock_g}
                          capacity={location.food_capacity_g}
                          pctTestId={`geography-location-stock-pct-${index}`}
                        />
                      </td>
                      <td data-testid={`geography-location-regen-${index}`}>
                        <span className="geo-num">{asLiteral(location.regen_per_tick_g)}</span>
                      </td>
                      <td data-testid={`geography-location-market-${index}`}>
                        {location.has_market ? (
                          <span className="geo-market">有市场</span>
                        ) : (
                          <span className="geo-muted">—</span>
                        )}
                      </td>
                      <td data-testid={`geography-location-chartered-${index}`}>
                        {location.chartered_at === null ? (
                          <span className="geo-muted">—</span>
                        ) : (
                          <code className="geo-tick">{location.chartered_at}</code>
                        )}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        </>
      ) : null}
    </section>
  );
}
