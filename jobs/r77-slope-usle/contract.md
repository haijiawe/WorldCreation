# R77 坡度接入 USLE：S6-E4 / S7-E4 深化（不升 D3）

> 状态：passed（2026-12-01）  
> 验收：[`verification.md`](verification.md)

| 项 | 值 |
| --- | --- |
| 批次 | R77 |
| 设计格 | `S6-E4`（区域层 土壤/侵蚀）、`S7-E4`（文明层 土壤/侵蚀） |
| 目标 D 级 | D2 深化，**不升 D3**；两格保持 D2 |
| 依赖 | R48（土壤/侵蚀纯函数）、R76（`Region` 派生坡度）、R73/R75（真实参照与回放写法） |

## 1. 问题

R48 的 `crates/world-hydro/src/soil.rs` 把 USLE 的 `LS` 固定为 `0.3`，注释明确写着“没有地形数据”。R76 已经为每个 `Region` 派生了 `slope_bp`（基点，10,000 = 1.0），但这条坡度只用于运输额外跳数，没有进入侵蚀：

- 同一气候下，3.8% 的坡地和 0.02% 的平地扣同样的地力；
- `worldctl info.soil` 只报固定 `LS` 下的侵蚀量，看不出“这块地多陡”；
- R48 的 CALIBRATION 仍把“`LS` 是常量、山区与平原一样”列为未解决限制。

本批把 **R76 的 `slope_bp` 接进 R48 的 USLE `LS`**，只改耕地地力这一条消费路径；不新增状态、不改 schema、不建 DEM。

## 2. 允许改

- `crates/world-hydro/src/soil.rs`：增加 `slope_length_factor_bp`、`annual_loss_t_per_ha_x100_with_slope`、`fertility_after_erosion_bp_with_slope`、`farming_soil_bp_with_slope`，保留原固定 `LS` 包装作为兼容/诊断路径；补单测。
- `crates/world-sim/src/systems/farming_system.rs`：田块收成改读 `terrain::region_slope_bp(region)`，调用带坡度地力函数。
- `tools/dev/worldctl/src/commands.rs`：`info.soil` 每区域追加 `slope_bp`、`ls_bp`、`erosion_t_per_ha_x100`、`farming_soil_bp` 的带坡度读数。
- `crates/world-hydro/CALIBRATION.md`、`crates/world-sim/CALIBRATION.md`：记录公式、参照与仍缺的东西。
- `tests/population/baseline.json`：行为变化后的六臂锚点重钉；band 宽度不动。
- 文档：`docs/06`、`docs/13`、`docs/14`、`docs/15`、`docs/16`、`docs/18`、`README.md`、`HANDOVER.md`、`AGENTS.md`。

## 3. 明确不改

- **不新增世界状态**：坡度仍由 `Region::climate_code` + `Region::y` 派生，进不了快照；`SchemaVersion` 仍是 **38**。
- **不建 DEM、不加世界经纬度、不做 heightmap**：R76 的 15 条剖面是现实参照城市的局部统计，不是这个世界的地形测绘。
- **不升 D3**：没有真实流域的坡度分布、土壤质地与 `K` 实测，也没有多年侵蚀量/产量对照；本批只是把已有派生坡度接进已有简化 USLE。
- 不改 `Region`/`City`/`Location` 结构，不改运输跳数、贸易、命令、权限、日志、Studio UI 或契约生成物。
- 不改 `annual_loss_t_per_ha_x100` / `farming_soil_bp` 的既有固定 `LS` 语义，避免把诊断/旧调用悄悄改掉；世界里的耕地走新函数。
- 不放宽任何 population band；六臂若因侵蚀改变粮食或人口，只重钉锚点并逐项解释。

## 4. 设计

### 4.1 从坡度到 LS

USLE 的坡度坡长因子：

```text
LS = (L / 22.13)^m · (65.41 sin²θ + 4.56 sinθ + 0.065)
```

本批固定：

- 坡长 `L = 100 m`，指数 `m = 0.5`，所以 `(L / 22.13)^0.5 ≈ 2.1257`，写成整数 `LENGTH_FACTOR_BP = 21_257`（10,000 = 1.0）。
- `slope_bp` 是 `tanθ` 的基点表示；`sinθ = slope / sqrt(1 + slope²)`，用整数 `isqrt` 算，不调 libm。
- 结果 `LS` 以基点表示，夹到 `0 … 30_000`（0 … 3.0）。上限是防止极端输入把侵蚀率放大到无意义；R76 的 15 条剖面最大坡度 379 bp（3.79%），远低于上限。
- `L = 100 m` 是模型假设，不是田块实测；本批把它写进 CALIBRATION，不声称是这个世界的地块坡长。

### 4.2 侵蚀与地力

```text
A = R · K · LS · C · P
```

`R`、`K`、`C`、`P` 全部沿用 R48；只把 `LS` 从固定 0.3 换成 `slope_length_factor_bp(slope_bp)`。`fertility_after_erosion_bp_with_slope` 仍用 R48 的“每 1 t/(ha·yr) 折 0.2%，封顶 40%”规则。

### 4.3 兼容边界

- `annual_loss_t_per_ha_x100(profile, cover_bp)` 与 `farming_soil_bp(code)` 保持 R48 的固定 `LS=0.3`，供旧诊断/测试使用。
- `farming_system` 与 `worldctl info.soil` 改走带坡度版本；因此默认世界的粮食与地力读数会变，这是本批唯一的行为变化面。
- 未知气候码仍返回 `UNKNOWN_SOIL_BP`；`slope_bp` 缺失/非正时按 0 处理，不猜中位数。

## 5. 验收门禁

- **G1 公式**：`slope_length_factor_bp(0)`、`300`、`3_000` 的值符合 USLE 参考计算；随坡度单调上升并在 30,000 封顶；`sinθ` 用整数 `isqrt`，无浮点。
- **G2 纯函数**：同一气候、同一坡度在任何 tick 得到同一地力；更陡的坡侵蚀率不低、地力不高于缓坡；R48 的旧固定 `LS` 包装逐位不变。
- **G3 接线**：`farming_system` 真的把 `region_slope_bp` 传进地力；`worldctl info.soil` 每区同时给出 `slope_bp`、`ls_bp`、带坡度侵蚀量与地力；默认 7 区至少有一处与 R48 固定 `LS` 读数不同。
- **G4 真实世界**：8 个 28 人 + 8 个 1000 人世界，各 8,760 tick，16/16 成功；记录 alive/births/deaths/events 与 `state_hash`。
- **G5 回放**：28 人与 1000 人各一个世界，从 tick 4,380 保存点 `replay --to 8,760`，`first_divergence=null`。
- **G6 回归**：全量测试、六臂、`just world-golden`、144 格审计、clippy、fmt、`check-*` 全部通过；六臂计数若移动，逐项记录原因，band 宽度不动。

## 6. D 级判定

本批完成后 `S6-E4` / `S7-E4` 仍是 **D2**。理由：

- 有 15 个气候码的土壤参照、R76 的 15 条现实参照坡度剖面和可复算的 USLE 公式；
- 但没有真实流域的坡度分布、土壤质地与 `K` 实测，也没有多年侵蚀量/产量对照；
- 坡长 100 m、`m=0.5`、地力折减封顶都是模型假设，不能当真实世界校准。
