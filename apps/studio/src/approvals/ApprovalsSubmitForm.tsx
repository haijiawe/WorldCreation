/**
 * 提交表单：把一条新请求放进队列（JOB-0061）。
 *
 * # 没有“请求人”字段，本表单也如实说明
 *
 * `ApprovalSubmitRequest` 是 `{ tool, granted_at, expires_at, scope, note }` —— 宿主没有
 * agent 身份、没有 task id、没有调用者这一列。所以表单不去编造一个：它告诉
 * 操作者，自由文本 `note` *就是* 该写“谁在请求、请求什么”的地方，因为那个
 * note is what the deciding human will read. A fabricated "申请人" input would look authoritative
 * 字段只存在于 UI 里、然后在 wire 上被丢弃才是真正要紧的事。
 *
 * # 提交从不授予权限
 *
 * The button says 提交到队列, and the parent words the receipt around `pending`. That is not
 * 出于礼貌：`ApprovalService` 只持有队列，从不持有运行时，所以提交不可能
 * 产出一个可用的 capability，而这件事在 wire 上的回答是 `state: "pending"` —— 任何
 * 在此处看到别的值的客户端，都是在读另一次调用的回复。
 *
 * `noteByteLength` 计的是 UTF-8 字节，以匹配宿主的 `MAX_NOTE_BYTES` 检查，后者数的是
 * 字节而非字符：一个中文字符是三个字节，所以一条 512 字符的 note 屏幕上看
 * 很短，却会被宿主拒绝。计数器在提交被拒之前就发出警告，
 * 而不是之后。
 */
import type { FormEvent } from 'react';

import {
  APPROVAL_SCOPES,
  APPROVAL_TOOLS,
  MAX_NOTE_BYTES,
  noteByteLength,
} from './client';
import { SCOPE_COPY } from './copy';

export function ApprovalsSubmitForm({
  busy,
  tool,
  scope,
  grantedAt,
  expiresAt,
  note,
  onTool,
  onScope,
  onGrantedAt,
  onExpiresAt,
  onNote,
  onSubmit,
}: {
  busy: boolean;
  tool: string;
  scope: string;
  grantedAt: string;
  expiresAt: string;
  note: string;
  onTool: (value: string) => void;
  onScope: (value: string) => void;
  onGrantedAt: (value: string) => void;
  onExpiresAt: (value: string) => void;
  onNote: (value: string) => void;
  onSubmit: (event: FormEvent) => void;
}) {
  const bytes = noteByteLength(note);
  return (
    <form className="approvals__form" data-testid="approvals-submit-form" onSubmit={onSubmit}>
      <h3 className="apx__block-title">提交一条审批请求</h3>
      <p className="hint" data-testid="approvals-submit-requester-hint">
        宿主只接受一段自由文本（note，≤ {MAX_NOTE_BYTES} 字节），没有单独的“申请人”字段：谁在请求、想做什么，都写进这一段，
        裁决人看到的就是原文。
      </p>
      <div className="approvals__form-grid">
        <label>
          工具
          <select
            data-testid="approvals-submit-tool"
            value={tool}
            disabled={busy}
            onChange={(event) => {
              onTool(event.target.value);
            }}
          >
            {APPROVAL_TOOLS.map((name) => (
              <option key={name} value={name}>
                {name}
              </option>
            ))}
          </select>
        </label>
        <label>
          scope
          <select
            data-testid="approvals-submit-scope"
            value={scope}
            disabled={busy}
            onChange={(event) => {
              onScope(event.target.value);
            }}
          >
            {APPROVAL_SCOPES.map((name) => (
              <option key={name} value={name}>
                {SCOPE_COPY[name] ?? name}
              </option>
            ))}
          </select>
        </label>
        <label>
          窗口开始 tick
          <input
            type="number"
            min={0}
            data-testid="approvals-submit-granted-at"
            value={grantedAt}
            disabled={busy}
            onChange={(event) => {
              onGrantedAt(event.target.value);
            }}
          />
        </label>
        <label>
          窗口结束 tick
          <input
            type="number"
            min={0}
            data-testid="approvals-submit-expires-at"
            value={expiresAt}
            disabled={busy}
            onChange={(event) => {
              onExpiresAt(event.target.value);
            }}
          />
        </label>
      </div>
      <label className="approvals__note-field">
        请求说明 / 申请人
        <textarea
          data-testid="approvals-submit-note"
          value={note}
          disabled={busy}
          rows={3}
          onChange={(event) => {
            onNote(event.target.value);
          }}
        />
      </label>
      <p
        className={bytes > MAX_NOTE_BYTES ? 'hint approvals__bytes--over' : 'hint'}
        data-testid="approvals-submit-bytes"
      >
        {bytes} / {MAX_NOTE_BYTES} 字节（按 UTF-8 计算，一个中文字通常 3 字节）
      </p>
      <button type="submit" className="button" data-testid="approvals-submit" disabled={busy}>
        {busy ? '正在提交…' : '提交到队列'}
      </button>
    </form>
  );
}
