/**
 * Chinese copy for a failed star-map read, on top of the shared projection
 * catalog.
 *
 * The five-state contract (`docs/07-studio-ui-and-projection.md` §3) requires a
 * stable code plus an actionable recovery path, and `projection/errors.ts` already
 * owns one entry per `ErrorCode`. Reusing it keeps a single catalog: this file
 * only overrides the two cases whose generic wording would mislead on this page.
 *
 *   * `INVALID_ARGUMENT` — the projection copy talks about "view / cursor / page
 *     size", but the star map's request has no `view`; its three inputs are the
 *     seed, the cursor and the limit (§4.3.1). The wording names those.
 *   * `UniverseRequestError` / `UniverseDecodeError` — refused-offline and
 *     malformed-payload failures never reach the shared catalog at all, so they
 *     get their own entries.
 */
import { ErrorCode } from '@worldcreation/contracts';

import { explainProjectionError, type ProjectionFailure } from '../projection/errors';
import { UniverseDecodeError, UniverseRequestError } from './client';

/**
 * Maps any rejection from `UniverseMapClient` to the copy the page renders.
 *
 * Everything except the three cases above is delegated verbatim, so
 * `BACKPRESSURE` stays a backpressure state and `PROJECTION_PAYLOAD_TOO_LARGE`
 * keeps its "shrink the page" advice.
 */
export function explainUniverseError(value: unknown): ProjectionFailure {
  if (value instanceof UniverseRequestError) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: value.message,
      title: '星图请求参数无效（INVALID_ARGUMENT）',
      explanation:
        '这个请求在离开页面之前就被拒绝了：宇宙种子必须是十进制 u64（不能是 0、不能带空白或正负号），游标必须来自上一页的 next_cursor，每页系统数必须在 1..=64 之间。原样重试同一个请求不会成功。',
      recovery: '修正种子后重新查询；翻页请只使用上一页返回的 next_cursor，不要自己拼游标。',
      retryable: false,
      correlationId: '',
    };
  }

  if (value instanceof UniverseDecodeError) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.Internal,
      detail: value.message,
      title: '星图数据无法解析',
      explanation:
        '后端返回的星图与冻结的 §4.3 DTO 不一致（字段缺失、类型错误、u64 不是字符串，或系统/行星顺序不对）。页面不会猜测字段含义，也不会用空白星图掩盖它。',
      recovery:
        '这是契约不一致，原样重试不会修复。请记录详细信息并报告，等待 app-api 与前端 DTO 对齐。',
      retryable: false,
      correlationId: '',
    };
  }

  const failure = explainProjectionError(value);
  if (failure.code === ErrorCode.InvalidArgument) {
    return {
      ...failure,
      title: '星图请求参数无效（INVALID_ARGUMENT）',
      explanation:
        '后端拒绝了这次星图查询的参数：宇宙种子、游标或每页系统数不符合 §4.3 的约定。种子必须是十进制 u64 且不为 0；游标必须来自上一页的 next_cursor；limit 必须在 1..=64 之间，超上限不会被静默截断。',
      recovery: '核对种子是否为纯十进制数字，并从第一页（不带游标）重新开始加载。',
    };
  }

  return failure;
}