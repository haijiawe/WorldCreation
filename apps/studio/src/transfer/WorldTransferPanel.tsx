/**
 * World export and import — CAP-005's round trip, reachable from the studio (JOB-0053).
 *
 * The host has had `export_world` and `import_world` registered for a while with **no caller**:
 * a user could not move a world between machines at all, even though the format, the manifest and
 * the verification already existed and were tested. This panel is the missing caller.
 *
 * # Why a path field and not a file dialog
 *
 * A native picker needs a Tauri dialog plugin that this app does not depend on (`tauri.conf.json`
 * declares no `dialog` plugin and `Cargo.toml` lists none). Pretending otherwise — a button that
 * opens nothing — would be worse than a text field: the field at least tells the truth about what
 * it wants. When a picker arrives, this component is where it goes.
 *
 * # What the two commands actually do
 *
 * `export_world` writes a `<name>.wcexport/` **directory** (not a file): a manifest with a per-file
 * sha256 and a `content_hash` over the file list, plus the snapshot bytes. `import_world` reads
 * such a directory, verifies every file, installs it as a new world and reloads it from disk to
 * report a `state_hash`. Both reports are shown verbatim: the numbers are the evidence, and a
 * panel that summarised them would hide exactly the thing worth checking.
 *
 * # Why the world card lives here too
 *
 * `export_world_card` and `import_world_card` are about the **world** — its id, seed and generator
 * version — so they sit with the world affordances, not in the card panel, whose artifacts describe
 * people. The import side closed a round trip that used to be reachable only from tests: the
 * command existed in `app-api` but was never registered on the host.
 *
 * 中文：这个文件现在只负责**编排**——三件事按「动的到底是什么」分块，每块一个子组件：
 * 整个世界（`WorldExportSection` / `WorldImportSection`）、人物与角色卡（`FateChartExport` /
 * `FateChartImportControl` / `CharacterCardTransfer`）、世界卡（`WorldCardSection`）。
 * 公开面（8 个命令名、4 个报告类型、client、工厂、props、两个组件）全部原样转出，
 * 所以调用方与测试的 import 路径与名字都不需要改。
 */
import { ActionLog } from '../diagnostics/ActionLog';

import { CharacterCardTransfer } from './CharacterCardTransfer';
import { FateChartExport } from './FateChartExport';
import { FateChartImportControl } from './FateChartImportControl';
import { WorldCardSection } from './WorldCardSection';
import { WorldExportSection } from './WorldExportSection';
import { WorldImportSection } from './WorldImportSection';
import type { WorldImportReport, WorldTransferClient } from './transferCommands';

import './transfer.css';

/** The command names, spelled once each. */
export {
  EXPORT_WORLD_COMMAND,
  IMPORT_WORLD_COMMAND,
  EXPORT_FATE_CHART_COMMAND,
  IMPORT_FATE_CHART_COMMAND,
  EXPORT_CHARACTER_CARD_COMMAND,
  IMPORT_CHARACTER_CARD_COMMAND,
  EXPORT_WORLD_CARD_COMMAND,
  IMPORT_WORLD_CARD_COMMAND,
  createTauriWorldTransferClient,
} from './transferCommands';
export type {
  WorldCardReport,
  FateChartExportReport,
  WorldExportReport,
  WorldImportReport,
  WorldTransferClient,
} from './transferCommands';

/** 诚实禁用的命盘导入：宿主没有这个命令，原因与替代做法写在组件自己的注释里。 */
export { FateChartImportControl } from './FateChartImportControl';

export interface WorldTransferPanelProps {
  readonly client: WorldTransferClient;
  readonly worldId: string;
  /** 导入成功后通知外层重读世界列表；两个方向共用这一个回调。 */
  readonly onImported?: (report: WorldImportReport) => void;
}

export function WorldTransferPanel({ client, worldId, onImported }: WorldTransferPanelProps) {
  return (
    <section className="panel world-transfer" data-testid="panel-world-transfer">
      <h2>导入 / 导出世界</h2>
      <p className="panel__note" data-testid="world-transfer-note">
        导出写一个 <code>&lt;名字&gt;.wcexport</code> <strong>目录</strong>（清单逐文件 sha256 +
        快照）；导入读同样的目录，逐文件校验后作为新世界安装，并从磁盘重新载入以报告{' '}
        <code>state_hash</code>。两次报告里的数字就是证据，面板原样显示、不做汇总。
      </p>

      {/* 三个分区按「动的到底是什么」划分：整个世界、人物与角色卡、世界自己的卡。
          把它们混在一列里，会让「这份东西能不能带走」这个最关键的问题无处可问。 */}
      <section className="transfer-section" data-testid="world-section">
        <h3>整个世界</h3>
        <p className="transfer-section__note">
          导出的是<b>整个世界</b>：一份快照，加上逐文件 sha256 的清单。导入是它的逆过程，
          装成<b>另一个</b>世界 —— 不会合并进当前世界，也不会覆盖任何已存在的世界。
        </p>

        <WorldExportSection client={client} worldId={worldId} />
        <WorldImportSection client={client} onImported={onImported} />
      </section>

      <section className="transfer-section" data-testid="character-card-section">
        <h3>人物与角色卡</h3>
        <p className="transfer-section__note">
          命盘是按「这个世界里的某一个人」算出来的派生物；角色卡是可以带着走的卡片数据。
          两者的内容都只来自世界自己的状态，不额外生成、也不联网补全。
        </p>

        <FateChartExport client={client} worldId={worldId} />

        {/* Disabled on purpose: the host registers no fate-chart import command. The component's
            comment records the check and the workaround. */}
        <FateChartImportControl worldId={worldId} />

        <CharacterCardTransfer client={client} worldId={worldId} />
      </section>

      <section className="transfer-section" data-testid="world-card-section">
        <h3>世界卡</h3>
        <p className="transfer-section__note">
          世界卡是这个<b>世界自己的</b>身份：世界 id、种子、生成器版本。它不像角色卡那样可以
          带走 —— 换一个世界导入会被拒绝，而不是被改用。
        </p>

        <WorldCardSection client={client} worldId={worldId} />
      </section>

      <ActionLog scope="transfer" />
    </section>
  );
}
