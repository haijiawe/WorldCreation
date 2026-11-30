# r45-thousand-desktop 契约：千人与桌面端到端（schema 33 恢复版）

## 1. 身份与状态

- job_id：r45-thousand-desktop
- 状态：passed（2026-11-30 收口）
- owner：MainAgent
- 开始日期：2026-11-30
- 依赖 job / 外部决策：R30（十年回放、档案上限）、R31（玩家命令闭环）、R43（命令输入日志）、R44（OPEN-47 关闭）、R32（前身，2026-11-29 暂停）
- 是否可与其他 job 并行：no（收口文档独占）

## 2. 目标

把 R32 未收口的部分在**当前 schema 33 + R43 命令日志**上做完：1000 人一年、12×730 分块对照、真实 WebView 桌面端到端（推进 / 命令 / 保存 / 重启续跑）、故障恢复（旧 schema 拒绝、截断归档、快照篡改、保存中断）、迁移字段完整。

R32 的契约与暂停记录保留在 `jobs/r32-thousand-desktop/`，不删不改；R45 收口后 R32 状态写为「被 R45 取代」。

### 对应 capability

- `CAP-001`（桌面启动、窗口、日志）：补 WebView2 真窗口下的推进与命令手点证据
- `CAP-002`（类型安全 IPC、事件、命令取消）：补「WebView 点击 → Tauri → 会话 → 审计事实」的端到端证据
- `CAP-005`（命名存档、自动保存、导出导入）：补 schema 33 下的旧 schema 拒绝、截断归档、快照篡改、保存中断恢复
- `CAP-050`（人口动态）：补 **schema 33** 下 1000 人一年读数与 12×730 分块对照（R20/R25/R32 已在旧 schema 跑过，本批换到 schema 33 并补分块与命令通道）

### 非目标

- 不做新玩法 / 新系统 / 新 schema；不改任何裁决。
- **不改 `docs/15-144-grid-audit.csv`**：本批没有新的真实参照，不给任何格升 D3；`S6-E7` 拆子格方案（R41）仍待用户拍板。
- 不做 1000 人十年、不做多人、不做命令日志分段（OPEN-48 剩余）。
- 不修「第 2 年第一天 13 例高龄死亡」——这是 R18 流年寿元在年界的一次性批量，记录为观察项，不是缺陷。

## 3. 范围与所有权

### Owned paths

```text
jobs/r45-thousand-desktop/**
docs/13-world-engine-core-rewrite.md（只加 R45 段）
docs/16-remaining-work-queue.md（只改 R32/R45 行与 HEAD）
docs/06-feature-matrix.md（只改上述四个 CAP 的证据文字）
docs/09-open-decisions.md（只提交 OPEN-47 的「已确认」改动，R44 遗留）
AGENTS.md（状态行）
```

### Forbidden paths

```text
docs/design/**（只读参照）
docs/03-implementation-plan.md（历史，不追加）
docs/15-144-grid-audit.csv（本批不改）
crates/**（本批不改代码；发现缺陷另开批）
apps/studio/**（本批不改代码；tauri.conf.json 的 devUrl 只在本地验证时临时指向 1421，已复原）
```

## 4. 验收

1. **1000 人一年**（seed 20261129，`realistic_earth`，schema 33）跑完 8,760 tick：记录 `state_hash`、alive/being、事件/变更数、归档条数/字节、墙钟；与 R32 的 schema 31 旧读数（995 alive / 1,010 being / events 58,564 / mutations 38,027,566 / 归档 12,399 条 / 1,189,588 字节）对照，说明差异只来自 schema 新增字段。
2. **12×730 分块**：12 次进程推进与 one-shot 得到逐位相同的 `state_hash` 与计数。
3. **桌面端到端**：真实 Tauri 应用（`studio-host.exe` + WebView2 + CDP 读真实 DOM）启动 → 打开 1000 人世界 → 推进 1 tick → 发一条 `set_market_tax` → 面板显示 ACCEPTED → 推进让命令落地 → 磁盘可见 `command.accepted` → 保存 → 重启续跑；每步有日志。
4. **故障恢复**：schema 31 快照拒绝、截断归档拒绝、快照篡改拒绝、保存中断（停进程）后回到上一代；四条都有真实进程证据。
5. **迁移**：`worldctl info` 字段完整（`archive_records`/`archive_bytes`/`history_records`/`treasury`/`markets`/`city_count`/`location_count`/`health`/`civil_date`）。
6. **门禁**：fmt / clippy / 全量 cargo test / `check-generated` / `check-repo-map` / 前端 `typecheck`+`test` / `check-boundaries` / `check-assets`。

## 5. 回滚

- 无代码与 schema 变化；回滚 = 撤销本批文档与 `jobs/r45-thousand-desktop/` 下的证据文件。

## 6. 风险

- 1000 人一年可能 2 分钟以上；若超时或 OOM，降级为 1,000 tick + 分块并如实记录。
- WebView 手点依赖本机 GUI；若 CDP 不可用，改为「真实启动 + 日志 + 手工点击说明」，不冒充端到端。
- 本机 1420 端口被另一个项目的 vite 占用，Studio 验证时临时把 `devUrl` 指到 1421 并在结束后复原；这不是代码改动。

## 7. 环境备注（实测）

- 本机 1420 属于 `E:\GitHub\我的项目\hbot-master\apps\web` 的 vite（09:49 启动），不是本仓；R45 因此用 `npm run dev -- --port 1421` + 临时 `devUrl`。
- `studio-host.exe` 需重建才能认识 schema 33：`cargo build --bin studio-host`（debug，约 29 秒）。
- 数据目录用 `WORLDCREATION_DATA_DIR` 指向 `<repo>\.tmp\r45-studio-data`，世界放在 `worlds/<world_id>/`。
