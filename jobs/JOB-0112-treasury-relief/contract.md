# JOB-0112 契约：国库的钱要花出去

## 1. 身份

- 工单：JOB-0112（经济层收口第二步，排在 JOB-0108「钱的闭环」、JOB-0111「代际转账」之后）。
- 触发：`docs/11` §19.2 记着「没有货币回收口，钱只会往国库沉」。国库只收不支，等于给货币总量装了一个单向阀：总量守恒，但活人手里的钱一天比一天少。
- 回滚点：JOB-0111 的绑定提交 `e2f90839513b2b284c2e6542942a02611d269a1e`。

## 2. 目标

- **A 国库要花钱。** 每天（二十四个 tick）把国库的一部分发给「饿着又没钱」的人，钱从国库进钱包。
- **B 花得起才花。** 一天花掉的总额不超过国库的两成（向下取整）；国库不足时这一天不花钱，绝不透支。
- **C 只救真饿又真穷的人。** 饿度低于 [`RELIEF_HUNGER_BP`] 的不发；钱包不低于 [`RELIEF_PURSE_FLOOR`] 的不发；死人不发。
- **D 一分钱不新印。** 发出去的是转账；`tests/population/tests/money.rs` 的「总量增长为 0」必须继续成立。
- **E 确定性。** 发放顺序按 `EntityId` 升序（`society.beings` 本身是 `BTreeMap`），同一状态必得同一结果。

## 3. 范围与所有权

**Owned**

- 新建 `crates/world-sim/src/systems/relief_system.rs`。
- `crates/world-sim/src/systems/mod.rs`（注册、`ALL_META` 46→47、注册表测试 46→47）。
- `crates/world-sim/tests/registry_validation.rs`（冲突集 735→767）。
- `tools/dev/worldctl/src/census.rs`（`core.len()` 26→27、`+30`→`+31`、清单加 50）。
- `tests/population/tests/coverage.rs`（`CORE` 24→25，加 50）。
- `tests/population/baseline.json`（六组重钉与原因）。
- 文档：本目录、`docs/03`、`docs/06`、`docs/11`、`docs/12`、`README.md`。

**Forbidden**

- 不升 `SchemaVersion`（仍 17）、不加 `Mutation` 变体、不动 `crates/app-api/**`、`apps/studio/**`、`packages/contracts/**`、`assets/content/**`。
- 不做「政府采购实物」「发粮票」「价格补贴」这三条更复杂的出口，只在文档里记下。

## 4. 输入与约束

1. 只读 `society.beings`、`economy.purses`、`polity.treasury`。
2. 一天一次，`RUN_EVERY_TICKS = 24`，`Stage::ResolveDomains`。
3. 一个人一天最多领 [`RELIEF_GRANT`] 文；一 tick 一个人只写一条 `SetBeingPurse`。
4. 国库一 tick 只写一条 `AddPolityTreasury { delta: -总额 }`；总额为 0 时不写。
5. 顺序：先按 `EntityId` 升序遍历；预算用完就停，不做「人人有份」的均分。
6. 钱不能透支：预算先算好，发放时逐笔扣，不会发出比预算多的钱。

## 5. 行为提取

| 场景 | 期望 |
| --- | --- |
| 国库 1,000 文、一人饿度 7,000、钱包 0 | 给他 20 文，国库减 20 |
| 同一个人钱包已有 30 文 | 不发 |
| 同一个人饿度 1,000 | 不发 |
| 国库 0 | 不发 |
| 国库 100 文、两个饿穷人 | 预算 20 文，只发第一个（id 小） |
| 死人饿度 9,000、钱包 0 | 不发 |

## 6. 验收命令

- `cargo test -p world-sim --lib relief`（6 条）
- `cargo test -p world-sim --test registry_validation`（冲突集 767）
- `cargo test -p worldctl --lib`（census 27）
- `cargo test --manifest-path tests/population/Cargo.toml --test coverage`（CORE 25）
- `cargo test --manifest-path tests/population/Cargo.toml --test money`（总量增长为 0）
- `cargo test --manifest-path tests/population/Cargo.toml --test baseline`（六组带宽）
- `just verify`、`just test-population`、`just test-replay`、`just test-e2e-rebuild`

## 7. 交付物

- `relief_system`（含 6 条单测）与注册。
- 冲突集 735 → 767；census 26 → 27；coverage 24 → 25。
- 六组 baseline 重钉与原因（救济会改变「谁买得起饭」，可能改变存活数）。
- 文档五处 + README。

## 8. 风险与回滚

- 风险一：救济让本该饿死的人活下来，六组存活数可能上升。这不是「变好」，只是「钱终于能买到饭」；必须在 baseline 的 reason 里写清因果。
- 风险二：国库被抽干后维护与工程没钱可花（现在维护还不花钱），短期无影响。
- 风险三：阈值 6,000 与 30 文都是标定值，不是现实数据。
- 回滚：`git revert` 本单实现提交；冲突集与 baseline 同时回退。
