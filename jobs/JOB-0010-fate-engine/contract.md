# JOB-0010 命理引擎（第一批切片：确定性八字 + 紫微核心）

- 状态：in progress —— **第一批切片已交付（2026-11-16，53 测试全绿，见 §8 收口裁决）**；**第二批切片（易经推导世界：六爻起卦 + 卦象→配方）已交付**（2026-11-16，`fate-engine` 71 passed / `world-gen` 188 passed，见 `verification.md` §10）；**第三批切片（变卦演化 + 梅花易数，CAP-074 剩余两条缺口）已交付**（2026-11-16，`fate-engine` 88 passed / `world-gen` 198 passed，`world-golden` 234 向量 0 变化，见 `verification.md` §11）；**CAP-074 整体判定仍为「部分」**（朱熹变占法断辞选取、Q6 超立方体纪元演化、共振乘数、卦象进 `generate` 的上层集成、CAP-097 命盘导出均缺，逐条见 §11.9）；西方占星、神煞、合婚、三元属后续切片
- owner：主理人 + f1-fate-core（第一批）、f2-yijing（第二批）、u-yijing（第三批：变卦 + 梅花易数）
- 回滚点：`05a1593`

## 1. 目标

把 `<legacy-repo>\packages\fate-legacy` 与 `packages\fate-core` 里**真正在跑**的命理算法搬成一个纯函数 crate，输入是「出生时刻 + 地点」，输出是可被 app-api 投影、可被金样钉住的命盘。本切片只做 **CAP-073 的八字与紫微**；西占、神煞、合婚、易经起卦（CAP-074）留后续切片。

| CAP | 能力 | 本切片交付 |
| --- | --- | --- |
| CAP-073 | 八字、紫微、西占、神煞、合婚、三元 | **八字（四柱 + 五行计数）与紫微（十二宫骨架 + 主星布星）**；西占/神煞/合婚/三元不做 |
| CAP-074 | 易经起卦、世界卦、卦象映射 | 不做（`h2-iching` 的决策报告未定稿） |

## 2. 取证来源（必须逐条对照，不许自创算法）

- 八字：`<legacy-repo>\packages\fate-core\src\bazi*`、`...\fate-core\src\{sanyuan,shenshaSemantics}.ts`（后者本切片只读不实现）
- 紫微（**布星算法**）：`<legacy-repo>\packages\fate-legacy\src\core\ziwei\ZiweiEngine\{utils,constants,core}.ts` —— `utils.ts` 的 `computeDestinyPalace`/`computeBodyPalace`/`getWuxingJu`/`getZiweiPosition`/`getTianfuPosition`/`getZiweiStarPositions` 与 `core.ts` 的 `computeZiwei` 是真正的排盘；`constants.ts` 提供 `NAYIN_ELEMENT`/`WUXINGJU_MAP`/`ZIWEI_STAR_OFFSETS`/`TIANFU_STAR_OFFSETS`/`PALACE_NAMES`。
- 紫微评分（**本切片不实现，只作为后续 CAP-072/073 的输入说明**）：`<legacy-repo>\packages\fate-legacy\src\core\ziwei\destinyScore\{core,judgments,constants,types}.ts` 是 `scoreDestiny`/`BRIGHTNESS_SCORE`/`SIHUA_SCORE`/`ASPECT_PALACE_MAP` 一类的**打分**代码，不含排盘。原契约把这一路径写成布星来源是笔误，已在本行更正。
- 西占（本切片仅作对照，不实现）：`<legacy-repo>\packages\fate-legacy\src\core\western\*`

**报告里必须写清**：每个公式对应旧文件的哪一行；旧实现里的哪些行为是 bug 或有歧义（例如月份边界、真太阳时、闰月处理），你的处理方式与理由。

## 3. 非目标

- 不做西占/神煞/合婚/三元/易经；不做报告渲染；不做导出（CAP-097 属 0010 后续切片 + 0013）。
- 不碰 `world-sim`/`app-api`/`studio`/`world-gen`；不新增 `EntityKind`；不改 `docs/**`、`jobs/**`、`justfile`、根 `Cargo.toml`（主理人接线）。

## 4. 所有权

- 可写：`crates/fate-engine/src/**`（全部新建）、`crates/fate-engine/tests/**`（新建）。
- 只由主理人改：`crates/fate-engine/Cargo.toml`（依赖已冻结为 `world-domain` + `serde` + `thiserror`；**不得**加 `chrono`、`rand`、`tokio`）。

## 5. 冻结接缝

```rust
/// A moment and place of birth, in the world's own calendar.
pub struct BirthInput {
    pub world_id: WorldId,
    pub local: LocalDateTime,     // world-domain::calendar
    pub clock: WorldClock,        // world-domain::calendar
    pub longitude_east_milli: i32,  // thousandths of a degree, [-180_000, 180_000]
    pub latitude_north_milli: i32,  // thousandths of a degree, [-90_000, 90_000]
}

pub struct FateChart {
    pub input: BirthInput,
    pub bazi: BaziChart,
    pub ziwei: Option<ZiweiChart>,   // None when the calendar cannot place a birth hour
}

pub struct BaziChart {
    pub year_pillar: Pillar,   // stem + branch, both u8 codes with as_str()
    pub month_pillar: Pillar,
    pub day_pillar: Pillar,
    pub hour_pillar: Pillar,
    pub element_counts: [u16; 5],  // wood, fire, earth, metal, water
}

pub struct Pillar { pub stem: u8, pub branch: u8 }

pub struct ZiweiChart {
    pub palaces: Vec<Palace>,       // exactly 12, index 0 = 命宫
    pub body_palace: u8,            // 0..=11
}

pub struct Palace { pub index: u8, pub name: &'static str, pub stars: Vec<&'static str> }

pub fn compute_chart(input: &BirthInput) -> Result<FateChart, FateError>;

pub enum FateError {
    InvalidLongitude { value: i32 },
    InvalidLatitude { value: i32 },
    Calendar(CalendarError),
    NotImplemented { feature: &'static str },   // for ziwei when unsupported
}
```

**确定性红线**：纯函数，无 IO、无时钟、无浮点进结果、无 `HashMap` 迭代顺序依赖；`compute_chart` 对同一 `BirthInput` 必须逐字节可复现（用 postcard 字节比）。整数运算一律用 `i64`/`u32`，中间量需要分数时用 `world-domain` 的定点风格手写整数演算，**不许** `f64` 进 `FateChart`。

## 6. 验收命令

```powershell
$env:CARGO_TARGET_DIR='<repo>\.tmp\target-f1'
cargo test -p fate-engine --all-targets     # 0 失败；测试数 >= 25
cargo clippy -p fate-engine --all-targets --all-features -- -D warnings  # 0
cargo fmt -p fate-engine -- --check                                      # 0
cargo doc -p fate-engine --no-deps                                       # 0 警告
```

必须有的测试（名字可改，语义不可少）：

1. 已知八字判例至少 6 例（用公开的万年历判例，报告里给出来源），四柱逐字相等。
2. 同一 `BirthInput` 调 100 次，postcard 字节全等。
3. 十二宫数量恒为 12，`body_palace` 在 0..=11，主星不重复。
4. 闰月/月末/子时跨日这些边界各一例，行为与报告里声明的处理方式一致。
5. 经度/纬度越界一律 `Err`，不静默夹取。

变异必须做（私有 target `<repo>\.tmp\f1-mut`）：改一个节气常数、改一次支序推进、改一次紫微布星起点，各让至少一个测试变红，贴原始失败文本。

## 7. 报告要求

- 旧文件 → 新函数的对照表（文件:行 → 函数名）。
- 判例来源清单（哪本书/哪个公开万年历），并**明确说明这些判例是外部数据，不是自我生成的**。
- 三类未验证项要单列：真太阳时是否启用、闰月策略、历法超出 `WorldClock` 支持范围时的行为。

## 8. 第一批切片收口裁决（2026-11-16，主理人）

`f1-fate-core` 交付 53 个测试、五道门禁 exit 0，已并入真树（`crates/fate-engine` 进 `members`，`boundary-check` 报 `modules_present=24 packages=20`）。下列 8 条是它上报的契约歧义与我的裁定，**后续切片不得推翻**，要改就回第 0 步改契约。

| # | 歧义 | 裁定 |
| --- | --- | --- |
| 1 | §4 说 `Cargo.toml` 由主理人建，但 crate 不存在 | 授权它建。依赖已复核为 `world-domain` + `serde` + `thiserror` 三项，无 `chrono`/`rand`/`tokio`/`f64` 库。§4 该行现在读作「依赖冻结，谁建都要照这个清单」 |
| 2 | §2 紫微取证来源误引 `destinyScore/**` | **契约错，已在上面的 §2 更正**：布星在 `ZiweiEngine/{utils,constants,core}.ts`，`destinyScore/**` 是打分代码。它的移植是对的 |
| 3 | §6 要求「postcard 字节相等」但 postcard 不在允许依赖内 | 裁定按它做的办：确定性基线用 `tests/common/mod.rs` 的**手写规范字节编码**（字段定序、整数小端变长、`&'static str` 带 UTF-8 长度前缀）。语义等价、字节格式不同，且**只用于测试**。§6 该条现在读作「同一输入的规范字节全等」，实现方式由 crate 自己定 |
| 4 | `element_counts: [u16;5]` 装不下含藏干 0.5 的 `countWuXing` | 裁定**只用 `countWuXingSimple`**（天干 + 地支本气各 1，总和恒 8），并有测试 `element_counts_always_sum_to_eight` 钉住。带藏干权重的口径需要分数，属后续切片（若要，必须新字段或新类型，不许改现有字段语义） |
| 5 | 冻结 API 无 `ziRule` 参数 | 裁定硬编码旧工程默认 `"standard"`（晚子时日柱进次日），并把它写成测试 `late_zi_standard_sect_keeps_day_pillar_on_next_day`（含 sect1/sect2 的对照值）。要支持 `"split"` 必须新增参数或新入口，不许悄悄改默认 |
| 6 | 冻结 API 无性别字段，紫微大限方向无法按「阳男阴女」 | 裁定本切片不做大限，只做十二宫与主星；`ziwei::ziwei_from_solar_proxy(..., forward)` 的 `forward` 由调用方给，当前取「阳干顺行、阴干逆行」。性别字段要等真正的宫位/大限切片一起加 |
| 7 | 紫微需农历月日，输入只有世界历 | 裁定接受**代理农历**（节令月 + 从本节气起算点按平均日行 `0.9856°/日` 的整数日），并必须在模块文档与验证记录里写明：真实定气间隔是 14.7~15.7 天，故**节气交节日附近紫微落宫可能差 1 天**；闰月归基月。这是本切片已知误差，不是 bug |
| 8 | `FateChart.ziwei` 的 `None` 分支不可达 | 裁定**保留 `Option`**（冻结形状不动），并明确：本切片所有通过校验的输入都返回 `Some`；不可安置的情形走 `NotImplemented { feature }`（非 24 小时日长 / 年长非 365·366）。`None` 是给后续「世界历可表达但命理不可安置」的情形预留的，**不得**为了让它可达而伪造一个触发条件 |

另有两条我在验收时确认、必须写进后续切片的前置事实：

- **八字路径的节气分界是 `astro.rs` 的硬编码分支链，不读 `TERM_LAMBDAS`**；`TERM_LAMBDAS` 只被紫微代理农历日使用。它交付时正是靠这一点发现了「常数表存在 ≠ 常数表被覆盖」，并补了 `ziwei_proxy_lunar_day_follows_solar_term_table`。后来者若把八字改成查 `TERM_LAMBDAS`，必须同时给出与该表等价的证明，否则金样与 53 个测试全部失去意义。
- **真太阳时只做到「整小时经度时差」**（`round(经度/15) − 时区小时`），**没有均时差**（真实偏差最大约 ±16 分钟）。若要引入均时差，属于改变输出的变更，必须重出所有八字判例并说明哪些命例的时柱会变。

## 9. 第二批切片：易经推导世界（CAP-074 / CAP-011 的易经部分，2026-11-16 冻结）

依据：`.tmp/iching/REPORT.md`（260 行，对旧 `<legacy-repo>` 的逐行取证）。该报告结论是「旧功能不是 vaporware：从 UI 一路接到世界生成，17 个测试；移植需读 1511 行中的约 255 行（纯查表 + 5 个分支，无 IO/时间/状态）」，并实测**不需要新增 `Archetype` 变体、不需要动 `WorldOutput`，因此 234 条 world-golden 向量 0 字节 churn**。

### 9.1 职责切分（主理人裁定，先读完再动手）

卦象算法与「卦 → 世界配方」的映射**分开住**，谁也不依赖谁：

- **`crates/fate-engine`**：掷卦与卦象。输入 `seed: u64` + `CastingMethod`，输出 `HexagramReading`（六爻、文王序 1..=64、上/下卦与五行）。**不引用 `world_gen`**（`docs/02` 的判定表把易经算法判给 `fate-engine`，而 `fate-engine` 的依赖按 §4 冻结在 `world-domain` + `serde` + `thiserror`）。
- **`crates/world-gen`**：`Recipe::from_hexagram(facts: HexagramFacts) -> Result<Recipe, ConfigError>`。`HexagramFacts` 是**纯数据**（不是 `fate-engine` 的类型），所以 `world-gen` **不需要**依赖 `fate-engine`，两个 crate 之间**没有新增依赖边**。调用方（未来的 app-api / worldctl）负责把 `HexagramReading` 转成 `HexagramFacts`。

理由：`Recipe` 是 `world-gen` 的类型，把映射写进 `fate-engine` 会让它反向依赖生成器；让两个 crate 凭一个 6 bool + 1 u8 + 1 u64 的纯数据结构握手，既保住 `fate-engine` 的叶子地位，也守住「一个事实只有一个家」。

### 9.2 冻结接缝

```rust
// crates/fate-engine/src/yijing/mod.rs
pub enum CastingMethod { Yarrow, Coins }        // 默认 Yarrow，与旧工程一致

pub struct HexagramLine { pub position: u8, pub yang: bool, pub changing: bool }  // position 1..=6

pub struct HexagramReading {
    pub seed: u64,
    pub method: CastingMethod,
    pub lines: [HexagramLine; 6],   // position 1..=6，按位置排序
    pub primary_index: u8,          // 文王序 1..=64
    pub upper_trigram: u8,          // 0..=7
    pub lower_trigram: u8,
    pub primary_element: u8,        // 0..=4，与五行顺序 wood/fire/earth/metal/water 一致
}

pub fn cast_hexagram(seed: u64, method: CastingMethod) -> HexagramReading;

/// 只读表。
pub fn trigram_name(trigram: u8) -> &'static str;
pub fn hexagram_name(primary_index: u8) -> &'static str;
```

```rust
// crates/world-gen/src/hexagram.rs
pub struct HexagramFacts {
    pub seed: u64,
    pub primary_index: u8,        // 1..=64
    pub line_yang: [bool; 6],     // 索引 0 = 初爻（position 1）
}

pub fn from_hexagram(facts: HexagramFacts) -> Result<WorldRecipe, ConfigError>;
```

### 9.3 映射规则（唯一权威是旧 `trigramWorldTable.ts:78-136`，必须逐条对照）

| 规则 | 旧行 | 语义 |
| --- | --- | --- |
| 原型 | `:88` | `HEXAGRAM_ARCHETYPE_OVERRIDE[primary_index] ?? profile.archetype`；**64 卦多对一映射到现有 11 个 `Archetype`，不新增变体** |
| 资源丰裕度 | `:91-93` | `abundance = base + LOWER_ADJUST[lower]; if line_yang[1] { abundance += 0.2 }; clamp(0.2, 2.0)`（**索引 1 = 二爻**） |
| 魔法/灵气 | `:96-101` | `if line_yang[2] { has_magic_essence = true; mana = max(mana, 0.35) }`（三爻） |
| 天道秩序 | `:104-105` | `determinism = if line_yang[4] { Strict } else { profile.determinism }`（五爻）；`fate_anchors = determinism != Statistical` |
| 规模 | `:125` | `narrative_zoom = if line_yang[5] { Global } else { Regional }`（上爻） |
| 其余字段 | `:107-122` | 元物理的 `spacetime`/`matter`/`constants` 取默认，只覆写上面几项；`allow_sapient = true` |

**不许自创算法**：蓍草与铜钱的分布必须照抄旧 `YijingSystem.ts:110-146`；`mulberry32` 必须照抄 `:213-221` 的 32 位截断算术（`a = (a + 0x6d2b79f5) | 0` 等），否则同 seed 与旧工程不一致，等于换了一套卦。

**注意这里的坑（本行原写错，2026-11-16 由 `f2-yijing` 实证纠正）**：旧文件里那一列 `3/16, 8/16, 15/16, 1` 是**累积阈值**，不是四档比例。真实的每爻比例是 **老阳 3/16、少阳 5/16、少阴 7/16、老阴 1/16**（`YijingSystem.ts` 文件头注释亦如此；`f2-yijing` 实测 60000 爻得 18.97% / 31.13% / 43.67% / 6.24%，误差 <0.2%）。把累积阈值当比例抄，会得到一个永远对不上旧工程的实现。

### 9.4 所有权

可写：

- `crates/fate-engine/src/yijing/**`（新建）、`crates/fate-engine/src/lib.rs`（加 `pub mod yijing;` 与 re-export）
- `crates/fate-engine/tests/yijing*.rs`（新建）
- `crates/world-gen/src/hexagram.rs`（新建）、`crates/world-gen/src/lib.rs`（加 `pub mod hexagram;`）
- `crates/world-gen/tests/hexagram*.rs`（新建）

只由主理人改：`crates/fate-engine/Cargo.toml`、`crates/world-gen/Cargo.toml`、根配置、`docs/**`、`jobs/**`、`justfile`、`docs/dependency-rules.json`、`assets/**`、`tests/world-golden/golden/**`。

**硬约束**：不许给任何 `Cargo.toml` 加依赖（「两个 crate 无依赖边」是本切片的验收项之一）；不许改 `WorldOutput`；不许新增 `Archetype` 变体；不许改 `tests/world-golden` 的任何字节。

### 9.5 必须存在的证明

1. **同 seed 幂等**：同一 `(seed, method)` 连续 100 次 `cast_hexagram` 的规范字节全等（沿用手写规范字节编码，只用于测试）。
2. **64 卦全覆盖**：`primary_index` 1..=64 每个都能给出卦名且 `lower/upper` 与文王序表自洽（无 panic、无 `unreachable!`）。
3. **线与卦一致**：`primary_index` 必须由 `lines` 的上下卦反查得到（与旧 `findHexagram` 同表），**不许**用另一套表算 index 再反填 lines。
4. **抽样分布**：`Yarrow` 下万次抽样，老阳/少阳/少阴/老阴比例分别落在 **3/16 ± 2%、5/16 ± 2%、7/16 ± 2%、1/16 ± 1%** 内（区间只为防 flaky，不是放宽标准）。测试注释里必须同时写下"累积阈值是 3/16、8/16、15/16、1"这一事实，防止后来者再按累积值写断言。
5. **映射确定性 + 可达集合**：同一 `HexagramFacts` 两次 `from_hexagram` 的 `WorldRecipe` 逐字段相等；穷举 64 卦，**可达集合恰为 9 个原型**——`jungle_world`(10)、`desert_world`(9)、`science_fiction`(8)、`realistic_earth`(8)、`high_fantasy`(8)、`ocean_world`(6)、`binary_star`(6)、`ice_world`(6)、`dying_earth`(3)，合计 64。**`low_fantasy` 与 `custom` 永远不可达**，这是旧数据的忠实结果（上卦 8 家族 → 8 个互不相同的 archetype，override 表 12 条只额外引入 `dying_earth`），**不许为了"凑齐 11 个"新造 override 行**（那违反「不许自创算法」）。测试必须钉死"可达集合恰为这 9 个"与"低魔/custom 不可达"两条。
6. **界限**：`primary_index` 为 0、65、66 与 `seed = 0` 必须明确拒绝（`ConfigError::OutOfRange{field:"hexagram.primary_index"}` / `ConfigError::ZeroSeed`，均为既有变体，不许新增变体），**不许 panic**。`line_yang` 是定长 `[bool; 6]`，长度不可表示，不作为边界项。
7. **金样不动**：`cargo run -p world-golden -- --check` 仍 `(234 vectors, …)` exit 0；`cargo run -p kernel-vectors -- --check` 仍 `(3418 bytes, 44 vectors)` exit 0。

### 9.6 验收命令

```
cargo test -p fate-engine --all-targets
cargo test -p world-gen --all-targets
cargo clippy -p fate-engine -p world-gen --all-targets --all-features -- -D warnings
cargo fmt -p fate-engine -p world-gen -- --check
cargo doc -p fate-engine -p world-gen --no-deps
cargo run -p world-golden -- --check
cargo run -p kernel-vectors -- --check
cargo run -p boundary-check -- --rules docs/dependency-rules.json
```

期望全 exit 0；`cargo tree -p fate-engine --depth 1` 里**不得出现 `world-gen`**。

### 9.7 变异（3 条，私有副本 + SHA-256 还原证明）

1. 把二爻写成 `line_yang[2]`（三爻）→ 资源丰裕度测试必须变红。
2. 把 `YARROW_BUCKETS` 四档改成等概率 → 抽样分布测试必须变红。
3. 关掉 `HEXAGRAM_ARCHETYPE_OVERRIDE` 查表（恒返回 `profile.archetype`）→「11 原型全部可达」必须变红。

### 9.8 明确不做

- 西占/神煞/合婚/三元（CAP-070..073、CAP-080）不属本切片，另行排期。
- 不导出 `chart/*.json`（CAP-097 属 JOB-0013 切片 A）。
- 不给 `app-api`/`worldctl` 加「用卦象创建世界」的命令（接线等本切片收口后由主理人做）。
