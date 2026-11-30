/**
 * 五条卡草稿上限，以及唯一执行它们的校验器。
 *
 * 本模块为何存在：在编辑表单出现之前，这五个数字住在 `client.ts`，并在
 * `CardCreateForm.tsx` 中以 `maxLength={128}` 被重新敲了一遍——一个数字两处安家，而且只有一
 * 处与 Rust 常量保持一致。第二个 *表单*（编辑表单，从旧卡锻造新卡）
 * 会让它变成第三处，两个表单随后就可能对
 * “太长”的含义产生分歧。现在所有需要上限的东西都从这里读取：
 *
 *   * `client.ts` 在上线前拒绝超限草稿，所用消息与它一贯的相同
 *     emitted (`REASON_CARD_*` names included, so an existing log line still matches);
 *   * 两个表单都从该表推导其 `maxLength`、字节计数器与标签提示。
 *
 * 这些数字镜像 `crates/app-api/src/export/cards/mod.rs:103-118`。它们是 **字节** 上限，
 * 因为宿主统计 `String::len()`，而本项目是中文优先的：按字符计数
 * 会接受一个宿主拒绝的名字（43 个中日韩字符是 129 字节——见
 * `CardCreateForm.test.tsx` 的“counts name length in UTF-8 bytes”用例）。
 *
 * 刻意 *不* 放在这里的东西：`created_by` 词表与 `being_id` 格式。它们分别由
 * `errors.ts` 与解码器枚举，而草稿只携带三种来源词中的
 * 两个（`manual` / `ai`；`values` 由世界推导，从不提交）。
 */
import type { CharacterCardDraft } from './client';

/** `app_api::export::cards::MAX_NAME_BYTES`. */
export const MAX_NAME_BYTES = 128;
/** `app_api::export::cards::MAX_EPITHET_BYTES`. */
export const MAX_EPITHET_BYTES = 128;
/** `app_api::export::cards::MAX_DESCRIPTION_BYTES`. */
export const MAX_DESCRIPTION_BYTES = 4096;
/** `app_api::export::cards::MAX_TAGS`. */
export const MAX_TAGS = 16;
/** `app_api::export::cards::MAX_TAG_BYTES`. */
export const MAX_TAG_BYTES = 32;

/** 带上限的四个草稿字段。`being_id` 和 `created_by` 属于枚举。 */
export type CardDraftField = 'name' | 'epithet' | 'description' | 'tags';

/**
 * 一个字段的上限，用表单需要的三种单位表示。
 *
 * `maxBytes` 是宿主规则。`maxChars` 是 `maxLength` 属性，它统计 UTF-16 码
 * 元：对 UTF-8 文本，字符串的字符数永不大于其字节数，因此
 * 字符上限等于字节上限是一种 *安全* 的宽松界，仍能拦住荒谬输入——
 * 字节检查仍然是闸门。`maxEntries` 只对标签列表存在。
 */
export interface CardFieldLimit {
  readonly field: CardDraftField;
  /** 该字段的中文名，供表单标签使用。 */
  readonly label: string;
  /** 该字段单个值的 UTF-8 字节上限；标签列表为 `null`。 */
  readonly maxBytes: number | null;
  /** 输入框的 `maxLength`；该字段没有单值上限时为 `null`。 */
  readonly maxChars: number | null;
  /** 列表字段的条目上限；文本字段为 `null`。 */
  readonly maxEntries: number | null;
  /** 宿主拒绝时用的 Rust 常量，便于把消息对回 `mod.rs`。 */
  readonly reasonTooLong: string;
}

/** 限值表。两种表单都从这里读取上限，别处不得再写一遍。 */
export const CARD_FIELD_LIMITS: Readonly<Record<CardDraftField, CardFieldLimit>> = {
  name: {
    field: 'name',
    label: '名字',
    maxBytes: MAX_NAME_BYTES,
    maxChars: MAX_NAME_BYTES,
    maxEntries: null,
    reasonTooLong: 'REASON_CARD_NAME_TOO_LONG',
  },
  epithet: {
    field: 'epithet',
    label: '别称',
    maxBytes: MAX_EPITHET_BYTES,
    maxChars: MAX_EPITHET_BYTES,
    maxEntries: null,
    reasonTooLong: 'REASON_CARD_EPITHET_TOO_LONG',
  },
  // 描述上刻意没有 `maxChars`：本批次之前该字段无上限，
  // 在这里加字符上限会静默拒绝当前表单接受的文本。字节
  // 检查才是规则；下面的计数器展示它。
  description: {
    field: 'description',
    label: '正文',
    maxBytes: MAX_DESCRIPTION_BYTES,
    maxChars: null,
    maxEntries: null,
    reasonTooLong: 'REASON_CARD_DESCRIPTION_TOO_LONG',
  },
  tags: {
    field: 'tags',
    label: '标签',
    maxBytes: MAX_TAG_BYTES,
    maxChars: null,
    maxEntries: MAX_TAGS,
    reasonTooLong: 'REASON_CARD_TAG_TOO_LONG',
  },
};

/** 按字段取一条上限。存在是为了让组件不必导入整张表就能读到某字段的规则。 */
export function cardFieldLimit(field: CardDraftField): CardFieldLimit {
  return CARD_FIELD_LIMITS[field];
}

/** 标签字段的提示文案，由常量拼出，因此不会与常量脱节。 */
export const TAG_LIMIT_HINT = `逗号分隔，最多 ${MAX_TAGS} 个，每个不超过 ${MAX_TAG_BYTES} 字节`;

/**
 * UTF-8 的字节长度，这正是 Rust 侧所统计的。
 *
 * `String::len()` 就是字节，因此按字符计数的页面会接受一个宿主
 * 一旦含中日韩字符就拒绝的名字——而本项目中文优先，所以那是常见
 * 情形而非边缘情形。
 */
export function utf8Length(text: string): number {
  return new TextEncoder().encode(text).length;
}

/** 草稿会被拒绝的一条理由，按宿主检查的顺序排列。 */
export interface CardDraftProblem {
  readonly field: CardDraftField;
  /** 宿主放进 `details.reason` 的冻结理由词（`card-name-too-long` 等）。 */
  readonly reason: string;
  /** 本模块一贯产出的消息，为日志到 UI 的匹配而原样保留。 */
  readonly message: string;
}

/** 本模块校验的那部分草稿（除两个枚举字段外的全部）。 */
export interface DraftCandidate {
  readonly name: string;
  readonly epithet?: string;
  readonly description: string;
  readonly tags?: readonly string[];
}

/**
 * 草稿违反某条上限的所有方式，按宿主检查顺序，作为数据。
 *
 * 返回列表而非抛出异常，使本模块不沾染传输层的错误类
 * （那些归 `client.ts` 所有），并让调用方展示不止第一条拒绝。`client.ts` 中的
 * `buildDraft` 抛出第一条，这恰好保留了它原先的单消息行为。
 *
 * `name` 为空先于其长度被检查，因为那是宿主的顺序：0 字节的名字是
 * `REASON_CARD_NAME_EMPTY`，而不是 `TOO_LONG`。
 */
export function draftProblems(draft: DraftCandidate): readonly CardDraftProblem[] {
  const problems: CardDraftProblem[] = [];

  const name = typeof draft.name === 'string' ? draft.name : '';
  if (name.trim().length === 0) {
    problems.push({
      field: 'name',
      reason: 'card-name-empty',
      message: 'draft.name is empty: a card needs a name (REASON_CARD_NAME_EMPTY)',
    });
  } else if (utf8Length(name) > MAX_NAME_BYTES) {
    problems.push({
      field: 'name',
      reason: 'card-name-too-long',
      message: `draft.name is ${utf8Length(name)} bytes, the limit is ${MAX_NAME_BYTES} (REASON_CARD_NAME_TOO_LONG)`,
    });
  }

  const description = typeof draft.description === 'string' ? draft.description : '';
  if (utf8Length(description) > MAX_DESCRIPTION_BYTES) {
    problems.push({
      field: 'description',
      reason: 'card-description-too-long',
      message: `draft.description is ${utf8Length(description)} bytes, the limit is ${MAX_DESCRIPTION_BYTES} (REASON_CARD_DESCRIPTION_TOO_LONG)`,
    });
  }

  if (draft.epithet !== undefined && utf8Length(draft.epithet) > MAX_EPITHET_BYTES) {
    problems.push({
      field: 'epithet',
      reason: 'card-epithet-too-long',
      message: `draft.epithet is ${utf8Length(draft.epithet)} bytes, the limit is ${MAX_EPITHET_BYTES} (REASON_CARD_EPITHET_TOO_LONG)`,
    });
  }

  if (draft.tags !== undefined) {
    if (draft.tags.length > MAX_TAGS) {
      problems.push({
        field: 'tags',
        reason: 'card-too-many-tags',
        message: `draft.tags has ${draft.tags.length} entries, the limit is ${MAX_TAGS} (REASON_CARD_TOO_MANY_TAGS)`,
      });
    }
    const seen = new Set<string>();
    for (const tag of draft.tags) {
      if (tag.length === 0) {
        problems.push({
          field: 'tags',
          reason: 'card-tag-empty',
          message: 'draft.tags contains an empty tag (REASON_CARD_TAG_EMPTY)',
        });
        continue;
      }
      if (utf8Length(tag) > MAX_TAG_BYTES) {
        problems.push({
          field: 'tags',
          reason: 'card-tag-too-long',
          message: `draft tag is ${utf8Length(tag)} bytes, the limit is ${MAX_TAG_BYTES} (REASON_CARD_TAG_TOO_LONG)`,
        });
        continue;
      }
      if (seen.has(tag)) {
        problems.push({
          field: 'tags',
          reason: 'card-duplicate-tag',
          message: `draft tag ${JSON.stringify(tag)} appears twice (REASON_CARD_DUPLICATE_TAG)`,
        });
        continue;
      }
      seen.add(tag);
    }
  }

  return problems;
}

/**
 * 当提交草稿的每个字段都等于它由之锻造的卡时为真。
 *
 * The edit form uses this to answer the question the user actually has after pressing "写入新卡":
 * 宿主报告 `created: false` 与同一个 `card_id`，这不是失败，但 *确实* 是
 * fact that no second card exists. Saying "已写入" there would claim a write that did not happen.
 * 它也在提交前被检查，因此表单可以发出警告，而不是为一个
 * 内容寻址 id 已知的草稿花掉一次往返。标签列表按列表比较，因为宿主
 * 比较的是文档，而非字段文本。
 *
 * 被比较的集合恰是
 * `crates/app-api/src/export/cards/schema.rs:516-536` 的带定界字段列表——名字、称号、描述、标签数量
 * 与每个标签、`being_id` 存在标志及其值，以及 `created_by`。最后两个容易
 * 遗漏，在这里也差点被漏掉：它们对读者不是“内容”，但它们 *确实* 参与哈希，因此
 * 在其余方面完全相同的卡上切换来源或绑定会得到不同的 id 和一
 * 张真正的新卡。漏掉它们会让本辅助函数对一份宿主
 * 会与原卡并存的草稿声称“未改动”。
 */
export function sameDraftContent(
  card: {
    readonly name: string;
    readonly epithet: string | null;
    readonly description: string;
    readonly tags: readonly string[];
    /** `null` 与"缺失"是同一种缺失；宿主哈希的是存在标志，不是哨兵值。 */
    readonly being_id: string | null;
    readonly created_by: string;
  },
  draft: CharacterCardDraft,
): boolean {
  const cardBound = card.being_id === null ? undefined : card.being_id;
  return (
    card.name === draft.name &&
    (card.epithet ?? '') === (draft.epithet ?? '') &&
    card.description === draft.description &&
    card.tags.length === (draft.tags?.length ?? 0) &&
    card.tags.every((tag, index) => tag === draft.tags?.[index]) &&
    cardBound === draft.being_id &&
    card.created_by === draft.created_by
  );
}
