# R7b 设计分析：S0–S2 宇宙背景 / 大尺度结构 / 星系目录

> 状态：**只读分析产物**，不含实现代码、不改任何 crate / 测试 / 文档。
> 依据：`docs/13-world-engine-core-rewrite.md` §7 R7（337–342 行）、`docs/14-execution-spec-v2.md` §6 R7（254–257 行）、`docs/09-open-decisions.md` OPEN-37（304 行）/ OPEN-38（305 行）、设计包 `docs/design/world-engine-20261124/世界引擎-设计卡片.md` S0–S2（7–45 行）。
> 已定口径（用户拍过板，本文不推翻）：**目录 + 统计代理，不做全 N 体；S0 只给年龄/红移/CMB 温度**（OPEN-37）。
> 唯一写过的文件：本文件。
>
> **引用约定**：行号引用第一次出现时写全路径（如 `crates/world-gen/src/seeds.rs:310`），同一文件再次引用时省略目录、只写 `seeds.rs:315`。所有行号都是 2026-11-27 在 R5a 并发改动的工作区上实测的；R5a 正在改 `crates/world-domain/src/version.rs` 与 `crates/world-store/src/snapshot.rs`，这两处会漂（见 §7 第 5 条）。

## 0. 一页结论

1. **S0 的三样输出不需要任何超越函数。** CMB 温度 T = T₀(1+z) 是纯乘法；把 T₀ 存成毫开（2725 mK），整个计算是 `i64` 整数乘加。`AGENTS.md` §3.1 的红线不构成障碍，也不用给 `world-math` 加新函数。红移↔宇宙时那一对才是真问题，答案是**冻结一张锚点表 + 分段线性插值**，仍然只用整数。

2. **S0–S2 都不该进 `WorldState`，因此 R7b 不需要升 `SchemaVersion`。** 它们是生成期产物、是种子与常数的纯函数、没有任何逐 tick 消费者。该进 `WorldOutput`，不该进快照。这样「三次升版」问题自动消失，本次重写只剩 R5a 与 R6 两次。

3. **代价不在算力，在哈希。** 只要往 `WorldOutput` 里追加任何东西，`world_id` 就变（`docs/13:266`：`world_id` = `blake3(postcard(WorldOutput))` 前 16 字节），`state_hash` 跟着变（`crates/world-sim/src/projection.rs:163`），于是 `tests/world-golden/golden/world-golden.txt` 的 33 条 digest 与 `tests/population/baseline.json` 六组哈希全要重钉（`docs/13:262-272`）。**这是 R7b 唯一的真实代价，而且它使 R7b 必须排在 R5a 之后、不能与 R5a 并行。**

4. **S1 的统计代理找不到能对标的真实参照，只能判 D1。** 质量函数的**形状**有文献可引，但空间成团性（纤维/空洞）没有引力演化就没有参照可言。按 `AGENTS.md` §3.1「SEEDED 必须写清相对哪个真实参照校准」，S1 的目录只能如实标「SEEDED / Simulated / 相对参照：无」，不升 D2。

5. **S1 对焦点行星零影响，它是目录里的装饰——但这个装饰是必需的。** 必需不是因为它有用，而是因为种子链要从它穿过去（`seeds.rs:334-336`）；有用性为零这件事应当在设计里直说，而不是用「为将来留接口」含混过去。

## 1. 现状盘点：本仓现在到哪了

### 1.1 种子层已经通了，缺的是内容

R2 收口后的事实（`jobs/r2-seed-chain/verification.md`、`docs/13:205`）：

| 层 | 常量 | 值 | 派生函数 | 内容消费方 |
|---|---|---|---|---|
| S0 | `COSMOS_LEVEL` | 3 | `derive_cosmos_seed(root)`（`seeds.rs:122-126`） | L0 用它开流（`layers/meta.rs:192-197`），但 L0 产的是「元物理通则」，不是宇宙学 |
| S1 | `LARGE_SCALE_LEVEL` | 4 | `derive_large_scale_seed(cosmos, i)`（`seeds.rs:128-132`） | **无**（`seeds.rs:315` 原文「本批只有目录与指纹，无内容消费方」） |
| S2 | `GALAXY_LEVEL` | 5 | `derive_galaxy_seed(large_scale, i)`（`seeds.rs:134-138`） | 只作 S3 的父种子：`derive_star_seed(galaxy, 0)`（`seeds.rs:336`） |

`LayerSeeds` 有 `cosmos` / `large_scale` / `galaxy` 三个字段（`seeds.rs:310-327`），`from_root` 一次算完整条链（`seeds.rs:329-350`），`with_level_override` 能改任一层并重新派生下游（`seeds.rs:375-420`）。**所以「改任一层 seed，下游必变」这条出口在 S0–S2 上已经成立且有测试**（`crates/world-gen/tests/provenance_section.rs`，见 `docs/13:209`）。

**结论：种子链不缺东西。缺的是「拿到那个种子以后生成什么」。** R7b 要补的就是这个「生成什么」。

### 1.2 时间与单位基础：能表达 Gyr，但没有单位类型

- `crates/world-domain/src/time.rs:28` 是 `pub struct Tick(u64)`，注释写死「All time that crosses a boundary is a Tick」（`time.rs:3-4`）。**它是逻辑时间，不是物理时间轴。**
- `crates/world-domain/src/calendar.rs:1-21` 把 tick 投影成「本地日期 / 小时 / 年」——同样是投影，不是第二种真值。
- 本仓表达 Gyr 的既有做法是**裸数 + 名字里带单位**：`StarRecord.age_gyr_milli: u32`（`universe.rs:376`，「千分之一 Gyr」）、`Star.lifespan_gyr: Fixed`（`layers/celestial.rs:118`）。
- `crates/world-domain/src/units.rs` 的全部单位类型（127–188 行）：`Money`、`Grams`、`Meters`、`Micrometres`、`Millimetres`、`SquareMetres`、`Millilitres`、`Litres`、`CubicMetres`、`CentiCelsius`、`BasisPoints`。**没有 `Kelvin`，没有 `Gyr`，没有 `Mpc`，没有 `Redshift`。**

**全仓检索结论**：`Gyr` / `Mpc` / `redshift` / `parsec` 在 `crates/` **零命中**（大写形式）；小写 `gyr` 只出现在上面两个字段名里，且都是裸 `u32` / `Fixed`。

所以「能不能表达 Gyr 与红移」的答案是：**能表达（`u32` 毫 Gyr + `i64` 微红移就够），但本仓现在一个宇宙学量的单位类型都没有。** R7b 要么接受裸数 + 名字带单位（既有惯例），要么在 `world-domain` 加单位类型——后者要动 `world-domain`，而它是 `world-sim` / `world-store` 的公共依赖，R5a 正在动那两个 crate。**建议：本批用裸整数 + 名字带单位，与 `age_gyr_milli` 保持一致，不新增单位类型。**

### 1.3 设计格里 S0–S2 的 54 行是什么样

`docs/15-144-grid-audit.csv` 里 S0 / S1 / S2 各 18 行，共 54 行。逐行看过之后，与本批直接相关的是：

| 格 | 现判 | `code_evidence` 指向 | 判读 |
|---|---|---|---|
| S0-E0 时间 | D1 | `layers/meta.rs:42`、`world-domain/src/time.rs:28`、`seeds.rs:55` | 指的全是「`Spacetime` 结构体」和「`Tick` 类型」，**没有一处是宇宙年龄 / 红移** |
| S0-E1 空间 | D1 | `layers/meta.rs:55`（`Spacetime`）、`seeds.rs:55`、`provenance_section.rs:75` | 同上；设计卡要的「视界 46.5 Gly」「可观测球」零实现 |
| S0-E2 物质 / 能量 | D1 | `layers/meta.rs:69`（`Matter`）、`meta.rs:191` | 只有 `dark_matter_density`、`element_count` 这类元物理常数，**没有 Ω_m / Ω_Λ / 密度参数** |
| S0-E3 | **N/A** | none | 「宇宙背景没有行星、生命、社会」——这条不要动 |
| S1-E1 / E2 | D1 | `seeds.rs:57`、`seeds.rs:130`、`provenance_section.rs:89` | **`test_evidence` 列是空的**；代码证据只有派生函数本身，没有任何晕目录 |
| S2-E5 生态 / 演化 | D1 | **none** | `code_evidence` 为 `none` 的格——设计卡要求「金属丰度 / 辐射 → 宜居性分布 → 行星概率」 |
| S2-E13 / E15 | D2 / D1 | 共享证据 | `docs/13:224` 已说明：跨尺度通用能力共用一份全局证据 |

**这张表不改**（它是 R2 的产物）。但它给了 R7b 一个必须回答的问题：**这些格判 D1 的依据，目前没有一条真正指向「宇宙背景」这个尺度特有的量。** 补上 S0–S2 的目录，才有东西可指。

### 1.4 全仓零命中的东西

以下在 `crates/` 全部零命中（本次检索确认）：

- `power_spectrum` / `density_field` / `mass_function` / `halo` —— S1 的物理名词一个都没有。与 `docs/13:222` 的 B 类结论一致。
- `Gyr`（大写）/ `Mpc` / `redshift` / `parsec` —— 见 §1.2。
- `Instant` / `elapsed(` 在 `crates/world-gen/src` 内 —— **生成耗时从来没有被测过**。`tests/performance` 量的是 tick 算力，世界生成在计时循环之外（`docs/10:124` 原文「世界生成在计时循环之外」）。
- 任何插值 / 查表工具：`interp` / `lookup` / `quadrature` / `integral` 在 `crates/world-domain/src` 零命中。**红移↔时间没有现成工具可复用。**
## 2. S0 宇宙背景

### 2.1 输出字段（可执行的清单）

设计卡口径（`世界引擎-设计卡片.md:11`）：「宇宙时 13.8 Gyr → 宇宙纪 → 年龄/红移。输出：t、z、CMB 温度」。落到本仓，`WorldOutput` 里的 S0 段应当只有这些字段：

| 字段 | 类型建议 | 单位 | 值域 | 怎么来 |
|---|---|---|---|---|
| `age_myr` | `u32` | 兆年 | 0 … 13,800 | 由 `cosmos` 种子在锚点表上取一格 |
| `redshift_micro` | `i64` | 10⁻⁶ 红移 | 0 … ~1.1×10⁹ | 与 `age_myr` **同一次查表**得出，不单独算 |
| `cmb_milli_kelvin` | `i64` | 毫开 | 2,725 … ~3.0×10⁶ | `2725 × (1 + z)`，纯整数 |
| `epoch` | 闭集枚举 | — | 4 个宇宙纪 | 由 `age_myr` 分段 |
| `h0_kms_mpc_milli` | `u32` | 千分之一 km/s/Mpc | 67,400 | 常数，§2.6 |
| `omega_m_micro` | `u32` | 10⁻⁶ | 315,000 | 常数，§2.6 |
| `omega_lambda_micro` | `u32` | 10⁻⁶ | 685,000 | 常数，§2.6（平坦） |
| `t0_milli_kelvin` | `i32` | 毫开 | 2,725 | 常数，§2.6 |

四点说明：

- **「宇宙纪」不要自己编名字就完事。** 设计卡只说「宇宙纪」，没给闭集。建议照本仓 `Purpose` 对闭集的做法（`crates/world-rng/src/purpose.rs:8-21`：编号登记、编译期断言、已发布编号冻结）登记一个 4 值闭集：**辐射主导 / 物质主导 / 暗能量主导 / 结构形成后**。前三个是 ΛCDM 的物理分界（z_eq ≈ 3400、z_Λ ≈ 0.3），第四个是本仓为「有结构可看」加的表现分界——**加的那一个必须在文档里标成「本仓选择」，不能混进物理事实**。
- **精度选择要写进契约。** 毫 Gyr（`age_gyr_milli`，`universe.rs:376`）粒度是 10⁶ 年，而 CMB 在 z<0.01 区间只变约 0.03 K，毫 K 反而更细。两者不必一致，但都要显式写出来；`i64` 毫开在 z ≤ 1100 时最大约 3.0×10⁹，`i32` 也装得下，选 `i64` 是为了不给将来的 z 上限留隐患。
- **不要存 `f64`。** `Fixed` 是 Q20、值域 ±8.8×10¹²（`crates/world-gen/src/types.rs:35`），红移 10⁹ 量级贴着上限；且 `Fixed` 序列化成 `f64`（`types.rs:28-31`）。整数微红移没有这个问题。
- **`epoch` 用闭集、不用字符串。** 理由同 `provenance_section.rs:47-54` 的反面：那里用 `String` 是因为粒度天然开放；宇宙纪是封闭物理分界，用字符串只会让「非法值」在运行时才暴露。

### 2.2 `Tick` 表达不了 Gyr 与红移

`Tick` 是 `u64` 逻辑时间（`time.rs:28`），单位由 `WorldClock` 的 `seconds_per_tick`（`calendar.rs:459`）决定，而世界年长、日长都是**内容包给的配置**。宇宙年龄 1.38×10¹⁰ 年与「世界第几天」之间没有换算关系——**它们不是同一条时间轴，也不该被强行换算。**

判断：**宇宙时不要塞进 `Tick`，也不要另建第二种世界时钟。** 它属于 `WorldOutput` 的目录数据（一串常数 + 一次查表），不是模拟时间。这与 `calendar.rs:4-5` 的原则一致：「`Tick` 是一个世界唯一的权威时钟，读者看到的一切都是它的投影，永不成为第二个真值源」。

一个反面选项及否决理由：把宇宙年龄做成「第 0 tick 对应的绝对时刻」，让 `Tick` 从 13.8 Gyr 起算，这样任何时刻的宇宙年龄都能由 tick 反推。**否掉**：(a) 世界年长可被内容包改成 320 天，一改就与宇宙年龄脱钩；(b) `docs/10:84-98` 的 tick 预算按「每游戏小时」算，改原点会污染所有既有性能口径；(c) 收益只是「少存一个 u32」。

### 2.3 CMB 温度怎么算才不撞红线

**结论：完全不需要超越函数，红线不构成障碍。**

T = T₀(1 + z)，T₀ = 2.725 K。存成毫开并全程整数：

```text
T_mK = 2725 * (1_000_000 + z_micro) / 1_000_000
```

用 `checked_mul` / `checked_div`，`i64` 中间量在 z ≤ 1100 时约 3.0×10⁹，不会溢出。

`AGENTS.md` §3.1 那条红线的原文是「领域代码不得调用依赖平台 libm 的超越函数（`sin`/`cos`/`exp`/`ln`/`pow`）」。本式子里一个都没有。**因此：**

- 不需要给 `world-math` 加新函数（它的十二条表面是 `sin/cos/tan/asin/acos/atan/atan2/exp/ln/log10/powf/sqrt`，`crates/world-math/src/lib.rs:57`）。
- 不需要走 `world_math::powf`（虽然它可用）。
- 唯一要守的是 `world-math` 的量化边界规则（`lib.rs:31-33`）：**只在进权威状态那一步量化一次**。这里全程整数，连量化都不需要。

**反例警告**：如果谁把 T 写成 `T0 * (1.0 + z).powf(1.0)`，那是在调用点的裸浮点幂——即使结果一样，也违反 `lib.rs:38-40` 的「不在调用点直接调它」。这是本批唯一容易犯的违规形态，契约里要写死「禁止 `pow` / `powf`」。

### 2.4 红移 ↔ 宇宙时是一对：锚点表

给定 z 就定了 t，反之亦然。本仓**没有任何积分 / 查表工具**（§1.4）。三个候选：

| 方案 | 做法 | 代价 | 判定 |
|---|---|---|---|
| A 分段常数 | 把 t 切成 k 段，每段一个 z | 段边界处 z 跳变，CMB 温度跟着跳 | **否**——设计卡 S0 的验收就是「年龄与红移一致」，跳变直接违反 |
| B 多项式拟合 | 用一条多项式拟合 z(t) | 跨 10⁹ 量级的 z 要用 `powf` 或 `powi`（后者不在 `world-math` 表面内，`lib.rs:37-40`），端点上误差无法控制 | **否** |
| C **锚点表 + 分段线性** | 冻结 k+1 个 `(age_myr, redshift_micro)` 锚点，单调递减，线性插值 | 一张常量表 + 一次查表 + 一次插值；误差 O(h²) | **推荐** |

方案 C 的可执行细节：

- **表的来源**：实现时写一个**一次性**离线脚本（不进 `crates/`，放 `tools/` 或 job 目录），用平坦 ΛCDM 的 t(z) = (1/H₀)∫₀^z dz′/[(1+z′)E(z′)]、E(z)=√(Ω_m(1+z)³+Ω_Λ) 积分出锚点。**注意 E(z) 只需要 `sqrt`，`world-math` 已有**（`lib.rs:57`）——所以即使将来想在运行时现算，也不需要新增超越函数。
- **表冻结成常量**，与 `layers/meta.rs:112-140` 的 `neutral()` 同一做法：编译期常量、不进运行时配置、不进内容包。
- **单调性是硬约束**：z 随 t 严格递减，锚点表要有编译期断言或一条测试，否则插值会给出负的温度增量。
- **规模先测再定。** 建议起点 k = 20 段（21 个锚点）、按 log(1+z) 而非 z 均匀分布——两端曲率差得极远，z ∈ [0, 1100] 对应 t 从 13.8 Gyr 到约 0.4 Myr，主要弯曲集中在 z<10 的末段。**不许拍一个 k 就写进契约，必须先测误差再定。**
- **验收方式（可执行）**：在 z = 0、0.1、1、10、100、1100 六个点上，插值结果与独立重算值的相对误差 ≤ 1%；且首端锚点必须正好是 13,800 Myr。

### 2.5 进不进 `WorldState`：判断与理由

**判断：不进 `WorldState`。因此 R7b 不升 `SchemaVersion`。**

理由四条，按重要性排序：

1. **它不是状态。** `WorldState` 的定义是「一个世界的完整权威状态」（`crates/world-sim/src/state.rs:145-148`），每个字段都是会被写者改动、需要随快照读回、影响重放的东西。S0 的 `(t, z, T)` 是 `(cosmos 种子, 三个常数)` 的纯函数，**永不改变、永不写入、重放时重新算一遍必得同一个值**。把它写进快照是在存一个能被推导出来的常量。
2. **没有消费者。** `crates/` 里没有任何系统读红移或 CMB 温度（§1.4 零命中）。`docs/13:341` 给 R7b 的出口只有一条「S0–S2 同 seed 同目录」——这是**生成期性质**，用 `WorldOutput` 的字节就能验，不需要运行期可读。
3. **升版代价与收益不成比例。** 进 `WorldState` 就要动 postcard 布局（`state.rs:191-193` 明写「postcard 没有字段标签，声明顺序就是编码顺序」），`SchemaVersion` 再 +1、`SUPPORTED_SCHEMA_VERSIONS`（`crates/world-store/src/snapshot.rs:91`）跟着改，而 `is_supported` 只认当前值、**没有迁移器**（`crates/world-domain/src/version.rs:114-116`）——每次升版都让所有既有存档变成废纸。为三个没人读的常量付这个价不值。**更关键的是时机**：R5a 正在升版（见 §7 第 5 条），此刻再提一次升版会让两批抢同一个文件。
4. **有先例。** `provenance_section.rs:18-21` 已经用同样的理由把整个溯源段挡在快照之外：「`WorldProvenance` 只挂在 `WorldOutput` 上，不进 `WorldState`，因此 `SchemaVersion` 不变」。S0–S2 是同一类东西。

**那进不进 `WorldOutput`？** 这是另一个决定，代价不一样：

| 选项 | 落点 | `SchemaVersion` | `world-golden` | `baseline.json` | 「同 seed 同目录」可验性 |
|---|---|---|---|---|---|
| **W1 进 `WorldOutput`** | `WorldOutput` 末尾追加一个 `catalog` 字段（`output.rs:72-76` 之后） | 不变 | 33 条 digest 全变 | 六组哈希全变 | 强：字节即证据 |
| W2 只提供纯函数 | `world_gen::catalog::build(&LayerSeeds)`，不落盘 | 不变 | 不变 | 不变 | 弱：目录不被持久化，审计时得重跑生成 |

**建议 W1。** 理由：目录要能被审计——`docs/13:341` 的出口是「同 seed 同目录」，一份不落盘的目录回答不了「这个世界的目录是什么」；且 W2 会造出「同一份世界，取目录要重新跑一遍生成」的第二条路径，违反「一个规则只能有一个权威来源」。**W1 的代价必须提前说清：所有金样与人口基线要重钉一次**（§5.2）。

### 2.6 溯源与 D 级

S0 的三个常数是**真·实测值**，这是本批唯一能拿到 REAL 的地方：

| 常数 | 值 | 一手来源 | 核实状态 |
|---|---|---|---|
| T₀（CMB 今日温度） | 2.725 ± 0.002 K | NASA FIRAS 页面原文「a temperature of 2.725 +/- 0.002 K」（`lambda.gsfc.nasa.gov/product/cobe/firas_overview.html`） | **已取到原文** |
| H₀ | 67.4 ± 0.5 km/s/Mpc | Planck 2018 VI 摘要原文「H_0 = (67.4 ± 0.5) km/s/Mpc」（arXiv:1807.06209） | **已取到原文** |
| Ω_m | 0.315 ± 0.007 | 同上摘要原文「Ω_m = 0.315 ± 0.007」 | **已取到原文** |
| Ω_Λ | 0.685 | 由 Ω_m 推出（摘要同时写「spatially-flat 6-parameter ΛCDM」） | **推导值，非独立实测** |

三个常数可登记为 `DataClass::Real` + `Authority::Measured` + 具体 `SourceRef`（`crates/world-domain/src/provenance.rs:22-48` 的闭集允许）。由它们**推导**出来的 `(t, z, T)` 是 `DataClass::Hybrid`（真实骨架 + 程序化补值）——**不要因为常数是实测就把整段标成 REAL**，`AGENTS.md` §3.1 的 HYBRID 定义正是为这种情形写的。

D 级判断：**S0 本体 D1；S0-E15（验证/校准）有条件到 D2。** 依据是 `docs/13:226` 对 E15 的判读——它要求「Planck 参考 → 误差 → 敏感度，输出参数误差表」。R7b 若把上表的 ± 值一起登记、并写一条「代码常量 == 登记值」的测试，E15 就有了误差表。**但改 `docs/15` 的判定列是另一批的事，本文只给依据。** 另注意 OPEN-38（`docs/09:305`）：「SEEDED 格只有指明真实参照并留下校准记录时才可以判 D3，否则最高 D2」——S0 本体的 D3 不在本批射程内。
## 3. S1 大尺度结构

### 3.1 统计代理具体是什么

设计卡口径（`世界引擎-设计卡片.md:24-31`）：结构形成 10⁸–10¹⁰ 年；纤维 / 空洞 / 晕；盒子 100–1000 Mpc；粗网格 N 体做 LOD。**「不做全 N 体」意味着不演化密度场**，只**摆一张晕表**。

可执行的代理定义（不做实现，只定形状）：

| 项 | 取值 | 理由 |
|---|---|---|
| 盒子边长 | 100 Mpc（取设计卡下界） | 上界 1000 Mpc 会把「分辨率 ≥1 Mpc」的格数推到 10⁹ 量级；取 100 Mpc 正好是 100³ 的上限内 |
| 晕的数量 N | 由独占 RNG 流的前一个 draw 决定，落在 [64, 512] | 与设计卡「分辨率 ≥1 Mpc」相容；再多也不会被看见 |
| 位置 | 每晕 3 个 `i32` 整数坐标（单位 kpc，范围 0…100,000） | **整数坐标**，不用浮点，避免「无说明的浮点误差进入裁决」（`AGENTS.md` §3.1） |
| 质量 | 每晕一个 `u32`，单位 10⁶ M☉ | 按幂律 `dN/dM ∝ M^-α` 抽样；α 与归一**必须来自 §3.2 的可引用参照，或如实标「本仓选择」** |
| 类型 | 三值闭集：纤维 / 空洞 / 晕场 | 设计卡只点名这三个 |
| 成团性 | **不做** | 见 §3.2 |

**关键取舍：位置用独占流逐晕抽，而不是「先摆成纤维再撒晕」。** 后者看起来更像宇宙网，但它是在**假装自己做了引力演化**——把纤维的形状写死在生成器里，等于把「结论」当成「过程」。这就是 §3.2 要正面回答的问题。

### 3.2 这算不算假装做物理

**算一半。必须把这「一半」切开写，否则就是假装。**

按 `AGENTS.md` §3.1：「只有 REAL 可以写『实测 / 校准』；SEEDED 必须写清相对哪个真实参照校准」。S1 的每一项能不能找到参照，逐项看：

| 代理项 | 能对标的真实参照 | 判定 |
|---|---|---|
| 晕的**质量函数形状**（幂律指数 α） | 有：晕质量函数 / 星系质量函数的观测拟合（Schechter 形式或 `dN/dM ∝ M^-1.8` 一类） | 可标 SEEDED + 参照，但要**一手来源**。本次未取到可直接引用的原文（见 §7），所以**本批只能标「参照待定」** |
| 晕的**数量密度**（每 Mpc³ 多少个） | 有：星系密度 0.01–0.1 Mpc⁻³ 量级的观测值 | 同上，参照待定 |
| 晕的**空间成团性**（纤维 / 空洞） | **没有**。成团性来自初始功率谱的引力演化，本仓既不存功率谱也不演化 | **判 D1，不得升 D2** |
| 盒子的**绝对尺度** 100 Mpc | 有（设计卡给的区间） | 属作者设定，不是实测 |

**结论：S1 只能判 D1。** 理由不是「做得不够细」，而是**最核心的那一项（成团性）没有参照**——而没有成团性的晕表在物理上就是一堆随机点。把它写成 D2 会违反 `docs/14` 的 D2 定义，也违反 `AGENTS.md` §0「不得在没有真实数据校准时声称 D3」的同一条精神。

**那还要不要做 S1？要，但要做成「显式承认自己是随机的」。** 具体做法：

1. 类型名与注释里**不出现** `power_spectrum` / `density_field` / `halo_mass_function` 这类会让读者以为做了物理的名字（这些词目前在 `crates/` 零命中，见 §1.4，**保持零命中**）。
2. 目录里不存「纤维」「空洞」的形状，只存点的位置 + 一个 `kind` 标签；标签含义在文档里写死是「本仓为 UI 分组加的」，不是物理分类。
3. provenance 写 `DataClass::Seeded` + `Authority::Simulated` + `source` 为空 + `resolution` 为 `100 Mpc box, 1 Mpc grid`。这条**能过** `Provenance::validate`：Seeded 分支只要求「权威是 `Simulated` 或 `Procedural`」+「种子非空」+「没有 `observed_on`」（`crates/world-domain/src/provenance.rs:472-485`），**不要求 `source`**。所以「通过校验」在这里恰好什么都证明不了——**能过校验不等于有参照**，这一点必须在文档里写明，否则会变成「校验通过所以有理有据」的自证。

### 3.3 对下游有没有影响

**对焦点行星：零影响。** 链条是 `cosmos → large_scale → galaxy → star → planet`（`seeds.rs:333-339`）。S1 的**目录内容**（那 N 个晕的位置与质量）不参与任何下游派生——下游只消费 `large_scale` **种子本身**。所以：

- 改 S1 目录的内容（比如把 N 从 64 改成 512）**不改变**焦点行星的任何字段。
- 改 S1 的**派生路径**（`with_level_override(Scale::S1, …)`）**会**改变下游全部（`seeds.rs:386-390` 会重新派生 `galaxy`），这条已有测试（`docs/13:209`）。

**所以它是「目录里的装饰」——这句话要照实写。** 它不是「为将来留的接口」：真正的接口是种子链，已经在跑；S1 的目录内容将来能不能被用上，取决于将来是否做 N 体，而 `docs/13:340` 明写「不做全 N 体」。

**唯一能为它辩护的理由**：`docs/13:341` 的出口要求「S0–S2 同 seed 同目录」。这条要求目录**存在且确定**，不要求目录**有用**。所以 S1 的交付标准是「确定性 + 可审计」，不是「物理正确」或「影响下游」。

### 3.4 D 级只能判 D1

见 §3.2。补充一条操作建议：**S1 的三个格（S1-E0/E1/E2）在 `docs/15` 里现在是 D1，保持 D1 是对的**；其中 S1-E1/E2 的 `test_evidence` 现在是**空的**，R7b 落地后应当能填上「同 seed 同目录」的测试指针。这是 R7b 对审计表的真实贡献——**不是升级，是补证据**。
## 4. S2 星系目录

### 4.1 与 S3 恒星、S4 行星连不连

**现状是「连了一根线，但只连了 index 0」。** `seeds.rs:336` 是 `derive_star_seed(galaxy, 0)`——焦点链固定走第 0 颗恒星；`Scale::index()` 也是恒 `0`（`seeds.rs:274-278`，注释「一次生成只走一条焦点路径」）。而实际生成恒星系集合的路径在 `crates/world-gen/src/universe.rs`，它用的是 `UniverseSeed` 而不是 `galaxy` 种子（`universe.rs:397-404` 的 `Universe { seed, systems }`；`universe.rs:656` 走 `derive_star_seed(seed.as_world_seed(), index)`）。

**判断：R7b 不改变这条接线。** 理由：

- 把 `Universe` 改成从「S2 星系目录里挑一个星系」起步，会动 `StarSystem.world_seed` 的派生路径（`universe.rs:385-390` 明写它就是交给 `generate` 的种子），于是**所有已落库的 `StarSystem.world_seed` 全变**，`world-golden` 33 条 digest 与 `baseline.json` 六组哈希跟着变，而且这次是**语义变化**（不是布局变化）。
- R7b 的出口（`docs/13:341`）只要求「同 seed 同目录」，不要求「星系目录是恒星系的父」。

**但必须写清一个已知的不一致**：既然 `derive_star_seed(galaxy, 0)` 是种子链的一部分，而 `Universe` 又用另一条路径造系统，那么**同一个 `galaxy` 种子可以对应两套恒星系**——种子链上的那颗（index 0）与 `Universe.systems[0]`。这是 R2 遗留的、R7b 不打算解决的裂隙；把它写成「已知偏差」而不是假装没有。真正的收敛（让 `Universe` 也从 `galaxy` 派生）应当与 R6 或更后的批次一起做，因为它要重钉全部恒星级断言。

**星系目录要不要与 S4 行星连？不要。** 星系层对行星层的影响在设计卡里只有一条物理通道：金属丰度 → 行星概率（`世界引擎-设计卡片.md:40`，「金属丰度 / 辐射 → 宜居性分布 → 行星概率」）。这是**统计关系**，不是逐行星派生。本仓的行星是逐颗由种子生成的（`derive_planet_seed`），没有「按概率决定有没有」这一层。硬接会造出一个「概率决定存在性」的新机制，那是另一个批次的事。

### 4.2 「同 seed 同目录」靠什么保证

分三层，全部已具备或有现成基础：

| 层 | 保证方式 | 现有证据 |
|---|---|---|
| 种子确定 | `derive_galaxy_seed(large_scale, i)` 是 `(parent, index)` 的纯函数 | `seeds.rs:13-20` 文档明写「不读计数器、不碰全局状态、放大 count 不改前缀」；`seeds.rs:134-138` |
| 目录内容确定 | 每个星系用**自己的** RNG 流开（`RngKey` 六元组 `(world_seed, system_id, entity_id, tick, purpose, draw_index)`，`crates/world-rng/src/lib.rs` 与 `purpose.rs:23-26`） | 现成模式：`layers/meta.rs:192-197` 的 `Draws::open(seed, entity, purpose, layer)` |
| 编码确定 | `postcard` 位置编码 + 字段只追加 | `output.rs:12-17` 的「字段顺序就是编码顺序」 |

**一个必须先解决的缺口**：`Purpose` 是冻结闭集，20 个变体里**没有宇宙学 / 星系 / 大尺度的 purpose**（`crates/world-rng/src/purpose.rs:29-70` 全表；`layers/mod.rs:29-33` 把这条写成「Two gaps in the kernel」的第 1 条，L0 目前借 `Purpose::Fate`）。所以 S1/S2 的目录要么继续借 `Fate`，要么新增 purpose。

- **借 `Fate`**：与 L0 同一做法，零改动。代价是两个语义不同的东西共用一个 purpose 编号——但**不会撞流**，因为 `entity_id` 不同（`seed_entity(level, index)` 里 level 不同，`seeds.rs:82-84`）。
- **新增 purpose**：要在 `purpose.rs` 尾部追加（规则 3：已发布编号冻结、只能追加，`purpose.rs:16-18`），并且要签 `docs/05-domain-runtime-contracts.md` §5.1 的登记。**这会改变 `Purpose::ALL` 长度（现在是 `[Purpose; 20]`，`purpose.rs:77`），是编译期可见的扩散。**

**建议：本批继续借 `Purpose::Fate`。** 理由：新增 purpose 是跨 crate 的登记动作，收益只是「语义更干净」，而 `seeds.rs:71-75` 已经为同一类决定写过理由（「`Purpose::Fate` 是现有冻结 purpose 里最贴近的一个」）。**但要照实记一笔：这是第二次借 `Fate`，如果将来 S1/S2 真的接进模拟，应当一次性新增 `Cosmology` purpose 并重钉。**

### 4.3 规模与代价

**规模建议：128 个星系。** 依据：

- 设计卡 S2 只给「星系质量 10⁸–10¹³ M☉」「形态 3 类」（`世界引擎-设计卡片.md:45`），**没给数量**。所以数量是本仓选择，必须在文档里标清。
- 128 是 2 的幂，索引好读；没有理由选 1000。**1000 个没有对应的消费者**：`crates/app-api/src/universe/mod.rs` 的星图是**恒星级**（按 `UniverseSeed` 生成系统页），`docs/07:71` 描述星图时写的是「按种子看星系」——那是「看恒星系」，**没有星系级目录视图**。数量再多也没有地方显示。

**耗时：没有任何实测数据，这是本批最确实的未知。** 事实：

- `crates/world-gen/src` 里 `Instant` / `elapsed(` **零命中**——生成耗时从来没被测过。
- `tests/performance` 量的是 tick 算力，世界生成在计时循环之外（`docs/10:124` 原文「世界生成在计时循环之外」）。
- 唯一可参照的**门禁**是 `docs/10:145` 的 C2′：**生成 ≥5,000 星球/s**。这是恒星级，不是星系级，但给出了这个仓对「生成吞吐」的量级预期。
- **一条间接的实测锚点**：`crates/app-api/src/universe/mod.rs:18-22` 写着星图接口的契约是「P95 < 50 ms at 64 × 12, generation and encoding included」，而该接口**每次都重新生成整个宇宙、从不缓存**（同文件 :16-19）。也就是说：「64 系统 × 12 行星 + 编码」已被工程上当作 <50 ms 处理。但注意——`tests/universe_map.rs` 只钉了 `page_encoding_stays_under_the_payload_budget`（**载荷字节**），**没有一条测试真的计时**。所以这是「契约声明的预算」，不是「实测值」。

**所以：128 个星系 × 每个约 10 个 draw ≈ 1,300 次 RNG 调用 + 128 条 postcard 记录。** 与 L1 生成整颗行星的工作量相比可以忽略，但**这句话是推断不是实测**，契约里要把「实测生成耗时」列为验收项之一（用一次性的 job 内脚本，不改 `tests/performance`）。

**目录体积估算（推断，未实测）**：每星系约 `id(16) + 质量(4) + 形态(1) + 金属丰度(4) + sfr 三段(~12)` ≈ 40 字节，128 个约 5 KB；S1 的 512 晕 × 约 20 字节 ≈ 10 KB；S0 约 50 字节。**合计约 15 KB**，相对 `WorldOutput` 现有体积可忽略。这个数字要在实现后实测一次并回填。
## 5. 与既有批次的冲突

### 5.1 三次升版能不能合并

**先纠正题目前提：三次升版里有两次不是 R7b 的。** `docs/13:258` 只写了「R6 自己会再升一次 `SchemaVersion`」；R5a 的那一次升版是 R5a 的范围——而且**本次分析期间它已经发生了**（工作区里 `SchemaVersion::CURRENT` 已从 22 变成 23，见 §7 第 5 条）。R7b 按 §2.5 的判断**根本不需要升版**。所以真实选项是：

| 方案 | 做法 | 代价 | 建议 |
|---|---|---|---|
| **A 不合并，R7b 不升版** | R5a 升 22→23；R6 升 23→24；R7b 只动 `WorldOutput` | R7b 仍要重钉 `world-golden` 与 `baseline.json`（因为 `world_id` 变，`docs/13:266`） | **推荐** |
| B 把 R5a 与 R6 合并成一次升版（现实是 22→23→24 两次，合并则只走一次） | R5a 与 R6 排进同一批 | 两批文件高度重叠（都动 `world-sim` 状态段），`docs/13:270` 已判「同一时刻只能有一批持有 `baseline.json`」；合并会把两次中等 diff 变成一次巨大 diff，出问题时无法二分 | **否** |
| C 让 R7b 也升版 | 把宇宙目录塞进 `WorldState` | 见 §2.5 四条理由 | **否** |

**结论：不需要合并，因为 R7b 不产生第三次升版。** 但 R7b **必须排队**：

**R7b 排在 R5a 之后的硬理由**：两批都会让 `baseline.json` 的六组 `state_hash` 变，而 `docs/13:270` 明写「同一时刻只能有一批持有 `baseline.json`，否则两批各自重钉出来的哈希互不承认」。

**但与 R7a 也不能并行——这点要纠正。** `docs/13:262-268` 把 R7a **明确列进**了同一张「三批公共写点」表（理由：新系统写事件 → `narrative.events` 变 → `state_hash` 变），所以顺序只能是 `R2 → R5a → R7a` 这条链上的串行。R7b 若走 W1（进 `WorldOutput`），就要在链尾再串一个。**真正能并行的只有「R7b 走 W2」这一种**（不进 `WorldOutput`，不产生哈希变化）——而 §2.5 已经否掉了 W2。

修正后的排期：

```text
R2（已收口） → R5a（升 23） → R7a → R6（升 24） → R7b（不升版，重钉 goldens）
```

把 R7b 放最后还有一个附带好处：它只重钉 goldens，不参与任何布局变更，放在链尾不会阻塞别人。

### 5.2 `baseline.json` 与 `world-golden`

**会变，而且必须变——这是 W1 的必然结果。**

链条（`docs/13:266`）：`WorldOutput` 字节变 → `blake3(postcard(WorldOutput))` 前 16 字节变 → `state.meta.world_id` 变 → `state_hash`（`blake3(postcard(WorldState))`，`crates/world-sim/src/projection.rs:163`）变。

| 产物 | 规模 | 变化性质 | 怎么重钉 |
|---|---|---|---|
| `tests/world-golden/golden/world-golden.txt` | 235 行（11 archetype × 3 seed = 33 world；`tests/world-golden/README.md:13-26`） | **33 条 `output_blake3` 全变**；`.generator_version` 要从 3 升到 4（§5.3）；`.biosphere` / `.civilization` / `.narrative` / `.feedback` 四类计数**不变**（S0–S2 不碰 L0–L6 的产物） | `just world-golden-update`（`justfile:76-77`） |
| `tests/population/baseline.json` | 六组臂 | 六组 `state_hash` 全变；**带宽数值一条不动** | 手工重钉 + 写 `outside_frontier_reason` 式的说明 |
| `crates/app-api/src/materialise.rs` 的 `REALISTIC_EARTH_SEED_ONE_STATE_HASH` | 一处常量 | 变（`docs/13:211` 有先例） | 同左 |
| `tests/kernel-vectors/golden/kernel-vectors.txt` | 内核向量 | **不变**——它钉的是 tick/RNG 内核，不是世界内容 | 不动 |

**一个必须提前说的判据**：`.biosphere` / `.civilization` / `.narrative` / `.feedback` 四类计数**不应当**变。如果它们变了，说明 S0–S2 的内容漏进了 L0–L6 的随机流，那是接线错误，不是「重钉一下就好」。**这条要写成验收断言，而不是人工检查。**

### 5.3 与 `provenance_section.rs` 怎么配合

三条，从「不动」到「必须动」：

1. **`WorldProvenance` 的七层表不动。** `provenance_section.rs:141-149` 的层级表是 L0–L6，S0–S2 在里面没有位置（`Scale` 有 8 个值，`Layer` 只有 7 个，`seeds.rs:203-206` 明写「S0–S2 在 `Layer` 里无处安放」）。
2. **S0–S2 的出处应当作为 `DatasetProvenance` 追加。** `provenance_section.rs:57-69` 的 `DatasetProvenance { id, provenance, version }` 正是为「非层数据源」准备的，现在只有 `content_pack` 一条（`provenance_section.rs:36`）。建议追加三条：`id = "cosmology"` / `"large_scale"` / `"galaxy_catalog"`，`PROVENANCE_SCHEMA` 从 1 升到 2（`provenance_section.rs:33` 明写「改结构时 +1」）。
3. **`SeedChain` 不动。** `SeedChain::from_layer_seeds`（`provenance_section.rs:96-112`）已经走 `Scale::ALL` 八个值，S0–S2 的三条记录**已经在里面了**（`docs/13:205`）。这一项是零工作量，也是一个「R2 已经把地基打好了」的直接证据。

**连带后果**：`PROVENANCE_SCHEMA` 升到 2 只影响 `WorldOutput` 的字节，不影响 `SchemaVersion`（`provenance_section.rs:18-21` 的同一条理由）。**但它会让 33 条 golden digest 变**——所以 §5.2 的重钉本来就要做，这一项不需要额外成本。
## 6. 「不做」清单

两类必须分开写，因为含义完全不同：**第一类是永久排除**（再也不要提），**第二类是本批划出去、但明确要还的债**。

### 6.1 本批不做、以后也不打算做（永久排除）

| 项 | 依据 | 为什么是永久的 |
|---|---|---|
| **全 N 体引力演化** | `docs/13:340` 原文「不做全 N 体」；`docs/13:227`「不生成真实星系图」；OPEN-37（`docs/09:304`） | 它要求存初始功率谱、做 PM/tree 求解、跑 10³ 步时间积分。这不是「实现一个系统」，是「实现一个宇宙学代码」；与本仓「一颗焦点行星的可玩世界」不在一个量级 |
| **真实星系图**（用观测星表当目录） | `docs/13:227` | 观测星表是外部数据集，要与内容包版本机制、快照自包含、离线可用三条同时相容；且它把「世界」变成「银河系的复制品」，与种子决定世界的模型冲突 |
| **1:1 地球** | `docs/13:227`、`docs/13:342` | 同上。**不要拿「`docs/12` 已定不做电网/管网」当理由**：那句已过时，R6 把供水网重新纳入必做（`docs/12-material-world-design.md:9`）；电网仍是「尚未做」而不是「决定不做」 |
| **S0 的「视界 46.5 Gly / 可观测球 / 共动坐标」** | 设计卡 `:12` 列了它们，但 `docs/14:257` 给 R7b 的范围只到「年龄/红移/CMB 温度」 | 三者只在「相机能自由移动到宇宙尺度」时才有意义，而本仓没有宇宙尺度相机；做了也无处验证 |
| **CMB 功率谱 / 天图（2048² 的 cmb_map、10⁵ 点 star_field、4K 天空盒）** | 设计卡 `:16` 的 D2 格 | 这些是渲染资产，不是世界状态；`docs/07` 的 UI 投影里没有宇宙尺度视口 |

### 6.2 本批不做、以后要做（明账）

| 项 | 记在哪 | 为什么现在不做 |
|---|---|---|
| **真实的晕质量函数指数 α（带一手文献引用）** | §3.2「参照待定」 | 本批没查到可直接引用的一手原文；与其写一个看起来有出处的数，不如标「待定」 |
| **`Purpose::Cosmology` 专用 purpose** | §4.2 | 新增 purpose 要跨 crate 登记、改 `Purpose::ALL` 长度；本批借 `Fate` 已经够用 |
| **`Universe` 从 `galaxy` 种子派生（闭合 §4.1 的裂隙）** | §4.1「已知偏差」 | 会重钉全部恒星级断言与 33 条 digest，且属语义变化，应与 R6 或更后批次一起做 |
| **星系目录接进任何 UI 视图** | — | `app-api` 目前没有星系级视图；做完没人看 |
| **S0–S2 的 D2 / D3** | §2.6、§3.2 | S1 的成团性没有参照（D1 封顶）；S0 的 D3 要求校准记录 + 回放（OPEN-38） |

## 7. 拿不准的 / 未核实的

以下都是**没有查清或不敢断言**的，不许当成结论用：

1. **生成耗时没有实测数据。** `crates/world-gen/src` 里 `Instant` / `elapsed(` 零命中，`docs/10:124` 明写世界生成在计时循环之外。§4.3 的体积估算（约 15 KB）与「约 1,300 次 RNG 调用」都是**推断**。
2. **锚点表要多少段（k）没有测过。** §2.4 建议 k=20 与按 log(1+z) 分布，是**基于曲率分布的定性判断**，没有跑过误差。契约里必须把「先测误差再定 k」写死。
3. **S1 / S2 的一手参照未取到。** 本次只核实了 Planck 2018 VI 摘要（arXiv:1807.06209）与 NASA FIRAS 页面的原文数值（§2.6）。晕质量函数、星系质量函数的可引用一手来源**没有查到**，所以 §3.2 标「参照待定」而不是填一个数。
4. **Ω_Λ = 0.685 是推导值不是实测值。** Planck 摘要给的是「spatially-flat」前提 + Ω_m；Ω_Λ 由平坦条件推出。本批忽略 Ω_rad（约 10⁻⁴），这个忽略的影响未量化。
5. **R5a 的升版已经在工作区里发生了。** 本次分析期间实测：起初读到 `SchemaVersion::CURRENT = 22`（当时 `version.rs:108`）、`SUPPORTED_SCHEMA_VERSIONS = &[22]`（当时 `snapshot.rs:86`）；收尾复核时已变成 `23`（现在 `crates/world-domain/src/version.rs:113`、 `crates/world-store/src/snapshot.rs:91`），并新增了一条版本说明（「`23` — R5a: `WorldMeta` 末尾追加了 `calibration_digest`」，`crates/world-domain/src/version.rs` 的版本流水注释里）。**这是并发批次正在改同一棵树**，所以本文里凡是引用这两个行号的地方都可能在你读到时已经漂移；结论（R7b 不升版）不受影响。
6. **`baseline.json` 六组哈希是否真的全变，没有实测。** 依据是 `docs/13:266` 的链条推导，R2 的先例（`docs/13:211`）支持它，但六组里是否有某组因内容不同而不受影响，要重钉时才知道。
7. **`Universe` 与种子链的那条裂隙（§4.1）是否已在别处记录过，没有查。** 本文只核对了 `universe.rs` 与 `seeds.rs` 两侧的代码形态。

## 8. 落地骨架（读完就能写 contract）

### 8.1 建议的边界

| 类别 | 路径 |
|---|---|
| 新增 | `crates/world-gen/src/catalog/mod.rs`、`catalog/cosmos.rs`、`catalog/large_scale.rs`、`catalog/galaxy.rs` |
| 追加 | `crates/world-gen/src/output.rs`（`WorldOutput` 末尾加 `catalog`）、`crates/world-gen/src/lib.rs`（导出）、`crates/world-gen/src/provenance_section.rs`（`PROVENANCE_SCHEMA` 1→2，加三条 dataset） |
| 重钉 | `tests/world-golden/golden/world-golden.txt`、`tests/population/baseline.json`、`crates/app-api/src/materialise.rs` 的 `REALISTIC_EARTH_SEED_ONE_STATE_HASH` |
| 不动 | `crates/world-sim/**`、`crates/world-store/**`、`crates/world-domain/**`、`SchemaVersion`、`SUPPORTED_SCHEMA_VERSIONS` |

### 8.2 建议的验收断言（可直接抄进 contract）

1. 同 root seed + 同 dataset，两次生成的 `WorldOutput` 字节完全一致（已有惯例，`world-golden` 覆盖）。
2. `with_level_override(Scale::S0, x)` 只让 `catalog.cosmos` 变；`Scale::S1` 只让 `catalog.large_scale` 变；`Scale::S2` 只让 `catalog.galaxy` 变。**三条各自独立断言**，不能用「输出变了」一条糊过去。
3. `catalog.cosmos.redshift_micro` 随 `age_myr` **严格单调递减**；锚点表按 §2.4 的六点误差 ≤1% 验过。
4. `cmb_milli_kelvin == 2725 * (1_000_000 + redshift_micro) / 1_000_000`（逐样本复算，不用近似）。
5. 全仓检索 `powf` / `pow(` 在 `crates/world-gen/src/catalog/**` 零命中；`sin` / `cos` / `exp` / `ln` 同样零命中——§2.3 的红线检查应当**机械可查**。
6. `.biosphere` / `.civilization` / `.narrative` / `.feedback` 四类 golden 计数**与重钉前完全相同**（§5.2）。
7. `SeedChain` 的八条记录与重钉前相同（§5.3 第 3 条，S0–S2 已在内）。
8. 生成耗时：一次性 job 脚本实测 100 次取中位数，**结果写进 `verification.md`**，不设门禁（§7 第 1 条）。

### 8.3 明确不写进 contract 的

- 任何「D 级升级」的承诺（§2.6、§3.2）。
- 任何「会影响焦点行星」的承诺（§3.3）。
- 任何 `SchemaVersion` 变更（§2.5）。
