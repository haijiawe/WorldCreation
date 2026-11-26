/**
 * The six layers render on a synthetic payload, and the coverage verdict is
 * visibly different when the host cannot see its own history.
 *
 * These tests are about what the player sees, not about the transport: they
 * pass the view objects straight in, the way the container does after a decode.
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';

import type { Coverage, PoliticsView } from '@worldcreation/contracts';

import { CultureLayer } from './CultureLayer';
import { ExplorationLayer } from './ExplorationLayer';
import { IndustryLayer } from './IndustryLayer';
import { MilitaryLayer } from './MilitaryLayer';
import { PoliticsLayer } from './PoliticsLayer';
import { StageLayer } from './StageLayer';
import { CoverageLine, coverageVerdict } from './coverage';
import {
  BEING_ID,
  coverage,
  cultureView,
  explorationView,
  industryView,
  militaryView,
  politicsView,
  stageView,
} from './fixtures';
import { NOT_MEASURED } from './rows';

describe('layer panels', () => {
  it('renders the politics view', () => {
    render(<PoliticsLayer view={politicsView()} />);
    expect(screen.getByTestId('layer-politics')).toBeTruthy();
    expect(screen.getByTestId('layer-politics-offices-row-0')).toBeTruthy();
    expect(screen.getByTestId('layer-politics-civil-wars-count').textContent).toBe('1');
    expect(screen.getByTestId('layer-politics-facts').textContent).toContain('House A');
  });

  it('renders the military view', () => {
    render(<MilitaryLayer view={militaryView()} />);
    expect(screen.getByTestId('layer-military')).toBeTruthy();
    expect(screen.getByTestId('layer-military-battles-row-0')).toBeTruthy();
    // 1250 bp is 12.5%, not "1250" and not a fraction.
    expect(screen.getByTestId('layer-military-facts').textContent).toContain('12.5%');
  });

  it('renders the exploration view and says when the world is at a ceiling', () => {
    render(<ExplorationLayer view={explorationView()} />);
    expect(screen.getByTestId('layer-exploration')).toBeTruthy();
    expect(screen.getByTestId('layer-exploration-quests-row-1')).toBeTruthy();
    expect(screen.getByTestId('layer-exploration-ceiling')).toBeTruthy();
  });

  it('renders the stage view', () => {
    render(<StageLayer view={stageView()} />);
    expect(screen.getByTestId('layer-stage')).toBeTruthy();
    expect(screen.getByTestId('layer-stage-ambiance-row-0').textContent).toContain('30.0%');
    expect(screen.getByTestId('layer-stage-anchors-row-0')).toBeTruthy();
  });

  it('renders the industry view', () => {
    render(<IndustryLayer view={industryView()} />);
    expect(screen.getByTestId('layer-industry')).toBeTruthy();
    expect(screen.getByTestId('layer-industry-workshops-row-0')).toBeTruthy();
    expect(screen.getByTestId('layer-industry-facts').textContent).toContain('electric');
  });

  it('renders the culture view without inventing building kinds or residents', () => {
    render(<CultureLayer view={cultureView()} />);
    expect(screen.getByTestId('layer-culture')).toBeTruthy();
    expect(screen.getByTestId('layer-culture-buildings-row-0')).toBeTruthy();
    expect(screen.getByTestId('layer-culture-works-row-1')).toBeTruthy();
    expect(screen.getByTestId('layer-culture-festivals-row-0')).toBeTruthy();
    const caveat = screen.getByTestId('layer-culture-caveat').textContent ?? '';
    // 建筑没有种类、作品没有标题、节日没有地点：这三句必须留在界面上，
    // 否则读者会以为「没显示」等于「没有」。
    // JSX 里的换行会折成一个空格，所以按词干匹配而不是按连续子串匹配。
    expect(caveat).toMatch(/没有\s*种类/);
    expect(caveat).toContain('不记标题');
    expect(caveat).toContain('从 0 起');
    // 摘要数的是真实行数，不是形容词。
    const summary = screen.getByTestId('layer-culture-summary').textContent ?? '';
    expect(summary).toContain('2 栋建筑');
    expect(summary).toContain('1 栋已建成');
    expect(summary).toContain('1 件仍在流传');
  });

  it('shows an empty vector as an explicit empty note, not as a blank table', () => {
    render(<PoliticsLayer view={{ ...politicsView(), offices: [] }} />);
    expect(screen.getByTestId('layer-politics-offices-empty')).toBeTruthy();
    expect(screen.getByTestId('layer-politics-offices-count').textContent).toBe('0');
  });
});

describe('coverage verdict', () => {
  it('keeps the host precedence: unreadable payloads beat a pruned log', () => {
    expect(coverageVerdict(coverage())).toBe('complete');
    expect(coverageVerdict(coverage({ undecodable_facts: 1, pruned_events: 3 }))).toBe(
      'payloads_unreadable',
    );
    expect(coverageVerdict(coverage({ pruned_events: 3, interior_gaps: 2 }))).toBe('log_pruned');
    expect(coverageVerdict(coverage({ interior_gaps: 2 }))).toBe('log_gapped');
    expect(coverageVerdict(coverage({ facts_matched: 0, facts_decoded: 0 }))).toBe(
      'no_facts_written',
    );
  });

  it('renders "complete" differently from a log it cannot see', () => {
    const first = render(<CoverageLine coverage={coverage()} />);
    const complete = screen.getByTestId('layer-coverage');
    expect(complete.getAttribute('data-verdict')).toBe('complete');
    expect(complete.className).toContain('coverage--complete');
    expect(complete.className).not.toContain('coverage--broken');
    expect(screen.getByTestId('layer-coverage-badge').textContent).toBe('覆盖完整');
    first.unmount();

    render(<CoverageLine coverage={coverage({ pruned_events: 2, events_in_log: 10 })} />);
    const pruned = screen.getByTestId('layer-coverage');
    expect(pruned.getAttribute('data-verdict')).toBe('log_pruned');
    expect(pruned.className).toContain('coverage--broken');
    expect(pruned.className).not.toContain('coverage--complete');
    expect(screen.getByTestId('layer-coverage-badge').textContent).not.toBe('覆盖完整');
    expect(screen.getByTestId('layer-coverage-numbers').textContent).toContain('被裁剪 2');
  });

  it('says out loud when the whole log is gone', () => {
    render(
      <CoverageLine coverage={coverage({ events_in_log: 0, events_committed: 40, pruned_events: 40 })} />,
    );
    expect(screen.getByTestId('layer-coverage-pruned-all').textContent).toContain('一条事件都不剩');
  });
});

describe('values the wire did not carry', () => {
  it('prints 未测量 for a null measurement instead of 0%', () => {
    render(<IndustryLayer view={{ ...industryView(), mean_efficiency_bp: null, power_next: null }} />);
    const facts = screen.getByTestId('layer-industry-facts');
    expect(facts.textContent).toContain(NOT_MEASURED);
    expect(facts.textContent).not.toContain('0.0%');
    // 摘要也是“读数”，同样不能把 null 说成 0%。
    const summary = screen.getByTestId('layer-industry-summary').textContent ?? '';
    expect(summary).toContain(NOT_MEASURED);
    expect(summary).not.toContain('0.0%');
  });

  it('prints 未测量 for an absent field instead of 0', () => {
    // An older host may omit a field entirely; `undefined` must not become 0.
    const view = { ...politicsView(), window_start_day: undefined } as unknown as PoliticsView;
    render(<PoliticsLayer view={view} />);
    expect(screen.getByTestId('layer-politics-facts').textContent).toContain(NOT_MEASURED);
  });

  it('never prints a long id in full, but keeps it in the title', () => {
    render(<PoliticsLayer view={politicsView()} />);
    const chips = screen.getAllByTitle(BEING_ID);
    expect(chips.length).toBeGreaterThan(0);
    for (const chip of chips) {
      expect(chip.textContent).toBe('ABCDEFGH…');
    }
  });
});

describe('copying an id', () => {
  afterEach(() => {
    // 别把剪贴板桩留给后面的用例：同一个 jsdom 全局在整个文件里共用。
    Object.defineProperty(navigator, 'clipboard', { value: undefined, configurable: true });
  });

  it('copies the full id and says so through a live region', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    render(<PoliticsLayer view={politicsView()} />);

    const chip = screen.getAllByTitle(BEING_ID)[0];
    expect(chip).toBeTruthy();
    fireEvent.click(chip);

    await waitFor(() => {
      const status = chip.parentElement?.querySelector('[role="status"]');
      expect(status?.textContent).toBe('已复制完整 id');
    });
    // 复制的是完整 id，不是屏幕上那个被截断的样子。
    expect(writeText).toHaveBeenCalledWith(BEING_ID);
    // 提示在按钮外面：按钮的文本永远只是短 id，否则复制一次就污染了那一格。
    expect(chip.textContent).toBe('ABCDEFGH…');
  });

  it('admits failure instead of pretending the copy worked', async () => {
    const writeText = vi.fn().mockRejectedValue(new Error('permission denied'));
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    render(<PoliticsLayer view={politicsView()} />);

    const chip = screen.getAllByTitle(BEING_ID)[0];
    fireEvent.click(chip);

    // jsdom 里没有 execCommand 兜底，所以这条路径真的失败——界面必须说出来。
    await waitFor(() => {
      const status = chip.parentElement?.querySelector('[role="status"]');
      expect(status?.textContent).toBe('复制失败');
    });
    expect(chip.getAttribute('data-copy-state')).toBe('failed');
  });
});

describe('the coverage verdict bar', () => {
  /** 五种判定各自应有的色调；和 coverage.tsx 的 VERDICT_STEPS 一一对应。 */
  const TONES: Readonly<Record<string, string>> = {
    complete: 'ok',
    no_facts_written: 'calm',
    log_gapped: 'warn',
    log_pruned: 'cut',
    payloads_unreadable: 'alert',
  };

  const variants: readonly { readonly expected: string; readonly cov: Coverage }[] = [
    { expected: 'complete', cov: coverage() },
    { expected: 'no_facts_written', cov: coverage({ facts_matched: 0, facts_decoded: 0 }) },
    { expected: 'log_gapped', cov: coverage({ interior_gaps: 2 }) },
    { expected: 'log_pruned', cov: coverage({ pruned_events: 2 }) },
    { expected: 'payloads_unreadable', cov: coverage({ undecodable_facts: 1 }) },
  ];

  it('lights exactly one of the five verdicts each time', () => {
    const badges = new Set<string>();
    for (const { expected, cov } of variants) {
      const rendered = render(<CoverageLine coverage={cov} />);
      expect(screen.getByTestId('layer-coverage').getAttribute('data-verdict')).toBe(expected);
      const active = variants.map(({ expected: name }) => {
        const step = screen.getByTestId(`layer-coverage-step-${name}`);
        return { name, active: step.getAttribute('data-active') };
      });
      expect(active.filter((one) => one.active === 'true').map((one) => one.name)).toEqual([
        expected,
      ]);
      // 当前那一档要有自己的色调，其余各档也保留各自的色调，颜色不是一刀切。
      expect(screen.getByTestId(`layer-coverage-step-${expected}`).getAttribute('data-tone')).toBe(
        TONES[expected],
      );
      badges.add(screen.getByTestId('layer-coverage-badge').textContent ?? '');
      rendered.unmount();
    }
    // 五种判定必须说五句不同的话，否则“被裁剪”和“还没发生”就会被读成同一件事。
    expect(badges.size).toBe(5);
  });

  it('never lets "history was pruned" look like "nothing happened yet"', () => {
    const pruned = render(<CoverageLine coverage={coverage({ pruned_events: 2 })} />);
    const prunedLabel = screen.getByTestId('layer-coverage-step-log_pruned').textContent ?? '';
    expect(prunedLabel).toContain('历史被裁剪');
    expect(screen.getByTestId('layer-coverage-step-log_pruned').getAttribute('data-tone')).toBe(
      'cut',
    );
    pruned.unmount();

    render(<CoverageLine coverage={coverage({ facts_matched: 0, facts_decoded: 0 })} />);
    const calmLabel =
      screen.getByTestId('layer-coverage-step-no_facts_written').textContent ?? '';
    expect(calmLabel).toContain('还没有事实');
    expect(screen.getByTestId('layer-coverage-step-no_facts_written').getAttribute('data-tone')).toBe(
      'calm',
    );
    expect(calmLabel).not.toBe(prunedLabel);
  });
});

describe('a layer with no facts written yet', () => {
  const nothingYet = (): Coverage => coverage({ facts_matched: 0, facts_decoded: 0 });

  it('says so in words and does not draw empty tables', () => {
    render(<PoliticsLayer view={{ ...politicsView(), coverage: nothingYet() }} />);
    expect(screen.getByTestId('layer-politics-no-facts').textContent).toContain('这一层还没有事实');
    // 空层不是“0 行的表”：一张表都不该画，否则玩家会以为读到了什么都空的真相。
    expect(screen.queryByTestId('layer-politics-offices-count')).toBeNull();
    expect(screen.getByTestId('layer-politics-summary')).toBeTruthy();
  });

  it('hands the diagnostics trip to the caller instead of navigating itself', () => {
    const onOpenDiagnostics = vi.fn();
    render(
      <PoliticsLayer
        view={{ ...politicsView(), coverage: nothingYet() }}
        onOpenDiagnostics={onOpenDiagnostics}
      />,
    );
    fireEvent.click(screen.getByTestId('layer-politics-open-diagnostics'));
    expect(onOpenDiagnostics).toHaveBeenCalledTimes(1);
  });

  it('leaves the button out when the caller has nowhere to send the player', () => {
    render(<PoliticsLayer view={{ ...politicsView(), coverage: nothingYet() }} />);
    expect(screen.queryByTestId('layer-politics-open-diagnostics')).toBeNull();
    expect(screen.getByTestId('layer-politics-no-diagnostics-hint')).toBeTruthy();
  });

  it('stays a real empty log, not a "nothing happened" claim, when history was pruned', () => {
    // facts_matched 为 0，但历史是被裁剪掉的：这里必须继续画表（表是空的），
    // 而且绝不能说“这一层还没有事实”。
    render(
      <PoliticsLayer
        view={{ ...politicsView(), coverage: coverage({ facts_matched: 0, pruned_events: 3 }) }}
      />,
    );
    expect(screen.queryByTestId('layer-politics-no-facts')).toBeNull();
    expect(screen.getByTestId('layer-politics-offices-count').textContent).toBe('1');
  });

  it('treats an empty layer the same way in all six layers', () => {
    const cases = [
      { name: 'politics', element: <PoliticsLayer view={{ ...politicsView(), coverage: nothingYet() }} /> },
      { name: 'military', element: <MilitaryLayer view={{ ...militaryView(), coverage: nothingYet() }} /> },
      {
        name: 'exploration',
        element: <ExplorationLayer view={{ ...explorationView(), coverage: nothingYet() }} />,
      },
      { name: 'stage', element: <StageLayer view={{ ...stageView(), coverage: nothingYet() }} /> },
      { name: 'industry', element: <IndustryLayer view={{ ...industryView(), coverage: nothingYet() }} /> },
      { name: 'culture', element: <CultureLayer view={{ ...cultureView(), coverage: nothingYet() }} /> },
    ];
    for (const one of cases) {
      const rendered = render(one.element);
      expect(screen.getByTestId(`layer-${one.name}-no-facts`).textContent).toContain(
        '这一层还没有事实',
      );
      // 六层都要保留自己的摘要与覆盖说明的位置，空层不等于空面板。
      expect(screen.getByTestId(`layer-${one.name}-summary`)).toBeTruthy();
      rendered.unmount();
    }
  });
});

describe('the one-line summary', () => {
  it('counts what this layer actually holds', () => {
    render(<PoliticsLayer view={politicsView()} />);
    const summary = screen.getByTestId('layer-politics-summary').textContent ?? '';
    expect(summary).toContain('1 位在任职官');
    expect(summary).toContain('1 场内战');
    // 窗口是真实字段，不是形容词。
    expect(summary).toContain('第 30 天起');
  });

  it('says zero when the vector is empty instead of hiding the count', () => {
    render(<PoliticsLayer view={{ ...politicsView(), offices: [] }} />);
    expect(screen.getByTestId('layer-politics-summary').textContent).toContain('0 位在任职官');
  });

  it('does not invent a day for a vector whose rows carry none', () => {
    // military 的 armies 没有 day；摘要里的“最近一条”必须来自真的带 day 的行。
    render(<MilitaryLayer view={militaryView()} />);
    expect(screen.getByTestId('layer-military-summary').textContent).toContain('最近一条记在第 65 天');
  });
});
