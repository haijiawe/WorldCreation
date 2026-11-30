/**
 * 分层视图接缝处的错误映射。
 *
 * 两种失败模式是我们这边的，不是宿主的，所以在这里分类；其他
 * 拒绝都随带类型的 `ApiError` 一起送进来，并由
 * 共享的投影错误目录解释（与 `cards/errors.ts` 的做法相同）。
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
