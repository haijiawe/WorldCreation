# r3-hydro-core 契约（docs/13 §7 R3）

## 目标

新建纯 crate `world-hydro`，实现 10 km² 水文物理核心：20 × 50 格 / 每格 100 m、土壤桶 150 mm（初始 60 mm）、
80 mm 暴雨（6 小时峰值）、Manning 正常水深（整数实现）、1,000 格聚成 25 块子流域、Alptal 0.735 产流校准。

目标 D 级：**D2**（有代码、有参数、有失败路径、有测试）。D3 需要真实流域数据回放，本批不做。

## 允许修改的路径

```text
crates/world-hydro/Cargo.toml
crates/world-hydro/src/**.rs
crates/world-hydro/tests/**.rs
crates/world-hydro/src/bin/**.rs
crates/world-hydro/CALIBRATION.md
Cargo.toml                    （members 加一行）
docs/dependency-rules.json    （加一个模块条目）
jobs/r3-hydro-core/contract.md
jobs/r3-hydro-core/verification.md
```

## 明确不做

- 不改 `crates/world-sim/src/state.rs` 加 Hydro 段（那是 R4 / JOB-0127）；
- 不改 `world-domain`、`world-gen`、`world-math`、`world-store`、`world-content`、`app-api`；
- 不改 `tools/dev/worldctl`（`worldctl hydro` 的可运行入口以本 crate 内独立 bin `hydroctl` 承担）；
- 不做真实 GIS 导入；不接 `world-sim`；不升 `SchemaVersion`。

## 硬约束

1. 纯 crate：无 IO、无网络、无时钟、无 Tokio/Tauri、无数据库；唯一依赖 `world-domain`。
2. 确定性：整数运算；浮点只出现在读入校准常数时并立即量化成整数（本 crate 仅 `√0.002` 一处）。
3. 不调平台 libm：Manning 的 `d^(5/3)` 用整数除法 + 整数立方根，不引 `powf`/`cbrt`。
4. 水账闭合：`降雨 = 土壤增量 + 产流 + 蒸散 + 深层下渗 + 截留`，逐格与全局误差均为 0。
5. 注释与文档全中文。

## 验收标准

| # | 标准 | 命令 |
|---|---|---|
| 1 | 测试全过 | `cargo test -p world-hydro --all-targets` 退出码 0 |
| 2 | 边界检查通过 | `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` 退出码 0 |
| 3 | 格式与 lint | `cargo fmt --all --check`、`cargo clippy -p world-hydro --all-targets -- -D warnings` 退出码 0 |
| 4 | 80 mm 产流可复算 | 测试 `产流是降雨乘零点七三五并可复算` |
| 5 | 水账闭合 | 测试 `水账逐格与全局误差都是零` |
| 6 | 校准来源分清 | `crates/world-hydro/CALIBRATION.md` + 测试 `刻度表里只有产流系数是实测` |
| 7 | 生产代码零改动 | 只新增 `crates/world-hydro/**` 与两处登记 |

## 回滚方式

删除 `crates/world-hydro/`，从 `Cargo.toml` 的 members 删掉那一行，从 `docs/dependency-rules.json` 删掉 `world-hydro` 条目。
没有快照、没有 schema 变更，回滚不留下迁移负担。
