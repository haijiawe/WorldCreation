/**
 * 诊断页（JOB-0030，CAP-114/115）：本进程数到了什么、最后一次失败在哪、以及一份
 * 可以交给支持人员的本地诊断包。
 *
 * 页面的三件事，按「先看什么」排序：
 *
 *   1. **健康画像**（这次新增）—— RSS / 句柄 / 线程 / CPU 四个数字放大成卡片。
 *      原来的四行采样表留在下面，因为它带着单位、平台与「不可用」的原因；卡片只
 *      负责让人一眼看出这台机器现在什么样子。缺失的指标写「宿主未提供」，绝不写 0：
 *      一个假的 0 会被当成「没有内存占用」读。
 *   2. **操作耗时按耗时降序**。宿主给的是固定顺序（`naming` 里的冻结列表），而读者
 *      打开这张表问的是「哪一步最慢」。排序是这一页做的重排，所以表头旁边写明了
 *      这是本页的排序，不是宿主的口径 —— 否则同一份数据在两个地方顺序不同会像缺陷。
 *   3. **一键复制摘要**。贴 issue 的人需要一段自带边界说明的纯文本（版本、平台、
 *      开关状态、脱敏条数），而不是让对面来猜。复制失败时摘要原文就展开在下面，
 *      手动选即可 —— 不假装成功。
 *
 * 三个不变式仍然成立：
 *
 *   1. 每个数字都是**本机采样的**；面板导语与页脚重复这条边界（不含用户正文、不含
 *      绝对路径、不上传）。
 *   2. 一个 0 渲染成 `0`，不渲染成猜测或占位符。空态存在的意义正是让一个刚启动的
 *      进程不显得忙碌。
 *   3. 错误环在线上是最旧在前，只在这里反转：读支持报告的人要最新的在最上面，而环
 *      本身对 `diagnostics.json` 必须保持追加语义。
 *
 * 本文件只做编排：读快照、持状态、把四块区域拼起来。四块区域的渲染与措辞各自住在
 * 自己的文件里（`HealthHeadline` 指标、`OperationCounters` 计数、`ErrorSection` 错误、
 * `PanelActions` 动作），日志在 `ActionLog`。于是「措辞」只有一处定义，「顺序」也只有
 * 本文件一处定义。
 *
 * 面板不持有任何世界状态、不接受 world id，只发两个请求：挂载/重读时的
 * `diagnostics_report`，以及按下按钮时的 `export_diagnostics`。
 */
import { useCallback, useEffect, useRef, useState } from 'react';

import { ActionLog, recordAction } from './ActionLog';
import type { DiagnosticsClient, DiagnosticsReport } from './client';
import { explainDiagnosticsError, explainDiagnosticsExportError } from './errors';
import { ErrorCount, ErrorRing } from './ErrorSection';
import { HealthHeadline, SampleBlock } from './HealthHeadline';
import { CounterTable, SortedOperations } from './OperationCounters';
import { CopySummary, ExportBlock, SwitchCard } from './PanelActions';
import type { CopyState, DiagnosticsExportState } from './PanelActions';
import { buildDiagnosticsSummary, copyToClipboard } from './summary';
import './diagnostics.css';
import { PanelStatus } from '../pages/panelStates';
import type { ProjectionFailure } from '../projection/errors';

// 公开面不变：这几个符号原先就从这个模块导出，别处（含测试）按原路径引用。
export { VISIBLE_ERRORS } from './ErrorSection';
export { SAMPLE_NOT_PROVIDED } from './HealthHeadline';
export type { DiagnosticsExportState } from './PanelActions';

export type DiagnosticsPanelState =
  | { readonly status: 'loading' }
  | { readonly status: 'empty' }
  | { readonly status: 'ready'; readonly report: DiagnosticsReport }
  | { readonly status: 'error'; readonly failure: ProjectionFailure };

export interface DiagnosticsPanelProps {
  readonly client: DiagnosticsClient;
}

export function DiagnosticsPanel({ client }: DiagnosticsPanelProps) {
  const [state, setState] = useState<DiagnosticsPanelState>({ status: 'loading' });
  const [exportState, setExportState] = useState<DiagnosticsExportState>({ status: 'idle' });
  const [copyState, setCopyState] = useState<CopyState>({ status: 'idle' });
  /** 单调令牌：只有仍是最新的响应才会被应用。 */
  const tokenRef = useRef(0);

  const run = useCallback(async (): Promise<void> => {
    const token = tokenRef.current + 1;
    tokenRef.current = token;
    setState({ status: 'loading' });
    setCopyState({ status: 'idle' });

    try {
      const report = await client.readReport();
      if (tokenRef.current !== token) {
        return;
      }
      setState(isEmpty(report) ? { status: 'empty' } : { status: 'ready', report });
    } catch (error: unknown) {
      if (tokenRef.current !== token) {
        return;
      }
      setState({ status: 'error', failure: explainDiagnosticsError(error) });
    }
  }, [client]);

  useEffect(() => {
    void run();
    // 卸载时作废在途响应：迟到的答案不能写进一个已经消失的面板。
    return () => {
      tokenRef.current += 1;
    };
  }, [run]);

  const reload = useCallback(() => {
    void run();
  }, [run]);

  const exportPackage = useCallback(async (): Promise<void> => {
    // 新的导出先清掉上一次的结果：一个旧的「成功路径」不该留在一个随后失败的新
    // 尝试底下。
    setExportState({ status: 'pending' });
    try {
      const report = await client.exportPackage();
      setExportState({ status: 'success', report });
      // 只有写成功才记日志：失败已经在错误块里带着稳定码展示过了。
      recordAction({
        scope: 'diagnostics',
        title: '导出诊断包',
        detail: `${report.directory} · ${report.file_count} 个文件 · ${report.bytes_written} 字节`,
      });
    } catch (error: unknown) {
      setExportState({ status: 'failure', failure: explainDiagnosticsExportError(error) });
    }
  }, [client]);

  const report = state.status === 'ready' ? state.report : null;

  const copySummary = useCallback(async (): Promise<void> => {
    if (report === null) {
      return;
    }
    const text = buildDiagnosticsSummary(report);
    const outcome = await copyToClipboard(text);
    setCopyState({ status: outcome, chars: text.length });
  }, [report]);

  return (
    <section className="panel diag-panel" data-testid="panel-diagnostics">
      <h2>诊断</h2>
      <p className="panel__note" data-testid="diagnostics-scope-note">
        <strong>这里的数据是本地采样的，不含用户正文。</strong>{' '}
        计数器来自本进程的 <code>app-api</code> 内存计数，采样来自本机进程（RSS / 句柄 / 线程 / CPU），
        错误环只保留稳定错误码与 correlation id。诊断包只写到本机数据目录，
        <strong>不会上传到任何地方</strong>；包内的用户名与绝对路径已按规则替换为占位符。
      </p>

      <PanelStatus
        panel="diagnostics"
        state={state}
        loadingText="正在读取本地诊断…"
        emptyText="还没有任何诊断数据：本进程还没有走过真实调用路径，错误环也是空的。"
        onReload={reload}
      />

      {report === null ? null : (
        <>
          <HealthHeadline report={report} />
          <p className="diag-sort">
            <span className="diag-sort__tag" data-testid="diagnostics-operations-sorted">
              按耗时降序
            </span>
            宿主给的是固定顺序；这张表按数值重新排过，最慢的在最上面。
          </p>
          <SortedOperations rows={report.operations} />
          <CounterTable
            title="冻结计数器（§4.4）"
            testId="diagnostics-metrics"
            rowTestIdPrefix="diagnostics-metric"
            zeroNoteTestId="diagnostics-metrics-zero"
            zeroNote="计数器全为 0：本进程还没有走真实调用路径。"
            rows={report.metrics}
          />
          <ErrorCount report={report} />
          <ErrorRing errors={report.errors} />
          <SampleBlock report={report} />
          <SwitchCard report={report} />
          <CopySummary report={report} state={copyState} onCopy={copySummary} />
          <div className="pager">
            <button type="button" className="button" data-testid="diagnostics-reload" onClick={reload}>
              重新采样
            </button>
          </div>
        </>
      )}

      <ExportBlock
        state={exportState}
        disabled={state.status !== 'ready'}
        disabledReason={exportDisabledReason(state)}
        onExport={exportPackage}
      />

      <ActionLog scope="diagnostics" />

      <p className="panel__footer" data-testid="diagnostics-footer">
        数据来源：本机进程采样 + <code>app-api</code> 进程内计数器；时间为采样时刻。
        不含用户正文、不含绝对路径（已脱敏）、不会联网上报。
      </p>
    </section>
  );
}

/**
 * 导出按钮为什么按不下去 —— 三种原因必须分开说。
 *
 * 「还没读」「确实没有数据」「读失败了」是三种不同的事。共用一句「不可用」会让
 * 「空」与「失败」在页面上变成同一种东西，而本仓的原则正好相反：空 ≠ 失败。
 */
function exportDisabledReason(state: DiagnosticsPanelState): string | null {
  switch (state.status) {
    case 'loading':
      return '报告还在读：此刻不知道诊断开关是开是关，导出先禁用（否则只会白挨一次宿主拒绝）。';
    case 'empty':
      return '现在没有可导出的数据：计数器与错误环都是空的（这是「空」，不是「读不出来」）。';
    case 'error':
      return '报告读不出来：先解决上面的读取失败，再导出（「读不出来」和「没有数据」是两件事）。';
    case 'ready':
      return null;
  }
}

/**
 * 「什么都还没发生」：每个计数器都是 0，错误环也是空的。
 *
 * 刻意保守 —— 只要有一个非零计数器或一条错误，面板就有真实可写的东西，把它藏进空态
 * 就是丢证据。
 */
function isEmpty(report: DiagnosticsReport): boolean {
  const counters = [...report.metrics, ...report.operations];
  return report.errors.length === 0 && counters.every((counter) => counter.value === '0');
}