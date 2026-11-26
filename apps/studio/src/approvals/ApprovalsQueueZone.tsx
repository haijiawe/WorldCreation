/**
 * 待批队列区：只放 `pending` 行，并且自带键盘裁决。
 *
 * 键盘为什么绑在列表容器而不是 window：窗口级监听会在输入框里抢字符。这里的规则是
 * 「事件来自 INPUT/SELECT/TEXTAREA/BUTTON 就完全不处理」，所以往 note 里打字、点按钮、
 * 用下拉选驳回理由都不会触发裁决；只有焦点落在行（或者列表本身）上时键盘才生效。
 *
 * 光标（roving tabindex）用 `cursorId` 而不是下标：重读之后下标会指向另一条请求，
 * 而那意味着「回车批准的那条」换人了。用 id 记，行消失时自动回落到第一条。
 */
import { useRef, useState, type KeyboardEvent } from 'react';
import type { ApprovalRequest } from './client';
import { SCOPE_COPY, STATE_COPY } from './copy';
import { WINDOW_FILTER_LABELS, windowPhaseOf } from './filters';

/** 这些标签里的按键属于控件，不属于队列。 */
const CONTROL_TAGS = new Set(['INPUT', 'SELECT', 'TEXTAREA', 'BUTTON', 'OPTION']);

/** scope 在 DTO 里是裸字符串，宿主可能给一个本版本不认识的词。 */
function scopeLabel(scope: string): string {
  return (SCOPE_COPY as Readonly<Record<string, string>>)[scope] ?? `未知 scope（${scope}）`;
}

export interface ApprovalsQueueZoneProps {
  /** 已筛选的待批行，保持宿主顺序。 */
  readonly rows: readonly ApprovalRequest[];
  /** 时间窗参照 tick（与裁决 tick 同源）。 */
  readonly tick: number;
  /** 写动作进行中：禁用按钮并忽略键盘，避免重复提交。 */
  readonly busy: boolean;
  readonly onApprove: (id: number) => void;
  readonly onDeny: (id: number) => void;
}

export function ApprovalsQueueZone({
  rows,
  tick,
  busy,
  onApprove,
  onDeny,
}: ApprovalsQueueZoneProps) {
  const [cursorId, setCursorId] = useState<number | null>(null);
  const rowRefs = useRef(new Map<number, HTMLLIElement>());

  const found = rows.findIndex((row) => row.id === cursorId);
  const activeIndex = found < 0 ? (rows.length > 0 ? 0 : -1) : found;

  function moveTo(index: number): void {
    const row = rows[index];
    if (row === undefined) return;
    setCursorId(row.id);
    rowRefs.current.get(row.id)?.focus();
  }

  function handleKeyDown(event: KeyboardEvent<HTMLDivElement>): void {
    // 组合键留给浏览器；控件里的按键留给控件。
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    const target = event.target as HTMLElement | null;
    if (target !== null && (CONTROL_TAGS.has(target.tagName) || target.isContentEditable)) return;
    if (busy || activeIndex < 0) return;

    switch (event.key) {
      case 'j':
      case 'J':
      case 'ArrowDown': {
        event.preventDefault();
        moveTo(Math.min(activeIndex + 1, rows.length - 1));
        return;
      }
      case 'k':
      case 'K':
      case 'ArrowUp': {
        event.preventDefault();
        moveTo(Math.max(activeIndex - 1, 0));
        return;
      }
      case 'Enter': {
        const row = rows[activeIndex];
        if (row === undefined) return;
        event.preventDefault();
        onApprove(row.id);
        return;
      }
      case 'Backspace': {
        const row = rows[activeIndex];
        if (row === undefined) return;
        event.preventDefault();
        onDeny(row.id);
        return;
      }
      default:
        return;
    }
  }

  return (
    <section className="apx__zone" data-testid="approvals-queue-zone" aria-label="待批队列">
      <header className="apx__zone-head">
        <h3>
          待批队列 <span className="apx__count" data-testid="approvals-queue-count">{rows.length}</span>
        </h3>
        <p className="hint apx__keys" data-testid="approvals-queue-keys">
          键盘：<kbd>j</kbd>/<kbd>k</kbd>（或 ↓/↑）移动 · <kbd>回车</kbd> 批准 ·
          <kbd>退格</kbd> 驳回。焦点在输入框或按钮上时不响应。
        </p>
      </header>
      {rows.length === 0 ? (
        <p className="hint" data-testid="approvals-queue-empty">
          当前筛选下没有待批请求。这不是「队列空了」——是这一页读到的行里没有符合条件的待裁决项。
        </p>
      ) : (
        <div className="apx__keys-scope" onKeyDown={handleKeyDown} role="presentation">
          <ul
            className="apx__rows"
            data-testid="approvals-rows"
            role="listbox"
            aria-label="待批队列：j/k 移动，回车批准，退格驳回"
          >
            {rows.map((row, index) => {
              const isCursor = index === activeIndex;
              return (
                <li
                  key={row.id}
                  ref={(element) => {
                    if (element === null) rowRefs.current.delete(row.id);
                    else rowRefs.current.set(row.id, element);
                  }}
                  className="apx__row apx__row--pending"
                  data-testid={`approvals-row-${row.id}`}
                  data-state={row.state}
                  data-granted="false"
                  data-cursor={isCursor ? 'true' : 'false'}
                  role="option"
                  aria-selected={isCursor}
                  tabIndex={isCursor ? 0 : -1}
                  onFocus={() => setCursorId(row.id)}
                >
                  <div className="apx__row-head">
                    <span className="apx__tag" data-testid={`approvals-row-${row.id}-state`}>
                      {STATE_COPY[row.state]}
                    </span>
                    <code data-testid={`approvals-row-${row.id}-id`}>#{row.id}</code>
                    <span data-testid={`approvals-row-${row.id}-tool`}>{row.tool}</span>
                    <span data-testid={`approvals-row-${row.id}-scope`}>{scopeLabel(row.scope)}</span>
                    <span className="hint" data-testid={`approvals-row-${row.id}-window`}>
                      tick {row.granted_at} → {row.expires_at}（
                      {WINDOW_FILTER_LABELS[windowPhaseOf(row, tick)]}）
                    </span>
                  </div>
                  <p className="apx__note" data-testid={`approvals-row-${row.id}-note`}>
                    {row.note}
                  </p>
                  <p className="hint" data-testid={`approvals-row-${row.id}-not-granted`}>
                    待裁决：这条请求还没有任何权限。批准它才会产生一条 granted_approval。
                  </p>
                  <div className="apx__row-actions">
                    <button
                      type="button"
                      className="button"
                      data-testid={`approvals-row-${row.id}-approve`}
                      disabled={busy}
                      onClick={() => onApprove(row.id)}
                    >
                      批准
                    </button>
                    <button
                      type="button"
                      className="button apx__danger"
                      data-testid={`approvals-row-${row.id}-deny`}
                      disabled={busy}
                      onClick={() => onDeny(row.id)}
                    >
                      驳回
                    </button>
                  </div>
                </li>
              );
            })}
          </ul>
        </div>
      )}
    </section>
  );
}
