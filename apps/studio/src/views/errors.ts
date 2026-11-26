/**
 * Error mapping for the layer-view seam.
 *
 * Two failure modes are ours, not the host's, so they are classified here; every
 * other rejection already travels with a typed `ApiError` and is explained by
 * the shared projection catalogue (same as `cards/errors.ts` does).
 */
import { ErrorCode } from '@worldcreation/contracts';

import { explainProjectionError } from '../projection/errors';
import type { ProjectionFailure } from '../projection/errors';
import { LAYER_NAMES, LayerViewDecodeError, LayerViewRequestError } from './client';

export function explainLayerViewError(value: unknown): ProjectionFailure {
  if (value instanceof LayerViewRequestError) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: value.message,
      title: '分层视图参数无效（INVALID_ARGUMENT）',
      explanation:
        `请求还没发到 host 就被拒了：world_id 为空，或者 layer 不是 ${LAYER_NAMES.join(' / ')} 之一。`,
      recovery: '先确认已经选中一个世界，再选一个分层重新读取。',
      retryable: false,
      correlationId: '',
    };
  }
  if (value instanceof LayerViewDecodeError) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.Internal,
      detail: value.message,
      title: '分层视图数据无法解析（INTERNAL）',
      explanation:
        'host 返回的数据和前端编译时的契约对不上（字段缺失、类型不对，或者返回的 layer / world_id 不是这次请求的）。页面不会用旧数据冒充新数据。',
      recovery: '这通常是版本不一致：重新构建后在再试，若仍失败请把这段报错连同 correlation id 一起报告。',
      retryable: false,
      correlationId: '',
    };
  }
  return explainProjectionError(value);
}
