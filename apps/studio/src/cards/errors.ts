/**
 * 卡片面板的文案与错误映射（JOB-0027，CAP-079）。
 *
 * 两套词汇在这个界面上相遇，且都是封闭的：
 *
 *   * `ErrorCode` —— 十个 wire 码。`projection/errors.ts` 已为每个码
 *     拥有一个中文条目，因此任何到这里却没有卡片专属含义的东西
 *     都委托给它（`BACKPRESSURE` 拒绝仍是反压
 *     面板，`STALE_REVISION` 仍是刷新提示）。
 *   * `CARD_REASONS` —— `app-api` 放入
 *     `ApiError.details.reason`（以及列表行 `problem` 字段）的 31 个冻结卡片原因词。它们在此
 *     `ApiError.details.reason`（以及列表行 `problem` 字段）。它们在此按
 *     每条一项映射，沿用 `projection/errors.ts` 对错误码所用的同样封闭表风格。
 *     该表在构造上就是穷尽的：`errors.test.ts` 遍历冻结数组的每一个词，
 *     缺一行就失败，因此新原因无法只带英文文案上线。
 *
 * 这里不为卡片虚构文案：不可读的行会被*标记*为
 * 失败原因，而卡片自身的文本从不被触碰。
 */
import { ErrorCode } from '@worldcreation/contracts';

import { explainProjectionError, type ProjectionFailure } from '../projection/errors';
import { CardsDecodeError, CardsRequestError } from './client';

/** `app-api` 为手写卡片写入的 provenance 词。 */
export const CREATED_BY_MANUAL = 'manual';

/** `app-api` 为模型写作的卡片写入的 provenance 词。 */
export const CREATED_BY_AI = 'ai';

/** 为从世界自身数字推导出的卡片所用的 provenance 词。 */
export const CREATED_BY_VALUES = 'values';

/** `app-api` 为未知世界放入 `details.reason` 的原因。 */
export const REASON_WORLD_NOT_FOUND = 'world-not-found';

/** `app-api` 为未存储的卡片放入 `details.reason` 的原因。 */
export const REASON_CARD_NOT_FOUND = 'card-not-found';

/**
 * `app-api` 在某张卡片描述的是另一个世界时放入 `details.reason` 的原因。
 *
 * 只在导入时可达：*角色*卡片把其来源世界作为警告携带
 * （`card-from-another-world`），但*世界* 卡片就是世界的身份，因此把一张导入
 * 错误的世界是一种以此词表示的拒绝。
 */
export const REASON_CARD_WORLD_MISMATCH = 'card-world-mismatch';

/** 卡片根目录被某个非目录的东西占据的原因。 */
export const REASON_NOT_A_DIRECTORY = 'not-a-directory';

/**
 * 每个冻结卡片原因词一条中文行（`CARD_REASONS`，31 项）。
 *
 * 键就是 wire 词本身；`problemLabel` 会追加该词，因此
 * 面板可以对着日志行阅读，无需二次查找。
 */
export const CARD_PROBLEM_LABELS: Readonly<Record<string, string>> = {
  'world-not-found': '这个世界不存在',
  'being-not-found': '卡片绑定的人物不在这个世界里',
  'card-not-found': '这张卡片不在这个世界里',
  'card-name-empty': '卡片名字是空的',
  'card-name-too-long': '卡片名字超过长度上限',
  'card-epithet-too-long': '卡片称号超过长度上限',
  'card-description-too-long': '卡片正文超过长度上限',
  'card-summary-too-long': '世界卡摘要超过长度上限',
  'card-too-many-tags': '卡片标签超过数量上限',
  'card-tag-empty': '卡片里有一个空标签',
  'card-tag-too-long': '卡片标签超过长度上限',
  'card-duplicate-tag': '卡片里有重复标签',
  'card-control-character': '卡片文本里含控制字符',
  'card-created-by-invalid': '卡片的创建来源不是已知取值',
  'card-being-id-invalid': '卡片绑定的人物 id 格式不对',
  'card-id-invalid': '卡片目录名不是合法的卡片 id',
  'card-id-mismatch': '卡片内容与目录名/manifest 的 id 不一致',
  'card-schema-version-unsupported': '卡片版本比这个程序支持的更新',
  'card-document-invalid': 'card.json 读不出来（格式或字段不合法）',
  'card-manifest-invalid': 'manifest.json 读不出来（格式或字段不合法）',
  'card-content-hash-mismatch': '卡片内容哈希与 manifest 记录不一致',
  'card-file-digest-mismatch': '卡片文件摘要与 manifest 记录不一致',
  'card-file-set-mismatch': '卡片目录里的文件集合与 manifest 记录不一致',
  'card-world-identity-invalid': '卡片里的世界身份字段不合法',
  'card-world-mismatch': '卡片属于另一个世界',
  'card-destination-not-writable': '卡片写入目标不可写',
  'path-escape': '卡片路径越出了世界目录',
  symlink: '卡片路径里出现了符号链接',
  'case-collision': '卡片路径与既有文件名只有大小写差异',
  'too-large': '卡片或卡片目录超过大小上限',
  'not-a-directory': '卡片根路径被一个不是目录的东西占着',
};

/** `ErrorCode` 的各种拼写，用于没有卡片原因的 `problem`。 */
function isErrorCodeSpelling(problem: string): boolean {
  return /^[A-Z][A-Z_]*$/.test(problem);
}

/**
 * 列表行 `problem` 的中文文案。
 *
 * 已知的卡片原因变成它的句子；`ErrorCode` 拼写（app-api 可能放在那里的唯一
 * 其他东西）会显式说明自己是错误码，而不是假装成卡片
 * 原因；其余一切报告为无法识别，而不是猜测。
 */
export function problemLabel(problem: string | null): string {
  if (problem === null) {
    return '';
  }
  const known = CARD_PROBLEM_LABELS[problem];
  if (known !== undefined) {
    return `${known}（${problem}）`;
  }
  if (isErrorCodeSpelling(problem)) {
    return `后端错误 ${problem}`;
  }
  return `未收录的卡片错误（${problem}）`;
}

/** 这个 problem 词是否属于冻结的卡片原因之一？ */
export function isKnownProblem(problem: string | null): boolean {
  return problem !== null && CARD_PROBLEM_LABELS[problem] !== undefined;
}

/**
 * 卡片 `created_by` provenance 的中文文案。
 *
 * 未知值原样显示：wire 词是那时唯一的事实，
 * replacing it with "其他" would lose it.
 */
export function createdByLabel(createdBy: string | null): string {
  if (createdBy === null) {
    return '来源未知';
  }
  switch (createdBy) {
    case CREATED_BY_MANUAL:
      return '手动';
    case CREATED_BY_AI:
      return 'AI';
    case CREATED_BY_VALUES:
      return '数值推算';
    default:
      return createdBy;
  }
}

/**
 * 从传输层拒绝时所带的任何东西中读取 `details.reason`。
 *
 * Tauri 以序列化后的 `ApiError` 对象拒绝；有些传输把同一
 * payload 以 JSON 字符串传来，或作为一个 message 即该 JSON 的 `Error`。三者
 * 都在此读取，无法读取时则为 `null`，以便共享目录仍然生效。
 */
export function readReason(value: unknown): string | null {
  if (typeof value === 'string') {
    return reasonOfRecord(fromJson(value));
  }
  if (value instanceof Error) {
    return reasonOfRecord(fromJson(value.message));
  }
  if (typeof value === 'object' && value !== null) {
    return reasonOfRecord(value as Record<string, unknown>);
  }
  return null;
}

function fromJson(text: string): Record<string, unknown> | null {
  const trimmed = text.trim();
  if (!trimmed.startsWith('{')) {
    return null;
  }
  try {
    const parsed: unknown = JSON.parse(trimmed);
    if (typeof parsed === 'object' && parsed !== null && !Array.isArray(parsed)) {
      return parsed as Record<string, unknown>;
    }
  } catch {
    // 不是 JSON；调用方回退到通用目录。
  }
  return null;
}

function reasonOfRecord(record: Record<string, unknown> | null): string | null {
  if (record === null) {
    return null;
  }
  const details = record['details'];
  if (typeof details !== 'object' || details === null || Array.isArray(details)) {
    return null;
  }
  const reason = (details as Record<string, unknown>)['reason'];
  return typeof reason === 'string' && reason.trim() !== '' ? reason : null;
}

/**
 * 把 `CardsClient` 的任何拒绝映射为面板渲染的文案。
 *
 * 顺序很重要：先是客户端自身的拒绝（它们从不抵达后端，
 * 也不带关联 id），然后是三个卡片专属原因，最后是共享的
 * projection 目录处理其余一切。
 */
export function explainCardsError(value: unknown): ProjectionFailure {
  if (value instanceof CardsRequestError) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: value.message,
      title: '卡片查询参数无效（INVALID_ARGUMENT）',
      explanation:
        '这个请求在离开页面之前就被拒绝了：worldId 不能是空字符串，cardId 必须是 32 位大写 base32 的卡片 id。原样重试同一个请求不会成功。',
      recovery: '从世界列表里重新选择一个世界后再加载；卡片详情请从列表里点选，而不是手写 id。',
      retryable: false,
      correlationId: '',
    };
  }

  if (value instanceof CardsDecodeError) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.Internal,
      detail: value.message,
      title: '卡片数据无法解析',
      explanation:
        '后端返回的卡片数据与冻结的 wire 形状不一致（字段缺失、类型错误、总数与行数不符，或可读/不可读的标记与文本自相矛盾）。页面不会猜测字段含义，也不会用空列表掩盖它。',
      recovery:
        '这是契约不一致，原样重试不会修复。请记录详细信息并报告，等待 app-api 与前端类型对齐。',
      retryable: false,
      correlationId: '',
    };
  }

  const reason = readReason(value);
  if (reason === REASON_WORLD_NOT_FOUND) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: messageOf(value),
      title: '这个世界不存在（WORLD_NOT_FOUND）',
      explanation:
        '请求指向的世界没有存档索引：可能是世界已被删除或 id 写错了。卡片是导出物，列不出卡片不等于世界坏了。',
      recovery: '先在左上角的世界列表里选择一个存在的世界，再打开卡片面板。',
      retryable: false,
      correlationId: correlationOf(value),
    };
  }

  if (reason === REASON_CARD_NOT_FOUND) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: messageOf(value),
      title: '这张卡片不在了（CARD_NOT_FOUND）',
      explanation:
        '卡片目录在列出之后被移走或改名了：列表读到的是某个时刻的目录内容，详情是另一次读取。世界状态不受影响。',
      recovery: '重新加载卡片列表，再从列表里点选一张仍然存在的卡片。',
      retryable: true,
      correlationId: correlationOf(value),
    };
  }

  if (reason === REASON_NOT_A_DIRECTORY) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: messageOf(value),
      title: '卡片目录损坏（NOT_A_DIRECTORY）',
      explanation:
        '卡片根路径被一个不是目录的东西占着（例如同名文件或符号链接）。这不是“这个世界没有卡片”，而是卡片目录本身坏了。',
      recovery:
        '检查该世界目录下的 cards 路径并把占位的东西移走。世界存档不需要修复；卡片可以重新导出。',
      retryable: false,
      correlationId: correlationOf(value),
    };
  }

  return explainProjectionError(value);
}

/**
 * 解释一次失败的 `create_character_card`。
 *
 * 之所以是独立入口而不是 `explainCardsError` 里的又一个分支：两次读取与
 * create fail for different reasons, and the reads' wording is actively wrong here. "卡片查询参数
 * 无效" tells a user their *query* is bad; someone who just typed a 200-byte name needs to be told
 * 哪个字段被拒绝，而原因词说明是哪一个（`CARD_PROBLEM_LABELS` 已为
 * 每个冻结原因备有一条中文行）。
 */
export function explainCardCreateError(value: unknown): ProjectionFailure {
  if (value instanceof CardsRequestError) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: value.message,
      title: '这张卡还写不进去（参数）',
      // 消息携带数字（“129 字节，上限为 128”），因为请求错误
      // 就是带着它们构造的；其下方的固定句子说明规则。只写
      // “太长”的表单会让用户猜到底超了多少，而这正是本地校验
      // 而非往返一趟的全部理由。
      explanation: `请求在离开页面之前就被拒绝了：${value.message}。字段长度按 UTF-8 字节计算（中文一个字通常是 3 字节），标签不能重复。`,
      recovery: '按提示改字段；这条会一直显示，直到改对为止，不需要重新加载。',
      retryable: false,
      correlationId: '',
    };
  }

  if (value instanceof CardsDecodeError) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.Internal,
      detail: value.message,
      title: '卡片写完了，但回执对不上',
      explanation:
        '写入命令返回的 report 与世界 id 或 created 标记不一致：要么是传输接错，要么是宿主把别的世界的回执送了回来。页面不会把这张卡当成已创建。',
      recovery: '记录详细信息并报告；在修复前，重新加载卡片列表确认磁盘上到底有没有这张卡。',
      retryable: false,
      correlationId: '',
    };
  }

  const reason = readReason(value);
  const label = typeof reason === 'string' ? CARD_PROBLEM_LABELS[reason] : undefined;
  if (typeof reason === 'string' && label !== undefined) {
    // 一个冻结的卡片原因词：显示其对应的中文行加上该词本身，因此面板
    // 可以对着日志行阅读，无需二次查找（与 `problemLabel` 同一纪律）。
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: messageOf(value),
      title: `卡片被拒绝（${reason}）`,
      explanation: label,
      recovery: '按这条改字段后重试；同样的正文会得到同一个卡号，所以重复提交不会写出两张卡。',
      retryable: false,
      correlationId: correlationOf(value),
    };
  }

  return explainProjectionError(value);
}

/**
 * 解释一次失败的世界卡片导入（`import_world_card`）。
 *
 * 世界卡片不是角色卡片：它描述的是*世界*（id、seed、generator 版本），
 * 而后端拒绝与目标世界不匹配的那一张。这种拒绝才是有意思的
 * 结果——“这不是同一个世界”——因此它有专属文案，而不是通用的
 * `INVALID_ARGUMENT` 目录条目，那会读成“你的查询格式有误”。
 *
 * 其他卡片原因（被篡改的文件、与清单不匹配的 id）是冻结词，
 * `CARD_PROBLEM_LABELS` 已为每个备有一条中文行；其余一切回退到共享的
 * projection 目录。这里不虚构任何原因词。
 */
export function explainWorldCardImportError(value: unknown): ProjectionFailure {
  const reason = readReason(value);

  if (reason === REASON_CARD_WORLD_MISMATCH) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      // `details` 携带 found/document 的 id；消息本身已经点名了卡片与世界。
      detail: messageOf(value),
      title: '这张世界卡不属于这个世界（card-world-mismatch）',
      explanation:
        '世界卡记的是世界的身份：世界 id、种子和生成器版本。后端把它和当前世界逐项比对后拒绝了导入，所以磁盘上什么都没写。这不是路径写错，也不是卡坏了——是“这张卡说的是另一个世界”。',
      recovery:
        '把这张卡导入到它描述的那个世界；如果想校验当前世界的卡，先在这个世界导出一张再和它比对。',
      retryable: false,
      correlationId: correlationOf(value),
    };
  }

  const label = typeof reason === 'string' ? CARD_PROBLEM_LABELS[reason] : undefined;
  if (typeof reason === 'string' && label !== undefined) {
    // 一个冻结的卡片原因词：其对应的中文行加上该词本身，因此日志行与
    // 本面板可以互相对照阅读，无需二次查找。
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: messageOf(value),
      title: `世界卡被拒绝（${reason}）`,
      explanation: label,
      recovery:
        '确认这个目录确实是导出世界卡写出来的（manifest.json + world-card.json，且没被改动过）后重试。',
      retryable: false,
      correlationId: correlationOf(value),
    };
  }

  return explainProjectionError(value);
}

/** 拒绝的类型化消息，用于详情行。 */
function messageOf(value: unknown): string {
  if (value instanceof Error) {
    return value.message;
  }
  if (typeof value === 'string') {
    return value;
  }
  if (typeof value === 'object' && value !== null) {
    const message = (value as Record<string, unknown>)['message'];
    if (typeof message === 'string') {
      return message;
    }
  }
  return '';
}

/** 拒绝的关联 id；payload 未携带时为 `''`。 */
function correlationOf(value: unknown): string {
  const record =
    typeof value === 'string'
      ? fromJson(value)
      : value instanceof Error
        ? fromJson(value.message)
        : typeof value === 'object' && value !== null
          ? (value as Record<string, unknown>)
          : null;
  if (record === null) {
    return '';
  }
  const correlationId = record['correlation_id'];
  return typeof correlationId === 'string' ? correlationId : '';
}
