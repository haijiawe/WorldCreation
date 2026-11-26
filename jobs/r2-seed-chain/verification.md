# r2-seed-chain 验证记录

> 本文件按 `jobs/_templates/verification.md` 的分离要求写：**已实测 / 推断 / 未验证 / 偏差 / 剩余风险**。
> 所有命令均在仓库根（`WorldCreation-main`）下、以本机默认调试档运行。

## 1. 已实测（命令 + 退出码 + 关键输出）

| 命令 | 退出码 | 关键输出 |
|---|---|---|
| `cargo check --workspace` | 0 | `Finished dev profile` |
| `cargo test -p world-gen` | 0 | 全部目标 ok：43 + 13 + 13 + 9 + 10 + 10 + 4 + 8 + 13 + 21 + 11 + 10 + 12 + 10 + 9 + 6 + 13 + 1 |
| `cargo run --quiet -p world-golden -- --check` | 0 | `matches the generator (234 vectors, 33 archetype/seed worlds)` |
| `cargo run --quiet -p kernel-vectors -- --check` | 0 | `OK (4086 bytes, 50 vectors)`，diff 为空 |
| `cargo test -p world-sim` | 0 | 全部目标 ok（含 `same_seed_same_history`） |
| `cargo test -p app-api` | **101** | `305 passed; 1 failed` → `materialise::tests::the_materialised_world_keeps_the_cli_recorded_state_hash`，见 §4 偏差 |
| `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | 0 | 无违规 |
| `cargo fmt --all --check` | 0 | 无 diff |
| `cargo clippy --all-targets --all-features -- -D warnings` | 0 | 无 error / 无 warning |
| `cargo test -p worldctl --lib` | 0 | `34 passed` |
| `tests/population/run.ps1`（`just test-population` 的等价物，见 §4） | **1** | `error: test failed, to rerun pass --test baseline`，六臂中的 `nature_live` 大量漂移 |

### 1.1 种子链真接线的判别证明

`crates/world-gen/tests/provenance_section.rs` 里四条互补断言（`cargo test -p world-gen --test provenance_section` → 10 passed，exit 0）：

| 测试 | 断言 | 它为什么能区分「接没接线」 |
|---|---|---|
| `the_same_input_gives_the_same_bytes` | 同输入两次生成 `postcard` 逐字节相等，且能往返解码 | 排除「随机就不稳定」的解释 |
| `changing_one_layers_seed_changes_the_output` | 同 root_seed、只改 S0..S7 任一层派生出的种子，`WorldOutput` 字节必变，且溯源段里该层指纹等于被改写值 | 若某层仍拿根种子开流，改它自己那层的派生结果对它毫无影响，断言立刻红 |
| `changing_a_downstream_seed_leaves_the_upstream_layers_untouched` | 只改 S7 时 L0–L4 各自的编码逐字节等于基准，但整份输出必须变 | 证明改写是**层内**的，不是把整条链换个根种子蒙混过去 |
| `change_propagation_follows_the_chain_order` | 改 S0 连带改 S1..S7；改 S7 只改自己 | 证明派生链的传递性 |

### 1.2 七层各自的层种子指纹与派生路径（`root_seed = 1`，`RealisticEarth`）

| 尺度 | level | 指纹（256 位，前 8 字节） | 派生来源 | 谁消费 |
|---|---|---|---|---|
| S0 | 3 (`COSMOS_LEVEL`) | `47eaebba98b25d51...` | `H(root, 3, 0)` | L0 `MetaPhysics` |
| S1 | 4 (`LARGE_SCALE_LEVEL`) | `1f5a5df3c973a54d...` | `H(S0, 4, 0)` | 无内容消费方（只有指纹） |
| S2 | 5 (`GALAXY_LEVEL`) | `d61861042e59fe53...` | `H(S1, 5, 0)` | 无内容消费方（只有指纹） |
| S3 | 1 (`STAR_LEVEL`) | `d6bbe787c616d602...` | `H(S2, 1, 0)` | L1 系统级流 |
| S4 | 2 (`PLANET_LEVEL`) | `56d720423820818a...` | `H(S3, 2, 0)` | L1 每颗行星流、L2、L3、L4 |
| S5 | 2 (`PLANET_LEVEL`) | `56d720423820818a...` | 同 S4（同一链节点） | 同上 |
| S6 | 6 (`REGION_LEVEL`) | `1e5a8cc03fc605e8...` | `H(S4, 6, 0)` | 无内容消费方（只有指纹） |
| S7 | 7 (`CIVILIZATION_LEVEL`) | `40918eac44659b60...` | `H(S6, 7, 0)` | L5（L6 只记录指纹，不开流） |

根指纹：`01000000...`（即 `SeedFingerprint::from_u64(1)`）。

### 1.3 金样两次 diff 的行数统计

**第一次（只 provenance 段 + `GeneratorVersion` 2→3，七层暂时改回根种子）**：

```text
TOTAL_LINES=235  DIFF_LINES=132（66 行旧值 + 66 行新值）
output_blake3=66   generator_version=66
```

即 234 行里恰好 66 行变（33 个 `output_blake3` + 33 个 `generator_version`），`dataset_version`、
`biosphere`、`civilization`、`narrative`、`feedback` 四个计数器一行未动。**这正是「字段只追加、没重排」的证明**：
若 `provenance` 被插到 `feedback` 之前，`postcard` 会把后面每个字段错位，四个计数器必然一起变。

**第二次（种子链真接线之后）**：

```text
TOTAL=235  DIFF_LINES=186（93 行旧值 + 93 行新值）
output_blake3=66   biosphere=52   civilization=36   narrative=22   feedback=10
```

`generator_version` 与 `dataset_version` 这次没有变化（前者已在第一次落到 3）；四个计数器大幅变化是**内容真的换了种子**的结果，符合设计文档 §2.3「这一步会让 33 个世界的内容真的改变」。

### 1.4 `GeneratorVersion` 2 → 3 后的硬编码核对

全仓 `GeneratorVersion::new(2)` / `generator_version: 2` 只剩一处：`crates/world-domain/src/version.rs:126`，那是 `u32_version!` 宏自身的单测（验证 `new(2).get() == 2`），与生成器版本无关。设计文档 §4.2 清单里点名的 `tools/dev/worldctl/src/manifest.rs:228` 的样例值 `1` 只做 JSON round-trip、不校验真实版本，升档后仍绿；其余各处（`version.rs:32/39-41/51-60/71-73`、`pipeline.rs:71-73/128`、`output.rs:41/83-85`、`materialise.rs:320`、`world-sim/src/state.rs:256/278`、`worldctl/src/commands.rs:149/168`、`tests/pipeline.rs:48`）都从常量推导，自动跟随。
## 2. 推断（有代码依据，但未逐条实测）

- **`state_hash` 变化的因果链**：设计文档 §3.4 说「`WorldOutput` 字节变 → `world_id` 变 → `state.meta.world_id` 变 → `state_hash` 变」。
  §4 里 app-api 那条红测试的实际值（`cd47a486...` → `a4faaafb...`）与这条链一致，但**我没有逐段打印中间值去证伪其他可能**（例如内容包 `dataset_version` 之外的输入）。
- **`tests/population` 的漂移原因**：六臂里 `nature_live` 大量变，符合「世界内容换了种子 → 气候带、物种、地块全变」。但我没有把每一条带子的漂移逐项归因到某个具体层。
- **S1/S2/S6 的「无内容消费方」**：这三层的指纹进了溯源段，但没有层读它们开流。这是本批的**有意最小化**（设计文档 §6 第 2 条），不是遗漏；它们要等 R7b 的内容结构。

## 3. 未验证

- **`cargo test --all-targets` 全仓**：按 brief 明确不跑，留给复核。
- **`just verify`**：本机没有 `just`，见 §4；只逐条跑了 brief §5 列出的命令。
- **`just test-replay`**：未跑（本机无 `just`）。`worldctl` 的金样比对是它的核心，已用 `cargo test -p worldctl` 覆盖（exit 0）。
- **跨机器确定性**：只在当前机器跑过，没有第二台机器或第二目标平台复验。

## 4. 偏差

### 4.1 `crates/app-api/src/materialise.rs:1090` 的 `REALISTIC_EARTH_SEED_ONE_STATE_HASH`（**已在第二次运行中重钉，见 §4.5.1**；本节保留第一次运行时的原始记录）

- **现象**：`cargo test -p app-api` → 305 passed / 1 failed；`left: "a4faaafb2cb616e2bdb575b6cd9d9481554668a6d695e5e1431f8cffa26d7a12"`，`right: "cd47a48679953d46b44dfa22888132253fe8b0526a6fa8ea76a491896f6e5db8"`（后者是常量现值）。
- **原因**：设计文档 §3.4 预言的同一条链——`WorldOutput` 追加 `provenance` 段让字节变，`world_id` 是内容摘要派生的，于是 `state_hash` 变。**格式没变、`SchemaVersion` 仍为 22**，变的只是内容摘要。
- **为什么没改**：`crates/app-api/**` 在本批的禁止修改清单里。按 brief 要求，这一处**交回**而不是就地改。修法是把该常量的值换成 `a4faaafb...`，并在它上方已有的 R4 变更史里追加一段 R2 说明（说明「这次不是布局变化，是内容摘要变化」）。
- **影响面**：仅这一条测试；`app-api` 其余 305 条不受影响。

### 4.2 本机没有 `just` 与 `pwsh`，人口门禁用等价方式直跑（**第二次运行已按 lead 给的 PATH 前缀实跑 `just test-population`，见 §4.5.3**）

- 第一次运行时 `just` 与 `pwsh` 都不在默认 PATH（`pwsh` 版本报告为 5.1.26100，即 Windows PowerShell）；第二次运行按 lead 给的前缀 `$env:PATH = "C:\Users\MSUser\pwsh7\;…\Casey.Just_…\;" + $env:PATH` 恢复后，`just test-population` 可以正常实跑。
- 因此 `just test-population` 用它的等价物执行：直接运行 `tests/population/run.ps1` 的函数体（`cargo test --manifest-path tests/population/Cargo.toml`，`CARGO_TARGET_DIR=.tmp/target-population`）。
- **退出码 1，`nature_live` 臂大面积漂移**，典型项：
  - `deaths_by_location`：tundra site 2 从 39 → 23，mediterranean site 1 从 0 → 1，tropical_savanna 两个站点从 0 → 3/3；
  - `grain_by_location`：oceanic site 1 从 1381 → 0，oceanic site 2 从 7138 → 0，tropical_rainforest site 1 从 7564 → 29298，tropical_monsoon 约等于翻倍；
  - 传输计数：`shipped` 32575 → 28797（-11.6%）、`delivered` 28968 → 25590（-11.7%）、`burned` 3607 → 3207（-11.1%），均略超 ±10% 带。
- **`baseline.json` 该怎么重钉**：这些是**内容漂移**而非规则漂移——`world-sim` 的规则一条没改（`cargo test -p world-sim` exit 0）。重钉方式是在这一版世界内容下重跑六臂、把 `state_hash` 与逐地点表一起按实测值更新，并在 `baseline.json` 的 `reason` 里写明「R2 种子链接线改变了世界内容，不是规则变化」。这属于 `tests/population/**`（不在本批边界内），**未做**，留给后续批次。

### 4.3 层的既有 pinned 断言需要重钉（已做，按「先确认是设计意图再钉」处理）

| 文件 | 变化 | 为什么新值是这个 |
|---|---|---|
| `tests/celestial.rs` | RealisticEarth/7：G 星质量 0.9125→0.9198、行星数 8→6、主行星位 1→2、`kind` Gaia→Terrestrial，编码 1110→834 字节；HighFantasy/42：F→K 星、行星 3→4 | L1 系统流从根种子换成 S3，每颗行星流从根种子换成 S4 |
| `tests/meta.rs` | HighFantasy/42 mana 0.9106→0.6399；ScienceFiction/1 元素数 194→196 | L0 流从根种子换成 S0；`randomness_seed` 仍是根种子（故意） |
| `tests/pipeline.rs` | seed 7 行星数 8→6、气候带数 7→9 | 同上，L1/L3 都换了种子 |
| `tests/layers_l2_l3.rs` | 气候码扫描区间 1..=20 → 1..=40 | 换种子后 `highland` 第一次出现在 DyingEarth seed 23；**判据不变**（仍然要求 15 个码全部可达），只是扫描窗口要够宽 |
| `tests/layers_l4_biosphere.rs` | 随机圣智数用例的种子 1 → 3 | seed 1 现在抽 1 个（下界，证明不了抽样发生），seed 3 抽 6 个；断言内容不变 |

### 4.4 修改文件数超出 brief 上限 1 个（24 → 25）

brief §4 写「本次运行最多修改 24 个文件」。实际改动 **25 个**，超 1 个，按 brief 要求在此说明而不是悄悄略过：

| 类别 | 文件数 | 清单 |
|---|---|---|
| `crates/world-gen/src` | 14 | `seeds.rs`、`provenance_section.rs`(新建)、`lib.rs`、`config.rs`、`output.rs`、`pipeline.rs`、`types.rs`、`version.rs`、`layers/{meta,celestial,geology,climate,biosphere,civilization}.rs` |
| `crates/world-gen/tests` | 6 | `provenance_section.rs`(新建)、`celestial.rs`、`meta.rs`、`pipeline.rs`、`layers_l2_l3.rs`、`layers_l4_biosphere.rs` |
| 金样 | 1 | `tests/world-golden/golden/world-golden.txt` |
| 文档 / job | 4 | `docs/15-144-grid-audit.csv`、`docs/13-world-engine-core-rewrite.md`、`jobs/r2-seed-chain/contract.md`(新建)、`jobs/r2-seed-chain/verification.md`(新建) |

超出的是 `crates/world-gen/src/types.rs`：`WorldGenInput` 需要 `seed_override` 字段，才能写出「同根种子、只改某一层」这种能区分接没接线的判别测试（brief §6 第 1 条明确要求这条证明）。它是 `WorldGenInput` 的定义处，没有第二个可放的位置。其余 24 个都在 brief 列的允许修改路径内。


## 4.5 第二次运行：扩边界后的两处重钉（2026-11-27）

lead 追加了 `crates/app-api/src/materialise.rs` 与 `tests/population/baseline.json` 两个文件的写权，并纠正了我第一次报告里的一处事实错误。

### 4.5.1 `app-api` 哈希常量——已重钉，已转绿

- 改：`crates/app-api/src/materialise.rs:1090` 的 `REALISTIC_EARTH_SEED_ONE_STATE_HASH` 由 `cd47a486…` 改为 `a4faaafb2cb616e2bdb575b6cd9d9481554668a6d695e5e1431f8cffa26d7a12`。
- 改：该常量上方的「材料化哈希变更史」追加一条 R2 说明，讲清**这次不是布局变化而是内容摘要变化**——`provenance` 不进 `WorldState`（`SchemaVersion` 仍是 22），但 `world_id = blake3(postcard(WorldOutput))` 的前 16 字节，生成物字节一变它就变。
- 实测：`cargo test -p app-api` → **exit 0**（此前 305 passed / 1 failed）。

### 4.5.2 `tests/population/baseline.json`——六臂重钉，带宽一条未动

**根因（与 lead 的判断一致，我实测复核过）**：世界布局本身变了。基线里 `oceanic site 1/2` 有 9,366 / 9,359 g 谷，实测里**这两个地点不存在了**，换成了 `mediterranean site 1/2`。这是气候层（L3）从根种子改用 `layer_seeds.planet` 之后的预期结果——气候属于行星，与 `geology` 记录的「L2 与 L1 行星共用同一个 RNG 元组」是同一条设计。

**怎么改的**：只改基线值（`alive`/`births`/`deaths`/`locations`/`tick`/`state_hash`/`deaths_by_location`/`grain_by_location`/`transport`），`tolerance` 块逐字节未动——已用 `JSON.stringify` 前后比对确认 `tolerance unchanged: true`。`reason` 追加一段，讲清三件事：为什么布局变了（气候层换种子）、为什么六臂读数全动（世界换了，人口动态跟着换）、为什么带宽没动（带宽守的是相对断言，不是绝对像素）。

**实测六臂（`cargo run -p worldctl --bin census -- --seed 1 --beings 1000 --ticks 1000`，`realistic_earth`）**：

| 臂 | alive | births | deaths | identity | state_hash 前 8 位 |
|---|---|---|---|---|---|
| trade_off | 691 → **719** | 20 → **24** | 329 → **305** | `1000 + 24 - 305 = 719` ✓ | 8bfd1d8f → ef1697d0 |
| trade_on | 929 → **923** | 65 → 65 | 136 → **142** | `1000 + 65 - 142 = 923` ✓ | 89dcdee7 → 8671e528 |
| movement_on | 932 → **931** | 65 → 65 | 133 → **134** | `1000 + 65 - 134 = 931` ✓ | 0cb48067 → 1930716f |
| world_live | 980 → **1005** | 12 → **18** | 32 → **13** | `1000 + 18 - 13 = 1005` ✓ | 7edc7b84 → e13cd1d4 |
| forage_only | 976 → **1005** | 36 → 36 | 60 → **31** | `1000 + 36 - 31 = 1005` ✓ | 81b2d55a → 441e8de6 |
| nature_live | 913 → **954** | 65 → 65 | 152 → **111** | `1000 + 65 - 111 = 954` ✓ | e6cd0a77 → a091938a |

六臂恒等式 `1000 + births − deaths = alive` **逐条成立**；同一臂两跑哈希逐位相同（`two_runs_of_the_same_seed_are_bit_identical` 这次是绿的）。

**漂移处数（两种口径都给，避免对不上）**：

| 口径 | 数值 |
|---|---|
| 重钉前 `just test-population` 报红的判定行 | **88**（trade_off 17 / trade_on 15 / movement_on 11 / world_live 11 / forage_only 9 / nature_live 25） |
| 相比旧基线改动的基线叶子值 | **191**（另新增 21 个地点键、消失 4 个地点键） |

lead 提到的「76 处」与这两个数都不同口径；我按上面两种分别给出实测值，不再猜它是怎么数的。

### 4.5.3 三条相对断言——全部仍然成立（实测）

| 断言 | 实测 | 下限 / 上限 | 结论 |
|---|---|---|---|
| 贸易仍救冷区（`trade_off` 冷区死亡 vs `trade_on` 冷区死亡） | 294 → 131，削减 **55.4%** | ≥ 10% | **pass**（比基线时代的 38.8% 还强） |
| 贸易收益仍在（`trade_on.alive − trade_off.alive`） | 923 − 719 = **+204** | ≥ 30 | **pass** |
| `world_live` 聚落占比仍远低于 99% | 最大聚落 **8.06%** | ≤ 20% | **pass**（与基线时代同值） |
| （附带）tundra 单点削减 | 94 → 64，**31.9%** | ≥ 0% | pass |

### 4.5.4 一处**带宽前提变了**、按纪律没有就地放宽——**待裁决**

重钉基线值之后，`just test-population` 仍是 **exit 101**，但红的原因只剩一类、共 **8 处**：

```text
outside_frontier_absolute = 2，而实测：
  trade_off    tropical_savanna site 1 = 4, site 2 = 4
  trade_on     tropical_savanna site 1 = 4, site 2 = 4
  movement_on  tropical_savanna site 1 = 4, site 2 = 4
  nature_live  tropical_savanna site 1 = 3, site 2 = 3
```

这条带宽**不能靠更新基线值消掉**——它不是「基线值漂了」，而是 `outside_frontier_absolute` 这个**绝对容差的前提变了**：那条 2 是 JOB-0097 按「冷区以外的地点从来不死人」那个世界定的形状检查，而新布局让 `tropical_savanna` 成了真的会饿死人的地方。要让它绿，只能把 `outside_frontier_absolute` 从 2 抬到 4，**那正是 brief 明令禁止的「为了让漂移落进带内而放宽 `allowed`」**，所以我没有改。

留给 lead 裁决的三个方向（我不替产品决策）：(a) 承认「冷区以外零死亡」这个形状已经不属于这一代世界，把该带宽重定为按站点占比而不是绝对值；(b) 保留 2，把萨瓦纳的死亡当成新的 famine geography 去 `world-sim` 查根因；(c) 扩大到 4 并在 `outside_frontier_reason` 里写明「萨瓦纳现在是会死人的地方」。

## 5. 剩余风险


1. **旧世界不可读、不迁移。** `GeneratorVersion` 2 → 3 之后，任何 v2 的 `WorldOutput` / manifest 都会被 `require_current` 拒绝。本批**不写 migrator**（设计文档 §2.4 明确不做），用户要打开旧世界必须用旧 build。
2. **`tests/population/baseline.json` 现在是红的**（§4.2），且不在 `just verify` 内，容易在下一次收口时被忽略。
3. **`app-api` 的白盒断言现在是红的**（§4.1），需要在下一批把常量重钉，否则 `cargo test -p app-api` 一直红。
4. **`provenance` 不进快照**：出 R2 之后快照里仍然查不到出处，要等 R5 的参数包冻结（设计文档 §3.4）。
5. **S1/S2/S6 只有指纹没有内容**：溯源段会如实记下这三层的种子，但它们没有对应的世界内容，审计者不应把「链上有这一层」误读成「这一层有实现」。
6. **`randomness_seed` 仍记根种子**（`meta.rs:239`，本批按要求不改）。这与「七层各用层种子」并存，是刻意的：它记录的是世界的根，不是随机流开关。如果将来有人把它当层种子读，会得到不同的派生链——这一点已写进代码注释。