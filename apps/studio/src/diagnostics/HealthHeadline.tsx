/**
 * 诊断页的「指标区」：本机采样的四个大数，加上同一组数字的明细表。
 *
 * 这两块放在一个文件里，因为它们读的是同一个 `report.sample`，回答的是同一个问题
 * 「这台机器现在什么样子」，只是一个为了让人一眼看出、一个为了让人核对单位与平台。
 * 拆成两个文件会让「缺失写宿主未提供」这条规则出现两次实现，而它一旦分叉，卡片写
 * 「未提供」、表格写「0」，读者就不知道该信哪一边。
 *
 * 两条渲染规则：
 *
 *   1. 缺失一律写 `SAMPLE_NOT_PROVIDED`（宿主未提供）。采样在某个平台不可用时，0 会被
 *      读成「没有占用」，那是另一个断言。
 *   2. RSS 同时给精确字节与换算值：换算值只为可读，精确值才是证据（`humanBytes` 在数字
 *      过长时返回 null，那时只写字节，不写一个被截断的近似值）。
 */
import type { DiagnosticsReport } from './client';
import { cpuFieldLabel, humanBytes } from './summary';

/** 采样缺失时的统一措辞：说明「宿主没有提供」，而不是给一个数。 */
export const SAMPLE_NOT_PROVIDED = '宿主未提供';

/**
 * 四个大数：让人一眼看出这台机器现在什么样子。
 *
 * 数字用等宽字体与表格数字（样式在 diagnostics.css 的 `.diag-panel` 段），卡片宽度变化时
 * 不会左右跳。
 */
export function HealthHeadline({ report }: { readonly report: DiagnosticsReport }) {
  const sample = report.sample;
  const cards: readonly {
    readonly key: string;
    readonly label: string;
    readonly value: string | null;
    readonly exact: string | null;
  }[] = [
    {
      key: 'rss',
      label: '常驻内存（RSS）',
      value: sample.rss_bytes === null ? null : `${sample.rss_bytes} 字节`,
      exact: sample.rss_bytes === null ? null : humanBytes(sample.rss_bytes),
    },
    { key: 'handles', label: '句柄数', value: sample.handle_count, exact: null },
    { key: 'threads', label: '线程数', value: sample.thread_count, exact: null },
    {
      key: 'cpu',
      label: 'CPU 占用',
      value: sample.cpu_percent_milli === null ? null : cpuFieldLabel(sample.cpu_percent_milli),
      exact: null,
    },
  ];

  return (
    <div className="diag-headline" data-testid="diagnostics-headline">
      {cards.map((card) => (
        <div className="diag-headline__card" key={card.key} data-testid={`diagnostics-headline-${card.key}`}>
          <p className="diag-headline__label">{card.label}</p>
          <p
            className={
              card.value === null
                ? 'diag-headline__value diag-headline__value--missing'
                : 'diag-headline__value'
            }
            /* 长值（例如超大 RSS 字节数）在卡片里折行，鼠标悬停给出完整值。 */
            title={card.value ?? SAMPLE_NOT_PROVIDED}
          >
            {card.value ?? SAMPLE_NOT_PROVIDED}
          </p>
          {card.exact === null ? null : <p className="diag-headline__exact">≈ {card.exact}</p>}
        </div>
      ))}
      {sample.unavailable_reason === null ? null : (
        <p className="hint" data-testid="diagnostics-headline-reason">
          {sample.platform} 上这些采样不可用：{sample.unavailable_reason}
        </p>
      )}
    </div>
  );
}

/**
 * 四个采样，缺失时明确写「不可用」而不是 0。
 *
 * 与卡片的分工：卡片是「一眼」，这张表是「单位与平台」。表里保留原始数字（RSS 用字节、
 * CPU 用千分之一百分点），因为换算之后就不再是可核对的值。
 */
export function SampleBlock({ report }: { readonly report: DiagnosticsReport }) {
  const sample = report.sample;
  const fields: readonly { readonly key: string; readonly label: string; readonly value: string | null }[] = [
    { key: 'rss', label: 'RSS', value: sample.rss_bytes },
    { key: 'handles', label: '句柄数', value: sample.handle_count },
    { key: 'threads', label: '线程数', value: sample.thread_count },
    { key: 'cpu', label: 'CPU', value: sample.cpu_percent_milli },
  ];

  return (
    <div className="facts" data-testid="diagnostics-sample">
      <h3>本机进程采样</h3>
      <table className="facts__table">
        <tbody>
          {fields.map((field) => (
            <tr key={field.key} data-testid={`diagnostics-sample-${field.key}`}>
              <th scope="row">{field.label}</th>
              <td className="facts__u64" data-value={field.value ?? 'unavailable'}>
                {field.value === null ? '不可用' : fieldLabel(field.key, field.value)}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      {sample.unavailable_reason === null ? null : (
        <p className="hint" data-testid="diagnostics-sample-reason">
          {sample.platform}：{sample.unavailable_reason}
        </p>
      )}
      {sample.platform === report.platform ? null : (
        <p className="hint" data-testid="diagnostics-sample-platform">
          采样平台 {sample.platform} 与应用平台 {report.platform} 不一致。
        </p>
      )}
    </div>
  );
}

/** 原始数字的单位：RSS 用字节，CPU 用千分之一百分点。 */
function fieldLabel(key: string, value: string): string {
  switch (key) {
    case 'rss':
      return `${value} 字节`;
    case 'cpu':
      return `${value}（千分之一百分点）`;
    default:
      return value;
  }
}
