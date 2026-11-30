/**
 * 世界投影的唯一传输接缝。
 *
 * 页面与各面板只接触 `WorldProjectionClient`；`invoke` 只在
 * 一个地方（此处）被调用，因此测试可以注入 stub，而不必
 * mock Tauri 桥接层；日后更换 wire 命令（或为浏览器开发服务器
 * 加一个进程内客户端）也不会碰到 UI。
 *
 * wire DTO 不在此处声明：`ProjectionRequest`、`ProjectionPage`、
 * `ProjectionRow`（`WorldOverviewRow | BeingRow | EventRow`）、`WorldSummary` 和
 * `ProjectionView` 都来自 `@worldcreation/contracts`，由 `just generate`
 * 从 `crates/app-api` 中的 Rust DTO 生成（契约 §5.3）。手写
 * 副本正是上一个占位实现偏离冻结表的原因，因此本文件下方的
 * import 就是这些形状在本应用中的唯一定义。
 *
 * wire 命令与参数形状（契约 §5.3）：
 *
 *   invoke('list_worlds')
 *     -> WorldSummary[]
 *
 *   invoke('projection_query', { world_id, view, cursor, limit })
 *     -> ProjectionPage
 *
 * `world_id` 是必填的（§5.3 规则 1：`docs/07` §3 要求查询键
 * 包含它，否则页面无法把查询限定到选中的世界）。
 * 缺少它的请求会在这里被拒绝——以类型化的 `INVALID_ARGUMENT`
 * 失败——而不是带着空字符串发出，因为空 id
 * 要么在往返之后被后端拒绝，要么更糟，选中
 * 后端默认的某个世界。
 *
 * 本文件强制执行的解码规则（每一条都由 `client.test.ts` 钉住）：
 *
 * - 每个 u64（`revision`、`tick`、`sequence`）都必须以十进制 STRING 到达。
 *   JSON number 会被拒绝而不是被强制转换：等到数字抵达
 *   JS 时，超过 2^53 的精度已经丢失，而悄悄字符串化
 *   会让一页损坏数据看起来合法。
 * - `next_cursor` 与 `projection_hash` 必须 PRESENT，且类型为 `string | null`
 *   （§5.3 规则 5：这些字段是普通 `Option`，没有 `skip_serializing_if`，
 *   因此缺失的 cursor 会序列化为 `null`，绝不被省略）。
 * - 成功的页总是 `reset: false`；§5.3 规则 6/7 只在
 *   `STALE_REVISION` 错误的 `details.page` 中交付 reset 页，因此成功
 *   信封若声称 `reset: true` 就是契约违例。
 * - 信封的 `world_id`/`view` 必须指明所请求的世界与 view：
 *   id 不匹配会把两个世界混在同一屏（规则 1）。
 * - 实体 id（`world_id`、`being_id`、`location_id`、`subject_id`）是不透明
 *   文本——世界为 32 字符小写十六进制，实体为 26 字符大写 base32
 *   （§5.3 的表）。它们原样保留，绝不被解析为数字。
 * - `EventRow.summary` 是不透明的展示文本；此处不做切分也不解析。
 */
import { invoke } from '@tauri-apps/api/core';
import {
  ErrorCode,
  type BeingRow,
  type BirthRow,
  type CalendarFields,
  type EventRow,
  type HouseholdSummary,
  type ProjectionPage,
  type ProjectionRequest,
  type ProjectionRow,
  type ProjectionView,
  type WorldOverviewRow,
  type WorldSummary,
} from '@worldcreation/contracts';

/** 世界页面对所有视图都使用的投影命令。 */
export const PROJECTION_QUERY_COMMAND = 'projection_query';

/** 世界列表命令：页面真正的入口（契约 §5.3 规则 11）。 */
export const LIST_WORLDS_COMMAND = 'list_worlds';

/**
 * `rows` 数组被收窄为某一视图行类型的页。
 *
 * 生成绑定里的 `ProjectionPage` 携带 `ProjectionRow` 联合类型，
 * 因为 wire 对三种视图只有一个 `rows` 字段。此别名只为
 * 所请求的视图收窄该字段——它不新增字段，也不重述任何 wire
 * 规则，因此生成的 DTO 仍是唯一事实来源。
 */
export type ProjectionPageOf<Row extends ProjectionRow> = Omit<ProjectionPage, 'rows'> & {
  readonly rows: Row[];
};

/**
 * 单次投影请求的调用方面向选项。
 *
 * 这是生成类型 `ProjectionRequest` 的 camelCase、不带 view 的投影
 * （方法已固定 `view`，而 `cursor`/`limit` 在这里可选，因此
 * 调用方只需省略它们即可请求“第一页”）。它不是 wire DTO 的
 * 副本：`buildWireRequest` 会逐字段构造生成类型。
 *
 * `worldId` 既不可选也不可为 null：每个视图都恰好限定到一个
 * 世界。这里的 `null` 将不得不表示“某个世界”，而契约
 * 已经消除了这种歧义。
 */
export interface ProjectionQueryOptions {
  /** 查询所限定到的世界；空值会被客户端拒绝。 */
  readonly worldId: string;
  /** `null`/省略表示请求第一页；否则原样沿用上一页的 `next_cursor`。 */
  readonly cursor?: string | null;
  /** 请求的页大小；省略则发送 `null`，由后端应用默认值（100，最大 500）。 */
  readonly limit?: number | null;
}

/**
 * 只读投影客户端。刻意使用显式方法而不是一个通用的
 * `query(view)`：这样每个视图的行类型都在调用点受检，
 * 测试中的假客户端也不必做类型断言。
 */
export interface WorldProjectionClient {
  /** 后端所知的所有世界；页面从中选择一个。 */
  listWorlds(): Promise<WorldSummary[]>;
  queryWorldOverview(options: ProjectionQueryOptions): Promise<ProjectionPageOf<WorldOverviewRow>>;
  queryBeings(options: ProjectionQueryOptions): Promise<ProjectionPageOf<BeingRow>>;
  queryEvents(options: ProjectionQueryOptions): Promise<ProjectionPageOf<EventRow>>;
}

/**
 * 投影 payload 与冻结的 DTO 不匹配。
 *
 * 与传输层的 `ApiError` 不同：重试同一请求无法修复
 * schema 不匹配，因此 `projection/errors.ts` 把它映射为不可重试的
 * 失败，并附上自己的解释。
 */
export class ProjectionDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'ProjectionDecodeError';
  }
}

/**
 * 客户端因缺少 `world_id` 而拒绝发送的请求
 * （契约 §5.3 规则 1：缺少 `world_id` → `INVALID_ARGUMENT`）。
 *
 * 这是该规则在客户端的一半：wire 根本看不到该请求，
 * 失败通过同一套五态 UI 抵达页面，与后端
 * `INVALID_ARGUMENT` 一样（`projection/errors.ts` 把它映射到那段文案）。它是
 * 编码错误而非瞬时错误，因此不可重试。
 */
export class ProjectionRequestError extends Error {
  readonly code: ErrorCode = ErrorCode.InvalidArgument;

  constructor(message: string) {
    super(message);
    this.name = 'ProjectionRequestError';
  }
}

/**
 * 投影请求在发送或服务之前接受检查的唯一位置。
 *
 * 返回去空白后的 id（世界 id 是不透明的，从不携带首尾
 * 空白，因此去空白只是加固守卫）并抛出
 * `ProjectionRequestError`（对任何空值）。Tauri 客户端与
 * mock 客户端都调用它，因此测试替身不可能比
 * 真实传输更宽松。
 */
export function requireWorldId(worldId: string): string {
  if (typeof worldId !== 'string' || worldId.trim() === '') {
    throw new ProjectionRequestError(
      'projection_query called without world_id: every projection request must be scoped to one world (contract §5.3 rule 1)',
    );
  }
  return worldId.trim();
}

/**
 * 从调用方选项构造冻结的命令参数。
 *
 * 结果就是生成的 `ProjectionRequest` 本身，因此 wire
 * DTO 的改动会在这里变成编译错误，而不是悄悄不同的 payload。
 * `world_overview` 不接收 cursor（§5.3 的表：它是世界的
 * 单行固定视图，不是分页视图），因此为它传 cursor 会在本地被拒绝。
 */
function buildWireRequest(
  view: ProjectionView,
  options: ProjectionQueryOptions,
): ProjectionRequest {
  const cursor = options.cursor ?? null;
  if (view === 'world_overview' && cursor !== null) {
    throw new ProjectionRequestError(
      'world_overview takes no cursor: it returns the single overview row of the world (contract §5.3)',
    );
  }
  return {
    world_id: requireWorldId(options.worldId),
    view,
    cursor,
    limit: options.limit ?? null,
  };
}

/** 生产客户端：每个命令一次薄薄的 `invoke`，解码并做类型守卫。 */
export function createTauriClient(): WorldProjectionClient {
  const fetchPage = async <Row extends ProjectionRow>(
    view: ProjectionView,
    options: ProjectionQueryOptions,
    parse: (value: unknown) => ProjectionPageOf<Row>,
  ): Promise<ProjectionPageOf<Row>> => {
    const request = buildWireRequest(view, options);
    const raw = await invoke<unknown>(PROJECTION_QUERY_COMMAND, request);
    const page = parse(raw);
    // §5.3 规则 1：一页必须属于被请求的那个世界。
    // 解码器已检查该字段是字符串；这里检查的是同一性。
    if (page.world_id !== request.world_id) {
      throw new ProjectionDecodeError(
        `${view}.world_id is ${page.world_id} but the request was scoped to ${request.world_id}`,
      );
    }
    return page;
  };

  return {
    async listWorlds() {
      const raw = await invoke<unknown>(LIST_WORLDS_COMMAND);
      return parseWorldSummaries(raw);
    },
    queryWorldOverview(options) {
      return fetchPage('world_overview', options, (raw) =>
        parseProjectionPage('world_overview', raw),
      );
    },
    queryBeings(options) {
      return fetchPage('being_list', options, (raw) => parseProjectionPage('being_list', raw));
    },
    queryEvents(options) {
      return fetchPage('event_feed', options, (raw) => parseProjectionPage('event_feed', raw));
    },
  };
}

/** 供 mock 客户端使用的确定性内存数据。绝不持久化。 */
export interface MockProjectionData {
  /** `listWorlds` 报告的世界；为空表示“后端还没有任何世界”。 */
  worlds?: WorldSummary[];
  /** 信封 revision 的 u64 十进制字符串形式（绝不是数字）。 */
  revision?: string;
  overview?: WorldOverviewRow[];
  beings?: BeingRow[];
  events?: EventRow[];
  /** 在请求的 limit 之上施加的服务端上限。 */
  pageSize?: number;
}

/**
 * 仅测试/开发用的内存数组客户端。
 *
 * 它的存在是为了让组件测试真正走分页（cursor 进、next cursor
 * 出）而不碰 Tauri。它不是事实来源，也绝不可在生产代码路径
 * 中用来伪造世界状态。
 *
 * `worlds` 刻意默认为 `[]`：一个世界只有在测试声明它时才
 * 在测试中存在，因此“还没有世界”分支无法被页面
 * 无法控制的 fixture 掩盖。
 */
export function createMockClient(data: MockProjectionData = {}): WorldProjectionClient {
  const worlds = data.worlds ?? [];
  const revision = data.revision ?? '1';
  const overview = data.overview ?? [];
  const beings = data.beings ?? [];
  const events = data.events ?? [];
  const pageSize = data.pageSize ?? 20;

  const pageOf = <Row extends ProjectionRow>(
    view: ProjectionView,
    rows: readonly Row[],
    options: ProjectionQueryOptions,
  ): ProjectionPageOf<Row> => {
    // 与真实传输相同的守卫，因此测试无法掩盖缺失的 id。
    const request = buildWireRequest(view, options);
    const start = request.cursor === null ? 0 : cursorOffset(request.cursor);
    const cap = Math.max(1, Math.min(pageSize, request.limit ?? pageSize));
    // `world_overview` 是单行视图：一行、无 cursor、无分页。
    const slice = view === 'world_overview' ? rows.slice(0, 1) : rows.slice(start, start + cap);
    const end = start + cap;
    return {
      world_id: request.world_id,
      view,
      revision,
      reset: false,
      rows: [...slice],
      next_cursor: view !== 'world_overview' && end < rows.length ? String(end) : null,
      projection_hash: null,
    };
  };

  return {
    async listWorlds() {
      return [...worlds];
    },
    async queryWorldOverview(options) {
      return pageOf('world_overview', overview, options);
    },
    async queryBeings(options) {
      return pageOf('being_list', beings, options);
    },
    async queryEvents(options) {
      return pageOf('event_feed', events, options);
    },
  };
}

/**
 * 仅 mock 使用的不透明 cursor 解码：真实客户端从不解析它。
 * 任何意外都会从第一页重新开始，而不是抛错。
 */
function cursorOffset(cursor: string | null): number {
  if (cursor === null) {
    return 0;
  }
  return /^\d+$/.test(cursor) ? Number(cursor) : 0;
}

/**
 * 解码 `list_worlds` payload（契约 §5.3 规则 11）。
 *
 * 后端返回裸数组，因此 `{ worlds: [...] }` 信封或
 * 单个对象是契约不匹配，而不是可以糊过去的事。
 */
export function parseWorldSummaries(value: unknown): WorldSummary[] {
  if (!Array.isArray(value)) {
    throw new ProjectionDecodeError(`list_worlds payload must be an array, got ${describe(value)}`);
  }
  return value.map((entry, index) => {
    const path = `list_worlds[${index}]`;
    const record = requireRecord(entry, path);
    return {
      world_id: readId(record, 'world_id', path),
      name: readString(record, 'name', path),
      tick: readU64Text(record, 'tick', path),
      revision: readU64Text(record, 'revision', path),
    };
  });
}

/** 解码 `world_overview` 行；重载按视图选择行类型。 */
export function parseProjectionPage(
  view: 'world_overview',
  value: unknown,
): ProjectionPageOf<WorldOverviewRow>;
export function parseProjectionPage(view: 'being_list', value: unknown): ProjectionPageOf<BeingRow>;
export function parseProjectionPage(view: 'event_feed', value: unknown): ProjectionPageOf<EventRow>;
export function parseProjectionPage(
  view: ProjectionView,
  value: unknown,
): ProjectionPageOf<ProjectionRow> {
  const envelope = requireRecord(value, `${view} page`);

  // §5.3 规则 3：信封指明其世界与 view。一页若指名的
  // view 与所请求的不同，就无法用这些解析器解码。
  const wireView = readString(envelope, 'view', view);
  if (wireView !== view) {
    throw new ProjectionDecodeError(
      `${view}.view must be "${view}", got ${describe(wireView)} (${String(wireView)})`,
    );
  }
  const worldId = readId(envelope, 'world_id', view);

  // 决定（契约 §5.3 规则 3）：信封的 `revision` 是 u64 十进制
  // STRING，与行级的完全一样。数字形式的 revision 会被 REJECTED
  // 而不是被强制转换，因为超过 2^53 的数字已丢失精度，
  // 强制转换会把这份损失洗成“合法”的页。由
  // `client.test.ts` 钉住："rejects an envelope revision that arrived as a number
  // （严格，不做强制转换）”。
  const revision = readU64Text(envelope, 'revision', view);

  // §5.3 规则 6：第一页（无 cursor）总是 `reset: false`，而规则 7
  // 只在 `STALE_REVISION` 错误的 `details.page` 中交付 `reset: true` 的页
  // ——绝不作为成功的页。在这里接受它就意味着
  // 无声地信任一个与契约矛盾的成功信封。
  const reset = readBoolean(envelope, 'reset', view);
  if (reset) {
    throw new ProjectionDecodeError(
      `${view}.reset must be false on a successful page (contract §5.3 rule 6/7: a reset page arrives only inside a STALE_REVISION error's details.page)`,
    );
  }

  const rawRows = envelope['rows'];
  if (!Array.isArray(rawRows)) {
    throw new ProjectionDecodeError(`${view}.rows must be an array, got ${describe(rawRows)}`);
  }
  // §5.3 规则 4：`rows` 是唯一的行载体，且 world_overview 被钳制
  // 到它的单行。
  if (view === 'world_overview' && rawRows.length > 1) {
    throw new ProjectionDecodeError(
      `${view}.rows must hold at most one row, got ${rawRows.length} (contract §5.3 rule 4)`,
    );
  }

  const rows = rawRows.map((row, index) => {
    const path = `${view}.rows[${index}]`;
    if (view === 'world_overview') {
      return parseOverviewRow(row, path);
    }
    if (view === 'being_list') {
      return parseBeingRow(row, path);
    }
    return parseEventRow(row, path);
  });

  // §5.3 规则 5/10：两个字段总是存在，且可能为 null。
  const nextCursor = readNullableString(envelope, 'next_cursor', view);
  const projectionHash = readNullableString(envelope, 'projection_hash', view);

  return {
    world_id: worldId,
    view: wireView,
    revision,
    reset,
    rows,
    next_cursor: nextCursor,
    projection_hash: projectionHash,
  };
}

function parseOverviewRow(value: unknown, path: string): WorldOverviewRow {
  const row = requireRecord(value, path);
  return {
    world_id: readId(row, 'world_id', path),
    name: readString(row, 'name', path),
    tick: readU64Text(row, 'tick', path),
    revision: readU64Text(row, 'revision', path),
    being_count: readFiniteNumber(row, 'being_count', path),
    alive_count: readFiniteNumber(row, 'alive_count', path),
    location_count: readFiniteNumber(row, 'location_count', path),
    calendar: parseCalendar(row['calendar'], `${path}.calendar`),
  };
}

function parseCalendar(value: unknown, path: string): CalendarFields {
  const record = requireRecord(value, path);
  return {
    year: readFiniteNumber(record, 'year', path),
    day_of_year: readFiniteNumber(record, 'day_of_year', path),
    hour: readFiniteNumber(record, 'hour', path),
    minute: readFiniteNumber(record, 'minute', path),
  };
}

function parseBeingRow(value: unknown, path: string): BeingRow {
  const row = requireRecord(value, path);
  return {
    being_id: readId(row, 'being_id', path),
    name: readString(row, 'name', path),
    location_id: readId(row, 'location_id', path),
    location_name: readString(row, 'location_name', path),
    hunger_bp: readFiniteNumber(row, 'hunger_bp', path),
    energy_bp: readFiniteNumber(row, 'energy_bp', path),
    alive: readBoolean(row, 'alive', path),
    birth: parseBirthRow(row['birth'], `${path}.birth`),
  };
}

/**
 * R21：出生台账是可选嵌套对象，但字段本身必须在场。
 *
 * `null` 是“没有台账”（例如 `census` 诊断状态），不是“没有出生记录”；
 * 因此这里绝不把缺失或坏形状降级成 `null`，否则界面会把一个坏页
 * 显示成一批没有出生记录的人。
 */
function parseBirthRow(value: unknown, path: string): BirthRow | null {
  if (value === null) {
    return null;
  }
  const record = requireRecord(value, path);
  const sex = readString(record, 'sex', path);
  if (sex !== 'female' && sex !== 'male') {
    throw new ProjectionDecodeError(`${path}.sex must be "female" or "male", got ${describe(sex)}`);
  }
  const pillars = readTuple(record, 'pillars', path, 4).map((pillar, index) => {
    if (typeof pillar !== 'string' || pillar.length === 0) {
      throw new ProjectionDecodeError(
        `${path}.pillars[${index}] must be a non-empty string, got ${describe(pillar)}`,
      );
    }
    return pillar;
  }) as [string, string, string, string];
  const elementCounts = readTuple(record, 'element_counts', path, 5).map((count, index) => {
    if (typeof count !== 'number' || !Number.isSafeInteger(count) || count < 0) {
      throw new ProjectionDecodeError(
        `${path}.element_counts[${index}] must be a non-negative safe integer, got ${describe(count)}`,
      );
    }
    return count;
  }) as [number, number, number, number, number];
  const householdId = readInteger(record, 'household_id', path);
  if (householdId < 0) {
    throw new ProjectionDecodeError(
      `${path}.household_id must be a non-negative safe integer, got ${householdId}`,
    );
  }
  const householdSize = readInteger(record, 'household_size', path);
  if (householdSize < 0) {
    throw new ProjectionDecodeError(
      `${path}.household_size must be a non-negative safe integer, got ${householdSize}`,
    );
  }
  return {
    birth_day: readInteger(record, 'birth_day', path),
    birth_hour: readInteger(record, 'birth_hour', path),
    birth_minute: readInteger(record, 'birth_minute', path),
    sex,
    father_id: readNullableId(record, 'father_id', path),
    mother_id: readNullableId(record, 'mother_id', path),
    ancestral_virtue: readInteger(record, 'ancestral_virtue', path),
    pillars,
    element_counts: elementCounts,
    age_days: readInteger(record, 'age_days', path),
    age_years: readInteger(record, 'age_years', path),
    household_id: householdId,
    household_size: householdSize,
    household: parseHouseholdSummary(record['household'], `${path}.household`),
  };
}

/**
 * R24：出生户摘要只由 `BirthRecord` 派生，`null` 表示未立户/没有台账。
 *
 * 这里校验字段间的一致性，而不是把半截对象画出来：有存活成员就必须有推定户主
 * 与常见地点，`alive_count` 不能超过 `member_count`，户主年龄也不能缺失。
 */
function parseHouseholdSummary(value: unknown, path: string): HouseholdSummary | null {
  if (value === null) {
    return null;
  }
  const record = requireRecord(value, path);
  const memberCount = readInteger(record, 'member_count', path);
  const aliveCount = readInteger(record, 'alive_count', path);
  if (memberCount <= 0 || aliveCount < 0 || aliveCount > memberCount) {
    throw new ProjectionDecodeError(
      `${path} has impossible household counts: member_count=${memberCount}, alive_count=${aliveCount}`,
    );
  }
  const headId = readNullableId(record, 'head_id', path);
  const headName = readNullableString(record, 'head_name', path);
  const headAge = readNullableInteger(record, 'head_age_years', path);
  const locationId = readNullableId(record, 'current_location_id', path);
  const locationName = readNullableString(record, 'current_location_name', path);
  const headParts = [headId, headName, headAge].filter((part) => part !== null).length;
  if (headParts !== 0 && headParts !== 3) {
    throw new ProjectionDecodeError(`${path} has a partial head; head_id/head_name/head_age_years must agree`);
  }
  if ((locationId === null) !== (locationName === null)) {
    throw new ProjectionDecodeError(
      `${path} has a partial current location; current_location_id/current_location_name must agree`,
    );
  }
  if (aliveCount === 0 && headParts !== 0) {
    throw new ProjectionDecodeError(`${path} has no living member but still names a head`);
  }
  if (aliveCount > 0 && headParts !== 3) {
    throw new ProjectionDecodeError(`${path} has living members but no complete head`);
  }
  if (aliveCount > 0 && locationId === null) {
    throw new ProjectionDecodeError(`${path} has living members but no current location`);
  }
  return {
    head_id: headId,
    head_name: headName,
    head_age_years: headAge,
    member_count: memberCount,
    alive_count: aliveCount,
    current_location_id: locationId,
    current_location_name: locationName,
  };
}

function parseEventRow(value: unknown, path: string): EventRow {
  const row = requireRecord(value, path);
  return {
    sequence: readU64Text(row, 'sequence', path),
    tick: readU64Text(row, 'tick', path),
    kind: readString(row, 'kind', path),
    subject_id: readId(row, 'subject_id', path),
    // 事件发生地（JOB-0087）：写入时由内核记下，可能是一个地点也可能是一个区域。
    // 只校验「要么 null、要么非空 id」，**不在这里判定它是地点还是区域**——那要拿地理表查。
    place_id: readNullableId(row, 'place_id', path),
    place_name: readNullableString(row, 'place_name', path),
    // 不透明的展示文本（§5.3）：原样渲染，绝不切分或解析。
    summary: readString(row, 'summary', path),
  };
}

/**
 * u64 wire 字段必须已经是十进制字符串。这里的数字意味着
 * 发送方已丢失精度（或生成器变了），因此它被拒绝
 * 而不是被悄悄字符串化。
 */
function readU64Text(record: Record<string, unknown>, key: string, path: string): string {
  const raw = record[key];
  if (typeof raw !== 'string' || !/^\d+$/.test(raw)) {
    throw new ProjectionDecodeError(
      `${path}.${key} must be a u64 decimal string, got ${describe(raw)}`,
    );
  }
  return raw;
}

function readString(record: Record<string, unknown>, key: string, path: string): string {
  const raw = record[key];
  if (typeof raw !== 'string') {
    throw new ProjectionDecodeError(`${path}.${key} must be a string, got ${describe(raw)}`);
  }
  return raw;
}

/**
 * 实体 id 是固定 wire 格式的不透明文本（§5.3 的表）：32 字符
 * 小写十六进制用于世界，26 字符大写 base32 用于 being/location/
 * subject。它们只按非空文本校验并原样保留——id
 * 绝不被解析为数字，也绝不为展示而重新格式化。
 */
function readId(record: Record<string, unknown>, key: string, path: string): string {
  const raw = readString(record, key, path);
  if (raw.trim() === '') {
    throw new ProjectionDecodeError(`${path}.${key} must be a non-empty id, got an empty string`);
  }
  return raw;
}

/** 可空的实体 id：`null` 与「已省略」不是一回事，但只要求非空文本。 */
function readNullableId(
  record: Record<string, unknown>,
  key: string,
  path: string,
): string | null {
  const raw = readNullableString(record, key, path);
  if (raw === null) {
    return null;
  }
  if (raw.trim() === '') {
    throw new ProjectionDecodeError(`${path}.${key} must be a non-empty id or null`);
  }
  return raw;
}

/**
 * §5.3 规则 5/10：`next_cursor` 与 `projection_hash` 是没有
 * `skip_serializing_if` 的普通 `Option`，因此总是存在，为空时 `null`。缺少
 * 字段意味着更旧/手搓的发送方，这是契约不匹配
 * ——但 `projection_hash` 接受字符串，好让未来的指纹
 * （规则 10，本批中恒为 `null`）无需改动客户端。
 */
function readNullableString(
  record: Record<string, unknown>,
  key: string,
  path: string,
): string | null {
  if (!(key in record)) {
    throw new ProjectionDecodeError(
      `${path}.${key} must be present and null rather than omitted (contract §5.3 rule 5/10)`,
    );
  }
  const raw = record[key];
  if (raw === null) {
    return null;
  }
  if (typeof raw !== 'string') {
    throw new ProjectionDecodeError(
      `${path}.${key} must be a string or null, got ${describe(raw)}`,
    );
  }
  return raw;
}

function readFiniteNumber(record: Record<string, unknown>, key: string, path: string): number {
  const raw = record[key];
  if (typeof raw !== 'number' || !Number.isFinite(raw)) {
    throw new ProjectionDecodeError(`${path}.${key} must be a finite number, got ${describe(raw)}`);
  }
  return raw;
}

/**
 * 线缆上的整数字段（世界日、岁数、时分）必须已经是安全整数。
 *
 * 不用 `Math.trunc` 兜底：`1.5` 或 `2^53` 之外的数字意味着发送端已经
 * 丢精度，界面显示出来的年龄就不再是后端算出的那个年龄。
 */
function readInteger(record: Record<string, unknown>, key: string, path: string): number {
  const raw = readFiniteNumber(record, key, path);
  if (!Number.isSafeInteger(raw)) {
    throw new ProjectionDecodeError(`${path}.${key} must be a safe integer, got ${describe(raw)}`);
  }
  return raw;
}

/** 可空整数字段：必须显式出现；`null` 与省略不是一回事。 */
function readNullableInteger(
  record: Record<string, unknown>,
  key: string,
  path: string,
): number | null {
  if (!(key in record)) {
    throw new ProjectionDecodeError(`${path}.${key} must be present and null rather than omitted`);
  }
  if (record[key] === null) {
    return null;
  }
  return readInteger(record, key, path);
}

/** 读定长数组；长度不符视为坏页，而不是截断或补默认值。 */
function readTuple(
  record: Record<string, unknown>,
  key: string,
  path: string,
  length: number,
): unknown[] {
  const raw = record[key];
  if (!Array.isArray(raw) || raw.length !== length) {
    throw new ProjectionDecodeError(
      `${path}.${key} must be an array of ${length} items, got ${describe(raw)}`,
    );
  }
  return raw;
}

function readBoolean(record: Record<string, unknown>, key: string, path: string): boolean {
  const raw = record[key];
  if (typeof raw !== 'boolean') {
    throw new ProjectionDecodeError(`${path}.${key} must be a boolean, got ${describe(raw)}`);
  }
  return raw;
}

function asRecord(value: unknown): Record<string, unknown> | null {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    return null;
  }
  return value as Record<string, unknown>;
}

function requireRecord(value: unknown, what: string): Record<string, unknown> {
  const record = asRecord(value);
  if (record === null) {
    throw new ProjectionDecodeError(`${what} must be an object, got ${describe(value)}`);
  }
  return record;
}

/** 把意外值渲染成简短、安全的文本，供解码错误消息使用。 */
function describe(value: unknown): string {
  if (value === null) {
    return 'null';
  }
  if (Array.isArray(value)) {
    return 'array';
  }
  return typeof value;
}