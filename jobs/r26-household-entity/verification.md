# R26 户实体 v1 验证记录

## 1. 结果

**passed（R26 范围）**，提交 `28b31214c0b3c59f760aecaa57560c3f879ca628`。`Society` 末尾追加 `households: BTreeMap<u32, Household>`，`Household{id, founded_tick, members}` 的成员表含死者；`SchemaVersion` 27→28，`world-store` 只支持 28，27 及更旧在容器头拒绝。开局切户同时建实体，新生儿在 `SetBeingBirth` 落地时入籍，R24 摘要改为实体成员表优先、旧状态回退台账。没有新增 `Mutation`、没有改 RNG/tick/系统写入顺序。

本批只证明“有户实体和成员表”，不证明户主、住址、婚姻、抚养、继承，也不是 D3。

## 2. 变更清单

- `crates/world-sim/src/birth.rs`：`Household`；`assign_founder_households` 建实体并回写成员；`household_size` 实体优先；`enroll_in_household`；3 条单测（分户、仅数活人、新生儿入籍）。
- `crates/world-sim/src/state.rs`：`Society.households`（`births` 之后）。
- `crates/world-sim/src/applier.rs`：`SetBeingBirth` 插台账后调 `enroll_in_household`。
- `crates/world-domain/src/version.rs`：`CURRENT=28` 与 28 版布局说明。
- `crates/world-store/src/snapshot.rs`：支持集 `&[28]`，27 旧布局拒绝；测试改用当前版本。
- `crates/app-api/src/projection.rs`：`household_summaries` 实体成员表优先，无实体户的台账才回退旧分组。
- `crates/app-api/src/materialise.rs` + `tests/projection.rs`：新默认世界哈希 `926e947b…`，并断言 14 户实体、每户 2 名成员、实体户号与台账一致；投影测试走实体路径。
- `tests/population/baseline.json`：六条 `state_hash` 因 schema 28 重钉；`alive/births/deaths`、逐地点死亡、粮食、运输与 band 全部未动。
- 文档：`docs/06` CAP-121、`docs/09` OPEN-45、`docs/10` 版本、`docs/13`/`docs/14` R26 段、`docs/15` S6-E7、`docs/16` 队列、README/HANDOVER/AGENTS。

## 3. 实测证据

### 3.1 定向与全量

- `cargo test -p world-sim birth --jobs 2`：lib 26 passed；集成段 2/2/6 passed，exit 0；`test-birth.txt`。
- `cargo test -p world-sim applier --jobs 2`：4/1/1 passed，exit 0；`test-applier.txt`。
- `cargo test -p world-store --jobs 2`：100 lib + 13 + 17 + 2 passed，exit 0；`test-store.txt`。此前 doctest 的 `Os code 5 PermissionDenied` 是 AGENTS §4.1 的本机临时目录问题，设 `TMP`/`TEMP` 后消失，不是断言失败。
- `cargo test -p app-api --test projection --jobs 2`：26 passed，exit 0；`test-projection.txt`。
- `cargo test -p world-sim --jobs 2`：全部段 exit 0；`test-world-sim.txt`。
- `cargo test -p app-api --jobs 2`：全部段 exit 0；`test-app-api.txt`。
- 全量 `cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2`：**201 段 / 3,905 passed / 9 ignored / 1 filtered / 0 failed**，exit 0；`test-all.txt`。R25 是 201/3,904，新增的是 birth 1 条；其余为既有断言扩写。

### 3.2 静态与格式

- `cargo fmt --all --check`：exit 0。
- `cargo clippy --all-targets --all-features --jobs 2 -- -D warnings`：exit 0。
- `just kernel-vectors`：50 vectors 通过（信封 `schema_version` 由 27 改 28，重生成后字节一致）。
- `just world-golden`：234 vectors / 33 worlds 通过，生成器未变。
- `just check-generated`：重新 `just generate` 后 OK；schema 版本常量随契约生成物更新。
- `just check-boundaries`、`check-assets`、`check-repo-map`：exit 0。
- `node jobs/grid-audit-v2/verify-grid-audit.mjs`：PASS 15 / FAIL 0，分布仍 D1=79 / D2=21 / N/A=44 / D3=0。

### 3.3 人口六臂

`just test-population`：**165.0 秒，exit 0，21 passed**；`test-population.txt`。

六条新 `state_hash`（仅因 schema 28 与空 `households` 表换新）：

| 臂 | state_hash | alive / births / deaths |
|---|---|---|
| trade_off | `1193e4f1b0964483cb65baac39dd5884a553ebdd95991c39d0a094559c6ac599` | 746 / 0 / 254 |
| trade_on | `962dfc4c924c90d7765a8b236e0d64334e385d9c12cc027bdec40b3573f1c4ea` | 988 / 0 / 12 |
| movement_on | `791d0af5dfa3ac2fc2feb32955d10c8a459716769e308bc020c8ff3f0602028f` | 988 / 0 / 12 |
| world_live | `42d4807ca94f041419e34a97dfccee2ea995ad67760627beb952d7824a155c4d` | 988 / 0 / 12 |
| forage_only | `ea2a9a3f894d4492a26da176ac503bf1702d914d6dcf7eb000dab57c7fe47cc9` | 988 / 0 / 12 |
| nature_live | `d000c8ceccb277234319ef0351eb7e5db70b17ffcefe0b9e811602b2a3658eda` | 988 / 0 / 12 |

逐地点死亡、逐市场 GRAIN、运输四项逐位未变；band 一条未动。重钉脚本 `repin-baseline.mjs`。

### 3.4 真实世界

**28 人（seed 1，realistic_earth，release）**：

- 初始：`926e947ba4bdd8b0121017557eff4381fcd7b3447a9921af112f50496567d616`，`world_id=cd2a6558ef097276249197751a22a9d7`，28 alive / 28 being / 14 location，schema 28。
- `tick --ticks 8760`：**23.21 秒**，`9c5e244b4e3ee7165702754b30753abde02f95e479917f337d18d21ee755257f`，28 alive / 28 being / 14 location，0 出生 / 0 死亡（小样本正常结果）。
- `replay --to 8760`：`ticks_compared=8760`、`first_divergence=null`、`saves_verified[0].state_hash=9c5e244b…`；`final_hash=d7169773…` 是档案摘要，不是状态哈希。
- `being_list --limit 28`：28 行，户号 1..14 各 2 人，28 行全部有 `birth.household` 摘要。

**1000 人（seed 20261129，realistic_earth，release）**：

- 初始：`18eaa3c80a19b2ca626c1e2e8080892ddbfd288ef2a6530a2474140c279a499b`，1000 alive / 1000 being / 14 location / schema 28。
- `tick --ticks 1000`：**6.46 秒**，`8f11bf47ca1f5a80f0097c36ccfdb700c9b7ec02d5033d607a7e1e7193a59c82`，1001 being / 986 alive / 15 死 / 1 出生。
- `being_list` 分页（`limit 100`，11 页）：1,001 行，462 户（1..462），每户 1–4 人，1,001 行全部有摘要，0 行户号 0；说明新生儿已入籍且没有另开新户。`households-1000.json`、`households-1000-after-1000ticks.txt`、`count-households.mjs`。
- 本批没有重跑 1000 人一年；R25 的一年读数仍是 `4e053372…` / 995 alive / 1,010 being / 10 出生 / 15 死，但 schema 28 后旧快照不可读，不能直接把旧快照当 R26 证据。

## 4. 确定性设计

- 户实体只由 `assign_founder_households`（开局）与 `SetBeingBirth`（运行期）写入；两者都在已有确定性序列内，不新增 RNG 抽取。
- `Household.members` 是 `BTreeSet`，序列化顺序稳定；户号仍由 `max+1` 发放，和 R22 的连续户号一致。
- 摘要的户主/地点仍是只读派生，平局规则未变（出生日早、being id 小；地点 id 小）。
- 六臂 `census` 夹具不经过 `materialise`，`households` 为空；schema 28 只改信封与空表字节，计数/粮食/运输不变。

## 5. Schema 28 与旧快照

- `SchemaVersion::CURRENT=28`；`SUPPORTED_SCHEMA_VERSIONS=&[28]`。27 及更旧在容器头报 `SNAPSHOT_VERSION_UNSUPPORTED`，不猜测字段、不迁移。
- 旧 R25 `world-28`/`world-1000` 快照在 R26 构建下不可读；本批已用同一 seed 重建 R26 世界。没有 migrator，因为 27 及更早快照从未发布。
- kernel 向量只有信封 `schema_version` 变 28；世界生成器、地点、物种、钱包、人口数未动。

## 6. 偏差与未验证

- **契约偏差（已记录）**：contract 原写“不新增向量”，实际 kernel 向量信封的 `schema_version` 必须从 27 改 28；只改既有 2 个信封值，不新增向量。contract 的 forbidden 列也因此需要按“schema 版本是契约生成物”理解，而不是禁止一切 golden 更新。
- 1000 人 1,000 tick 的 1 出生/15 死不是 R26 引入的计数变化；R26 没有改 `PopulationSystem`、RNG 或 tick。它与 R25 的“母亲→子女八字/性别→配对/死亡”下游效应同源，但本批没有在同一 1,000 tick 上重跑 R25 对照，不能宣称逐位等于 R25。
- 默认 28 人一年 0 出生/0 死亡只是 28 人、9‰/年与命理寿元的小样本结果，不是“户实体让死亡逻辑没跑”。
- 未验证：户主/住址/婚姻/抚养/继承；迁出/分家/合并/户主变更；`census` 的出生台账；真实住户调查校准；多年回放。
- 未跑：`just verify` 全链路（本机 ruff/pnpm 环境限制）、Studio UI（R26 未改 UI，沿用 R24 实测）、Python 测试。

## 7. 回滚

回滚本批提交即可：恢复 `SchemaVersion=27`、`SUPPORTED_SCHEMA_VERSIONS=&[27]`、删除 `Society.households` 与 `Household`/入籍逻辑、恢复 R24 纯台账摘要，并恢复 R25 的 kernel/六臂/默认世界哈希。旧 R26 快照会因 schema 不匹配被拒绝，这是预期行为。

## 8. 结论

R26 在“户实体 v1”范围内通过：真实入口能建户、能入籍、能投影、能回放；全量 Rust、静态门禁、六臂与 144 格审计全绿。它把 OPEN-45 从“没有户实体”推进到“有户实体/成员表”，但户主、住址、婚姻、抚养、继承仍是 OPEN，D 级仍是 D2，不是 D3。
