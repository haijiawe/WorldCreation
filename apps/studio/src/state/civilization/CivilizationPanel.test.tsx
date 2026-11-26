/**
 * 文明层面板的展示契约。
 *
 * 这些测试只读界面：给一个 `CivilizationView`，断言玩家能看到的文字与
 * `data-reached` / `data-blocked-by` 这类机器可读标记。颜色一律不断言——审美会变，
 * 语义不该跟着变。
 *
 * 有一条测试是「对着 Rust 源码逐个测」的：`blocked_by` 的三个字面量来自
 * `crates/app-api/src/state_view/civilization.rs`，多一个少一个，这里就该红。
 */
import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import type { CivilizationView, NextTechRow, TechRow } from '@worldcreation/contracts';

import { CivilizationPanel } from './CivilizationPanel';

/** 一枚已解锁科技。 */
function tech(name: string, ordinal: number): TechRow {
  return { tech: name, ordinal };
}

/** 下一项科技，默认是「人口还差一点、接触已满足」的那种中间态。 */
function nextTech(overrides: Partial<NextTechRow> = {}): NextTechRow {
  return {
    tech: 'metallurgy',
    ordinal: 2,
    population_requirement: 2000,
    population_now: 1234,
    contact_ok: true,
    blocked_by: 'none',
    ...overrides,
  };
}

/** 一个处于酋邦（ordinal 2）的世界。 */
function makeView(overrides: Partial<CivilizationView> = {}): CivilizationView {
  return {
    stage: 'chiefdom',
    stage_since_tick: '120',
    stage_ordinal: 2,
    discovered: [tech('fire', 0), tech('agriculture', 1)],
    next_tech: nextTech(),
    population: 1234,
    ...overrides,
  };
}

describe('civilization 阶段卡', () => {
  it('中文名紧挨 wire 名，并给出序号、进入 tick 与人口', () => {
    render(<CivilizationPanel view={makeView()} />);
    expect(screen.getByTestId('civilization-stage-name').textContent).toBe('酋邦');
    expect(screen.getByTestId('civilization-stage-wire').textContent).toBe('chiefdom');
    expect(screen.getByTestId('civilization-stage-ordinal').textContent).toBe('序号 2');
    expect(screen.getByTestId('civilization-stage-since').textContent).toBe('自 tick 120 起');
    expect(screen.getByTestId('civilization-stage-population').textContent).toBe('1234');
  });

  it('五个阶段的中文名与真实 wire 名逐一对上', () => {
    render(<CivilizationPanel view={makeView()} />);
    const pairs: readonly (readonly [number, string, string])[] = [
      [0, '游团', 'band'],
      [1, '部落', 'tribe'],
      [2, '酋邦', 'chiefdom'],
      [3, '国家', 'state'],
      [4, '帝国', 'empire'],
    ];
    for (const [index, label, wire] of pairs) {
      const step = screen.getByTestId(`civilization-stage-step-${index}`);
      expect(step.textContent).toContain(label);
      expect(step.textContent).toContain(wire);
    }
  });

  it('未识别的阶段 wire 名原样显示，不猜中文名', () => {
    render(<CivilizationPanel view={makeView({ stage: 'swarm', stage_ordinal: 2 })} />);
    expect(screen.getByTestId('civilization-stage-name').textContent).toBe('未知阶段');
    expect(screen.getByTestId('civilization-stage-wire').textContent).toBe('swarm');
  });
});

describe('civilization 阶段轴', () => {
  it('ordinal 为 2 时前三格已达成、后两格未达成', () => {
    render(<CivilizationPanel view={makeView({ stage_ordinal: 2 })} />);
    const reached = [0, 1, 2, 3, 4].map(
      (index) => screen.getByTestId(`civilization-stage-step-${index}`).dataset['reached'],
    );
    expect(reached).toEqual(['true', 'true', 'true', 'false', 'false']);
  });

  it('ordinal 为 0 时只有第一格达成，且没有虚构的升级条件', () => {
    render(<CivilizationPanel view={makeView({ stage: 'band', stage_ordinal: 0 })} />);
    expect(screen.getByTestId('civilization-stage-step-0').dataset['reached']).toBe('true');
    expect(screen.getByTestId('civilization-stage-step-1').dataset['reached']).toBe('false');
    // 面板只说「详见下一项科技的缺口」，不自己算阶段门槛。
    expect(screen.getByTestId('civilization-stage-next-hint').textContent).toContain(
      '详见下一项科技的缺口',
    );
  });

  it('到最高阶段时不提「下一阶段」', () => {
    render(<CivilizationPanel view={makeView({ stage: 'empire', stage_ordinal: 4 })} />);
    expect(screen.getByTestId('civilization-stage-step-4').dataset['reached']).toBe('true');
    expect(screen.getByTestId('civilization-stage-top')).toBeTruthy();
    expect(screen.queryByTestId('civilization-stage-next-hint')).toBeNull();
  });
});

describe('civilization 人口门槛', () => {
  it('650 / 650 显示 100%，不会超过 100%', () => {
    render(
      <CivilizationPanel
        view={makeView({
          next_tech: nextTech({ population_now: 650, population_requirement: 650 }),
        })}
      />,
    );
    expect(screen.getByTestId('civilization-next-tech-population-numbers').textContent).toBe(
      '650 / 650',
    );
    expect(screen.getByTestId('civilization-next-tech-percent').textContent).toBe('100%');
    const fill = screen.getByTestId('civilization-next-tech-bar-fill');
    expect(fill.style.width).toBe('100%');
  });

  it('超过门槛时也封顶 100%', () => {
    render(
      <CivilizationPanel
        view={makeView({
          next_tech: nextTech({ population_now: 9999, population_requirement: 2000 }),
        })}
      />,
    );
    expect(screen.getByTestId('civilization-next-tech-percent').textContent).toBe('100%');
  });

  it('0 / 2000 显示 0%', () => {
    render(
      <CivilizationPanel
        view={makeView({
          next_tech: nextTech({ population_now: 0, population_requirement: 2000 }),
        })}
      />,
    );
    expect(screen.getByTestId('civilization-next-tech-percent').textContent).toBe('0%');
    expect(screen.getByTestId('civilization-next-tech-bar-fill').style.width).toBe('0%');
  });

  it('门槛为 0 时没有比例，显示一条横线且不画进度条', () => {
    render(
      <CivilizationPanel
        view={makeView({
          next_tech: nextTech({
            population_now: 0,
            population_requirement: 0,
            blocked_by: 'contact',
            contact_ok: false,
          }),
        })}
      />,
    );
    expect(screen.getByTestId('civilization-next-tech-population').textContent).toContain('—');
    expect(screen.getByTestId('civilization-next-tech-percent').textContent).toBe('—');
    expect(screen.queryByTestId('civilization-next-tech-bar')).toBeNull();
  });
});

describe('civilization 接触门', () => {
  it('满足时写「已满足」', () => {
    render(<CivilizationPanel view={makeView({ next_tech: nextTech({ contact_ok: true }) })} />);
    const ok = screen.getByTestId('civilization-next-tech-contact');
    expect(ok.dataset['contactOk']).toBe('true');
    expect(ok.textContent).toContain('已满足');
    expect(ok.textContent).not.toContain('未满足');
  });

  it('不满足时写「未满足」，并点名同址 10 个活人', () => {
    render(
      <CivilizationPanel
        view={makeView({ next_tech: nextTech({ contact_ok: false, blocked_by: 'contact' }) })}
      />,
    );
    const bad = screen.getByTestId('civilization-next-tech-contact');
    expect(bad.dataset['contactOk']).toBe('false');
    expect(bad.textContent).toContain('未满足');
    // 门槛数字来自 TECH_CONTACT_POPULATION = 10。
    expect(bad.textContent).toContain('10 个活人');
  });
});

describe('civilization 卡点解释', () => {
  it('population：给出当前、门槛与差额', () => {
    render(
      <CivilizationPanel
        view={makeView({
          next_tech: nextTech({
            blocked_by: 'population',
            population_now: 900,
            population_requirement: 2000,
          }),
        })}
      />,
    );
    const blocked = screen.getByTestId('civilization-next-tech-blocked');
    expect(blocked.dataset['blockedBy']).toBe('population');
    expect(blocked.textContent).toContain('人口不够');
    expect(blocked.textContent).toContain('还差 1100 人');
  });

  it('contact：说明需要同址 10 个活人', () => {
    render(
      <CivilizationPanel
        view={makeView({
          next_tech: nextTech({ blocked_by: 'contact', contact_ok: false }),
        })}
      />,
    );
    const blocked = screen.getByTestId('civilization-next-tech-blocked');
    expect(blocked.dataset['blockedBy']).toBe('contact');
    expect(blocked.textContent).toContain('接触不足');
    expect(blocked.textContent).toContain('10 个活人');
  });

  it('none：两道门都已满足', () => {
    render(
      <CivilizationPanel
        view={makeView({ next_tech: nextTech({ blocked_by: 'none', contact_ok: true }) })}
      />,
    );
    const blocked = screen.getByTestId('civilization-next-tech-blocked');
    expect(blocked.dataset['blockedBy']).toBe('none');
    expect(blocked.textContent).toContain('没有卡点');
  });

  it('未知字面量原样显示，并标成未识别', () => {
    render(
      <CivilizationPanel
        view={makeView({ next_tech: nextTech({ blocked_by: 'solar_flare' }) })}
      />,
    );
    const blocked = screen.getByTestId('civilization-next-tech-blocked');
    expect(blocked.dataset['blockedBy']).toBe('solar_flare');
    expect(blocked.dataset['unknown']).toBe('true');
    expect(blocked.textContent).toContain('solar_flare');
    expect(blocked.textContent).toContain('未识别');
  });

  it('两道门都不满足时补一句「后端只报第一条」', () => {
    render(
      <CivilizationPanel
        view={makeView({
          next_tech: nextTech({
            blocked_by: 'population',
            contact_ok: false,
            population_now: 10,
            population_requirement: 2000,
          }),
        })}
      />,
    );
    expect(screen.getByTestId('civilization-next-tech-both-gates').textContent).toContain(
      '只报第一条',
    );
  });
});

describe('civilization 科技梯子', () => {
  it('已解锁项按 discovered 给的顺序渲染，不重排', () => {
    render(
      <CivilizationPanel
        view={makeView({ discovered: [tech('writing', 3), tech('fire', 0)] })}
      />,
    );
    expect(screen.getByTestId('civilization-tech-item-0').textContent).toContain('writing');
    expect(screen.getByTestId('civilization-tech-item-1').textContent).toContain('fire');
    expect(screen.getByTestId('civilization-tech-item-0').dataset['ordinal']).toBe('3');
  });

  it('一项都没有时显示 civilization-no-tech', () => {
    render(<CivilizationPanel view={makeView({ discovered: [] })} />);
    expect(screen.getByTestId('civilization-no-tech').textContent).toBe('一项科技都还没有解锁');
    expect(screen.getByTestId('civilization-tech-count').textContent).toBe('已解锁 0 / 8');
    expect(screen.queryByTestId('civilization-tech-item-0')).toBeNull();
  });

  it('下一项之后的项只报数量，不复制门槛表', () => {
    render(
      <CivilizationPanel
        view={makeView({
          discovered: [tech('fire', 0), tech('agriculture', 1), tech('metallurgy', 2)],
          next_tech: nextTech({ tech: 'writing', ordinal: 3 }),
        })}
      />,
    );
    expect(screen.getByTestId('civilization-tech-item-next').textContent).toContain('writing');
    // 8 项梯子，下一项 ordinal 3 → 后面还有 4 项。
    expect(screen.getByTestId('civilization-tech-tail').textContent).toBe('后续还有 4 项');
  });
});

describe('civilization 收尾', () => {
  it('next_tech 为 null 时说「所有科技都已解锁」，而不是留空', () => {
    render(
      <CivilizationPanel
        view={makeView({
          stage: 'empire',
          stage_ordinal: 4,
          discovered: [tech('fire', 0), tech('spaceflight', 7)],
          next_tech: null,
        })}
      />,
    );
    expect(screen.getByTestId('civilization-all-tech').textContent).toBe('所有科技都已解锁');
    expect(screen.queryByTestId('civilization-next-tech')).toBeNull();
    expect(screen.queryByTestId('civilization-tech-tail')).toBeNull();
  });

  it('备注说明界面不自己算判定', () => {
    render(<CivilizationPanel view={makeView()} />);
    const notes = screen.getByTestId('civilization-notes');
    expect(notes.textContent).toContain('阶段跃迁由人口与科技共同决定');
    expect(notes.textContent).toContain('本面板只显示后端下发的判据');
  });
});
