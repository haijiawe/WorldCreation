/**
 * 把 projection 传输拒绝的任何东西变成
 * 世界页面渲染的中文文案，外加每个稳定错误码的重试策略。
 *
 * `docs/07-studio-ui-and-projection.md` §3 的五态契约要求
 * 稳定 code 与可操作的恢复路径，所以每个 wire code 恰好得到
 * 这里的一个条目：页面绝不为每个组件自造显示文本。Code
 * 按值匹配，绝不按消息的子串匹配。
 *
 * `STALE_REVISION` 和 `BACKPRESSURE` 故意**不**当作普通错误：
 * 过期的 cursor 靠刷新修复（数据是好的，是我们的 cursor
 * 落后了），而 backpressure 是负载保护信号，不是失败。它们有
 * 自己的 `kind`，页面把它们渲染成各自的状态。
 */
import { ErrorCode } from '@worldcreation/contracts';

import { toTypedApiError } from '../appInfo';
import { ProjectionDecodeError, ProjectionRequestError } from './client';

/** 页面应如何呈现投影失败。 */
export type ProjectionFailureKind =
  | 'retryable'
  | 'not_retryable'
  | 'stale'
  | 'backpressure';

/** * 面板解释一次失败的 projection 查询所需的全部内容。 */
export interface ProjectionFailure {
  kind: ProjectionFailureKind;
  code: ErrorCode;
  /** * 来自后端的原始消息，放在解释之后显示。 */
  detail: string;
  title: string;
  explanation: string;
  recovery: string;
  /** * 重复完全相同的请求是否有可能成功。 */
  retryable: boolean;
  correlationId: string;
}

interface CatalogEntry {
  kind: ProjectionFailureKind;
  retryable: boolean;
  title: string;
  explanation: string;
  recovery: string;
}

/**
 * 逐 code 穷尽的文案。`Record<ErrorCode, ...>` 让新的 wire code 变成
 * 类型检查失败，而不是生产环境中的静默兜底。
 */
const CATALOG: Record<ErrorCode, CatalogEntry> = {
  [ErrorCode.InvalidArgument]: {
    kind: 'not_retryable',
    retryable: false,
    title: '投影请求参数无效（INVALID_ARGUMENT）',
    explanation:
      '投影查询的参数没有被接受。这通常意味着页面构造的 view、游标或分页大小与后端约定不一致，属于客户端缺陷。',
    recovery:
      '原样重试不会改变结果。请记录错误码与 correlation id 并报告；刷新页面也不会修复参数本身。',
  },
  [ErrorCode.StaleRevision]: {
    kind: 'stale',
    retryable: true,
    title: '数据已过期，需要刷新（STALE_REVISION）',
    explanation:
      '你持有的 revision 游标已经落后于世界当前 revision。继续用旧游标翻页可能拼出前后不一致的列表，因此这里不会把它当作普通错误，也不会继续追加。',
    recovery: '点击「刷新」从最新 revision 重新拉取本面板的第一页；世界本身没有损坏。',
  },
  [ErrorCode.Backpressure]: {
    kind: 'backpressure',
    retryable: true,
    title: '模拟正忙（BACKPRESSURE）',
    explanation:
      '世界推进产生了积压，后端暂时限制新的投影查询。这是负载保护信号，不是世界损坏，也不是查询写法错误；数据仍然存在，只是现在取不回来。',
    recovery:
      '请退避等待几秒再重试，不要立刻连续重发；若持续出现，请降低模拟速度让积压先消化。',
  },
  [ErrorCode.ProjectionPayloadTooLarge]: {
    kind: 'not_retryable',
    retryable: false,
    title: '单页数据过大（PROJECTION_PAYLOAD_TOO_LARGE）',
    explanation:
      '这一页投影超过了单次 IPC 的 256 KB 上限，后端拒绝整页返回。同样的请求原样重试不会让载荷变小。',
    recovery:
      '本页需要降级为更小的分页（减小 limit、翻更多页）后重试；如果缩小分页后仍然出现，请报告 view 与页码。',
  },
  [ErrorCode.PermissionDenied]: {
    kind: 'not_retryable',
    retryable: false,
    title: '没有权限读取该投影（PERMISSION_DENIED）',
    explanation: '当前会话的 capability 不允许读取这个投影视图，权限问题不会因为重试而改变。',
    recovery: '请联系管理员调整权限，或切换到具备该 capability 的视图。',
  },
  [ErrorCode.SnapshotCorrupt]: {
    kind: 'not_retryable',
    retryable: false,
    title: '存档损坏（SNAPSHOT_CORRUPT）',
    explanation: '投影所依赖的存档快照未通过完整性校验，重试会读到同一份损坏数据。',
    recovery: '请从上一个可用快照恢复世界，或把 correlation id 交给支持人员定位损坏的存档。',
  },
  [ErrorCode.SnapshotVersionUnsupported]: {
    kind: 'not_retryable',
    retryable: false,
    title: '存档版本不受支持（SNAPSHOT_VERSION_UNSUPPORTED）',
    explanation: '这个快照由更新（或更旧）的 schema 写入，当前应用版本无法安全读取。',
    recovery: '请升级应用或使用该版本写出的工具迁移存档；重试不会改变版本。',
  },
  [ErrorCode.ModelUnavailable]: {
    kind: 'retryable',
    retryable: true,
    title: '模型暂不可用（MODEL_UNAVAILABLE）',
    explanation: '本次投影查询依赖的模型服务没有响应，世界状态本身不受影响。',
    recovery: '稍后重试；如果只是查看只读投影，也可以先继续观察世界，等模型恢复再看。',
  },
  [ErrorCode.StaleProposal]: {
    kind: 'retryable',
    retryable: true,
    title: '提案已过期（STALE_PROPOSAL）',
    explanation: '这条提案基于的 revision 已经被新的世界推进覆盖，需要基于最新状态重新生成。',
    recovery: '重新加载本面板获取最新 revision，然后重新发起提案。',
  },
  [ErrorCode.Internal]: {
    kind: 'retryable',
    retryable: true,
    title: '投影查询失败（INTERNAL）',
    explanation:
      '后端返回了未归类的内部错误。世界可能仍在正常推进，但这次查询没有结果，页面不会用空列表冒充成功。',
    recovery: '先重试一次；若持续失败，请把错误码与 correlation id 一并提供给支持人员。',
  },
};

/**
 * 把任何拒绝映射到受影响面板的文案与重试策略。
 *
 * wire 错误规范化本身与 app-info 探针共享
 * （`toTypedApiError`），所以字符串化的 JSON payload 或裸 `Error`
 * 在两个页面上被同样处理。无法解析的 projection body
 * 被报为它自己的不可重试失败，而不是当作瞬时故障
 * `INTERNAL` 错误。
 */
export function explainProjectionError(value: unknown): ProjectionFailure {
  // 客户端自己拒绝的请求（缺少 `world_id`，契约 §5.3
  // 第 1 项）。它以 `INVALID_ARGUMENT` 到达页面，但通用的
  // 参数文案会归咎于“视图/游标/页大小”，因此它有自己的
  // 说明：这一次是调用方的 bug，页面的恢复方式是选一个
  // 世界，而不是修游标。
  if (value instanceof ProjectionRequestError) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: value.message,
      title: '投影请求缺少 world_id（INVALID_ARGUMENT）',
      explanation:
        '本次投影查询没有携带 world_id，客户端在发送前就拒绝了这个请求。契约要求每个投影查询都必须绑定一个世界，否则查询会被当成另一个世界的请求。',
      recovery:
        '请先在世界选择器里选中一个世界再查询；原样重试同一个请求不会成功，这是调用方的缺陷而不是后端故障。',
      retryable: false,
      correlationId: '',
    };
  }

  if (value instanceof ProjectionDecodeError) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.Internal,
      detail: value.message,
      title: '投影数据无法解析',
      explanation:
        '后端返回的投影结构与冻结的 DTO 不一致（字段缺失、类型错误或 u64 被当成了数字）。页面不会猜测字段含义，也不会用空列表掩盖它。',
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