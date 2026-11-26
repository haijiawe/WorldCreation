/**
 * 样本流的纯逻辑（不渲染）。
 *
 * 这里钉的是“字段从哪来”和“过滤到底作用在哪”，因为这两件事一旦说错，界面再好看也是谎：
 *
 *   * `quality` 必须正好是 0.5 这个常量占位（`crates/app-api/src/growth.rs:83`），不是评分的近似；
 *   * `subject` 必须是 null（`crates/app-api/src/narrative.rs:256-258` 的 DTO 不带它），不是空字符串冒充；
 *   * `redactionApplied` 必须是 0（导出不脱敏，替换在训练侧 `redact.py:65-73`）；
 *   * 区间是闭区间；区间反了要单独说，不能只显示“0 条”；
 *   * 说明文字必须同时讲清“只作用于这一页”“质量只有一个值”“空不等于库里没有”。
 */
import { describe, expect, it } from 'vitest';

import { narrativeRow, sampleBatch } from './fixtures';
import {
  EXPORTED_QUALITY,
  FULL_QUALITY_RANGE,
  QUALITY_PLACEHOLDER_LABEL,
  REDACTION_EXPORT_LABEL,
  SUBJECT_UNAVAILABLE_LABEL,
  filterByQuality,
  parseQualityBound,
  qualityFilterNote,
  qualityRangeOf,
  rangeIsInverted,
  samplesFromBatch,
} from './samples';

describe('samples / every field says where it came from', () => {
  it('maps a narrative row to a sample without inventing the three missing fields', () => {
    const rows = samplesFromBatch(
      sampleBatch([narrativeRow({ tick: 7, sequence: 2, text: '风停了。', intact: false })]),
    );

    expect(rows).toHaveLength(1);
    const sample = rows[0];
    expect(sample?.key).toBe('7-2');
    expect(sample?.tick).toBe(7);
    expect(sample?.sequence).toBe(2);
    expect(sample?.text).toBe('风停了。');
    expect(sample?.intact).toBe(false);
    // 真实字段照抄，虚拟字段用常量而不是“猜”。
    expect(sample?.quality).toBe(EXPORTED_QUALITY);
    expect(sample?.qualityIsPlaceholder).toBe(true);
    expect(sample?.subject).toBeNull();
    expect(sample?.redactionApplied).toBe(0);
  });

  it('keeps the host order, because the host already sorted by (tick, sequence)', () => {
    const batch = sampleBatch([
      narrativeRow({ tick: 3, sequence: 0 }),
      narrativeRow({ tick: 12, sequence: 1 }),
      narrativeRow({ tick: 27, sequence: 4 }),
    ]);

    expect(samplesFromBatch(batch).map((sample) => sample.key)).toEqual(['3-0', '12-1', '27-4']);
  });

  it('states the constant quality and the missing subject as fixed labels, not numbers in prose', () => {
    // 这三个常量是报告里要引用的“诚实文案”，改动它们会立刻暴露成失败。
    expect(EXPORTED_QUALITY).toBe(0.5);
    expect(QUALITY_PLACEHOLDER_LABEL).toContain('常量占位');
    expect(QUALITY_PLACEHOLDER_LABEL).toContain('没有质量信号');
    expect(SUBJECT_UNAVAILABLE_LABEL).toBe('宿主未提供');
    expect(REDACTION_EXPORT_LABEL).toContain('导出不脱敏');
  });
});

describe('samples / the quality filter is a closed interval over one page', () => {
  const samples = samplesFromBatch(sampleBatch());

  it('includes both ends of the range', () => {
    expect(filterByQuality(samples, { min: 0.5, max: 0.5 })).toHaveLength(samples.length);
    // 常量只有 0.5，所以任何不含它的区间必然为空——这不是“库里没有好样本”。
    expect(filterByQuality(samples, { min: 0.6, max: 1 })).toHaveLength(0);
    expect(filterByQuality(samples, { min: 0, max: 0.49 })).toHaveLength(0);
  });

  it('returns nothing for an inverted range instead of silently swapping the ends', () => {
    const inverted = { min: 0.9, max: 0.1 };
    expect(rangeIsInverted(inverted)).toBe(true);
    expect(filterByQuality(samples, inverted)).toHaveLength(0);
  });

  it('falls back on blank or non-numeric input, and clamps to [0, 1]', () => {
    // 空输入不该把列表过滤成空：那是“还没填”，不是“没有样本”。
    expect(parseQualityBound('', 0.25)).toBe(0.25);
    expect(parseQualityBound('   ', 0.25)).toBe(0.25);
    expect(parseQualityBound('abc', 0.25)).toBe(0.25);
    expect(parseQualityBound('2', 0)).toBe(1);
    expect(parseQualityBound('-3', 1)).toBe(0);
    expect(qualityRangeOf('', '')).toEqual(FULL_QUALITY_RANGE);
  });
});

describe('samples / the filter note must not let "filtered out" read as "not in the archive"', () => {
  it('says the filter is local to this page and does not change the journal', () => {
    const note = qualityFilterNote({ min: 0, max: 1 }, 3, 3);
    expect(note).toContain('只作用于这一页读到的 3 行');
    expect(note).toContain('不会重新向后端要数据');
    expect(note).toContain('journal.jsonl');
    expect(note).toContain('命中 3 行');
  });

  it('names the constant placeholder and its source, so an empty result is not read as "empty store"', () => {
    const note = qualityFilterNote({ min: 0.6, max: 1 }, 3, 0);
    expect(note).toContain('0.5');
    expect(note).toContain('crates/app-api/src/growth.rs:83');
    expect(note).toContain('空不等于');
    expect(note).toContain('还没有质量信号');
  });

  it('explains an inverted range instead of reporting a bare zero', () => {
    const note = qualityFilterNote({ min: 0.9, max: 0.1 }, 3, 0);
    expect(note).toContain('下界 0.9 大于上界 0.1');
    expect(note).toContain('不包含任何数');
  });
});
