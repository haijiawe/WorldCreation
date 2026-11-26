# JOB-0017-population-baseline 验证

| 项 | 值 |
| --- | --- |
| 判定 | **完成** |


> **绑定提交：`0ee27ae`**（"Land twelve jobs: trade, job objects, integrity, population gate, natural layer, performance, fate export, cards, MCP, capacity, model fetch, narrative read path"）。
> 本文件的数字是在该提交的工作树上跑出来的；四条收口门禁 —— `just verify`（exit 0）、`just test-replay`（exit 0）、`just test-fault-injection`（exit 0，`result=PASS windows=3/3`）、`just test-e2e-rebuild`（exit 0，`ready_in=0.68s`、`freshness=ok`）—— 均在该提交上通过；整仓 `cargo test --workspace --all-targets` 为 **141 个 target / 2310 passed / 0 failed / 8 ignored**（上一个提交 `e78b3e4` 是 1743 passed）。
> `SchemaVersion` 仍为 **5**，`kernel-vectors` 仍 3,418 B / 44 向量、`world-golden` 仍 234 向量 / 33 世界 —— 这十二个 job 没有改动 `WorldState` 的任何布局。
> 若要在别的提交上引用本文数字，先在那个提交上重跑同一组门禁。任何后续改动（尤其 `crates/world-sim/**`、`crates/world-gen/**`、`crates/world-store/**`、`assets/content/**`）都要求重跑并把新输出贴回来。

> 对应契约：`jobs/JOB-0017-population-baseline/contract.md`
> 判定：**完成**。人口测量从"某次跑出来的 print"变成了"结构化 + checked-in 基线 + 有理由的容差 +
> 非零退出的门禁"：JOB-0014 §3.2 的两条臂（706 / 759，含 `state_hash`）**逐位复现**并被钉住，
> 假红与真红都有原文证据。**JOB-0008 §3.1 的 691 / 18 / 327 在现在的实现上不复现** —— 差多少、
> 我判断的原因、需要主理人决定什么，写在 §4.3。历史文档一个数字都没改。

---

## 1. 交付物

| 类型 | 路径 | 说明 |
|---|---|---|
| 测量库 | `tools/dev/worldctl/src/census.rs`（657 行） | `Parameters` / `Report` / `run()` / `populate()` / `registry()`；19 个字段与旧 JSON 键一一对应；5 条单元测试 |
| CLI 薄壳 | `tools/dev/worldctl/src/bin/census.rs`（150 行） | 只做参数解析与输出：成功 1 个 JSON 对象进 stdout、错误进 stderr、退出码 0/1/2 |
| 库注册 | `tools/dev/worldctl/src/lib.rs` | 加一行 `pub mod census;` |
| 门禁级测试（快） | `tools/dev/worldctl/tests/census.rs`（239 行，6 条，1.07 s） | 结构 / 恒等式 / 同参数两跑逐位相等 / 开关确实改变世界 / 二进制流纪律 / usage 退出码 |
| 基线 crate | `tests/population/Cargo.toml`（37 行） | 独立 workspace（空 `[workspace]` 表），`[profile.dev] opt-level = 2` |
| 断言库 | `tests/population/src/lib.rs`（466 行） | `Baseline` / `Arm` / `Tolerance` / `violations()` / `frontier_violations()` / `describe()`；每条越界都打印 measured / baseline / delta / band / 理由 |
| 基线测试（慢） | `tests/population/tests/baseline.rs`（281 行，4 条） | 每臂跑两次（共 4 次 census），共享 `OnceLock` |
| 基线数据 | `tests/population/baseline.json`（137 行） | 两条臂的全部分布 + 16 个容差字段，每个容差都带 `*_reason` |
| 运行脚本 | `tests/population/run.ps1`（21 行） | 计时 + 透传退出码（`just` 每行一个 shell，秒表不能在 justfile 里跨行） |
| 门禁入口 | `justfile` | `test-population` recipe，注释写明慢、实测耗时、为什么不在 `verify` 里 |

**没有改的东西**：`crates/**`（一行都没动）、`apps/studio/**`、`assets/**`、`docs/**`、任何历史
`verification.md`、`jobs` 索引。**没有**新增 workspace 成员（所以 `Cargo.toml` 根、`docs/dependency-rules.json`
都不需要改，`boundary-check` 也不需要登记 —— 见 §3.6 的隔离证据）。

---

## 2. 基线结构与断言强度

### 2.1 `Report` 是可断言的结

`worldctl::census::run(&Parameters) -> Result<Report, ToolError>`，`Report` 的 19 个字段就是旧 CLI 的
JSON 键：`seed archetype beings ticks trade movement forage spawn locations alive births deaths
identity alive_by_location deaths_by_location grain_by_location transport{shipped,delivered,burned,levy}
tick state_hash`。`transition` 之外还有 `identity_holds()`（`beings + births − deaths == alive`，`i128`
中间精度）与 `identity()`（`"1000 + 18 - 312 = 706"` 这种自解释字符串）。

`census` 二进制是同一函数之上的薄壳：`tools/dev/worldctl/tests/census.rs` 里既有进程内调用
（`worldctl::census::run(&tiny())`，8 being / 5 tick，毫秒级），也有对 `CARGO_BIN_EXE_census` 的子进程
断言（一个 JSON 对象、空 stderr、19 个键、6 种坏调用退出 2 且 stdout 干净）。

### 2.2 `baseline.json` 钉住的点

`realistic_earth` / seed **1** / **1,000** being / **1,000** tick / `spawn even` / **movement off** /
**forage off**（JOB-0014 §3.2 的 market-only 消融：本地野果通道关闭、移动关闭，市场是唯一食物通道），
两条臂 `trade_off` 与 `trade_on`。

### 2.3 三层断言，强度不同（这是本批设计的核心）

| 层 | 断言什么 | 强度 | 为什么这个强度 |
|---|---|---|---|
| L1 确定性 | 同 seed 两跑 `state_hash` 相等，且整份 `Report` 相等（`assert_eq!`） | **严格相等** | 契约要求的就是"可复现"：整数确定性下同输入必须逐位同输出。允许容差会把"确定性丢了"这种最严重的回归放过去 |
| L2 计数 | 两条臂的 alive / births / deaths / 每地点死亡 / transport / grain 落在 `baseline.json` 的带内 | **容差**，每个带都带理由 | 契约明确禁止"等于基线"：合法常量重调会让这些数字动，无关改动不许炸 |
| L3 来源 | 实测 `state_hash` 与基线记录的 hash 比较，打印 `BIT-IDENTICAL` / `different` | **只打印，不判红** | `state_hash` 哈希整个世界状态，任何上游常量重调都会改变它。把它做成硬断言 = 无关改动必炸，正好违反契约 §2 非目标 |

也就是说：**"可复现"用严格断言守，"设计意图"用容差守，"来源"只作旁证**。

---

## 3. 证据

### 3.1 两次跑：完整结构化输出（同 seed 逐位相等）

`just test-population`（每臂两次，共 4 次 census）。测试实际打印的 `--nocapture` 原文：

```text
trade_off/run1: alive=706 births=18 deaths=312 identity="1000 + 18 - 312 = 706" tick=1000 locations=14 state_hash=adbbce2f1bc7fd97c8ec30e97aa5e4c649a7578f2fb275ed209b471387b33404 deaths_by_location={"continental_dry site 1":24,"continental_dry site 2":24,"ice_cap site 1":72,"ice_cap site 2":72,"oceanic site 1":2,"oceanic site 2":1,"tundra site 1":59,"tundra site 2":58} transport=0/0/0/0
trade_off/run2: alive=706 births=18 deaths=312 identity="1000 + 18 - 312 = 706" tick=1000 locations=14 state_hash=adbbce2f1bc7fd97c8ec30e97aa5e4c649a7578f2fb275ed209b471387b33404 deaths_by_location={"continental_dry site 1":24,"continental_dry site 2":24,"ice_cap site 1":72,"ice_cap site 2":72,"oceanic site 1":2,"oceanic site 2":1,"tundra site 1":59,"tundra site 2":58} transport=0/0/0/0
trade_on/run1: alive=759 births=18 deaths=259 identity="1000 + 18 - 259 = 759" tick=1000 locations=14 state_hash=f1c4521a588ebdcba602b3e40ed42081c810ad85da4361f424ea44e80eb7e35e deaths_by_location={"continental_dry site 1":18,"continental_dry site 2":19,"ice_cap site 1":72,"ice_cap site 2":72,"oceanic site 1":2,"oceanic site 2":1,"tundra site 1":36,"tundra site 2":39} transport=45206/38409/6797/53299
trade_on/run2: alive=759 births=18 deaths=259 identity="1000 + 18 - 259 = 759" tick=1000 locations=14 state_hash=f1c4521a588ebdcba602b3e40ed42081c810ad85da4361f424ea44e80eb7e35e deaths_by_location={"continental_dry site 1":18,"continental_dry site 2":19,"ice_cap site 1":72,"ice_cap site 2":72,"oceanic site 1":2,"oceanic site 2":1,"tundra site 1":36,"tundra site 2":39} transport=45206/38409/6797/53299
trade_off/provenance: measured hash is BIT-IDENTICAL to the recorded hash
trade_on/provenance: measured hash is BIT-IDENTICAL to the recorded hash
```

**两跑逐位相等**：`trade_off` 的 run1 与 run2 是同一行文字；`trade_on` 同样。`state_hash` 相等不是
近似，是 `assert_eq!` 通过（第二层保险是整份 `Report` 的 `assert_eq!`）。

`cargo run -p worldctl --bin census -- --seed 1 --beings 1000 --ticks 1000 --movement off --forage off
--trade off --pretty` 的完整输出（release，10.45 s）：

```json
{
  "alive": 706,
  "alive_by_location": {
    "continental_dry site 1": 47,
    "continental_dry site 2": 47,
    "oceanic site 1": 69,
    "oceanic site 2": 70,
    "tropical_monsoon site 1": 72,
    "tropical_monsoon site 2": 72,
    "tropical_rainforest site 1": 81,
    "tropical_rainforest site 2": 81,
    "tropical_savanna site 1": 71,
    "tropical_savanna site 2": 71,
    "tundra site 1": 12,
    "tundra site 2": 13
  },
  "archetype": "realistic_earth",
  "beings": 1000,
  "births": 18,
  "deaths": 312,
  "deaths_by_location": {
    "continental_dry site 1": 24,
    "continental_dry site 2": 24,
    "ice_cap site 1": 72,
    "ice_cap site 2": 72,
    "oceanic site 1": 2,
    "oceanic site 2": 1,
    "tundra site 1": 59,
    "tundra site 2": 58
  },
  "forage": false,
  "grain_by_location": {
    "continental_dry site 1": 2,
    "continental_dry site 2": 0,
    "oceanic site 1": 7,
    "oceanic site 2": 7,
    "tropical_monsoon site 1": 5725,
    "tropical_monsoon site 2": 5730,
    "tropical_rainforest site 1": 21004,
    "tropical_rainforest site 2": 21004,
    "tropical_savanna site 1": 9,
    "tropical_savanna site 2": 9,
    "tundra site 1": 7,
    "tundra site 2": 5
  },
  "identity": "1000 + 18 - 312 = 706",
  "locations": 14,
  "movement": false,
  "seed": 1,
  "spawn": "even",
  "state_hash": "adbbce2f1bc7fd97c8ec30e97aa5e4c649a7578f2fb275ed209b471387b33404",
  "tick": 1000,
  "ticks": 1000,
  "trade": false,
  "transport": {
    "burned": 0,
    "delivered": 0,
    "levy": 0,
    "shipped": 0
  }
}

```

`trade_on` 的同一份输出（release，10.71 s）只列变化处：`alive 759`、`deaths 259`、
`deaths_by_location` 的 tundra 36/39 与 continental_dry 18/19（ice_cap 72/72 与 oceanic 2/1 不变）、
`grain_by_location` 变成每个有市场的地点 599 g 上下（frontier 2–7 g → 599 g）、
`transport {shipped: 45206, delivered: 38409, burned: 6797, levy: 53299}`、
`state_hash f1c4521a588ebdcba602b3e40ed42081c810ad85da4361f424ea44e80eb7e35e`。

> 注：`alive_by_location` / `grain_by_location` 只有 **12** 个 key，不是 14。原因是
> **市场是懒创建的**：`ice_cap` 两地在 `CLIMATE_YIELD_BP[13] = 0` 下永无 harvest，也就永无台账，
> 贸易系统又只遍历既有 market —— 这正是 JOB-0014 §7 缺口①"没有市场的地点贸易到不了"的机制，
> 也是 ice_cap 在两条臂里都死 144 人（72+72）、完全相同的原因。基线记录的就是这 12 个 key，
> 门禁断言的是"每个台账都属于一个真实地点"，**不是**"14 个地点都有市场"（后者是假的）。

### 3.2 假红证明：故意把基线改成明显错误的值

把 `baseline.json` 的 `arms.trade_off.alive` 从 `706` 改成 `1059`（+50%），跑
`just test-population`。原始失败文本：

```text
trade_off: alive: measured 706, baseline 1059, delta -353 (-33.3%), allowed ±2.0% (±21.2) — ±2% is ±14 beings of 706. It must absorb a legitimate re-tune that moves a handful of lives, and the measured anchor is the cohort size: changing the starting population by ±1% (990/1,010 beings) moved alive by at most 1.2% (706 → 704/711; 759 → 755/768), so 2% covers that with margin. It must still catch what the gate exists for: turning trade off is worth 7.5% (759 → 706) and opening the local forage channel is worth 7.5% the other way (706 → 759), so either design change spills outside the band, while a one-rung hunger tweak does not.
thread 'both_arms_stay_inside_the_committed_baseline_bands' (26228) panicked at tests\baseline.rs:111:5:
population baseline drift (1 problem(s)):
...
test result: FAILED. 3 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 59.94s
test-population: 60.3 s wall, exit 101
FAKERED_EXIT=101
```

（顺序按原始输出：`panicked at` 在 `population baseline drift (1 problem(s)):` 上一行，
`trade_off: alive: ...` 是它的第一条问题。`exit 101` 是 `cargo test` 的失败码，recipe 原样透传。）
随后把基线改回 `706`。

### 3.3 真红证明：真实的**行为差异**（不是篡改基线常量）

把 `baseline.json` 的 `world.forage` 从 `false` 改成 `true` —— 这会把**本地野果通道**重新打开
（同一 seed、同样 1,000 being / 1,000 tick，一行 crate 源码都没改）。跑 `just test-population`：

```text
thread 'the_baseline_documents_the_ablation_it_claims' (23992) panicked at tests\baseline.rs:199:9:
trade_off: the baseline must be the market-only ablation (movement and forage off), otherwise trade is not the only food channel and the comparison means nothing
trade_off: alive=759 births=18 deaths=259 identity="1000 + 18 - 259 = 759" tick=1000 locations=14 state_hash=75076cbee44fc2e1019a80cea46fb21110183dfa18db1c44adf900e55175c7d6 deaths_by_location={"continental_dry site 1":15,"continental_dry site 2":13,"ice_cap site 1":59,"ice_cap site 2":59,"tundra site 1":57,"tundra site 2":56} transport=0/0/0/0
trade_on: alive=834 births=18 deaths=184 identity="1000 + 18 - 184 = 834" tick=1000 locations=14 state_hash=0c110fffa7ae36146edd7f356407967fe3e1c3fbd0bda2b0531df5726cf32ec7 deaths_by_location={"continental_dry site 1":6,"continental_dry site 2":7,"ice_cap site 1":59,"ice_cap site 2":59,"tundra site 1":25,"tundra site 2":28} transport=45361/38528/6833/53607
thread 'both_arms_stay_inside_the_committed_baseline_bands' (24420) panicked at tests\baseline.rs:111:5:
population baseline drift (14 problem(s)):
trade_off: alive: measured 759, baseline 706, delta +53 (+7.5%), allowed ±2.0% (±14.1) — …（理由同上）
trade_off: deaths: measured 259, baseline 312, delta -53 (-17.0%), allowed ±2.5% (±7.8) — …
trade_off: deaths_by_location[continental_dry site 1]: measured 15, baseline 24, delta -9, allowed ±4 — …
trade_off: deaths_by_location[continental_dry site 2]: measured 13, baseline 24, delta -11, allowed ±4 — …
trade_off: deaths_by_location[ice_cap site 1]: measured 59, baseline 72, delta -13, allowed ±4 — …
trade_off: deaths_by_location[ice_cap site 2]: measured 59, baseline 72, delta -13, allowed ±4 — …
trade_on: alive: measured 834, baseline 759, delta +75 (+9.9%), allowed ±2.0% (±15.2) — …
trade_on: deaths: measured 184, baseline 259, delta -75 (-29.0%), allowed ±2.5% (±6.5) — …
trade_on: deaths_by_location[continental_dry site 1]: measured 6, baseline 18, delta -12, allowed ±4 — …
test result: FAILED. 2 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 59.60s
test-population: 59.9 s wall, exit 101
DRIFT_JUST_EXIT=101
```

三条独立信号同时触发：(a) 计数越界（alive/deaths），(b) 每地点死亡分布越界（14 条里 11 条是地点），
(c) 基线自身的一致性检查（"这必须是 market-only 消融"）直接拒绝一个改变了实验条件的基线。
随后把 `world.forage` 改回 `false`，重跑 `just test-population` 回到 green（§3.5）。

> 这条真红还顺带证实了一个**巧合**：`trade_off + forage on` 得到 759 / 259，与 `trade_on + forage off`
> 的 759 / 259 数值相同、hash 不同。两者是"两条不同的食物通道各救了一批人"，不是同一个世界。

### 3.4 recipe 耗时、非零退出、是否适合进 CI

| 场景 | 实测 | 说明 |
|---|---|---|
| `just test-population`，warm target，机器空闲 | **49.9 s**（测试体 49.44 s） | 4 次 census：trade_off 两次 + trade_on 两次 |
| `just test-population`，warm target，机器被别的构建占着 | **93.8 s**（测试体 71.48 s） | 同一个二进制、同一份基线，只是并发负载；说明这个数字对负载敏感 |
| 依赖改动后首跑（要重编 app-api + worldctl） | 66.1 s | 缓存失效时的典型值 |
| 全新 target（`.tmp/target-population` 删掉） | **151.7 s**（测试体 75.68 s，`exit 0`） | 一次性的构建约 76 s |
| 单臂 release census | 10.45 s（off）/ 10.71 s（on） | `cargo run --release`，就是历史 §3.2 那两次的量级 |
| 单臂 debug census | 118.79 s / 125.42 s | 所以 `tests/population` 的 dev profile 是 `opt-level = 2` |
| 假红 / 真红 | 60.3 s / 59.9 s，两者 `exit 101` | recipe 透传非零退出码 |

**耗时读法**：这 4 次 census 本身是 4 × ~10.5 s ≈ 42 s，其余是构建 + 测试框架。所以
"warm ~50 s" 是这台机器空闲时的下限，"cold 151.7 s" 是首跑代价，中间的 93.8 s 说明
**并发负载能把测试体从 49 s 抬到 71 s** —— 进 CI 时要按 150 s 量级做预算，不要按 50 s。

**冷启动：第一次尝试失败过，原因在工作区之外**。早先删掉 `.tmp/target-population` 后跑了两次，
两次都在编译阶段 `exit 101`，**测试体一次都没执行**（57.2 s / 55.6 s 是"编译失败花了多久"）。
原因是 `crates/world-sim` 当时正被另一个单元改（生态层：新增 `crates/world-sim/src/nature/`、
`src/systems/nature_life_system.rs`、`Mutation::SetBiomass / SetRegionCapacity / SetLocationCapacity /
AddSpecies`）。原始编译错误：

```text
error[E0004]: non-exhaustive patterns: `&Mutation::SetBiomass { .. }`, `&Mutation::SetRegionCapacity { .. }`, `&Mutation::SetLocationCapacity { .. }` and 1 more not covered
   --> D:\WorldCreation\crates\world-sim\src\applier.rs:445:11
   --> D:\WorldCreation\crates\world-sim\src\change.rs:503:15
   --> D:\WorldCreation\crates\world-sim\src\change.rs:531:15
error: could not compile `world-sim` (lib) due to 4 previous errors
...
error[E0277]: the trait `From<i32>` is not implemented for `u32`
   --> ...\crates\world-sim\src\systems\nature_life_system.rs:297
error: could not compile `world-sim` (lib) due to 1 previous error
test-population: 57.2 s wall, exit 101
```

等那轮改动落地、`world-sim` 重新编译通过后，第三次冷启动测到了 **151.7 s / exit 0**（见 §3.7）。

**是否适合进 CI**：仓库目前**没有 CI 配置**（`.github/` 下没有 workflow 文件，`git ls-files .github` 为空），
所以没有"挂进去"的对象。就性质而言：~50 s 属于"可以在 pre-merge 跑、不该在每次保存跑"的量级；
它被**故意**排除在 `just verify` 与 `cargo test --workspace` 之外，因为后者要快。如果以后建 CI，
建议只在改动 `crates/world-sim` 或引用人口数字的 PR 上跑（§7 交接）。

### 3.5 门禁（全部原始退出码）

```text
just test-population                 -> exit 0，4 passed，49.9 s wall（最终 green）
cargo test -p worldctl --all-targets -> exit 0
    running 29 tests  ... ok（lib 单元，含 census 模块 5 条）
    running  6 tests  ... ok（tests/census.rs，1.07 s）
    running 13 tests  ... ok（tests/golden.rs，3.28 s）
    running  4 tests  ... ok
cargo clippy -p worldctl --all-targets -- -D warnings -> exit 0（无 warning；捕获时刻的值，
    生态层进树后被别人的 12 条 lint 拖红，见 §3.7 —— 本批文件始终零告警）
cargo fmt -p worldctl -- --check                       -> exit 0
cargo fmt --manifest-path tests/population/Cargo.toml -- --check -> exit 0
cargo run -q -p boundary-check -- --rules docs/dependency-rules.json -> exit 0
```

`cargo test --workspace` **不会**捡到 `tests/population`：它有自己的空 `[workspace]` 表，是独立
workspace 根。证据：

```text
$ cargo metadata --no-deps | grep population-baseline     -> （无匹配）
$ cargo pkgid -p population-baseline
error: package ID specification `population-baseline` did not match any packages
```

### 3.6 隔离的代价与收益（明写）

- 收益：`cargo test --workspace` 不变慢；`boundary-check` 不需要为它登记 module（`docs/dependency-rules.json`
  没动），也不需要改根 `Cargo.toml`。
- 代价：它**只有** `just test-population` 会跑。谁忘了跑，谁就享受不到门禁。recipe 注释里写明了
  "SLOW, and deliberately outside `verify`"，并把"什么时候该跑"写成了可执行的句子（改人口/需求/消费/贸易
  系统时，或某个 job 引用人口数字时）。

### 3.7 落地后的再验证（别人的改动进来之后，基线还成立吗）

本批取证期间，`crates/world-sim` 同时在被另一个单元改（生态层：`src/nature/`、
`nature_life_system.rs`、`needs_system` / `population_system` 把 `being.born` / `being.died` 的
**发行点**从叙事系统搬进各自系统、payload 与 actor 都变了）。这是最危险的场景：基线是不是
只是"某个瞬间的巧合"？

**那不是巧合 —— 落地后重跑，哈希逐位不变，门禁 green**：

```text
trade_off/run1: alive=706 births=18 deaths=312 ... state_hash=adbbce2f1bc7fd97c8ec30e97aa5e4c649a7578f2fb275ed209b471387b33404 deaths_by_location={"continental_dry site 1":24,"continental_dry site 2":24,"ice_cap site 1":72,"ice_cap site 2":72,"oceanic site 1":2,"oceanic site 2":1,"tundra site 1":59,"tundra site 2":58} transport=0/0/0/0
trade_off/run2: alive=706 births=18 deaths=312 ... state_hash=adbbce2f1bc7fd97c8ec30e97aa5e4c649a7578f2fb275ed209b471387b33404 ...（与 run1 同）
trade_on/run1:  alive=759 births=18 deaths=259 ... state_hash=f1c4521a588ebdcba602b3e40ed42081c810ad85da4361f424ea44e80eb7e35e ... transport=45206/38409/6797/53299
trade_on/run2:  与 run1 同
trade_off/provenance: measured hash is BIT-IDENTICAL to the recorded hash
trade_on/provenance:  measured hash is BIT-IDENTICAL to the recorded hash
trade effect: alive 706 → 759 (+53), deaths 312 → 259, frontier deaths 309 → 256
frontier reduction: 309 → 256 deaths (17.2%), expected at least 10.0%
tundra reduction: 117 → 75 deaths (35.9%), expected at least 25.0%
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 71.48s
test-population: 93.8 s wall, exit 0
```

这次跑是在 `world-sim` 重新编译通过、生态层已经进树的情况下做的，**四个数字、两个哈希、
每地点死亡分布全部与 §3.1 相同**。（时间 71.48 s 而不是 49.44 s，是机器被其他构建占着的缘故，
与结果无关 —— 见 §3.4。）

**同一轮的 worldctl 门禁**：

```text
cargo test -p worldctl --all-targets                 -> exit 0（含 6 条 census 测试、13 条 golden）
cargo fmt -p worldctl -- --check                     -> exit 0
cargo run -q -p boundary-check -- --rules docs/dependency-rules.json -> exit 0
cargo clippy -p worldctl --all-targets -- -D warnings -> exit 101（12 条错误）
```

clippy 那 12 条**全部**在另一个单元的生态代码里，本批文件零告警：

```text
--> crates\world-sim\src\nature\ecology.rs:100:21        --> crates\world-sim\src\nature\mod.rs:131:5
--> crates\world-sim\src\nature\ecology.rs:273:5         --> crates\world-sim\src\nature\race.rs:257:5
--> crates\world-sim\src\nature\environment.rs:91:6      --> crates\world-sim\src\systems\nature_life_system.rs:126:21
--> crates\world-sim\src\nature\individuals.rs:188:34    --> crates\world-sim\src\systems\nature_life_system.rs:240:9
--> crates\world-sim\src\nature\individuals.rs:189:39    --> crates\world-sim\src\systems\nature_world_system.rs:259:21 / 271:24 / 311:37
```

（本批自己的 clippy 曾经 `exit 0` —— 见 §3.5 —— 现在被依赖 crate 的 lint 拖红。改它属于
`crates/world-sim`，不在本批写作用域，如实记录。）

---

## 4. 与历史文档数字的差异（不改历史，只报告）

### 4.1 JOB-0014 §3.2：**逐位一致**，现在正式进门禁

| 量 | JOB-0014 §3.2 记录 | 本次实测 | 差 |
|---|---|---|---|
| trade off alive / births / deaths | 706 / 18 / 312 | **706 / 18 / 312** | 0 |
| trade on alive / births / deaths | 759 / 18 / 259 | **759 / 18 / 259** | 0 |
| trade off `state_hash` | `adbbce2f…b33404` | **完全一致** | 0 |
| trade on `state_hash` | `f1c4521a…7e35e` | **完全一致** | 0 |
| trade off `deaths_by_location` | ice_cap 72/72、tundra 59/58、continental_dry 24/24、oceanic 2/1 | **完全一致** | 0 |
| trade on `deaths_by_location` | ice_cap 72/72、tundra 36/39、continental_dry 18/19、oceanic 2/1 | **完全一致** | 0 |
| transport shipped / delivered / burned / levy | 45,206 / 38,409 / 6,797 / 53,299 | **完全一致** | 0 |

结论：JOB-0014 的数字**不需要任何修正**，它们本来就是对的；缺的只是"没人能再跑一遍"。现在
`just test-population` 就是那个"再跑一遍"，而且漂移会非零退出。
（`docs/06-feature-matrix.md:57` 引用的 706 / 759 / 45,206 / 6,797 / 53,299 与两个 hash 同样一致。）

### 4.2 JOB-0014 §3.3 的 691 vs 706 对照：与本次实测一致

JOB-0014 §3.3 写"JOB-0008 的 691 与本批 706 差 +2.2%、deaths 327 vs 312 差 −4.6%，309/312 死亡
落在同样 6 个冷地点"。本次实测 trade_off 臂 309/312 = 99.0% 落在 frontier 六地点 —— 与它一致，
无需修正。

### 4.3 JOB-0008 §3.1 的 691 / 18 / 327：**在现在的实现上不复现**

这是本次最重要的负面发现。JOB-0008 §3.1 记录的参数化是"14 个系统、movement 与 forage 都在"，
`realistic_earth` / seed 1 / 1,000 being / 1,000 tick。我用同一个 census 把这四个开关的组合都跑了
（release，seed 1，1,000 being / 1,000 tick）：

| movement | forage | alive | births | deaths | 单地点最大聚集 | 耗时 |
|---|---|---|---|---|---|---|
| off | off（**基线/门禁**） | **706** | 18 | 312 | 81（rainforest site 1） | 10.45 s |
| off | on | 759 | 18 | 259 | 113（tundra site 1） | 10.7 s |
| **on** | **on**（JOB-0008 形状） | **2122** | **1122** | **0** | **2120 / 2122 在 rainforest site 1** | 79.8 s |
| on | off | 1869 | 1110 | 241 | 1867 / 1869 在 rainforest site 1 | 58.6 s |

差异：alive 691 → **2122**（+207%），births 18 → **1122**（×62），deaths 327 → **0**。

**我判断的原因**（未经证实，属猜测，需要主理人决定）：
1. 现在默认注册表是 **15 个系统**（JOB-0008 当时是 14），农业/容量/需求常量在这之后被改过；
2. 只要 `movement` 打开，`MovementSystem` 会把 being 迁到食物最多的地点，而 `tropical_rainforest`
   的产出极高 → 出现"单点巨城"（2120/2122 在一个地点）；随后
   `PopulationSystem` 的出生座位上限 `food_capacity / 16` 在高产出地点极大，于是 births 爆炸、
   而迁移过来的人不再饿死，deaths 归零；
3. 因此 JOB-0008 的 691/18/327 对应的**是一个已经不存在的世界行为**：要么当时的 movement 语义/
   农业常量不同，要么当时它的 harness 还绑着别的参数（它的 harness 已删除，无法确认）。

**为什么这不是我该修的**：契约 §2 非目标写明"若漂移原因是实现 bug，只报告、不改 `crates/**`"。
这条既可能是"movement + 高产出导致的人口坍缩"这一设计问题，也可能是 JOB-0008 的参数化与今天不同 ——
**需要主理人决定**：(a) 认定 JOB-0008 的数字是历史、把 CAP-050 的引用换成受门禁保护的 706/759；
(b) 或者把 movement-on 的行为当 bug 立项（那属于 `crates/world-sim`，不是本批写作用域）。
**本批没有改任何历史文档来迁就新数字。**

### 4.4 `docs/06-feature-matrix.md:51` 的 "673/190/327" 读法

该行写"关掉 `population_system` 的对照组精确复现 JOB-0007 的 673/190/327"。JOB-0008 §3.1 的表格是
`alive 673 / 真实首死 tick 190 / deaths 327`，即 **190 是 tick 不是 births**。两处数字一致，
但三连写法的第二个位置容易被读成 births；这不是矛盾，只是读法风险，记录在此，不改文档。

---

## 5. 容差与理由（以及"什么会踩出去"）

| 带 | 值 | 实测锚点（本机、seed 1） | 理由 | 踩出去意味着 |
|---|---|---|---|---|
| alive | ±2.0% | 队列 ±1%（990/1,010 being）只让 alive 动 ≤1.2%；trade on/off 差 7.5%，forage 通道差 7.5% | 吸收合法重调、放过无关改动 | 人口机制或食物供给被改动到"设计主张级别" |
| births | ±3 绝对 | 队列 ±1% 让 births 动 ±2（18 → 16/20）；1 个 birth 就是 5.6% | 18 这么小的整数上，百分比是噪声 | 繁殖系统被关掉或被改动（18 → 0 必红） |
| deaths | ±2.5% | 队列 ±1% 动 1.9%（312 → 306）；forage 通道动 17%，trade 动 20% | 与 alive 互补，同一次跑同时验 | 死亡机制（饥饿/贸易）被改动 |
| 每地点死亡 | ±4 绝对 | 队列 ±1% 最多动 3（tundra site 1） | 小整数、逐地点舍入 | 死亡地理分布变了（JOB-0014 的 tundra −42 / continental_dry −11 都远超） |
| transport 四计数 | ±5% | 队列 ±1% 只动 shipped 0.16–0.25% | 1,000 tick 累加量的量级断言 | 运力/损耗/税率被改动 |
| grain 每地点 | max(5%, 40 g) | frontier 库存 0–9 g（150% = 3 g 是噪声），stocked 599–21,004 g | 两段式库存，百分比对小库存无意义 | 贸易再分配消失（2–7 g → 599 g 是数量级变化） |
| frontier 死亡占比 | ≥90% | 实测 309/312 = 99.0%（off）、256/259 = 98.8%（on） | 饥荒地理结构 | 饥荒转移到肥沃带 |
| trade 存活增量 | ≥30 being | 实测 +53；队列噪声 ≤9 | 设计决定本身的门槛 | 贸易不再值得做 |
| frontier 死亡下降 | ≥10% | 实测 17.2%（309 → 256） | 贸易效果的下限 | 贸易效果消失/反转 |
| tundra 死亡下降 | ≥25% | 实测 35.9%（117 → 75） | JOB-0014 最清楚的数字 | 同上 |

每条理由都**写在 `baseline.json` 里**（字段名 `*_reason`），并且测试会拒绝少于 40 字符的理由
（`the_baseline_documents_the_ablation_it_claims`）—— 一个没有理由的容差是"未解释的数字"，不许进基线。

---

## 6. 未验证项（明写）

1. **只钉了一个 seed**：seed 1。观测过 seed 1–5（trade off alive 706 / 674 / 852 / 731 / 835），
   但没有把跨 seed 分布做成断言：seed 间差 ±13%，比容差宽得多，说明**单点基线不能代表总体**。
2. **没做参数扫描**：beings 只做了 ±1% 队列（990 / 1,010），ticks 没扫；运力 120 g、损耗 4%、
   抽成 200 bp 这些常量的敏感性没测。
3. **跨机器未取证**：本机两次跑逐位相等（§3.1），但没在两台机器/两个 OS 上跑过。整数确定性
   理论上不该受 CPU 影响；**但没有证明**（world-sim 里是否存在 `f32/f64` 参与状态、不同 MSVC/LLVM
   是否可能改变结果，未审计）。
4. **debug vs release 一致**（有证据但只在一台机器）：debug 臂 118.79 s / 125.42 s 跑出的
   706 / 759 与 hash，与 release 10.45 s / 10.71 s 的结果**完全相同** —— 说明优化级别不影响结果，
   但不等于"换编译器版本也不影响"。
5. **recipe 耗时只是本机实测**（§3.4），且**对并发负载敏感**：同一份基线、同一个二进制，
   机器空闲时 49.9 s，被其他构建占着时 93.8 s（测试体 49.44 s → 71.48 s）。进 CI 请按 150 s
   量级预算。仓库当前没有 CI（`.github/` 无 workflow），所以"挂进 CI"这件事没有对象可挂。
5b. **基线在生态改动落地后重验过，但不是"持续监控"**：§3.7 证明它在那一轮 `world-sim` 改动之后
   仍然逐位成立。但那是**一次**抽查，不是"每次上游改动都自动重跑"——`tests/population` 是独立
   workspace，只有人跑 `just test-population` 才会检查。
6. **`grain_by_location` 只有 12 个 key**（ice_cap 无市场）。基线记录的是 12 个；门禁断言
   "台账属于真实地点"而不是"14 个地点都有台账"。谁要断言后者，先得修 `CLIMATE_YIELD_BP[13] = 0`
   的机制 —— 那是 `crates/world-sim`，不在本批。
7. **JOB-0008 参数化不在门禁里**（§4.3）：既要不到它的 harness，也没有在四个开关组合里找到它的数字。
8. **没改 jobs 索引 / docs / 其他 job 的 verification.md**（写作用域外，见契约 §3）。如果仓库需要
   "新 job 登记进索引"，那一步留给主理人。

---

## 7. 交接

- **什么时候跑**：改 `crates/world-sim` 的 `population` / `needs` / `consumption` / `trade` 系统之后；
  任何 job 要在文档里引用人口数字之前。
- **基线怎么改**：测试失败文本的最后一行就写着做法 —— "If the change that moved these numbers is
  intended, update the baseline in the same commit and say which design decision moved it; if it is not
  intended, the cause is in world-sim." 即：同一个 commit 里改 `baseline.json` 的 `arms` 数值与
  `state_hash`，并在 job 文档里写明是哪个设计决定移动了它们。
- **新增一条臂**：在 `baseline.json` 的 `arms` 里加条目、在 `tests/population/src/lib.rs` 的
  `ARMS` 里加名字即可（`parameters()` 从 `world` 块 + `trade` 布尔生成参数）；现有 4 条测试会自动覆盖。
- **不要**把 `state_hash` 做成硬断言（§2.3 的理由）；也不要为了让它绿而改基线 —— 先看 §4.3 那种
  "行为变了"的情况。

---

## 8. 主理人复核（2026-11-17，自然层落地之后）

### 8.1 门禁在 19 系统的树上重跑通过

`just test-population` → exit 0、`162.2 s wall`、`4 passed`，两臂与 committed baseline **逐位相同**：

- `trade_off`：`alive=706 births=18 deaths=312 identity="1000 + 18 - 312 = 706" tick=1000 locations=14`
  `state_hash=adbbce2f1bc7fd97c8ec30e97aa5e4c649a7578f2fb275ed209b471387b33404`，测试自己打印
  `trade_off/provenance: measured hash is BIT-IDENTICAL to the recorded hash`。
- `trade_on`：`alive=759 births=18 deaths=259` `state_hash=f1c4521a588ebdcba602b3e40ed42081c810ad85da4361f424ea44e80eb7e35e`，
  同样 `BIT-IDENTICAL`；`transport=45206/38409/6797/53299`。
- 逐地点死亡与基线一致：off 臂 `{"continental_dry site 1":24,"continental_dry site 2":24,"ice_cap site 1":72,"ice_cap site 2":72,"oceanic site 1":2,"oceanic site 2":1,"tundra site 1":59,"tundra site 2":58}`；
  on 臂 `ice_cap` 两地点仍是 72/72（贸易救不到，见 JOB-0014 的 `CLIMATE_YIELD_BP[13] = 0` 缺口）。

### 8.2 但「逐位相同」的原因不是自然层零变更，而是 census 根本没有自然层

这条是本 job 必须记下的口径限制，比上面的绿灯更重要：

- `tools/dev/worldctl/src/census.rs:492` 的 `registry(trade, movement)` 是**手写的 15 个系统清单**
  （`Calendar/Needs/Cognition/Resource/Contact/Narrative/Chronicle/Agriculture/Production/Consumption/Market/Population/Faction/Technology/CivilizationStage`），
  再按 flag 追加 `MovementSystem` / `TradeSystem`。**它不含 `NatureWorldSystem`（18）与 `NatureLifeSystem`（19）**；
  `:307` 那句「the shipped seventeen systems」是陈旧注释。
- 对照：`world_sim::systems::default_registry()` **含** 18、19，`worldctl new`（`tools/dev/worldctl/src/commands.rs:93/135`）
  与 `tests/performance`（`tests/performance/src/measure.rs:502`）用的是它。
- 状态门（`crates/world-sim/src/nature/mod.rs:110`）在 census 世界里其实是**真**的：`tools/dev/worldctl/src/world.rs:153`
  设 `primary_planet`，157–188 行填 `regions`/`locations`。所以 census 缺的是**注册表那道门**，不是状态那道门。

结论：**JOB-0008、JOB-0014、JOB-0017 的全部人口数字，都是在「世界有 planet 与 regions、但跑世界的 registry 里没有自然层」
这一种配置下测出来的。**它不是错误，但它是一个必须与数字同时引用的口径——任何人拿这些数字去论证「自然层对人口的影响」
都是无效论证，因为自然层根本没参与。

### 8.3 由此产生的两条纪律

1. **谁要动 census 的注册表，必须在同一个提交里重定基线**：加进 18、19 会一次性移动本文件 §2 的两条 hash 与两臂计数，
   并连带使 JOB-0008（691/18/327）与 JOB-0014（706→759）的对照口径失效。这属于设计决定，不是顺手改动。
2. **引用人口数字时必须写明入口**：`worldctl census`（15 系统 + 可选 movement/trade，无自然层）与 `worldctl new`
   （`default_registry()`，19 系统）不是同一个世界，两者的 `state_hash` 不可互相比较。

### 8.4 我没有改这个 job 的任何数字

`tests/population/baseline.json` 的 mtime 仍是 2026-11-17 01:12:23，内容未被本复核触碰。上面 8.2 只增加口径说明，
不改变任何断言、容差或基线值。
