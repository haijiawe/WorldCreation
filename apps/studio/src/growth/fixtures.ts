/**
 * Report builders for the growth-journal tests.
 *
 * Kept out of `client.ts` so the production transport does not grow test-only surface, and next to
 * the tests that use it, the way `apps/studio/src/views/fixtures.ts` sits beside the layer panels.
 *
 * Every builder produces a report the wire could actually carry: `growthReport` defaults to the
 * honest zero-row answer, and `parseGrowthReport` re-checks the arithmetic when a stub serves it,
 * so a fixture that violates `records_written + skipped === narrative_rows` fails loudly instead of
 * quietly becoming a passing test.
 */
import type { NarrativeBatch, NarrativeRow } from '../narrative/client';

import type { GrowthExportReport, GrowthSkipped } from './client';

export const GROWTH_WORLD_ID = '0123456789abcdef';

const ZERO_SKIPPED: GrowthSkipped = { subject_is_not_a_being: 0, other_kind: 0 };

/** A report with every field defaulted; override only what the test is about. */
export function growthReport(overrides: Partial<GrowthExportReport> = {}): GrowthExportReport {
  const base: GrowthExportReport = {
    world_id: GROWTH_WORLD_ID,
    world_name: '灰烬纪元',
    journal_path: `D:/data/worlds/${GROWTH_WORLD_ID}/growth/journal.jsonl`,
    names_path: `D:/data/worlds/${GROWTH_WORLD_ID}/growth/names.json`,
    records_written: 0,
    narrative_rows: 0,
    skipped: ZERO_SKIPPED,
    reason: null,
  };
  return { ...base, ...overrides };
}

/**
 * The normal successful export: three rows read, two written, one skipped because its subject is
 * not a being.
 */
export function growthReportWithRecords(): GrowthExportReport {
  return growthReport({
    records_written: 2,
    narrative_rows: 3,
    skipped: { subject_is_not_a_being: 1, other_kind: 0 },
  });
}

/**
 * The world has a narrative database, but every row in it belongs to something that is not a
 * being. This is "nothing to archive", which must not be confused with "no database".
 */
export function growthReportAllSkipped(): GrowthExportReport {
  return growthReport({
    records_written: 0,
    narrative_rows: 4,
    skipped: { subject_is_not_a_being: 4, other_kind: 0 },
  });
}

/** The world never narrated: no database at all, so the host wrote an empty archive. */
export function growthReportNoStore(): GrowthExportReport {
  return growthReport({ reason: 'narrative-store-missing' });
}

/**
 * 一行叙事样本。
 *
 * `text_hash` 用形状合法的 64 位小写十六进制：`parseNarrativeRow` 只校验形状，不重算哈希（重算需要
 * hashing 实现，而前端只信宿主给的值）。`intact` 由调用方给，用来测“哈希对不上”的那一种行。
 */
export function narrativeRow(overrides: Partial<NarrativeRow> = {}): NarrativeRow {
  return {
    tick: 12,
    sequence: 0,
    proposal_id: 'proposal-0001',
    text: '伊利亚在灰烬里站了很久，然后往北门走去。',
    text_hash: 'a'.repeat(64),
    intact: true,
    ...overrides,
  };
}

const DEFAULT_SAMPLE_ROWS: readonly NarrativeRow[] = [
  narrativeRow({ tick: 3, sequence: 0, proposal_id: 'proposal-0003', text: '灰烬落在窗台上。' }),
  narrativeRow({
    tick: 12,
    sequence: 1,
    proposal_id: 'proposal-0012',
    text: '她把那封信读了两遍，没有回。',
  }),
  narrativeRow({
    tick: 27,
    sequence: 4,
    proposal_id: 'proposal-0027',
    text: '北门开了，风从外面灌进来。',
    intact: false,
  }),
];

/**
 * 一页样本流：三条真实形状的叙事行。
 *
 * 三条行的 tick/sequence 各不相同，过滤测试才能证明它按行过滤而不是按整批；其中一条
 * `intact: false`，用来验证“哈希对不上”的标记不是摆设。
 */
export function sampleBatch(rows: readonly NarrativeRow[] = DEFAULT_SAMPLE_ROWS): NarrativeBatch {
  return {
    world_id: GROWTH_WORLD_ID,
    tick: null,
    rows: [...rows],
    total: rows.length,
    truncated: false,
  };
}

/** 一页被截断的样本流：`total` 比 `rows.length` 大，界面要说出“只看得到前缀”。 */
export function truncatedSampleBatch(): NarrativeBatch {
  return { ...sampleBatch(), total: 137, truncated: true };
}

/** 一页空的样本流：叙事库存在但没有行。 */
export function emptySampleBatch(): NarrativeBatch {
  return { world_id: GROWTH_WORLD_ID, tick: null, rows: [], total: 0, truncated: false };
}
