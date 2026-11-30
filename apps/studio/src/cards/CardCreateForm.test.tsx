/**
 * 创建表单（JOB-0052）：CAP-079 缺失的入口点。
 *
 * 这些测试钉住四件使这张表单值得存在、而不只是一个文本框的事：
 *
 *   * 它发送冻结的 wire 形状，缺席的可选项被省略而不是作为 `null` 发送——
 *     host 的 `CharacterCardDraft` 使用 `deny_unknown_fields` 和 `#[serde(default)]`，所以在
 *     本该是 `Option` 的位置写 `null` 是解码错误；
 *   * 它按 UTF-8 字节数在本地拒绝 host 会拒绝的东西（中文名这一情形）；
 *   * 成功时报告内容派生的卡片 id，并通知父级重读列表；
 *   * host 的拒绝被解释为*卡片*问题，而不是坏查询。
 *
 * 交互使用本套件其余部分已在用的辅助函数 `fireEvent`；为单个文件引入
 * `@testing-library/user-event`，等于用一次风格分裂换回一个依赖。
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

/** 一个会记录交给它的草稿的客户端。 */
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
      // 只记录真正通过的内容：桩运行与
      // 生产 client 相同的请求校验，所以在线路之前就被拒绝的 draft 绝不能出现在这里。若先
      // push，两个“本地拒绝”分支就会在一个什么都发送的表单上通过，
      // 而这正是它们存在所要排除的那件事。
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
    // 卡片 id 由内容派生，所以它是刚生成之物第一个可读的名字。
    expect(screen.getByTestId('card-create-done-id').textContent).toBe(created.card_id);
    // 而表单被清空：留着文本会招来第二次完全相同的提交。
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

    // 用空白而不是空值：host 把它当作空（`name.trim().is_empty()`），
    // 而 `fireEvent.submit` 是故意绕过浏览器自带的 `required` 检查的。
    type('card-create-name', '   ');
    fireEvent.submit(screen.getByTestId('card-create-form'));

    await waitFor(() => expect(screen.getByTestId('card-create-error')).toBeTruthy());
    expect(calls).toHaveLength(0);
  });

  it('counts name length in UTF-8 bytes, so a CJK name over the limit is refused locally', async () => {
    const { client, calls } = recordingClient(report());
    render(<CardCreateForm client={client} worldId={WORLD_ID} onCreated={() => {}} />);

    // 128 bytes is the limit; '守' is three bytes in UTF-8, so 43 of them is 129 bytes and only 43
    // *字符*。如果按字符数计，这里就会漏过去。
    const name = '守'.repeat(43);
    type('card-create-name', name);
    fireEvent.submit(screen.getByTestId('card-create-form'));

    await waitFor(() => expect(screen.getByTestId('card-create-error')).toBeTruthy());
    expect(calls).toHaveLength(0);
    expect(screen.getByTestId('card-create-error').textContent).toContain('129');
  });

  /**
   * 卡片 id 由 draft 的内容派生，所以对重复创建，host 会以
   * `created: false` 作答，而不是再写一个目录。client 必须接受这一点：它更早的
   * 一个版本在 `created: false` 上抛出解码错误，使第二次按下按钮变成
   * button into "卡片数据无法解析". This arm pins the host's idempotence rather than my assumption
   * 按钮变成“卡片数据无法解析”。这一分支钉住的是宿主的幂等性，而非我对它的假设。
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
    // 列表读取的措辞在这里会出错，因此明确不使用。
    expect(error.textContent).not.toContain('卡片查询参数无效');
  });
});
