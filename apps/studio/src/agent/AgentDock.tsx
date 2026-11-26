/**
 * 右侧常驻的 Agent 栏。
 *
 * # 为什么它是「常驻栏」而不是又一个页签
 *
 * 审批队列回答的是「现在有没有事等人决定」，这件事在任何页面上都可能发生：用户在星图里看
 * 行星、在看某个世界、在导出诊断包，等待中的请求都不该因为这个人在别的页签上而看不见。
 * 把它做成页签的代价已经试过一次：`approval_list` 不接 `world_id`，行存在
 * `<data_dir>/agent/` 里，比任何一个存档活得长——所以绑定「打开了某个世界」才是错的，
 * 而绑定「打开了某个页签」同样错。栏在 App 里渲染一次，切页不卸载。
 *
 * # 这里没有对话，也不假装有
 *
 * `agent-runtime` 目前没有「接收一句话、规划、调用工具、回话」的 IPC：宿主注册的命令只有
 * 审批三条（`approval_submit` / `approval_list` / `approval_decide`）与 AI 开关两条
 * （`ai_status` / `set_ai_enabled`）。所以栏里不画聊天记录、不画「思考中」——那会是编出来的
 * 东西。栏里能做的三件事都是真实的：
 *
 *   1. 看 AI 侧车开没开、模型接没接（`ai_status`），并且能开关（`set_ai_enabled`）；
 *   2. 看待审批的行，并就地批准/驳回（`approval_decide`，驳回必须给闭集里的原因）；
 *   3. 把用户送到唯一能排队的那个地方（审批队列页）——栏里**不挂**提交表单，理由见
 *      「一处入口」那一段注释。
 *
 * # 一处入口
 *
 * 提交表单只挂在审批队列页。窄栏里再挂一份，就会有两份互不可见的草稿：在窄栏里填了一半，
 * 切到审批队列页看到的是一张空表，而且提交失败时错误出现在栏里、用户却在看主区。
 * 栏里保留的是「读」与「裁决」——它们每次点击都立刻写库、没有草稿可丢，放在窄栏里反而是
 * 它存在的理由（任何页面上都能看到有没有事等人决定）。
 *
 * # 刷新策略：动作后刷新，不挂轮询
 *
 * 没有事件推送，所以「实时」只能靠定时器；而定时器在测试里是 flake 工厂（本仓踩过多次）。
 * 这里的约定是：挂载读一次、每次写动作后重读一次、外加一个显式的「刷新」按钮。等真的有了
 * 推送通道，再把刷新换成订阅，而不是现在让 UI 假装在推。
 */
import { useCallback, useEffect, useRef, useState } from 'react';

import type { AiStatusClient } from '../ai/client';
import type { AiStatus } from '../ai/status';
import {
  DEFAULT_APPROVAL_LIMIT,
  DENIAL_REASONS,
  type ApprovalBatch,
  type ApprovalClient,
  type ApprovalRequest,
  type Decision,
  type DenialReason,
} from '../approvals/client';
import { DENIAL_SHORT, SCOPE_COPY, denialLabel } from '../approvals/copy';
import { explainApprovalError, type ApprovalFailure } from '../approvals/errors';
import './agent.css';

/** 栏内最多摊开几条待审批；更多的引导去完整队列页。 */
export const DOCK_PENDING_ROWS = 3;

/** 栏的两种可见状态：展开（默认）与收起成一条窄边。 */
export type DockMode = 'open' | 'collapsed';

/**
 * 栏内两件真实状态，上报给外壳的顶栏。
 *
 * `null` 是「读不出来」，不是 0：顶栏必须能区分「确实没有待批」与「不知道」，
 * 否则一次读失败会被画成一条干净的 0 待批。
 */
export interface DockSnapshot {
  readonly aiEnabled: boolean | null;
  readonly pendingApprovals: number | null;
}

export interface AgentDockProps {
  readonly approvalClient: ApprovalClient;
  readonly aiClient: AiStatusClient;
  /** 点「完整队列」时切到审批页；不传就只显示计数，不给死按钮。 */
  readonly onOpenApprovals?: () => void;
  /** 初始折叠状态；测试与截图用它把栏收起来。 */
  readonly initialMode?: DockMode;
  /** 把栏内读到的状态上报给顶栏；不传就只留在栏里。 */
  readonly onStateChange?: (snapshot: DockSnapshot) => void;
}

/** 一次读取的结果：要么有数，要么有话说得清的错误。 */
type BatchView =
  | { status: 'loading' }
  | { status: 'ready'; batch: ApprovalBatch }
  | { status: 'error'; failure: ApprovalFailure };

type AiView =
  | { status: 'loading' }
  | { status: 'ready'; snapshot: AiStatus }
  | { status: 'error'; message: string };

/** 栏内显示的 tick：裁决要一个 tick 记账，队列本身不推进世界，所以由人填。 */
const DEFAULT_DECIDE_AT = '0';

export function AgentDock({
  approvalClient,
  aiClient,
  onOpenApprovals,
  initialMode = 'open',
  onStateChange,
}: AgentDockProps) {
  const [mode, setMode] = useState<DockMode>(initialMode);
  const [batchView, setBatchView] = useState<BatchView>({ status: 'loading' });
  const [aiView, setAiView] = useState<AiView>({ status: 'loading' });
  const [busy, setBusy] = useState(false);
  // 进行中文案：三态里的第一态。光禁用按钮不够——按钮变灰不说明「正在做什么」。
  const [running, setRunning] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [failure, setFailure] = useState<ApprovalFailure | null>(null);

  const [decideAt, setDecideAt] = useState(DEFAULT_DECIDE_AT);
  const [denyReason, setDenyReason] = useState<DenialReason>(DENIAL_REASONS[0]);

  // 卸载或重读竞态时丢弃旧答案：慢的旧列表不该覆盖快的新列表。
  const tokenRef = useRef(0);

  const readBatch = useCallback(async () => {
    const token = tokenRef.current + 1;
    tokenRef.current = token;
    setBatchView((current) => (current.status === 'ready' ? current : { status: 'loading' }));
    try {
      const batch = await approvalClient.list({ limit: DEFAULT_APPROVAL_LIMIT });
      if (tokenRef.current === token) {
        setBatchView({ status: 'ready', batch });
      }
    } catch (error: unknown) {
      if (tokenRef.current === token) {
        setBatchView({ status: 'error', failure: explainApprovalError(error) });
      }
    }
  }, [approvalClient]);

  const readAi = useCallback(async () => {
    try {
      const snapshot = await aiClient.status();
      setAiView({ status: 'ready', snapshot });
    } catch (error: unknown) {
      setAiView({ status: 'error', message: messageOf(error) });
    }
  }, [aiClient]);

  useEffect(() => {
    void readBatch();
    void readAi();
  }, [readBatch, readAi]);

  // 顶栏显示的必须是这里真实读到的数，所以由栏上报，而不是让外壳再发一次 IPC
  // （两次读会在同一 tick 里给出两个不同的 pending）。
  const reportedAi = aiView.status === 'ready' ? aiView.snapshot.enabled : null;
  const reportedPending = batchView.status === 'ready' ? batchView.batch.pending : null;
  useEffect(() => {
    onStateChange?.({ aiEnabled: reportedAi, pendingApprovals: reportedPending });
  }, [onStateChange, reportedAi, reportedPending]);

  const refresh = useCallback(async () => {
    setNotice(null);
    setFailure(null);
    await Promise.all([readBatch(), readAi()]);
  }, [readBatch, readAi]);

  const onDecide = useCallback(
    async (row: ApprovalRequest, decision: Decision) => {
      setBusy(true);
      setRunning(decision === 'approve' ? `正在批准 #${row.id}…` : `正在驳回 #${row.id}…`);
      setNotice(null);
      setFailure(null);
      try {
        const answered = await approvalClient.decide({
          id: row.id,
          decision,
          at: Number(decideAt),
          // 宿主拒绝「批准时带原因」，所以只有驳回才把原因发出去。
          ...(decision === 'deny' ? { reason: denyReason } : {}),
        });
        setNotice(
          decision === 'approve'
            ? `#${answered.id} 已批准（队列剩余 ${answered.pending} 条待审）`
            : `#${answered.id} 已驳回：${denialLabel(answered.denial)}（队列剩余 ${answered.pending} 条待审）`,
        );
        await readBatch();
      } catch (error: unknown) {
        setFailure(explainApprovalError(error));
      } finally {
        setBusy(false);
        setRunning(null);
      }
    },
    [approvalClient, decideAt, denyReason, readBatch],
  );

  const onToggleAi = useCallback(async () => {
    if (aiView.status !== 'ready') {
      return;
    }
    setBusy(true);
    setRunning('正在切换 AI 开关…');
    try {
      const snapshot = await aiClient.setEnabled(!aiView.snapshot.enabled);
      setAiView({ status: 'ready', snapshot });
    } catch (error: unknown) {
      setAiView({ status: 'error', message: messageOf(error) });
    } finally {
      setBusy(false);
      setRunning(null);
    }
  }, [aiClient, aiView]);

  const pending = batchView.status === 'ready' ? batchView.batch.pending : null;
  const pendingRows =
    batchView.status === 'ready'
      ? batchView.batch.rows.filter((row) => row.state === 'pending').slice(0, DOCK_PENDING_ROWS)
      : [];

  return (
    <aside
      className={mode === 'open' ? 'dock' : 'dock dock--collapsed'}
      data-testid="agent-dock"
      aria-label="Agent 栏"
    >
      <header className="dock__head">
        <div className="dock__title">
          <span className="dock__mark" aria-hidden="true">
            ◈
          </span>
          <span>Agent</span>
          {pending !== null && pending > 0 ? (
            <span className="dock__badge" data-testid="agent-dock-pending-badge">
              {pending}
            </span>
          ) : null}
        </div>
        <div className="dock__head-actions">
          <button
            type="button"
            className="dock__icon"
            data-testid="agent-dock-refresh"
            title="重新读取队列与 AI 状态"
            onClick={() => void refresh()}
            disabled={busy}
          >
            ↻
          </button>
          <button
            type="button"
            className="dock__icon"
            data-testid="agent-dock-toggle"
            title={mode === 'open' ? '收起到右侧' : '展开 Agent 栏'}
            onClick={() => {
              setMode((current) => (current === 'open' ? 'collapsed' : 'open'));
            }}
          >
            {mode === 'open' ? '⟩' : '⟨'}
          </button>
        </div>
      </header>

      {mode === 'collapsed' ? (
        <div className="dock__rail" data-testid="agent-dock-rail">
          <span className="dock__rail-text">Agent</span>
          {pending !== null ? (
            <span className="dock__badge dock__rail-badge" data-testid="agent-dock-rail-badge">
              {pending}
            </span>
          ) : null}
        </div>
      ) : (
        <div className="dock__body">
          <section className="dock__section" data-testid="agent-dock-ai">
            <h3 className="dock__h3">模型与开关</h3>
            {aiView.status === 'loading' ? (
              <p className="hint">正在读取 AI 侧车状态…</p>
            ) : aiView.status === 'error' ? (
              <p className="dock__error" role="alert" data-testid="agent-dock-ai-error">
                {aiView.message}
              </p>
            ) : (
              <>
                <dl className="dock__facts">
                  <div>
                    <dt>AI</dt>
                    <dd data-testid="agent-dock-ai-enabled">
                      {aiView.snapshot.enabled ? '已开启' : '已关闭'}
                    </dd>
                  </div>
                  <div>
                    <dt>模式</dt>
                    <dd>{aiView.snapshot.mode}</dd>
                  </div>
                  <div>
                    <dt>模型</dt>
                    <dd data-testid="agent-dock-model">
                      {aiView.snapshot.model_id ?? '未接模型'}
                    </dd>
                  </div>
                  <div>
                    <dt>队列 / 在飞</dt>
                    <dd>
                      {aiView.snapshot.queued} / {aiView.snapshot.in_flight}
                    </dd>
                  </div>
                </dl>
                <button
                  type="button"
                  className="button button--small"
                  data-testid="agent-dock-ai-toggle"
                  onClick={() => void onToggleAi()}
                  disabled={busy}
                >
                  {aiView.snapshot.enabled ? '关闭 AI' : '启用 AI'}
                </button>
                <p className="hint">关掉 AI 世界仍照常推进，只是不再向模型请求提案。</p>
              </>
            )}
          </section>

          <section className="dock__section" data-testid="agent-dock-queue">
            <h3 className="dock__h3">
              待审批
              {pending !== null ? (
                <span className="dock__count" data-testid="agent-dock-pending">
                  {pending}
                </span>
              ) : null}
              {onOpenApprovals ? (
                <button
                  type="button"
                  className="dock__link"
                  data-testid="agent-dock-open-approvals"
                  onClick={onOpenApprovals}
                >
                  完整队列
                </button>
              ) : null}
            </h3>

            {batchView.status === 'loading' ? (
              <p className="hint">正在读取审批队列…</p>
            ) : batchView.status === 'error' ? (
              <p className="dock__error" role="alert" data-testid="agent-dock-queue-error">
                {batchView.failure.title}
                {batchView.failure.reason ? `（${batchView.failure.reason}）` : ''}
                <span className="dock__detail">{batchView.failure.detail}</span>
              </p>
            ) : pendingRows.length === 0 ? (
              <p className="hint" data-testid="agent-dock-queue-empty">
                没有待审批的请求。队列是空的，不是读不出来——总数 {batchView.batch.total} 条，
                其中待审 {batchView.batch.pending} 条。
              </p>
            ) : (
              <>
                <label className="dock__field">
                  裁决 tick
                  <input
                    type="number"
                    min={0}
                    data-testid="agent-dock-decide-at"
                    value={decideAt}
                    onChange={(event) => {
                      setDecideAt(event.target.value);
                    }}
                  />
                </label>
                <ul className="dock__rows" data-testid="agent-dock-rows">
                  {pendingRows.map((row) => (
                    <li key={row.id} className="dock__row" data-testid={`agent-dock-row-${row.id}`}>
                      <div className="dock__row-head">
                        <code>#{row.id}</code>
                        <strong>{row.tool}</strong>
                        <span className="dock__tag">{SCOPE_COPY[row.scope] ?? row.scope}</span>
                      </div>
                      <p className="dock__note" title={row.note}>
                        {row.note.trim() === '' ? '（没有说明）' : row.note}
                      </p>
                      <div className="dock__row-actions">
                        <button
                          type="button"
                          className="button button--small"
                          data-testid={`agent-dock-approve-${row.id}`}
                          disabled={busy}
                          onClick={() => void onDecide(row, 'approve')}
                        >
                          批准
                        </button>
                        <select
                          data-testid={`agent-dock-reason-${row.id}`}
                          value={denyReason}
                          disabled={busy}
                          onChange={(event) => {
                            if (isDenialReason(event.target.value)) {
                              setDenyReason(event.target.value);
                            }
                          }}
                          aria-label="驳回原因"
                        >
                          {DENIAL_REASONS.map((word) => (
                            <option key={word} value={word}>
                              {DENIAL_SHORT[word] ?? word}
                            </option>
                          ))}
                        </select>
                        <button
                          type="button"
                          className="button button--small button--danger"
                          data-testid={`agent-dock-deny-${row.id}`}
                          disabled={busy}
                          onClick={() => void onDecide(row, 'deny')}
                        >
                          驳回
                        </button>
                      </div>
                    </li>
                  ))}
                </ul>
                {batchView.batch.pending > pendingRows.length ? (
                  <p className="hint">
                    还有 {batchView.batch.pending - pendingRows.length} 条未展开，去完整队列里处理。
                  </p>
                ) : null}
              </>
            )}

            {running !== null ? (
              <p className="hint dock__running" data-testid="agent-dock-running" role="status">
                {running}
              </p>
            ) : null}
            {notice ? (
              <p className="dock__notice" data-testid="agent-dock-notice" role="status">
                {notice}
              </p>
            ) : null}
            {failure ? (
              <p className="dock__error" role="alert" data-testid="agent-dock-failure">
                {failure.title}
                {failure.reason ? `（${failure.reason}）` : ''}
                <span className="dock__detail">{failure.detail}</span>
              </p>
            ) : null}
          </section>

          <section className="dock__section" data-testid="agent-dock-submit">
            <h3 className="dock__h3">提交审批请求</h3>
            <p className="hint">
              提交表单只有审批队列页一处：字段、草稿、失败回执都在那一屏里。栏里不画第二份，
              免得在窄栏填了一半、切页后看到空表。
            </p>
            {onOpenApprovals ? (
              <button
                type="button"
                className="button button--small"
                data-testid="agent-dock-open-submit"
                onClick={onOpenApprovals}
              >
                去审批队列提交
              </button>
            ) : (
              <p className="hint" data-testid="agent-dock-submit-nowhere">
                这一栏没有跳转目标：只能看与裁决，提交请到审批队列页。
              </p>
            )}
          </section>

          <details className="dock__section dock__section--note" data-testid="agent-dock-scope-note">
            <summary className="dock__h3" data-testid="agent-dock-scope-summary">
              这一栏做不到什么（点开看）
            </summary>
            <div data-testid="agent-dock-scope-body">
              <p className="hint">
                宿主还没有「对话、规划、调用工具」的 agent 命令：`agent-runtime` 里没有模型回路，
                所以这里没有聊天记录、也没有「正在思考」。任何看起来像聊天的东西都是编的，所以这里不画。
              </p>
              <p className="hint">
                这一栏能做的只有三件真事：读 AI 侧车状态并开关它、读待审批队列并就地裁决（驳回必须选闭集原因）、
                把要提交请求的人送到审批队列页（表单只在那一处）。入队不等于放行，批准也只是产生一条
                granted_approval——那次调用有没有真的发生，这里看不到。等真正的 agent 通道上了 IPC，
                这一栏才是它该长出来的地方。
              </p>
            </div>
          </details>
        </div>
      )}
    </aside>
  );
}

/** 闭集收窄：宿主只认这几个词，别处的值一律忽略。 */
function isDenialReason(value: string): value is DenialReason {
  return (DENIAL_REASONS as readonly string[]).includes(value);
}

/** 从任意抛出物里取一句能读的说明；不吞掉类名。 */
function messageOf(error: unknown): string {
  if (error instanceof Error) {
    return error.message;
  }
  if (typeof error === 'string') {
    return error;
  }
  return '读取失败（抛出物不是 Error）';
}
