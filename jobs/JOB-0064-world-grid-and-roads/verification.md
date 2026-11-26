# JOB-0064 — 世界格点与贸易路网：验收记录

| 项 | 值 |
| --- | --- |
| 判定 | completed（代码与门禁）/ **判据未达成**（见 §4.3，按 `docs/11` §7.2 的自订规则记为失败） |
| 落地提交 | 27f1d8c |
| 起始提交 | `df7a020` |
| 规模 | 84 个文件，+702 / −183 |
| 能力 | CAP-044 仍 partial（本批只换掉了度量，农业瓶颈没动） |

## 1. 改了什么

| 文件 | 字节 | 改动 |
| --- | ---: | --- |
| `crates/world-gen/src/layers/climate.rs` | 37,822 | `ClimateZone` 加 `x: u16`/`y: u16`；新增 `VARIANT_COAST/INTERIOR/HIGHLAND`；`Cell` 带格点；循环改 `enumerate()` 取纬度带序号 |
| `crates/world-gen/src/version.rs` | 3,699 | `CURRENT` 1 → **2** |
| `crates/world-domain/src/version.rs` | 5,130 | `SchemaVersion::CURRENT` 5 → **6** |
| `crates/world-store/src/snapshot.rs` | 26,381 | `SUPPORTED_SCHEMA_VERSIONS = &[6]` |
| `crates/world-sim/src/state.rs` | 34,587 | `Region` 加 `pub x: u16`/`pub y: u16` 与其语义 doc |
| `crates/world-sim/src/systems/trade_system.rs` | 42,453 | `hops_between` 改格点曼哈顿距离；模块 doc 与常量 doc 同步重写 |
| `crates/app-api/src/materialise.rs` | 22,310 | 一 region 一 zone，坐标直接搬；CLI 录制哈希按真实入口重录 |
| `tests/performance/src/world.rs` | 22,790 | 同样搬坐标（此文件在 `tests/` 下，第一版脚本漏了它） |
| `tests/population/baseline.json` | 24,833 | 五臂重钉（计数器 + `state_hash` + 分地点/运输明细），`measured_from` 记下双因子对照 |
| `tests/world-golden/golden/world-golden.txt` | 17,496 | 重生成（234 向量 / 33 世界） |
| `tests/kernel-vectors/golden/kernel-vectors.txt` | 3,418 | 重生成（44 向量，唯一差异是 `schema_version` 5→6） |
| 61 处 `Region { … }` 字面量（56 文件） | — | 补 `x: 0, y: 0`（合成世界不给假分散度） |

`Region` 没有 `new()`，字面量全仓分布，所以是按块扫描施加的：块内没有 `climate_code` 就跳过
（`crates/world-store/src/synthetic.rs` 有另一个同名 `Region`，是 LOD 记录），`struct Region {` 跳过，
块的结束行按「之后第一个行首为 `}` 且缩进不大于打开行」判定 —— 这样才能兼容
`or_insert(Region { … });` 这种形状。

## 2. 坐标从哪来（与原草案的偏差）

`docs/11` §7.1 第 1 步原写「用 `Purpose::Terrain` 在 `LATTICE` 上取唯一点，冲突按确定序重抽」。
实际不需要随机点：气候层本来就在 `BAND_EDGES_DEG` 的 6 条纬度带 × {海岸, 内陆, 高地} 上生成候选格，
格点就是这个 `(带序号, 变体列)`。`zones_from_cells` 按 kind 去重后每 zone 来自不同格，
所以「不同 zone 不共享格点」是构造保证而不是要靠重抽维持的性质。**少一个 RNG 调用，少一类冲突处理。**

## 3. 度量

```
distance = |origin.x - destination.x| + |origin.y - destination.y|
extra    = clamp(distance, 1, MAX_EXTRA_HOPS)      // MAX_EXTRA_HOPS = 3
hops     = 1 + extra                                // MAX_HOPS = 4
```

同区仍返回 1；`origin`/`destination` 任一不在 `physical.regions` 时返回 `None`。
`MAX_HOPS`/`MAX_EXTRA_HOPS` 不变，因为 `levy_for` 与 `transport_loss` 的上界证明依赖它们。

**与原草案的第二处偏差**：草案写「`None` 当且仅当任一端无 zone 或距离 > `MAX_HOPS`」。实际是**封顶**
而不是判不可达。理由是 `MAX_HOPS` 是财政与损耗上界的证明基础，改语义要连带重证；而且第 4 节的对照显示，
「能不能送到」本来就不是这条度量说了算。

## 4. 行为证据

### 4.1 双因子对照：坐标是惰性的，度量才是变量

同一份新世界（生成器 v2，已带坐标），只把 `hops_between` 换回旧序号度量（`region.id.counter()` 差），
五臂计数器与 JOB-0058 基线**逐项相同**：

```
trade_off    ordinal alive= 706 births=18 deaths=312 shipped=     0 | grid alive= 706 births=18 deaths=312 shipped=     0
trade_on     ordinal alive= 874 births=65 deaths=191 shipped= 51181 | grid alive= 873 births=65 deaths=192 shipped= 51575
movement_on  ordinal alive= 865 births=46 deaths=181 shipped= 51179 | grid alive= 856 births=43 deaths=187 shipped= 51453
world_live   ordinal alive= 962 births= 9 deaths= 47 shipped= 52036 | grid alive= 961 births= 7 deaths= 46 shipped= 52416
forage_only  ordinal alive= 907 births=36 deaths=129 shipped= 51418 | grid alive= 906 births=36 deaths=130 shipped= 51724
```

也就是说：加坐标本身对世界行为**零影响**（`trade_off` 连一个数都没动），所有计数器变动都能归因到度量那一步。
这正是判据第 5 条要的那条界线。

### 4.2 跨 seed（trade on / movement off / forage off）

```
seed 1: ordinal alive= 874 shipped= 51181 | grid alive= 873 shipped= 51575
seed 2: ordinal alive= 836 shipped= 35250 | grid alive= 836 shipped= 36004
seed 3: ordinal alive= 927 shipped= 77685 | grid alive= 928 shipped= 76825
seed 4: ordinal alive= 731 shipped= 27665 | grid alive= 735 shipped= 27665
seed 5: ordinal alive= 896 shipped= 61570 | grid alive= 896 shipped= 60675
seed 6: ordinal alive= 837 shipped= 41848 | grid alive= 839 shipped= 42510
```

两个 seed 存活不变、三个 ±1~2、**seed 4 多活 4 人**。运量有升有降，说明不是把路「普遍变便宜」。

### 4.3 判据未达成（按 `docs/11` §7.2 记成失败）

`docs/11` §7.2 先写下的判据是：**至少一个 seed 上贸易把粮食送到原先送不到的地方，且是坐标算出来的**。
逐 seed 比较 `grain_by_location`，在 seed 1–6 上「从 0 变成正数」的地点计数**全部为 0**：

| seed | 新到达 | 停止到达 | 末态粮量变化的地点 |
| --- | ---: | ---: | --- |
| 1 | 0 | 0 | 3（ice_cap −5/−5，tundra +1） |
| 2 | 0 | 0 | 4（ice_cap −5/−7，continental_dry −7，mediterranean +1） |
| 3 | 0 | 0 | 4（oceanic +684/+5969，tropical_monsoon −1311/−4503） |
| 4 | 0 | 0 | 2（continental_dry +6，tundra +5） |
| 5 | 0 | 0 | 4（humid_subtropical −715/−4896，tropical_monsoon +1430/+5035） |
| 6 | 0 | 0 | 5（ice_cap −5/−5，continental_dry +1/+5，desert_cold −1） |

根因是**我把判据写在了错误的前提上**：两种度量都被 `MAX_EXTRA_HOPS` 封顶到 `MAX_HOPS = 4`，
所以任何两个区域在旧度量下也都能到达 —— 「能不能送到」从来不是被路网决定的，被决定的只是**成本**，
而成本影响的是分配与死亡率。判据问的问题在这个模型里不存在答案。

按规则我没有把「hash 变了、测试绿了」包装成通过：本节记的就是判据未达成。
真正拿到的是 4.1 的归因（度量而非坐标）、4.2 的跨 seed 存活变化（seed 4 多活 4 人）、
以及重钉后五臂的完整明细。

## 5. 门禁（安静树，全部 exit 0）

```
cargo fmt --all -- --check                                   0
cargo clippy --workspace --all-targets --all-features -D warnings   0（首跑报 clamp-like pattern，改 `distance.clamp(1, MAX_EXTRA_HOPS)`）
cargo test --workspace --all-targets --no-fail-fast          181 行 test result / 3265 passed / 8 ignored
cargo test --manifest-path apps/studio/src-tauri/Cargo.toml   41 passed
just verify                                                  0（python 689、contracts 27、studio 28 files/428、boundary 0 违规）
just test-replay                                             0（16 + 4 passed）
just test-fault-injection                                    0（result=PASS windows=3/3 repeats=1）
just test-population                                         0（8 + 3 + 3 passed）
just test-e2e                                                0（首跑 exit 4 stale by 59.4m → test-e2e-rebuild 13.8s → freshness ok, ready_in=0.45s）
kernel-vectors -- --check                                    OK (3418 bytes, 44 vectors)
world-golden -- --check                                      matches the generator (234 vectors, 33 archetypes)
```

## 6. 偏差（recorded）

1. **坐标不从 RNG 取**，直接取纬度带 × 变体序号的格点。少一类冲突处理，且不消耗 `Purpose::Terrain`。
2. **`hops_between` 封顶而不判不可达**。判据因此失效（§4.3）。
3. **`docs/11` §7.2 的判据未达成**，按规则记失败而不是改口径。
4. **人口基线是「重钉」而不是「回归修复」**：五臂的计数器真的变了，`measured_from` 加了双因子对照说明；
   **没有动任何 band**。
5. `crates/app-api/src/materialise.rs` 的 `REALISTIC_EARTH_SEED_ONE_STATE_HASH` 从
   `7001141b…` 改为 `9b6f6f2d…`，值是**用真实入口重录的**
   （`.tmp/target-main/release/worldctl.exe new --world-dir <dir> --seed 1 --archetype realistic_earth`，
   `generator_version 2`、`output_blake3 22a445c0…`），不是从失败输出里抄的。
6. 测试里原先钉死 `5`/`1` 的 12 处断言改成从 `SchemaVersion::CURRENT` / `CURRENT_GENERATOR_VERSION` /
   `SUPPORTED_SCHEMA_VERSIONS` 派生；`crates/app-api/tests/card_export.rs` 那条改成
   `SUPPORTED_SCHEMA_VERSIONS == [world_sim::STATE_SCHEMA_VERSION]`，比原来更强（把 store 绑到 sim）。
7. `crates/world-store/src/narrative.rs:79` 把 base32 写成 hex 的文档谎言**仍未修**（属 JOB-0063 §9 记录项）。

## 7. 未验证

1. **格点语义与地理无关**：`(带序号, 变体列)` 是气候层的生成顺序，不是经纬度；两个相邻格在真实地球上可能相距半个大陆。本批只保证「坐标确定、唯一、可算距离」。
2. **没有道路网**：没有邻接、容量、路线实体、在途状态；`hops` 只是排序键。
3. **只测 realistic_earth**；其它 archetype 的 zone 数与格点分布未测。
4. **`MAX_HOPS = 4` 的财政上界证明未随度量重证**：上界仍成立（因为封顶值没变），但「4 跳的含义」已从「序号差」变成「格距」，语义变了。
5. 运力标定（JOB-0057 的 120 g）是在旧度量下测的，未在新度量下重测。
6. 跨平台确定性 D1 仍无取证（无 WSL、无 docker、无 remote）。

## 8. 结论

路网从「区域序号差」换成了「世界格点曼哈顿距离」，坐标由气候层在生成期确定，存档升到 `SchemaVersion 6`，
两条金样重生成。**加坐标对外行为惰性、换度量才改行为**这条界线由双因子对照钉住（§4.1）。
**但 `docs/11` §7.2 的判据未达成**，原因是判据前提写错而不是实现偷懒：两种度量都封顶，可达性从未改变。
CAP-044 仍判 partial —— 农业才是人口瓶颈（92% 的 tick 没有余粮、需求是供给的 2.6×），这一批只换掉了度量。
