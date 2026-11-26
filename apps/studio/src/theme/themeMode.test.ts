import { afterEach, describe, expect, it, vi } from 'vitest';

import {
  DARK_SCHEME_QUERY,
  THEME_ATTRIBUTE,
  THEME_STORAGE_KEY,
  applyTheme,
  initTheme,
  isThemeChoice,
  prefersDarkScheme,
  readStoredTheme,
  resolveTheme,
  storeTheme,
} from './themeMode';

/**
 * 主题解析的单元测试。
 *
 * 这里钉的是「意图 → 属性」这条链上的四件事，而不是颜色：
 *   1. 三种意图各自解析成哪个值（尤其 system 要跟着系统走，不能钉死）；
 *   2. 存储里出现脏值 / 存储本身不可用时，退回 system 而不是抛异常——
 *      首帧前的异常会白屏，这条必须由测试守住；
 *   3. 落到 DOM 上的是 data-theme，且只有 light/dark 两个值；
 *   4. 存储写的是「用户选了什么」，不是「解析成了什么」，否则换系统主题后应用不再跟随。
 *
 * 测试里一律显式传入假 Storage，不碰 jsdom 的 localStorage：
 * 只有自己控制的 storage 才能稳定地模拟「读会抛」这种宿主环境。
 */

/** 最小 Storage：只有被测代码用到的那两个方法。 */
function fakeStorage(initial: Record<string, string> = {}): Storage & { readonly data: Map<string, string> } {
  const data = new Map<string, string>(Object.entries(initial));
  return {
    data,
    get length(): number {
      return data.size;
    },
    clear(): void {
      data.clear();
    },
    getItem(key: string): string | null {
      return data.get(key) ?? null;
    },
    key(index: number): string | null {
      return [...data.keys()][index] ?? null;
    },
    removeItem(key: string): void {
      data.delete(key);
    },
    setItem(key: string, value: string): void {
      data.set(key, value);
    },
  } as Storage & { readonly data: Map<string, string> };
}

function stubMatchMedia(matches: boolean): { query: string | null } {
  const seen: { query: string | null } = { query: null };
  vi.stubGlobal(
    'matchMedia',
    vi.fn((query: string) => {
      seen.query = query;
      return { matches, media: query, addEventListener: () => {}, removeEventListener: () => {} };
    }),
  );
  return seen;
}

afterEach(() => {
  vi.unstubAllGlobals();
  document.documentElement.removeAttribute(THEME_ATTRIBUTE);
});

describe('resolveTheme', () => {
  // 表驱动：四行覆盖「意图 × 系统偏好」的全部组合。system 与显式选择的差别只在这里，
  // 所以这一张表就是「跟随系统」这条需求的可执行定义。
  const cases: Array<{
    choice: 'system' | 'light' | 'dark';
    systemDark: boolean;
    expected: 'light' | 'dark';
    why: string;
  }> = [
    { choice: 'system', systemDark: true, expected: 'dark', why: '跟随系统：系统暗则暗' },
    { choice: 'system', systemDark: false, expected: 'light', why: '跟随系统：系统亮则亮' },
    { choice: 'dark', systemDark: false, expected: 'dark', why: '显式选择压过系统偏好' },
    { choice: 'light', systemDark: true, expected: 'light', why: '显式选择压过系统偏好' },
  ];

  for (const item of cases) {
    it(item.why, () => {
      expect(resolveTheme(item.choice, item.systemDark)).toBe(item.expected);
    });
  }
});

describe('isThemeChoice', () => {
  it('接受三个合法意图', () => {
    expect(isThemeChoice('system')).toBe(true);
    expect(isThemeChoice('light')).toBe(true);
    expect(isThemeChoice('dark')).toBe(true);
  });

  it('拒绝旧版本残留与手改出来的值', () => {
    // 'auto' 是早期版本的写法；'Dark' 是大小写错位。两者都不该被当成合法意图，
    // 否则读到它们的用户会被钉在一个没人维护的分支上。
    for (const value of ['auto', 'Dark', '', 'system ', null, undefined, 0, {}]) {
      expect(isThemeChoice(value)).toBe(false);
    }
  });
});

describe('readStoredTheme', () => {
  it('没存过就退回 system', () => {
    expect(readStoredTheme(fakeStorage())).toBe('system');
  });

  it('存过就照读', () => {
    expect(readStoredTheme(fakeStorage({ [THEME_STORAGE_KEY]: 'dark' }))).toBe('dark');
    expect(readStoredTheme(fakeStorage({ [THEME_STORAGE_KEY]: 'light' }))).toBe('light');
  });

  it('脏值不抛错，退回 system', () => {
    expect(readStoredTheme(fakeStorage({ [THEME_STORAGE_KEY]: 'sepia' }))).toBe('system');
  });

  it('存储不可用（宿主禁止）时退回 system', () => {
    expect(readStoredTheme(undefined)).toBe('system');
  });

  it('getItem 抛异常时退回 system 而不是让首帧崩掉', () => {
    const hostile = fakeStorage();
    hostile.getItem = () => {
      throw new Error('SecurityError');
    };
    expect(() => readStoredTheme(hostile)).not.toThrow();
    expect(readStoredTheme(hostile)).toBe('system');
  });
});

describe('storeTheme', () => {
  it('把「意图」写进固定键，而不是解析后的结果', () => {
    const storage = fakeStorage();
    storeTheme('system', storage);
    // 关键：存的是 'system'。若这里存成解析后的 'dark'，用户下次换系统主题就不再跟随了。
    expect(storage.getItem(THEME_STORAGE_KEY)).toBe('system');

    storeTheme('dark', storage);
    expect(storage.getItem(THEME_STORAGE_KEY)).toBe('dark');
  });

  it('写不进去不算错误（隐私模式下 setItem 会抛）', () => {
    const hostile = fakeStorage();
    hostile.setItem = () => {
      throw new Error('QuotaExceededError');
    };
    expect(() => storeTheme('dark', hostile)).not.toThrow();
  });

  it('没有存储时静默返回', () => {
    expect(() => storeTheme('dark', undefined)).not.toThrow();
  });
});

describe('applyTheme', () => {
  it('把解析结果写到传入的元素上', () => {
    const root = document.createElement('div');
    applyTheme('dark', root);
    expect(root.getAttribute(THEME_ATTRIBUTE)).toBe('dark');
    applyTheme('light', root);
    expect(root.getAttribute(THEME_ATTRIBUTE)).toBe('light');
  });

  it('不传元素时写到 documentElement', () => {
    applyTheme('dark');
    expect(document.documentElement.getAttribute(THEME_ATTRIBUTE)).toBe('dark');
  });

  it('元素缺失时不抛错', () => {
    expect(() => applyTheme('dark', null)).not.toThrow();
  });
});

describe('prefersDarkScheme', () => {
  it('读系统的 prefers-color-scheme', () => {
    const seen = stubMatchMedia(true);
    expect(prefersDarkScheme()).toBe(true);
    // 查询串必须来自常量：三处各写一份字面量，改一处就会静默失配。
    expect(seen.query).toBe(DARK_SCHEME_QUERY);
  });

  it('系统亮色时返回 false', () => {
    stubMatchMedia(false);
    expect(prefersDarkScheme()).toBe(false);
  });

  it('宿主没有 matchMedia（jsdom / 老 WebView）时按亮色处理', () => {
    vi.stubGlobal('matchMedia', undefined);
    expect(prefersDarkScheme()).toBe(false);
  });
});

describe('initTheme', () => {
  it('首帧就把解析结果落到根元素上', () => {
    stubMatchMedia(false);
    const result = initTheme(fakeStorage({ [THEME_STORAGE_KEY]: 'dark' }));

    expect(result.choice).toBe('dark');
    expect(result.resolved).toBe('dark');
    expect(document.documentElement.getAttribute(THEME_ATTRIBUTE)).toBe('dark');
  });

  it('跟随系统时不把 system 写进 DOM', () => {
    stubMatchMedia(true);
    const result = initTheme(fakeStorage());

    expect(result.choice).toBe('system');
    expect(result.resolved).toBe('dark');
    // data-theme 只取 light/dark；写成 'system' 会让所有选择器同时失配。
    expect(document.documentElement.getAttribute(THEME_ATTRIBUTE)).toBe('dark');
  });

  it('返回的意图与落到 DOM 的值同源（避免开关与属性分叉）', () => {
    stubMatchMedia(true);
    const result = initTheme(fakeStorage({ [THEME_STORAGE_KEY]: 'light' }));
    expect(result).toEqual({ choice: 'light', resolved: 'light' });
    expect(document.documentElement.getAttribute(THEME_ATTRIBUTE)).toBe('light');
  });
});
