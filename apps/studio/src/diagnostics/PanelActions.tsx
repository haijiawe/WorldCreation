/**
 * 诊断页的「动作区」：面板上三处人机交界 —— 开关状态卡、复制摘要、导出诊断包。
 *
 * 为什么这三块住在一个文件，而不是各自一个文件：它们都不是数据表，而是**面板与外部世界
 * 的交界**（读状态、写剪贴板、写磁盘），共享同一条规则 —— 每一处都必须能说清
 * 「成功/失败/还没开始」，并且失败要带着稳定码。把这条规则写三遍，它就会分叉成三种措辞，
 * 而支持对话最怕的正是「同一件事在页面上有两种说法」。
 *
 * 导出的状态形状也定义在这里（`DiagnosticsExportState`），因为它就是这块按钮的状态机，
 * 面板只负责持有它。
 */
import type { DiagnosticsExportReport, DiagnosticsReport } from './client';
import type { ProjectionFailure } from '../projection/errors';
import { buildDiagnosticsSummary } from './summary';

/** 复制摘要的结果。`manual` 表示没能写进剪贴板，摘要原文留给用户自己选。 */
export type CopyState =
  | { readonly status: 'idle' }
  | { readonly status: 'copied'; readonly chars: number }
  | { readonly status: 'manual'; readonly chars: number };

/** 导出诊断包的三种结果，加上「还没开始」。 */
export type DiagnosticsExportState =
  | { readonly status: 'idle' }
  | { readonly status: 'pending' }
  | { readonly status: 'success'; readonly report: DiagnosticsExportReport }
  | { readonly status: 'failure'; readonly failure: ProjectionFailure };

/**
 * 诊断开关：这是一条**状态**，不是一个控件。
 *
 * 开关由宿主持有（`set_ai_enabled` 那类命令才有写入路径，诊断开关没有对应的 UI 命令），
 * 所以这里不放假开关。关着的时候整条换成警示色：它是「你以为有数据、其实没有」最常
 * 见的来源。
 */
export function SwitchCard({ report }: { readonly report: DiagnosticsReport }) {
  return (
    <div
      className={report.enabled ? 'diag-switch' : 'diag-switch diag-switch--off'}
      data-testid="diagnostics-switch"
    >
      <p className="rows__meta" data-testid="diagnostics-enabled">
        诊断开关：<strong>{report.enabled ? '已开启' : '已关闭'}</strong>
        {' '}· 应用版本 <span className="facts__u64">{report.app_version}</span>
        {' '}· 平台 <span className="facts__u64">{report.platform}</span>
        {' '}· 已脱敏 {report.redaction.applied} 处
        {report.redaction.rules.length > 0 ? `（${report.redaction.rules.join('、')}）` : ''}
      </p>
      <p className="diag-switch__state">
        {report.enabled
          ? '开启时才会计数与采样；关闭后诊断包会被宿主拒绝导出。'
          : '已关闭：上面的数字是关闭之前留下的，导出诊断包会被宿主拒绝（diagnostics-disabled）。'}
      </p>
    </div>
  );
}

/**
 * 复制摘要：一个按钮、一句结果、一段兜底原文。
 *
 * 摘要在按钮按下时才生成（它包含当前时刻，也正是用户想要的那份快照）。写不进剪贴板
 * 时状态行直说「请手动复制」，而 `<pre>` 一直都在 DOM 里 —— `<details>` 只是视觉折叠，
 * 所以任何情况下都能选中这段文字。
 */
export function CopySummary({
  report,
  state,
  onCopy,
}: {
  readonly report: DiagnosticsReport;
  readonly state: CopyState;
  readonly onCopy: () => Promise<void>;
}) {
  const text = buildDiagnosticsSummary(report);
  return (
    <div className="diag-summary" data-testid="diagnostics-copy-block">
      <button
        type="button"
        className="button"
        data-testid="diagnostics-copy-summary"
        onClick={() => {
          void onCopy();
        }}
      >
        复制诊断摘要
      </button>
      {state.status === 'copied' ? (
        <p className="diag-summary__status" data-testid="diagnostics-copy-status" aria-live="polite">
          已复制到剪贴板（{state.chars} 字符）：可直接贴进 issue。
        </p>
      ) : null}
      {state.status === 'manual' ? (
        <p className="diag-summary__status" data-testid="diagnostics-copy-status" aria-live="polite">
          无法写入剪贴板：摘要已在下方「摘要原文」里，请手动复制（共 {state.chars} 字符）。
        </p>
      ) : null}
      <details data-testid="diagnostics-summary-details">
        <summary>摘要原文（纯文本，不含用户正文）</summary>
        <pre className="diag-summary__text" data-testid="diagnostics-summary-text">
          {text}
        </pre>
      </details>
    </div>
  );
}

/**
 * 面板里唯一的写操作，带着它的三种状态。
 *
 * 不在 `ready` 时按钮禁用：报告还在读的时候面板并不知道开关是开还是关，此时导出是
 * 一次可以避免的拒绝。禁用必须**同时说明是哪种原因** —— 「还没读」「确实没有数据」
 * 「读失败了」是三种不同的事，共用一句「不可用」就等于把空态和失败态混成一个。
 */
export function ExportBlock({
  state,
  disabled,
  disabledReason,
  onExport,
}: {
  readonly state: DiagnosticsExportState;
  readonly disabled: boolean;
  /** 禁用时显示的原因；`null` 表示没有可说的（按钮可用）。 */
  readonly disabledReason: string | null;
  readonly onExport: () => Promise<void>;
}) {
  const pending = state.status === 'pending';
  return (
    <div className="panel__state" data-testid="diagnostics-export-block">
      <button
        type="button"
        className="button"
        data-testid="diagnostics-export"
        disabled={disabled || pending}
        onClick={() => {
          void onExport();
        }}
      >
        {pending ? '正在导出…' : '导出诊断包'}
      </button>
      {disabled && disabledReason !== null ? (
        <p className="hint" data-testid="diagnostics-export-blocked">
          {disabledReason}
        </p>
      ) : null}
      {pending ? (
        <p className="hint" data-testid="diagnostics-export-pending" aria-live="polite">
          正在导出诊断包…
        </p>
      ) : null}
      {state.status === 'success' ? (
        <div data-testid="diagnostics-export-success">
          <p className="hint">
            诊断包已写入本机（{state.report.file_count} 个文件，{state.report.bytes_written} 字节）：
          </p>
          <p>
            <code
              className="facts__path"
              data-testid="diagnostics-export-path"
              title={state.report.directory}
            >
              {state.report.directory}
            </code>
          </p>
          <p className="rows__meta">
            字节数{' '}
            <span className="facts__u64" data-testid="diagnostics-export-bytes">
              {state.report.bytes_written}
            </span>{' '}
            · 内容哈希{' '}
            <span
              className="facts__path"
              data-testid="diagnostics-export-hash"
              title={state.report.content_hash}
            >
              {state.report.content_hash}
            </span>{' '}
            · 已脱敏 {state.report.redactions} 处
          </p>
        </div>
      ) : null}
      {state.status === 'failure' ? (
        <div className="state-card state-card--danger" data-testid="diagnostics-export-error">
          <h3>{state.failure.title}</h3>
          <p>{state.failure.explanation}</p>
          <p className="hint">{state.failure.recovery}</p>
          <p className="error-line">
            <span className="error-line__label">稳定码</span>
            <code className="error-line__code" data-testid="diagnostics-export-error-code">
              {state.failure.code}
            </code>
            {state.failure.correlationId.trim() === '' ? null : (
              <>
                <span className="error-line__label">correlation id</span>
                <code
                  className="correlation__value"
                  data-testid="diagnostics-export-error-correlation"
                  title={state.failure.correlationId}
                >
                  {state.failure.correlationId}
                </code>
              </>
            )}
          </p>
        </div>
      ) : null}
    </div>
  );
}
