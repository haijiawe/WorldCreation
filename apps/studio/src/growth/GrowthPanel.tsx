/**
 * The growth-journal panel (JOB-0063): export one world's archive of what its beings wrote, and
 * say exactly what came back.
 *
 * # Four outcomes, deliberately not two
 *
 * The host can answer this command in four materially different ways, and collapsing any two of
 * them turns a bug report into a lie:
 *
 *   1. **rows were written** — report the counts and the two paths;
 *   2. **the world has a narrative database with nothing in it** — `narrative_rows = 0`,
 *      `reason = null`: the file exists and is empty;
 *   3. **every row was skipped** — `narrative_rows > 0` but `records_written = 0`: there was
 *      something to read, and none of it was about a being;
 *   4. **there is no narrative database yet** — `reason = narrative-store-missing`: the host
 *      deliberately did not create an empty `narrative.sqlite`, so it exported an empty archive.
 *
 * (2) and (4) both produce "0 records"; only (4) carries a reason. Telling a user "your world has no
 * story" when the code merely found no file is the defect this panel exists to avoid, so each of
 * the four renders its own copy and its own badge.
 *
 * # What this is not
 *
 * It is an archive export. No model is called, no training run starts, no tick advances — the host
 * writes two files from data it already has. The panel says so next to the button, because "growth
 * journal" invites exactly the opposite assumption.
 *
 * # Why nothing happens on mount
 *
 * The export writes to disk, so it must not run because a panel scrolled into view. It only runs
 * when the operator presses the button, which also keeps `WorldPage` mount-time behaviour free of
 * filesystem writes.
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
  /** Injected transport; production passes the Tauri client, tests pass a stub. */
  readonly client: GrowthClient;
  /** The world whose journal is exported. `null` disables the button rather than guessing. */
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
 * The four outcomes above, each with its own badge and copy.
 *
 * `verdict` is mirrored into `data-verdict` so a test can pin which story was told without
 * matching Chinese prose.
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
 * The failure card.
 *
 * Says out loud that no new file was written: the export is atomic, so the previous journal is
 * intact — but a failed export must never be read as "it exported nothing because there is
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
