# g1-stale-next-batch 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | completed |

## 1. 结果

- 状态：completed
- 完成时间：2026-11-27
- 对应 contract：`jobs/g1-stale-next-batch/contract.md`
- 结论：`docs/15-144-grid-audit.csv` 里 39 个指向已收口批次（R3 17 格 / R6 3 格 / R7 19 格）的 `next_batch` 已逐格判定并改完——7 格判「缺口已补」（`-`）、31 格判「缺口仍在」（`后续`）、1 格判「不做」（`-`，与 S5-E5 同规格）。改完表里再无指向 R3/R6/R7 的过期标记，`node jobs/grid-audit-v2/verify-grid-audit.mjs` 仍 PASS 15 / FAIL 0。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `docs/15-144-grid-audit.csv` | 39 行 × 3 列（`gap` / `next_batch` / `updated_on`）= 117 个字段 | 清除指向 R3/R6/R7 的过期待办；其余 11 列与其余 105 行零改动 |
| `jobs/g1-stale-next-batch/contract.md` | 新建 | 本批契约 |
| `jobs/g1-stale-next-batch/verification.md` | 新建 | 本文件 |

改前备份：`.tmp/backup-docs-15-144-grid-audit-before-g1.csv`（45,658 字节 / 145 行，与本批开始前的表逐字节一致）。

### 2.1 39 格逐格判定表

| 格子 | 原 next_batch | 新 next_batch | 判定 | 首要证据（全文证据在 CSV 的 gap 列） |
|---|---|---|---|---|
| `S0-E0` | R7 | - | A | crates/world-gen/src/catalog.rs:511 |
| `S0-E2` | R7 | 后续 | B | crates/world-gen/src/catalog.rs:511 |
| `S0-E15` | R3 | 后续 | B | docs/13-world-engine-core-rewrite.md:229-231 |
| `S1-E0` | R7 | - | A | crates/world-gen/src/catalog.rs:511 |
| `S1-E1` | R7 | 后续 | B | crates/world-gen/src/catalog.rs:600 |
| `S1-E2` | R7 | 后续 | B | crates/world-gen/src/catalog.rs:682 |
| `S1-E15` | R3 | 后续 | B | docs/13-world-engine-core-rewrite.md:229-231 |
| `S2-E0` | R7 | - | A | crates/world-gen/src/catalog.rs:511 |
| `S2-E1` | R7 | 后续 | B | crates/world-gen/src/catalog.rs:912 |
| `S2-E2` | R7 | - | A | crates/world-gen/src/catalog.rs:888 |
| `S2-E5` | R7 | - | C | crates/world-gen/src/catalog.rs:888 |
| `S2-E15` | R3 | 后续 | B | docs/13-world-engine-core-rewrite.md:229-231 |
| `S3-E0` | R7 | - | A | crates/world-gen/src/catalog.rs:511 |
| `S3-E1` | R7 | 后续 | B | crates/world-gen/src/universe.rs:366 |
| `S3-E2` | R7 | 后续 | B | crates/world-gen/src/layers/celestial.rs:116 |
| `S3-E3` | R7 | 后续 | B | crates/world-gen/src/layers/celestial.rs:116 |
| `S3-E5` | R7 | 后续 | B | crates/world-gen/src/layers/celestial.rs:228 |
| `S3-E15` | R3 | 后续 | B | docs/13-world-engine-core-rewrite.md:229-231 |
| `S4-E0` | R7 | - | A | crates/world-gen/src/catalog.rs:511 |
| `S4-E1` | R7 | 后续 | B | crates/world-gen/src/universe.rs:381 |
| `S4-E2` | R7 | 后续 | B | crates/world-gen/src/layers/planet.rs:243 |
| `S4-E15` | R3 | 后续 | B | docs/13-world-engine-core-rewrite.md:229-231 |
| `S5-E1` | R3 | 后续 | B | crates/world-gen/src/layers/celestial.rs:300 |
| `S5-E2` | R3 | 后续 | B | crates/world-sim/src/water.rs:284 |
| `S5-E3` | R3 | - | A | crates/world-sim/src/state.rs:1110 |
| `S5-E8` | R6 | 后续 | B | docs/13-world-engine-core-rewrite.md:414 |
| `S5-E15` | R3 | 后续 | B | docs/13-world-engine-core-rewrite.md:229-231 |
| `S6-E1` | R3 | 后续 | B | crates/world-sim/src/systems/logistics_system.rs:392 |
| `S6-E2` | R3 | 后续 | B | crates/world-sim/src/water.rs:284 |
| `S6-E3` | R3 | 后续 | B | crates/world-sim/src/state.rs:1110 |
| `S6-E7` | R7 | 后续 | B | crates/world-sim/src/seir.rs:110 |
| `S6-E8` | R6 | 后续 | B | docs/13-world-engine-core-rewrite.md:414 |
| `S6-E15` | R3 | 后续 | B | docs/13-world-engine-core-rewrite.md:229-231 |
| `S7-E1` | R3 | 后续 | B | crates/world-sim/src/systems/logistics_system.rs:392 |
| `S7-E2` | R3 | 后续 | B | crates/world-sim/src/water.rs:284 |
| `S7-E3` | R3 | 后续 | B | crates/world-sim/src/state.rs:1110 |
| `S7-E7` | R7 | 后续 | B | 见 gap 全文 |
| `S7-E8` | R6 | 后续 | B | docs/13-world-engine-core-rewrite.md:414 |
| `S7-E15` | R3 | 后续 | B | docs/13-world-engine-core-rewrite.md:229-231 |

判定口径：**A = 缺口已补**（能在代码里找到实现且有测试）；**B = 缺口仍在**（代码里仍查不到）；**C = 判据本身要改**（改判比硬做更诚实）。

### 2.2 `next_batch` 分布：改前 / 改后

| 取值 | 改前 | 改后 |
|---|---|---|
| `R7` | 19 | 0 |
| `R3` | 17 | 0 |
| `R6` | 3 | 0 |
| `后续` | 45 | 76 |
| `-` | 50 | 58 |
| `R5` | 10 | 10 |
| 合计 | 144 | 144 |

改后仍指向具体批次名的只剩 `R5` 的 10 格——那是真·未开工的批次（R5b 作物接水，`docs/13-world-engine-core-rewrite.md:349` 记为已开工），不是过期标记。

## 3. 实测证据

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| `node jobs/grid-audit-v2/verify-grid-audit.mjs`（改前基线） | 0 | `合计：PASS 15 / FAIL 0`，`project_level 分布：{"D1":81,"N/A":44,"D2":19}` | Windows / PowerShell 7，仓库根，HEAD `27a55de` |
| `node jobs/grid-audit-v2/verify-grid-audit.mjs`（改后） | 0 | `合计：PASS 15 / FAIL 0`；14 条 PASS 逐条同名同值；`6-evidence-paths` 仍是「405 处 文件:行 全部存在且行号在范围内」 | 同上 |
| 逐字节 diff（备份 vs 改后，Node `fs` 解析 15 列后逐列比） | — | 变动行 39；按列统计 `{"gap":39,"next_batch":39,"updated_on":39}`；行数 145 / 145，行序零错位 | — |
| gap 引用复核（正则抽出全部 `文件:行` 并 `fs.existsSync` + 行数比对） | — | 39 格 gap 里的 `crates/**` 与 `docs/13-world-engine-core-rewrite.md` 引用全部存在且行号在范围内 | — |

校验器改后完整输出（14 条 PASS + 合计行）：

```text
[PASS] 0-spec-line docs/14 §5.1 的 CSV 列定义 = "cell_id,scale_id,scale,..." （15 列，第 146 行）
[PASS] 1-header-verbatim 表头与 §5.1 原文逐字一致
[PASS] 1b-field-count 每行字段数：15（应为 15）
[PASS] 2-row-count 数据行 144
[PASS] 2b-cell-coverage 144 个 cell_id 恰好覆盖 S0-E0 … S7-E17，无重复
[PASS] 3-matrix-rows 设计矩阵数据行 144
[PASS] 3b-matrix-aligned 144 格与设计矩阵逐行逐字一致
[PASS] 4-level-domain project_level 取值集合 = {D1, D2, N/A}，越界值：无
[PASS] 4b-no-que 「缺」出现 0 次（必须为 0）
[PASS] 5-evidence-no-empty 五列全部非空（缺证据的写 none）
[PASS] 6-evidence-paths 405 处 文件:行 全部存在且行号在范围内
[PASS] 7-d3-zero D3 格数 = 0
[PASS] 8-gap-actionable 144 个 gap 均非空且不含「待完善」类空话
[PASS] 9-na-consistent design_status=N/A 的 44 格正好对应 project_level=N/A 的 44 格
[PASS] 10-no-overclaim 无「没有 code_evidence 却判 D2/D3」的格

project_level 分布：{"D1":81,"N/A":44,"D2":19}

合计：PASS 15 / FAIL 0
```

## 4. 行为覆盖

本批不改代码，无 CAP 覆盖。判定所依据的关键实测（全部来自本次 grep / read）：

| 事实 | 实测 |
|---|---|
| R7b 已给宇宙时间轴 | `crates/world-gen/src/catalog.rs:511` 的 `CosmicBackground` 有 `age_kyr` / `redshift_micro` / `cmb_milli_kelvin` / `epoch`；`catalog.rs:561` 分段线性插值；测试 `crates/world-gen/tests/catalog.rs:180` 与 `:236` |
| R7b 给了 S1 晕表但没给成团性 | `catalog.rs:600` `HaloProxy`（`position_kpc`）、`:667` `HALO_COUNT = 512`、`:829` `LargeScaleStructure`；`catalog.rs:605-606` 与 `catalog.rs:676-678` 自述「不代表已被物理验证的结构」「不是相对真实参照校准过的值」 |
| 功率谱类实现全仓零命中 | `power_spectrum|primordial|density_field|mass_function`（`crates`）= 0；`filament|cosmic_web` = 0 |
| 星系目录无位置 | `catalog.rs:888` `GalaxyEntry` 五字段：`index` / `stellar_mass_million_solar` / `morphology` / `metallicity_micro` / `star_formation` |
| 恒星无坐标 | `crates/world-gen/src/universe.rs:366` `StarRecord` 五字段无坐标；`:381` `StarSystem` 只有 `index` |
| R4/R6 已把水文接进 world-sim | `crates/world-sim/src/state.rs:1110` `pub basin: world_hydro::Basin`；`crates/world-sim/src/water.rs:284` `WaterNet`（13 字段，含 `cap_ml_day` 取水许可与 `to_channel_ml_day` 进河道）；`crates/world-sim/src/systems/hydrology_system.rs:145` 产流汇总、`:176` 逐日推进 |
| 高程与经纬度仍无 | `elevation_m|elevation_grid|heightmap|高程`（`crates`）= 0；只有 `crates/world-gen/src/layers/celestial.rs:300` 的行星最高点标量；`crates/world-sim/src/systems/logistics_system.rs:392` 仍是曼哈顿距离 |
| 热与燃料仍不是守恒量 | `heat|热量|thermal|fuel|燃料`（`crates/world-sim/src/state.rs`）= 0 |
| R7a SEIR 已落地但无户 | `crates/world-sim/src/seir.rs`、`crates/world-sim/src/systems/contact_system.rs`；`seir.rs:110` 明写接触结构由地点人口密度决定；`household|家庭|户`（`crates`）= 1 处注释（`inheritance.rs:25`） |
| R6 裁决不做订单簿 | `order_book|orderbook|订单簿`（`crates`）= 0；`docs/13-world-engine-core-rewrite.md:414`（结论 3）与 `:422`（裁决 8）写明理由 |
| Planck 误差链仍无 | `planck_constant` 只在 `crates/world-gen/src/config.rs:509` 与 `crates/world-gen/src/layers/meta.rs:102`，唯一赋值 `meta.rs:135` `Fixed::from_whole(1)`；`sensitivity` 7 处全在 `crates/world-ai/tests` 与 `crates/app-api/tests` |

## 5. 确定性和恢复

- Golden/hash：不涉及（未跑 cargo，R10 占着 target dir）。
- 回放：不涉及。
- 存档 round-trip：不涉及。
- 故障注入：一次真实故障——首次写入时用分段 `read` 拼回的文本丢了末尾 10 行（`S7-E8` … `S7-E17`），当场用「备份 + 全文件重放映射」重建发现并修正。可见证据：改后落盘 145 行、`2-row-count` 与 `2b-cell-coverage` 仍 PASS。
- 未覆盖的边界：判 B 的 31 格是「当前查不到」，不是「永远不该做」；将来哪一批补上，需要回来再改一次。

## 6. 偏差

- 与 contract 的范围偏差：无。只改了 `docs/15` 的 3 列与两个 job 文档，共 3 个文件（上限 3）。
- 为什么：无偏差。
- 对架构/依赖/数据格式的影响：无。CSV 列结构、行数、行序、其余 11 列逐字未变。
- 谁批准：无越界。

## 7. 未验证与风险

- 未运行项及原因：未跑 `cargo test` / `just verify`——brief 明令「不要跑 cargo（R10 在占 target dir）」，且本批零代码改动。
- 推断项：
  - 「S2-E5 应判不做」是推断。支撑是三条实测（code/test 均 none、`GalaxyEntry` 无生态量、`jobs/r7b-cosmos-catalog/design.md:206` 已判缺参照），但它属于判据变更，**建议 lead 复核**。
  - S2-E0 / S2-E2 / S3-E0 / S4-E0 判 A 的依据是「R7b 在同一份 `WorldOutput` 里给了宇宙时落点」。这比严格意义的「本格机制已实现」宽——例如恒星年龄仍只是属性，不驱动演化。这一点已写进对应 `gap`，没有隐瞒。
- 已知风险：把仍有缺口的格误判成 A 等于抹掉待办。对策是判 A 一律要求「实现 + 测试」同时命中，否则判 B；7 个 A 里 S5-E3 有直接测试，其余 6 个靠 `crates/world-gen/tests/catalog.rs` 的目录测试覆盖。
- 下一 job 必须处理的问题：见 §9。

## 8. 安全与性能

- 权限/工具/路径：只有 `docs/15-144-grid-audit.csv` 与 `jobs/g1-stale-next-batch/**` 被写；未读改 `crates/**`（只读定位与 grep）。
- 敏感数据：无。
- 性能是否达到 contract 目标：不涉及。
- 若未达到：无。

## 9. 关闭

- 是否允许后续 job 依赖本结果：yes。
- 标记 completed 的依据：39 格逐格有证据；`next_batch` 里 R3/R6/R7 归零；校验器 PASS 15 / FAIL 0 且退出码 0；其余 11 列零改动。
- 回滚点：`.tmp/backup-docs-15-144-grid-audit-before-g1.csv`。
- 需要重新评估的 ADR/未决事项：无新增。但有两件事**发现但没改**（见下）。

## 10. 发现但没改的东西

1. **`S5-E9` 的 gap 里有 `docs/12` 但没带行号**，我的复核正则把它当成 `docs/12:...` 报了一次「文件不存在」。这是**改前就存在**的写法，不在本批 39 格内，未改。
2. **`S5-E7` 的 `updated_on` 是 `2026-12-01`**，晚于今天（2026-11-27）。这是改前就有的未来日期，不在本批 39 格内，未改。
3. **`S1-E1` / `S1-E2` 的 `test_evidence` 仍是 `none`**，但 R7b 已交付 `crates/world-gen/tests/catalog.rs:312 the_halo_table_is_well_formed` 与 `:332 the_galaxy_catalog_is_well_formed`。brief 限定只改三列，所以没动；这是**下一批应回填的真证据**。
4. **`S2-E5` / `S3-E5` 的 D 级是否该动**：S3-E5 的 gap 自己写着「该格证据强于其余七格，是否够 D2 需单独复核」。本批不动 `project_level`，留给单独复核。
5. **`S6-E2` / `S7-E2` 已是 D2，但 gap 里承认热与燃料仍无守恒量**——D2 的门槛是「代码 + 参数 + 失败路径 + 测试」，水账满足，所以不改判；但这意味着这两格的 D2 只覆盖水，不覆盖能量，值得下一批在 gap 之外另立说明。
