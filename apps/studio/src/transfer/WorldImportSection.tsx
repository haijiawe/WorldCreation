/**
 * **导入一个世界**：输入、预检、结果、以及这份会话的尝试历史。
 *
 * 这四样放在一起，是因为它们回答的是同一个问题的四个时刻：「我要导入什么」（输入）、
 * 「在我按下之前能确定什么」（预检）、「这一次结果如何」（报告 / 错误）、「以前几次呢」
 * （尝试列表）。分开成四个文件会让「按下导入」这一个动作的状态漂在四个地方，而它只有一个。
 *
 * 这个方向上最容易骗自己的地方是「覆盖」：`import_world` 装出的是**另一个**世界，
 * 已存在的目标目录会被拒绝而不是被改写。所以覆盖提示与拒绝路径都必须在这里说清楚，
 * 而不是留给用户去猜。
 */
import { useRef, useState } from 'react';

import { recordAction } from '../diagnostics/ActionLog';
import { explainProjectionError } from '../projection/errors';

import { ImportAttempts } from './ImportAttempts';
import type { ImportAttempt } from './ImportAttempts';
import { ImportPreflight } from './ImportPreflight';
import type { WorldImportReport, WorldTransferClient } from './transferCommands';
import { IDLE, emptyFailure, extractExistingPath } from './transferFailures';
import type { Outcome } from './transferFailures';

export interface WorldImportSectionProps {
  readonly client: WorldTransferClient;
  /** 导入成功后通知外层重读世界列表。 */
  readonly onImported?: (report: WorldImportReport) => void;
}

export function WorldImportSection({ client, onImported }: WorldImportSectionProps) {
  const [source, setSource] = useState('');
  const [importing, setImporting] = useState<Outcome<WorldImportReport>>(IDLE);
  const [attempts, setAttempts] = useState<readonly ImportAttempt[]>([]);
  const nextAttemptId = useRef(1);

  /** 记一次新的导入尝试，返回它的 id（列表按时间追加，最新的在最后）。 */
  const pushAttempt = (from: string): number => {
    const id = nextAttemptId.current;
    nextAttemptId.current += 1;
    setAttempts((previous) => [...previous, { id, source: from, status: 'running', detail: null }]);
    return id;
  };

  /** 把一次尝试改成终态；`detail` 是给下一次判断用的证据，不是装饰。 */
  const finishAttempt = (
    id: number,
    status: ImportAttempt['status'],
    detail: string | null,
  ): void => {
    setAttempts((previous) =>
      previous.map((attempt) => (attempt.id === id ? { ...attempt, status, detail } : attempt)),
    );
  };

  const doImport = async () => {
    if (importing.kind === 'busy') {
      return;
    }
    if (source.trim().length === 0) {
      setImporting({
        kind: 'failed',
        failure: emptyFailure(
          'source is empty',
          '还没填从哪儿导入',
          '导入读的是一个 .wcexport 目录：清单 + 快照，逐个文件校验。',
          '在“从…导入”里填那个目录的路径再试。',
        ),
      });
      return;
    }
    const trimmed = source.trim();
    const attemptId = pushAttempt(trimmed);
    setImporting({ kind: 'busy' });
    try {
      const report = await client.importWorld({ source: trimmed });
      setImporting({ kind: 'done', report });
      finishAttempt(attemptId, 'done', `${report.file_count} 个文件 · ${report.bytes_imported} 字节`);
      recordAction({
        scope: 'transfer',
        title: '导入世界',
        detail: `world_id ${report.world_id} · ${report.file_count} 个文件 · ${report.bytes_imported} 字节`,
      });
      onImported?.(report);
    } catch (error) {
      const failure = explainProjectionError(error);
      setImporting({ kind: 'failed', failure });
      finishAttempt(attemptId, 'failed', `${failure.code}：${failure.detail}`);
    }
  };

  /** 宿主拒绝「目录已存在」时它真正检查过的那个路径（其余失败为 null）。 */
  const rejectedPath = extractExistingPath(importing.failure);

  return (
    <>
      <div className="world-transfer__row">
        <label>
          从…导入（目录路径）
          <input
            data-testid="world-import-source"
            value={source}
            onChange={(event) => setSource(event.target.value)}
            placeholder="D:\backups\my-world.wcexport"
          />
        </label>
        <button
          type="button"
          data-testid="world-import-submit"
          onClick={doImport}
          disabled={importing.kind === 'busy'}
        >
          {importing.kind === 'busy' ? '正在导入…' : '导入为一个新世界'}
        </button>
      </div>

      {/* 预检：三条在按下导入之前就能确定（或能说清为什么确定不了）的事实。 */}
      <ImportPreflight rejectedPath={rejectedPath} />

      {/* 危险动作说明：导入本身不具破坏性（它装出另一个世界、不覆盖），真正不可逆的是
          「重导要先手动删掉那个目录」这一步 —— 删目录本面板不做，也没有回收站。 */}
      <p className="panel__note transfer-danger" data-testid="world-import-irreversible">
        不可逆提示：导入<b>不会</b>覆盖任何东西，所以「重导一次」唯一的路是先手动删掉报告里那个已存在的目录。
        删除是不可逆的 —— 本面板不会替你删，删掉的世界也进不了回收站。
      </p>

      {importing.kind === 'failed' ? (
        <p className="panel__error" data-testid="world-import-error" role="alert">
          {importing.failure?.title}：{importing.failure?.explanation}
        </p>
      ) : null}

      {importing.kind === 'done' && importing.report ? (
        <dl className="world-transfer__report" data-testid="world-import-report">
          <dt>world_id</dt>
          <dd data-testid="world-import-world-id" title={importing.report.world_id}>
            {importing.report.world_id}
          </dd>
          <dt>tick / revision</dt>
          <dd className="world-transfer__num" data-testid="world-import-position">
            {importing.report.tick} / {importing.report.revision}
          </dd>
          <dt>state_hash</dt>
          <dd data-testid="world-import-hash" title={importing.report.state_hash}>
            {importing.report.state_hash}
          </dd>
          <dt>文件 / 字节</dt>
          <dd className="world-transfer__num" data-testid="world-import-files">
            {importing.report.file_count} 个文件，{importing.report.bytes_imported} 字节
          </dd>
          {/* `json_mismatch` is the one field a reader must not skim: it means the human-readable
              copy and the snapshot disagreed and the snapshot won. */}
          <dt>world.json 与快照</dt>
          <dd className="world-transfer__text" data-testid="world-import-json">
            {importing.report.json_mismatch ? '不一致（以快照为准）' : '一致'}
          </dd>
        </dl>
      ) : null}

      <ImportAttempts attempts={attempts} />
    </>
  );
}
