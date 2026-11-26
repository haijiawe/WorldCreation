# r8-water-storage 契约

| 项 | 值 |
| --- | --- |
| 批次 | R8 水账跨日蓄水 |
| 目标 D 级 | D2（有代码、参数、失败路径、测试；无一手库容数据） |
| SchemaVersion | 24 → 25 |
| 回滚方式 | 改动前九个文件在 `.tmp/r8-backup/` |

## 1. 目标

给 `WaterNet` 加**跨日蓄水**，让「部分供给」这一档在结构上可能出现。

## 2. 新增状态

`WaterNet` 末尾追加（postcard 位置编码，只能追加）：

| 字段 | 类型 | 单位 | 语义 |
|---|---|---|---|
| `stored_ml` | `Vec<i64>`，长 25 | mL | 各子流域当前蓄水量，`0 … capacity` |
| `storage_capacity_ml` | `Vec<i64>`，长 25 | mL | 各块蓄水容量 |

## 3. 每日水账的新闭合恒等式

```text
runoff − abstracted − to_channel == ΔS   （ΔS = stored_after − stored_before）
```

容差 0。既有测试 `runoff_is_abstracted_or_reaches_the_channel_and_never_vanishes` 改成新恒等式，
**不删**。

## 4. 存取顺序

1. 可用池 `available = runoff + stored_before`；
2. 取水 `abstracted = min(available, 许可份额, 原水需求)`；
3. 临时余额 `tentative = stored_before − abstracted + runoff`；
4. `stored_after = min(tentative, capacity)`，`to_channel = tentative − stored_after`。

25 块按下标升序，无 `HashMap`，全整数 mL。

## 5. 允许修改

与批次 brief 一致（water.rs / state.rs / version.rs / snapshot.rs / materialise.rs /
CALIBRATION.md / hydrology_system.rs / kernel-vectors.txt / agent-map.md / 本目录两份记录）。
实测改了其中 10 个，未超出。

## 6. 禁止修改

`tests/population/baseline.json`（lead 统一重钉）、`crates/world-gen/**`、`crates/world-hydro/**`、
`tests/world-golden/**`、`docs/dependency-rules.json`、`justfile`。均未触碰。

## 7. 验收命令

`cargo check --workspace`、`cargo test -p world-sim`、`cargo test -p world-store`、
`cargo test -p app-api`、`kernel-vectors -- --check`、`boundary-check`、`repo-map`、
`cargo fmt --all --check`、`cargo clippy --all-targets --all-features -- -D warnings`。
结果见 `verification.md` §3。
