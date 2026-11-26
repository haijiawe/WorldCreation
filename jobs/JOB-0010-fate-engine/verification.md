# JOB-0010 命理引擎（第一批切片）验证记录

| 项 | 值 |
| --- | --- |
| 判定 | **completed（第一批切片）** |

> **绑定提交：`e78b3e4`**（"Land nine batches: model sidecar, universe, economy, society, cognition, fate, agent, training, release"）。
> §3 的数字是在该提交的工作树上跑出来的；四条收口门禁 —— `just verify`（exit 0）、`just test-replay`（exit 0，4 条金样）、`just test-fault-injection`（exit 0，3/3 窗口 PASS）、`just test-e2e-rebuild`（exit 0，新鲜度门禁通过、真实窗口 `list_worlds` 往返）—— 均在该提交上通过；整仓 `cargo test --workspace --all-targets` 为 1743 passed / 0 failed / 4 ignored。
> 若要在别的提交上引用本文数字，先在那个提交上重跑同一组门禁。任何后续改动（尤其 `crates/world-sim/**`、`crates/world-gen/**`、`crates/world-domain/**`、`assets/content/**`）都要求重跑并把新输出贴回来。

## 1. 结果

- 状态：**completed（第一批切片）**
- 完成时间：2026-11-16
- 对应 contract：`jobs/JOB-0010-fate-engine/contract.md`（含 §8 收口裁决）
- 结论：八字（四柱 + 五行计数）与紫微（十二宫 + 十四主星）已作为纯函数 crate `crates/fate-engine` 落地，53 个测试 + 1 doctest 全绿，五道门禁 exit 0。三条一级命例逐字相等、12 条 `lunar-typescript` 派生判例稳定；紫微用**代理农历**，节气交节日附近可能差 1 天，这是本切片已知误差。西占、神煞、合婚、三元、易经起卦、命盘导出均未交付。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/fate-engine/Cargo.toml` | 新增（12 行） | 新 crate；依赖只 `world-domain` + `serde` + `thiserror` |
| `crates/fate-engine/src/lib.rs` | 新增 232 行 | `compute_chart` 入口、校验顺序、世界历→公历投影、时区折算 |
| `crates/fate-engine/src/astro.rs` | 新增 231 行 | 儒略日、定点 `sin`（7 项 Taylor，i128 微度）、太阳黄经、节气/月支/时支/立春 |
| `crates/fate-engine/src/bazi.rs` | 新增 169 行 | 六步流水线、年/月/日/时柱、五行计数 |
| `crates/fate-engine/src/ziwei.rs` | 新增 228 行 | 命/身宫、五行局、安紫微/天府、十四主星、代理农历 |
| `crates/fate-engine/src/chart.rs` | 新增 165 行 | 冻结 DTO（`BirthInput`/`FateChart`/`BaziChart`/`Pillar`/`ZiweiChart`/`Palace`） |
| `crates/fate-engine/src/constants.rs` | 新增 175 行 | 天干地支、五行表、藏干、`NAYIN_ELEMENT[60]`、`TERM_LAMBDAS`、紫微星序 |
| `crates/fate-engine/src/error.rs` | 新增 29 行 | `FateError` 四变体 |
| `crates/fate-engine/tests/{common/mod,bazi_cases,boundaries,ziwei,api_elements,determinism}.rs` | 新增 1200 行 | 53 个测试；`common/mod.rs` 含手写规范字节编码 |
| `Cargo.toml`（根） | members 加 `"crates/fate-engine",` | 让它进 workspace 与 `check-boundaries` 的图 |
| `docs/03-implementation-plan.md` | JOB-0010 行改「第一批切片」并写证据 | 完成状态只以本文件为准 |

## 3. 实测证据

环境：Windows 11，`rustc 1.96`，`CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-main`，从仓库根执行。

| 命令 | 退出码 | 关键输出 |
|---|---|---|
| `cargo test -p fate-engine --all-targets` | 0 | `lib 0`（测试全在集成）+ `api_elements 9` + `bazi_cases 10` + `boundaries 17` + `determinism 5` + `ziwei 12` = **53 passed / 0 failed** |
| `cargo test -p fate-engine --doc` | 0 | `1 passed` |
| `cargo clippy -p fate-engine --all-targets --all-features -- -D warnings` | 0 | 无 warning |
| `cargo fmt -p fate-engine -- --check` | 0 | 无 diff |
| `cargo doc -p fate-engine --no-deps` | 0 | 0 warning |
| `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | 0 | `boundary-check: OK modules=24 modules_present=24 packages=20 dependency_edges=40 files_scanned=273 violations=0` |
| `cargo check --workspace --all-targets` | 0 | 全 workspace 可编译 |

## 4. 行为覆盖

| 要求（contract） | 结果 | 证据 |
|---|---|---|
| ≥25 个测试 | 通过（53） | 见 §3 |
| 已知八字判例 ≥6 例，四柱逐字相等 | 通过（12 例） | 一级 3 例：1893-12-26 毛泽东 `癸巳 甲子 丁酉 甲辰`、1887-10-31 蒋介石 `丁亥 庚戌 己巳 庚午`、1711-09-25 乾隆 `辛卯 丁酉 庚午 丙子`；二级 9 例来自 `lunar-typescript@1.8.6`（`tests/bazi_cases.rs`）。**无一条自算回填** |
| 同一 `BirthInput` 100 次字节全等 | 通过 | `determinism_100_calls_byte_identical`、`determinism_100_calls_structurally_equal` |
| 十二宫恒 12、`body_palace` 0..=11、主星不重复 | 通过 | `palaces_are_always_twelve_with_canonical_names`、`main_stars_are_unique_and_complete`、`body_palace_follows_published_rule` |
| 闰月/月末/子时跨日各一例 | 通过 | `leap_lunar_month_falls_back_to_base_month`、`month_end_in_leap_year_advances_day_pillar`、`late_zi_hour_rolls_the_day_pillar`、`late_zi_hour_crosses_month_boundary` |
| 经纬度越界一律 `Err`，不夹取 | 通过 | `longitude_out_of_range_is_rejected`、`latitude_out_of_range_is_rejected`、`invalid_longitude_is_an_error_not_a_clamp`、`longitude_is_checked_before_latitude` |
| 五行计数总和恒 8 | 通过 | `element_counts_always_sum_to_eight` + 两条手数合成用例 |
| 流派差异有据可查 | 通过 | `late_zi_standard_sect_keeps_day_pillar_on_next_day`（sect1 日柱进次日 vs sect2 留当日，日柱差一位、时柱相同） |

## 5. 确定性和恢复

- Golden/hash：本切片没有跨 crate 金样工件；确定性由三条测试钉住——100 次调用规范字节全等、100 次调用结构相等、不同输入字节不同（`distinct_inputs_yield_distinct_bytes`）。**没有**把命盘写进 `tests/world-golden`（那批只钉 `WorldOutput`）。
- 回放：无（纯函数，无状态）。
- 存档 round-trip：`tests/common/mod.rs` 的手写规范编码（字段定序、整数小端变长、`&'static str` 带 UTF-8 长度前缀）用于字节比较；`postcard` 不在允许依赖内，见 §6 第 3 条。
- 故障注入：无（无 IO）。
- 未覆盖的边界：见 §7。

## 6. 偏差

1. **契约 §4 说 `Cargo.toml` 由主理人建**，但 crate 当时不存在，子代理按任务书自建。主理人复核依赖为 `world-domain` + `serde` + `thiserror`，无 `chrono`/`rand`/`tokio`，符合冻结清单。
2. **契约 §2 紫微取证来源误引**：`ziwei/destinyScore/{core,judgments,constants,types}.ts` 是**打分**代码（`scoreDestiny`/`BRIGHTNESS_SCORE`/`SIHUA_SCORE`/`ASPECT_PALACE_MAP`），不是布星。真实布星在 `ziwei/ZiweiEngine/{utils,constants,core}.ts`，实现按后者移植，契约 §2 已更正。
3. **契约 §6 要求 postcard 字节相等**，但 `postcard` 不在允许依赖内 → 改用手写规范字节编码（测试专用）。语义等价、字节格式不同。
4. **五行计数只用 `countWuXingSimple`**（天干 + 地支本气各 1，总和恒 8）；旧工程含藏干 0.5 权重的口径装不进 `[u16;5]`，已弃用（契约 §7 第 4 条）。
5. **冻结 API 无 `ziRule` 参数** → 硬编码旧工程默认 `"standard"`（晚子时日柱进次日），并有专测对照两个流派。
6. **冻结 API 无性别字段** → 本切片不做大限；`forward` 由调用方给，当前取「阳干顺行、阴干逆行」。
7. **紫微用代理农历**（节令月 + 平均日行 `0.9856°/日`，未用真实定气间隔）→ 节气交节日附近落宫可能差 1 天；闰月归基月。
8. **`FateChart.ziwei` 的 `None` 分支不可达**：所有通过校验的输入都返回 `Some`；不可安置情形走 `NotImplemented { feature }`（非 24 小时日长 / 年长非 365·366）。`Option` 保留给后续情形，不伪造触发条件。
9. **`boundary-check` 的 `files_scanned` 从 115 跳到 273**：这不是本切片引入的问题——该数字统计整个 workspace 的文件（`fate-engine` 与 `agent-runtime` 落地后基数变大）。同时 `modules_present` 从 24 变到 24（两个新模块的 id 早已在规则文件里声明）。

谁批准：主理人（在 §8 收口裁决里逐条写定）。

## 7. 未验证与风险

- **真太阳时只到「整小时经度时差」**（`round(经度/15) − 时区小时`），**没有均时差**（真实偏差最大约 ±16 分钟），也没有真太阳时角。未做与天文真太阳时的偏差量化。
- **没有真实农历表**：闰月归基月，`leap_lunar_month_falls_back_to_base_month` 只验「归一不 panic」，**未**验证闰月的紫微命盘与真实农历一致（八字不受影响）。
- **紫微代理农历日的精度**未与真实定气间隔对照（真实间隔 14.7~15.7 天）。
- **世界历与公历年长不一致**（`days_per_year=366` 但该年实长 365，或反之）时以上游期望为准，本实现以公历年实长为准；该组合无测试。
- **跨平台（D1）无取证**：本机无 WSL 发行版、无 docker，只有 x86_64-windows-msvc 一次观测。
- **判例来源的可引证性**：一级判例是与广泛流传命例做字符串相等校验，不是从可引用的图书页面抓取；二级判例依赖 `lunar-typescript@1.8.6` 的离线输出（生成脚本 `.tmp/f1-oracle/gen.mjs`，不随仓库发布）。若将来要求「判例可追溯到公开 URL」，需要补引证。
- **下一 job 必须处理**：把命盘接进 `app-api` 投影（需要新的 view 与 DTO）、决定是否引入真实农历/均时差（引入即改变输出，必须重出全部判例）。

## 8. 安全与性能

- 权限/工具/路径：crate 不做 IO、不读环境变量、不写文件；无网络。
- 敏感数据：无（输入是虚构世界的出生时刻与经纬度）。
- 性能：未测量。纯整数运算、单次 `compute_chart` 的量级是微秒级（无 IO、无内存分配之外的系统调用），但**没有基准数据**，不宣称任何性能指标。
- 是否达到 contract 目标：contract 对性能无要求。

## 9. 关闭

- 是否允许后续 job 依赖本结果：**yes**（第一批切片范围；后续切片要新增能力而不是改本切片输出）。
- 标记 completed 的依据：五道门禁 exit 0 + 53 测试 + 1 doctest，全部在真树（`crates/fate-engine` 已进 members）复跑；三条变异各自让测试变红（原始文本见契约 §8 与子代理报告）。
- 回滚点：`05a1593`（本批次代码尚未提交，提交后回滚点前移）。
- 需要重新评估的 ADR/未决事项：无新 ADR。OPEN-07（先纯 Rust 天文、Swiss Ephemeris 待许可）不受影响——本切片只用定点 Taylor 的太阳黄经，不引入星历表。

## 10. 第二批切片：易经推导世界（CAP-074）

### 10.1 结果

CAP-074 的两段链路已确定性移植：`fate-engine::yijing` 负责掷卦（蓍草 / 铜钱 + `mulberry32`），
`world-gen::hexagram::from_hexagram` 负责「卦象 → `WorldRecipe`」映射。**两个 crate 之间没有依赖边**，
握手类型 `HexagramFacts` 是纯数据。状态：**已交付**（有下文列出的已知缺口）。

### 10.2 变更清单

新增：

- `crates/fate-engine/src/yijing/{mod,rng,tables}.rs`——`cast_hexagram`、四态爻、上下卦反查与文王序、只读卦名表
- `crates/fate-engine/tests/yijing_contract.rs`（15 测试，手写）
- `crates/fate-engine/tests/ported_vectors.rs`（3 测试，金样来自旧 TS 逻辑的 Node 复刻）
- `crates/world-gen/src/hexagram.rs`——`from_hexagram` 与三张只读表
- `crates/world-gen/tests/hexagram_bounds.rs`（10 测试，手写）
- `crates/world-gen/tests/hexagram_mapping.rs`（4 测试，生成金样）

修改：`crates/fate-engine/src/lib.rs`（`pub mod yijing;` + re-export）、`crates/world-gen/src/lib.rs`（**仅 +1 行** `pub mod hexagram;`）。

**未改任何 `Cargo.toml`**：`cargo tree -p fate-engine --depth 1` 只有 `serde`/`thiserror`/`world-domain`，证明两 crate 无依赖边。

### 10.3 实测证据（主理人亲自复跑，`CARGO_TARGET_DIR=.tmp\target-main`）

| 命令 | 结果 |
|------|------|
| `cargo test -p fate-engine --all-targets` | **71 passed**（0 + api_elements 9 + bazi_cases 10 + boundaries 17 + determinism 5 + ported_vectors 3 + yijing_contract 15 + ziwei 12）；基线 53 |
| `cargo test -p world-gen --all-targets` | **188 passed**（42 + 13 + 13 + 9 + 10 + 4 + 8 + 13 + 21 + 11 + 10 + 12 + 9 + 13）；基线 174 |
| `cargo clippy -p fate-engine -p world-gen --all-targets --all-features -- -D warnings` | exit 0，无告警 |
| `cargo fmt -p fate-engine -p world-gen -- --check` | exit 0 |
| `cargo doc -p fate-engine -p world-gen --no-deps` | exit 0，零警告 |
| `cargo run -p world-golden -- --check` | `ok: … matches the generator (234 vectors, 33 archetype/seed worlds)`——**未变** |
| `cargo run -p kernel-vectors -- --check` | `OK … (3418 bytes, 44 vectors)` |
| `cargo run -p boundary-check -- --rules docs/dependency-rules.json` | `modules=24 modules_present=24 packages=21 dependency_edges=45 files_scanned=340 violations=0`；`io-free scan world-gen: 35 .rs, 0 io hit`；`fate-engine: 18 .rs, 0 io hit` |
| `cargo tree -p fate-engine --depth 1` | 无 `world-gen`（依赖边不存在的机器证据） |

### 10.4 行为覆盖

**蓍草四档概率**（我在契约初稿里误读了旧代码，此处是修正后的口径）：旧 `YijingSystem.ts` 的
`YARROW_BUCKETS` 是 **累积阈值**（3/16、8/16、15/16、1），每档真实概率是
**老阳 3/16、少阳 5/16、少阴 7/16、老阴 1/16**。Rust 实测 10 000 卦 = 60 000 爻：
11 380 / 18 677 / 26 200 / 3 743 = 18.97% / 31.13% / 43.67% / 6.24%，与 Node 侧独立复刻的 oracle 逐项相等。
铜钱 10 000 卦：7 429 / 22 437 / 22 726 / 7 408。

**`mulberry32` 逐位一致**：8 个种子（0、1、7、12345、24680、5201314、2147483648、4294967295）× 前 8 个 `u32`
与 Node 复刻全等；另有 `mulberry32_truncates_seed_to_32_bits_like_javascript` 验证 `seed` 与 `seed + 2^32` 同卦。
80 条端到端向量（seed 1..40 × 蓍草/铜钱）的六爻、`position`、`changing`、卦序、上下卦、五行全部相等。

**原型可达性只有 9 个**（我在契约里写「11 个全可达」是错的）：64 卦穷举 →
`JungleWorld` 10、`DesertWorld` 9、`RealisticEarth`/`HighFantasy`/`ScienceFiction` 各 8、
`BinaryStar`/`IceWorld`/`OceanWorld` 各 6、`DyingEarth` 3，合计 64；
**`LowFantasy` 与 `Custom` 在 64 卦里出现 0 次**。这是对旧表的忠实结果，已禁止为凑 11 个而新造 override。

### 10.5 确定性和恢复

掷卦与映射全部走整数（整数阈值 `3<<28 / 8<<28 / 15<<28`、纯 32 位 `wrapping_*` 运算），
`f64` 只出现在 `WorldRecipe` 输入侧的 `resource_abundance` 与 `mana_conductivity`；
`hexagram_bounds::no_float_survives_into_the_generated_world` 断言 `mana_conductivity` 进入 `WorldOutput` 时已是 `Fixed`（误差 ≤ 1/2^20）。

### 10.6 偏差（与契约 §9 原文对齐后的最终形态）

1. `HexagramFacts` 而非直接传 `HexagramReading`——`fate-engine` 不能依赖 `world-gen` 的类型，握手必须是纯数据。
2. `MetaPhysics` 只覆写 6 个 `Option` 字段，旧 `hexagramToWorldConfig` 是整体展开 `DEFAULT_META_PHYSICS` 再覆盖：
   `element_count`/`stable_isotope_ratio`/`dark_matter_density`/物理常数不再等于旧全局默认，而等于 world-gen preset 值。**已知语义差异**。
3. `seed = 0`：`fate-engine` 照旧接受（`mulberry32(0)` 合法），`world-gen` 用既有 `ConfigError::ZeroSeed` 拒绝。
   `randomness_seed` 原样透传 u64，u32 域内与旧工程逐位相同。
4. `trigram_name(>7)` 回落「坤」——旧代码 :86 有 `?? 坤` 回落；Rust 侧 `upper` 恒在 0..=7，回落不可达，保留只为不丢旧行为。
5. 边界项只用既有 `ConfigError` 变体（`OutOfRange{field:"hexagram.primary_index"}` / `ZeroSeed`），未新增错误码。

### 10.7 未验证与风险

- **变卦未移植**：旧 `worldHexagram.ts:78-101` 的 `primalHexEvolution` / `eraHexagramAt` 与 `situationVerdict`
  确实导出了「之卦」并驱动后续演化（CAP-011 的一部分），本切片只记录 `changing`，没有任何「变卦影响后续」的验证。
- **梅花易数未移植**：旧 `castHexagram` 有 `meihua` 分支，契约只冻结 `Yarrow`/`Coins`。
- **旧 TS 测试无法原生运行**（`D:\NPC` 无 typescript/vitest），金样依赖「按原文逐行复刻的 Node oracle」，
  oracle 是转写而非编译产物——这是本切片最大的证据弱点；已把表数据从 `yijingData.ts` 原文正则解析以压低风险。
- **234 条 world-golden 不含易经路径**（`generate` 不经过 `from_hexagram`），所以「0 字节变化」只证明没有回归，
  不证明易经配方跑完整 `generate` 的正确性；这条只由 §10.5 的 `no_float_survives_into_the_generated_world` 局部覆盖。
- 跨平台确定性仍无取证（无 CI、无 WSL、无 docker）。

### 10.8 安全与性能

无 IO、无网络、无浮点进状态、无 `unsafe`；`boundary-check` 的 `io_free` 扫描对两个 crate 均 0 命中。
掷卦是常数时间的小整数运算，无性能风险。

### 10.9 关闭

允许后续 job 依赖：`from_hexagram` 可作为 JOB-0006 宇宙生成的「按卦造星」入口；`HexagramReading` 可被命盘报告（CAP-097）引用。
回滚点：`05a1593`。

## 11. 第三批切片：变卦与梅花易数（CAP-074 剩余）

### 11.1 结果

§10.7 列出的两条「未移植」已补齐，且都是**确定性、可回放**的纯函数：

1. **变卦（之卦）**：`fate-engine` 保留「哪几爻动」，给出之卦卦序与纪元链；`world-gen::hexagram::from_hexagram`
   现在**让之卦参与配方推导**（此前只有本卦的静态映射）。
2. **梅花易数**：`fate-engine::yijing::meihua` 提供时间起卦与数字起卦，上卦/下卦/动爻全部由传入参数决定。

`fate-engine` **仍然零 IO、零随机、零时钟**：梅花时间起卦的时刻由调用方以 `CastMoment` 传入，
crate 内不读 tick、不读系统时间；数字起卦的两个数要么由调用方给，要么由传入 seed 经 `mulberry32` 派生。
两 crate 之间**仍无依赖边**（`cargo tree` 见 §11.3）。

**CAP-074 判定见 §11.9：仍是「部分」，本切片不足以判「已交付」。**

### 11.2 变更清单

新增：

- `crates/fate-engine/src/yijing/change.rs`——`EraHexagram`、`primal_hex_evolution`、`era_hexagram_at`、
  `SituationKind`、`SituationVerdict`、`situation_verdict`、`ERA_CHAIN_MAX = 7`（旧 `worldHexagram.ts` 的对照移植）
- `crates/fate-engine/src/yijing/meihua.rs`——`CastMoment`、`cast_by_time`、`cast_by_numbers`、
  `cast_meihua_from_seed`、`normalize_ordinal`、`normalize_moving_line`、`trigram_by_ordinal`、
  `TRIGRAM_ORDINALS`、`MOVING_LINE_MAX`（旧 `YijingSystem.ts:305-328` 的对照移植）
- `crates/fate-engine/tests/yijing_change.rs`（8 测试）
- `crates/fate-engine/tests/yijing_meihua.rs`（9 测试）
- `crates/world-gen/tests/hexagram_change.rs`（10 测试）

修改：

- `crates/fate-engine/src/yijing/mod.rs`：`CastingMethod` 加 `Meihua` 变体；`HexagramReading` 加
  `changing_lines: [u8; 6]` / `changing_count: u8` / `transformed_index: Option<u8>` 三个字段与
  `transformed_line_yang()` / `has_changing_lines()` 两个方法；新增 `pub(crate) fn build_reading` 作为
  六爻 → 读数的**唯一折算点**（动爻升序、总数、之卦卦序都只在这里算一次）；`cast_hexagram` 分派梅花分支
- `crates/fate-engine/src/lib.rs`：re-export 从 9 个名字扩到 **20 个**（新增 11 个）
- `crates/world-gen/src/hexagram.rs`：`HexagramFacts` 加第 4 字段 `line_changing: [bool; 6]`
  （`new` 保持 3 参数签名 = 全静，新增 `with_changing`）；新增 `is_changing` / `changing_count` /
  `transformed_line_yang` / `transformed_index` / `hexagram_index_of`；`from_hexagram` 重写为
  `derive`（单卦静态推导）+ `blend_changing`（按动爻数插值）两段；新增 `DOMINANT_CHANGING_LINES = 4`
- `crates/fate-engine/tests/yijing_contract.rs`：`match reading.method` 补 `Meihua` 分支（1 行，见 §11.7 偏差 2）

**未改任何 `Cargo.toml`**，没有新增依赖；`crates/world-gen/src/hexagram.rs` 只依赖本 crate 既有表，
没有引入 `fate-engine`（反向依赖就是 cargo 环）。

### 11.3 实测证据

本轮全部命令用私有 target（`CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-yijing`），收尾已删。

| 命令 | 结果 |
|------|------|
| `cargo test -p fate-engine --all-targets` | **88 passed**（0 + api_elements 9 + bazi_cases 10 + boundaries 17 + determinism 5 + ported_vectors 3 + **yijing_change 8** + yijing_contract 15 + **yijing_meihua 9** + ziwei 12）；基线 **71**，+17 |
| `cargo test -p world-gen --all-targets` | **198 passed**（lib 42 + celestial 13 + config 13 + feedback 9 + hexagram_bounds 10 + **hexagram_change 10** + hexagram_mapping 4 + layers_l2_l3 8 + layers_l4_biosphere 13 + layers_l5_l6 21 + meta 11 + pipeline 10 + planet_lod 12 + seeds 9 + universe 13）；基线 **188**，+10 |
| `cargo clippy -p fate-engine -p world-gen --all-targets --all-features -- -D warnings` | exit 0，无告警（`Finished`，0 error / 0 warning） |
| `cargo fmt --all` + `cargo fmt --all -- --check` | exit 0 |
| `cargo run -q -p boundary-check -- --rules docs/dependency-rules.json` | `boundary-check: OK modules=25 modules_present=25 packages=22 dependency_edges=45 npm_edges=0 files_scanned=359 violations=0`；`io-free scan fate-engine: 22 .rs file(s), 0 io hit(s)`；`io-free scan world-gen: 36 .rs file(s), 0 io hit(s)`；`deterministic-code scan matched 0 red-line token(s)`；exit 0 |
| `cargo run -q -p world-golden -- --check` | `ok: D:\WorldCreation\tests\world-golden\golden/world-golden.txt matches the generator (234 vectors, 33 archetype/seed worlds)`——**未变**（原因见 §11.8） |

`fate-engine` 的 `Cargo.toml` 未动，`cargo tree -p fate-engine --depth 1` 仍只有
`serde` / `thiserror` / `world-domain`，无 `world-gen` 边（boundary-check 的 45 条依赖边 0 violation 是同一事实的机器证据）。

#### 11.3.1 变卦：6 条具体样例（本卦 + 动爻位 → 之卦 + 派生配方差异）

输入是 `HexagramFacts::with_changing(seed, 本卦序, 六爻, 动爻掩码)`；「静态」列是同一卦全静（= `new()`）的输出。
浮点保留打印原样（`0.9000000000000001` 这类尾巴是 `profile.base + adjust` 的既有噪声，§10 已记录）。

| seed | 本卦 | 动爻 | 之卦 | 原型 | 丰裕度 | 灵气导率 | 秩序 | 规模 | 锚点/悖论深度 |
|------|------|------|------|------|--------|----------|------|------|---------------|
| 4 | 28 泽风大过 | 4 | 48 水风井 | high_fantasy → high_fantasy | 1.4 → **1.35** | 0.6 → **0.558333…** | Strict | Regional | true/2 不变 |
| 3 | 50 火风鼎 | 2, 4 | 52 艮为山 | high_fantasy（不变） | 0.9000000000000001 → **0.816666…** | 0.35 不变 | Statistical | Global | false/0 不变 |
| 1 | 4 山水蒙 | 2, 4, 5 | 12 天地否 | jungle_world（不变） | 0.8999999999999999 → **1.05** | 0.0 不变 | FateAnchored | Global | true/2 不变 |
| 12 | 61 风泽中孚 | 2, 4, 5, 6 | 51 震为雷 | **desert_world → jungle_world** | 0.8500000000000001 → **1.15** | 0.0 不变 | **Strict → Statistical** | **Global → Regional** | **true/2 → false/0** |
| 146 | 11 地天泰 | 1, 2, 3, 4, 5 | 45 泽地萃 | **realistic_earth → high_fantasy** | 1.4999999999999998 → **1.5** | **0.35 → 0.558333…** | **Statistical → Strict** | Regional | **false/0 → true/2** |
| 910 | 9 风天小畜 | 1, 2, 3, 4, 5, 6 | 16 雷地豫 | **desert_world → jungle_world** | 0.6000000000000001 → **1.4** | **0.35 → 0.0** | **Strict → Statistical** | **Global → Regional** | **true/2 → false/0** |

这 6 条同时钉在 `crates/world-gen/tests/hexagram_change.rs::pinned_samples_match_the_legacy_derivation`，
覆盖动爻数 1..=6；**0 动（全静）**另由 `quiet_facts_are_bit_identical_to_the_static_mapping` 对 64 卦
逐位断言 `new(...) == with_changing(..., [false; 6])`，两端点（0 动 / 6 动）的精确等值由
`continuous_fields_are_blended_between_the_two_hexagrams` 用 `==` 钉死（中间档用 1e-12 容差）。

推导规则（`from_hexagram` 现在的形态）：

- **离散字段**（`archetype` / `has_magic_essence` / `determinism` / `fate_anchors` / `max_paradox_depth` /
  `narrative_zoom`）：动爻 `n < 4` 取本卦，`n >= 4` 取之卦——依朱熹《易学启蒙·考变占》
  「0-3 动以本卦为主，4-6 动以之卦为主」，与旧 `yijingJudgment.ts::judgeReading` 的主从划分一致。
- **连续字段**（`resource_abundance` / `mana_conductivity`）：`primary + (transformed - primary) * n / 6`，
  `n = 0` 精确等于本卦、`n = 6` 精确等于之卦（两端点走分支直接返回，不做乘加，避免 1 ulp 漂移）。
- `randomness_seed` 始终是 `facts.seed`，配方可回放。

#### 11.3.2 梅花易数：7 条起卦样例

`cast_by_numbers(seed, 上数, 下数)`：上卦 = 先天数 `(上数 % 8)`、下卦 = 先天数 `(下数 % 8)`、
动爻 = `((上数 + 下数) % 6)`（`0` 取 `6`）。先天数表 `TRIGRAM_ORDINALS = [7, 3, 5, 1, 6, 2, 4, 0]`
即 1 乾、2 兑、3 离、4 震、5 巽、6 坎、7 艮、8 坤。

| 输入 | 上卦 | 下卦 | 动爻 | 本卦 | 之卦 |
|------|------|------|------|------|------|
| `cast_by_numbers(7, 1, 1)` | 乾(7) | 乾(7) | 2 | 1 乾为天 | 13 天火同人 |
| `cast_by_numbers(7, 8, 8)` | 坤(0) | 坤(0) | 4 | 2 坤为地 | 16 雷地豫 |
| `cast_by_numbers(7, 6, 3)` | 坎(2) | 离(5) | 3 | 63 水火既济 | 3 水雷屯 |
| `cast_by_numbers(7, 8, 1)` | 坤(0) | 乾(7) | 3 | 11 地天泰 | 19 地泽临 |
| `cast_by_numbers(7, 1, 5)` | 乾(7) | 巽(6) | 6 | 44 天风姤 | 28 泽风大过 |
| `cast_by_numbers(7, 4, 5)` | 震(1) | 巽(6) | 3 | 32 雷风恒 | 40 雷水解 |
| `cast_by_time(7, CastMoment::new(2024, 2, 4, 17))` | 坎(2) | 艮(4) | 1 | 39 水山蹇 | 63 水火既济 |

时间起卦的算术（旧 `castHexagramByTime` 原样）：`sumDay = 2024 + 2 + 4 = 2030`、`sumAll = 2030 + 17 = 2047`；
`2030 % 8 = 6` → 先天数 6 = 坎；`2047 % 8 = 7` → 先天数 7 = 艮；`2047 % 6 = 1` → 动爻 1。
六爻由「下卦三爻在前（初、二、三）、上卦三爻在后（四、五、上）」拼成，第 `moving` 爻标为动爻
（阳 → 老阳、阴 → 老阴），其余为少阳/少阴，故梅花读数**恒有且仅有 1 个动爻**
（`meihua_readings_always_have_exactly_one_changing_line` 对 16×16 个数字组合全枚举）。

### 11.4 行为覆盖：11 原型可达性矩阵

**注入前的实际形态**（§10.4 已记录）：64 卦静态映射只有 **9 个原型可达**，`low_fantasy` 与 `custom`
出现 0 次——这是旧 `trigramWorldTable.ts` 的真实形态（12 条 `HEXAGRAM_ARCHETYPE_OVERRIDE` + 8 条
`TRIGRAM_PROFILES` 都不含这两个），**按要求没有「修好」它**。

变卦加入后，我把 **64 卦 × 64 种动爻掩码 = 4096 条路径全部枚举**（`hexagram_change.rs` 里三个测试）：

| 原型 | 移植前（静态）可达卦数 | 变卦后可达 | 路径（静态示例 / 之卦主导示例，4 动） |
|------|------------------------|------------|----------------------------------------|
| `jungle_world` | 10 | 是 | 4 山水蒙；4 → 30 离为火 |
| `desert_world` | 9 | 是 | 9 风天小畜；9 → 12 天地否 |
| `realistic_earth` | 8 | 是 | 2 坤为地；2 → 34 雷天大壮 |
| `high_fantasy` | 8 | 是 | 17 泽雷随；17 → 48 水风井 |
| `science_fiction` | 8 | 是 | 1 乾为天；1 → 20 风地观 |
| `binary_star` | 6 | 是 | 14 火天大有；14 → 23 山地剥 |
| `ice_world` | 6 | 是 | 18 山风蛊；18 → 21 火雷噬嗑 |
| `ocean_world` | 6 | 是 | 5 水天需；5 → 45 泽地萃 |
| `dying_earth` | 3 | 是 | 3 水雷屯；3 → 28 泽风大过 |
| `low_fantasy` | **0** | **否** | 无路径（表里没有，变卦也造不出来） |
| `custom` | **0** | **否** | 无路径（同上） |

合计 9 / 11 可达，与移植前**逐原型相同**。这不是观察，而是可证明的结构性事实：

> 离散字段只取自「本卦的静态推导」或「之卦的静态推导」，两者的 `archetype` 都落在 64 卦静态可达集内；
> 因此变卦的值域 ⊆ 静态可达集，**数学上不可能引入新原型**。
> `reachable_archetypes_stay_at_nine_with_changing` 把这条写成了断言：
> `assert_eq!(reachable, statically_reachable)` 且 `assert_eq!(reachable.len(), 9)`。

**行为变化（显式记录）**：原型集合不变，但「某一卦落到哪个原型」会变。例如 61 风泽中孚静态是
`desert_world`，4 爻动 → 之卦 51 震为雷 → `jungle_world`。这是本切片引入的**真实行为变化**，
理由见 §11.7 偏差 4；`low_fantasy`/`custom` 不会因为这条变化变得可达（上一段的证明覆盖它）。

### 11.5 确定性

- **同输入同字节**：`yijing_change::same_input_yields_the_same_bytes` 与
  `yijing_meihua::same_input_yields_the_same_bytes` 把手写的规范字节串钉死，一字节不同就失败。
  e.g. `cast_by_numbers(7, 1, 1)` →
  `seed=0000000000000007;index=1;upper=7;lower=7;1:10;2:11;3:10;4:10;5:10;6:10;transformed=13;`
  `cast_hexagram(1, Yarrow)` →
  `seed=0000000000000001;index=4;upper=4;lower=2;1:00;2:11;3:00;4:01;5:01;6:10;changing=[2, 4, 5];count=3;transformed=12;`
- **掷卦分布未被改动**：`ported_vectors`（3 测试，80 条端到端向量）与 `yijing_contract`（15 测试）全绿，
  蓍草四档 11 380 / 18 677 / 26 200 / 3 743 的口径未变——本切片只**增加**了动爻列表与之卦，没有改掷爻。
- **变卦链**：`primal_hex_evolution` 链长 = 动爻数 + 1（全静为 1），每条链只翻一爻
  （`change_chain_flips_one_line_per_link`）；`era_hexagram_at` 两端夹取
  （`era_hexagram_at_clamps_both_ends`）；链长上界 `ERA_CHAIN_MAX = 7` 由
  `chain_max_is_reachable_and_bounded`（1..=2000 seed × 2 method）验证可达且有界。
- **梅花与 seed 的关系**：数字起卦的两个数来自调用方，seed 只作回放锚点写进读数（`seed` 字段）；
  `cast_meihua_from_seed` 才从 seed 派生两个数。`seed_drives_the_from_seed_form` 用 300 个 seed
  断言「去重后 > 100 种读数」——把「梅花与 seed 无关」这类退化钉死。
  时间起卦**与 seed 无关**（`time_cast_is_set_by_the_moment_not_by_the_seed`：同 seed 同 moment 恒等、
  同 seed 不同 moment 必不同），这是旧实现的原样行为。
- **world-golden 234 条向量 0 变化**：见 §11.8 的说明（无生产调用点，所以这是「没有回归」而不是「易经路径被验证」）。

### 11.6 变异测试（三条，全部在文件级私有副本上做，做完逐字节还原）

方法：先把三个文件复制到 `.tmp/mutant-backup/` 并记 SHA256，用字节级替换制造变异，只跑相关 test target，
贴**原始断言文本**，然后从备份 `Copy-Item` 还原并用 SHA256 校验。原始哈希：

```
8E1F9771638D15571736934E2746FD523E2FEA691E62C868B2E2E7008AA91201  crates\fate-engine\src\yijing\mod.rs
65A82F6D67F59815C1F78B6364B2D87BB12AA71ABA5492CA3D3F2EB2BA9CCD51  crates\fate-engine\src\yijing\meihua.rs
A9086AACEA46B8C4202D5C9E891BDE5FD926C95DEC7B37081A989BF530EE8D4D  crates\world-gen\src\hexagram.rs
```

还原后三个哈希逐一相等，再次 `cargo test -p fate-engine --all-targets` = 88 passed、
`cargo test -p world-gen --all-targets` = 198 passed（全绿复现）。

**M1：改坏动爻计算**（`mod.rs` 的 `LineState::changing` 从「只有老阳/老阴是变爻」改成「所有阳爻都算动」）
→ `cargo test -p fate-engine --test yijing_change`：

```
thread 'pinned_samples_cover_every_changing_count' (18012) panicked at crates\fate-engine\tests\yijing_change.rs:70:9:
assertion `left == right` failed: seed=2 动爻数
  left: 2
 right: 0
```

```
thread 'same_input_yields_the_same_bytes' (25700) panicked at crates\fate-engine\tests\yijing_change.rs:249:5:
assertion `left == right` failed
  left: "seed=0000000000000001;index=4;upper=4;lower=2;1:00;2:11;3:00;4:00;5:00;6:11;changing=[2, 6];count=2;transformed=2;"
 right: "seed=0000000000000001;index=4;upper=4;lower=2;1:00;2:11;3:00;4:01;5:01;6:10;changing=[2, 4, 5];count=3;transformed=12;"
```

`test result: FAILED. 1 passed; 7 failed`（8 条里 7 条抓到）。

**M2：去掉之卦对配方的影响**（`hexagram.rs`：`leading` 改为恒取 `primary`，且 `blend_changing`
的中间档改为直接返回 `primary`）→ `cargo test -p world-gen --test hexagram_change`：

```
thread 'discrete_fields_follow_the_dominant_side' (30300) panicked at crates\world-gen\tests\hexagram_change.rs:158:13:
assertion `left == right` failed: 卦 1 掩码 001111（4 动）：离散字段必须取自之卦(20)
  left: (ScienceFiction, true, Strict, true, Some(2), Global)
 right: (DesertWorld, false, Strict, true, Some(2), Global)
```

```
thread 'one_to_three_changes_still_move_the_continuous_fields' (29500) panicked at crates\world-gen\tests\hexagram_change.rs:255:5:
assertion `left == right` failed: 每一卦都必须存在一个 1-3 动的掩码会改变连续字段
  left: 0
 right: 64
```

```
thread 'pinned_samples_match_the_legacy_derivation' (13476) panicked at crates\world-gen\tests\hexagram_change.rs:454:9:
seed=4 丰裕度 1.4 vs 1.35
```

`test result: FAILED. 7 passed; 3 failed`。
**诚实的弱点**：`continuous_fields_are_blended_between_the_two_hexagrams` 在这条变异下**没有失败**——
它只断言「落在两端之间」，而恒取本卦恰好满足该区间。真正杀死这条变异的是
`one_to_three_changes_still_move_the_continuous_fields`（它要求「必须动」）。这说明「区间」类断言
单独使用不足以证明插值，必须有「必须改变」的对照断言。

**M3：让梅花起卦与 seed 无关**（`meihua.rs` 的 `cast_meihua_from_seed` 改为固定
`cast_by_numbers(seed, 1, 1)`，即恒取乾为天）→ `cargo test -p fate-engine --test yijing_meihua`：

```
thread 'seed_drives_the_from_seed_form' (28724) panicked at crates\fate-engine\tests\yijing_meihua.rs:187:5:
seed 必须真的参与定卦，实测只有 1 种结果
```

`test result: FAILED. 8 passed; 1 failed`。注意 `same_input_yields_the_same_bytes` 在这条变异下**通过**
（它钉的是 `cast_by_numbers` 而非 `cast_meihua_from_seed`）——「同输入同输出」不能替代「输入真的参与」，
这两条必须同时存在，本切片的测试集合正好各覆盖一半。

**踩坑记录**：`Copy-Item` 还原会**保留备份文件的旧 mtime**，cargo 因此判定源文件「比产物更旧」而跳过重编译，
第一次还原后跑出了变异体的失败结果（`8 passed 1 failed` / `7 passed 3 failed`）。touch 三个文件后重跑才回到
88 / 198。这条已记在此处，供后续做变异测试的人避坑：**还原后必须刷 mtime，或用 `cargo clean -p` 强制重编**。

### 11.7 偏差（与契约 §9.2 冻结接缝的差异，全部为加法式）

1. **`HexagramFacts` 从 3 字段变 4 字段**（加 `line_changing: [bool; 6]`）。契约 §9.2 冻结的是 3 字段。
   `HexagramFacts::new(seed, index, line_yang)` 签名与语义不变（= 全静），新增 `with_changing(...)` 才带动爻。
   **零 churn 已证**：全仓所有构造点（`hexagram_bounds.rs`、`hexagram_mapping.rs` 的 `facts()`）都用 `new`，
   且 `quiet_facts_are_bit_identical_to_the_static_mapping` 对 64 卦断言 `new(...) == with_changing(..., [false; 6])`
   逐位相同——这是「移植前行为不变」的直接证据。
2. **`CastingMethod` 加第三变体 `Meihua`**（冻结只有 `Yarrow` / `Coins`）。这是**破坏性**的：
   任何外部对 `CastingMethod` 的穷尽 `match` 都要补分支（本仓就有一处——
   `crates/fate-engine/tests/yijing_contract.rs:18` 的 `match reading.method`，已补
   `CastingMethod::Meihua => "method=meihua;"`）。库内没有 `#[non_exhaustive]`，后续若再加起卦法，
   建议先补该属性。
3. **`HexagramReading` 加 3 字段**（`changing_lines` / `changing_count` / `transformed_index`）。
   同样加法式；`transformed_index = None` 表示六爻全静，与旧 `buildReading` 的
   `transformedIndex: null` 语义一致。
4. **之卦参与配方 = 新增行为，旧工程没有对应实现**。旧 `trigramWorldTable.ts:78-136`
   （`hexagramToWorldConfig`）只用 `primaryUpper` / `primaryLower` / `primaryIndex` / `lineYang(2,3,5,6)`，
   **完全不读之卦**。任务要求「让之卦影响世界推导」，所以这条只能新增。我选择的规则不是自创：
   离散字段的「0-3 动取本卦、4-6 动取之卦」直接采用旧 `yijingJudgment.ts::judgeReading` 的
   朱熹变占法主从划分（旧代码里唯一的「本卦 vs 之卦谁为主」判据）；连续字段没有旧依据，取
   `n/6` 线性插值这种最小假设（端点精确、中间单调）。
   **风险**：这是本批唯一没有旧 TS 逐行 oracle 的部分，只能用不变量约束（§11.8 明列）。
5. **纪元夹取用 `i64` 而非旧 `f64 + Math.floor`**：旧 `eraHexagramAt(primal, era: number)` 用浮点纪元号；
   Rust 侧收 `i64` 并 `clamp`，避免浮点在「第几个纪元」这种整数语义上出现 `0.9999 → 0` 的边界抖动。
   旧调用点传的都是整数纪元，行为等价；差异只在旧代码接受 `2.7` 这类值时（现在编译期就不可能）。
6. **`situation_verdict` 不返回中文 `note`**：旧 `{ kind, note }` 的 `note` 是拼接好的中文句子
   （「时局与本卦合道」等）。本实现只返回结构化 `SituationKind` + `era` + `situation_index`，
   文案交给调用方/UI 渲染——`fate-engine` 是纯函数 crate，不该固化 UI 文案（也避免 i18n 进引擎）。
7. **梅花「无时刻」的行为改变**：旧 `castHexagram(rng, question, "meihua", moment?)` 在**没有 moment** 时
   **回退揲蓍**（`castHexagramYarrow`）。本实现的 `cast_meihua_from_seed(seed)` 在无时刻时走**数字起卦**
   （seed 派生两个数），而不是偷换成蓍草。理由：同一 `CastingMethod::Meihua` 若悄悄产生蓍草分布，
   回放时无法从读数区分「真梅花」与「回退蓍草」，两种分布混在一个 method 里会污染统计与复现；
   而「凡数皆可起卦」本身就是梅花心易的正法（数字起卦即梅花的一支），语义上仍诚实。
   **这是行为差异，不是等价移植**，测试 `seed_drives_the_from_seed_form` 与本节共同把它固定下来。
8. **没有重生成 world-golden**：`from_hexagram` 至今**没有生产调用点**（`world-gen::generate` 不经过易经，
   `app-api`/`world-sim` 也未构造 `HexagramFacts`），所以 234 条金样 0 变化是预期结果，不需要重生成。

### 11.8 未验证与风险

- **之卦 → 配方没有旧 oracle**：旧 `trigramWorldTable.ts` 不含之卦，§11.7 偏差 4 的规则是我按变占法
  推的。已用四条不变量约束它（全静逐位不变、0/6 动端点精确、1-5 动居中、可达集不变），
  但**没有**「旧工程某条真实数据流跑出来的配方」可以逐位对照。这是本切片最大的证据弱点。
- **没有旧 TS 原生对照运行**：`D:\NPC` 无 typescript/vitest 可执行环境（同 §10.7），
  变卦/梅花的样例是**按旧源码逐行手算 + Python 复刻**得到的，不是编译产物对拍。
  梅花的时间起卦尤其如此——旧 `castHexagramByTime` 在旧工程里没有单测。
- **梅花时间起卦用的是调用方给的 `CastMoment`（模拟 tick），不是真实时钟**：`fate-engine` 禁止读时钟
  （boundary-check 的 `deterministic_scan` 会红），所以「真实时间起卦」必须由上层把时刻算好传进来。
  本切片**没有任何上层集成**：`world-sim` / `app-api` / `apps/studio` 都还没有调用 `cast_by_time`，
  所以这条链路目前只在 crate 级可证。
- **world-golden 234 条不含易经路径**：0 字节变化只证明没有回归，不证明易经配方跑完整 `generate` 的正确性
  （同 §10.7 的同类限制）。
- **跨平台确定性仍无取证**：无 CI、无 WSL、无 docker；本轮的「同输入同输出」全部在同一台 Windows 机器上。
- **未移植（仍在 CAP-074 名下，见 §11.9）**：朱熹变占法的断辞选取、`hexagramSpace.ts` 的 Q6 超立方体
  纪元游走、`hexagramCosmos.ts` 的共振律/说卦传类象、`yijingInfluence.ts` 的四类事件乘数。
- **`docs/06-feature-matrix.md:70` 的「已知缺口」文字需要同步**：该行目前仍写着
  「变卦驱动的后续演化（旧 `primalHexEvolution`/`eraHexagramAt`）与梅花易数未移植」。
  本切片的写作用域不含 `docs/`（有并行单元在改该文件），故**未改**；由 docs 所有者据本节更新。

### 11.9 CAP-074 最终判定：仍是「部分」，**不能**判「已交付」

本切片补上了 §10.7 列的两条缺口，但 CAP-074 覆盖的子项远不止这两条。
按实际覆盖逐条判：

| 子项 | 状态 | 证据 |
|------|------|------|
| 蓍草/铜钱起卦、四态爻、文王序、上下卦 | 已交付 | §10.4、`ported_vectors` |
| 梅花易数（时间起卦 / 数字起卦 / seed 派生） | **本切片交付** | §11.3.2、`yijing_meihua` 9 测试 |
| 动爻记录、之卦（变卦）、纪元链、时局裁决 | **本切片交付** | §11.3.1、`yijing_change` 8 测试 |
| 卦象 → `WorldRecipe` 映射（含之卦参与） | **本切片交付（含新增行为）** | §11.4、`hexagram_change` 10 测试 |
| 朱熹变占法**断辞**选取（`judgeReading` 七档：0 动卦辞…6 动用九用六） | **未交付** | 本切片只借其主从原则，不产断辞；需爻辞/用九用六文本 |
| Q6 超立方体纪元演化（`hexagramSpace.ts` 的 `stepPosition`/`walkStep`/`worldHistoryPath`/`divergenceDepth`/`timeline*`） | **未交付** | `ERA_CHAIN_MAX=7` 只是「本卦 + 动爻序列」的链，不是跨纪元游走 |
| 共振律 / 说卦传类象 / 事件乘数（`hexagramCosmos.ts`、`yijingInfluence.ts`） | **未交付** | 无对应 Rust 模块 |
| 上层集成（卦象真的进入 `generate`/世界演化） | **未交付** | `from_hexagram` 无生产调用点，`world-golden` 0 变化即证据 |
| **命盘/报告/世界摘要导出（CAP-097）** | **未交付** | `docs/06-feature-matrix.md:73`：无 `FateReportExport` 等价物，导出包无 `chart/` |

**判定：CAP-074 = 部分。** 理由不是「还差一点点」：断辞、超立方体演化、共振乘数、上层集成、
以及 CAP-097 的命盘导出都还空着，其中「上层集成」意味着**变卦对世界的影响目前在 crate 级成立、
在 `generate` 级不成立**。若要判「已交付」，至少要再补断辞选取与上层集成两块。

### 11.10 关闭

- 允许后续 job 依赖的接口：`cast_by_time` / `cast_by_numbers`（梅花入口）、
  `primal_hex_evolution` / `era_hexagram_at` / `situation_verdict`（纪元与裁决）、
  `HexagramFacts::with_changing` + `from_hexagram`（带变卦的配方推导）。
- 引入 `CastingMethod::Meihua` 是破坏性变更，后续新增起卦法前建议先给该 enum 补 `#[non_exhaustive]`。
- 本批**未提交**（任务要求不 commit）；工作树回滚点 = 当前 HEAD `d914f0a`。
