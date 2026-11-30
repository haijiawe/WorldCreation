/**
 * 宿主命令 `world_state_view` 的传输接缝。
 *
 * 这一族读取权威的**当前状态**（地理 / 经济 /
 * 生态 / 文明），而不是折成视图的事实日志。由此有两个后果
 * 塑造了本文件：
 *
 * 1. 没有 `coverage` 字段。那一族会警告“日志可能
 *    不完整”；这一族读取的是模拟此刻持有的状态，
 *    因此没什么可限定的。
 * 2. Rust 侧的 body 是 `#[serde(untagged)]`，与
 *    `world_layer_view` 的 `LayerView` 完全一样。因此 `world_state_view` 在
 *    `view` 内不带判别符——信封的 `layer` 是唯一说明
 *    四种 body 中哪一种回来的东西，所以它在其他一切被读取之前
 *    先被检查。
 *
 * 两个 wire 细节是关键承重的：
 *
 * 1. `#[tauri::command(rename_all = "snake_case")]` 意味着 webview 必须发送
 *    `world_id` 而不是 `worldId`；camelCase 键会以*缺失*参数的形式到达。
 * 2. 生成的绑定把 `i64` 字段类型定为 `bigint`
 *    （`treasury: bigint`、`total_food_capacity_g: bigint`，…），但 Rust 发送的是
 *    裸 `i64`，而 serde 输出的是 JSON number。wire 这一侧的值
 *    是 `number`，不是 `bigint`——`bindings.ts` 在其
 *    `last_latency_ms` 的文件头里也承认了这一点。因此每个量都按
 *    `number | bigint` 处理，且绝不在算术中混用：`formatQuantity` 是
 *    唯一的交叉点，而它不做数学运算。
 */
import { invoke } from '@tauri-apps/api/core';

import { ErrorCode } from '@worldcreation/contracts';
import type {
  CivilizationView,
  EcologyView,
  EconomyView,
  GeographyView,
  MaterialView,
} from '@worldcreation/contracts';

import { createTauriClient } from '../projection/client';

/** 命令名，导出以便测试针对同一个常量断言。 */
export const STATE_VIEW_COMMAND = 'world_state_view';

/** 宿主接受的五层（对应 Rust 侧 `StateLayerKind::NAMES`），顺序与宿主一致。 */
export const STATE_LAYERS = [
  'geography',
  'economy',
  'ecology',
  'civilization',
  'material',
] as const;

export type StateLayer = (typeof STATE_LAYERS)[number];

/** 每层 body 类型的映射，用来把 layer 参数收紧到对应的 body。 */
export interface StateViewBody {
  geography: GeographyView;
  economy: EconomyView;
  ecology: EcologyView;
  civilization: CivilizationView;
  material: MaterialView;
}

/**
 * 一个已解码的应答。`layer` 是信封自身的值（untagged body 唯一的
 * 标签），`worldId` 是 wire 上的 snake_case `world_id`。
 */
export interface StateViewAnswer<L extends StateLayer = StateLayer> {
  layer: L;
  worldId: string;
  /** 当前 tick 的十进制字符串——保持为字符串，从不解析成数字。 */
  tick: string;
  /**
   * 版本戳（JOB-0122）：读这份视图时世界的 `meta.revision`，十进制字符串。
   *
   * 它与 `tick` 不是一回事：同一 tick 内也可能有多次提交，`revision` 是单调的提交
   * 序号。面板把它记下来，之后只比较同样便宜的版本戳读数，就知道手上这份数据有没有
   * 过期；不解析成 number，理由与 `tick` 一样（u64 会越过 2^53）。
   */
  revision: string;
  view: StateViewBody[L];
}

/**
 * 一次极便宜的「世界变没变」读数（JOB-0122）。
 *
 * 它只回答「revision 是多少」，不携带任何层数据——所以面板可以每几秒读一次，
 * 判断出确实变了之后才去重拉整层。
 */
export interface StateStamp {
  /** 这个世界就是面板正在看的那个世界（解码时核对过）。 */
  readonly worldId: string;
  /** 世界的 `meta.revision`，十进制字符串，与 `StateViewAnswer.revision` 同一表示法。 */
  readonly revision: string;
}

/** 可注入的 transport，每个命令一个方法（与其他面板形状相同）。 */
export interface StateViewClient {
  view<L extends StateLayer>(
    layer: L,
    options?: { worldId?: string },
  ): Promise<StateViewAnswer<L>>;
  /**
   * 可选的版本戳读数（JOB-0122）。
   *
   * 可选是有意的：没有推流通道，自动刷新要靠这条读数；但面板不要求每条传输都提供它。
   * 缺省表示「这条传输没有版本戳」，面板就不会轮询——绝不退化成「每次重拉整层」，
   * 那正是这条缺口要避免的代价。
   */
  stamp?(worldId: string): Promise<StateStamp>;
}

/** 中文页签标签；上报格式仍使用原标识符。 */
export const STATE_LAYER_LABELS: Record<StateLayer, string> = {
  geography: '地理',
  economy: '经济',
  ecology: '生态',
  civilization: '文明',
  material: '物质',
};

/**
 * 把跨线的数量（可能 number，也可能 bigint）变成玩家读的字面量。
 *
 * 只做 `String(value)`：number 与 bigint 都支持 `toString`，而且这里**不跨这个
 * 边界做算术**——`bigint + number` 会直接抛 TypeError。确实需要相加时，请调用方
 * 先逐个 `Number(...)` 并确认量级（克数上界 1e12，远小于 2^53）。
 */
export function formatQuantity(value: number | bigint): string {
  return String(value);
}

/** 宿主拒绝了该命令；携带稳定错误码和 `details.reason`。 */
export class StateViewError extends Error {
  readonly code: string | null;
  readonly reason: string | null;

  constructor(message: string, options: { readonly code?: string; readonly reason?: string } = {}) {
    super(message);
    this.name = 'StateViewError';
    this.code = options.code ?? null;
    this.reason = options.reason ?? null;
  }
}

/** 宿主有回答，但不是本应用编译时依赖的形状。 */
export class StateViewDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'StateViewDecodeError';
  }
}


/** 空 world_id 的宿主原文，客户端本地拒绝时复用它，两条路径给出同一段 reason。 */
const MISSING_WORLD_ID_REASON = 'missing world_id; the request must name the world to project';

function isStateLayer(value: unknown): value is StateLayer {
  return typeof value === 'string' && (STATE_LAYERS as readonly string[]).includes(value);
}

/**
 * 构造 snake_case 请求，拒绝空世界 id。
 *
 * 它刻意**不**回退到“当前世界”：宿主把
 * 空 `world_id` 当作 `INVALID_ARGUMENT`，面板也绝不能凭空捏造
 * 一个目标。在此失败可让失败与宿主自身的路径完全一致
 * （同错误码、同原因），同时省下一次往返。
 */
function buildStateViewRequest<L extends StateLayer>(
  layer: L,
  options: { readonly worldId?: string } | undefined,
): { readonly world_id: string; readonly layer: L } {
  const worldId = typeof options?.worldId === 'string' ? options.worldId.trim() : '';
  if (worldId.length === 0) {
    throw new StateViewError('读取世界状态视图需要 world_id：没有绑定世界时不要调用该命令。', {
      code: ErrorCode.InvalidArgument,
      reason: MISSING_WORLD_ID_REASON,
    });
  }
  if (!isStateLayer(layer)) {
    throw new StateViewError(
      `世界状态视图的 layer 必须是 ${STATE_LAYERS.join(' / ')} 之一，收到 ${describe(layer)}。`,
      { code: ErrorCode.InvalidArgument, reason: `unknown-layer: ${describe(layer)}` },
    );
  }
  // wire 上使用 snake_case：该命令用 `rename_all = "snake_case"`。
  return { world_id: worldId, layer };
}

/**
 * 真实客户端：`invoke` 只出现在此处，本功能中别无他处。
 *
 * `stamp` 走既有的 `projection_query` + `world_overview`，不新增宿主命令：
 * 那条投影读的是同一个活会话，封套自带 `revision`，而 `world_overview` 永远只有
 * 一行——所以「世界变没变」的代价是「一行投影」，不是「一整层」。这也是为什么前后端
 * 不需要为版本戳再开一条通道：现成的读数已经在契约里。
 */
export function createTauriStateViewClient(): StateViewClient {
  const projection = createTauriClient();
  return {
    async view<L extends StateLayer>(
      layer: L,
      options?: { worldId?: string },
    ): Promise<StateViewAnswer<L>> {
      const request = buildStateViewRequest(layer, options);
      const raw = await invoke<unknown>(STATE_VIEW_COMMAND, request);
      return decodeStateViewAnswer<L>(raw, request);
    },
    async stamp(worldId: string): Promise<StateStamp> {
      // `world_overview` 不接受 cursor，所以这里只带 limit:1；不带任何层参数。
      const page = await projection.queryWorldOverview({ worldId, limit: 1 });
      return { worldId: page.world_id, revision: page.revision };
    },
  };
}

export interface StubStateViewData {
  /**
   * 每层一个 body，原样返回（完整的 `{ layer, tick, view }` 应答
   * 也被接受，因此 fixture 可以钉住自己的 tick）。没有
   * fixture 的层则用下方自洽的空世界应答。
   */
  answers?: Partial<{ [L in StateLayer]: unknown }>;
  /** 注入的 transport 失败（按原样抛出），用于错误状态测试。 */
  error?: unknown;
  /** 记录面板实际发出的每个请求。 */
  onView?: (layer: StateLayer, worldId: string | undefined) => void;
  /**
   * 版本戳读数（JOB-0122）。给了它，桩传输才带 `stamp()`——自动刷新的测试靠它模拟
   * 「世界变没变」。缺省表示这条桩传输没有版本戳，面板便不会轮询。
   */
  stamp?: (worldId: string) => StateStamp | Promise<StateStamp>;
  /** 记录面板实际进行的每次 stamp 读取。 */
  onStamp?: (worldId: string) => void;
}

/**
 * 按层给出的空世界。是构造出来的，而不是盲目填零，因此它
 * 保持内部自洽：`money_supply` 为 `treasury + Σ purses`（0 + 0），
 * `stage_since_tick` 是十进制字符串，各项计数与其数组一致。
 *
 * 末尾那次断言是对生成物 `bigint` 谎言的唯一让步：`i64` 在那边写成 `bigint`，但 serde
 * 发的是 JSON number，所以下面这些 0 有意写成 `number`。把断言压在整份字面量的末尾，
 * 可以让这处不一致只出现在一个带注释的地方，而不是散落成一堆 `BigInt(0)`，再把解包
 * 的负担推给 UI。
 */
const EMPTY_STATE_VIEWS: Readonly<StateViewBody> = {
  geography: {
    regions: [],
    locations: [],
    cities: [],
    grid_columns: 0,
    grid_rows: 0,
    total_food_capacity_g: 0,
    total_food_stock_g: 0,
  },
  economy: {
    treasury: 0,
    money_supply: 0,
    purse_count: 0,
    purses: [],
    markets: [],
    total_grain_stock_g: 0,
    total_meal_stock_g: 0,
  },
  ecology: {
    species_count: 0,
    species: [],
    total_biomass_g: 0,
    biomass_by_trophic: [],
  },
  civilization: {
    stage: 'band',
    stage_since_tick: '0',
    stage_ordinal: 0,
    discovered: [],
    next_tech: null,
    population: 0,
  },
  // 空世界：没有实体就没有行，八个明细表与十三个总量一起归零，面板照这份数据画空态。
  material: {
    regions: [],
    locations: [],
    parcels: [],
    structures: [],
    fields: [],
    herds: [],
    deposits: [],
    vehicles: [],
    total_parcel_count: 0,
    total_parcel_area_bp: 0,
    total_structure_count: 0,
    total_built_structure_count: 0,
    total_field_count: 0,
    total_field_area_bp: 0,
    total_herd_count: 0,
    total_head_count: 0,
    total_deposit_count: 0,
    total_deposit_remaining_g: 0,
    total_deposit_mined_g: 0,
    total_vehicle_count: 0,
    total_vehicle_load_g: 0,
  },
} as unknown as Readonly<StateViewBody>;

function isEmptyWorldBody(layer: StateLayer): StateViewBody[StateLayer] {
  return EMPTY_STATE_VIEWS[layer];
}

/** 这个值是否是一份完整回答 fixture（`{ view, tick?, revision?, layer? }`）？ */
function asAnswerFixture(
  value: unknown,
): { view: unknown; tick: string | null; revision: string | null } | null {
  if (!isRecord(value) || !('view' in value)) {
    return null;
  }
  return {
    view: value.view,
    tick: typeof value.tick === 'string' ? value.tick : null,
    revision: typeof value.revision === 'string' ? value.revision : null,
  };
}

/**
 * 供测试与 story 使用的内存客户端。它像真实客户端一样校验请求
 * （因此忘记 `worldId` 的测试会看到面板会看到的同一失败），
 * 然后从 `answers` / 空世界应答，或抛出
 * `error`（原样抛出）。
 */
export function createStubStateViewClient(data: StubStateViewData = {}): StateViewClient {
  const client: StateViewClient = {
    async view<L extends StateLayer>(
      layer: L,
      options?: { worldId?: string },
    ): Promise<StateViewAnswer<L>> {
      const request = buildStateViewRequest(layer, options);
      data.onView?.(layer, options?.worldId);
      if (data.error !== undefined) {
        throw data.error;
      }
      const fixture = data.answers?.[layer];
      const answer = asAnswerFixture(fixture);
      const view = (answer === null ? fixture : answer.view) ?? isEmptyWorldBody(layer);
      // 缺省 fixture 用空世界；fixture 自己带 tick/revision 时尊重它，否则从 0 起。
      const tick = answer?.tick ?? '0';
      const revision = answer?.revision ?? '0';
      return {
        layer: request.layer,
        worldId: request.world_id,
        tick,
        revision,
        view: view as StateViewBody[L],
      };
    },
  };
  // 只有调用方显式给了版本戳读取口，桩传输才「有」版本戳：缺省时面板不轮询，
  // 老测试因此完全不受自动刷新影响。
  if (data.stamp !== undefined) {
    const readStamp = data.stamp;
    client.stamp = async (worldId: string): Promise<StateStamp> => {
      data.onStamp?.(worldId);
      return readStamp(worldId);
    };
  }
  return client;
}

/** body 字段在上报格式中必须呈现的样子。 */
type FieldSpec =
  | { readonly kind: 'string' }
  | { readonly kind: 'decimal' }
  | { readonly kind: 'count' }
  /** 有符号整数：i32 的基点均值可能为负，不能套「非负整数」那一条。 */
  | { readonly kind: 'integer' }
  | { readonly kind: 'quantity' }
  | { readonly kind: 'array' }
  | { readonly kind: 'nullable-object' };

/**
 * 按层给出的必需键。每一项都是宿主承诺的字段；缺失
 * 或类型不对意味着应用与宿主在契约上不一致，而这必须
 * 以解码错误的形式浮现，而不是变成一个默认的零。
 */
const REQUIRED_BODY_FIELDS: Record<StateLayer, ReadonlyArray<readonly [string, FieldSpec]>> = {
  geography: [
    ['regions', { kind: 'array' }],
    ['locations', { kind: 'array' }],
    ['cities', { kind: 'array' }],
    ['grid_columns', { kind: 'count' }],
    ['grid_rows', { kind: 'count' }],
    ['total_food_capacity_g', { kind: 'quantity' }],
    ['total_food_stock_g', { kind: 'quantity' }],
  ],
  economy: [
    ['treasury', { kind: 'quantity' }],
    ['money_supply', { kind: 'quantity' }],
    ['purse_count', { kind: 'count' }],
    ['purses', { kind: 'array' }],
    ['markets', { kind: 'array' }],
    ['total_grain_stock_g', { kind: 'quantity' }],
    ['total_meal_stock_g', { kind: 'quantity' }],
  ],
  ecology: [
    ['species_count', { kind: 'count' }],
    ['species', { kind: 'array' }],
    ['total_biomass_g', { kind: 'quantity' }],
    ['biomass_by_trophic', { kind: 'array' }],
  ],
  civilization: [
    ['stage', { kind: 'string' }],
    ['stage_since_tick', { kind: 'decimal' }],
    ['stage_ordinal', { kind: 'count' }],
    ['discovered', { kind: 'array' }],
    ['next_tech', { kind: 'nullable-object' }],
    ['population', { kind: 'count' }],
  ],
  // 物质层：八张明细表 + 十三项总量。少任何一项都说明前后端对不上，必须解码失败。
  // 地点行上的 structure_groups / field_groups / herd_groups 不列在这里：它们是行内字段，
  // 而这张表只查 body 顶层（见上方 FieldSpec 的注释）。行内字段缺席由面板自己区分
  // 「宿主没给」与「这一地点没有」，不在这一层伪装成 0 或空。
  material: [
    ['regions', { kind: 'array' }],
    ['locations', { kind: 'array' }],
    ['parcels', { kind: 'array' }],
    ['structures', { kind: 'array' }],
    ['fields', { kind: 'array' }],
    ['herds', { kind: 'array' }],
    ['deposits', { kind: 'array' }],
    ['vehicles', { kind: 'array' }],
    ['total_parcel_count', { kind: 'count' }],
    ['total_parcel_area_bp', { kind: 'quantity' }],
    ['total_structure_count', { kind: 'count' }],
    ['total_built_structure_count', { kind: 'count' }],
    ['total_field_count', { kind: 'count' }],
    ['total_field_area_bp', { kind: 'quantity' }],
    ['total_herd_count', { kind: 'count' }],
    ['total_head_count', { kind: 'count' }],
    ['total_deposit_count', { kind: 'count' }],
    ['total_deposit_remaining_g', { kind: 'quantity' }],
    ['total_deposit_mined_g', { kind: 'quantity' }],
    ['total_vehicle_count', { kind: 'count' }],
    ['total_vehicle_load_g', { kind: 'quantity' }],
  ],
};

/**
 * 按编译期契约校验原始宿主应答。
 *
 * 顺序很重要：信封的 `layer` 先被检查，因为 body 是
 * untagged——层次不对的 body 从其内容上无法分辨，因此
 * 不匹配的信封否则会像属于所选页签一样被渲染。
 * `expected` 是我们发出的请求，为同样目的回显。
 * reason.
 */
export function decodeStateViewAnswer<L extends StateLayer>(
  value: unknown,
  expected: { readonly world_id: string; readonly layer: L },
): StateViewAnswer<L> {
  // 1. 应答必须是对象。
  const record = requireRecord(value, STATE_VIEW_COMMAND);

  // 2. 信封的 layer 必须恰好是所请求的那个。
  const layer = readString(record, 'layer', STATE_VIEW_COMMAND);
  if (!isStateLayer(layer)) {
    throw new StateViewDecodeError(
      `host 返回的 layer 是 ${describe(layer)}，不是 ${STATE_LAYERS.join(' / ')} 之一。`,
    );
  }
  if (layer !== expected.layer) {
    throw new StateViewDecodeError(
      `host 返回的 layer 是 ${describe(layer)}，请求的是 ${describe(expected.layer)}。`,
    );
  }

  // 6. 世界 id 来自 snake_case wire 字段，且必须是我们要的世界。
  const worldId = readString(record, 'world_id', STATE_VIEW_COMMAND);
  if (worldId !== expected.world_id) {
    throw new StateViewDecodeError(
      `host 返回的 world_id 是 ${describe(worldId)}，请求的是 ${describe(expected.world_id)}。`,
    );
  }

  // 5. tick 是 `BigInt()` 能解析的十进制字符串。
  const tick = readDecimal(record.tick, 'tick', STATE_VIEW_COMMAND);

  // 5b. 版本戳（JOB-0122）：与 tick 同一表示法（十进制字符串）。它是封套的一部分，
  // 缺了就是与宿主契约不一致——不能默认成 0，否则面板会把「读不到版本」当成
  // 「世界还是第 0 版」，从此再也不刷新。
  const revision = readDecimal(record.revision, 'revision', STATE_VIEW_COMMAND);

  // 3. body 必须是对象。
  const view = requireRecord(record.view, `${STATE_VIEW_COMMAND}.view`);

  // 4. 逐层必需键，按上表检查。
  assertLayerBody(view, layer);

  // 物质层的行还要逐行核对（JOB-0119）：这一层的行会被界面拿去下钻，
  // 缺字段必须当场失败，不能让界面把「没读到」渲染成「没有」。
  if (layer === 'material') {
    assertMaterialRows(view);
  }

  // 层表正是让这次 cast 诚实的原因：此时 `layer` 已是
  // `expected.layer`（上面已检查），且 body 通过了该层的字段表。
  return {
    layer: layer as L,
    worldId,
    tick,
    revision,
    view: view as unknown as StateViewBody[L],
  };
}

function assertLayerBody(view: Record<string, unknown>, layer: StateLayer): void {
  const where = `${STATE_VIEW_COMMAND}.view(${layer})`;
  for (const [field, spec] of REQUIRED_BODY_FIELDS[layer]) {
    requireField(view, field, spec, where);
  }
}

/** 按字段表检查一个字段；body 顶层与行内共用这一条路径，错误信息才不会各说各话。 */
function requireField(
  record: Record<string, unknown>,
  field: string,
  spec: FieldSpec,
  where: string,
): void {
  const value = record[field];
  switch (spec.kind) {
    case 'string':
      readString(record, field, where);
      break;
    case 'decimal':
      readDecimal(value, field, where);
      break;
    case 'count':
      readCount(value, field, where);
      break;
    case 'integer':
      readInteger(value, field, where);
      break;
    case 'quantity':
      readQuantity(value, field, where);
      break;
    case 'array':
      readArray(value, field, where);
      break;
    case 'nullable-object':
      if (value !== null) {
        requireRecord(value, `${where}.${field}`);
      }
      break;
  }
}

/*
 * 物质层的行内校验（JOB-0119）。
 *
 * 为什么先做这一层：物质层是目前唯一把行拿去下钻的层——地点行的三个分组数组会被
 * 界面变成可展开的按钮，器物行的 entity_id 会被拿去查履历，器物行的 group_code 决定
 * 「展开这一组看得见谁」。这些字段缺一个，界面不会报错，而是安静地印出「这一组没有
 * 个体」「还没有器物」——那是一句关于世界的假话，比当场崩掉更糟。
 *
 * 其余四层的行内字段眼下没有下钻行为依赖它们，这一批只按契约核对 body 顶层；行内
 * 校验留到它们各自的下钻功能落地时再补，免得把范围扩到本 job 之外。
 *
 * 下面的字段表与 packages/contracts 生成的行类型逐字对应：契约一改，这里会先炸。
 */
type RowSpec = ReadonlyArray<readonly [string, FieldSpec]>;

/** 区域行与地点行共用的那十二项计数与数量。 */
const MATERIAL_TALLY_FIELDS: RowSpec = [
  ['parcel_count', { kind: 'count' }],
  ['parcel_area_bp', { kind: 'quantity' }],
  ['structure_count', { kind: 'count' }],
  ['built_structure_count', { kind: 'count' }],
  ['field_count', { kind: 'count' }],
  ['field_area_bp', { kind: 'quantity' }],
  ['herd_count', { kind: 'count' }],
  ['head_count', { kind: 'count' }],
  ['deposit_count', { kind: 'count' }],
  ['deposit_remaining_g', { kind: 'quantity' }],
  ['vehicle_count', { kind: 'count' }],
  ['vehicle_load_g', { kind: 'quantity' }],
];

const MATERIAL_REGION_ROW: RowSpec = [
  ['region', { kind: 'string' }],
  ['region_name', { kind: 'string' }],
  ['location_count', { kind: 'count' }],
  ...MATERIAL_TALLY_FIELDS,
];

const MATERIAL_LOCATION_ROW: RowSpec = [
  ['location', { kind: 'string' }],
  ['location_name', { kind: 'string' }],
  ['region', { kind: 'string' }],
  ['region_name', { kind: 'string' }],
  ...MATERIAL_TALLY_FIELDS,
  // 三个分组数组是「展开这一组」的入口，缺了就会被念成「这一地点没有建筑」。
  ['structure_groups', { kind: 'array' }],
  ['field_groups', { kind: 'array' }],
  ['herd_groups', { kind: 'array' }],
  // 逐件明细同样必须由宿主给出，否则器物块会把「没读到」说成「还没有」。
  ['entities', { kind: 'array' }],
];

const MATERIAL_PARCEL_ROW: RowSpec = [
  ['kind_code', { kind: 'count' }],
  ['kind', { kind: 'string' }],
  ['parcel_count', { kind: 'count' }],
  ['area_bp', { kind: 'quantity' }],
];

const MATERIAL_WORK_ROW: RowSpec = [
  ['work', { kind: 'count' }],
  ['code', { kind: 'string' }],
  ['name_zh', { kind: 'string' }],
  ['kind', { kind: 'string' }],
  ['structure_count', { kind: 'count' }],
  ['built_count', { kind: 'count' }],
  ['building_count', { kind: 'count' }],
];

const MATERIAL_CROP_ROW: RowSpec = [
  ['crop', { kind: 'count' }],
  ['code', { kind: 'string' }],
  ['name_zh', { kind: 'string' }],
  ['field_count', { kind: 'count' }],
  ['area_bp', { kind: 'quantity' }],
  // 平均成熟度是 i32 基点，可以是负数，所以用 integer 而不是 count。
  ['average_growth_bp', { kind: 'integer' }],
  ['harvests_total', { kind: 'count' }],
];

const MATERIAL_BREED_ROW: RowSpec = [
  ['breed', { kind: 'count' }],
  ['code', { kind: 'string' }],
  ['name_zh', { kind: 'string' }],
  ['herd_count', { kind: 'count' }],
  ['head_count', { kind: 'count' }],
  ['average_condition_bp', { kind: 'integer' }],
];

const MATERIAL_DEPOSIT_ROW: RowSpec = [
  ['good', { kind: 'count' }],
  ['code', { kind: 'string' }],
  ['name_zh', { kind: 'string' }],
  ['deposit_count', { kind: 'count' }],
  ['remaining_g', { kind: 'quantity' }],
  ['mined_g', { kind: 'quantity' }],
];

const MATERIAL_VEHICLE_ROW: RowSpec = [
  ['work', { kind: 'count' }],
  ['code', { kind: 'string' }],
  ['name_zh', { kind: 'string' }],
  ['vehicle_count', { kind: 'count' }],
  ['load_g', { kind: 'quantity' }],
  ['average_condition_bp', { kind: 'integer' }],
];

const MATERIAL_ENTITY_ROW: RowSpec = [
  ['entity_id', { kind: 'string' }],
  ['entity_kind', { kind: 'string' }],
  ['entity_kind_name', { kind: 'string' }],
  ['label', { kind: 'string' }],
  ['note', { kind: 'string' }],
  // 分组码是把分组行展开成个体的唯一依据；不是数字就没法比较，宁可当场失败。
  ['group_code', { kind: 'count' }],
];

/** 某一列数组里的元素还要逐行检查。 */
interface NestedRows {
  readonly field: string;
  readonly rows: RowSpec;
}

interface MaterialTableSpec {
  /** wire 上的表名，同时也是错误信息里的路径段。 */
  readonly table: string;
  readonly rows: RowSpec;
  readonly nested?: readonly NestedRows[];
}

const MATERIAL_TABLES: readonly MaterialTableSpec[] = [
  { table: 'regions', rows: MATERIAL_REGION_ROW },
  {
    table: 'locations',
    rows: MATERIAL_LOCATION_ROW,
    nested: [
      { field: 'structure_groups', rows: MATERIAL_WORK_ROW },
      { field: 'field_groups', rows: MATERIAL_CROP_ROW },
      { field: 'herd_groups', rows: MATERIAL_BREED_ROW },
      { field: 'entities', rows: MATERIAL_ENTITY_ROW },
    ],
  },
  { table: 'parcels', rows: MATERIAL_PARCEL_ROW },
  { table: 'structures', rows: MATERIAL_WORK_ROW },
  { table: 'fields', rows: MATERIAL_CROP_ROW },
  { table: 'herds', rows: MATERIAL_BREED_ROW },
  { table: 'deposits', rows: MATERIAL_DEPOSIT_ROW },
  { table: 'vehicles', rows: MATERIAL_VEHICLE_ROW },
];

/**
 * 物质层每一行都必须是完整的契约行。
 *
 * 空世界（八张表全空）天然通过：没有行就没有行内断言，这与「空」本身是合法状态一致。
 */
function assertMaterialRows(view: Record<string, unknown>): void {
  const base = `${STATE_VIEW_COMMAND}.view(material)`;
  for (const spec of MATERIAL_TABLES) {
    const rows = view[spec.table];
    if (!Array.isArray(rows)) {
      // body 那一层已经报过「应该是数组」，这里不再重复一句更难懂的话。
      continue;
    }
    rows.forEach((raw, index) => {
      const where = `${base}.${spec.table}[${index}]`;
      const row = requireRecord(raw, where);
      for (const [field, fieldSpec] of spec.rows) {
        requireField(row, field, fieldSpec, where);
      }
      for (const nested of spec.nested ?? []) {
        const list = row[nested.field];
        if (!Array.isArray(list)) {
          continue;
        }
        list.forEach((item, inner) => {
          const innerWhere = `${where}.${nested.field}[${inner}]`;
          const innerRow = requireRecord(item, innerWhere);
          for (const [field, fieldSpec] of nested.rows) {
            requireField(innerRow, field, fieldSpec, innerWhere);
          }
        });
      }
    });
  }
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function requireRecord(value: unknown, where: string): Record<string, unknown> {
  if (!isRecord(value)) {
    throw new StateViewDecodeError(`${where} 应该是对象，收到 ${describe(value)}。`);
  }
  return value;
}

function readString(record: Record<string, unknown>, field: string, where: string): string {
  const value = record[field];
  if (typeof value !== 'string') {
    throw new StateViewDecodeError(`${where}.${field} 应该是字符串，收到 ${describe(value)}。`);
  }
  return value;
}

/** 十进制上报字符串（u64）：只能是数字，且 `BigInt()` 必须能接受。 */
function readDecimal(value: unknown, field: string, where: string): string {
  if (typeof value !== 'string' || !/^[0-9]+$/.test(value)) {
    throw new StateViewDecodeError(
      `${where}.${field} 应该是十进制字符串，收到 ${describe(value)}。`,
    );
  }
  try {
    BigInt(value);
  } catch {
    throw new StateViewDecodeError(
      `${where}.${field} 不能被 BigInt() 解析，收到 ${describe(value)}。`,
    );
  }
  return value;
}

function readCount(value: unknown, field: string, where: string): number {
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < 0) {
    throw new StateViewDecodeError(
      `${where}.${field} 应该是非负整数，收到 ${describe(value)}。`,
    );
  }
  return value;
}

/**
 * 有符号整数（i32）：平均成熟度之类的基点均值可以是负数，所以不能套 readCount 那条非负规则。
 */
function readInteger(value: unknown, field: string, where: string): number {
  if (typeof value !== 'number' || !Number.isSafeInteger(value)) {
    throw new StateViewDecodeError(
      `${where}.${field} 应该是整数，收到 ${describe(value)}。`,
    );
  }
  return value;
}

/**
 * 一个量可能以 `number` 到达（serde 对 `i64` 实际发送的就是它），也可能
 * 以 `bigint` 到达（生成类型所声称的）。两者都接受并原样
 * 透传——不做归一化，因为在此转换会是本层不被允许做出的
 * 静默算术决定。
 */
function readQuantity(value: unknown, field: string, where: string): number | bigint {
  if (typeof value === 'bigint') {
    return value;
  }
  if (typeof value === 'number' && Number.isFinite(value)) {
    return value;
  }
  throw new StateViewDecodeError(
    `${where}.${field} 应该是数量（number 或 bigint），收到 ${describe(value)}。`,
  );
}

function readArray(value: unknown, field: string, where: string): readonly unknown[] {
  if (!Array.isArray(value)) {
    throw new StateViewDecodeError(`${where}.${field} 应该是数组，收到 ${describe(value)}。`);
  }
  return value;
}

function describe(value: unknown): string {
  if (value === null) return 'null';
  if (value === undefined) return 'undefined';
  if (typeof value === 'string') return JSON.stringify(value);
  if (typeof value === 'bigint') return `${value.toString()}n`;
  if (typeof value === 'object') return Array.isArray(value) ? 'array' : 'object';
  return String(value);
}
