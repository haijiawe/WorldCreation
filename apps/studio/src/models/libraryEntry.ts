/**
 * 「模型库」里那一条记录，以及把它读成人话的四个纯函数。
 *
 * 为什么单列一个文件（不含 JSX）：这一半是可以脱离 React 单独验证的**推断** —— 文件名怎么
 * 取、量化怎么认、字节数怎么换算。它的边界也是这一页最容易被写歪的地方：把「不知道」说成
 * 「猜一个」。四个函数都在「推不出来」时返回 `null`，由渲染层写成「未标注」，绝不返回一个
 * 看起来合理的默认值。渲染在 `ModelLibrary.tsx`。文件名刻意叫 `libraryEntry.ts` 而不是
 * `modelLibrary.ts`：Windows 的文件系统区分大小写不严，`modelLibrary.ts` 与组件文件
 * `ModelLibrary.tsx` 只差一个字母的大小写，会给解析器留下一个「到底指哪个」的歧义
 * （实测过 `tsc` 直接报 TS1149 / TS1261）。这里用「条目」命名，顺手也把职责说清了。
 */
import { humanBytes } from '../diagnostics/summary';
import type { ModelDownloadState } from './protocol';

/**
 * 模型库里的一条：本会话里真实发生过的一次下载。
 *
 * 它**不是**磁盘扫描结果。宿主没有「列出已安装模型」的命令（`lib.rs` 的
 * `generate_handler!` 里只有 `model_download*` 三条），所以这一栏只能说「这次会话
 * 里发生过什么」，这正好是面板能负责、也能验证的那部分事实。要列磁盘上的模型，需要
 * 宿主先加一条命令，而不是让界面去猜目录。
 */
export interface LibraryEntry {
  readonly id: number;
  readonly url: string;
  readonly expectedSize: string;
  readonly expectedSha: string;
  readonly targetPath: string | null;
  readonly state: ModelDownloadState;
  readonly downloadedBytes: string;
  readonly sha256: string | null;
  readonly failureCode: string | null;
}

/**
 * 从文件名里认量化（`Q4_K_M`、`Q8_0`、`F16`、`BF16` …）。
 *
 * 只认文件名，不猜：量化不是能从字节数反推的事实，而且目录名里也常常带着模型名。
 * 认不出时界面上写「未标注」，这比把 `qwen2.5-7b-instruct` 猜成某个量化更安全。
 */
const QUANT_PATTERN = /(BF16|F32|F16|IQ[1-4]_[A-Z0-9]+|Q[2-8]_[A-Z0-9_]+|Q[2-8])/i;

export function inferQuantization(name: string): string | null {
  const match = QUANT_PATTERN.exec(name);
  return match === null ? null : match[1].toUpperCase();
}

/** 条目的显示名：优先目标路径的文件名（那是真的会落在盘上的名字），其次 URL 末段。 */
export function modelFileName(entry: LibraryEntry): string {
  const fromPath = entry.targetPath === null ? '' : (entry.targetPath.split(/[\\/]/).pop() ?? '');
  if (fromPath.length > 0) {
    return fromPath;
  }
  const fromUrl = entry.url.split('/').pop() ?? '';
  return fromUrl.length > 0 ? fromUrl : entry.url;
}

/**
 * 期望大小的展示：精确字节 + 人类可读近似。
 *
 * 换算来自 `../diagnostics/summary` 的 `humanBytes` —— 字节换算是同一套规则，两页
 * 各写一份就会在两个地方对同一个数给出不同的近似值。它只做展示，不参与任何校验。
 */
export function sizeLabel(value: string): string {
  const human = humanBytes(value);
  return human === null ? `${value} 字节` : `${value} 字节（≈ ${human}）`;
}
