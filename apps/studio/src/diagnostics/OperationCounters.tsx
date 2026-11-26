/**
 * 诊断页的「操作计数区」：耗时降序的生命周期计数表，与通用计数表。
 *
 * 两块共处一处的理由是它们同构：一张 `facts__table`、一列名字、一列十进制字符串，
 * 差别只在「本页要不要重排」与「全 0 时那句解释说什么」。共用 `CounterTable` 让
 * 「名字用 API 的、值用 API 的十进制字符串、全 0 也渲染每一行」这条规则只有一份实现。
 *
 * 两个不变式：
 *
 *   1. 值从来到走都是宿主的十进制字符串，不经过 `Number`：`u64` 超过 `2^53` 时转换会
 *      悄悄改数，而计数器的用途正是「核对」，不是「大致看看」。只有画相对宽度条时才做
 *      浮点除法，且只在 15 位以内做。
 *   2. 全 0 的块仍然渲染每一行，然后补一句解释。一张被隐藏的表看起来像「没有计数器」，
 *      而那是另一个断言。
 */
import type { DiagnosticsReport } from './client';
import { compareDecimalStrings, sortCountersDesc } from './summary';

/**
 * 操作耗时表：宿主给的名字、宿主给的十进制字符串，只把顺序按数值降序重排。
 *
 * 每条右边一根细条表示它在这组里的相对占比。宽度用百分比，而百分比需要除法 ——
 * 只在 15 位以内做（`2^53` 安全区），更长的值不画条：宁可少一根条，也不让一个
 * 被浮点截断的比例看起来像证据。
 */
export function SortedOperations({ rows }: { readonly rows: DiagnosticsReport['operations'] }) {
  const sorted = sortCountersDesc(rows);
  const allZero = sorted.every((row) => row.value === '0');
  const widest = sorted.reduce<string>(
    (best, row) => (compareDecimalStrings(row.value, best) > 0 ? row.value : best),
    '0',
  );
  const canScale = widest.replace(/^0+(?=\d)/, '').length <= 15 && widest !== '0';

  return (
    <div className="facts" data-testid="diagnostics-operations">
      <h3>生命周期计数（耗时降序）</h3>
      <table className="facts__table">
        <tbody>
          {sorted.map((row) => {
            const ratio = canScale
              ? Math.max(2, Math.round((Number(row.value) / Number(widest)) * 100))
              : 0;
            return (
              <tr key={row.name} data-testid={`diagnostics-operation-${row.name}`}>
                <th scope="row">
                  <code>{row.name}</code>
                </th>
                <td className="facts__u64" data-value={row.value}>
                  {row.value}
                  {ratio > 0 ? (
                    <span className="diag-bar" style={{ width: `${ratio}%` }} aria-hidden="true" />
                  ) : null}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
      {allZero ? (
        <p className="hint" data-testid="diagnostics-operations-zero">
          生命周期计数全为 0：本进程还没有打开过世界。
        </p>
      ) : null}
    </div>
  );
}

/**
 * 计数块：API 的顺序、API 的名字、API 的十进制字符串。
 *
 * 参数化是为了让「冻结计数器」与「生命周期计数」共用同一份渲染，而不是复制两份之后
 * 慢慢分叉：这两张表的语义必须是同一个，否则同一份数据在两处会显示成两种东西。
 */
export function CounterTable({
  title,
  testId,
  rowTestIdPrefix,
  zeroNoteTestId,
  zeroNote,
  rows,
}: {
  readonly title: string;
  readonly testId: string;
  readonly rowTestIdPrefix: string;
  readonly zeroNoteTestId: string;
  readonly zeroNote: string;
  readonly rows: readonly { readonly name: string; readonly value: string }[];
}) {
  const allZero = rows.every((row) => row.value === '0');
  return (
    <div className="facts" data-testid={testId}>
      <h3>{title}</h3>
      <table className="facts__table">
        <tbody>
          {rows.map((row) => (
            <tr key={row.name} data-testid={`${rowTestIdPrefix}-${row.name}`}>
              <th scope="row">
                <code>{row.name}</code>
              </th>
              <td className="facts__u64" data-value={row.value}>
                {row.value}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      {allZero ? (
        <p className="hint" data-testid={zeroNoteTestId}>
          {zeroNote}
        </p>
      ) : null}
    </div>
  );
}
