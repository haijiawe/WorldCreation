import { invoke } from '@tauri-apps/api/core';
import {
  ERROR_CODES,
  ErrorCode,
  ViewMode,
  type ApiError,
  type AppInfoDto,
  type AppInfoRequest,
} from '@worldcreation/contracts';

/**
 * UI-side shape of a rejected probe: the generated `ApiError` with the wire
 * snake_case key folded into a camelCase field the components consume.
 */
export interface TypedApiError {
  code: ErrorCode;
  message: string;
  correlationId: string;
}

/** The single Tauri command the Studio front end invokes. */
export const APP_INFO_COMMAND = 'get_app_info';

const APP_INFO_REQUEST = {
  request: { view_mode: ViewMode.Studio },
} satisfies { request: AppInfoRequest };

const FALLBACK_MESSAGE =
  'Unexpected failure: the app-info probe rejected with a non-conforming value.';

export function isErrorCode(value: unknown): value is ErrorCode {
  return typeof value === 'string' && (ERROR_CODES as readonly string[]).includes(value);
}

/**
 * The only Tauri call in the UI. Everything else consumes its typed result.
 */
export async function loadAppInfo(): Promise<AppInfoDto> {
  return invoke<AppInfoDto>(APP_INFO_COMMAND, APP_INFO_REQUEST);
}

/**
 * Pure, defensive mapper from whatever the platform rejected with to a typed error.
 *
 * Tauri normally rejects with the serialized `ApiError` object, but a stringified
 * JSON payload (or a plain `Error` carrying that JSON) also reaches the UI on some
 * transports, so all three shapes are normalized here. Anything unrecognizable
 * degrades to `INTERNAL` instead of throwing and hiding the failure.
 *
 * `details` from the wire type is deliberately not surfaced: it is opaque JSON and
 * the five-state UI needs only code, message and correlation id.
 */
export function toTypedApiError(value: unknown): TypedApiError {
  if (typeof value === 'string') {
    return (
      fromString(value) ?? {
        code: ErrorCode.Internal,
        message: value.trim() === '' ? FALLBACK_MESSAGE : value,
        correlationId: '',
      }
    );
  }

  if (value instanceof Error) {
    return (
      fromString(value.message) ?? {
        code: ErrorCode.Internal,
        message: value.message.trim() === '' ? FALLBACK_MESSAGE : value.message,
        correlationId: '',
      }
    );
  }

  if (typeof value === 'object' && value !== null) {
    return fromRecord(value as Record<string, unknown>);
  }

  return { code: ErrorCode.Internal, message: FALLBACK_MESSAGE, correlationId: '' };
}

function fromString(raw: string): TypedApiError | null {
  const trimmed = raw.trim();
  if (!trimmed.startsWith('{')) {
    return null;
  }
  try {
    const parsed: unknown = JSON.parse(trimmed);
    if (typeof parsed === 'object' && parsed !== null) {
      return fromRecord(parsed as Record<string, unknown>);
    }
  } catch {
    // Not JSON after all; fall through to the caller's plain-text handling.
  }
  return null;
}

function fromRecord(record: Record<string, unknown>): TypedApiError {
  const rawCode = record['code'];
  const rawMessage = record['message'];
  const rawCorrelationId = record['correlation_id'];

  const error: Pick<ApiError, 'code' | 'message' | 'correlation_id'> = {
    code: isErrorCode(rawCode) ? rawCode : ErrorCode.Internal,
    message:
      typeof rawMessage === 'string' && rawMessage.trim() !== '' ? rawMessage : FALLBACK_MESSAGE,
    correlation_id: typeof rawCorrelationId === 'string' ? rawCorrelationId : '',
  };

  return {
    code: error.code,
    message: error.message,
    correlationId: error.correlation_id,
  };
}
