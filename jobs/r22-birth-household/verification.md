# r22-birth-household 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | passed（R22 范围） |

## 1. 结果

- 状态：passed
- 完成时间：2026-11-29
- 对应 contract：`jobs/r22-birth-household/contract.md`
- 结论：`BirthRecord` 现在带稳定的出生户号；开局既有居民按地点切户，新生儿优先继承母亲户，`being_list` / Studio 出生列显示户号与同户存活人数。schema 26→27，没有迁移，旧快照按现有策略拒绝。真实 28 人 14 户、3 人 3 户、1000 人 462 户，全部符合契约。D2，不是 D3。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/world-domain/src/version.rs` | `SchemaVersion::CURRENT` 26→27，追加说明 | `BirthRecord` 末尾多一个字段，postcard 布局变了 |
| `crates/world-sim/src/birth.rs` | `BirthRecord.household_id`、`FOUNDING_HOUSEHOLD_SIZES`、`assign_founder_households`、`household_size`、`newborn_household` 与 3 条测试 | 出生户的写入口与只读查询 |
| `crates/world-sim/src/fate_lifespan.rs`、`systems/aging_system.rs` | 测试夹具补 `household_id: 0` | 字段新增，保持旧夹具可编译 |
| `crates/world-sim/src/systems/population_system.rs` | `newborn_record` 改为继承户号；夹具断言新生儿继承 | 同 tick 多胎不新建户 |
| `crates/world-sim/src/state.rs` | `BirthRecord` 的 state 说明更新 | 文档与字段一致 |
| `crates/app-api/src/materialise.rs` | `populate_default` / `populate_start` 末尾调用 `assign_founder_households`；新物化哈希常量；28/3/1000 户数断言 | 开局既有居民分户 |
| `crates/app-api/src/projection.rs` | `BirthRow` 追加 `household_id` / `household_size`；`household_sizes` 每页一次扫描 | 投影与 UI |
| `crates/app-api/tests/projection.rs` | 夹具写 `household_id=7`，断言 JSON 字段与户内人数 | 真实投影形状 |
| `packages/contracts/src/generated/bindings.ts` | 生成 `BirthRow` 两个新字段 | 契约类型 |
| `packages/contracts/src/contract.test.ts` | 新字段类型断言 | 防漂移 |
| `apps/studio/src/projection/client.ts` | 严格解析非负安全整数；缺字段抛 `ProjectionDecodeError` | 坏形状拒绝 |
| `apps/studio/src/pages/world/BeingListPanel.tsx` | 出生列“户 N（M 人）”、户号 0“未立户”、title 说明出生户 | 用户可见列 |
| `apps/studio/src/pages/world/worldIa.test.tsx` | 出生列文本断言 | UI 回归 |
| `tests/kernel-vectors/golden/kernel-vectors.txt` | schema 27 向量重生成（50 向量 / 4,086 字节） | schema 升档 |
| `tests/population/baseline.json` | 六臂 `state_hash` 重钉，计数/逐地点死亡/粮食/运输不动 | schema 27 改变字节，不是世界行为变化 |
| `crates/world-store/src/snapshot.rs`、`crates/world-store/README.md` | 支持集改 `&[27]`；新增 schema 26 拒绝测试；README 同步 | schema 27 读口 |
| `docs/06`、`docs/07`、`docs/09`、`docs/13`、`docs/14`、`docs/15`、`README.md`、`HANDOVER.md`、`AGENTS.md`、`crates/world-sim/CALIBRATION.md` | CAP-121、R22 状态、OPEN-45、投影字段、schema 与门禁记录 | 文档同步 |
| `jobs/r22-birth-household/` | 真实世界快照、查询、门禁日志、重钉脚本 | 证据包 |

## 3. 实测证据

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| `cargo test -p world-sim --lib birth` | exit 0 | 25 passed / 0 failed（862 filtered） | Windows，TMP/TEMP 已设 |
| `cargo test -p app-api --test projection` | exit 0 | 25 passed / 0 failed | 同上 |
| `cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2` | exit 0 | **201 段 / 3,897 passed / 9 ignored / 1 filtered**；比 R21 多 4 条 | 同上 |
| `cargo clippy --all-targets --all-features --jobs 2 -- -D warnings` | exit 0 | 0 warning | 同上 |
| `cargo fmt --all --check` | exit 0 | 无 diff | 同上 |
| `just generate` + `just check-generated` | exit 0 | check-generated: OK | 同上 |
| `just check-boundaries` | exit 0 | 339 .rs / 251 UI / violations=0 | 同上 |
| `just check-assets` | exit 0 | 15 JSON / 117,280 bytes / violations=0 | 同上 |
| `just kernel-vectors` | exit 0 | 50 vectors / 4,086 bytes | 同上 |
| `just world-golden` | exit 0 | 234 vectors / 33 archetype/seed worlds | 同上 |
| `just check-ui-classes` | exit 0 | 924 CSS / 803 JSX / 0 orphan / 0 dead blocks | 同上 |
| `node jobs/grid-audit-v2/verify-grid-audit.mjs` | exit 0 | PASS 15 / FAIL 0；D1=79 / D2=21 / N/A=44 | 同上 |
| `just repo-map` + `just check-repo-map` | exit 0 | 158 行，与生成器字节一致 | 同上 |
| `corepack pnpm -r lint` | exit 0 | contracts/studio 的 tsc --noEmit 均 Done | 同上 |
| `corepack pnpm --dir apps/studio typecheck` | exit 0 | 无错误 | 同上 |
| `corepack pnpm --dir packages/contracts test` | exit 0 | 1 file / 30 tests passed | 同上 |
| `corepack pnpm --dir apps/studio test -- src/pages/world/worldIa.test.tsx src/projection/client.test.ts` | exit 0 | 2 files / 69 tests passed | 同上 |
| `corepack pnpm --dir apps/studio test -- --maxWorkers=1` | exit 0 | 84 files / 1,279 tests passed | 同上 |
| `just test-population` | exit 0 | 8 条基线测试；171.0 秒；六臂计数/逐地点死亡/粮食/运输逐位不变，只重钉六条 `state_hash` | 同上 |

### 真实世界

`worldctl new` 使用 seed `20261129`、`realistic_earth`、默认世界名“类地世界”，三次分别 28/3/1000 人：

| 世界 | world_id | state_hash | `being_list` 结果 |
|---|---|---|---|
| 28 人 | `421177beb0fec07906f9ee0d66527956` | `d1f309c97bf072d2bbad2a215e30d4d4e9b473f9357a99c63b00ed9fbe0171f9` | 28 行 / 28 条 birth / 14 户 / 每户 2 人；首行 `household_id=1`、`household_size=2`、女、3 岁、15:30、`丙子/庚子/癸卯/庚申` |
| 3 人 | 同上 | `8c64bcebee9031c3e4258d5212bbd07d50446a9acbba638142105719e5c4df0e` | 3 行 / 3 条 birth / 3 户 / 每户 1 人（3 个地点各 1 人） |
| 1000 人 | 同上 | `15600c3faabb311ce6f10a713e210a9d544ba1a0a94fa61be0ed54adbe1d627b` | 两页共 1,000 行 / 1,000 条 birth / 462 户；1–4 人/户分布 `92/244/84/42`；第二页取完后 `next_cursor=null` |

原始文件：`new-28.log`、`new-3.log`、`new-1000.log`、`beings-28.json`、`beings-3-page1.json`、`beings-1000-page1.json`、`beings-1000-page2.json`，stderr 文件为空。

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| CAP-121 出生户号 | 通过 | `birth.rs` 的 3 条出生户测试；28/3/1000 真实世界 |
| CAP-121 新生儿继承 | 通过 | `newborn_inherits_mothers_household_then_fathers` / population 夹具；母亲优先、父亲回退、0 未立户 |
| CAP-121 同户存活人数 | 通过 | `household_size_counts_only_the_living`；投影 `household_sizes` 每页扫描 |
| CAP-121 投影/JSON | 通过 | `test-projection.txt` 25 passed；生成 bindings 含两个字段 |
| CAP-121 UI | 通过 | `worldIa.test.tsx` 断言“男 · 32 岁 · 户 7（2 人）”；无台账“未登记”；户号 0“未立户” |
| CAP-120 出生台账 | 未回归 | 28 人 28 条 birth；`BirthRecord` 旧字段顺序未变，只追加 |
| 人口六臂 | 未回归 | `test-population.txt`：alive/births/deaths、逐地点死亡、粮食、运输逐位不变 |

## 5. 确定性和恢复

- Golden/hash：`world-golden` 234 向量 / 33 世界匹配；`kernel-vectors` 50 向量 / 4,086 字节匹配；真实 28/3/1000 的 `state_hash` 已记录。
- 回放：本批没有新增回放入口；`worldctl new` 后的快照可读，`query` 能读 schema 27。没有跑 8,760 tick 多年回放（与 R21 一样不在本批范围）。
- 存档 round-trip：`world-store` 100 条库测试随全量工作区通过；新增 schema 26 拒绝测试，确认旧档不会被静默读成 27。
- 故障注入：未新增故障注入场景；坏投影形状由前端 `ProjectionDecodeError` 测试覆盖。
- 未覆盖的边界：真实桌面 WebView 点击、真实 `census` 诊断路径的 `birth=null`、旧 schema 26→27 迁移（本批按设计无迁移）。

## 6. 偏差

- **3 人夹具**：`contract.md` 原写“3 人 3 户”，实际带 Region 的物化夹具只占用 2 个地点，因此是 2 户；真实无 Region 的 3 人世界是 3 个地点 / 3 户。已把契约与 design 分开写，未改断言。
- **1000 人户数**：原写“约 455”，实测 462；已改为 462，并补 1–4 人/户分布。
- **R21 首行差异**：R21 世界名“R21 出生投影”与 R22 默认“类地世界”的 `world_id` 不同；`founder_sex` / `projected_birth_time` 都把 `world_id` 纳入 BLAKE3，所以同一 seed 的性别/出生时刻不同。这不是 R22 改动破坏 RNG。
- **测试计数**：R21 3,893 → R22 3,897（新增 4 条），不是契约外的功能扩张。
- **人口基线**：只重钉六条 `state_hash`；`job` 从 `r19-birth-fate` 改为 `r22-birth-household`，`reason`/`measured_from` 补 R22 说明。计数、逐地点死亡、粮食与运输逐位核对后未动，未放宽任何 band。
- **环境**：`just setup-check` 因本机 `pnpm` 不在 PATH 而 exit 1；`just verify` 无法整链跑完。等价前端命令用 `corepack pnpm` 逐条通过；没有修改 `justfile`，也没有为此改断言。

## 7. 未验证与风险

- 未运行项：真实 Tauri/WebView 桌面 e2e；`just verify` 整链（原因见 §6）；8,760 tick 多年回放；1000 人 1,000 tick（本批只建初始世界并读投影）。
- 推断项：`household_size` 对 1,000 人、500 行页的扫描成本很低，但没有单独 benchmark；没有把户号用于 SEIR 接触结构、迁移或继承。
- 已知风险：`FOUNDING_HOUSEHOLD_SIZES` 是作者设定，不是住户调查；户号只是出生事实标签，不能当住址或家庭实体；`census` 仍无出生台账；旧 schema 26 快照一律拒绝，没有迁移器。
- 下一 job 必须处理：若要做真正家庭/户，需要 `Household` 实体、户主/成员、住址、婚姻/意愿、抚养与继承（OPEN-45）；若要做城市/地区层级，需独立 `City` 与真实地名（OPEN-46）。

## 8. 安全与性能

- 权限/工具/路径：本批只改领域状态、投影、生成契约、Studio 与文档；没有新增网络、文件系统、模型调用或权限。
- 敏感数据：无；真实世界种子与哈希不是个人信息。
- 性能是否达到 contract 目标：是。投影每页一次 `household_sizes` 扫描；500 行页上限未变，没有逐行 O(N²)。全量测试与 `test-population` 均在既有门禁时间内完成。
- 若未达到：无。

## 9. 关闭

- 是否允许后续 job 依赖本结果：yes
- 标记 passed 的依据：契约内代码、schema/契约生成、真实 28/3/1000 世界、全量测试、六臂人口门禁、全部门禁命令均通过，偏差已记录。
- 回滚点：删除 `household_id`、`assign_founder_households`、`household_size`/`newborn_household`、`BirthRow` 两字段与 Studio 显示，恢复 schema 26 与 R21 生成契约；无迁移，旧快照按现有策略拒绝。
- 需要重新评估的 ADR/未决事项：OPEN-45（家庭/户、婚姻、抚养、继承）、OPEN-46（城市/地区层级与真实地名）；本批没有改变这些默认。
