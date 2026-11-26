/**
 * 诊断页的「错误区」：环里有几条、失败计数器到了多少、最近五条错误。
 *
 * 这三件事放在一个文件里，因为它们回答的是同一个问题的不同侧面：「现在有多少错、最近的
 * 是什么」。只给环不设计数器，读者会把 20 条的容量上限读成「总共就失败了 20 次」；
 * 只给计数器不给环，读者知道有失败却看不到是哪一次。
 *
 * 两条不变式：
 *
 *   1. 环在线上是最旧在前，**只在这里反转**：读支持报告的人要最新的在最上面，而环本身
 *      对 `diagnostics.json` 必须保持追加语义。序号因此是「在线上数组里的位置」，让人仍能
 *      说「第三近的失败」，而不必编一个从未拿到的时间戳。
 *   2. 空态与失败态分开写。`diagnostics-errors-empty` 说的是「确实没有记录到错误」，
 *      读取本身失败由面板顶部的错误卡负责，两者不能共用一句话。
 */
import type { DiagnosticsReport } from './client';
import { SAMPLE_NOT_PROVIDED } from './HealthHeadline';

/** 面板渲染多少条错误环条目（环本身保留 20 条）。 */
export const VISIBLE_ERRORS = 5;

/**
 * 错误计数：环里现在有几条，以及「失败」类计数器到了多少。
 *
 * 两件事放在一起，因为它们回答的是同一个问题的两个面：「现在有多少错」。环会覆盖
 * （容量 20），计数器不会；只给其中一个都会被读成另一个的意思。
 */
export function ErrorCount({ report }: { readonly report: DiagnosticsReport }) {
  const failures = report.metrics.find((row) => row.name === 'model.failures') ?? null;
  return (
    <div className="facts" data-testid="diagnostics-error-count">
      <h3>错误计数</h3>
      <p className="rows__meta">
        错误环内 <span className="facts__u64">{report.errors.length}</span> 条（容量 20，满了会覆盖最旧的）
        {' '}· <code>model.failures</code>{' '}
        {failures === null ? (
          <span data-testid="diagnostics-error-count-missing">{SAMPLE_NOT_PROVIDED}</span>
        ) : (
          <span className="facts__u64" data-testid="diagnostics-error-count-failures">
            {failures.value}
          </span>
        )}
      </p>
    </div>
  );
}

/**
 * 错误环，新的在前。
 *
 * 错误码与 correlation id 都是长且不含空白的串，所以给它们 `title`：屏幕上折行之后，
 * 鼠标悬停仍能拿到完整值去 grep。
 */
export function ErrorRing({ errors }: { readonly errors: DiagnosticsReport['errors'] }) {
  const visible = [...errors].reverse().slice(0, VISIBLE_ERRORS);
  return (
    <div className="facts" data-testid="diagnostics-errors">
      <h3>最近错误（新→旧）</h3>
      {visible.length === 0 ? (
        <p className="hint" data-testid="diagnostics-errors-empty">
          最近没有记录到错误。这是「确实没有」，不是读取失败 —— 读取失败会在页面上方单独报错。
        </p>
      ) : (
        <ul className="rows">
          {visible.map((error, index) => (
            <li
              className="rows__item"
              key={`${errors.length - index}-${error.code}-${error.correlation_id}`}
              data-testid={`diagnostics-error-${index}`}
            >
              <div className="rows__head">
                <code
                  className="error-line__code"
                  data-testid={`diagnostics-error-${index}-code`}
                  title={error.code}
                >
                  {error.code}
                </code>
                <span className="rows__meta" data-testid={`diagnostics-error-${index}-source`}>
                  {error.source}
                </span>
              </div>
              <p className="rows__meta" data-testid={`diagnostics-error-${index}-message`}>
                {error.message}
              </p>
              <p className="rows__meta">
                correlation id{' '}
                <span
                  className="facts__path"
                  data-testid={`diagnostics-error-${index}-correlation`}
                  title={error.correlation_id}
                >
                  {error.correlation_id}
                </span>
              </p>
            </li>
          ))}
        </ul>
      )}
      {errors.length > visible.length ? (
        <p className="hint" data-testid="diagnostics-errors-truncated">
          共保留 {errors.length} 条，这里只显示最近 {visible.length} 条；完整错误环在导出的诊断包里。
        </p>
      ) : null}
    </div>
  );
}
