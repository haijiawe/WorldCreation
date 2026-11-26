/**
 * **世界卡**：这个世界自己的身份（世界 id、种子、生成器版本）的导出与导入。
 *
 * 它和角色卡是两种东西，这是本区块存在的全部理由：角色卡是可移植的人物数据，世界卡是
 * **这一个世界**的身份。所以导入一张属于别的世界的卡会被宿主拒绝（`card-world-mismatch`），
 * 而不是被改写 —— 这里的文案必须把这件事说在前面，否则「导入失败」看起来像 bug。
 *
 * 两个方向放在一起，因为它们是同一份数据的读写；而 `created: false` 在两边的含义不同：
 * 导出时它表示「同样的卡已经存在，这次没有写」，导入时它表示「与已有卡一致，只是重新校验」。
 * 两句必须分开写，否则会把一次校验说成一次写入。
 */
import { useState } from 'react';

import { explainWorldCardImportError } from '../cards/errors';
import { recordAction } from '../diagnostics/ActionLog';
import { explainProjectionError } from '../projection/errors';

import type { WorldCardReport, WorldTransferClient } from './transferCommands';
import { IDLE, emptyFailure } from './transferFailures';
import type { Outcome } from './transferFailures';

export interface WorldCardSectionProps {
  readonly client: WorldTransferClient;
  readonly worldId: string;
}

export function WorldCardSection({ client, worldId }: WorldCardSectionProps) {
  const [summary, setSummary] = useState('');
  const [worldCard, setWorldCard] = useState<Outcome<WorldCardReport>>(IDLE);

  // The world-card import is its own input and outcome: it re-verifies a card the user already has
  // against *this* world, which is a different question from exporting one.
  const [cardSource, setCardSource] = useState('');
  const [cardImport, setCardImport] = useState<Outcome<WorldCardReport>>(IDLE);

  const doWorldCard = async () => {
    if (worldCard.kind === 'busy') {
      return;
    }
    setWorldCard({ kind: 'busy' });
    try {
      const report = await client.exportWorldCard({ worldId, summary });
      setWorldCard({ kind: 'done', report });
      recordAction({
        scope: 'transfer',
        title: '导出世界卡',
        detail: `card_id ${report.card_id} · ${report.created ? '新写出' : '同样的卡已经存在'}`,
      });
    } catch (error) {
      setWorldCard({ kind: 'failed', failure: explainProjectionError(error) });
    }
  };

  const doWorldCardImport = async () => {
    if (cardImport.kind === 'busy') {
      return;
    }
    const trimmed = cardSource.trim();
    if (trimmed.length === 0) {
      setCardImport({
        kind: 'failed',
        failure: emptyFailure(
          'source is empty',
          '还没填从哪儿导入世界卡',
          '导入读的是一个世界卡目录（manifest.json + world-card.json），也就是导出世界卡时写入的那个 cards/world-card 目录。',
          '在“世界卡目录”里填那个目录的路径再试。',
        ),
      });
      return;
    }
    setCardImport({ kind: 'busy' });
    try {
      const report = await client.importWorldCard({ worldId, source: trimmed });
      setCardImport({ kind: 'done', report });
      recordAction({
        scope: 'transfer',
        title: '导入世界卡',
        detail: `card_id ${report.card_id} · ${report.created ? '已写入' : '与已有卡一致'}`,
      });
    } catch (error) {
      setCardImport({ kind: 'failed', failure: explainWorldCardImportError(error) });
    }
  };

  return (
    <>
      <div className="world-transfer__row">
        <label>
          世界卡摘语（可空）
          <input
            data-testid="world-card-summary"
            value={summary}
            onChange={(event) => setSummary(event.target.value)}
            placeholder="一个被反复冰冻的世界"
          />
        </label>
        <button
          type="button"
          data-testid="world-card-submit"
          onClick={doWorldCard}
          disabled={worldCard.kind === 'busy'}
        >
          {worldCard.kind === 'busy' ? '正在导出世界卡…' : '导出世界卡'}
        </button>
      </div>

      {worldCard.kind === 'failed' ? (
        <p className="panel__error" data-testid="world-card-error" role="alert">
          {worldCard.failure?.title}：{worldCard.failure?.explanation}
        </p>
      ) : null}

      {worldCard.kind === 'done' && worldCard.report ? (
        <dl className="world-transfer__report" data-testid="world-card-report">
          <dt>card_id</dt>
          <dd data-testid="world-card-id" title={worldCard.report.card_id}>
            {worldCard.report.card_id}
          </dd>
          <dt>目录</dt>
          <dd data-testid="world-card-directory" title={worldCard.report.directory}>
            {worldCard.report.directory}
          </dd>
          {/* `created: false` means an identical card already existed: the id is content-derived,
              so saying "已写出" would claim a write that did not happen. */}
          <dt>结果</dt>
          <dd className="world-transfer__text" data-testid="world-card-created">
            {worldCard.report.created ? '已写出' : '同样的世界卡已经存在'}
          </dd>
        </dl>
      ) : null}

      <div className="world-transfer__row">
        <label>
          世界卡目录（导入）
          <input
            data-testid="world-card-import-source"
            value={cardSource}
            onChange={(event) => setCardSource(event.target.value)}
            placeholder={'D:\\data\\worlds\\' + '<world_id>' + '\\cards\\world-card'}
          />
        </label>
        <button
          type="button"
          data-testid="world-card-import-submit"
          onClick={doWorldCardImport}
          disabled={cardImport.kind === 'busy'}
        >
          {cardImport.kind === 'busy' ? '正在导入世界卡…' : '导入世界卡'}
        </button>
      </div>

      <p className="panel__note" data-testid="world-card-import-note">
        世界卡绑的是<strong>这个世界</strong>的身份（世界 id、种子、生成器版本），不是人物卡：导入时后端会拿它和当前世界逐项比对，属于另一个世界的世界卡会被拒绝（
        <code>card-world-mismatch</code>），而不是被装进来。
      </p>

      {cardImport.kind === 'failed' ? (
        <p className="panel__error" data-testid="world-card-import-error" role="alert">
          {cardImport.failure?.title}：{cardImport.failure?.explanation}
        </p>
      ) : null}

      {cardImport.kind === 'done' && cardImport.report ? (
        <dl className="world-transfer__report" data-testid="world-card-import-report">
          <dt>card_id</dt>
          <dd data-testid="world-card-import-id" title={cardImport.report.card_id}>
            {cardImport.report.card_id}
          </dd>
          <dt>目录</dt>
          <dd data-testid="world-card-import-directory" title={cardImport.report.directory}>
            {cardImport.report.directory}
          </dd>
          {/* A re-import of the card this world already holds is a verification, not a write. */}
          <dt>结果</dt>
          <dd className="world-transfer__text" data-testid="world-card-import-created">
            {cardImport.report.created ? '已写入' : '与已有世界卡一致（重新校验通过）'}
          </dd>
        </dl>
      ) : null}
    </>
  );
}
