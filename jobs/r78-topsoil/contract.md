# R78 契约：表土存量与多年侵蚀—产量响应

状态：**implemented → passed**（2026-12-01）
设计格：`S6-E4` / `S7-E4`（`CAP-125`）
前置：R48（土壤纯函数 + USLE）、R76（`Region.slope_bp`）、R77（坡度接进 `LS`）

## 1. 这一批解决什么

R48/R77 的侵蚀是**当年流量**：`annual_loss_t_per_ha_x100` 只折当年地力，
没有表土厚度，所以一块地不会因为连续耕作而越种越薄；`docs/15` 的 `S6-E4`
`gap` 把这条写成“侵蚀没有存量”。

R78 只补这一条：给每个区域的**耕地表土**一个可持久化的厚度，按世界年结算
USLE 年侵蚀量，厚度低于根区阈值后折减田块收成。它不新增 DEM、不新增真实流域
坡度、不改 USLE 的 `R/K/LS/C/P` 公式，也不把气候参照值说成实测。

## 2. 状态

`WorldState` 末尾追加第 17 个字段：

```rust
pub soil: crate::topsoil::SoilBook,
```

```rust
pub struct SoilBook {
    /// 只登记被侵蚀过的区域；缺省读作初始表土。
    pub regions: BTreeMap<EntityId, SoilCell>,
}

pub struct SoilCell {
    /// 耕地表土厚度，0.01 mm（30_000 = 300.00 mm）。
    pub topsoil_mm_x100: i32,
}
```

- `SchemaVersion` 38 → **39**；`SUPPORTED_SCHEMA_VERSIONS` 只接受 39，旧快照拒绝。
- `SoilBook::default()` 为空；空段与“所有区域都还是初始表土”是同一个世界。
- `depth_of(region)` 对未登记区域返回 `INITIAL_TOPSOIL_MM_X100`。
- 归零/回到初始值时删除键，避免用一堆零撑字节。

## 3. 常量（全部是模型假设，不是实测）

| 常量 | 值 | 含义 |
|---|---:|---|
| `INITIAL_TOPSOIL_MM_X100` | 30,000 | 初始耕地表土 300.00 mm |
| `SHALLOW_TOPSOIL_MM_X100` | 20,000 | 低于 200.00 mm 才开始折产 |
| `MIN_TOPSOIL_MM_X100` | 5,000 | 50.00 mm 时折产到 0 |
| `BULK_DENSITY_X10` | 13 | 容重 1.3 t/m³，用来把 t/ha 换成 mm |
| `MAX_TOPSOIL_MM_X100` | 30,000 | applier 允许的上界 |

300 mm 是“根区可用表土”的建模口径，不是这个世界的土壤剖面实测；200 mm
起折产、50 mm 归零是分段线性响应，不是田间试验曲线。三者都写进
`crates/world-hydro/CALIBRATION.md` 与 `crates/world-sim/CALIBRATION.md`。

## 4. 公式

### 4.1 年侵蚀量

沿用 R77：

```text
A = R(P) · K · LS(slope) · C · P
```

- `C = 1 − ARABLE_COVER_BP/10_000 = 0.20`；
- `P = 1`，没有水土保持；
- `A` 的单位是 `0.01 t/(ha·yr)`。

### 4.2 厚度损失

容重 1.3 t/m³ 时，1 mm 表土 = 13 t/ha：

```text
loss_mm_x100 = A / 13
```

整数除法，按世界年一次结算；`A < 13` 时年损失不足 0.01 mm，记 0。

### 4.3 累计侵蚀

不另存累计量，由厚度反算：

```text
lost_t_per_ha_x100 = (INITIAL_TOPSOIL_MM_X100 − topsoil_mm_x100) · 13
```

这样累计量与厚度永远自洽，不会出现“厚度没变、账变了”的第二本账。

### 4.4 厚度—产量响应

```text
depth_factor_bp =
  10_000                                   if depth >= 20_000
  0                                        if depth <= 5_000
  (depth − 5_000) · 10_000 / 15_000        otherwise
```

最终耕地地力：

```text
farming_soil_bp_with_slope_and_depth
  = farming_soil_bp_with_slope(climate, slope)
    · depth_factor_bp / 10_000
```

旧 `farming_soil_bp_with_slope` 保留为“初始厚度”路径，供旧诊断/测试；
世界里的田块收成与 `worldctl info.soil` 走新函数。

## 5. 系统

新增 `SoilSystem`（id **56**，`Stage::CommitFacts`，`Cadence::every(24)`）：

1. 只在本年的最后一个日界运行：
   `day_index % days_per_year == days_per_year - 1`。`advance_once` 在 tick `T`
   运行系统后把状态推进到 `T+1`，所以 8,760 tick 的存档在 tick 8,736 就走到了
   第 365 个世界日；在这里结算，`--ticks 8760` 的终点已带第一年损失，而不是
   等到下一次推进才补；
2. 对每个区域，若该区域至少有一块 `ParcelKind::ARABLE` 地块：
   - 取气候剖面与 `terrain::region_slope_bp`；
   - 用 `ARABLE_COVER_BP` 算 `A`；
   - `loss = A / 13`，`next = max(0, current − loss)`；
3. 只有 `next < current` 才发 `Mutation::SetSoilDepth`；
4. 不写事件、不抽随机数、不读墙钟。

为什么按年而不是按日：USLE 的 `A` 是年率；按日做整数除法会把
`A=7,418` 的 1.56 mm_x100/日截成 1，年损失少 36%。按年结算是精确到
`0.01 mm` 的模型选择，年内表土不变。

## 6. 失败路径

- `SetSoilDepth` 的区域不存在 → `UnknownEntity { aggregate: "region" }`；
- `topsoil_mm_x100` 不在 `0..=30_000` → `ValueOutOfRange`；
- 旧 schema 38 快照 → 现有 `VersionUnsupported`，不迁移、不猜测；
- 区域没有耕地 → 不写、不侵蚀；冰盖即使有 `A` 也不因“无耕地”产生状态。

## 7. 兼容与行为变化

- 不改 `annual_loss_t_per_ha_x100` / `farming_soil_bp` / `farming_soil_bp_with_slope`
  的既有语义；它们仍走初始厚度。
- 1 个世界年（8,760 tick）内，默认区域损失 0.00–5.70 mm，厚度仍 ≥ 294 mm，
  所以**当年收成不变**；变化只有 `state_hash` 与 `mutations` 里的年末土壤写入。
- 1,000 tick 的六臂（不到一个世界年）不触发土壤系统，粮食/人口/运输锚点应逐位不变，
  只有 schema 引起的 `state_hash` 变化。
- 多年（≥ 20 年）高侵蚀区域才会进入 200 mm 以下的折产区；这是本批要证明的
  “多年侵蚀—产量响应”。

## 8. 验收判据

- **G1 数学**：`topsoil_depth_factor_bp` 在 300/200/125/50/0 mm 得
  10,000/10,000/5,000/0/0；`topsoil_loss_t_per_ha_x100` 与厚度互逆；
  `farming_soil_bp_with_slope_and_depth` 随厚度单调不降。
- **G2 系统**：合成世界一年边界写一次 `SetSoilDepth`；非年边界不写；
  无耕地不写；连续 30 年厚度单调下降并在 200 mm 以下开始折产。
- **G3 schema**：`SchemaVersion::CURRENT == 39`，旧 38 快照拒绝；
  `WorldState` 默认 `soil` 为空且 `depth_of` 返回 30,000。
- **G4 真实一年**：28 人 seed 1 跑 8,760 tick，alive/being/births/deaths/events
  与 R77 逐位相同；粮食锚点不变；`info.soil` 至少一个区域显示 5.70 mm 损失；
  `state_hash` 重钉。
- **G5 多年**：28 人 seed 1 跑 30 个世界年（262,800 tick），高侵蚀区域
  `topsoil_mm_x100` 下降、`depth_factor_bp < 10_000`，同一区域的田块收成
  低于 R78 初始厚度对照；世界仍能保存/加载/回放。
- **G6 回放**：30 年世界在 tick 254,040 保存，推进到 262,800，再
  `replay --to 262800`，`first_divergence=null`。
- **G7 六臂**：`just test-population` exit 0；alive/births/deaths、逐地点死亡、
  粮食、运输与 R77 逐位相同；只重钉六条 `state_hash`（band 不改）。
- **G8 门禁**：`cargo test` 全量、`clippy`、`fmt`、`world-golden`、五项
  `check-*`、144 格审计全过；144 格仍 **D1 63 / D2 36 / D3 1 / N/A 44**。

## 9. 明确不做

- 不做 DEM 栅格、世界经纬度、真实流域坡度分布；
- 不做土壤质地/`K` 实测校准；
- 不做水土保持（`P=1`）、梯田、弃耕、表土搬运；
- 不做土壤形成/风化/有机质；
- 不把 R78 说成 D3：它仍是“机制成立、有真实世界与回放，但没有真实土壤剖面
  与多年侵蚀量/产量实测对照”的 D2。
