/**
 * **角色卡的导出与导入**：可移植数据的两个方向。
 *
 * 为什么两个方向在同一个文件：它们共享同一个语义（一张卡可以跨世界带走）和同一套
 * `warnings[]` 提示（`card-from-another-world`、`being-not-in-world`）。把它们拆开，那两条
 * 提示的解释就要写两遍，而「卡片能带走、人物带不走」正是使用者最需要事先知道的那件事 ——
 * 一个地方说清楚就够，说两遍迟早说岔。
 *
 * 「导出成功」与「导入成功」也不一样：导出要说明写到了哪个目录，导入要说明绑定到了谁。
 * 所以两者的报告块虽然形状相同，字段各写各的。
 */
import { useState } from 'react';

import type { CharacterCardReport } from '../cards/client';
import { recordAction } from '../diagnostics/ActionLog';
import { explainProjectionError } from '../projection/errors';

import type { WorldTransferClient } from './transferCommands';
import { IDLE, describeWarnings, emptyFailure } from './transferFailures';
import type { Outcome } from './transferFailures';

export interface CharacterCardTransferProps {
  readonly client: WorldTransferClient;
  readonly worldId: string;
}

export function CharacterCardTransfer({ client, worldId }: CharacterCardTransferProps) {
  // 角色卡：宿主早就注册了 `export_character_card` / `import_character_card`，client 接口里也
  // 一直有这两个方法，但面板此前从未接线（旧测试注释写着 "not wired into this panel"）。
  // 也就是说，这两条命令在界面上原本是死的：有能力，但没有入口。
  const [cardId, setCardId] = useState('');
  const [cardDestination, setCardDestination] = useState('');
  const [characterExport, setCharacterExport] = useState<Outcome<CharacterCardReport>>(IDLE);
  const [characterSource, setCharacterSource] = useState('');
  const [characterImport, setCharacterImport] = useState<Outcome<CharacterCardReport>>(IDLE);

  const doCharacterExport = async () => {
    if (characterExport.kind === 'busy') {
      return;
    }
    if (cardId.trim().length === 0) {
      setCharacterExport({
        kind: 'failed',
        failure: emptyFailure(
          'cardId is empty',
          '还没填卡片 id',
          '导出的是“某一张卡”，所以要指明是哪一张。',
          '从人物卡列表里取那个 id 填进来再试。',
        ),
      });
      return;
    }
    if (cardDestination.trim().length === 0) {
      setCharacterExport({
        kind: 'failed',
        failure: emptyFailure(
          'destination is empty',
          '还没填角色卡导出到哪儿',
          '导出会写一个卡片目录（清单 + 卡片 json），所以要一个目标路径。',
          '在“导出到”里填一个目录路径再试。',
        ),
      });
      return;
    }
    setCharacterExport({ kind: 'busy' });
    try {
      const report = await client.exportCharacterCard({
        worldId,
        cardId: cardId.trim(),
        destination: cardDestination.trim(),
      });
      setCharacterExport({ kind: 'done', report });
      recordAction({
        scope: 'transfer',
        title: '导出角色卡',
        detail: `card_id ${report.card_id} · ${report.directory}`,
      });
    } catch (error) {
      setCharacterExport({ kind: 'failed', failure: explainProjectionError(error) });
    }
  };

  const doCharacterImport = async () => {
    if (characterImport.kind === 'busy') {
      return;
    }
    if (characterSource.trim().length === 0) {
      setCharacterImport({
        kind: 'failed',
        failure: emptyFailure(
          'source is empty',
          '还没填从哪儿导入角色卡',
          '导入读的是一个卡片目录（manifest.json + 卡片 json），也就是导出角色卡时写入的那个目录。',
          '在“角色卡目录”里填那个目录的路径再试。',
        ),
      });
      return;
    }
    setCharacterImport({ kind: 'busy' });
    try {
      const report = await client.importCharacterCard({ worldId, source: characterSource.trim() });
      setCharacterImport({ kind: 'done', report });
      recordAction({
        scope: 'transfer',
        title: '导入角色卡',
        detail: `card_id ${report.card_id} · ${report.created ? '已写入' : '与已有卡一致'}`,
      });
    } catch (error) {
      setCharacterImport({ kind: 'failed', failure: explainProjectionError(error) });
    }
  };

  return (
    <>
      <div className="world-transfer__row">
        <label>
          卡片 id（导出角色卡）
          <input
            data-testid="character-card-id"
            value={cardId}
            onChange={(event) => setCardId(event.target.value)}
            placeholder={'A'.repeat(26)}
          />
        </label>
        <label>
          导出到（目录路径）
          <input
            data-testid="character-card-destination"
            value={cardDestination}
            onChange={(event) => setCardDestination(event.target.value)}
            placeholder={'D:\\backups\\my-card'}
          />
        </label>
        <button
          type="button"
          data-testid="character-card-export-submit"
          onClick={doCharacterExport}
          disabled={characterExport.kind === 'busy'}
        >
          {characterExport.kind === 'busy' ? '正在导出角色卡…' : '导出角色卡'}
        </button>
      </div>

      {characterExport.kind === 'failed' ? (
        <p className="panel__error" data-testid="character-card-export-error" role="alert">
          {characterExport.failure?.title}：{characterExport.failure?.explanation}
        </p>
      ) : null}

      {characterExport.kind === 'done' && characterExport.report ? (
        <dl className="world-transfer__report" data-testid="character-card-export-report">
          <dt>card_id</dt>
          <dd data-testid="character-card-export-id" title={characterExport.report.card_id}>
            {characterExport.report.card_id}
          </dd>
          <dt>目录</dt>
          <dd data-testid="character-card-export-directory" title={characterExport.report.directory}>
            {characterExport.report.directory}
          </dd>
          {/* `created: false` 说明同样的卡已经存在：card_id 是内容派生的，说「已写出」就是
              在声称一次没有发生的写入。 */}
          <dt>结果</dt>
          <dd className="world-transfer__text" data-testid="character-card-export-created">
            {characterExport.report.created ? '已写出' : '同样的角色卡已经存在'}
          </dd>
          <dt>绑定到人物</dt>
          <dd className="world-transfer__text" data-testid="character-card-export-bound">
            {characterExport.report.being_bound
              ? '已绑定这个世界里的人物'
              : '未绑定（卡片指向的人物不在这个世界，或它本来就是未绑定的草稿）'}
          </dd>
          <dt>可移植性提示</dt>
          <dd className="world-transfer__text" data-testid="character-card-export-warnings">
            {characterExport.report.warnings.length === 0
              ? '（无）'
              : describeWarnings(characterExport.report.warnings)}
          </dd>
        </dl>
      ) : null}

      <p className="panel__note" data-testid="character-card-export-note">
        角色卡是可移植数据：跨世界导入<b>不是</b>错误，宿主只把两件事写进{' '}
        <code>warnings[]</code>（<code>card-from-another-world</code>、
        <code>being-not-in-world</code>），从不让导入失败。上面原样显示这两条提示，
        因为「卡片能带走、人物带不走」正是使用者最需要事先知道的那件事。
      </p>

      <div className="world-transfer__row">
        <label>
          角色卡目录（导入）
          <input
            data-testid="character-card-import-source"
            value={characterSource}
            onChange={(event) => setCharacterSource(event.target.value)}
            placeholder={'D:\\backups\\my-card'}
          />
        </label>
        <button
          type="button"
          data-testid="character-card-import-submit"
          onClick={doCharacterImport}
          disabled={characterImport.kind === 'busy'}
        >
          {characterImport.kind === 'busy' ? '正在导入角色卡…' : '导入角色卡'}
        </button>
      </div>

      {characterImport.kind === 'failed' ? (
        <p className="panel__error" data-testid="character-card-import-error" role="alert">
          {characterImport.failure?.title}：{characterImport.failure?.explanation}
        </p>
      ) : null}

      {characterImport.kind === 'done' && characterImport.report ? (
        <dl className="world-transfer__report" data-testid="character-card-import-report">
          <dt>card_id</dt>
          <dd data-testid="character-card-import-id" title={characterImport.report.card_id}>
            {characterImport.report.card_id}
          </dd>
          <dt>目录</dt>
          <dd data-testid="character-card-import-directory" title={characterImport.report.directory}>
            {characterImport.report.directory}
          </dd>
          <dt>结果</dt>
          <dd className="world-transfer__text" data-testid="character-card-import-created">
            {characterImport.report.created ? '已写入' : '与已有角色卡一致（重新校验通过）'}
          </dd>
          <dt>绑定到人物</dt>
          <dd className="world-transfer__text" data-testid="character-card-import-bound">
            {characterImport.report.being_bound
              ? '已绑定这个世界里的人物'
              : '未绑定（卡片指向的人物不在这个世界里）'}
          </dd>
          <dt>可移植性提示</dt>
          <dd className="world-transfer__text" data-testid="character-card-import-warnings">
            {characterImport.report.warnings.length === 0
              ? '（无）'
              : describeWarnings(characterImport.report.warnings)}
          </dd>
        </dl>
      ) : null}
    </>
  );
}
