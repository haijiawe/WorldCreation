/**
 * 常驻外壳的键盘契约（视觉验收 P9 的回归测试）。
 *
 * 验收实测：页签与 Agent 栏都常驻挂载，于是一轮 Tab 有 59%（world 页）/ 76%（media）
 * / 89%（appinfo）的停靠点落在外壳里（顶栏、左侧导航、右侧 Agent 栏），主内容反而排在
 * 最后。这里钉住两条修法：
 *
 * 1. 外壳的第一个焦点停靠点是「跳到主内容」锚点，它把焦点交给 #studio-main；
 * 2. 导航内部只有一个 Tab 停靠点（roving tabindex），进入后用方向键 / Home / End 移动。
 *
 * 页签常驻挂载这一条没有动：切页仍然整体重挂载页面，导航与 Agent 栏不在切页时卸载，
 * 所以焦点问题是靠「停靠点」而不是「卸载」解决的。
 *
 * 这些用例不新增数据请求：注入的都是既有替身（审批队列条目为空的桩），
 * 因此不会让别处「一次 invoke 都没发生」的断言失效。
 */
import { invoke } from '@tauri-apps/api/core';
import type { AppInfoDto } from '@worldcreation/contracts';
import { fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { App, NAV_PAGES, PAGES, STUDIO_MAIN_ID } from './App';
import { createMockAiClient } from './ai/client';
import type { AiStatus } from './ai/status';
import { createStubApprovalClient } from './approvals/client';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const invokeMock = vi.mocked(invoke);

/** AI 关闭时的状态：栏里那块读到的是真实读数，不是桩。 */
const AI_OFF: AiStatus = {
  enabled: false,
  mode: 'disabled',
  queued: 0,
  in_flight: 0,
  proposals_accepted: '0',
  proposals_rejected: '0',
  proposals_expired: '0',
  requests_dropped: '0',
  last_error: null,
  model_id: null,
  last_latency_ms: null,
};

/**
 * 只挂一个轻量页面：审批页与「应用信息」页都只有一块面板，注入替身后不会发 IPC。
 * 导航的键盘行为与哪一页无关，用它们比用世界页（十几个面板）干净得多。
 */
function renderShell(initialPage: 'approvals' | 'app-info' = 'approvals') {
  return render(
    <App
      initialPage={initialPage}
      approvalsClient={createStubApprovalClient()}
      aiClient={createMockAiClient(AI_OFF)}
      loader={() => new Promise<AppInfoDto>(() => undefined)}
    />,
  );
}

beforeEach(() => {
  invokeMock.mockReset();
});

describe('跳过外壳的锚点', () => {
  it('是外壳的第一个焦点停靠点，并指向可编程聚焦的主内容', () => {
    renderShell();

    const link = screen.getByTestId('studio-skip-link');
    expect(link.getAttribute('href')).toBe(`#${STUDIO_MAIN_ID}`);

    // DOM 顺序在导航之前：一轮 Tab 的第一站就是它，而不是顶栏或页签。
    const nav = screen.getByTestId('studio-nav');
    expect(link.compareDocumentPosition(nav) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();

    const main = document.getElementById(STUDIO_MAIN_ID);
    expect(main).not.toBeNull();
    // tabIndex=-1：可以用脚本聚焦，但不会自己多占一个 Tab 停靠点。
    expect(main?.tabIndex).toBe(-1);
  });

  it('按下后焦点落在主内容上', () => {
    renderShell();

    const main = document.getElementById(STUDIO_MAIN_ID);
    fireEvent.click(screen.getByTestId('studio-skip-link'));

    expect(document.activeElement).toBe(main);
  });
});

describe('导航的 roving tabindex', () => {
  it('六个页签只留一个 Tab 停靠点，且停在当前页上', () => {
    renderShell('approvals');

    const stops = NAV_PAGES.map((entry) => screen.getByTestId(entry.testId)).filter(
      (button) => button.tabIndex === 0,
    );

    expect(stops).toHaveLength(1);
    expect(stops[0].getAttribute('data-testid')).toBe('nav-approvals');
    // 其余五个不可 Tab 到，但焦点仍可用方向键送进去（tabIndex=-1）。
    const rest = NAV_PAGES.map((entry) => screen.getByTestId(entry.testId)).filter(
      (button) => button.tabIndex === -1,
    );
    expect(rest).toHaveLength(NAV_PAGES.length - 1);
    // JOB-0088：星图回到导航；JOB-0106 又加了「内容包」，六个页签都在。没有搁置项时表与导航等长。
    expect(PAGES.some((entry) => entry.parked)).toBe(false);
    expect(NAV_PAGES).toHaveLength(PAGES.length);
    expect(screen.queryByTestId('nav-universe')).toBeTruthy();
  });

  it('方向键在页签之间移动焦点，并跟着换掉那个唯一的停靠点', () => {
    renderShell('approvals');

    const approvals = screen.getByTestId('nav-approvals');
    approvals.focus();

    // approvals 在可见导航里是第 5 个（index 4），下一站是 app-info。
    fireEvent.keyDown(approvals, { key: 'ArrowDown' });
    const appInfo = screen.getByTestId('nav-app-info');
    expect(document.activeElement).toBe(appInfo);
    expect(appInfo.tabIndex).toBe(0);
    expect(approvals.tabIndex).toBe(-1);

    // 已经在最后一个：再往下应回卷到第一个。
    fireEvent.keyDown(appInfo, { key: 'ArrowDown' });
    expect(document.activeElement).toBe(screen.getByTestId('nav-world'));

    // 从第一个往上：回卷到最后一个。
    fireEvent.keyDown(screen.getByTestId('nav-world'), { key: 'ArrowUp' });
    expect(document.activeElement).toBe(screen.getByTestId('nav-app-info'));
  });

  it('Home / End 直接到两端，左右键与上下键等价', () => {
    renderShell('approvals');

    const approvals = screen.getByTestId('nav-approvals');
    approvals.focus();

    fireEvent.keyDown(approvals, { key: 'Home' });
    expect(document.activeElement).toBe(screen.getByTestId('nav-world'));

    fireEvent.keyDown(screen.getByTestId('nav-world'), { key: 'End' });
    expect(document.activeElement).toBe(screen.getByTestId('nav-app-info'));

    fireEvent.keyDown(screen.getByTestId('nav-app-info'), { key: 'ArrowLeft' });
    expect(document.activeElement).toBe(screen.getByTestId('nav-approvals'));

    fireEvent.keyDown(screen.getByTestId('nav-approvals'), { key: 'ArrowRight' });
    expect(document.activeElement).toBe(screen.getByTestId('nav-app-info'));
  });

  it('切页后停靠点跟着当前页走', () => {
    renderShell('approvals');

    fireEvent.click(screen.getByTestId('nav-app-info'));

    expect(screen.getByTestId('nav-app-info').getAttribute('aria-current')).toBe('page');
    expect(screen.getByTestId('nav-app-info').tabIndex).toBe(0);
    expect(screen.getByTestId('nav-approvals').tabIndex).toBe(-1);
  });
});