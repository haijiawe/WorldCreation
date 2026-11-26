/**
 * Transport seam for the host command `world_layer_view`.
 *
 * The host answers with one read model per call: the envelope carries the
 * layer name, the world id, the tick and the coverage signal, and `view` is
 * the bare body (`#[serde(untagged)]` on the Rust side), so the envelope's
 * `layer` is what tells us which of the six body types came back.
 *
 * Two details of the wire contract are load-bearing:
 *
 * 1. The command is declared `#[tauri::command(rename_all = "snake_case")]`
 *    (apps/studio/src-tauri/src/lib.rs), so the webview must send `world_id`,
 *    not `worldId`; a camelCase key silently arrives as a missing argument and
 *    the host answers INVALID_ARGUMENT / `unknown-layer` for the layer.
 * 2. `coverage` is hoisted to the envelope, but the body carries the same value
 *    again. We read the envelope copy (documented as identical) and validate
 *    every count, so the verdict arithmetic downstream can never see NaN.
 */
import { invoke } from '@tauri-apps/api/core';

import type { Coverage, KindCoverage, LayerView, WorldLayerViewDto } from '@worldcreation/contracts';

/** Command name, exported so tests assert against one constant. */
export const LAYER_VIEW_COMMAND = 'world_layer_view';

/**
 * The six layer names the host accepts (`LayerKind::NAMES` on the Rust side).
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
  /** 32 lowercase hex world id. */
  readonly worldId: string;
  readonly layer: LayerName;
}

/**
 * One method per command, injectable as a prop — the same shape the other
 * panels use (`CardsClient`, `DiagnosticsClient`, ...).
 */
export interface LayerViewClient {
  layerView(options: LayerViewOptions): Promise<WorldLayerViewDto>;
}

/** The request was unusable before it ever reached the host. */
export class LayerViewRequestError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'LayerViewRequestError';
  }
}

/** The host answered, but not with the shape this app compiles against. */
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
  // snake_case on the wire: the command uses `rename_all = "snake_case"`.
  return { world_id: worldId, layer: options.layer };
}

/** The real client: `invoke` lives here and nowhere else in this feature. */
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
  /** When set, any request for another world id fails loudly instead of passing. */
  readonly worldId?: string;
  /** One fixture per layer; a missing fixture is a test bug, not an empty layer. */
  readonly views?: Partial<Readonly<Record<LayerName, WorldLayerViewDto>>>;
  /** Injected transport failure (thrown as-is), for the error-state tests. */
  readonly error?: unknown;
}

/**
 * In-memory client for tests and stories: it validates the request exactly like
 * the real client, then answers from fixtures (or throws the injected error).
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
 * Validates a raw host answer against the compiled contract.
 *
 * `expected` is the request we sent: the envelope must echo it back, otherwise
 * a stale answer for another world/layer would be rendered as if it belonged to
 * the selected tab.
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
  // Untagged on the wire: no tag to check, the envelope's `layer` selects the
  // member. We keep the record as-is and let the picky decoders below have
  // already vetted the envelope; each layer component reads only its own fields.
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
