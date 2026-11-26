/**
 * 「这次传输走到哪一步了」—— 下载的**结果**这一职责。
 *
 * 状态行、进度条、停滞提示、成功清单、取消提示、失败解释，六块放在一起是因为它们回答的是
 * 同一个问题，而且**同时最多只有一种**该被强调：一次 running 的传输没有可读的 sha256，
 * 一次失败的传输也没有值得读的百分比。把它们分散到不同文件，会让「现在到底该显示哪一块」
 * 这个判断没有落点。
 *
 * 所有文案都遵守本仓的一条硬规则：**空 ≠ 失败**。没有路径、没有摘要、没有 correlation id
 * 都写成「后端没有报告 X」，而不是渲染成空白 —— 空白会让人分不清是没数据还是页面坏了。
 */
import type { ModelDownloadFailure } from './failureCopy';
import { STATE_LABEL, progressPercent } from './protocol';
import type { ModelDownloadStatus } from './protocol';

export interface DownloadStatusProps {
  readonly status: ModelDownloadStatus;
  readonly failure: ModelDownloadFailure | null;
  readonly stalled: boolean;
  /** 停滞提示里的「重试」：先停掉卡住的那一次，再用同一条记录重来。 */
  readonly onRetryStalled: () => void;
}

export function DownloadStatus({ status, failure, stalled, onRetryStalled }: DownloadStatusProps) {
  const percent = progressPercent(status);

  return (
    <>
      {/* 状态行与百分比分开，是有意的：一次失败的下载没有值得读的百分比，一次进行中
          的下载也还没有结果。 */}
      <p className="model-download__state" data-testid="model-download-state">
        {STATE_LABEL[status.state]}
      </p>

      {/* `fraction_milli` 是千分之一，源站没声明长度时可能缺席；「100%」必须来自后端
          自己的算术，面板不拿可能出现精度问题的 total 去做除法。 */}
      <progress
        className="model-download__bar"
        data-testid="model-download-progressbar"
        max={100}
        value={percent ?? 0}
      />
      <p className="model-download__progress" data-testid="model-download-progress">
        {percent === null ? '进度未知（源站未声明长度）' : `${percent}%`}
        {`（${status.downloaded_bytes} / ${status.total_bytes ?? '未知'} 字节）`}
      </p>

      {/* 「还没开始」是一种明确的状态，不是缺数据。这一句只在 idle 出现，且必须与
          失败块区分开。 */}
      {status.state === 'idle' ? (
        <p className="hint" data-testid="model-download-idle-note">
          还没有开始任何下载。这是「还没开始」，不是「读不出来」—— 上面的四个字段填好之后，
          按下「开始下载」才会去碰宿主。
        </p>
      ) : null}

      {stalled ? (
        <p className="model-stalled" data-testid="model-download-stalled">
          已经连续多次采样收到的字节数没有变化（仍是 {status.downloaded_bytes} 字节）。
          这可能是链路太慢，也可能是连接卡住了；面板不会替你取消，你可以继续等，或者重试 / 取消。
          <button
            type="button"
            className="button button--quiet"
            data-testid="model-download-stalled-retry"
            onClick={onRetryStalled}
          >
            重试
          </button>
        </p>
      ) : null}

      {status.state === 'succeeded' ? (
        <dl className="model-download__result" data-testid="model-download-result">
          <dt>文件</dt>
          {/* 路径是「磁盘上真的落了东西」的证据；一个只说「完成」的面板会让人自己去找。 */}
          <dd data-testid="model-download-path" title={status.target_path ?? undefined}>
            {status.target_path ?? '（后端没有报告路径）'}
          </dd>
          <dt>校验通过的 sha256</dt>
          <dd data-testid="model-download-sha256-actual" title={status.sha256 ?? undefined}>
            {status.sha256 ?? '（后端没有报告摘要）'}
          </dd>
          <dt>大小</dt>
          <dd className="model-download__num" data-testid="model-download-bytes">
            {status.downloaded_bytes} 字节
          </dd>
          {/* 续传值得明说：它解释了为什么一个几 GB 的文件几秒就下完了。 */}
          <dt>本次续传起点</dt>
          <dd className="model-download__num" data-testid="model-download-resumed">
            {status.resumed_from_bytes} 字节
          </dd>
        </dl>
      ) : null}

      {status.state === 'cancelled' ? (
        <p className="panel__note" data-testid="model-download-cancelled">
          已停止，<code>.part</code> 里保留了 {status.downloaded_bytes} 字节；再次开始下载会从这里续传。
        </p>
      ) : null}

      {failure !== null ? (
        <div className="panel__error" data-testid="model-download-error" role="alert">
          {/* 错误码单独成元素并原样渲染：英文的「下载失败」是一句总结，而这一页的职责
              是证据。 */}
          <p>
            <code data-testid="model-download-error-code">{failure.code}</code> <strong>{failure.title}</strong>
          </p>
          <p data-testid="model-download-error-explanation">{failure.explanation}</p>
          <p data-testid="model-download-error-recovery">{failure.recovery}</p>
          <p data-testid="model-download-error-detail">{failure.detail}</p>
          {failure.correlationId === '' ? null : (
            <p data-testid="model-download-error-correlation">
              correlation id：
              <span className="model-download__id" title={failure.correlationId}>
                {failure.correlationId}
              </span>
            </p>
          )}
        </div>
      ) : null}
    </>
  );
}
