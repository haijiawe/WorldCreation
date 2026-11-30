/**
 * AI sidecar 的面板局部状态（JOB-0005 §4.7）。
 *
 * 重要：这个 hook 不是世界状态 store，AI 面板也不是
 * 世界写入路径。它只持有恰好一个解码后的 `AiStatus`，外加
 * 面板的 UI 状态；它能请求的唯一变更就是冻结的 `set_ai_enabled`
 * 布尔值，而它的权威答案就是后端返回的结果
 * （绝不是乐观值）。
 *
 * 五个状态，与世界面板一致（`docs/07` §3）：
 *
 *   loading      首个 `ai_status` 仍在等待
 *   empty        状态已到，AI 处于关闭（enabled === false）
 *   ready        状态已到且 AI 已开——即使模型处于
 *                 不可用状态，此时面板再加上那条明确的
 *                 degradation banner ON TOP of ready (§4.7: "不是第六态")
 *   error        状态调用失败，且错误不是 BACKPRESSURE
 *   backpressure  状态调用以 BACKPRESSURE 失败
 *
 * 开关采用带回滚的乐观更新，一次失败的切换不会把
 * 面板推进 `error`：最后已知状态仍留在屏幕上（它仍然为真），
 * 按钮回滚，失败码就地显示。一次失败的切换
 * 绝不能刷白本面板，也不能碰其余三个面板。
 */
import { useCallback, useEffect, useRef, useState } from 'react';

import type { AiStatusClient } from './client';
import { explainAiError, type AiFailure } from './errors';
import type { AiStatus } from './status';

export type AiPanelState =
  | { readonly status: 'loading' }
  | { readonly status: 'empty'; readonly ai: AiStatus }
  | { readonly status: 'ready'; readonly ai: AiStatus }
  | { readonly status: 'error'; readonly failure: AiFailure }
  | { readonly status: 'backpressure'; readonly failure: AiFailure };

export interface AiPanelController {
  readonly state: AiPanelState;
  /**
   * 用户在 `set_ai_enabled` 尚未返回时刚刚请求的开关值。
   * `null` 表示“没有乐观值”；面板渲染
   * `pendingEnabled ?? ai.enabled`，因此失败的切换可以通过清空它来
   * 回滚，而不必为乐观状态编造一个假的 `mode`。
   */
  readonly pendingEnabled: boolean | null;
  readonly isToggling: boolean;
  /** 失败的切换，已做过说明；上一次切换成功时为 `null`。 */
  readonly toggleFailure: AiFailure | null;
  /** * 从头重读 `ai_status`。 */
  readonly reload: () => void;
  /** * 翻转 AI 开关；除非面板正显示已加载的状态，否则不做任何事。 */
  readonly toggle: () => void;
}

/**
 * 读取 sidecar 状态并持有乐观开关。
 *
 * `client` 是挂载 effect 身份的一部分：注入的新客户端（例如测试
 * 换掉桩）会重新读取，而不是沿用先前的状态。
 */
export function useAiPanel({ client }: { readonly client: AiStatusClient }): AiPanelController {
  const [state, setState] = useState<AiPanelState>({ status: 'loading' });
  const stateRef = useRef<AiPanelState>({ status: 'loading' });
  const [pendingEnabled, setPendingEnabled] = useState<boolean | null>(null);
  const [isToggling, setIsToggling] = useState(false);
  const [toggleFailure, setToggleFailure] = useState<AiFailure | null>(null);
  /** 单调令牌：只有仍是最新的状态响应才会被应用。 */
  const statusTokenRef = useRef(0);
  const togglingRef = useRef(false);

  const commit = useCallback((next: AiPanelState) => {
    stateRef.current = next;
    setState(next);
  }, []);

  const run = useCallback(async (): Promise<void> => {
    const token = statusTokenRef.current + 1;
    statusTokenRef.current = token;
    commit({ status: 'loading' });

    let ai: AiStatus;
    try {
      ai = await client.status();
    } catch (error: unknown) {
      if (statusTokenRef.current !== token) {
        return;
      }
      const failure = explainAiError(error);
      commit(
        failure.kind === 'backpressure'
          ? { status: 'backpressure', failure }
          : { status: 'error', failure },
      );
      return;
    }

    if (statusTokenRef.current !== token) {
      return;
    }
    commit(classify(ai));
  }, [client, commit]);

  useEffect(() => {
    void run();
    return () => {
      // 作废任何在途读取，使已卸载的面板绝不提交。
      statusTokenRef.current += 1;
    };
  }, [run]);

  const reload = useCallback(() => {
    void run();
  }, [run]);

  const toggle = useCallback(() => {
    const current = stateRef.current;
    if (current.status !== 'ready' && current.status !== 'empty') {
      return;
    }
    if (togglingRef.current) {
      return;
    }

    const next = !current.ai.enabled;
    togglingRef.current = true;
    setPendingEnabled(next);
    setToggleFailure(null);
    setIsToggling(true);

    void (async () => {
      try {
        const ai = await client.setEnabled(next);
        // 后端的答案是权威的：它可能反映一个恢复过来的
        // 提供方、一个加载失败的模型，或一个被夹紧的开关。
        commit(classify(ai));
      } catch (error: unknown) {
        // 回滚：丢掉 `pendingEnabled` 即恢复最后已知状态，
        // 它仍然是真相。面板留在 ready/empty。
        setToggleFailure(explainAiError(error));
      } finally {
        togglingRef.current = false;
        setPendingEnabled(null);
        setIsToggling(false);
      }
    })();
  }, [client, commit]);

  return { state, pendingEnabled, isToggling, toggleFailure, reload, toggle };
}

/** * 纯函数：已启用的 sidecar 为 ready；已禁用的为空状态。 */
export function classify(ai: AiStatus): AiPanelState {
  return ai.enabled ? { status: 'ready', ai } : { status: 'empty', ai };
}