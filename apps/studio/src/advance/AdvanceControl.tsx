/**
 * 推进控件（JOB-0064）：在打开的世界运行 tick，并报告它走到了哪里。
 *
 * # 这个面板为什么存在
 *
 * Studio 中的其他每个面板都是读取。在它之前，没有办法从
 * UI 让世界*动起来*，因此一份新存档永远停在 tick 0，而下游一切（投影、成长、
 * 叙事）都在描述一幅静物。`advance_world` 是唯一写世界的命令，
 * 而这是它唯一的控件。
 *
 * # 一种既非成功也非失败的结果
 *
 * `advance_world` 在自己的截止时间停下，并报告它完成了什么。在一台每 tick 需要
 * 30 ms 的机器上请求 1,000 ticks，得到的报告其 `to_tick` 低于
 * `from_tick + 1000`。这**不是**错误：已提交的 tick 就是历史，而它们之后的
 * 存档成功了。把它归并为「完成」会夸大实际发生的事；把它归并为
 * 「失败」会招来一次重试，让世界再次推进。因此它得到自己的判定
 * `partial`，而面板把两个数字都打印出来。
 *
 * # 为什么挂载时什么都不发生
 *
 * 推进是写入：它移动时钟、追加事件并提交快照。它绝不应因为
 * 一个面板被滚动到视口内而运行，因此它只在点击时运行。
 *
 * # 为什么按钮不是数字输入框
 *
 * 自由形式的 tick 数会招来 `100000`（被拒绝）与 `1.5`（被拒绝）以及 `-1`（被拒绝），每一次
 * 都是一趟以用户无法预见的错误告终的往返。下面四个步进
 * 是宿主经实测能在自身预算内作答的那些；每一个都是一次点击。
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
 * 所提供的步进。
 *
 * `1000` 刻意等于 `ADVANCE_MAX_TICKS`：UI 提供的最大步进恰好就是
 * 宿主接受的最大值，因此没有任何按钮能产生 `advance_too_many_ticks`。
 */
const STEPS: readonly number[] = [1, 10, 100, 1000];

type Outcome =
  | { kind: 'idle' }
  | { kind: 'busy'; ticks: number }
  | { kind: 'done'; report: AdvanceReport; requested: number }
  | { kind: 'failed'; failure: AdvanceFailure; requested: number };

const IDLE: Outcome = { kind: 'idle' };

export interface AdvanceControlProps {
  /** 注入的传输；生产环境传 Tauri 客户端，测试传 stub。 */
  readonly client: AdvanceClient;
  /** 要推进的世界。`null` 会禁用每个按钮，而不是去猜。 */
  readonly worldId: string | null;
  /**
   * 在成功推进之后以世界新的 tick 调用，形式为宿主的十进制字符串。
   *
   * 用字符串而不是数字，因为这是每条投影行对 tick 所用的
   * 表示：想重新取某个东西的调用方拿到一个无需转换就能比较的 id。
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
      // 只在报告解码之后：在一份违反自身契约的报告上触发回调，
      // 会把一个从未存在过的 tick 交给调用方。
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
 * 这次请求实际跑了多少，以测试可以钉住的故事描述。
 *
 * `complete`——每一个被请求的 tick 都已提交。
 * `partial`——宿主的截止时间停止了循环；`to_tick - from_tick` 是已提交的量。
 * `nothing`——报告称时钟根本没有移动。宿主不会回答 0 ticks
 * （它会拒绝），因此这只会发生在一个世界的 tick 在某个切片内失败、而宿主
 * 仍然报告时；它值得拥有自己的徽标，而不是被折进 `partial`。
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
 * 一次失败的推进，并让原因词保持可见。
 *
 * 原因词与散文并排逐字打印，因为它是答案中稳定的那一半：
 * 这里的句子是编辑性的，而 `advance_too_many_ticks` 是契约。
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
