/**
 * 五个层面板共用的行渲染器。
 *
 * 这里每个辅助函数都由两条规则驱动：
 *
 * 1. **绝不编造数字。** 格式化函数接受 `unknown`，因此缺失的字段
 *    absent (older host, older contract) prints 未测量 instead of the 0 that a
 *    `Number(undefined)` 本会产出的那个 0。缺失的测量与
 *    实测为零绝不能看起来一样。
 * 2. **id 不是散文。** 这些视图携带不透明 id（26 字符 base32 的 being
 *    id、32 位十六进制的世界 id、十进制的行 id），而很多行根本没有名字，
 *    因此 id 会被缩短为前缀、完整值放进 `title`——绝不
 *    被装扮成一个编造出来的名字。
 */
import { useCallback, useState } from 'react';
import type { ReactNode } from 'react';

import './layers.css';

/** 在线上完全没有携带值时打印的内容。 */
export const NOT_MEASURED = '未测量';

/** 长向量的行在层表格汇总前会显示多少行。 */
export const DEFAULT_ROW_LIMIT = 6;

/** 一个标量，按玩家读到它的方式呈现，或那个显式的“没有值”标记。 */
export function formatValue(value: unknown): string {
  if (value === null || value === undefined) {
    return NOT_MEASURED;
  }
  if (typeof value === 'number') {
    return Number.isFinite(value) ? String(value) : NOT_MEASURED;
  }
  if (typeof value === 'bigint') {
    return value.toString();
  }
  if (typeof value === 'boolean') {
    return value ? '是' : '否';
  }
  if (typeof value === 'string') {
    const trimmed = value.trim();
    return trimmed.length === 0 ? NOT_MEASURED : trimmed;
  }
  return NOT_MEASURED;
}

/** 布尔值有自己的格式化函数，因为 `formatValue(true)` 读起来很别扭。 */
export function formatBool(value: unknown): string {
  return typeof value === 'boolean' ? (value ? '是' : '否') : NOT_MEASURED;
}

/**
 * Basis points to a percentage. 10000 bp = 100%; the rest of the Studio prints
 * 也这样打印（WorldPage 里的 `formatBasisPoints`）。
 */
export function formatBp(value: unknown): string {
  return typeof value === 'number' && Number.isFinite(value)
    ? `${(value / 100).toFixed(1)}%`
    : NOT_MEASURED;
}

/** 前八个字符加一个省略号；短 id 原样通过。 */
export function shortId(value: unknown): string {
  if (typeof value !== 'string') {
    return NOT_MEASURED;
  }
  const trimmed = value.trim();
  if (trimmed.length === 0) {
    return NOT_MEASURED;
  }
  return trimmed.length <= 12 ? trimmed : `${trimmed.slice(0, 8)}…`;
}

/** 序列号，其中 `null` 表示“日志里根本没有序列”。 */
export function formatSequence(value: number | null | undefined): string {
  return typeof value === 'number' && Number.isFinite(value) ? String(value) : '无';
}

export interface IdChipProps {
  readonly value: unknown;
}

/**
 * 把文本写进剪贴板，成功返回 true。
 *
 * 优先走异步 Clipboard API；它不存在（旧的 webview、没有用户手势的测试环境）或
 * 被拒绝时退回一次隐藏 textarea + `execCommand('copy')`。两条路都失败就老实返回
 * false——界面会说“复制失败”，而不是假装复制成功。
 */
async function writeToClipboard(text: string): Promise<boolean> {
  if (typeof navigator !== 'undefined') {
    const clipboard = navigator.clipboard;
    if (clipboard !== undefined && typeof clipboard.writeText === 'function') {
      try {
        await clipboard.writeText(text);
        return true;
      } catch {
        // 被权限或非安全上下文拒绝：继续试同步兜底。
      }
    }
  }
  return copyWithTextarea(text);
}

function copyWithTextarea(text: string): boolean {
  if (typeof document === 'undefined' || typeof document.execCommand !== 'function') {
    return false;
  }
  const area = document.createElement('textarea');
  area.value = text;
  area.setAttribute('readonly', '');
  area.style.position = 'fixed';
  area.style.top = '0';
  area.style.opacity = '0';
  document.body.appendChild(area);
  let copied = false;
  try {
    area.select();
    copied = document.execCommand('copy');
  } catch {
    copied = false;
  } finally {
    document.body.removeChild(area);
  }
  return copied;
}

type CopyStatus = 'idle' | 'copied' | 'failed';

/**
 * 紧凑 id：屏幕上是前缀，`title` 里是完整值，点一下（或回车/空格）复制**完整**值。
 *
 * 按钮里的文本永远只是那个短 id——复制结果是写进按钮旁边的 polite 实时区的，
 * 所以读屏能听到“已复制完整 id”，而那一格的宽度和内容不会因为复制而改变。
 */
export function IdChip({ value }: IdChipProps) {
  const raw = typeof value === 'string' ? value.trim() : '';
  const [status, setStatus] = useState<CopyStatus>('idle');
  const copy = useCallback(() => {
    if (raw.length === 0) {
      return;
    }
    void writeToClipboard(raw).then((copied) => {
      setStatus(copied ? 'copied' : 'failed');
    });
  }, [raw]);
  if (raw.length === 0) {
    return <span className="hint">{NOT_MEASURED}</span>;
  }
  const shown = shortId(raw);
  return (
    <span className="layer-id">
      <button
        type="button"
        className="layer-id__button"
        title={raw}
        data-compact={shown === raw ? 'false' : 'true'}
        data-copy-state={status}
        aria-label={`复制完整 id（当前显示 ${shown}）`}
        onClick={copy}
      >
        <code className="facts__path">{shown}</code>
      </button>
      <span className="layer-id__status" role="status" aria-live="polite">
        {status === 'copied' ? '已复制完整 id' : status === 'failed' ? '复制失败' : ''}
      </span>
    </span>
  );
}

export interface EntityRefProps {
  /** 名字字段，当线上携带一个时（`*_name`）。 */
  readonly name: unknown;
  /** 始终存在的那个 id。 */
  readonly id: unknown;
}

/** 宿主有名字时用名字，否则用紧凑 id。绝不编造名字。 */
export function EntityRef({ name, id }: EntityRefProps) {
  const label = typeof name === 'string' ? name.trim() : '';
  if (label.length > 0) {
    return <span>{label}</span>;
  }
  return <IdChip value={id} />;
}

export interface FactsProps {
  readonly testId: string;
  readonly rows: readonly (readonly [label: string, value: ReactNode])[];
}

/** 其他面板已经在用的那个 `<dl className="facts">` 块。 */
export function Facts({ testId, rows }: FactsProps) {
  return (
    <dl className="facts" data-testid={testId}>
      {rows.map(([label, node]) => (
        <div className="facts__row" key={label}>
          <dt>{label}</dt>
          <dd>{node}</dd>
        </div>
      ))}
    </dl>
  );
}

export interface LayerColumn<T> {
  readonly key: string;
  readonly label: string;
  readonly render: (row: T) => ReactNode;
}

export interface LayerTableSpec {
  readonly testId: string;
  readonly caption: string;
  /** 行在此处刻意是不透明的：所属的层已经为它们定过型。 */
  readonly rows: readonly unknown[];
  readonly columns: readonly LayerColumn<unknown>[];
}

export interface LayerTableInput<T> {
  readonly testId: string;
  readonly caption: string;
  readonly rows: readonly T[];
  readonly columns: readonly LayerColumn<T>[];
}

/**
 * 抹掉行类型。`LayerColumn<T>` 在 `T` 上是逆变的，因此把它
 * 放宽为 `LayerColumn<unknown>` 正是类型断言标记出的那一步不安全操作：只有
 * 声明了这些列的层才会把匹配的行传回来。
 */
export function tableSpec<T>(input: LayerTableInput<T>): LayerTableSpec {
  return input as unknown as LayerTableSpec;
}

export interface LayerTableProps {
  readonly spec: LayerTableSpec;
  readonly limit?: number;
}

/** 一整个行向量：标题、表格，或显式的“这里什么都没有”。 */
export function LayerTable({ spec, limit = DEFAULT_ROW_LIMIT }: LayerTableProps) {
  const shown = spec.rows.slice(0, limit);
  return (
    <div className="layer-table" data-testid={spec.testId}>
      <h3 className="layer-table__caption">
        {spec.caption}
        <span className="layer-table__count" data-testid={`${spec.testId}-count`}>
          {spec.rows.length}
        </span>
      </h3>
      {spec.rows.length === 0 ? (
        <p className="hint" data-testid={`${spec.testId}-empty`}>
          这一段窗口里没有这类记录。
        </p>
      ) : (
        <table className="facts__table layer-table__grid">
          <thead>
            <tr>
              {spec.columns.map((column) => (
                <th key={column.key} scope="col">
                  {column.label}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {shown.map((row, index) => (
              <tr key={index} data-testid={`${spec.testId}-row-${index}`}>
                {spec.columns.map((column) => (
                  <td key={column.key}>{column.render(row)}</td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {spec.rows.length > shown.length ? (
        <p className="hint" data-testid={`${spec.testId}-truncated`}>
          共 {spec.rows.length} 条，这里只画前 {shown.length} 条（计数见标题）。
        </p>
      ) : null}
    </div>
  );
}

export interface LayerTablesProps {
  readonly specs: readonly LayerTableSpec[];
}

export function LayerTables({ specs }: LayerTablesProps) {
  return (
    <div className="layer-tables">
      {specs.map((spec) => (
        <LayerTable key={spec.testId} spec={spec} />
      ))}
    </div>
  );
}
