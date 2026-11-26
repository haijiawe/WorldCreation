# R4（水文接入 world-sim）schema 影响面

> 只读分析。工作目录 `E:/GitHub/我的项目/WorldCreation-main`。
> 目标：把 `WorldState` 追加 `Hydro` 段、`SchemaVersion` 21 → 22 的全部代价先算清，供后续实现者直接照做。
> 所有行号取自本次分析时的仓库状态。

---

## 0. 一句话结论

这是一次**纯追加式布局变更**，代码本身只碰三个常量（其中一个是派生），但它会一次性打红四类基线：人口基线六臂哈希、物化哈希、kernel-vectors 的 4 行向量、以及 `card_export` 里那条「存档支持的版本必须等于仿真写出的版本」的绑定断言。**world-golden 不需要重钉**（它与 `WorldState` 无编译期依赖），UI 投影只有在 R4 顺带做 Hydro 读模型时才需要加第六层。`StateLens` **不需要新增**。

---

## 1. WorldState 追加字段会牵动什么

### 1.1 结构本体

`crates/world-sim/src/state.rs:145-189`，`WorldState` 共 **12 个字段**，声明顺序即 postcard 编码顺序：

| # | 字段 | 行号 |
|---|---|---|
| 0 | `meta` | 151 |
| 1 | `physical` | 153 |
| 2 | `ecology` | 155 |
| 3 | `economy` | 157 |
| 4 | `society` | 159 |
| 5 | `civilization` | 161 |
| 6 | `polity` | 163 |
| 7 | `narrative` | 165 |
| 8 | `system_state` | 167 |
| 9 | `material` | 170 |
| 10 | `rules` | 175 |
| 11 | `world_ruleset` | 188 |

新字段**只能追加在 `world_ruleset` 之后**（即第 13 个字段、索引 12）。理由写在 `state.rs:8-12` 与 `state.rs:147`：postcard 无字段标签，任何重排或插入都会让旧字节流按新布局错位解析，而不是干净地失败。

### 1.2 构造点：为什么追加字段不会炸编译

`WorldState { ... }` 在 `crates/` 下共 **136** 处匹配，其中真正的字面构造 **25** 处，**全部以 `..WorldState::default()` / `..Default::default()` 收尾**（抽查 `crates/world-sim/src/event.rs:161`、`crates/world-sim/src/systems/aging_system.rs:285`、`crates/world-sim/tests/common/mod.rs:97`）。所以追加字段只要求新类型 `impl Default`，不必逐处改构造。

这一点很重要：**字面构造不会因为缺字段而编译失败**，红的是基线与门禁。

> **复核订正（lead 实测）**：上面那句「编译不会拦住你」说得过宽。我往 `state.rs` 真加了一个 `pub probe_temp_field: u8` 之后跑 `cargo check --workspace`，**退出码 101**：
> ```text
> error: missing documentation for a struct field
> error: could not compile `world-sim` (lib) due to 1 previous error
> ```
> 也就是说：**缺字段确实不会红（`..default()` 那部分是判断对的），但新字段缺文档注释会红**——本 crate 开了 `missing_docs` 一类的 lint，在 `-D warnings` 下就是错误。所以准确说法是「会红，先红在文档注释上，补完注释才轮到基线」。这个顺序差别很实际：按原说法直接去改基线，会先撞上一个没预期的编译错误。

### 1.3 其他受影响的追加式边界

- `crates/world-sim/src/change.rs`：`Mutation` 的稳定码最大已到 **53**（`change.rs:1070` 附近，按 `=> N` 统计共 53 条）。若 R4 需要新的变更种类（如写水文状态），必须追加 54 起，不得复用。
- `Hydro` 段若含 `EntityId` 实体（水源、河段），要一并考虑 `WorldState::has_entity`（`state.rs:197-216`），否则以水文实体为 subject 的事件会被内核拒掉（该函数在 JOB-0118 已因同样理由补过物质六表）。

---

## 2. SchemaVersion 升级的连锁（哪个文件哪个常量）

| 文件 | 常量 / 位置 | 当前值 | 改法 |
|---|---|---|---|
| `crates/world-domain/src/version.rs` | `SchemaVersion::CURRENT` : 104 | `Self::new(21)` | → `Self::new(22)`；并在 :100-103 之后补一条 `* \`22\` — R4/` 的说明条目（现有注释逐条记录了 2/3/4/…/21 的理由） |
| `crates/world-store/src/snapshot.rs` | `SUPPORTED_SCHEMA_VERSIONS` : 82 | `&[21]` | → `&[22]`；并在 :51-81 的说明段补一条「`21` 是 `WorldState` 追加 `Hydro` 之前的布局，照例拒绝」 |
| `crates/world-sim/src/state.rs` | `STATE_SCHEMA_VERSION` : 89 | `world_domain::SchemaVersion::CURRENT.get()`（**派生**） | **不改**。:88 明确写着「布局变化必须 bump `SchemaVersion::CURRENT`，绝不改这个常量」 |
| `crates/world-sim/src/state.rs` | `MIN_SUPPORTED_STATE_SCHEMA_VERSION` : 98 | 派生自 `STATE_SCHEMA_VERSION` | **不改**。依旧「只支持当前版本，无迁移器」 |
| `crates/world-sim/src/state.rs` | `state_schema_supported` : 105-107 | 区间判据 | **不改** |

### 2.1 硬编码 21 的完整清单

全仓 grep `SchemaVersion::new(21)` / 裸 `21` 交叉核对后，**只有一处代码字面量**：

- `crates/world-domain/src/version.rs:104` — 唯一真源。

其余 `21` 的命中都无关（`crates/world-domain/src/units.rs:566` 的 `21.006` 摄氏度、`crates/app-api/src/approval.rs:743` 的 `at: 21`、`crates/app-api/src/advance.rs:29` 的 `~21.9 s`、`crates/app-api/tests/views_culture.rs:218` 的测试夹具等）。

**所有读侧都派生自常量，不会留下散落的 21**：

- `crates/world-store/src/snapshot.rs:499` 测试用 `schema()` 返回 `SUPPORTED_SCHEMA_VERSIONS[0]`
- `crates/world-store/tests/snapshot_container.rs:167-172` 的「未知版本」由 `max(支持的) + 1` 算出来
- `crates/world-store/tests/saves_sqlite.rs:389` 断言 `supported == SchemaVersion::CURRENT.get()`
- `crates/app-api/src/export.rs:332,338` 用 `SUPPORTED_SCHEMA_VERSIONS.contains(...)`

### 2.2 把两个常量绑在一起的那道门禁

`crates/app-api/tests/card_export.rs:849-853`：

```rust
assert_eq!(
    world_store::SUPPORTED_SCHEMA_VERSIONS,
    [world_sim::STATE_SCHEMA_VERSION],
    "the store supports exactly the schema the simulation writes"
);
```

`world-store` 不依赖 `world-sim`（`crates/world-store/Cargo.toml` 只依赖 `world-domain`），所以这个等式**只能由 app-api 的集成测试来钉**。它就是「只改一半」的探测器（见 §6）。

### 2.3 顺带发现的文档漂移（非门禁，但改到这里就该改）

`crates/world-store/README.md:71` 与 `:162` 仍写着 `SUPPORTED_SCHEMA_VERSIONS = &[1]`，已过期 20 个版本。AGENTS.md §5 要求「改到某个文件时顺手把过期描述改对」。

---

## 3. 要重钉的基线（逐个数出来）

### 3.1 kernel-vectors — **51 行，重钉 4 行**

文件 `tests/kernel-vectors/golden/kernel-vectors.txt`，共 **51 行**（1 行头 `kernel-vectors v1` + **50 条向量**）。

受 schema 影响的是第 **41–44** 行，共 **4 条**：

| 行 | 向量 | 为什么动 |
|---|---|---|
| 41 | `domain.envelope.command.json` | JSON 内嵌 `"schema_version":21` |
| 42 | `domain.envelope.command.blake3` | 上一行字节变了，摘要跟着变 |
| 43 | `domain.envelope.proposal.json` | 同上，JSON 内嵌 `"schema_version":21` |
| 44 | `domain.envelope.proposal.blake3` | 摘要 |

**不动**的相邻两族，别误改：

- 45 行 `domain.system_meta = id=1 stage=Sense cadence=4 parallel_safe=false`：描述符虽然用 `SchemaVersion::CURRENT` 构造（`tests/kernel-vectors/src/lib.rs:298`），但渲染格式串（`lib.rs:301-310`）**不打印版本**，所以不变。
- 46–51 行 `store.snapshot.*`：用 `Snapshot::new(payload, 5, Codec::Postcard)`（`lib.rs:317`）写死 5，与 `CURRENT` 无关。

重钉命令：`just kernel-vectors-update`（即 `cargo run -q -p kernel-vectors -- --write`），提交前逐行看 diff。

### 3.2 world-golden — **235 行 / 33 世界 × 7 字段，本次不需要重钉**

`tests/world-golden/golden/world-golden.txt` 结构：

- 第 1 行：`world-golden v1`
- 第 2 行：`world.dataset.content_hash = e8df3e69…`
- 第 3–233 行：**33 个世界 × 7 个字段 = 231 行**（字段：`output_blake3` / `generator_version` / `dataset_version` / `biosphere` / `civilization` / `narrative` / `feedback`）
- 第 234 行：`world.all.count = 33`
- 第 235 行：`world.archetypes.count = 11`

33 个世界 = 11 个 archetype × 3 个 seed（`…0001` / `…00ff` / `deadbeefcafef00d`）。

**为什么不动**：`tests/world-golden/Cargo.toml:13-24` 只依赖 `world-gen` / `world-domain` / `world-content` / `world-rng`，**不依赖 `world-sim`**；仓内 grep `world_sim|WorldState|materialise` 在该 crate 命中 **0** 次。被钉的是 `WorldOutput`（`crates/world-gen/src/output.rs:38-72`），与 `WorldState` 是两个类型。

**但两个前提会让它变**：

1. 若 R4 往 `assets/content/**` 加水文参数（流域、土壤初始含水量、降雨表），第 2 行 `world.dataset.content_hash` 必变，且 `crates/app-api/src/content/verify.rs:340` 也钉着同一个 `e8df3e69…`。
2. 若 R4 改动 `world-gen` 的 L2/L3 层（geology/climate 派生径流），`CURRENT_GENERATOR_VERSION` 与全部 33 世界的 `output_blake3` 一起动。

判断口径：**内容包或 generator 变 → 235 行里至少 34 行动（第 2 行 + 231 个摘要）；只往 `WorldState` 追加字段 → 一行不动。**

### 3.3 人口基线 — **6 臂，每臂 6 个必看字段，重钉 6 个哈希**

`tests/population/baseline.json`，共 **368 行**。

- 文件头：`job`（:2，当前 `"JOB-0120"`）、`reason`（:3，一整段变更史）、`measured_from`（:4）、`world`（:5-11：realistic_earth / seed 1 / 1000 beings / 1000 ticks / spawn=even）、`tolerance`（:12-46：alive_percent 2、births_absolute 3、deaths_percent 2.5、location_deaths_absolute 4、transport_percent 5、grain_absolute 40、frontier_share_percent 90、outside_frontier_absolute 2、trade_alive_delta_min 30、frontier_deaths_reduction_percent 10、tundra_deaths_reduction_percent 0、grain_percent 5、settlement_share_percent 20，每条带 `*_reason`）。
- `arms`：**6 臂**，起始行 `trade_off`:48、`trade_on`:93、`movement_on`:138、`world_live`:198、`forage_only`:253、`nature_live`:308。

每臂字段（以 `trade_off` 48-92 为准）：4 个开关 `trade`/`movement`/`forage`/`nature`、`alive`、`births`、`deaths`、`locations`、`tick`、`state_hash`、`deaths_by_location`（9 个地点）、`grain_by_location`（14 个地点）、`transport`（`burned`/`delivered`/`levy`/`shipped`）。

**必改的 6 个哈希**（行号）：58、103、163、223、278、333。

改法分两种，不要混：

- **纯哈希重钉**（水文在六臂世界里不改变任何计数）→ 只换 6 个 `state_hash`，并在 `reason`/:3 里写清「本批只动格式，计数逐字段比对未变」，附上六臂 `alive/births/deaths` 的逐位复核数字（这正是 JOB-0087 的先例）。
- **计数也动了** → 6 臂的 `alive`/`births`/`deaths`/`locations`/`deaths_by_location`/`grain_by_location`/`transport` 全要重测重写，且 `tolerance` 各带宽要重新论证（只能收紧，不能放宽以凑绿）。同时 `job` 字段改成新的批次目录名。

### 3.4 物化哈希 — **1 个常量**

- 定义：`crates/app-api/src/materialise.rs:1084-1085`
  `const REALISTIC_EARTH_SEED_ONE_STATE_HASH: &str = "a911ab49f4615c27fbcfe64890c857b91e91ed93b272f203a36dbdc1f40d2321";`
- 断言：`materialise.rs:1183-1191` `the_materialised_world_keeps_the_cli_recorded_state_hash`（该文件里只有这一处使用，:1189）
- 算法：`crates/world-sim/src/projection.rs:163-176` `state_hash` = blake3(postcard(WorldState))。**整个 `WorldState` 的字节都进哈希**，多一个字段必然换值。
- 重录方式（`materialise.rs:1020-1031` 记的同一入口）：`worldctl new --seed 1 --archetype realistic_earth`（不带 `--name`）。

### 3.5 其他把世界字节钉住的地方（确认过，不用动）

- `tests/performance/src/world.rs:114` 用 `try_state_hash` 但只在同一次运行内做自比对（`tests/performance/tests/harness.rs:270-278`），不钉跨批次常量。
- `tests/fault-injection/harness/src/main.rs:242-253` 用 `WorldState::default()` 造压力夹具，不钉哈希。
- `crates/app-api/tests/card_export.rs:840-845` 钉的是 `app_api::SCHEMA_VERSION = 1`（Studio 契约），**与 22 无关，别改**。

---

## 4. UI 投影要不要动

### 4.1 只在「R4 顺带交付水文读模型」时才动

`StateLayerKind` 现在有 **5 层**，顺序是契约（`state_view/mod.rs:82`：既有层不能被挤位，新层排最后）：

`crates/app-api/src/state_view/mod.rs` 需改 **6 处**：

| 位置 | 内容 |
|---|---|
| :66-77 | `enum StateLayerKind` 加 `Hydro` 变体 |
| :83-89 | `NAMES: [&'static str; 5]` → `[&'static str; 6]`，末尾加 `"hydro"` |
| :92-98 | `ALL: [Self; 5]` → `[Self; 6]` |
| :102-110 | `as_str` 加分支 |
| :138-146 | `view()` 加分支 `Self::Hydro => StateView::Hydro(hydro::build(state))` |
| :166-177 | `StateView` 枚举加变体（`#[serde(untagged)]`，靠字段形状区分） |

外加新建 `crates/app-api/src/state_view/hydro.rs` 与 `:38-53` 的 `pub mod` / `pub use`。

下游连带：

- `apps/studio/src-tauri/src/lib.rs:1075-1091` `state_view_sizes` 的 `match` 必须穷尽，否则编译不过（这是好事）。
- `apps/studio/src/state/client.ts:45-52` `STATE_LAYERS`（`as const`，5 项）、`:57-63` `StateViewBody` 映射、`:514+` `assertLayerBody` 的字段表。
- `apps/studio/src/state/StateViewPanel.tsx:61-65` renderers 映射、`:482-500` 的分派 `switch`。
- `packages/contracts/src/generated/bindings.ts` 是**生成物**：跑 `just generate`，再让 `just check-generated` 过。

### 4.2 保守建议

`docs/13` §7 R4 的出口是「1 年 365 天跑通 / 水账闭合 / 缺水事件可查 / 旧快照拒绝」。这四条**都不需要新图层**——「缺水事件可查」走的是 `Narrative` 现有的事件日志与 `entity_history`。把第六层留给 R6（供水网）更省一次生成契约与前端回归。若 R4 只追加字段而不做读模型，`StateLayerKind` 一行都不用碰。

---

## 5. StateLens 够不够用？——**不需要新增**

### 5.1 先纠正一个数字

`crates/world-domain/src/stage.rs:42-63` 的 `StateLens` 是 **10 个**，不是 9 个：`Meta`=0、`Physical`=1、`Ecology`=2、`Economy`=3、`Society`=4、`Civilization`=5、`Polity`=6、`Narrative`=7、`SystemState`=8、`Material`=9。`crates/world-domain/src/stage.rs:254` 有 `assert_eq!(StateLens::ALL.len(), 10)` 钉着。

`WorldState` 有 12 个字段而 lens 只有 10 个，本来就不是一一对应——lens 是**调度与评审用的粗粒度工具**（`stage.rs:39-41` 原文），不是字段镜像。

### 5.2 结论与依据

**不要为 Hydro 新增 lens**，理由三条：

1. `Physical` 的定义原文就是「Climate, terrain, geology, **hydrology**」（`stage.rs:45`）。水文从来就属于 `Physical` 的语义范围，加一个 `Hydro` lens 反而制造两个都能放水的桶。
2. `closed_enum!` 的数值是 wire 契约的一部分（`stage.rs:9-13`），追加变体虽然合法，但要同步 `stage.rs:254` 的 `len()` 断言、`docs/agent-map.md` 的 lens 列（生成物，`just check-repo-map` 校验），收益为零。
3. 现有 `HydrologySystem` 应声明：读 `[Physical, Meta]`（要拿时钟做多速率调度），写 `[Physical]`；若它发「缺水」事实，再加 `Narrative` 到写面。这与既有写 `Physical` 的系统（`agriculture_system.rs:75`、`land_system.rs:66`、`market_system.rs:61`、`population_system.rs:155`、`resource_system.rs:54-55`、`trade_system.rs:181`）的口径一致。

补充：lens 冲突检测只在 `parallel_safe` 参与时才报错（`crates/world-sim/src/registry.rs:108-135`），而本批 47 个系统全是 `parallel_safe: false`（`crates/world-sim/src/systems/mod.rs:442` 有断言）。所以新增 lens 连调度冲突都不会触发，纯粹是语义负担。

---

## 6. 最小改动路径（含哪一步会让门禁红）

前置提醒：R3 的 `world-hydro` **在仓库里还不存在**——`Cargo.toml:3-28` 的 workspace 成员里没有它，`crates/` 下 14 个 crate 也没有。R4 开工前必须先确认 R3 已落地，否则 `Hydro` 段无处取值。

推荐顺序（每一步都说明它会打红什么）：

| 步 | 动作 | 红/绿 |
|---|---|---|
| 1 | 在 `state.rs` 追加 `pub hydro: Hydro`（第 13 个字段，`world_ruleset` 之后）+ `Hydro` 结构体自身 | **红一条**：新字段缺文档注释（lead 实测 `cargo check` exit 101，`missing documentation for a struct field`）。补上 `///` 之后才真正什么都不红。**补完注释到第 2 步之间**才是那个危险的静默窗口，见 §7 |
| 2 | `version.rs:104` → `Self::new(22)` + 补注释条目 | **`crates/app-api/tests/card_export.rs:849-853` 立刻红**：`SUPPORTED_SCHEMA_VERSIONS` 还是 `[21]` ≠ `STATE_SCHEMA_VERSION = 22`。这道门禁就是为这一刻设计的 |
| 3 | `snapshot.rs:82` → `&[22]` + 补注释 | card_export 转绿；旧快照从此在头部被拒（`crates/app-api/src/export.rs:332`、`world-store` 的 `check_schema_version`） |
| 4 | `just kernel-vectors` | 第 41–44 行红 → `just kernel-vectors-update`，逐行确认 diff 只有 4 行 |
| 5 | 重录物化哈希 | `materialise.rs:1083` 那条测试红 → 用 `worldctl new --seed 1 --archetype realistic_earth` 取新值替换 :1085，并在 :1020-1082 的变更史里补一段 |
| 6 | 重钉人口基线 | `just test-population` 六臂 `state_hash` 全红 → 先逐字段核对计数是否变，再决定「只换哈希」还是「连计数一起改」，最后更新 `baseline.json` 的 `job`/`reason` 与 6 个哈希（:58/103/163/223/278/333） |
| 7 | （可选）UI 第六层 | 改 `state_view/mod.rs` 六处 → `just generate` → `just check-generated` 校验 `bindings.ts`；`apps/studio` 的 `client.ts`/`StateViewPanel.tsx` 跟改 |
| 8 | 收尾 | `just verify`（setup-check → check-generated → check-repo-map → check-boundaries → check-assets → kernel-vectors → world-golden → lint → test）；文档同步 `docs/13` §7 R4 状态、`version.rs`/`snapshot.rs` 注释、`crates/world-store/README.md:71,162` |

**关键顺序原则**：第 1 步必须单独成一次提交并与第 2、3 步连着走。把第 1 步留在树上过夜，就等于把一个没有任何门禁保护的布局变更放进了仓库。

---

## 7. 风险：只改一部分会怎样

**最危险的一种组合：改了 `state.rs`（追加字段）却没改 `version.rs`。**

此时 `STATE_SCHEMA_VERSION` 仍读到 21，`SUPPORTED_SCHEMA_VERSIONS` 仍是 `[21]`，两者一致，**所有版本门禁全绿**。后果是：

- 新写出的快照头部声明 21，但 payload 是 13 字段的新布局；
- 读回时头部校验通过，postcard 却按「13 字段」去解「声明为 21」的字节——**不会报错，会错位**。

这正是 `state.rs:68-73` 与 `version.rs:55-59` 反覆强调的那件事：postcard 是位置编码，旧 payload 用新布局读不会干净失败，而是把后一个字段的字节当成前一个的长度前缀。所以「旧快照必须被拒绝，绝不尽力解码」是这条不变式的全部意义。

其余部分改动的后果：

| 只改了 | 现象 |
|---|---|
| `version.rs` 改了、`snapshot.rs` 没改 | `card_export.rs:849-853` 红；且 `write_snapshot` 会拒绝写一个自己读不回来的 schema（`snapshot.rs:268`、`:282` 的文档承诺），保存路径直接失败 |
| 两个常量都改了、基线没重钉 | `just test-population` 六臂哈希红 + 物化哈希红。此时若有人「顺手」改断言或放宽 `tolerance`，就是 AGENTS.md §2.7 明令禁止的「改弱断言换绿灯」 |
| 追加了字段、`HydrologySystem` 却把读写声明成 `Physical` 之外的东西（或不声明） | 编译不红、门禁不红。lens 是评审工具不是借用检查器，这种腐化只能靠人看出来 |
| 只做了 Rust 侧、UI 第六层没做 | 无影响（第五层契约不变）；反过来先加 `StateLayerKind::Hydro` 再补 Rust 读模型则会让 `state_view_sizes` 的 `match` 编译不过——这是期望中的「编译器帮忙」。 |
| 内容包加了水文参数、`world-golden` 没重钉 | `just world-golden` 在第 2 行（`dataset.content_hash`）先红，但 `crates/app-api/src/content/verify.rs:340` 钉的同一个 `e8df3e69…` 会在 `just test` 里再红一次——两处必须一起改 |

---

## 8. 一句话交接

按 §6 的 8 步走，红的顺序是可预期的：先红 `card_export`（版本绑定），再红 `kernel-vectors` 的 4 行，再红物化哈希与人口六臂。`world-golden` 只在内容包/generator 变动时才动，`StateLens` 一行不用改，UI 第六层是可选的独立决定。
