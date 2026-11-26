import type { ReactNode } from 'react';

export interface FieldProps {
  /** 字段名。必须自解释；不要用占位符代替标签。 */
  readonly label: ReactNode;
  /**
   * 控件的 id。给了才会渲染 `<label htmlFor>`（点击标签聚焦控件）。
   * 没给时标签只作视觉分组——此时控件自己要有 `aria-label`。
   */
  readonly htmlFor?: string;
  /** 填写提示：格式、范围、单位。有 `error` 时让位给错误。 */
  readonly hint?: ReactNode;
  /** 校验错误。出现即替代 `hint`，并用 `role="alert"` 让读屏立刻读到。 */
  readonly error?: ReactNode;
  /** 必填标记：只在标签后加一个星号，不改变控件本身的 `required`。 */
  readonly required?: boolean;
  readonly children: ReactNode;
  readonly className?: string;
  readonly testId?: string;
}

/**
 * 表单字段容器：标签 + 控件 + 提示/错误，三行一列。
 *
 * 收拢这一层是为了两件事：错误出现时提示必须让位（而不是同时显示「请输入 8 位数字」
 * 和「格式不对」），以及小屏下标签永远在控件上方——两列标签在驾驶舱的窄面板里会读串。
 */
export function Field({
  label,
  htmlFor,
  hint,
  error,
  required = false,
  children,
  className,
  testId,
}: FieldProps) {
  const classes = ['ds-field'];
  if (className !== undefined && className !== '') {
    classes.push(className);
  }

  const labelBody = (
    <>
      {label}
      {required ? (
        <span className="ds-field__required" aria-hidden="true">
          {' '}
          *
        </span>
      ) : null}
    </>
  );

  return (
    <div className={classes.join(' ')} data-testid={testId} data-invalid={error !== undefined}>
      {htmlFor !== undefined ? (
        <label className="ds-field__label" htmlFor={htmlFor}>
          {labelBody}
        </label>
      ) : (
        <span className="ds-field__label">{labelBody}</span>
      )}
      <div className="ds-field__control">{children}</div>
      {error !== undefined ? (
        <p className="ds-field__error" role="alert">
          {error}
        </p>
      ) : hint !== undefined ? (
        <p className="ds-field__hint">{hint}</p>
      ) : null}
    </div>
  );
}
