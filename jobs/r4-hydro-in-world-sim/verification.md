# R4 水文接入 world-sim · 验证记录

> 随做随写，每完成一步追加一段。命令在仓库根目录执行。

## 1. world-hydro 加 serde（只加派生与注释，算法未动）

改了三处：

| 文件 | 改动 |
| --- | --- |
| `crates/world-hydro/Cargo.toml` | 加 `serde = { workspace = true }`（workspace 已有，不新增第三方依赖） |
| `crates/world-hydro/src/basin.rs` | `Basin` 加 `Serialize, Deserialize`；新增 `Basin::from_soil(capacity, soil_um)`；新增 `impl Default`；结构体与两个私有字段补中文文档注释（写明字段顺序即 postcard 编码顺序） |
| `crates/world-hydro/src/lib.rs` | `HydroError` 追加 `SoilCountMismatch { cells }` 变体（`Display` 分支同步） |

为什么需要 `from_soil`：`Basin::new` 只能「统一初始值建满格」。快照读回时拿到的是**逐格**现值，
用 `new` 会丢掉数据，而直接 `pub` 字段会绕过「0 … 容量」的校验。`from_soil` 的校验强度与
`new` 一致：格数必须等于 `Grid::CELLS`，每格必须在 `0 … 容量` 之内。

**算法一行未改**：`apply_day`、`route_subcatchments`、`total_flux`、`split`、Manning 反算全部原样。
`cargo check -p world-hydro` 退出码 0。

## 2. WorldState 追加第 13 个字段

`crates/world-sim/src/state.rs`：`WorldState` 末尾（`world_ruleset` 之后）追加 `pub hydro: Hydro`，
带中文文档注释（缺文档注释会 `cargo check` exit 101，已实测过这条路径）。

`Hydro` 的字段（顺序即编码顺序）：

| 字段 | 类型 | 进状态的理由 |
| --- | --- | --- |
| `columns` | `u16` | 读回时要能自证「这 1,000 格是哪个网格写的」 |
| `rows` | `u16` | 同上 |
| `cell_side_m` | `u32` | 每格边长是面积换算的输入，换算错一格就是 1,000 倍差 |
| `runoff_ppm` | `i64` | 本仓唯一有实测出处的系数（0.735），换流域就换系数，快照必须说清用的是哪个 |
| `basin` | `world_hydro::Basin` | 容量 + 1,000 格含水量，每天都变，是重放的起点 |

**不进状态**的：子流域切法（`CellIndex::subcatchment` 是纯函数，能重算）、蒸散目标与暴雨情景
（那是系统的输入，不是世界的存量）、Manning 河道几何（不随 tick 变，且现在还没有河道实体）。

`impl Default for Hydro` 的每一个数都取自 `world_hydro::calibration`，`world-sim` 里一个常数都
不重抄：那些数的来源分类（实测 / 设计默认 / 本仓选择）在 `CALIBRATION.md` 里有逐条登记，
再抄一份就是给同一个数开第二个权威来源。

`cargo check -p world-sim` 退出码 0。

## 3. SchemaVersion 21 → 22（两处一起改）

| 文件 | 改动 |
| --- | --- |
| `crates/world-domain/src/version.rs` | `CURRENT` 改成 `Self::new(22)`；变更史补一条 `22 — R4` |
| `crates/world-store/src/snapshot.rs` | `SUPPORTED_SCHEMA_VERSIONS` 改成 `&[22]`；说明段补一条 `21` 为什么被拒 |
| `crates/world-sim/src/state.rs` | `STATE_SCHEMA_VERSION` **未改**（派生常量） |

## 4. dependency-rules.json 与 world-sim/Cargo.toml

`world-sim` 加 `world-hydro` 依赖；`docs/dependency-rules.json` 的 `world-sim` 条目 `allowed_dependencies`
加 `"world-hydro"`，并补 `allowed_dependencies_rationale`。
## 5. HydrologySystem（新文件 crates/world-sim/src/systems/hydrology_system.rs）

| 项 | 取值与理由 |
| --- | --- |
| SYSTEM_ID | 51（50 是 ReliefSystem，取下一个空号） |
| stage | DerivePhysical——先于所有读物理世界的系统跑，与 NatureWorldSystem 同段 |
| reads / writes | [Meta, Physical] / [Physical]，**没有新 lens** |
| cadence | 1（每 tick 被调度），真正的一天一次由 run 里的日门决定 |
| parallel_safe | false（与其余 47 个一致） |

为什么日门在 run 里而不是 Cadence::every(24)：日长是**世界规则**（WorldRules::ticks_per_day，可以是 48），写死 24 就是把规则抄第二份。NatureWorldSystem 用的是同一个写法。

雨来自 cx.rng.stream(planet, Purpose::Hydrology)（Purpose::Hydrology 早已注册在枚举里，id=3）。两次抽取：先问下不下（35%，设计默认），雨天再在 1 … 40 mm 里抽雨量。抽取顺序写进了函数文档，因为改顺序就是改天气。

只写变了的格：一天跑完 1,000 格，但只有值真的变了的格才 push 一条 Mutation::SetSoilWater。

## 6. 新增 Mutation::SetSoilWater（逐格，不是整段赋值）

crates/world-sim/src/change.rs：追加第 67 个变体 SetSoilWater { cell: u32, value: Micrometres }，ordinal 54，aggregate 名 hydro，field 名 soil_water，subject 用 world_aggregate()。

crates/world-sim/src/applier.rs：validate 里挡住三种情况——格号越界、含水量为负、含水量超过 state.hydro.basin 的容量（容量是状态里的数，不是系统自己算的）；land 里落库走 Basin::set_soil，范围校验只在它自己那里写一份。

### 6.1 一处必须说明的细节：查重键加了第五维

applier 的重复写检测键原本是 (ordinal, aggregate, subject, field)。水文是**单例段**：没有实体 subject（用 universe 聚合占位），1,000 格又共用一个字段名 soil_water，于是「同一 tick 写 1,000 格」会被判成「同一个字段写了 1,000 次」。

处理方式是给键加第五维 Mutation::discriminator()（SetSoilWater 返回格号，其余 66 个变体返回 None）。**同一格写两次仍然被拒**——不削弱任何既有拒绝，只是不同的格不再互相误伤。既有 66 个变体的键与改动前逐位相同。

## 7. 注册与冲突集重钉

| 文件 | 改动 |
| --- | --- |
| systems/mod.rs | pub mod / pub use 各加一行；ALL_META 长度 47 → 48，hydrology_system::META 排在 nature_world_system::META 之后（同段按 id 升序）；default_registry_where 加 Box::new(HydrologySystem::new())；模块文档与单测的 47 → 48 |
| tests/registry_validation.rs | registry.len() 47 → 48；冲突集 887 → 888，新增的第一条是 (18, 51) Physical WriteWrite |

为什么只涨 1 条：DerivePhysical 里原本只有 NatureWorldSystem（18）一个系统，该阶段一条冲突都没有。51 读 Meta/Physical、写 Physical，与 18 的写面在 Physical 上撞，构成 1 条 WriteWrite。这一对是**真的会撞**：两个系统都在同一阶段改同一段物理世界，只是改的字段不同，而 lens 本来就是粗粒度的调度工具。

## 8. kernel-vectors 重钉（只有 4 行变化）

执行前先跑 --check 看 diff（就 4 条：第 41–44 行），再跑 --write。重钉前后逐行比对，**只有 41/42/43/44 这 4 行变了**：

```text
41: domain.envelope.command.json    ... "schema_version":21 ...  ->  ... "schema_version":22 ...
42: domain.envelope.command.blake3  bb8bc7bfd252dbca093238a23139f8c4b230f009ad89f20e69fcae6027ca62fe
                                ->  4cdc10ab101b3328f0ece5f9264efa9f4d6fe08a4e2a5f284ad49ab5a8a59755
43: domain.envelope.proposal.json   ... "schema_version":21 ...  ->  ... "schema_version":22 ...
44: domain.envelope.proposal.blake3 a1adc10b29d503352b7bec3502ceb260d23c154a8e9f8c19810b22ef9ce0ea4b
                                ->  9564fa572c495b72f63dc5932a49eecc5c4ab840ded219e7d2101fd06446e980
```

45 行 domain.system_meta 与 46–51 行 store.snapshot.* 都没动，符合预期。

## 9. world-store 的「未知版本必须被拒」用例

crates/world-store/src/snapshot.rs 里 unknown_schema_version_is_version_unsupported 原本钉的是「22 必须被拒」。22 现在是**支持**的版本，于是它从通过变成失败——这正是它该有的反应。按它自己注释里写明的做法，把那个数字挪到 23，并同步 found 断言。**断言强度没变**：仍然是「一个当前不支持的版本必须在头部被拒」。

## 10. 物化哈希重钉

旧 `a911ab49f4615c27fbcfe64890c857b91e91ed93b272f203a36dbdc1f40d2321` → 新 `cd47a48679953d46b44dfa22888132253fe8b0526a6fa8ea76a491896f6e5db8`。

取法：`cargo test -p app-api` 失败信息里断言直接给出测得的 left 值（入口与文档记的 `worldctl new --seed 1 --archetype realistic_earth` 是同一条路径）。`materialise.rs` 的变更史补了一段 R4 条目，写明「格式变了、读数没变」。

## 11. 人口基线 6 臂：只换哈希，计数一位未动

先逐字段核对（同一轮 `--nocapture` 输出里 `基线行` 与 `实测行` 并排），再决定只换哈希：

| 臂 | 基线 alive/births/deaths | 实测 | 分地点死亡 | 运量四项 |
| --- | --- | --- | --- | --- |
| trade_off | 691/20/329 | 691/20/329 | 逐位相同 | 0/0/0/0 |
| trade_on | 929/65/136 | 929/65/136 | 逐位相同 | 32630/29009/3621/1480 |
| movement_on | 932/65/133 | 932/65/133 | 逐位相同 | 32524/28924/3600/1410 |
| world_live | 980/12/32 | 980/12/32 | 逐位相同 | 31976/28630/3346/167 |
| forage_only | 976/36/60 | 976/36/60 | 逐位相同 | 32601/29131/3470/328 |
| nature_live | 913/65/152 | 913/65/152 | 逐位相同 | 32575/28968/3607/1354 |

所以**只换 6 个 state_hash**，`tolerance` 一条没动（没有放宽，也没有收紧——没有理由收紧）。`baseline.json` 的 `job` 改成 `r4-hydro-in-world-sim`，`reason` 追加一段 R4 说明。

### 11.1 一处先做错又改回来的事（必须记）

第一次跑门禁前，我把 `HydrologySystem`（51）加进了 `worldctl::census::ABSENT_SYSTEM_IDS`，想法是「水文与人口无关，排掉它就不会搬动六组读数」。这个判断是错的，而且被两条门禁同时抓住：

- `census.rs` 的 `the_census_registry_is_the_shipped_batch_minus_this_list` 红；
- 更要紧的是：id 51 进了 absent 清单之后，regenerate 出来的哈希是 `151e0a8d…`，而不是「跑着水文」的 `8bfd1d8f…`——说明它在不在跑是能被哈希分辨的。

改回来之后 51 正常在 census 里跑，同时：

- `census.rs` 的 shipped 计数从 `len + 31` 改成 `len + 32`（51 被保下来了）；
- `tests/population/tests/coverage.rs` 的 `CORE` 从 25 项扩到 26 项，加 `51`；
- 六组读数**一位都没动**（`hydrology_system` 只写 `WorldState.hydro`，这一版没有任何系统读它）。

这条判据值得留在仓库里：**「排掉某个系统」不是中立操作**，它会改变被测量的世界；只有「它在跑但没人读它的输出」才是真正的零影响。

## 12. 旧快照被拒（验收第 9 条）

两条测试一起钉：

| 测试 | 位置 | 钉的是什么 |
| --- | --- | --- |
| `unknown_schema_version_is_version_unsupported` | `crates/world-store/src/snapshot.rs` | 任何当前不支持的版本都在**容器头部**被拒（探针从 22 挪到 23） |
| `the_schema_21_layout_is_refused_at_the_header` | 同上（R4 新增） | **具体**的 21 会被拒；并断言 `SUPPORTED_SCHEMA_VERSIONS == &[22]` |

为什么两条都要：前一条在「有人把 21 加回支持集」时仍然是绿的（23 依旧未知），只有后一条会红。

## 13. 确定性（验收第 10 条）

`hydrology_system` 的 `the_same_initial_state_produces_the_same_state_hash_twice`：造两个相同的世界，连续跑第 1/2/3 个世界日，逐条比对两次的变更集（`assert_eq!(a, b)`），落库后比对 `state_hash` 与整个 `hydro` 段。

## 14. 逐条验收结果

| # | 命令 | 退出码 |
| --- | --- | --- |
| 1 | `cargo check --workspace` | 0 |
| 2 | `cargo test -p world-sim` | 0 |
| 3 | `cargo test -p world-store` | 0 |
| 4 | `cargo test -p world-hydro` | 0 |
| 5 | `cargo run --quiet -p kernel-vectors -- --check` | 0（diff 只有 41–44 四行） |
| 6 | `cargo test -p app-api` | 0 |
| 7 | `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | 0（`violations=0 modules=28 packages=25`） |
| 8 | `cargo fmt --all -- --check` / `cargo clippy --all-targets --all-features -- -D warnings` | 0 / 0 |
| 9 | 旧快照被拒 | 见 §12，两条测试 |
| 10 | 确定性 | 见 §13，一条测试 |

另外跑了（不在验收清单里，但这一批碰了它）：`cargo test --manifest-path tests/population/Cargo.toml` → 8 + 3 + 4 + 2 + 1 + 1 + 2 全过；`cargo test -p worldctl --lib` → 34 过。

## 15. 未验证 / 剩余风险

0. **「缺水事件可查」这条 R4 出口没有落点，要等 R5。** `HydrologySystem` 按设计不发事件（只写 `hydro`），所以审计方今天**查不到**一条带时间戳的「某地某日缺水」记录。可从状态侧查到的替代品是 `hydro.basin` 的逐格含水量（例如低于蒸散目标的格数，见 `water_shortage_is_queryable_from_the_state_even_though_no_event_is_emitted`），但它没有时间维度：看不出是今天干的还是三个月前就干着。这条出口的真正落点是 `docs/13` §R5 的语义回放（`worldctl explain`），那里才要求把状态变化讲成可查的叙述。**本批不补，明账。**
1. **水文目前只写不读。** `HydrologySystem` 每个世界日推进 1,000 格土壤水并写回状态，但这一版没有任何系统读 `state.hydro`：`CropDef.water_bp` 还没有接进收成，供水也还没有接进居民。所以它对人口、经济、叙事的可见影响目前是 0。这不是疏漏，是这一批的边界（接入，不校准、不耦合）；但它也意味着「六组读数一位没动」这条证据只能说明「新增的写入没有副作用」，不能说明「水文算得对」。
2. **雨量是设计默认，不是实测。** 35% 的日降雨概率与 1–40 mm 的雨量幅度都是本批新加的**设计默认**常数，没有任何流域的降水频率或重现期统计支撑。`world-hydro` 里唯一有实测出处的仍然只有产流系数 0.735（且是年尺度，外推到一场暴雨本身就是外推）。
3. **没有跑 `cargo test --all-targets`。** 按派单要求留给复核方跑全量。因此 `tests/performance`、`tests/fault-injection`、`tests/world-golden`、`apps/studio` 的测试本轮**未执行**。`world-golden` 按影响面分析本不该受影响（它不依赖 `world-sim`），但没有实测确认。
4. **`state_hash` 的第五维改动没有独立的回归测试覆盖 66 个既有变体。** 论证是「其余变体返回 `None`，键与以前逐位相同」，并且 `cargo test -p world-sim` 的 812 + 数十条集成测试全过。但「既有的重复写拒绝一条都没被放松」这件事，靠的是既有测试仍然绿，不是新加的一条针对性断言。
5. **单日 1,000 条 Mutation 的性能未测。** 每格都在变的雨天会 push 1,000 条变更；这条路径没有进 `tests/performance`。以默认参数（35% 降雨、蒸散 2–5 mm/日）实测一个世界日通常只写几百格，但极端雨日的上限没有量过。

## 16. 复核方（lead）追加的两处修正与两处验收补充

R4 交回后由 lead 复核，发现并在本批次内修掉的两处，以及两处原验收未覆盖的出口条件：

| # | 事项 | 处置 |
|---|---|---|
| 1 | `crates/world-sim/src/systems/mod.rs:13` 的 id 表把 `HydrologySystem` 写成 **18**，而 18 是 `NatureWorldSystem` 的（实际 `SYSTEM_ID = SystemId::new(51)`）。编译不受影响，但那张表是 48 个系统的权威清单。 | 已改为 `51` |
| 2 | `crates/world-sim/tests/registry_validation.rs` 冲突集测试留有两段英文注释，且断言消息仍写「exactly **887**」（值已改成 888，消息没跟上）。 | 注释已中文化，消息改为「必须恰好声明 888 条镜头冲突」 |
| 3 | `docs/13` §R4 的出口「1 年 365 天跑通」「水账闭合」在首轮交付中**没有对应测试**（原 7 条单测最长只到第 3 个世界日）。 | 见 §18.1 |
| 4 | 出口「缺水事件可查」：本批按设计不发事件。 | 见 §18.2 + §15 第 0 条 |

lead 独立复跑的退出码（与 §14 一致，另补三项首轮未跑的）：

```text
cargo fmt --all --check                                        0
cargo clippy --all-targets --all-features -- -D warnings       0
cargo run -p kernel-vectors -- --check                         0（50 向量）
cargo run -p boundary-check -- --rules docs/dependency-rules.json  0（violations=0）
cargo run -p repo-map -- --check docs/agent-map.md             0（157 行字节一致）
cargo test -p world-sim / world-store / world-hydro / app-api / world-golden  0
cargo test -p worldctl --lib                                   0
just test-population                                           0（55.9 s）
```

## 17. 范围偏差（必须说明）

**改动的文件数是 20，派单上限是 18。**超出的两个都不在派单清单里，也都是被门禁逼出来的：

| 超出文件 | 为什么非改不可 |
| --- | --- |
| `tools/dev/worldctl/src/census.rs` | 它有 `the_census_registry_is_the_shipped_batch_minus_this_list`：`world-sim` 一出货新系统，这条就红，直到有人决定「census 跑不跑它」。51 保下来之后，那条断言里的 `ABSENT_SYSTEM_IDS.len() + 31` 必须变成 `+ 32`。 |
| `tests/population/tests/coverage.rs` | 它按名字钉着 `Layers::CensusOnly` 的 26 个核心系统（`CORE` 数组）。51 进了 census 之后，`CORE` 必须加一项，否则这条也会红。 |

两处都是**分类与计数**，没有一条带宽、门限或断言强度被动过：`CORE` 加一项是「把新系统算进来」，`+31 → +32` 是「出货数多了一个」。如果复核方认为这两处该由别人改，回滚它们会让 `cargo test -p worldctl --lib` 与 `tests/population` 的 `coverage` 立刻变红。

另有一处不占文件数的替换：`crates/world-store/src/snapshot.rs` 里那条「未知版本必须被拒」的用例，探针从 22 挪到 23（22 现在是支持版本）。断言强度未变。

## 18. 补：`docs/13` §R4 出口的前两条（第 2 次运行）

主体验收指出的缺口是：`docs/13` §R4 列的五条出口里，我只覆盖了后三条。补了两条测试进 `hydrology_system.rs` 的 `#[cfg(test)]`，系统实现一行未动。

### 18.1 「1 年 365 天跑通」+「水账闭合」：一条测试同时钉两件事

`a_full_year_of_water_closes_with_zero_error`：造一个世界，连续推进 365 个世界日。**没有降成 `#[ignore]`——实测 0.29 秒**（`cargo test -p world-sim --lib a_full_year` → `test result: ok. 1 passed ... finished in 0.29s`）。

逐日断言：

| 断言 | 抓的是什么 |
| --- | --- |
| 不 panic、变更集能落库 | 「跑通」 |
| 每日结束时每一格都在 `0 … capacity` | 越界（负水、涨破桶） |
| **`state.hydro.basin == shadow`（逐格、整数相等）** | 「算对了但没写进去」「写进去了但写错了格」 |
| 当日 `CellFlux::imbalance() == 0` | 逐日水账闭合 |
| 年末 `Σ土壤水变化 == Σ降雨 − Σ产流 − Σ蒸散 − Σ下渗` | 年账闭合，**容差 0** |
| 年降雨 / 蒸散 / 产流都 > 0 | 防空转：全年零雨时那条等式也成立，但什么也没证明 |

`shadow` 是一个只走 `Basin::apply_day` 的影子流域：整年**不经过系统的写路径**。年末它与 `state.hydro.basin` 逐格相等，这一条才是关键——只断言账自洽，排不掉「算对了但没落到状态里」；加上影子流域，两种失败都能被抓住。

系统当天的输入（雨量）在测试里用**同一条随机流、同一个 tick、同一抽取顺序**重算，所以这不是「拿系统的输出验系统」，而是「用独立走的整数水账验系统写进去的结果」。

### 18.2 「缺水事件可查」：给出状态侧探针，并把缺口记账

本批**不发事件**（`HydrologySystem` 只写 `hydro`，不产 `EventDraft`），所以这条出口按原样**没有**落点。新加的 `water_shortage_is_queryable_from_the_state_even_though_no_event_is_emitted` 把现状钉成两条可执行的事实：

1. **今天能从状态侧查到什么**：跑满 365 天后，`hydro.basin` 里「低于晴天蒸散目标（2 mm）」的格数与「未灌满（低于容量）」的格数都能直接数出来；测试断言后者 > 0 且 ≥ 前者（否则说明整年没干过，探针没被真的走到）。
2. **事件侧现在是空的**：`assert!(state.narrative.events.is_empty())`。这条不是「测了等于没测」——它是**反向钉**：哪天水文开始发事件，这条会红，届时必须回来把事件也钉住。

这符合 lead 给的第二个选项（「要么给探针，要么明确记账为未做」）：探针给了，同时把「R4 按设计不发事件、这条出口要等 R5」写进 §15 的剩余风险。

## 19. 收口：`just verify` 抓出的第四处（性能基准的三张 47 表）

R4 首轮自述「没跑 `cargo test --all-targets`，`tests/performance` 未执行」（见 §15 第 3 条）。lead 收口时跑了 `just verify`，这条风险坐实了：`tests/performance` 里有三处把出货系统数写死成 47。

| 位置 | 问题 | 处置 |
|---|---|---|
| `tests/performance/src/measure.rs:252` | `SYSTEM_NAMES: [(u16, &str); 47]` 缺 `(51, "HydrologySystem")`；`the_name_table_covers_exactly_the_shipped_systems` 因此红（`left: 47, right: 48`） | 表长改 48，补一行 |
| `tests/performance/src/measure.rs:1046` | `stages.get(&Stage::DerivePhysical)` 钉的是 `Some(&1)`；水文进 `DerivePhysical` 之后变成 2 | 改 `Some(&2)` |
| `tests/performance/tests/harness.rs:138 / :167-168` | 系统行数与 `coverage.systems_total`/`systems_measured` 都钉着 47 | 三处改 48 |

三处都是**计数与分类**，没有一条断言强度被放宽。`cargo test -p perf-baseline` 现为 26 + 8 全过。

另外顺手把 `measure.rs` 里四处英文注释与断言消息中文化（`AGENTS.md` §5 的顺手规则）。

### 19.1 `just verify` 全链结果（收口凭据）

```text
just verify  exit 0
194 个 test result 行 / 3,736 passed / 0 failed / 9 ignored
pytest 688 passed, 1 skipped
apps/studio 1,275 passed
```

（首轮 `just verify` 还失败过一次，原因是调用方 PATH 里没有 `pnpm`，与代码无关。）
