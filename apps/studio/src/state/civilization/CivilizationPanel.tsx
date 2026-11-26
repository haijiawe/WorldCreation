/**
 * 文明层：阶段、阶段轴、科技梯子、下一项科技卡。
 *
 * 纯展示组件：不发请求、不管加载与错误，容器把已经解好的 `CivilizationView` 传进来。
 *
 * 三条规矩：
 *
 * 1. **中文名永远紧挨 wire 名。** 徽标写「酋邦」，旁边一定跟着 `chiefdom`。日志、截图、
 *    报告里对不上的时候，能靠这一格回指到后端枚举。
 * 2. **不在这里算判定。** 阶段能不能跃迁、科技能不能发现，全部由
 *    `crates/world-sim` 里的系统决定；本面板只转述 DTO 里的数字与 `blocked_by`。
 *    所以界面上不出现任何「升级还需要 X」的自造阈值。
 * 3. **未识别的值原样显示。** 后端将来多一个 `blocked_by` 字面量，界面显示的是那个
 *    原始字符串，而不是「未知」两个字把信息吞掉。
 */
import { useState } from 'react';
import type { ReactNode } from 'react';

import type { CivilizationView, NextTechRow } from '@worldcreation/contracts';

import './civilization.css';

/**
 * 五个阶段的显示名。
 *
 * 数组下标就是 `stage_ordinal`（0..4），`wire` 是后端 `CivilizationStage::as_str()` 的
 * 原样输出。顺序与 `crates/world-sim/src/society.rs` 的 `CivilizationStage::ALL` 一致。
 */
const STAGE_LABELS: readonly { readonly wire: string; readonly label: string }[] = [
  { wire: 'band', label: '游团' },
  { wire: 'tribe', label: '部落' },
  { wire: 'chiefdom', label: '酋邦' },
  { wire: 'state', label: '国家' },
  { wire: 'empire', label: '帝国' },
];

/**
 * 科技梯子的中文名。
 *
 * 名字只影响可读性：wire 名（`fire` … `spaceflight`）来自
 * `crates/world-domain/src/tech.rs` 的 `TechNode::as_str()`，未收录的值会原样显示，
 * 不会因为这张表没写就消失。
 */
const TECH_LABELS: Readonly<Record<string, string>> = {
  fire: '火',
  agriculture: '农业',
  metallurgy: '冶金',
  writing: '文字',
  steam_power: '蒸汽动力',
  electricity: '电力',
  computing: '计算',
  spaceflight: '太空飞行',
};

/**
 * 科技梯子的项数（8）。
 *
 * 这个整数是 `crates/world-sim/src/society.rs` 里 `TECH_POPULATION_REQUIREMENT` 的长度，
 * 也就是梯子一共几级——DTO 只给「下一项是谁」，没给「一共几项」，而「后续还有几项」
 * 需要它。这里**只**镜像这一个长度：每个科技的人口门槛一个字都没有抄进 TS，界面上
 * 显示的每个门槛数字都来自 `next_tech.population_requirement`。
 */
const TECH_LADDER_LENGTH = 8;

/** 接触门的活人下限，出处 `world-sim/src/society.rs` 的 `TECH_CONTACT_POPULATION`。 */
const CONTACT_POPULATION = 10;

export interface CivilizationPanelProps {
  /** 文明层视图；这一层永远有 `stage`，因此没有空态。 */
  readonly view: CivilizationView;
}

/** 一个已知 wire 名对应的中文名；未收录返回 `null`（调用方负责原样显示）。 */
function knownLabel(table: Readonly<Record<string, string>>, wire: string): string | null {
  return Object.hasOwn(table, wire) ? table[wire] : null;
}

/** 阶段中文名；未识别的 wire 名不给中文，交给调用方显示原值。 */
function stageLabelOf(wire: string): string | null {
  return STAGE_LABELS.find((stage) => stage.wire === wire)?.label ?? null;
}

/**
 * 人口进度百分比，整数，封顶 100。
 *
 * 用 `floor` 而不是四舍五入：1999/2000 不能被画成 100%，否则进度条会先于门槛宣布
 * 「够了」。`population_requirement` 为 0 时没有比例可算，返回 `null`。
 */
function populationPercent(next: NextTechRow): number | null {
  const requirement = next.population_requirement;
  if (!Number.isFinite(requirement) || requirement <= 0) {
    return null;
  }
  const now = Number.isFinite(next.population_now) ? Math.max(0, next.population_now) : 0;
  return Math.min(100, Math.floor((now * 100) / requirement));
}

/**
 * `blocked_by` 的中文解释。
 *
 * 三个字面量抄自 `crates/app-api/src/state_view/civilization.rs`：
 * `"population"`、`"contact"`、`"none"`。其它值原样显示——那是后端新加的判据，
 * 界面不认识它，但必须让人看见它。
 */
function blockedExplanation(raw: string, next: NextTechRow): ReactNode {
  switch (raw) {
    case 'population': {
      const gap = Math.max(0, next.population_requirement - next.population_now);
      return (
        <>
          人口不够：当前 {next.population_now} 人，门槛 {next.population_requirement} 人，还差{' '}
          {gap} 人
        </>
      );
    }
    case 'contact':
      return (
        <>接触不足：没有任何一个地点住着 {CONTACT_POPULATION} 个活人（死者与已不存在的地点不计）</>
      );
    case 'none':
      return <>没有卡点：人口与接触两道门都已满足，等模拟器在下一 tick 判定发现</>;
    default:
      return (
        <>
          未识别的判据，原样显示：
          <code className="civ-mono">{raw.length > 0 ? raw : '（空字符串）'}</code>
        </>
      );
  }
}

/** 科技徽标里的「中文名 + wire 名 + 序号」，三者在任何一处都同时出现。 */
function TechTag({ tech, ordinal }: { readonly tech: string; readonly ordinal: number }) {
  const label = knownLabel(TECH_LABELS, tech);
  return (
    <>
      <span className="civ-tech__name">{label ?? '未知科技'}</span>
      <code className="civ-tech__wire">{tech}</code>
      <span className="civ-tech__ordinal">{ordinal}</span>
    </>
  );
}

/** 科技梯子：已解锁项按 `discovered` 给的顺序排出，未解锁的只留占位。 */
function TechLadder({
  discovered,
  next,
}: {
  readonly discovered: CivilizationView['discovered'];
  readonly next: NextTechRow | null;
}) {
  const [open, setOpen] = useState(true);
  const tail = next === null ? 0 : Math.max(0, TECH_LADDER_LENGTH - (next.ordinal + 1));

  return (
    <section className="civ-ladder" data-testid="civilization-tech-ladder" aria-label="科技梯子">
      <header className="civ-ladder__head">
        <h4 className="civ-section-title">科技梯子</h4>
        <span className="civ-ladder__count" data-testid="civilization-tech-count">
          已解锁 {discovered.length} / {TECH_LADDER_LENGTH}
        </span>
        <button
          type="button"
          className="civ-ladder__toggle"
          aria-expanded={open ? 'true' : 'false'}
          onClick={() => {
            setOpen((value) => !value);
          }}
        >
          {open ? '收起' : '展开'}
        </button>
      </header>

      {discovered.length === 0 ? (
        <p className="civ-hint" data-testid="civilization-no-tech">
          一项科技都还没有解锁
        </p>
      ) : null}

      {open ? (
        <ol className="civ-ladder__items">
          {discovered.map((row, index) => (
            // 顺序就是后端给的顺序：不排序、不去重，界面只负责照抄。
            <li
              className="civ-tech"
              key={`${row.ordinal}-${row.tech}-${index}`}
              data-testid={`civilization-tech-item-${index}`}
              data-ordinal={row.ordinal}
              data-state="discovered"
            >
              <TechTag tech={row.tech} ordinal={row.ordinal} />
            </li>
          ))}
          {next === null ? null : (
            <li
              className="civ-tech"
              data-testid="civilization-tech-item-next"
              data-ordinal={next.ordinal}
              data-state="locked"
            >
              <span className="civ-tech__state">未解锁</span>
              <TechTag tech={next.tech} ordinal={next.ordinal} />
            </li>
          )}
          {tail > 0 ? (
            <li
              className="civ-tech civ-tech--tail"
              data-testid="civilization-tech-tail"
              data-state="locked"
            >
              后续还有 {tail} 项
            </li>
          ) : null}
        </ol>
      ) : null}
    </section>
  );
}

export function CivilizationPanel({ view }: CivilizationPanelProps) {
  const ordinal = view.stage_ordinal;
  const wire = view.stage;
  const stageName = stageLabelOf(wire);
  const next = view.next_tech;
  // 只在 next_tech 存在时有比例；门槛为 0 时没有比例可算，界面印 `—`。
  const percent = next === null ? null : populationPercent(next);

  return (
    <section className="civ" data-testid="civilization-panel" aria-label="文明">
      {/* ---- 阶段卡 ------------------------------------------------------ */}
      <div className="civ-stage" data-testid="civilization-stage-card">
        <div className="civ-stage__headline">
          <span className="civ-stage__name" data-testid="civilization-stage-name">
            {stageName ?? '未知阶段'}
          </span>
          <code className="civ-stage__wire" data-testid="civilization-stage-wire">
            {wire}
          </code>
          <span className="civ-stage__ordinal" data-testid="civilization-stage-ordinal">
            序号 {ordinal}
          </span>
        </div>
        <div className="civ-stage__facts">
          <span className="civ-stage__fact" data-testid="civilization-stage-since">
            自 tick <code className="civ-mono">{view.stage_since_tick}</code> 起
          </span>
          <span className="civ-stage__fact">
            人口 <span className="civ-num" data-testid="civilization-stage-population">{view.population}</span>
          </span>
        </div>
      </div>

      {/* ---- 阶段轴 ------------------------------------------------------ */}
      <ol className="civ-axis" data-testid="civilization-stage-axis" aria-label="阶段进度">
        {STAGE_LABELS.map((stage, index) => {
          const reached = index <= ordinal;
          return (
            <li
              className="civ-axis__step"
              key={stage.wire}
              data-testid={`civilization-stage-step-${index}`}
              data-reached={reached ? 'true' : 'false'}
              data-current={index === ordinal ? 'true' : 'false'}
              aria-current={index === ordinal ? 'step' : undefined}
            >
              <span className="civ-axis__name">{stage.label}</span>
              <code className="civ-axis__wire">{stage.wire}</code>
              <span className="civ-axis__state">{reached ? '已达成' : '未达成'}</span>
            </li>
          );
        })}
      </ol>

      {ordinal >= STAGE_LABELS.length - 1 ? (
        <p className="civ-hint" data-testid="civilization-stage-top">
          已在最高阶段，没有下一阶段。
        </p>
      ) : (
        <p className="civ-hint" data-testid="civilization-stage-next-hint">
          下一阶段的进入条件不随本层下发：详见下一项科技的缺口。
        </p>
      )}

      {/* ---- 科技梯子 ---------------------------------------------------- */}
      <TechLadder discovered={view.discovered} next={next} />

      {/* ---- 下一项科技卡 ------------------------------------------------ */}
      {next === null ? (
        <p className="civ-all-tech" data-testid="civilization-all-tech">
          所有科技都已解锁
        </p>
      ) : (
        <section className="civ-next" data-testid="civilization-next-tech" aria-label="下一项科技">
          <h4 className="civ-section-title civ-next__title">
            下一项科技
            <span className="civ-next__tech">
              {knownLabel(TECH_LABELS, next.tech) ?? '未知科技'}
            </span>
            <code className="civ-mono">{next.tech}</code>
            <span className="civ-next__ordinal">序号 {next.ordinal}</span>
          </h4>

          <div className="civ-next__row" data-testid="civilization-next-tech-population">
            <span className="civ-next__label">人口门槛</span>
            <span className="civ-next__value" data-testid="civilization-next-tech-population-numbers">
              {percent === null ? '—' : `${next.population_now} / ${next.population_requirement}`}
            </span>
            <span className="civ-next__value" data-testid="civilization-next-tech-percent">
              {percent === null ? '—' : `${percent}%`}
            </span>
            {percent === null ? null : (
              <div
                className="civ-bar"
                data-testid="civilization-next-tech-bar"
                role="progressbar"
                aria-label="人口进度"
                aria-valuemin={0}
                aria-valuemax={100}
                aria-valuenow={percent}
              >
                <span
                  className="civ-bar__fill"
                  data-testid="civilization-next-tech-bar-fill"
                  data-full={percent === 100 ? 'true' : 'false'}
                  style={{ width: `${percent}%` }}
                />
              </div>
            )}
          </div>

          <div
            className="civ-next__row"
            data-testid="civilization-next-tech-contact"
            data-contact-ok={next.contact_ok ? 'true' : 'false'}
          >
            <span className="civ-next__label">接触门</span>
            <span>
              {next.contact_ok
                ? `已满足：已有地点住着至少 ${CONTACT_POPULATION} 个活人`
                : `未满足：需要一个地点里至少 ${CONTACT_POPULATION} 个活人（死者与已不存在的地点不计）`}
            </span>
          </div>

          <div
            className="civ-next__blocked"
            data-testid="civilization-next-tech-blocked"
            data-blocked-by={next.blocked_by}
            data-unknown={knownBlocked(next.blocked_by) ? 'false' : 'true'}
          >
            <span className="civ-next__label">卡点</span>
            <span>{blockedExplanation(next.blocked_by, next)}</span>
          </div>

          {next.blocked_by === 'population' && !next.contact_ok ? (
            <p className="civ-hint" data-testid="civilization-next-tech-both-gates">
              接触门同样未满足；后端按模拟侧的顺序只报第一条（见 blocked_by 的注释）。
            </p>
          ) : null}
        </section>
      )}

      {/* ---- 备注 -------------------------------------------------------- */}
      <p className="civ-notes" data-testid="civilization-notes">
        阶段跃迁由人口与科技共同决定：人口看世界总人口，科技要按梯子顺序解锁。本面板只显示后端下发的判据与数字，阶段与科技的判定都在模拟器里算好，这里不推断、也不补算门槛。
      </p>
    </section>
  );
}

/** `blocked_by` 是否是本面板认识的字面量。 */
function knownBlocked(raw: string): boolean {
  return raw === 'population' || raw === 'contact' || raw === 'none';
}

export default CivilizationPanel;
