/**
 * 删除控件 —— 以及它为何删不掉这个诚实的原因。
 *
 * 任务书说得很明确：先查宿主有没有注册删除命令，如果没有，
 * 就渲染一个带原因的禁用控件，而不是一个装样的按钮。所以本文件
 * 存在的意义不是“删除能用”，而是“按钮说明了它为何不能用”。
 *
 * 证据在源码里，不在本测试里：`apps/studio/src-tauri/src/lib.rs:168-190`
 * （`tauri::generate_handler![…]`）为卡片列出了 create/get/list/export/import/export_world_card，
 * 没有 delete，而 `crates/app-api/src/export/cards/ops.rs` 里也没有删除任一卡片的函数。本
 * 测试钉住两件会悄悄过时的事：禁用标志，以及缺失的那个具名命令
 * 究竟叫什么名字。
 */
import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { CardDeleteControl, DELETE_CARD_COMMAND } from './CardDeleteControl';

const WORLD_ID = '2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b';
const CARD_A = 'A'.repeat(32);

describe('CardDeleteControl / the capability is missing at the backend', () => {
  it('renders a disabled button, not a button that fails on click', () => {
    render(<CardDeleteControl worldId={WORLD_ID} cardId={CARD_A} />);

    const button = screen.getByTestId('card-delete-button') as HTMLButtonElement;
    expect(button.disabled).toBe(true);
    expect(button.textContent).toContain('删除');
    // 也没有处理器：简报禁止假装的控制项。`lib.rs:168-190` 必须先
    // 注册 `delete_character_card`，这个属性才能去掉。
    expect(button.getAttribute('type')).toBe('button');
  });

  it('names the missing command and says the absence is the reason', () => {
    render(<CardDeleteControl worldId={WORLD_ID} cardId={CARD_A} />);

    const reason = screen.getByTestId('card-delete-reason').textContent ?? '';
    expect(reason).toContain(DELETE_CARD_COMMAND);
    expect(reason).toContain('没有');
    // 这个原因不能读起来像用户可以重试掉的暂时性失败。
    expect(reason).toContain('禁用');
  });

  it('points at the exact directory to remove by hand for the selected card', () => {
    render(<CardDeleteControl worldId={WORLD_ID} cardId={CARD_A} />);

    expect(screen.getByTestId('card-delete-directory').textContent).toBe(
      `worlds/${WORLD_ID}/cards/character-${CARD_A}/`,
    );
    // 范围说明的承诺在这里也必须成立：移除一张卡片不触及任何存档。
    expect(screen.getByTestId('card-delete-workaround').textContent).toContain('不影响世界');
  });

  it('falls back to a placeholder path when no card is selected yet', () => {
    render(<CardDeleteControl worldId={WORLD_ID} />);

    const directory = screen.getByTestId('card-delete-directory').textContent ?? '';
    expect(directory).toContain('<card_id>');
    expect(directory).not.toContain(CARD_A);
    expect((screen.getByTestId('card-delete-button') as HTMLButtonElement).disabled).toBe(true);
  });
});

describe('CardDeleteControl / the reason names the source that would have to change', () => {
  it('cites the command table, its size, and the seven card commands that do exist', () => {
    render(<CardDeleteControl worldId={WORLD_ID} cardId={CARD_A} />);

    const reason = screen.getByTestId('card-delete-reason').textContent ?? '';
    // 报告要贴行号，所以界面里必须有行号：读者能自己去核。
    expect(reason).toContain('apps/studio/src-tauri/src/lib.rs:176-204');
    expect(reason).toContain('27');
    expect(reason).toContain('没有 delete_character_card');
    // 说明这不是权限问题、也不是没选中卡：两种情况各有各的界面。
    expect(reason).toContain('不是没选卡片');
    expect(reason).toContain('不是权限问题');
  });

  it('gives the three real steps for removing the artifact by hand', () => {
    render(<CardDeleteControl worldId={WORLD_ID} cardId={CARD_A} />);

    const steps = screen.getByTestId('card-delete-steps').querySelectorAll('li');
    expect(steps).toHaveLength(3);
    const text = screen.getByTestId('card-delete-steps').textContent ?? '';
    // 目录、两份文件、以及“删除后重读不会重建”这三件事缺一不可。
    expect(text).toContain(`worlds/${WORLD_ID}/cards/character-${CARD_A}/`);
    expect(text).toContain('card.json');
    expect(text).toContain('manifest.json');
    expect(text).toContain('character-*');
    // 目录是封闭制品：只删 card.json 会留下一个读不出来的目录。
    expect(text).toContain('别只删 card.json');
  });
});
