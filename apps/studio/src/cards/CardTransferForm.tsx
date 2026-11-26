/**
 * Card export and import, beside the card it belongs to (JOB-0053).
 *
 * The card panel already tracks `selectedCardId`, so this form does not ask for one: exporting the
 * card you are looking at is the whole point, and a second id field would be a second source of
 * truth for the same answer. The card id is a *prop*, which is why this component cannot export
 * "some card": without a selection there is nothing to export and the block is not rendered.
 *
 * Import is different — it does not involve a selection at all — so it renders regardless and takes
 * a directory path. As with the world transfer panel there is no native file picker (no `dialog`
 * plugin in this app), so the field is a path and says so.
 */
import { useState } from 'react';

import { ErrorCode } from '@worldcreation/contracts';

import type { CardsClient, CharacterCardReport } from './client';
import { explainCardCreateError } from './errors';

export interface CardTransferFormProps {
  readonly client: CardsClient;
  readonly worldId: string;
  /** The selected card, when there is one. Export is hidden without it. */
  readonly cardId?: string;
  /** Called after a successful import, so the panel can re-read the list. */
  readonly onImported: (report: CharacterCardReport) => void;
}

interface Outcome {
  readonly kind: 'idle' | 'busy' | 'done' | 'failed';
  readonly report?: CharacterCardReport;
  readonly title?: string;
  readonly explanation?: string;
}

const IDLE: Outcome = { kind: 'idle' };

export function CardTransferForm({ client, worldId, cardId, onImported }: CardTransferFormProps) {
  const [destination, setDestination] = useState('');
  const [source, setSource] = useState('');
  const [exporting, setExporting] = useState<Outcome>(IDLE);
  const [importing, setImporting] = useState<Outcome>(IDLE);

  const fail = (title: string, explanation: string): Outcome => ({
    kind: 'failed',
    title,
    explanation,
  });

  const doExport = async () => {
    if (exporting.kind === 'busy' || cardId === undefined) {
      return;
    }
    if (destination.trim().length === 0) {
      setExporting(fail('还没填导出到哪儿', '导出会写一个卡片制品目录，所以要一个目标路径。'));
      return;
    }
    setExporting({ kind: 'busy' });
    try {
      const report = await client.exportCard({
        worldId,
        cardId,
        destination: destination.trim(),
      });
      setExporting({ kind: 'done', report });
    } catch (error) {
      const explained = explainCardCreateError(error);
      setExporting(fail(explained.title, explained.explanation));
    }
  };

  const doImport = async () => {
    if (importing.kind === 'busy') {
      return;
    }
    if (source.trim().length === 0) {
      setImporting(fail('还没填从哪儿导入', '导入读的是一个卡片制品目录：清单 + card.json，逐个文件校验。'));
      return;
    }
    setImporting({ kind: 'busy' });
    try {
      const report = await client.importCard({ worldId, source: source.trim() });
      setImporting({ kind: 'done', report });
      onImported(report);
    } catch (error) {
      const explained = explainCardCreateError(error);
      setImporting(fail(explained.title, explained.explanation));
    }
  };

  return (
    <div className="card-transfer" data-testid="card-transfer">
      <h3>卡片导出 / 导入</h3>
      <p className="panel__note">
        卡片是导出物：导出写一个<strong>制品目录</strong>（<code>card.json</code> + 清单，逐文件
        sha256），导入读同样的目录并逐文件校验。两者都不改世界状态。
      </p>

      {cardId === undefined ? (
        <p className="hint" data-testid="card-export-hint">
          从列表里选一张卡片，就能把它导出到别处。
        </p>
      ) : (
        <div className="card-transfer__row">
          <label>
            导出选中卡片到（目录路径）
            <input
              data-testid="card-export-destination"
              value={destination}
              onChange={(event) => setDestination(event.target.value)}
              placeholder="D:/backups/cards"
            />
          </label>
          <button
            type="button"
            data-testid="card-export-submit"
            onClick={doExport}
            disabled={exporting.kind === 'busy'}
          >
            {exporting.kind === 'busy' ? '正在导出…' : '导出这张卡'}
          </button>
        </div>
      )}

      {exporting.kind === 'failed' ? (
        <p className="panel__error" data-testid="card-export-error" role="alert">
          {exporting.title}：{exporting.explanation}
        </p>
      ) : null}

      {exporting.kind === 'done' && exporting.report ? (
        <dl className="card-transfer__report" data-testid="card-export-report">
          <dt>目录</dt>
          <dd data-testid="card-export-directory">{exporting.report.directory}</dd>
          <dt>content_hash</dt>
          <dd data-testid="card-export-hash">{exporting.report.content_hash}</dd>
        </dl>
      ) : null}

      <div className="card-transfer__row">
        <label>
          从…导入（目录路径）
          <input
            data-testid="card-import-source"
            value={source}
            onChange={(event) => setSource(event.target.value)}
            placeholder="D:/backups/cards/character-XXXX"
          />
        </label>
        <button
          type="button"
          data-testid="card-import-submit"
          onClick={doImport}
          disabled={importing.kind === 'busy'}
        >
          {importing.kind === 'busy' ? '正在导入…' : '导入这张卡'}
        </button>
      </div>

      {importing.kind === 'failed' ? (
        <p className="panel__error" data-testid="card-import-error" role="alert">
          {importing.title}：{importing.explanation}
        </p>
      ) : null}

      {importing.kind === 'done' && importing.report ? (
        <dl className="card-transfer__report" data-testid="card-import-report">
          <dt>card_id</dt>
          <dd data-testid="card-import-id">{importing.report.card_id}</dd>
          <dt>目录</dt>
          <dd data-testid="card-import-directory">{importing.report.directory}</dd>
        </dl>
      ) : null}
    </div>
  );
}

/** The `ErrorCode` this module refuses with, re-exported so tests name it once. */
export const INVALID_ARGUMENT = ErrorCode.InvalidArgument;
