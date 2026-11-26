# r3-hydro-core 验收记录

日期：2026-11-26　执行人：r3-hydro-core 子代理

## 1. 交付物

| 文件 | 作用 |
|---|---|
| `crates/world-hydro/Cargo.toml` | crate 清单，唯一依赖 `world-domain` |
| `crates/world-hydro/src/lib.rs` | crate 文档、模块导出、`HydroError`、`design_channel()` |
| `crates/world-hydro/src/calibration.rs` | 常数表 + `Origin` 三类来源 + `to_cubic_metres` |
| `crates/world-hydro/src/basin.rs` | 网格几何、25 块子流域映射、土壤桶与整数水账 |
| `crates/world-hydro/src/storm.rs` | 暴雨事件报告 + Manning 正常水深（整数） |
| `crates/world-hydro/src/bin/hydroctl.rs` | 可运行入口，打印一场设计暴雨的全部读数 |
| `crates/world-hydro/tests/basin.rs` | 19 条世界级验收测试 |
| `crates/world-hydro/CALIBRATION.md` | 逐项校准来源说明 |
| `Cargo.toml` | members 加 `crates/world-hydro` 一行 |
| `docs/dependency-rules.json` | 新增 `world-hydro` 模块条目（`io_free: true`，只允许 `world-domain`） |
| `jobs/r3-hydro-core/contract.md` | 本批契约 |
| `jobs/r3-hydro-core/verification.md` | 本文件 |

生产代码（`world-sim`、`world-domain`、`world-gen`、`world-store`、`app-api`、`tools/dev/worldctl` 等）**零改动**。

## 2. 验收命令与结果

### 2.1 `cargo test -p world-hydro --all-targets` —— 退出码 0

```text
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

25 条测试全过（6 条单元测试 + 19 条集成测试）。

### 2.2 `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` —— 退出码 0

```text
boundary-check: OK modules=28 modules_present=28 packages=25 dependency_edges=54 npm_edges=0 files_scanned=831 violations=0
note: io-free scan world-hydro: 6 .rs file(s) under [crates/world-hydro/**], 0 io hit(s)
```

### 2.3 `cargo clippy -p world-hydro --all-targets -- -D warnings` —— 退出码 0

无任何输出（无 error、无 warning）。

### 2.4 `cargo fmt --all --check` —— 退出码 1（**失败点在别的 job 的文件上**）

```text
Diff in \\?\E:\GitHub\我的项目\WorldCreation-main\tools\dev\repo-map\src\main.rs:883:
     let arguments: Vec<String> = std::env::args().skip(1).collect();
     ExitCode::from(run(&arguments))
 }
+
```

**偏差说明**：差异只有一处——`tools/dev/repo-map/src/main.rs` 末尾缺一个换行。
该文件不在本批边界内（属于 repo-map 工具），文件修改时间 01:55:07 早于本 crate 首个源文件落盘时间，
本批从未写入它。本 crate 自身的格式检查通过：

```text
cargo fmt -p world-hydro -- --check   → 退出码 0
```

留给 lead 决定：由 repo-map 的所有者补那个换行，或另行授权。

## 3. 80 mm 暴雨的实测读数

命令：`cargo run --quiet -p world-hydro --bin hydroctl`（退出码 0）

```text
流域：20 × 50 格、每格 100 m、合计 1000 格 / 10 km²
土壤桶：容量 150 mm、初始 60 mm
降雨：80 mm（6 小时）
产流：58800 µm = 58 mm
产流体积：588000000000 mL = 588000 m³（报表舍入 0 mL）
蒸散：5000 µm；深层下渗：0 µm
土壤：60000 µm → 76200 µm
6 小时峰值：68055555 mL/s = 68 m³/s
正常水深：2741 mm（1500 mm 以上为洪水）
水账误差：0 µm（必须为 0）
产流系数：735000 ppm，来源：实测
状态哈希：364bfcc9b04a9c35
校准账：实测 1 条、设计默认 11 条、本仓选择 4 条
```

逐条对验收要求：

| 要求 | 结果 |
|---|---|
| 80 mm × 10 km² 的降雨体积 | **800,000,000,000 mL = 800,000 m³**（测试 `八十毫米暴雨落满十平方公里正好是八十万立方米` 钉住） |
| 80 mm 暴雨产流 | **58.8 mm / 588,000 m³**，报表舍入 **0 mL**（整数内精确，不是「小到可以忽略」） |
| 6 小时峰值 | 68,055,555 mL/s ≈ **68.1 m³/s** |
| Manning 正常水深 | **2,741 mm**（超 1.5 m 洪水线） |
| 土壤变化 | 60 mm → 76.2 mm（80 − 58.8 − 5 = 16.2 mm 入渗增量） |

产流可复算：`80,000 µm × 735,000 ppm / 1,000,000 = 58,800 µm`，乘 1,000 格 × 10,000 m² 得 `58,800 × 10⁷ mL = 588,000 m³`。
测试 `产流是降雨乘零点七三五并可复算` 用现算的 `DesignRunoff::compute()` 对照，不写死魔数。

## 4. 水账闭合误差

**逐格与全局误差都是 0 µm。**

机制：每一格每天四步全是精确整数加减——产流 = 降雨 × 系数 / 1e6（向零取整）、余数全部入渗、
蒸散取 min(桶内, 目标)、下渗取 max(桶内 − 容量, 0)。除法余数被显式写回土壤，不会丢水。
因此 `降雨 = 土壤增量 + 产流 + 蒸散 + 下渗 + 截留(恒 0)` 在每一格恒等，全局只是逐格求和。

测试 `水账逐格与全局误差都是零` 同时断言三件事：报告里的 `balance_error_um == 0`、
逐格 `imbalance()` 之和 == 0、全局土壤增量 == 逐格增量之和。

## 5. 确定性

- 同输入两次 `run_design_storm()` 得到相同 `state_hash` 与相同 `StormReport`（测试 `同输入两次跑出同一个哈希`）。
- 换系数 0.735 → 0.53，哈希必变（同一条测试的后半段）。
- 全程整数运算；`√0.002` 是唯一一次浮点，量化成 `SQRT_CHANNEL_SLOPE_PPB = 44,721,360` 后不再出现。
- 不调平台 libm：Manning 的 `d^(5/3)` 用 `d² / ∛d`，`∛d` 由整数二分求。

## 6. 校准来源（详见 `crates/world-hydro/CALIBRATION.md`）

| 类别 | 条数 | 实例 |
|---|---|---|
| **实测** | 1 | `ALPTAL_RUNOFF_PPM = 0.735`（EnviDat `10.16904/envidat.380`，Alptal/Erlenbach 1978–2025 共 48 年，年径流系数中位数） |
| **设计默认** | 11 | 土壤容量 150 mm、初始 60 mm、暴雨 80 mm、历时 6 h、峰值系数 2.5、蒸散 2/3 mm、河宽 8.5 m、比降 0.002、Manning n 0.030、占位系数 0.53 |
| **本仓选择** | 4 | 20 列、50 行、100 m 格、25 块子流域 |

测试 `刻度表里只有产流系数是实测` 断言：`CATALOG` 里 `Origin::Measured` 恰好一条且是 `ALPTAL_RUNOFF_PPM`，
并且每一条都写了单位与出处。

## 7. D 级判定

**D2。** 有代码（本 crate）、有参数（`calibration.rs` 的显式常数表）、有失败路径（`HydroError` 十个变体，
负雨量 / 负蒸散 / 容量非法 / 初值超容 / 系数越界 / 几何非法 / 溢出 / 越界坐标全被拒绝）、有测试（25 条）。

**不是 D3**：真实数据只到产流系数 0.735 一个数，而且它是**年尺度**系数，外推到一场 80 mm 暴雨属于外推。
土壤容量、河道断面、糙率、设计暴雨全是设计默认值。D3 需要真实流域的回放证据。

## 8. 已实测 / 推断 / 未验证

**已实测**：上面 §2 的四条命令与退出码、§3 的全部读数、§4 的误差 0、§5 的哈希一致性。

**推断**：Manning 整数实现的误差量级（∛d 放大 1e6 后相对误差约 7e-5，传到水深约 4e-5）。
依据是测试 `正向式与浮点参考一致` 在 1 / 100 / 1,000 / 2,740 / 5,000 mm 五个点上与 f64 参考式相符，
但**没有**做全域误差上界的解析证明。

**未验证**：

- 真实流域上的表现（没有数据，见 CALIBRATION.md §6）；
- 与 `world-sim` 的接线（按契约属 R4，本批不做）；
- 本 crate 的值进入快照后是否影响既有金样（本批不写快照，无影响）。

## 9. 剩余风险与偏差

| 项 | 说明 |
|---|---|
| `cargo fmt --all --check` 红 | 失败点在 `tools/dev/repo-map/src/main.rs:883`，不在本批边界内，本 crate 自身格式通过 |
| `worldctl hydro` 入口 | 契约要求「`worldctl hydro` 可运行入口」，但 `tools/dev/worldctl/**` 不在本批允许路径内。折中：本 crate 内提供独立 bin `hydroctl`，功能等价（打印同一份报告）。若 lead 认为必须挂在 `worldctl` 下，需要扩边界或另开一批 |
| 产流系数外推 | 0.735 是年尺度值，用在单场暴雨上是外推，已在 CALIBRATION.md 与 crate 文档中写明 |
| 截留恒 0 | `CellFlux::interception` 字段留了但恒为 0，闭合式因此能扩展到截留而不改结构 |
| 河道水深上界 | 流量超过 20 m 水深对应值时截断，是显式的（测试 `超过上界的流量被显式截断`），不是静默 |
