/**
 * The submit form: queue a new request (JOB-0061).
 *
 * # There is no "requester" field, and this form says so
 *
 * `ApprovalSubmitRequest` is `{ tool, granted_at, expires_at, scope, note }` — the host has no
 * agent identity, no task id, no caller column. So the form does not invent one: it tells the
 * operator that the free-text `note` *is* where "who is asking and what for" goes, because that
 * note is what the deciding human will read. A fabricated "申请人" input would look authoritative
 * in the UI and then be discarded on the wire.
 *
 * # Submitting never grants
 *
 * The button says 提交到队列, and the parent words the receipt around `pending`. That is not
 * politeness: `ApprovalService` holds only the queue and never a runtime, so a submit cannot
 * produce a live capability, and the wire answer for it is `state: "pending"` — a client that
 * ever saw anything else there would be reading a reply to a different call.
 *
 * `noteByteLength` counts UTF-8 bytes to match the host's `MAX_NOTE_BYTES` check, which counts
 * bytes and not characters: one Chinese character is three bytes, so a 512-character note is
 * refused by the host while looking short on screen. The counter warns before the submit is
 * refused rather than after.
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
