import { useSyncExternalStore } from 'react';

/**
 * 读取一条 CSS 媒体查询，返回它当前是否匹配。
 *
 * 为什么不用「监听 window.resize 再比宽度」：媒体查询的求值规则（含 DPR、
 * 缩放、`prefers-*`）由浏览器负责，自己比 `innerWidth` 会与之漂移。这里把
 * `MediaQueryList` 当成外部 store 交给 `useSyncExternalStore`，订阅与快照各一次。
 *
 * `fallback` 是宿主没有 `matchMedia` 时的取值（本仓的 jsdom 就是这种情况）。
 * 默认 `true`：桌面外壳按「宽」渲染，测试里可用 `vi.stubGlobal('matchMedia', ...)`
 * 注入窄窗口替身来覆盖折叠态。
 */
export function useMediaQuery(query: string, fallback = true): boolean {
  return useSyncExternalStore(
    (onStoreChange) => subscribeMedia(query, onStoreChange),
    () => readMediaQuery(query, fallback),
    () => fallback,
  );
}

/** 纯函数：当前环境是否匹配；没有 `matchMedia` 时返回 `fallback`。 */
export function readMediaQuery(query: string, fallback = true): boolean {
  const media = typeof window === 'undefined' ? undefined : window.matchMedia;
  if (typeof media !== 'function') {
    return fallback;
  }
  return media.call(window, query).matches;
}

/**
 * 订阅媒体查询变化。没有 `matchMedia` 时返回空退订函数——不是静默失败，而是
 * 「这个宿主没有可订阅的媒体状态」，此时快照恒定等于 `fallback`。
 */
function subscribeMedia(query: string, onStoreChange: () => void): () => void {
  const media = typeof window === 'undefined' ? undefined : window.matchMedia;
  if (typeof media !== 'function') {
    return () => undefined;
  }

  const list = media.call(window, query);
  // 只为「屏幕宽度跨过断点」这类真实变化重渲染，不对每帧 resize 反应。
  if (typeof list.addEventListener === 'function') {
    list.addEventListener('change', onStoreChange);
    return () => list.removeEventListener('change', onStoreChange);
  }
  // 旧宿主只有已废弃的 addListener；保留它，避免在不支持 addEventListener 的环境里
  // 整块 UI 失去响应（类型上仍在 DOM lib 中）。
  list.addListener(onStoreChange);
  return () => list.removeListener(onStoreChange);
}
