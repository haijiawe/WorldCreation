/**
 * Panel-local state for the AI sidecar (JOB-0005 §4.7).
 *
 * IMPORTANT: this hook is NOT a world-state store, and the AI panel is not a
 * world-write path. It holds exactly one decoded `AiStatus` plus the UI status of
 * the panel; the only mutation it can request is the frozen `set_ai_enabled`
 * boolean, and the authoritative answer to that is whatever the backend returns
 * (never the optimistic value).
 *
 * Five states, the same set as the world panels (`docs/07` §3):
 *
 *   loading       first `ai_status` pending
 *   empty         the status arrived and AI is switched OFF (enabled === false)
 *   ready         the status arrived and AI is on — even when the model is
 *                 unavailable, in which case the panel adds the explicit
 *                 degradation banner ON TOP of ready (§4.7: "不是第六态")
 *   error         the status call failed with anything but BACKPRESSURE
 *   backpressure  the status call failed with BACKPRESSURE
 *
 * The toggle is optimistic with rollback, and a failed toggle does NOT move the
 * panel into `error`: the last known status stays on screen (it is still true),
 * the button rolls back, and the failure code is shown inline. A failed switch
 * must never blank the panel or touch the other three panels.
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
   * The switch value the user just asked for, while `set_ai_enabled` is in
   * flight. `null` means "no optimistic value"; the panel renders
   * `pendingEnabled ?? ai.enabled` so a failed toggle can roll back by clearing
   * it, without inventing a fake `mode` for the optimistic state.
   */
  readonly pendingEnabled: boolean | null;
  readonly isToggling: boolean;
  /** The failed switch, already explained; `null` when the last toggle worked. */
  readonly toggleFailure: AiFailure | null;
  /** Re-read `ai_status` from scratch. */
  readonly reload: () => void;
  /** Flip the AI switch; no-op unless the panel is showing a loaded status. */
  readonly toggle: () => void;
}

/**
 * Reads the sidecar status and owns the optimistic switch.
 *
 * `client` is part of the mount effect's identity: a new injected client (a test
 * swapping the stub) re-reads instead of keeping the previous status.
 */
export function useAiPanel({ client }: { readonly client: AiStatusClient }): AiPanelController {
  const [state, setState] = useState<AiPanelState>({ status: 'loading' });
  const stateRef = useRef<AiPanelState>({ status: 'loading' });
  const [pendingEnabled, setPendingEnabled] = useState<boolean | null>(null);
  const [isToggling, setIsToggling] = useState(false);
  const [toggleFailure, setToggleFailure] = useState<AiFailure | null>(null);
  /** Monotonic token: a status response is applied only if it is still newest. */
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
      // Invalidate any in-flight read so an unmounted panel never commits.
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
        // The backend's answer is authoritative: it may reflect a provider that
        // came back, a model that failed to load, or a switch that was clamped.
        commit(classify(ai));
      } catch (error: unknown) {
        // Rollback: dropping `pendingEnabled` restores the last known status,
        // which is still the truth. The panel stays in ready/empty.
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

/** Pure: an enabled sidecar is ready; a disabled one is the empty state. */
export function classify(ai: AiStatus): AiPanelState {
  return ai.enabled ? { status: 'ready', ai } : { status: 'empty', ai };
}