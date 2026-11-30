/**
 * forge 表单——“编辑”一张无法被编辑的卡片。
 *
 * 卡片 id 是内容寻址的：它由卡片自身的字节推导而来，因此没有原地
 * 编辑可提供，也没有地方写入改动。这不是本页面的局限，而正是
 * 它让 `character-<card_id>/` 在事后可验证的原因，诚实的 UI 答案是照实说，
 * 而不是把一次创建打扮成一次编辑：
 *
 *   * 表单以*已加载*的卡片为种子（手里能有一个 `CharacterCard` 的唯一途径
 *     就是面板已有的详情读取）；
 *   * 它通过与创建表单相同的 `client.createCard` 路径提交——不存在第二条
 *     写入路径，加一条就等于凭空发明一个并不存在的 IPC 命令；
 *   * 写入之后它把旧 id 与新 id **并排**显示，于是“为什么现在有两张卡片？”
 *     由页面来回答，而不是由一份 bug 报告来回答。
 *
 * 有两种结果值得用自己的措辞，因为两者都像成功，而两者都不是：
 *
 *   * 草稿与旧卡片逐字节相同 ⇒ id 未变，宿主报告
 *     `created: false`。什么都没写入，也没编辑过。表单照实这么说，而不是
 *     "已写入", which would claim a write that did not happen.
 *   * 旧卡片的 `created_by` 是 `values` ⇒ 那个词是由世界推导的，不属于
 *     草稿词表，因此这里的 provenance 选择器决定的是*新*卡片的 provenance。表单
 *     表单也照实这么说，而不是悄悄给卡片换个标签。
 */
import { useState } from 'react';

import type { CharacterCard, CharacterCardReport, CardsClient } from './client';
import type { CardCreateValues } from './cardDraft';
import { draftFrom, provenanceIsCarryable, valuesFromCard } from './cardDraft';
import type { DraftFieldChange } from './CardDraftFields';
import { CardDraftFields } from './CardDraftFields';
import { sameDraftContent } from './cardLimits';
import { createdByLabel, explainCardCreateError } from './errors';

export interface CardEditFormProps {
  readonly client: CardsClient;
  readonly worldId: string;
  /** 正在以其为模板铸出的卡片。只读：本组件绝不写入旧的产物文件。 */
  readonly card: CharacterCard;
  /** * 以宿主的报告调用，使面板能重读列表并显示新行。 */
  readonly onForged: (report: CharacterCardReport) => void;
  /** * 关闭表单且不写入任何东西。 */
  readonly onCancel: () => void;
}

export function CardEditForm({ client, worldId, card, onForged, onCancel }: CardEditFormProps) {
  // 只设一次种子。父组件以 `card.card_id` 作为本组件的 key，因此切换卡片会重挂载它
  // 并换上新值，而不是把一张卡片的文本留在另一张卡片的表单里。
  const [values, setValues] = useState<CardCreateValues>(() => valuesFromCard(card));
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const [forged, setForged] = useState<CharacterCardReport | null>(null);

  const update: DraftFieldChange = (field) => (event) => {
    setValues((previous) => ({ ...previous, [field]: event.target.value }));
  };

  // 该绑定不是本表单的可编辑字段之一，因此它被原样带过
  // 并明说出来：悄悄丢弃它会把旧卡片所附着的人解绑，
  // 而悄悄保留却一言不发则会显得表单什么都没改。
  const carriedBeingId = card.being_id ?? undefined;

  // 本次渲染将发送的草稿，以及它是否仍然说的是旧卡片所说的内容。在提交前
  // 检查它并非优化：内容寻址的 id 意味着未改动的草稿不可能
  // 产生第二张卡片，因此诚实的做法是现在就说明，而不是让宿主回以
  // `created: false` 再事后解释。
  const draft = draftFrom(values, carriedBeingId);
  const unchanged = sameDraftContent(card, draft);

  const submit = async (event: { preventDefault: () => void }) => {
    event.preventDefault();
    if (busy) {
      return;
    }
    setBusy(true);
    setFailure(null);
    setForged(null);
    try {
      const report = await client.createCard({ worldId, draft });
      setForged(report);
      // 值被刻意保留：本表单的意义就在于迭代，清空文本会
      // 丢掉用户刚做的那次编辑。用相同文本再次提交是无害的——
      // 由内容推导的 id 使它成为同一个产物，宿主会说 `created: false`。
      onForged(report);
    } catch (error) {
      const explained = explainCardCreateError(error);
      setFailure(`${explained.title}：${explained.explanation}`);
    } finally {
      setBusy(false);
    }
  };

  const sameId = forged !== null && forged.card_id === card.card_id;
  const provenanceNote = provenanceIsCarryable(card.created_by)
    ? null
    : `旧卡的来源是「${createdByLabel(card.created_by)}」，这个值由世界派生，不能写进草稿。上面选的来源是新卡的来源，不是旧卡的。`;

  return (
    <form className="card-edit" data-testid="card-edit-form" onSubmit={submit}>
      <h3>用这张卡的内容写一张新卡</h3>
      <p className="panel__note" data-testid="card-edit-note">
        这不是就地编辑：卡号由内容派生，改完写下去的<strong>是另一张卡</strong>
        ，旧卡原样留在原处。所以改完之后世界里会同时有旧卡和新卡两张。
      </p>
      <p className="card-edit__source">
        旧卡号 <code data-testid="card-edit-source-id">{card.card_id}</code>（
        {createdByLabel(card.created_by)}
        {card.being_id === null ? '，未绑定' : '，已绑定人物'}）
      </p>

      <CardDraftFields
        idPrefix="card-edit"
        values={values}
        onChange={update}
        provenanceNote={provenanceNote}
      />

      {carriedBeingId === undefined ? null : (
        <p className="panel__note" data-testid="card-edit-being-note">
          绑定沿用旧卡（<code>{carriedBeingId}</code>
          ）：这个表单不改绑定，新卡仍然绑在同一个人物上。
        </p>
      )}

      <button type="submit" data-testid="card-edit-submit" disabled={busy}>
        {busy ? '正在写入…' : '写入新卡'}
      </button>
      <button type="button" data-testid="card-edit-cancel" onClick={onCancel} disabled={busy}>
        取消
      </button>

      {unchanged ? (
        <p className="panel__note" data-testid="card-edit-unchanged">
          内容和旧卡一样：写下去还是同一张卡（同一个卡号），不会多出一条，旧卡也不会被改写。改一个字段才会出现第二张卡。
        </p>
      ) : null}

      {failure === null ? null : (
        <p className="panel__error" data-testid="card-edit-error" role="alert">
          {failure}
        </p>
      )}

      {forged === null ? null : (
        <div className="card-edit__result" data-testid="card-edit-done">
          <p
            className="panel__note"
            data-testid="card-edit-verdict"
            data-created={forged.created ? 'true' : 'false'}
          >
            {sameId
              ? `内容和旧卡一样，卡号也就一样：这次没有新增卡片（宿主回执 created=${String(forged.created)}），旧卡也没有被改写。改一个字段再写，才会出现第二张卡。`
              : `新卡已写入，卡号与旧卡不同（宿主回执 created=${String(forged.created)}）。世界里现在有两条，旧的一条没有被改动，也没有被替换。`}
          </p>
          <dl className="card-edit__ids">
            <div>
              <dt>旧卡号</dt>
              <dd>
                <code data-testid="card-edit-old-id">{card.card_id}</code>
              </dd>
            </div>
            <div>
              <dt>新卡号</dt>
              <dd>
                <code data-testid="card-edit-new-id">{forged.card_id}</code>
              </dd>
            </div>
          </dl>
          <p className="panel__note" data-testid="card-edit-done-directory">
            新卡目录 <code>{forged.directory}</code>
            {forged.warnings.length === 0 ? '' : `（${forged.warnings.length} 条提示）`}
          </p>
        </div>
      )}
    </form>
  );
}

