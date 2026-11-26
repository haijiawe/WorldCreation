/**
 * 传输面板共用的**失败与结果词汇**：一次操作的结果形状、本地拒绝的构造、宿主拒绝里能读出的路径、
 * 以及角色卡两条可移植性提示的中文。
 *
 * 这些东西之所以单独一个文件，是为了让「拒绝」在四个区块（世界导出 / 世界导入 / 角色卡 / 世界卡）
 * 里长得一样：同一套 `kind`、同样不可重试、同样没有 correlation id。复制四遍之后，某一处迟早
 * 会和别处不一样，而那种差异在界面上看不出来、只能靠人读代码发现。
 */
import { ErrorCode } from '@worldcreation/contracts';

import type { ProjectionFailure } from '../projection/errors';

export interface Outcome<T> {
  readonly kind: 'idle' | 'busy' | 'done' | 'failed';
  readonly report?: T;
  readonly failure?: ProjectionFailure;
}

export const IDLE: Outcome<never> = { kind: 'idle' };

/**
 * 本地输入拒绝。
 *
 * 几处输入的必填项各不相同，但「填漏了」这件事的形状完全一样：
 * `ErrorCode.InvalidArgument` + 不可重试 + 没有 correlation id（它根本没到宿主）。
 * 写在一处，免得复制四遍之后某一处开始和别处不一样。
 */
export function emptyFailure(
  detail: string,
  title: string,
  explanation: string,
  recovery: string,
): ProjectionFailure {
  return {
    kind: 'not_retryable',
    code: ErrorCode.InvalidArgument,
    detail,
    title,
    explanation,
    recovery,
    retryable: false,
    correlationId: '',
  };
}

/**
 * 从「目录已存在」的拒绝消息里取出真实路径。
 *
 * 宿主的消息是 `world {} already exists at {}; delete it before importing`
 * （`crates/app-api/src/export/import.rs:230`），里面带着它真正检查过的那个绝对路径。
 * 把它读出来显示，用户才知道该删哪一项 —— 而不是自己去猜 `<数据目录>/worlds/<id>`。
 */
const ALREADY_EXISTS = /already exists at (.+?)(?:;|$)/m;

export function extractExistingPath(failure: ProjectionFailure | undefined): string | null {
  if (failure === undefined) {
    return null;
  }
  const match = ALREADY_EXISTS.exec(failure.detail);
  return match === null ? null : match[1].trim();
}

/**
 * 角色卡的两条可移植性提示。
 *
 * 它们是 `warnings[]` 里的稳定字符串，**不是**失败原因：`crates/app-api/src/export/cards/mod.rs:42`
 * 明说一张卡是可移植数据，所以跨世界导入只提示、不拒绝。把这两个码翻成一句话，
 * 比让用户读 `card-from-another-world` 更有用，但原码仍然一起显示。
 */
export const CARD_WARNING_LABEL: Record<string, string> = {
  'card-from-another-world': '这张卡来自另一个世界：卡片本身可以跨世界使用，但它描述的人物不会被带过来',
  'being-not-in-world': '卡片指向的人物不在这个世界里，所以导入后不会绑定到任何人',
};

/** 把 `warnings[]` 渲染成一句话；空数组必须与「没有提示」区分，所以由调用方给空态文案。 */
export function describeWarnings(warnings: readonly string[]): string {
  return warnings
    .map((code) => `${CARD_WARNING_LABEL[code] ?? code}（${code}）`)
    .join('；');
}
