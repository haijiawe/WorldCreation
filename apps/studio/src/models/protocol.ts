/**
 * 模型下载的 **wire 契约**：命令名、请求/状态形状、注入 seam，以及只依赖这些类型的纯派生。
 *
 * 为什么单列一个文件：这一份内容是宿主与面板之间的对话内容 —— `model_download` 收什么、
 * `model_download_status` 回什么、u64 为什么用十进制字符串。它不含任何 React，也不含任何
 * 措辞；改它意味着改契约，而改措辞不该牵动契约。原来它和五十行页面注释、两百行错误码表、
 * 一次轮询状态机住在同一个文件里，于是「我要确认字段名」必须先翻过九页界面代码。
 *
 * `STATE_LABEL` 与 `progressPercent` 也放在这里，因为两者都是对**这一个**五态词汇表的唯一
 * 翻译：状态到中文只有一处映射，百分比只有一处算法。放在组件里就会随着页面长出第二份。
 */
import { invoke } from '@tauri-apps/api/core';

/** The three command names, spelled once each. */
export const MODEL_DOWNLOAD_COMMAND = 'model_download';
export const MODEL_DOWNLOAD_STATUS_COMMAND = 'model_download_status';
export const MODEL_DOWNLOAD_CANCEL_COMMAND = 'model_download_cancel';

/** Default poll cadence, in milliseconds. See the file header for the trade. */
export const DEFAULT_POLL_INTERVAL_MS = 400;

/**
 * The five states a download can be in.
 *
 * This is deliberately *not* the projection five-state vocabulary: a download is
 * a job with an end, not a view of world state, so "empty" and "backpressure"
 * have no meaning here. `cancelled` is its own state because a cancel is neither
 * a success nor a fault — the `.part` file is kept for a cheap resume, and
 * rendering it as a failure would suggest the bytes were lost.
 */
export type ModelDownloadState = 'idle' | 'running' | 'succeeded' | 'failed' | 'cancelled';

/**
 * What `model_download` is asked to fetch.
 *
 * `expected_size_bytes` travels as a decimal **string**, not a JSON number: the
 * host side is a `u64`, and a 4 GB model exceeds the exact integer range of a
 * JS `number` carried through JSON serialisation. The rest of this app already
 * sends `u64` as text (`bytes_written`, `bytes_imported`, ticks, revisions), so
 * this follows the same convention rather than inventing a second one.
 *
 * `target_path` is optional. `FetchRequest` requires a path, so the host either
 * resolves one under the data directory (the normal case) or, when a caller has
 * an opinion, uses the one supplied here. Omitting the key rather than sending
 * `null`/`''` is the same rule the world-card export follows: an absent value
 * must be absent, not a present-but-empty string.
 */
export interface ModelDownloadRequest {
  readonly url: string;
  readonly expected_size_bytes: string;
  readonly expected_sha256: string;
  readonly target_path?: string;
}

/**
 * One snapshot of the download, as `model_download_status` answers it.
 *
 * The field names are the backend's: `downloaded_bytes`, `total_bytes`,
 * `resumed_from_bytes` are `FetchProgress`'s own names, and `fraction_milli` is
 * `FetchProgress::fraction_milli()` — thousandths, so the panel does not divide
 * by a total that may be `None`. `wire_code` is `FetchError::wire_code()` on a
 * failed transfer and `null` otherwise.
 *
 * The `u64` fields are strings for the reason given on `ModelDownloadRequest`.
 * `total_bytes` is nullable because the source may not declare a length, which
 * is exactly why `FetchProgress::fraction_milli` returns `Option<u32>`.
 */
export interface ModelDownloadStatus {
  readonly state: ModelDownloadState;
  readonly downloaded_bytes: string;
  readonly total_bytes: string | null;
  /** Progress in thousandths (0–1000), or `null` when the total is unknown. */
  readonly fraction_milli: number | null;
  readonly target_path: string | null;
  readonly sha256: string | null;
  readonly resumed_from_bytes: string;
  /** `FetchError::wire_code()` when `state === 'failed'`, else `null`. */
  readonly wire_code: string | null;
  /** The host's own message, shown verbatim after the explanation. */
  readonly message: string | null;
  readonly correlation_id: string;
}

/** The seam, so a panel test does not need a desktop runtime or a webview. */
export interface ModelDownloadClient {
  /** Starts a transfer and returns the first status; the host owns the thread. */
  start(request: ModelDownloadRequest): Promise<ModelDownloadStatus>;
  /** Reads the current snapshot. Short: it never waits for the transfer. */
  status(): Promise<ModelDownloadStatus>;
  /** Asks the transfer to stop, keeping `<target>.part` for a resume. */
  cancel(): Promise<ModelDownloadStatus>;
}

/**
 * Production client: three `invoke` calls, each passing frozen snake_case keys.
 *
 * `status` and `cancel` take no arguments because the host owns at most one
 * active download per process — a second start is refused by the host rather
 * than tracked under an id. If that ever becomes a queue, this interface grows
 * a `download_id` and nothing else in the panel changes.
 */
export function createTauriModelDownloadClient(): ModelDownloadClient {
  return {
    async start(request) {
      return invoke<ModelDownloadStatus>(MODEL_DOWNLOAD_COMMAND, {
        url: request.url,
        expected_size_bytes: request.expected_size_bytes,
        expected_sha256: request.expected_sha256,
        // Omitted, never blank: see `ModelDownloadRequest`.
        ...(request.target_path === undefined ? {} : { target_path: request.target_path }),
      });
    },
    async status() {
      return invoke<ModelDownloadStatus>(MODEL_DOWNLOAD_STATUS_COMMAND);
    },
    async cancel() {
      return invoke<ModelDownloadStatus>(MODEL_DOWNLOAD_CANCEL_COMMAND);
    },
  };
}

/**
 * 五态词汇表到中文的唯一映射。
 *
 * `succeeded` 写成「已完成并通过 sha256 校验」而不是「已完成」：这一页存在的理由就是
 * 「装好的那个文件确实等于发布页上那一份」，省掉后半句就把证据换成了心情。
 */
export const STATE_LABEL: Record<ModelDownloadState, string> = {
  idle: '尚未开始',
  running: '下载中',
  succeeded: '已完成并通过 sha256 校验',
  failed: '已失败',
  cancelled: '已取消',
};

/**
 * 「还没有任何一轮下载」的那份快照。
 *
 * 它是**零值**，不是伪造的数据：每个字节数都是 `'0'`、`total_bytes` 是 `null`（源站没被问过，
 * 所以确实不知道总量）、`wire_code` 是 `null`（没有失败）。面板用它表示「尚未开始」，
 * 而不是用 `undefined` 让每个渲染点自己决定怎么写。
 */
export const IDLE_STATUS: ModelDownloadStatus = {
  state: 'idle',
  downloaded_bytes: '0',
  total_bytes: null,
  fraction_milli: null,
  target_path: null,
  sha256: null,
  resumed_from_bytes: '0',
  wire_code: null,
  message: null,
  correlation_id: '',
};

/**
 * Whole percent from `fraction_milli`, or `null` when the total is unknown.
 *
 * The backend already did the division (`FetchProgress::fraction_milli`), which
 * is why this never touches `total_bytes`: a `u64` that does not fit a JS number
 * would make a locally computed percentage drift on exactly the large files this
 * panel exists for.
 */
export function progressPercent(status: ModelDownloadStatus): number | null {
  if (status.fraction_milli === null) {
    return null;
  }
  return Math.min(100, Math.max(0, Math.floor(status.fraction_milli / 10)));
}
