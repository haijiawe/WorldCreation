# Studio 桌面端到端记录（2026-11-30，R45）

## 1. 环境与起法

- 本机 1420 端口属于另一个项目（`E:\GitHub\我的项目\hbot-master\apps\web` 的 vite，09:49 启动），不杀它；Studio 前端用 `npm run dev -- --port 1421` 起在 1421。
- `apps/studio/src-tauri/tauri.conf.json` 的 `devUrl` 与 `devCsp` 临时改成 1421，`cargo build --bin studio-host`（debug，增量 7 秒）后启动；验证结束已把两处改回 1420（`git status` 无残留）。
- 数据目录：`WORLDCREATION_DATA_DIR=E:\GitHub\我的项目\WorldCreation-main\.tmp\r45-studio-data`，世界在 `worlds\421177beb0fec07906f9ee0d66527956\`（从 `.tmp\r45-world1000` 复制，tick 8760、`133659c7…`）。
- CDP：`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`，用 `Runtime.evaluate` 读真实 DOM 与点击按钮，不占鼠标键盘。

## 2. 步骤与读数

| # | 动作 | 结果 |
|---|---|---|
| 1 | 启动 `studio-host.exe` | 窗口 `WorldCreation Studio`，`studio: ready`，`data_dir` 指向 `.tmp\r45-studio-data` |
| 2 | 打开 1000 人世界 | 世界条 `TICK 8760`、`995 存活 / 共 1010`、`14 地点`、7 城、天空条（公历 1979-01-01、冬至、蛾眉月）正常 |
| 3 | 点 `+1 tick`（`advance-1`） | 8760 → **8761**；磁盘 `d4b36396…`、gen 3、archive 12,492 |
| 4 | 填命令：`set_market_tax` / 地点 `AJAAAAAAAAAAAAAAAAAAAAAAAB`（tropical_rainforest site 1）/ 税率 `850`，点「提交命令」 | 面板显示 **已接受（ACCEPTED）**、「命令已排队：下一次推进才写进世界」、「已接受 1 / 已拒绝 0」，幂等键 `ui-mx2nz6zb-nq1lwq` |
| 5 | 点 `+1 tick` | 8761 → **8762**；磁盘 `39df511e…`、gen 4；`event_feed` 出现 `command.accepted by user`、seq 58663、地点 tropical_rainforest site 1、tick 8761 |
| 6 | 点 `+1 tick` | 8762 → **8763**；磁盘 `a2e1a8a3…`、gen 5、archive 12,494 |
| 7 | 杀 `studio-host` 再重启（同数据目录） | 页面恢复 **8763**，world_id 不变 |
| 8 | 点 `+1 tick` | 8763 → **8764**；磁盘 `f6743084…`、gen 6 |

## 3. 与 CLI 的同构对照

同一份 tick 8760 快照，分两条路径各推进 1 tick：

| tick | Studio 路径 | CLI 路径（`worldctl tick --ticks 1`） | 一致 |
|---|---|---|---|
| 8761 | `d4b363965c30e4bfd1720b6b329b1b85f40add62d220f442ca8283a48cbadb68` | 同左 | ✓ |
| 8764 | `f674308499d1075095b6fa2be6f5f5575132b5896517c7215558e55813e5e526` | 同左 | ✓ |

测法：先把 Studio 已保存的目录复制到 `.tmp\r45-cli-8764`，CLI 在副本上推进；Studio 在原件上推进后读磁盘对比。两条路径的 `alive`、`archive_records` 与 `state_hash` 全部逐位相同，说明 Studio 的 `advance` 与 CLI 是同一条裁决路径，不是两套实现。

## 4. 第 2 年第一天的 13 例死亡（观察项，不是缺陷）

tick 8760 → 8761 时 `alive` 从 995 掉到 982（13 人），8761 → 8762 不变。核对：

- `info.health` 全零（0 活跃病例、0 疾病死亡、0 孕产妇、0 婴儿），排除 SEIR。
- `being_list` 里 28 名死者年龄集中在 79–84 岁。
- 8762 不再新增死亡。

判断：这是 R18 命理寿元的**流年切换**在第 2 年第一天的一次性批量到寿，不是每日死亡率异常，也不是 Studio 与 CLI 的差异（CLI 在同 tick 复现同一 `state_hash` 与同一 alive）。R32 的一年读数停在 8760（流年切换前），所以旧读数 995 与本批一致。**未修**：属设计行为，修它会改人口曲线与全部哈希，超出 R45 范围。

## 5. 未覆盖

- 截图未落盘（本轮用 CDP 读 DOM 文本与哈希做证据，没有生成 PNG）；如需图示，可重跑步骤 2–8 补拍。
- 未验证 1000 人世界的「生灵」表翻页：`being_list` 单页 500 行会触发 `PROJECTION_PAYLOAD_TOO_LARGE`（354,123 字节 > 262,144 预算），Studio 默认分页大小在预算内，但本批没有手点翻页。
