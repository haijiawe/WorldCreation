/**
 * 世界页一级分区（「分区」）的唯一权威清单。
 *
 * 这里只放**元数据**：分区 id、中文标签、这一区回答的问题、它会读哪些命令、属于哪个
 * 语义组。真正的面板内容在 `WorldPage.tsx` 里按 id 组装——因为内容要拿 client、
 * worldId 和查询状态，放进清单会把这里变成第二个 WorldPage。
 *
 * 为什么要有这个文件：
 * 1. 分区顺序与标签原来散在 `WorldPage.tsx` 的 `tabs` 数组里，而「此刻」屏里的
 *    分区地图（`WorldPulse.tsx`）也需要同一份顺序与措辞。两处各写一遍必然漂移：
 *    改了一处忘了另一处，地图就会指向不存在的分区。现在两处都从这份清单派生。
 * 2. 分区是**语义分组**的（先看现在，再看世界内容，再看结构，再看产物，最后系统），
 *    组名也要跟着顺序走，所以组也在这里登记，由 `group` 字段指认。
 *
 * 纪律：`label` 是界面上的一级导航文字，测试按它做精确断言，改名等于改对外契约。
 */
export type WorldSectionId =
  | 'pulse'
  | 'map'
  | 'beings'
  | 'events'
  | 'layers'
  | 'outputs'
  | 'ops';

/** 语义组：一级导航里的六个分区按这四组理解，不额外占一行。 */
export type WorldSectionGroupId = 'now' | 'world' | 'structure' | 'artifacts' | 'system';

export interface WorldSectionGroup {
  readonly id: WorldSectionGroupId;
  readonly label: string;
}

/**
 * 组的顺序即分区顺序的分段依据。
 *
 * 「此刻」单独一组是有意的：它是首屏判词，不属于任何一类数据视图；
 * 把它和「生灵/事件」并成一组，读者会以为它也是某一类投影列表。
 */
export const WORLD_SECTION_GROUPS: readonly WorldSectionGroup[] = [
  { id: 'now', label: '现在' },
  { id: 'world', label: '世界内容' },
  { id: 'structure', label: '结构' },
  { id: 'artifacts', label: '产物' },
  { id: 'system', label: '系统' },
];

export interface WorldSectionMeta {
  /** 稳定 id，同时用于页签 testid（`world-tab-button-<id>`）与分区地图的 testid。 */
  readonly id: WorldSectionId;
  /** 一级导航文字。 */
  readonly label: string;
  /** 这一区回答的问题，用一句话说清它和邻居的区别。 */
  readonly question: string;
  /** 这一区读的命令/视图名，写在界面上让读者知道数据从哪来。 */
  readonly reads: readonly string[];
  readonly group: WorldSectionGroupId;
}

/**
 * 六个分区，顺序即一级导航顺序。
 *
 * 从 8 个塌成 6 个的取舍见 `apps/studio/docs/world-page-ia.md`：合并的只有
 * 「叙事 + 卡片」与「成长 + 转账 + 模型 + AI + 诊断」这两组本来就是同一类的东西，
 * 没有把两个都要频繁读的数据视图并到一起。
 */
export const WORLD_SECTIONS: readonly WorldSectionMeta[] = [
  {
    id: 'pulse',
    label: '此刻',
    question: '世界现在处在什么状态？最近发生了什么？',
    reads: ['world_overview', 'event_feed'],
    group: 'now',
  },
  {
    id: 'map',
    label: '地图',
    question: '这个世界长什么样？哪一块住着谁、那里发生了什么？',
    reads: ['world_state_view', 'being_list', 'event_feed'],
    group: 'world',
  },
  {
    id: 'beings',
    label: '生灵',
    question: '谁在这个世界里活（或死）着？',
    reads: ['being_list'],
    group: 'world',
  },
  {
    id: 'events',
    label: '事件',
    question: '已经提交了哪些世界事实？',
    reads: ['event_feed'],
    group: 'world',
  },
  {
    id: 'layers',
    label: '分层',
    question: '按层看：此刻的账本，还是事实日志？',
    reads: ['world_state_view', 'world_layer_view'],
    group: 'structure',
  },
  {
    id: 'outputs',
    label: '产出',
    question: '从这个世界导出了什么？（散文与角色卡）',
    reads: ['narrative_query', 'list_character_cards'],
    group: 'artifacts',
  },
  {
    id: 'ops',
    label: '运维',
    question: '数据怎么写出去、模型与诊断现在怎么样？',
    reads: ['growth_export', 'export_world', 'model_download', 'ai_status', 'diagnostics_report'],
    group: 'system',
  },
];

/** 默认分区：首屏永远是判词屏，而不是某个列表的第一页。 */
export const DEFAULT_WORLD_SECTION: WorldSectionId = 'pulse';

/** 运行时守卫：面板（例如分层视图的回调）拿到的可能是任意 string。 */
export function isWorldSectionId(value: string): value is WorldSectionId {
  return WORLD_SECTIONS.some((section) => section.id === value);
}
