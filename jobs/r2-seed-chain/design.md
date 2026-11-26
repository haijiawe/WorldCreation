# R2 种子链与 provenance 接线：设计文档

> 状态：设计（未实现）。建议批次目录 `jobs/r2-seed-chain/`。
> 依据：`docs/13-world-engine-core-rewrite.md` §4.1 / §4.4 / §7 R2；`docs/14-execution-spec-v2.md` §R2（187–199 行）；
> `docs/09-open-decisions.md` OPEN-36 / OPEN-37；设计包 `docs/design/world-engine-20261124/`。
> 本文件是**只读分析**的产物，不含实现代码、不改任何 crate。

## 0. 一页结论

1. **R2 只做了设计账那一半。** `docs/15-144-grid-audit.csv` 有 144 行，但 `crates/world-gen` 里没有 S0–S7 的 seed 层，`WorldOutput` 里没有 `provenance`，「生成器版本」仍是 2。这三项都要现在做。

2. **本仓的种子链实际只有两级半，而且是断开的。** `seeds.rs` 的派生原语 `H(parent, level, index)` 是对的，也覆盖了 star/planet 两层；但 `pipeline::generate` 的 L0–L6 七层**全部直接拿根 seed 开随机流**（`meta.rs:191`、`celestial.rs:488`、`geology.rs:208`、`climate.rs:681`、`biosphere.rs:510`），没有一层走派生。所以「改一层 seed，下游必变」这条 R2 出口要求**当前不满足**。

3. **补 S0–S2 不是加三层常量那么简单，而是要把 L0–L6 从根 seed 拆下来挂到各自的父 seed 上。** 那一步会让 33 个世界的内容**真的变**，金样 234 行里 66 行要重钉。

4. **provenance 段按 `docs/14:192` 的既定边界只进 `WorldOutput`，不进 `WorldState`，因此不进快照。** 这是有代价的：出 R2 之后快照里仍然查不到出处，要等 R5 的参数包冻结。本文把这条代价写清楚，并给出「如果要提前进快照需要什么」。

5. **只做一半不可交付。** 只做 provenance 会让溯源段声称一条不存在的链（假审计）；只做种子链则没有字段说明数字从哪来。种子链必须先行。

## 1. S0–S7 是什么，本仓现在到哪了

### 1.1 设计包的定义

设计包的生成链一句话概括（`docs/13:36`）：

```text
S0 宇宙背景 → S1 大尺度结构 → S2 星系 → S3 恒星 → S4 行星系统 → S5 行星 → S6 区域/局地 → S7 文明
```

强制规则是同一条：**每层只消费上层约束，禁止跨层直接写结果**（同上行）。

各层在设计卡片里的口径（`docs/design/world-engine-20261124/世界引擎-设计卡片.md`）：

| 尺度 | 设计卡口径（摘要） | 卡片行号 |
|---|---|---|
| S0 宇宙背景 | 宇宙时 13.8 Gyr → 宇宙纪 → 年龄/红移；输出 `t, z, CMB 温度`；`root_seed` 256 bit | 7–18 |
| S1 大尺度结构 | 结构形成 10^8–10^10 年；纤维/空洞/晕；盒子 100–1000 Mpc；粗网格 N 体做 LOD | 20–28 |
| S2 星系 | 星系演化 10^9 年 → 恒星形成史 → 年龄/金属丰度；输出 `SFR(t)`；星系质量 10^8–10^13 M☉ | 33–45 |

**如实说明一件事**：设计包对 S0–S2 的定级本身就是「D1 最小设计 + D2 交互/表现」，没有任何物理实现口径。技术说明 §1（`世界引擎-技术说明.md:12`）直接写着「不是……宇宙/星系生成」；先看这个（`世界引擎-先看这个.md:45`）写着「没有宇宙、星系、恒星、行星生成；那部分目前只有设计，没有代码」。所以 S0–S2 在本批只能是**目录 + 统计代理占位**，这一点 `docs/09` OPEN-37（303–304 行）已经定为默认：*「目录 + 统计代理，不做全 N 体；S0 只给年龄/红移/CMB 温度」*。**不要把它写成已实现。**

### 1.2 S0–S7 对照表

判据列「本仓状态」只看**种子层**（是否有独立的派生 key），与 `docs/13` §4.4 按系统判的 D 级不是一回事；两列都给出以免混淆。

| 尺度 | 本仓对应 | 种子层状态 | 证据（文件:行号） | §4.4 的系统级判 |
|---|---|---|---|---|
| S0 宇宙背景 | L0 `MetaPhysics` | **部分**：有物理常数结构，无宇宙时/红移/CMB；**无独立 seed 层**，L0 直接用根 seed | `layers/meta.rs:42-106`（`spacetime/matter/causality/constants`）、`layers/meta.rs:191-196`（`Draws::open(recipe.seed, universe_entity(), Purpose::Fate, …)`）、`layers/meta.rs:239`（`randomness_seed = recipe.seed.get()`） | D1 |
| S1 大尺度结构 | 无 | **完全没有** | 全仓无 `power_spectrum`/`density_field`；`docs/15-144-grid-audit.csv:21-22`（S1-E1/E2 的 `code_evidence = none`） | 缺 |
| S2 星系 | 无（`Universe` 从恒星系起步） | **完全没有**；`UniverseSeed` 只是一个 u64，冒充 galaxy 层 | `universe.rs:93-121`（`UniverseSeed(u64)`）、`universe.rs:397-404`（`Universe { seed, systems }`）、`docs/15-144-grid-audit.csv:38-40` | 缺 |
| S3 恒星 | L1 `CelestialSystem.star` | **有**：`STAR_LEVEL = 1` 与 `derive_star_seed`，且真的被调用 | `seeds.rs:52`、`seeds.rs:107-109`、调用点 `universe.rs:415` 与 `universe.rs:656` | D1+ |
| S4 行星系统 | L1 行星/轨道/三级 LOD | **有函数但未接线**：`PLANET_LEVEL = 2` 与 `derive_planet_seed` 存在，但 `universe.rs` 造行星时传的是**系统级** `world_seed`，只有测试在调派生函数 | `seeds.rs:54`、`seeds.rs:113-115`、`universe.rs:660-665`（`build_planet(world_seed, …)`）、`crates/world-gen/tests/seeds.rs:63-72` | D1+ |
| S5 行星 | L2 地质 + L3 气候 + L4 生物圈 | **有内容、无独立 seed 层**：三层都用 `recipe.seed` 开流 | `geology.rs:208`、`climate.rs:681-682`、`biosphere.rs:510` | D1+ |
| S6 区域/局地 | `Region`/`Location`/`Material` 地块 | **有内容、无独立 seed 层**（生成期只有气候带格点 `x/y`，区域在 materialise 里造） | `layers/climate.rs:357`（`ClimateZone`）、`app-api/src/materialise.rs:18-22` | D1+ / D2* 混布 |
| S7 文明 | L5 文明 + `world-sim` 社会/经济/政治 | **有内容、无独立 seed 层** | `layers/civilization.rs:165`、`layers/narrative.rs:120`、`docs/13:70` | D1+ / D2* 混布 |

### 1.3 现有派生原语覆盖了哪几层

`crates/world-gen/src/seeds.rs` 的全部公开 API（`lib.rs:83-86` 导出）：

| 函数 | 行号 | level | 实际调用点 |
|---|---|---|---|
| `derive_child_seed` | `seeds.rs:87-97` | 任意 | 内部原语 |
| `derive_universe_seed` | `seeds.rs:101-103` | `UNIVERSE_LEVEL = 0` | 仅测试 |
| `derive_star_seed` | `seeds.rs:107-109` | `STAR_LEVEL = 1` | `universe.rs:415`、`universe.rs:656` |
| `derive_planet_seed` | `seeds.rs:113-115` | `PLANET_LEVEL = 2` | 仅测试（`tests/seeds.rs:63-72`） |
| `derive_planet_seed_at` / `_from_world` | `seeds.rs:153-168` | 组合 | 仅测试 |

一句话：**原语覆盖了三个合成 level（0/1/2），但生产路径只用了 `STAR_LEVEL` 一个。** `UNIVERSE_LEVEL` 与 `PLANET_LEVEL` 目前是「有实现、无消费者」。

### 1.4 一个必须点破的错位

设计包 S0–S7 是八个尺度；本仓的 `UNIVERSE_LEVEL = 0` 里的「universe」指的是**恒星系集合**，在设计包口径里骑在 S2 与 S3 之间，**不是 S0 宇宙背景**。所以三条 level 常量与 S 编号既不同名也不同义：

```text
设计包:  S0    S1    S2    S3      S4       S5    S6    S7
本仓:    —     —    (无)  STAR=1  PLANET=2  —     —     —
                ↑
        UNIVERSE=0 真实含义是「恒星系集合」，跨在 S2/S3 之间
```

**设计决定：不重排现有 level 常量。** 理由：`crates/world-gen/tests/seeds.rs:29-33` 把 `derive_universe_seed(root=1, i)` 的三个结果钉成了字面数值，重排会让这些 pinned 值全变，而那是一次没有任何收益的 diff。改为**追加**新 level，编号从 3 起往后排，见 §2.2。

## 2. 种子链要补什么

### 2.1 `RngKey::from_parts` 能不能表达 S0 → S1 这种跨尺度派生

**能，而且现在的 `derive_child_seed` 已经是这个形状了。** 看它的实现（`seeds.rs:87-97`）：

```text
derive_child_seed(parent, level, index)
  = RngKey::from_parts(parent.get(), SYSTEM_WORLD_SEEDS, seed_entity(level, index), 0, Purpose::Fate, 0).u64()
```

`seed_entity(level, index)`（`seeds.rs:76-78`）把 `(level, index)` 压成一个合成 entity id：

```text
tag(0xFF) << 120 | level << 96 | index(低 64 位)
```

`level` 是 `u8`，理论上 256 层够用。`SEED_ENTITY_TAG = 0xFF` 选得对：真实 `EntityKind` 码最大 10，不会撞（`seeds.rs:29-36, 43-47`）。

所以「S0 → S1」只是 `derive_child_seed(s0_seed, LEVEL_S1, index)`。**原语不需要动。**

真正缺的不是表达力，是**接线**。见 2.3。

### 2.2 缺失的层该用什么 key 派生

建议追加四个 level 常量（不动 0/1/2）：

| 常量 | 值 | 派生 | 语义 |
|---|---|---|---|
| `COSMOS_LEVEL` | 3 | `derive_cosmos_seed(root)` = `derive_child_seed(root, COSMOS_LEVEL, 0)` | S0。一个世界只有一个宇宙背景，`index = 0` 固定 |
| `LARGE_SCALE_LEVEL` | 4 | `derive_large_scale_seed(cosmos, index)` | S1。index = 结构单元序号（纤维/空洞/晕在代理表里的位置） |
| `GALAXY_LEVEL` | 5 | `derive_galaxy_seed(large_scale, index)` | S2。index = 星系目录序号 |

S3–S7 复用现有 `STAR_LEVEL = 1` / `PLANET_LEVEL = 2`，并**新增**：

| 常量 | 值 | 语义 |
|---|---|---|
| `REGION_LEVEL` | 6 | S6。index = 区域序号 |
| `CIVILIZATION_LEVEL` | 7 | S7。index = 文明序号 |

**为什么用「追加 level」而不是「重排成 S0..S7 = 0..7」**：重排会让 `tests/seeds.rs:29-33` 三个 pinned 值、`crates/world-gen/tests/universe.rs:91-92` 的断言、以及一切已经落库的 `StarSystem.world_seed` 全部变，换来的只是「编号好看一点」。`docs/13:72` 对同类问题已经定过调子：*「内部继续用 L0–L6 命名，不为了对齐设计包做全仓重命名……重命名只增加 diff，不增加证据。」* level 编号同理。

**另一个选择及其被否的理由**：把 S0 做成「不派生、根 seed 就是 S0」。这在语义上也说得通，但会让「改 S0 路径」变成一个不可表达的操作（根 seed 没有路径可改），而 R2 出口要求「改任一层 seed 路径，下游必变」必须对 S0 也成立。多一次 `H(root, COSMOS_LEVEL, 0)` 换来 S0 也能被版本化地改，值得。

### 2.3 关键约束：「改任一层 seed 路径，下游必变」现在满不满足

**不满足。** 这是本文最重要的一条结论，证据如下。

派生链要成立，每一层的随机流必须用**父层的 seed** 开，不能跳回根 seed。现状：

| 层 | 开流用的 seed | 位置 |
|---|---|---|
| L0 MetaPhysics | `recipe.seed`（根） | `layers/meta.rs:191-196` |
| L1 Celestial | `recipe.seed`（根） | `layers/celestial.rs:488-489` |
| L2 Geology | `recipe.seed`（根） | `layers/geology.rs:208` |
| L3 Climate | `recipe.seed`（根） | `layers/climate.rs:681-682` |
| L4 Biosphere | `recipe.seed`（根） | `layers/biosphere.rs:510` |
| L5 Civilization | `recipe.seed`（根，经 `layer_key` 直拼） | `layers/civilization.rs:500-505` |
| L6 Narrative | **不开随机流**（只有计数推导） | `layers/narrative.rs:120-126` |

而唯一走派生的地方在 `universe.rs`（索引路径，不经过 `pipeline::generate`）：

```text
universe.rs:415  world_seed_of_single_star(u) = derive_star_seed(u.as_world_seed(), 0)
universe.rs:656  build_system: world_seed = derive_star_seed(seed.as_world_seed(), index)
```

**推论**：只改 `derive_cosmos_seed` 或 `derive_large_scale_seed`，`generate()` 产出的 `WorldOutput` **一个字节都不会变**，因为七层没有一层读那两个值。「下游必变」在 S3/S4 内部成立（改 star seed → planet seed 变），一跨到 L2–L6 就断。

**这就是 R2 的真实工作量**：不是加常量，是把表格里那七行的 `recipe.seed` 换成各自的层 seed：

```text
root ─→ cosmos(S0) ─→ large_scale(S1) ─→ galaxy(S2) ─→ star(S3) ─→ planet(S4)
                                                          │
                                                          ├─→ L0..L6 各自用「本层 seed」开流
```

其中 L0 用 cosmos、L5 用 civilization seed、L6 用 narrative seed，L2–L4 用 planet seed。

**一个必须提前承认的后果**：这一步会让 33 个世界的内容**真的改变**（不是元数据，是物种数、气候带、文明阶段全变）。`just world-golden` 会红 33 个 `output_blake3`，`tests/population/baseline.json` 的 5 个 `state_hash`（58/103/163/223/278/333 行）也可能红。后者不在 `just verify` 里（`justfile:154` 明说不进 verify），但要在 job 里明确「未跑」而不是「已通过」。

### 2.4 如果要加新层，旧 world_seed 会派生出不同的世界：怎么写清版本处理

**结论：这是破坏性变更，按「拒绝 + 明确报错」，不做迁移。**

`crates/world-gen/src/version.rs` 已经把规则写死了（第 8–15 行）：*「同一 seed 在不同 generator version 下产出不同世界，这正是它成为新版本的理由。唯一可接受的行为是 `require_current` 拒绝版本不符，本 crate 故意没有『照算一遍』的入口。」*

所以处理方式是一条流程，不是一段代码：

1. `CURRENT` 2 → 3（`version.rs:29`），并在该常量的文档注释里追加一行说明（现有格式见 `output.rs:25-28` 对 1→2 的记录惯例）。
2. 旧 `WorldOutput` / 旧 manifest 的 `generator_version = 2` 会被 `verify_version`（`output.rs:83-85`）与 `pipeline.rs:71-73` 的生成前门禁拒绝，错误是 `GenError::GeneratorVersionMismatch { found, expected }`。
3. job 的 `verification.md` 里写清：**旧 seed 2 版世界不可读、不迁移、不重算**，用户若要同一世界必须用旧 build 打开；这是 docs/13 §10「风险与回滚」接受的代价。
4. **不要**写 migrator。写 migrator 意味着要冻结旧的整条派生链与旧的七层内容实现，本仓没有任何旧版本代码保留机制，做了一个也验证不了。

**SPEC 缺口（要人拍板的一条）**：`docs/14:192` 写 R2 时「`SchemaVersion` 不变（`WorldState` 布局未动）」。这条只有在 provenance 不进 `WorldState` 时成立。如果实现时有人顺手把 provenance 塞进 `WorldMeta`，`SchemaVersion` 就必须 22 → 23，`crates/world-store/src/snapshot.rs:86` 的 `SUPPORTED_SCHEMA_VERSIONS = &[22]` 也要改，而 R4 刚升到 22。**建议：本批严守 docs/14 的边界，provenance 只进 `WorldOutput`。**
## 3. provenance 段怎么加

### 3.1 已有积木（R1 交付）

`crates/world-domain/src/provenance.rs` 已经提供全部零件，**R2 不需要改 world-domain**：

| 类型 | 行号 | 说明 |
|---|---|---|
| `DataClass` | `provenance.rs:22-32` | `Real=0 / Seeded=1 / Hybrid=2` |
| `Authority` | `provenance.rs:34-48` | `Measured=0 > Official=1 > AuthorSet=2 > Simulated=3 > Procedural=4` |
| `SourceRef` | `provenance.rs:62-99` | 非空、≤256 字符、无控制字符 |
| `Resolution` | `provenance.rs:102-139` | 自由文本，≤64 字符 |
| `ObservedOn` | `provenance.rs:145-204` | 公历三元组，构造即校验 |
| `SeedFingerprint` | `provenance.rs:228-273` | 256 位；`from_u64` 兼容 64 位，`from_root_seed` 留给 256 位根种子 |
| `Provenance` | `provenance.rs:279-497` | 七字段 + `validate()` 跨字段规则 |

`Provenance` 的字段（`provenance.rs:280-288`，**这就是编码序，只能追加**）：

```text
class: DataClass
authority: Authority
source: Option<SourceRef>
seed: Option<SeedFingerprint>
resolution: Resolution
version: u16
observed_on: Option<ObservedOn>
```

校验规则（`provenance.rs:447-496`）已经强制出正确形状：REAL 必须有来源、不能带种子；SEEDED 必须有种子、不能带观测日期、权威只能是 Simulated/Procedural；HYBRID 两者都要。**直接用，不要另写一套。**

### 3.2 provenance 段的字段清单

`docs/13:195` 与 `docs/09` OPEN-36（第 303 行）都定了粒度：**逐层/逐数据集，不逐值**；只有 REAL 校准表才逐值记。

据此设计一个新类型，放在 `crates/world-gen/src/output.rs`（或新建 `crates/world-gen/src/provenance_section.rs`，二选一，建议后者以免 output.rs 超 600 行）：

```text
pub struct WorldProvenance {
    pub schema: u16,                 // 段自身版本，从 1 起；改结构时 +1
    pub layers: Vec<LayerProvenance>,// 按 Layer 顺序，长度固定 7（L0..L6）
    pub datasets: Vec<DatasetProvenance>, // 内容包/规则集等非层数据源
    pub seed_chain: SeedChain,       // S0..S7 每层的指纹，见 3.4
}

pub struct LayerProvenance {
    pub layer: Layer,                // crate::types::Layer，L0..L6
    pub provenance: Provenance,      // 复用 world-domain 的类型
    pub resolution: &'static str,    // 语义化："planet" / "zone" / "settlement"
}

pub struct DatasetProvenance {
    pub id: String,                  // "content_pack" / "ruleset" / "calibration"
    pub provenance: Provenance,
    pub version: u32,                // 内容包 dataset_version 等
}
```

**每个 LayerProvenance 的取值（这就是实现者要填的表）**：

| 层 | class | authority | source | seed | resolution | 依据 |
|---|---|---|---|---|---|---|
| L0 MetaPhysics | Seeded | Simulated | — | S0 指纹 | `universe` | 纯程序化 |
| L1 Celestial | Seeded | Simulated | — | S3 指纹 | `star_system` | 纯程序化 |
| L2 Geology | Seeded | Simulated | — | S4 指纹 | `planet` | 纯程序化 |
| L3 Climate | Seeded | Simulated | — | S4 指纹 | `climate_zone` | 15 个气候码是程序化 |
| L4 Biosphere | Seeded | Simulated | — | S4 指纹 | `species` | 47 个模板来自内容包，但选择是程序化 |
| L5 Civilization | **Hybrid** | AuthorSet | `world-content` 包 id | S7 指纹 | `settlement` | 名称/科技树来自作者内容包，落点是程序化 |
| L6 Narrative | Seeded | Simulated | — | S7 指纹 | `event` | 纯由 L1–L5 推导，无随机流 |

**为什么 L5 是 HYBRID 而 L4 不是**：L4 的物种模板虽然来自内容包，但模板本身没有落进 `WorldOutput`（只有 id 与计数），层内所有数值都是 `Purpose::Species` 抽出来的；L5 的名字走 `NameResolver` 读内容包的 `ChannelId::FactionName`（`civilization.rs:498-509`），落进输出的字符串**直接是作者给的音节拼出来的**。按 `provenance.rs:8-9` 对 HYBRID 的定义（真实骨架 + 程序化补值），L5 属于此类。**这条判断需要实现者在写码时复核内容包的实际贡献比例**，我在只读阶段只能给到这一层。

**为什么 `datasets` 要单独一段而不是塞进 layers**：`WorldOutput.dataset_version`（`output.rs:54`）只记了版本号，没记它是谁；`WorldMeta.content_hash`（`world-sim/src/state.rs:265`）在 `WorldState` 里，生成器侧看不到也不该看。给 `WorldOutput` 一份 `datasets` 是让「这一版世界出自哪份包」这件事在生成物里自洽，不依赖 materialise 再补。

### 3.3 seed_chain 子段

```text
pub struct SeedChain {
    pub root: SeedFingerprint,       // 根 seed 的 256 位指纹
    pub levels: Vec<LevelSeed>,      // 按 S0..S7 顺序
}

pub struct LevelSeed {
    pub scale: Scale,                // S0..S7，新枚举，world-gen 内部
    pub seed: SeedFingerprint,       // 本层实际用的种子指纹
    pub path: u8,                    // 本层用的 level 常量，便于审计派生路径
}
```

**为什么用 `SeedFingerprint` 而不是裸 `u64`**：`provenance.rs:224-227` 的文档注释已经预告了这一步——*「当前 `world-gen` 的种子还是 64 位；`from_u64` 是兼容路径……S0–S7 批次接入 256 位根种子后，改用 `from_root_seed`，并升版本。」* 本批**不**改 256 位（那是另一件事），而是用 `SeedFingerprint::from_u64` 走兼容路径，把类型口子留好。

**为什么 `Scale` 是新枚举而不是复用 `crate::types::Layer`**：`Layer` 是闭集 L0..L6 且**没有宇宙成员**（`universe.rs:45-51` 明确记录了这个缺口，并把 universe 索引的失败归到 `Layer::Celestial`）。S0–S2 在 `Layer` 里无处安放。加一个 `Scale` 枚举（S0..S7）与 `Layer` 并存，不动 `Layer`；两者的映射就是本文件 §1.2 那张表。

### 3.4 这个段进不进快照

**不进。** 逐个环节说清路径：

1. **`WorldOutput` 本身不进 `WorldState`。** `crates/app-api/src/materialise.rs` 把 `WorldOutput` 拆成 `WorldState` 的各个字段：`state.meta.world_seed = output.seed.get()`（第 316 行）、`state.meta.generator_version = output.generator_version`（第 320 行）、`state.meta.dataset_version = output.dataset_version`（第 321 行）。没有一处存整份 `WorldOutput`。
2. **`WorldState` 没有 provenance 字段。** `world-sim/src/state.rs:149-197` 的 12 个字段里没有；`WorldMeta`（`state.rs:244-268`）十个字段里也没有。
3. **快照 = `postcard(WorldState)`。** `world-store/src/snapshot.rs:6-8` 的容器布局，payload 是 `WorldState` 的 postcard 字节；`state_hash = blake3(postcard(state))`（`world-sim/src/projection.rs:163-165`）。`world-store` 里 `GeneratorVersion` **零命中**（grep 空），说明连生成器版本都只是 `WorldMeta` 的一个普通字段而非校验对象。
4. 所以：**加 provenance 到 `WorldOutput`，快照字节一个都不变。**

**但是，有一条隐蔽的连带**，必须在实现时知道：

```text
WorldOutput + provenance 段
  → blake3(postcard(WorldOutput)) 变
  → GeneratedWorld.world_id 变（materialise.rs:15-17, 158-169, 242）
  → state.meta.world_id 变（materialise.rs:315）
  → blake3(postcard(WorldState)) 变
  → state_hash 变
```

即：**快照的格式没变，但每个世界的 `state_hash` 会变**，因为 `world_id` 是内容摘要派生的。这条会影响 `tests/population/baseline.json` 的 5 个 `state_hash`（58/103/163/223/278/333 行），而那个门禁不在 `just verify` 内（`justfile:154` 明确「SLOW, deliberately outside verify」）。

**如果将来要让它进快照**（本文不建议在本批做）：路径是给 `WorldState` 追加字段或给 `WorldMeta` 追加字段 → `SchemaVersion` 22 → 23 → `snapshot.rs:86` 的 `SUPPORTED_SCHEMA_VERSIONS = &[22]` 改 `&[23]` → 所有既有快照被拒。这正是 `docs/14:192` 说 R2「`SchemaVersion` 不变」的原因，也说明**本批越界改快照的代价远大于收益**。真正需要「快照里能查到出处」的是 R5 的参数包冻结（`docs/13:240`），不是 R2。

### 3.5 world-golden（234 条）会不会因 provenance 而变

**会变，而且必然变。** 逐条说清：

```text
金样文件 = 1 行 header + 33 世界 × 7 字段 + 2 行汇总 = 234 行
           （tests/world-golden/src/lib.rs:84-95 的 EXPECTED_VECTOR_COUNT 公式）
```

每个世界的 7 个字段（`lib.rs:101-109`）：`output_blake3`、`generator_version`、`dataset_version`、`biosphere`、`civilization`、`narrative`、`feedback`。

| 字段 | 33 行会不会变 | 为什么 |
|---|---|---|
| `output_blake3` | **全变（33 行）** | 它 `= blake3(postcard(WorldOutput))`；`WorldOutput` 追加字段 → postcard 字节变（`output.rs:12-17` 的编码序规则） |
| `generator_version` | **全变（33 行）** | 2 → 3 |
| `dataset_version` | 不变 | 内容包没改 |
| `biosphere` / `civilization` / `narrative` / `feedback` | **只加 provenance 时不变；加种子链后可能变** | 这四个是人工可读计数器，只反映内容 |

所以：**只做 provenance 段 + 版本升档 → 234 行里 66 行变**（33 个 `output_blake3` + 33 个 `generator_version`），其余 168 行不动。这正好是「金样还剩下诊断价值」的证明：digest 告诉你变了，计数器告诉你**哪一层没变**。

**如果 R2 同时改了种子链接线（§2.3），那 33×7 = 231 行全变**，因为七层的内容真的换了种子的消费者。

**必须同步重钉的第二处**：`tools/dev/worldctl/tests/golden.rs:130` 的 `realistic_earth_seed_one_matches_the_golden_digest` 直接读同一个金样文件并比对 `output_blake3`（`:57-68`、`:156-168`），金样一变它就红。它在 `just test-replay`（`justfile:141`）里。

**还有一个不对齐的点要指出来**：`tools/dev/worldctl/src/manifest.rs:228` 的单测里硬编码了 `generator_version: 1`，而当前实际是 2。那个测试只验证 JSON round-trip，不校验真实版本，所以它**现在就是陈旧但不红**的。升到 3 之后它依然绿，但会更误导。建议顺手改成从 `world_gen::version::CURRENT_GENERATOR_VERSION` 取，或至少在注释里说明它是构造样例、不是当前版本。

## 4. GeneratorVersion 升档的连锁

### 4.1 版本号本身

`crates/world-gen/src/version.rs:29`：`pub const CURRENT: GeneratorVersion = GeneratorVersion::new(2);`

历史（`version.rs:24-28`）：1 是初版，2 是 JOB-0064 给每个气候带加了世界格点坐标。本次升到 **3**。

### 4.2 全仓引用清单（带行号）

| 位置 | 行号 | 作用 | 升档后行为 |
|---|---|---|---|
| `world-gen/src/version.rs` | 29 | `CURRENT` 常量 | 改成 `new(3)` |
| `world-gen/src/version.rs` | 32 | `CURRENT_GENERATOR_VERSION` 别名 | 自动跟随 |
| `world-gen/src/version.rs` | 39-41 | `is_current` | 自动跟随 |
| `world-gen/src/version.rs` | 51-60 | `require_current` | 自动跟随 |
| `world-gen/src/version.rs` | 71-73 | 单测断言 `>= 1` | 不红（故意不 pin 字面值） |
| `world-gen/src/pipeline.rs` | 71-73 | **生成前门禁** | 传旧版本的调用方被拒 |
| `world-gen/src/pipeline.rs` | 128 | 写入 `WorldOutput.generator_version` | 自动跟随 |
| `world-gen/src/output.rs` | 41 / 83-85 | 字段 + `verify_version` | 自动跟随 |
| `world-gen/tests/pipeline.rs` | 48, 176-232 | 用 `CURRENT` 推导期望值 | 不红（自洽） |
| `app-api/src/materialise.rs` | 320 | `state.meta.generator_version = output.generator_version` | 自动跟随 |
| `world-sim/src/state.rs` | 256, 278 | `WorldMeta.generator_version` 字段 / `ZERO` 默认 | 布局不变 |
| `tools/dev/worldctl/src/commands.rs` | 149, 168 | 写 manifest + JSON 输出 | 自动跟随 |
| `tools/dev/worldctl/src/manifest.rs` | 57, 228 | manifest 字段 / 单测样例值 `1` | **陈旧但不红**，见 §3.5 末 |
| `tools/dev/worldctl/tests/golden.rs` | 181-183 | 比对金样的 `generator_version` 行 | **红** |
| `tests/world-golden/src/lib.rs` | 101-109 | `WORLD_FIELDS` 含 `generator_version` | 结构不变 |
| `tests/world-golden/golden/world-golden.txt` | 4, 11, … | 33 行 `generator_version = 2` | **红（33 行）** |

### 4.3 哪些会红

| 门禁 | 红不红 | 说明 |
|---|---|---|
| `just world-golden`（`justfile:72-73`） | **红** | 33 个 `output_blake3` + 33 个 `generator_version` 行 |
| `just test-replay`（`justfile:139-141`） | **红** | 含 `worldctl --test golden` |
| `just test`（`justfile:114-117`，`cargo test --all-targets`） | **红** | 上面两个都在里面 |
| `just kernel-vectors`（`justfile:298`） | **不红** | `tests/kernel-vectors/golden/kernel-vectors.txt` 钉的是 Philox/Threefry/KAT 与 `domain.envelope.*`，与 `GeneratorVersion` 无关（已核对第 1–8 行与第 41/43 行，用的是 `schema_version: 22`，那是 `SchemaVersion` 不是 `GeneratorVersion`） |
| `just check-assets`（`justfile:297`） | **不红** | 内容包校验不读生成器版本 |
| `just check-boundaries` / `check-generated` / `check-repo-map` | **不红** | 与版本号无关 |
| `tests/population` 基线（不在 verify 内） | **可能红** | `baseline.json` 5 个 `state_hash`；若 provenance 改了 `WorldOutput` 字节 → `world_id` 变 → `state_hash` 变 |
| `crates/world-store/**` | **不红** | `world-store` 内 `GeneratorVersion`/`generator_version` **零命中**（已 grep 确认） |
| `tests/universe_map.rs`（app-api） | 需复核 | 涉及 universe 索引，若同时改种子链可能受影响 |

**恢复绿的方式**：`just world-golden-update`（`justfile:76-77`）重生成，然后人工审 diff；`tests/population` 用其自带的 re-pin 流程。**绝不允许**把 `--check` 改成不比对，那是 `justfile:63` 明令禁止的。

### 4.4 一个已经被 spec 写死的边界

`docs/14:192`：*「`WorldOutput` 与 `GeneratorVersion` 变，`SchemaVersion` 不变（`WorldState` 布局未动）；`world-golden` 必须重钉。」*

这条与 §3.4 的分析一致：provenance 只进 `WorldOutput`，`WorldState` 不动，所以 `SchemaVersion` 停在 22。**如果有人实现时把 provenance 放进 `WorldMeta`，这条 spec 就破了**，需要 22 → 23 并改 `snapshot.rs:86`，且会和 R4 刚升的 22 撞车。
## 5. 实现顺序与风险

原则：**先建立可验证的判别力，再动内容**。每一步都写清「改什么 / 哪步会红 / 怎么恢复绿」。

### 步骤 0：立契约与回滚锚点

- **改**：`jobs/r2-seed-chain/contract.md`（从 `jobs/_templates/contract.md` 拷），登记 CAP 与设计格，写明边界（允许：`crates/world-gen/**`、`tests/world-golden/**`；不改：`crates/world-domain/**`、`crates/world-sim/**`、`crates/world-store/**`）。
- **会红**：无。
- **恢复绿**：不需要。
- **为什么先做**：`AGENTS.md` §2 要求「只登记 CAP 不登记设计格，不允许开工」；且本批会同时动生成器、金样、版本号，没有契约就没有回滚锚点。

### 步骤 1：加 `Scale` 枚举与四个新 level 常量（不动任何消费方）

- **改**：`crates/world-gen/src/seeds.rs` 追加 `COSMOS_LEVEL=3` / `LARGE_SCALE_LEVEL=4` / `GALAXY_LEVEL=5` / `REGION_LEVEL=6` / `CIVILIZATION_LEVEL=7` 与对应的 `derive_*_seed`；新建 `Scale` 枚举（S0..S7）；`lib.rs` 导出。
- **会红**：**无**。pinned 测试 `crates/world-gen/tests/seeds.rs:29-33` 用的是 `derive_universe_seed`（`level=0`），新常量不碰它。
- **恢复绿**：不需要。**这一步必须是零红的**，否则说明碰了既有派生路径，要回退。

### 步骤 2：加 provenance 类型与 `WorldOutput` 字段

- **改**：新建 `crates/world-gen/src/provenance_section.rs`（`WorldProvenance` / `LayerProvenance` / `DatasetProvenance` / `SeedChain` / `LevelSeed`）；`output.rs` **在 `feedback` 之后追加** `pub provenance: WorldProvenance`；`pipeline.rs:127-140` 构造时填值。
- **会红**：`just world-golden`（33 个 `output_blake3`）；`just test-replay`（`worldctl --test golden`）。
- **恢复绿**：`just world-golden-update` → 人工审 diff（应只看到 `output_blake3` 行变，7 个字段里的 4 个计数器与 `dataset_version` 不变）。**审 diff 是这一步的核心交付**，因为它同时验证了「字段只追加、没重排」。
- **注意**：`output.rs:12-17` 明说 postcard 不是自描述的，**只能追加**。放在 `feedback` 之前会让所有既有世界的每个字段错位。
- **注意**：`world-gen` 已 `#![deny(missing_docs)]`（`lib.rs:60`），所有新类型与字段都要中文文档注释。

### 步骤 3：`WorldOutput` 级单测（判别力）

- **改**：`crates/world-gen/tests/` 新增 `provenance_section.rs`：断言 L0–L6 七条齐全、REAL/SEEDED/HYBRID 各自的必填项被 `Provenance::validate` 接受、缺种子/缺来源时构造失败、`seed_chain.levels` 长度是 8。
- **会红**：无（新测试自己先绿，才有资格当判别器）。
- **恢复绿**：不适用。

### 步骤 4：升 `GeneratorVersion` 2 → 3

- **改**：`version.rs:29`；在 `CURRENT` 的文档注释里按既有格式追加一行「3 — R2：种子链分层 + provenance 段」。
- **会红**：`just world-golden`（再 +33 行 `generator_version`）、`just test-replay`、`just test`。
- **恢复绿**：`just world-golden-update`；`cargo test --all-targets` 里若有硬编码 2 的断言要逐个改成从 `CURRENT` 取（`tests/pipeline.rs:48` 已经是自洽写法，可作范式）。
- **为什么 provenance 先于版本号**：provenance 加字段已经让金样红了，版本号是第二次红。分两步做，diff 可分两次审，出问题时知道是哪一步导致的。

### 步骤 5：种子链接线（**本批唯一会改内容的步骤**）

- **改**：七层消费方把 `recipe.seed` 换成各自层 seed —— `meta.rs:191`（L0→S0）、`celestial.rs:488`（L1→S3）、`geology.rs:209`（L2→S4）、`climate.rs:681-682`（L3→S4）、`biosphere.rs:510`（L4→S4）、`civilization.rs:501`（L5→S7）。同时 `pipeline::generate` 需要先算出这条链并往下传（`WorldGenInput` 或 `ResolvedRecipe` 追加字段）。
- **会红**：`just world-golden`（33×7 = 231 行全变）、`just test-replay`、`just test`（含 `crates/world-gen/tests/**` 里所有 pin 了具体数值的层测试，以及 `tests/universe.rs`）。
- **恢复绿**：`just world-golden-update`；层测试里的 pinned 数值需要按新种子重新导出——**这不是「改成实际值」，而是「先确认新值是这一步设计意图的结果，再钉」**。
- **风险最高的一步**。建议单独一个 PR/提交，且**最后做**：前三步都是可逆的元数据改动，这一步是不可逆的内容改动。
- **一个必须先解决的耦合**：`geology.rs:204-213` 的注释写明 L2 与 L1 行星**共用同一个 RNG 元组**（`Planet#n` + `Terrain` + tick 0 + draw 0），所以 L2 的流前缀重复了 L1 的抽样。换 seed 后这个「共享前缀」关系要么保持（L2 继续用 S4 的 planet seed），要么断开（L2 用自己的 key）。**建议保持**：断开会让 L2 的抽样顺序变成一个独立设计问题，超出 R2 范围。

### 步骤 6：回填 144 格 CSV 与文档

- **改**：`docs/15-144-grid-audit.csv` 中 S0–S2 相关行的 `code_evidence`（新增的 `seeds.rs` 行号、金样行号）；`docs/13` §7 R2 的完成度表；`docs/09` OPEN-36 标为已决。
- **会红**：`just check-assets` 若校验 CSV 列数（15 列），需保持列数不变。
- **恢复绿**：按校验器要求补齐。

### 5.1 门禁红绿灯总览

| 步骤 | 会红的门禁 | 需要重钉的基线 |
|---|---|---|
| 0 契约 | 无 | — |
| 1 新 level 常量 | 无 | — |
| 2 provenance 字段 | `world-golden`、`test-replay` | 金样 66 行 |
| 3 单测 | 无 | — |
| 4 版本 2→3 | `world-golden`、`test-replay`、`test` | 金样再 +33 行 |
| 5 种子链接线 | **全部** | 金样 231 行 + `world-gen/tests/**` pinned 值 |
| 6 文档/CSV | `check-assets`（可能） | — |

### 5.2 「只做一半会怎样」

**只做 provenance、不做种子链**（最可能发生的错误路径）：

得到的是一份**假审计**。provenance 段会老老实实填上「L0..L6 都是 SEEDED、种子指纹是 X」，但那个 X 在 §2.3 的现状下**不产生任何影响**——七层实际用的是根 seed，不是段里记的那个层 seed。段里说的和代码做的不是一回事，而 `Provenance::validate` 查不出来（它只查「有没有种子」，查不出「这个种子是不是真的被用了」）。这比没有 provenance 更糟：没有的时候大家知道没有，有的时候会有人拿它当证据。审计价值为负。

**只做种子链、不做 provenance**：

种子链是可用的、可验证的（同 root_seed 同世界哈希、改一层下游必变都能测），但「这个数字是实测还是程序化补的」在生成物里依然无处可查。`docs/13:145` 对 SEEDED 的要求是「必须记 seed 路径」——没有 provenance 段，seed 路径只能靠读代码推，不能从产物审计。**这是缺一条腿，不是错**，可以后补。

**结论：种子链必须先行且必须真接线；provenance 段只有在种子链真接线之后才有意义。** 反过来做「provenance 形状先搭、种子链以后接」是唯一不可接受的一半。

**第二个「只做一半」**：只加 `derive_cosmos_seed` 等函数、不改编排（即 §2.3 那七行不改）。这会得到一个「有 S0–S7 目录、下游完全不变」的形态。它满足「有目录」，但**公然违反 R2 出口的「改任一层 seed 路径，下游必变」**。如果因为排期要做这个降级，必须在 job 的 `verification.md` 里写成「未达成出口项」，不能写成「已完成」。

## 6. 拿不准的地方

写清楚，不编：

1. **L4 该判 SEEDED 还是 HYBRID**。物种模板来自内容包（作者数据），但落进 `WorldOutput` 的只有 id 与计数，具体数值是 `Purpose::Species` 抽的。按 `provenance.rs:8-9` 的字面定义，「真实骨架 + 程序化补值」也说得通。我倾向 SEEDED（因为骨架没进输出），但这是判断题，应由实现者在写码时按实际数据流定，并写进契约。

2. **S0–S2 用「统计代理」到底要落哪些字段**。`docs/09` OPEN-37 只定了「目录 + 统计代理，不做全 N 体；S0 只给年龄/红移/CMB 温度」，没有定字段清单。设计卡片给的是 `t, z, CMB`（S0）、纤维/空洞/晕（S1）、`SFR(t)` 与 `ra/dec`（S2），但那是设计意图不是 schema。**本文的 `SeedChain.levels` 只要求每层一个指纹，不要求 S0–S2 有内容结构**——这是有意的最小化，把内容结构留给 R7b（`docs/13:253-254`）。如果实现者认为 R2 就该有 S0–S2 的占位结构体，那是扩范围，需要重新定契约。

3. **`SeedChain.path` 用 `u8` 存 level 常量是否够用**。level 目前 0..7，够。但如果将来 S 编号与 level 编号彻底脱钩（比如插入新 level），这个字段会失去审计价值。备选是用 `&'static str` 存路径名，代价是编码变长。我倾向前者（`u8`），因为 `seeds.rs` 的 level 常量本身就是那张表。

4. **`tests/population/baseline.json` 会不会红，我没跑所以不敢断言**。逻辑链是「provenance 改 `WorldOutput` 字节 → `world_id` 变（`materialise.rs:15-17`）→ `state.meta.world_id` 变 → `state_hash` 变」，每一步都有代码依据，但那条门禁不在 `just verify` 内（`justfile:154`），并且它测的是 1,000 居民 1,000 tick 的长时间行为。**实现者必须实跑确认，不能引用我的推理当结论。**

5. **`tests/kernel-vectors` 我判断不会红**，依据是金样内容（前 8 行是 Philox/Threefry KAT，第 41/43 行是 `domain.envelope.*` 且带 `schema_version: 22`，那是 `SchemaVersion`）。但我没有逐行读完整个文件，若其中某行嵌了 `WorldOutput` 的摘要，判断就要修正。

6. **设计包 S0–S2 只有统计代理占位，没有可实现的物理口径**。这是事实不是判断：设计包的技术说明（`世界引擎-技术说明.md:12`）明写「不是……宇宙/星系生成」，先看这个（`世界引擎-先看这个.md:45`）明写「那部分目前只有设计，没有代码」，设计卡对应的 17 个格是 D1 或 D2 交互层。**任何把它说成「已实现物理」的表述都是错的。**

## 7. 读过的关键文件与行号

| 文件 | 读到的行 | 用途 |
|---|---|---|
| `docs/13-world-engine-core-rewrite.md` | 30–130, 174–260 | 尺度映射 §4.1、尺度覆盖 §4.4、R0–R7 批次与 R2 范围 §7 |
| `docs/14-execution-spec-v2.md` | 187–199 | R2 的允许改文件、版本影响、验收命令、回滚 |
| `docs/09-open-decisions.md` | 303–304 | OPEN-36 provenance 粒度、OPEN-37 S0–S2 深度 |
| `docs/15-144-grid-audit.csv` | 1–4, 20–55 | 表头 15 列；S1/S2 全 16 行的 `code_evidence` |
| `crates/world-gen/src/seeds.rs` | 全文 168 行 | 派生原语、三条 level 常量、pinned 语义 |
| `crates/world-gen/src/output.rs` | 全文 92 行 | `WorldOutput` 12 字段、编码序规则、`verify_version` |
| `crates/world-gen/src/version.rs` | 全文 93 行 | `CURRENT = 2`、`require_current`、版本拒绝规则 |
| `crates/world-gen/src/pipeline.rs` | 40–150 | 生成主流程、版本门禁、七层的种子来源 |
| `crates/world-gen/src/universe.rs` | 1–120, 370–430, 630–690 | `UniverseSeed`、`world_seed_of_single_star`、`build_system` |
| `crates/world-gen/src/layers/mod.rs` | 1–140 | 层↔entity↔purpose 分配表、`layer_key`、`Draws::open` |
| `crates/world-gen/src/layers/meta.rs` | 42–106, 185–210, 239 | L0 字段与种子 |
| `crates/world-gen/src/layers/celestial.rs` | 470–500 | L1 用根 seed 开流 |
| `crates/world-gen/src/layers/geology.rs` | 200–216 | L2 用根 seed + 与 L1 共用流前缀 |
| `crates/world-gen/src/layers/climate.rs` | 681–682 | L3 用根 seed（两条流） |
| `crates/world-gen/src/layers/biosphere.rs` | 500–516 | L4 用根 seed |
| `crates/world-gen/src/layers/civilization.rs` | 495–515 | L5 直接用 `recipe.seed.get()` 拼 key |
| `crates/world-gen/src/layers/narrative.rs` | 110–150 | L6 结构体，无随机流 |
| `crates/world-gen/src/types.rs` | 147–210 | `Layer` 闭集 L0..L6，无宇宙成员 |
| `crates/world-domain/src/provenance.rs` | 1–600 | `DataClass`/`Authority`/`Provenance`/`SeedFingerprint` 全套 |
| `crates/world-domain/src/version.rs` | 1–80 | `GeneratorVersion` 是 `u32_version!` |
| `crates/app-api/src/materialise.rs` | 1–90, 140–170, 315–321 | world id 派生、`output_digest`、`WorldMeta` 落点 |
| `crates/world-sim/src/state.rs` | 149–197, 240–285 | `WorldState` 12 字段、`WorldMeta` 10 字段 |
| `crates/world-sim/src/projection.rs` | 150–176 | `state_hash = blake3(postcard(state))` |
| `crates/world-store/src/snapshot.rs` | 1–120 | 容器布局、`SUPPORTED_SCHEMA_VERSIONS = &[22]` |
| `tests/world-golden/src/lib.rs` | 1–150 | 金样结构：11 原型 × 3 seed、7 字段、234 行公式 |
| `tests/world-golden/golden/world-golden.txt` | 1–12 | 实际头行与字段值 |
| `tests/kernel-vectors/golden/kernel-vectors.txt` | 1–8, 41–43 | Philox/Threefry/envelope，确认与生成器版本无关 |
| `tools/dev/worldctl/src/commands.rs` | 140–175 | manifest 写 `generator_version` |
| `tools/dev/worldctl/src/manifest.rs` | 200–236 | 单测硬编码 `generator_version: 1` |
| `tools/dev/worldctl/tests/golden.rs` | 30–210 | 读同一金样文件比对 6 个字段 |
| `justfile` | 63–77, 84–95, 114–141, 288–301 | `world-golden`、`lint`、`test`、`test-replay`、`verify` |
| `docs/design/world-engine-20261124/世界引擎-设计卡片.md` | 7–45 | S0/S1/S2 的设计卡 |
| `docs/design/world-engine-20261124/世界引擎-技术说明.md` | 1–60 | 「不是：……宇宙/星系生成」 |
| `docs/design/world-engine-20261124/世界引擎-先看这个.md` | 45 | 「那部分目前只有设计，没有代码」 |
| `docs/design/world-engine-20261124/世界引擎-设计交接.md` | 25, 34, 105, 139 | 生成链定义、明确不做全 N 体 |
