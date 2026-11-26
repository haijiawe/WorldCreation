/**
 * Fate-chart import — a disabled button with an honest reason, because the host has no such command.
 *
 * The check came first, against the only place that can answer it: the Tauri command registry is a
 * static list compiled into the binary (`apps/studio/src-tauri/src/lib.rs`, `tauri::generate_handler!`).
 *
 *   * `git grep -n "import_fate_chart\|importFateChart" -- crates apps/studio/src-tauri/src/lib.rs`
 *     returns nothing.
 *   * `lib.rs` registers `export_fate_chart`; the only `import_*` commands it registers are
 *     `import_world`, `import_character_card` and `import_world_card`.
 *   * `crates/app-api/src/export/fate.rs` defines `export_fate_chart` only — there is no import
 *     function to register either.
 *
 * So the export side above has a sibling control here with no handler, and pretending otherwise
 * would mean `invoke(IMPORT_FATE_CHART_COMMAND)` → "command not found", which reads to a user as a
 * broken app rather than a missing feature. Same reasoning and the same shape as
 * `apps/studio/src/cards/CardDeleteControl.tsx`: a control that silently does nothing is worse than
 * a disabled one that says why.
 *
 * The workaround is real, not a shrug. A fate chart is *derived*, not stored: `export_fate_chart`
 * takes the world's own state (`crates/app-api/src/export/fate.rs:513`, `derive_birth_input(&state,
 * being_id)`) and writes `<data_dir>/worlds/<world-hex>/exports/fate-<being-base32>/{chart.json,
 * manifest.json}` (`ARTIFACT_PREFIX` is `"fate-"`, `fate.rs:92`). Re-exporting from the same world
 * therefore reproduces the same chart — there is nothing an import would restore that the world does
 * not already carry — and moving the directory by hand is safe because it is an export artifact, not
 * save state.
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
