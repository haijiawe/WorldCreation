/**
 * The single transport seam for the AI sidecar panel (JOB-0005 §4.6/§4.7).
 *
 * Like `projection/client.ts`, the UI never calls `invoke` outside this file:
 * `AiPanel` receives an `AiStatusClient`, so tests inject a stub and the panel
 * never needs the Tauri bridge. The two commands are the frozen ones from §4.6 —
 * nothing here can write world state, which is what the
 * `ui-world-state-writes` boundary rule requires:
 *
 *   invoke('ai_status')
 *     -> AiStatusDto        (read-only status of the sidecar)
 *
 *   invoke('set_ai_enabled', { enabled })
 *     -> AiStatusDto        (the status AFTER the switch was applied)
 *
 * Both return the same DTO, and both are decoded by `parseAiStatus`, so a toggle
 * cannot come back through a looser path than a status read.
 *
 * The wire shape itself is declared in `ai/status.ts` (with its migration note to
 * the generated `AiStatusDto`); this file only moves bytes and enforces that the
 * caller cannot send something that is not a boolean.
 */
import { invoke } from '@tauri-apps/api/core';

import { parseAiStatus, type AiStatus } from './status';

/** The status command (§4.6). Read-only: it never mutates world state. */
export const AI_STATUS_COMMAND = 'ai_status';

/** The only mutating-ish command this panel may call: it flips a setting, not the world. */
export const SET_AI_ENABLED_COMMAND = 'set_ai_enabled';

/**
 * Injected seam for the AI panel.
 *
 * Two methods, both returning the same frozen DTO: there is deliberately no
 * `enable()`/`disable()` pair (the wire has one boolean parameter) and no
 * "proposals" method (the DTO carries counters, not a list — see
 * `ai/rejections.ts` for where rejection rows come from).
 */
export interface AiStatusClient {
  /** Current sidecar status; a pure read. */
  status(): Promise<AiStatus>;
  /** Flip the AI switch; resolves with the status the backend applied. */
  setEnabled(enabled: boolean): Promise<AiStatus>;
}

/** Production client: one thin `invoke` per command, decoded and type-guarded. */
export function createTauriAiClient(): AiStatusClient {
  return {
    async status() {
      const raw = await invoke<unknown>(AI_STATUS_COMMAND);
      return parseAiStatus(raw);
    },
    async setEnabled(enabled: boolean) {
      // The command takes exactly one boolean argument (§4.6). Refusing a
      // non-boolean here keeps a truthy string from being sent as `true` by the
      // Tauri serializer after some future refactor loses the type.
      if (typeof enabled !== 'boolean') {
        throw new TypeError(`set_ai_enabled expects a boolean, got ${typeof enabled}`);
      }
      const raw = await invoke<unknown>(SET_AI_ENABLED_COMMAND, { enabled });
      return parseAiStatus(raw);
    },
  };
}

/**
 * Test/dev-only client over fixed statuses. Never persisted, never authoritative.
 *
 * `onSetEnabled` defaults to flipping `enabled` on the base status, which is
 * enough for the panel's happy path; a test that cares about the applied status
 * (or about a rejection) passes its own function.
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