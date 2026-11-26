# r5a-parameter-pack-and-causality 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | partial（四件事全部落地并实测；缺环与断环如实记在 §7，不当作已完成） |

## 1. 结果

- 状态：已完成本批契约范围内的四件事
- 完成时间：2026-11-27
- 对应 contract：`jobs/r5a-parameter-pack-and-causality/contract.md`
- 结论：参数包第五项（校准数据摘要）已随快照冻结并进 `SchemaVersion` 23；`caused_by` 在三类事件上接通、归档 v3 原样存回来；`worldctl explain` 能从真实世界打出一条带缺环标注的因果链，并在参数包不符时拒绝（退出码 1）。其余 90 余类事件仍是 `None`，`CausedBy::Command` 仍然断——两条都在输出里显式报出，没有写成“已实现”。

## 2. 变更清单

| 路径 | 变更 | 原因 |
| --- | --- | --- |
| `crates/world-hydro/src/calibration.rs` | 新增 `catalog_encoding()` / `encode_catalog()` / `push_text()` + 3 条测试 | 参数包的规范化字节串（不含哈希：本 crate 引不进 blake3） |
| `crates/world-hydro/CALIBRATION.md` | 新增 §6「校准数据版本（R5a）」 | 写清摘要的定义、什么变会变、为什么比手写修订号强 |
| `crates/world-sim/src/state.rs` | `WorldMeta` 末尾追加 `calibration_digest: [u8; 32]`；新增 `calibration_digest()`；新增 1 条测试 | `WorldMeta` 字段顺序即 wire 格式，只能追加 |
| `crates/world-domain/src/version.rs` | `SchemaVersion::CURRENT` 22 → 23 + 版本说明 | 布局改了就升版本，旧 payload 一律拒绝 |
| `crates/world-store/src/snapshot.rs` | `SUPPORTED_SCHEMA_VERSIONS` 22 → 23；重写旧版本拒绝测试；新增 `read_snapshot` 真实入口拒绝 22 的测试 | 与 `version.rs` 同批改；只改一处会造成「门禁全绿但快照错位」 |
| `crates/world-store/src/archive.rs` | `ArchivedEvent.identity` 追加 `caused_by`；`FORMAT_VERSION` 2 → 3；编码/解码 + 3 个 tag + `push_id_text`/`read_id_text`；新增 v2 拒绝与 v3 round-trip 测试 | 归档丢掉因果边，历史搬到别处就只剩「发生过什么」 |
| `crates/world-sim/src/retention.rs` | `archived_record` 写入 `caused_by` | 归档记录唯一生产者（**越界，见 §6**） |
| `crates/world-sim/src/event.rs` | 新增 `latest_birth_at()` + `BIRTH_EVENT_KIND` | 两类事件的因果边要找「本地最近一条出生」 |
| `crates/world-sim/src/material.rs` | 新增 `material_event_with_cause()`，`material_event` 变为它的 None 简写 | 载具到站要带因果边 |
| `crates/world-sim/src/systems/needs_system.rs` | 饿死事件带 `CausedBy::Event(本地最近出生)` | 需求侧压力答得出「谁引起」 |
| `crates/world-sim/src/systems/farming_system.rs` | 收成事件带同一因果边 | 同上 |
| `crates/world-sim/src/systems/logistics_system.rs` | 到站事件带 `CausedBy::Event(同车最近出发)`；新增 `latest_departure_of()` | 唯一一条真正闭合的链 |
| `crates/world-sim/src/lib.rs` | 导出 `calibration_digest` | app-api 与 worldctl 都要读它 |
| `crates/app-api/src/materialise.rs` | 物化时写入 `calibration_digest`；重钉 `REALISTIC_EARTH_SEED_ONE_STATE_HASH` | 只有这里能决定新世界的参数包 |
| `crates/app-api/src/history.rs`、`crates/app-api/tests/projection.rs` | 两处 `ArchivedIdentity` 字面量补 `caused_by: None` | 结构体新增字段 |
| `tools/dev/worldctl/src/explain.rs`（新） | `explain` 的 5 条单测 + 全部逻辑 | 第七个子命令 |
| `tools/dev/worldctl/src/{cli,commands,lib}.rs` | 注册 `explain` 子命令、参数解析、dispatch | 同上 |
| `tools/dev/worldctl/tests/cli.rs` | 新增端到端 `explain` 测试；`--help` 覆盖新子命令 | 真实入口证据 |
| `tests/kernel-vectors/golden/kernel-vectors.txt` | `schema_version` 行 22 → 23 | 重钉 |
| `tests/population/baseline.json` | 六条 `state_hash` 重钉；`reason` 追加 R5a 段 | **`tolerance` 一个数未改** |

## 3. 实测证据

### 3.1 验收命令（仓库根，逐条退出码）

| 命令/入口 | 退出码 | 关键输出 |
| --- | --- | --- |
| `cargo check --workspace` | **0** | 无错误 |
| `cargo test -p world-sim` | **0** | 全绿（含新增 `校准摘要随参数包变化且默认值取当前构建`） |
| `cargo test -p world-store` | **0** | 含 `old_format_versions_are_refused_rather_than_guessed`、`caused_by_survives_the_v3_round_trip`、`a_written_schema_22_file_is_refused_by_the_public_reader` |
| `cargo test -p app-api` | **0** | 306 passed |
| `cargo test -p worldctl` | **0** | 40 lib + 14 cli 全绿 |
| `cargo test -p world-hydro` | **0** | 含 3 条新增编码测试 |
| `cargo run --quiet -p kernel-vectors -- --check` | **0** | `kernel-vectors: OK (4086 bytes, 50 vectors)` |
| `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | **0** | 无越界依赖 |
| `cargo fmt --all --check` | **0** | — |
| `cargo clippy --all-targets --all-features -- -D warnings` | **0** | — |
| `just test-population` | **0** | `test-population: 59.3 s wall, exit 0`；8 组测试全绿 |

### 3.2 第 1 条证据：「改一个校准常数后摘要确实变了」（前后两个摘要值）

实测来源：`cargo test -p world-sim --lib 校准摘要 -- --nocapture`

```text
EVIDENCE digest_current=51cd37f1ae7c0ff68660dafeae3dbcf2eed797cc1040880cc7c498d59789b56d
         digest_GRID_COLUMNS_+1=65360180c0722a63b456491994204acb49343edacc9420bc92ab158afd664eb8
test result: ok. 1 passed
```

测试做的正是「把 `CATALOG[0].value` 加一 → 重新编码 → 重新取 blake3」，摘要立刻不同。`crates/world-hydro` 的 `参数包编码对每一项改动都敏感` 还在更底层钉住了：取值、名字、单位、来源分类、出处文字、条目顺序各改一处，编码都不相同。

### 3.3 第 2 条证据：旧快照（schema 22）被拒绝

测试：`crates/world-store/src/snapshot.rs::tests::a_written_schema_22_file_is_refused_by_the_public_reader`（走 `read_snapshot` 真实入口，不是内部函数）

```text
错误变体：SnapshotError::VersionUnsupported
  field     = Field::SchemaVersion
  found     = 22
  supported = [23]
```

同文件 `the_schema_22_layout_is_refused_at_the_header` 把 `21` 与 `22` 两个旧版本一起钉住，并断言 `SUPPORTED_SCHEMA_VERSIONS == &[23]`。

### 3.4 第 3 条证据：归档 v2 被拒绝；v3 round-trip 通过

`crates/world-store/src/archive.rs::tests::old_format_versions_are_refused_rather_than_guessed`：

```text
format=1 → ArchiveError::UnsupportedFormat { found: 1, supported: 3 }
format=2 → ArchiveError::UnsupportedFormat { found: 2, supported: 3 }
FORMAT_VERSION == 3
```

`crates/world-store/src/archive.rs::tests::caused_by_survives_the_v3_round_trip` 与 `every_actor_and_place_shape_survives_a_round_trip` 证明 `None` / `Event` / `Command` / `Proposal` 四种因果边都能原样写回读出。

### 3.5 第 4 条证据：`worldctl explain` 的真实输出

世界：`worldctl new --seed 1 --archetype realistic_earth`，推到 1000 tick（614 活人、3,712 条事件、schema 23）。

**一条有真实因果边的链（收成 ← 出生 ← 缺环）**，`explain --event evt_2902`，退出码 0：

```json
{"chain":[
  {"actor":"System(SystemId(47))","event_id":"evt_2902","kind":"material.field_harvested","link":"evidence","place":"AJAAAAAAAAAAAAAAAAAAAAAAAF","reason":"该环在叙事日志里有事实","sequence":2902,"subject":"ANAAAAAAAAAAAAAAAAAAAAAAAD","tick":"336"},
  {"actor":"System(SystemId(11))","event_id":"evt_2842","kind":"being.born","link":"evidence","place":"AJAAAAAAAAAAAAAAAAAAAAAAAF","reason":"该环在叙事日志里有事实","sequence":2842,"subject":"AJAAAAAAAAAAAAAAAAAAAAAAAF","tick":"336"},
  {"event_id":"-","link":"missing","reason":"该环无因果边：本批只给出生压力、收成、载具到站三类补了边，其余保持 None"}],
 "depth":6,"kind":"explain",
 "parameter_pack":{"calibration_digest":"51cd37f1ae7c0ff68660dafeae3dbcf2eed797cc1040880cc7c498d59789b56d","calibration_digest_current":"51cd37f1ae7c0ff68660dafeae3dbcf2eed797cc1040880cc7c498d59789b56d","content_hash":"e8df3e69424eff84b7c3aed62bceba5fbfb6d85911f77eb5a5f8b33f703a9fe3","content_origin":0,"dataset_version":1,"generator_version":3,"world_seed":"1"},
 "target":{"event_id":"evt_2902","kind":"material.field_harvested","tick":"336"},
 "withdrawal_cap":{"decision":"OPEN-34","link":"open","reason":"取水上限判给 R6（OPEN-34）：本批不发明数值，也不假装这一环已经有答案"},
 "world_id":"27cf85ce584fa1c53d37896c7c2b773b"}
```

三件事在这一行里同时可见：**有证据的两环**（`evidence`，带 kind/tick/actor/subject/place）、**缺环显式报缺**（`missing`，写明「本批只给三类补了边」）、**取水上限报未决**（`open` + `OPEN-34`，没有编造任何数值）。

**参数包不符时的拒绝**（端到端测试 `explain_reports_a_chain_and_refuses_a_different_parameter_pack` 把快照里记的摘要改一位再存回，然后跑真实 CLI），退出码 **1**、stdout 为空：

```text
EVIDENCE explain_refusal=worldctl: 参数包不符：这个世界记的校准摘要 aecd37f1ae7c0ff68660dafeae3dbcf2eed797cc1040880cc7c498d59789b56d
  与当前构建的 51cd37f1ae7c0ff68660dafeae3dbcf2eed797cc1040880cc7c498d59789b56d 不同，
  换过校准参数的世界不能拿当前常数解释，本命令拒绝给出结论（docs/14:237）
```

另实测：`explain --event evt_404`（不存在的目标）退出码 **2**；`explain` 不带 `--tick`/`--event` 退出码 **2**。

### 3.5b 复核方（lead）补的实测：「真的改一个校准常数 → 重新构建 → 旧世界被拒」

本文件 §7「推断」第一条原本写着：只实测了「人为改一位摘要 → 拒绝」，**没有实测真的改常数**。这条由 lead 独立做掉了，现在是实测：

```text
1. 用当前构建建世界（seed 3、realistic_earth），推到 50 tick
   → state_hash 4bd9a6f5…，schema_version 23

2. 把 crates/world-hydro/src/calibration.rs 的
   pub const ET_BASE_UM: i64 = 2_000;  →  2_001
   重新编译

3. 用改过常数的构建读那个旧世界并跑 explain
   → 退出码 1
   → worldctl: 参数包不符：这个世界记的校准摘要 51cd37f1… 与当前构建的 65ccfc04… 不同，
      换过校准参数的世界不能拿当前常数解释，本命令拒绝给出结论（docs/14:237）

4. 把常数改回 2_000，重新编译
   → explain 恢复正常（退出码 0，parameter_pack 两个摘要重新相等为 51cd37f1…）
   → worldctl info 仍能读出 tick 50、event_count 473
```

**这条把 §7 的推断变成了实测**：参数包摘要不是装饰，改一个常数就会让旧世界真的读不了。第 4 步同样重要——把常数改回去，旧世界又读得了，说明拒绝的依据是摘要相等而不是别的东西。

（主实验世界留在 `.tmp/digest-exp`，未提交。）

---

### 3.6 第 5 条证据：`CausedBy::Command` 能不能解析到持久化记录

**不能。仍然断。** 实测依据：

- 全仓 `CommandEnvelope`（`envelope.rs:479`）的引用只在 `world-domain` 自己的定义与测试里，`world-sim` 一次都没有消费过它（`grep CommandEnvelope crates/world-sim` 为空）；
- `docs/dependency-rules.json` 登记的 `input_segments` 表没有任何生产者，`crates/world-store` 里也搜不到 `InputSegment`；
- 因此 `explain` 遇到 `CausedBy::Command` 时输出 `"link":"broken"` 加一句「本仓没有 command 输入日志落盘：追过去追不到持久化记录」，单测 `a_command_cause_is_reported_as_broken` 钉住这一点。

本批**没有**补 command 日志：目前没有任何路径把 command 喂进 tick，补一张永远没人写的表只是又一个假门禁。

### 3.7 第 6 条证据：`just test-population` 真实退出码

```text
test-population: 59.3 s wall, exit 0
```

六组读数的重钉明细见 §5。`tolerance` 块的每个数值一字未改。

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
| --- | --- | --- |
| 参数包随快照冻结（docs/14:231-237 第 5 项） | 通过 | `WorldMeta.calibration_digest` + §3.2 前后摘要 |
| 参数包变更会让回放拒绝（docs/14:237） | 通过 | §3.5 拒绝样例（退出码 1） |
| 缺环显式报缺（docs/14:236） | 通过 | §3.5 `"link":"missing"` 环 |
| 事件因果反查（三类事件） | 通过 | needs / farming / logistics 三处 + §3.5 真实链 |
| 归档兼容（不迁移、旧字节拒绝） | 通过 | §3.4 |
| 取水上限不得由本批发明（AGENTS.md §2） | 通过 | §3.5 `"link":"open"` + `OPEN-34` |

## 5. 确定性和恢复

- **Golden/hash**：`kernel-vectors.txt` 只变了 `schema_version` 两行（22 → 23），`--check` 通过。
- **人口基线**：六组 `state_hash` 全部重钉，**读数逐位未变**——

  | arm | alive/births/deaths（新=旧） | 旧哈希 → 新哈希 |
  | --- | --- | --- |
  | trade_off | 719 / 24 / 305 | `ef1697d0…` → `d38534a3…` |
  | trade_on | 923 / 65 / 142 | `8671e528…` → `63ce80c2…` |
  | movement_on | 931 / 65 / 134 | `1930716f…` → `9b4d7eea…` |
  | world_live | 1005 / 18 / 13 | `e13cd1d4…` → `35876a19…` |
  | forage_only | 1005 / 36 / 31 | `441e8de6…` → `169eb142…` |
  | nature_live | 954 / 65 / 111 | `a091938a…` → `bbdeef6b…` |

  为什么哈希全换而计数不动：变的是快照字节（`WorldMeta` 多了 32 字节摘要）与编年日志里的新字段，不是任何人的一顿饭。`tolerance` 一个数未改，只在 `reason` 里追加了本批说明。
- **回放**：`cargo test -p worldctl`（含端到端 replay 生命周期）与 `just test-population` 均通过。
- **存档 round-trip**：归档 v3 的四种因果边形状 round-trip 通过；快照 schema 23 读写一致（`app-api` 306 项含导入导出全过）。
- **未覆盖的边界**：见 §7。

## 6. 偏差

### 6.1 文件数超限（必须记账）

派工单给的**文件数上限是 18，实际改了 23 个源文件**（另有 2 个 job 文档）。超限原因是四件事一起做：单是 `caused_by` 贯通就要改 4 个系统 + 3 个基础模块，归档 v3 又要改 4 个 crate 的 6 个文件。**没有删减任何一件来凑数**，超出的部分逐条列在下面，供复核判断是否接受。

（按契约表格，清单口径为「非 job 文档的源文件」；`tools/dev/worldctl/src/**` 算多个文件。）

### 6.2 越出 Owned paths（逐条说明，共 7 处）

| 文件 | 为什么非改不可 | 改动规模 |
| --- | --- | --- |
| `crates/world-sim/src/retention.rs` | **归档记录的唯一生产者**（`archived_record`）。归档 v3 要记录 `caused_by`，只有这里能写；不改就交付不了第 3 件事 | 一行字段赋值 |
| `crates/world-sim/src/event.rs` | 「本地最近一条出生」的查找要一个能同时被 `applier` 与 `systems` 依赖的位置；放进 `systems/` 会与 `needs_system`/`farming_system` 形成同级互引 | 新增 1 个函数 + 1 个常量 |
| `crates/world-sim/src/material.rs` | 载具到站要走 `material_event`，而它不接受因果边；加一个 `_with_cause` 变体，原函数变为它的 `None` 简写（40 余个既有调用点一个没动） | 新增 1 个函数，原函数 1 行 |
| `crates/world-sim/src/lib.rs` | 导出 `calibration_digest`；不导出的话 `app-api` 与 `worldctl` 只能各自重算一遍摘要，那等于两份定义 | 1 行 |
| `crates/app-api/src/history.rs` | `ArchivedIdentity` 新增字段，该处字面量必须补 | 1 行 |
| `crates/app-api/tests/projection.rs` | 同上，测试夹具字面量 | 1 行 |
| `tools/dev/worldctl/tests/cli.rs` | `--help` 的子命令清单要多一个 `explain`；并加一条端到端证据（含参数包不符时退出 1） | 1 行 + 1 条测试 |

### 6.3 明确的未越界

禁止清单逐条核对**全部未动**：`crates/world-gen/**`、`crates/world-hydro/src/basin.rs` 及其它算法文件、`crates/world-sim/src/systems/hydrology_system.rs`、`tests/world-golden/**`、`docs/dependency-rules.json`、`justfile`。未新增任何 crate 依赖：`world-hydro` 仍然只依赖 `world-domain`（摘要的哈希因此落在 `world-sim` 侧，见 contract §5.1）。`tests/population/baseline.json` 的 `tolerance` 块一个数未改。

## 7. 未验证与风险

### 未验证 / 明确未做

1. **90 余类事件仍然没有因果边**。本批只补了 `being.died`（饿死）、`material.field_harvested`、`material.vehicle.arrived` 三类，其余保持 `None`，`explain` 一律报 `missing`。这不是遗漏而是本批的选点（contract §5.2）：只给能真实回答「谁引起」的那几类补，其余不猜。
2. **`CausedBy::Command` 仍然断**（§3.6）。补 command 输入日志需要先有一个真正的命令入口，本仓目前没有。
3. **载具到站跨 tick 的那一段仍然接不上**：`latest_departure_of` 只扫本 tick 早先提交的事件，出发往往发生在更早的 tick 里。这段要等 R5 后半接归档追查。注意这一点已在代码注释里写明，`explain` 对这种情况报 `missing` 而不是假装的 `evidence`。
4. **`explain` 不查归档**：目标事件如果已经搬进 `narrative-archive.bin`，`explain` 报用法错误并提示「这段历史已归档到 seq N，归档页的因果追查是 R5 后半」。这是有意的边界，不是缺陷——但确实是一处缺口。
5. **没有在 1,000 活人规模上验证 explain 的性能**：实测世界是 244→614 人、3,712 条事件，`explain` 单次是全量线性扫描。事件到十万级时这条路径需要索引，本批没有测。

### 推断（不是实测）

- ~~「`calibration_digest` 让旧世界在换过校准参数后必然被拒绝」是本批的推断~~ —— **已由复核方升级为实测，见 §3.5b**：真把 `ET_BASE_UM` 从 `2_000` 改成 `2_001` 重新构建，旧世界被 `${'`'}explain` 以退出码 1 拒绝；改回 `2_000` 后又能读。这条不再是推断。的完整端到端流程（那需要构建两个不同的二进制）。前半段（改常数 → 摘要变）已由 §3.2 实测。
- 六组人口读数的「逐位未变」是实测（同一台机器、同一次运行），但跨机器/跨 Rust 版本的可复现性未重新验证；这与历次重钉的口径一致。

### 剩余风险

- `SchemaVersion` 23 让所有现存快照失效。这是有意的（与 R4、以及此前十三次升版同规矩），但意味着任何没有在本次重钉的开发存档都必须重新生成。
- 归档 `FORMAT_VERSION` 3 同理：`.tmp/` 下的旧归档不可读，会以 `UnsupportedFormat` 失败，需要重新跑世界。
- **R6 还要再升一次 `SchemaVersion`（23 → 24）**，因为供水网要往 `WorldState` 里加段。本次记账在此，避免 R6 忘记这不是重复劳动。

## 8. 安全与性能

- 权限/工具/路径：未引入网络、模型调用或新的文件写入位置；`explain` 只读状态。
- 敏感数据：无。
- 性能：本批没有性能目标。`catalog_encoding()` 是 18 条常量的一次性拼接（几百字节），每次取摘要的代价可忽略；`explain` 在 3,712 条事件上是毫秒级，未做大规模测量（见 §7.5）。

## 9. 关闭

- 是否允许后续 job 依赖本结果：**yes**（带 §7 的已知缺口）
- 标记 completed 的依据：四件事全部落地；十条验收命令与 `just test-population` 全部实测退出码 0；`verification.md` 已按要求分离实测/推断/未验证/偏差/风险。
- 回滚点：`SchemaVersion` 回到 22、归档回到 v2、删除 `WorldMeta.calibration_digest`、移除 `explain` 子命令；旧存档与旧代码一并保留。
- 需要重新评估的未决事项：**OPEN-34（取水上限）归 R6**；command 输入日志是否要做，需要在 R6 或更早的产品决策里定。
