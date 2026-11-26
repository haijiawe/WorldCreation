# JOB-0064 — 世界格点与贸易路网（CAP-044 的 G1）

| 项 | 值 |
| --- | --- |
| 状态 | completed |
| 能力判定 | partial（CAP-044 仍然部分：农业才是瓶颈，见 §"不上调的理由"） |
| 起始提交 | `df7a020` |
| 回滚点 | `df7a020` |
| 归属 | `world-gen`、`world-domain`、`world-store`、`world-sim`、`app-api` 各一处；`tests/population` 基线 |
| 决策 | `docs/09` OPEN-23；实施细则 `docs/11` §7 |

## 为什么这一轮不能并行

它一次改四样半途不能被别人读到的东西：`world-gen` 的输出布局、`WorldState` 的存档布局、
33 个世界金样、5 条人口臂的 `state_hash`。任何一样在半途被别的单元编译或读到，别人的绿色就是假的。

## 不做的事

- 不引入地形障碍、不做寻路绕行、不做海陆与山脉阻隔。生成器至今没有空间场，凭空造一份只会是另一种伪度量。
- 不引入道路实体、不引入运力以外的时延、不做「在途货物」状态。
- 不改任何人口 `band` 的宽度。
- 不动 `MAX_HOPS` / `MAX_EXTRA_HOPS`（`levy_for` 与 `transport_loss` 的上界证明依赖它们）。

## 七条不变量

1. **坐标来自确定性格，不来自随机点**。每个气候带的位置是世界格上的 `(纬度带序号, 离海列)`，同一个 seed 两跑逐位相同，不同气候带不共享格点。
2. **坐标是世界唯一的位置信息**。`Region` 除了 `x`/`y` 没有别的几何字段；`hops_between` 除了这两个数不读别的东西来判断远近。
3. **路网是粗度量，不是道路网**。`hops` 只用来排序路线便宜程度；它不声称两条同跳数的路是同一条路，也不声称走到过那里。
4. **两条度量必须可互换对照**。改 `hops_between` 时能一次性换回旧序号度量重跑同一世界，否则「行为变了」与「世界变了」分不开。
5. **行为变化必须可归因**。只加坐标数据、不改度量时，五臂计数器必须逐项不变。
6. **重钉基线必须留前后两份数字**。`tests/population/baseline.json` 的每一处改动都要有实测依据，不许手改一个数让它绿。
7. **不许为了绿而删测试或放宽断言**。测试里钉死的版本号、哈希、计数一律改成从真值派生，或按真实入口重新录制。

## 验收命令

```
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets --no-fail-fast
cargo test --manifest-path apps/studio/src-tauri/Cargo.toml
just verify
just test-replay
just test-fault-injection
just test-population
just test-e2e-rebuild && just test-e2e
```
