/**
 * 生态层面板：`world_state_view` 里 `layer = "ecology"` 的那一份。
 *
 * ## 纯展示
 *
 * 取值、加载态、错误态都在容器里；这里只接一个解码好的 `view`，没有请求、没有
 * 本地状态（连展开/排序都没有——见文件末尾的说明）。
 *
 * ## 三件必须诚实的事
 *
 * 1. `trophic_code` 是营养级**编号**（`u8`），**模型里没有名字表**。界面上只写
 *    「营养级 0」，不写「生产者」——那是界面猜的。要写对照表就必须标注成界面约定，
 *    这里干脆不写，只回显编号。
 * 2. 占比的分母是 `total_biomass_g`（宿主按 `biomass` 表求和，**包含名册之外的键**），
 *    不是「名册里那几行的和」。两者可能不等，所以页面上把分母写出来。
 * 3. `bigint` 只是生成物的声明：Rust 侧是裸 `i64`，serde 发 JSON number，运行时
 *    实际是 `number`。数量字段按 `number | bigint` 处理，只经 `String()` 出字面量，
 *    绝不跨类型做算术（`bigint + number` 会抛 TypeError）；算占比前先逐个转 number
 *    （克上界 1e12，远小于 2^53），分母为 0 时显示 `—` 而不是 `0%`。
 *
 * ## 为什么数值格式化从 GeographyPanel 导入
 *
 * 写作用域只允许本目录下五个文件，没有单独的 `numeric.ts`。数值格式化（`asLiteral`
 * / `ratioPercent` / `formatPercent` / `shortId`）必须只有一份实现——两份迟早会在
 * 「容量为 0 显示什么」这种细节上分叉——所以唯一实现在 GeographyPanel.tsx 里并导出，
 * 本文件按需引入。
 */
import type { SpeciesRow, TrophicRow } from '@worldcreation/contracts';
import type { EcologyView } from '@worldcreation/contracts';

import {
  NOT_MEASURED,
  asLiteral,
  formatPercent,
  ratioPercent,
  shortId,
} from './GeographyPanel';
import './geo.css';

/** 营养级编号的显示形式。编号没有名字表，所以不加任何译名。 */
function trophicLabel(code: number): string {
  return `营养级 ${asLiteral(code)}`;
}

/** 百分比条的宽度（0..100 的字符串片段）。超出 100 时只夹住**条**，文字照实写。 */
function barWidth(percent: number | null): string {
  if (percent === null) {
    return '0%';
  }
  // 与文字用同一个一位小数，条和数字就不会互相打架。
  const rounded = Number(percent.toFixed(1));
  return `${Math.min(100, Math.max(0, rounded))}%`;
}

interface IdCellProps {
  readonly id: string;
  readonly testId: string;
}

/** 物种 id 格：前 6 位 + 省略号，`title` 是完整值。 */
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

interface TrophicRowViewProps {
  readonly row: TrophicRow;
  readonly index: number;
  readonly totalBiomass: number | bigint;
}

/** 营养级汇总里的一行：编号、物种数、生物量，以及一根按占比伸缩的横条。 */
function TrophicLine({ row, index, totalBiomass }: TrophicRowViewProps) {
  const percent = ratioPercent(row.biomass_g, totalBiomass);
  return (
    <tr data-testid={`ecology-trophic-row-${index}`} data-trophic-code={row.trophic_code}>
      <td data-testid={`ecology-trophic-code-${index}`}>{trophicLabel(row.trophic_code)}</td>
      <td data-testid={`ecology-trophic-species-${index}`}>{asLiteral(row.species)}</td>
      <td data-testid={`ecology-trophic-biomass-${index}`}>
        <span className="geo-num">{asLiteral(row.biomass_g)}</span>
      </td>
      <td data-testid={`ecology-trophic-percent-${index}`}>
        <span className="eco-percent-text">{formatPercent(percent)}</span>
        {/*
         * 条只表达比例，不承载文字信息（数字就在旁边），所以 aria-hidden。
         * 总和为 0 时 data-percent="none"，条宽 0——读起来是「算不出来」而不是 0%。
         */}
        <span className="eco-bar" aria-hidden="true">
          <span
            className="eco-bar__fill"
            data-testid={`ecology-trophic-bar-${index}`}
            data-percent={percent === null ? 'none' : percent.toFixed(1)}
            style={{ width: barWidth(percent) }}
          />
        </span>
      </td>
    </tr>
  );
}

interface SpeciesLineProps {
  readonly row: SpeciesRow;
  readonly index: number;
  readonly totalBiomass: number | bigint;
}

/** 物种表里的一行。 */
function SpeciesLine({ row, index, totalBiomass }: SpeciesLineProps) {
  const percent = ratioPercent(row.biomass_g, totalBiomass);
  return (
    <tr data-testid={`ecology-species-row-${index}`}>
      <td>
        <IdCell id={row.id} testId={`ecology-species-id-${index}`} />
      </td>
      <td data-testid={`ecology-species-name-${index}`}>
        {row.name.trim().length > 0 ? row.name : <span className="geo-muted">无名字</span>}
      </td>
      <td data-testid={`ecology-species-trophic-${index}`}>{trophicLabel(row.trophic_code)}</td>
      <td data-testid={`ecology-species-biomass-${index}`}>
        <span className="geo-num">{asLiteral(row.biomass_g)}</span>
      </td>
      <td data-testid={`ecology-species-percent-${index}`}>
        <span className="eco-percent-text">{formatPercent(percent)}</span>
      </td>
    </tr>
  );
}

export interface EcologyPanelProps {
  readonly view: EcologyView;
}

export function EcologyPanel({ view }: EcologyPanelProps) {
  const { species, biomass_by_trophic: trophicRows } = view;
  const totalBiomass = view.total_biomass_g;

  return (
    <section className="panel eco-panel" data-testid="ecology-panel">
      <h2>生态层</h2>
      <p className="panel__note">
        command <code>world_state_view</code> · layer <code>ecology</code>。营养级是模型里的
        <code>u8</code> 编号，没有名字表，所以这里只显示「营养级 N」，不翻译成生产者／消费者。
      </p>

      {/* 顶部两个数字卡：物种数、总生物量。 */}
      <ul className="eco-metrics" data-testid="ecology-metrics">
        <li className="eco-metric" data-testid="ecology-metric-species">
          <p className="eco-metric__title">物种数（状态自报）</p>
          <p className="eco-metric__value">{asLiteral(view.species_count)}</p>
          {/*
           * 自报计数与名册行数可能不等（名册只含有名字的条目）。两者都写出来，
           * 不拿一个去替另一个。data-roster-count 让测试能只看数字。
           */}
          <span
            className="eco-metric__aside"
            data-testid="ecology-metric-species-roster"
            data-roster-count={species.length}
          >
            名册 {asLiteral(species.length)} 行
          </span>
        </li>
        <li className="eco-metric" data-testid="ecology-metric-biomass">
          <p className="eco-metric__title">总生物量（克）</p>
          <p className="eco-metric__value">{asLiteral(totalBiomass)}</p>
          <span className="eco-metric__aside">按 biomass 表求和，含名册之外的键</span>
        </li>
      </ul>

      {/* 空态：与「读不出来」分开说清楚。容器负责错误态，这里不给任何失败措辞。 */}
      {species.length === 0 ? (
        <div className="eco-empty" data-testid="ecology-panel-empty">
          <p className="eco-empty__title">这个世界还没有登记物种</p>
          <p className="eco-empty__why">
            这是空，不是读不出来：宿主已经回答了这个世界的生态层，只是模型里还没有任何物种。
            {trophicRows.length > 0
              ? ` 但营养级汇总里已有 ${asLiteral(trophicRows.length)} 行，见下面。`
              : ''}
          </p>
        </div>
      ) : null}

      {/* 营养级汇总：每个编号一行，附物种数、生物量、占总生物量的百分比与横条。 */}
      {trophicRows.length > 0 ? (
        <>
          <h3 className="eco-section-title">营养级汇总</h3>
          <div className="eco-table-wrap">
            <table className="facts__table eco-table__grid" data-testid="ecology-trophic-table">
              <caption className="eco-table__caption">
                共 {asLiteral(trophicRows.length)} 个营养级，顺序与宿主一致（按编号升序）
              </caption>
              <thead>
                <tr>
                  <th scope="col">营养级</th>
                  <th scope="col">物种数</th>
                  <th scope="col">生物量（克）</th>
                  <th scope="col">占总生物量</th>
                </tr>
              </thead>
              <tbody>
                {trophicRows.map((row, index) => (
                  <TrophicLine
                    key={`${row.trophic_code}-${index}`}
                    row={row}
                    index={index}
                    totalBiomass={totalBiomass}
                  />
                ))}
              </tbody>
            </table>
          </div>
          {/* 分母写出来，读的人才知道 88.2% 是除以什么。 */}
          <p className="hint" data-testid="ecology-percent-note">
            占比的分母是 total_biomass_g（{asLiteral(totalBiomass)} 克）；分母为 0 时显示 —。
          </p>
        </>
      ) : null}

      {/* 物种表：名称、营养级、生物量、占比。 */}
      {species.length > 0 ? (
        <>
          <h3 className="eco-section-title">物种</h3>
          <div className="eco-table-wrap">
            <table className="facts__table eco-table__grid" data-testid="ecology-species-table">
              <caption className="eco-table__caption">
                共 {asLiteral(species.length)} 行，顺序与宿主返回一致（状态里的插入顺序）
              </caption>
              <thead>
                <tr>
                  <th scope="col">物种 id</th>
                  <th scope="col">名称</th>
                  <th scope="col">营养级</th>
                  <th scope="col">生物量（克）</th>
                  <th scope="col">占总生物量</th>
                </tr>
              </thead>
              <tbody>
                {species.map((row, index) => (
                  <SpeciesLine
                    key={`${row.id}-${index}`}
                    row={row}
                    index={index}
                    totalBiomass={totalBiomass}
                  />
                ))}
              </tbody>
            </table>
          </div>
        </>
      ) : null}
    </section>
  );
}
