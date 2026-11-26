# r9-food-economy-1to1 契约

| 项 | 值 |
| --- | --- |
| 批次 | R9（1:1 食物与水经济重标） |
| 目标 | 把食物与水两条链上「按模型自洽选的」常数换成按现实量级推的常数 |
| CAP | 无新增 CAP；改的是既有 CAP 的数值依据 |
| 设计格 | S6-E2、S6-E7、S6-E8、S7-E2、S7-E7（数值依据回填） |
| 目标 D 级 | 仍为 D2：有代码、参数、失败路径、测试；**没有一手实测数据，不能称 D3** |

## 1. 允许修改的路径

```text
crates/world-sim/src/material.rs（CROPS 表 / 文档注释）
crates/world-sim/src/economy.rs（MAX_EAT_GRAMS）
crates/world-sim/src/systems/hydrology_system.rs（AREA_BP_PER_ML_DAY）
crates/world-sim/src/systems/farming_system.rs（受影响的既有断言）
crates/world-sim/src/systems/consumption_system.rs（受影响的既有断言）
crates/world-sim/src/rules.rs（MAX_EAT_GRAMS 的字面量断言）
crates/world-sim/tests/{charter,cognition,economy}.rs（受影响的既有断言）
crates/app-api/src/materialise.rs（food_capacity_of + 状态哈希）
crates/world-gen/src/layers/civilization.rs（BASE_CARRYING_CAPACITY）
crates/world-gen/tests/layers_l5_l6.rs（人口量级上界）
crates/world-sim/CALIBRATION.md
docs/15-144-grid-audit.csv
jobs/r9-food-economy-1to1/{contract,verification}.md
```

## 2. 明确不改的路径

```text
tests/population/baseline.json   ← lead 统一重钉
tests/world-golden/**            ← 若红则 hand_back
docs/dependency-rules.json
justfile
任何 tolerance 字段
```

## 3. 硬约束

1. 不许改弱既有断言：期望值过期就更新期望值，行为错了就修代码，不许删测试。
2. `tolerance` 一个数都不许动。
3. 每个改动的常数都要在注释里写依据；查不到一手来源的标「设计默认」并说明理由。
4. 不许为了绿而放宽 clamp 或上限。
5. 注释一律中文。
6. 每完成一件事就写 `verification.md`。

## 4. 验收命令

```text
cargo check --workspace
cargo test -p world-sim
cargo test -p world-gen
cargo test -p app-api
cargo run --quiet -p kernel-vectors -- --check
cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json
cargo run --quiet -p repo-map -- --out docs/agent-map.md
cargo fmt --all --check
cargo clippy --all-targets --all-features -- -D warnings
just test-population      （预期红，由 lead 重钉 baseline）
```

## 5. 回滚

把上表列出的文件恢复到改动前版本即可：本批只改常数与其直接受影响的断言，没有数据结构、
快照格式或依赖方向的改动。唯一随字节变化的是 `REALISTIC_EARTH_SEED_ONE_STATE_HASH`，
它本来就是「世界里装了什么」的见证，回滚时同步回滚。