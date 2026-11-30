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

/** 三个命令名，各只拼写一次。 */
export const MODEL_DOWNLOAD_COMMAND = 'model_download';
export const MODEL_DOWNLOAD_STATUS_COMMAND = 'model_download_status';
export const MODEL_DOWNLOAD_CANCEL_COMMAND = 'model_download_cancel';

/** 默认轮询节奏，单位毫秒。取舍见文件头。 */
export const DEFAULT_POLL_INTERVAL_MS = 400;

/**
 * 一次下载可能处于的五个状态。
 *
 * 这刻意 *不是* 投影的五状态词汇：下载是一个有终点的
 * job，而不是世界状态的视图，因此“空”与“背压”
 * 在这里没有意义。`cancelled` 是它自己的状态，因为取消既不是
 * 成功也不是故障——`.part` 文件被保留以便廉价续传，
 * 把它渲染成失败会暗示字节已丢失。
 */
export type ModelDownloadState = 'idle' | 'running' | 'succeeded' | 'failed' | 'cancelled';

/**
 * `model_download` 被要求获取的内容。
 *
 * `expected_size_bytes` 以十进制 **字符串** 传递，而不是 JSON 数字：
 * 宿主侧是 `u64`，而一个 4 GB 模型超出经 JSON 序列化传递的
 * JS `number` 的精确整数范围。本应用其余部分已经
 * 把 `u64` 作为文本发送（`bytes_written`、`bytes_imported`、tick、revision），因此
 * 这里遵循同一约定，而不是另发明一个。
 *
 * `target_path` 是可选的。`FetchRequest` 要求一个路径，因此宿主要么
 * 在数据目录下解析出一个（正常情形），要么在调用方有
 * 意见时，使用这里提供的那个。省略该键而不是发送
 * `null`/`''`，与世界卡导出遵循同一规则：缺失的值
 * 必须是缺失，而不是存在但为空的字符串。
 */
export interface ModelDownloadRequest {
  readonly url: string;
  readonly expected_size_bytes: string;
  readonly expected_sha256: string;
  readonly target_path?: string;
}

/**
 * 下载的一个快照，正如 `model_download_status` 所回答的。
 *
 * 字段名是后端的：`downloaded_bytes`、`total_bytes`、
 * `resumed_from_bytes` 是 `FetchProgress` 自己的名字，`fraction_milli` 是
 * `FetchProgress::fraction_milli()`——千分数，因此面板不必除以一个
 * 可能为 `None` 的总量。`wire_code` 在传输失败时是 `FetchError::wire_code()`，
 * 否则为 `null`。
 *
 * `u64` 字段是字符串，原因见 `ModelDownloadRequest`。
 * `total_bytes` 可为空，因为源可能不声明长度，这
 * 正是 `FetchProgress::fraction_milli` 返回 `Option<u32>` 的原因。
 */
export interface ModelDownloadStatus {
  readonly state: ModelDownloadState;
  readonly downloaded_bytes: string;
  readonly total_bytes: string | null;
  /** 进度，千分制（0–1000）；总量未知时为 `null`。 */
  readonly fraction_milli: number | null;
  readonly target_path: string | null;
  readonly sha256: string | null;
  readonly resumed_from_bytes: string;
  /** `state === 'failed'` 时是 `FetchError::wire_code()`，否则为 `null`。 */
  readonly wire_code: string | null;
  /** 宿主自己的消息，跟在解释之后原样显示。 */
  readonly message: string | null;
  readonly correlation_id: string;
}

/** 接缝，好让面板测试不需要桌面运行时或 webview。 */
export interface ModelDownloadClient {
  /** 启动一次传输并返回首个状态；线程归宿主所有。 */
  start(request: ModelDownloadRequest): Promise<ModelDownloadStatus>;
  /** 读取当前快照。很快：它从不等待传输。 */
  status(): Promise<ModelDownloadStatus>;
  /** 要求传输停止，保留 `<target>.part` 以便续传。 */
  cancel(): Promise<ModelDownloadStatus>;
}

/**
 * 生产客户端：三次 `invoke`，各传冻结的 snake_case 键。
 *
 * `status` 与 `cancel` 不带参数，因为宿主每个进程至多拥有一个
 * 活动下载——第二次启动会被宿主拒绝，
 * 而不是按 id 跟踪。若将来真的变成队列，此接口会
 * 增加一个 `download_id`，面板其他部分不变。
 */
export function createTauriModelDownloadClient(): ModelDownloadClient {
  return {
    async start(request) {
      return invoke<ModelDownloadStatus>(MODEL_DOWNLOAD_COMMAND, {
        url: request.url,
        expected_size_bytes: request.expected_size_bytes,
        expected_sha256: request.expected_sha256,
        // 省略，绝不空白：见 `ModelDownloadRequest`。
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
 * 由 `fraction_milli` 得出整百分比；总量未知时为 `null`。
 *
 * 后端已经做过除法（`FetchProgress::fraction_milli`），这
 * 正是这里从不碰 `total_bytes` 的原因：一个放不进 JS 数字的 `u64`
 * 会让本地计算的百分比恰好在这个面板为之而生的大文件上
 * 漂移。
 */
export function progressPercent(status: ModelDownloadStatus): number | null {
  if (status.fraction_milli === null) {
    return null;
  }
  return Math.min(100, Math.max(0, Math.floor(status.fraction_milli / 10)));
}
