/**
 * 卡片列表（JOB-0027，CAP-079）。
 *
 * 列表是面板对导出产物的索引，必须成立三条主张：
 *
 *   1. 行的文字就是卡片自己的文字 —— 名称与绰号按
 *      后端发来的样子出现，没有前缀、截断或改写；
 *   2. 读不出的卡片要**可见且有标记** —— 把它藏起来会让一个损坏的
 *      产物与一个没有卡片的世界无法区分，而提供选中它的选项
 *      则等于承诺了并不存在的文字；
 *   3. 顺序是后端的顺序（`card_id` 升序），所以列表不得重排或
 *      颠倒收到的内容：第二种排序就是第二个真相。
 *
 * 没有 Tauri，没有文件系统：列表作为一个值抵达。
 */
import { render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import type { CharacterCardList, CharacterCardSummary } from './client';
import { CardList } from './CardList';

const WORLD_ID = '2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b';
const CARD_A = 'A'.repeat(32);
const CARD_B = 'B'.repeat(32);
const CARD_C = 'C'.repeat(32);

function summary(overrides: Partial<CharacterCardSummary> = {}): CharacterCardSummary {
  return {
    card_id: CARD_A,
    readable: true,
    name: 'Ilya',
    epithet: 'the Quiet',
    created_by: 'manual',
    being_bound: false,
    problem: null,
    ...overrides,
  };
}

function list(cards: readonly CharacterCardSummary[]): CharacterCardList {
  return {
    world_id: WORLD_ID,
    total: cards.length,
    unreadable: cards.filter((card) => !card.readable).length,
    cards,
    correlation_id: 'studio-0042',
  };
}

function rowIds(container: HTMLElement): string[] {
  return [...container.querySelectorAll('[data-testid^="cards-row-"]')].map(
    (node) => node.getAttribute('data-testid') ?? '',
  );
}

describe('CardList / the rows carry the card’s own text', () => {
  it('renders the name and the epithet verbatim', () => {
    render(<CardList list={list([summary()])} selectedCardId={null} onSelect={() => {}} />);

    expect(screen.getByTestId(`cards-row-${CARD_A}`).textContent).toContain('Ilya');
    expect(screen.getByTestId(`cards-epithet-${CARD_A}`).textContent).toBe(
      '称号/原型：the Quiet',
    );
  });

  it('says a card has no epithet instead of inventing one', () => {
    render(
      <CardList
        list={list([summary({ epithet: null })])}
        selectedCardId={null}
        onSelect={() => {}}
      />,
    );

    expect(screen.getByTestId(`cards-epithet-${CARD_A}`).textContent).toBe(
      '称号/原型：（没有称号）',
    );
  });

  it('shows the provenance as a readable word, with the raw word available', () => {
    render(
      <CardList
        list={list([
          summary({ created_by: 'manual' }),
          summary({ card_id: CARD_B, created_by: 'ai', name: 'Rook' }),
          summary({ card_id: CARD_C, created_by: 'values', name: 'Sable' }),
        ])}
        selectedCardId={null}
        onSelect={() => {}}
      />,
    );

    expect(screen.getByTestId(`cards-provenance-${CARD_A}`).textContent).toBe('创建来源：手动');
    expect(screen.getByTestId(`cards-provenance-${CARD_B}`).textContent).toBe('创建来源：AI');
    expect(screen.getByTestId(`cards-provenance-${CARD_C}`).textContent).toBe('创建来源：数值推算');
  });

  it('marks whether the card is bound to a being the world holds', () => {
    render(
      <CardList
        list={list([
          summary({ card_id: CARD_A, being_bound: true }),
          summary({ card_id: CARD_B, being_bound: false }),
        ])}
        selectedCardId={null}
        onSelect={() => {}}
      />,
    );

    expect(screen.getByTestId(`cards-bound-${CARD_A}`).textContent).toBe('已绑定世界中的人物');
    expect(screen.getByTestId(`cards-bound-${CARD_B}`).textContent).toBe('未绑定人物');
  });
});

describe('CardList / the order is the backend’s', () => {
  it('renders the rows in the order it was given, without re-sorting', () => {
    // 有意既不按名称也不按 id 排序：列表必须是
    // `list_character_cards` 的忠实视图，而它本身已按 card_id 排序。
    const { container } = render(
      <CardList
        list={list([
          summary({ card_id: CARD_C, name: 'Zeta' }),
          summary({ card_id: CARD_A, name: 'Alpha' }),
          summary({ card_id: CARD_B, name: 'Mu' }),
        ])}
        selectedCardId={null}
        onSelect={() => {}}
      />,
    );

    expect(rowIds(container)).toEqual([
      `cards-row-${CARD_C}`,
      `cards-row-${CARD_A}`,
      `cards-row-${CARD_B}`,
    ]);
  });
});

describe('CardList / an unreadable card stays visible and is marked', () => {
  const broken = summary({
    card_id: CARD_B,
    readable: false,
    name: null,
    epithet: null,
    created_by: null,
    problem: 'card-document-invalid',
  });

  it('keeps the row, marks it, and names the reason', () => {
    render(<CardList list={list([broken])} selectedCardId={null} onSelect={() => {}} />);

    const row = screen.getByTestId(`cards-row-${CARD_B}`);
    expect(row.getAttribute('data-readable')).toBe('false');
    expect(screen.getByTestId(`cards-unreadable-${CARD_B}`).textContent).toBe('读不出来');
    expect(screen.getByTestId(`cards-problem-${CARD_B}`).textContent).toContain(
      'card.json 读不出来',
    );
    expect(screen.getByTestId(`cards-problem-${CARD_B}`).textContent).toContain(
      'card-document-invalid',
    );
  });

  it('does not pretend the broken card has a name', () => {
    render(<CardList list={list([broken])} selectedCardId={null} onSelect={() => {}} />);

    const row = screen.getByTestId(`cards-row-${CARD_B}`);
    expect(row.textContent).not.toContain('Ilya');
    // 该行仍用自己唯一稳定的东西来标识自己。
    expect(row.textContent).toContain(CARD_B);
  });

  it('offers no detail button, because there is no trustworthy text to show', () => {
    const onSelect = vi.fn();
    render(<CardList list={list([broken])} selectedCardId={null} onSelect={onSelect} />);

    expect(screen.queryByTestId(`cards-select-${CARD_B}`)).toBeNull();
    expect(screen.getByTestId(`cards-not-selectable-${CARD_B}`).textContent).toContain(
      '不显示空名字',
    );
    expect(onSelect).not.toHaveBeenCalled();
  });

  it('counts unreadable cards in its summary sentence', () => {
    render(
      <CardList
        list={list([summary({ card_id: CARD_A }), broken])}
        selectedCardId={null}
        onSelect={() => {}}
      />,
    );

    expect(screen.getByTestId('cards-list-summary').textContent).toBe(
      '这个世界有 2 张角色卡，其中 1 张读不出来。按 card_id 升序排列。',
    );
  });
});

describe('CardList / selection', () => {
  it('asks for the card id when 查看全文 is clicked', () => {
    const onSelect = vi.fn();
    render(<CardList list={list([summary()])} selectedCardId={null} onSelect={onSelect} />);

    screen.getByTestId(`cards-select-${CARD_A}`).click();

    expect(onSelect).toHaveBeenCalledTimes(1);
    expect(onSelect).toHaveBeenCalledWith(CARD_A);
  });

  it('marks the selected row without changing its text', () => {
    render(<CardList list={list([summary()])} selectedCardId={CARD_A} onSelect={() => {}} />);

    expect(screen.getByTestId(`cards-row-${CARD_A}`).getAttribute('data-selected')).toBe('true');
    expect(screen.getByTestId(`cards-selected-${CARD_A}`).textContent).toBe('已选中');
    expect(screen.getByTestId(`cards-row-${CARD_A}`).textContent).toContain('Ilya');
  });
});