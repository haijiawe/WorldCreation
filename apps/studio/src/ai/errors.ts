/**
 * Turns whatever the AI panel's two commands rejected with into the copy and
 * retry policy the panel renders (same shape as `projection/errors.ts`).
 *
 * The two catalogs are separate on purpose even though both are
 * `Record<ErrorCode, ...>`: the projection copy explains a *query* ("这一页投影…"),
 * which would be wrong for "turn AI on". The ErrorCode set itself is untouched
 * (contract §3: no new codes for the model sidecar), so the exhaustiveness rule
 * still applies — a new wire code is a typecheck failure here, not a silent
 * fallback in production.
 *
 * `MODEL_UNAVAILABLE` is the code the sidecar uses for "no model / model offline"
 * (§3), and its copy is the honest-degradation text: AI is unavailable, the world
 * keeps advancing.
 */
import { ErrorCode } from '@worldcreation/contracts';

import { toTypedApiError } from '../appInfo';
import type { ProjectionFailure, ProjectionFailureKind } from '../projection/errors';
import { AiDecodeError } from './status';

/** Everything the AI panel needs to explain one failed call. */
export type AiFailure = ProjectionFailure;

interface CatalogEntry {
  kind: ProjectionFailureKind;
  retryable: boolean;
  title: string;
  explanation: string;
  recovery: string;
}

/**
 * Exhaustive per-code copy for the AI panel. `Record<ErrorCode, ...>` makes a new
 * wire code a typecheck failure instead of a silent fallback.
 */
const CATALOG: Record<ErrorCode, CatalogEntry> = {
  [ErrorCode.InvalidArgument]: {
    kind: 'not_retryable',
    retryable: false,
    title: 'AI 状态请求参数无效（INVALID_ARGUMENT）',
    explanation:
      'AI 命令的参数没有被接受。开关只接受布尔值，状态查询不带参数，出现这个错误说明页面与命令的签名不一致，属于客户端缺陷。',
    recovery: '原样重试不会改变结果。请记录错误码与 correlation id 并报告。',
  },
  [ErrorCode.StaleRevision]: {
    kind: 'stale',
    retryable: true,
    title: 'AI 状态已过期（STALE_REVISION）',
    explanation: '这次 AI 状态基于的 revision 已经被新的世界推进覆盖，继续用它做判断会误导开关。',
    recovery: '重新读取一次 AI 状态；世界本身没有损坏。',
  },
  [ErrorCode.Backpressure]: {
    kind: 'backpressure',
    retryable: true,
    title: 'AI 队列正忙（BACKPRESSURE）',
    explanation:
      'AI 请求队列已经打满或本 tick 预算耗尽。这是负载保护信号，不是世界损坏：世界仍按 tick 推进，AI 只是暂时不接受新请求。',
    recovery: '请退避等待几秒再重试，不要立刻连续重发；若持续出现，请降低模拟速度让队列消化。',
  },
  [ErrorCode.ProjectionPayloadTooLarge]: {
    kind: 'not_retryable',
    retryable: false,
    title: 'AI 状态载荷过大（PROJECTION_PAYLOAD_TOO_LARGE）',
    explanation: 'AI 状态响应超过了单次 IPC 的上限，同样的调用原样重试不会让载荷变小。',
    recovery: '这属于契约/传输不一致，请记录错误码与 correlation id 并报告。',
  },
  [ErrorCode.PermissionDenied]: {
    kind: 'not_retryable',
    retryable: false,
    title: '没有权限操作 AI（PERMISSION_DENIED）',
    explanation: '当前会话的 capability 不允许读取 AI 状态或切换 AI 开关，权限问题不会因为重试而改变。',
    recovery: '请联系管理员调整权限；世界页的其它面板不受影响，可以继续查看。',
  },
  [ErrorCode.SnapshotCorrupt]: {
    kind: 'not_retryable',
    retryable: false,
    title: '存档损坏（SNAPSHOT_CORRUPT）',
    explanation: 'AI 状态所依赖的存档快照未通过完整性校验，重试会读到同一份损坏数据。',
    recovery: '请从上一个可用快照恢复世界，或把 correlation id 交给支持人员定位损坏的存档。',
  },
  [ErrorCode.SnapshotVersionUnsupported]: {
    kind: 'not_retryable',
    retryable: false,
    title: '存档版本不受支持（SNAPSHOT_VERSION_UNSUPPORTED）',
    explanation: '这个快照由更新（或更旧）的 schema 写入，当前应用版本无法安全读取 AI 状态。',
    recovery: '请升级应用或使用该版本写出的工具迁移存档；重试不会改变版本。',
  },
  [ErrorCode.ModelUnavailable]: {
    kind: 'retryable',
    retryable: true,
    title: 'AI 不可用（MODEL_UNAVAILABLE）',
    explanation:
      '模型服务没有响应、没有加载模型或已经离线。世界仍在推进：tick 不会因此停下，也不会跳过或改写历史，AI 提案只是暂时缺席。',
    recovery:
      '世界页其它面板仍可正常使用；稍后重试读取状态，或在模型恢复后重新启用 AI。',
  },
  [ErrorCode.StaleProposal]: {
    kind: 'retryable',
    retryable: true,
    title: '提案已过期（STALE_PROPOSAL）',
    explanation: '这条提案基于的 revision 已经被新的世界推进覆盖，需要基于最新状态重新生成。',
    recovery: '重新读取最新 revision，然后重新发起提案；世界本身没有损坏。',
  },
  [ErrorCode.Internal]: {
    kind: 'retryable',
    retryable: true,
    title: 'AI 状态读取失败（INTERNAL）',
    explanation:
      '后端返回了未归类的内部错误。世界可能仍在正常推进，但这次调用没有结果，面板不会用假状态冒充成功。',
    recovery: '先重试一次；若持续失败，请把错误码与 correlation id 一并提供给支持人员。',
  },
};

/**
 * Maps any rejection from `ai_status` / `set_ai_enabled` to panel copy.
 *
 * An undecodable payload is its own not-retryable failure: the panel must not
 * render half a status (or an `undefined` model name) as if it were real.
 */
export function explainAiError(value: unknown): AiFailure {
  if (value instanceof AiDecodeError) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.Internal,
      detail: value.message,
      title: 'AI 状态无法解析',
      explanation:
        '后端返回的 AI 状态结构与冻结的 AiStatusDto 不一致（字段缺失、类型错误，或 u64 计数被当成了数字）。面板不会猜测字段含义，也不会把坏形状显示成正常状态。',
      recovery:
        '这是契约不一致，原样重试不会修复。请记录详细信息并报告，等待 app-api 与生成的类型对齐。',
      retryable: false,
      correlationId: '',
    };
  }

  const error = toTypedApiError(value);
  const entry = CATALOG[error.code];

  return {
    kind: entry.kind,
    code: error.code,
    detail: error.message,
    title: entry.title,
    explanation: entry.explanation,
    recovery: entry.recovery,
    retryable: entry.retryable,
    correlationId: error.correlationId,
  };
}