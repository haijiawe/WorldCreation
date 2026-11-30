# r45-thousand-desktop 验收：千人与桌面端到端（schema 33 恢复版）

状态：**passed**（2026-11-30）。
契约：[contract.md](contract.md)。前身：[r32-thousand-desktop/contract.md](../r32-thousand-desktop/contract.md) §7（2026-11-29 暂停记录）。

## 1. 环境与前置

- 机器：PC-20261125ICGY（Windows 11，PowerShell 7.6.4）；`$env:TMP = %LOCALAPPDATA%\wc-test-temp`。
- 二进制：`target\release\worldctl.exe`（release）与 `apps\studio\src-tauri\target\debug\studio-host.exe`（debug，按 schema 33 重建，增量 7–29 秒）。
- 基线：`SchemaVersion::CURRENT = 33`、`SUPPORTED_SCHEMA_VERSIONS = &[33]`、`GeneratorVersion = 4`。
- 世界：`seed 20261129`、`realistic_earth`、`--beings 1000`、14 地点 / 7 城；`world_id = 421177beb0fec07906f9ee0d66527956`。

## 2. 1000 人一年（已实测）

`worldctl new --beings 1000` + `worldctl tick --ticks 8760`，release，单进程，含 `new` 共 **107 秒**。

| 项 | schema 33（本批） | schema 31（R32，2026-11-29） | 判定 |
|---|---|---|---|
| 初始 `state_hash` | `30e0c7418d6cfbb8ff5e6d33fbefa6eac7addce52cc5920f27aa48779818e411` | `666e6d89…` | 变（schema 新增 `physical.cities` / `celestial` / `CityReference.utc_offset_minutes` 字节） |
| 一年 `state_hash` | `133659c722e08616551c08ce4c8aba80862493ab0a59dfdf27980363314685e6` | `7a32aff3…` | 变 |
| tick | 8,760 | 8,760 | 同 |
| alive / being | **995 / 1,010** | 995 / 1,010 | **同** |
| events / mutations | **58,564 / 38,027,566** | 58,564 / 38,027,566 | **逐位同** |
| 归档 | **12,399 条 / 1,189,588 字节** | 12,399 条 / 1,189,588 字节 | **逐位同** |
| history_records | 12,399 | 12,399 | 同 |
| treasury | 2,655 | — | 新字段 |
| event_count（实时窗口） | 4,063 | 4,063 | 同 |
| 7 城 / 14 地点 | ✓ | 14 地点（R28 前无 City） | 新字段 |

**判定**：schema 31 → 33 只改快照字节（R28 城市、R35 时区、R38 天体），人口/事件/归档路径未动——计数与字节数逐位相同，只有 `state_hash` 换新。这不是「R32 已包含 R27–R31」的反向声明，而是「同一人口路径在三个 schema 上给出同一组计数」。

证据：[new-1000.txt](new-1000.txt)、[tick-year1.txt](tick-year1.txt)、[info-year1.json](info-year1.json)。

## 3. 12×730 分块（已实测）

同 seed 另起世界，`new` 一次 + 12 次 `tick --ticks 730`，12 次独立进程，共 **94 秒**（不含 `new`）。

| 项 | one-shot | 12×730 | 判定 |
|---|---|---|---|
| `state_hash` | `133659c7…` | `133659c7…` | **逐位同** |
| alive / being | 995 / 1,010 | 995 / 1,010 | 同 |
| archive | 12,399 / 1,189,588 | 12,399 / 1,189,588 | 同 |
| event_count | 4,063 | 4,063 | 同 |
| treasury | 2,655 | 2,655 | 同 |
| generation | 2 | 13 | 只差保存次数 |

逐段读数见 [segments.csv](segments.csv)：第 1 段 `0→730` `0900e74f…`，第 12 段 `8030→8760` `133659c7…`。证据：[chunked-tick.txt](chunked-tick.txt)、[info-chunked.json](info-chunked.json)、[timing.md](timing.md)。

## 4. 桌面端到端（已实测）

真实 `studio-host.exe` + WebView2 + CDP 读 DOM，完整记录见 [studio-e2e.md](studio-e2e.md)。摘要：

- 启动 → 打开 1000 人世界 → 世界条 `TICK 8760` / `995 存活 / 共 1010` / 14 地点 / 7 城 / 天空条正常。
- 点 `+1 tick`：8760 → 8761，磁盘 `d4b36396…`，**与 CLI 同 tick 逐位相同**。
- 提交 `set_market_tax`（地点 `AJAAAAAAAAAAAAAAAAAAAAAAAB`、税率 850）→ 面板 **ACCEPTED**（「已接受 1 / 已拒绝 0」）。
- 推进：8761 → 8762，`event_feed` 出现 `command.accepted by user`（seq 58663、tick 8761、地点 tropical_rainforest site 1），磁盘 `39df511e…`、gen 4。
- 再推进：8762 → 8763，`a2e1a8a3…`、gen 5。
- 杀进程重启：恢复 **8763**；再推进：8763 → 8764，`f6743084…`，**与 CLI 同 tick 逐位相同**。

判定：CAP-001（窗口与日志）、CAP-002（UI→Tauri→会话→审计事实）拿到真实 WebView 证据；CAP-005 拿到「推进即保存、重启续跑」。

## 5. 故障恢复（已实测，四条）

| 项 | 结果 | 证据 |
|---|---|---|
| schema 31 快照拒绝 | `snapshot schema 31 is not supported (supported: up to 33)`，exit 1 | [old-schema-rejection.txt](old-schema-rejection.txt) |
| 截断归档拒绝 | `archive is truncated: a record runs past the end of the file`，exit 1（1,198,330 → 599,165 字节） | [archive-truncated.txt](archive-truncated.txt) |
| 快照篡改拒绝 | `snapshot corrupt: field payload_hash: header declares f6743084…, actual payload is 086fb973…`，exit 1 | [snapshot-corrupt.txt](snapshot-corrupt.txt) |
| 保存中断恢复 | `tick --ticks 300` 第 4 秒 `Stop-Process -Force`；`info` 仍读 8764 / gen 6 / `f6743084…`，快照数 6 不变；续跑 `tick --ticks 1` 写出 gen 7 / 8765 `0ea2f4fe…` | [save-kill.txt](save-kill.txt) |

## 6. 迁移与字段（已实测）

`worldctl info` 在 1000 人一年世界输出 28 个字段：`alive_count`、`archetype`、`archive_bytes`、`archive_records`、`being_count`、`calendar`、`city_count`、`civil_date`、`civil_day_of_year`、`civil_weekday`、`event_count`、`health`、`history_records`、`kind`、`latest_save`、`location_count`、`markets`、`output_blake3`、`region_count`、`revision`、`species_count`、`state_hash`、`tick`、`treasury`、`world_id`、`world_name`、`world_seed`。

其中 `health` 含 `active_cases`/`disease_deaths`/`exposed`/`immune_count`/`infant_deaths`/`infectious`/`maternal_deaths`/`clinics[14]`；`markets` 与 7 城对应。**round-trip** 由第 3 节的分块与第 4 节的 Studio 重启共同证明（每次 `tick` 都「读快照 → 推进 → 写新代」）。

## 7. 门禁（已实测）

见 §10。

## 8. 推断（不是实测）

- 「第 2 年第一天 13 例死亡 = R18 流年寿元批量」是**推断**：证据是 `health` 全零（排除疾病）、死者 79–84 岁、8762 不再新增、CLI 在同 tick 复现同一 alive 与 `state_hash`；没有逐条读 `being.death_cause`（`being_list` 不暴露该字段，archive 读取没有 CLI）。若要做成实测，需要另开一批加 `death_cause` 投影或 archive 读取入口。
- 「分块比 one-shot 略快」只在本机 1000 人一年这个规模成立，不能外推到其他规模。

## 9. 偏差与剩余风险

**偏差（如实记录）**

1. `tick-year1.txt` 只保留 `tick_summary` 一行；8,760 行逐 tick 输出 672 KB，未提交（`worldctl tick` 默认逐 tick 打到 stdout）。
2. 桌面验证没有落 PNG 截图，证据是 CDP 读的真实 DOM 文本 + 磁盘哈希；R37 的截图方法可复用，但本批没重拍。
3. 1420 端口被另一个项目的 vite 占用，Studio 用 1421 + 临时 `devUrl`；`tauri.conf.json` 已复原，`git status` 无残留。
4. `being_list` 单页 500 行在 1000 人世界会触发 `PROJECTION_PAYLOAD_TOO_LARGE`（354,123 > 262,144 字节）；Studio 默认分页在预算内，但本批没有手点 1000 人世界的「生灵」翻页。
5. `explain --tick` 只能覆盖 `Narrative.events` 的活跃窗口（本世界最早 7320、最晚 8760），更早的事实只能从 archive 读；这是 R14 折叠镜像的既有边界，不是本批缺陷。

**剩余风险**

- 1000 人 × 十年未跑；`Narrative.history` 在 1000 人规模下 60 天滚动（12,399 条），十年会长到多少没有实测。
- 命令日志（R43）只覆盖 `worldctl command` 路径；Studio 的 `submit_player_command` 仍不写 `commands.wcin`，所以**Studio 下的命令世界仍不可跨进程重放**（OPEN-48 剩余）。
- 第 2 年第一天的 13 例批量寿终说明流年寿元在年界有脉冲；真实人口曲线不会这样，若要平滑需改 R18 的触发策略（会改全部哈希），不在本批。
- 1000 人世界的天空条只投影 7 个气候代表城市，不是 1000 人的真实所在地。

## 10. 门禁记录

| 检查 | 命令 | 结果 |
|---|---|---|
| 全量 Rust | `cargo test --workspace --all-targets --no-fail-fast --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2` | **207 段 / 4,011 passed / 0 failed / 9 ignored / 1 filtered**，exit 0（与 R43 逐段一致；本批无代码改动） |
| 契约生成 | `just check-generated` | OK（`bindings.ts` / `index.ts` 无 diff） |
| repo-map | `just check-repo-map` | OK（159 行，与生成器字节一致） |
| 边界 | `just check-boundaries` | exit 0（io-free 355 文件 / 0 IO 站点；UI 257 文件 / 0 直接写世界） |
| 资产 | `just check-assets` | exit 0（15 个 json / 117,280 字节 / 0 violations） |
| 前端类型 | `npm run typecheck`（`apps/studio`） | exit 0 |
| 前端单测 | `npm run test`（`apps/studio`） | 86 test files / **1,299 passed**，exit 0 |

1000 人世界本身**未入库**（`.tmp/r45-world1000`，约 3.3 MB）：可用 `worldctl new --world-dir <dir> --seed 20261129 --archetype realistic_earth --beings 1000` 原样复现 `world_id 421177beb0fec07906f9ee0d66527956` 与初始 `30e0c741…`。R32 的 schema 31 世界已入库（`jobs/r32-thousand-desktop/world-1000/`），旧 schema 拒绝反证不依赖 `.tmp`。
