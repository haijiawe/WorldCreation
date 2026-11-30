/**
 * 世界页面上的 AI sidecar 面板（JOB-0005 §4.7）。
 *
 * 它显示什么，以及每条事实来自哪里：
 *
 * - 模式徽标 + 模型名 + 健康状态      <- `AiStatusDto.mode` / `model_id`
 * - 队列深度 / 在飞请求               <- `queued` / `in_flight`（u32）
 * - 已接受 / 已拒绝 / 已过期计数  <- 三个 u64 十进制字符串
 * - 被丢弃的请求                      <- `requests_dropped`（u64）
 * - 最近一次错误 + 最近一次延迟             <- `last_error` / `last_latency_ms`
 * - "本 tick 请求数"                       <- NOT in the frozen DTO (see the note)
 * - 最近被拒绝的 proposal           <- `event_feed` 的 `proposal.*` 事件
 * - 开关                            <- `set_ai_enabled`
 *
 * 它是对 sidecar 的只读视图，外加一个设置开关：它从不
 * 触碰世界状态，`ui-world-state-writes` 边界规则也
 * 保持满足，因为它能触达的命令只有 §4.6 里的那两条。
 *
 * 失败隔离（§4.7 + 页面的五状态规则）：这里每个状态都是
 * 局部的。`ai_status` 失败只会在本面板内部渲染一张失败卡片；
 * 世界总览 / being 列表 / 事件流保持各自的状态，并且仍然
 * 可操作。开关失败甚至不改变面板的状态——它会回滚
 * 并就地显示错误码。
 *
 * 降级是诚实的，而不是一个转圈：当状态说模型
 * 不可用（`no_model` / `degraded` / `failing`）时，ready 状态会带一条
 * explicit "AI 不可用，世界仍在推进" banner — the 世界 keeps ticking, AI
 * proposal 则干脆不存在。它是叠在 ready 之上的一条横幅，而不是第六个状态。
 */
import type { AiStatusClient } from './client';
import type { AiStatus } from './status';
import { isModelUnavailable, modeLabel } from './status';
import type { AiFailure } from './errors';
import type { AiRejectionSource } from './rejections';
import { useAiPanel } from './useAiPanel';
import { useAiRejections, type RejectionState } from './useAiRejections';
import './ai.css';
import { BackpressureCard, FailureCard } from '../pages/panelStates';

export interface AiPanelProps {
  readonly client: AiStatusClient;
  /**
   * 拒绝行的只读来源。`null`/省略时把该列表渲染为
   * 空（不声称任何东西），而不是退回去用编造的数据。
   */
  readonly rejections?: AiRejectionSource | null;
  /** 最多展示多少条被拒绝的 proposal；展示用上限，与 contract 无关。 */
  readonly rejectionLimit?: number;
}

export function AiPanel({ client, rejections = null, rejectionLimit = 5 }: AiPanelProps) {
  const { state, pendingEnabled, isToggling, toggleFailure, reload, toggle } = useAiPanel({
    client,
  });
  // 拒绝行只在 ready 状态下渲染，因此也只在此时
  // 读取该 feed：一个已关闭或仍在加载的 sidecar 不得花费一次
  // `projection_query`，空状态也必须保持为空，而不是显示一份
  // 用户无法操作的列表。
  const rejectionFeed = useAiRejections(
    state.status === 'ready' ? rejections : null,
    rejectionLimit,
  );

  return (
    <section className="panel" data-testid="panel-ai" aria-label="AI 副面板">
      <h2>AI 助手</h2>
      <p className="panel__note">
        只读状态 · <code>ai_status</code> / <code>set_ai_enabled</code>
        （本面板只改 AI 开关，不写世界状态）
      </p>

      <AiStatusBody
        state={state}
        pendingEnabled={pendingEnabled}
        isToggling={isToggling}
        toggleFailure={toggleFailure}
        onToggle={toggle}
        onReload={reload}
        rejectionFeed={rejectionFeed.state}
        onReloadRejections={rejectionFeed.reload}
      />
    </section>
  );
}

interface BodyProps {
  readonly state: ReturnType<typeof useAiPanel>['state'];
  readonly pendingEnabled: boolean | null;
  readonly isToggling: boolean;
  readonly toggleFailure: AiFailure | null;
  readonly onToggle: () => void;
  readonly onReload: () => void;
  readonly rejectionFeed: RejectionState;
  readonly onReloadRejections: () => void;
}

function AiStatusBody({
  state,
  pendingEnabled,
  isToggling,
  toggleFailure,
  onToggle,
  onReload,
  rejectionFeed,
  onReloadRejections,
}: BodyProps) {
  switch (state.status) {
    case 'loading':
      return (
        <p className="panel__state" data-testid="ai-panel-loading" aria-live="polite">
          正在读取 AI 状态…
        </p>
      );

    case 'error':
      return <FailureCard panel="ai-panel" failure={state.failure} onReload={onReload} />;

    case 'backpressure':
      return <BackpressureCard panel="ai-panel" failure={state.failure} onReload={onReload} />;

    case 'empty':
      return (
        <div className="panel__state" data-testid="ai-panel-empty">
          <p data-testid="ai-panel-empty-text">
            AI 已关闭：世界仍会按规则推进，只是不再向模型请求提案。
          </p>
          <p className="hint">
            这不是故障。打开开关后，如果模型不可用，面板会显示「AI 不可用，世界仍在推进」，
            而不是一直转圈。
          </p>
          <ToggleFailure failure={toggleFailure} />
          <div className="panel__footer">
            <ToggleButton
              enabled={false}
              pendingEnabled={pendingEnabled}
              isToggling={isToggling}
              onToggle={onToggle}
            />
            <button type="button" className="button" data-testid="ai-panel-reload" onClick={onReload}>
              重新读取状态
            </button>
          </div>
        </div>
      );

    case 'ready': {
      const ai = state.ai;
      const effectiveEnabled = pendingEnabled ?? ai.enabled;
      const degraded = isModelUnavailable(ai.mode);

      return (
        <>
          <div className="ai-panel__badges">
            <span
              className={modeBadgeClass(ai.mode)}
              data-testid="ai-panel-mode"
              data-mode={ai.mode}
            >
              {modeLabel(ai.mode)}
            </span>
            <span className="badge" data-testid="ai-panel-enabled">
              {effectiveEnabled ? 'AI 已启用' : 'AI 已关闭'}
            </span>
          </div>

          {degraded ? (
            <div
              className="state-card state-card--warn"
              data-testid="ai-panel-degraded-banner"
              role="status"
              aria-live="polite"
            >
              <h3>AI 不可用，世界仍在推进</h3>
              <p data-testid="ai-panel-degraded-explanation">
                模型当前不可用（{modeLabel(ai.mode)}）。世界 tick 不会因此停下，也不会跳过或改写历史；
                AI 提案只是暂时缺席，世界页其它面板仍可正常查看。
              </p>
              {ai.last_error !== null ? (
                <p className="hint" data-testid="ai-panel-degraded-detail">
                  最近错误：{ai.last_error}
                </p>
              ) : null}
            </div>
          ) : null}

          {/*
           * 仪表区：每条都写明「这条量的是什么」。契约没有给队列容量、也没有给本 tick 请求数，
           * 所以这里不画「快到上限了」那种暗示——条长只表示在一个能算出来的分母里的占比。
           */}
          <div className="aig" data-testid="ai-panel-gauges">
            <Meter
              testId="ai-panel-queued"
              label="队列深度"
              valueText={String(ai.queued)}
              filled={shareOf(ai.queued, ai.queued + ai.in_flight)}
              tone="accent"
              note={`在途 ${ai.queued + ai.in_flight} 个请求里有 ${ai.queued} 个还在排队。契约没给队列容量，所以条长只表示占比，不表示离上限还有多远。`}
            />
            <Meter
              testId="ai-panel-in-flight"
              label="在飞请求"
              valueText={String(ai.in_flight)}
              filled={shareOf(ai.in_flight, ai.queued + ai.in_flight)}
              tone="alive"
              note="同一分母：宿主此刻正拿在手上的请求数。模型调用永远不阻塞 tick，所以这个数再大也不该让世界停住。"
            />
            <Meter
              testId="ai-panel-accepted"
              label="已应用提案"
              valueText={ai.proposals_accepted}
              filled={u64Percent(ai.proposals_accepted, [
                ai.proposals_accepted,
                ai.proposals_rejected,
                ai.proposals_expired,
              ])}
              tone="alive"
              note="分母 = 已应用 + 被拒 + 过期；被丢弃的请求不是提案，所以不进这个分母。"
            />
            <Meter
              testId="ai-panel-rejected"
              label="被拒提案"
              valueText={ai.proposals_rejected}
              filled={u64Percent(ai.proposals_rejected, [
                ai.proposals_accepted,
                ai.proposals_rejected,
                ai.proposals_expired,
              ])}
              tone="dead"
              note="校验没过、被世界丢掉的那些提案。下面列出了最近几条的原因词。"
            />
            <Meter
              testId="ai-panel-expired"
              label="过期提案"
              valueText={ai.proposals_expired}
              filled={u64Percent(ai.proposals_expired, [
                ai.proposals_accepted,
                ai.proposals_rejected,
                ai.proposals_expired,
              ])}
              tone="warn"
              note="窗口关掉时还没被裁决的提案：没有落地，也没有被明确拒绝。"
            />
            <Meter
              testId="ai-panel-dropped"
              label="被丢弃请求"
              valueText={ai.requests_dropped}
              filled={u64Percent(ai.requests_dropped, [
                ai.proposals_accepted,
                ai.proposals_rejected,
                ai.proposals_expired,
                ai.requests_dropped,
              ])}
              tone="dead"
              note="连提案都没走到的请求（队列满、取消、超时等）。这里没有「提交总数」，所以这条的分母含它自己。"
            />
          </div>
          <dl className="facts">
            <div className="facts__row">
              <dt>模型</dt>
              <dd className="facts__path" data-testid="ai-panel-model-id">
                {ai.model_id === null ? '（未配置模型）' : ai.model_id}
              </dd>
            </div>
            <div className="facts__row">
              <dt>健康</dt>
              <dd data-testid="ai-panel-health">{healthLabel(ai)}</dd>
            </div>
            <div className="facts__row">
              <dt>本 tick 请求数</dt>
              <dd data-testid="ai-panel-tick-requests">—（契约未提供）</dd>
            </div>
            <div className="facts__row">
              <dt>最近错误</dt>
              <dd data-testid="ai-panel-last-error">
                {ai.last_error === null ? '（无）' : ai.last_error}
              </dd>
            </div>
            <div className="facts__row">
              <dt>最近延迟</dt>
              <dd data-testid="ai-panel-latency">
                {ai.last_latency_ms === null ? '（无）' : `${ai.last_latency_ms} ms`}
              </dd>
            </div>
          </dl>

          {/*
           * 在数字本应出现之处陈述诚实的缺口：冻结的 §4.6 DTO
           * 没有每 tick 请求计数器。这样的数字在 Rust 中唯一存在的
           * 地方是 `AiPumpReport.submitted`，而 §4.6 没有为它定义线格式命令
           * ——所以面板显示“契约没有提供它”，而不是编造、推导，
           * 或把 `in_flight` 误标为 tick 计数。
           */}
          <p className="hint" data-testid="ai-panel-tick-requests-note">
            「本 tick 请求数」不在冻结的 <code>AiStatusDto</code>（§4.6）字段里：它只存在于 Rust
            侧的 <code>AiPumpReport</code>（每 tick 的 planned / completed / submitted），而 §4.6
            没有为它定义 wire 命令。面板不编造这个数字，只显示真实的队列深度、在飞数与被丢弃计数。
          </p>

          <ToggleFailure failure={toggleFailure} />

          <div className="panel__footer">
            <ToggleButton
              enabled={effectiveEnabled}
              pendingEnabled={pendingEnabled}
              isToggling={isToggling}
              onToggle={onToggle}
            />
            <button type="button" className="button" data-testid="ai-panel-reload" onClick={onReload}>
              刷新状态
            </button>
          </div>

          <RejectionList state={rejectionFeed} onReload={onReloadRejections} />
        </>
      );
    }
  }
}

function ToggleButton({
  enabled,
  pendingEnabled,
  isToggling,
  onToggle,
}: {
  readonly enabled: boolean;
  readonly pendingEnabled: boolean | null;
  readonly isToggling: boolean;
  readonly onToggle: () => void;
}) {
  return (
    <button
      type="button"
      className="button"
      data-testid="ai-panel-toggle"
      data-pending={pendingEnabled === null ? 'false' : 'true'}
      onClick={onToggle}
      disabled={isToggling}
      aria-pressed={enabled}
    >
      {isToggling ? '正在切换…' : enabled ? '关闭 AI' : '启用 AI'}
    </button>
  );
}

function ToggleFailure({ failure }: { readonly failure: AiFailure | null }) {
  if (failure === null) {
    return null;
  }
  return (
    <p className="error-line" data-testid="ai-panel-toggle-error">
      <span className="error-line__label">开关失败，已回滚</span>
      <code className="error-line__code" data-testid="ai-panel-toggle-error-code">
        {failure.code}
      </code>
      <span className="error-message" data-testid="ai-panel-toggle-error-detail">
        {failure.detail}
      </span>
    </p>
  );
}

function RejectionList({
  state,
  onReload,
}: {
  readonly state: RejectionState;
  readonly onReload: () => void;
}) {
  return (
    <div className="ai-panel__rejections" data-testid="ai-panel-rejections-section">
      <h3 data-testid="ai-panel-rejections-heading">最近被拒绝的提案</h3>
      <p className="panel__note">
        来源：<code>event_feed</code> 的 <code>proposal.*</code> 事件（<code>AiStatusDto</code>{' '}
        只有计数，没有列表）；事件 kind 即拒绝码，最多显示 5 条（按 sequence 倒序，只扫描最新一页事件）。
      </p>

      {state.status === 'loading' ? (
        <p className="panel__state" data-testid="ai-panel-rejections-loading" aria-live="polite">
          正在读取最近被拒绝的提案…
        </p>
      ) : null}

      {state.status === 'error' ? (
        <div className="state-card state-card--danger" data-testid="ai-panel-rejections-error" role="alert">
          <h3>{state.failure.title}</h3>
          <p>{state.failure.explanation}</p>
          <p className="error-line">
            <span className="error-line__label">错误码</span>
            <code className="error-line__code" data-testid="ai-panel-rejections-error-code">
              {state.failure.code}
            </code>
          </p>
          <button
            type="button"
            className="button"
            data-testid="ai-panel-rejections-retry"
            onClick={onReload}
          >
            重试读取拒绝记录
          </button>
        </div>
      ) : null}

      {state.status === 'ready' && state.items.length === 0 ? (
        <p className="hint" data-testid="ai-panel-rejections-empty">
          最近没有提案被拒绝（已分类的拒绝码：proposal.stale / proposal.unknown_kind /
          proposal.malformed）。
        </p>
      ) : null}

      {state.status === 'ready' && state.items.length > 0 ? (
        <ol className="rows rows--feed" data-testid="ai-panel-rejections">
          {state.items.map((item) => (
            <li className="rows__item" key={item.sequence} data-testid={`ai-rejection-${item.sequence}`}>
              <div className="rows__head">
                <span className="rows__title" data-testid={`ai-rejection-label-${item.sequence}`}>
                  {item.label}
                </span>
                <span className="badge badge--dead" data-testid={`ai-rejection-code-${item.sequence}`}>
                  {item.code}
                </span>
              </div>
              <p className="rows__meta" data-testid={`ai-rejection-detail-${item.sequence}`}>
                {item.detail}
              </p>
              <p className="rows__meta">
                tick <span className="facts__u64">{item.tick}</span> · sequence{' '}
                <span className="facts__u64">{item.sequence}</span> · 主体{' '}
                <span className="facts__path">{item.subjectId}</span>
              </p>
            </li>
          ))}
        </ol>
      ) : null}
    </div>
  );
}

/** * 按模式着色徽标；纯视觉，模式文本始终是真相。 */
/**
 * 一条仪表：标签 + 精确数字 + 条。
 *
 * 为什么要 `valueText` 而不是 `number`：`proposals_accepted` 是 u64 的十进制字符串，
 * 走到 JS number 会在大数上悄悄失真（9007199254740993 会变成 ...992）。数字原样渲染，
 * 只有「占比」这件事用 BigInt 单独算。
 */
interface MeterProps {
  readonly testId: string;
  readonly label: string;
  /** 精确数字文本：不做本地化、不加分隔符，避免把契约里的值改样。 */
  readonly valueText: string;
  /** 0–100 的条长。没有可信分母时传 0，并务必在 note 里说明。 */
  readonly filled: number;
  readonly tone: 'accent' | 'alive' | 'warn' | 'dead';
  /** 这条条量的到底是什么——仪表最容易骗人的地方就在这一行没说清。 */
  readonly note: string;
}

function Meter({ testId, label, valueText, filled, tone, note }: MeterProps) {
  const clamped = Math.max(0, Math.min(100, filled));
  return (
    <div className="aig__meter" data-tone={tone} data-testid={`${testId}-meter`}>
      <div className="aig__meter-head">
        <span className="aig__meter-label">{label}</span>
        <span className="facts__u64 aig__meter-value" data-testid={testId}>
          {valueText}
        </span>
      </div>
      <div
        className="aig__bar"
        role="meter"
        aria-label={label}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round(clamped)}
        aria-valuetext={`${valueText}（条长 ${Math.round(clamped)}%）`}
      >
        <span className="aig__bar-fill" style={{ width: `${clamped}%` }} />
      </div>
      <p className="hint aig__meter-note">{note}</p>
    </div>
  );
}

/** 两个非负数的占比：分母为 0 时给 0，别用 NaN 去画条。 */
function shareOf(part: number, whole: number): number {
  if (!Number.isFinite(part) || !Number.isFinite(whole) || whole <= 0) return 0;
  return (Math.max(0, part) / whole) * 100;
}

/** u64 十进制字符串转 BigInt；契约里的值坏掉时返回 null（由调用方显示原样文本）。 */
function toBigInt(text: string): bigint | null {
  try {
    return BigInt(text);
  } catch {
    return null;
  }
}

/** u64 占比：用万分比整数运算再除回去，避免浮点在 2^53 之外失真。 */
function u64Percent(valueText: string, parts: readonly string[]): number {
  const value = toBigInt(valueText);
  if (value === null) return 0;
  let total = 0n;
  for (const part of parts) {
    const parsed = toBigInt(part);
    if (parsed !== null) total += parsed;
  }
  if (total <= 0n) return 0;
  const basis = (value * 10000n) / total;
  const capped = basis > 10000n ? 10000n : basis;
  return Number(capped) / 100;
}
function modeBadgeClass(mode: AiStatus['mode']): string {
  switch (mode) {
    case 'ready':
      return 'badge badge--alive';
    case 'failing':
      return 'badge badge--dead';
    case 'no_model':
    case 'degraded':
      return 'badge badge--warn';
    case 'disabled':
      return 'badge';
  }
}

/** * 一行健康状态描述；把“不可用”与“已关闭”区分开。 */
function healthLabel(ai: AiStatus): string {
  switch (ai.mode) {
    case 'ready':
      return '正常';
    case 'disabled':
      return '已关闭';
    case 'no_model':
      return 'AI 不可用（未配置模型）';
    case 'degraded':
      return 'AI 不可用（降级运行）';
    case 'failing':
      return 'AI 不可用（反复失败）';
  }
}