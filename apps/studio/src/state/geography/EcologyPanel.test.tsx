/**
 * 生态层面板的测试。
 *
 * 断言的仍然是「玩家读到的字」而不是「组件没崩」：占比必须是算出来的具体数字
 * （1700 总量下 1500 是 88.2%），总量为 0 时必须是 `—` 而不是 `0%`，营养级必须
 * 只显示编号（不翻译成生产者／消费者），并且 `bigint` 与 `number` 两种运行时输入
 * 要产出同一段文字。
 *
 * `as unknown as` 只出现在下面三个 fixture 工厂里：生成物把 i64 声明成 `bigint`，
 * 但 serde 发的是 JSON number，运行时实际是 number——不放松这一层，
 * 「bigint 与 number 输出相同」这条就根本没法构造。
 */
import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import type { EcologyView, SpeciesRow, TrophicRow } from '@worldcreation/contracts';

import { EcologyPanel } from './EcologyPanel';

/** 26 字符、base32 形状的 id；前缀不同才看得出「前 6 位」截得对不对。 */
function idOf(tail: string): string {
  // 与真实 id 同向：高 8 位是实体种类（同表内全部相同），尾部才是区分点。
  return tail.padStart(26, 'A');
}

function species(overrides: Record<string, unknown> = {}): SpeciesRow {
  return {
    id: idOf('SPGRASS'),
    name: '青草',
    trophic_code: 0,
    biomass_g: 1500n,
    ...overrides,
  } as unknown as SpeciesRow;
}

function trophic(overrides: Record<string, unknown> = {}): TrophicRow {
  return {
    trophic_code: 0,
    species: 2,
    biomass_g: 1500n,
    ...overrides,
  } as unknown as TrophicRow;
}

function view(overrides: Record<string, unknown> = {}): EcologyView {
  return {
    species_count: 0,
    species: [],
    total_biomass_g: 0n,
    biomass_by_trophic: [],
    ...overrides,
  } as unknown as EcologyView;
}

describe('EcologyPanel', () => {
  it('空态说「这是空，不是读不出来」，并且不出现任何故障措辞', () => {
    render(<EcologyPanel view={view()} />);

    const empty = screen.getByTestId('ecology-panel-empty');
    expect(empty.textContent).toContain('这个世界还没有登记物种');
    expect(empty.textContent).toContain('这是空，不是读不出来');
    // 空态不是错误态：不出现失败/错误/异常/无法这类词。
    expect(empty.textContent).not.toMatch(/失败|错误|异常|无法/);

    // 没有东西可画的时候不画空表。
    expect(screen.queryByTestId('ecology-species-table')).toBeNull();
    expect(screen.queryByTestId('ecology-trophic-table')).toBeNull();

    // 指标卡给 0：0 是测量到的 0，不是「未测量」。
    expect(screen.getByTestId('ecology-metric-species').textContent).toContain('0');
    expect(screen.getByTestId('ecology-metric-biomass').textContent).toContain('0');
  });

  it('营养级占比算对：总量 1700 时 1500 是 88.2%、200 是 11.8%，横条宽度跟着走', () => {
    render(
      <EcologyPanel
        view={view({
          species_count: 3,
          total_biomass_g: 1700n,
          biomass_by_trophic: [
            trophic({ trophic_code: 0, species: 2, biomass_g: 1500n }),
            trophic({ trophic_code: 1, species: 1, biomass_g: 200n }),
          ],
        })}
      />,
    );

    expect(screen.getByTestId('ecology-trophic-percent-0').textContent).toBe('88.2%');
    expect(screen.getByTestId('ecology-trophic-percent-1').textContent).toBe('11.8%');

    const bar0 = screen.getByTestId('ecology-trophic-bar-0') as HTMLElement;
    const bar1 = screen.getByTestId('ecology-trophic-bar-1') as HTMLElement;
    expect(bar0.getAttribute('data-percent')).toBe('88.2');
    expect(bar1.getAttribute('data-percent')).toBe('11.8');
    expect(bar0.style.width).toBe('88.2%');
    expect(bar1.style.width).toBe('11.8%');

    // 分母必须写在页面上，读者才知道 88.2% 是除以什么。
    expect(screen.getByTestId('ecology-percent-note').textContent).toContain('1700');
  });

  it('物种表的占比与营养级汇总用同一个分母', () => {
    render(
      <EcologyPanel
        view={view({
          species_count: 3,
          total_biomass_g: 1700n,
          species: [
            species({ id: idOf('SPGRASS'), name: '青草', trophic_code: 0, biomass_g: 1500n }),
            species({ id: idOf('SPGOAT1'), name: '山羊', trophic_code: 1, biomass_g: 200n }),
          ],
          biomass_by_trophic: [
            trophic({ trophic_code: 0, biomass_g: 1500n }),
            trophic({ trophic_code: 1, species: 1, biomass_g: 200n }),
          ],
        })}
      />,
    );

    expect(screen.getByTestId('ecology-species-percent-0').textContent).toBe('88.2%');
    expect(screen.getByTestId('ecology-species-percent-1').textContent).toBe('11.8%');
  });

  it('总生物量为 0 时占比是 — 而不是 0%，条也标记成算不出来', () => {
    render(
      <EcologyPanel
        view={view({
          species_count: 1,
          total_biomass_g: 0n,
          species: [species({ biomass_g: 0n })],
          biomass_by_trophic: [trophic({ biomass_g: 0n })],
        })}
      />,
    );

    expect(screen.getByTestId('ecology-trophic-percent-0').textContent).toBe('—');
    expect(screen.getByTestId('ecology-trophic-percent-0').textContent).not.toContain('0%');
    expect(screen.getByTestId('ecology-species-percent-0').textContent).toBe('—');

    const bar = screen.getByTestId('ecology-trophic-bar-0') as HTMLElement;
    // data-percent="none" 与 "0.0" 是两件事：前者是算不出来，后者是真的 0%。
    expect(bar.getAttribute('data-percent')).toBe('none');
    expect(bar.style.width).toBe('0%');
  });

  it('bigint 与 number 两种输入输出同一段文字', () => {
    // 先 bigint（生成物声明的类型）…
    const asBigint = render(
      <EcologyPanel
        view={view({
          species_count: 1,
          total_biomass_g: 1700n,
          species: [species({ biomass_g: 1500n })],
          biomass_by_trophic: [trophic({ biomass_g: 1500n })],
        })}
      />,
    );
    const bigintBiomass = screen.getByTestId('ecology-metric-biomass').textContent;
    const bigintPercent = screen.getByTestId('ecology-species-percent-0').textContent;
    asBigint.unmount();

    // …再 number（serde 实际发过来的类型）。
    render(
      <EcologyPanel
        view={view({
          species_count: 1,
          total_biomass_g: 1700,
          species: [species({ biomass_g: 1500 })],
          biomass_by_trophic: [trophic({ biomass_g: 1500 })],
        })}
      />,
    );

    expect(screen.getByTestId('ecology-metric-biomass').textContent).toBe(bigintBiomass);
    expect(screen.getByTestId('ecology-species-percent-0').textContent).toBe(bigintPercent);
    // 顺带钉住具体文字，防止两边一起变成空串也算「相同」。
    expect(bigintPercent).toBe('88.2%');
    expect(bigintBiomass).toContain('1700');
  });

  it('自报物种数与名册行数不一致时两个数字都写出来', () => {
    render(
      <EcologyPanel
        view={view({
          species_count: 7,
          total_biomass_g: 1700n,
          species: [species({ id: idOf('SPGRASS') }), species({ id: idOf('SPGOAT1'), name: '山羊' })],
          biomass_by_trophic: [trophic({ species: 7, biomass_g: 1700n })],
        })}
      />,
    );

    // 自报计数是模型的答案，名册行数是这份载荷里真有的行——不拿一个替另一个。
    expect(screen.getByTestId('ecology-metric-species').textContent).toContain('7');
    const roster = screen.getByTestId('ecology-metric-species-roster');
    expect(roster.getAttribute('data-roster-count')).toBe('2');
    expect(roster.textContent).toContain('2');
  });

  it('26 字符的 id 截成后 6 位加省略号，title 是完整值', () => {
    render(
      <EcologyPanel
        view={view({
          species_count: 1,
          total_biomass_g: 1500n,
          species: [species({ id: idOf('SPEC01') })],
          biomass_by_trophic: [trophic()],
        })}
      />,
    );

    const idCell = screen.getByTestId('ecology-species-id-0');
    expect(idCell.textContent).toBe('…SPEC01');
    expect(idCell.getAttribute('title')).toBe(idOf('SPEC01'));
  });

  it('营养级只显示编号，不翻译成生产者／消费者', () => {
    render(
      <EcologyPanel
        view={view({
          species_count: 1,
          total_biomass_g: 1500n,
          species: [species({ trophic_code: 2 })],
          biomass_by_trophic: [trophic({ trophic_code: 2 })],
        })}
      />,
    );

    expect(screen.getByTestId('ecology-trophic-code-0').textContent).toBe('营养级 2');
    expect(screen.getByTestId('ecology-species-trophic-0').textContent).toBe('营养级 2');
    // 模型里没有名字表：任何译名都是界面自己编的，这里一个都不许出现。
    expect(screen.getByTestId('ecology-trophic-code-0').textContent).not.toMatch(/生产|消费|顶级/);
    expect(screen.getByTestId('ecology-species-trophic-0').textContent).not.toMatch(/生产|消费|顶级/);
  });

  it('物种没名字时写「无名字」，不是留一格空白', () => {
    render(
      <EcologyPanel
        view={view({
          species_count: 1,
          total_biomass_g: 1500n,
          species: [species({ name: '   ' })],
          biomass_by_trophic: [trophic()],
        })}
      />,
    );

    expect(screen.getByTestId('ecology-species-name-0').textContent).toBe('无名字');
  });

  it('营养级行的物种数与生物量照字面打印', () => {
    render(
      <EcologyPanel
        view={view({
          species_count: 3,
          total_biomass_g: 1700n,
          species: [species()],
          biomass_by_trophic: [trophic({ trophic_code: 1, species: 3, biomass_g: 1700n })],
        })}
      />,
    );

    expect(screen.getByTestId('ecology-trophic-row-0').getAttribute('data-trophic-code')).toBe('1');
    expect(screen.getByTestId('ecology-trophic-species-0').textContent).toBe('3');
    expect(screen.getByTestId('ecology-trophic-biomass-0').textContent).toBe('1700');
    expect(screen.getByTestId('ecology-trophic-percent-0').textContent).toBe('100.0%');
  });

  it('名册为空但营养级汇总有行时，空态与汇总同时出现', () => {
    render(
      <EcologyPanel
        view={view({
          species_count: 0,
          total_biomass_g: 800n,
          species: [],
          biomass_by_trophic: [trophic({ trophic_code: 1, species: 0, biomass_g: 800n })],
        })}
      />,
    );

    const empty = screen.getByTestId('ecology-panel-empty');
    // 空的是名册，不是整层：汇总里已经有数据，空态必须自己说清楚。
    expect(empty.textContent).toContain('这个世界还没有登记物种');
    expect(empty.textContent).toContain('1 行');
    expect(screen.getByTestId('ecology-trophic-table')).toBeTruthy();
    expect(screen.queryByTestId('ecology-species-table')).toBeNull();
  });
});
