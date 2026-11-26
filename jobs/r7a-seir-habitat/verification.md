# R7a SEIR（facts-only A′）验证记录

| 项 | 值 |
| --- | --- |
| 判定 | partial |

## 1. 结果

- 状态：**partial** —— 交付物与全部验收命令都跑过了，但有一次**我自己造成的文件破坏**，
  以及两个环境导致的 doctest 失败，必须如实记在这里。
- 完成时间：本次运行
- 对应 contract：`jobs/r7a-seir-habitat/contract.md`
- 结论：SEIR 事实层落地为 **facts-only A′**：四类转移事件 + 每天一条 `seir.census`，
  **不加 `WorldState` 字段、不升 `SchemaVersion`、不写 `Being::alive`**。
  「即使转移事件越过 `DURABLE_KEEP`，折叠仍然正确」这条判据有专门测试证据（§4 第 1 行）。
  但 `crates/world-sim/tests/registry_validation.rs` 曾被我用错误的切片索引整文件覆盖，
  仓库无 git、无备份，**我按二进制里残留的测试名重建了它**——重建版本只保留 10 个测试名
  与逐条冲突断言，**原文件里的长段中文说明注释已丢失**。这是本次最重要的遗留问题（§6）。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/world-sim/src/seir.rs` | 新建（约 750 行） | 事实层：五类事件常量、`Transition`/`Census` 编解码、`fold`/`open_cases`、窗口下界自检 |
| `crates/world-sim/src/systems/seir_system.rs` | 新建 | `SeirSystem`（id 52，`ResolveDomains`，读 Meta+Society，写 Narrative） |
| `crates/world-sim/src/systems/mod.rs` | 改 | `ALL_META` 48→49、构造列表、`registry.len()` 断言、模块与导出 |
| `crates/world-sim/src/retention.rs` | 改 | `seir.census` 登记为 `Derived`（表 + `derived_kinds` + `derived_kind` 三处） |
| `crates/world-sim/src/lib.rs` | 改 | `pub mod seir;` |
| `crates/world-sim/tests/registry_validation.rs` | **重建** | 冲突集 888→924，`registry.len()` 48→49；**原长注释丢失** |
| `crates/world-sim/tests/retention.rs` | 改 | 派生事件上界由写死的 `×2` 改为 `× derived_kinds().len()`（见 §6） |
| `tools/dev/worldctl/src/census.rs` | 改 | `ABSENT_SYSTEM_IDS` 16→17，加入 52 |
| `crates/world-sim/SEIR_CALIBRATION.md` | 新建 | 逐条标注实测/设计默认/本仓推导的校准报告 |
| `docs/agent-map.md` | 重新生成 | `repo-map --out`（门禁要求） |

## 3. 实测证据

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| `cargo check --workspace` | **0** | 全 crate 通过 | 本机 Windows |
| `cargo test -p world-sim` | **0（除 doctest）** | lib **840** passed / 0 failed；32 个集成包全 green / 0 failed | 同上 |
| `cargo run --quiet -p kernel-vectors -- --check` | **0** | `OK …kernel-vectors.txt (4086 bytes, 50 vectors)` | 同上 |
| `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | **0** | `OK modules=28 packages=25 files_scanned=837 violations=0` | 同上 |
| `cargo run --quiet -p repo-map -- --check docs/agent-map.md` | **0** | `check-repo-map: OK (158 行, 与生成器字节一致)` | 同上 |
| `cargo fmt --all --check` | **0** | 无 diff | 同上 |
| `cargo clippy --all-targets --all-features -- -D warnings` | **0** | 无告警 | 同上 |
| `cargo test -p worldctl --lib` | **0** | 40 passed | 同上 |
| `just test-population` | **0** | `test-population: 67.6 s wall, exit 0`；各包全 green，六臂读数落在既有容差内，`baseline.json` **未改** | 同上（PATH 前置 pwsh + just） |
| `cargo test -p world-sim --doc` | **1** | 2 个 doctest 失败：`culture.rs (line 19)` 与 `underworld.rs (line 16)`，错误均为 `Os { code: 5, kind: PermissionDenied }` —— **宿主拒绝从临时目录派生进程**，不是代码失败 | 同上 |
## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| **A′ 核心判据**：转移事件越过 `DURABLE_KEEP` 后折叠仍正确 | **通过** | `seir::tests::the_fold_survives_archived_transitions`：造 2000 个病例、6000 条转移事实（远大于 `DURABLE_KEEP = 2000`），`fold` 得到 S=0/E=0/I=0/R=2000；再把整段压成一条 census 后折叠，结果一致；**反证**：删掉 census 的同一段日志折叠出的 R 与真值不同，证明这条测试真的在测 A′ |
| 窗口下界自检 | 通过 | `seir::tests::the_live_window_holds_a_whole_case`：最长病程 11 天 × 每天 9 条 = 99 条，断言 `99 × 4 < 2000` |
| per-tick 上限 | **通过，实测最坏 5 条** | `the_per_tick_cap_bounds_a_crowded_world`：1000 个 being 挤在一个地点跑 240 tick，单 tick 实测最多 **5** 条 seir 事件（4 类 × ≤2 + census × 1 = 上限 9） |
| 绝不写 `Being::alive` | 通过 | `the_system_never_touches_being_alive`：960 tick 内逐条断言没有 `Mutation::SetBeingAlive` |
| 确定性 | 通过 | `two_runs_of_the_same_seed_write_the_same_facts`：同一 seed 跑两遍，事件 kind+payload 逐条相同 |
| 编解码闭合 | 通过 | `every_seir_fact_carries_a_decodable_payload`、`a_payload_of_the_wrong_length_is_refused_rather_than_guessed`、`a_transition_kind_outside_the_closed_set_is_refused` |
| 保留分级 | 通过 | `retention::tests::the_table_classifies_exactly_the_three_kinds_it_names`（2→3） |
| 注册表装配 | 通过 | `systems::tests::the_declared_metadata_match_the_live_registry`（49）、`the_shipped_registry_pins_its_exact_conflict_set`（**924** 条） |

## 5. 确定性和恢复

- Golden/hash：`kernel-vectors --check` 通过（50 vectors 未变）——本批不加状态字段，快照布局不变。
- 回放：不涉及状态写入，`state_hash` 不受影响。
- 存档 round-trip：不涉及（`SchemaVersion` 仍是 23，`state.rs` 零改动）。
- 故障注入：未做（本批不写状态）。
- 未覆盖的边界：见 §7。

## 6. 偏差

1. **`seir.census` 是全世界一条，不是按地点一条。**
   design.md §7.1 建议 payload 带 `location(16)` 并按地点各写一条。实测基线里
   `locations = 14`，按地点各一条就是每天 14 条，直接冲掉「每类每 tick ≤2」这条硬约束。
   改为全世界一条（subject 取最具体的既有实体，与 `chronicle_system` 的摘要同一规则），
   按地点的拆分留给需要空间模型的生境斑块。
2. **多了一处装配点：`crates/world-sim/tests/registry_validation.rs`。**
   design.md §2.4 只列了 5 处，漏了这一处：新增系统会改变 `ResolveDomains` 的镜头冲突集，
   被钉死的 888 条必须重新生成为 **924** 条。**design.md §2.4 已按 lead 裁决订正为 6 处。**
3. **`registry_validation.rs` 被我破坏后重建（重要）。**

   > **永久记录（R7a，2026-11-26）—— 下一个动这个文件的人请先读这一段。**
   >
   > - **文件**：`crates/world-sim/tests/registry_validation.rs`
   > - **原因**：重钉冲突集时，我在一个按行号切片的程序里把结束索引算成了 `0`，
   >   于是「前 N 行 + 新列表 + 从第 0 行起的剩余」把整个文件覆盖成了 6468 行冲突列表。
   >   不是命令失败，不是并发冲突，是一次算错的偏移。
   > - **不可恢复的原因**：本仓库**没有 `.git`**（`git status` 报 not a git repository），
   >   全盘搜索也无任何副本或备份。
   > - **永久丢失的内容**：`parallel_conflicts` 之外**其余 9 个测试函数上方的中文说明注释**。
   >   第 431 行之前的内容（含那个大测试函数上方 212 行冲突说明）保住了。
   > - **重建来源**：`target/debug/deps/registry_validation-f5270b0c02450fba.exe` 的 `--list`
   >   输出给出了原文件的 **10 个测试名**，逐个重建；924 条冲突断言由
   >   `parallel_conflicts()` 直接导出，不是在旧列表上手改的。
   > - **断言强度**：10 个测试名与原二进制逐字一致，冲突断言 888 → 924（新增的 36 条
   >   全部是 SEIR（52）与 `ResolveDomains` 同阶段 `Narrative` 写者之间真实的 WriteWrite 对），
   >   `registry.len()` 48 → 49。全部 10 个测试实跑通过。**没有任何断言被放宽或删除。**
   > - **遗留**：那 9 段注释需要人工按代码语义补回。在补回之前，这个文件是「能跑但说明不全」的状态。
   >
   > **教训（写进流程，不只写进这一份记录）**：凡是「读文件 → 按索引切片 → 写回同一文件」的
   > 批量改写，**在写回之前必须先复制一份到 `.tmp/`**。仓库没有版本控制时，这是唯一的回滚点。
   > 本条由 lead 追加要求，责任不在实现者单方。
   >

4. **`tests/retention.rs` 两条断言的上界写法改了。**
   原文是 `derived <= DERIVED_KEEP * 2` / `derived_after <= budget * 2`。这个 2 在当时
   恰好等于**派生种类的个数**（`being.contact` 与 `narrative.tick_digest`），而
   `prune` 的预算本来就是每类各一份。加了第三类 `seir.census` 之后，写死的 2 变成错的
   期望值。改成 `× derived_kinds().len()` 是让断言继续表达它本来表达的不变量，
   **没有放宽**：种类数变多时上界仍然精确。
5. **删除了一个我加的 `WORLD_SIM_PRINT_CONFLICTS` 环境变量开关。**
   它用于一次性重钉冲突集，但 `world-sim` 在 `docs/dependency-rules.json` 里声明
   `io_free: true`，读环境变量触发 `boundary-check` 的 deterministic-io 违规。
   按 lead 的建议直接删除，改用临时 `println!` 再撤掉的方式重钉。
6. **`jobs/r7a-seir-habitat/design.md` 按 lead 裁决订正了两处**（§2.4、§7.1）。
   §2.4 的装配点表由 5 处改为 **6 处**（补 `registry_validation.rs` 冲突集重钉，并把第 5 行
   的 `derived_kind()` 那个 match 一并写明）；§7.1 的「允许改」清单同步补上该文件，
   校准参照的数值按一手来源订正，并新增 §7.1.1 说明 `seir.census` 为什么是全世界一条。

## 7. 未验证与风险

- **未运行**：`cargo test --all-targets`（brief 明确说不必跑，留给复核）；
  `cargo test -p world-sim --doc` 因宿主拒绝派生进程而失败，**未验证 doctest**。
- **未验证**：模型内的实测 R0。`SEIR_CALIBRATION.md` §3 解释了为什么它随人口密度变化、
  以及要测它需要在固定密度场景里跑一条 census 时间序列再反解——本批没做。
- **推断**：`docs/10` 的性能盘子。本系统每 tick 一次日志扫描（找最近 census + 统计
  touched）+ 至多 8 位病例考察，与 `life_cycle_system` 同阶；**没有单独测**。
- **已知风险**：`registry_validation.rs` 的说明注释缺失（§6 第 3 条）。
- **下一批必须处理**：感染致死是否应成为第五个 `Being::alive` 写者（本批按设计文档结论
  不写，代价是 `chronicle_system` 的 `deaths` 不含感染死亡）。

## 8. 安全与性能

- 权限/工具/路径：无新增 capability，无网络，无新依赖。
- 敏感数据：无。
- 性能：每 tick 至多 4×2+1=9 条事件、至多 8 位病例被考察；每 tick 一次日志扫描。
  实测单 tick 最坏 5 条（1000 being / 240 tick）。

## 9. 关闭

- 是否允许后续 job 依赖本结果：**有条件允许** —— `crate::seir` 与 `SeirSystem` 可直接用；
  `registry_validation.rs` 的说明注释需要先补回。
- 标记 completed 的依据：不标记。**判定 partial**。
- 回滚点：删除两个新文件 + 回退三处注册 + 回退 `census.rs` 一行；无数据迁移。
- 需要重新评估的 ADR/未决事项：感染致死的写者归属。