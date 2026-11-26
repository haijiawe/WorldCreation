/**
 * 主题选择（亮 / 暗 / 跟随系统）。
 *
 * 三件事必须在这里一次说清，否则主题会变成「每个组件各记一份」：
 *   1. 用户的选择存在 localStorage 里，键名唯一（`worldcreation.studio.theme`）；
 *   2. 真正落到 DOM 上的只有一个属性：`<html data-theme="light|dark">`。
 *      所有颜色规则都挂在 `tokens.css` 的 `:root` 与 `:root[data-theme='dark']` 上，
 *      所以「切主题」就是把根元素这一个属性换掉，不碰任何组件；
 *   3. 首帧之前就要定好。`main.tsx` 在 `createRoot` 之前调用 `initTheme()`，
 *      否则暗色用户会先看到一帧白底再跳成黑色。
 *
 * `system` 不写进 DOM：`data-theme` 只取两个具体值。跟随系统时用
 * `prefers-color-scheme` 解析一次，系统主题变化时由 App 里的 `useMediaQuery` 重新解析——
 * 存进去的仍然是「system」这个意图，不是解析后的结果；否则用户换一次系统主题，
 * 应用就永久钉死在当时解析出的那一档上。
 */

/** 用户能选的三种意图。 */
export type ThemeChoice = 'system' | 'light' | 'dark';

/** 真正落到 `<html data-theme>` 上的两个值。 */
export type ResolvedTheme = 'light' | 'dark';

/** localStorage 键名。带应用前缀，同一 origin 下不与其他键冲突。 */
export const THEME_STORAGE_KEY = 'worldcreation.studio.theme';

/** 主题属性的名字；tokens.css 与测试都引用它，避免三处各写一个字面量。 */
export const THEME_ATTRIBUTE = 'data-theme';

/** 系统暗色的媒体查询。 */
export const DARK_SCHEME_QUERY = '(prefers-color-scheme: dark)';

/** 类型守卫：只接受三个合法取值，其余（旧版本残留、手改的存储）一律忽略。 */
export function isThemeChoice(value: unknown): value is ThemeChoice {
  return value === 'system' || value === 'light' || value === 'dark';
}

/**
 * 读 stored 值。没有存储（或宿主不允许访问 localStorage，例如某些沙箱 WebView）时
 * 退回 `system`——这是最不容易冒犯人的默认：用户什么都没选，就跟着系统走。
 */
export function readStoredTheme(storage: Storage | undefined = safeStorage()): ThemeChoice {
  if (storage === undefined) {
    return 'system';
  }
  try {
    const raw = storage.getItem(THEME_STORAGE_KEY);
    return isThemeChoice(raw) ? raw : 'system';
  } catch {
    // 隐私模式下 getItem 会抛：读不到就当作没设置过，而不是让外壳崩掉。
    return 'system';
  }
}

/** 写 stored 值。写不进去不算错误——本次会话里的选择仍然生效，只是下次打开会忘。 */
export function storeTheme(choice: ThemeChoice, storage: Storage | undefined = safeStorage()): void {
  if (storage === undefined) {
    return;
  }
  try {
    storage.setItem(THEME_STORAGE_KEY, choice);
  } catch {
    // 同上：存储不可用不影响当前会话。
  }
}

/** 系统当前是否偏好暗色；宿主没有 matchMedia（jsdom）时按亮色处理。 */
export function prefersDarkScheme(): boolean {
  const media = typeof window === 'undefined' ? undefined : window.matchMedia;
  if (typeof media !== 'function') {
    return false;
  }
  return media.call(window, DARK_SCHEME_QUERY).matches;
}

/** 纯函数：把「意图 + 系统偏好」解析成实际主题。 */
export function resolveTheme(choice: ThemeChoice, systemPrefersDark: boolean): ResolvedTheme {
  if (choice === 'system') {
    return systemPrefersDark ? 'dark' : 'light';
  }
  return choice;
}

/**
 * 把主题写到根元素上。第二参数的默认值就是 `document.documentElement`，
 * 测试里可以传一个假元素，不必碰全局 DOM。
 */
export function applyTheme(resolved: ResolvedTheme, root?: HTMLElement | null): void {
  const target = root ?? (typeof document === 'undefined' ? null : document.documentElement);
  if (target === null || target === undefined) {
    return;
  }
  target.setAttribute(THEME_ATTRIBUTE, resolved);
}

/**
 * 首帧之前调用：读存储 + 解析系统偏好 + 落到根元素，返回实际采用的两个值。
 *
 * 返回 `choice` 是为了让 App 的初始 state 与 DOM 上的属性同源——两处各自读一次存储，
 * 会出现「属性是暗色、开关停在亮色」的分叉。
 */
export function initTheme(storage: Storage | undefined = safeStorage()): {
  choice: ThemeChoice;
  resolved: ResolvedTheme;
} {
  const choice = readStoredTheme(storage);
  const resolved = resolveTheme(choice, prefersDarkScheme());
  applyTheme(resolved);
  return { choice, resolved };
}

/**
 * 拿 localStorage，拿不到就返回 undefined。
 *
 * 不能直接写 `window.localStorage`：在禁止存储的宿主里，**读这个属性本身**就会抛
 * SecurityError（不是返回 null），而首帧前的异常会白屏。
 */
function safeStorage(): Storage | undefined {
  if (typeof window === 'undefined') {
    return undefined;
  }
  try {
    return window.localStorage ?? undefined;
  } catch {
    return undefined;
  }
}
