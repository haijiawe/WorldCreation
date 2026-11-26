/**
 * 世界页下部的页签区。
 *
 * 三条约定写在这里，避免每个页签各写一套：
 * 1. **所有页签始终挂载**：投影查询在面板自己的 hook 里，卸载页签会丢掉已加载的行
 *    并重新发一次请求，所以非活动面板只加 `hidden`（以及 `aria-hidden` 语义——
 *    `hidden` 本身就会把它从可访问树里摘掉），不卸载。
 * 2. **可访问性按 WAI-ARIA tabs 模式**：`role="tablist"` / `role="tab"` /
 *    `role="tabpanel"`，活动页签 `aria-selected="true"` 且 `tabIndex=0`，其余 `-1`，
 *    页签与面板用 `aria-controls` / `aria-labelledby` 互指。
 * 3. **键盘**：←/→ 循环切换，Home/End 跳到首尾，焦点跟着选中项走（roving tabindex）。
 *    只处理水平 LTR，本页没有 RTL 布局。
 */
import { useRef, useState, type KeyboardEvent, type ReactNode } from 'react';

export interface WorldTabItem {
  /** 稳定 id，同时用于 aria-controls / testid，不要用序号。 */
  readonly id: string;
  readonly label: string;
  /**
   * 语义组。同一个组的页签在视觉上连在一起，组与组之间画一条分隔线；
   * 这样六个分区在读者眼里是「四段」，而不是一排等距按钮。
   *
   * 它只影响显示：不改变键盘顺序（键盘仍是 ←/→ 走完整个列表），也不改变
   * a11y 树（仍是同一个 tablist）。分组的**文字**在「此刻」的分区地图里给出。
   */
  readonly group?: string;
  /** 面板内容；即使当前不是活动页签也会挂载（见文件头约定 1）。 */
  readonly content: ReactNode;
}

export interface WorldTabsProps {
  /** testid 与 aria id 的命名空间，例如 `world-tab`。 */
  readonly idPrefix: string;
  /** tablist 的无障碍名称。 */
  readonly label: string;
  readonly tabs: readonly WorldTabItem[];
  /** 初始活动页签；缺省或不在 tabs 里时用第一个。 */
  readonly defaultActiveId?: string;
  /**
   * 受控模式：给了 `activeId` 就由调用方决定活动页签。
   *
   * 需要它是因为别的面板要能「跳到诊断页」（五层的空态里那个按钮）。
   * 面板自己拿不到页签状态，所以状态必须上提到世界页。
   */
  readonly activeId?: string;
  /** 受控模式下的选中回调。 */
  readonly onActiveChange?: (id: string) => void;
}

export function WorldTabs({
  idPrefix,
  label,
  tabs,
  defaultActiveId,
  activeId,
  onActiveChange,
}: WorldTabsProps) {
  const firstId = tabs[0]?.id ?? '';
  const [ownId, setOwnId] = useState<string>(() => {
    if (defaultActiveId !== undefined && tabs.some((tab) => tab.id === defaultActiveId)) {
      return defaultActiveId;
    }
    return firstId;
  });
  // 受控优先：外部给了 activeId 就不再听自己的 state。
  const selectedId = activeId ?? ownId;
  const select = (id: string): void => {
    if (onActiveChange === undefined) {
      setOwnId(id);
      return;
    }
    onActiveChange(id);
  };
  // roving tabindex 需要真实的 DOM 引用：选中项变化后把焦点也移过去，
  // 否则键盘用户按一次 → 之后焦点还停在旧按钮上，视觉与焦点状态会分叉。
  const buttons = useRef<Array<HTMLButtonElement | null>>([]);

  const handleKeyDown = (event: KeyboardEvent<HTMLButtonElement>, index: number): void => {
    const last = tabs.length - 1;
    if (last < 0) {
      return;
    }
    let next: number;
    switch (event.key) {
      case 'ArrowRight':
        next = index >= last ? 0 : index + 1;
        break;
      case 'ArrowLeft':
        next = index <= 0 ? last : index - 1;
        break;
      case 'Home':
        next = 0;
        break;
      case 'End':
        next = last;
        break;
      default:
        return;
    }
    // 只有方向键被吃掉：其他按键（Tab、Enter、空格）保持原生行为。
    event.preventDefault();
    const target = tabs[next];
    if (target === undefined) {
      return;
    }
    select(target.id);
    buttons.current[next]?.focus();
  };

  return (
    <div className="world-tabs" data-testid={`${idPrefix}-root`}>
      <div className="world-tabs__list" role="tablist" aria-label={label}>
        {tabs.map((tab, index) => {
          const active = tab.id === selectedId;
          // 组的第一项加分隔线：只画在组与组之间，不在开头画。
          const groupStart = index > 0 && tab.group !== tabs[index - 1]?.group;
          return (
            <button
              key={tab.id}
              type="button"
              role="tab"
              id={`${idPrefix}-${tab.id}`}
              aria-controls={`${idPrefix}-panel-${tab.id}`}
              aria-selected={active}
              tabIndex={active ? 0 : -1}
              className={active ? 'world-tabs__tab world-tabs__tab--active' : 'world-tabs__tab'}
              data-testid={`${idPrefix}-button-${tab.id}`}
              data-active={active}
              data-group={tab.group}
              data-group-start={groupStart || undefined}
              ref={(node) => {
                buttons.current[index] = node;
              }}
              onClick={() => {
                select(tab.id);
              }}
              onKeyDown={(event) => {
                handleKeyDown(event, index);
              }}
            >
              {tab.label}
            </button>
          );
        })}
      </div>
      {tabs.map((tab) => {
        const active = tab.id === selectedId;
        return (
          <div
            key={tab.id}
            role="tabpanel"
            id={`${idPrefix}-panel-${tab.id}`}
            aria-labelledby={`${idPrefix}-${tab.id}`}
            hidden={!active}
            tabIndex={0}
            className="world-tabs__panel"
            data-testid={`${idPrefix}-panel-${tab.id}`}
            data-active={active}
          >
            {tab.content}
          </div>
        );
      })}
    </div>
  );
}
