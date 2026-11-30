# docs-r8-r10-sync 验收：设计/执行文档补记 R8–R10 与规则更新

- 完成时间：2026-11-28
- 判定：**ready**（文档同步完成；零代码改动）
- 证据包：本目录 `contract.md`、`verification.md`、`check-docs-sync.mjs`

## 1. 已实测

### 1.1 `docs/13`（设计基线）

- 状态行由「R0、R1 已收口；下一步 R2，2026-11-25」改为「R0–R10 批次链已收口；R9 以 partial 记录、红项由 R10 收掉；下一批待定，2026-11-28」。
- §0 的「推倒 48 个系统 / 按 R0–R7」改为「现有的 49 个系统 / 按 R0–R10」。
- §3 保留重写起点数字，并新增当前值一行：15 个 crate、49 个出货系统、`SchemaVersion` 25、`GeneratorVersion` 4、196 段 / 3,824 passed / 9 ignored、163 个 job 目录（R10 收口，`just verify` exit 0）。
- §4.2 `WorldState` 由 12 字段改 14 字段（补 `hydro`、`water`）。
- §7 批次索引补到 R8 → R9 → R10，并新增三节：
  - **R8**：`hand_back`，`SchemaVersion` 24 → 25，日账恒等式 365 天容差 0，零水日 238→0、`harvest_min` 0→600 g；明确「部分供给 0 天」是 R8 当时的事实，R9 后许可成为约束才出现。
  - **R9**：`partial`，七种作物与水的 1:1 锚点（2,000 份额地 = 14.29 公顷、85.7 吨/季、71,429 m³、1,428 人）；`world-golden` 与六臂基线当时红、由 R10 收掉；`water.shortage` 365 天属 OPEN-34。
  - **R10**：`ready`，`food_capacity` 语义统一、`GRAIN_CAPACITY_PER_RESIDENT` 8→73、六臂 1,783–2,751、196 段 / 3,824 passed。
- §R2 的 D 分布由 84/16 改为当前 **D1 81 / D2 19 / D3 0 / N/A 44**，并注明首版与回填来源；证据指针数由 379 改为校验脚本实测的 407。
- §R7 生境「不升 `SchemaVersion` 25」改为「不占一次升版」，并注明 25 后来给了 R8。
- §9 增加两条「不许声称」：R8 的 90 天库容不是实测；R9 的作物/承载量是量级参照，不能判 D3。
- §10 增加风险行：1:1 重标后旧读数不可比，只与 R10 之后比。
- §11 的 `JOB-ID` 改为 `批次名`，与新批次命名规则一致。

### 1.2 `docs/14`（执行规范）

- 状态行改为「R0–R10 批次链已收口，R9 的红项由 R10 收掉，2026-11-28」；上位文件说明同步为 R0–R10。
- §1 表新增 R8 / R9 / R10 三行；2026-11-27 更新段改为 2026-11-28：`SchemaVersion` 25、49 个系统、196 段 / 3,824 passed / 9 ignored。
- §2 `WorldState` 12 → 14 字段，系统 48 → 49。
- §6 标题改为「R0–R10 执行手册」，新增 R8 / R9 / R10 三节，含目标、允许改、不做、必须成立、已知未达成、命令、回滚。
- §12 对照表改为「49 个系统 + `WorldState` 14 字段（R4 追加 `hydro`、R6 追加 `water`）」。

### 1.3 索引与规则

- `HANDOVER.md`：R0–R9 → R0–R10；R 表补 R10；批次目录 153 → 163（现测）；补记最近一次全量门禁为 R10（exit 0，196 段 / 3,824 passed / 9 ignored）。
- `README.md`：设计基线入口改到 2026-11-28、R0–R10。
- `AGENTS.md`：必读清单改为 R0–R10；当前阶段改为 R0–R10；§5 注释规则改为「不再写英文注释，也不再单开英文注释中文化批次（2026-11-28 用户决定）」；新增 §4.2「终端脚本优先用 Node」。
- `docs/11-open-work.md`：§3.0 补 R9/R10 后许可成为约束、部分供给已出现；§3.0b 记录 S1-E1 / S1-E2 证据回填与 S5-E7 日期修正。
- `docs/15-144-grid-audit.csv`：S1-E1 → `crates/world-gen/tests/catalog.rs:312 the_halo_table_is_well_formed`；S1-E2 → `crates/world-gen/tests/catalog.rs:332 the_galaxy_catalog_is_well_formed`；S5-E7 的 `updated_on` 2026-12-01 → 2026-11-27。

### 1.4 命令与退出码

| 日期 | 命令 | 退出码 | 关键输出 |
|---|---|---|---|
| 2026-11-28 | `node jobs/grid-audit-v2/verify-grid-audit.mjs` | 0 | PASS 15 / FAIL 0；144 行；D1 81 / D2 19 / N/A 44；D3 0 |
| 2026-11-28 | `node jobs/docs-r8-r10-sync/check-docs-sync.mjs` | 0 | PASS 12 / FAIL 0 |
| 2026-11-28 | `git diff --check` | 0 | 无输出（无空白错误） |
| 2026-11-28 | `git diff --stat` | 0 | 7 个已跟踪文件，+105/−32（提交前快照） |

## 2. 推断

- 文档中的测试计数（196 段 / 3,824 passed / 9 ignored）来自 R10 `verification.md` 与 `AGENTS.md` §0 的同一记录，本批未重跑 `just verify`；按「未运行就是未运行」处理，不作为本批实测。
- D 分布 81/19/44 由 `verify-grid-audit.mjs` 现跑得出，属实测；它与 `docs/13` §R2 首版 84/16 的差异来自 R7b/R9 的逐格回填，不是本批改级。

## 3. 未验证

- **`just verify` 未跑**：本批零代码改动，且 R10（2026-11-27）与 T7 注释批次（2026-11-28）都有全绿记录。文档改动不进入 `just verify` 的检查面；如后续有人在同工作树继续改代码，应以那次为准重新跑。
- 未做浏览器 / UI 验证：本批不涉及界面。
- 未核实 R9 `verification.md` 的「完成时间 2026-12-01」笔误（早于该日期无法成立）；它属 `jobs/r9-food-economy-1to1/**`，不在本批 owned paths，未改。

## 4. 偏差

- 用户要求是「推进设计文档和执行文档」，本批额外改了 `HANDOVER.md`、`README.md`、`AGENTS.md`、`docs/11-open-work.md`、`docs/15-144-grid-audit.csv`：前三个是索引入口与工作规则，若不改会与 `docs/13`/`docs/14` 立即矛盾；后两个是同一本账的待决项与逐格证据。全部在 contract 的 owned paths 内，未改任何代码、schema、金样或基线。
- `docs/13` §3 的 14 crate / 48 系统 / 3,670 测试保留为「重写起点」历史值，另加当前值一行；没有用新值覆盖历史，符合「实测/推断/历史分开」的要求。

## 5. 剩余风险

- **R8 库容锚点仍未裁决**：默认库容按 90 天取水许可定，R9 后许可本身成为约束；「部分供给」已出现，但许可是否够用、库容是否改按需求定，仍待产品决定（`docs/11` §3.0、OPEN-34）。
- **D3 仍为 0**：R9/R10 的 1:1 数值是量级参照（设计默认），没有具体数据集版本；文档已把这条写进 §9，防止后续误升。
- **R10 的现实容量副作用**：`desert_world` 也能养 128 人，文明阶梯 50/200/400/650 相对现实容量偏容易；这是设计后果，不是文档错误，已记入 `docs/13` §R10 遗留。
- **文档数字仍靠人工同步**：144 格表有校验脚本，但 `docs/13`/`docs/14` 的计数没有门禁；下次 R 批次收口时仍需人工回填，容易再漂。可考虑后续把「R 批次状态表」也做成生成物，但不在本批范围。

## 6. 回滚

```text
git checkout -- AGENTS.md HANDOVER.md README.md docs/11-open-work.md docs/13-world-engine-core-rewrite.md docs/14-execution-spec-v2.md docs/15-144-grid-audit.csv
rm -r jobs/docs-r8-r10-sync
```

工作树在本批开始前位于 `79e7863`，上述回滚只撤文档与审计表字段，不涉及代码与快照。
