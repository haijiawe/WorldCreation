/**
 * `state/errors.ts` 的分类测试。
 *
 * 这里断言的是**处置**而不是文案：哪一类失败给出哪个稳定码、`retryable` 是 true 还是
 * false、兜底文案会不会丢掉原文。硬要求是三条：`missing world_id` 与 `unknown-layer`
 * 各有专门的中文标题、`retryable` 只有 Backpressure 与网络错误为 true、未知错误绝不
 * 退化成空串。
 */
import { describe, expect, it } from 'vitest';

import { ErrorCode } from '@worldcreation/contracts';

import { StateViewDecodeError, StateViewError } from './client';
import { explainStateViewError } from './errors';

const MISSING_WORLD_ID_REASON =
  'missing world_id; the request must name the world to project';

describe('INVALID_ARGUMENT：没有指定世界', () => {
  it('reason 含 missing world_id 时给专门的标题，且不可重试', () => {
    const failure = explainStateViewError({
      code: ErrorCode.InvalidArgument,
      message: 'invalid argument',
      details: { reason: MISSING_WORLD_ID_REASON },
    });

    expect(failure.code).toBe(ErrorCode.InvalidArgument);
    expect(failure.reason).toBe(MISSING_WORLD_ID_REASON);
    expect(failure.title).toContain('没有指定世界');
    expect(failure.explanation).toContain('world_id');
    expect(failure.recovery).toContain('选中一个世界');
    expect(failure.retryable).toBe(false);
  });

  it('客户端本地拒空 world_id 抛的 StateViewError 走同一分类', () => {
    const thrown = new StateViewError('缺 world_id', {
      code: ErrorCode.InvalidArgument,
      reason: MISSING_WORLD_ID_REASON,
    });

    const failure = explainStateViewError(thrown);
    expect(failure.title).toContain('没有指定世界');
    expect(failure.retryable).toBe(false);
  });
});

describe('INVALID_ARGUMENT：未知的层', () => {
  it('reason 含 unknown-layer 时给「未知的层」', () => {
    const failure = explainStateViewError({
      code: ErrorCode.InvalidArgument,
      details: { reason: 'unknown-layer: "weather"' },
    });

    expect(failure.title).toContain('未知的层');
    expect(failure.reason).toBe('unknown-layer: "weather"');
    expect(failure.retryable).toBe(false);
  });

  it('其它 INVALID_ARGUMENT 走通用参数分类，仍然保留宿主 reason', () => {
    const failure = explainStateViewError({
      code: ErrorCode.InvalidArgument,
      details: { reason: 'layer must be one of four' },
    });

    expect(failure.title).toContain('参数无效');
    expect(failure.reason).toBe('layer must be one of four');
    expect(failure.retryable).toBe(false);
  });
});

describe('INTERNAL', () => {
  it('按任务要求不可重试', () => {
    const failure = explainStateViewError({ code: ErrorCode.Internal, message: 'boom' });

    expect(failure.code).toBe(ErrorCode.Internal);
    expect(failure.title).toContain('宿主内部错误');
    expect(failure.retryable).toBe(false);
  });

  it('解码失败也归到 INTERNAL，并把原文带进 explanation', () => {
    const failure = explainStateViewError(
      new StateViewDecodeError('world_state_view.view(economy).treasury 应该是数量'),
    );

    expect(failure.code).toBe(ErrorCode.Internal);
    expect(failure.explanation).toContain('treasury');
    expect(failure.retryable).toBe(false);
  });
});

describe('BACKPRESSURE', () => {
  it('可重试，并要求退避而不是连发', () => {
    const failure = explainStateViewError({ code: ErrorCode.Backpressure, message: 'busy' });

    expect(failure.code).toBe(ErrorCode.Backpressure);
    expect(failure.title).toContain('忙');
    expect(failure.retryable).toBe(true);
    expect(failure.recovery).toContain('重试');
  });
});

describe('非宿主错误（网络 / fetch 失败）', () => {
  it('普通 Error 被当成传输错误：没有稳定码但可重试', () => {
    const failure = explainStateViewError(new TypeError('Failed to fetch'));

    expect(failure.code).toBeNull();
    expect(failure.title).toContain('连不上宿主');
    expect(failure.explanation).toContain('Failed to fetch');
    expect(failure.retryable).toBe(true);
  });

  it('裸字符串（不是 JSON）也按传输错误处理', () => {
    const failure = explainStateViewError('window.__TAURI_INTERNALS__ is undefined');

    expect(failure.code).toBeNull();
    expect(failure.retryable).toBe(true);
    expect(failure.explanation).toContain('__TAURI_INTERNALS__');
  });
});

describe('宿主错误被序列化成 JSON 字符串时的还原', () => {
  it('JSON 字符串里的 details.reason 能被读到', () => {
    const failure = explainStateViewError(
      JSON.stringify({
        code: ErrorCode.InvalidArgument,
        message: 'invalid argument',
        details: { reason: MISSING_WORLD_ID_REASON },
      }),
    );

    expect(failure.code).toBe(ErrorCode.InvalidArgument);
    expect(failure.title).toContain('没有指定世界');
  });

  it('Error.message 里裹着 JSON 也能还原', () => {
    const failure = explainStateViewError(
      new Error(JSON.stringify({ code: ErrorCode.Backpressure, message: 'busy' })),
    );

    expect(failure.code).toBe(ErrorCode.Backpressure);
    expect(failure.retryable).toBe(true);
  });

  it('摊平的 reason 字段（不是 details.reason）同样认', () => {
    const failure = explainStateViewError({
      code: ErrorCode.InvalidArgument,
      reason: 'unknown-layer: "weather"',
    });

    expect(failure.title).toContain('未知的层');
  });
});

describe('其它稳定码', () => {
  it('每个已声明的码都有中文文案，且都不可重试', () => {
    const codes = [
      ErrorCode.PermissionDenied,
      ErrorCode.StaleProposal,
      ErrorCode.ModelUnavailable,
      ErrorCode.SnapshotCorrupt,
      ErrorCode.StaleRevision,
      ErrorCode.SnapshotVersionUnsupported,
      ErrorCode.ProjectionPayloadTooLarge,
    ];

    for (const code of codes) {
      const failure = explainStateViewError({ code, message: 'x' });
      expect(failure.code).toBe(code);
      expect(failure.title).not.toBe('');
      expect(failure.explanation).not.toBe('');
      expect(failure.recovery).not.toBe('');
      expect(failure.retryable).toBe(false);
    }
  });
});

describe('未知错误兜底', () => {
  it('对象兜底会带上 JSON 原文，不丢成空串', () => {
    const failure = explainStateViewError({ something: 'weird' });

    expect(failure.title).toBe('未知错误');
    expect(failure.explanation).toContain('something');
    expect(failure.explanation).toContain('weird');
    expect(failure.code).toBeNull();
    expect(failure.retryable).toBe(false);
  });

  it('空字符串兜底成可读占位，而不是空串', () => {
    const failure = explainStateViewError('   ');

    expect(failure.explanation.trim()).not.toBe('');
    expect(failure.explanation).toContain('空');
  });

  it('数字与 null / undefined 都有可读兜底', () => {
    for (const value of [42, null, undefined, false]) {
      const failure = explainStateViewError(value);
      expect(failure.title).not.toBe('');
      expect(failure.explanation).not.toBe('');
      expect(failure.explanation).toContain(String(value));
    }
  });

  it('未知码保留码值，不假装认识它', () => {
    const failure = explainStateViewError({ code: 'SOMETHING_NEW', message: 'x' });

    expect(failure.code).toBe('SOMETHING_NEW');
    expect(failure.retryable).toBe(false);
    expect(failure.explanation).toContain('SOMETHING_NEW');
  });

  it('循环引用的对象也不会抛异常', () => {
    const circular: Record<string, unknown> = {};
    circular.self = circular;

    const failure = explainStateViewError(circular);
    expect(failure.explanation).not.toBe('');
  });
});

describe('retryable 的边界', () => {
  it('只有 Backpressure 与传输错误可重试', () => {
    const notRetryable: unknown[] = [
      { code: ErrorCode.InvalidArgument, details: { reason: MISSING_WORLD_ID_REASON } },
      { code: ErrorCode.InvalidArgument, details: { reason: 'unknown-layer: "x"' } },
      { code: ErrorCode.Internal, message: 'boom' },
      { code: ErrorCode.PermissionDenied, message: 'denied' },
      { code: ErrorCode.SnapshotCorrupt, message: 'corrupt' },
      new StateViewDecodeError('bad shape'),
      { weird: true },
    ];

    for (const value of notRetryable) {
      expect(explainStateViewError(value).retryable).toBe(false);
    }

    expect(explainStateViewError({ code: ErrorCode.Backpressure }).retryable).toBe(true);
    expect(explainStateViewError(new Error('Failed to fetch')).retryable).toBe(true);
    expect(explainStateViewError('plain failure text').retryable).toBe(true);
  });
});
