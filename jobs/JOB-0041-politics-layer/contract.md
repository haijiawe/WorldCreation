# JOB-0041 契约：政治层（官僚 / 外交 / 王朝）

- 状态：`completed`（**本批施工已完成**）—— 能力判定为 **partial**，二者不是同一句话：
  施工状态看「契约里的 owned paths、命令、变异是否都做完」，能力判定看 `docs/06` §1.1 的 CAP 现状列。
  本批施工：三条系统落地、52 条测试、9 条变异、两处真缺陷修复；能力：CAP-065/066/067 仍判「部分」（缺口见 verification §7）。
- 施工单元：主理人（`lead`）直接施工——本批 subagent 在数秒内失败且零写入，已不再派发
- 回滚点：`efb6362`（开工前最后一个绿点）
- 是否可与其他 job 并行：**no**（改动 `crates/world-sim/src/systems/mod.rs` 与
  `crates/world-sim/tests/registry_validation.rs` 这两处全仓共享的注册表断言）

## 覆盖的能力

| CAP | 名称 | 旧工程来源 | 本次落地 |
|---|---|---|---|
| CAP-065 | 官僚、考试、任免、派系 | `politics/BureaucracyEngine.ts` | `crates/world-sim/src/politics/bureaucracy.rs` + `systems/bureaucracy_system.rs`（id 28） |
| CAP-066 | 外交、使节、联姻、条约 | `politics/DiplomacyEngine.ts` | `crates/world-sim/src/politics/diplomacy.rs` + `systems/diplomacy_system.rs`（id 29） |
| CAP-067 | 王朝周期、内战、政体变化 | `politics/{DynastyCycle,dynastyCycle}.ts` | `crates/world-sim/src/politics/dynasty.rs` + `systems/dynasty_system.rs`（id 30） |

## Owned paths

- `crates/world-sim/src/politics/mod.rs`
- `crates/world-sim/src/politics/bureaucracy.rs`
- `crates/world-sim/src/politics/diplomacy.rs`
- `crates/world-sim/src/politics/dynasty.rs`
- `crates/world-sim/src/systems/bureaucracy_system.rs`
- `crates/world-sim/src/systems/diplomacy_system.rs`
- `crates/world-sim/src/systems/dynasty_system.rs`
- `crates/world-sim/src/lib.rs`（一行 `pub mod politics;`）
- `crates/world-sim/src/systems/mod.rs`（注册三处：`pub mod` / `pub use` / `ALL_META` / `default_registry`）
- `crates/world-sim/tests/registry_validation.rs`（系统数与冲突集真值）
- `jobs/JOB-0041-politics-layer/**`

## Forbidden paths

- `crates/world-domain/**`（`Polity` 加字段就会升 `SchemaVersion`，本 job 明令禁止）
- `crates/world-store/**`、`crates/app-api/**`、`apps/**`、`packages/**`
- `docs/**`（主理人收尾时统一改）
- `tests/population/**`（四臂基线逐字节锁定，不许因新系统而变动）

## 共享契约变更

- `SchemaVersion`：**不变，仍 5**。政治层的全部状态都是 `Narrative` 事实日志，账本由事实折叠。
- `ALL_META`：27 → **30**（三项按 `(stage, id)` 插在 `sports`(27) 之后、`calendar` 之前）。
- 冲突集：213 → **288**（由临时 dump 测试生成真值后整表重写，dump 已删除）。
- `registry.len()`：27 → 30；`census` 的 15 个核心系统**没有**加入政治层（见风险）。

## 不可违反的不变量

1. 三个系统都只写 `StateLens::Narrative`：`META.writes == &[StateLens::Narrative]`，`parallel_safe: false`。
2. 三个系统都在 `Stage::ResolveDomains`、`Cadence::EVERY_TICK`，并且**必须**先过
   `crate::tick::is_first_tick_of_day`（按年 / 按季 / 按月概率只在日首掷一次）。
3. `days_per_year == 0`（没有日历）时三个系统都直接返回 `Ok(())`。
4. 每一 tick 至多**一笔** `Mutation::AddPolityTreasury`（贪腐罚款的净额），不得分多笔。
5. 每条事实的 `subject` 必须是 `WorldState::has_entity` 认得的实体——因此世界级政治事实一律挂
   **最低编号 region**，不得挂 faction 或 being。
6. 随机只能通过 `cx.rng.stream(entity, Purpose::Faction | Purpose::Conflict)`，不得读时钟或环境。
7. 三个模块都在 `io_free: true` 的 `world-sim` 里：零 IO、零 `unsafe`、零外部依赖。

## 验收命令

```
cargo test -p world-sim --all-targets --no-fail-fast
cargo clippy -p world-sim --all-targets --all-features -- -D warnings
cargo fmt -p world-sim -- --check
cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json
cargo run -q -p kernel-vectors -- --check
cargo run -q -p world-golden -- --check
cargo test --workspace --all-targets --no-fail-fast
```
