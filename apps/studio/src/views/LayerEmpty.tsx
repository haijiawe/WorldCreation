/**
 * 空层不是错误。
 *
 * 表格空着有两种完全不同的原因：世界真的还没发生这一层的事，或者历史被裁剪／
 * 有断层／负载读不出。只有第一种才该说“还没有事实”；后三种必须由覆盖判定
 * 说出来（“我们看不见”），绝不能被压成一句“这里什么都没有”。
 *
 * 所以这里显式读一次判定：`no_facts_written` 才是空层，其余一律不作为空层处理。
 * 判定本身来自 `coverage.tsx`，与 Rust 的 `Coverage::verdict()` 同序。
 */
import type { Coverage } from '@worldcreation/contracts';

import { coverageVerdict } from './coverage';
import type { LayerName } from './LayerSummary';

import './layers.css';

export interface LayerNoFactsProps {
  readonly layer: LayerName;
  /**
   * 去看诊断页。这里不自己跳转：路由归世界页管，面板只负责把“我想去”这件事
   * 交给它。没给回调时不画按钮，只留一句说明。
   */
  readonly onOpenDiagnostics?: () => void;
}

/**
 * 这一层是不是“世界确实还没发生”。
 *
 * 判据是 host 的 verdict 而不是 `facts_matched === 0` 单独一项：历史被裁剪光时
 * `facts_matched` 也是 0，但那是“看不见”，说成“还没发生”就是撒谎。
 */
export function layerIsEmpty(coverage: Coverage): boolean {
  return coverageVerdict(coverage) === 'no_facts_written' && coverage.facts_matched === 0;
}

export function LayerNoFacts({ layer, onOpenDiagnostics }: LayerNoFactsProps) {
  return (
    <div className="layer-empty" data-testid={`layer-${layer}-no-facts`}>
      <p className="layer-empty__title">这一层还没有事实</p>
      <p className="layer-empty__explanation">
        不是读取失败，也不是历史被裁剪，而是这个世界还没走到这一层。日志是完整的，
        这里空着只是因为还没有东西可写。
      </p>
      {onOpenDiagnostics === undefined ? (
        <p className="hint" data-testid={`layer-${layer}-no-diagnostics-hint`}>
          可以从诊断页看完整的日志与覆盖情况。
        </p>
      ) : (
        <button
          type="button"
          className="layer-empty__cta"
          data-testid={`layer-${layer}-open-diagnostics`}
          onClick={onOpenDiagnostics}
        >
          去看诊断页
        </button>
      )}
    </div>
  );
}
