# r8-water-storage 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | hand_back（蓄水已接上并有实测，但「部分供给天数」在默认场景仍为 0，且 `applier` 的 D 断言守卫落在边界外） |

## 1. 结果

- 状态：hand_back
- 对应 contract：`jobs/r8-water-storage/contract.md`（本批 brief）
- 结论：`WaterNet` 末尾追加 `stored_ml` / `storage_capacity_ml`，取水改从「当天产流 + 昨天库存」
  里拿、产流溢出容量的部分才进河道；`SchemaVersion` 24 → 25，`version.rs` 与 `snapshot.rs`
  同批改。日账新恒等式 `runoff − abstracted − to_channel == ΔS` 在 365 天逐日实测容差 0。
  `harvest_min` 从 0 变成 600 g，哨兵测试按计划变红。**但「部分供给」天数在默认场景里仍是 0**：
  库容按取水许可定（每块约 2.9 × 10¹⁰ mL），而默认世界的日需求是 10³ mL 量级，库永远灌不满也
  抽不干——这一档只在库容与需求同量级时出现，已用专测钉住那条路径。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/world-sim/src/water.rs` | `WaterNet` 末尾追加 `stored_ml`/`storage_capacity_ml`；`STORAGE_DAYS = 90`；`advance_day` 主循环改成「库存 + 产流 − 取水 → 封顶容量 → 溢出进河道」；新增 `closure_error_against`（D 断言需要昨天的库存）；`year_summary` 多一项年末库存；3 条既有测试改新恒等式，新增 2 条蓄水专测 | 给水加时间维度 |
| `crates/world-domain/src/version.rs` | `SchemaVersion::CURRENT` 24 → 25，并在变更史里写第 25 条 | postcard 位置编码，布局变了必须升 |
| `crates/world-store/src/snapshot.rs` | `SUPPORTED_SCHEMA_VERSIONS` → `&[25]`；未知版本夹具挪到 26；旧布局循环加入 24；新增 `a_written_schema_24_file_is_refused_by_the_public_reader` | 同批改，保证「版本门禁绿 + 快照错位」不出现 |
| `crates/app-api/src/materialise.rs` | 重钉 `REALISTIC_EARTH_SEED_ONE_STATE_HASH` 并在注释里写第六次重钉的理由 | schema 25 改变快照字节 |
| `crates/world-sim/src/systems/hydrology_system.rs` | 系统级那条「产流 = 取水 + 进河道」改成新恒等式 | 不删断言，只换公式 |
| `crates/world-sim/CALIBRATION.md` | 新增 §1.5 登记 `STORAGE_DAYS`；§2 改成 R8 改前/改后对比 | 设计默认必须登记 |
| `tests/kernel-vectors/golden/kernel-vectors.txt` | `kernel-vectors --write` 重生成（schema_version 行 + 3 条 blake3） | 版本号进了线格式 |
| `docs/agent-map.md` | `repo-map --out` 重生成 | 索引随源码变 |
| `jobs/r8-water-storage/verification.md` | 本文件 | 证据 |

共 **9 个文件被修改 + 1 个新建 = 10 个**，在「最多 11 个」的上限内。

## 3. 实测证据

环境：Windows，`pwsh`，每次跑之前设了 `$env:TMP/$env:TEMP = %LOCALAPPDATA%\wc-test-temp`
（`AGENTS.md` §4.1）。

| 命令/入口 | 退出码 | 关键输出 |
|---|---|---|
| `cargo check --workspace` | 0 | Finished dev profile |
| `cargo test -p world-sim` | 1（预期） | `856 passed; 1 failed`，唯一失败是 `a_full_year_says_how_often_the_sky_pays_for_everything` 的 `harvest_min == 0` 断言 |
| `cargo test -p world-store` | 0 | `99 passed`（lib）+ 13 + 17 + 2 |
| `cargo test -p app-api` | 0 | `306 passed` + 若干集成测试全绿 |
| `cargo run --quiet -p kernel-vectors -- --check` | 0 | `OK ... 50 vectors` |
| `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | 0 | 0 io site，0 forbidden_tables，0 UI 写入 |
| `cargo run --quiet -p repo-map -- --out docs/agent-map.md` | 0 | `wrote docs/agent-map.md (158 行)` |
| `cargo fmt --all --check` | 0 | 无输出 |
| `cargo clippy --all-targets --all-features -- -D warnings` | 0 | 无 warning |
| `just test-population` | 非 0（预期） | `trade_off`：recorded `53300416…cfef` vs measured `fd59e97f…7418`；grain_by_location 多条 delta 超带 |

### 3.1 新闭合恒等式（容差 0，跑满一年）

`water::tests::a_full_year_closes_with_zero_tolerance` 逐日断言
`runoff − abstracted − to_channel == stored_after − stored_before`，365 天全部为 0，退出码 0。
`water::tests::a_full_year_reports_the_open_34_before_and_after_rows` 在三档许可下都断言年度
`产流 = 取水 + 进河道 + 年末库存`（年初空库），全部通过。

### 3.2 `a_full_year_says_how_often_the_sky_pays_for_everything` 改前 / 改后

同一条测试、同一份种子与场景，只换 schema 24（无蓄水）/ 25（有蓄水）：

```text
R5b / schema 24：零产流 238 天（65%）、喝饱 127 天、部分供给 0 天、一滴没有 238 天、
                平均满足率 3479 bp、water.shortage 238 条、单日收成 0…3360 g（合计 274080 g）
R8  / schema 25：零产流 238 天（65%）、喝饱 365 天、部分供给 0 天、一滴没有 0 天、
                平均满足率 10000 bp、water.shortage 0 条、单日收成 600…3360 g（合计 820800 g）
```

| 指标 | 改前 | 改后 | 判读 |
|---|---|---|---|
| 零产流天数 | 238 | 238 | 蓄水不改降雨，一位没变 |
| 满额天数 | 127 | 365 | 旱天也能供水 |
| **部分供给天数** | **0** | **0** | **未达成契约第 2 条，见 §6 偏差** |
| 一滴没有天数 | 238 | 0 | 旱天绝收消失 |
| 平均满足率 | 3,479 bp | 10,000 bp | — |
| 单日收成 min / max | 0 / 3,360 g | 600 / 3,360 g | min 从 0 变 600 |

### 3.3 `harvest_min == 0` 那条测试

**变红了**（预期）。实测 `left: 600, right: 0`，消息为
「当前模型没有跨日蓄水：一年里必然有产流为零、收成为零的日子」。
按契约第 4 条第 3 款，**没有改它**——它现在正是「蓄水真的接上了」的自毁信号。

### 3.4 旧快照（schema 24）被拒（`read_snapshot` 真入口）

`world-store` 新增 `a_written_schema_24_file_is_refused_by_the_public_reader`：
手工写一份声明 schema 24 的容器，走 `read_snapshot`，拿到
`SnapshotError::VersionUnsupported { field: SchemaVersion, found: 24, supported: [25] }`。
同批还更新了 `a_written_schema_22_file_is_refused_by_the_public_reader`（循环里加入 24）与
`the_schema_22_layout_is_refused_at_the_header`（支持集断言为 `[25]`，且不含 21/22/23/24）。

### 3.5 `STORAGE_DAYS = 90` 的取值与理由

取值 **90**，等级 **设计默认（SEEDED）**，已登记在 `crates/world-sim/CALIBRATION.md` §1.5。
每块容量 = `cap_ml_day × share_ppm × 90`，除不尽的零头记给编号最小的块（与 `split_cap`
同一条余数规则），所以 25 块容量之和逐位等于 `cap_ml_day × 90`。

选 90 的两条理由（都是工程论证，不是实测）：

1. 真实水库常备 60–180 天供水，90 天在这条经验区间的正中——**量级参照，不是本流域的实测库容**。
2. 跨过本仓自己的旱季：`RAIN_CHANCE_PER_MILLE = 350` 是每天独立抓阄，平均连旱约 3 天、尾部
   二三十天。容量小于十天则旱季开头就见底，蓄水等于没加；容量给到一年以上则库永远装不满，
   `ΔS` 常年为正、账上看不到「放水」分支。

容量按**取水许可**定而不按多年平均产流定：许可才是这个世界承认的取水规模，产流只是一个
没有一手数据支撑的降雨情景。

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| 日账新恒等式 `runoff − abstracted − to_channel == ΔS` | 通过 | `water::tests::a_full_year_closes_with_zero_tolerance`（365 天逐日，容差 0） |
| 产流先补库、溢出才进河道 | 通过 | `water::tests::runoff_fills_the_reservoir_before_it_reaches_the_channel`（含满库后不再吸水） |
| 「部分供给」在结构上可能出现 | 通过 | `water::tests::storage_makes_partial_supply_structurally_possible`：连旱四天依次走过满额 → 部分 → 一滴没有 |
| 系统级 D 断言 | 通过 | `hydrology_system::tests::a_day_start_only_writes_cells_that_changed` 改成新公式 |
| 旧版本快照被拒（真入口） | 通过 | `a_written_schema_24_file_is_refused_by_the_public_reader` |
| 蓄水真的被用过 | 通过（`--nocapture` 一次性观测） | 全年从库里放水 533,596 mL，年末库存 719,999,991,032 mL |

## 5. 确定性和恢复

- Golden/hash：`kernel-vectors --write` 重生成后 `--check` exit 0；`materialise` 的
  `REALISTIC_EARTH_SEED_ONE_STATE_HASH` 重钉为 `8cf516678d6906e1bd62acad019b1db631dbcb5e2eec71be50c8761c4f971b39`。
- 回放：日账是 `advance_day` 的纯函数 + 状态里的库存，同一份输入两次跑出逐位相同的账
  （`the_same_input_produces_the_same_ledger_twice` 仍绿）。
- 存档 round-trip：`world-store` 全套绿。
- 故障注入：本批未新增，沿用旧覆盖。
- 未覆盖的边界：见 §7。

## 6. 偏差

- **与 contract 的范围偏差 A（必须由 lead 决定）**：`applier.rs` 不在本批允许清单里，
  但 D 断言不再能由 `WaterNet::closure_error()` 单值判定——`ΔS` 需要**昨天**的库存，
  而 `closure_error()` 只看今天。我因此把 D 单独做成 `closure_error_against(stored_before)`，
  **`applier` 那条 `if value.closure_error().is_some()` 现在只挡 C 与 E，不再挡 D**。
  这是本批唯一一处「守卫变窄」。补法是一行：
  `value.closure_error_against(Some(&state.water.stored_ml)).is_some()`。
  我试过改 `applier.rs`，改完发现它越界，已完整撤回（与改动前的备份逐行相同）。
- **与 contract 的范围偏差 B（契约第 7 条第 2 款未达成）**：「部分供给」天数**没有**从 0
  变成正数。原因不是蓄水没接上，而是**库容量级与默认世界的需求量级差六个数量级**：默认
  库容每块约 `2.9 × 10¹⁰` mL，默认世界每天只要 10³ mL 量级的水，库永远灌满、永远抽不干。
  中间档只在库容与需求同量级时出现，已用 `storage_makes_partial_supply_structurally_possible`
  钉住那条路径（压库容到 5,000,000 mL、连旱四天）。
  我没有为了让这个数字变正去改默认场景的参数——那是把判据调绿，不是把功能做对。
  若要默认场景真的出这一档，需要另行决定库容锚点（例如按实际需求而非许可定容量），
  那是产品决定，不是我能自己拍的。
- **越界文件已撤回**：`crates/world-sim/src/systems/farming_system.rs` 不在允许清单里。
  我为取证据在里面加过日账断言与统计，**已逐条撤回**，现在与改动前一致（`grep` 无
  `stored_ml`/`storage_capacity_ml`/`closure_error_against` 残留），那条测试的 println 也
  复原成 `R5b 年度实测` 原文。上面的改前/改后数字是用撤回前的临时插桩跑出来的一次性观测。
- 对架构/依赖/数据格式的影响：`SchemaVersion` 24 → 25 是快照格式变更，属不可逆边界，由本批
  按契约授权执行；`world-domain` 未新增依赖。
- 谁批准：本批 brief 授权 schema 升版；偏差 A 与 B 需要 lead 裁决。

## 7. 未验证与风险

- 未运行项：无（契约 §6 的九条命令全部跑过，退出码见 §3）。
- 推断项：「水箱在真实流域里够用 90 天」是量级参照，不是实测；本仓没有库容数据。
- 已知风险 1：`applier` 的 D 守卫变窄（见 §6 偏差 A）。在补齐之前，一条人为构造的
  `SetWaterDay` 只要满足 C 与 E 就能落库，D 不再当场拒绝。
- 已知风险 2：默认场景下蓄水的「放水」分支几乎不触发（一年 533,596 mL，与 7.2 × 10¹¹ mL 的
  库容比约 7 × 10⁻⁷）。功能在，但默认世界里它是装饰性的——这是量级失配，不是接线错误。
- 下一 job 必须处理：`applier` 的 D 断言补丁；`tests/population/baseline.json` 由 lead 统一重钉。
- `just test-population` 的真实结果：**红**，`trade_off` 的记录哈希 `53300416779d…cfef`
  与本构建实测的 `fd59e97f9366…7418` 不一致；另有 10 条以上 `grain_by_location` 超出带宽。
  schema 25 让所有 `state_hash` 变化是预期的，**我没有改 `baseline.json`**。

## 8. 安全与性能

- 权限/工具/路径：只用 `pwsh`、`read`/`edit`/`grep`/`glob`；没有联网、没有新增依赖。
- 敏感数据：无。
- 性能：`advance_day` 的每块循环仍是 O(25)，新增常数级整型运算，没有新的分配模式；
  `cargo test -p world-sim` 全套 1.1–1.4 s（改前 0.53 s 的单测仍在 1 s 内）。
- 是否达到 contract 目标：功能达标，判据未完全达标（见 §6 偏差 B）。

## 9. 关闭

- 是否允许后续 job 依赖本结果：**否**，需 lead 裁决 §6 的偏差 A/B 并补 `applier` 的 D 断言。
- 标记 hand_back 的依据：功能实测通过、九条命令退出码齐全，但一条验收判据未达成且一处
  守卫需要边界外的单行补丁。
- 回滚点：改动前的九个文件已 `Copy-Item` 到 `.tmp/r8-backup/`（`water.rs`、`version.rs`、
  `snapshot.rs`、`materialise.rs`、`hydrology_system.rs`、`CALIBRATION.md`、
  `kernel-vectors.txt`、`agent-map.md`；`farming_system.rs` 无备份，已手工逐条撤回）。
- 需要重新评估的 ADR/未决事项：OPEN-34（取水许可）与新的库容锚点是否该绑定。
