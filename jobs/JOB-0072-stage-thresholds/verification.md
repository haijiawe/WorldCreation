# JOB-0072 验收记录 — 文明阶段门槛标定（G5）

| 判定 | completed（门槛已按实测定标并钉住）；CAP-057 仍 `部分`（多路径发展未做） |
| --- | --- |
| 起始 HEAD | `86fda9b` |
| 落地提交 | 39f2acf |
| 规模 | 37 个文件，+961 / −17 |

## 1. 文件

| 文件 | 改前 → 改后（字节） | 内容 |
| --- | --- | --- |
| `crates/world-sim/src/society.rs` | 26,006 → 29,097 | 四个门槛常量 + 实测依据的 doc；两条新单测（阶梯严格递增、顶阶不超过最大实测世界） |
| `tests/population/tests/stages.rs` | 新建 9,058 | 两条闸门：最大 archetype 座位数 ≥ 顶阶；16 个实测峰值表里每级至少被 1 个世界跨过、下三级 ≥8、顶阶 2–8 |
| `tests/population/Cargo.toml` | +6 行 | 新增 `world-sim` 路径依赖，闸门要拿 `WorldState` 与 `capacity_for` |
| `tests/population/baseline.json` | 28,753 → 28,891 | 六臂纯哈希重钉（计数器逐字段核对未变） |

临时件（**未进仓库**）：`tools/dev/worldctl/src/bin/g5probe.rs`，采集完即删。

## 2. 测量方法

`census` 报人口但不报文明阶段，也不报阶段跃迁的 tick。所以本 job 用一个临时 bin 跑**生产注册表**（`world_sim::default_registry()`，37 系统）的真实循环：从 `world::materialise` 出来的世界开始（保留它自带的起步人口：`realistic_earth` 是 28 人、`desert_world` 是 4 人），每 tick 记录活人数与 `state.civilization.stage`，阶段一变就打印 tick / 天数 / 当前人口。

3,000 tick 足够：人口在 tick 约 950 前后饱和，之后 19,000 tick 一个数都不动（这是 JOB-0072 第一次 20,000 tick 长跑确认的，`_measurements/long-run-seed1.txt`）。

## 3. 测量结果（决定性）

| 世界 | 总容量 (g) | 座位 | 峰值人口 | 到达的最高阶段 |
| --- | ---: | ---: | ---: | --- |
| `realistic_earth` seed 3 | 11,530 | 714 | **767** | chiefdom |
| `jungle_world` | 10,632 | 660 | 688 | chiefdom |
| `realistic_earth` seed 5 | 9,772 | 602 | 672 | chiefdom |
| `realistic_earth` seed 1 | 9,392 | 582 | 621 | chiefdom |
| `ocean_world` | 9,064 | 562 | 606 | chiefdom |
| `realistic_earth` seed 6 | 9,470 | 584 | 599 | chiefdom |
| `science_fiction` | 9,122 | 564 | 578 | chiefdom |
| `low_fantasy` | 8,328 | 516 | 554 | chiefdom |
| `high_fantasy` | 9,830 | 608 | 653 | chiefdom |
| `realistic_earth` seed 2 | 8,330 | 516 | 522 | chiefdom |
| `realistic_earth` seed 4 | 7,496 | 462 | 475 | tribe |
| `dying_earth` | 5,886 | 360 | 354 | tribe |
| `desert_world` | 234 | 14 | 4 | band |
| `ice_world` | 526 | 32 | 4 | band |
| `binary_star` | 594 | 36 | 4 | band |
| `custom` | 634 | 38 | 4 | band |

（完整逐世界记录：`_measurements/summary.txt` 与 `_measurements/*.txt`。）

三个结论：

1. **`State 5,000` 与 `Empire 50,000` 在 16 个世界里一次都没到达**，差 8 倍与 65 倍。它们不是「难」，是不可达。
2. **`Tribe 50` 就已经淘汰四个 archetype**（座位 14–38）：它们永远停在 `band`。这是绝对人口门槛在小星球上的必然结果，本 job 保留并把它钉成测试。
3. **变化率装不下**：`50→500→5000→50000` 是 10 倍等差，而整个可达区间只有 28→767。四个 10 倍需要 5,000 人的世界，而这个生成器最多给 767。

## 4. 新阶梯与依据

| 阶段 | 旧 | 新 | 依据 |
| --- | ---: | ---: | --- |
| Tribe | 50 | **50** | 不动：12/16 个世界自然到达，tick 1–121 |
| Chiefdom | 500 | **200** | 500 只有 9/16 个世界能过，而它上面还要装两级——同一个世界装不下；200 由 12/16 个世界到达 |
| State | 5,000 | **400** | 11/16 个世界到达；旧值无人能达 |
| Empire | 50,000 | **650** | 顶阶 = 最大实测世界（767）的 85%，4/16 个世界到达 |

## 5. 真实入口证据（判据：每一级都要在真实运行里看到跃迁）

`realistic_earth` seed 3（峰值 767），4,000 tick，生产注册表：

```
TRANSITION tick=1    day=0  stage=tribe    alive=62   techs=0
TRANSITION tick=553  day=23 stage=chiefdom alive=238  techs=3
TRANSITION tick=649  day=27 stage=state    alive=419  techs=4
TRANSITION tick=817  day=34 stage=empire   alive=650  techs=4
DONE alive=767 peak=767 stage=empire transitions=["1:tribe:62","553:chiefdom:238","649:state:419","817:empire:650"]
```

`realistic_earth` seed 1（峰值 621）：

```
TRANSITION tick=49   day=2  stage=tribe    alive=52
TRANSITION tick=505  day=21 stage=chiefdom alive=222
TRANSITION tick=649  day=27 stage=state    alive=425
DONE alive=621 peak=621 stage=state       # 没有 empire：621 < 650
```

两件事同时被证明：**顶阶可达**（seed 3 在 day 34 登基，那一刻正好 650 人），**顶阶稀有且不是免费的**（seed 1 差 29 人到不了，停留在 `state` 一万年也不会再升）。

## 6. 六臂基线重钉

`SetCivilizationStage` 写 `Civilization.stage`，所以阶段在哪个 tick 到达属于世界状态，`state_hash` 会变。重钉脚本先逐字段断言 `alive/births/deaths/locations/tick` 未变，才允许写回：

| 臂 | 计数器（未变） | hash 前 16 位 改前 → 改后 |
| --- | --- | --- |
| trade_off | 695 / 18 / 323 | `5795e5903008fe59` → `76481f2212163376` |
| trade_on | 863 / 71 / 208 | `d5920c373242fe67` → `7399810cbf4f7818` |
| movement_on | 846 / 51 / 205 | `e3a8371b309cc8e0` → `9e9e08b7ed5f7fbc` |
| world_live | 888 / 9 / 121 | `965f7449b579cd81` → `edcfcb894b2443d3` |
| forage_only | 885 / 37 / 152 | `7663b73cc1085cbe` → `ed9c2a09acefbc4d` |
| nature_live | 982 / 3 / 21 | `3c5de999c251c880` → `b657092f2a971f99` |

**没有一个 band 被放宽**。计数器完全不变也说明：没有系统读阶段来决定谁吃饭、谁生育、谁死亡——阶段是组织形态，不是人口机制。

## 7. 变异（4/4 KILLED）

驱动器 `.tmp/g5-mutations.py`（副本 `_mutations/driver.py`）：每轮从 pristine 恢复 → 施加一处 → 跑 `cargo test -p world-sim --lib society::` **与** `cargo test --manifest-path tests/population/Cargo.toml --test stages` → `finally` 还原并按 SHA-256 核对。pristine `society.rs` = `2f8d3b1e0d7a4c66`。

| 变异 | 意图 | 结果 | 抓捕者 |
| --- | --- | --- | --- |
| M1 顶阶退回 `50_000` | 恢复那个没人到得了的数字 | KILLED | 单测 `every_rung_is_inside_the_range_a_generated_world_reaches` + 闸门 `the_largest_generated_world_can_hold_the_top_rung` |
| M2 `Chiefdom` 退回 `500` | 让中间门槛高过上一级 | KILLED | 单测 `the_population_ladder_rises_strictly_and_starts_at_nothing`（400 不再大于 500）+ 闸门 |
| M3 `State` 抬到 `600` | 把 State 挪到多数世界到不了的高度 | KILLED | 单测（600 > 顶阶 650 的邻接关系/闸门的「下三级 ≥8 个世界」） |
| M4 顶阶抬到 `700` | 只差 50，只在稀有度上越界 | **KILLED，且只有闸门抓得住** | `tests/population/tests/stages.rs`（单测仍通过：700 仍 ≤ 767） |

M4 是这一批最值钱的一条：它证明了「顶阶 ≤ 最大实测世界」这条单测**不够**——只有那张 16 个世界的实测峰值表能看出「门槛被挪到没人到得了的地方」。两条断言各有各的盲区，缺一条就漏。

## 8. 门禁（安静树上，全部 exit 0）

```
cargo fmt --all -- --check                                        0
cargo clippy --workspace --all-targets --all-features -D warnings 0
cargo test --workspace --all-targets --no-fail-fast               0（全部 test result: ok）
cargo test --manifest-path tests/population/Cargo.toml            8 / 3 / 4 / 2 全绿
just verify                                                       0
just test-replay                                                  0
just test-fault-injection                                         0
just test-population                                              0
just test-e2e                                                     0（先 test-e2e-rebuild）
```

两条金样（`kernel-vectors` 3418 B / 44 向量、`world-golden` 234 向量 / 33 世界）**未重生成**：门槛不改生成器输出，`SchemaVersion` 仍 6。

## 9. 偏差与未验证

偏差：

1. 契约里写「八个不变量」，实现后发现第 3 条（每级至少高三分之一）本身是**新的设计约束**，不是既成事实——旧阶梯的 `500→5000` 是 10 倍、`5000→50000` 是 10 倍，符合；但 `50→500` 是 10 倍也符合，所以这条约束在旧值上也成立，不构成放宽。
2. `Chiefdom` 从 500 降到 200 是**我主动改的**，不是测量强制的（500 仍有 9/16 个世界到达）。理由写在常量 doc 里：500 之上再装两级，同一个世界装不下，所以阶梯要么少一级要么整体下移；我选择整体下移并保留五级结构。
3. `tests/population/Cargo.toml` 新增 `world-sim` 依赖：闸门要拿 `WorldState` 才能算座位数。这是测试 crate 的依赖，不进主 workspace 的依赖图（该目录自己是 workspace 根）。
4. 单位为「人」的门槛仍然与**世界规模**绑定。生成器若将来给出上百 location 的世界，这四个数字必须重新推导而不是继承——已写进常量 doc 与 `docs/11` §3.6。

未验证：

1. 没有在 `high_fantasy` / `jungle_world` 等其它 archetype 上跑「改后」的长跑（只跑了 `realistic_earth` seed 1 与 seed 3）。依据是阶段门只看 `population_total` 与科技，两者与 archetype 无关。
2. 没有覆盖 `realistic_earth` seed 7+ 或自定义世界。
3. 没有测量「阶段对政治/王朝系统的影响」——`politics` 层读 `stage`，本 job 只证明了人口计数器不变，没有证明政治事件序列不变。
4. 4,000 tick 只覆盖到 day ~166；更长的时间尺度上人口是否二次增长（例如科技解锁后容量变化）未测。
5. 顶阶 650 是 767 的 85%，这个比例是判断而非测量；若将来出现「世界能到 900」，650 会变成「不难」。

## 10. 与前序 job 的关系

- **JOB-0008** 写下了这组数字并自述「未标定」；本 job 关掉那条自述。
- **JOB-0069**（G4 自然层注册）与 **JOB-0071**（两个免费午餐定价）是前置：G5 原本押后，正是因为「在一个饿不死人的世界里标定人口门槛」等于给错模型配刻度。两件都关掉后，人口第一次真的会到天花板，门槛才是个门槛。
- **JOB-0014/JOB-0023** 的人口 band 未动，本 job 只重钉 hash。

## 11. 结论

`completed`。四级门槛全部落在生成器真实可达的区间内，且每一级都在真实运行里被看到跃迁；顶阶稀有（4/16）但不是装饰品；两条闸门各自挡住一类回归（单测挡「超过世界容量」，峰值表挡「挪出可达区间」），四条变异全部被杀。

CAP-057 保持 `部分`：本 job 只关掉「门槛未标定」，多路径发展仍未做。
