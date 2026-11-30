/**
 * 审批队列的传输层（`approval_submit` / `approval_list` / `approval_decide`，
 * JOB-0061).
 *
 * # 为什么这是独立模块
 *
 * 审批不是世界状态也不是投影：它位于
 * `<data_dir>/agent/` 下的审批数据库, it belongs to the *process* rather than to one 世界, and the
 * 读取它的命令（`approval_list`）根本不带 `world_id`。把它折进
 * 投影客户端，就等于声称它是某个选中世界的视图，而它不是。
 *
 * # 本模块存在所保护的唯一不变量
 *
 * **入队的审批不是授予。** 队列记录操作员的回答；把这个
 * 回答变成权限是另一次 `AgentRuntime::grant_approval` 调用，本 UI 既无法
 * 发起也无法看到。有两个后果在传输边界强制执行，而不是
 * 留给组件去记住：
 *
 *   1. `submit` 只能回答 `pending`。宿主若对新提交回答 `approved`（或 `denied`），
 *      要么是按敕令授予，要么是把回复投错了地址，无论哪种，
 *      页面都不得把它报告为已入队请求。
 *   2. `decide` 只能回答所请求的状态：`approve` 对应 `approved`，
 *      `deny` 对应 `denied`。拒绝却返回 `approved` 正是安全文档
 *      禁止的失败模式，所以这里把它当作解码错误，而不是一条读起来像
 *      permission.
 *
 * # 线格式形状（有意手写）
 *
 * 审批 DTO 有意不在 `packages/contracts` 中（那个包由冻结的
 * 类型列表生成，`just check-generated` 必须保持逐字节一致），所以——正如
 * JOB-0025 对叙事批次、JOB-0027 对卡片所做的——形状在这里声明
 * 并在运行时校验。Rust 与 TypeScript 的漂移会表现为解码失败，
 * 而不是一个悄悄显示错误文本的面板。
 *
 *   approval_submit(request)   -> ApprovalDecisionDto
 *   approval_list(limit)       -> ApprovalBatch
 *   approval_decide(request)   -> ApprovalDecisionDto
 *
 * 线上每个字段都是 snake_case：宿主用普通
 * `#[derive(Serialize, Deserialize)]` 声明这些结构体，命令本身用
 * `rename_all = "snake_case"`，所以 `granted_at` / `decided_at` / `audit_total` 才是真实名字。
 * `request` 是*结构体参数*，所以嵌套传输：`invoke(cmd, { request: {...} })`。
 */
import { invoke } from '@tauri-apps/api/core';

/** 提交命令（宿主 `approval_submit`，CAP-075）。 */
export const SUBMIT_APPROVAL_COMMAND = 'approval_submit';

/** 列表命令（宿主 `approval_list`，CAP-075）。 */
export const LIST_APPROVALS_COMMAND = 'approval_list';

/** 裁决命令（宿主 `approval_decide`，CAP-075）。 */
export const DECIDE_APPROVAL_COMMAND = 'approval_decide';

/**
 * 调用方未指定上限时，一页请求多少行。
 *
 * 宿主自己的默认是 `DEFAULT_APPROVAL_LIMIT = 200`，上限是
 * `MAX_APPROVAL_LIMIT = 1000`；正好请求宿主默认值会让“页面显示
 * 200 行”与“请求从未携带上限”无法区分。50 小到让
 * `truncated` 在繁忙队列上仍是有效信号，又大到足以覆盖常规使用，而且它在这里
 * 写明而不是留给宿主，好让页面和它的测试就这个数字达成一致。
 */
export const DEFAULT_APPROVAL_LIMIT = 50;

/** 宿主的上限（`MAX_APPROVAL_LIMIT`）；更大的请求会被裁剪，而不是被拒绝。 */
export const MAX_APPROVAL_LIMIT = 1000;

/**
 * 队列接受的七个工具名。
 *
 * 冻结在 `app-api`（`APPROVAL_TOOL_NAMES`）中，因为 `Approval::tool` 是 `&'static str`：
 * 列表之外的名字会以 `details.reason = "unknown-tool"` 被拒，所以表单提供列表，
 * 而不是让一次笔误变成一次往返。
 */
export const APPROVAL_TOOLS = [
  'echo',
  'spawn_entity',
  'content_generation',
  'continuity_check',
  'research_assistant',
  'frontend_tools',
  'fetch_url',
] as const;

/** `app-api::parse_scope` 接受的两种作用域词，在宿主上手工对齐。 */
export const APPROVAL_SCOPES = ['one_shot', 'repeating'] as const;

/** 四种生命周期状态（`ApprovalRequestState::as_str`）。只有 `pending` 可以流动。 */
export const APPROVAL_STATES = ['pending', 'approved', 'denied', 'expired'] as const;

/**
 * 六个拒绝原因（`DenialReason::code`），按宿主的声明顺序。
 *
 * 有意封闭：拒绝必须说明*为什么*，自由文本原因六个月后
 * 就没法 grep。面板恰好提供这些词。
 */
export const DENIAL_REASONS = [
  'approval_operator_declined',
  'approval_policy_forbidden',
  'approval_out_of_scope',
  'approval_risk_too_high',
  'approval_budget_spent',
  'approval_stale_world',
] as const;

export type ApprovalTool = (typeof APPROVAL_TOOLS)[number];
export type ApprovalScope = (typeof APPROVAL_SCOPES)[number];
export type ApprovalState = (typeof APPROVAL_STATES)[number];
export type DenialReason = (typeof DENIAL_REASONS)[number];
export type Decision = 'approve' | 'deny';

/**
 * 队列接受的最长理由，以 UTF-8 字节计（`MAX_NOTE_BYTES`）。
 *
 * 是字节不是字符：宿主数的是 `note.as_bytes().len()`，所以一条中文备注
 * 每字符约三字节，而按字符计的 `maxLength` 会让表单提交宿主会拒绝的东西。
 * 宿主会拒绝。
 */
export const MAX_NOTE_BYTES = 512;

/** 一条排队请求，与 `approval_list` 序列化出的内容完全一致。 */
export interface ApprovalRequest {
  readonly id: number;
  readonly tool: string;
  readonly scope: string;
  readonly granted_at: number;
  readonly expires_at: number;
  /** `APPROVAL_STATES` 之一；解码器拒绝其他任何值。 */
  readonly state: ApprovalState;
  /**
   * 请求何时离开 `pending`：由裁决*或*由过期设置。
   *
   * 因此 `expired` 行带 `decided_at` 而没有 `denial`——是时钟决定的，
   * 不是操作员。仅在 `pending` 期间为 `null`。
   */
  readonly decided_at: number | null;
  /** 拒绝原因词，仅在 `denied` 行上非空。 */
  readonly denial: string | null;
  /** 正在向操作者询问的自由文本（`note`，≤ `MAX_NOTE_BYTES`）。 */
  readonly note: string;
}

/**
 * 队列的一页。
 *
 * `total` / `pending` / `audit_total` 统计*整个*队列，且有意不随
 * `limit` 变动，所以 40 行中的 2 行一页仍然说 "40"。`truncated` 是宿主自己的
 * `rows.len() < total`.
 */
export interface ApprovalBatch {
  readonly rows: readonly ApprovalRequest[];
  readonly total: number;
  readonly pending: number;
  readonly audit_total: number;
  readonly truncated: boolean;
}

/** submit 或 decide 的回答：一行的新状态加上队列的计数器。 */
export interface ApprovalDecision {
  readonly id: number;
  readonly state: ApprovalState;
  readonly denial: string | null;
  readonly total: number;
  readonly pending: number;
  readonly audit_total: number;
  /** 调用那一刻队列发现已过期的请求数。 */
  readonly expired: number;
}

/** 调用方请求入队的内容。这里用 camelCase，上报格式用 snake_case。 */
export interface ApprovalSubmitInput {
  readonly tool: string;
  readonly scope: string;
  readonly grantedAt: number;
  readonly expiresAt: number;
  readonly note: string;
}

/** 调用方请求裁决的内容。`at` 是记录该裁决的 tick。 */
export interface ApprovalDecideInput {
  readonly id: number;
  readonly decision: Decision;
  readonly at: number;
  /** `deny` 时必填，`approve` 时宿主会拒绝。 */
  readonly reason?: string;
}

/** 调用方请求读取的内容。 */
export interface ApprovalListOptions {
  readonly limit?: number;
}

/** 每个审批面板和测试都使用的接缝；生产实现每次调用一次 `invoke`。 */
export interface ApprovalClient {
  submit(input: ApprovalSubmitInput): Promise<ApprovalDecision>;
  list(options?: ApprovalListOptions): Promise<ApprovalBatch>;
  decide(input: ApprovalDecideInput): Promise<ApprovalDecision>;
}

/** 与上面冻结的形状不匹配的 payload。 */
export class ApprovalDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'ApprovalDecodeError';
  }
}

/** 客户端在请求离开页面之前就拒绝的请求。 */
export class ApprovalRequestError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'ApprovalRequestError';
  }
}

/**
 * 读取一个 tick 或一个计数。
 *
 * `app-api` 把 `u64` 序列化为 JSON 数字，所以超过 `Number.MAX_SAFE_INTEGER` 的任何值都无法
 * 精确比较。拒绝它是诚实的答案：悄悄取整的 tick 可能对一个已过期的
 * 请求比较出“在窗口内”。
 */
function readU64(record: Record<string, unknown>, key: string, path: string): number {
  const value = record[key];
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < 0) {
    throw new ApprovalDecodeError(
      `${path}.${key} must be a non-negative safe integer (a JSON number), got ${describe(value)}`,
    );
  }
  return value;
}

function readNullableU64(
  record: Record<string, unknown>,
  key: string,
  path: string,
): number | null {
  if (record[key] === null) {
    return null;
  }
  return readU64(record, key, path);
}

function readString(record: Record<string, unknown>, key: string, path: string): string {
  const value = record[key];
  if (typeof value !== 'string') {
    throw new ApprovalDecodeError(`${path}.${key} must be a string, got ${describe(value)}`);
  }
  return value;
}

function readNullableString(
  record: Record<string, unknown>,
  key: string,
  path: string,
): string | null {
  const value = record[key];
  if (value === null) {
    return null;
  }
  if (typeof value !== 'string') {
    throw new ApprovalDecodeError(
      `${path}.${key} must be a string or null, got ${describe(value)}`,
    );
  }
  return value;
}

function readBoolean(record: Record<string, unknown>, key: string, path: string): boolean {
  const value = record[key];
  if (typeof value !== 'boolean') {
    throw new ApprovalDecodeError(`${path}.${key} must be a boolean, got ${describe(value)}`);
  }
  return value;
}

function requireRecord(value: unknown, what: string): Record<string, unknown> {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    throw new ApprovalDecodeError(`${what} must be a JSON object, got ${describe(value)}`);
  }
  return value as Record<string, unknown>;
}

/** 读取 `state` 词，拒绝队列不可能产生的任何值。 */
export function readApprovalState(
  record: Record<string, unknown>,
  path: string,
): ApprovalState {
  const value = record['state'];
  if (typeof value !== 'string' || !(APPROVAL_STATES as readonly string[]).includes(value)) {
    throw new ApprovalDecodeError(
      `${path}.state must be one of ${APPROVAL_STATES.join(' / ')}, got ${describe(value)}`,
    );
  }
  return value as ApprovalState;
}

/**
 * 解码一行并检查它四个携带状态的字段是否一致。
 *
 * 这些检查是队列自身不变量的重述，放在谎言会抵达屏幕的地方：
 *
 *   * `pending` 没有裁决也没有拒绝——一个已带裁决的 pending 行
 *     会让页面对无人回答的事显示 "approved"；
 *   * `approved` / `denied` / `expired` 都带 `decided_at`（过期也会打上）；
 *   * 只有 `denied` 带拒绝原因，而且必须带一个——“拒绝”而没有原因
 *     不是操作员能据此行动的说明，这就是宿主强制要求它的理由。
 */
export function parseApprovalRequest(value: unknown, path: string): ApprovalRequest {
  const record = requireRecord(value, path);
  const state = readApprovalState(record, path);
  const decidedAt = readNullableU64(record, 'decided_at', path);
  const denial = readNullableString(record, 'denial', path);

  if (state === 'pending' && (decidedAt !== null || denial !== null)) {
    throw new ApprovalDecodeError(
      `${path} is pending but carries a decision (decided_at=${describe(decidedAt)}, denial=${describe(denial)}): a queued request has not been decided by anyone`,
    );
  }
  if (state !== 'pending' && decidedAt === null) {
    throw new ApprovalDecodeError(
      `${path} is ${state} but carries no decided_at: every terminal state is stamped with the tick it was reached`,
    );
  }
  if (state === 'denied' && denial === null) {
    throw new ApprovalDecodeError(
      `${path} is denied but names no denial reason: a refusal must say why, or the operator is left guessing`,
    );
  }
  if (state !== 'denied' && denial !== null) {
    throw new ApprovalDecodeError(
      `${path} is ${state} but carries denial ${describe(denial)}: only a denied request has one`,
    );
  }

  return {
    id: readU64(record, 'id', path),
    tool: readString(record, 'tool', path),
    scope: readString(record, 'scope', path),
    granted_at: readU64(record, 'granted_at', path),
    expires_at: readU64(record, 'expires_at', path),
    state,
    decided_at: decidedAt,
    denial,
    note: readString(record, 'note', path),
  };
}

/**
 * 解码一页并对照行检查计数。
 *
 * `truncated` 不作为标签被信任：它按 `rows.length < total` 重算，这正是
 * `app-api` 填充它的方式。标志与自己数字矛盾的页面，是一个至少
 * “共 N 条”和“显示 M 条”之一有错的 payload，而面板标题会重复这个错误。
 */
export function parseApprovalBatch(value: unknown): ApprovalBatch {
  const record = requireRecord(value, 'approval batch');
  const rowsValue = record['rows'];
  if (!Array.isArray(rowsValue)) {
    throw new ApprovalDecodeError('approval batch.rows must be an array');
  }
  const rows = rowsValue.map((row, index) => parseApprovalRequest(row, `approval batch.rows[${index}]`));

  const total = readU64(record, 'total', 'approval batch');
  const pending = readU64(record, 'pending', 'approval batch');
  const auditTotal = readU64(record, 'audit_total', 'approval batch');
  const truncated = readBoolean(record, 'truncated', 'approval batch');

  if (rows.length > total) {
    throw new ApprovalDecodeError(
      `approval batch returned ${rows.length} rows but claims total=${total}: a page cannot be larger than the queue`,
    );
  }
  if (pending > total) {
    throw new ApprovalDecodeError(
      `approval batch claims pending=${pending} of total=${total}: more requests wait than exist`,
    );
  }
  if (auditTotal < total) {
    throw new ApprovalDecodeError(
      `approval batch claims audit_total=${auditTotal} for total=${total}: every request is audited when it is queued`,
    );
  }
  if (truncated !== (rows.length < total)) {
    throw new ApprovalDecodeError(
      `approval batch says truncated=${truncated} but returned ${rows.length} of ${total} rows`,
    );
  }

  return { rows, total, pending, audit_total: auditTotal, truncated };
}

/** 解码一个 submit/decide 回答。 */
export function parseApprovalDecision(value: unknown): ApprovalDecision {
  const record = requireRecord(value, 'approval decision');
  const state = readApprovalState(record, 'approval decision');
  const denial = readNullableString(record, 'denial', 'approval decision');

  if ((state === 'denied') !== (denial !== null)) {
    throw new ApprovalDecodeError(
      `approval decision is ${state} with denial ${describe(denial)}: only a denied request carries a reason, and every denied one does`,
    );
  }

  const total = readU64(record, 'total', 'approval decision');
  const pending = readU64(record, 'pending', 'approval decision');
  const auditTotal = readU64(record, 'audit_total', 'approval decision');
  const expired = readU64(record, 'expired', 'approval decision');
  if (pending > total) {
    throw new ApprovalDecodeError(
      `approval decision claims pending=${pending} of total=${total}: more requests wait than exist`,
    );
  }
  if (expired > total) {
    throw new ApprovalDecodeError(
      `approval decision claims expired=${expired} of total=${total}: more requests expired than exist`,
    );
  }

  return {
    id: readU64(record, 'id', 'approval decision'),
    state,
    denial,
    total,
    pending,
    audit_total: auditTotal,
    expired,
  };
}

/**
 * 拒绝一个宿主将不得不钳制或凭空发明的上限。
 *
 * `None`/`0` 在 Rust 侧都表示“宿主默认值”，超过 1000 的值被钳制——
 * 两者都悄悄改变了调用方所要求的东西。页面传显式正数上限，所以
 * 这里的零或负数属于调用方 bug，而不是要吞下的用户手势。
 */
function requireLimit(limit: number | undefined): number {
  if (limit === undefined) {
    return DEFAULT_APPROVAL_LIMIT;
  }
  if (!Number.isSafeInteger(limit) || limit < 1) {
    throw new ApprovalRequestError(
      `limit must be a positive integer, got ${String(limit)}: 0 makes the host fall back to its own default and hides what the page asked for`,
    );
  }
  return Math.min(limit, MAX_APPROVAL_LIMIT);
}

/** UTF-8 字节长度，这样按字节计数的 note 上限就按字节执行。 */
export function noteByteLength(note: string): number {
  return new TextEncoder().encode(note).length;
}

/**
 * 在发出任何 `invoke` 之前，按宿主执行的规则校验一次提交。
 *
 * 宿主仍是权威——它会再次校验一切——但页面已经能
 * 看到的窗口不该变成一次往返：当答案本可在表单中得到时，
 * 拒绝会以带关联 id 的 `INVALID_ARGUMENT` 返回。
 */
function buildSubmitRequest(input: ApprovalSubmitInput): Record<string, unknown> {
  if (!(APPROVAL_TOOLS as readonly string[]).includes(input.tool)) {
    throw new ApprovalRequestError(
      `tool ${describe(input.tool)} is not one of the seven names the queue accepts (${APPROVAL_TOOLS.join(', ')})`,
    );
  }
  if (!(APPROVAL_SCOPES as readonly string[]).includes(input.scope)) {
    throw new ApprovalRequestError(
      `scope ${describe(input.scope)} is not a scope: the wire words are ${APPROVAL_SCOPES.join(' / ')}`,
    );
  }
  if (!Number.isSafeInteger(input.grantedAt) || input.grantedAt < 0) {
    throw new ApprovalRequestError('grantedAt must be a non-negative integer tick');
  }
  if (!Number.isSafeInteger(input.expiresAt) || input.expiresAt < 0) {
    throw new ApprovalRequestError('expiresAt must be a non-negative integer tick');
  }
  if (input.expiresAt <= input.grantedAt) {
    throw new ApprovalRequestError(
      `the approval window is empty: expiresAt (${String(input.expiresAt)}) must be after grantedAt (${String(input.grantedAt)}); the host refuses this with reason "empty-window"`,
    );
  }
  if (noteByteLength(input.note) > MAX_NOTE_BYTES) {
    throw new ApprovalRequestError(
      `note is ${String(noteByteLength(input.note))} bytes and the limit is ${String(MAX_NOTE_BYTES)} (UTF-8 bytes; one Chinese character is usually 3)`,
    );
  }

  return {
    // 线上 snake_case：宿主声明这个结构体时没有 serde rename，
    // 命令用 `rename_all = "snake_case"`。驼峰键会以缺失字段的形式到达。
    request: {
      tool: input.tool,
      granted_at: input.grantedAt,
      expires_at: input.expiresAt,
      scope: input.scope,
      note: input.note,
    },
  };
}

/**
 * 校验一次裁决，并把原因留在宿主要求的那一侧。
 *
 * 对 `approve` 省略 `reason`（而不是 `null`）：宿主字段是 `Option<String>` 并
 * 把 `Some(reason)` 直接传给队列，而队列对批准拒绝 `UnexpectedReason`。发送
 * 存在但为 null 的值会成为解码错误，而不是“没有原因”。
 */
function buildDecideRequest(input: ApprovalDecideInput): Record<string, unknown> {
  if (!Number.isSafeInteger(input.id) || input.id < 0) {
    throw new ApprovalRequestError('id must be a non-negative integer: queue ids are u64');
  }
  if (input.decision !== 'approve' && input.decision !== 'deny') {
    throw new ApprovalRequestError(
      `decision ${describe(input.decision)} is not a decision: the wire words are approve / deny`,
    );
  }
  if (!Number.isSafeInteger(input.at) || input.at < 0) {
    throw new ApprovalRequestError('at must be a non-negative integer tick');
  }

  const request: Record<string, unknown> = {
    id: input.id,
    decision: input.decision,
    at: input.at,
  };

  if (input.decision === 'deny') {
    const reason = input.reason ?? '';
    if (!(DENIAL_REASONS as readonly string[]).includes(reason)) {
      throw new ApprovalRequestError(
        `a denial needs one of the six reason words (${DENIAL_REASONS.join(', ')}), got ${describe(reason)}`,
      );
    }
    request['reason'] = reason;
  }

  return { request };
}

/** 生产客户端：一次 `invoke`、一次严格解码，以及两处授权安全交叉校验。 */
export function createTauriApprovalClient(): ApprovalClient {
  return {
    async submit(input) {
      const payload = buildSubmitRequest(input);
      const raw = await invoke<unknown>(SUBMIT_APPROVAL_COMMAND, payload);
      const answer = parseApprovalDecision(raw);
      // 不变量，在它仍可被拒的地方检查：一次提交加入队列并
      // 等待。说法不同的回答不是入队请求，把它报告为入队
      // 正是这个面板要防止的“入队看起来像已授予”缺陷。
      if (answer.state !== 'pending') {
        throw new ApprovalDecodeError(
          `approval_submit answered state=${answer.state} for a new request: queueing never grants, so only pending is possible`,
        );
      }
      return answer;
    },

    async list(options) {
      const limit = requireLimit(options?.limit);
      const raw = await invoke<unknown>(LIST_APPROVALS_COMMAND, { limit });
      return parseApprovalBatch(raw);
    },

    async decide(input) {
      const payload = buildDecideRequest(input);
      const raw = await invoke<unknown>(DECIDE_APPROVAL_COMMAND, payload);
      const answer = parseApprovalDecision(raw);
      if (answer.id !== input.id) {
        throw new ApprovalDecodeError(
          `approval_decide answered for id ${String(answer.id)} but the request decided ${String(input.id)}: the reply belongs to another request`,
        );
      }
      const expected: ApprovalState = input.decision === 'approve' ? 'approved' : 'denied';
      if (answer.state !== expected) {
        // 被拒绝的裁决绝不能报告为允许。把状态与
        // 裁决比较——而不是与“不是 pending”比较——正是让对
        // `deny` 返回 `approved` 变得响亮，而不是读起来像权限的原因。
        throw new ApprovalDecodeError(
          `approval_decide was asked to ${input.decision} request ${String(input.id)} but answered state=${answer.state}: a decision may only produce its own outcome`,
        );
      }
      return answer;
    },
  };
}

/** stub 客户端的确定性数据；仅存在内存中，永远不是真实队列。 */
export interface StubApprovalData {
  readonly rows?: readonly ApprovalRequest[];
  /** `list` 的回答，按调用顺序排列；最后一个会重复使用。 */
  readonly batches?: readonly ApprovalBatch[];
  /** 抛出而非回答 `list`。 */
  readonly listError?: unknown;
  /** 抛出而非回答 `submit`。 */
  readonly submitError?: unknown;
  /** 抛出而非回答 `decide`。 */
  readonly decideError?: unknown;
  /**
   * 成功提交产生的答案。
   *
   * 从不编造：一个发明 `{ id: 1, state: 'pending' }` 的 stub 会让面板测试
   * 对着宿主从不发送的形状通过，所以由调用方提供它——与
   * `createStubCardsClient` 对其报告遵循的同一纪律。
   */
  readonly submitAnswer?: ApprovalDecision;
  /** 成功 decide 产生的回答；同样从不编造。 */
  readonly decideAnswer?: ApprovalDecision;
}

/**
 * 基于内存行的测试/开发专用客户端。
 *
 * 它应用与真实客户端相同的请求校验和相同的两项授予安全
 * 交叉检查，所以组件测试无法靠接受生产路径会拒绝的答案而通过。
 */
export function createStubApprovalClient(data: StubApprovalData = {}): ApprovalClient {
  let listCalls = 0;
  const rows = data.rows ?? [];

  const defaultBatch = (limit: number): ApprovalBatch => ({
    rows: rows.slice(0, limit),
    total: rows.length,
    pending: rows.filter((row) => row.state === 'pending').length,
    audit_total: rows.length,
    truncated: rows.length > limit,
  });

  return {
    async submit(input) {
      buildSubmitRequest(input);
      if (data.submitError !== undefined) {
        throw data.submitError;
      }
      const answer = data.submitAnswer;
      if (answer === undefined) {
        throw new ApprovalRequestError(
          'createStubApprovalClient: submit needs submitAnswer (or submitError) in its data',
        );
      }
      if (answer.state !== 'pending') {
        throw new ApprovalDecodeError(
          `approval_submit answered state=${answer.state} for a new request: queueing never grants, so only pending is possible`,
        );
      }
      return answer;
    },

    async list(options) {
      const limit = requireLimit(options?.limit);
      if (data.listError !== undefined) {
        throw data.listError;
      }
      const batches = data.batches;
      if (batches !== undefined && batches.length > 0) {
        const index = Math.min(listCalls, batches.length - 1);
        listCalls += 1;
        return parseApprovalBatch(batches[index]);
      }
      return defaultBatch(limit);
    },

    async decide(input) {
      buildDecideRequest(input);
      if (data.decideError !== undefined) {
        throw data.decideError;
      }
      const answer = data.decideAnswer;
      if (answer === undefined) {
        throw new ApprovalRequestError(
          'createStubApprovalClient: decide needs decideAnswer (or decideError) in its data',
        );
      }
      if (answer.id !== input.id) {
        throw new ApprovalDecodeError(
          `approval_decide answered for id ${String(answer.id)} but the request decided ${String(input.id)}: the reply belongs to another request`,
        );
      }
      const expected: ApprovalState = input.decision === 'approve' ? 'approved' : 'denied';
      if (answer.state !== expected) {
        throw new ApprovalDecodeError(
          `approval_decide was asked to ${input.decision} request ${String(input.id)} but answered state=${answer.state}: a decision may only produce its own outcome`,
        );
      }
      return answer;
    },
  };
}

function describe(value: unknown): string {
  if (value === null) {
    return 'null';
  }
  if (value === undefined) {
    return 'undefined';
  }
  if (typeof value === 'string') {
    return JSON.stringify(value);
  }
  if (typeof value === 'number' || typeof value === 'boolean') {
    return String(value);
  }
  if (Array.isArray(value)) {
    return 'an array';
  }
  return typeof value;
}
