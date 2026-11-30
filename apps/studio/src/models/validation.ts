/**
 * 表单值 → 请求值之间的**本地拒绝**，以及表单本身持有的四个原始输入。
 *
 * 为什么单列一个文件：`validateDownloadFields` 是这一页唯一一处「不碰宿主就先给答案」的
 * 逻辑，它的每一条拒绝都刻意复用后端的错误码（`invalid_url`、`unsupported_scheme`、
 * `expectation_incomplete`、`invalid_expectation`），这样一次本地拒绝与一次宿主拒绝在支持
 * 粘贴里读起来是同一句话。它值得被单独测试、单独引用，而不该夹在两千行的 JSX 中间。
 */
import { explainModelFailure } from './failureCopy';
import type { ModelDownloadFailure } from './failureCopy';

/**
 * 一次下载的四个输入，已 trim（sha 已小写）。
 *
 * 这是**发给宿主的形状**，不是表单的原始值：`ModelFormFields` 保留用户敲进来的空白，
 * 两者只在 `useModelDownload` 的边界上转换一次，所以「trim 发生在哪里」永远只有一个答案。
 */
export interface DownloadFields {
  readonly url: string;
  readonly sizeBytes: string;
  readonly sha256: string;
  readonly targetPath: string;
}

/**
 * 表单里的四个原始输入（**未** trim、sha 未小写）。
 *
 * 刻意与 `DownloadFields` 分开：受控输入框必须回显用户敲下的每一个字符（包括行尾空格），
 * 而请求必须干净。合成一个类型会让某个组件既回显又发送，然后 trim 出现在两个地方。
 */
export interface ModelFormFields {
  readonly url: string;
  readonly sizeBytes: string;
  readonly sha256: string;
  readonly targetPath: string;
}

export const EMPTY_FORM_FIELDS: ModelFormFields = {
  url: '',
  sizeBytes: '',
  sha256: '',
  targetPath: '',
};

/**
 * 本地拒绝，使用后端自己的词汇。
 *
 * `validate_source_url` 在上游存在，是因为「UI 希望在提供下载按钮之前
 * 就拿到同样的答案」，这里与它对应：空字段或
 * 坏的摘要在这里就用宿主本来会用的同一个错误码被拒绝，于是
 * 一次点击立刻给出解释，而不是等一个往返。这些
 * 错误码是后端的，不是面板编造的，所以一段来自支持人员的粘贴
 * 无论由哪一侧应答读起来都一样。
 */
export function validateDownloadFields(
  url: string,
  sizeBytes: string,
  sha256: string,
): ModelDownloadFailure | null {
  if (url.length === 0) {
    return explainModelFailure({
      wire_code: 'invalid_url',
      message: 'url is empty',
    });
  }
  if (!/^https?:\/\/\S+$/i.test(url)) {
    return explainModelFailure({
      wire_code: url.includes('://') ? 'unsupported_scheme' : 'invalid_url',
      message: url,
    });
  }
  if (sizeBytes.length === 0 || sha256.length === 0) {
    return explainModelFailure({
      wire_code: 'expectation_incomplete',
      message: sizeBytes.length === 0 ? 'expected size is empty' : 'expected sha256 is empty',
    });
  }
  if (!/^\d+$/.test(sizeBytes)) {
    return explainModelFailure({
      wire_code: 'invalid_expectation',
      message: `expected size ${sizeBytes} is not a whole number of bytes`,
    });
  }
  if (!/^[0-9a-f]{64}$/i.test(sha256)) {
    return explainModelFailure({
      wire_code: 'invalid_expectation',
      message: 'expected sha256 is not 64 hex digits',
    });
  }
  return null;
}
