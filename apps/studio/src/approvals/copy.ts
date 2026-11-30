/**
 * 审批队列在面板上的展示用词（JOB-0061）。
 *
 * 这里的每条映射都是把一个 *wire 词* 配一份中文释义，而 wire 词始终
 * 与释义一起打印。这是刻意的：操作者对着截图念一个
 * engineer, or matching a row against `审批数据库`, needs the token the host actually stored —
 * 纯中文标签的表格是搜不出来的。
 *
 * 单独放一个模块，是为了让列表、决定控件与提交表单共用同一套
 * 词表，而不是三份各自漂移的副本。这里是文案而非逻辑；此处不判定
 * 任何关于某个决定效果的语义。
 */
import type { ApprovalState, DenialReason } from './client';
import { APPROVAL_REASON_LABELS } from './errors';

/**
 * 操作者可选的每页条数。
 *
 * 50 是默认值（`DEFAULT_APPROVAL_LIMIT`）；宿主会把超过 1000 的值截住，所以
 * 最大的选项停在这条上限之下，页面也就不会悄悄请求一个宿主
 * rewrites.
 */
export const LIMIT_CHOICES = [10, 50, 200, 500] as const;

/** 每种状态一句短徽章文案。旁边同时打印传输用词，以便日志行对得上。 */
export const STATE_COPY: Record<ApprovalState, string> = {
  pending: '待裁决',
  approved: '已批准',
  denied: '已拒绝',
  expired: '已过期',
};

/*每种拒绝原因的简短释义；同样始终附带 wire 词。 */
export const DENIAL_SHORT: Record<DenialReason, string> = {
  approval_operator_declined: '操作员拒绝',
  approval_policy_forbidden: '世界策略禁止',
  approval_out_of_scope: '超出授权范围',
  approval_risk_too_high: '风险过高',
  approval_budget_spent: '预算已用尽',
  approval_stale_world: '世界已不存在',
};

/*`app-api` 拼写的 scope 词，附一份阅读辅助。 */
export const SCOPE_COPY: Record<string, string> = {
  one_shot: '一次性（one_shot）',
  repeating: '可重复（repeating）',
};

/*拒绝词及其简短释义，或者当词表扩充时直接给出这个词本身。 */
export function denialLabel(word: string | null): string {
  if (word === null || word.trim() === '') {
    return '（宿主没有给出拒绝理由）';
  }
  const short = DENIAL_SHORT[word as DenialReason];
  if (short !== undefined) {
    return `${short}（${word}）`;
  }
  const label = APPROVAL_REASON_LABELS[word];
  return label === undefined ? word : `${label}（${word}）`;
}
