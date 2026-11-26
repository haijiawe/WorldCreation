/**
 * Shared row renderers for the five layer panels.
 *
 * Two rules drive every helper here:
 *
 * 1. **Never invent a number.** Formatters take `unknown` so a field that is
 *    absent (older host, older contract) prints 未测量 instead of the 0 that a
 *    `Number(undefined)` would have produced. A missing measurement and a
 *    measured zero must never look the same.
 * 2. **Ids are not prose.** These views carry opaque ids (26-char base32 being
 *    ids, 32-hex world ids, decimal row ids) and no names at all for many rows,
 *    so ids are shortened to a prefix with the full value in `title` — never
 *    dressed up as a fabricated name.
 */
import { useCallback, useState } from 'react';
import type { ReactNode } from 'react';

import './layers.css';

/** Printed wherever the wire did not carry a value at all. */
export const NOT_MEASURED = '未测量';

/** How many rows of a long vector a layer table shows before it summarises. */
export const DEFAULT_ROW_LIMIT = 6;

/** A scalar as the player reads it, or the explicit "we have no value" marker. */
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

/** Booleans get their own formatter because `formatValue(true)` reads badly. */
export function formatBool(value: unknown): string {
  return typeof value === 'boolean' ? (value ? '是' : '否') : NOT_MEASURED;
}

/**
 * Basis points to a percentage. 10000 bp = 100%; the rest of the Studio prints
 * the same way (`formatBasisPoints` in WorldPage).
 */
export function formatBp(value: unknown): string {
  return typeof value === 'number' && Number.isFinite(value)
    ? `${(value / 100).toFixed(1)}%`
    : NOT_MEASURED;
}

/** First eight characters plus an ellipsis; short ids pass through unchanged. */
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

/** A sequence number, where `null` means "the log holds no sequence at all". */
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
  /** The name field, when the wire carries one (`*_name`). */
  readonly name: unknown;
  /** The id that is always there. */
  readonly id: unknown;
}

/** Name when the host has one, the compact id otherwise. Never a made-up name. */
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

/** The `<dl className="facts">` block the other panels already use. */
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
  /** Rows are opaque here on purpose: the owning layer typed them already. */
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
 * Erases the row type. `LayerColumn<T>` is contravariant in `T`, so widening it
 * to `LayerColumn<unknown>` is exactly the unsafe step the cast marks: only the
 * layer that declared the columns ever passes the matching rows back in.
 */
export function tableSpec<T>(input: LayerTableInput<T>): LayerTableSpec {
  return input as unknown as LayerTableSpec;
}

export interface LayerTableProps {
  readonly spec: LayerTableSpec;
  readonly limit?: number;
}

/** One vector of rows: a caption, the table, or an explicit "nothing here". */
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
