/**
 * `parseRulesets` 的行为：能读就按顺序给，读不懂就少给，绝不猜。
 *
 * 这些用例都在钉同一件事：界面上列出的每个 id 都必须真的存在——列错了，建世界时就会变成一条
 * `unknown-ruleset` 失败；少列一条只是少一个选项。
 */
import { describe, expect, it } from 'vitest';

import { RULESET_ID_MAX_BYTES, parseRulesets } from './rulesets';

function doc(rows: readonly unknown[]): string {
  return JSON.stringify({ dataset_version: 1, rulesets: rows });
}

describe('parseRulesets', () => {
  it('按文档顺序给出 id 与中文名', () => {
    const options = parseRulesets(
      doc([
        { id: 'standard', name_zh: '标准', rules: {} },
        { id: 'harsh', name_zh: '严酷', rules: { hunger_per_tick_bp: 100 } },
      ]),
    );

    expect(options).toEqual([
      { id: 'standard', nameZh: '标准' },
      { id: 'harsh', nameZh: '严酷' },
    ]);
  });

  it('整份文档读不懂、或没有 rulesets 数组，都当「这个包没有预设」', () => {
    expect(parseRulesets('不是 JSON')).toEqual([]);
    expect(parseRulesets('[]')).toEqual([]);
    expect(parseRulesets('null')).toEqual([]);
    expect(parseRulesets(JSON.stringify({ dataset_version: 1 }))).toEqual([]);
    expect(parseRulesets(JSON.stringify({ rulesets: {} }))).toEqual([]);
  });

  it('单行形状不对就跳过那一行，其它行照列', () => {
    const options = parseRulesets(
      doc([
        null,
        'x',
        { name_zh: '没有 id' },
        { id: 'no-name' },
        { id: 'Bad Id', name_zh: '大写与空格' },
        { id: 'ok', name_zh: '好的' },
      ]),
    );

    expect(options).toEqual([{ id: 'ok', nameZh: '好的' }]);
  });

  it('id 只收小写字母、数字与连字符；超过字节上限的跳过', () => {
    const longId = 'a'.repeat(RULESET_ID_MAX_BYTES + 1);
    const options = parseRulesets(
      doc([
        { id: 'with_underscore', name_zh: '下划线' },
        { id: longId, name_zh: '太长' },
        { id: 'with-dash9', name_zh: '合规' },
      ]),
    );

    expect(options).toEqual([{ id: 'with-dash9', nameZh: '合规' }]);
  });

  it('同一个 id 写两遍只留第一条', () => {
    const options = parseRulesets(
      doc([
        { id: 'dup', name_zh: '第一条' },
        { id: 'dup', name_zh: '第二条' },
      ]),
    );

    expect(options).toEqual([{ id: 'dup', nameZh: '第一条' }]);
  });

  it('中文名前后的空白会被修掉，整行空白等于没有名字', () => {
    const options = parseRulesets(
      doc([
        { id: 'spaced', name_zh: '  留白  ' },
        { id: 'blank', name_zh: '   ' },
      ]),
    );

    expect(options).toEqual([{ id: 'spaced', nameZh: '留白' }]);
  });
});
