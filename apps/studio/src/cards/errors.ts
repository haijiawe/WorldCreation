/**
 * Copy and error mapping for the card panel (JOB-0027, CAP-079).
 *
 * Two vocabularies meet on this surface and both are closed:
 *
 *   * `ErrorCode` — the ten wire codes. `projection/errors.ts` already owns one
 *     Chinese entry per code, so everything that reaches here without a card-specific
 *     meaning is delegated to it (a `BACKPRESSURE` rejection stays a backpressure
 *     panel, a `STALE_REVISION` stays a refresh prompt).
 *   * `CARD_REASONS` — the 31 frozen card reason words `app-api` puts in
 *     `ApiError.details.reason` (and in a list row's `problem` field). They are
 *     mapped here, one entry each, in the same closed-table style
 *     `projection/errors.ts` uses for the codes. The table is exhaustive by
 *     construction: `errors.test.ts` drives every word of the frozen array and fails
 *     if a row is missing, so a new reason cannot arrive with English-only wording.
 *
 * Nothing here invents prose for a card: an unreadable row is *marked* with the reason
 * it failed, and a card's own text is never touched.
 */
import { ErrorCode } from '@worldcreation/contracts';

import { explainProjectionError, type ProjectionFailure } from '../projection/errors';
import { CardsDecodeError, CardsRequestError } from './client';

/** The provenance word `app-api` writes for a hand-written card. */
export const CREATED_BY_MANUAL = 'manual';

/** The provenance word `app-api` writes for a model-written card. */
export const CREATED_BY_AI = 'ai';

/** The provenance word for a card derived from the world's own numbers. */
export const CREATED_BY_VALUES = 'values';

/** The reason `app-api` puts in `details.reason` for an unknown world. */
export const REASON_WORLD_NOT_FOUND = 'world-not-found';

/** The reason `app-api` puts in `details.reason` for a card that is not stored. */
export const REASON_CARD_NOT_FOUND = 'card-not-found';

/**
 * The reason `app-api` puts in `details.reason` when a card describes a different world.
 *
 * Only reachable on import: a *character* card carries its origin world as a warning
 * (`card-from-another-world`), but a *world* card is the world's identity, so importing one into
 * the wrong world is a refusal with this word.
 */
export const REASON_CARD_WORLD_MISMATCH = 'card-world-mismatch';

/** The reason a card root is occupied by something that is not a directory. */
export const REASON_NOT_A_DIRECTORY = 'not-a-directory';

/**
 * One Chinese line per frozen card reason word (`CARD_REASONS`, 31 entries).
 *
 * The keys are the wire words verbatim; `problemLabel` appends the word itself so the
 * panel can be read against a log line without a second lookup.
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

/** The `ErrorCode` spellings, for a `problem` that had no card reason. */
function isErrorCodeSpelling(problem: string): boolean {
  return /^[A-Z][A-Z_]*$/.test(problem);
}

/**
 * Chinese wording for a list row's `problem`.
 *
 * A known card reason becomes its sentence; an `ErrorCode` spelling (the only other
 * thing app-api may put there) says so explicitly instead of pretending to be a card
 * reason; anything else is reported as unrecognised rather than guessed at.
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

/** Is this problem word one of the frozen card reasons? */
export function isKnownProblem(problem: string | null): boolean {
  return problem !== null && CARD_PROBLEM_LABELS[problem] !== undefined;
}

/**
 * Chinese wording for a card's `created_by` provenance.
 *
 * Unknown values are shown verbatim: the wire word is the only fact there is, and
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
 * Reads `details.reason` out of whatever the transport rejected with.
 *
 * Tauri rejects with the serialised `ApiError` object; some transports hand the same
 * payload over as a JSON string or as an `Error` whose message is that JSON. All three
 * are read here, and anything unreadable is `null` so the shared catalog still applies.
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
    // Not JSON; the caller falls back to the generic catalog.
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
 * Maps any rejection from `CardsClient` to the copy the panel renders.
 *
 * Order matters: the client's own refusals first (they never reach the backend and
 * carry no correlation id), then the three card-specific reasons, then the shared
 * projection catalog for everything else.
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
 * Explains a failed `create_character_card`.
 *
 * A separate entry point rather than another branch in `explainCardsError`: the two reads and the
 * create fail for different reasons, and the reads' wording is actively wrong here. "卡片查询参数
 * 无效" tells a user their *query* is bad; someone who just typed a 200-byte name needs to be told
 * which field was refused, and the reason word says which one (`CARD_PROBLEM_LABELS` already has a
 * Chinese line for every frozen reason).
 */
export function explainCardCreateError(value: unknown): ProjectionFailure {
  if (value instanceof CardsRequestError) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: value.message,
      title: '这张卡还写不进去（参数）',
      // The message carries the numbers ("129 bytes, the limit is 128") because the request error
      // was built with them; the fixed sentence below it says the rule. A form that only said
      // "too long" would leave the user guessing by how much, which is the whole reason to check
      // locally instead of round-tripping.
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
    // A frozen card reason word: show the Chinese line for it plus the word itself, so the panel
    // can be read against a log line without a second lookup (same discipline as `problemLabel`).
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
 * Explains a failed world-card import (`import_world_card`).
 *
 * A world card is not a character card: it describes the *world* (id, seed, generator version) and
 * the backend refuses one that does not match the target world. That refusal is the interesting
 * outcome — "this is not the same world" — so it gets its own wording instead of the generic
 * `INVALID_ARGUMENT` catalog entry, which would read as "your query was malformed".
 *
 * The other card reasons (a tampered file, an id that does not match the manifest) are frozen words
 * `CARD_PROBLEM_LABELS` already has one Chinese line for; everything else falls back to the shared
 * projection catalog. No reason word is invented here.
 */
export function explainWorldCardImportError(value: unknown): ProjectionFailure {
  const reason = readReason(value);

  if (reason === REASON_CARD_WORLD_MISMATCH) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      // `details` carries the found/document ids; the message already names the card and world.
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
    // A frozen card reason word: the Chinese line for it plus the word itself, so a log line and
    // this panel can be read against each other without a second lookup.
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

/** The typed message of a rejection, for the detail line. */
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

/** The correlation id of a rejection, or `''` when the payload carries none. */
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
