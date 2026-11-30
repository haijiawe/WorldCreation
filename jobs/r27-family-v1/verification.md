# R27 家庭 v1 验收（2026-11-29）

## 1. 结论

**状态：passed（R27 范围）**。提交：`a5b3bbc5011b03ac84957f19a816929a3dbdadbf`（2026-11-29）。`CAP-120`、`CAP-121`、`S6-E7` 仍为 **D2**，`S7-E7` 仍 D1；本批没有把任何格升到 D3。

本批把 R26 的 `Household` 实体推进到基础家庭：

- `Society` 末尾追加 `marriages` 与 `guardians`，`SchemaVersion` 28→29，`world-store` 只支持 29，28 及更旧在容器头拒绝。
- 新增 `FamilySystem`（id **53**，`ResolveDomains`，日频 24 tick，只读写 `Society`，`parallel_safe=false`），注册表从 49 个系统变为 **50** 个。
- `Marriage{id, first, second, started_tick, ended_tick}`；`ended_tick=None` 才是有效婚姻。婚配窗口是成年人、异性、无有效配偶、非父母子女/同父同母兄弟姐妹、年龄差 ≤10 岁；每个日界每户最多 16 段，按地点、年龄、id 稳定贪心配对，不用 RNG。
- `Mutation::AddMarriage` / `EndMarriage` / `SetGuardian` 的 ordinal 分别为 **58 / 57 / 59**；applier 校验双方在世、有出生台账、异性、`first < second`、婚姻号未占用、双方无有效配偶；`EndMarriage` 只接受仍有效婚姻；`SetGuardian Some` 必须同户、成年、在世、非本人。
- `AgingSystem` 在死亡收口后结束死者有效婚姻；`needs`/`war`/`exploration` 等直接杀死的配偶由下一日界 `FamilySystem` 兜底，避免有效婚姻长期挂死者。
- 孤儿（父母双方都不在世）优先由同户最年长成年在世成员监护；没有候选人时保持无监护人。
- 遗产不再按同地点活人平分，改为 `family::heirs` 第一非空层独占：有效配偶 → 子女 → 同户存活成员 → 同地点存活者 → 国库；未成年继承人的份额若监护人在世且不是同 tick 死者，记到监护人钱包，否则记给本人。
- `PopulationSystem` 先选母亲，再 `choose_father`；母亲有有效配偶且配偶仍在 `fathers` 集合时优先配偶，否则退回 `fathers[(day_index+slot)%len]`，不新增 RNG 抽取。

证据包：`jobs/r27-family-v1/contract.md`、`design.md`、本文件、`gates.txt` 与同目录原始输出。

## 2. 已实测

### 2.1 定向与全量

| 检查 | 结果 |
|---|---|
| `cargo test -p world-sim family` | 8 passed，0 failed |
| `cargo test -p world-sim aging` | 40 passed，0 failed |
| `cargo test -p app-api materialise` | 22 passed，0 failed |
| `cargo test -p world-sim --test registry_validation` | 10 passed，0 failed；冲突集 927→964 |
| `cargo test -p world-store --lib` | 100 passed，0 failed |
| `cargo test -p worldctl --lib` | 44 passed，0 failed |
| 全量 Rust | **201 段 / 3,914 passed / 0 failed / 9 ignored / 1 filtered** |

全量命令：

```text
cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2
```

R26 为 201 段 / 3,905 passed；R27 新增 9 条通过用例。`mcp-client` 的 1 条宿主环境白名单用例仍被跳过，不是 R27 代码回归。

### 2.2 真实 28 人世界（seed 1，realistic_earth）

- 初始：`fe7df2888e5998a9028954c895d934f979fab122544e499c8c5ce18a1c1b2e4a`，28 being / 14 户。
- 一年 8,760 tick：**25.43 秒**，`201b1313b9f35d953e092e540c29b7f07dfdbfae17034939931e6837c63cc1e4`，28 alive / 28 being / 14 location。
- 家庭审计：1 段有效婚姻、0 段已结束、3 个孤儿（3 个都有监护人）、14 户；总货币 **28,000 文**（钱包 26,242 + 国库 1,758），与 28×1,000 文开局一致。
- `replay --to 8760`：`ticks_compared=8760`、`first_divergence=null`，`saves_verified[0].state_hash` 与 one-shot 相同。

### 2.3 真实 1000 人世界（seed 20261129，realistic_earth）

- 初始：`9a902d111f19115f62971604204963d2351b2bf7d3b0f6619b52650cfe16ecdc`，1,000 being / 462 户。
- 1,000 tick：**8.00 秒**，`4a7bec7cff9d3bed354221b4d008568e5d6f14d4c3b6ee89a03742bdac2af16d`，1,001 being / 986 alive / 462 户。
- 家庭审计：247 段有效婚姻、0 段已结束、202 个孤儿（163 个有监护人）、462 户；总货币 **1,000,000 文**（钱包 997,345 + 国库 2,655），与 1,000×1,000 文开局一致。
- `replay --to 1000`：`ticks_compared=1000`、`first_divergence=null`，`saves_verified[0].state_hash` 与 one-shot 相同。
- 本批 1,000 tick 内没有“已婚者死亡”，所以 `marriages_ended=0`；配偶死亡结束婚姻由 `family_system` 的 `family_system_ends_a_marriage_when_a_spouse_dies_outside_aging` 与 `aging_system` 的继承测试证明，不能据此说“丧偶收口没跑”。

审计方法：临时 `family_audit` bin 通过 `world_store::SqliteSaveSink` + `WorldSession::open` 读取保存世界，输出婚姻/监护/孤儿/户数/钱包/国库计数；原始 JSON 保存在 `family-audit-28.txt`、`family-audit-1000.txt`，该 bin 未入库（不作为产品入口）。

### 2.4 六臂人口基线

`just test-population` **170.7 秒** exit 0。census 夹具不经过 `materialise`，`Society.births` 为空，婚姻的出生台账前置校验使 `marriages` 也为空；所以 alive/births/deaths、逐地点死亡、逐市场 GRAIN 与运输四项逐位未变。六条 `state_hash` 因 schema 29、两张空家庭表与 `FamilySystem` 的 `SetLastRun` 换新：

| 臂 | alive / births / deaths | state_hash |
|---|---|---|
| trade_off | 746 / 0 / 254 | `f5bf3b13…` |
| trade_on | 988 / 0 / 12 | `f31a4a38…` |
| movement_on | 988 / 0 / 12 | `29c29195…` |
| world_live | 988 / 0 / 12 | `b00ca839…` |
| forage_only | 988 / 0 / 12 | `b55949…` |
| nature_live | 988 / 0 / 12 | `d2661a03…` |

重钉脚本 `repin-baseline.mjs` 幂等；基线原因与 `measured_from` 各只有一份 R27 记录。

### 2.5 静态门禁

| 命令 | 结果 |
|---|---|
| `cargo fmt --all --check` | exit 0 |
| `cargo clippy --all-targets --all-features --jobs 2 -- -D warnings` | exit 0 |
| `just check-generated` | exit 0 |
| `just check-boundaries` | 853 files / 0 violations |
| `just check-assets` | 15 JSON / 117,280 bytes / 0 violations |
| `kernel-vectors -- --check` | 50 vectors / 4,086 bytes / schema 29 |
| `just world-golden` | 234 vectors / 33 worlds |
| `just check-repo-map` | 159 行，与生成器字节一致 |
| grid audit | PASS 15 / FAIL 0；466 处文件:行存在；D3=0 |

## 3. 推断与未验证

- **推断**：28 人一年只有 1 段婚姻，是成年、异性、同地点、非近亲、年龄差 ≤10 岁与地点内仅 2 人的共同结果；不是“婚姻系统只跑了一次”。1000 人 247 段婚姻也受同地点与年龄结构约束。
- **推断**：1000 人 1,000 tick 内 0 段婚姻结束，是因为 15 名死者里没有有效婚姻当事人；不是 `EndMarriage` 未接线。单测已覆盖配偶死亡与继承顺序。
- **未验证**：多年（5–10 年）真实世界回放；本批只跑 28 人 1 年和 1000 人 1,000 tick。
- **未验证**：离婚、再婚、收养、遗嘱、遗产税、户主/住址、迁出/分家/合并；这些没有代码路径，不能声称“家庭法完成”。
- **未验证**：真实婚姻法/继承法参照。婚配窗口、16 段上限、`heirs` 第一非空层独占都是作者规则（SEEDED），不是中国/瑞士法律校准。
- **未验证**：`FamilySystem` 的 16 段/户/日上限是性能与稳定性的设计参数，没有做过“调大/调小”的敏感性扫描。
- **未验证**：1000 人里 202 个孤儿只有 163 个有监护人；39 个无同户成年候选人，这是规则允许的显式空缺，不是数据丢失。

## 4. 偏差与风险

- `FamilySystem` 契约最初写 id 52，因 SEIR 已占 52，最终为 **53**；contract/design 已同步。
- 契约原写“婚姻/离婚/丧偶”，本批只做婚姻与丧偶收口，**没有离婚**；验收按实际范围记录，不把未做写成已做。
- 继承原合同只写“顺序”，实现选择“第一非空层独占”而不是多层共享；`a_spouse_inherits_before_the_children` 固定该语义。若后续要改成配偶+子女共享，属于新规则，不应偷偷改。
- `census` 仍无出生台账，所以六臂里婚姻为空；这是夹具边界，不是真实世界婚姻为空。
- `MAX_HOUSEHOLD_ID` 仍是 R22 遗留的“只有定义无调用”，本批未处理。

## 5. 回滚

- 代码回滚：删除 `family.rs`、`family_system.rs`，撤回 `Society.marriages`/`guardians`、三个 mutation、applier 分支、Aging 遗产/婚姻改动、Population 配偶优先与注册表条目；`SchemaVersion` 回 28 需要同时回滚快照与 kernel/golden 信封。
- 数据回滚：R27 之前的 schema 28 快照不可由 R27 读取；本批未提供迁移器，回滚后只能用 R26 构建读 R26 快照。
- 证据回滚：`jobs/r27-family-v1/` 与基线重钉可整体删除；`tests/population/baseline.json` 的 R27 段可用 git 恢复。

## 6. 证据索引

- `contract.md`、`design.md`：范围、状态布局、规则与回滚。
- `test-all.txt`：201 段 / 3,914 passed。
- `test-family.txt`、`test-aging.txt`、`test-app-api.txt`、`test-registry.txt`、`test-world-store.txt`、`test-worldctl.txt`、`test-perf.txt`、`test-perf-harness.txt`：定向结果。
- `new-28.txt`、`tick-28-year1.txt`、`info-28-year1.txt`、`being-list-28.txt`、`replay-28-year1.txt`、`family-audit-28.txt`：28 人证据。
- `new-1000.txt`、`tick-1000.txt`、`info-1000-1000ticks.txt`、`replay-1000.txt`、`family-audit-1000.txt`：1000 人证据。
- `test-population.txt`、`repin-baseline.mjs`：六臂重钉。
- `gates.txt`：静态门禁清单。
- `conflicts.txt`、`replace-conflicts.mjs`：注册表冲突集 927→964 的生成与替换记录（临时生成器未入库）。
