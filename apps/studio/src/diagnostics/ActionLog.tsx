/**
 * 操作日志：本会话内「成功写动作」的共享回看栏（诊断 / 模型 / 导入导出三页共用）。
 *
 * 为什么是模块级存储而不是 props 上下传：三个面板互不相识，也没有共同的父组件可以挂
 * Context（`App.tsx` 不在本单元写作用域内）。模块级存储让每个面板各自 `recordAction`，
 * 各自渲染一份按 scope 过滤的栏位，不需要任何一层组件传递。
 *
 * 三条刻意的边界：
 *
 *   1. **只记录成功的写动作**。失败已经在各自面板的错误块里带着稳定码与 correlation id
 *      展示过了；把失败混进「操作日志」会让「刚才发生了什么」这句话失去意义。
 *   2. **只在内存里**。不写 localStorage、不上报：这是「刚才我点了什么」的即时记忆，
 *      刷新后消失是正确行为，而不是缺陷。
 *   3. **容量有限（50 条）**。最新的在最前，超出丢最旧的 —— 日志是回看用的，越近越有用。
 */
import { useSyncExternalStore } from 'react';

/** 三个页面各自的域标记，用于把共享日志切成每页一块。 */
export type ActionScope = 'diagnostics' | 'models' | 'transfer';

export interface ActionLogEntry {
  /** 单调递增序号（本会话内唯一）。 */
  readonly id: number;
  /** ISO 8601（UTC）。这是 UI 会话时间，不是世界时间，也不参与确定性裁决。 */
  readonly at: string;
  readonly scope: ActionScope;
  readonly title: string;
  readonly detail: string | null;
}

/** 日志容量：超出后丢弃最旧的一条。 */
export const ACTION_LOG_CAPACITY = 50;

/** 当前快照。每次变化都换一个新数组，因此引用本身可以给 `useSyncExternalStore` 用。 */
let entries: readonly ActionLogEntry[] = [];
let nextId = 1;
const listeners = new Set<() => void>();

/** 空日志的共享常量：没有记录时快照引用也必须稳定，否则会无限重渲染。 */
const NO_ENTRIES: readonly ActionLogEntry[] = [];

function emit(): void {
  for (const listener of [...listeners]) {
    listener();
  }
}

export interface RecordActionInput {
  readonly scope: ActionScope;
  readonly title: string;
  /** 可选补充：路径、字节数、哈希等，便于回看时不必翻别的块。 */
  readonly detail?: string | null;
  /** 仅测试注入用；生产调用不传，取真实时钟。 */
  readonly at?: string;
}

/**
 * 记录一条成功的写动作，返回落库的条目（便于测试断言）。
 *
 * 空白 title 不会被拒绝（标题由调用方决定），但空白 detail 会归一成 `null`：一条
 * 只有空白的补充行在界面上是噪声。
 */
export function recordAction(input: RecordActionInput): ActionLogEntry {
  const detail = input.detail ?? null;
  const entry: ActionLogEntry = {
    id: nextId,
    at: input.at ?? new Date().toISOString(),
    scope: input.scope,
    title: input.title,
    detail: detail === null || detail.trim().length === 0 ? null : detail,
  };
  nextId += 1;
  entries = [entry, ...entries].slice(0, ACTION_LOG_CAPACITY);
  emit();
  return entry;
}

/** 清空日志（界面上是「清空」，测试里是 `beforeEach`）。 */
export function clearActionLog(): void {
  if (entries.length === 0) {
    return;
  }
  entries = NO_ENTRIES;
  emit();
}

/** 读当前快照。返回的引用在内容不变时保持不变。 */
export function getActionLog(): readonly ActionLogEntry[] {
  return entries;
}

/** 订阅变化；返回退订函数。 */
export function subscribeActionLog(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** 组件侧读取：本会话操作日志（新→旧）。 */
export function useActionLog(): readonly ActionLogEntry[] {
  return useSyncExternalStore(subscribeActionLog, getActionLog, getActionLog);
}

export interface ActionLogProps {
  /** 给定则只显示该页的动作；省略则显示整个会话。 */
  readonly scope?: ActionScope;
  readonly title?: string;
}

/**
 * 操作日志栏。
 *
 * 没有条目时渲染一句说明而不是空白：一个「空的日志」和一个「没接上的日志」在界面上
 * 长得一样，写明「还没有成功的写动作」把后者区分出来。
 */
export function ActionLog({ scope, title = '操作日志（本会话）' }: ActionLogProps) {
  const all = useActionLog();
  const visible = scope === undefined ? all : all.filter((entry) => entry.scope === scope);

  return (
    <div className="action-log" data-testid="action-log">
      <h3>{title}</h3>
      <p className="action-log__meta" data-testid="action-log-count">
        共 {visible.length} 条
        {scope === undefined ? '' : `（仅本页；会话内共 ${all.length} 条）`}
        {' '}· 只记录成功的写动作，仅保存在内存里
      </p>
      {visible.length === 0 ? (
        <p className="hint" data-testid="action-log-empty">
          本会话还没有成功的写动作。
        </p>
      ) : (
        <>
          <ol className="action-log__list">
            {visible.map((entry, index) => (
              <li className="action-log__item" key={entry.id} data-testid={`action-log-entry-${index}`}>
                <span
                  className="action-log__time"
                  data-testid={`action-log-entry-${index}-time`}
                  title={entry.at}
                >
                  {entry.at.slice(11, 19)}
                </span>
                <span className="action-log__scope" data-testid={`action-log-entry-${index}-scope`}>
                  {entry.scope}
                </span>
                <span className="action-log__title" data-testid={`action-log-entry-${index}-title`}>
                  {entry.title}
                </span>
                {entry.detail === null ? null : (
                  <span className="action-log__detail" data-testid={`action-log-entry-${index}-detail`}>
                    {entry.detail}
                  </span>
                )}
              </li>
            ))}
          </ol>
          <div className="action-log__actions">
            <button
              type="button"
              className="button button--quiet"
              data-testid="action-log-clear"
              onClick={clearActionLog}
            >
              清空操作日志
            </button>
          </div>
        </>
      )}
    </div>
  );
}
