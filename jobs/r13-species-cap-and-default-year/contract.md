# R13 默认年性能：会话日裁剪与物种名册上限

- 状态：partial（默认年 one-shot 29.14 秒已通过；分块保存/归档仍改变人口，另记 OPEN-43）
- 开工：2026-11-28
- 上游：R12（`jobs/r12-population-real-rates/verification.md`，partial：8,640 tick release 91.85 秒、species 18→1,458、OPEN-42 未决）
- 用户方向：继续推进；默认世界保持 28 人开局，出生/死亡以现实为参照，叠加命运推动。

## 1. 范围

- **允许修改**
  - `crates/world-sim/src/session.rs`
  - `crates/world-sim/src/systems/nature_life_system.rs`
  - `crates/world-sim/tests/nature.rs`
  - `jobs/r13-species-cap-and-default-year/**`
  - `docs/13-world-engine-core-rewrite.md`、`docs/06-feature-matrix.md`、`docs/15-144-grid-audit.csv`、`docs/09-open-decisions.md`、`docs/10-performance-budgets-and-transport.md`、`AGENTS.md`、`HANDOVER.md`、`README.md`
- **明确不改**
  - 不改 `SchemaVersion`（仍 25）与 `CURRENT_GENERATOR_VERSION`（仍 4）。
  - 不改 `PopulationSystem` / `AgingSystem` / `needs_system` / `war_system` / `exploration_system` 的出生、死亡、命运语义。
  - 不改 `world-gen` 的初始物种模板、气候、地形或世界金样。
  - 不把“8,640 tick 跑完”写成人口率校准通过；R12 的粗率结论原样保留，死亡归因由本批纠正。

## 2. 根因与设计

### 2.1 主根因：`advance` 只在调用结束时裁剪

`WorldSession::advance(8_640)` 把全部 tick 放进**一次**调用；原实现只在调用结束裁剪 derived 事件。于是：

- 一次 8,640 tick：实时日志在运行中涨到 **54,143 条**，每 tick 克隆整份状态，墙钟 **91.85 秒**（R12）/ **97.35 秒**（只加物种上限的对照）。
- 分 12 次 `tick --ticks 720`：每次结束都裁剪，日志稳定在约 **4,000 条**，12 段合计 **21.67 秒**（有上限）/ **19.48 秒**（无上限）。
- 同一世界的同一段历史，只因为调用者分不分块，墙钟与人口都不同。这是调用边界泄漏进模拟语义，不只是性能问题。

**改动**：在 `advance` 的 tick 循环内，按**世界时间**每个本地日裁剪一次 `DERIVED_KEEP`；`replay_to` 在相同日边界执行同一次裁剪；trace 的逐 tick 指纹改为裁剪后的规范状态。这样：

- `advance(8_640)` 不再把 54,143 条日志一直留到结束；
- `replay` 与实时路径在同一 tick 看到同一份日志；
- durable 事件仍只在保存时由 `archive_before_save` 搬入档案，日裁剪只丢 derived。

### 2.2 次根因：物种名册只增不减

- `NatureLifeSystem` 每 12 tick 一次；8,640 tick = **720 次通路**。
- 每次通路最多 `MAX_BIRTHS_PER_PASS=2` 次出生，每次出生都 `AddSpecies` 一个新物种。
- 初始 18 + 2 × 720 = **1,458**，与改前 `worldctl info` 的 `species_count=1,458` 逐位吻合。
- 捕食阶段每个 predator 扫 `species_of_trophic` 全名册，名册越大越贵。

**改动**：新增 `MAX_SPECIES_IN_WORLD = 128`（生命周期名册上限，SEEDED 操作守卫，不是实测生物多样性）。达到上限后：

- 不再 `AddSpecies`，不再发 `nature.species.born`；
- 亲代不 `birth_split`，生物量原样留在亲代账上；
- 杂交同样跳过；捕食、灾害、迁徙、账本冲刷不动；
- 总生物量守恒。

128 的依据：默认世界 14 个地点、初始 18 个物种；128 约为每地点 9 个物种。它**没有**单独带来明显提速：只加上限时 one-shot 反而 97.35 秒（与 91.85 的差异在测量噪声内）；真正的提速来自日裁剪。上限保留为生态名册守卫，不写成性能主因。

## 3. 实测验收

### 3.1 默认世界一年（one-shot）

```text
worldctl new --seed 1 --archetype realistic_earth
worldctl tick --ticks 8640        # release, 24.47 秒（另一轮 29.14）
worldctl info
worldctl replay --to 8640
```

| 项 | R12（改前） | R13（改后） |
|---|---|---|
| 8,640 tick release | 91.85 秒 | **24.47 秒**（另一轮 29.14） |
| species_count | 1,458 | **128** |
| being / alive | 29 / 24 | 29 / **24** |
| event_count | 4,070 | 4,070 |
| payload_len | 550,427 | 472,911 |
| state_hash | `c689145b…` | `d3be17a4…` |

- `replay --to 8640`：exit 0、`first_divergence=null`、`ticks_compared=8640`、`saves_verified[0].state_hash=d3be17a4…`，与 `info` 的 `state_hash` 相同。重放 46.43 秒（逐 tick 指纹，另计）。
- tick 0 仍是 **28 being / 28 alive / 18 species**。

### 3.2 死亡归因（纠正 R12 的“4 探险 + 1 未知”）

解析 `narrative-archive.bin`（v3，`caused_by` 可读）得到一年内 **5 条 `being.died`，actor 全部是 `system:33`（exploration）**，tick 216 / 720 / 816 / 840 / 1008。没有人口率死亡、饥饿、战争、疾病或寿终记录。R12 的第 5 条不是未知通道，是探险。

420 天续跑（8,640→10,080 tick，2.82 秒）后 **22 alive / 7 死亡**：档案 5 条 + 实时窗口 2 条（tick 9840 / 9984），**7 条仍全部是 `system:33`**。人口下降是探险死亡，不是粗死亡率；不能声称“现实率长期稳定”。

### 3.3 未通过项：分块保存/归档改变人口

同一份种子，按 12 次 720 tick 跑，每次保存并归档，最终 **8 alive / 20 死亡，仍然全是 `system:33`**；one-shot 是 24 alive / 5 死亡。根因：

- `DungeonLedger::fold` 与 `QuestLedger::fold` 只扫 `state.narrative.events` 的**实时窗口**；
- 保存时 `archive_before_save` 把较旧的 durable `exploration.*` 事件搬进档案；
- 折叠看不到档案里的地下城，`is_full()` 变 false，反复发现新地下城并派同一个人深入，探险死亡从 5 涨到 20。

这不是本批两个改动造成的；R12 的 one-shot 24 也是“日志没被归档”下的结果。修它需要让折叠读档案，或把探索账本持久化进状态（schema），不能在 R13 里静默改掉。记为 `OPEN-43`，R13 不声称分块一致。

### 3.4 必跑命令

```powershell
$env:TMP = Join-Path $env:LOCALAPPDATA 'wc-test-temp'
$env:TEMP = $env:TMP
cargo test -p world-sim
cargo test --all-targets
cargo run -p world-golden -- --check
cargo test --manifest-path tests/population/Cargo.toml
cargo fmt --all --check
cargo clippy --all-targets --all-features -- -D warnings
cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json
```

## 4. D 级与证据

- 主 CAP：`CAP-032`（生态系统：生物量、植物、能量、养分、个体、出生）。设计格 `S6-E5`，**保持 D1，不升级**：本批是名册守卫，不是演替/食物网/真实多样性。
- `CAP-013`（物种/食物网）仍 partial；不因“物种数被压住”升级。
- 证据包：代码、名册上限测试、默认年 one-shot 29.14 秒、replay、5/7 条探险死亡归因、六臂未移动的记录、OPEN-43 的分块对照。没有性能采样器原始 profile；只写“调用边界算术 + 改后实测”，不写“profile 已证明”。

## 5. 回滚

- 日裁剪：删除 `advance` 循环内的 `retention_period` 裁剪与 `replay_to` 的同边界裁剪，恢复只在调用结束裁剪；trace 恢复裁剪前指纹。
- 名册上限：删除 `MAX_SPECIES_IN_WORLD` 判断，恢复每次出生 `AddSpecies`。
- 不新增快照字段；旧 schema 25 存档仍可读。

## 6. 风险与未决

| 风险 | 触发信号 | 处理 |
|---|---|---|
| 分块保存改变人口 | 12×720 为 8 alive，one-shot 为 24 | 已复现并记 OPEN-43；R13 不修，不能声称分块一致 |
| 探险死亡远高于粗死亡率 | 一年 5/28、420 天 7/28，全部 system:33 | 记 OPEN-44；下一批决定是否降探险频率/致死率，不能把 5 死写成“现实率” |
| 128 上限压掉生态多样性 | 物种数早早上限、捕食事件骤降 | 记录各营养级物种数；若某营养级归零，先调上限或按营养级分配 |
| 上限并不提速 | 只加上限 one-shot 97.35 秒 | 已如实记录；性能归因于会话日裁剪，不归因于上限 |
| 六臂 `nature_live` 计数移动 | 六臂门禁红 | 本批未移动，baseline 未重钉 |
