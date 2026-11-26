/**
 * **导出一个世界**：一个目标路径、一个按钮、一份原样显示的报告。
 *
 * 这一块刻意只管导出这一个方向。把它和导入放在同一个组件里曾经是可行的（两者共用一层
 * 「按钮 + 结果」的外壳），但它们的失败含义完全不同：导出失败通常是路径不可写，导入失败
 * 则可能是校验、身份、或目标已存在。分开之后，一个「导出为什么失败了」的问题只需要读这一个
 * 文件。
 *
 * 报告里的数字不做任何汇总 —— 它们是证据，不是摘要。
 */
import { useState } from 'react';

import { recordAction } from '../diagnostics/ActionLog';
import { explainProjectionError } from '../projection/errors';

import type { WorldExportReport, WorldTransferClient } from './transferCommands';
import { IDLE, emptyFailure } from './transferFailures';
import type { Outcome } from './transferFailures';

export interface WorldExportSectionProps {
  readonly client: WorldTransferClient;
  readonly worldId: string;
}

export function WorldExportSection({ client, worldId }: WorldExportSectionProps) {
  const [destination, setDestination] = useState('');
  const [exporting, setExporting] = useState<Outcome<WorldExportReport>>(IDLE);

  const doExport = async () => {
    if (exporting.kind === 'busy') {
      return;
    }
    if (destination.trim().length === 0) {
      setExporting({
        kind: 'failed',
        failure: emptyFailure(
          'destination is empty',
          '还没填导出到哪儿',
          '导出会写一个 <名字>.wcexport 目录，所以要一个目标路径。',
          '在“导出到”里填一个目录路径再试。',
        ),
      });
      return;
    }
    setExporting({ kind: 'busy' });
    try {
      const report = await client.exportWorld({ worldId, destination: destination.trim() });
      setExporting({ kind: 'done', report });
      recordAction({
        scope: 'transfer',
        title: '导出世界',
        detail: `${report.directory} · ${report.file_count} 个文件 · ${report.bytes_written} 字节`,
      });
    } catch (error) {
      setExporting({ kind: 'failed', failure: explainProjectionError(error) });
    }
  };

  return (
    <>
      <div className="world-transfer__row">
        <label>
          导出到（目录路径）
          <input
            data-testid="world-export-destination"
            value={destination}
            onChange={(event) => setDestination(event.target.value)}
            placeholder="D:\backups\my-world"
          />
        </label>
        <button
          type="button"
          data-testid="world-export-submit"
          onClick={doExport}
          disabled={exporting.kind === 'busy'}
        >
          {exporting.kind === 'busy' ? '正在导出…' : '导出这个世界'}
        </button>
      </div>

      {exporting.kind === 'failed' ? (
        <p className="panel__error" data-testid="world-export-error" role="alert">
          {exporting.failure?.title}：{exporting.failure?.explanation}
        </p>
      ) : null}

      {exporting.kind === 'done' && exporting.report ? (
        <dl className="world-transfer__report" data-testid="world-export-report">
          <dt>目录</dt>
          <dd data-testid="world-export-directory" title={exporting.report.directory}>
            {exporting.report.directory}
          </dd>
          <dt>文件 / 字节</dt>
          <dd className="world-transfer__num" data-testid="world-export-files">
            {exporting.report.file_count} 个文件，{exporting.report.bytes_written} 字节
          </dd>
          <dt>state_hash</dt>
          <dd data-testid="world-export-hash" title={exporting.report.state_hash}>
            {exporting.report.state_hash}
          </dd>
          <dt>导出时 tick</dt>
          <dd className="world-transfer__num" data-testid="world-export-tick">
            {exporting.report.exported_at_tick ?? '（无）'}
          </dd>
        </dl>
      ) : null}

      {/* 覆盖提示写得克制但明确：导出只往目标目录写，不碰当前世界；目标已存在时是写进去还是
          被拒绝，由宿主返回的错误说了算 —— 本面板不预先删除任何东西，也不假装知道。 */}
      <p className="panel__note" data-testid="world-export-overwrite-note">
        导出只往目标路径写，不改当前世界。如果那个目录已经存在，宿主的处理以它返回的错误为准；
        本面板<b>不会</b>替你清理或覆盖它 —— 要重导，先自己确认那个目录里没有别的东西。
      </p>
    </>
  );
}
