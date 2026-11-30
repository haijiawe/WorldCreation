/**
 * 诊断面板的失败文案（JOB-0030）。
 *
 * 这些测试钉住的是：由 *reason code* 选择文案，而不是消息
 * 文本。这很重要，因为这七个错误码在 app-api 里是冻结的，每一个
 * 都要求用户做不同的动作——打开开关和
 * 另选一个目的地不是一回事，这两者也都不等于重试。测试还覆盖
 * UI 其余部分已经处理过的传输差异：Tauri 可能以对象、
 * JSON 字符串，或 message 就是那段 JSON 的 `Error` 来拒绝。
 */
import { ErrorCode } from '@worldcreation/contracts';
import { describe, expect, it } from 'vitest';

import {
  DiagnosticsDecodeError,
  parseDiagnosticsExportReport,
} from './client';
import {
  REASON_DESTINATION_EXISTS,
  REASON_DIAGNOSTICS_DISABLED,
  explainDiagnosticsError,
  explainDiagnosticsExportError,
} from './errors';

/** Tauri command 拒绝时给出的传输形态 `ApiError`。 */
function wireError(reason: string, message = 'refused by the API'): Record<string, unknown> {
  return {
    code: 'INVALID_ARGUMENT',
    message,
    correlation_id: 'studio-42',
    details: { reason },
  };
}

describe('explainDiagnosticsExportError / the seven frozen reason codes', () => {
  it('explains a disabled switch and says retrying will not help', () => {
    const failure = explainDiagnosticsExportError(wireError(REASON_DIAGNOSTICS_DISABLED));

    expect(failure.code).toBe(ErrorCode.InvalidArgument);
    expect(failure.title).toContain('诊断已关闭');
    expect(failure.retryable).toBe(false);
    expect(failure.correlationId).toBe('studio-42');
    expect(failure.recovery).toContain('WORLDCREATION_DIAGNOSTICS');
  });

  it('explains an existing destination as retryable with a new correlation id', () => {
    const failure = explainDiagnosticsExportError(wireError(REASON_DESTINATION_EXISTS));

    expect(failure.title).toContain('已存在');
    expect(failure.retryable).toBe(true);
  });

  it('explains a missing parent directory', () => {
    const failure = explainDiagnosticsExportError(wireError('not-a-directory'));

    expect(failure.title).toContain('not-a-directory');
    expect(failure.retryable).toBe(false);
  });

  it('groups the three path-safety refusals under one explanation', () => {
    for (const reason of ['path-escape', 'symlink', 'case-collision']) {
      const failure = explainDiagnosticsExportError(wireError(reason));
      expect(failure.title).toContain(reason);
      expect(failure.explanation).toContain('相对路径');
      expect(failure.retryable).toBe(false);
    }
  });

  it('explains a package over the on-disk size limits', () => {
    const failure = explainDiagnosticsExportError(wireError('too-large'));

    expect(failure.title).toContain('too-large');
    expect(failure.explanation).toContain('512 MiB');
  });

  it('falls back to the shared catalog for an unknown reason', () => {
    const failure = explainDiagnosticsExportError(wireError('some-new-reason'));

    // 用的是通用的 INVALID_ARGUMENT 文案，而不是针对诊断的猜测：一个
    // 本构建不认识的 reason，不能被打扮成它认识的那个。
    expect(failure.title).toContain('INVALID_ARGUMENT');
    expect(failure.title).not.toContain('诊断已关闭');
  });

  it('reads the same reason out of a JSON string and out of an Error', () => {
    const payload = JSON.stringify(wireError(REASON_DIAGNOSTICS_DISABLED));

    expect(explainDiagnosticsExportError(payload).title).toContain('诊断已关闭');
    expect(explainDiagnosticsExportError(new Error(payload)).title).toContain('诊断已关闭');
  });

  it('treats a payload it cannot parse as an ordinary internal failure', () => {
    const failure = explainDiagnosticsExportError('the host went away');

    expect(failure.code).toBe(ErrorCode.Internal);
    expect(failure.detail).toContain('the host went away');
  });

  it('reports a decode mismatch as not retryable, with no correlation id', () => {
    const failure = explainDiagnosticsExportError(
      new DiagnosticsDecodeError('diagnostics.export.file_count must be a non-negative safe integer'),
    );

    expect(failure.title).toContain('无法解析');
    expect(failure.retryable).toBe(false);
    expect(failure.correlationId).toBe('');
  });
});

describe('explainDiagnosticsError / the read path', () => {
  it('reports a decode mismatch instead of an empty panel', () => {
    const failure = explainDiagnosticsError(new DiagnosticsDecodeError('diagnostics.metrics must be an array'));

    expect(failure.code).toBe(ErrorCode.Internal);
    expect(failure.explanation).toContain('不会猜测字段含义');
  });

  it('delegates a generic rejection to the shared projection catalog', () => {
    const failure = explainDiagnosticsError({
      code: 'INTERNAL',
      message: 'sampling panicked',
      correlation_id: 'studio-9',
    });

    expect(failure.code).toBe(ErrorCode.Internal);
    expect(failure.retryable).toBe(true);
    expect(failure.detail).toContain('sampling panicked');
  });

  it('accepts a real export receipt as data, so a caller can reuse the parsers', () => {
    const parsed = parseDiagnosticsExportReport({
      schema_version: 1,
      package_kind: 'diagnostics',
      app_version: '0.1.0',
      directory: 'C:\\data\\diagnostics-studio-1.wcdiag',
      content_hash: 'cd'.repeat(32),
      file_count: 2,
      bytes_written: '10',
      enabled: true,
      redactions: 0,
      correlation_id: 'studio-1',
    });

    expect(parsed.directory.endsWith('.wcdiag')).toBe(true);
  });
});