import { render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';

import {
  Badge,
  EmptyState,
  ErrorState,
  Field,
  LoadingState,
  Panel,
  Section,
  SplitPane,
  Stat,
  Toolbar,
  readMediaQuery,
  useMediaQuery,
} from './index';

/**
 * 设计系统的单元测试。
 *
 * 这里只断言「组件承诺过的语义」，不断言像素：颜色、字号、间距属于 CSS，改主题不该
 * 让测试变红；真正会被下游依赖的是五态的角色（role/aria-live）、缺值行为、派生
 * testid，以及无障碍名。
 */

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('Stat', () => {
  it('渲染真实值与单位', () => {
    render(<Stat label="tick" value="128" unit="tick" testId="stat-tick" />);

    const stat = screen.getByTestId('stat-tick');
    expect(stat.getAttribute('data-state')).toBe('value');
    expect(stat.textContent).toContain('tick');
    expect(stat.textContent).toContain('128');
  });

  it('缺值时不显示 0，而是显示缺值说明', () => {
    render(<Stat label="待审批" value={null} missingText="未接入" testId="stat-pending" />);

    const stat = screen.getByTestId('stat-pending');
    expect(stat.getAttribute('data-state')).toBe('missing');
    expect(stat.textContent).toContain('未接入');
    expect(stat.textContent).not.toContain('0');
  });

  it('真实的 0 仍然显示为 0', () => {
    render(<Stat label="待审批" value={0} missingText="未接入" testId="stat-zero" />);

    const stat = screen.getByTestId('stat-zero');
    expect(stat.getAttribute('data-state')).toBe('value');
    expect(stat.textContent).toContain('0');
    expect(stat.textContent).not.toContain('未接入');
  });

  it('空串按缺值处理，不渲染空读数', () => {
    render(<Stat label="tick" value="" missingText="—" testId="stat-empty" />);

    expect(screen.getByTestId('stat-empty').getAttribute('data-state')).toBe('missing');
  });

  it('缺值时自动给出悬停说明：缺的是哪一位', () => {
    render(<Stat label="tick" value={undefined} testId="stat-title" />);

    expect(screen.getByTestId('stat-title').getAttribute('title')).toContain('没有数据源');
  });
});

describe('Badge', () => {
  it('把语气写到 data-variant 上，文字自身也能独立表意', () => {
    render(
      <Badge variant="warn" testId="badge-warn">
        待裁决
      </Badge>,
    );

    const badge = screen.getByTestId('badge-warn');
    expect(badge.getAttribute('data-variant')).toBe('warn');
    expect(badge.textContent).toBe('待裁决');
    // 徽标复用既有的 .badge 类，其他单元的样式因此不会失配。
    expect(badge.className).toContain('badge');
  });

  it('缺数据用 quiet 语气，而不是伪装成正常值', () => {
    render(
      <Badge variant="quiet" testId="badge-quiet">
        AI 未接入
      </Badge>,
    );

    expect(screen.getByTestId('badge-quiet').getAttribute('data-variant')).toBe('quiet');
  });
});

describe('Panel', () => {
  it('标题、说明与操作组渲染成同一行头部', () => {
    render(
      <Panel
        title="世界概览"
        hint="world_overview"
        tone="warn"
        testId="panel-overview"
        actions={<button type="button">刷新</button>}
      >
        正文
      </Panel>,
    );

    const panel = screen.getByTestId('panel-overview');
    expect(panel.getAttribute('data-tone')).toBe('warn');
    expect(panel.querySelector('.ds-panel__title')?.textContent).toBe('世界概览');
    expect(panel.querySelector('.ds-panel__hint')?.textContent).toBe('world_overview');
    expect(panel.querySelector('.ds-panel__actions')?.textContent).toContain('刷新');
    expect(panel.textContent).toContain('正文');
  });

  it('没有标题时不渲染空的头部行', () => {
    render(
      <Panel testId="panel-bare">
        <p>只有正文</p>
      </Panel>,
    );

    expect(screen.getByTestId('panel-bare').querySelector('.ds-panel__head')).toBeNull();
  });
});

describe('Field', () => {
  it('给了 htmlFor 才把标签连到控件上', () => {
    render(
      <Field label="世界 id" htmlFor="world-id" hint="WRLD 开头的 26 位标识">
        <input id="world-id" defaultValue="WRLD1" />
      </Field>,
    );

    const input = screen.getByLabelText('世界 id');
    expect(input).toBeTruthy();
    expect(screen.getByText('WRLD 开头的 26 位标识')).toBeTruthy();
  });

  it('没有 htmlFor 时不渲染 label，改用分组语义', () => {
    render(
      <Field label="推进速度" testId="field-speed">
        <select defaultValue="1x" aria-label="推进速度">
          <option value="1x">1x</option>
        </select>
      </Field>,
    );

    const field = screen.getByTestId('field-speed');
    expect(field.querySelector('label')).toBeNull();
    expect(field.querySelector('.ds-field__label')?.textContent).toContain('推进速度');
  });

  it('出现错误时提示让位给错误，并用 alert 播报', () => {
    render(
      <Field label="tick" error="必须是十进制整数" hint="例如 128" testId="field-tick">
        <input aria-label="tick" defaultValue="12a" />
      </Field>,
    );

    const field = screen.getByTestId('field-tick');
    expect(field.getAttribute('data-invalid')).toBe('true');
    expect(screen.getByRole('alert').textContent).toContain('必须是十进制整数');
    // 「请输入」类提示必须让位，否则两条说明会互相矛盾。
    expect(field.textContent).not.toContain('例如 128');
  });

  it('必填标记是装饰，不改变控件的 required 语义', () => {
    render(
      <Field label="名称" required testId="field-name">
        <input aria-label="名称" />
      </Field>,
    );

    const input = screen.getByLabelText('名称');
    expect(input.hasAttribute('required')).toBe(false);
    expect(screen.getByTestId('field-name').textContent).toContain('*');
  });
});

describe('Toolbar', () => {
  it('是一组操作，因此带 toolbar 角色与可访问名', () => {
    render(
      <Toolbar label="世界操作" align="end" testId="toolbar-world">
        <button type="button">刷新</button>
      </Toolbar>,
    );

    const toolbar = screen.getByRole('toolbar', { name: '世界操作' });
    expect(toolbar.getAttribute('data-testid')).toBe('toolbar-world');
    expect(toolbar.textContent).toContain('刷新');
  });

  it('align 写成类名修饰符，样式与组件 props 同源', () => {
    render(
      <Toolbar label="分段" align="between">
        <span>左</span>
        <span>右</span>
      </Toolbar>,
    );

    // 对齐是纯视觉属性（不表达状态），所以只体现在类名上，不额外加 data-* 属性。
    expect(screen.getByRole('toolbar').className).toContain('ds-toolbar--between');
  });
});

describe('EmptyState', () => {
  it('说明为什么是空的，并明确它不是失败', () => {
    render(
      <EmptyState
        title="还没有世界"
        description="list_worlds 返回了 0 条记录。"
        action={<button type="button">重新读取</button>}
        testId="empty-worlds"
      />,
    );

    const empty = screen.getByTestId('empty-worlds');
    expect(empty.getAttribute('data-state')).toBe('empty');
    expect(empty.textContent).toContain('还没有世界');
    expect(empty.textContent).toContain('0 条记录');
    // 空态不使用警报角色：没有发生错误。
    expect(screen.queryByRole('alert')).toBeNull();
  });
});

describe('ErrorState', () => {
  it('danger 用 alert 打断，并派生 code/message/correlation/retry 锚点', () => {
    const retry = vi.fn();
    render(
      <ErrorState
        title="调用失败"
        code="INVALID_ARGUMENT"
        message="unknown view_mode &quot;wizard&quot;"
        correlationId="corr-1"
        recovery="修正参数后重试，原样重试不会成功。"
        onRetry={retry}
        testId="state-error"
      />,
    );

    const error = screen.getByRole('alert');
    expect(error.getAttribute('data-state')).toBe('error');
    expect(screen.getByTestId('state-error-code').textContent).toBe('INVALID_ARGUMENT');
    expect(screen.getByTestId('state-error-message').textContent).toContain('wizard');
    expect(screen.getByTestId('state-error-correlation').textContent).toBe('corr-1');

    screen.getByTestId('state-error-retry').click();
    expect(retry).toHaveBeenCalledTimes(1);
  });

  it('warn（背压）用 status 播报，不抢 alert 的打断权', () => {
    render(
      <ErrorState
        title="模拟无法跟上"
        code="BACKPRESSURE"
        message="tick budget exceeded"
        tone="warn"
        testId="state-backpressure"
      />,
    );

    const state = screen.getByTestId('state-backpressure');
    expect(state.getAttribute('role')).toBe('status');
    expect(state.getAttribute('aria-live')).toBe('polite');
    expect(state.getAttribute('data-state')).toBe('backpressure');
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('没有 correlation id 时不渲染空白引用行', () => {
    render(
      <ErrorState title="失败" code="IO" message="磁盘不可读" testId="state-io" />,
    );

    expect(screen.queryByTestId('state-io-correlation')).toBeNull();
  });

  it('不给 testId 时不产生任何断言锚点', () => {
    render(<ErrorState title="失败" code="IO" message="磁盘不可读" />);

    expect(screen.getByRole('alert').hasAttribute('data-testid')).toBe(false);
  });
});

describe('LoadingState', () => {
  it('默认文案说清在读什么，并用 status 播报', () => {
    render(<LoadingState testId="state-loading" />);

    const loading = screen.getByTestId('state-loading');
    expect(loading.getAttribute('role')).toBe('status');
    expect(loading.getAttribute('aria-live')).toBe('polite');
    expect(loading.textContent).toContain('正在读取');
  });
});

describe('Section', () => {
  it('level 决定标题层级，默认是面板内的 h3', () => {
    render(
      <Section title="投影面板" hint="三个只读投影" testId="section-projection">
        内容
      </Section>,
    );

    const section = screen.getByTestId('section-projection');
    expect(section.getAttribute('data-level')).toBe('3');
    expect(section.querySelector('h3')?.textContent).toBe('投影面板');
    expect(section.textContent).toContain('三个只读投影');
  });

  it('level=2 用于整页级分组', () => {
    render(
      <Section title="世界" level={2}>
        内容
      </Section>,
    );

    expect(screen.getByRole('heading', { level: 2, name: '世界' })).toBeTruthy();
  });
});

describe('SplitPane', () => {
  it('宽窗口下是两栏，侧区宽度由 sideWidth 决定', () => {
    render(
      <SplitPane main={<p>主区</p>} side={<p>侧区</p>} sideWidth="20rem" testId="split" />,
    );

    const split = screen.getByTestId('split');
    expect(split.getAttribute('data-layout')).toBe('split');
    expect(split.getAttribute('style')).toContain('20rem');
    // DOM 顺序固定：主区在前，读屏顺序不随视觉左右换位而跳。
    expect(split.firstElementChild?.textContent).toBe('主区');
  });

  it('sideAt=left 只改视觉顺序，DOM 顺序不变', () => {
    render(<SplitPane main={<p>主区</p>} side={<p>侧区</p>} sideAt="left" testId="split-left" />);

    const split = screen.getByTestId('split-left');
    expect(split.className).toContain('ds-split--side-left');
    expect(split.firstElementChild?.textContent).toBe('主区');
  });

  it('窄窗口折成单列（用注入的 matchMedia 代替真实视口）', () => {
    vi.stubGlobal('matchMedia', (query: string) => ({
      matches: false,
      media: query,
      onchange: null,
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
      addListener: () => undefined,
      removeListener: () => undefined,
      dispatchEvent: () => false,
    }));

    render(<SplitPane main={<p>主区</p>} side={<p>侧区</p>} testId="split-narrow" />);

    const split = screen.getByTestId('split-narrow');
    expect(split.getAttribute('data-layout')).toBe('stacked');
    expect(split.className).toContain('ds-split--stacked');
  });

  it('给了 label 才暴露 group 语义', () => {
    render(<SplitPane main={<p>主区</p>} side={<p>侧区</p>} label="列表与检视器" />);

    expect(screen.getByRole('group', { name: '列表与检视器' })).toBeTruthy();
  });
});

describe('useMediaQuery / readMediaQuery', () => {
  it('宿主没有 matchMedia 时返回 fallback', () => {
    // 本仓 jsdom 就是这种宿主：没有 matchMedia。
    expect(typeof window.matchMedia).toBe('undefined');
    expect(readMediaQuery('(min-width: 1100px)')).toBe(true);
    expect(readMediaQuery('(min-width: 1100px)', false)).toBe(false);
  });

  it('有 matchMedia 时读它的 matches，而不是自己比 innerWidth', () => {
    vi.stubGlobal('matchMedia', (query: string) => ({
      matches: query.includes('1100'),
      media: query,
      onchange: null,
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
      addListener: () => undefined,
      removeListener: () => undefined,
      dispatchEvent: () => false,
    }));

    expect(readMediaQuery('(min-width: 1100px)')).toBe(true);
    expect(readMediaQuery('(min-width: 1400px)')).toBe(false);
  });

  it('hook 在没有 matchMedia 时取 fallback，且不因订阅失败而抛错', () => {
    function Probe() {
      const wide = useMediaQuery('(min-width: 1100px)');
      return <span data-testid="probe">{wide ? 'wide' : 'narrow'}</span>;
    }

    render(<Probe />);

    expect(screen.getByTestId('probe').textContent).toBe('wide');
  });
});
