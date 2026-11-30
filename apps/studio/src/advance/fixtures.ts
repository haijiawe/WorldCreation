/**
 * advance 测试用的夹具。
 *
 * 这里的每份报告都是宿主确实能产出的，所以测试是在真实的数据形状上演练解码器，
 * 而不是在方便的形状上。世界 id 与哈希都是长度正确的小写十六进制，
 * 因为解码器会校验这一点；一条哈希过短的夹具会因为错误的原因失败，
 * 并掩盖它本该支持的断言。
 */
import type { AdvanceReport } from './client';

/** A 32-digit lowercase hex world id, the shape `WorldId::to_hex()` prints. */
export const ADVANCE_WORLD_ID = '5b000000000000000000000000000000';

/**
 * 一个 64 位小写十六进制的状态哈希。
 *
 * 不是任何世界的真实哈希：测试从不重算它，只检查一个宿主可能发出过的值
 * 能通过解码，以及两次不同的 advance 可以区分开。
 */
export const ADVANCE_STATE_HASH =
  '24a1e3ff0c5d4b7a9e8f6d2c1b0a9584f3e2d1c0b9a8776655443322110ffeaa';

/** 一次完整的 100 tick 推进：快机器给出的响应形态。 */
export function advanceReport(overrides: Partial<AdvanceReport> = {}): AdvanceReport {
  return {
    world_id: ADVANCE_WORLD_ID,
    from_tick: '0',
    to_tick: '100',
    events: 137,
    elapsed_ms: 412,
    state_hash: ADVANCE_STATE_HASH,
    ...overrides,
  };
}

/*单 tick 的 advance 是什么样：一次点击、一个 tick、少量事件。 */
export function advanceReportOneTick(): AdvanceReport {
  return advanceReport({ from_tick: '41', to_tick: '42', events: 3, elapsed_ms: 9 });
}

/**
 * 停在宿主截止期限上的 advance：请求 100 tick，提交 61。
 *
 * 这是成功而非失败 —— 已提交的 tick 都被保存了 —— 所以面板必须为它准备
 * 一段既不是“完成”也不是“失败”的叙述。
 */
export function advanceReportPartial(): AdvanceReport {
  return advanceReport({ from_tick: '100', to_tick: '161', events: 88, elapsed_ms: 20_004 });
}

/** 从另一个起始 tick 发起的后续推进，哈希也与前者不同。 */
export function advanceReportLater(): AdvanceReport {
  return advanceReport({
    from_tick: '100',
    to_tick: '200',
    events: 210,
    elapsed_ms: 388,
    state_hash: 'feeddccbbaa9988776655443322110000112233445566778899aabbccddeeff0',
  });
}
