/**
 * 成长日志面板（JOB-0063）：导出一个世界中其 beings 所写内容的归档，并
 * 准确说明返回了什么。
 *
 * # 四种结果，刻意不是两种
 *
 * 宿主对这条命令可以给出四种实质不同的回答，而把它们中的任意两种
 * 合并，就会把一份 bug 报告变成一句谎话：
 *
 *   1. **写入了行** —— 报告计数与两个路径；
 *   2. **该世界有叙事数据库但里面是空的** —— `narrative_rows = 0`、
 *      `reason = null`：文件存在且为空；
 *   3. **所有行都被跳过** —— `narrative_rows > 0` 但 `records_written = 0`：里面
 *      确有可读的东西，但没有一条是关于某个 being 的；
 *   4. **尚不存在叙事数据库** —— `reason = narrative-store-missing`：宿主
 *      刻意没有创建一个空的 `narrative.sqlite`，于是它导出了一份空归档。
 *
 * (2) 与 (4) 都会产出“0 条记录”；只有 (4) 携带 reason。在代码只是没找到文件时
 * 告诉用户“你的世界没有故事”，正是本面板要避免的缺陷，因此这四种
 * 结果各自渲染自己的文案与自己的徽标。
 *
 * # 这不是什么
 *
 * 它是一次归档导出。不调用任何模型，不启动训练，不推进任何 tick——宿主
 * 只是用它已经持有的数据写两个文件。面板在按钮旁边就这么说，因为“成长
 * 日志”恰恰会让人产生相反的联想。
 *
 * # 为什么挂载时不动作
 *
 * 导出会写盘，因此它不能因为面板被滚动到视野内就运行。它只在
 * 操作者按下按钮时运行，这也让 `WorldPage` 的挂载期行为不包含
 * 任何文件系统写入。
 */
import { useState } from 'react';

import {
  REASON_NARRATIVE_STORE_MISSING,
  type GrowthClient,
  type GrowthExportReport,
} from './client';
import { explainGrowthError, type GrowthFailure } from './errors';
import { GrowthSampleStream } from './GrowthSampleStream';

type Outcome =
  | { kind: 'idle' }
  | { kind: 'busy' }
  | { kind: 'done'; report: GrowthExportReport }
  | { kind: 'failed'; failure: GrowthFailure };

const IDLE: Outcome = { kind: 'idle' };

export interface GrowthPanelProps {
  /** 注入的传输层；生产环境传入 Tauri 客户端，测试传入桩实现。 */
  readonly client: GrowthClient;
  /** * 要导出其日志的那个世界。`null` 会禁用按钮，而不是去猜。 */
  readonly worldId: string | null;
}

export function GrowthPanel({ client, worldId }: GrowthPanelProps) {
  const [outcome, setOutcome] = useState<Outcome>(IDLE);

  const busy = outcome.kind === 'busy';

  const run = async () => {
    if (busy) {
      return;
    }
    if (worldId === null) {
      return;
    }
    setOutcome({ kind: 'busy' });
    try {
      const report = await client.export(worldId);
      setOutcome({ kind: 'done', report });
    } catch (error) {
      setOutcome({ kind: 'failed', failure: explainGrowthError(error) });
    }
  };

  return (
    <section className="panel" data-testid="panel-growth">
      <h2>成长档案导出</h2>
      <p className="panel__note">
        把这个世界已经发生过的叙事记录写成两份文件：<code>journal.jsonl</code>（每条一句）和{' '}
        <code>names.json</code>（subject id 到显示名的索引）。驱动它的是 <code>growth_export</code>。
      </p>
      <p className="hint" data-testid="growth-not-training">
        这是<strong>归档导出</strong>，不是训练，也不会调用任何模型：宿主只是把已有的叙事行读出来写成文件，
        不推进 tick，也不改变世界。
      </p>

      <div className="growth__actions">
        <button
          type="button"
          className="button"
          data-testid="growth-export"
          disabled={busy || worldId === null}
          onClick={() => {
            void run();
          }}
        >
          {busy ? '正在导出…' : '导出成长档案'}
        </button>
        {worldId === null ? (
          <p className="hint" data-testid="growth-no-world">
            还没有选中世界，导出按钮先禁用——它需要一个具体的 world id 才知道该读哪个目录。
          </p>
        ) : null}
      </div>

      {outcome.kind === 'idle' ? (
        <p className="hint" data-testid="growth-idle">
          还没有导出过。这个按钮会真的往磁盘上写文件，所以它不会在你打开页面时自己跑。
        </p>
      ) : null}

      {outcome.kind === 'busy' ? (
        <p className="panel__state" data-testid="growth-busy" aria-live="polite">
          正在导出，宿主正在读叙事库并写文件…
        </p>
      ) : null}

      {outcome.kind === 'failed' ? (
        <GrowthErrorCard failure={outcome.failure} onRetry={() => void run()} busy={busy} />
      ) : null}

      {outcome.kind === 'done' ? <Report report={outcome.report} /> : null}

      {/* 样本流在导出报告之后：先看整体写了什么，再逐行看这一页样本长什么样。 */}
      <GrowthSampleStream client={client} worldId={worldId} />
    </section>
  );
}

/**
 * 上面那四种结果，每种都有自己的徽标与文案。
 *
 * `verdict` 被镜像到 `data-verdict`，使测试可以钉住讲的是哪个故事
 * 而不必去匹配中文散文。
 */
type Verdict = 'written' | 'empty_store' | 'nothing_to_write' | 'no_store';

function verdictOf(report: GrowthExportReport): Verdict {
  if (report.reason === REASON_NARRATIVE_STORE_MISSING) {
    return 'no_store';
  }
  if (report.narrative_rows === 0) {
    return 'empty_store';
  }
  if (report.records_written === 0) {
    return 'nothing_to_write';
  }
  return 'written';
}

const VERDICT_BADGE: Record<Verdict, string> = {
  written: '已写出记录',
  empty_store: '叙事库是空的',
  nothing_to_write: '没有一行属于 being',
  no_store: '还没有叙事库',
};

const VERDICT_TITLE: Record<Verdict, string> = {
  written: '已导出',
  empty_store: '叙事库存在，但里面还没有任何一行',
  nothing_to_write: '有叙事行，但没有一行是 being 的',
  no_store: '这个世界还没有叙事数据库',
};

const VERDICT_EXPLANATION: Record<Verdict, string> = {
  written: '宿主办成了这件事：它把叙事行读出来，能对上 being 的写进 journal.jsonl，别的跳过。',
  empty_store:
    '宿主办成了这件事，但读到的叙事行是 0。narrative.sqlite 存在且能打开，只是里面还没有内容——' +
    '这跟“找不到叙事库”是两件事。',
  nothing_to_write:
    '宿主读到了叙事行，但每一行的 subject 都不是一个 being（可能是 creature，或者这个 id 在世界里已经不存在），' +
    '所以全部跳过，journal.jsonl 是空的。',
  no_store:
    '这个世界还没有 narrative.sqlite，宿主因此没有造一个空库，而是明确回了理由 narrative-store-missing：' +
    '空档案是它的正确回答，不是导出失败。',
};

function Report({ report }: { report: GrowthExportReport }) {
  const verdict = verdictOf(report);
  const skipped = report.skipped.subject_is_not_a_being + report.skipped.other_kind;
  return (
    <section
      className={verdict === 'written' ? 'growth__report' : 'growth__report growth__report--quiet'}
      data-testid="growth-report"
      data-verdict={verdict}
      aria-live="polite"
    >
      <p className="rows__head">
        <span className="badge" data-testid="growth-verdict">
          {VERDICT_BADGE[verdict]}
        </span>
        <strong data-testid="growth-title">{VERDICT_TITLE[verdict]}</strong>
      </p>
      <p data-testid="growth-explanation">{VERDICT_EXPLANATION[verdict]}</p>

      <dl className="facts" data-testid="growth-counts">
        <div className="facts__row">
          <dt>写入记录</dt>
          <dd className="facts__u64" data-testid="growth-written">
            {report.records_written}
          </dd>
        </div>
        <div className="facts__row">
          <dt>读到的叙事行</dt>
          <dd className="facts__u64" data-testid="growth-rows">
            {report.narrative_rows}
          </dd>
        </div>
        <div className="facts__row">
          <dt>跳过的行</dt>
          <dd className="facts__u64" data-testid="growth-skipped">
            {skipped}
          </dd>
        </div>
        <div className="facts__row">
          <dt>其中 subject 不是 being</dt>
          <dd className="facts__u64" data-testid="growth-skipped-not-being">
            {report.skipped.subject_is_not_a_being}
          </dd>
        </div>
        <div className="facts__row">
          <dt>其中其他原因</dt>
          <dd className="facts__u64" data-testid="growth-skipped-other">
            {report.skipped.other_kind}
          </dd>
        </div>
      </dl>
      <p className="hint" data-testid="growth-arithmetic">
        写入 {report.records_written} + 跳过 {skipped} = 叙事行 {report.narrative_rows}
        （每一行要么写进 journal，要么落进一个跳过桶，不会既不写也不报）。
      </p>

      <dl className="facts" data-testid="growth-paths">
        <div className="facts__row">
          <dt>journal.jsonl</dt>
          <dd>
            <code className="facts__path" data-testid="growth-journal-path">
              {report.journal_path}
            </code>
          </dd>
        </div>
        <div className="facts__row">
          <dt>names.json</dt>
          <dd>
            <code className="facts__path" data-testid="growth-names-path">
              {report.names_path}
            </code>
          </dd>
        </div>
        <div className="facts__row">
          <dt>世界</dt>
          <dd data-testid="growth-world">
            {report.world_name}（<code>{report.world_id}</code>）
          </dd>
        </div>
        {report.reason === null ? null : (
          <div className="facts__row">
            <dt>回执 reason</dt>
            <dd>
              <code data-testid="growth-reason">{report.reason}</code>
            </dd>
          </div>
        )}
      </dl>
    </section>
  );
}

/**
 * 失败卡片。
 *
 * 明说没有写入新文件：导出是原子的，因此先前的日志
 * 完好无损——但一次失败的导出绝不能读成“它什么都没导出，因为那里
 * nothing".
 */
function GrowthErrorCard({
  failure,
  onRetry,
  busy,
}: {
  failure: GrowthFailure;
  onRetry: () => void;
  busy: boolean;
}) {
  return (
    <section
      className="state-card state-card--danger"
      role="alert"
      data-testid="growth-error"
      data-kind={failure.kind}
      data-reason={failure.reason ?? ''}
    >
      <h3 data-testid="growth-error-title">{failure.title}</h3>
      <p data-testid="growth-error-explanation">{failure.explanation}</p>
      <p data-testid="growth-error-recovery">{failure.recovery}</p>
      <p className="error-line">
        <span className="error-line__label">错误码</span>
        <code className="error-line__code" data-testid="growth-error-code">
          {failure.code}
        </code>
      </p>
      <p className="error-line">
        <span className="error-line__label">details.reason</span>
        <code className="error-line__code" data-testid="growth-error-reason">
          {failure.reason ?? '（未提供）'}
        </code>
      </p>
      {failure.correlationId.trim() === '' ? null : (
        <p className="error-line">
          <span className="error-line__label">correlation id</span>
          <code data-testid="growth-error-correlation">{failure.correlationId}</code>
        </p>
      )}
      {failure.detail.trim() === '' ? null : (
        <p className="error-message" data-testid="growth-error-detail">
          {failure.detail}
        </p>
      )}
      <p className="hint" data-testid="growth-error-no-file">
        这次导出<strong>没有写成任何文件</strong>。导出是临时文件加改名，所以上一次成功的档案还在，
        但新文件没有落地——别把这里的失败读成“这个世界的叙事是空的”。
      </p>
      <button
        type="button"
        className="button"
        data-testid="growth-error-retry"
        disabled={busy}
        onClick={onRetry}
      >
        重新导出
      </button>
    </section>
  );
}
