import { invoke } from '@tauri-apps/api/core';
import { ERROR_CODES, type AppInfoDto } from '@worldcreation/contracts';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { APP_INFO_COMMAND, loadAppInfo, toTypedApiError } from './appInfo';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const invokeMock = vi.mocked(invoke);

const info: AppInfoDto = {
  app_version: '0.1.0',
  contract_version: '0.1.0',
  schema_version: 1,
  data_dir: 'C:\\data',
  correlation_id: 'corr-1',
  view_mode: 'studio',
};

beforeEach(() => {
  invokeMock.mockReset();
});

describe('loadAppInfo', () => {
  it('sends the frozen request envelope and returns the DTO unwrapped', async () => {
    invokeMock.mockResolvedValue(info);

    await expect(loadAppInfo()).resolves.toEqual(info);
    expect(APP_INFO_COMMAND).toBe('get_app_info');
    expect(invokeMock).toHaveBeenCalledTimes(1);
    expect(invokeMock).toHaveBeenCalledWith('get_app_info', {
      request: { view_mode: 'studio' },
    });
  });
});

describe('toTypedApiError', () => {
  it('maps the normal object rejection to a typed error', () => {
    const mapped = toTypedApiError({
      code: 'INVALID_ARGUMENT',
      message: 'unknown view_mode "wizard"; expected one of ["studio", "headless"]',
      correlation_id: 'corr-bad-1',
      details: { field: 'view_mode' },
    });

    expect(mapped).toEqual({
      code: 'INVALID_ARGUMENT',
      message: 'unknown view_mode "wizard"; expected one of ["studio", "headless"]',
      correlationId: 'corr-bad-1',
    });
  });

  it('maps a stringified JSON rejection (transport hands the promise a string)', () => {
    const mapped = toTypedApiError(
      JSON.stringify({
        code: 'PERMISSION_DENIED',
        message: 'capability denied',
        correlation_id: 'corr-string-2',
      }),
    );

    expect(mapped.code).toBe('PERMISSION_DENIED');
    expect(mapped.message).toBe('capability denied');
    expect(mapped.correlationId).toBe('corr-string-2');
  });

  it('maps an Error whose message is the stringified JSON payload', () => {
    const error = new Error(
      JSON.stringify({ code: 'BACKPRESSURE', message: 'behind wall clock', correlation_id: 'corr-err-3' }),
    );

    const mapped = toTypedApiError(error);

    expect(mapped).toEqual({
      code: 'BACKPRESSURE',
      message: 'behind wall clock',
      correlationId: 'corr-err-3',
    });
  });

  it('keeps the message but degrades an unknown code to INTERNAL', () => {
    const mapped = toTypedApiError({ code: 'NOT_A_REAL_CODE', message: 'boom', correlation_id: 'corr-4' });

    expect(mapped.code).toBe('INTERNAL');
    expect(mapped.message).toBe('boom');
    expect(mapped.correlationId).toBe('corr-4');
  });

  it('never throws on garbage: plain text, null and numbers become INTERNAL', () => {
    for (const garbage of ['something went wrong', null, undefined, 42, { code: 7 }]) {
      const mapped = toTypedApiError(garbage);
      expect(mapped.code).toBe('INTERNAL');
      expect(mapped.message.length).toBeGreaterThan(0);
      expect(mapped.correlationId).toBe('');
    }
  });

  it('round-trips every wire error code unchanged', () => {
    for (const code of ERROR_CODES) {
      expect(toTypedApiError({ code, message: 'm', correlation_id: 'c' }).code).toBe(code);
    }
  });
});