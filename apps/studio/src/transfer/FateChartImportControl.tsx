/**
 * 命盘导入——一个带诚实理由的禁用按钮，因为宿主没有这条 command。
 *
 * 先做的是核查，查的是唯一能回答它的地方：Tauri command 注册表是
 * 一份编进二进制的静态列表（`apps/studio/src-tauri/src/lib.rs`、`tauri::generate_handler!`）。
 *
 *   * `git grep -n "import_fate_chart\|importFateChart" -- crates apps/studio/src-tauri/src/lib.rs`
 *     什么也没返回。
 *   * `lib.rs` 注册了 `export_fate_chart`；它注册的 `import_*` command 只有
 *     `import_world`、`import_character_card` 和 `import_world_card`。
 *   * `crates/app-api/src/export/fate.rs` 只定义了 `export_fate_chart`——也没有可注册的
 *     import 函数。
 *
 * 所以上面导出一侧在这里有一个没有处理器的同族控件，而假装不是这样
 * 就意味着 `invoke(IMPORT_FATE_CHART_COMMAND)` →“command not found”，在用户读来是
 * 应用坏了，而不是缺了一个功能。理由与形状都与
 * `apps/studio/src/cards/CardDeleteControl.tsx` 相同：悄悄什么都不做的控件，比
 * 一个说明原因的禁用控件更糟。
 *
 * 替代做法是真实可行的，不是摊手。命盘是*派生*的，不是存储的：`export_fate_chart`
 * 取世界自己的状态（`crates/app-api/src/export/fate.rs:513`、`derive_birth_input(&state,
 * being_id)`）并写入 `<data_dir>/worlds/<世界-hex>/exports/fate-<being-base32>/{chart.json,
 * manifest.json}`（`ARTIFACT_PREFIX` 是 `"fate-"`，`fate.rs:92`）。从同一个世界再导出
 * 因此会再现同一份命盘——导入没有什么可恢复的东西是这个世界
 * 本来不携带的——手动搬目录也安全，因为它是导出产物，不是
 * 存档状态。
 *
 * 中文补充：这条「诚实禁用」是**不许伪造数据**原则的具体落点。宿主没有 `import_fate_chart`，
 * 所以这里既不能假装成功、也不能把按钮藏起来装作没这个功能：说明为什么 + 给替代做法，
 * 才是这块该有的样子。
 */
import { IMPORT_FATE_CHART_COMMAND } from './transferCommands';

export function FateChartImportControl({ worldId }: { readonly worldId: string }) {
  return (
    <div className="world-transfer__row" data-testid="fate-chart-import">
      <button
        type="button"
        data-testid="fate-chart-import-button"
        disabled
        aria-describedby="fate-chart-import-reason"
      >
        导入命盘
      </button>
      <p className="panel__note" id="fate-chart-import-reason" data-testid="fate-chart-import-reason">
        导不了：宿主还没有注册导入命盘的命令。它的命盘命令只有 <code>export_fate_chart</code>
        ，没有 <code>{IMPORT_FATE_CHART_COMMAND}</code>
        ，所以这个按钮一直是禁用的 —— 不是没填人物 id，也不是权限问题，是真的没有东西可调用。
      </p>
      <p className="panel__note" data-testid="fate-chart-import-workaround">
        命盘是从世界状态算出来的，不是存档里的一段：同一个世界再导出一次会得到同一张盘（同样的
        tick / revision 就是同样的字节）。要把它带走，直接复制{' '}
        <code data-testid="fate-chart-import-directory">
          worlds/{worldId}/exports/fate-&lt;being_id&gt;/
        </code>
        这个目录；这里不会把它读回来。
      </p>
    </div>
  );
}
