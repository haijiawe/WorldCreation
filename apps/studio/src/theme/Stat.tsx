export type StatTone = 'default' | 'accent' | 'warn' | 'danger';

export interface StatProps {
  /** 指标名，例如「tick」「待审批」。 */
  readonly label: string;
  /**
   * 真实值。`null`/`undefined` 表示「这一位没有数据源」——此时渲染
   * `missingText`，**绝不**回退成 0；伪造的 0 会被读成「确实是零」。
   */
  readonly value: string | number | null | undefined;
  /** 单位，例如「ms」「条」。只在有值时渲染。 */
  readonly unit?: string;
  /** 缺值时的说明文案，默认「无数据」。 */
  readonly missingText?: string;
  /** 等宽字体，默认开：tick、id、计数都必须逐位对齐。 */
  readonly mono?: boolean;
  readonly tone?: StatTone;
  /** 悬停说明；缺值时未提供则自动写「这一位没有数据源」。 */
  readonly title?: string;
  readonly testId?: string;
  readonly className?: string;
}

/**
 * 单个数值读数：标签在上、值在下。
 *
 * 这是驾驶舱里最基础的「仪表」。它刻意不做格式化魔法——数字怎么来的、怎么格式化的
 * 由调用方决定（wire 上的 u64 一律是十进制字符串，不要在这里转 `number`）。
 */
export function Stat({
  label,
  value,
  unit,
  missingText = '无数据',
  mono = true,
  tone = 'default',
  title,
  testId,
  className,
}: StatProps) {
  const hasValue = value !== null && value !== undefined && value !== '';
  const classes = ['ds-stat', `ds-stat--${tone}`];
  if (mono) {
    classes.push('ds-stat--mono');
  }
  if (className !== undefined && className !== '') {
    classes.push(className);
  }

  const hint = title ?? (hasValue ? undefined : '这一位没有数据源：这里不显示 0，也不推测值。');

  return (
    <div
      className={classes.join(' ')}
      data-testid={testId}
      data-state={hasValue ? 'value' : 'missing'}
      title={hint}
    >
      <span className="ds-stat__label">{label}</span>
      <span className="ds-stat__value">
        {hasValue ? (
          <>
            {String(value)}
            {unit !== undefined ? <span className="ds-stat__unit">{unit}</span> : null}
          </>
        ) : (
          <span className="ds-stat__missing">{missingText}</span>
        )}
      </span>
    </div>
  );
}
