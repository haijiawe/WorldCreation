/**
 * 传输面板拆分后的「空态 / 不可逆提示 / 诚实禁用」三组行为。
 *
 * 这三组单独成文件，而不是塞进 `WorldTransferPanel.test.tsx`：那个文件钉的是**契约**
 * （发出去的参数、原样显示的数字、宿主拒绝的复述），这里钉的是**文案层面的诚实性** ——
 * 「没有数据」不许写成「读取失败」、危险操作必须说清不可逆、宿主没有的命令必须承认没有。
 * 两类断言会一起变大，混在一个文件里迟早没人愿意读。
 */
import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { clearActionLog } from '../diagnostics/ActionLog';

import type { WorldTransferClient } from './WorldTransferPanel';
import { WorldTransferPanel } from './WorldTransferPanel';
import { IDLE } from './transferFailures';

const WORLD_ID = 'A'.repeat(26);

/** 全部方法都 reject：这组用例只看**不调用**宿主时页面上写了什么。 */
function unconfiguredClient(): WorldTransferClient {
  const reject = (): Promise<never> => Promise.reject(new Error('这组用例不应该调用宿主'));
  return {
    exportWorld: reject,
    importWorld: reject,
    exportFateChart: reject,
    exportCharacterCard: reject,
    importCharacterCard: reject,
    exportWorldCard: reject,
    importWorldCard: reject,
  };
}

function renderPanel() {
  clearActionLog();
  return render(<WorldTransferPanel client={unconfiguredClient()} worldId={WORLD_ID} />);
}

describe('传输面板：空态与失败必须分得开', () => {
  it('还没尝试过导入时给出空态，并说明这不是读取失败', () => {
    renderPanel();
    const empty = screen.getByTestId('world-import-items-empty');
    expect(empty.textContent).toContain('还没有尝试过导入');
    // 空 ≠ 失败：这句话是这块区域存在的理由，不能被改成一句「暂无数据」。
    expect(empty.textContent).toContain('不是「读不出来」');
    // 尝试列表由面板自己累积，不来自宿主 —— 所以它根本没有「读取失败」这种状态。
    expect(empty.textContent).toContain('由面板自己累积');
  });

  it('尝试列表容器常驻，空态与有内容走同一个容器', () => {
    renderPanel();
    // 容器常驻意味着「一条都没有」和「有一条失败」不会长得像两种不同的东西。
    expect(screen.getByTestId('world-import-items')).toBeTruthy();
    expect(screen.getByTestId('world-import-items-empty')).toBeTruthy();
  });

  it('导入失败前不会凭空出现尝试条目', () => {
    renderPanel();
    expect(screen.queryByTestId('world-import-item-0')).toBeNull();
  });
});

describe('传输面板：危险操作的不可逆提示', () => {
  it('导入区说明「重导要先删目录」这件事不可逆', () => {
    renderPanel();
    const note = screen.getByTestId('world-import-irreversible');
    expect(note.textContent).toContain('不可逆');
    expect(note.textContent).toContain('回收站');
    // 必须同时说清「面板不替你删」，否则读者会以为这里有个隐藏的清理动作。
    expect(note.textContent).toContain('不会替你删');
  });

  it('导出区不假装知道宿主在目标已存在时会怎么做', () => {
    renderPanel();
    const note = screen.getByTestId('world-export-overwrite-note');
    expect(note.textContent).toContain('不会');
    // 宿主的真实行为没有被本面板验证过，所以文案把裁决权交回给它返回的错误。
    expect(note.textContent).toContain('以它返回的错误为准');
  });
});

describe('传输面板：宿主没有的命令必须诚实禁用', () => {
  it('命盘导入按钮禁用，并给出「宿主没注册这个命令」的原因', () => {
    renderPanel();
    const button = screen.getByTestId('fate-chart-import-button') as HTMLButtonElement;
    expect(button.disabled).toBe(true);
    const reason = screen.getByTestId('fate-chart-import-reason');
    expect(reason.textContent).toContain('import_fate_chart');
    expect(reason.textContent).toContain('没有');
  });

  it('禁用之外还给替代做法：复制导出目录', () => {
    renderPanel();
    const workaround = screen.getByTestId('fate-chart-import-workaround');
    expect(workaround.textContent).toContain('exports/fate-');
    expect(screen.getByTestId('fate-chart-import-directory').textContent).toContain(WORLD_ID);
  });

  it('禁用不等于消失：导出命盘仍然可用', () => {
    renderPanel();
    const submit = screen.getByTestId('fate-chart-submit') as HTMLButtonElement;
    expect(submit.disabled).toBe(false);
  });
});

describe('传输面板：本地校验不消耗「尝试」', () => {
  it('空导入路径被本地拒绝，不留下一条假尝试', () => {
    renderPanel();
    fireEvent.click(screen.getByTestId('world-import-submit'));
    // 没有调用宿主（client 全是 reject），所以失败是本地的。
    expect(screen.getByTestId('world-import-error').textContent).toContain('还没填从哪儿导入');
    // 关键：本地拒绝不该在「本次会话的导入尝试」里留下一条 —— 那个列表记录的是真实发起的尝试。
    expect(screen.queryByTestId('world-import-item-0')).toBeNull();
    expect(screen.getByTestId('world-import-items-empty')).toBeTruthy();
  });

  it('空导出路径给出本地原因，且不出现报告块', () => {
    renderPanel();
    fireEvent.click(screen.getByTestId('world-export-submit'));
    expect(screen.getByTestId('world-export-error').textContent).toContain('还没填导出到哪儿');
    expect(screen.queryByTestId('world-export-report')).toBeNull();
  });
});

describe('传输面板：未开始的状态', () => {
  it('OUTCOME 的初值是 idle，不是「成功一个空报告」', () => {
    // 这一条钉的是类型层面的事实：IDLE 没有 report 字段，所以「还没开始」不可能被渲染成
    // 一份内容为空的报告 —— 那会让「没有数据」和「数据为 0」混成同一个样子。
    expect(IDLE.kind).toBe('idle');
    expect('report' in IDLE).toBe(false);
  });
});
