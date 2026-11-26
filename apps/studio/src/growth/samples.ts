/**
 * 成长档案的「样本流」：把真实读到的一页叙事行，按样本的样子摆出来，并如实标注每个字段的来源。
 *
 * # 为什么需要这一层
 *
 * 面板原来只报一次导出的汇总（写了几条、跳了几条），读者看不到“样本长什么样”。样本流要回答的是
 * 逐行的问题：哪一刻（tick）、说的是谁、质量多少、有没有被脱敏。但这四个字段在今天的宿主里并不都
 * 存在，所以这个文件的核心不是排版，而是**把每个字段的来路写清楚**：
 *
 *   * `tick` / `sequence` / `proposal_id` / `text` / `intact` —— 真实字段，来自已注册的
 *     `narrative_query`（`crates/app-api/src/narrative.rs:259-273` 的 `NarrativeRowDto`）。
 *   * `quality` —— **常量占位 0.5**。`crates/app-api/src/growth.rs:83` 的 `QUALITY_UNASSESSED`
 *     注释说得很直白：“We have no quality signal.”。导出写出的每一条记录都带这个值
 *     （`crates/app-api/src/growth.rs:335`），所以这里的 0.5 不是测量结果，是一个诚实占位。
 *   * `subject`（角色）—— **宿主没有提供**。`NarrativeRowDto` 故意丢掉了 `subject` 与 `kind`
 *     （`crates/app-api/src/narrative.rs:256-258` 的注释），所以前端拿不到“这一行是谁的”。
 *     导出侧是知道的（`growth_export` 只写 subject 是 living being 的行，
 *     `crates/app-api/src/growth.rs:195-236`），但它没有把逐行的 subject 回给界面。
 *   * `redactionApplied` —— 导出环节 **0 条**。Rust 导出只写 `names.json` 词典
 *     （`crates/app-api/src/growth.rs:372-401`），真正的替换发生在训练侧
 *     `services/training/worldcreation_training/redact.py:65-73` 的 7 条规则里，逐样本的
 *     `applied` 计数只落在训练制品里（`.../growth.py:766-770`），界面读不到。
 *
 * # 因此过滤只能是“这一页的过滤”
 *
 * 质量区间过滤发生在前端、作用于已经读进来的行。它不会重新向后端要数据，也不改变
 * `journal.jsonl` 里真正写出的内容——界面必须把这一点说出来，否则“过滤掉 3 条”会被当成
 * “导出少了 3 条”。而且因为质量只有一个值，任何不含 0.5 的区间都必然过滤空；这不是
 * “库里没有好样本”，是“我们还没有质量信号”。
 */
import type { NarrativeBatch, NarrativeRow } from '../narrative/client';

/**
 * 导出时每条记录携带的质量值。
 *
 * 与 `crates/app-api/src/growth.rs:83` 的 `QUALITY_UNASSESSED` 同值。这里重复写一遍是有意的：
 * 界面要显示这个数字，而前端不能 import Rust 常量；两处都由各自的测试钉住，改一处漏一处会立刻
 * 暴露成测试失败，而不是悄悄显示一个不再对应的值。
 */
export const EXPORTED_QUALITY = 0.5;

/** 界面上一句话说明这 0.5 的来路，避免它被当成评分。 */
export const QUALITY_PLACEHOLDER_LABEL = '常量占位 0.5（没有质量信号）';

/** 角色字段的固定说法：宿主 DTO 里没有它，界面不编。 */
export const SUBJECT_UNAVAILABLE_LABEL = '宿主未提供';

/** 脱敏字段的固定说法：导出不做脱敏。 */
export const REDACTION_EXPORT_LABEL = '0 条（导出不脱敏）';

/** 一次最多读多少行：样本流是“看一眼样本”，不是把整库拉进浏览器。 */
export const SAMPLE_PAGE_LIMIT = 50;

/**
 * 一条样本，字段全部显式派生自一条叙事行。
 *
 * `quality`/`subject`/`redactionApplied` 在今天的宿主里没有逐行来源，仍然保留为字段：它们描述的是
 * “导出后这条样本会带什么”，而不是“叙事行本身有什么”。等宿主补上真实信号时，只要换掉这里给值的地方。
 */
export interface GrowthSample {
  /** 稳定 key：同一世界里 (tick, sequence) 唯一，重新读取不会让 React 复用错行。 */
  readonly key: string;
  readonly tick: number;
  readonly sequence: number;
  readonly proposalId: string;
  readonly text: string;
  /** 存储侧的判断：正文还对不对得上 `text_hash`。false 是数据问题，不是世界不一致。 */
  readonly intact: boolean;
  /** 导出会写进 `payload.quality` 的值。今天是常量占位，见模块头。 */
  readonly quality: number;
  /** 质量是否只是一个占位值。today 恒为 true，界面据此加“占位”标记。 */
  readonly qualityIsPlaceholder: boolean;
  /** 角色：today 恒为 null，因为叙事行 DTO 不带 subject。 */
  readonly subject: null;
  /** 导出环节应用的脱敏规则数：today 恒为 0。 */
  readonly redactionApplied: number;
}

/** 把一批叙事行转成样本流。顺序保持宿主给的顺序（它已按 (tick, sequence) 排好）。 */
export function samplesFromBatch(batch: NarrativeBatch): readonly GrowthSample[] {
  return batch.rows.map(sampleFromRow);
}

function sampleFromRow(row: NarrativeRow): GrowthSample {
  return {
    key: `${row.tick}-${row.sequence}`,
    tick: row.tick,
    sequence: row.sequence,
    proposalId: row.proposal_id,
    text: row.text,
    intact: row.intact,
    quality: EXPORTED_QUALITY,
    qualityIsPlaceholder: true,
    subject: null,
    redactionApplied: 0,
  };
}

/** 质量区间，闭区间。`min`/`max` 都在 [0, 1] 内。 */
export interface QualityRange {
  readonly min: number;
  readonly max: number;
}

/** 默认区间：什么也不过滤。 */
export const FULL_QUALITY_RANGE: QualityRange = { min: 0, max: 1 };

/**
 * 解析一个用户输入的质量边界。
 *
 * 空白与非数字都退回 `fallback`——输入框是空的时候不该把列表过滤成空，那会让“还没填”看起来像
 * “没有样本”。数值会被夹到 [0, 1]：区间外的数字没有对应样本，夹住它至少让界面上的区间和实际
 * 过滤规则一致。
 */
export function parseQualityBound(raw: string, fallback: number): number {
  const trimmed = raw.trim();
  if (trimmed === '') {
    return fallback;
  }
  const value = Number(trimmed);
  if (!Number.isFinite(value)) {
    return fallback;
  }
  return Math.min(1, Math.max(0, value));
}

/** 从两个输入框的值得到区间。 */
export function qualityRangeOf(minRaw: string, maxRaw: string): QualityRange {
  return {
    min: parseQualityBound(minRaw, FULL_QUALITY_RANGE.min),
    max: parseQualityBound(maxRaw, FULL_QUALITY_RANGE.max),
  };
}

/** 下界大于上界：这个区间不包含任何数，界面要单独说一句，而不是显示“0 条”了事。 */
export function rangeIsInverted(range: QualityRange): boolean {
  return range.min > range.max;
}

/** 闭区间过滤。顺序与输入一致。 */
export function filterByQuality(
  samples: readonly GrowthSample[],
  range: QualityRange,
): readonly GrowthSample[] {
  if (rangeIsInverted(range)) {
    return [];
  }
  return samples.filter((sample) => sample.quality >= range.min && sample.quality <= range.max);
}

/**
 * 过滤语义的说明文字。
 *
 * 三件事必须同时说到，少一件就会误导：(1) 只作用于这一页；(2) 质量是常量占位，所以区间要么全选
 * 要么全不选；(3) 空结果不等于库里没有样本。区间反了的时候直接说不成立。
 */
export function qualityFilterNote(
  range: QualityRange,
  examined: number,
  matched: number,
): string {
  if (rangeIsInverted(range)) {
    return `下界 ${range.min} 大于上界 ${range.max}，这个区间不包含任何数。把两端调回来再看。`;
  }
  const scope =
    `过滤只作用于这一页读到的 ${examined} 行，不会重新向后端要数据，也不会改变 journal.jsonl 里真正写出的记录。`;
  const constant =
    `质量目前只有一个值 ${EXPORTED_QUALITY}（crates/app-api/src/growth.rs:83 的常量占位），` +
    `所以区间不包含它时结果必然为空——空不等于“库里没有好样本”，是我们还没有质量信号。`;
  return `${scope}当前区间 [${range.min}, ${range.max}] 命中 ${matched} 行。${constant}`;
}
