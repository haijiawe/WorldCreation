/**
 * AI sidecar 面板唯一的传输接缝（JOB-0005 §4.6/§4.7）。
 *
 * 与 `projection/client.ts` 一样，UI 在这个文件之外从不调用 `invoke`：
 * `AiPanel` 收到的是一个 `AiStatusClient`，因此测试注入桩，面板
 * 永远不需要 Tauri 桥。这两条命令是 §4.6 冻结的那两条——
 * 这里没有任何东西能写世界状态，这正是
 * `ui-world-state-writes` 边界规则所要求的：
 *
 *   invoke('ai_status')
 *     -> AiStatusDto        （sidecar 的只读状态）
 *
 *   invoke('set_ai_enabled', { enabled })
 *     -> AiStatusDto        （开关应用*之后*的状态）
 *
 * 两者返回同一个 DTO，且都由 `parseAiStatus` 解码，因此一次开关
 * 不可能经由比状态读取更宽松的路径回来。
 *
 * 线上形状本身声明在 `ai/status.ts`（并带有指向生成的 `AiStatusDto` 的
 * 迁移说明）；本文件只搬运字节，并强制调用方
 * 无法发送不是布尔值的东西。
 */
import { invoke } from '@tauri-apps/api/core';

import { parseAiStatus, type AiStatus } from './status';

/** 状态命令（§4.6）。只读：它从不改变世界状态。 */
export const AI_STATUS_COMMAND = 'ai_status';

/** * 本面板唯一可以调用的、近似变更型的命令：它翻转一个设置，不是翻转世界。 */
export const SET_AI_ENABLED_COMMAND = 'set_ai_enabled';

/**
 * AI 面板的注入接缝。
 *
 * 两个方法，都返回同一个冻结的 DTO：这里刻意没有
 * `enable()`/`disable()` 一对（线上只有一个布尔参数），也没有
 * “proposals”方法（DTO 携带的是计数器而不是列表——拒绝行来自哪里
 * 见 `ai/rejections.ts`）。
 */
export interface AiStatusClient {
  /** 当前 sidecar 状态；一次纯读取。 */
  status(): Promise<AiStatus>;
  /** * 翻转 AI 开关；以后端实际应用的状态兑现。 */
  setEnabled(enabled: boolean): Promise<AiStatus>;
}

/** * 生产客户端：每条命令一个薄薄的 `invoke`，解码并做类型守卫。 */
export function createTauriAiClient(): AiStatusClient {
  return {
    async status() {
      const raw = await invoke<unknown>(AI_STATUS_COMMAND);
      return parseAiStatus(raw);
    },
    async setEnabled(enabled: boolean) {
      // 该命令只接受恰好一个布尔参数（§4.6）。在此处拒绝
      // 非布尔值，可避免将来某次重构丢掉类型后，一个真值字符串
      // 被 Tauri 序列化器当作 `true` 发出去。
      if (typeof enabled !== 'boolean') {
        throw new TypeError(`set_ai_enabled expects a boolean, got ${typeof enabled}`);
      }
      const raw = await invoke<unknown>(SET_AI_ENABLED_COMMAND, { enabled });
      return parseAiStatus(raw);
    },
  };
}

/**
 * 仅供测试/开发使用的客户端，基于固定状态。从不持久化，从不是权威。
 *
 * `onSetEnabled` 默认翻转基础状态上的 `enabled`，这对
 * 面板的正常路径已经够用；关心实际应用状态（或关心一次拒绝）的测试
 * 会传入自己的函数。
 */
export function createMockAiClient(
  base: AiStatus,
  overrides: {
    readonly onStatus?: () => Promise<AiStatus> | AiStatus;
    readonly onSetEnabled?: (enabled: boolean) => Promise<AiStatus> | AiStatus;
  } = {},
): AiStatusClient {
  return {
    async status() {
      return overrides.onStatus === undefined ? base : await overrides.onStatus();
    },
    async setEnabled(enabled) {
      if (overrides.onSetEnabled !== undefined) {
        return await overrides.onSetEnabled(enabled);
      }
      return { ...base, enabled };
    },
  };
}