/**
 * 五条卡片 draft 限制，以及强制执行它们的那个校验器。
 *
 * 为什么这个文件存在：在 forge 表单之前，同一条规则有两个住处——
 * `client.ts` 里的常量与创建表单里硬编码的 `maxLength={128}`——而
 * 两者不一致时没有任何东西抓住它，因为创建表单的测试只断言过*某种*
 * 拒绝到达了页面。这些测试把数字钉在 host 自己的源码上
 * （`crates/app-api/src/export/cards/mod.rs:103-118`），把边界钉在恰好等于限制处，并
 * 钉住按字符数计会对中文名算错的 UTF-8 字节数。
 *
 * 没有 client，没有 DOM：这个模块是纯的，所以这条规则才能搬到这里。
 */
import { describe, expect, it } from 'vitest';

import type { CharacterCardDraft } from './client';
import type { DraftCandidate } from './cardLimits';
import {
  CARD_FIELD_LIMITS,
  MAX_DESCRIPTION_BYTES,
  MAX_EPITHET_BYTES,
  MAX_NAME_BYTES,
  MAX_TAGS,
  MAX_TAG_BYTES,
  TAG_LIMIT_HINT,
  cardFieldLimit,
  draftProblems,
  sameDraftContent,
  utf8Length,
} from './cardLimits';

/** 把某个字符重复 `count` 次，同时避开 `String.repeat` 的代理对意外。 */
function say(character: string, count: number): string {
  return Array.from({ length: count }, () => character).join('');
}

/**
 * 把“host 会接受这个”当作布尔值。
 *
 * 模块故意暴露问题列表而不是一个布尔值，因为 client 需要
 * 第一条消息，而各表单需要全部；这里的布尔包装让断言读起来
 * 就是它们所问的那个问题。
 */
function accepted(candidate: DraftCandidate): boolean {
  return draftProblems(candidate).length === 0;
}

function draft(overrides: Partial<CharacterCardDraft> = {}): CharacterCardDraft {
  return {
    name: 'Ilya',
    description: 'A cartographer.',
    created_by: 'manual',
    ...overrides,
  };
}

describe('cardLimits / the numbers mirror the host', () => {
  it('pins the five limits to the values in crates/app-api/src/export/cards/mod.rs:103-118', () => {
    // 宿主若改动某个上限，这个测试应当失败，而不是让两边漂移：否则
    // 面板会接受宿主拒绝的草稿，或拒绝宿主接受的草稿。
    expect(MAX_NAME_BYTES).toBe(128); // mod.rs:103
    expect(MAX_EPITHET_BYTES).toBe(128); // mod.rs:106
    expect(MAX_DESCRIPTION_BYTES).toBe(4096); // mod.rs:109
    expect(MAX_TAGS).toBe(16); // mod.rs:115
    expect(MAX_TAG_BYTES).toBe(32); // mod.rs:118
  });

  it('builds the field table from those constants and names the host reason each one produces', () => {
    expect(cardFieldLimit('name').maxBytes).toBe(MAX_NAME_BYTES);
    expect(cardFieldLimit('epithet').maxBytes).toBe(MAX_EPITHET_BYTES);
    expect(cardFieldLimit('description').maxBytes).toBe(MAX_DESCRIPTION_BYTES);
    expect(cardFieldLimit('tags').maxBytes).toBe(MAX_TAG_BYTES);
    expect(cardFieldLimit('tags').maxEntries).toBe(MAX_TAGS);

    for (const limit of Object.values(CARD_FIELD_LIMITS)) {
      expect(limit.reasonTooLong.startsWith('REASON_CARD_')).toBe(true);
    }
  });

  it('gives the two text fields a maxLength and leaves the two list-sized fields without one', () => {
    // 字符上限是*宽松*界（UTF-8 中字符数 ≤ 字节数），所以它必须等于字节
    // 上限，且永不作为第二条更紧的规则下发。
    expect(cardFieldLimit('name').maxChars).toBe(MAX_NAME_BYTES);
    expect(cardFieldLimit('epithet').maxChars).toBe(MAX_EPITHET_BYTES);
    // 故意缺席：本批次之前 description 没有字符上限，加上一个
    // 会拒绝旧表单接受的文本。tags 字段同样没有单值上限。
    expect(cardFieldLimit('description').maxChars).toBeNull();
    expect(cardFieldLimit('tags').maxChars).toBeNull();
  });

  it('derives the tag hint from the constants, so the hint cannot disagree with the rule', () => {
    expect(TAG_LIMIT_HINT).toContain(String(MAX_TAGS));
    expect(TAG_LIMIT_HINT).toContain(String(MAX_TAG_BYTES));
  });
});

describe('cardLimits / utf8Length counts bytes, not characters', () => {
  it('counts a CJK character as three bytes and an accented Latin one as two', () => {
    expect(utf8Length('')).toBe(0);
    expect(utf8Length('abc')).toBe(3);
    expect(utf8Length('守')).toBe(3);
    expect(utf8Length('é')).toBe(2);
    // 正是面板此前搞错的情形：43 个字符，129 个字节。
    expect(utf8Length(say('守', 43))).toBe(129);
  });
});

describe('cardLimits / draftProblems', () => {
  it('accepts a draft that breaks no limit', () => {
    expect(draftProblems(draft())).toEqual([]);
    expect(accepted(draft())).toBe(true);
  });

  it('accepts a name of exactly the byte limit and refuses one byte more', () => {
    expect(accepted(draft({ name: say('a', MAX_NAME_BYTES) }))).toBe(true);
    expect(accepted(draft({ name: say('a', MAX_NAME_BYTES + 1) }))).toBe(false);
  });

  it('reports an empty name before a long one, like the host does', () => {
    const problems = draftProblems(draft({ name: '   ' }));
    expect(problems).toHaveLength(1);
    expect(problems[0].field).toBe('name');
    expect(problems[0].reason).toBe('card-name-empty');
    expect(problems[0].message).toContain('REASON_CARD_NAME_EMPTY');
  });

  it('reports the byte count in the message, which is what the create form test asserts on', () => {
    const problems = draftProblems(draft({ name: say('守', 43) }));
    expect(problems).toHaveLength(1);
    expect(problems[0].reason).toBe('card-name-too-long');
    expect(problems[0].message).toContain('129');
    expect(problems[0].message).toContain(`the limit is ${MAX_NAME_BYTES}`);
  });

  it('bounds the description at 4096 bytes', () => {
    expect(accepted(draft({ description: say('a', MAX_DESCRIPTION_BYTES) }))).toBe(true);
    const problems = draftProblems(draft({ description: say('a', MAX_DESCRIPTION_BYTES + 1) }));
    expect(problems[0].reason).toBe('card-description-too-long');
  });

  it('bounds the epithet only when it is present', () => {
    expect(draftProblems(draft({ epithet: undefined }))).toEqual([]);
    expect(accepted(draft({ epithet: say('a', MAX_EPITHET_BYTES) }))).toBe(true);
    expect(draftProblems(draft({ epithet: say('a', MAX_EPITHET_BYTES + 1) }))[0].reason).toBe(
      'card-epithet-too-long',
    );
  });

  it('bounds the tag list at 16 entries', () => {
    const sixteen = Array.from({ length: MAX_TAGS }, (_, index) => `t${index}`);
    expect(accepted(draft({ tags: sixteen }))).toBe(true);

    const seventeen = Array.from({ length: MAX_TAGS + 1 }, (_, index) => `t${index}`);
    const problems = draftProblems(draft({ tags: seventeen }));
    expect(problems).toHaveLength(1);
    expect(problems[0].reason).toBe('card-too-many-tags');
  });

  it('bounds one tag at 32 bytes, and refuses an empty one', () => {
    expect(accepted(draft({ tags: [say('a', MAX_TAG_BYTES)] }))).toBe(true);
    expect(draftProblems(draft({ tags: [say('a', MAX_TAG_BYTES + 1)] }))[0].reason).toBe(
      'card-tag-too-long',
    );
    expect(draftProblems(draft({ tags: ['ok', ''] }))[0].reason).toBe('card-tag-empty');
  });

  it('refuses a duplicate tag, naming it', () => {
    const problems = draftProblems(draft({ tags: ['old-god', 'old-god'] }));
    expect(problems).toHaveLength(1);
    expect(problems[0].reason).toBe('card-duplicate-tag');
    expect(problems[0].message).toContain('"old-god"');
  });

  it('reports every broken field at once rather than stopping at the first', () => {
    // 客户端仍然抛出第一个（那是它的旧行为，原样保留），但
    // validator 能把全部冲突都告知调用方。
    const problems = draftProblems({
      name: say('守', 43),
      description: say('a', MAX_DESCRIPTION_BYTES + 1),
      tags: ['old-god', 'old-god'],
    });
    expect(problems.map((problem) => problem.field)).toEqual(['name', 'description', 'tags']);
  });
});

describe('cardLimits / sameDraftContent', () => {
  const card = {
    name: 'Ilya',
    epithet: 'the Quiet',
    description: 'A cartographer.',
    tags: ['cartographer', 'coast'],
    being_id: null,
    created_by: 'manual',
  };

  it('is true when the draft reproduces the card', () => {
    expect(
      sameDraftContent(card, {
        name: 'Ilya',
        epithet: 'the Quiet',
        description: 'A cartographer.',
        tags: ['cartographer', 'coast'],
        created_by: 'manual',
      }),
    ).toBe(true);
  });

  it('treats an absent epithet and an empty one as the same absence', () => {
    expect(
      sameDraftContent({ ...card, epithet: null }, { ...draft(), epithet: undefined, tags: ['cartographer', 'coast'] }),
    ).toBe(true);
  });

  it('is false when any field differs, including tag order', () => {
    const base = {
      name: 'Ilya',
      epithet: 'the Quiet',
      description: 'A cartographer.',
      created_by: 'manual' as const,
    };
    expect(sameDraftContent(card, { ...base, tags: ['cartographer', 'coast'] })).toBe(true);
    expect(sameDraftContent(card, { ...base, tags: ['coast', 'cartographer'] })).toBe(false);
    expect(sameDraftContent(card, { ...base, name: 'Ilva', tags: ['cartographer', 'coast'] })).toBe(
      false,
    );
    expect(
      sameDraftContent(card, { ...base, description: 'A cartographer', tags: ['cartographer', 'coast'] }),
    ).toBe(false);
  });

  it('counts a provenance or binding change as a different card, because the id hashes them', () => {
    // `character_card_id` 框住 created_by 和一个 being_id 存在标志
    // （crates/app-api/src/export/cards/schema.rs:516-536）。同样的句子、新 id、真正的第二张卡片——
    // 所以 "unchanged" 必须为 false，否则提交前的提示就是假的。
    const same = { name: 'Ilya', epithet: 'the Quiet', description: 'A cartographer.', tags: ['cartographer', 'coast'] };
    expect(sameDraftContent(card, { ...same, created_by: 'manual' })).toBe(true);
    expect(sameDraftContent(card, { ...same, created_by: 'ai' })).toBe(false);
    expect(sameDraftContent({ ...card, being_id: 'being-7' }, { ...same, created_by: 'manual' })).toBe(
      false,
    );
    expect(
      sameDraftContent({ ...card, being_id: 'being-7' }, { ...same, created_by: 'manual', being_id: 'being-7' }),
    ).toBe(true);
  });
});
