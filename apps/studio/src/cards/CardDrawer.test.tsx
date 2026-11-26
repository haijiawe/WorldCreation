/**
 * 详情抽屉本身（JOB 卡片画廊）。
 *
 * 抽屉只做三件事：把 `open` 如实放到 `data-open` 上、把两个提示文案切对、在关着的时候让「收起」
 * 按钮真是禁用的。它不读卡片、不改选中——那是 `CardsPanel` 的事，所以这里用假 children 就够。
 */
import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { CardDrawer } from './CardDrawer';

describe('CardDrawer / open and closed are different claims', () => {
  it('renders closed by default, with the close button disabled', () => {
    render(
      <CardDrawer open={false} onClose={() => {}}>
        <p>正文占位</p>
      </CardDrawer>,
    );

    const drawer = screen.getByTestId('cards-drawer');
    expect(drawer.getAttribute('data-open')).toBe('false');
    expect((screen.getByTestId('cards-drawer-close') as HTMLButtonElement).disabled).toBe(true);
    // 关着的时候说清“怎么打开、收起后列表还在”，而不是留一句空提示。
    const hint = screen.getByTestId('cards-drawer-hint').textContent ?? '';
    expect(hint).toContain('抽屉关着');
    expect(hint).toContain('查看全文');
    expect(hint).toContain('列表还在原处');
    // children 仍然挂着：抽屉是“变暗”，不是把内容卸载掉。
    expect(screen.getByText('正文占位')).toBeTruthy();
  });

  it('renders open with an enabled close button, and says what it shows', () => {
    render(
      <CardDrawer open onClose={() => {}}>
        <p>正文占位</p>
      </CardDrawer>,
    );

    expect(screen.getByTestId('cards-drawer').getAttribute('data-open')).toBe('true');
    expect((screen.getByTestId('cards-drawer-close') as HTMLButtonElement).disabled).toBe(false);
    const hint = screen.getByTestId('cards-drawer-hint').textContent ?? '';
    expect(hint).toContain('抽屉开着');
    expect(hint).toContain('全部字段');
  });

  it('reports a close request only when open, so a disabled button cannot fire', () => {
    const onClose = vi.fn();
    const { rerender } = render(
      <CardDrawer open={false} onClose={onClose}>
        <p>正文占位</p>
      </CardDrawer>,
    );

    const close = screen.getByTestId('cards-drawer-close') as HTMLButtonElement;
    expect(close.getAttribute('aria-label')).toBe('收起卡片详情');
    fireEvent.click(close);
    // 禁用按钮在 jsdom 里也不触发 click 处理器：这是浏览器语义，不是我们的额外判断。
    expect(onClose).not.toHaveBeenCalled();

    rerender(
      <CardDrawer open onClose={onClose}>
        <p>正文占位</p>
      </CardDrawer>,
    );
    fireEvent.click(screen.getByTestId('cards-drawer-close'));
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});
