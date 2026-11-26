import type { ReactNode } from 'react';

import type { ThemeChoice } from './themeMode';

/**
 * 主题三档开关：自动 / 亮 / 暗。
 *
 * 为什么是三个按钮而不是一个「切换」开关：两态开关表达不了「跟随系统」这个意图，
 * 而「跟随系统」恰恰是默认值——用一个只有明暗的开关，用户第一次点它就等于悄悄
 * 关掉了自动跟随，而且没有回头路。三个按钮把这件事摊开：当前是哪一档，
 * `aria-pressed` 就落在哪一个上。
 *
 * 用 `role="group"` + `aria-pressed` 而不是 `radio`：这是「同一设置的三个快捷方式」，
 * 不是单选表单；组语义已经够读屏软件报出「主题，三个按钮，当前『自动』已按下」。
 */
export interface ThemeToggleProps {
  /** 当前意图（不是解析结果）：跟随系统时高亮的是「自动」。 */
  choice: ThemeChoice;
  /** 选中某一档。写存储与落到 DOM 由外层统一做。 */
  onChange: (choice: ThemeChoice) => void;
}

interface ThemeOption {
  readonly id: ThemeChoice;
  readonly label: string;
  readonly icon: ReactNode;
}

/** 16px 线性图标；与导航图标同一视觉重量（1.5 描边、圆头圆角）。 */
const OPTIONS: readonly ThemeOption[] = [
  {
    id: 'system',
    label: '自动',
    icon: (
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" aria-hidden="true">
        <circle cx="12" cy="12" r="8.25" />
        <path d="M12 3.75v16.5" strokeLinecap="round" />
        <path d="M12 3.75a8.25 8.25 0 0 1 0 16.5z" fill="currentColor" stroke="none" opacity="0.55" />
      </svg>
    ),
  },
  {
    id: 'light',
    label: '亮',
    icon: (
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" aria-hidden="true">
        <circle cx="12" cy="12" r="4" />
        <path
          d="M12 3v2M12 19v2M3 12h2M19 12h2M5.6 5.6l1.4 1.4M17 17l1.4 1.4M18.4 5.6L17 7M7 17l-1.4 1.4"
          strokeLinecap="round"
        />
      </svg>
    ),
  },
  {
    id: 'dark',
    label: '暗',
    icon: (
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" aria-hidden="true">
        <path
          d="M20 13.4A8.2 8.2 0 0 1 10.6 4a8.4 8.4 0 1 0 9.4 9.4z"
          strokeLinejoin="round"
        />
      </svg>
    ),
  },
];

export function ThemeToggle({ choice, onChange }: ThemeToggleProps) {
  return (
    <div className="theme-toggle" role="group" aria-label="主题" data-testid="theme-toggle">
      {OPTIONS.map((option) => {
        const active = option.id === choice;
        return (
          <button
            key={option.id}
            type="button"
            className={active ? 'theme-toggle__option theme-toggle__option--active' : 'theme-toggle__option'}
            data-testid={`theme-${option.id}`}
            aria-pressed={active}
            /* 折叠成图标条时文字被视觉隐藏，标题补回语义；展开态不必重复。 */
            title={`主题：${option.label}`}
            onClick={() => {
              onChange(option.id);
            }}
          >
            <span className="theme-toggle__icon">{option.icon}</span>
            <span className="theme-toggle__label">{option.label}</span>
          </button>
        );
      })}
    </div>
  );
}
