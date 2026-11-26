# JOB-0029 — 人口门禁补臂：验证报告

| 项 | 值 |
| --- | --- |
| 判定 | **partial** |

> **绑定提交：`4df375e`**（`Widen the population gate to four arms and prove what the census
> registry measures`）。本文件的数字来自该提交的树：`just test-population` exit 0（11 条测试、
> 19.2 s / 21.9 s / 24.2 s 三次）、`cargo fmt --manifest-path tests\population\Cargo.toml --
> --check` exit 0、`cargo clippy --manifest-path tests\population\Cargo.toml --all-targets --
> -D warnings` exit 0、`SchemaVersion` 仍 5、`kernel-vectors` 3,418 B / 44 向量与 `world-golden`
> 234 向量 / 33 世界均未重生成。四条变异在同一棵树上跑出红，且每次还原都经 SHA-256 核对。
>
> 施工单元：`u-pop-arms`（census 库那一半）+ 主理人接续（四臂、容差、测试、变异、本文档）。
> 该单元回报「完成」时只落了一半：`tools/dev/worldctl/src/census.rs` 里的
> `Parameters{movement, forage}`、`Layers`、`registry_with_layers`、`run_with_layers` 都在，
> 但 `baseline.json` 仍是两臂、没有 `verification.md`、没有新测试。以下由主理人补齐并复核。

## 1. 身份与判定

- **判定：partial**。门禁本身补齐并守住了（四臂、旧两臂逐位不变、四条变异全红），
  但覆盖仍有三条实缺口写在 §7，尤其「只有 seed 1 / realistic_earth / 两个点的灵敏度锚」。
- 基线树：`f19cf8d` + 本 job 的未提交改动（提交后由绑定块指明提交号）。
- `SchemaVersion` 仍是 5，`kernel-vectors` 3,418 B / 44 向量、`world-golden` 234 向量 /
  33 世界**均未重生成**——本 job 只动门禁与测量工具，不动 `WorldState` 布局。

## 2. 交付物

### 2.1 四臂（1000 beings × 1000 tick，seed 1，`realistic_earth`，`Spawn::Even`）

| 臂 | trade | movement | forage | alive | births | deaths | 最大聚居点 | 占比 | `state_hash` |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `trade_off` | off | off | off | 706 | 18 | 312 | `tropical_rainforest site 2` = 81 | 11.47% | `adbbce2f…b33404` |
| `trade_on` | on | off | off | 759 | 18 | 259 | `tropical_rainforest site 2` = 81 | 10.67% | `f1c4521a…7e35e` |
| `movement_on` | on | **on** | off | 725 | **47** | 322 | `tropical_rainforest site 2` = 81 | 11.17% | `3b69df75…ab0a62` |
| `world_live` | on | on | **on** | 859 | 6 | 147 | `tropical_rainforest site 1` = 99 | 11.53% | `df44b123…6b5e354` |

四条臂的守恒恒等式全部成立（`1000 + births − deaths = alive`，逐臂打印在
`evidence/gate-run.txt`——仓库 `.gitignore` 排除 `*.log`，所以原始日志以 `.txt` 提交）。四份完整 JSON 在 `evidence/{trade_off,trade_on,movement_on,world_live}-run{1,2}.json`。

**这一张表就说清了门禁原来漏了什么**：`movement_on` 的 births 是既有两臂的 **2.6 倍**（47 vs 18）、
deaths 比 `trade_on` 高 63 人（322 vs 259）。JOB-0023 修的正是 `movement_system` 的
`Forage`/`Socialize` 目的地选择，而旧门禁两条臂都把 movement 关着——**门禁守的不是病灶**。

### 2.2 结构改动（`tests/population/baseline.json` + `src/lib.rs`）

1. `world` 段的 `movement`/`forage` 移到**每条臂**上（`Arm { trade, movement, forage }`，
   `#[serde(default)]`）。旧两臂显式写 `false`/`false`。
2. `ARMS` 由 2 条变 4 条，顺序即报告顺序。
3. 新增 `Bands` 结构：一条臂若自带 `bands`，就按它判；不带则回退到文件级
   `Tolerance::bands()`（= JOB-0017 那套宽度**逐字保留**）。旧两臂不带 `bands`，所以它们的
   判定宽度**一个字节都没变**。
4. `Tolerance` 新增 `grain_percent`（原先只有绝对克数，见 §6）与
   `settlement_share_percent` + `settlement_reason`。
5. `violations()` 改为「先取该臂的 bands，再判」，并在末尾追加
   `settlement_violations()`（**有序、每条臂都跑**）。

### 2.3 新增的 11 条测试（全部真跑，无 `#[ignore]`）

`tests/baseline.rs`（8 条）：

| 测试 | 它守什么 |
| --- | --- |
| `two_runs_of_the_same_seed_are_bit_identical` | 四臂各跑两遍，`Report` 全等（含 `state_hash`） |
| `every_arm_stays_inside_the_committed_baseline_bands` | 逐臂按自己的 bands 判，失败时逐行给「实测/基线/绝对差/相对差/允许带宽」 |
| `the_market_only_arms_still_produce_their_recorded_hashes` | **契约 §5 的硬护栏**：旧两臂 `state_hash` 与计数必须逐位等于记录值 |
| `the_trade_slice_still_saves_lives_on_the_cold_frontier` | 贸易臂对照断言（`+53` alive、边防 −17.2%、苔原 −35.9%） |
| `the_baseline_documents_the_ablation_it_claims` | 每条臂的开关与标签一致、旧两臂必须是 market-only、每条容差理由 ≥40 字符（含新增的臂内 bands） |
| `the_world_does_not_pack_itself_into_one_settlement` | 四臂最大聚居点占比 ≤ 20%，并打印各自的最大点 |
| `a_pile_up_is_reported_by_the_gate_and_not_only_by_this_file` | 把上限收紧到 5% 后，**`violations()` 必须报出**那条 settlement 问题（守住「检查真的接进了门禁」） |
| `no_band_is_wider_than_the_claim_it_guards` | 任何臂的任何带宽都不得超过硬上限（alive 5% / births 8 / deaths 20% / 地点 32 / 运输 10% / 粮食 20% 或 64 g / 聚居 20%），**禁止「放宽到达标」** |

`tests/coverage.rs`（3 条，新增文件）：

| 测试 | 它守什么 |
| --- | --- |
| `the_census_registry_never_contains_a_layer_system` | census 注册表恰为「15 个核心 + 开关」；id 18/19/20/21 在四种开关组合下均不出现 |
| `the_layered_registry_adds_exactly_the_layer_systems` | `Layers::WithNatureAndLaw` 恰好多出那 4 个，别的一个都不多 |
| `adding_the_layers_changes_the_world` | 同参数两层跑：`state_hash` 必须不同（否则「层没在跑」这句话不可观测） |

## 3. 门禁表（原始退出码）

| 命令 | 退出码 | 原始输出要点 |
| --- | --- | --- |
| `just test-population` | **0** | `test result: ok. 8 passed` + `ok. 3 passed`；`test-population: 19.2 s wall, exit 0` |
| `cargo fmt --manifest-path tests\population\Cargo.toml -- --check` | **0** | 无 diff |
| `cargo clippy --manifest-path tests\population\Cargo.toml --all-targets -- -D warnings` | **0** | `Finished dev profile` |

四条臂的 provenance 行（原文）：

```text
trade_off/provenance:    measured hash is BIT-IDENTICAL to the recorded hash
trade_on/provenance:     measured hash is BIT-IDENTICAL to the recorded hash
movement_on/provenance:  measured hash is BIT-IDENTICAL to the recorded hash
world_live/provenance:   measured hash is BIT-IDENTICAL to the recorded hash
```

耗时：两臂时 `9.2 s wall`（JOB-0017 记录），四臂时 **19.2 s / 21.9 s / 24.2 s** 三次。
翻倍是新增两条臂的直接代价（每臂还要跑两遍做确定性对照），仍然适合进 CI。

## 4. 行为覆盖（真实命令输出）

### 4.1 旧两臂逐位不变（契约 §5）

`trade_off` `706/18/312` + `adbbce2f1bc7fd97c8ec30e97aa5e4c649a7578f2fb275ed209b471387b33404`、
`trade_on` `759/18/259` + `f1c4521a588ebdcba602b3e40ed42081c810ad85da4361f424ea44e80eb7e35e`，
与 JOB-0017 记录的完全一致。`census.rs` 增了 `forage` 与 `Layers`，但**没有改变旧臂的任何可观察输出**。

### 4.2 聚居占比（四条臂都在 ~11%，没有回到 99.96%）

```text
trade_off/settlement:   largest site tropical_rainforest site 2 (81) = 11.47% of 706 survivors
trade_on/settlement:    largest site tropical_rainforest site 2 (81) = 10.67% of 759 survivors
movement_on/settlement: largest site tropical_rainforest site 2 (81) = 11.17% of 725 survivors
world_live/settlement:  largest site tropical_rainforest site 1 (99) = 11.53% of 859 survivors
```

**新发现（不是缺陷，是机制）**：`movement_on`（走路开、采集关）的 deaths 是 322，
比 `trade_on` 的 259 多 63——光开走路**不能**救冰盖（`ice_cap` 两地点 99 + 107 = 206 死，
`trade_on` 同两地点是 144 死）。必须同时开采集（`world_live`）才降到 147。也就是说
JOB-0023 的「迁移代替饿死」只在**有粮可迁**时成立，这一点旧门禁看不见，现在能被两条臂的
差分直接读出来。

### 4.3 覆盖证明：census 注册表真的不含自然层/律法层

同一组参数（seed 1、400 beings、200 tick、trade/movement/forage 全开）跑两层：

```text
census-only:         alive=495 births=95 deaths=0 hash=8c95da1bcc8276df0a308299a8d82996ece5d06f83ec9e07eb4f68a0defd004b
with-nature-and-law: alive=581 births=181 deaths=0 hash=46856452afda7bbeb8eb9bdf2354c418399391f257d766e3f6829efaba3cf50f
```

两层不是同一个世界（alive 差 86、births 差 86），所以「已提交的人口数字是在**没有** 18/19/20/21
的注册表里测的」这句话现在既是**读码结论**，也是**测量结论**。这也确认了 JOB-0017 §8.2
记的口径限制：JOB-0008/0014/0017/0023 的人口数字都不能用来论证自然层的影响。

### 4.4 带宽的锚（±1% 队列扰动，`beings` 990 / 1010，`evidence/anchor-*.json`）

| 臂 | alive | births | deaths | `ice_cap site 1` | `ice_cap site 2` | shipped | 最大粮仓 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `movement_on` 基准 | 725 | 47 | 322 | 99 | 107 | 44,896 | `tropical_monsoon site 2` 4,318 |
| `movement_on` 990 | 713 | 47 | 324 | 103 | 108 | 45,072 | 4,143 |
| `movement_on` 1010 | 717 | 49 | 342 | 113 | 111 | 44,560 | 4,420 |
| `world_live` 基准 | 859 | 6 | 147 | 63 | 83 | 45,910 | `tropical_monsoon site 2` 4,706 |
| `world_live` 990 | 870 | 6 | 126 | 66 | 59 | 45,862 | 4,676 |
| `world_live` 1010 | 869 | 6 | 147 | 62 | 84 | 45,933 | 4,677 |

带宽就是照这张表定的，且每条都在 `baseline.json` 里写了「吸掉什么、仍能抓住什么」。

## 5. 变异表（4 条，全部真红）

驱动脚本逐个「备份 → 只改一处 → 跑门禁 → 还原 → 用 SHA-256 核对还原」，四个文件
`safe restore` 全部为 `True`（`baseline.json`、`src/lib.rs`、`census.rs` 逐字节回到原状）。

| # | 变异 | 结果 | 原始失败文本 |
| --- | --- | --- | --- |
| M1 | `movement_on` 臂的 `movement` 写回 `false` | **2 红** | `movement_on must open exactly the walking channel (trade on, movement on, forage off)`；`population baseline drift (6 problem(s))` |
| M2 | 把带宽放宽到必然通过（alive 90% / births 999 / 聚居上限 100%） | **1 红** | `movement_on: band alive_percent is 90, wider than the 5 a gate may ever use — a band this wide cannot catch the regression it claims to guard, so it is a green light, not a tolerance` |
| M3 | 从 `violations()` 里删掉 `settlement_violations()` 调用 | **1 红** | `a 5% ceiling must report exactly one settlement problem for a world that puts 11.53% in one site, got [] out of []` |
| M4 | 让 `law_system`（id 20）漏进 census 注册表 | **3 红** | `census registry (trade=false, movement=false) is not the fifteen core systems plus the two switches…`；`the census registry could not be built: the census registry is invalid: system id 20 is registered more than once` |

M4 的诚实说明：三条覆盖测试全红，但红的原因是**注册表拒绝重复 id**
（`Layers::WithNatureAndLaw` 又 push 了一次 law），不是因为「两层跑出相同哈希」。
那条断言（`adding_the_layers_changes_the_world`）在 M4 下没有机会独立发威——
它要守的情形是「层注册上了但世界一模一样」，本次没构造出那种变异。

## 6. 偏差（与契约不符或需要解释的地方）

1. **契约 §6 说「可以改成 `arms: [{name, flags, …}]`」**，实际保留 `arms` 为**对象映射**，
   只把开关下沉到臂上。理由：对象映射让 `Baseline::arm(name)` 与既有 `describe()`/报告格式不变，
   改动面最小；数组会连带改四处调用点，收益为零。
2. **新增 `settlement_share_percent` 这条全臂检查**（契约没要求）。理由：JOB-0023 的病灶
   （99.96% 挤一点）此前**没有任何门禁在守**——它修好了，但没人能防止它回来。这条是全臂
   通用的，理由字符串里写清了「20% 为什么够松」与「它仍能抓住什么」。
3. **`Tolerance` 新增 `grain_percent`**：原先 JOB-0017 的粮食容差是纯绝对克数（`max(5%,40g)`
   的实际写法是 `grain_absolute` 一个数），但 `movement_on` 最大粮仓 4,318 g 上 ±1% 队列扰动
   会移动 200 g（+14.3%），纯绝对带会让它误判。所以改成 `max(percent, absolute)`，旧臂的
   `grain_percent` 取 5.0（与旧绝对带等价或更严）。
4. **`census.rs` 的 `Layers` 不是我写的**，是 `u-pop-arms` 写的；我复核了它不改旧臂行为
   （§4.1 逐位相同）并补了它的测试。`worldctl` 的 **CLI 没有 `--layers` 开关**：分层对照
   只从库/测试可达。这是有意为之（CLI 的 `Report` 是已提交基线的格式，加字段会动到消费者），
   但意味着**从命令行看不到 §4.3 那条对照**。
5. 旧臂的 `transport_percent` 理由里写着「±2,245」，那是 `trade_on` 的 5%；
   `movement_on`/`world_live` 各自的 5% 是 ±2,245 / ±2,296，理由字符串逐臂重写了。

## 7. 未验证（明写，不掩盖）

1. **只有 seed 1 / `realistic_earth` / 1000 beings / 1000 tick**。没有跨 seed 扫描，没有跨原型扫描。
2. **灵敏度锚只有两个点**（990 / 1010 各一次）。这是「局部线性」假设：若 alive 在 990–1010
   之间非单调，带宽会定错，而这份证据看不出来。真正的做法是参数扫描，未做。
3. **聚居上限 20% 的理由来自四条臂、一个 seed**。换 seed 可能合法地更集中，没有跨 seed 证据。
4. **`movement_on` 的解释仍是机制推断**：births 47 vs 18 的差值我归因于「走路让新生儿能到有
   空位的点」（JOB-0023 的生育前置），但本次没有做「关掉移动目的地改造」的对照实验去隔离它。
5. **第四条开关组合没有臂**：`forage on / movement off / trade on` 不存在。它不回答任何已
   提出的问题，但意味着开关空间没有被完整覆盖。
6. **`registry_with_layers` 与 `default_registry()` 仍是两份手写清单**。`coverage.rs` 把
   census 注册表**冻在今天的内容**上（新增系统必须两处同改），但重复本身没消除。
7. **门禁耗时翻倍**（9.2 s → 19–24 s）。可接受，但没有做「只跑变化的臂」这类优化。
8. `evidence/anchor-*.json` 里的队列扰动是**用当前实现**跑的（`u-pop-arms` 07:37–07:37），
   没有在 JOB-0023 的修复前版本上重跑对照。

## 8. 判定

**partial**。契约 §6 的四条判定标准（`just test-population` 四臂全绿、两条臂两次连续运行
hash 相等、`baseline.json` 能表达四臂且不丢既有理由、新增臂暴露的产品缺陷如实记录）
**全部满足**；新增臂**没有**暴露新缺陷（四条臂聚居占比 10.67–11.53%，都远低于 99.96%），
但 §7 的八条未验证让「这条门禁守住了人口曲线」只能算**部分成立**。

## 9. 结论

旧门禁守的是 `movement:false/forage:false`，而 JOB-0023 修的是 `movement_system`——
**门禁与病灶不在同一条路径上**，这是 JOB-0023 §10.2 自己记下的缺口。本 job 把它补上了：
四臂可参数化、旧两臂逐位不变且有硬断言守着、每条臂带自己的带宽与理由、四条变异全红、
并且用测量（不是读码）证明了已提交的人口数字不属于自然层/律法层的世界。
代价是门禁从 9.2 s 变 19–24 s，以及 §7 那八条仍未取证的边界。
