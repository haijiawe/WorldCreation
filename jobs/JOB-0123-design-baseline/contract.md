# JOB-0123 契约：世界引擎设计基线入库（R0）

## 要解决的问题

仓库已经越过蓝图阶段，但入口仍写着“蓝图阶段、尚无可运行代码”；`docs/03` 已变成 122 个 job 的流水账；2026-11-24 的《世界引擎》设计包只在用户的 Downloads 里，agent 读不到，也无法在仓库内离线核对。R0 只做“把尺子放进仓库、把入口改对”，不改任何系统行为。

## 必须成立的行为

1. 设计包整包收进 `docs/design/world-engine-20261124/`：5 份入口文档、设计矩阵/卡片 CSV、contracts、审查报告、Python P0.4、`data/real`、`out`；排除 `.ruff_cache` / `__pycache__` 缓存。
2. 新增 `docs/13-world-engine-core-rewrite.md`：144 格口径、S0–S7/L0–L6 与六对象映射、18 系统粗判、R0–R7 批次、执行文档要改什么、不许声称的事。
3. 新增 `docs/14-execution-spec-v2.md`：六个运行时对象、五条硬契约、批次门禁、D1/D2/D3 证据包、禁止项。
4. 新增 `docs/adr/ADR-0004-world-engine-core-rewrite.md`：不可逆边界、被拒方案、代价、重估信号。
5. `AGENTS.md` §0 改成真实状态（14 crate / 37 系统 / schema 21 / 3,670 测试，注明本轮未重跑）；阅读顺序加入 13/14；§2 加设计格与 D 级；§3.1 加单位与 provenance；§6 加 D3 证据。
6. `README.md` 顶部加设计基线入口；`docs/03` 顶部声明停止追加；`docs/06` 顶部加第二本账口径；`docs/09` 加 OPEN-33–40；`docs/12` 加“供水网 R6 反转”注记。
7. 设计包原件不被修改；新增 `docs/design/world-engine-20261124/README.md` 说明来源、只读、读法、与仓的关系。

## 允许改的路径

- `docs/design/world-engine-20261124/**`（新增）
- `docs/13-world-engine-core-rewrite.md`（新增）
- `docs/14-execution-spec-v2.md`（新增）
- `docs/adr/ADR-0004-world-engine-core-rewrite.md`（新增）
- `AGENTS.md`、`README.md`、`HANDOVER.md`
- `docs/03-implementation-plan.md`、`docs/06-feature-matrix.md`、`docs/09-open-decisions.md`、`docs/12-material-world-design.md`、`docs/02-directory-rules.md`

## 明确不改

- `crates/**`、`apps/**`、`assets/**`、`tests/**`、`packages/**`
- `jobs/JOB-0000..0122/**`
- 设计包原件的数字与结论
- `SchemaVersion`、金样、人口基线、内容包

## 验收

- 上述新增文件全部存在，设计包 ≥ 70 个文件、≥ 5 MB。
- `AGENTS.md` 不再包含“当前是蓝图阶段”或“尚无可运行代码”。
- `docs/03` 顶部包含“停止追加”，`docs/13` 含 R0–R7 与“D3 = 0”。
- 所有新增入口链接指向存在的文件（`Test-Path` 逐条检查）。
- 本单不改任何 `.rs`；`cargo test` 不必为本单重跑（代码零改动）。

## 回滚

本副本没有 `.git`，不能按 commit revert。回滚办法：

1. 删除 `docs/design/world-engine-20261124/`、`docs/13`、`docs/14`、`docs/adr/ADR-0004-*.md`；
2. 用原始内容恢复 `AGENTS.md`、`README.md`、`docs/03`、`docs/06`、`docs/09`、`docs/12` 的六处编辑；
3. 确认 `crates/**` 无改动（本单未触碰）。
