/**
 * Model download — the caller the fetch path never had.
 *
 * `crates/model-client` already downloads, resumes, verifies and installs model
 * files, and every one of those steps is tested. What did not exist was a way for
 * a person to *start* one from the studio: no IPC command, no panel, nothing in
 * `apps/studio` touching `ModelFetcher::fetch`. This file is the panel half of
 * that missing caller. The command half (`model_download`, `model_download_status`,
 * `model_download_cancel`) is wired by whoever owns `src-tauri/src/lib.rs`.
 *
 * # Why progress is polled and not pushed as an event
 *
 * The obvious shape is `model_download_progress` events: the host emits, the
 * webview listens. Both alternatives were considered, and polling won for three
 * reasons that are all about failure modes, not taste.
 *
 * 1. **One seam.** Every other panel in this app talks to the host through one
 *    injected `*Client` interface built on `invoke` (`transfer`, `ai`, `cards`).
 *    `listen()` is a different module from `@tauri-apps/api` and needs an event
 *    capability in `capabilities/*.json`; a polled status needs neither, so this
 *    panel's test seam stays a single interface and the test never fakes a
 *    webview event bus.
 * 2. **A poll is state, an event is a delta.** A missed event — the listener
 *    registered after the first emits, the webview reloaded mid-transfer, a
 *    queue that dropped a sample under load — leaves an event-driven bar frozen
 *    forever, and nothing in the UI can tell. A polled status is the whole
 *    truth at the moment it is read, so the next tick repairs any gap by itself.
 *    `FetchProgress` is documented as monotonically non-decreasing within a run,
 *    which is exactly the property that makes re-reading it safe.
 * 3. **Nothing blocks.** A single `invoke` that only resolved when several
 *    gigabytes had landed would leave the webview with no progress at all, and
 *    the cancel button would have nothing to cancel. Every IPC call this panel
 *    makes is short: `model_download` starts the transfer and returns, the poll
 *    reads a snapshot, `model_download_cancel` asks the transfer to stop.
 *
 * The interval (400 ms) is the cheap end of the trade: fast enough that a
 * percentage counter moves the way a person expects, slow enough that a
 * multi-minute download costs a few hundred small reads rather than a stream.
 *
 * # Why every failure shows a wire code
 *
 * `FetchError::wire_code` and the `CODE_*` constants in `fetch.rs`/`integrity.rs`
 * are this crate's published vocabulary and are pinned by Rust tests, so the
 * panel renders the code the backend sent — `hash_mismatch`, `insufficient_space`,
 * `truncated`, `http_status` — instead of flattening all of them into "下载失败".
 * The difference matters: `truncated` is worth retrying, `hash_mismatch` is a
 * refusal and must not be retried blindly, and `insufficient_space` is not a
 * network problem at all. A panel that printed one word for all three would be
 * hiding the one fact the user needs.
 *
 * ---
 *
 * 中文说明（本文件现在的职责）：**编排**。
 *
 * 上面那段英文讲的是设计，至今不变。这次只是把这个 1271 行的文件按职责拆开，本文件退回到
 * 只做三件事：持有状态机（`useModelDownload`）、把状态分发给三个区域、原样转出所有公开名。
 * 这样 `pages/WorldPage.tsx` 与 `ModelDownloadPanel.test.tsx` 的 import 一处都不用改。
 *
 * 各区域的职责边界：
 * - `protocol.ts` —— wire 契约：三条命令名、两个方向的类型、Tauri 客户端、状态标签；
 * - `failureCopy.ts` —— 后端错误码 → 人能读的四个字段（标题/解释/恢复/是否可重试）；
 * - `validation.ts` —— 「本地拒绝」的判据，与宿主共用同一套错误码；
 * - `modelLibrary.ts` —— 一条下载记录的名字、大小、量化推断；
 * - `useModelDownload.ts` —— 时序与不变量（令牌、停滞游标、日志去重）；
 * - `DownloadSourceForm.tsx` —— 输入：四个字段、离线横幅、开始/取消；
 * - `DownloadStatus.tsx` —— 输出：状态、进度、停滞、成功清单、取消、失败解释；
 * - `ModelLibrary.tsx` —— 本会话发生过哪些下载。
 */
import { ActionLog } from '../diagnostics/ActionLog';

import './models.css';

import { DownloadSourceForm } from './DownloadSourceForm';
import { DownloadStatus } from './DownloadStatus';
import { ModelLibrary } from './ModelLibrary';
import { DEFAULT_POLL_INTERVAL_MS } from './protocol';
import type { ModelDownloadClient } from './protocol';
import { useModelDownload } from './useModelDownload';

export {
  DEFAULT_POLL_INTERVAL_MS,
  MODEL_DOWNLOAD_CANCEL_COMMAND,
  MODEL_DOWNLOAD_COMMAND,
  MODEL_DOWNLOAD_STATUS_COMMAND,
  createTauriModelDownloadClient,
  progressPercent,
} from './protocol';
export type {
  ModelDownloadClient,
  ModelDownloadRequest,
  ModelDownloadState,
  ModelDownloadStatus,
} from './protocol';
export { UNREPORTED_CODE, explainModelFailure } from './failureCopy';
export type { ModelDownloadFailure } from './failureCopy';
export { validateDownloadFields } from './validation';
export { STALL_SAMPLES } from './useModelDownload';

export interface ModelDownloadPanelProps {
  readonly client: ModelDownloadClient;
  /**
   * Poll cadence. Tests pass a small value so a transfer finishes inside a
   * `waitFor` without fake timers; production leaves the default.
   */
  readonly pollIntervalMs?: number;
}

export function ModelDownloadPanel({
  client,
  pollIntervalMs = DEFAULT_POLL_INTERVAL_MS,
}: ModelDownloadPanelProps) {
  const controller = useModelDownload(client, pollIntervalMs);

  return (
    <section className="panel model-panel" data-testid="model-download-panel">
      <h2>下载模型</h2>
      <p className="panel__note" data-testid="model-download-note">
        下载由一个后台任务完成，面板按 <code>model_download_status</code>{' '}
        轮询进度（而不是订阅事件），所以一次卡住的传输不会把进度条永远冻在最后一格。
        完成时文件必须同时匹配字节数与 sha256 才会被安装：任何一个不符都会被拒绝，并原样显示后端给出的稳定错误码。
      </p>

      <DownloadSourceForm
        fields={controller.fields}
        setField={controller.setField}
        online={controller.online}
        busy={controller.busy}
        onStart={() => {
          void controller.start();
        }}
        onCancel={() => {
          void controller.cancel();
        }}
      />

      <DownloadStatus
        status={controller.status}
        failure={controller.failure}
        stalled={controller.stalled}
        onRetryStalled={() => {
          void controller.restartStalled();
        }}
      />

      <ModelLibrary
        library={controller.library}
        busy={controller.busy}
        onRetry={controller.retry}
      />

      <ActionLog scope="models" />
    </section>
  );
}
