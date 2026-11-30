/**
 * 世界页面的各面板与其世界共用的唯一五状态渲染器。
 * selector.
 *
 * `docs/07-studio-ui-and-projection.md` §3 为每个页面冻结了五个状态——
 * loading / empty / ready / error / backpressure——而 JOB-0004 §5.3 又添了
 * 第二个需要它们的对象：列出世界（`list_worlds`）。与其
 * 为同样的卡片另造一种世界列表风味，不如两者都消费本模块，这样
 * 世界列表不会漂移成第六种状态形状或另一套重试文案。
 *
 * `StatusView` 是这两个消费方共享的窄结构接口：
 * 面板的 `PanelState<T>` 携带行，世界列表携带世界摘要，
 * 但渲染只关心 status 与 failure。
 */
import type { ProjectionFailure, ProjectionFailureKind } from '../projection/errors';

/**
 * 失败卡接受的事实形状。
 *
 * 投影层的 `ProjectionFailure` 与世界状态视图的 `StateViewFailure` 都满足它，
 * 所以两条错误路径共用同一套外壳、同一组 test-id 规则——界面上不会再出现
 * 「同一个错误两副面孔」。这里刻意不直接依赖 `ProjectionFailure`：
 * `StateViewFailure` 没有 `kind` / `correlationId` / `detail`，硬套会让调用方
 * 为了凑字段而编数据。
 */
export interface FailureCardFacts {
  /** 语气：`stale` 走告警色并给「刷新」，其余按可重试与否给按钮或说明。 */
  readonly kind: ProjectionFailureKind;
  /** 稳定错误码；没有稳定码时由调用方给出占位文案。 */
  readonly code: string;
  readonly title: string;
  readonly explanation: string;
  readonly recovery: string;
  readonly retryable: boolean;
  /** 投影层一定带；没有 correlation id 的来源不填。 */
  readonly correlationId?: string;
  /** 宿主原样回报的失败原因（世界状态视图会带），拼在稳定码后面。 */
  readonly reason?: string | null;
}

export interface FailureCardProps {
  /** Test-id 前缀与文案命名空间，例如 `being-list` 或 `state-view`。 */
  readonly panel: string;
  readonly failure: FailureCardFacts;
  readonly onReload: () => void;
  /**
   * 不可重试时也给重试按钮。
   *
   * 世界状态视图按层缓存，重试只作废当前层、代价与首读相同，所以它一直给按钮；
   * 这个开关让它的行为保持原样，而投影面板继续按「不可重试就不给按钮」走。
   */
  readonly alwaysOfferRetry?: boolean;
}

/**
 * 本模块渲染的状态形状。
 *
 * 刻意做成结构式：`PanelState<T>`（行）与世界列表状态都
 * 满足它，于是两者都无需先转换，调用方也无法渲染
 * 一个本模块没有文案的状态。
 */
export type StatusView =
  | { readonly status: 'loading' }
  | { readonly status: 'empty' }
  | { readonly status: 'ready' }
  | { readonly status: 'error'; readonly failure: ProjectionFailure }
  | { readonly status: 'backpressure'; readonly failure: ProjectionFailure };

export interface PanelStatusProps {
  /** 测试 id 前缀与文案命名空间，例如 `being-list` 或 `world-list`。 */
  readonly panel: string;
  readonly state: StatusView;
  readonly loadingText: string;
  readonly emptyText: string;
  readonly onReload: () => void;
}

/**
 * 渲染单个面板的非 ready 状态；数据已 ready 时
 * 返回空。把它放在一处，意味着每个面板都拿到同样的五状态
 * 契约和同样的重试/刷新策略。
 */
export function PanelStatus({ panel, state, loadingText, emptyText, onReload }: PanelStatusProps) {
  switch (state.status) {
    case 'ready':
      return null;
    case 'loading':
      return (
        <p className="panel__state" data-testid={`${panel}-loading`} aria-live="polite">
          {loadingText}
        </p>
      );
    case 'empty':
      return (
        <div className="panel__state" data-testid={`${panel}-empty`}>
          <p>{emptyText}</p>
          <p className="hint">这是后端确实没有数据，不是查询失败；稍后可以重新加载。</p>
          <button type="button" className="button" data-testid={`${panel}-empty-reload`} onClick={onReload}>
            重新加载
          </button>
        </div>
      );
    case 'backpressure':
      return <BackpressureCard panel={panel} failure={state.failure} onReload={onReload} />;
    case 'error':
      return <FailureCard panel={panel} failure={state.failure} onReload={onReload} />;
  }
}

/**
 * 全应用唯一的失败卡外壳：`.state-card` + 危险/告警左缘色条，与 `theme/ErrorState`
 * 的 `.ds-state` 共用同一套语气语言（1px 实线边框 + 3px 左竖线 + 面板底色 + 一级阴影）。
 *
 * 调用方不要自己拼错误卡：新增一条错误路径时先看这里能不能承载，缺字段就加可选字段，
 * 而不是再写一个「长得差不多」的 div。
 */
export function FailureCard({ panel, failure, onReload, alwaysOfferRetry = false }: FailureCardProps) {
  const stale = failure.kind === 'stale';
  const rootId = stale ? `${panel}-stale` : `${panel}-error`;
  const correlationId = (failure.correlationId ?? '').trim();
  const reason = failure.reason ?? null;

  return (
    <div
      className={stale ? 'state-card state-card--warn' : 'state-card state-card--danger'}
      data-testid={rootId}
      data-kind={failure.kind}
      role={stale ? 'status' : 'alert'}
    >
      <h3 data-testid={`${rootId}-title`}>{failure.title}</h3>
      <p data-testid={`${rootId}-explanation`}>{failure.explanation}</p>
      <p className="hint" data-testid={`${rootId}-recovery`}>
        {failure.recovery}
      </p>
      <p className="error-line">
        <span className="error-line__label">错误码</span>
        <code className="error-line__code" data-testid={`${panel}-error-code`}>
          {failure.code}
        </code>
        {reason === null || reason === '' ? null : (
          <>
            <span className="error-line__label">reason</span>
            <code className="error-line__reason" data-testid={`${rootId}-reason`}>
              {reason}
            </code>
          </>
        )}
        {correlationId !== '' ? (
          <>
            <span className="error-line__label">correlation id</span>
            <code className="correlation__value" data-testid={`${panel}-error-correlation`}>
              {correlationId}
            </code>
          </>
        ) : null}
      </p>
      {stale ? (
        <>
          <p className="hint">
            这不是世界损坏：刷新只会重新取第一页，不会清空模拟或跳过 tick。
          </p>
          <button type="button" className="button" data-testid={`${panel}-refresh`} onClick={onReload}>
            刷新
          </button>
        </>
      ) : failure.retryable || alwaysOfferRetry ? (
        <button type="button" className="button" data-testid={`${panel}-retry`} onClick={onReload}>
          重试
        </button>
      ) : (
        <p className="hint" data-testid={`${panel}-not-retryable`}>
          这个错误不可重试：原样重发同一请求不会改变结果。
        </p>
      )}
    </div>
  );
}

export function BackpressureCard({
  panel,
  failure,
  onReload,
}: {
  readonly panel: string;
  readonly failure: ProjectionFailure;
  readonly onReload: () => void;
}) {
  return (
    <div
      className="state-card state-card--warn"
      data-testid={`${panel}-backpressure`}
      role="status"
      aria-live="polite"
    >
      <h3>{failure.title}</h3>
      <p data-testid={`${panel}-backpressure-explanation`}>{failure.explanation}</p>
      <p className="hint" data-testid={`${panel}-backpressure-recovery`}>
        {failure.recovery}
      </p>
      <p className="error-line">
        <span className="error-line__label">错误码</span>
        <code className="error-line__code" data-testid={`${panel}-backpressure-code`}>
          {failure.code}
        </code>
      </p>
      <button
        type="button"
        className="button"
        data-testid={`${panel}-backpressure-retry`}
        onClick={onReload}
      >
        退避后重试
      </button>
    </div>
  );
}