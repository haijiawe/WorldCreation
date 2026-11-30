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
 * 被拒绝的探针在 UI 侧的形状：生成的 `ApiError` 中 wire 的
 * snake_case 键被折叠进组件消费的 camelCase 字段。
 */
export interface TypedApiError {
  code: ErrorCode;
  message: string;
  correlationId: string;
}

/** Studio 前端调用的唯一一条 Tauri command。 */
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
 * UI 里唯一的 Tauri 调用。其余一切都消费它的定型结果。
 */
export async function loadAppInfo(): Promise<AppInfoDto> {
  return invoke<AppInfoDto>(APP_INFO_COMMAND, APP_INFO_REQUEST);
}

/**
 * 纯函数、防御性的映射器：把平台拒绝时给出的任何东西映射为定型错误。
 *
 * Tauri 通常以序列化的 `ApiError` 对象拒绝，但在某些传输身上，
 * 字符串化的 JSON payload（或一个携带该 JSON 的普通 `Error`）也会
 * 到达 UI，所以这三种形状都在这里归一。任何认不出来的东西
 * 都降级为 `INTERNAL`，而不是抛出错误并把失败藏起来。
 *
 * wire 类型里的 `details` 是刻意不暴露的：它是不透明的 JSON，
 * 而五态 UI 只需要 code、message 与 correlation id。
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
    // 终究不是 JSON；落到调用方的纯文本处理。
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
