# JOB-0124 契约：数据溯源与显式水量单位（R1）

## 要解决的问题

设计包要求“每个数带来源、时间、分辨率、版本”，并且 REAL / SEEDED / HYBRID 不能混写；当前 `world-domain` 没有 provenance 类型，水的深度/面积/体积也没有单位，系统只能各写各的换算。本单只落类型与换算，不改 schema、不改任何系统行为。

## 必须成立的行为

1. `world-domain::provenance` 提供：
   - `DataClass`（Real / Seeded / Hybrid）与 `Authority`（Measured / Official / AuthorSet / Simulated / Procedural），权威顺序按编码从高到低；
   - `SourceRef`（非空、≤256 字符、无控制字符）、`Resolution`（非空、≤64 字符、无控制字符）、`ObservedOn`（公历，拒绝 2 月 30 日/非闰年 2 月 29 日）；
   - `SeedFingerprint`（256 位；当前 64 位 seed 走 `from_u64` 兼容路径）；
   - `Provenance`：REAL 必须有来源且不得带种子；SEEDED 必须有种子、不得带观测日期；HYBRID 两者都要；版本至少 1；
   - `outranks` 只按权威比较，同权威的裁决不在此定义。
2. `world-domain::units` 增加：
   - `Micrometres`（权威深度，0.1 mm = 100 µm，58.8 mm 精确可表示）、`Millimetres`（报表深度）、`SquareMetres`（面积）、`Millilitres`（权威体积）、`Litres` / `CubicMetres`（报表体积）；
   - `Millilitres::from_depth_and_area` 精确换算：`1 µm × 1 m² = 1 mL`；
   - 80 mm × 10 km² = 800,000,000,000 mL = 800,000,000 L = 800,000 m³；
   - 报表换算统一半远离零舍入；负深度/面积不得产生体积。
3. 新类型从 `lib.rs` 导出；不改 `WorldState`、不升 `SchemaVersion`、不加依赖。
4. 单测覆盖：来源缺失、种子缺失、权威冲突、观测日期、版本 0、JSON round-trip、水量精确换算与舍入。

## 允许改的路径

- `crates/world-domain/src/provenance.rs`（新增）
- `crates/world-domain/src/units.rs`
- `crates/world-domain/src/lib.rs`
- `jobs/JOB-0124-provenance-units/**`

## 明确不改

- `crates/world-sim/**`、`crates/world-gen/**`、`crates/world-store/**`、`apps/**`
- `SchemaVersion`、金样、人口基线、内容包、IPC 契约
- `docs/03`（历史账，不追加）

## 验收

- `cargo test -p world-domain` 通过（含新增 10 条左右测试）。
- `cargo fmt --all --check` 通过。
- `cargo clippy -p world-domain --all-targets -- -D warnings` 通过。
- `cargo test -p world-sim` 不因类型新增而失败（若能跑则跑；不能跑要在 verification 写“未跑”）。

## 回滚

删除 `provenance.rs`，撤销 `units.rs` 的六个单位与 `round_ratio`，撤销 `lib.rs` 的模块与导出；无 schema/存档影响，回滚不需要迁移。
