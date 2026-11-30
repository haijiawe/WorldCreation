/**
 * 宿主命令 `world_layer_view` 的传输接缝。
 *
 * 宿主每次调用只回一个读模型：信封携带
 * 图层名、世界 id、tick 与覆盖率信号，而 `view` 是
 * 裸的正文（Rust 侧标了 `#[serde(untagged)]`），因此信封里的
 * `layer` 才是告诉我们六种正文类型中哪一种回来的依据。
 *
 * 线上契约里有两个细节是承重的：
 *
 * 1. 该命令声明为 `#[tauri::command(rename_all = "snake_case")]`
 *    （apps/studio/src-tauri/src/lib.rs），因此 webview 必须发送 `world_id`，
 *    而不是 `worldId`；camelCase 的键会悄悄变成缺失参数，
 *    宿主对图层回以 INVALID_ARGUMENT / `unknown-layer`。
 * 2. `coverage` 被提升到信封上，但正文又携带了同一个值
 *    又一次。我们读信封里那份（文档说明两者一致）并校验
 *    每一个计数，使下游的判定算术永远见不到 NaN。
 */
import { invoke } from '@tauri-apps/api/core';

import type { Coverage, KindCoverage, LayerView, WorldLayerViewDto } from '@worldcreation/contracts';

/** 命令名，导出以便测试针对同一个常量断言。 */
export const LAYER_VIEW_COMMAND = 'world_layer_view';

/**
 * 宿主接受的六个图层名（Rust 侧的 `LayerKind::NAMES`）。
 *
 * `culture` 是 JOB-0086 追加的第六层，且只能追加在末尾：Rust 侧 `layer_view.rs`
 * 的注释写明新层必须 append 而不是插队，界面这边的顺序跟着走，玩家不会因为一次
 * 升级发现原来的 tab 换了位置。
 */
export const LAYER_NAMES = [
  'politics',
  'military',
  'exploration',
  'stage',
  'industry',
  'culture',
] as const;

export type LayerName = (typeof LAYER_NAMES)[number];

export interface LayerViewOptions {
  /** 32 位小写十六进制世界 id。 */
  readonly worldId: string;
  readonly layer: LayerName;
}

/**
 * 每条命令一个方法，可作为 prop 注入——与其他
 * 面板用的是同一种形状（`CardsClient`、`DiagnosticsClient`、……）。
 */
export interface LayerViewClient {
  layerView(options: LayerViewOptions): Promise<WorldLayerViewDto>;
}

/** 请求在到达宿主之前就已不可用。 */
export class LayerViewRequestError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'LayerViewRequestError';
  }
}

/** * 宿主应答了，但不是本应用编译所依据的那种形状。 */
export class LayerViewDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'LayerViewDecodeError';
  }
}

interface LayerViewWireRequest {
  readonly [key: string]: unknown;
  readonly world_id: string;
  readonly layer: LayerName;
}

export function requireWorldId(value: string | null | undefined): string {
  const trimmed = typeof value === 'string' ? value.trim() : '';
  if (trimmed.length === 0) {
    throw new LayerViewRequestError(
      '读取分层视图需要 world_id：当前没有绑定世界时不要调用该命令（host 会把空字符串当作 \"unknown world\" 拒绝）。',
    );
  }
  return trimmed;
}

function isLayerName(value: unknown): value is LayerName {
  return typeof value === 'string' && (LAYER_NAMES as readonly string[]).includes(value);
}

function buildLayerViewRequest(options: LayerViewOptions): LayerViewWireRequest {
  const worldId = requireWorldId(options.worldId);
  if (!isLayerName(options.layer)) {
    throw new LayerViewRequestError(
      `分层视图的 layer 必须是 ${LAYER_NAMES.join(' / ')} 之一，收到 ${describe(options.layer)}。`,
    );
  }
  // 线上是 snake_case：该命令使用 `rename_all = "snake_case"`。
  return { world_id: worldId, layer: options.layer };
}

/** * 真正的客户端：`invoke` 就在这里，在这个特性里别处都没有。 */
export function createTauriLayerViewClient(): LayerViewClient {
  return {
    async layerView(options) {
      const request = buildLayerViewRequest(options);
      const raw = await invoke<unknown>(LAYER_VIEW_COMMAND, request);
      return decodeLayerView(raw, request);
    },
  };
}

export interface StubLayerViewData {
  /** * 设置后，任何请求其他世界 id 的调用都会响亮失败，而不是放行。 */
  readonly worldId?: string;
  /** * 每个图层一份 fixture；缺 fixture 是测试 bug，不是空图层。 */
  readonly views?: Partial<Readonly<Record<LayerName, WorldLayerViewDto>>>;
  /** * 注入的传输失败（原样抛出），供错误状态测试使用。 */
  readonly error?: unknown;
}

/**
 * 供测试与 story 使用的内存客户端：它像真客户端一样校验请求，
 * 然后从 fixture 作答（或抛出注入的错误）。
 */
export function createStubLayerViewClient(data: StubLayerViewData = {}): LayerViewClient {
  return {
    async layerView(options) {
      const request = buildLayerViewRequest(options);
      if (data.error !== undefined) {
        throw data.error;
      }
      if (data.worldId !== undefined && request.world_id !== data.worldId) {
        throw new LayerViewDecodeError(
          `stub 只绑定了世界 ${data.worldId}，却被要求读 ${request.world_id}。`,
        );
      }
      const fixture = data.views?.[request.layer];
      if (fixture === undefined) {
        throw new Error(`createStubLayerViewClient: 没有 ${request.layer} 层的 fixture。`);
      }
      return fixture;
    },
  };
}

/**
 * 按编译后的契约校验一份原始宿主应答。
 *
 * `expected` 是我们发出的请求：信封必须把它回显回来，否则
 * 一份属于别的世界/图层的过期应答就会被渲染成
 * 好像它属于当前选中的标签页。
 */
export function decodeLayerView(
  value: unknown,
  expected: { readonly world_id: string; readonly layer: LayerName },
): WorldLayerViewDto {
  const record = requireRecord(value, 'world_layer_view');
  const layer = readString(record, 'layer', 'world_layer_view');
  if (layer !== expected.layer) {
    throw new LayerViewDecodeError(
      `host 返回的 layer 是 ${describe(layer)}，请求的是 ${describe(expected.layer)}。`,
    );
  }
  const worldId = readString(record, 'world_id', 'world_layer_view');
  if (worldId !== expected.world_id) {
    throw new LayerViewDecodeError(
      `host 返回的 world_id 是 ${describe(worldId)}，请求的是 ${describe(expected.world_id)}。`,
    );
  }
  const coverage = decodeCoverage(record.coverage);
  // 线上不带标签：没有标签要检查，由 envelope 的 `layer` 选择
  // 成员。我们原样保留记录，并让下面挑剔的解码器
  // 已经审查过 envelope；每个层组件只读取自己的字段。
  const view = requireRecord(record.view, 'world_layer_view.view') as unknown as LayerView;
  return {
    layer,
    world_id: worldId,
    tick: readString(record, 'tick', 'world_layer_view'),
    coverage,
    view,
  };
}

export function decodeCoverage(value: unknown): Coverage {
  const record = requireRecord(value, 'coverage');
  return {
    events_in_log: readCount(record, 'events_in_log', 'coverage'),
    events_committed: readCount(record, 'events_committed', 'coverage'),
    pruned_events: readCount(record, 'pruned_events', 'coverage'),
    interior_gaps: readCount(record, 'interior_gaps', 'coverage'),
    first_sequence: readNullableCount(record, 'first_sequence', 'coverage'),
    last_sequence: readNullableCount(record, 'last_sequence', 'coverage'),
    facts_matched: readCount(record, 'facts_matched', 'coverage'),
    facts_decoded: readCount(record, 'facts_decoded', 'coverage'),
    undecodable_facts: readCount(record, 'undecodable_facts', 'coverage'),
    kinds: readArray(record, 'kinds', 'coverage').map(decodeKindCoverage),
  };
}

function decodeKindCoverage(value: unknown): KindCoverage {
  const record = requireRecord(value, 'coverage.kinds[]');
  return {
    kind: readString(record, 'kind', 'coverage.kinds[]'),
    retention: readString(record, 'retention', 'coverage.kinds[]'),
    seen: readCount(record, 'seen', 'coverage.kinds[]'),
    decoded: readCount(record, 'decoded', 'coverage.kinds[]'),
  };
}

function requireRecord(value: unknown, where: string): Record<string, unknown> {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    throw new LayerViewDecodeError(`${where} 应该是对象，收到 ${describe(value)}。`);
  }
  return value as Record<string, unknown>;
}

function readString(record: Record<string, unknown>, field: string, where: string): string {
  const value = record[field];
  if (typeof value !== 'string') {
    throw new LayerViewDecodeError(`${where}.${field} 应该是字符串，收到 ${describe(value)}。`);
  }
  return value;
}

function readCount(record: Record<string, unknown>, field: string, where: string): number {
  const value = record[field];
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < 0) {
    throw new LayerViewDecodeError(
      `${where}.${field} 应该是非负整数，收到 ${describe(value)}。`,
    );
  }
  return value;
}

function readNullableCount(
  record: Record<string, unknown>,
  field: string,
  where: string,
): number | null {
  if (record[field] === null) {
    return null;
  }
  return readCount(record, field, where);
}

function readArray(
  record: Record<string, unknown>,
  field: string,
  where: string,
): readonly unknown[] {
  const value = record[field];
  if (!Array.isArray(value)) {
    throw new LayerViewDecodeError(`${where}.${field} 应该是数组，收到 ${describe(value)}。`);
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
