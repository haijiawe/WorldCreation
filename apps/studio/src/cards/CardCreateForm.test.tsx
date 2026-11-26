/**
 * The create form (JOB-0052): the entry point CAP-079 was missing.
 *
 * These tests pin the four things that make the form worth having rather than a text box:
 *
 *   * it sends the frozen wire shape, with absent optionals omitted rather than sent as `null` —
 *     the host's `CharacterCardDraft` uses `deny_unknown_fields` and `#[serde(default)]`, so a
 *     `null` where an `Option` belongs is a decode error;
 *   * it refuses locally what the host refuses, counted in UTF-8 bytes (the Chinese-name case);
 *   * a success reports the content-derived card id and tells the parent to re-read the list;
 *   * a refusal from the host is explained as a *card* problem, not as a bad query.
 *
 * Interaction uses `fireEvent`, the helper the rest of this suite already uses; adding
 * `@testing-library/user-event` for one file would be a dependency bought with a style split.
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { CardCreateForm, draftFrom, splitTags } from './CardCreateForm';
import type { CharacterCardDraft, CharacterCardReport, CardsClient } from './client';
import { createStubCardsClient } from './client';

const WORLD_ID = 'A'.repeat(26);

function report(overrides: Partial<CharacterCardReport> = {}): CharacterCardReport {
  return {
    manifest_schema_version: 1,
    card_schema_version: 1,
    export_kind: 'character-card',
    world_id: WORLD_ID,
    card_id: 'B'.repeat(32),
    directory: 'cards/character-BBBBBB',
    content_hash: 'c'.repeat(64),
    created: true,
    being_bound: false,
    warnings: [],
    correlation_id: 'studio-0052',
    ...overrides,
  };
}

/** A client that records the draft it was handed. */
function recordingClient(answer: CharacterCardReport | unknown) {
  const calls: CharacterCardDraft[] = [];
  const base = createStubCardsClient(
    answer instanceof Error
      ? { createError: answer }
      : typeof answer === 'object' && answer !== null && 'code' in (answer as object)
        ? { createError: answer }
        : { createReport: answer as CharacterCardReport },
  );
  const client: CardsClient = {
    ...base,
    async createCard(options) {
      // Record only what actually got through: the stub runs the same request validation the
      // production client runs, so a draft refused before the wire must not appear here. Pushing
      // first would have made the two "refused locally" arms pass against a form that sent
      // everything, which is the one thing they exist to rule out.
      const answered = await base.createCard(options);
      calls.push(options.draft);
      return answered;
    },
  };
  return { client, calls };
}

function type(testId: string, value: string) {
  fireEvent.change(screen.getByTestId(testId), { target: { value } });
}

describe('splitTags', () => {
  it('trims, drops empties and removes duplicates', () => {
    expect(splitTags(' 旧神, 边镇 ,,旧神, ')).toEqual(['旧神', '边镇']);
    expect(splitTags('')).toEqual([]);
    expect(splitTags(' , , ')).toEqual([]);
  });
});

describe('draftFrom', () => {
  it('omits empty optionals instead of sending empty strings or null', () => {
    const draft = draftFrom(
      { name: 'Ilya', epithet: '  ', description: '守夜人', tags: ' , ', createdBy: 'manual' },
      undefined,
    );
    expect(draft).toEqual({ name: 'Ilya', description: '守夜人', created_by: 'manual' });
    expect('epithet' in draft).toBe(false);
    expect('tags' in draft).toBe(false);
    expect('being_id' in draft).toBe(false);
  });

  it('keeps the optional fields it was given', () => {
    const draft = draftFrom(
      { name: 'Ilya', epithet: '守夜人', description: '…', tags: '旧神', createdBy: 'ai' },
      'BEING_ID',
    );
    expect(draft.epithet).toBe('守夜人');
    expect(draft.tags).toEqual(['旧神']);
    expect(draft.being_id).toBe('BEING_ID');
    expect(draft.created_by).toBe('ai');
  });
});

describe('CardCreateForm', () => {
  it('creates a card, reports its id and tells the parent to reload', async () => {
    const created = report();
    const { client, calls } = recordingClient(created);
    const onCreated = vi.fn();

    render(<CardCreateForm client={client} worldId={WORLD_ID} onCreated={onCreated} />);

    type('card-create-name', 'Ilya');
    type('card-create-description', '守夜人');
    type('card-create-tags', '旧神, 边镇');
    fireEvent.submit(screen.getByTestId('card-create-form'));

    await waitFor(() => expect(onCreated).toHaveBeenCalledWith(created));
    expect(calls).toHaveLength(1);
    expect(calls[0]).toEqual({
      name: 'Ilya',
      description: '守夜人',
      tags: ['旧神', '边镇'],
      created_by: 'manual',
    });
    // The card id is content-derived, so it is the first readable name for what was just made.
    expect(screen.getByTestId('card-create-done-id').textContent).toBe(created.card_id);
    // And the form is cleared: leaving the text invites a second, identical submit.
    expect((screen.getByTestId('card-create-name') as HTMLInputElement).value).toBe('');
  });

  it('sends created_by=ai when the model-drafted option is chosen', async () => {
    const { client, calls } = recordingClient(report());
    render(<CardCreateForm client={client} worldId={WORLD_ID} onCreated={() => {}} />);

    type('card-create-name', 'Ilya');
    type('card-create-description', '守夜人');
    fireEvent.change(screen.getByTestId('card-create-created-by'), { target: { value: 'ai' } });
    fireEvent.submit(screen.getByTestId('card-create-form'));

    await waitFor(() => expect(calls).toHaveLength(1));
    expect(calls[0].created_by).toBe('ai');
  });

  it('refuses an empty name without a round-trip', async () => {
    const { client, calls } = recordingClient(report());
    render(<CardCreateForm client={client} worldId={WORLD_ID} onCreated={() => {}} />);

    // Whitespace rather than an empty value: the host treats it as empty (`name.trim().is_empty()`),
    // and `fireEvent.submit` bypasses the browser's own `required` check on purpose.
    type('card-create-name', '   ');
    fireEvent.submit(screen.getByTestId('card-create-form'));

    await waitFor(() => expect(screen.getByTestId('card-create-error')).toBeTruthy());
    expect(calls).toHaveLength(0);
  });

  it('counts name length in UTF-8 bytes, so a CJK name over the limit is refused locally', async () => {
    const { client, calls } = recordingClient(report());
    render(<CardCreateForm client={client} worldId={WORLD_ID} onCreated={() => {}} />);

    // 128 bytes is the limit; '守' is three bytes in UTF-8, so 43 of them is 129 bytes and only 43
    // *characters*. A character count would have let this through.
    const name = '守'.repeat(43);
    type('card-create-name', name);
    fireEvent.submit(screen.getByTestId('card-create-form'));

    await waitFor(() => expect(screen.getByTestId('card-create-error')).toBeTruthy());
    expect(calls).toHaveLength(0);
    expect(screen.getByTestId('card-create-error').textContent).toContain('129');
  });

  /**
   * The card id is derived from the draft's content, so the host answers a repeated create with
   * `created: false` instead of writing a second directory. The client must accept that: an earlier
   * version of it threw a decode error on `created: false`, which turned the second press of a
   * button into "卡片数据无法解析". This arm pins the host's idempotence rather than my assumption
   * about it.
   */
  it('accepts created:false from a repeated create and says the card already existed', async () => {
    const existing = report({ created: false });
    const { client, calls } = recordingClient(existing);
    const onCreated = vi.fn();

    render(<CardCreateForm client={client} worldId={WORLD_ID} onCreated={onCreated} />);

    type('card-create-name', 'Ilya');
    type('card-create-description', '守夜人');
    fireEvent.submit(screen.getByTestId('card-create-form'));

    await waitFor(() => expect(onCreated).toHaveBeenCalledWith(existing));
    expect(calls).toHaveLength(1);
    expect(screen.queryByTestId('card-create-error')).toBeNull();
    // "已写入" would claim a write that did not happen.
    const done = screen.getByTestId('card-create-done');
    expect(done.textContent).toContain('已经存在');
    expect(done.textContent).not.toContain('已写入');
  });

  it('explains a host refusal as a card problem, not a bad query', async () => {
    const { client } = recordingClient({
      code: 'INVALID_ARGUMENT',
      message: '文本里含控制字符',
      details: { reason: 'card-control-character' },
      correlation_id: 'studio-9001',
    });
    render(<CardCreateForm client={client} worldId={WORLD_ID} onCreated={() => {}} />);

    type('card-create-name', 'Ilya');
    type('card-create-description', '守夜人');
    fireEvent.submit(screen.getByTestId('card-create-form'));

    const error = await screen.findByTestId('card-create-error');
    expect(error.textContent).toContain('card-control-character');
    expect(error.textContent).toContain('控制字符');
    // The list-read wording would be wrong here and is explicitly not used.
    expect(error.textContent).not.toContain('卡片查询参数无效');
  });
});
