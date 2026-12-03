# JOB-0003-world-generation 契约

## 1. 身份与状态

- job_id：JOB-0003-world-generation
- 状态：completed（2026-11-16，见 `verification.md`）
- owner：主理人 + 并行子代理（g1 core / g2 calendar / g3 content / g4 assets-check / g6 L2-L3 / g7 L4 / g8 L5-L6）
- 开始日期：2026-11-16
- 依赖 job：JOB-0002-deterministic-kernel（completed，`9db8060`）
- 是否可与其他 job 并行：与 JOB-0006（宇宙星图）不可并行（共享 seed 派生与 LOD 边界）；与 JOB-0004（模拟垂直切片）不可并行（`WorldState` 形状由本批产出）。`docs/01`、`docs/06`、ADR 之外只读。

## 2. 目标

一句话：把旧工程 `VirtualWorldEngine.ts:94-330` 的 L0–L6 生成链改造成**确定性的、可版本化的、可回放的** Rust 生成器，同 seed 同字节，任何一层失败都不产出半个世界。

可观察结果：

- `crates/world-gen` 存在，`generate(&WorldGenInput) -> Result<WorldOutput, GenError>` 按 L0 元物理 → L1 天体 → L2 地质 → L3 气候 → L4 生物圈 → L5 文明 → L6 叙事 顺序执行，每层输出带 `GeneratorVersion`。
- 同一个 `(world_seed, recipe)` 跑两次，`WorldOutput` 经 postcard 编码后字节一致；golden 文件钉住这一点。
- L1↔L4 回填不变量成立：`life_exists` 的真源是 L4 的物种表，不是 L1 的猜测（旧代码 `VirtualWorldEngine.ts:288-293` 记录了这个 bug）。
- 跨层反馈（`deriveCrossLayerFeedback`）是纯函数，输入输出都有类型，不读时钟。
- `GeneratorVersion` 不符时**拒绝加载**而不是静默重算（旧代码 `VirtualWorldEngine.ts:241-248`）。

### 对应 capability

- `CAP-010`（L0–L6 分层世界生成）、`CAP-012`（六层内容）、`CAP-013`（物种/食物网/栖息地/智慧种）、`CAP-014`（行星/星球/宇宙 seed 派生）、`CAP-018`（世界实体实例化与规则集编译，部分）
- `CAP-011`（原型/配方/易经推导世界）：本批只做**原型与配方**，卦象推导留 JOB-0010
- `CAP-017`（世界本地历、时区、日长、纪元）：`world-domain::calendar`，本批完成
- `CAP-015`/`CAP-016`（LOD / 星图）：JOB-0006，本批只提供 seed 派生与索引所需的稳定 id

### 非目标

- 不实现 `WorldState` 的模拟与 System（JOB-0004）。
- 不实现 SQLite、存档、回放（JOB-0004）。
- 不实现 10 万星投影与 LOD 实例化（JOB-0006）。
- 不做 AI 增强命名（CAP-019，JOB-0005/0006）；离线必须有名，所以本批做**本地确定性命名**。
- 不做命理算法（JOB-0010）。

## 3. 范围与所有权

```text
crates/world-gen/**                      # g1-core：全部
crates/world-domain/src/calendar.rs      # g2-calendar：新模块 + lib.rs 一行
crates/world-domain/src/lib.rs           # g2-calendar：只加 `pub mod calendar;`
assets/content/**                        # g3-content：新数据包
docs/03-implementation-plan.md           # 主理人：批次状态
docs/05-domain-runtime-contracts.md      # 主理人：生成的冻结条款
docs/06-feature-matrix.md                # 主理人：CAP 覆盖状态
tests/kernel-vectors/**                  # 主理人：接入世界生成 golden
jobs/JOB-0003-world-generation/**        # 主理人
```

### Forbidden paths

```text
apps/**                     # 前端不动（星图属 JOB-0006）
crates/world-store/**       # 已冻结
crates/world-rng/**         # 已冻结（Purpose 枚举可加，但必须走主理人）
crates/world-sim/**         # 属 JOB-0004
docs/adr/**                 # 改 ADR 先报告
<legacy-repo>\**                   # 旧工程只读
```

## 4. 输入与约束

- 必读：`docs/05` §2–§6、§9.2、§11；`docs/00` §2.3（L0–L6 取证）；`docs/06` CAP-010..019；`docs/02` §8（内容资产目录）；`docs/10` §4（算力预算）。
- 必须用 `world-rng` 的 `RngKey`（key = world_seed, system_id, entity_id, tick, purpose, draw_index），**禁止** `rand`、`Instant::now`、`HashSet` 迭代顺序影响结果。
- 浮点进权威状态的必须经 `world-math::quantise`（Q20）。
- 每层必须可单独 golden；`WorldOutput` 必须 postcard 可编码（`world-store` 依赖不允许，只用 serde derive）。
- 新 `Purpose` id 若要加，必须报主理人（`world-rng` 已冻结 1..=20）。
- 依赖禁令：`world-gen` 禁 `tauri`/`tokio`/`reqwest`/`rusqlite`/`react`；`serde_json` 只允许在测试与 assets 加载边界。

## 5. 设计摘要

- 层间数据流是**单向**的（L0→L6），唯一例外是 L1←L4 的 `life_exists` 回填，由 pipeline 在 L4 之后显式写回并留下不变量测试。
- 每层的随机数派生：`RngKey::from_parts(world_seed, SYSTEM_GEN, entity_id, tick=0, Purpose::<layer>, 0)`，层内每次取数 `draw_index` 递增，**不依赖调用顺序**。
- 内容资产（`assets/content/**`）：JSON 数据包，编译期 `include_str!` 或运行时从 exe 同级目录读取，**版本化**（`DatasetVersion`）；缺失时用内置最小集并记录 `used_fallback_dataset`。
- 失败与降级：任何一层 `Err` → 整个 `generate` 返回 `Err`，不返回半个世界；资产缺失 → 降级但可见。
- 回滚：全部为新增文件 + `world-domain` 一个模块，`git revert` 回 `9db8060`。

### 已冻结的接缝（施工中由主理人补，后续层不得改名）

| 接缝 | 位置 | 冻结内容 |
|---|---|---|
| 内容解析 | `crates/world-gen/src/content.rs` | `ResolvedContent<'a> { archetype: &'a ArchetypeTemplate, archetype_id: Archetype, biosphere: &'a BiosphereRules, naming: &'a NamingRules, species: &'a [SpeciesTemplate], patterns: &'a [NamePattern], syllables: &'a Syllables }`、`ResolvedContent::resolve(pack, archetype) -> Result<Self, GenError>`、`archetype_patterns() -> Vec<&'a NamePattern>` |
| 命名 | `crates/world-gen/src/naming.rs` | `NameResolver::new(&ResolvedContent) -> Result<_, NamingError>`、`generate(ChannelId, &mut RngStream) -> Result<String, NamingError>`、`generate_from_key(ChannelId, RngKey)`、`CHANNELS: [ChannelId; 5]` |
| 层签名 | `crates/world-gen/src/layers/*.rs` | `geology::build(recipe, meta, celestial)`；`climate::build(recipe, meta, celestial, geology, content)`；`biosphere::build(recipe, meta, celestial, geology, climate, content)`；`civilization::build(recipe, meta, celestial, geology, climate, biosphere, content)`；`narrative::build(...)` 以 `pipeline.rs` 调用点为准 |
| 输出 | `crates/world-gen/src/output.rs` | `WorldOutput` 字段顺序即 postcard 编码顺序，只能追加；`name` 之后是 `dataset_version: DatasetVersion` |
| 错误 | `crates/world-gen/src/error.rs` | `GenError::Content { path, reason }` + `GenError::content(path, reason)` + `From<world_content::ContentError>` |

### 内容包修订（JOB-0003 期间，已落盘）

`assets/content` 在施工中被发现两个真缺陷，已修并重算清单：

1. **命名通道覆盖空洞**：11 个原型里 8 个在 `faction_name` 或 `personal_name` 通道上与 `channels[*].pattern_ids` 交集为空（现代原型缺古代/军事风格的阵营名 pattern）。修法：`names/patterns.json` 新增第 13 个 pattern `faction_civic`（现代、title_case、weight 10、`used_for: ["faction_name"]`）；`rules/naming.json` 的 `faction_name` 通道加入它，并给 9 个原型补 pattern（含 `ice_world` 用 `archaic_court` 而非 `exotic_flowing`——后者会破坏该原型「物种名只用 exotic_harsh/species_latin」的既有美学断言）。
2. **清单未跟随**：`manifest.json` 的 `total_bytes` 85093 → 85092、`content_hash` 重算，`names/patterns.json` 4176 B、`rules/naming.json` 3233 B。`dataset_version` 仍为 1（数据包未发布、JOB-0003 未收口）。

新增守门测试（在 `crates/world-content/tests/embedded.rs`）：`every_archetype_can_name_every_channel`（11×5 交集非空，空则 panic 并打印两侧列表）与 `naming_references_are_closed_and_consistent`（引用闭合 + `used_for` 与通道一致）。**教训**：清单哈希只能证明「文件=清单」，证明不了「数据自洽」；跨文件语义约束必须写成测试。

施工后期由 L4/L5 的测试又抓出三处内容不一致，已一并修（同一份清单重算）：

3. **物种数区间与目录规模矛盾**：`species_count_by_climate` 原为每区域 8–15 / 6–12 / 5–10 等，而**整个目录只有 16 个物种模板**、默认 `species_cap` 为 8，导致每区域最小值永远不可达、配额基本是装饰。改为可落的每区域上限：热带雨林 3–6、热带季风 2–5、热带草原 2–4、热荒漠 1–3、冷荒漠 1–2、草原 1–3、地中海 2–4、湿润亚热带 2–5、海洋性 2–4、湿润大陆性 2–4、干旱大陆性 1–3、亚寒带 1–3、苔原 1–2、冰盖 1–2、高原 1–2（最小值合计 23、最大值合计 52）。**语义澄清**：这是"该气候区域最多尝试容纳多少"，不是保证；全局去重与 `species_cap` 命中时实际更少，`ZoneRoster` 同时记录 `target` 与实际 `species`。
4. **智人目录只有一个模板**：`sapience_rules.max_sapient_species = 8`、`high_fantasy.sapient_species_count = 2` 在只有 1 个 `can_be_sapient` 模板时不可达。把本来就满足 `sapience_rules`（食性/营养级/最小体重）的 `abyssal_hunter`（5000 g 食肉次级消费者）与 `apex_beast`（200000 g 食肉顶级）标为可智人，目录 1 → **3** 个候选；`raptor_predator`（200 g）因低于 `min_body_mass_g = 1000` 仍为 `false`（这是正确的门禁行为，不是遗漏）。
5. **`custom` 原型出厂禁止文明**：`custom` 是"无预设意见、全字段中性默认"，但预设里 `civilization_expected = false`，等于替用户决定了"没有文明"。改为 `true`；其余五个（`binary_star`/`desert_world`/`dying_earth`/`ice_world`/`ocean_world`）保持 `false`，它们是**有意的前文明世界**（有智人、无社会），语义写进 `docs/05` §7.2。

最终清单：`total_bytes = 85083`、`content_hash = 8a83ae751e67a2c1c8a0271c320e9422e4d2fcaf0e2ab0cfe516143abebffac7`（`rules/biosphere.json` 3811 B、`templates/species.json` 8249 B、`templates/world.json` 11275 B 变化；其余五文件与 `manifest.json` 外的不变）。`dataset_version` 仍为 1。

**不做的事（有理由）**：`trophic_biomass_share_bp` 是全局生态常数（求和 10000），无法区分世界，L5 人口公式用物种丰富度而非它；该表留给 JOB-0007 生态域，不改内容、不改公式。

### 行为提取表

| 旧代码证据 | 旧行为 | 新契约 |
|---|---|---|
| `VirtualWorldEngine.ts:251-330` | L0..L6 顺序生成，`generatedAt` 可选、`generatorVersion` 戳 | 同顺序，`Tick::ZERO` 为生成时刻，`GeneratorVersion` 必填 |
| `VirtualWorldEngine.ts:288-293` | L1 猜 `lifeExists`，L4 之后回填 | 回填成为 pipeline 的显式步骤 + 不变量测试 |
| `VirtualWorldEngine.ts:241-248` | 版本不符抛错、禁静默重算 | `GenError::GeneratorVersionMismatch` |
| `deriveCrossLayerFeedback`（:98-141） | 6 组单向影响串，`narrativeHighlights` 恒空 | 同 6 组，但改为结构化枚举 + 数值，不用中文串当数据 |
| `applyArchetypePresets`（:85-92） | 原型预设可被 config 覆写 | 同语义，`Recipe::merge` 显式 |
| `hexagramToWorldConfig`（:260-267） | 卦象派生 archetype/metaPhysics/resourceAbundance | JOB-0010；本批**不建端口**（算法按 `docs/02` §判定表归 `crates/fate-engine`，该 crate 尚未创建） |

## 6. 测试与验收

- 正向：每层 golden；同 seed 两次生成 postcard 字节一致；`life_exists` 回填；原型预设覆写优先级。
- 边界/失败：非法 config（种子 0、资源丰裕度越界、物种数超上限）、未知 archetype、`GeneratorVersion` 不符、资产缺失降级。
- 确定性：不同 layer 的 `draw_index` 互不干扰；`HashSet` 迭代顺序不影响输出（用 `BTreeMap`/排序）。
- 性能：100 个世界的生成耗时记录（不作门禁，作基线）。

```text
just check-generated
just check-boundaries
just check-assets
just kernel-vectors
just lint
just test
just verify
```

## 7. 风险与恢复

- 主要风险：① 层间类型过大导致 `WorldOutput` 膨胀到 MB 级；② 旧算法语义丢失（尤其生物圈食物网约束）；③ `assets/content` 无 schema 版本导致后续不可迁移。
- 回滚：`git revert` 到 `9db8060`。

## 8. 交接

- 供 JOB-0004 使用：`WorldOutput` 的 L0–L6 数据 + `WorldGenInput` 的 canonical 形式（生成即存档）。
- 供 JOB-0006 使用：`seeds` 派生与稳定 id。
- 供 JOB-0010 使用：**无交接物**。卦象推导世界（CAP-011 的后半）本批未实现、也未留端口；其算法按 `docs/02` 的判定表属于 `crates/fate-engine`（该 crate 尚未创建），归属与设计在 JOB-0010 重新立项时决定。