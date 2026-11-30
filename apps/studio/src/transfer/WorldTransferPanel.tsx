/**
 * 世界导出与导入——CAP-005 的往返，从 studio 可达（JOB-0053）。
 *
 * 宿主早就注册了 `export_world` 与 `import_world`，却**没有调用方**：
 * 用户根本无法在机器之间搬一个世界，尽管格式、manifest 与
 * 校验早已存在且被测过。这个面板就是缺失的调用方。
 *
 * # 为什么用路径输入框而不是文件对话框
 *
 * 原生选择器需要本应用并未依赖的 Tauri dialog 插件（`tauri.conf.json`
 * 没有声明 `dialog` 插件，`Cargo.toml` 也没列）。假装不是这样——放一个
 * 什么也打不开的按钮——会比文本框更糟：文本框至少对
 * 自己想要什么说了真话。等选择器到位时，它就落在这个组件上。
 *
 * # 两条 command 实际做什么
 *
 * `export_world` 写一个 `<name>.wcexport/` **目录**（不是文件）：其中的 manifest 带逐文件
 * sha256 和覆盖文件清单的 `content_hash`，外加快照字节。`import_world` 读取
 * 这样的目录，校验每个文件，把它作为新世界装入并从磁盘重载，以
 * 报告一个 `state_hash`。两份报告都逐字显示：数字就是证据，而
 * 一份把它们摘要化的面板，恰好会藏起值得检查的东西。
 *
 * # 为什么世界卡也放在这里
 *
 * `export_world_card` 与 `import_world_card` 关乎的是 **世界**——它的 id、seed 与 generator
 * version——所以它们与世界的操作放在一起，而不是放在卡片面板，那个面板的产物描述的是
 * 人。导入一侧补上了一条过去只能从测试到达的往返：
 * 那条 command 在 `app-api` 里存在，却从未注册到宿主上。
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

/** 命令名，每个只在此处拼写一次。 */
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

        {/* 有意禁用：宿主未注册任何命运图导入命令。该组件自身的注释记录了这次检查与绕行方案。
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
