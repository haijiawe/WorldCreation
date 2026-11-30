/**
 * 铸卡表单：对一张内容寻址的卡“编辑”，意思就是再写一张。
 *
 * 这些测试关心的是让它诚实的两个句子，而不是写入路径：
 *
 *   * 提交前，表单说明结果是**新**卡，旧卡保留；
 *   * 提交后，它把旧 id 显示在新 id 旁边，于是“为什么现在有两张卡？”
 *     在页面上就有答案。当内容没有变化时，两个 id 相等，表单
 *     说明没有新增卡片——那是“成功”会成为谎言的唯一情形。
 *
 * client 是注入的，不碰任何 Tauri 桥。假宿主记录每一份草稿，
 * *在应答之前*记录，且从不铺在真实 client 之上，这站的是那个陷阱的安全一侧；
 * 本仓记录过它（先装覆盖再铺开的替身会停止记录）。
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import type {
  CardsClient,
  CharacterCard,
  CharacterCardDraft,
  CharacterCardReport,
  CreateCardOptions,
} from './client';
import { MAX_EPITHET_BYTES, MAX_NAME_BYTES } from './cardLimits';
import { CardEditForm } from './CardEditForm';

const WORLD_ID = '2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b';
const CARD_OLD = 'A'.repeat(32);
const CARD_NEW = 'B'.repeat(32);
const CONTENT_HASH = '0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0';

function card(overrides: Partial<CharacterCard> = {}): CharacterCard {
  return {
    schema_version: 1,
    card_id: CARD_OLD,
    name: 'Ilya',
    epithet: 'the Quiet',
    description: 'One who maps the coast.',
    tags: ['cartographer', 'coast'],
    being_id: null,
    created_by: 'manual',
    ...overrides,
  };
}

function report(cardId: string, overrides: Partial<CharacterCardReport> = {}): CharacterCardReport {
  return {
    manifest_schema_version: 1,
    card_schema_version: 1,
    export_kind: 'character-card',
    world_id: WORLD_ID,
    card_id: cardId,
    directory: `worlds/${WORLD_ID}/cards/character-${cardId}`,
    content_hash: CONTENT_HASH,
    created: true,
    being_bound: false,
    warnings: [],
    correlation_id: 'studio-0042',
    ...overrides,
  };
}

interface Host {
  readonly client: CardsClient;
  /** 交给 `createCard` 的每个草稿，按调用顺序排列。 */
  readonly drafts: CharacterCardDraft[];
}

/** * 一个 CardsClient：其余四条 command 大声拒绝，create 则按脚本应答。 */
function host(create: (options: CreateCardOptions) => Promise<CharacterCardReport>): Host {
  const drafts: CharacterCardDraft[] = [];
  const refuse = (name: string) => async () => {
    throw new Error(`CardEditForm must not call ${name}: it only writes a new card`);
  };
  const client: CardsClient = {
    listCards: refuse('listCards'),
    getCard: refuse('getCard'),
    async createCard(options) {
      // 先记录再委托：这是假宿主，所以“宿主看到了这份草稿”才是被测
      // 的事实，即使宿主随后拒绝了它。
      drafts.push(options.draft);
      return await create(options);
    },
    exportCard: refuse('exportCard'),
    importCard: refuse('importCard'),
  };
  return { client, drafts };
}

function value(testId: string): string {
  return (screen.getByTestId(testId) as HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement)
    .value;
}

function type(testId: string, text: string): void {
  fireEvent.change(screen.getByTestId(testId), { target: { value: text } });
}

function submit(): void {
  fireEvent.submit(screen.getByTestId('card-edit-form'));
}

function renderForm(overrides: {
  readonly client: CardsClient;
  readonly card?: CharacterCard;
  readonly onForged?: (answered: CharacterCardReport) => void;
  readonly onCancel?: () => void;
}) {
  const onForged = overrides.onForged ?? (() => {});
  const onCancel = overrides.onCancel ?? (() => {});
  render(
    <CardEditForm
      client={overrides.client}
      worldId={WORLD_ID}
      card={overrides.card ?? card()}
      onForged={onForged}
      onCancel={onCancel}
    />,
  );
}

describe('CardEditForm / it is a forge, and it says so', () => {
  it('loads the existing card into the fields', () => {
    renderForm({ client: host(async () => report(CARD_NEW)).client });

    expect(value('card-edit-name')).toBe('Ilya');
    expect(value('card-edit-epithet')).toBe('the Quiet');
    expect(value('card-edit-description')).toBe('One who maps the coast.');
    expect(value('card-edit-tags')).toBe('cartographer, coast');
    expect(value('card-edit-created-by')).toBe('manual');
  });

  it('states that submitting produces a new card and leaves the old one in place', () => {
    renderForm({ client: host(async () => report(CARD_NEW)).client });

    const note = screen.getByTestId('card-edit-note').textContent ?? '';
    expect(note).toContain('不是就地编辑');
    expect(note).toContain('是另一张卡');
    expect(note).toContain('旧卡原样留在原处');
    // 被用来铸卡的源卡在开头就点名，而不是只在写入之后。
    expect(screen.getByTestId('card-edit-source-id').textContent).toBe(CARD_OLD);
  });

  it('labels the submit button as writing a new card', () => {
    renderForm({ client: host(async () => report(CARD_NEW)).client });

    expect(screen.getByTestId('card-edit-submit').textContent).toBe('写入新卡');
  });

  it('warns before the submit that an untouched form would write the same card again', () => {
    renderForm({ client: host(async () => report(CARD_OLD, { created: false })).client });

    const hint = screen.getByTestId('card-edit-unchanged');
    // 这句话的要点：内容寻址 id 意味着对未改动的卡点“保存”不能
    // 产出第二张，所以要在往返之前而不是之后告诉用户。
    expect(hint.textContent).toContain('同一张卡');
    expect(hint.textContent).toContain('不会多出一条');
    expect(hint.textContent).toContain('改一个字段才会出现第二张卡');
  });

  it('drops that warning once a field really changes, but not for respaced tags', () => {
    renderForm({ client: host(async () => report(CARD_NEW)).client });

    // 标签的标点与空白被规范化成同一列表，所以草稿仍是
    // 旧卡，警告依然成立。
    type('card-edit-tags', 'cartographer,coast');
    expect(screen.queryByTestId('card-edit-unchanged')).toBeTruthy();

    type('card-edit-name', 'Ilva');
    expect(screen.queryByTestId('card-edit-unchanged')).toBeNull();
  });
});

describe('CardEditForm / the write', () => {
  it('submits the edited fields as a new draft and shows the old id next to the new one', async () => {
    const onForged = vi.fn();
    const scripted = host(async () => report(CARD_NEW));
    renderForm({ client: scripted.client, card: card({ being_id: null }), onForged });

    type('card-edit-name', 'Ilva');
    type('card-edit-tags', 'cartographer, coast');
    submit();

    await waitFor(() => expect(screen.getByTestId('card-edit-done')).toBeTruthy());

    expect(scripted.drafts).toHaveLength(1);
    expect(scripted.drafts[0].name).toBe('Ilva');
    expect(scripted.drafts[0].epithet).toBe('the Quiet');
    expect(scripted.drafts[0].description).toBe('One who maps the coast.');
    expect(scripted.drafts[0].tags).toEqual(['cartographer', 'coast']);
    expect(scripted.drafts[0].created_by).toBe('manual');

    // 要求：两个 id 并排显示，让读者能看出为什么会有两张卡。
    expect(screen.getByTestId('card-edit-old-id').textContent).toBe(CARD_OLD);
    expect(screen.getByTestId('card-edit-new-id').textContent).toBe(CARD_NEW);
    expect(screen.getByTestId('card-edit-verdict').textContent).toContain('两条');
    expect(screen.getByTestId('card-edit-done-directory').textContent).toContain(
      `character-${CARD_NEW}`,
    );

    expect(onForged).toHaveBeenCalledTimes(1);
    expect(onForged.mock.calls[0][0].card_id).toBe(CARD_NEW);
  });

  it('says no card was added when the content did not change', async () => {
    // 内容寻址 id 意味着未变的草稿会找到同一产物：宿主报告
    // `created: false` 和同一个 id。在那里声称有写入就是撒谎。
    const onForged = vi.fn();
    const scripted = host(async () => report(CARD_OLD, { created: false }));
    renderForm({ client: scripted.client, onForged });

    submit();

    await waitFor(() => expect(screen.getByTestId('card-edit-done')).toBeTruthy());

    expect(screen.getByTestId('card-edit-old-id').textContent).toBe(CARD_OLD);
    expect(screen.getByTestId('card-edit-new-id').textContent).toBe(CARD_OLD);

    const verdict = screen.getByTestId('card-edit-verdict');
    expect(verdict.textContent).toContain('没有新增');
    expect(verdict.textContent).not.toContain('已写入');
    expect(verdict.getAttribute('data-created')).toBe('false');
    expect(onForged).toHaveBeenCalledTimes(1);
  });

  it('drops a duplicate tag the field produced, rather than earning a host refusal', async () => {
    const scripted = host(async () => report(CARD_NEW));
    renderForm({ client: scripted.client });

    type('card-edit-tags', 'coast, river, coast');
    submit();

    await waitFor(() => expect(screen.getByTestId('card-edit-done')).toBeTruthy());
    expect(scripted.drafts[0].tags).toEqual(['coast', 'river']);
  });

  it('shows the host refusal and shows no result block', async () => {
    const onForged = vi.fn();
    const scripted = host(async () => {
      throw {
        code: 'INVALID_ARGUMENT',
        message: 'the card text carries a control character',
        details: { reason: 'card-control-character' },
        correlation_id: 'studio-0042',
      };
    });
    renderForm({ client: scripted.client, onForged });

    type('card-edit-name', 'Ilya\u0007');
    submit();

    await waitFor(() => expect(screen.getByTestId('card-edit-error')).toBeTruthy());
    expect(screen.getByTestId('card-edit-error').textContent).toContain('card-control-character');
    expect(screen.queryByTestId('card-edit-done')).toBeNull();
    expect(onForged).not.toHaveBeenCalled();
  });
});

describe('CardEditForm / the binding it does not edit', () => {
  it('carries the old card’s being_id through the new draft, and says so', async () => {
    const scripted = host(async () => report(CARD_NEW, { being_bound: true }));
    renderForm({ client: scripted.client, card: card({ being_id: 'being-7' }) });

    expect(screen.getByTestId('card-edit-being-note').textContent).toContain('being-7');

    submit();

    await waitFor(() => expect(screen.getByTestId('card-edit-done')).toBeTruthy());
    expect(scripted.drafts[0].being_id).toBe('being-7');
  });

  it('sends no being_id for an unbound card, and shows no binding note', async () => {
    const scripted = host(async () => report(CARD_NEW));
    renderForm({ client: scripted.client, card: card({ being_id: null }) });

    expect(screen.queryByTestId('card-edit-being-note')).toBeNull();

    submit();

    await waitFor(() => expect(screen.getByTestId('card-edit-done')).toBeTruthy());
    expect(scripted.drafts[0].being_id).toBeUndefined();
  });
});

describe('CardEditForm / provenance and limits come from the shared sources', () => {
  it('explains that a values-derived provenance cannot be carried into the draft', () => {
    renderForm({ client: host(async () => report(CARD_NEW)).client, card: card({ created_by: 'values' }) });

    const note = screen.getByTestId('card-edit-provenance-note').textContent ?? '';
    expect(note).toContain('由世界派生');
    expect(note).toContain('新卡的来源');
    // `values` 不是草稿词，所以选择器从一个宿主接受的词开始。
    expect(value('card-edit-created-by')).toBe('manual');
  });

  it('takes maxLength from the shared limit rather than a literal', () => {
    renderForm({ client: host(async () => report(CARD_NEW)).client });

    expect((screen.getByTestId('card-edit-name') as HTMLInputElement).maxLength).toBe(
      MAX_NAME_BYTES,
    );
    expect((screen.getByTestId('card-edit-epithet') as HTMLInputElement).maxLength).toBe(
      MAX_EPITHET_BYTES,
    );
  });

  it('counts the name in UTF-8 bytes, so a 43-character CJK name reads as 129', () => {
    renderForm({ client: host(async () => report(CARD_NEW)).client });

    type('card-edit-name', '守'.repeat(43));

    const counter = screen.getByTestId('card-edit-name-bytes');
    expect(counter.textContent).toBe(`129/${MAX_NAME_BYTES} 字节`);
    expect(counter.getAttribute('data-over')).toBe('true');
  });
});

describe('CardEditForm / cancelling', () => {
  it('cancels without writing anything', () => {
    const onCancel = vi.fn();
    const scripted = host(async () => report(CARD_NEW));
    renderForm({ client: scripted.client, onCancel });

    fireEvent.click(screen.getByTestId('card-edit-cancel'));

    expect(onCancel).toHaveBeenCalledTimes(1);
    expect(scripted.drafts).toHaveLength(0);
  });
});
