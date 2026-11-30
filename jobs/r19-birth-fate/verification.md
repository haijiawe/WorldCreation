# r19-birth-fate 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | completed（R19 范围；全仓 D3 仍 0） |

## 1. 结果

- 状态：completed
- 完成时间：2026-11-29
- 对应 contract：`jobs/r19-birth-fate/contract.md`
- 结论：每个 `being` 在诞生/入世同一 tick 拥有 `BirthRecord`（出生日/时/分、性别、父母、祖德、四柱）；性别按父母八字十六字 + 子女流年二字 + 祖德；新生子女在同一 change set 带父母闭环；R18 的“按年龄反推命盘”降级为无台账旧路径。默认世界、年度/五年探针、12×730 分块与六臂 census 已实测；全工作区测试、clippy、fmt、边界、金样、grid audit、人口门禁全部 exit 0。默认年仍 0 出生、0 死亡（28 人小样本），新生闭环由单测与高出生率夹具证明，不据此声称默认人口繁衍已实测。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/world-sim/src/birth.rs` | 新增 `Sex`、`BirthBazi`、`BirthRecord`、`BirthError`、`chart_input_for_day`、`bazi_for_day`、`birth_moment_at_tick`、`projected_birth_time`、`founder_sex`、`founder_record`、`newborn_record`、`parent_bazi`、`sex_from_parents`、`parent_deeds`、`inherited_virtue`、`world_days_per_year`、`chart_days_per_year` + 6 条单测 | 出生台账、性别与祖德规则 |
| `crates/world-sim/src/state.rs` | `Society` 末尾追加 `births: BTreeMap<EntityId, BirthRecord>` | 持久化出生事实 |
| `crates/world-sim/src/change.rs` | 新增 `Mutation::SetBeingBirth`（ordinal 56，aggregate `being`，field `birth`） | 状态写入通道 |
| `crates/world-sim/src/applier.rs` | 应用出生记录；允许同一 change set 的 `AddBeing`；重复登记拒绝；父母必须已存在 | 闭环与失败路径 |
| `crates/world-sim/src/fate_lifespan.rs` | `birth_input` 优先读台账；`fate_profile` 用台账 `bazi`；`birth_input_year` 优先台账 `civil_year`；新增 1 条测试 | 命盘不再按年龄反推 |
| `crates/world-sim/src/systems/aging_system.rs` | 首次登记优先按台账算年龄；新增 1 条测试 | 新生儿 0 岁、开局年龄不重抽 |
| `crates/world-sim/src/systems/population_system.rs` | 按 `BirthRecord.sex` 分父/母；`day_index + slot` 轮转配对；同一 change set 先 `AddBeing` 后 `SetBeingBirth`；礼物仍从母亲钱包出；新增 1 条测试 | 新生子女闭环 |
| `crates/app-api/src/materialise.rs` | 开局 28 人写 `founder_record`；新增 `REASON_FOUNDER_BIRTH` 与 1 条测试；初始哈希更新 | 开局即有出生台账 |
| `crates/world-domain/src/version.rs` | `CURRENT=26` | 状态布局变化 |
| `crates/world-store/src/snapshot.rs` | `SUPPORTED_SCHEMA_VERSIONS=[26]`；快照测试 25→26、未知版本 27 | 旧快照拒绝 |
| `tests/kernel-vectors/golden/kernel-vectors.txt` | 重新生成 50 向量 / 4,086 B，schema 26 | 金样随 schema 更新 |
| `tests/population/baseline.json` | 六臂按正确开关重跑后重钉 `job=r19-birth-fate`、哈希/计数/粮食/运输 | 人口门禁 |
| `crates/world-sim/tests/chronicle.rs`、`tests/population.rs` | 测试夹具补 `BirthRecord`、交替男女 | 旧测试适配 |
| `docs/06`、`docs/09`、`docs/10`、`docs/13`、`docs/14`、`docs/15`、`docs/agent-map.md`、`AGENTS.md`、`README.md`、`HANDOVER.md`、`CALIBRATION.md`、`world-store/README.md` | schema 26、R19 读数、CAP-120、设计格证据与禁语；agent-map 由 `just repo-map` 重生成 | 文档同步 |

## 3. 实测证据

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| `worldctl new --world-dir jobs/r19-birth-fate/world-default --seed 1 --archetype realistic_earth` | 0 | 初始 `state_hash=8356c4135b7b4da9df658fdf5f6740476e1f002c8d06e750720c3e13943d7894`、tick 0、schema 26 | Windows 11 / PowerShell 7 / release |
| `worldctl tick --ticks 8760`（one-shot，另建世界） | 0 | 23.22 秒；`state_hash=e3d413501e81fb75b617b4abd49c8ef9039ad14801fdd69a0aac12cd5e82957f`；28 alive / 28 being / 0 出生 / 0 死亡；4,069 实时事件；8,680 档案 | 同上 |
| `worldctl tick --ticks 730` × 12（`world-chunk-year1`） | 0 | 12 段全部 0；`e3d41350…`、28 alive、tick 8,760；与 one-shot 同哈希；`info-chunked-year1.json` | 同上 |
| `worldctl replay --world-dir jobs/r19-birth-fate/world-one-year --to 8760` | 0 | `ticks_compared=8760`、`first_divergence=null`、`saves_verified[0].state_hash=e3d41350…`；耗时未单独计时；`replay-8760.json` | 同上 |
| `node jobs/r18-fate-lifespan/compare-year1.mjs world-one-year/narrative-archive.bin world-chunk-year1/narrative-archive.bin` | 0 | `aRecords=8680`、`bRecords=8680`、`compared=8680`、`mismatches=0`；`compare-year1.txt` | Node v22 |
| 第二年续跑到 17,520 tick | 0 | 35.29 秒；`d8fe8d623508d20643f0c99ef3c3f0368bff55c771e909e3e8704044fda8be8e`；28 alive；`info-year2.json` | 同上 |
| 五年探针 43,800 tick，分三段 10k + 10k + 6,280 | 0 | 362.53 秒；`f9a635c13ed85c7b260ec011f853d4465165cc65089380c6dc58d7f13ab445ab`；27 alive / 1 死；`info-year5.json` | 同上 |
| 档案死亡解析（`worldctl query event_feed` + `dump_world` 临时诊断已删除） | — | tick 17,520 `being.died` + `being.death_cause=[7]`；死亡者 `AEAAAAAAAAAAAAAAAAAAAAAAAM`（名字 Yourauskfoum 12），出生日 `-30660`、时 3 分 51、男、外来移民（父母不在本世界，四柱完整） | 同上 |
| `cargo test --workspace --all-targets` | 0 | **201 段 / 3,887 passed / 9 ignored / 0 filtered**；日志 `test-all.txt` | Windows / TMP 已设 |
| `cargo clippy --workspace --all-targets -- -D warnings` | 0 | 无 warning；`clippy.txt` | 同上 |
| `cargo fmt --all -- --check` | 0 | 无 diff；`fmt.txt` | 同上 |
| `cargo run -p boundary-check -- --rules docs/dependency-rules.json` | 0 | 0 violations；`boundary-check.txt` | 同上 |
| `cargo run -p world-golden -- --check` | 0 | `234 vectors / 33 archetype/seed worlds`；`golden-check.txt` | 同上 |
| `node jobs/grid-audit-v2/verify-grid-audit.mjs` | 0 | 15/15 PASS；`project_level {"D1":79,"NA":44,"D2":21}`；`grid-audit.txt` | Node v22 |
| `just check-generated` | 0 | `check-generated: OK`；`check-generated.txt` | Windows / TMP 已设 |
| `just check-repo-map`（先 `just repo-map` 重生成） | 0 | 158 行、与生成器字节一致；`check-repo-map.txt` | 同上 |
| `cargo run --quiet -p boundary-check -- --check-assets` | 0 | 15 个文件 / 117,280 B / 0 violations；`check-assets.txt` | 同上 |
| `cargo run --quiet -p kernel-vectors -- --check` | 0 | 50 向量 / 4,086 B；`kernel-vectors.txt` | 同上 |
| `cargo test --manifest-path tests/population/Cargo.toml -- --nocapture` | 0 | 六臂 + 阶段 + 货币门禁全过；`population-tests.txt` | Windows / TMP 已设 |
| 六臂 census（`--seed 1 --beings 1000 --ticks 1000 --spawn even --archetype realistic_earth`，按 baseline 开关） | 0 | `trade_off 746/0/254`；其余五臂 `988/0/12`；哈希见 §5；`arm-*.json` | release |

### 3.1 六臂开关与读数（R19）

| 臂 | trade | movement | forage | nature | alive / births / deaths | `state_hash` |
|---|---|---|---|---|---|---|
| `trade_off` | off | off | off | off | 746 / 0 / 254 | `1e0dae7f3c905ce8b7d9da41f7a6c119183484064ac15a5016549f860f73d48a` |
| `trade_on` | on | off | off | off | 988 / 0 / 12 | `a2ce50ef34b8832342458f12dcd8ae24ef8bac519de442d312645df2d528e131` |
| `movement_on` | on | on | off | off | 988 / 0 / 12 | `ce2242c12f5471508a6e7144d389a98a27c4316d4b422c333f228f4f4b4bc411` |
| `world_live` | on | on | on | off | 988 / 0 / 12 | `a2bfa5621d9267a8837cf48a636a945adf4c907bf7378c5155fa0ae483aa1de8` |
| `forage_only` | on | off | on | off | 988 / 0 / 12 | `427b2c67a89664e25bccbc74da87b989b7cbe0ccb9252509f1f2abba0b7f001b` |
| `nature_live` | on | on | off | on | 988 / 0 / 12 | `730cd703a945b74ba1228ec09702146702fa6f7c176343b5697568d285f267ad` |

计数与 R18 完全一致（R18 `trade_off=746/0/254`、其余 `988/0/12`）；六条哈希因 schema 26 与空 `births` 全部换新，粮食/运输/逐地点死亡未变。人口门禁的第一次重钉曾只改 `--nature`、未按六臂设置 trade/movement/forage，导致 baseline 与门禁实跑不一致（measured 11126 vs 12673 等）；按 baseline 开关逐臂重跑后，measured 与 arm JSON 一致，门禁转绿。这是一次**证据采集错误**，不是代码差异。

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| `CAP-120` 开局 28 人全部有出生台账、外来移民、祖德按未知中性记 0、四柱可复算 | pass | `materialise.rs::every_founder_carries_a_birth_record_without_parents`；断言 `father/mother=None`、`is_external_migrant()`、四柱与 `bazi_for_day` 完全一致；初始哈希 `8356c413…` |
| `CAP-120` 新生儿带父母闭环 | pass | `population_system.rs::a_birth_carries_a_birth_record_with_both_parents`；`population.rs::the_conservation_identity_holds_on_every_tick` 在 400 tick 高出生率实跑后断言每个 being 都有台账、新生儿父母都已存在 |
| `CAP-120` 性别纯阳反女/纯阴反男 | pass | `birth.rs::pure_yang_reverses_to_female`、`pure_yin_reverses_to_male` |
| `CAP-120` 九阳九阴 XOR | pass | `birth.rs::nine_nine_tie_uses_parent_year_stems_and_virtue` |
| `CAP-120` 祖德改变多数、继承夹 ±100 | pass | `birth.rs::virtue_shifts_the_majority`、`inherited_virtue_uses_parent_mean_and_deeds` |
| `CAP-050` 新生儿按 0 岁登记、当天不重复长岁 | pass | `aging_system.rs::a_newborn_with_a_birth_record_is_registered_at_zero` |
| `CAP-073` 有台账时命盘使用出生时八字与 `civil_year` | pass | `fate_lifespan.rs::a_birth_record_supplies_the_birth_time_and_bazi` |
| 重复登记/父母缺失/未知 schema 拒绝 | pass | `applier` 单测、`world-store` 快照测试 |
| 旧测试夹具与金样 | pass | chronicle/population 测试、kernel-vectors schema 26 |

## 5. 确定性和恢复

- Golden/hash：初始 `8356c4135b7b4da9df658fdf5f6740476e1f002c8d06e750720c3e13943d7894`；默认年 `e3d41350…`；第二年 `d8fe8d62…`；五年 `f9a635c1…`；六臂见 §3.1；kernel-vectors 50 向量 / 4,086 B；world-golden 234 向量 / 33 世界。
- 回放：`worldctl replay --to 8760` exit 0、`ticks_compared=8760`、`first_divergence=null`、保存哈希 `e3d41350…`（`replay-8760.json`）；12×730 与 one-shot 同 `e3d41350…`；档案前 8,680 条逐条比对 `mismatches=0`（`compare-year1.txt`）；五年探针从分块续跑。
- 存档 round-trip：`world-store` 快照测试已更新到 schema 26，未知版本 27 拒绝；未做 25→26 迁移（旧快照一律拒绝）。
- 故障注入：`applier` 重复出生记录、父母缺台账、同 change set 先 `AddBeing` 后 `SetBeingBirth` 均有测试；未做真实崩溃注入。
- 未覆盖的边界：多年 one-shot、分块 replay 逐 tick 全段、家庭/户、真实性别比、真太阳时。

## 6. 偏差

- 与 contract 的范围偏差：无新增系统；`BirthRecord` 没有进入 `docs/06` 之外的 UI/投影；`census` 诊断路径不补出生台账；`dump_world` 临时诊断示例已删除。
- 为什么：本批目标是先天身份与世界状态闭环，不扩 UI/诊断入口。
- 对架构/依赖/数据格式的影响：`SchemaVersion` 25→26，旧快照拒绝；`Mutation` 增一个变体；无新 crate、无新外部依赖。
- 谁批准：用户已确认 schema 升级与开局移民按“父母不在本世界、四柱完整”处理。

## 7. 未验证与风险

- 未运行项及原因：
  - 未做 one-shot 43,800 tick（避免长调用 backpressure/OOM）；五年是 10k + 10k + 6,280 三段。
  - 未做真实崩溃注入、多年回放、内存/长期 `Narrative.history` 容量测试。
  - 未跑 Python `just verify` 全链（本机 ruff 模块缺失；Rust 门禁已全跑）。
- 推断项：
  - 六臂 988/12 与 R18 一致，推断 schema 26 与空 `births` 只改字节、不改行为；逐地点粮食/运输已核对，未逐事件 diff。
  - 默认一年 0 出生是 28 人、9‰/年的正常小样本结果，不是出生逻辑没跑；推断依赖 R12 的期望 0.252/年。
- 已知风险：
  - `day_index + slot` 配对是无婚姻/意愿模型的临时确定性规则；同一地点父母组合每天轮转，可能产生不符合社会直觉的配对。
  - 性别规则是典籍方向 + 作者量化，不是现实出生性别比校准；祖德数值无典籍公式。
  - 出生时刻是 `fate-world-projection` 民用投影，没有真太阳时/经纬度/真实星历；非 24 小时世界固定用 24×1 命理时钟。
  - `BirthRecord` 未投影/UI；`app-api` 既有命盘导出仍是旧代理生日。
  - `census` 不经过 `materialise`，没有出生台账；六臂只测既有夹具。
  - 旧 25 快照全部不可读；本仓未发布，暂无迁移需求。
- 下一 job 必须处理的问题：家庭/户实体、婚姻/意愿、抚养义务、继承顺序；分年龄生育率、婴儿/孕产妇死亡；`BirthRecord` 投影/UI；真实出生时刻/星历；默认世界繁衍实测。

## 8. 安全与性能

- 权限/工具/路径：无新增外部权限、网络、模型调用；只在本地仓库运行。
- 敏感数据：无个人数据；世界种子与 id 为模拟数据。
- 性能是否达到 contract 目标：默认年 one-shot 23.22 秒，低于 R18 24.37 秒；五年 362.53 秒；census 1,000 人 × 1,000 tick 正常。
- 若未达到：不适用；本批未设硬性性能门禁，只记录读数。

## 9. 关闭

- 是否允许后续 job 依赖本结果：yes（`CAP-120`、`Society.births`、`SetBeingBirth`、开局台账）。
- 标记 completed 的依据：全工作区测试、clippy、fmt、边界、金样、grid、人口门禁全部 exit 0；默认年/第二年/五年/12×730/六臂实测；文档与设计格已回填。
- 回滚点：R18 提交 `19295f2`；本批改动未提交。
- 需要重新评估的 ADR/未决事项：OPEN-42（性能）、OPEN-43（分块一致）、OPEN-44（人口率/繁衍）；`CAP-120` 与 `BirthRecord` 投影。
