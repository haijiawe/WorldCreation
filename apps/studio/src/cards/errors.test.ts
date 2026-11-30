/**
 * 卡片面板的文案与错误映射（JOB-0027，CAP-079）。
 *
 * 两套封闭词表在此相遇，断言针对的正是封闭性：
 *
 *   1. `CARD_REASONS`——app-api 的 31 个冻结原因词。每一个都必须有中文
 *      文案，因为缺一行就会把英文线上用词漏进一个
 *      本来讲中文的面板。下面的列表是从
 *      `crates/app-api/src/export/cards/mod.rs` 复制的冻结数组；那边新增原因必须在这里失败。
 *   2. `ErrorCode`——十个线上错误码，已由 `projection/errors.ts` 映射。本
 *      模块必须委托而不是复述它们，这样一个 `BACKPRESSURE` 拒绝仍然
 *      落在 backpressure 状态，而不是变成一个泛化的卡片错误。
 *
 * 这里不编造卡片的文本；这些是*关于*卡片的标签。
 */
import { ErrorCode } from '@worldcreation/contracts';
import { describe, expect, it } from 'vitest';

import { CardsDecodeError, CardsRequestError } from './client';
import {
  CARD_PROBLEM_LABELS,
  CREATED_BY_AI,
  CREATED_BY_MANUAL,
  CREATED_BY_VALUES,
  createdByLabel,
  explainCardsError,
  explainWorldCardImportError,
  isKnownProblem,
  problemLabel,
  readReason,
} from './errors';

/**
 * 来自 `crates/app-api/src/export/cards/mod.rs` 的冻结 `CARD_REASONS` 数组，逐字
 * 按源码顺序。刻意再抄一份：正是这个测试会察觉 Rust
 * 侧加了词而面板的表没跟上。
 */
const FROZEN_CARD_REASONS: readonly string[] = [
  'world-not-found',
  'being-not-found',
  'card-not-found',
  'card-name-empty',
  'card-name-too-long',
  'card-epithet-too-long',
  'card-description-too-long',
  'card-summary-too-long',
  'card-too-many-tags',
  'card-tag-empty',
  'card-tag-too-long',
  'card-duplicate-tag',
  'card-control-character',
  'card-created-by-invalid',
  'card-being-id-invalid',
  'card-id-invalid',
  'card-id-mismatch',
  'card-schema-version-unsupported',
  'card-document-invalid',
  'card-manifest-invalid',
  'card-content-hash-mismatch',
  'card-file-digest-mismatch',
  'card-file-set-mismatch',
  'card-world-identity-invalid',
  'card-world-mismatch',
  'card-destination-not-writable',
  'path-escape',
  'symlink',
  'case-collision',
  'too-large',
  'not-a-directory',
];

function apiError(reason: string, correlationId = 'studio-0042'): Record<string, unknown> {
  return {
    code: 'INVALID_ARGUMENT',
    message: `refused: ${reason}`,
    details: { reason },
    correlation_id: correlationId,
  };
}

describe('cards errors / the frozen reason vocabulary', () => {
  it('labels every one of the 31 frozen card reasons, and no others', () => {
    expect(FROZEN_CARD_REASONS).toHaveLength(31);
    expect(Object.keys(CARD_PROBLEM_LABELS)).toHaveLength(31);
    for (const reason of FROZEN_CARD_REASONS) {
      expect(CARD_PROBLEM_LABELS[reason], `CARD_PROBLEM_LABELS is missing ${reason}`).toBeTruthy();
      expect(isKnownProblem(reason)).toBe(true);
    }
    // 表格不能长出后端产不出的行：一行过期的行会是一个
    // 面板声称理解却永远收不到的原因。
    expect(Object.keys(CARD_PROBLEM_LABELS).sort()).toEqual([...FROZEN_CARD_REASONS].sort());
  });

  it('appends the wire word so the panel can be read against a log line', () => {
    expect(problemLabel('card-document-invalid')).toBe('card.json 读不出来（格式或字段不合法）（card-document-invalid）');
    expect(problemLabel('not-a-directory')).toContain('not-a-directory');
  });

  it('says so when the problem is an ErrorCode spelling instead of a card reason', () => {
    expect(problemLabel('INTERNAL')).toBe('后端错误 INTERNAL');
    expect(isKnownProblem('INTERNAL')).toBe(false);
  });

  it('marks an unrecognised problem as unrecognised rather than guessing', () => {
    expect(problemLabel('some-future-reason')).toBe('未收录的卡片错误（some-future-reason）');
  });

  it('returns empty copy for a readable row (problem is null)', () => {
    expect(problemLabel(null)).toBe('');
    expect(isKnownProblem(null)).toBe(false);
  });
});

describe('cards errors / provenance wording', () => {
  it('names the three provenance words the backend can write', () => {
    expect(createdByLabel(CREATED_BY_MANUAL)).toBe('手动');
    expect(createdByLabel(CREATED_BY_AI)).toBe('AI');
    expect(createdByLabel(CREATED_BY_VALUES)).toBe('数值推算');
  });

  it('keeps an unknown provenance word verbatim instead of flattening it', () => {
    expect(createdByLabel('imported')).toBe('imported');
  });

  it('says the provenance is unknown when there is none (unreadable row)', () => {
    expect(createdByLabel(null)).toBe('来源未知');
  });
});

describe('cards errors / reading the reason out of a rejection', () => {
  it('reads details.reason from the three shapes Tauri may hand over', () => {
    const payload = apiError('card-not-found');

    expect(readReason(payload)).toBe('card-not-found');
    expect(readReason(JSON.stringify(payload))).toBe('card-not-found');
    expect(readReason(new Error(JSON.stringify(payload)))).toBe('card-not-found');
  });

  it('reports no reason when the payload carries none', () => {
    expect(readReason(null)).toBeNull();
    expect(readReason(undefined)).toBeNull();
    expect(readReason('boom')).toBeNull();
    expect(readReason({ message: 'boom' })).toBeNull();
    expect(readReason({ details: { reason: '   ' } })).toBeNull();
  });
});

describe('cards errors / mapping a rejection to panel copy', () => {
  it('maps the client’s own request refusal to a not-retryable INVALID_ARGUMENT', () => {
    const failure = explainCardsError(new CardsRequestError('worldId must not be empty'));

    expect(failure.kind).toBe('not_retryable');
    expect(failure.code).toBe(ErrorCode.InvalidArgument);
    expect(failure.retryable).toBe(false);
    expect(failure.detail).toBe('worldId must not be empty');
    expect(failure.correlationId).toBe('');
  });

  it('maps a decode failure to INTERNAL and says retrying will not fix it', () => {
    const failure = explainCardsError(new CardsDecodeError('cards.total is 2 but 1 rows'));

    expect(failure.code).toBe(ErrorCode.Internal);
    expect(failure.retryable).toBe(false);
    expect(failure.title).toBe('卡片数据无法解析');
  });

  it('keeps the correlation id of a world-not-found refusal', () => {
    const failure = explainCardsError(apiError('world-not-found', 'studio-9999'));

    expect(failure.code).toBe(ErrorCode.InvalidArgument);
    expect(failure.retryable).toBe(false);
    expect(failure.correlationId).toBe('studio-9999');
    expect(failure.title).toContain('WORLD_NOT_FOUND');
  });

  it('makes a vanished card retryable, because the list can be older than the card', () => {
    const failure = explainCardsError(apiError('card-not-found'));

    expect(failure.retryable).toBe(true);
    expect(failure.title).toContain('CARD_NOT_FOUND');
  });

  it('treats a cards root that is not a directory as a broken directory, not an empty world', () => {
    const failure = explainCardsError(apiError('not-a-directory'));

    expect(failure.retryable).toBe(false);
    expect(failure.title).toContain('NOT_A_DIRECTORY');
    expect(failure.explanation).toContain('不是“这个世界没有卡片”');
  });

  it('delegates a BACKPRESSURE rejection to the shared catalog instead of restating it', () => {
    const failure = explainCardsError({
      code: 'BACKPRESSURE',
      message: 'the sidecar queue is full',
      correlation_id: 'studio-7777',
    });

    expect(failure.kind).toBe('backpressure');
    expect(failure.code).toBe(ErrorCode.Backpressure);
    expect(failure.retryable).toBe(true);
    expect(failure.correlationId).toBe('studio-7777');
  });

  it('falls back to the shared catalog for a payload it does not recognise', () => {
    const failure = explainCardsError(new Error('socket closed'));

    expect(failure.code).toBe(ErrorCode.Internal);
    expect(failure.kind).not.toBe('backpressure');
  });
});

describe('cards errors / explaining a world-card import refusal', () => {
  it('says the card belongs to another world instead of blaming the query', () => {
    const failure = explainWorldCardImportError(apiError('card-world-mismatch', 'studio-0061'));

    expect(failure.kind).toBe('not_retryable');
    expect(failure.code).toBe(ErrorCode.InvalidArgument);
    expect(failure.retryable).toBe(false);
    // 这个冻结的词会传过来，所以这个面板可以对着日志行来读。
    expect(failure.title).toContain('card-world-mismatch');
    expect(failure.explanation).toContain('另一个世界');
    // 通用的 INVALID_ARGUMENT 文案怪罪请求；而这里请求本身是好的。
    expect(failure.title).not.toContain('INVALID_ARGUMENT');
    expect(failure.correlationId).toBe('studio-0061');
  });

  it('reuses the frozen reason table for any other card reason', () => {
    const failure = explainWorldCardImportError(apiError('card-file-digest-mismatch'));

    expect(failure.title).toContain('card-file-digest-mismatch');
    expect(failure.explanation).toBe('卡片文件摘要与 manifest 记录不一致');
    expect(failure.retryable).toBe(false);
  });

  it('delegates a reason it does not know to the shared catalog', () => {
    const failure = explainWorldCardImportError({
      code: 'BACKPRESSURE',
      message: 'the sidecar queue is full',
      correlation_id: 'studio-8888',
    });

    expect(failure.kind).toBe('backpressure');
    expect(failure.correlationId).toBe('studio-8888');
  });
});