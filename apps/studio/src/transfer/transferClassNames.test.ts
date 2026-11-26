/**
 * **类名对账**：JSX 里渲染的类名 与 `transfer.css` 里定义的类名必须一一对上。
 *
 * 为什么需要这条测试：这块区域曾经漂移过 —— 记录里是样式表写着 `transfer-item*`、JSX 改成
 * 了 `transfer-attempts*`（或反过来），结果预检/尝试列表在页面上完全没有样式，而且**没有
 * 任何测试会失败**：`getByTestId` 照样找得到元素，样式没了只有肉眼看得出。类名是样式与
 * 标记之间唯一的那根线，两边不一致时不会有运行时错误，只会有「看起来没坏但很难读」。
 *
 * 两个方向都查，因为两个方向的漂移表现不同：
 *   * JSX 有、CSS 无 → 那个区域掉样式（就是当初发生的那种）。
 *   * CSS 有、JSX 无 → 死样式：改类名时漏改样式表，留下的规则永远不会命中，
 *     下次有人照着它写新标记就会写出新的漂移。
 *
 * 权威名选 `transfer-attempts*` 而不是 `transfer-item*`：这块列表的单位是**一次导入尝试**
 * （每条带状态、来源、detail），`attempt` 描述的正是这个单位，`item` 只是个泛称 —— 泛称
 * 在半年后会变成「到底是哪一项」的问题。所以样式表以 `attempts` 为准，`item` 不作为选择器
 * 出现（这条由下面的 `not.toMatch` 钉住）。
 */
import { readFileSync, readdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

import { describe, expect, it } from 'vitest';

const here = dirname(fileURLToPath(import.meta.url));
const css = readFileSync(join(here, 'transfer.css'), 'utf8');

/** 本目录下所有会渲染标记的源文件（不含测试自身）。 */
const sources = readdirSync(here)
  .filter((name) => name.endsWith('.tsx') && !name.includes('.test.'))
  .map((name) => ({ name, text: readFileSync(join(here, name), 'utf8') }));

/**
 * 由模板字符串拼出来的类名：静态扫不到（`transfer-attempts__status--${status}`），
 * 所以它们的每一个具体取值都在这里列全。加新状态时必须同时更新这张表与样式表。
 */
const TEMPLATED_CLASSES = [
  'transfer-attempts__status--running',
  'transfer-attempts__status--done',
  'transfer-attempts__status--failed',
];

/** 从 `className="a b"` 里取出属于这两个前缀的类名；含 `${` 的交给上面的表。 */
function renderedClassNames(): Map<string, string> {
  const found = new Map<string, string>();
  const pattern = /className=(?:"([^"]*)"|\{`([^`]*)`\})/g;
  for (const { name, text } of sources) {
    for (const match of text.matchAll(pattern)) {
      const literal = match[1] ?? match[2] ?? '';
      for (const token of literal.split(/\s+/)) {
        // 模板片段（含 `${`）自己不是一个完整的类名，交给 TEMPLATED_CLASSES。
        if (token.includes('${') || token.length === 0) {
          continue;
        }
        if (!token.startsWith('transfer') && !token.startsWith('world-transfer')) {
          continue;
        }
        found.set(token, name);
      }
    }
  }
  for (const name of TEMPLATED_CLASSES) {
    found.set(name, '（模板字符串）');
  }
  return found;
}

/** 样式表里所有 `.transfer*` / `.world-transfer*` 选择器的类名。 */
function styledClassNames(): Set<string> {
  const found = new Set<string>();
  for (const match of css.matchAll(/\.(transfer[\w-]*|world-transfer[\w-]*)/g)) {
    found.add(match[1] ?? '');
  }
  return found;
}

describe('transfer 类名对账', () => {
  it('JSX 渲染的每个 transfer 类名都在样式表里有定义', () => {
    const styled = styledClassNames();
    const missing = [...renderedClassNames()].filter(([token]) => !styled.has(token));
    // 报告具体是哪几个、分别出现在哪个文件里 —— 只说「有缺失」等于没给线索。
    expect(missing.map(([token, file]) => `${token}（${file}）`)).toEqual([]);
  });

  it('样式表里的每个 transfer 类名都被 JSX 用到（没有死样式）', () => {
    const rendered = renderedClassNames();
    const dead = [...styledClassNames()].filter((token) => !rendered.has(token));
    expect(dead).toEqual([]);
  });

  it('尝试列表的权威类名是 attempts，样式表里不再出现 item 变体', () => {
    // 这条钉住的正是当初那次漂移：`transfer-item*` 不得再作为选择器出现。
    expect(css).not.toMatch(/\.transfer-item[\w-]*/);
    expect(css).toContain('.transfer-attempts__item');
  });
});
