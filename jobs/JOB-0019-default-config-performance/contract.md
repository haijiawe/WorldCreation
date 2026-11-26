# JOB-0019 — 默认配置性能（`census` 1000 beings 塌陷）契约

状态：施工契约（先于修复写下，证据由 `verification.md` 给出）。
施工单元：`u-perf-default`。**本单元不改变任何可观察行为**：`state_hash` 与 `alive/births/deaths` 必须逐位不变。

## 1. 目标与待证伪的两个假设

主理人给出的实测（1000 beings × 50 ticks，`cargo run -q -p worldctl --bin census -- --seed 1 --beings 1000 --ticks 50 --trade on <flags>`）：

| 消融臂 | 主理人实测 | 假设 |
| --- | --- | --- |
| `--movement off --forage off` | 7.3 s（146 ms/tick） | 缺陷 A：17→19 系统（自然层）后从 10.5 ms/tick 退化 ≈14× |
| `--movement off --forage on` | 7.9 s | 同上 |
| `--movement on --forage off` | 34.3 s（686 ms/tick） | 缺陷 B：每 being 每 tick 扫全部 location |
| `--movement on --forage on` | 37.5 s（750 ms/tick） | 同上 |

历史基线：JOB-0014 同一消融臂 1000 tick = 10.5 s；JOB-0004 C1 = 1.810 ms/tick。

本单元要回答三个问题，并且**允许证伪假设**：

1. 缺陷 A 是否真实存在？若存在，热点在哪个函数、每 tick 调多少次、每次多贵？
2. 缺陷 B 是否真实存在？热点同上。
3. 若主理人的归因有误，必须直接说明真实原因，而不是顺着假设修。

## 2. Owned paths（本单元可写）

- `crates/world-sim/src/systems/movement_system.rs`
- `crates/world-sim/src/systems/cognition_system.rs`
- `crates/world-sim/src/cognition.rs`
- `crates/world-sim/src/applier.rs`（**仅**本单元自己的 hunk；该文件同时含另一单元的自然层未提交 hunk，不得回退）
- `jobs/JOB-0019-default-config-performance/**`

## 3. Forbidden paths（本单元不写）

`crates/app-api/**`、`crates/world-store/**`、`crates/world-ai/**`、`crates/model-client/**`、
`crates/process-guard/**`、`crates/agent-runtime/**`、`crates/fate-engine/**`、`crates/world-gen/**`、
`tools/**`、`tests/**`、`justfile`、`docs/**`、`apps/**`、`assets/**`。

特别地：

- **不改** `tools/dev/worldctl/src/census.rs` 的 `registry(trade, movement)` 组成（见 §4.1）。
- **不改** `tests/population/baseline.json`（那是 JOB-0017 的已绑定证据）。
- **不升** `SchemaVersion`，**不重生成** `tests/kernel-vectors`、`tests/world-golden`。

## 4. 不变量（可单独证伪）

1. **行为逐位不变**：同一命令（seed 1、beings 1000、trade on、四个 flag 组合）修复前后 `state_hash` 与 `alive/births/deaths` 完全相同。已绑定的外部证据同时必须保持：
   - `--beings 1000 --ticks 200 --trade on --movement off --forage off` ⇒ `alive 815 / births 18 / deaths 203`、`state_hash = 1c5977808af60650f3660d4296f4d4eafbd6338eea6cc37d741117fe1bb1aacd`
   - `just test-population` 两臂 ⇒ `trade_off 706/18/312` = `adbbce2f1bc7fd97c8ec30e97aa5e4c649a7578f2fb275ed209b471387b33404`、`trade_on 759/18/259` = `f1c4521a588ebdcba602b3e40ed42081c810ad85da4361f424ea44e80eb7e35e`
2. **确定性红线**：不引入 `std::time`、`rand`、`HashMap` 迭代序、浮点进状态。`boundary-check` 的 deterministic 扫描必须 0 红线 token。
3. **语义不变优先**：任何优化只允许做「同一 tick 内对同一不可变 `state` 的重复纯函数调用」的合并。一旦发现必须改语义才能快，停下、写阻塞项、问主理人。
4. **不许把自然层加进 `census`**：那会一次改掉 JOB-0008 / JOB-0014 / JOB-0017 三份已绑定证据。

### 4.1 契约现场发现（写下契约时已确认，属证据而非假设）

`tools/dev/worldctl/src/census.rs:492` 的 `registry(trade, movement)` **手写** 15 个系统再按 flag push `MovementSystem`/`TradeSystem`，**从不包含** `NatureWorldSystem`(18) / `NatureLifeSystem`(19)。运行时探针输出：

```
trade=true movement=true len=17 ids=[5, 3, 15, 2, 4, 7, 8, 9, 10, 11, 12, 13, 14, 17, 1, 6, 16]
nature_world(18) present: false   nature_life(19) present: false
trade=true movement=false len=16（同集合去掉 3）
trade=false movement=false len=15（再去掉 17）
```

因此**自然层在 `census` 里一次都没有运行过**，17→19 的系统变更对该命令的耗时可证不可观察。契约据此把「缺陷 A = 自然层回归」列为待证伪假设，而不是前提。

## 5. 验收门禁

| # | 门禁 | 命令 |
| --- | --- | --- |
| 1 | 编译 | `cargo check -p world-sim --all-targets` |
| 2 | 测试 | `cargo test -p world-sim --all-targets`（基线 **436 passed**） |
| 3 | clippy | `cargo clippy -p world-sim --all-targets --all-features -- -D warnings` |
| 4 | fmt | `cargo fmt -p world-sim -- --check` |
| 5 | 边界 | `cargo run -q -p boundary-check -- --rules docs/dependency-rules.json` ⇒ `violations=0` |
| 6 | 行为 | §4 的四个 `state_hash` + 两条已绑定基线逐位相同 |
| 7 | 变异 | ≥3 条变异实跑出红灯（含一条「改语义换速度」），附原始失败文本 |

## 6. 交付物

1. 修前/修后基线表（同一机器、同一命令；`--ticks 50` 四臂 + `--ticks 200` 全开），含 `state_hash` 相等证明。
2. 热点归因：函数名、每 tick 调用次数、单次成本，附测量方法。
3. 最小语义不变修复，每处一句话理由。
4. 门禁原始结论行。
5. ≥3 条变异与原始失败文本。
6. 未解决问题清单（诚实）。
7. 收尾：删 `D:\WorldCreation\.tmp\target-perf` 等私有构建目录与全部临时探针，记录被改文件 SHA-256。