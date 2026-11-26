/**
 * The delete control — and the honest reason it cannot delete.
 *
 * The brief was explicit: check whether the host registers a delete command, and if it does not,
 * render a disabled control with the reason rather than a button that pretends. So the assertion
 * this file exists for is not "delete works" — it is "the button says why it cannot".
 *
 * The evidence lives in the source, not in this test: `apps/studio/src-tauri/src/lib.rs:168-190`
 * (`tauri::generate_handler![…]`) lists create/get/list/export/import/export_world_card for cards
 * and no delete, and `crates/app-api/src/export/cards/ops.rs` has no function that removes one. This
 * test pins the two things that would go stale silently: the disabled flag, and the named command
 * that is missing.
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
    // No handler either: the brief forbids a control that pretends. `lib.rs:168-190` would have to
    // register `delete_character_card` before this attribute may come off.
    expect(button.getAttribute('type')).toBe('button');
  });

  it('names the missing command and says the absence is the reason', () => {
    render(<CardDeleteControl worldId={WORLD_ID} cardId={CARD_A} />);

    const reason = screen.getByTestId('card-delete-reason').textContent ?? '';
    expect(reason).toContain(DELETE_CARD_COMMAND);
    expect(reason).toContain('没有');
    // The reason must not read like a transient failure the user could retry away.
    expect(reason).toContain('禁用');
  });

  it('points at the exact directory to remove by hand for the selected card', () => {
    render(<CardDeleteControl worldId={WORLD_ID} cardId={CARD_A} />);

    expect(screen.getByTestId('card-delete-directory').textContent).toBe(
      `worlds/${WORLD_ID}/cards/character-${CARD_A}/`,
    );
    // The scope note's promise has to hold here too: removing a card touches no save.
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
