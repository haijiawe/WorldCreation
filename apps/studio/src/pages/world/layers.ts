/**
 * 「分层」分区里的两个家族：此刻的账本（4 层）与事实日志（6 层）。
 *
 * ## 为什么要这个概念
 *
 * 改动前世界页有一级页签「现状」（内层 4 层：地理/经济/生态/文明）和另一个一级
 * 页签「五层」（现在是 6 层：政治/军事/探索/舞台/产业/文化）。两屏长得几乎一样——都是
 * 一排按钮加一块内容——但回答的是两类问题：
 *
 * - 这一族读 `world_state_view`：内存里的**当前状态**，没有窗口，也没有「日志不全」
 *   这回事。答案是「现在账上有多少」。
 * - 那一族读 `world_layer_view`：从**事实日志**里裁出来的窗口，每份答案自带 coverage
 *   判决。答案可能是「看不到这段历史」，而不是「没有」。
 *
 * 把两种答案做成同级页签，读者要先点进去才知道区别（WorldPage.tsx 里原来那段注释
 * 就是在解释这件事）。所以这里把区别提到一层：先用一句话说明「你要的是账本还是
 * 日志」，再由该族面板自己的层选择行决定看哪一层。
 *
 * ## 边界（没做的事）
 *
 * 彻底合并成一个 9 层的选择器需要 `state/StateViewPanel.tsx` 与
 * `views/LayerViewPanel.tsx` 接受受控 layer prop——这两个目录不在本单元的写作用域内，
 * 而且合并本身会把「当前状态」与「历史窗口」混成一份选择，反而丢掉上面那个区别。
 * 取舍与后续信号写在 `apps/studio/docs/world-page-ia.md`。
 *
 * ## 层名与标签的来源
 *
 * 两族都从各自的权威常量派生，不硬编码数量：
 * - 账本族：`state/client.ts` 的 `STATE_LAYERS` + `STATE_LAYER_LABELS`（都已导出）。
 * - 日志族：`views/client.ts` 的 `LAYER_NAMES`（已导出）；标签表 `LAYER_LABELS` 在
 *   `views/LayerViewPanel.tsx` 里是局部常量、没有导出，所以这里配一份**可缺省**的
 *   标签表：新加一层时找不到中文名就退回显示层 id，而不是显示一个过期或错位的名字。
 *   测试会拿真实面板渲染出来的 `layer-tab-<name>` 文本核对这张表，漂移会被抓出来。
 */
import { STATE_LAYERS, STATE_LAYER_LABELS } from '../../state/client';
import { LAYER_NAMES } from '../../views/client';

/** 家族 id：`state` 读当前状态，`fact` 读事实日志。 */
export type LayerFamilyId = 'state' | 'fact';

export interface LayerFamilyLayer {
  /** 该族自己的层名（跨线的标识符），只用于 testid 与核对，不直接显示。 */
  readonly id: string;
  /** 显示名。 */
  readonly label: string;
}

export interface LayerFamily {
  readonly id: LayerFamilyId;
  /** 家族名：这是界面上的一级文字，测试按它断言。 */
  readonly label: string;
  /** 这一族回答的问题（一句话）。 */
  readonly question: string;
  /** 这一族读的命令名，显示出来让读者知道数据来源。 */
  readonly reads: string;
  /** 这一族的层，顺序与该族面板自己的层选择行一致。 */
  readonly layers: readonly LayerFamilyLayer[];
  /**
   * 这一族独有的注意事项。日志族有 coverage 判决，账本族没有——这件事必须写在
   * 家族切换器的旁边，否则「看不到」会被读成「没有」。
   */
  readonly caveat: string;
}

/**
 * 日志族的标签表。缺省即退回层 id（见文件头）。
 *
 * 与 `views/LayerViewPanel.tsx` 的 `LAYER_LABELS` 逐字相同；那边导出后应改为引用。
 */
const FACT_LAYER_LABELS: Readonly<Record<string, string>> = {
  politics: '政治',
  military: '军事',
  exploration: '探索',
  stage: '舞台',
  industry: '产业',
  culture: '文化',
};

/** 账本族的层：顺序与 `STATE_LAYERS` 一致，标签取 `STATE_LAYER_LABELS`。 */
function stateFamilyLayers(): readonly LayerFamilyLayer[] {
  return STATE_LAYERS.map((layer) => ({ id: layer, label: STATE_LAYER_LABELS[layer] }));
}

/** 日志族的层：顺序与 `LAYER_NAMES` 一致，标签缺失时退回层 id。 */
function factFamilyLayers(): readonly LayerFamilyLayer[] {
  return LAYER_NAMES.map((layer) => ({ id: layer, label: FACT_LAYER_LABELS[layer] ?? layer }));
}

/**
 * 两个家族，顺序即家族切换器里的顺序。
 *
 * 账本族在前：它读的是「现在」，与本页首屏「此刻」的立场一致；
 * 日志族在后，因为它需要先理解 coverage 才不会被误读。
 */
export const LAYER_FAMILIES: readonly LayerFamily[] = [
  {
    id: 'state',
    label: '此刻的账本',
    question: '这四层读当前状态：地里有什么、账上有多少钱、生态里有几个物种、文明卡在哪一级。',
    reads: 'world_state_view',
    layers: stateFamilyLayers(),
    caveat: '这一族读的是内存里的权威状态，没有窗口、也没有「日志不全」这回事。',
  },
  {
    id: 'fact',
    label: '事实日志',
    question:
      '这些层从事实日志里读出：谁当了官、打了哪一仗、探索走到哪、舞台锚在哪、产业怎么排、哪块地上起了房子。',
    reads: 'world_layer_view',
    layers: factFamilyLayers(),
    caveat:
      '这一族的答案自带 coverage 判决：它可能说的是「这段历史看不到」，而不是「没有发生」。判定阶梯见该面板自己的说明。',
  },
];

/** 默认家族：账本族（读「现在」，与首屏判词同一立场）。 */
export const DEFAULT_LAYER_FAMILY: LayerFamilyId = 'state';

/** 取一个家族；id 未知时抛错（调用方只持有编译期已知的字面量）。 */
export function layerFamily(id: LayerFamilyId): LayerFamily {
  const found = LAYER_FAMILIES.find((family) => family.id === id);
  if (found === undefined) {
    throw new Error(`未知的分层家族：${String(id)}`);
  }
  return found;
}

/** 「地理 · 经济 · 生态 · 文明」这样的层名清单，用于家族按钮的说明文字。 */
export function layerLabelList(family: LayerFamily): string {
  return family.layers.map((layer) => layer.label).join(' · ');
}
