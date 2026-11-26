/**
 * Batch export of selected character cards.
 *
 * The panel already renders the card list, so the boxes are ticked there and this
 * block only owns the destination plus the report. That split keeps a batch from
 * inventing a second list of cards: what gets exported is exactly what the list
 * shows as selected.
 *
 * The destination is a **directory**, and the note below says why in the user's
 * words: `export_character_card` publishes a card artifact directory
 * (`card.json` + `manifest.json`), not a single file, and the Rust side refuses
 * to create the parent for you (`crates/app-api/src/export.rs:424`). Each card
 * therefore lands in `<destination>/character-<card_id>/`, the same name the
 * canonical layout uses.
 *
 * Nothing here renders a batch as success unless every card exported. A partial
 * batch gets a distinct summary with `data-partial="true"`, an alert naming the
 * cards that did not go, and per-card reasons — never the success line.
 */
import type { CharacterCardSummary } from './client';
import { batchSummaryText, failedCardLabels, type CardBatchOutcome } from './cardBatchRunner';
import type { CardBatchController, CardBatchRefusal } from './useCardBatchExport';

/** The two local refusals, worded for the person looking at the panel. */
export const CARD_BATCH_REFUSAL_TEXT: Readonly<Record<CardBatchRefusal, string>> = {
  'no-selection': '还没勾选任何卡片：先在列表里勾上要导出的卡，一次至少一张。',
  'no-destination':
    '还没填导出到哪儿：批量导出要一个已经存在的目标目录，后端不会替你创建它。',
};

export interface CardBatchExportProps {
  readonly batch: CardBatchController;
  /** The listed cards, for the "how many are readable" count. */
  readonly cards: readonly CharacterCardSummary[];
}

export function CardBatchExport({ batch, cards }: CardBatchExportProps) {
  const readable = cards.filter((card) => card.readable).length;
  // 「全选」只勾读得出来的卡：读不出来的卡后端只会拒绝，勾上它等于预先安排一次必定失败。
  const readableIds = cards.filter((card) => card.readable).map((card) => card.card_id);

  return (
    <div className="card-batch" data-testid="card-batch">
      <h3>批量导出</h3>
      <p className="panel__note">
        勾选上面的卡片，再填一个<strong>已经存在</strong>的目录。每张卡写进{' '}
        <code>&lt;目录&gt;/character-&lt;card_id&gt;/</code>，里面是 <code>card.json</code> 和它的清单。
        导出的是<strong>目录</strong>而不是一个文件：卡片是两份文件加逐文件 sha256，后端按目录整体发布。
      </p>

      <div className="card-batch__row">
        <label>
          导出到哪个目录
          <input
            data-testid="card-batch-destination"
            value={batch.destination}
            onChange={(event) => batch.setDestination(event.target.value)}
            placeholder="D:/backups/cards"
          />
        </label>
        <button
          type="button"
          data-testid="card-batch-submit"
          onClick={() => {
            void batch.run();
          }}
          disabled={batch.busy}
        >
          {batch.busy ? '正在批量导出…' : '导出选中的卡片'}
        </button>
      </div>

      <p className="card-batch__count" data-testid="card-batch-count">
        已选 {batch.selected.length} 张，列表里可读 {readable} 张
      </p>

      {/* 画廊里逐张勾太慢时才需要这两个按钮；它们只改勾选，不碰后端，也不清掉“导出到哪个目录”。 */}
      <div className="card-batch__selection">
        <button
          type="button"
          data-testid="card-batch-select-all"
          disabled={batch.busy || readable === 0}
          onClick={() => batch.selectMany(readableIds)}
        >
          勾上全部可读卡（{readable} 张）
        </button>
        <button
          type="button"
          data-testid="card-batch-clear"
          disabled={batch.busy || batch.selected.length === 0}
          onClick={() => batch.clear()}
        >
          清空勾选
        </button>
        <span className="hint" data-testid="card-batch-selection-note">
          「全选」只勾<strong>读得出来</strong>的卡：读不出来的卡后端会拒绝，勾上它只是多一条必然的失败记录。
        </span>
      </div>

      {batch.refusal === null ? null : (
        <p className="panel__error" data-testid="card-batch-refusal" role="alert">
          {CARD_BATCH_REFUSAL_TEXT[batch.refusal]}
        </p>
      )}

      {batch.outcome === null ? null : <BatchReport outcome={batch.outcome} />}
    </div>
  );
}

function BatchReport({ outcome }: { readonly outcome: CardBatchOutcome }) {
  const partial = outcome.failed > 0;
  return (
    <div className="card-batch__report" data-testid="card-batch-report">
      <p
        className={partial ? 'card-batch__summary card-batch__summary--partial' : 'card-batch__summary'}
        data-testid="card-batch-summary"
        data-partial={partial ? 'true' : 'false'}
        data-total={outcome.total}
        data-exported={outcome.exported}
        data-failed={outcome.failed}
      >
        {batchSummaryText(outcome)}
      </p>

      {partial ? (
        <p className="panel__error" data-testid="card-batch-partial" role="alert">
          这一批没有全部完成，不能当作成功：{failedCardLabels(outcome).join('、')} 没有导出，原因见下面逐张结果。
        </p>
      ) : (
        <p className="card-batch__ok" data-testid="card-batch-success">
          {outcome.total} 张全部导出到 {outcome.destination} 了。
        </p>
      )}

      <ol className="card-batch__outcomes" data-testid="card-batch-outcomes">
        {outcome.entries.map((entry) => (
          <li
            key={entry.cardId}
            className="card-batch__outcome"
            data-testid={`card-batch-outcome-${entry.cardId}`}
            data-kind={entry.kind}
          >
            <span className="card-batch__name">{entry.label}</span>
            {entry.kind === 'exported' ? (
              <>
                <span className="card-batch__meta">
                  {entry.created ? '已写入' : '内容相同，后端只做了复核'} · {entry.directory}
                </span>
                <span className="card-batch__hash">{entry.contentHash}</span>
              </>
            ) : (
              <>
                <span className="card-batch__meta">{entry.failure.title}</span>
                <span className="card-batch__why">{entry.failure.explanation}</span>
                {entry.failure.recovery.length > 0 ? (
                  <span className="card-batch__why">{entry.failure.recovery}</span>
                ) : null}
              </>
            )}
          </li>
        ))}
      </ol>
    </div>
  );
}
