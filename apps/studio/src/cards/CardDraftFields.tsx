/**
 * 卡片草稿字段，为两种表单只渲染一次。
 *
 * 这里做成组件而不是两份同样的 JSX：创建表单与锻造
 * 表单编辑的是*同样五个字段、同样五条上限*，而本批的全部要点就是
 * 让“太长”只有一个含义。两份手写字段清单曾恰好在一处
 * 已经跑偏（`CardCreateForm.tsx` 里两次硬编码 `maxLength={128}`，而传输层数的是
 * `client.ts` 的 UTF-8 字节），于是一个 43 字符的中文名
 * 让表单与线上协议产生分歧。下面每条上限都读自 `cardLimits.CARD_FIELD_LIMITS`；本文件里不写死
 * 任何一个数字。
 *
 * 字节计数器不是装饰。按字符计数会说一个 43 字符的名字没问题，而
 * 宿主以 129 字节拒绝它，所以计数器展示宿主实际度量的单位。这
 * 就让本面板里唯一令人意外的拒绝，在提交之前变得可见。
 */
import type { CardCreateValues } from './cardDraft';
import {
  MAX_DESCRIPTION_BYTES,
  MAX_NAME_BYTES,
  TAG_LIMIT_HINT,
  cardFieldLimit,
  utf8Length,
} from './cardLimits';

/** The shape of a React change event as this component needs it (no DOM-specific fields). */
export interface DraftFieldEvent {
  readonly target: { readonly value: string };
}

/*变更处理器的工厂：状态归调用方，标记归这里。 */
export type DraftFieldChange = (
  field: keyof CardCreateValues,
) => (event: DraftFieldEvent) => void;

export interface CardDraftFieldsProps {
  /**
   * 测试 id 前缀，也是两种表单之间唯一的差别：`card-create` 沿用
   * 创建表单测试已在用的那些 id，`card-edit` 则是锻造表单。
   */
  readonly idPrefix: string;
  readonly values: CardCreateValues;
  readonly onChange: DraftFieldChange;
  /**
   * 当旧卡片的 `created_by` 无法被
   * 带进一份草稿时，显示在来源选择器下方的一句说明（`values` 由世界派生，不随提交传入）。创建场景下为 `null`。
   */
  readonly provenanceNote?: string | null;
}

/** 文本框下方的计数器，按主机计量的单位显示。 */
function ByteCounter({ idPrefix, field, text, maxBytes }: {
  readonly idPrefix: string;
  readonly field: string;
  readonly text: string;
  readonly maxBytes: number;
}) {
  const used = utf8Length(text);
  const over = used > maxBytes;
  return (
    <small
      className={over ? 'field-counter field-counter--over' : 'field-counter'}
      data-testid={`${idPrefix}-${field}-bytes`}
      data-over={over ? 'true' : 'false'}
    >
      {used}/{maxBytes} 字节
    </small>
  );
}

export function CardDraftFields({ idPrefix, values, onChange, provenanceNote }: CardDraftFieldsProps) {
  const nameLimit = cardFieldLimit('name');
  const epithetLimit = cardFieldLimit('epithet');

  return (
    <>
      <label>
        {nameLimit.label}
        <input
          data-testid={`${idPrefix}-name`}
          value={values.name}
          onChange={onChange('name')}
          maxLength={nameLimit.maxChars ?? undefined}
          required
        />
        <ByteCounter
          idPrefix={idPrefix}
          field="name"
          text={values.name}
          maxBytes={MAX_NAME_BYTES}
        />
      </label>
      <label>
        {epithetLimit.label}（可空）
        <input
          data-testid={`${idPrefix}-epithet`}
          value={values.epithet}
          onChange={onChange('epithet')}
          maxLength={epithetLimit.maxChars ?? undefined}
        />
      </label>
      <label>
        正文
        <textarea
          data-testid={`${idPrefix}-description`}
          value={values.description}
          onChange={onChange('description')}
          rows={4}
        />
        <ByteCounter
          idPrefix={idPrefix}
          field="description"
          text={values.description}
          maxBytes={MAX_DESCRIPTION_BYTES}
        />
      </label>
      <label>
        标签（{TAG_LIMIT_HINT}，可空）
        <input
          data-testid={`${idPrefix}-tags`}
          value={values.tags}
          onChange={onChange('tags')}
          placeholder="旧神, 边镇"
        />
      </label>
      <label>
        来源
        <select
          data-testid={`${idPrefix}-created-by`}
          value={values.createdBy}
          onChange={onChange('createdBy')}
        >
          <option value="manual">手写</option>
          <option value="ai">模型草拟</option>
        </select>
      </label>
      {provenanceNote === null || provenanceNote === undefined ? null : (
        <p className="panel__note" data-testid={`${idPrefix}-provenance-note`}>
          {provenanceNote}
        </p>
      )}
    </>
  );
}
