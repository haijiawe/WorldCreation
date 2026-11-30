# r32-thousand-desktop 契约：千人与桌面端到端

## 1. 身份与状态

- job_id：r32-thousand-desktop
- 状态：**被 R45 取代**（2026-11-29 暂停；2026-11-30 由 [`jobs/r45-thousand-desktop/`](../r45-thousand-desktop/contract.md) 在 schema 33 上做完并收口，本契约与 §7 保留为历史）
- owner：MainAgent
- 开始日期：2026-11-29
- 依赖 job / 外部决策：R30（十年回放、档案上限）、R31（玩家命令闭环）；OPEN-47（长跑内存）、OPEN-48（命令输入持久化）
- 是否可与其他 job 并行：no；本批要动 `docs/15`、`docs/16`、`HANDOVER.md`、`README.md`、`AGENTS.md`
- 并行时不会触碰的其他 owned paths：无（独占收口文档）

## 2. 目标

在**当前 schema 31 + R31 命令通道**上跑通 1000 人一年与真实 WebView 桌面端到端（推进、命令、保存、重启续跑），并把快照/归档的故障恢复路径逐条证明；只给真正有真实参照的设计格升 D3。

### 对应 capability

- `CAP-001`（桌面启动、窗口、日志）：补 WebView2 真窗口下的推进与命令手点证据
- `CAP-002`（类型安全 IPC、事件、命令取消）：补“WebView 点击 → Tauri → 会话 → 审计事实”的端到端证据
- `CAP-005`（命名存档、自动保存、导出导入）：补迁移/故障恢复（旧 schema 拒绝、损坏归档拒绝、保存中断恢复）
- `CAP-050`（人口动态）：补**当前 schema 31** 下的 1000 人一年读数与 12×730 分块对照。R20（`a3f5e817…`）与 R25（`4e053372…`）已经跑过千入一年，本批不是首次一年，只是换到新 schema 并补分块/命令通道

### 非目标

- 不做新玩法/新系统/新 schema；不改任何裁决。
- 不给没有真实参照的格升 D3；`S6-E15`/`S7-E15` 这类“统一判 B”的格不在本批强行升级。
- 不做多人、不做命令持久化（OPEN-48 保持未决）。
- 不做 1000 人十年（成本登记为后续）。

## 3. 范围与所有权

### Owned paths

```text
jobs/r32-thousand-desktop/**
docs/15-144-grid-audit.csv
docs/13-world-engine-core-rewrite.md（只加 R32 段）
docs/16-remaining-work-queue.md（只改 R32 行与 HEAD）
docs/06-feature-matrix.md（只改上述四个 CAP 的证据文字）
HANDOVER.md / README.md / AGENTS.md（状态行）
crates/world-store/**（只加故障恢复测试，不改格式）
apps/studio/**（只加测试与 data-testid，不改业务逻辑）
```

### Forbidden paths

```text
docs/design/**（只读参照）
docs/03-implementation-plan.md（历史，不追加）
crates/world-domain/**、crates/world-sim/** 的裁决代码（本批不改语义；发现缺陷另开批）
```

## 4. 验收

1. **1000 人一年**（seed 20261129，`realistic_earth`，schema 31）跑完 8,760 tick：记录 `state_hash`、alive/being/出生/死、事件/变更数、墙钟、峰值内存；与 R25 的旧读数（995 alive / 1,010 being / 10 出生 / 15 死，schema 26）对照：计数相同要说明是巧合还是同一条人口路径，不能写成“R25 已包含 R27–R31”。
2. **桌面端到端**：真实 Tauri 应用启动 → 打开 1000 人世界 → 推进 1 tick → 发一条 `set_market_tax` → 面板显示 accepted → 保存 → 重启续跑；每步有截图或日志。
3. **故障恢复**：旧 schema（30 及更旧）快照拒绝、截断归档拒绝、保存中断（停进程）后能恢复到上一代；三条都有测试与真实进程证据。
4. **迁移**：schema 31 快照 round-trip；`worldctl info` 字段完整（含 `archive_records`/`history_records`/`treasury`/`markets`）。
5. **校准包**：只对 `docs/15` 里已有真实参照的格写“数据来源 + 校准记录 + 回放”，其余格保持 D1/D2 并写明缺口。
6. **门禁**：fmt / clippy / 全量 / `check-generated` / `check-boundaries` / `check-assets` / kernel / world-golden / repo-map / 前端 / 网格审计全绿。

## 5. 回滚

- 无 schema 变化；回滚 = 撤销本批测试与文档，删除 `jobs/r32-thousand-desktop/world-1000/`。

## 6. 风险

- 1000 人一年可能 10 分钟以上、内存峰值高；若超时或 OOM，降级为“1,000 tick + 12×730 分块”并如实记录，不写“一年通过”。
- WebView 手点依赖本机 GUI；若自动化不可用，改为“真实启动 + 日志 + 手工点击说明”，不冒充端到端。
- 只读参照的 `docs/design` 里 Python 结果不能被当成本仓实测。


## 7. 暂停记录（2026-11-29）

已跑并落盘（`jobs/r32-thousand-desktop/`）：

- 1000 人一年：`state_hash=7a32aff3…`、995 alive / 1,010 being、events 58,564 / mutations 38,027,566、归档 12,399 条 / 1,189,588 字节、墙钟 114.48 秒（release）。
- 12×730 分块：与 one-shot 逐位相同 `7a32aff3…`，12 段 5.39–33.74 秒。
- 旧 schema 拒绝：schema 30 / 26 均 exit 1（`snapshot schema N is not supported (supported: up to 31)`），schema 31 续跑到 8761。
- 桌面端：`studio-host.exe` 已构建并启动过（窗口 `WorldCreation Studio`），WebView 内交互未验证。

未做（本轮暂停）：WebView 内推进/命令/保存/重启、截断归档与保存中断、快照篡改、`verification.md`、`docs/15` 升格、门禁、收口提交。
