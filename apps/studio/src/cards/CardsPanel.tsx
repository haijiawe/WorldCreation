/**
 * The card panel — CAP-079's character cards, readable in the studio (JOB-0027).
 *
 * Why this panel exists: JOB-0026 delivered the card library (`export_character_card`,
 * `get_character_card`, …), but a library is not a UI. This panel is the place where the
 * card's own text becomes visible, which is the whole point of a card.
 *
 * The scope sentence is load-bearing and copied in spirit from the narrative panel: a card
 * is an **export artifact** written under `worlds/<world_id>/cards/`, not part of the world
 * state. Editing or deleting a card file changes no being, no tick and no save. The panel is
 * therefore a read-only view of a directory, and it must never imply that what it shows is
 * the world's truth.
 *
 * The panel does write now — `create_character_card` (the create form) and the forge form — but the
 * sentence above is still true of both: a written card is a new artifact, and no being or save is
 * touched. The one thing it deliberately does *not* do is delete: the host registers no delete
 * command (`CardDeleteControl.tsx` records the reading), so the control there is disabled with the
 * reason rather than pretending.
 */
import { useCallback, useState } from 'react';

import { PanelStatus } from '../pages/panelStates';

import type { CardsClient } from './client';
import { CardBatchExport } from './CardBatchExport';
import { CardCreateForm } from './CardCreateForm';
import { CardDeleteControl } from './CardDeleteControl';
import { CardDetail } from './CardDetail';
import { CardDrawer } from './CardDrawer';
import { CardEditForm } from './CardEditForm';
import { CardTransferForm } from './CardTransferForm';
import { CardList } from './CardList';
import { useCardBatchExport } from './useCardBatchExport';
import { useCards } from './useCards';

/** The empty-state sentence, exported so a test pins the exact wording. */
export const CARDS_EMPTY_TEXT = '这个世界还没有角色卡';

export interface CardsPanelProps {
  readonly client: CardsClient;
  readonly worldId: string;
}

export function CardsPanel({ client, worldId }: CardsPanelProps) {
  const { state, selectedCardId, detail, reload, reloadDetail, selectCard } = useCards({
    client,
    worldId,
  });

  // Creating a card changes the directory the list was read from, so the list is re-read from the
  // host's report rather than patched locally: the panel never invents a row it has not verified.
  const onCreated = useCallback(() => {
    reload();
  }, [reload]);

  // Only a ready list has rows to show; loading / empty / error / backpressure render
  // through PanelStatus and nothing else.
  const list = state.status === 'ready' ? state.list : null;

  // Batch export reads its cards from the same list the checkboxes live in, so a batch can never
  // export a card the panel is not currently showing.
  const batch = useCardBatchExport({ client, worldId, cards: list?.cards ?? [] });

  // Which card a forge form is open for. Keyed by id rather than a boolean so that selecting another
  // card closes the form instead of leaving one card's text sitting under another card's heading.
  const [forgeCardId, setForgeCardId] = useState<string | null>(null);

  // The forge form needs a whole `CharacterCard`, and the only place one exists is the detail read: a
  // list row carries name and epithet but not the description or the tags. Deriving it from
  // `detail` also means the form cannot be opened on a card the panel has not actually read — an
  // unreadable row has no `CharacterCard` to seed from, so it has nothing to forge with either.
  const selectedCard = detail.status === 'ready' ? detail.view.card : null;
  const forging = selectedCard !== null && selectedCard.card_id === forgeCardId ? selectedCard : null;

  // 收起抽屉 = 清空选择。只把抽屉“藏起来”会让 detail 继续停在 ready，于是上一张卡的正文
  // 仍然挂在那儿，下次打开抽屉时看不清它到底属于哪张卡。清空选择才会让详情读回到 idle。
  const closeDrawer = useCallback(() => {
    selectCard(null);
    // 抽屉关了，对着这张卡开着的“另存为”表单也要一起关：它的种子是这张卡，卡不在了表单就该走。
    setForgeCardId(null);
  }, [selectCard]);

  return (
    <section className="panel" data-testid="panel-cards">
      <h2>角色卡（导出物）</h2>
      <p className="panel__note" data-testid="cards-scope-note">
        <strong>卡片是导出物，不是世界状态。</strong>
        它们被写到 <code>worlds/&lt;world_id&gt;/cards/</code>
        ，不参与模拟、不进存档；删掉卡片文件不会改变世界，世界变了也不会改写已经写出的卡片。
      </p>

      <CardCreateForm
        client={client}
        worldId={worldId}
        onCreated={onCreated}
      />

      {/* Export/import sits beside the list because the export target is the *selected* card:
          the panel already knows which one that is, so nothing here asks for an id twice. */}
      <CardTransferForm
        client={client}
        worldId={worldId}
        cardId={selectedCardId ?? undefined}
        onImported={onCreated}
      />

      <PanelStatus
        panel="cards"
        state={state}
        loadingText="正在读取角色卡…"
        emptyText={CARDS_EMPTY_TEXT}
        onReload={reload}
      />

      {list === null ? null : (
        <div className="cards cards--gallery" data-testid="cards-ready">
          {/* 左：画廊。仍是同一个 `CardList`，所以“哪张被选中”“哪几张被勾上”只有一份状态；
              改成网格只是让一张卡像一个可比较的条目，而不是一行文档。 */}
          <div className="cards__gallery" data-testid="cards-gallery">
            <h3 data-testid="cards-gallery-title">卡片画廊</h3>
            <CardList
              list={list}
              selectedCardId={selectedCardId}
              onSelect={selectCard}
              batch={{
                selected: batch.selected,
                onToggle: batch.toggle,
                disabled: batch.busy,
              }}
            />
          </div>

          {/* 右：详情抽屉。卡片正文归 `CardDetail` 所有，抽屉只负责开合与外框。 */}
          <CardDrawer open={selectedCardId !== null} onClose={closeDrawer}>
            <CardDetail state={detail} onReload={reloadDetail} />
          </CardDrawer>

          {/* Batch export sits under the list it ticks: the boxes are the selection, this block is
              where it goes and what happened. */}
          <CardBatchExport batch={batch} cards={list.cards} />

          <div className="card-admin" data-testid="cards-admin">
            <h3>另存为一张新卡 / 删一张卡</h3>
            <p className="panel__note" data-testid="cards-admin-note">
              卡片 id 由内容派生（<code>base32(sha256("wccard/1", 各字段))</code> 取前 20 字节，见{' '}
              <code>crates/app-api/src/export/cards/mod.rs:30-33</code>），所以
              <strong>没有就地编辑</strong>：改一张卡，就是「以旧卡的内容为草稿、<strong>另存为一张新卡</strong>」，
              新卡有自己的 id，旧卡留在原处不动。删除这件事后端还没有命令，下面的控件会说明原因。
            </p>
            <button
              type="button"
              data-testid="cards-forge-start"
              disabled={selectedCard === null || forging !== null}
              onClick={() => {
                if (selectedCard !== null) {
                  setForgeCardId(selectedCard.card_id);
                }
              }}
            >
              另存为一张新卡
            </button>
            {selectedCard === null ? (
              <p className="panel__note" data-testid="cards-forge-hint">
                先在上面选一张能读出来的卡（点「查看全文」打开抽屉），这里才有内容可以拿来另存。
              </p>
            ) : null}

            {/* Disabled on purpose: no delete command exists. See the component's comment. */}
            <CardDeleteControl worldId={worldId} cardId={selectedCard?.card_id} />

            {forging === null ? null : (
              <CardEditForm
                key={forging.card_id}
                client={client}
                worldId={worldId}
                card={forging}
                onForged={onCreated}
                onCancel={() => setForgeCardId(null)}
              />
            )}
          </div>
        </div>
      )}
    </section>
  );
}
