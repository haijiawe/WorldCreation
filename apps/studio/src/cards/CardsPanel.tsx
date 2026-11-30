/**
 * 卡片面板——CAP-079 的角色卡，在 studio 中可读（JOB-0027）。
 *
 * 为什么有这个面板：JOB-0026 交付了卡片库（`export_character_card`、
 * `get_character_card`，…），但库不是 UI。这个面板是卡片自身文本
 * 变得可见的地方，而这正是卡片的全部意义。
 *
 * 范围那句话是承重的，精神上抄自叙事面板：卡片
 * 是写在 `worlds/<world_id>/cards/` 之下的**导出产物**，不属于世界
 * 状态。编辑或删除卡片文件不会改变任何 being、任何 tick、任何存档。这个面板
 * 因此是某个目录的只读视图，它绝不可暗示所显示的内容
 * 就是世界的真相。
 *
 * 这个面板现在确实会写——`create_character_card`（创建表单）与 forge 表单——但
 * 上面那句话对两者依然成立：写出的卡片是新产物，没有 being、没有存档
 * 被动到。它唯一故意*不*做的事是删除：host 没有注册删除
 * 命令（`CardDeleteControl.tsx` 记录了这次查证），所以那里的控件被禁用并给出
 * 原因，而不是假装。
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

/** 空状态句，单独导出以便测试锁定其确切措辞。 */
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

  // 创建卡片会改变列表读取所依据的目录，所以列表从
  // host 的报告重读，而不是在本地打补丁：面板绝不凭空造出它未经验证的行。
  const onCreated = useCallback(() => {
    reload();
  }, [reload]);

  // 只有就绪的列表才有行可显示；loading / empty / error / backpressure 都
  // 经 PanelStatus 渲染，别的什么都不做。
  const list = state.status === 'ready' ? state.list : null;

  // 批量导出从复选框所在的同一个列表读取卡片，所以一个批次绝不能
  // 导出面板当前并未显示的卡片。
  const batch = useCardBatchExport({ client, worldId, cards: list?.cards ?? [] });

  // forge 表单为哪张卡片打开。以 id 而非布尔值为键，好让选中另一张
  // 卡片会关闭表单，而不是把一张卡片的文本留在另一张卡片的标题之下。
  const [forgeCardId, setForgeCardId] = useState<string | null>(null);

  // forge 表单需要完整的 `CharacterCard`，而它唯一存在的地方是详情读取：
  // 列表行带 name 和 epithet，但不带 description 或 tags。从
  // `detail` 派生也意味着，对面板尚未真正读过的卡片无法打开表单——
  // 读不出来的行没有可作种子的 `CharacterCard`，也就没有可用于 forge 的东西。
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

      {/* 导出/导入紧挨列表，因为导出目标是*选中*的卡片：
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

          {/* 批量导出位于它所勾选的列表下方：勾选框就是选择，这一块是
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

            {/* 故意禁用：不存在删除 command。参见该组件的注释。 */}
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
