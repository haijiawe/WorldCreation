/**
 * One card's full text (JOB-0027, CAP-079).
 *
 * The assertion that matters most is the boring one: `textContent` of the description
 * element equals the description string byte for byte — same characters, same newlines,
 * no ellipsis, no trimming, no "…". A card whose text is silently shortened is worse than
 * a card that fails to load, because the shortening is invisible.
 *
 * The rest pins the surrounding claims: every text field is shown, absent fields say they
 * are absent instead of being filled in, and the three non-ready states render.
 */
import { ErrorCode } from '@worldcreation/contracts';
import { render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import type { CharacterCard, CharacterCardReport, CharacterCardView } from './client';
import { CardDetail } from './CardDetail';
import type { CardDetailState } from './useCards';

const WORLD_ID = '2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b';
const CARD_A = 'A'.repeat(32);
const CONTENT_HASH = '0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0';

/**
 * A description with a blank line, a trailing space and a long unbroken run: all three are
 * things a "helpful" truncator or re-wrapper would eat.
 */
const DESCRIPTION = 'A cartographer.\n\nMaps the coast  \nand the river_that_runs_a_long_way_to_the_sea.';

function card(overrides: Partial<CharacterCard> = {}): CharacterCard {
  return {
    schema_version: 1,
    card_id: CARD_A,
    name: 'Ilya',
    epithet: 'the Quiet',
    description: DESCRIPTION,
    tags: ['cartographer', 'coastal'],
    being_id: null,
    created_by: 'manual',
    ...overrides,
  };
}

function report(overrides: Partial<CharacterCardReport> = {}): CharacterCardReport {
  return {
    manifest_schema_version: 1,
    card_schema_version: 1,
    export_kind: 'character-card',
    world_id: WORLD_ID,
    card_id: CARD_A,
    directory: `worlds/${WORLD_ID}/cards/character-${CARD_A}`,
    content_hash: CONTENT_HASH,
    created: false,
    being_bound: false,
    warnings: [],
    correlation_id: 'studio-0042',
    ...overrides,
  };
}

function view(overrides: { card?: Partial<CharacterCard>; report?: Partial<CharacterCardReport> } = {}): CharacterCardView {
  return { card: card(overrides.card), report: report(overrides.report) };
}

function ready(value: CharacterCardView): CardDetailState {
  return { status: 'ready', view: value };
}

describe('CardDetail / the text is shown verbatim', () => {
  it('renders the description byte for byte, newlines and spacing included', () => {
    render(<CardDetail state={ready(view())} onReload={() => {}} />);

    const description = screen.getByTestId('card-detail-description');
    expect(description.textContent).toBe(DESCRIPTION);
    // Guards against a mutation that trims, collapses or ellipsizes the text.
    expect(description.textContent).not.toContain('…');
    expect(description.textContent).toContain('\n\n');
    expect(description.textContent).toContain('coast  \n');
    expect(description.textContent?.endsWith('_sea.')).toBe(true);
  });

  it('says the text is verbatim rather than leaving the reader to assume it', () => {
    render(<CardDetail state={ready(view())} onReload={() => {}} />);

    expect(screen.getByTestId('card-detail-verbatim-note').textContent).toContain(
      '逐字来自卡片文件',
    );
  });

  it('shows the name as the card spells it', () => {
    render(<CardDetail state={ready(view({ card: { name: 'Ilya the Younger' } }))} onReload={() => {}} />);

    expect(screen.getByTestId('card-detail-name').textContent).toBe('Ilya the Younger');
  });

  it('shows every tag verbatim, in order', () => {
    render(
      <CardDetail
        state={ready(view({ card: { tags: ['cartographer', 'coastal', 'quiet'] } }))}
        onReload={() => {}}
      />,
    );

    const tags = [...screen.getByTestId('card-detail-tags').querySelectorAll('li')].map(
      (node) => node.textContent,
    );
    expect(tags).toEqual(['cartographer', 'coastal', 'quiet']);
  });
});

describe('CardDetail / absent fields are named, not filled in', () => {
  it('says there is no epithet instead of showing an empty string', () => {
    render(<CardDetail state={ready(view({ card: { epithet: null } }))} onReload={() => {}} />);

    expect(screen.getByTestId('card-detail-epithet').textContent).toBe('（没有称号）');
  });

  it('says there are no tags instead of rendering an empty list', () => {
    render(<CardDetail state={ready(view({ card: { tags: [] } }))} onReload={() => {}} />);

    expect(screen.getByTestId('card-detail-no-tags')).toBeTruthy();
    expect(screen.queryByTestId('card-detail-tags')).toBeNull();
  });

  it('says the card is unbound instead of inventing a being id', () => {
    render(<CardDetail state={ready(view())} onReload={() => {}} />);

    expect(screen.getByTestId('card-detail-being').textContent).toBe('未绑定人物');
  });

  it('says there are no warnings instead of hiding the question', () => {
    render(<CardDetail state={ready(view())} onReload={() => {}} />);

    expect(screen.getByTestId('card-detail-no-warnings').textContent).toBe('没有警告');
  });
});

describe('CardDetail / the metadata beside the text', () => {
  it('shows the provenance in words and keeps the raw word', () => {
    render(<CardDetail state={ready(view())} onReload={() => {}} />);

    const provenance = screen.getByTestId('card-detail-created-by');
    expect(provenance.textContent).toContain('手动');
    expect(provenance.textContent).toContain('manual');
  });

  it('shows the bound being when there is one', () => {
    const beingId = '7'.repeat(32);
    render(
      <CardDetail
        state={ready(view({ card: { being_id: beingId }, report: { being_bound: true } }))}
        onReload={() => {}}
      />,
    );

    expect(screen.getByTestId('card-detail-being').textContent).toBe(beingId);
  });

  it('shows the artifact facts a reader needs to check the file against', () => {
    render(<CardDetail state={ready(view())} onReload={() => {}} />);

    expect(screen.getByTestId('card-detail-card-id').textContent).toBe(CARD_A);
    expect(screen.getByTestId('card-detail-schema-version').textContent).toBe('1');
    expect(screen.getByTestId('card-detail-export-kind').textContent).toBe('character-card');
    expect(screen.getByTestId('card-detail-directory').textContent).toBe(
      `worlds/${WORLD_ID}/cards/character-${CARD_A}`,
    );
    expect(screen.getByTestId('card-detail-content-hash').textContent).toBe(CONTENT_HASH);
    expect(screen.getByTestId('card-detail-correlation').textContent).toBe('studio-0042');
  });

  it('distinguishes a fresh write from an identical existing artifact', () => {
    const { unmount } = render(
      <CardDetail state={ready(view({ report: { created: true } }))} onReload={() => {}} />,
    );
    expect(screen.getByTestId('card-detail-created').textContent).toBe('刚写入');
    unmount();

    render(<CardDetail state={ready(view({ report: { created: false } }))} onReload={() => {}} />);
    expect(screen.getByTestId('card-detail-created').textContent).toBe('已存在，内容一致');
  });

  it('shows warnings verbatim, because a warning word is a fact about the file', () => {
    render(
      <CardDetail
        state={ready(view({ report: { warnings: ['card-from-another-world'] } }))}
        onReload={() => {}}
      />,
    );

    expect(screen.getByTestId('card-detail-warnings').textContent).toBe('card-from-another-world');
  });
});

describe('CardDetail / the non-ready states', () => {
  it('asks for a selection while nothing is selected', () => {
    render(<CardDetail state={{ status: 'idle' }} onReload={() => {}} />);

    expect(screen.getByTestId('cards-detail-idle').textContent).toContain('从左边选一张卡片');
  });

  it('says it is reading', () => {
    render(<CardDetail state={{ status: 'loading' }} onReload={() => {}} />);

    expect(screen.getByTestId('cards-detail-loading').textContent).toContain('正在读取卡片全文');
  });

  it('renders a failed read as an error card, never as empty text', () => {
    render(
      <CardDetail
        state={{
          status: 'error',
          failure: {
            kind: 'not_retryable',
            code: ErrorCode.InvalidArgument,
            detail: 'card AAAA is not stored in this world',
            title: '这张卡片不在了（CARD_NOT_FOUND）',
            explanation: '卡片目录在列出之后被移走或改名了。',
            recovery: '重新加载卡片列表。',
            retryable: false,
            correlationId: 'studio-0042',
          },
        }}
        onReload={() => {}}
      />,
    );

    expect(screen.getByTestId('cards-detail-error')).toBeTruthy();
    expect(screen.getByTestId('cards-detail-error-code').textContent).toBe('INVALID_ARGUMENT');
    // No description element exists: an error must not render a placeholder card body.
    expect(screen.queryByTestId('card-detail-description')).toBeNull();
  });

  it('renders backpressure as its own state with a backoff retry', () => {
    const onReload = vi.fn();
    render(
      <CardDetail
        state={{
          status: 'backpressure',
          failure: {
            kind: 'backpressure',
            code: ErrorCode.Backpressure,
            detail: 'queue full',
            title: '模拟正忙（BACKPRESSURE）',
            explanation: '请求被拒绝了，因为队列已满。',
            recovery: '等一会儿再试。',
            retryable: true,
            correlationId: 'studio-7777',
          },
        }}
        onReload={onReload}
      />,
    );

    expect(screen.getByTestId('cards-detail-backpressure')).toBeTruthy();
    screen.getByTestId('cards-detail-backpressure-retry').click();
    expect(onReload).toHaveBeenCalledTimes(1);
  });
});