/**
 * The card panel's copy and error mapping (JOB-0027, CAP-079).
 *
 * Two closed vocabularies meet here, and the assertions are about the closures:
 *
 *   1. `CARD_REASONS` — app-api's 31 frozen reason words. Every one must have a Chinese
 *      line, because a missing row would leak an English wire word into a panel that
 *      otherwise speaks Chinese. The list below is the frozen array copied from
 *      `crates/app-api/src/export/cards/mod.rs`; a new reason there must fail here.
 *   2. `ErrorCode` — the ten wire codes, already mapped by `projection/errors.ts`. This
 *      module must delegate rather than restate them, so a `BACKPRESSURE` rejection still
 *      lands in the backpressure state instead of becoming a generic card error.
 *
 * Nothing here invents a card's text; these are labels *about* a card.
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
 * The frozen `CARD_REASONS` array from `crates/app-api/src/export/cards/mod.rs`, verbatim
 * and in source order. Duplicated on purpose: this is the test that notices when the Rust
 * side adds a word and the panel's table does not.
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
    // The table must not grow rows the backend cannot produce: a stale row would be a
    // reason the panel claims to understand but never receives.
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
    // The frozen word travels through, so this panel can be read against a log line.
    expect(failure.title).toContain('card-world-mismatch');
    expect(failure.explanation).toContain('另一个世界');
    // The generic INVALID_ARGUMENT copy blames the request; here the request was fine.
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