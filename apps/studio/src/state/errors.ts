/**
 * 把 `world_state_view` 的失败翻成面板能直接渲染的中文分类。
 *
 * 这一族有两类「宿主」错误和一类「非宿主」错误，面板对它们的处置不同：
 *
 * 1. 宿主拒绝（`ApiError`，带稳定码，`INVALID_ARGUMENT` 的原因在 `details.reason`）。
 *    其中两种是本次新增契约独有的：空 `world_id`（`missing world_id; the request must
 *    name the world to project`）和拼错的层名（`unknown-layer`）。两者都**不可重试**，
 *    因为重发同一个请求只会得到同一个拒绝。
 * 2. 数据对不上契约（`StateViewDecodeError`）：按 `INTERNAL` 处理，但不建议重试——同样的
 *    响应还会以同样的形状回来。
 * 3. 根本没拿到宿主的回答（fetch 失败 / 网络错误）：这是唯一「重试有意义」的失败，与
 *    `BACKPRESSURE` 一起构成仅有的两个 `retryable: true`。
 *
 * 码值一律按值匹配，不靠消息子串判断类型；唯一用到子串的是宿主给出的 `reason`，
 * 因为契约把「为什么」放在那里而不是放在码里。
 */
import { ErrorCode } from '@worldcreation/contracts';

import { StateViewDecodeError, StateViewError } from './client';

export interface StateViewFailure {
  /** 稳定码；拿不到宿主码时是 null（例如网络错误）。 */
  code: string | null;
  /** 宿主 `details.reason` 的原文；没有就是 null。 */
  reason: string | null;
  /** 中文短语。 */
  title: string;
  /** 一句话说清「这意味着什么」。 */
  explanation: string;
  /** 一句话说清「怎么办」。 */
  recovery: string;
  /** 只有 Backpressure 与网络错误为 true。 */
  retryable: boolean;
}

const MISSING_WORLD_ID_FRAGMENT = 'missing world_id';
const UNKNOWN_LAYER_FRAGMENT = 'unknown-layer';

interface WireFacts {
  readonly code: string | null;
  readonly reason: string | null;
  readonly message: string | null;
}

interface CatalogEntry {
  readonly title: string;
  readonly explanation: string;
  readonly recovery: string;
  readonly retryable: boolean;
}

/**
 * 其余稳定码的兜底文案。`satisfies` 让「新码没有文案」变成 tsc 失败，而不是
 * 生产环境里的一句「未知错误」。
 */
const OTHER_CODE_ENTRIES = {
  [ErrorCode.PermissionDenied]: {
    title: '没有权限读取世界状态（PERMISSION_DENIED）',
    explanation: '当前会话的 capability 不允许读取这个视图；权限问题不会因为重试而改变。',
    recovery: '请联系管理员调整权限，或换一个具备该 capability 的会话。',
    retryable: false,
  },
  [ErrorCode.StaleProposal]: {
    title: '提案已过期（STALE_PROPOSAL）',
    explanation: '这条提案基于的 revision 已被新的世界推进覆盖，需要基于最新状态重新生成。',
    recovery: '重新读取一次本面板获取最新状态，然后重新发起提案。',
    retryable: false,
  },
  [ErrorCode.ModelUnavailable]: {
    title: '模型暂不可用（MODEL_UNAVAILABLE）',
    explanation: '这次读取依赖的模型服务没有响应；世界状态本身不受影响。',
    recovery: '稍后再看；只读的状态视图通常不依赖模型，可先继续观察世界。',
    retryable: false,
  },
  [ErrorCode.SnapshotCorrupt]: {
    title: '存档损坏（SNAPSHOT_CORRUPT）',
    explanation: '视图所依赖的存档快照未通过完整性校验，再读一次会读到同一份损坏数据。',
    recovery: '请从上一个可用快照恢复世界，或把错误原文交给支持人员定位损坏的存档。',
    retryable: false,
  },
  [ErrorCode.StaleRevision]: {
    title: '数据已过期，需要刷新（STALE_REVISION）',
    explanation: '这次请求带的世界状态游标落后于当前 revision，继续用旧游标会拼出前后不一致的读数。',
    recovery: '刷新本面板，从最新 revision 重新读取当前层。',
    retryable: false,
  },
  [ErrorCode.SnapshotVersionUnsupported]: {
    title: '存档版本不受支持（SNAPSHOT_VERSION_UNSUPPORTED）',
    explanation: '这个快照由更新（或更旧）的 schema 写入，当前应用版本无法安全读取。',
    recovery: '请升级应用，或用与该版本匹配的工具迁移存档；重试不会改变版本。',
    retryable: false,
  },
  [ErrorCode.ProjectionPayloadTooLarge]: {
    title: '单次数据过大（PROJECTION_PAYLOAD_TOO_LARGE）',
    explanation: '这一层的读数超过了单次 IPC 的上限，宿主拒绝整份返回。原样重试不会让载荷变小。',
    recovery: '请报告所在的层与世界 id；这需要宿主侧把该层改成分页读取。',
    retryable: false,
  },
} satisfies Record<
  Exclude<ErrorCode, typeof ErrorCode.InvalidArgument | typeof ErrorCode.Backpressure | typeof ErrorCode.Internal>,
  CatalogEntry
>;

/** The only place a wire code becomes display copy. */
export function explainStateViewError(value: unknown): StateViewFailure {
  // 先认本模块自己的解码失败：它是一条 Error，但没有宿主码，容易被下面的
  // 「网络错误」分支误吞，所以必须排在 readWire 之前。
  if (value instanceof StateViewDecodeError) {
    return {
      code: ErrorCode.Internal,
      reason: null,
      title: '状态视图数据和契约对不上（INTERNAL）',
      explanation: `宿主返回的读数无法按冻结的契约解析：${value.message}。字段缺失、类型不对，或者回来的 layer / world_id 不是这次请求的，都会走到这里；页面不会用旧数据或补零来冒充它。`,
      recovery: '这通常是版本不一致：重新构建后再试；若仍失败，请把这段原文一并报告。',
      retryable: false,
    };
  }

  const wire = readWire(value);
  if (wire !== null) {
    return explainWire(wire, value);
  }

  // 非宿主错误：窗口与宿主进程之间的连接没建立 / 断了。fetch 失败在 WebView2 里
  // 通常表现为 TypeError（"Failed to fetch"），也可能是一句普通 Error 或字符串。
  if (isTransportFailure(value)) {
    const detail = messageOf(value);
    return {
      code: null,
      reason: null,
      title: '连不上宿主（传输错误）',
      explanation: `这次读取没有拿到宿主的回答：${detail}。这通常意味着窗口与宿主进程之间的连接断了，而不是世界状态有问题。`,
      recovery: '等一两秒再点「重试」；如果一直失败，请重启 Studio 的桌面窗口。',
      retryable: true,
    };
  }

  return unknownFailure(value, null);
}

function explainWire(wire: WireFacts, value: unknown): StateViewFailure {
  const reason = wire.reason;
  const code = wire.code;

  if (code === ErrorCode.InvalidArgument) {
    if (reason !== null && reason.includes(MISSING_WORLD_ID_FRAGMENT)) {
      return {
        code,
        reason,
        title: '没有指定世界（INVALID_ARGUMENT）',
        explanation:
          '这次读取没有携带 world_id：世界状态视图必须指名要读哪个世界，宿主不会回落到「当前世界」。',
        recovery: '先在世界列表里选中一个世界，再切到四个状态层重新读取。',
        retryable: false,
      };
    }
    if (reason !== null && reason.includes(UNKNOWN_LAYER_FRAGMENT)) {
      return {
        code,
        reason,
        title: '未知的层（INVALID_ARGUMENT）',
        explanation: `宿主不接受这个层名：只认 geography / economy / ecology / civilization 四个。原始原因：${reason}`,
        recovery: '点四个页签之一重新读取；这是客户端传错了层名，原样重试不会成功。',
        retryable: false,
      };
    }
    return {
      code,
      reason,
      title: '状态视图参数无效（INVALID_ARGUMENT）',
      explanation:
        reason === null
          ? '宿主没有接受这次读取的参数，但没有给出更具体的原因。'
          : `宿主没有接受这次读取的参数：${reason}`,
      recovery: '先确认已经选中一个世界、层名来自那四个页签，再重新读取。',
      retryable: false,
    };
  }

  if (code === ErrorCode.Backpressure) {
    return {
      code,
      reason,
      title: '模拟正忙（BACKPRESSURE）',
      explanation:
        '世界推进产生了积压，宿主暂时限制新的读取。这是负载保护信号，不是世界损坏；数据还在，只是现在取不回来。',
      recovery: '退避几秒再重试，不要连续重发；若持续出现，请降低模拟速度让积压先消化。',
      retryable: true,
    };
  }

  if (code === ErrorCode.Internal) {
    return {
      code,
      reason,
      title: '宿主内部错误（INTERNAL）',
      explanation:
        '宿主返回了未归类的内部错误。世界可能仍在正常推进，但这次读取没有结果，页面不会用空数据冒充成功。',
      recovery: '先重试一次；若持续失败，请把错误原文（含 correlation id）交给支持人员。',
      retryable: false,
    };
  }

  if (code !== null) {
    const entry = entryFor(code);
    if (entry !== null) {
      return { code, reason, ...entry };
    }
  }

  return unknownFailure(value, code);
}

function entryFor(code: string): CatalogEntry | null {
  if (!Object.prototype.hasOwnProperty.call(OTHER_CODE_ENTRIES, code)) {
    return null;
  }
  return OTHER_CODE_ENTRIES[code as keyof typeof OTHER_CODE_ENTRIES];
}

/**
 * Normalizes the three shapes a rejection can take into wire facts: a typed
 * `ApiError` object, a JSON string / an `Error` carrying JSON (some transports
 * stringify), and the client's own `StateViewError`. Anything else is not a host
 * answer and returns null.
 */
function readWire(value: unknown): WireFacts | null {
  if (value instanceof StateViewError) {
    return { code: value.code, reason: value.reason, message: value.message };
  }
  if (typeof value === 'string') {
    return fromJsonText(value);
  }
  if (value instanceof Error) {
    return fromJsonText(value.message);
  }
  if (isRecord(value)) {
    if (typeof value.code !== 'string') {
      return null;
    }
    return fromRecord(value);
  }
  return null;
}

function fromJsonText(text: string): WireFacts | null {
  const trimmed = text.trim();
  if (!trimmed.startsWith('{')) {
    return null;
  }
  try {
    const parsed: unknown = JSON.parse(trimmed);
    if (isRecord(parsed) && typeof parsed.code === 'string') {
      return fromRecord(parsed);
    }
  } catch {
    // Not JSON after all; treat it as a transport message.
  }
  return null;
}

function fromRecord(record: Record<string, unknown>): WireFacts {
  const code = typeof record.code === 'string' ? record.code : null;
  const message = typeof record.message === 'string' ? record.message : null;

  // 容错：`details.reason` 是契约位置，`reason` 是部分错误编码器直接摊平的位置。
  let reason: string | null = null;
  const details = record.details;
  if (isRecord(details) && typeof details.reason === 'string') {
    reason = details.reason;
  } else if (typeof record.reason === 'string') {
    reason = record.reason;
  }

  return { code, reason, message };
}

function isTransportFailure(value: unknown): boolean {
  if (typeof value === 'string') {
    return true;
  }
  return value instanceof Error;
}

function messageOf(value: unknown): string {
  if (value instanceof Error) {
    return value.message.trim() === '' ? value.name : value.message;
  }
  if (typeof value === 'string') {
    return value.trim() === '' ? '（空错误信息）' : value;
  }
  return describeUnknown(value);
}

function unknownFailure(value: unknown, code: string | null): StateViewFailure {
  return {
    code,
    reason: null,
    title: '未知错误',
    explanation: `未能识别的错误：${describeUnknown(value)}。宿主或传输层给了一个本面板不认识的值，页面不会把它当成「没有数据」。`,
    recovery: '先重试一次；若仍失败，请把这段原文和刚才的操作一起报告。',
    retryable: false,
  };
}

/**
 * Renders the fallback for values that are not a recognizable host answer.
 * `String(value)` alone turns any object into `[object Object]`, which tells a
 * support engineer nothing, so objects get a JSON attempt — but the text is
 * never allowed to be empty.
 */
function describeUnknown(value: unknown): string {
  if (typeof value === 'string') {
    return value.trim() === '' ? '（空字符串）' : value;
  }
  if (typeof value === 'object' && value !== null) {
    try {
      const json = JSON.stringify(value);
      if (typeof json === 'string' && json.trim() !== '') {
        return json;
      }
    } catch {
      // Circular structure: fall through to String().
    }
    return String(value);
  }
  const rendered = String(value);
  return rendered.trim() === '' ? '（空值）' : rendered;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}
