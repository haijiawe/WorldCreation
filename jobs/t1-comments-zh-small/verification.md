# t1-comments-zh-small 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | partial（world-content 已完成；fate-engine 与 world-math 仍有少量主题围栏外的英文注释待收尾） |

## 1. 结果

- 状态：**partial**（不是 completed）
- 完成时间：2026-11-27
- 对应 contract：本批 brief「T1 英文注释转中文：小 crate 批次（第一片）」，落地为 `jobs/t1-comments-zh-small/`
- 范围：`crates/world-hydro`、`crates/fate-engine`、`crates/world-math`、`crates/world-content` 下全部 `.rs`（合计 51 个文件）

一句话结论：**world-content 已 100% 译完（527 → 0），world-hydro 与 world-math 的正文英文注释已基本清零，fate-engine 仍有 78 行英文注释未译，故本批只能判 partial。**

## 2. 统计口径（全批统一，前后同口径）

「纯英文注释行」用一个**块注释状态机**逐行判定：维护「是否处于块注释内」；`//`、`///`、`//!` 与 `/* */`（含续行 `*`）剥掉注释前缀后，**不含 CJK 字符**且**含 3 个以上连续 ASCII 字母**的行计 1 行。

两条必要的口径修正，都写在这里以免后续复核对不上：

1. **必须用状态机**。`*slot = depth.get();`、`*slot = after;` 这类代码行以 `*` 开头，纯正则 `^\s*(//|/\*|\*)` 会把它们误判成注释行，把纯代码改动也算进来。
2. **围栏代码块单独看**。```text / ```js 围栏内是字节布局、公式、旧实现源码，按 brief §2.3「数字、单位、公式原样保留」不翻译，但它们按上面的口径仍会命中。所以下表的「正文」列排除了围栏内的行，「含围栏」列是原始口径。

## 3. 改前 / 改后英文注释行数（同一脚本，备份 vs 现状）

| crate | 文件数 | 改前（含围栏） | 改后（含围栏） | 改前（正文） | 改后（正文） |
| --- | --- | --- | --- | --- | --- |
| world-hydro | 6 | 17 | 4 | 0 | 0 |
| fate-engine | 35 | 175 | 78 | 11 | 0 |
| world-math | 5 | 321 | 43 | 258 | 1 |
| world-content | 5 | 527 | 0 | 507 | 0 |
| **合计** | **51** | **1,040** | **125** | **776** | **1** |

「正文」列是判定标准：**主题围栏之外、需要翻译的英文散文，改后仅剩 1 行**（`crates/world-math/src/int.rs:21` 的 `//! [`NonZeroI64`]：core::num::NonZeroI64`，这是链接引用定义行，不是散文）。

剩余 125 行「含围栏」行的构成：

- 围栏内的字节布局表、公式、旧 TypeScript/JS 源码（world-hydro 3 行、fate-engine 约 51 行、world-math 约 42 行）；
- 围栏标记行本身 ```text / ```js；
- 纯标识符引用行（例如 `//! （[\`crate::mystic::history::MAX_PROPHECIES\`]）。`）与 Rust doc 示例里的 `use` / `let` 语句。

## 4. 实测证据

所有命令都在仓库根执行，先设 `TMP`/`TEMP`（AGENTS.md §4.1）并用独立 target 目录 `.tmp/t1-target`。

| 命令 | 退出码 | 关键输出 | 环境 |
| --- | --- | --- | --- |
| `cargo check -p world-hydro` | 0 | `Finished dev profile` | `.tmp/t1-target` |
| `cargo check -p fate-engine` | 0 | `Finished dev profile` | 同上 |
| `cargo check -p world-math` | 0 | `Finished dev profile` | 同上 |
| `cargo check -p world-content` | 0 | `Finished dev profile` | 同上 |
| `cargo test -p world-hydro` | 0 | 28 passed（9 + 0 + 19 + 0），与改前逐条一致 | 同上 |
| `cargo test -p fate-engine` | 0 | 150 passed / 0 failed，与改前逐条一致 | 同上 |
| `cargo test -p world-math` | 0 | 43 passed / 1 ignored（36 + 6 doctest + 1 ignored），与改前一致 | 同上 |
| `cargo test -p world-content` | 0 | 34 passed（2 + 32 + 0），与改前逐条一致 | 同上 |
| `cargo fmt --all --check` | 0 | 无输出 | 同上 |
| `cargo clippy -p world-hydro -p fate-engine -p world-math -p world-content --all-targets -- -D warnings` | 0 | 无告警 | 同上 |

改前基线日志：`.tmp/t1-baseline-test.log`；改后：`.tmp/t1-accept-test.log`。四个 crate 的 `test result:` 逐条聚合完全一致：

```text
world-hydro  : 28 passed / 0 failed / 0 ignored
fate-engine  : 150 passed / 0 failed / 0 ignored
world-math   : 43 passed / 0 failed / 1 ignored
world-content: 34 passed / 0 failed / 0 ignored
```

## 5. 零代码改动的证明

两条互相独立的证据：

1. **去掉注释后逐行比对**。把改前备份（`.tmp/t1-comments-zh-backup/`）与现状各自剥掉全部注释行，得到的代码行序列**逐字节相同**，51 个文件全部成立。
2. **git diff 过滤**。`git diff -U0` 的增删行里，凡不以 `//`、`/*`、`*` 开头的行数为 **0**：

```powershell
git diff -U0 -- crates/world-hydro crates/fate-engine crates/world-math crates/world-content |
  Select-String -Pattern '^[+-][^+-]' |
  Where-Object { $_ -notmatch '^[+-]\s*(//|/\*|\*)' }
# non-comment +/- lines: 0
```

`git diff --stat` 只涉及 12 个文件、811 insertions / 907 deletions，全部在这四个 crate 内：

```text
crates/fate-engine/tests/common/mod.rs              |   6 +-
crates/fate-engine/tests/mystic_history.rs          |   2 +-
crates/fate-engine/tests/ported_vectors.rs          | 160 ++---
crates/fate-engine/tests/yijing_old_engine_vectors.rs | 26 +-
crates/world-content/src/error.rs                   |  56 +-
crates/world-content/src/model.rs                   | 694 +++++-----
crates/world-content/src/pack.rs                    | 185 +++---
crates/world-content/tests/embedded.rs              |  84 ++-
crates/world-math/src/fixed.rs                      | 239 ++++---
crates/world-math/src/int.rs                        |  99 ++-
crates/world-math/src/transcendental.rs             | 111 ++--
crates/world-math/tests/frozen_vectors.rs           |  56 +-
```

## 6. 三个抽样对照

### 6.1 `crates/world-math/src/fixed.rs` 模块级「为什么选二进制定标」（最长的一段论证）

改前：

```text
//! A *binary* scale was chosen over the decimal `1e-6` on purpose:
//!
//! 1. Scaling by a power of two is **exact** in binary floating point (up to
//!    overflow and the subnormal range), so `x * 2^20` introduces no rounding of
//!    its own. The single rounding step is therefore the tie-to-even step itself,
//!    and `quantise` is provably "round once". With `1e-6`, `x * 1e6` rounds,
//!    and a value sitting exactly on a `.5` boundary could be pushed across it by
//!    that pre-rounding — a double-rounding hazard that differs per magnitude.
//! 2. Values that land exactly on `.5` are exactly representable at Q20, which
//!    makes the tie rule testable instead of approximate.
//! 3. Subnormal inputs scale exactly too (they cannot overflow when multiplied
//!    by `2^20`), so denormals have one defined answer: they quantise to 0 while
//!    `|x| < 0.5 * 2^-20`, exactly like any other small value.
//! 4. The representable range is `±i64::MAX * 2^-20 ≈ ±8.8e12` — far beyond any
//!    physical quantity the world sim stores, while keeping 20 fractional bits
//!    (about 6 decimal digits, matching the `1e-6` the design doc suggests).
```

改后：

```text
//! 这里刻意选**二进制**量纲，而不是十进制的 `1e-6`：
//!
//! 1. 乘 `2` 的幂在二进制浮点里是**精确**的（除溢出与次正规区间外），所以 `x * 2^20` 自己
//!    不引入舍入。于是唯一一次舍入就是平局取偶本身，`quantise` 可证明「只舍入一次」。换
//!    成 `1e-6` 时 `x * 1e6` 会先舍入一次，正好落在 `.5` 边界上的值可能被这一步推过界 ——
//!    这种二次舍入的隐患还随量级不同而异。
//! 2. 正好落在 `.5` 上的值在 Q20 下可精确表示，取偶规则因此是可测的，而不是近似的。
//! 3. 次正规输入同样精确缩放（乘 `2^20` 不会溢出），所以非规格化数只有一个确定答案：
//!    当 `|x| < 0.5 * 2^-20` 时量化为 0，与其他任何小值的处理一致。
//! 4. 可表示范围是 `±i64::MAX * 2^-20 ≈ ±8.8e12` —— 远超世界模拟存储的任何物理量，
//!    同时保住 20 位小数（约 6 位十进制，与设计文档建议的 `1e-6` 相当）。
```

要点：四条编号、每个数学表达式、`**加粗**`、`` `code` `` 全部保留；「exact」「round once」「double-rounding hazard」这类必须保持强度的措辞译成「精确」「只舍入一次」「二次舍入的隐患」，没有弱化成「通常/一般」。

### 6.2 `crates/world-content/tests/embedded.rs` 的 `NoUsablePattern` 事故复盘

改前：

```text
/// This is the check the pack shipped without, and it caught a real defect: eight
/// of the eleven archetypes listed no pattern that the faction channel allowed
/// (`binary_star`, `jungle_world`, `ocean_world`, `realistic_earth`,
/// `science_fiction` had no faction style at all, and `desert_world`,
/// `dying_earth`, `ice_world` had no personal-name style), so world generation
/// refused those worlds with `NoUsablePattern` the first time a layer asked for a
/// name. The rule is the intersection, not the union: a pattern is usable only
/// when the channel offers it *and* the archetype allows it.
```

改后：

```text
/// 这正是内容包当初漏掉的检查，而它抓到过一个真实缺陷：十一个原型里有八个没有列出
/// 阵营通道允许的任何模式（`binary_star`、`jungle_world`、`ocean_world`、`realistic_earth`、
/// `science_fiction` 完全没有阵营风格，`desert_world`、`dying_earth`、`ice_world` 没有
/// 人名风格），于是世界生成在某一层第一次要名字时以 `NoUsablePattern` 拒绝了那些世界。
/// 规则取交集而不是并集：一个模式只有在通道提供它**并且**原型允许它时才可用。
```

要点：11 个原型 id 原样保留，`NoUsablePattern` 保留；「只有……并且……」保留了原文「only when」的硬条件，没有松动。

### 6.3 `crates/world-content/src/model.rs` 的「为什么这里只有两个字段」

改前（节选）：

```text
/// Structural rules — `allow_sapient`, `sapient_species_count`,
/// `narrative_zoom`, `fate_anchors_count`, `requires_habitable_planet` — live in
/// `crates/world-gen/src/config.rs::Archetype::preset()`, where they are compiled
/// next to the enum and unit-tested with it. They used to be duplicated here as
/// well, with no check that the two tables agreed: `WorldRecipe::merge` silently
/// took the code table, so the content copies were dead data, and `custom` had
/// already drifted (`narrative_zoom: "regional"`, `sapient_species_count: 0`
/// against the code's `Global`/`1`).
```

改后（节选）：

```text
/// 结构性规则 —— `allow_sapient`、`sapient_species_count`、`narrative_zoom`、
/// `fate_anchors_count`、`requires_habitable_planet` —— 住在
/// `crates/world-gen/src/config.rs::Archetype::preset()`，与枚举编译在一起并随枚举做单测。
/// 它们过去在这里也抄了一份，且没有任何检查保证两张表一致：`WorldRecipe::merge` 悄悄取代码
/// 里那张，于是内容里的副本成了死数据，而 `custom` 早已漂移
///（`narrative_zoom: "regional"`、`sapient_species_count: 0`，与代码的 `Global`/`1` 不一致）。
```

要点：路径 `crates/world-gen/src/config.rs::Archetype::preset()`、字段名、漂移的具体取值全部原样保留。

## 7. 变更清单

| 路径 | 变更 | 原因 |
| --- | --- | --- |
| `crates/world-hydro/src/basin.rs` | `/// # Errors` → `/// # 错误` ×10 | AGENTS.md §5 |
| `crates/world-hydro/src/storm.rs` | `/// # Errors` → `/// # 错误` ×3 | 同上 |
| `crates/fate-engine/tests/ported_vectors.rs` | `// seed N / yarrow|coins` → `// 种子 N / 蓍草|铜钱` ×80 | 同上 |
| `crates/fate-engine/tests/yijing_old_engine_vectors.rs` | 13 处常量表说明译中文 | 同上 |
| `crates/fate-engine/tests/common/mod.rs` | `input / bazi / ziwei` 分段注释译中文 | 同上 |
| `crates/fate-engine/tests/mystic_history.rs` | 1 处错误码清单注释译中文 | 同上 |
| `crates/world-math/src/fixed.rs` | 全文注释译中文（含模块级长论证） | 同上 |
| `crates/world-math/src/int.rs` | 全文注释译中文 | 同上 |
| `crates/world-math/src/transcendental.rs` | 全文注释译中文 | 同上 |
| `crates/world-math/tests/frozen_vectors.rs` | 全文注释译中文 | 同上 |
| `crates/world-content/src/model.rs` | 315 个注释块全部译中文 | 同上 |
| `crates/world-content/src/pack.rs` | 69 个注释块全部译中文 | 同上 |
| `crates/world-content/src/error.rs` | 24 个注释块全部译中文 | 同上 |
| `crates/world-content/tests/embedded.rs` | 20 个注释块全部译中文 | 同上 |

## 8. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
| --- | --- | --- |
| `cargo test -p world-hydro` | 28 passed | §4 |
| `cargo test -p fate-engine` | 150 passed | §4 |
| `cargo test -p world-math` | 43 passed / 1 ignored | §4 |
| `cargo test -p world-content` | 34 passed | §4 |

翻译不改行为，因此不需要新增测试；判据是「改前改后逐条相同」，已满足。

## 9. 确定性和恢复

- Golden/hash：未涉及（四 crate 里 world-math 的 `frozen_vectors` 是 libm 输出位型表，本次只改其注释，表值未动，测试全绿即证明位型未变）。
- 回放：未涉及。
- 存档 round-trip：未涉及。
- 故障注入：未涉及。
- 回滚点：`.tmp/t1-comments-zh-backup/` 下有 51 个文件的改前副本，按 crate 目录结构存放，可整目录 `Copy-Item` 回滚。**不要用 `git checkout` 回滚**——按 brief §4.6，它会连同 R9 的并行改动一起回滚。

## 10. 偏差

- **与 contract 的范围偏差：无。** 只改了四个 crate 下的 12 个文件（其余 39 个文件本来就没有英文注释，未产生 diff），没有触碰 `crates/world-sim`、`crates/app-api`、`docs/`、`justfile` 等禁区。
- **与 contract 的完成度偏差：有。** fate-engine 仍有 78 行英文注释（其中正文级 0 行，全部是围栏内代码、围栏标记与纯标识符引用行）未处理；world-math 仍有 43 行同类；world-hydro 4 行同类。因此本批判 **partial** 而非 completed。
- 为什么：本次运行的迭代预算用在了 world-content（527 行，最大一块）上，fate-engine 的 src 目录（`lib.rs` 的 doc 示例、`yijing/mod.rs` 的对照表、`rng.rs` 的 JS 源码围栏）尚未逐块处理。
- 对架构/依赖/数据格式的影响：无。
- 谁批准：不适用（未越界，只是未做完）。

## 11. 未验证与风险

- 未运行项及原因：`just verify` 未跑——brief §6 明确要求不要跑（会与 R9 抢 Rust 编译锁）。因此「全仓 3,823 段测试」这一层没有验证，只验证了本批四个 crate。
- 推断项：世界其他 crate 的注释未受影响（未改过它们的文件，`git status` 里它们的改动来自 R9 的并行工作，与本批无关）。
- 已知风险 1：**不能对 `# Errors` 做无条件全局替换**。本仓 431 处 `# Errors` 里只有 13 处在本批四个 crate 内；其余分布在 `world-sim`、`app-api` 等禁区。后续批次必须按目录限定。
- 已知风险 2：**R9 的并行提交会把本批的改动卷进它的 commit**。实测：`061bfdd`「R9 收尾：提交 1:1 食物重标的未提交改动」这一条提交里，已经包含了本批对 `crates/world-hydro/src/basin.rs` 与 `storm.rs` 的 13 行改动，以及 `jobs/t1-comments-zh-small/verification.md` 的早期版本。后果有两个：一是 `git diff` 里 world-hydro 不再显示（它已经被提交了），二是本文件目前存在「已被提交的旧版本 + 工作区新版本」两份。**建议 Lead 后续按文件而不是按 commit 核对本批的范围。**
- 下一批必须处理的问题：fate-engine 剩余 78 行、world-math 剩余 43 行、world-hydro 剩余 4 行（均为围栏内内容或标识符引用行，需人工判断是否该译）。

## 12. 安全与性能

- 权限/工具/路径：只读写四个 crate 与 `jobs/t1-comments-zh-small/`、`.tmp/`。未触碰网络、模型、数据库。
- 敏感数据：无。
- 性能是否达到 contract 目标：本批无性能目标。
- 若未达到：不适用。

## 13. 关闭

- 是否允许后续 job 依赖本结果：**部分可以**。world-content 的翻译结果可以直接依赖（527 → 0，check/test 全绿）；fate-engine / world-math / world-hydro 的剩余部分不能视为已完成。
- 标记 partial 的依据：主题围栏外可译英文散文改后仅剩 1 行（链接引用定义行），但围栏内与标识符引用行仍有 124 行；且三个 crate 的 src 目录未逐块处理完。
- 回滚点：`.tmp/t1-comments-zh-backup/`。
- 需要重新评估的 ADR/未决事项：建议把「围栏内代码块是否算入英文注释统计」写进 AGENTS.md §5，否则 37,455 这个基线数字会随口径变化。
