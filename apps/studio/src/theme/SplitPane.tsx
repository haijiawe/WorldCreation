import type { ReactNode } from 'react';

import { useMediaQuery } from './useMediaQuery';

export interface SplitPaneProps {
  /** 主区：列表、详情、表格。 */
  readonly main: ReactNode;
  /** 侧区：检视器、摘要、筛选。 */
  readonly side: ReactNode;
  /** 侧区放在哪一边，默认 `right`。 */
  readonly sideAt?: 'left' | 'right';
  /** 侧区宽度，默认 `18rem`。 */
  readonly sideWidth?: string;
  /** 窗口窄于该值（px）时折成单列，默认 900。 */
  readonly collapseAt?: number;
  /** 可访问名，说明这是一块分栏区域。 */
  readonly label?: string;
  readonly className?: string;
  readonly testId?: string;
}

/**
 * 两栏容器：主区 + 侧区，窄窗口自动折成上下单列。
 *
 * 折列用的是与外壳同一套 `useMediaQuery`（不是 CSS 媒体查询），因为侧区常常需要在
 * 折列后改变自己的渲染顺序或高度；媒体查询只能改样式，改不了这一点。
 * 没有 `matchMedia` 的宿主按「宽」渲染（见 `useMediaQuery` 的 `fallback`）。
 */
export function SplitPane({
  main,
  side,
  sideAt = 'right',
  sideWidth = '18rem',
  collapseAt = 900,
  label,
  className,
  testId,
}: SplitPaneProps) {
  const wide = useMediaQuery(`(min-width: ${collapseAt}px)`, true);

  const classes = ['ds-split'];
  if (!wide) {
    classes.push('ds-split--stacked');
  }
  if (sideAt === 'left') {
    classes.push('ds-split--side-left');
  }
  if (className !== undefined && className !== '') {
    classes.push(className);
  }

  return (
    <div
      className={classes.join(' ')}
      style={{ gridTemplateColumns: wide ? `minmax(0, 1fr) minmax(0, ${sideWidth})` : undefined }}
      data-testid={testId}
      data-layout={wide ? 'split' : 'stacked'}
      aria-label={label}
      role={label === undefined ? undefined : 'group'}
    >
      <div className="ds-split__main">{main}</div>
      <div className="ds-split__side">{side}</div>
    </div>
  );
}
