/**
 * 星图读取失败的中文文案，叠在共享投影目录之上。
 * catalog.
 *
 * 五状态契约（`docs/07-studio-ui-and-projection.md` §3）要求一个
 * 稳定错误码加一条可操作的恢复路径，而 `projection/errors.ts` 已经
 * 为每个 `ErrorCode` 持有一条。复用它保持单一目录：本文件
 * 只覆盖那两种泛化措辞会在本页误导的场合。
 *
 *   * `INVALID_ARGUMENT`——投影文案讲的是“view / cursor / page
 *     size”，但星图的请求里没有 `view`；它的三个输入是
 *     seed、cursor 与 limit（§4.3.1）。这里的措辞点名这些。
 *   * `UniverseRequestError` / `UniverseDecodeError`——离线被拒与
 *     畸形 payload 失败根本不会到达共享目录，所以它们
 *     有自己的条目。
 */
import { ErrorCode } from '@worldcreation/contracts';

import { explainProjectionError, type ProjectionFailure } from '../projection/errors';
import { UniverseDecodeError, UniverseRequestError } from './client';

/**
 * 把来自 `UniverseMapClient` 的任何拒绝映射为页面渲染的文案。
 *
 * 除上述三种情况外，一切都逐字委托，这样
 * `BACKPRESSURE` 仍是 backpressure 状态，`PROJECTION_PAYLOAD_TOO_LARGE`
 * 保留其“把页缩小”的建议。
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