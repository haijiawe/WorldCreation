/**
 * Studio 设计系统的公共出口。
 *
 * 其他单元只从这里取组件，不要深挖到具体文件——这样以后拆文件、加变体都只在
 * `theme/` 内部发生，调用方不需要跟着改 import。
 *
 * 样式：`theme/tokens.css`（令牌）与 `theme/widgets.css`（组件样式）由
 * `src/styles.css` 顶部 `@import`，因此这里不 import CSS——避免同一份样式被
 * 两个入口重复打包。
 */
export { Panel } from './Panel';
export type { PanelProps, PanelTone } from './Panel';

export { Badge } from './Badge';
export type { BadgeProps, BadgeVariant } from './Badge';

export { Stat } from './Stat';
export type { StatProps, StatTone } from './Stat';

export { Field } from './Field';
export type { FieldProps } from './Field';

export { Toolbar } from './Toolbar';
export type { ToolbarProps } from './Toolbar';

export { EmptyState } from './EmptyState';
export type { EmptyStateProps } from './EmptyState';

export { ErrorState } from './ErrorState';
export type { ErrorStateProps } from './ErrorState';

export { LoadingState } from './LoadingState';
export type { LoadingStateProps } from './LoadingState';

export { SplitPane } from './SplitPane';
export type { SplitPaneProps } from './SplitPane';

export { Section } from './Section';
export type { SectionProps } from './Section';

export { useMediaQuery, readMediaQuery } from './useMediaQuery';

export { ThemeToggle } from './ThemeToggle';
export type { ThemeToggleProps } from './ThemeToggle';

export {
  applyTheme,
  DARK_SCHEME_QUERY,
  initTheme,
  isThemeChoice,
  prefersDarkScheme,
  readStoredTheme,
  resolveTheme,
  storeTheme,
  THEME_ATTRIBUTE,
  THEME_STORAGE_KEY,
} from './themeMode';
export type { ResolvedTheme, ThemeChoice } from './themeMode';
