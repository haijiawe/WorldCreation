# JOB-0021-character-and-world-cards 契约

> 本文件按开工前冻结的目标与范围写定。**施工主体是两个单元**：`u-cards`（主体实现，被运行时截断）与
> `u-cards2`（接续单元，补完集成测试、宿主接线、变异证明与本文件/验证记录）。所有与契约的偏差记入
> `verification.md` 第 6 节。

## 1. 身份与状态

- job_id：`JOB-0021-character-and-world-cards`
- 状态：completed（CAP-079 判定为**部分**，缺口见 §6 与 `verification.md` 第 6/7 节）
- owner：
  - `u-cards`：CAP-079 主体实现（`crates/app-api/src/export/cards/**` 的
    `mod.rs` / `schema.rs` / `artifact.rs` / `ops.rs` / `tests.rs` 五个文件）。**该单元在「我现在要写集成测试
    `crates/app-api/tests/card_export.rs`」处被运行时截断**，集成测试、宿主接线、变异证明、交付文档四件事都未完成。
  - `u-cards2`：接续单元。承接四件事：① 写 `crates/app-api/tests/card_export.rs`；② 宿主
    `apps/studio/src-tauri/src/lib.rs` 的五条卡片 IPC；③ ≥3 条真变异证明；④ 本目录两份文档。
    接续时对 `u-cards` 的产物只做两类改动：**修真实缺陷**（未导出的冻结公开常量、fmt/clippy 门禁红灯），
    以及**补测试暴露出的缺口**；不做风格重写、不改卡片格式语义。
- 开始日期：2026-11-17
- 依赖 job / 外部决策：
  - `JOB-0013-release-and-diagnostics` 切片 A（CAP-093）：`.wcexport/` 的路径安全规则、`RejectReason` 闭集、
    逐文件 sha256 清单与 `content_hash` 算法。本 job **复用**（`export::paths` / `export::manifest` /
    `export::write_artifact`），不另造一套。
  - `JOB-0009-being-and-narrative`：`Being` / `WorldState::society.beings` 的语义（角色卡的 `being_id` 绑定靠它判定
    `being-not-found`）。
  - `JOB-0020-fate-chart-export`：只作**同形态先例**参考（独立产物目录、清单逐文件 sha256、幂等 `created` 语义、
    集成测试 `crates/app-api/tests/fate_chart_export.rs` 的 fixture 写法）。本 job 不修改它。
- 是否可与其他 job 并行：yes。本单元只新增 `crates/app-api/src/export/cards/**`、
  `crates/app-api/tests/card_export.rs`、`jobs/JOB-0021-character-and-world-cards/**`，对共享文件
  （`crates/app-api/src/export.rs`、`apps/studio/src-tauri/src/lib.rs`）只做**追加式**改动，不重排既有条目。
- 并行时不会触碰的其他 owned paths：`crates/world-sim/**`、`crates/world-domain/**`、`crates/world-store/**`、
  `crates/world-ai/**`、`crates/model-client/**`、`crates/agent-runtime/**`、`crates/mcp-client/**`、
  `crates/fate-engine/**`、`crates/world-gen/**`、`crates/process-guard/**`、`apps/studio/src/**`（前端 TS）、
  `packages/contracts/**`、`tools/**`、`tests/**`、`justfile`、`docs/**`、`assets/**`。

## 2. 目标

用一句话写可观察结果：**给定 `data_dir` 与 `world_id`，`app_api::export::cards` 能把一份
`CharacterCardDraft` 落成独立目录 `<data_dir>/worlds/<world_id>/cards/character-<card_id>/`
（`card.json` + `manifest.json`），或把整份世界身份落成 `<...>/cards/world-card/`
（`world-card.json` + `manifest.json`）；同一份草稿在不同世界产出**逐字节相同**的 `card.json` 与**相同**
`card_id`；导出/导入/读取/幂等/篡改/版本五类行为各有稳定原因码；清单里**没有任何时间戳或世界 tick**；
桌面宿主有 5 条同名 IPC 命令可调用。**

### 对应 capability

- `CAP-079`：角色卡/世界卡、创建、导入、导出（本 job 的唯一交付目标；现状「部分」，缺口见 §6/§7）。
- `CAP-093`：世界导出的路径安全与清单写法（复用其规则与原因码词汇）。
- `CAP-097`：命盘导出（同形态先例，本 job 不改它）。

### 非目标

- **不做卡片 UI**：`apps/studio/src/**`（前端 TS）一行不改。宿主只多 5 条 IPC，`features/cards`、
  `characterCardStore.ts`、`worldCardStore.ts` 的前端实现不在本切片，缺口如实记录。用户影响：桌面端暂时没有入口，
  只能通过 IPC 或库调用触发。
- **不做卡片编辑（update/delete）**：只有 create / get / export / import。卡片 id 由内容派生（内容寻址），
  改一次内容就是一张新卡；「更新一张卡」需要先定「旧卡是否删除 / 是否保留历史版本」的语义，属独立决策。
- **不做资源引用**：`CharacterCard` 的字段是 `name / epithet / description / tags / being_id / created_by`，
  没有立绘、头像、外部资源引用字段。`docs/06-feature-matrix.md:198` 的最小验收含「资源引用」，本 job **未覆盖**，
  缺口列在 §7。
- **不做批量导出**：一次一张卡。批量（全角色、跨世界）需要先定配额与命名冲突契约。
- **不做世界卡的 `destination` 参数**：世界卡永远写它自己的世界目录（见 §5.3 偏差 D2）。
- **不升 `SchemaVersion`**：卡片是**派生旁路产物**，不进 `WorldState`，因此不触碰快照 schema（仍为 5）与
  世界导出格式（仍为 `.wcexport` v1）。集成测试用 `assert_eq!(app_api::SCHEMA_VERSION, 1)` 与
  `assert_eq!(world_store::SUPPORTED_SCHEMA_VERSIONS, [5])` 双向钉住。
- 不属于本批但发现的问题记录位置：`verification.md` 第 7 节「未验证与风险」。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/app-api/src/export/cards/**              （只修真实缺陷，不做风格重写）
crates/app-api/src/export.rs                    （只追加 re-export）
crates/app-api/tests/card_export.rs             （新增）
apps/studio/src-tauri/src/**                    （追加命令 + 测试）
jobs/JOB-0021-character-and-world-cards/**      （本文件与 verification.md）
```

实际触及：

```text
crates/app-api/src/export/cards/mod.rs          u-cards 主体；u-cards2 追加 CREATED_BY_* 的 re-export
crates/app-api/src/export/cards/schema.rs       u-cards 主体；u-cards2 只做 rustfmt（无语义改动）
crates/app-api/src/export/cards/artifact.rs     u-cards 主体；u-cards2 只做 rustfmt + 1 处 let-chain 折叠
crates/app-api/src/export/cards/ops.rs          u-cards 主体；u-cards2 只做 rustfmt + 2 处 let-chain 折叠
crates/app-api/src/export/cards/tests.rs        u-cards 主体；u-cards2 只做 rustfmt
crates/app-api/src/export.rs                    追加 CREATED_BY_AI / CREATED_BY_MANUAL / CREATED_BY_VALUES 的 re-export
crates/app-api/tests/card_export.rs             新增（12 条集成测试，只走公开 API）
apps/studio/src-tauri/src/lib.rs                追加 5 条 IPC 命令 + 5 个适配器 + 2 条宿主测试；更新头部冻结句与 snake_case 断言
apps/studio/src-tauri/Cargo.lock                由 cargo 自动更新（app-api 依赖边变化导致，非人工编辑）
jobs/JOB-0021-character-and-world-cards/contract.md      本文件
jobs/JOB-0021-character-and-world-cards/verification.md  验证记录
```

### Forbidden paths（即使相关也不改）

```text
crates/world-sim/**         （有并行单元在写；只读调用 Being / WorldState）
crates/model-client/**      （有并行单元在写）
crates/agent-runtime/**     （有并行单元在写）
crates/mcp-client/**        （有并行单元在写）
crates/world-store/**       （只读：WorldPaths / SqliteSaveSink / SUPPORTED_SCHEMA_VERSIONS）
crates/world-domain/**      （只读：WorldId / EntityId / Tick / Revision）
crates/fate-engine/**  crates/world-gen/**  crates/world-ai/**  crates/process-guard/**
apps/studio/src/**          （前端另派）
packages/contracts/**  docs/**  tests/**  tools/**  justfile  assets/**
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：**否**。
  - `SchemaVersion` **未升**，世界快照 schema 仍为 `5`（`world_store::SUPPORTED_SCHEMA_VERSIONS == [5]`，
    集成测试 `a_card_does_not_move_the_world_schema_version` 实测钉住）。
  - 世界导出格式（`.wcexport` v1）与命盘导出格式（`chart` v1）未动。
  - tick 顺序、RNG、`WorldState` 字段一律未动；卡片模块内**零时间调用**（无 `SystemTime`、无 tick 进产物）。
- 新增的是**旁路产物格式**：卡片清单 v1（`CARD_MANIFEST_SCHEMA_VERSION = 1`）与卡片文档 v1
  （`CARD_SCHEMA_VERSION = 1`）。与 `.wcexport` 清单**同族但不同 schema**（卡片清单的 `export_kind` 是
  `character-card` / `world-card`，不含快照文件）。共用同一份「逐文件 sha256 + 内容摘要」写法。
- `ApiError::ErrorCode` **未新增变体**：卡片全部稳定原因码走 `ApiError.details.reason`（`CARD_REASONS: [&str; 31]`
  闭集），`ErrorCode` 一律 `INVALID_ARGUMENT`。
- 新增公开面（冻结）：`app_api::export::cards` 的 6 个函数、6 个类型（`CharacterCard`、`CharacterCardDraft`、
  `CharacterCardReport`、`CharacterCardView`、`WorldCard`、`WorldCardReport`）、清单/文档/schema 常量与
  长度上限常量、31 条原因码闭集 `CARD_REASONS`、2 条警告码 `CARD_WARNINGS`；全部经 `export.rs:72-81`
  从 `app_api::export` 可取（`CREATED_BY_*` 三条是本单元补的 re-export）。
- 需要串行的其他 job：无。

## 4. 输入与约束

- 必读文档：`docs/06-feature-matrix.md`（CAP-079 / CAP-093 / CAP-097 行）、`crates/app-api/src/export.rs`
  （CAP-093 切片 A）、`crates/app-api/src/export/cards/**`、`crates/app-api/tests/fate_chart_export.rs`、
  `apps/studio/src-tauri/src/lib.rs`。
- 相关 ADR：无新增 ADR；沿用 CAP-093 的路径安全结论与 JOB-0020 的「派生视图不进状态」结论。
- 当前数据/快照版本：`SchemaVersion` 未变（本 job 不写状态）。
- 不可违反的不变量：
  1. **确定性**：同一 `(world_id, draft)` 的产物逐字节相同；清单里没有时间戳、世界 tick 或 per-call 状态
     （`creating_a_character_card_writes_exactly_two_files_and_a_timestamp_free_manifest` 用「键恰好 7 个」
     与「全文匹配 `\d{4}-\d{2}-\d{2}`」两条断言钉住）。
  2. **可移植性**：`card.json` 不含 `world_id`，因此同一草稿在两个世界字节相同、`card_id` 相同；
     跨世界差异只出现在 `manifest.json` 的 `world_id` 字段与由它参与的内容摘要里。
  3. **路径安全**：目录名只能由**解析后**的 `card_id`（32 位大写 base32，内容派生）与固定前缀生成，
     调用方字符串永不进入路径；复用 `paths::validate_relative` / `paths::ensure_artifact_directory`，
     并拒绝逃逸、软链、大小写冲突、超预算。
  4. **只读世界**：卡片只读最新**已提交**存档；从不写 `WorldState`、存档或索引。产物只在
     `<world root>/cards/` 下（`create_character_card` 的拒绝路径实测**不创建**世界目录）。
  5. **篡改可见**：清单的 `content_hash` 绑定 `export_kind + world_id + card_id + files[]`；
     `read_verified` 在**摘要校验之前**先做 schema 版本检查（集成测试用「坏版本 + 坏字节」双篡改证明顺序）。
  6. **禁碰他人代码**：`world-sim` / `world-domain` / `world-store` 只读调用，不改一行。
  7. **不升 `SchemaVersion`**，不重生成 `tests/kernel-vectors` / `tests/world-golden`。
- 未决事项及采用的默认（保守解释，均写入 `verification.md` 第 6 节）：
  - 「导入时要不要带目标世界？」→ **要**。卡是便携数据，「导入」必须指定导入到哪个世界；来源世界只体现在
    `warnings: ["card-from-another-world"]` 里，不构成拒绝。故宿主签名是 `import_character_card(world_id, source)`
    而非契约示例的 `import_character_card(source)`。
  - 「世界卡导出要不要允许指定目录？」→ **不允许**。`export_world_card` 的目录由解析后的 `world_id` 派生，
    宿主给 `destination` 只能在宿主侧重写产物契约，故宿主签名是 `export_world_card(world_id, summary)`。
  - 「`CREATED_BY_*` 常量算不算公开 API？」→ 契约把它们列为冻结公开常量，但 `u-cards` 只在私有模块
    `cards::schema` 里 `pub const`，未 re-export，外部**取不到**。按「冻结公开 API 必须可达」补 re-export
    （真实缺陷修复，非风格改动）。
  - 「卡 id 是否内容寻址？」→ 是。同一 draft 两次创建得到同一 `card_id` 且 `created == false`；改一个字节的
    `card.json` 在跳过摘要校验的变异下仍被 `card-id-mismatch` 拦下（见 `verification.md` M2），这是第二道防线。
- 安全能力：无新增权限位；卡片目录固定在世界目录内，不做任意路径写（导出的 `destination` 是显式选择的产物目录，
  且目标已存在**不同**产物时拒绝而不是覆盖）。
- 禁止引入的依赖/技术：不引入新 crate；卡片模块零 `std::time`；不用浮点进任何被哈希的结构。

## 5. 设计摘要

- 模块与依赖边：`app_api::export::cards` 是 `export` 的子模块，因此可复用
  `super::sha256_hex` / `super::paths` / `super::write_artifact` / `super::audit_error` 与
  `export::manifest` 的清单写法，不必放宽任何可见性、不必复制 CAP-093 的规则。无新 crate 依赖边。
- 状态写者：**无**。本模块不写 `WorldState`、存档或索引；`create/get/export` 全部只读最新已提交存档。
- 新命令/事件/proposal：宿主新增 5 条 IPC（§5.3）；无新事件、无新 proposal。
- 失败与降级：全部失败都有稳定原因码（§5.2），不静默降级；写入由 `write_artifact` 的 staging + rename 保证
  不会留下半个目录，写完立刻 `read_verified` 回读校验。
- 性能规模与最坏输入：单次操作 = 读一次最新存档 + 生成/解析两个小 JSON 文件。预算上限沿用 CAP-093 的
  `export::paths::MAX_FILE_BYTES`（512 MiB）/ `export::paths::MAX_TOTAL_BYTES`（2 GiB），超限返回 `too-large`。
- 回滚方案：删掉 `crates/app-api/src/export/cards/` 整个目录、`tests/card_export.rs`，以及 `export.rs` 的一行
  `pub mod cards;` + re-export 块、宿主 5 条命令与 handler 条目、`lib.rs` 头部句子与 snake_case 断言条目；
  产物只是磁盘上的独立目录，删除 `cards/` 不影响任何世界状态。

### 5.1 产物布局（唯一合法形状）

```text
<data_dir>/worlds/<world_id 32 hex>/cards/character-<card_id 32 base32>/
├── card.json          # CharacterCard 全字段（无 world_id）
└── manifest.json      # 7 字段清单：逐文件 sha256 + 内容摘要，无时间戳

<data_dir>/worlds/<world_id 32 hex>/cards/world-card/
├── world-card.json    # WorldCard 全字段（含 world_id / seed / generator_version）
└── manifest.json      # 同上，export_kind = "world-card"
```

`manifest.json` 字段（`#[serde(deny_unknown_fields)]`，**恰好 7 个键**，按字典序：
`card_id`、`content_hash`、`export_kind`、`files`、`generator_version`、`schema_version`、`world_id`）：

| 字段 | 值 |
|---|---|
| `schema_version` | `1`（`CARD_MANIFEST_SCHEMA_VERSION`） |
| `export_kind` | `"character-card"` 或 `"world-card"`（`CHARACTER_CARD_KIND` / `WORLD_CARD_KIND`） |
| `generator_version` | 世界的 `meta.generator_version`（规范十进制 `u32` 文本），原样保留 |
| `world_id` | 32 位小写 hex |
| `card_id` | 32 位大写 base32（内容派生的规范形式） |
| `content_hash` | `wccard/1\n` + `export_kind` + `\n` + `world_id` + `\n` + `card_id` + `\n`，后接排序后的 `<path>\t<sha256>\t<bytes>\n` |
| `files[]` | `{path, sha256, bytes}`，恰好一项（`card.json` 或 `world-card.json`） |

### 5.2 原因码闭集（`CARD_REASONS: [&str; 31]`，全部 `INVALID_ARGUMENT`）

| 码 | 触发条件 |
|---|---|
| `world-not-found` | `world_id` 不是 32 hex / 世界目录不存在 / 无已提交存档 |
| `being-not-found` | 草稿的 `being_id` 世界里没有（advisory 绑定不能凭空成立） |
| `card-not-found` | 目标卡目录不存在 / 没有 `manifest.json` |
| `card-name-empty`、`card-name-too-long`、`card-epithet-too-long`、`card-description-too-long`、`card-summary-too-long` | 文档字段长度/空值 |
| `card-too-many-tags`、`card-tag-empty`、`card-tag-too-long`、`card-duplicate-tag`、`card-control-character` | 标签与字符规则 |
| `card-created-by-invalid`、`card-being-id-invalid` | `created_by` 不在 `CREATED_BY_VALUES`；`being_id` 不是 26 位 base32 |
| `card-id-invalid`、`card-id-mismatch` | id 形状非法；文档内容重算出的 id 与声明的 id 不符 |
| `card-schema-version-unsupported` | 清单或文档 `schema_version` 超出本构建支持（**在文件摘要之前**判定） |
| `card-document-invalid`、`card-manifest-invalid` | JSON 解析 / 字段规则失败 |
| `card-content-hash-mismatch` | 清单 `content_hash` 与它自己的 `files[]` 不自洽 |
| `card-file-digest-mismatch` | 载荷字节数与清单 `bytes` 不符，或 sha256 与清单不符 |
| `card-file-set-mismatch` | 文件集不是恰好 `{manifest.json, 载荷}`，或清单指向的载荷缺失 |
| `card-world-identity-invalid`、`card-world-mismatch` | 世界卡的世界身份字段非法；导入时世界指纹（`world_id` + `seed` + `generator_version`）与目标世界不符 |
| `card-destination-not-writable` | 目标目录被普通文件/软链占用，或已存在**不同**卡片（绝不覆盖） |
| `path-escape`、`symlink`、`case-collision`、`too-large`、`not-a-directory` | 复用 CAP-093 的路径安全词汇 |

警告（不是拒绝）：`card-from-another-world`（导入的卡来自别的世界）、`being-not-in-world`（卡绑定的 being 不在本世界）。

### 5.3 宿主 IPC（`apps/studio/src-tauri/src/lib.rs`）

| 命令（逐字） | 参数 | 返回 |
|---|---|---|
| `create_character_card` | `world_id`, `draft` | `CharacterCardReport` |
| `get_character_card` | `world_id`, `card_id` | `CharacterCardView` |
| `export_character_card` | `world_id`, `card_id`, `destination` | `CharacterCardReport` |
| `import_character_card` | `world_id`, `source` | `CharacterCardReport` |
| `export_world_card` | `world_id`, `summary` | `WorldCardReport` |

五条命令都是薄适配器：`next_correlation_id()` → `data_dir_for_command()` → `lock_workspace()` →
`app_api::export::<同名函数>`；成功后打一行 `"<命令> ok correlation_id=…"`，失败走既有 `log_failure`
（`"<命令> failed code=…"`）。错误信封与既有 8 条命令（`get_app_info`…`export_fate_chart`）完全一致。

**偏差 D1**：`import_character_card` 比契约示例多一个 `world_id` 参数（理由见 §4 未决事项）。
**偏差 D2**：`export_world_card` 用 `summary: Option<String>` 取代契约示例的 `destination`（理由同上）。

### 5.4 行为提取表

| 来源证据（旧代码/测试） | 可观察行为 | 新契约/规则 | 测试 |
|---|---|---|---|
| `crates/app-api/src/export.rs:400 write_artifact`（CAP-093） | 目标已存在时拒绝，staging + rename | 卡片复用同一写入器 | 全部导出/导入正向测试 |
| `crates/app-api/src/export/manifest.rs:151 Manifest::compute_content_hash` | 内容摘要绑定 `files[]` | 卡片清单沿用同一写法（域分隔 `wccard/1`） | `a_manifest_whose_content_hash_does_not_bind_its_files_is_refused` |
| `export::paths::RejectReason::as_str()` | `path-escape`/`symlink`/`case-collision`/`too-large`/`not-a-directory` | 卡片直接使用这五个词，不新造 | `CARD_REASONS` 闭集 + `reason_error` 的 `debug_assert` |
| `crates/app-api/tests/fate_chart_export.rs`（JOB-0020） | 独立产物目录 + 清单 + 幂等 `created` | 卡片同形态，但清单 schema 不同 | 12 条集成测试 |
| `docs/06-feature-matrix.md:198` CAP-079 | 「schema 版本、资源引用、导出可重导入」 | schema 版本 ✅、可重导入 ✅、资源引用 ❌（见 §7） | — |

旧行为被有意放弃的部分：无（本 job 是纯新增路径，不改任何既有行为）。

## 6. 测试与验收

### 必须新增/更新的测试（实际交付）

- 集成（`crates/app-api/tests/card_export.rs`，**12 条**，只走公开 API，真写盘/真读回/真改字节）：
  1. `creating_a_character_card_writes_exactly_two_files_and_a_timestamp_free_manifest`
  2. `the_same_draft_in_two_worlds_yields_the_same_document_and_one_card_id`
  3. `creating_the_same_card_twice_is_idempotent_and_leaves_the_bytes_alone`
  4. `reading_a_stored_card_returns_its_document_and_its_binding`
  5. `exporting_a_card_to_a_chosen_directory_copies_the_canonical_bytes`
  6. `importing_a_card_from_another_world_copies_it_and_warns_about_the_origin`
  7. `a_hand_edited_card_document_is_refused_by_its_file_digest`
  8. `a_manifest_whose_content_hash_does_not_bind_its_files_is_refused`
  9. `a_manifest_from_a_newer_schema_is_refused_before_the_file_digests_are_read`
  10. `the_world_card_is_byte_stable_and_cannot_be_imported_into_another_world`
  11. `the_card_refusals_are_stable_reason_codes`（世界不存在 / being 不存在 / 卡不存在）
  12. `a_card_does_not_move_the_world_schema_version`（`app_api::SCHEMA_VERSION == 1` 且
      `world_store::SUPPORTED_SCHEMA_VERSIONS == [5]`）
- 宿主（`apps/studio/src-tauri/src/lib.rs`，**2 条**新增）：
  - `the_card_commands_stay_thin_adapters_over_the_app_api`：五条命令的参数形状、`data_dir_for_command`、
    `lock_workspace`、`app_api::export::<同名>` 逐一钉住（含 D1/D2 两个参数形状）。
  - `card_command_refusals_keep_the_api_reason_and_one_studio_line`：不存在的 `world_id` 下五条命令全部返回
    `ApiError`（`INVALID_ARGUMENT` + `reason == "world-not-found"` + correlation id 回传 + 恰一行失败日志），
    且**不 panic、不 unwrap、不创建世界目录**。
  - 同时扩展 `commands_with_multi_word_arguments_are_registered_under_snake_case_names` 的冻结尾串与名单。
- 边界/失败：未知世界、未知 being、未知卡片、坏字节、坏 `content_hash`、坏 `schema_version`（且证明先于摘要）、
  世界卡跨世界导入拒绝。
- 确定性/golden：不新增 golden；确定性由「两份产物逐字节比较」覆盖（测试 1/2/3/5/6/10）。
- 回放/存档：不适用——卡片不进存档。
- 权限/安全：复用 CAP-093 的 `paths` 单测；卡片侧通过「拒绝路径不创建目录」与「目标已存在不同产物则拒绝」覆盖。
- UI/E2E：**不做**（前端不在本切片）；宿主侧用 2 条测试代替。
- 性能：不做基准。

### 验收命令（从仓库根运行）

```powershell
$env:CARGO_TARGET_DIR='D:\WorldCreation\.tmp\target-cards2'
cargo check -p app-api
cargo test -p app-api --all-targets
cargo test -p app-api --test card_export
cargo clippy -p app-api --all-targets --all-features -- -D warnings
cargo fmt -p app-api -- --check
cd apps\studio\src-tauri; cargo test --all-targets; cargo clippy --all-targets --all-features -- -D warnings
cd D:\WorldCreation
cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json
```

每项的真实退出码与计数见 `verification.md` 第 3 节（不写「全绿」，写实测数字）。

### 完成定义

- 对应 CAP 有真实入口和证据：`app_api::export::cards::{create_character_card, get_character_card,
  export_character_card, import_character_card, export_world_card, import_world_card}`（库入口）+ 宿主 5 条 IPC；
  产物真实落盘并由 12 条集成测试逐字节断言。
- 无越界依赖，生成物无 diff：`boundary-check` `violations=0`。
- 涉及状态时 golden/replay/round-trip 通过：本 job 不涉状态；`SUPPORTED_SCHEMA_VERSIONS == [5]` 由测试钉住。
- 涉及 AI 时离线不阻塞 tick：不涉 AI。
- `verification.md` 已写实测/推断/未验证/偏差。
- 未完成项明确保留为后续 job：UI、卡片编辑、资源引用、批量导出、世界卡导入 IPC——逐条写在
  `verification.md` 第 7 节，不以 TODO 隐藏在代码里。

## 7. 风险与恢复

- 主要风险：
  1. **卡片 id 内容寻址被误解为「可变卡片」**。缓解：`create` 对同一 draft 返回 `created = false`（幂等），
     对改过的内容返回新 id；`card-id-mismatch` 会在文档被手改后立刻拒绝（变异 M2 实测）。
  2. **跨世界可移植性与「卡片属于某世界」的张力**。缓解：`card.json` 不含 `world_id`（可移植），
     `manifest.json` 含它（可追溯），导入别的世界的卡只发 `card-from-another-world` 警告而不是拒绝；
     世界卡则相反，`describes()` 三字段指纹不符即 `card-world-mismatch` 拒绝。
  3. **并行切片的 target 争用**。缓解：私有 `CARGO_TARGET_DIR='.tmp\target-cards2'`；宿主是独立 workspace，
     必须 `cd` 进去且不共享该 target。实施中确实遇到 `model-client` 的 `clippy::result_large_err` 冷启动红灯
     （他人在写的文件），见 `verification.md` 第 6 节 D7。
  4. **`u-cards` 被截断留下的门禁红灯**：`cargo fmt --check` 6 个文件、`clippy::collapsible_if` 3 处。
     已在本单元修掉（纯格式/等价折叠），并逐字节还原为「语义等价」状态；见 `verification.md` 第 6 节 D4/D5。
- 失败检测：任何一条门禁变红；`content_hash`、`card_id`、`directory` 都进日志与报告，支持粘贴比对。
- 回滚步骤：见 §5「回滚方案」。产物是纯派生目录，删除不影响世界状态。
- 备份/数据恢复：不需要。卡片不修改世界存档。

## 8. 交接

- 完成后哪些路径供下一 job 使用：
  - `app_api::export::{create_character_card, get_character_card, export_character_card,
    import_character_card, export_world_card, import_world_card}`
  - 类型 `CharacterCard`、`CharacterCardDraft`、`CharacterCardReport`、`CharacterCardView`、`WorldCard`、
    `WorldCardReport`；常量 `CARD_SCHEMA_VERSION`、`CARD_MANIFEST_SCHEMA_VERSION`、`CHARACTER_CARD_KIND`、
    `WORLD_CARD_KIND`、`CARD_FILE`、`WORLD_CARD_FILE`、`CARDS_DIR`、`CREATED_BY_MANUAL`、`CREATED_BY_AI`、
    `CREATED_BY_VALUES`；原因码 `CARD_REASONS`；警告码 `CARD_WARNINGS`。
  - 证据入口：`cargo test -p app-api --test card_export`（12 条，全部真写盘）。
- 下一 job 入口：
  - **卡片 UI 切片**：在 `apps/studio/src/**` 增加 `features/cards`，调用 5 条 IPC，展示
    `CharacterCardReport`（`card_id`、`created`、`warnings`、`directory`）；`WorldCardReport` 同理。
  - **资源引用切片**：给 `CharacterCard`/`WorldCard` 增资源引用字段需升 `CARD_SCHEMA_VERSION` 到 2，
    并同步 `CARD_REASONS` 与清单校验；届时旧卡按 `card-schema-version-unsupported` 被明确拒绝（已在
    `read_verified` 里先于摘要判定）。
  - **世界卡导入 IPC**：`app_api::export::import_world_card` 已实现且拒绝跨世界，宿主只需追加一条簿命令。
  - **卡片编辑/删除**：需要先定「旧卡是否保留历史」的语义。
- 若阻塞：无。本 job 未出现「必须进 `WorldState` 才能建卡」的情形，因此不构成阻塞项。