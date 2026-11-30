/**
 * `AiStatus` 解码器是 UI 信任 sidecar 线上形状的唯一位置
 * （JOB-0005 §4.6）。这些测试一次钉住两件事：
 *
 * 1. 五条解码规则——u64 计数器保持十进制字符串，u32 计数是
 *    有界整数，三个 `Option` 是存在且为 null，而不是
 *    被省略，`mode` 是冻结那五个之一，未知的额外键
 *    被容忍（sidecar 可能以追加方式长出字段）。
 * 2. 排序后的精确字段集合，对照 §4.6 的表。它同时也是
 *    `ai/status.ts` 里手写接口的守卫：当 `m3-app-ai` 落地、
 *    `AiStatusDto` 被生成进 `packages/contracts` 后，把这个接口换成
 *    再导出，也不得改变本测试看到的内容。
 *
 * 一个坏形状必须抛出 `AiDecodeError`，绝不产生 `undefined` 然后
 * 被渲染成空白字段。
 */
import { describe, expect, it } from 'vitest';

import { AiDecodeError, isModelUnavailable, modeLabel, parseAiStatus } from './status';

/** 一份完整且符合契约形态的 payload。测试只覆盖其中一个字段。 */
const VALID = {
  enabled: true,
  mode: 'ready',
  queued: 3,
  in_flight: 1,
  proposals_accepted: '9007199254740993',
  proposals_rejected: '2',
  proposals_expired: '0',
  requests_dropped: '7',
  last_error: null,
  model_id: 'qwen2.5-7b-instruct',
  last_latency_ms: 412,
};

function withField(key: string, value: unknown): Record<string, unknown> {
  return { ...VALID, [key]: value };
}

function withoutField(key: string): Record<string, unknown> {
  const copy: Record<string, unknown> = { ...VALID };
  delete copy[key];
  return copy;
}

describe('parseAiStatus / frozen §4.6 shape', () => {
  it('decodes the wire payload verbatim, keeping u64 counters as decimal strings', () => {
    const status = parseAiStatus(VALID);

    expect(status).toEqual({
      enabled: true,
      mode: 'ready',
      queued: 3,
      in_flight: 1,
      proposals_accepted: '9007199254740993',
      proposals_rejected: '2',
      proposals_expired: '0',
      requests_dropped: '7',
      last_error: null,
      model_id: 'qwen2.5-7b-instruct',
      last_latency_ms: 412,
    });
    // 2^53 + 1 作为数字本来就已失真；它必须以文本存活。
    expect(status.proposals_accepted).toBe('9007199254740993');
    expect(typeof status.proposals_accepted).toBe('string');
  });

  it('decodes exactly the eleven §4.6 fields and nothing else', () => {
    expect(Object.keys(parseAiStatus(VALID)).sort()).toEqual(
      [
        'enabled',
        'in_flight',
        'last_error',
        'last_latency_ms',
        'mode',
        'model_id',
        'proposals_accepted',
        'proposals_expired',
        'proposals_rejected',
        'queued',
        'requests_dropped',
      ].sort(),
    );
  });

  it('tolerates an additive extra field instead of rejecting the status', () => {
    const status = parseAiStatus({ ...VALID, future_field: { nested: true } });

    expect(status.mode).toBe('ready');
    expect('future_field' in status).toBe(false);
  });

  it('rejects a u64 counter sent as a JSON number instead of a decimal string', () => {
    expect(() => parseAiStatus(withField('proposals_accepted', 5))).toThrow(AiDecodeError);
    expect(() => parseAiStatus(withField('proposals_accepted', 5))).toThrow(
      /proposals_accepted must be a u64 decimal string/,
    );
    // 每个 u64 字段同理，包括被丢弃的请求计数器。
    expect(() => parseAiStatus(withField('requests_dropped', 0))).toThrow(AiDecodeError);
    expect(() => parseAiStatus(withField('proposals_expired', '1.5'))).toThrow(AiDecodeError);
    expect(() => parseAiStatus(withField('proposals_rejected', '-1'))).toThrow(AiDecodeError);
  });

  it('rejects a missing required field rather than returning undefined', () => {
    expect(() => parseAiStatus(withoutField('queued'))).toThrow(AiDecodeError);
    expect(() => parseAiStatus(withoutField('proposals_rejected'))).toThrow(AiDecodeError);
    expect(() => parseAiStatus(withoutField('enabled'))).toThrow(AiDecodeError);
  });

  it('rejects an omitted Option: null is a value, a missing key is a contract mismatch', () => {
    expect(() => parseAiStatus(withoutField('model_id'))).toThrow(/must be present and null/);
    expect(() => parseAiStatus(withoutField('last_error'))).toThrow(/must be present and null/);
    expect(() => parseAiStatus(withoutField('last_latency_ms'))).toThrow(
      /must be present and null/,
    );
  });

  it('rejects a mode outside the five frozen strings', () => {
    expect(() => parseAiStatus(withField('mode', 'offline'))).toThrow(
      /mode must be one of disabled \| no_model \| ready \| degraded \| failing/,
    );
    expect(() => parseAiStatus(withField('mode', ''))).toThrow(AiDecodeError);
    expect(() => parseAiStatus(withField('mode', 3))).toThrow(AiDecodeError);
  });

  it('rejects u32 counts that are negative, fractional, or past the u32 ceiling', () => {
    expect(() => parseAiStatus(withField('queued', -1))).toThrow(/u32/);
    expect(() => parseAiStatus(withField('queued', 1.5))).toThrow(/u32/);
    expect(() => parseAiStatus(withField('in_flight', 4_294_967_296))).toThrow(/u32/);
    expect(() => parseAiStatus(withField('in_flight', '2'))).toThrow(/u32/);
    // 上限本身是合法的。
    expect(parseAiStatus(withField('in_flight', 4_294_967_295)).in_flight).toBe(4_294_967_295);
  });

  it('rejects malformed optional values instead of coercing them', () => {
    expect(() => parseAiStatus(withField('last_latency_ms', '412'))).toThrow(AiDecodeError);
    expect(() => parseAiStatus(withField('last_latency_ms', -5))).toThrow(AiDecodeError);
    expect(() => parseAiStatus(withField('model_id', 42))).toThrow(AiDecodeError);
    expect(() => parseAiStatus(withField('enabled', 'true'))).toThrow(AiDecodeError);
    expect(parseAiStatus(withField('model_id', null)).model_id).toBeNull();
  });

  it('rejects non-object payloads (null, array, string, undefined)', () => {
    expect(() => parseAiStatus(null)).toThrow(/must be an object/);
    expect(() => parseAiStatus([])).toThrow(/must be an object/);
    expect(() => parseAiStatus('ok')).toThrow(/must be an object/);
    expect(() => parseAiStatus(undefined)).toThrow(/must be an object/);
  });
});

describe('AI mode helpers', () => {
  it('treats only no_model / degraded / failing as "model unavailable"', () => {
    expect(isModelUnavailable('no_model')).toBe(true);
    expect(isModelUnavailable('degraded')).toBe(true);
    expect(isModelUnavailable('failing')).toBe(true);
    // 被用户关掉不是模型故障，ready 就是 ready。
    expect(isModelUnavailable('disabled')).toBe(false);
    expect(isModelUnavailable('ready')).toBe(false);
  });

  it('labels every mode with distinct, non-empty copy', () => {
    const labels = (['disabled', 'no_model', 'ready', 'degraded', 'failing'] as const).map(
      (mode) => modeLabel(mode),
    );

    expect(labels.every((label) => label.length > 0)).toBe(true);
    expect(new Set(labels).size).toBe(labels.length);
    expect(modeLabel('degraded')).toContain('降级');
  });
});