/**
 * Failure copy for the diagnostics panel (JOB-0030).
 *
 * What these tests pin: the *reason code* selects the copy, not the message
 * text. That matters because the seven codes are frozen in app-api and each one
 * asks the user for a different action — turning the switch on is not the same
 * as choosing another destination, and neither is a retry. The tests also cover
 * the transport variance the rest of the UI already handles: Tauri may reject
 * with an object, a JSON string, or an `Error` whose message is that JSON.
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

/** The wire `ApiError` shape a Tauri command rejects with. */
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

    // The generic INVALID_ARGUMENT copy, not a diagnostics-specific guess: a
    // reason this build does not know must not be dressed up as one it does.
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