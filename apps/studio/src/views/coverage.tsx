/**
 * 覆盖度判定——那一行防止面板说谎。
 *
 * 读模型返回时可以显得很平静，而真相却是“我们看不到
 * 历史”：日志被裁剪、存在空洞，或者摆在面前的 fact payload
 * 解不出来。那种情况下渲染空表会告诉玩家
 * “什么也没发生”，而诚实的答案是“我们在这里是瞎的”。所以
 * 判定先被算出来，并作为单独一行印在数字上方。
 *
 * 传输格式里没有 `verdict` 字段；它由宿主的
 * `Coverage::verdict()` 依据计数派生。这里就是那个函数，连同优先级一起
 * 逐字抄自 crates/app-api/src/views/coverage.rs:136-148：
 *
 *     如果 self.undecodable_facts > 0，则 { "payloads_unreadable" }
 *     否则如果 self.pruned_events > 0，则 { "log_pruned" }
 *     否则如果 self.interior_gaps > 0，则 { "log_gapped" }
 *     否则如果 self.facts_matched == 0，则 { "no_facts_written" }
 *     否则 { "complete" }
 *
 * 顺序很重要，且不归我们改进：读不出的 payload 排在
 * 被裁剪的日志之前（裁剪丢的是历史，读不出的 payload 丢的是
 * 就在眼前的事实），而 `complete` 是唯一与
 * 宿主的 `view_is_missing_facts() == false` 相符的判定。
 */
import type { Coverage } from '@worldcreation/contracts';

import { formatSequence, formatValue } from './rows';

import './layers.css';

export type CoverageVerdict =
  | 'complete'
  | 'no_facts_written'
  | 'log_gapped'
  | 'log_pruned'
  | 'payloads_unreadable';

export function coverageVerdict(coverage: Coverage): CoverageVerdict {
  if (coverage.undecodable_facts > 0) return 'payloads_unreadable';
  if (coverage.pruned_events > 0) return 'log_pruned';
  if (coverage.interior_gaps > 0) return 'log_gapped';
  if (coverage.facts_matched === 0) return 'no_facts_written';
  return 'complete';
}

interface VerdictCopy {
  readonly badge: string;
  readonly title: string;
  readonly explanation: string;
}

const VERDICT_COPY: Readonly<Record<CoverageVerdict, VerdictCopy>> = {
  complete: {
    badge: '覆盖完整',
    title: '这一层的数字来自完整的历史',
    explanation:
      '日志里的相关事实全部匹配并且都读了出来，没有裁剪、没有断层、没有坏负载。下面的计数可以当作这一层的全部。',
  },
  no_facts_written: {
    badge: '覆盖：还没有事实',
    title: '日志里还没有这一层的事实',
    explanation:
      '这个世界还没有写下与这一层相关的任何事实。下面的 0 表示“还没发生或还没写”，不是“发生了但看不见”，两者不一样。',
  },
  log_gapped: {
    badge: '覆盖：日志有断层',
    title: '事件序列中间有缺口',
    explanation:
      '保留下来的事件序号并不连续，中间有些记录不在手上。下面的数字只按能读到的那部分统计，缺口里的历史是看不见的。',
  },
  log_pruned: {
    badge: '覆盖：日志被裁剪',
    title: '早期历史已经被裁剪掉了',
    explanation:
      '部分事件已经从日志里裁剪出去，最早的那段历史不在手上。下面的行向量只覆盖保留下来的窗口，裁剪前发生过什么这里读不到。',
  },
  payloads_unreadable: {
    badge: '覆盖：负载读不出',
    title: '匹配到的事实里有一部分读不出来',
    explanation:
      '有事实匹配上了，但它们的负载无法解码：既不能算进下面的数字，也不能当作没发生过。这些行不会出现在表里，只在计数里。',
  },
};

export interface CoverageLineProps {
  readonly coverage: Coverage;
}

/**
 * 判定条上的一步：一句人话 + 一个色调。
 *
 * `tone` 只用来选颜色，文字才是真正的信号；`log_pruned` 与
 * `no_facts_written` 的 tone、措辞、边框样式都不同，所以“历史被裁剪掉了”
 * 与“这个世界确实还没发生”在读第一眼时就不会混。
 */
interface VerdictStep {
  readonly tone: 'ok' | 'calm' | 'warn' | 'cut' | 'alert';
  readonly label: string;
  readonly why: string;
}

const VERDICT_STEPS: Readonly<Record<CoverageVerdict, VerdictStep>> = {
  complete: { tone: 'ok', label: '覆盖完整', why: '看到的就是全部' },
  no_facts_written: { tone: 'calm', label: '还没有事实', why: '这一层还没发生' },
  log_gapped: { tone: 'warn', label: '日志有断层', why: '中间少了几条' },
  log_pruned: { tone: 'cut', label: '历史被裁剪', why: '早先的事不在册' },
  payloads_unreadable: { tone: 'alert', label: '负载读不出', why: '眼前的事实丢了' },
};

/**
 * 判定条按 host 的优先级从高到低排列（`coverage.rs:136-148`）。顺序本身就是
 * 信息：越靠左越“更该先处理”，`complete` 永远在最后，因为只有它意味着
 * “下面的数字是完整的”。
 */
const VERDICT_LADDER: readonly CoverageVerdict[] = [
  'payloads_unreadable',
  'log_pruned',
  'log_gapped',
  'no_facts_written',
  'complete',
];

/**
 * 一行独立、人可读的判定文本，外加其背后的原始计数。
 * `complete` 有自己的 class 与徽标词，绝不会被误认成
 * 四种“我们看不全”状态之一。
 */
export function CoverageLine({ coverage }: CoverageLineProps) {
  const verdict = coverageVerdict(coverage);
  const complete = verdict === 'complete';
  const copy = VERDICT_COPY[verdict];
  // `events_committed > 0` 而日志为空，意味着一切都被修剪了；
  // 判定已经说了 `log_pruned`，这里只是把这个极端情形显式化。
  const prunedEverything = coverage.events_in_log === 0 && coverage.events_committed > 0;

  return (
    <section
      className={complete ? 'coverage coverage--complete' : 'coverage coverage--broken'}
      data-testid="layer-coverage"
      data-verdict={verdict}
      aria-live="polite"
    >
      <p className="coverage__headline">
        <span className="coverage__badge" data-testid="layer-coverage-badge">
          {copy.badge}
        </span>
        <span className="coverage__title" data-testid="layer-coverage-title">
          {copy.title}
        </span>
      </p>
      <p className="coverage__explanation" data-testid="layer-coverage-explanation">
        {copy.explanation}
      </p>
      <p className="coverage__numbers" data-testid="layer-coverage-numbers">
        日志事件 <span className="facts__u64">{formatValue(coverage.events_in_log)}</span>
        {' / 已提交 '}
        <span className="facts__u64">{formatValue(coverage.events_committed)}</span>
        {' · 被裁剪 '}
        <span className="facts__u64">{formatValue(coverage.pruned_events)}</span>
        {' · 断层 '}
        <span className="facts__u64">{formatValue(coverage.interior_gaps)}</span>
        {' · 事实可读 '}
        <span className="facts__u64">{formatValue(coverage.facts_decoded)}</span>
        {' / 匹配 '}
        <span className="facts__u64">{formatValue(coverage.facts_matched)}</span>
        {' · 不可读 '}
        <span className="facts__u64">{formatValue(coverage.undecodable_facts)}</span>
        {' · 序列 '}
        {formatSequence(coverage.first_sequence)}–{formatSequence(coverage.last_sequence)}
      </p>
      {/*
        五种判定排成一条梯子，当前这一档点亮。整条都是静态说明，所以标
        aria-live="off"：外层 section 是 polite 的实时区，判定变化时只该播报
        那一句结论，不该把整条梯子重念一遍。
      */}
      <ol
        className="coverage__scale"
        aria-label="覆盖判定的五种可能，当前这一档被点亮"
        aria-live="off"
        data-testid="layer-coverage-scale"
      >
        {VERDICT_LADDER.map((each) => {
          const step = VERDICT_STEPS[each];
          const active = each === verdict;
          return (
            <li
              key={each}
              className="coverage__step"
              data-testid={`layer-coverage-step-${each}`}
              data-verdict={each}
              data-tone={step.tone}
              data-active={active ? 'true' : 'false'}
              aria-current={active ? 'step' : undefined}
            >
              <span className="coverage__dot" aria-hidden="true" />
              <span className="coverage__step-label">{step.label}</span>
              <span className="coverage__step-why">{step.why}</span>
            </li>
          );
        })}
      </ol>
      {prunedEverything ? (
        <p className="coverage__warning" data-testid="layer-coverage-pruned-all">
          日志里一条事件都不剩（已提交 {formatValue(coverage.events_committed)} 条，现存 0 条）：下面看到的每一张表都是空的，因为历史被裁剪光了，不是因为世界什么都没发生。
        </p>
      ) : null}
      {coverage.kinds.length > 0 ? (
        <details className="coverage__details">
          <summary data-testid="layer-coverage-kinds-summary">
            按事实种类的覆盖（{coverage.kinds.length} 种）
          </summary>
          <table className="facts__table">
            <thead>
              <tr>
                <th scope="col">种类</th>
                <th scope="col">保留方式</th>
                <th scope="col">见到</th>
                <th scope="col">解码</th>
              </tr>
            </thead>
            <tbody>
              {coverage.kinds.map((kind) => (
                <tr key={kind.kind} data-testid={`layer-coverage-kind-${kind.kind}`}>
                  <td>{formatValue(kind.kind)}</td>
                  <td>{formatValue(kind.retention)}</td>
                  <td>{formatValue(kind.seen)}</td>
                  <td>{formatValue(kind.decoded)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </details>
      ) : null}
    </section>
  );
}
