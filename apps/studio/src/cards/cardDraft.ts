/**
 * 卡片表单所编辑的 draft，以及它与卡片之间的两个方向。
 *
 * 为什么这是独立模块：现在有两种表单——创建（`CardCreateForm`）与 forge
 * （`CardEditForm`）——它们是同一张表单，只是起点不同、按钮上方那句话也不同。
 * 因此取值结构、标签拆分与 draft 投影必须只存在一份，否则
 * 两种表单就会漂移，使 forge 出的卡片
 * 与创建出的卡片产生用户看不出理由的差异。
 *
 * 为什么叫“forge”而不是“edit”：卡片 id 由卡片内容派生
 * （`CharacterCard` 是内容寻址的），所以没有就地编辑可提供。改动一个
 * 字符就会产生不同的 id，也就是在第一个目录旁边又多出*第二个*目录。UI
 * 把这一点直接说出来，而不是假装旧卡片被改了。
 */
import type { CharacterCard, CharacterCardDraft } from './client';

/** 草稿可以携带的两个 `created_by` 词；`values` 由世界派生，从不发送。 */
export type CreatedBy = 'manual' | 'ai';

/** * 表单状态：每个字段都是文本，包括逗号分隔的标签行。 */
export interface CardCreateValues {
  readonly name: string;
  readonly epithet: string;
  readonly description: string;
  /** * 字段里用逗号分隔；发送前拆分、去空白并去重。 */
  readonly tags: string;
  readonly createdBy: CreatedBy;
}

/** * 空表单，以及创建表单在写入成功后回到的状态。 */
export const EMPTY_VALUES: CardCreateValues = {
  name: '',
  epithet: '',
  description: '',
  tags: '',
  createdBy: 'manual',
};

/**
 * 按 host 将看到的样子拆分标签字段。
 *
 * 空片段会被丢弃而不是发送：host 拒绝空标签
 * （`REASON_CARD_TAG_EMPTY`），而结尾的逗号是笔误，不是请求。重复项会被去掉，
 * 因为 `REASON_CARD_DUPLICATE_TAG` 是用户无法应对的拒绝——重复是这个字段造成的。
 */
export function splitTags(text: string): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const raw of text.split(',')) {
    const tag = raw.trim();
    if (tag.length === 0 || seen.has(tag)) {
      continue;
    }
    seen.add(tag);
    out.push(tag);
  }
  return out;
}

/**
 * 构建 draft，空的可选项省略而不是发送空字符串。
 *
 * host 的 `CharacterCardDraft` 对可选项使用 `#[serde(default)]`，对结构体使用 `deny_unknown_fields`，
 * 所以在本该是 `Option` 的位置写 `null` 是解码错误，而不是“无值”。
 */
export function draftFrom(values: CardCreateValues, beingId?: string): CharacterCardDraft {
  const tags = splitTags(values.tags);
  return {
    name: values.name,
    ...(values.epithet.trim().length > 0 ? { epithet: values.epithet } : {}),
    description: values.description,
    ...(tags.length > 0 ? { tags } : {}),
    ...(beingId !== undefined && beingId.length > 0 ? { being_id: beingId } : {}),
    created_by: values.createdBy,
  };
}

/**
 * 反向：把已有卡片的文本载入表单。
 *
 * `created_by` 被收窄到 draft 能携带的那两个词。`values` 卡片（provenance 由世界数值派生）
 * 在 draft 里没有对应项，所以从 `manual` 起步，并让表单说明这一点——
 * 悄悄写 `values` 会发送 host 拒绝的词，而悄悄写 `manual` 又不作说明，
 * 会把新卡片的 provenance 归错。
 *
 * 标签以 `', '` 连接，因为 `splitTags` 拆回来时正是去掉这个分隔，所以载入后
 * 不改动地保存会还原出同样的标签列表。
 */
export function valuesFromCard(card: CharacterCard): CardCreateValues {
  return {
    name: card.name,
    epithet: card.epithet ?? '',
    description: card.description,
    tags: card.tags.join(', '),
    createdBy: card.created_by === 'ai' ? 'ai' : 'manual',
  };
}

/**
 * 这张卡片的 provenance 是否属于 draft 词汇能够携带的那一种？
 *
 * 当不属于时（`values`），edit 表单必须说明它所显示的选择是对*新*卡片的新决定，
 * 而不是对旧卡片 provenance 的拷贝。
 */
export function provenanceIsCarryable(createdBy: string): boolean {
  return createdBy === 'manual' || createdBy === 'ai';
}
