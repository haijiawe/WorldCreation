/**
 * 模型下载——取回路径从未拥有过的调用方。
 *
 * `crates/model-client` 已经能下载、续传、校验并安装模型
 * 文件，且其中每一步都有测试。原本缺的是让人能从 studio
 * *启动*其中一次的方式：没有 IPC 命令、没有面板，`apps/studio` 里也没有
 * 任何东西碰 `ModelFetcher::fetch`。本文件就是那个缺失调用方的面板部分。
 * 命令部分（`model_download`、`model_download_status`、
 * `model_download_cancel`）由 `src-tauri/src/lib.rs` 的拥有者接线。
 *
 * # 为何进度是轮询而非作为事件推送
 *
 * 显而易见的形式是 `model_download_progress` 事件：宿主发出，
 * webview 监听。两种替代方案都考虑过，轮询因三个
 * 与失败模式（而非口味）有关的理由胜出。
 *
 * 1. **只有一道接缝。** 本应用的其他每个面板都通过一个注入的
 *    `*Client` 接口与宿主交流，该接口建立在 `invoke` 上（`transfer`、`ai`、`cards`）。
 *    `listen()` 是 `@tauri-apps/api` 中的另一个模块，还需要 `capabilities/*.json`
 *    中的事件能力；轮询状态两者都不需要，因此本
 *    面板的测试接缝仍是单一接口，测试也从不伪造
 *    webview 事件总线。
 * 2. **轮询是状态，事件是增量。** 一次漏掉的事件——监听器
 *    在首次发出之后才注册、webview 在传输中途被重载、队列在高负载下丢掉一个
 *    样本——会让事件驱动的进度条永远冻结，而 UI 里没有任何东西能察觉。
 *    轮询状态在被读取的那一刻就是全部真相，因此下一个 tick 会自行修补任何缺口。
 *    `FetchProgress` 的文档说明它在一次运行内单调不减，
 *    这正是让反复读取它变得安全的性质。
 *    这正是让反复读取它变得安全的性质。
 * 3. **没有任何东西阻塞。** 一个只在数 GB 数据落地后才
 *    兑现的 `invoke` 会让 webview 完全看不到进度，
 *    取消按钮也无物可取消。本面板发出的每次 IPC 调用
 *    都很短：`model_download` 启动传输后即返回，轮询
 *    读取一次快照，`model_download_cancel` 请求传输停止。
 *
 * 间隔（400 ms）是权衡中便宜的一端：快到让进度
 * 百分比按人们预期的方式移动，慢到让一次多分钟的下载
 * 只花几百次小读取，而不是一条流。
 *
 * # 为何每次失败都显示一个 wire code
 *
 * `FetchError::wire_code` 与 `fetch.rs`/`integrity.rs` 中的 `CODE_*` 常量
 * 是本 crate 公开的词汇表，并由 Rust 测试钉住，因此
 * 面板原样渲染后端发来的编码——`hash_mismatch`、`insufficient_space`、
 * `truncated`, `http_status` — instead of flattening all of them into "下载失败".
 * 这种差别很要紧：`truncated` 值得重试，`hash_mismatch` 是
 * 拒绝，绝不能盲目重试，而 `insufficient_space` 根本不是
 * 网络问题。把三者都印成一个词的面板，会
 * 藏起用户最需要的那条事实。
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
   * 轮询节奏。测试传入一个小值，使传输在一个
   * `waitFor` 内完成而无需假定时器；生产环境保留默认值。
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
