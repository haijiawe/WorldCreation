/**
 * 审批页：一张长表拆成三区，并把「入队」与「批准」在视觉和文案上分开。
 *
 * 三区各管一件事，因为它们的时效性完全不同：
 * - 筛选栏：只对本页已读到的行生效（宿主没有过滤参数），所以它必须反复讲清分母。
 * - 待批队列：会过期的、要人现在做决定的那些行；键盘 j/k + 回车/退格可以直接裁决。
 * - 已决审计：已经发生的事，倒序排；裁决人、时间、理由分开写。
 *
 * 分块（JOB-0084）：一屏四块——读、筛、决、入队——每块一个静音小标题。之前是「一串同权重的东西」：
 * 规则段、工具条、筛选、裁决参数、两个区、表单全靠间距分开，读者要先读过才知道自己在哪一块。顺带
 * 修了两处顺序错位：读取失败与「正在读取」原来夹在裁决参数和队列之间，现在贴着读它的那个按钮；
 * 裁决参数（tick 与驳回理由）原来排在它所裁决的队列之前，现在就在队列上方。
 *
 * 写动作只有一个状态机（`Write`），`done` 与 `failed` 互斥。这是「入队≠放行」在 UI 上不被混淆的
 * 结构性保证：提交成功的回执 `data-kind='queued'`，裁决成功的回执 `data-kind='approved'|'denied'|'expired'`，
 * 两者标题不同、配色不同，而且都活在同一处——不可能出现「已批准」和「已入队」同时挂在屏幕上。
 */
import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import {
  APPROVAL_SCOPES,
  APPROVAL_TOOLS,
  DEFAULT_APPROVAL_LIMIT,
  DENIAL_REASONS,
  type ApprovalBatch,
  type ApprovalClient,
  type ApprovalScope,
  type ApprovalTool,
  type Decision,
  type DenialReason,
} from './client';
import { AnswerReceipt, writeBusy, type Write } from './ApprovalsAnswer';
import { ApprovalsAuditZone } from './ApprovalsAuditZone';
import { ApprovalsError } from './ApprovalsError';
import { ApprovalsFilters } from './ApprovalsFilters';
import { ApprovalsQueueZone } from './ApprovalsQueueZone';
import { ApprovalsSubmitForm } from './ApprovalsSubmitForm';
import { LIMIT_CHOICES } from './copy';
import { explainApprovalError, type ApprovalFailure } from './errors';
import {
  ALL,
  auditRows,
  pendingRows,
  selectRows,
  toolChoices,
  type StatusFilter,
  type ToolFilter,
  type WindowFilter,
} from './filters';
import './approvals.css';

type View =
  | { status: 'loading' }
  | { status: 'ready'; batch: ApprovalBatch }
  | { status: 'error'; failure: ApprovalFailure };

/** 裁决 tick 的默认值：0 是合法 tick，不是「未填写」。 */
const DEFAULT_TICK = '0';

function isApprovalTool(value: string): value is ApprovalTool {
  return (APPROVAL_TOOLS as readonly string[]).includes(value);
}

function isApprovalScope(value: string): value is ApprovalScope {
  return (APPROVAL_SCOPES as readonly string[]).includes(value);
}

function isDenialReason(value: string): value is DenialReason {
  return (DENIAL_REASONS as readonly string[]).includes(value);
}

/** tick 输入框里可能是空串，空串按 0 处理：宿主只接受整数 tick。 */
function tickOf(value: string): number {
  const parsed = Number(value);
  return Number.isFinite(parsed) && parsed >= 0 ? Math.trunc(parsed) : 0;
}

export interface ApprovalsPanelProps {
  readonly client: ApprovalClient;
  readonly limit?: number;
  /**
   * 面板自己画不画标题。
   *
   * 页面（`ApprovalsPage`）已经把「审批队列」写成 h1 并配了一句副标题；面板若再画一遍 h2 与同一句
   * 说明，一屏就有两个同名标题、两遍同一句话。页面挂载时传 false，标题归页面；单独使用（测试、
   * 别处嵌入）时保持默认 true，面板仍然自洽。
   */
  readonly titled?: boolean;
}

export function ApprovalsPanel({ client, limit: initialLimit, titled = true }: ApprovalsPanelProps) {
  const [limit, setLimit] = useState(initialLimit ?? DEFAULT_APPROVAL_LIMIT);
  const [view, setView] = useState<View>({ status: 'loading' });
  const [nonce, setNonce] = useState(0);
  const [write, setWrite] = useState<Write>({ status: 'idle' });

  const [status, setStatus] = useState<StatusFilter>(ALL);
  const [toolFilter, setToolFilter] = useState<ToolFilter>(ALL);
  const [windowFilter, setWindowFilter] = useState<WindowFilter>(ALL);

  const [tool, setTool] = useState<ApprovalTool>(APPROVAL_TOOLS[0]);
  const [scope, setScope] = useState<ApprovalScope>(APPROVAL_SCOPES[0]);
  const [grantedAt, setGrantedAt] = useState('0');
  const [expiresAt, setExpiresAt] = useState('100');
  const [note, setNote] = useState('');
  const [decideAt, setDecideAt] = useState(DEFAULT_TICK);
  const [denyReason, setDenyReason] = useState<DenialReason>(DENIAL_REASONS[0]);

  // 单调令牌：慢的旧答案不许覆盖新的答案（换 limit、点重读都会让旧请求作废）。
  const tokenRef = useRef(0);

  useEffect(() => {
    const token = tokenRef.current + 1;
    tokenRef.current = token;
    setView({ status: 'loading' });
    client
      .list({ limit })
      .then((batch) => {
        if (tokenRef.current === token) setView({ status: 'ready', batch });
      })
      .catch((error: unknown) => {
        if (tokenRef.current === token) {
          setView({ status: 'error', failure: explainApprovalError(error) });
        }
      });
    return () => {
      // 卸载或依赖变化时让在途答案失效，避免「已经被换掉的那次读取」写回状态。
      tokenRef.current += 1;
    };
  }, [client, limit, nonce]);

  const reload = useCallback(() => setNonce((value) => value + 1), []);

  const busy = writeBusy(write);
  const decideTick = tickOf(decideAt);

  async function submit(event: FormEvent): Promise<void> {
    event.preventDefault();
    if (busy) return;
    setWrite({ status: 'running', label: '正在提交审批请求（等宿主流回来才能确认）…' });
    try {
      const decision = await client.submit({
        tool,
        scope,
        grantedAt: tickOf(grantedAt),
        expiresAt: tickOf(expiresAt),
        note,
      });
      setWrite({ status: 'done', answer: { kind: 'submit', decision } });
      reload();
    } catch (error) {
      setWrite({ status: 'failed', failure: explainApprovalError(error) });
    }
  }

  async function decide(id: number, decision: Decision): Promise<void> {
    if (busy) return;
    setWrite({
      status: 'running',
      label: decision === 'approve' ? `正在批准 #${id}…` : `正在驳回 #${id}…`,
    });
    try {
      const answer = await client.decide({
        id,
        decision,
        at: decideTick,
        ...(decision === 'deny' ? { reason: denyReason } : {}),
      });
      setWrite({ status: 'done', answer: { kind: 'decide', decision: answer } });
      reload();
    } catch (error) {
      setWrite({ status: 'failed', failure: explainApprovalError(error) });
    }
  }

  const rows = view.status === 'ready' ? view.batch.rows : [];
  const filter = { status, tool: toolFilter, window: windowFilter, tick: decideTick };
  const visible = selectRows(rows, filter);
  const queueRows = pendingRows(visible);
  const audit = auditRows(visible);
  const pendingOnPage = pendingRows(rows).length;
  const hiddenPending = pendingOnPage - queueRows.length;
  const tools = toolChoices(rows);

  return (
    <section className="panel apx" data-testid="panel-approvals">
      {titled ? (
        <>
          <h2>审批队列</h2>
          <p className="panel__note">
            进程级队列 · approval_list / approval_submit / approval_decide
          </p>
        </>
      ) : null}
      <p className="hint apx__rule" data-testid="approvals-rule">
        入队不是批准，批准也不是权限。入队只是把请求放进队列；批准才会产生一条 granted_approval；
        而这条权限是否被真正执行，这个面板看不到，也不替宿主宣称。
      </p>

      {/* 四块分开：读 / 筛 / 决 / 入队。每块一个静音小标题，否则这一屏只有连排的控件与长句。 */}
      <section className="apx__block" data-testid="approvals-block-read">
        <h2 className="apx__block-title">读取与分页</h2>
        <div className="apx__toolbar">
          <label className="apx__field">
            <span>每页条数</span>
            <select
              data-testid="approvals-limit"
              value={limit}
              onChange={(event) => setLimit(Number(event.target.value))}
            >
              {LIMIT_CHOICES.map((choice) => (
                <option key={choice} value={choice}>
                  {choice}
                </option>
              ))}
            </select>
          </label>
          {/* 读失败时错误卡自己带一颗重试按钮：同一屏里不再画第二颗一模一样的按钮。 */}
          {view.status === 'error' ? null : (
            <button
              type="button"
              className="button"
              data-testid="approvals-reload"
              onClick={reload}
              disabled={view.status === 'loading'}
            >
              重新读取队列
            </button>
          )}
          {view.status === 'ready' ? (
            <p className="hint" data-testid="approvals-totals">
              共 {view.batch.total} 条 · 待裁决 {view.batch.pending} 条 · 审计 {view.batch.audit_total} 条
            </p>
          ) : null}
        </div>
        {/* 读取的三种结果紧贴读它的控件：读者不必先越过一张参数表才知道读失败了。 */}
        {view.status === 'loading' ? (
          <p className="hint" data-testid="approvals-loading">
            正在读取队列…
          </p>
        ) : null}
        {view.status === 'error' ? (
          <ApprovalsError failure={view.failure} onReload={reload} />
        ) : null}
      </section>

      <ApprovalsFilters
        filter={filter}
        tools={tools}
        shown={visible.length}
        read={rows}
        hiddenPending={hiddenPending}
        onStatus={setStatus}
        onTool={setToolFilter}
        onWindow={setWindowFilter}
        onReset={() => {
          setStatus(ALL);
          setToolFilter(ALL);
          setWindowFilter(ALL);
        }}
      />

      {view.status === 'ready' ? (
        <section className="apx__block" data-testid="approvals-block-decide">
          <h2 className="apx__block-title">裁决</h2>
          <section className="apx__params" data-testid="approvals-decide-params" aria-label="裁决参数">
            <label className="apx__field">
              <span>裁决 tick</span>
              <input
                type="number"
                min="0"
                step="1"
                data-testid="approvals-decide-at"
                value={decideAt}
                onChange={(event) => setDecideAt(event.target.value)}
              />
            </label>
            <label className="apx__field">
              <span>驳回理由（闭集，不可手填）</span>
              <select
                data-testid="approvals-deny-reason"
                value={denyReason}
                onChange={(event) => {
                  const next = event.target.value;
                  if (isDenialReason(next)) setDenyReason(next);
                }}
              >
                {DENIAL_REASONS.map((word) => (
                  <option key={word} value={word}>
                    {word}
                  </option>
                ))}
              </select>
            </label>
            <p className="hint apx__params-hint" data-testid="approvals-decide-at-hint">
              驳回理由只有 {DENIAL_REASONS.length} 个宿主认可的闭集理由词，没有自由文本——写进来的自由文本
              会被宿主拒绝，操作员却会以为理由已经记下了。裁决 tick 同时是「时间窗」筛选的参照点。
            </p>
            {write.status === 'running' ? (
              <p className="hint apx__running" role="status" data-testid="approvals-write-running">
                {write.label}
              </p>
            ) : null}
          </section>
          {view.batch.rows.length === 0 ? (
            <div className="apx__empty-block">
              <p data-testid="approvals-empty">队列是空的：宿主回答了 0 条请求。</p>
              <p className="hint" data-testid="approvals-empty-hint">
                这是「没有请求在等裁决」，不是读取失败——宿主明确回答了空队列。读取失败会显示错误卡片。
              </p>
            </div>
          ) : (
            <>
              {view.batch.truncated ? (
                <p className="hint" data-testid="approvals-truncated">
                  还有 {view.batch.total - view.batch.rows.length} 条没有显示。它们依然在队列里，也依然待裁决——
                  把每页条数调大可以看到它们。
                </p>
              ) : null}
              <div className="apx__zones">
                <ApprovalsQueueZone
                  rows={queueRows}
                  tick={decideTick}
                  busy={busy}
                  onApprove={(id) => void decide(id, 'approve')}
                  onDeny={(id) => void decide(id, 'deny')}
                />
                <ApprovalsAuditZone
                  rows={audit}
                  auditTotal={view.batch.audit_total}
                  tick={decideTick}
                />
              </div>
            </>
          )}
        </section>
      ) : null}

      {write.status === 'failed' ? (
        <ApprovalsError
          failure={write.failure}
          onReload={reload}
          testId="approvals-action-error"
        />
      ) : null}

      {write.status === 'done' ? <AnswerReceipt answer={write.answer} /> : null}

      <ApprovalsSubmitForm
        busy={busy}
        tool={tool}
        scope={scope}
        grantedAt={grantedAt}
        expiresAt={expiresAt}
        note={note}
        onTool={(value) => {
          if (isApprovalTool(value)) setTool(value);
        }}
        onScope={(value) => {
          if (isApprovalScope(value)) setScope(value);
        }}
        onGrantedAt={setGrantedAt}
        onExpiresAt={setExpiresAt}
        onNote={setNote}
        onSubmit={(event) => void submit(event)}
      />
    </section>
  );
}
