/**
 * The advance control (JOB-0064): run ticks on the open world and report where it landed.
 *
 * # Why this panel exists at all
 *
 * Every other panel in Studio reads. Before this one there was no way to make a world *move* from
 * the UI, so a fresh save sat at tick 0 forever and everything downstream (projection, growth,
 * narrative) described a still life. `advance_world` is the only command that writes a world, and
 * this is its only control.
 *
 * # The one outcome that is neither success nor failure
 *
 * `advance_world` stops at its own deadline and answers with whatever it completed. Asking for
 * 1,000 ticks on a machine that needs 30 ms per tick gets a report whose `to_tick` is below
 * `from_tick + 1000`. That is **not** an error: ticks that committed are history, and the save
 * after them succeeded. Collapsing it into "done" would overstate what happened; collapsing it
 * into "failed" would invite a retry that advances the world again. So it gets its own verdict,
 * `partial`, and the panel prints both numbers.
 *
 * # Why nothing happens on mount
 *
 * Advancing writes: it moves the clock, appends events and commits a snapshot. It must never run
 * because a panel scrolled into view, so it runs only on a click.
 *
 * # Why the buttons are not a number input
 *
 * A free-form tick count invites `100000` (refused) and `1.5` (refused) and `-1` (refused), each a
 * round trip that ends in an error the user could not have predicted. The four steps below are the
 * ones the host is measured to answer inside its budget; each is a single click.
 */
import { useState } from 'react';

import {
  ADVANCE_MAX_TICKS,
  ticksRun,
  type AdvanceClient,
  type AdvanceReport,
} from './client';
import { explainAdvanceError, type AdvanceFailure } from './errors';

/**
 * The offered steps.
 *
 * `1000` equals `ADVANCE_MAX_TICKS` on purpose: the largest step the UI offers is exactly the
 * largest the host accepts, so no button can produce `advance_too_many_ticks`.
 */
const STEPS: readonly number[] = [1, 10, 100, 1000];

type Outcome =
  | { kind: 'idle' }
  | { kind: 'busy'; ticks: number }
  | { kind: 'done'; report: AdvanceReport; requested: number }
  | { kind: 'failed'; failure: AdvanceFailure; requested: number };

const IDLE: Outcome = { kind: 'idle' };

export interface AdvanceControlProps {
  /** Injected transport; production passes the Tauri client, tests pass a stub. */
  readonly client: AdvanceClient;
  /** The world to advance. `null` disables every button rather than guessing. */
  readonly worldId: string | null;
  /**
   * Called after a successful advance with the world's new tick, as the host's decimal string.
   *
   * The string, not a number, because that is the currency every projection row uses for ticks:
   * a caller that wants to refetch something gets an id it can compare without converting.
   */
  readonly onAdvanced?: (tick: string) => void;
}

export function AdvanceControl({ client, worldId, onAdvanced }: AdvanceControlProps) {
  const [outcome, setOutcome] = useState<Outcome>(IDLE);

  const busy = outcome.kind === 'busy';

  const run = async (ticks: number) => {
    if (busy) {
      return;
    }
    if (worldId === null) {
      return;
    }
    setOutcome({ kind: 'busy', ticks });
    try {
      const report = await client.advance(worldId, ticks);
      setOutcome({ kind: 'done', report, requested: ticks });
      // Only after the report decoded: a callback fired on a report that failed its own contract
      // would hand the caller a tick that never existed.
      onAdvanced?.(report.to_tick);
    } catch (error) {
      setOutcome({ kind: 'failed', failure: explainAdvanceError(error), requested: ticks });
    }
  };

  return (
    <section className="panel" data-testid="panel-advance">
      <h2>推进世界</h2>
      <p className="panel__note">
        在当前世界里跑若干个 tick，然后把新的 tick 告诉面板。驱动它的是 <code>advance_world</code>
        ——宿主唯一一条<strong>写</strong>世界的命令。
      </p>
      <p className="hint" data-testid="advance-not-reading">
        推进不是查询：它会让时钟前进、追加事件，并在结束前提交一次快照。所以它只在你点击时发生，
        打开页面不会自己跑。
      </p>

      <div className="advance__actions" data-testid="advance-steps">
        {STEPS.map((ticks) => (
          <button
            key={ticks}
            type="button"
            className="button"
            data-testid={`advance-${ticks}`}
            disabled={busy || worldId === null}
            onClick={() => {
              void run(ticks);
            }}
          >
            {`+${ticks} tick`}
          </button>
        ))}
        {worldId === null ? (
          <p className="hint" data-testid="advance-no-world">
            还没有选中世界，推进按钮先禁用——它需要一个具体的 world id 才知道该推进哪个目录。
          </p>
        ) : null}
      </div>

      <p className="hint" data-testid="advance-cap">
        {`单次最多 ${ADVANCE_MAX_TICKS} tick；要更长的推进就多点几次，每次都会从上次停下的 tick 继续。`}
      </p>

      {outcome.kind === 'idle' ? (
        <p className="hint" data-testid="advance-idle">
          还没有推进过。点上面任意一个按钮都会真的改变世界并落盘。
        </p>
      ) : null}

      {outcome.kind === 'busy' ? (
        <p className="panel__state" data-testid="advance-busy" aria-live="polite">
          {`正在推进 ${outcome.ticks} tick，宿主正在跑模拟并提交快照…`}
        </p>
      ) : null}

      {outcome.kind === 'failed' ? (
        <AdvanceErrorCard failure={outcome.failure} />
      ) : null}

      {outcome.kind === 'done' ? (
        <Report report={outcome.report} requested={outcome.requested} />
      ) : null}
    </section>
  );
}

/**
 * How much of the request actually ran, as a story a test can pin.
 *
 * `complete` — every requested tick committed.
 * `partial` — the host's deadline stopped the loop; `to_tick - from_tick` is what committed.
 * `nothing` — the report says the clock did not move at all. The host does not answer 0 ticks
 * (it refuses them), so this only happens if a world's tick failed inside a slice and the host
 * still reported; it is worth its own badge rather than being folded into `partial`.
 */
type Verdict = 'complete' | 'partial' | 'nothing';

function verdictOf(report: AdvanceReport, requested: number): Verdict {
  const ran = ticksRun(report);
  if (ran === 0) {
    return 'nothing';
  }
  return ran >= requested ? 'complete' : 'partial';
}

const VERDICT_BADGE: Record<Verdict, string> = {
  complete: '已推进',
  partial: '只推进了一部分',
  nothing: '时钟没有前进',
};

const VERDICT_TITLE: Record<Verdict, string> = {
  complete: '世界按请求前进了',
  partial: '世界前进了，但没走完这一次请求的 tick',
  nothing: '世界没有前进',
};

const VERDICT_EXPLANATION: Record<Verdict, string> = {
  complete:
    '宿主办成了这件事：它跑完了请求的 tick，把新状态写进快照，然后回报了新的 tick 与状态 hash。' +
    '下面的 tick 就是下一次推进的起点。',
  partial:
    '宿主办成了这件事，但它在自己的截止时间前只跑完了部分 tick 就回报了。已经跑完的 tick 是既成事实，' +
    '也已经落盘——所以这里既不是失败，也不能说“做完了”。想继续就再点一次，会从现在的 tick 接着走。',
  nothing:
    '宿主回报了推进，但前后的 tick 是同一个。这不该发生在正常的推进请求上（0 tick 会被直接拒绝），' +
    '所以这里显示的是它回报的原样数字，而不是假装世界动了。',
};

function Report({ report, requested }: { report: AdvanceReport; requested: number }) {
  const verdict = verdictOf(report, requested);
  const ran = ticksRun(report);
  return (
    <section
      className={verdict === 'complete' ? 'advance__report' : 'advance__report advance__report--quiet'}
      data-testid="advance-report"
      data-verdict={verdict}
      aria-live="polite"
    >
      <p className="rows__head">
        <span className="badge" data-testid="advance-verdict">
          {VERDICT_BADGE[verdict]}
        </span>
        <strong data-testid="advance-title">{VERDICT_TITLE[verdict]}</strong>
      </p>
      <p data-testid="advance-explanation">{VERDICT_EXPLANATION[verdict]}</p>

      <dl className="facts" data-testid="advance-ticks">
        <div>
          <dt>推进前</dt>
          <dd data-testid="advance-from-tick">{report.from_tick}</dd>
        </div>
        <div>
          <dt>推进后</dt>
          <dd data-testid="advance-to-tick">{report.to_tick}</dd>
        </div>
        <div>
          <dt>实际跑完</dt>
          <dd data-testid="advance-ran">{`${ran} / ${requested} tick`}</dd>
        </div>
      </dl>

      <dl className="facts" data-testid="advance-facts">
        <div>
          <dt>追加事件</dt>
          <dd data-testid="advance-events">{report.events}</dd>
        </div>
        <div>
          <dt>耗时</dt>
          <dd data-testid="advance-elapsed">{`${report.elapsed_ms} ms`}</dd>
        </div>
        <div>
          <dt>状态 hash</dt>
          <dd data-testid="advance-state-hash">
            <code>{report.state_hash}</code>
          </dd>
        </div>
      </dl>

      <p className="hint" data-testid="advance-hash-meaning">
        状态 hash 是推进后世界的指纹：同一份存档、同样的推进，应该得到同一个 hash。
        它是这个面板唯一能证明“跑的是哪份状态”的证据。
      </p>
    </section>
  );
}

/**
 * One failed advance, with the reason word kept visible.
 *
 * The reason word is printed verbatim next to the prose because it is the stable half of the
 * answer: the sentences here are editorial, `advance_too_many_ticks` is a contract.
 */
function AdvanceErrorCard({ failure }: { failure: AdvanceFailure }) {
  return (
    <section
      className="panel__error"
      data-testid="advance-error"
      data-verdict="failed"
      data-code={failure.code}
      data-reason={failure.reason ?? ''}
      aria-live="assertive"
    >
      <p className="rows__head">
        <span className="badge" data-testid="advance-failure-badge">
          {failure.code}
        </span>
        <strong data-testid="advance-failure-title">{failure.title}</strong>
      </p>
      <p data-testid="advance-failure-reason">
        {failure.reason === null ? '宿主没有给出 reason。' : `reason: ${failure.reason}`}
      </p>
      <p data-testid="advance-failure-explanation">{failure.explanation}</p>
      <p data-testid="advance-failure-recovery">{failure.recovery}</p>
      {failure.detail.trim() === '' ? null : (
        <p className="hint" data-testid="advance-failure-detail">
          {failure.detail}
        </p>
      )}
      {failure.correlationId.trim() === '' ? null : (
        <p className="hint" data-testid="advance-failure-correlation">
          {`correlation id: ${failure.correlationId}`}
        </p>
      )}
    </section>
  );
}
