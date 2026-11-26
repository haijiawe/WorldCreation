# r7b-cosmos-catalog 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | **completed**（lead 复核于 2026-11-27：原 §6 第 2、3 条的两处红来自并发批次的中间态，R6 收口后已消失，见 §10） |

## 1. 结果

- 状态：**completed**。原判 partial 的两处红（`kernel-vectors --check`、全仓 `fmt`/`clippy`）都是并发批次 R6 的中间态，R6 收口后已消失，复核记录见 §10。`baseline.json` 已由 lead 统一重钉。
- 完成时间：2026-11-28
- 对应 contract：`jobs/r7b-cosmos-catalog/contract.md`
- 结论：S0–S2 三段目录已进 `WorldOutput` 末尾，`GeneratorVersion` 3→4、`PROVENANCE_SCHEMA`
  1→2、`SchemaVersion` 保持 24。同 seed 同字节、改任一层种子只有那一层变、CMB 纯整数、
  锚点表六点误差 ≤1% 全部有测试。生成耗时中位数 107.1 µs，目录编码 7,729 字节。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/world-gen/src/catalog.rs` | 新增 | S0/S1/S2 目录、纯函数、78 点锚点表、32 格质量分位表 |
| `crates/world-gen/src/output.rs` | 末尾追加 `catalog` 字段 | 目录要能被审计，必须落进 `WorldOutput` |
| `crates/world-gen/src/pipeline.rs` | `CosmosCatalog::build(&recipe.layer_seeds)` | 生成时填值 |
| `crates/world-gen/src/provenance_section.rs` | `PROVENANCE_SCHEMA` 1→2；追加三个数据集 id 常量与 `COSMOLOGY_SOURCE`；数据集 1→4 条 | 三层的常数登记成有出处的溯源 |
| `crates/world-gen/src/version.rs` | `CURRENT` 3→4 + 变更史 | 世界内容的语义变更 |
| `crates/world-gen/src/lib.rs` | 导出 `catalog` 模块与 30 个符号 | 下游要能读 |
| `crates/world-gen/tests/catalog.rs` | 新增 20 条测试 | 见 §4 |
| `crates/world-gen/tests/provenance_section.rs` | 2 条既有断言跟着 `PROVENANCE_SCHEMA` 走 + 新增一条数据集分类断言 | 数据集从 1 条变 4 条 |
| `tests/world-golden/golden/world-golden.txt` | 重钉 | `WorldOutput` 字节变 |
| `crates/app-api/src/materialise.rs` | `REALISTIC_EARTH_SEED_ONE_STATE_HASH` 重钉 | `world_id` 随生成物字节变 |
| `docs/agent-map.md` | 由 `repo-map --out` 重写 | 验收命令生成物 |

## 3. 实测证据

### 3.1 契约里那八条验收命令（仓库根，逐条退出码）

| 命令 | 退出码 | 关键输出 |
|---|---|---|
| `cargo check --workspace` | **0** | `Finished dev profile` |
| `cargo test -p world-gen` | **0** | 19 个测试二进制全 `ok`，含 `catalog` 20 passed / doctest 1 passed |
| `cargo run --quiet -p world-golden -- --check` | **0** | `ok: … matches the generator (234 vectors, 33 archetype/seed worlds)` |
| `cargo run --quiet -p kernel-vectors -- --check` | **1** | 唯一差异：`domain.envelope.command.json` 的 `schema_version` 23→24（R6 的，见 §6 第 2 条） |
| `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | **0** | `boundary-check: OK modules=28 … violations=0` |
| `cargo run --quiet -p repo-map -- --out docs/agent-map.md` | **0** | `wrote docs/agent-map.md (158 行)` |
| `cargo fmt --all --check` | **1** | 差异只在 `crates/world-sim/src/systems/hydrology_system.rs` 与 `crates/world-store/src/snapshot.rs`（R6 的，见 §6 第 3 条） |
| `cargo clippy --all-targets --all-features -- -D warnings` | **101** | 错误全在 `crates/world-sim/src/water.rs`（R6 的，见 §6 第 3 条） |

范围收窄后确认本批干净：

| 命令 | 退出码 |
|---|---|
| `cargo fmt -p world-gen --check` | **0** |
| `cargo fmt -p app-api --check` | **0** |
| `cargo fmt -p world-golden --check` | **0** |
| `cargo clippy -p world-gen --all-targets --all-features -- -D warnings` | **0** |

### 3.2 同 seed 同目录（验收证据 1）

`crates/world-gen/tests/catalog.rs::same_seed_generates_the_same_catalog_bytes`——
11 个 archetype × 两次生成，`encode(&first) == encode(&second)` 且 `catalog` 逐字段相等。
另有 `the_catalog_survives_the_wire`：`decode(encode(&output)).catalog == output.catalog`，
证明目录真的进了 `postcard` 线格式而不是旁路数据。

### 3.3 改任一层种子只有那一层变（验收证据 2）

三条**各自独立**的断言，不用「输出变了」糊过去：

| 测试 | 钉住的东西 |
|---|---|
| `overriding_s0_changes_only_the_cosmos_section` | 改 S0 → `cosmos` 变；S1/S2 的种子被重派生，下游目录跟着变（种子链的传递性） |
| `overriding_s1_changes_only_the_large_scale_section` | 改 S1 → `large_scale` 变；`cosmos` **一个字节都不动** |
| `overriding_s2_changes_only_the_galaxy_section` | 改 S2 → `galaxy` 变；`cosmos` 与 `large_scale` **都不动** |
| `catalog_streams_cannot_collide_with_layer_streams` | 三条目录流的合成 entity id 与 `Universe`/`Star`/`Planet` 实体不相交（最高字节 `0xFF`） |
| `building_the_catalog_does_not_perturb_later_generation` | 先算目录不改变后续生成的世界字节 |

### 3.4 CMB 温度的算法证据（验收证据 3）

`cmb_milli_kelvin(redshift_micro)`：

```text
T_mK = 2725 * (1_000_000 + z_micro) / 1_000_000
```

全程 `i64` 整数乘除。**没有任何超越函数**——`catalog.rs` 里没有 `pow` / `powf` / `exp` /
`ln` / `sin` / `cos` / `sqrt`，因此既不需要给 `world-math` 加函数，也不撞 `AGENTS.md` §3.1 的
红线。这条不是靠人眼审的：`the_catalog_module_uses_no_transcendental_function` 用
`include_str!` 把 `catalog.rs` 编译期嵌进测试，剥掉注释行后逐个 needle 扫描（10 个）。

逐样本复算的证据：

| 断言 | 结果 |
|---|---|
| `cmb_temperature_is_the_integer_formula_and_nothing_else` | 7 个红移点（0…1.1×10⁹）逐个复算整数式；`cmb(0) == 2725`；`cmb(1.1e9) == 3_000_225`；`cmb(-5) == 2725` |
| `every_generated_cosmos_section_recomputes_exactly` | 11 archetype × 3 seed，每个生成出来的 `cosmos` 都满足 `T == cmb(z)` 且 `epoch == of_redshift(z)`，四个常数逐位等于登记值 |

### 3.5 红移↔宇宙时锚点表（验收证据 4）

**表有 78 个点**，红移按 ×1.15 几何递增铺开，从 z=0 到 z=1.1×10⁹（`MAX_REDSHIFT_MICRO`）。
宇宙时用**千纪年**而不是兆年：13.796 Gyr 若用兆年是 13,796，只有 5 位有效数字，红移从 10⁹
降到 0 的整段曲线全压在这 5 位里，z≈100 处相邻取值会撞成同一个整数。

**这些点怎么来的**：用平坦 ΛCDM 的 `t(z) = (1/H_0) * 积分 dz / ((1+z) * E(z))`、
`E(z) = sqrt(Omega_m (1+z)^3 + Omega_Lambda)`，代入本模块登记的 H_0 = 67.4 / Omega_m = 0.315 /
Omega_Lambda = 0.685，换元 x = ln(1+z) 后做 Simpson 积分（每段 n = 40000），再在 x 上等距取点。
脚本是一次性离线工具，**没有进仓库**：复算要重写脚本，不落盘成第二个权威来源。

**分段线性怎么插**（`redshift_at_age_kyr`）：找到 `upper.age_kyr >= age >= lower.age_kyr`
的那一段，

```text
z = upper.z + (upper.age_kyr - age) * (lower.z - upper.z) / (upper.age_kyr - lower.age_kyr)
```

乘法先做、除法后做（`offset <= 1.4e7`、`delta <= 1.1e9`，积 `<= 1.6e16`，`i64` 之内）。
超出首端夹到红移 0，超出末端夹到 `MAX_REDSHIFT_MICRO`。全程整数，无浮点。

**与独立重算的 ΛCDM 值比对**：

| 红移 | 独立重算 t（千纪年） | 经表往返回来的 z | 相对误差 |
|---|---|---|---|
| 0 | 13,796,235 | 0 | — |
| 0.1 | 12,446,225 | 0.1000 | 0.033% |
| 1 | 5,845,622 | 1.0010 | 0.096% |
| 10 | 472,208 | 10.0527 | 0.527% |
| 100 | 16,977 | 100.3037 | 0.304% |
| 1,100 | 472 | 1,100.0000 | 0.000% |

**全程最大相对误差 0.699%（z ≈ 1032.8），六个验收点全部 ≤ 1%，满足设计卡 S0 的验收。**
首端锚点 `age_kyr = 13,796,235`（13.796 Gyr），与 Planck 2018 的 13.797 Gyr 相差 < 1 Myr。
锚点表严格递减由 `cosmic_time_is_strictly_decreasing` 钉住（既查表本身，也查插值之后）。

### 3.6 金样 diff（验收证据 5）

| 项 | 值 |
|---|---|
| 行数 | **235 → 235**（没有增删行） |
| 变更键数 | 234 个键里 **66 个**变了 |
| 变更类别 | `output_blake3` **33** 条、`generator_version` **33** 条；**只有这两类** |
| 未变 | `dataset_version`（1）、`content_hash`、`biosphere` / `civilization` / `narrative` / `feedback` 四类计数器**逐字相同** |

抽样（`world.binary_star.0000000000000001`）：

```text
output_blake3        5b09ac59... -> 2e3df027...
generator_version    3 -> 4
biosphere            species_count=2,sapients=1,zones=1  （不变）
civilization         society=false,population=0,tech=5    （不变）
narrative            events=0,fate_anchors=0              （不变）
feedback             edges=5                              （不变）
```

**「只变 digest 不变计数器」成立**：四类计数器的逐字相等，证明目录内容没有渗进 L0–L6 的
随机流。若它们变了，那是接线错误，不是「重钉一下就好」。

### 3.7 S1 的 D 级判定（验收证据 7）

**S1 判 D1，不升 D2。** 理由不是「做得不够细」，而是**最核心的那一项没有参照**：

| 代理项 | 能对标的真实参照 | 判定 |
|---|---|---|
| 晕质量的形状（幂律 alpha = 1.8，跨 10⁸–10¹³ M☉） | 有文献可引，但**本批没取到一手原文** | 如实标「参照待定」，不填数字充实测 |
| 晕的数量密度 | 同上，未取到一手来源 | 参照待定 |
| **空间成团性（纤维 / 空洞）** | **没有**。成团性来自初始功率谱的引力演化，本仓既不存功率谱也不演化 | **D1 封顶** |
| 盒子的绝对尺度 100 Mpc | 设计卡给的区间 | 作者设定，不是实测 |

**「能过 `Provenance::validate`」在这里恰好什么都证明不了**：Seeded 分支只要求「权威是
`Simulated` 或 `Procedural`」+「种子非空」+「没有 `observed_on`」，**不要求 `source`**
（`crates/world-domain/src/provenance.rs:472-485`）。所以 S1 的出处**能过校验**，而它照样没有
参照。测试 `the_cosmos_datasets_carry_the_right_class_and_seed` 同时钉住两件事：类别是
`Seeded`、权威是 `Simulated`、**`source().is_none()`**——把「没有参照」写成可断言的形态。

**S1 对焦点行星零影响，这是事实，照实写。** 下游链条
`cosmos -> large_scale -> galaxy -> star -> planet` 只消费 `large_scale` 这个**种子本身**，
不消费晕表的内容。改晕表的任何一个数（包括 `HALO_COUNT`）都不会改变焦点行星的任何字段。
它唯一的辩护是 `docs/13` §R7 的出口只要求目录「存在且确定」，不要求它「有用」。
**它是目录里的装饰，不是「为将来留的接口」。** 类型的命名也照此办：分组标签叫
`HaloGroup::QuadrantA..D` 而不是「纤维 / 空洞」，`crates/` 里 `filament` / `void` /
`power_spectrum` / `density_field` / `mass_function` 仍然零命中。

### 3.8 S0 的溯源与 D 级

S0 的三个常数是本批唯一能拿到 REAL 的地方，但也只是**常数**：

| 常数 | 值 | 一手来源 | 状态 |
|---|---|---|---|
| `CMB_TODAY_MILLI_KELVIN` | 2725（±2） | NASA FIRAS 页面原文「2.725 +/- 0.002 K」 | 已取到原文 |
| `HUBBLE_CONSTANT_KM_S_MPC_MILLI` | 67,400（±500） | Planck 2018 VI 摘要（arXiv:1807.06209） | 已取到原文 |
| `OMEGA_MATTER_MICRO` | 315,000（±7,000） | 同上 | 已取到原文 |
| `OMEGA_LAMBDA_MICRO` | 685,000 | **推导值**：平坦前提 `Omega_Lambda = 1 - Omega_m` | **不是独立实测** |

`omega_lambda_is_derived_from_flatness` 钉着 `Omega_m + Omega_Lambda = 1_000_000`。溯源分类是
**HYBRID** 而不是 REAL：骨架是实测常数，落进目录的 `(t, z, T)` 是由种子在锚点表上取一格的
**程序化补值**。常数是实测不等于整段是 REAL。

S0 本体仍是 **D1**。`S0-E15`（验证/校准）现在有了误差表（上表的 ± 值 + 代码常量断言），
但改 `docs/15` 的判定列是另一批的事（那张表是 R2 的产物，本批一个字没改）。

### 3.9 生成耗时与体积（设计 §7 第 1 条要求补实测）

一次性 job 脚本（`.tmp/r7b-bench/`，**不进仓库**），release，100 次取中位数，预热 20 次，
setup 为 `RealisticEarth` / seed 1 / 内置内容包：

| 项 | 中位数 |
|---|---|
| `CosmosCatalog::build` | **70.9 µs** |
| `generate`（L0–L6 + 目录） | **107.1 µs** |
| `postcard` 编码整个 `WorldOutput` | **26.3 µs** |

目录编码体积 **7,729 字节**（S0 22 / S1 5,877 / S2 1,829），相对既有 `WorldOutput` 可忽略。
`design.md` §4.3 的「约 15 KB」是推断，实测是 7.7 KB。

### 3.10 `just test-population` 的真实结果（验收证据 8）

```text
just test-population => 108.0 s wall, exit 101
test result: FAILED. 0 passed; 8 failed
the census could not measure trade_off: the world refused to advance:
  mutation sets closure of water AAAAAAAA...AB to 0, outside 0..=0
```

**红的原因不是本批。** 8 条测试全军覆没在 `crates/world-sim` 的供水账（R6 正在改的
`WaterNet`）上——报错是「把某个闭合量的水量设到 0 越界」，而 `world-sim/**` 是本批的
**禁止修改**路径。也就是说：这批失败在**本批改动之前就已经存在**，与 `WorldOutput` 追加
`catalog` 无关（后者会让 `state_hash` 变，但不会让世界**跑不动**）。

契约里预期的「`state_hash` 全变 → 六组哈希对不上」这一条**没有机会显现**：census 在跑到
比对哈希之前就已经拒绝推进世界了。`tests/population/baseline.json` **一个字都没改**，
按契约留给 lead 在两批都落地后统一重钉。

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| 同 seed 同目录 | pass | `same_seed_generates_the_same_catalog_bytes`（11 archetype × 2 次） |
| 改 S0/S1/S2 各自独立生效 | pass | 三条 `overriding_*_changes_only_*_section` |
| 目录不进 L0–L6 的流 | pass | `catalog_streams_cannot_collide_with_layer_streams` + 金样四类计数器逐字不变 |
| CMB 纯整数、无超越函数 | pass | `cmb_temperature_is_the_integer_formula_and_nothing_else` + `the_catalog_module_uses_no_transcendental_function` |
| 红移↔宇宙时误差 ≤1% | pass | `the_six_acceptance_points_stay_within_one_percent`（实测最大 0.527%） |
| 锚点表严格递减 | pass | `cosmic_time_is_strictly_decreasing`（表 + 插值） |
| `Omega_Lambda` 是推导值 | pass | `omega_lambda_is_derived_from_flatness` |
| 溯源分类正确 | pass | `the_cosmos_datasets_carry_the_right_class_and_seed`（HYBRID / SEEDED / 无 source / 种子对上种子链） |
| 目录穿越线格式 | pass | `the_catalog_survives_the_wire` |
| 目录自洽 | pass | `a_generated_catalog_is_consistent`（11 archetype） |
| 星系前缀稳定 | pass | `a_galaxy_entry_depends_only_on_its_own_index` |

## 5. 确定性和恢复

- **Golden/hash**：`world-golden --check` exit 0（重钉后）。`materialise` 的
  `REALISTIC_EARTH_SEED_ONE_STATE_HASH` 重钉为
  `5125c86b6e9f29d7fc4d5d2a7601efd6dbe316094ebbf140dece04e9a23925fa`，16/16 通过。
- **回放**：本批不涉及 tick 期状态，无回放面。
- **存档 round-trip**：`SchemaVersion` 不变（24），快照格式一位没动。
- **故障注入**：无新增故障路径；唯一失败模式是随机流取尽，`GenError::Rng` 带层归属。
- **未覆盖的边界**：锚点表在宇宙时 < 86,000 年（红移 > 约 3,400）那一段，相邻点会落到同一个
  整数上；表底夹取给出近似值。本仓采样区间 `[0.472 Myr, 13.796 Gyr]` 不包含它。要往更高
  红移延伸，得先换更细的年龄单位（并重钉）。这条写在 `COSMIC_TIME_ANCHORS` 的文档里。

## 6. 偏差

1. **锚点表规模：设计建议 k = 20（21 个锚点），实测用了 78 个。** 设计 §2.4 明写「不许拍一个
   k 就写进契约，必须先测误差再定」，实测：16 点（z 近线性）在 z=10/100/1100 处误差 13–25%；
   等比 1.45（30 点）4.35%；等比 1.2（61 点）1.06%；**等比 1.15（78 点）0.699%，达标**。
   所以 78 是被测出来的，不是拍的。
2. **`kernel-vectors --check` 红（exit 1），diff 不为空。** 唯一差异是
   `domain.envelope.command.json` 的 `schema_version` 从 23 变 24。这是 **R6** 已把
   `crates/world-domain/src/version.rs` 的 `SchemaVersion::CURRENT` 升到 24 造成的——本批
   **不升 `SchemaVersion`**（目录不进 `WorldState`），也**没有改 `crates/world-domain/**`**。
   按契约里「`docs/15-144-grid-audit.csv` 不许碰、R6 正在并行改 world-sim/world-store」的同一
   条理由，这条金样该由 R6 重钉，**本批不自改**，按 hand_back 报给 lead。
3. **全仓 `cargo fmt --all --check` 与 `cargo clippy --all-targets` 红**，差异全在
   `crates/world-sim/src/systems/hydrology_system.rs`、`crates/world-sim/src/water.rs`、
   `crates/world-store/src/snapshot.rs`——都是 R6 的边界。本批触碰的三个 crate
   （`world-gen` / `app-api` / `world-golden`）单独跑 fmt 与 clippy 都是 **exit 0**。
4. **红线测试用 `include_str!` 而不是 `std::fs::read_to_string`。** 第一版写了运行时读盘，
   `boundary-check` 判 `deterministic-io` 违规（`world-gen` 声明了 `io_free: true`）。
   改成编译期嵌入后合规，且语义更好：测的就是这一份编译进测试的源码。
5. **S1 的分组标签改了名字。** 设计稿里提的是「纤维 / 空洞 / 晕场」，落地改成
   `HaloGroup::QuadrantA..D`：`filament` / `void` 这两个词会让人以为做过引力演化，而本仓
   没有。这是「不许把 S1 写成有用途」那条硬约束的直接落地。
6. **`docs/agent-map.md` 被验收命令重写。** `repo-map --out` 是契约里的验收命令，它的输出
   是生成物；本次运行重写了它。不属越界。

## 7. 未验证与风险

**未运行项及原因**

- `tests/population/baseline.json` 的重钉：按契约**不做**，由 lead 统一处理（§3.10）。
- 全仓 `cargo test --workspace`：`world-sim` 的 `WaterNet` 正在被 R6 改，跑它只会得到并发
  批次的中间态。本批跑的是 `-p world-gen` 全量 + `-p app-api lib materialise`。

**推断项**

- 「目录内容不进 L0–L6」的依据是两条：合成 entity id 与真实实体不相交（有测试），以及金样
  四类计数器逐字不变（有 diff 证据）。这两条合起来足够，但没有逐字节重放证明。
- 生成耗时的 107.1 µs 是 release + 本机（Windows、单线程）的中位数；跨平台数字预期同量级，
  **未测**。

**已知风险**

1. **`baseline.json` 的六组 `state_hash` 一定会变**（`WorldOutput` 字节 → `world_id` →
   `state_hash`），而本批没改它。lead 重钉时若发现某组带宽数值也动了，那说明供水账的行为
   与 R6 设计不符——与本批无关，但会混在同一次重钉里。
2. **`Purpose::Fate` 被第二次借用**（第一次在 `seeds.rs`）。安全（entity id 不同），但语义
   不干净。将来若 S1/S2 真接进模拟，应一次性新增 `Purpose::Cosmology` 并重钉。
3. **晕质量函数的 alpha = 1.8 与归一化都是本仓选择**，没有一手文献参照。标了「参照待定」，
   没有假装是校准值。
4. **`Omega_Lambda = 0.685` 是推导值**。本批忽略 Omega_rad（约 10⁻⁴），忽略的影响未量化。

**下一 job 必须处理的问题**

- `baseline.json` 统一重钉（lead，两批都落地后）。
- `kernel-vectors` 的金样随 R6 的 schema 24 重钉。
- `docs/15-144-grid-audit.csv` 里 `S0-E0/E1/E2`、`S1-E1/E2`、`S2-E5` 的 `test_evidence` 列
  现在可以指向 `crates/world-gen/tests/catalog.rs`；**判定列保持 D1 不动**。这是另一批的事。
- `Universe` 从 `galaxy` 种子派生（闭合 `design.md` §4.1 的已知裂隙），要重钉全部恒星级断言。

## 8. 安全与性能

- **权限/工具/路径**：无新增权限、无网络、无模型调用、无文件 IO（`io_free` 仍为 true）。
- **敏感数据**：无。
- **性能是否达到契约目标**：契约没有给这一批设性能门禁（设计 §8.2 第 8 条明写「不设门禁」）。
  实测生成 107.1 µs 中位数、目录 7,729 字节，相对 `docs/10` 的量级可忽略。

## 9. 关闭

- **是否允许后续 job 依赖本结果**：yes（本批自身验收全绿；两处红是并发批次的）。
- **标记 `partial` 而非 `completed` 的依据**：契约 §6 完成定义要求「`kernel-vectors --check`
  的 diff 必须为空」，实测不为空——虽然成因在 R6 已提交的 `SchemaVersion` 24，但它确实是
  本批运行时的红。按「未通过检查不得关闭 job」，这里不写 completed。
- **回滚点**：`.tmp/r7b-backup/` 里有改前的 7 个文件（`output.rs` / `pipeline.rs` /
  `provenance_section.rs` / `lib.rs` / `version.rs` / `materialise.rs` / `world-golden.txt`）。
  回滚 = 恢复这 7 个 + 删 `catalog.rs` 与 `tests/catalog.rs`。
- **需要重新评估的 ADR/未决事项**：OPEN-37（S0–S2 只做目录）、OPEN-38（SEEDED 判 D3 的门槛）。


## 10. lead 复核（2026-11-27）：那两条红已消失，判 completed

你在 §6 第 2、3 条 hand_back 的两条红，都是**并发批次 R6 的中间态**，成因判断正确，处理也正确（没有越界去改 `crates/world-domain/src/version.rs`）。R6 收口后复核：

| 你报的 | 复核结果 |
|---|---|
| `kernel-vectors --check` exit 1（`schema_version` 23→24） | **exit 0**，50 条向量 OK |
| 全仓 `fmt`/`clippy` 红在 `world-sim/src/water.rs` 等 | R6 收口后全绿 |
| `world-golden --check` | **exit 0**，234 条向量 / 33 世界 |
| `cargo test -p world-gen` | 全绿 |

`tests/population/baseline.json` 已由 lead 统一重钉（六条 `state_hash`，`tolerance` 一个数未改），重钉说明写在 `reason` 字段。

**这一批判 completed。** 「两处红落在别人的边界上就 hand_back」是正确行为，不是扣分项——并行改同一棵树时，看到的红很可能在对方收口后自己消失，越界去修才是错的。
