# R28 城市/地区层级 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | completed（R28 范围，城市层 D2；真实地形/行政区仍缺） |

## 1. 结果

- 状态：completed
- 完成时间：2026-11-29
- 对应 contract：`jobs/r28-city-hierarchy/contract.md`
- 结论：地理层已从 `Region → Location` 两级补成 `Region → City → Location` 三级。`Physical.cities` 是真实状态实体，每个 region 初始化时建一座城并覆盖该区全部地点；默认 28 人与 1000 人世界都是 **7 城 / 14 地点**，两档 `replay` 均 `first_divergence=null`。schema 29→30，旧快照按既有政策拒绝；城市不参与任何系统裁决，事件与变更计数和 R27 逐位相同，只有 `state_hash` 因 schema 与空/新增 `cities` 字段换新。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/world-sim/src/geo.rs` | 新增 15 个气候码 → 现实参照城市表（整数微度），`CITY_REFERENCE_NOTE`，未知码返回 `None` | 让城市可显示“气候类比参照”，同时明确不是世界坐标 |
| `crates/world-sim/src/state.rs` | `Physical` 末尾追加 `cities: BTreeMap<EntityId, City>`；新增 `City{id,region,name,founded_tick,locations,reference}` | 城市成为真实状态实体，而不是投影临时分组 |
| `crates/world-sim/src/lib.rs` | `pub mod geo;` | 暴露静态参照表 |
| `crates/world-sim/src/event.rs` 及其余 49 个 `Physical` 构造点 | 统一补 `cities: std::collections::BTreeMap::new()` | 空表不改变任何旧测试的行为 |
| `crates/world-domain/src/version.rs` | `SchemaVersion` 29→30 与变更说明 | 快照格式是不可逆边界，必须显式升版 |
| `crates/world-store/src/snapshot.rs`、`README.md` | 只支持 schema 30；新增“真实读取器拒绝 schema 29”测试 | 无迁移器时旧快照不得被静默读取 |
| `crates/app-api/src/materialise.rs` | 每 region 建 1 城，`EntityKind::Settlement` + `region_counter`，`name="{region_name}城"`，覆盖该区 2 地点，`reference_city_for_climate` | 初始化时一次建城；运行期无写者 |
| `crates/app-api/src/state_view/geography.rs`、`state_view/mod.rs` | 新增 `CityRow`；`GeographyView.cities`；`LocationRow.city/city_name`；城市活人按覆盖地点求和 | 只读投影，Studio 不直接访问状态 |
| `crates/app-api/tests/state_view.rs` | 新增城市投影测试：排序、region_name、founded_tick、地点数、活人、参照、地点回显 | 真实投影入口的行为证据 |
| `tools/dev/contracts-gen/src/main.rs` | 登记 `CityRow`，生成 TS 类型 | 生成物必须覆盖新 DTO |
| `tools/dev/worldctl/src/commands.rs`、`tests/cli.rs` | `info` 追加只读 `city_count`，CLI 断言 `>0` | 真实命令行入口可观测 |
| `apps/studio/src/state/geography/GeographyPanel.tsx`、`.test.tsx` | 城市指标卡、城市表、地点“所属城市”列；无参照/无城市降级文案 | 用户可见的城市层级 |
| `apps/studio/src/state/client.ts`、各投影/地图夹具 | `geography` 必填 `cities`，空视图 `cities: []`，夹具补 `city` | 契约变更后前端类型与夹具一致 |
| `packages/contracts/src/generated/**` | `just generate` 重生成，含 `CityRow` | 唯一契约来源，禁止手改 |
| `tests/kernel-vectors/golden/kernel-vectors.txt` | schema 30 重生成 | 内核向量跟着 schema 走 |
| `tests/population/baseline.json` | 重钉六条 `state_hash`，`job=r28-city-hierarchy` | schema 30 + 空 `cities` 只改字节，不改计数 |
| `docs/05`、`06`、`09`、`10`、`13`、`14`、`15`、`16`、`README.md`、`HANDOVER.md`、`AGENTS.md`、`crates/world-sim/CALIBRATION.md`、`docs/agent-map.md` | schema 30、7 城/14 地点、R28 状态、OPEN-46 收窄、网格 D2 | 文档回填，避免旧 schema/旧计数继续流通 |

一次性脚本 `add-cities-field.mjs`（会截断含 `struct Physical` 的文件）与 `patch-store-version.mjs` 已删除，不留在可复用位置。

## 3. 实测证据

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---:|---|---|
| `cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2` | 0 | **201 段 / 3,918 passed / 0 failed / 9 ignored / 1 filtered** | Windows，`TMP/TEMP=%LOCALAPPDATA%\wc-test-temp` |
| `just test-population` | 0 | `test-population: 210.3 s wall, exit 0`；六臂计数不变，重钉六条 hash | 同上，debug |
| `just check-generated` | 0 | `check-generated: OK` | 同上 |
| `just check-boundaries` | 0 | 9 io-free 模块 / 342 `.rs` / 0 io；251 UI 文件 / 0 世界写 | 同上 |
| `just check-assets` | 0 | 15 JSON / 117,280 字节 / 0 violation | 同上 |
| `cargo run --quiet -p kernel-vectors -- --check` | 0 | 50 向量 / 4,086 字节 / schema 30 | 同上 |
| `cargo run --quiet -p world-golden -- --check` | 0 | 234 向量 / 33 世界，未重钉 | 同上 |
| `cargo run --quiet -p repo-map -- --check` | 0 | 159 行，与生成器字节一致 | 同上 |
| `cargo fmt --all --check`（最终） | 0 | 无 diff | 同上 |
| `cargo clippy --workspace --all-targets --all-features --jobs 2 -- -D warnings` | 0 | `Finished dev profile ... 1m 13s` | 同上 |
| `node jobs/grid-audit-v2/verify-grid-audit.mjs` | 0 | PASS 15 / FAIL 0；D1=77、D2=23、N/A=44 | 同上 |
| `tsc --noEmit`（Studio） | 0 | 无 TypeScript 错误 | `apps/studio/node_modules/.bin/tsc.cmd` |
| `vitest run`（Studio） | 0 | 84 文件 / **1,280 tests passed**（27.00s） | 同上 |
| 真实 28 人 seed 1，`worldctl new` | 0 | 初始 `d1698d50fcf43c309d2b793e94dcf5ec060a62d2dd728de42cc686846b7b0076` | `new-28.txt` |
| 真实 28 人 seed 1，`worldctl tick 8760` | 0 | `state_hash=30d50da016888b7a1a4aac8745739709415410abf27be150abb7277ec3345498`；事件 54,845 / mutations 1,856,570 | `tick-28-year1.txt` |
| 真实 28 人 `worldctl info` | 0 | 28 alive / 28 being / 7 region / **7 city** / 14 location / schema 30 / payload 475,355 | `info-28.txt` |
| 真实 28 人 `worldctl replay` | 0 | `ticks_compared=8760`、`first_divergence=null` | `replay-28-year1.txt` |
| 真实 1000 人 seed 20261129，`worldctl new` | 0 | 初始 `8d5a0f963e57042ee390f33914dac8f4d5c9bd8eed31c2611412efc706a87b02` | `new-1000.txt` |
| 真实 1000 人 `worldctl tick 1000` | 0 | `state_hash=0ca40d8cbbd0d621f3765eb0342bdeb26a5ad97bfc8f92c23bf06fd8b1f7921d`；事件 7,829 / mutations 4,403,465 | `tick-1000.txt` |
| 真实 1000 人 `worldctl info` | 0 | 1001 being / 986 alive / **7 city** / 14 location / schema 30 / payload 914,550 | `info-1000.txt` |
| 真实 1000 人 `worldctl replay` | 0 | `ticks_compared=1000`、`first_divergence=null` | `replay-1000.txt` |

完整门禁清单与解释见 `gates.txt`；早期失败/中间输出保留在 `test-population-prefail.txt`、`fmt.txt`、`typecheck.txt`，不覆盖最终记录。

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| `CAP-030` / `S6-E1` / `S7-E1`：每气候码有参照城市 | passed | `geo.rs::every_shipped_climate_code_has_a_reference_city`；气候 7 → 宿州 `33.63/116.98` 的定向断言 |
| 城市是真实状态实体，每 region 一城、覆盖 2 地点、不重不漏 | passed | `materialise.rs::materialised_state_has_regions_locations_and_a_clock` |
| 城市投影排序、region_name、founded_tick、地点数、活人、参照与地点回显 | passed | `state_view.rs::cities_are_real_entities_and_locations_echo_their_city` |
| 没有参照的城市显示“无现实参照”，没有城市的地点显示“未归属城市” | passed | `GeographyPanel.test.tsx` 城市表用例 |
| `worldctl info` 报 `city_count` | passed | `worldctl/tests/cli.rs` 断言 `>0`；两档真实 `info` 均 7 |
| schema 29 快照被公开读取器拒绝 | passed | `world-store/src/snapshot.rs::a_written_schema_29_file_is_refused_by_the_public_reader`；旧版本循环含 28/29 |
| 城市不改变仿真 | passed | 两档事件/变更计数与 R27 逐位相同：28 人 54,845 / 1,856,570；1000 人 7,829 / 4,403,465；仅 `state_hash` 换新 |
| 真实投影/CLI/园区（UI）链路 | passed（组件级） | Rust 投影测试 + `tsc --noEmit` + 84 文件 / 1,280 tests |

测试增量：R27 的 201 段 / 3,914 passed → R28 的 201 段 / 3,918 passed，新增 4 条（`geo` 气候参照 2、`state_view` 城市投影 1、`world-store` schema 29 拒绝 1）；Studio 1,279 → 1,280 条。

## 5. 确定性和恢复

- Golden/hash：`kernel-vectors` 50 向量 / 4,086 字节，schema 30，只有 `domain.envelope.command` 换值；`world-golden` 234 向量 / 33 世界，生成器未变，逐字节匹配。
- 回放：28 人一年 `ticks_compared=8760`、1000 人 1,000 tick `ticks_compared=1000`，两档 `first_divergence=null`。
- 存档 round-trip：`world-store` 的 round-trip、拒绝坏版本、拒绝 writer 写出自己读不了的 schema 等既有测试在全量中通过；本批新增 schema 29 拒绝用例。
- 故障注入：本批无新外部入口；沿用既有 fault-harness 测试。
- 未覆盖的边界：没有做 schema 29→30 迁移器；按设计直接拒绝旧快照。没有做运行期建城/拆城/迁城，因此没有覆盖这些失败路径。

## 6. 偏差

- 与 contract 的范围偏差：**无功能范围偏差**。contract 的 forbidden paths 中列了 `tests/population/baseline.json`，但同一行括注明写“系统计数未变；六臂哈希重钉在验证阶段单独记录”；本批按此在验证阶段重钉六条 hash，计数未动。
- 为什么：schema 30 与空 `cities` 是快照字节的一部分，六条 `state_hash` 必然变化；不重钉就无法让六臂门禁继续守住计数/粮食/运输。
- 对架构/依赖/数据格式的影响：schema 30 是显式格式变更，旧快照失效；无新依赖、无新系统、无 RNG/tick 变化。
- 谁批准：contract 已记录 schema 变更与基线的验证阶段重钉；用户“顺序把他们做了”的批次授权覆盖 R28。

## 7. 未验证与风险

- **未验证**：没有在真实浏览器里手工点开 Studio 地理页；UI 证据是组件测试与类型检查，不等于页面交互验收。
- **未验证**：现实参照城市只是 15 个气候码的代表标签，不是全球城市抽样，也不是世界内坐标；没有用真实行政区/高程数据校准。
- **未验证**：城市人口、边界、政府、财政、城市间路程与建城/拆城/迁城都未实现；OPEN-46 只收窄“有无 City”。
- **推断**：census 夹具不经过 `materialise`，`cities` 为空，所以六臂计数不变；已由实测的六组计数复现，不只是推断。
- **已知风险**：`City.name` 机械派生为 `"{region_name}城"`，没有命名表/文化规则；后续若改命名会改投影文本与测试，不改状态语义。
- **已知风险**：`EntityKind::Settlement` 被复用作城市 id；若未来要独立 `EntityKind::City`，必须升 schema 并处理旧快照。
- **性能说明**：contract 不为本批设新性能目标；`test-population` 210.3 秒是 debug 六臂门禁墙钟，不是城市层性能数据。28 人/1000 人 tick 墙钟包含 cargo 编译，不引用为性能结论。
- **下一 job 必须处理**：R29 疾病/医疗/婴儿孕产妇死亡；城市真实地理与治理仍留 OPEN-46，不自动进入 R29。

## 8. 安全与性能

- 权限/工具/路径：无新增网络、模型、文件或世界写入口；城市只在初始化时写入，运行期只读。
- 敏感数据：无敏感数据；参照城市只存公开城市名、国家码与整数微度坐标，不含个人数据。
- 性能是否达到 contract 目标：contract 未设新性能目标；城市数等于 region 数（默认 7），投影复杂度为城市 + 地点 + 活人，没有新增系统或 tick 工作。
- 若未达到：不适用；未把包含编译的墙钟当作性能证据。

## 9. 关闭

- 是否允许后续 job 依赖本结果：yes（城市实体、schema 30、`CityRow`、`GeographyView.cities`、`worldctl city_count` 可作为 R29+ 的只读输入）。
- 标记 completed 的依据：contract 的验收命令全部有 exit 0 记录；两档真实世界 replay 无分叉；旧 schema 拒绝有测试；`verification.md` 与 `gates.txt` 已写；文档已回填。
- 回滚点：回退 R28 提交并恢复 `SchemaVersion=29`、生成物与 `Physical.cities`；旧快照不迁移。
- 提交：R28 代码/证据/文档 `7e152c7`；HEAD 与收口记录提交见 `docs/16-remaining-work-queue.md`。
- 需要重新评估的 ADR/未决事项：OPEN-46（城市边界/政府/财政/真实经纬度/建城拆城迁城）；`EntityKind::Settlement` 复用为城市 id 是否长期成立。
