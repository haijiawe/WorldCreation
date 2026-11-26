/**
 * 内容包里的命名规则集清单（JOB-0121 的界面一半）。
 *
 * # 为什么在前端解一遍 JSON
 *
 * 包里的 `templates/rulesets.json` 在载入内容包时已经被 `world-content` 校验过一次（id 形状、
 * 唯一性、`name_zh` 非空、`rules` 段与包 `rules` 同一套校验）。这里再解一遍**只为一件事**：
 * 建世界时把可选项列给人看。真正拍板的仍是宿主 `materialise_with_pack_and_ruleset`——点了包里
 * 没有的 id，宿主会报 `unknown-ruleset` 并列出可用 id，界面的清单只是提示，不是权威。
 *
 * 所以这里的原则是「宁可少列，不可瞎列」：任何一行形状不对就跳过那一行，整份文档读不懂就
 * 当成「这个包没有预设」，绝不猜一个 id 塞进下拉框——猜错的 id 会在建世界时变成一个失败。
 */

/** 包内规则集清单的路径，与宿主 `RULESETS_DOCUMENT` 同一个。 */
export const RULESETS_DOCUMENT = 'templates/rulesets.json';

/** 规则集 id 的字节上限，与宿主 `RULESET_ID_MAX_BYTES` 一致。 */
export const RULESET_ID_MAX_BYTES = 32;

/** 宿主只接受小写字母、数字与连字符组成的 id。 */
const RULESET_ID_PATTERN = /^[a-z0-9-]+$/;

/** 下拉框里的一个选项。 */
export interface RulesetOption {
  /** 交给 `create_world` 的稳定 id。 */
  readonly id: string;
  /** 给人看的中文名（文档里的 `name_zh`）。 */
  readonly nameZh: string;
}

/**
 * 从 `templates/rulesets.json` 的原文里读出可选项。
 *
 * 返回顺序就是文档顺序（作者写的第一条排在前面）；同 id 重复时只留第一条。
 * 读不懂、没有 `rulesets` 数组、单行形状不对，都只影响它自己。
 */
export function parseRulesets(text: string): readonly RulesetOption[] {
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    return [];
  }
  if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) {
    return [];
  }
  const rows = (parsed as Record<string, unknown>)['rulesets'];
  if (!Array.isArray(rows)) {
    return [];
  }
  const seen = new Set<string>();
  const options: RulesetOption[] = [];
  for (const row of rows) {
    if (typeof row !== 'object' || row === null || Array.isArray(row)) {
      continue;
    }
    const record = row as Record<string, unknown>;
    const id = typeof record['id'] === 'string' ? record['id'].trim() : '';
    const nameZh = typeof record['name_zh'] === 'string' ? record['name_zh'].trim() : '';
    if (id === '' || !RULESET_ID_PATTERN.test(id)) {
      continue;
    }
    if (new TextEncoder().encode(id).length > RULESET_ID_MAX_BYTES) {
      continue;
    }
    if (nameZh === '' || seen.has(id)) {
      continue;
    }
    seen.add(id);
    options.push({ id, nameZh });
  }
  return options;
}
