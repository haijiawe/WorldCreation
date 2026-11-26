/**
 * 写动作的三态词汇，以及写动作成功后的回执。
 *
 * 这个文件存在的理由只有一个：让「已入队」和「已批准」在类型层面就不是同一件事。
 *
 * - `Write` 是**唯一**的写状态：`idle → running → done | failed`。`done` 与 `failed` 互斥，
 *   所以「先报错又显示成功」或者「进行中还挂着上一次的回执」这两种混淆在结构上不可能出现。
 * - 回执的 `data-kind` 在提交时是 `queued`，裁决时是 `approved` / `denied` / `expired`。
 *   两者样式也不同（见 `approvals.css` 的 `[data-kind='queued']` 与 `[data-kind='approved']`）：
 *   排队是黄色「只是排在队里」，批准是蓝色「已产生 granted_approval」，不能靠读句子才分得出来。
 */
import type { ApprovalDecision } from './client';
import { STATE_COPY, denialLabel } from './copy';
import type { ApprovalFailure } from './errors';

/** 一次写动作的答案：是谁问的（提交还是裁决）加上宿主回的裁决回执。 */
export interface Answer {
  readonly kind: 'submit' | 'decide';
  readonly decision: ApprovalDecision;
}

/**
 * 写动作的状态机。
 *
 * `running` 自带 `label`，因为「正在进行」必须说清正在做哪件事：是「正在把请求送进队列」，
 * 还是「正在批准 #7」。一律显示「正在处理…」会让操作员在刷新慢的时候重复点击。
 */
export type Write =
  | { readonly status: 'idle' }
  | { readonly status: 'running'; readonly label: string }
  | { readonly status: 'done'; readonly answer: Answer }
  | { readonly status: 'failed'; readonly failure: ApprovalFailure };

/** 正在写的时候任何按钮都必须禁用——这是防重复提交的唯一一道 UI 闸。 */
export function writeBusy(write: Write): boolean {
  return write.status === 'running';
}

/** 回执种类词：提交永远是 `queued`，与「已批准」不是同一个词。 */
export function answerKind(answer: Answer): string {
  return answer.kind === 'submit' ? 'queued' : answer.decision.state;
}

const DECIDE_TITLES: Readonly<Record<ApprovalDecision['state'], string>> = {
  pending: '已入队',
  approved: '已批准',
  denied: '已驳回',
  expired: '已过期',
};

export function answerTitle(answer: Answer): string {
  return answer.kind === 'submit' ? '已入队' : DECIDE_TITLES[answer.decision.state];
}

export function AnswerReceipt({ answer }: { answer: Answer }) {
  const { decision } = answer;
  const submitted = answer.kind === 'submit';
  return (
    <section
      className="apx__receipt"
      data-testid="approvals-answer"
      data-kind={answerKind(answer)}
      data-state={decision.state}
      role="status"
    >
      <h3 data-testid="approvals-answer-title">{answerTitle(answer)}</h3>
      <p data-testid="approvals-answer-line">
        {submitted
          ? `已入队：id #${decision.id}，状态 ${decision.state} · 待裁决 ${decision.pending} 条 · 审计 ${decision.audit_total} 条`
          : `已裁决：id #${decision.id} → ${decision.state} · 待裁决 ${decision.pending} 条 · 审计 ${decision.audit_total} 条 · 本次过期 ${decision.expired} 条`}
      </p>
      {submitted ? (
        <p className="hint" data-testid="approvals-answer-not-granted">
          入队不是批准：这条请求现在只是排在队里，还没有任何权限。批准它才会产生一条
          granted_approval；在批准之前，任何「agent 已经能调用它」的说法都不成立。
        </p>
      ) : null}
      {!submitted && decision.state === 'approved' ? (
        <p className="hint" data-testid="approvals-answer-granted">
          已批准：宿主为 id #{decision.id} 记录了 granted_approval。这个面板看不到那次调用是否真的发生，
          也不宣称任何调用已经放行——「有权限」和「已执行」是两件事。
        </p>
      ) : null}
      {!submitted && decision.state === 'denied' ? (
        <p className="hint" data-testid="approvals-answer-denial">
          拒绝已记录，理由是 {denialLabel(decision.denial)}。这条请求不会被执行。
        </p>
      ) : null}
      {!submitted && decision.state === 'expired' ? (
        <p className="hint" data-testid="approvals-answer-expired">
          裁决返回 {STATE_COPY.expired}：窗口在裁决之前就关闭了。没有产生任何权限，这条请求也不会被执行。
        </p>
      ) : null}
    </section>
  );
}
