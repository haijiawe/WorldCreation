# JOB-0009 心智与叙事 —— 验收记录

| 项 | 值 |
| --- | --- |
| 判定 | **部分**（第一批切片已交付；CAP-056/075/076/077 均判「部分」） |

> **绑定提交：`e78b3e4`**（"Land nine batches: model sidecar, universe, economy, society, cognition, fate, agent, training, release"）。
> §3 的数字是在该提交的工作树上跑出来的；四条收口门禁 —— `just verify`（exit 0）、`just test-replay`（exit 0，4 条金样）、`just test-fault-injection`（exit 0，3/3 窗口 PASS）、`just test-e2e-rebuild`（exit 0，新鲜度门禁通过、真实窗口 `list_worlds` 往返）—— 均在该提交上通过；整仓 `cargo test --workspace --all-targets` 为 1743 passed / 0 failed / 4 ignored。
> 若要在别的提交上引用本文数字，先在那个提交上重跑同一组门禁。任何后续改动（尤其 `crates/world-sim/**`、`crates/world-gen/**`、`crates/world-domain/**`、`assets/content/**`）都要求重跑并把新输出贴回来。

## 1. 结果

**第一批切片已交付**（CAP-056 部分 / CAP-075 部分 / CAP-076 部分 / CAP-077 部分）。

核心目标达成：**模型离线时世界照常推进**。`cognition_system`（id 15）为每个本 tick 还没有意图的 being
跑纯函数 `decide_intent`；`chronicle_system`（id 16）每 tick 至多追加一条结构化摘要。
`SchemaVersion` 由 4 升到 **5**（`Society.intents_decided_at`、`Narrative.minds`/`anchors`）。

| CAP | 判定 | 缺口 |
|-----|------|------|
| CAP-056 心智、记忆、情绪 | **部分** | 记忆有容量与淘汰、mood 是写入时重算的派生量；**无长期人格、无情绪影响决策**（mood 只被记录，不被读） |
| CAP-075 事件提案、意图、行动选择 | **部分** | 七级优先级的确定性决策已交付；**模型在线路径未接**（本批只做离线侧） |
| CAP-076 命运锚、转折点 | **部分** | `FateAnchor`/`AnchorKind` 有状态与决策优先级；**没有产生锚的机制**（无 `SetFateAnchor` 生产者） |
| CAP-077 编年史、摘要、可读叙事 | **部分** | 每 tick 一条 24 字节结构化摘要；**没有可读散文、没有 births/deaths 的生产者** |

## 2. 变更清单

新增：`crates/world-sim/src/cognition.rs`（822 行，`decide_intent` 七级优先级、`Mind`/`Memory`/`Mood`/`Goal`/
`FateAnchor`/`AnchorKind`、`MEMORY_CAP=32`、`has_food`、`derive_goal`、`observe_memory`、`mood_for`、`SYSTEM_COGNITION`）、
`src/systems/cognition_system.rs`（279）、`src/systems/chronicle_system.rs`（314）、
`tests/cognition.rs`（995 / 27 测试）、`tests/chronicle.rs`（331 / 8 测试）。

修改：`state.rs`（`Society.intents_decided_at`、`Narrative.minds`/`anchors`、`intent_decided_at()`、手写 `Default`）、
`change.rs`（`SetMindGoal` 序数 18、`PushMemory` 序数 19，六个 match 臂全扩）、
`applier.rs`（`SetBeingIntent` 双通道放行 1000 或 15、落地同时写 `intents_decided_at`、两个新变体校验、`require_being_alive` → `ApplyError::NotAlive`）、
`systems/mod.rs`（14 → 16 系统、`ALL_META` 16 条）、`lib.rs`（`pub mod cognition;` + re-export）、
`tests/registry_validation.rs`（`len()==16`、冲突集 40 → **43**）、
`tests/population.rs`（改用本地 14 系统 registry，见 §6.1）。

`tests/common/mod.rs` **未改**（`registry()` 仍是六系统，保住既有 hash 断言）。

## 3. 实测证据（主理人亲自复跑，`CARGO_TARGET_DIR=.tmp\target-main`）

| 命令 | 结果 |
|------|------|
| `cargo test -p world-sim --all-targets` | **315 passed / 0 failed**（15 target） |
| `cargo clippy -p world-sim --all-targets --all-features -- -D warnings` | exit 0 |
| `cargo fmt -p world-sim -- --check` | exit 0 |
| `cargo doc -p world-sim --no-deps` | exit 0，零警告 |
| `cargo run -p boundary-check -- --rules docs/dependency-rules.json` | `modules=24 … files_scanned=340 violations=0`；`io-free scan world-sim: 48 .rs, 0 io hit` |
| `cargo test -p world-domain --all-targets`（v5 后） | 78 + 5 passed |
| `cargo test -p world-store --all-targets`（v5 后） | 62 + 13 + 17 passed |
| `cargo test -p app-api --all-targets`（v5 后） | 70 + 2 + 12 + 11 + 8 + 19 + 21 = **143 passed** |
| `cargo run -p kernel-vectors -- --check`（重生成后连跑两次） | `OK … (3418 bytes, 44 vectors)`，`git diff --stat` = **5 insertions / 5 deletions** |
| `cargo run -p world-golden -- --check` | `ok: … (234 vectors, 33 archetype/seed worlds)`——**未变**（`WorldOutput` 不含 `SchemaVersion`） |

逐 target（我复跑）：lib 176 · applier_validation 4 · chronicle 8 · cognition 27 · determinism 3 · economy 13 ·
events 3 · population 16 · proposals 10 · registry_validation 10 · scheduling 3 · session_persistence 16 ·
society 20 · systems_load_bearing 2 · tick_outcome 4。

基线 272 → 315（+43：+8 lib 单测、+27 `cognition`、+8 `chronicle`）。

## 4. 行为覆盖

**决策表按顺序短路**（`the_decision_table_is_walked_in_order`）：死 → `Idle`；命运锚 `Doom` → `Rest`、
`Rise` → `Move`、`TurningPoint` → `Socialize`；`hunger ≥ 8000` 且本地有食 → `Forage`、无食 → `Move`；
`energy ≤ 2000` → `Rest`；`goal == Belong` 且同地存活 ≥2 → `Socialize`；否则 `Idle`。

**`cognition_system` 只为「本 tick 还没有意图」的 being 决策**：`Society.intents_decided_at` 记每个 being
最近一次意图被决定的 tick；已有同 tick 决策就跳过。这条是承重的——变异 2 证明删掉它会让模型提案被同 tick 覆盖。

**`chronicle_system` 每 tick 至多一条**：`narrative_system`（id 6，`CommitFacts` 更早）已发
`narrative.tick_digest` 时整轮 `Ok(())`；没有叙事系统时自己补发。摘要载荷固定 24 字节
（`tick(8) alive(4) births(4) deaths(4) accepted(4)`），**不开 RNG、不写散文**。

**记忆容量**：`MEMORY_CAP = 32`，写入超限时淘汰最旧；`PushMemory` 的 `salience` 校验 `≤ 10000`。
死者心智**保留不回收**（`minds.keys() ⊆ beings.keys()` 恒真），死者不再获得记忆。

**冲突集 43 条**逐条钉住（`assert_eq!(conflicts.len(), 43, …)` + 43 条 vec 字面量比对），
新增三条：`(DecideLocal, 3, 15, Society, WriteWrite)`、`(CommitFacts, 1, 16, Narrative, WriteWrite)`、
`(CommitFacts, 6, 16, Narrative, WriteWrite)`。第一条是 cognition↔movement 的真实串行事实，**保留不消除**。

**产品证据（单元报告，探针已删）**：

1. 200 tick 零 intake：`offline decisions over 200 ticks: 5264 non-idle, shapes=45 histogram={"forage": 2, "idle": 80, "move": 1, "rest": 71, "socialize": 5190}`
2. 同种子两跑：每 tick `state_hash` 相等，chronicle 的 `payload`/`event_id` 也相等
3. 10 000 tick：每个 mind `memory_count() == 32`、`latest().tick == Tick::new(9_999)`、`minds.len() == 3` 且全部 ⊆ `beings` 键
4. 迁移机制（JOB-0008 人口冲突的根因）：`records=404 alive=404 dead=0 at_farm=404 at_badlands=0 grain=Some(4109) memories=32 minds=404`
   —— 400 个荒地饥饿者全体走到农场，因此不再饿死

## 5. 确定性和恢复

`decide_intent` 是纯函数（只读 `WorldState` 的不可变视图，不读时钟、不开 RNG）；
`mood` 在 `SetMindGoal`/`PushMemory` 落地时由 `refresh_mood` 重算（幂等，同 in 同 out），
不新增 mutation，因此不产生额外写冲突。
`SchemaVersion` 4 → 5 后旧存档一律被拒（`SUPPORTED_SCHEMA_VERSIONS = &[5]`），无 migrator。
同种子两跑逐 tick `state_hash` 相等；10 000 tick 后记忆仍在上限内（有测试）。

## 6. 偏差

1. **`population.rs` 两个测试改用本地 14 系统 registry**（主理人裁决 B）：JOB-0009 的 `decide_intent`
   （饥饿且本地无食 → `Move`）加 `movement_system` 会把荒地 300 个饥饿者搬到农场并喂饱，
   使 `deaths > 0` 这类断言**不可能**通过。保留断言强度、换 registry，而不是弱化断言。
   迁移行为另建 `tests/cognition.rs` 用例钉住。这是**行为变化**而非测试退化，必须记在这里。
2. **`chronicle_system` 让位给既有 `narrative_system`**：契约原写「每 tick 一条摘要」，与 JOB-0004 的
   `narrative.tick_digest` 冲突；判定「已有就跳过」，由变异 3 证明该守卫承重。
3. **`mood` 是派生量**：契约禁止新增 mutation，故不做 `SetMood`，改为落地心智写入时重算。
4. **死者心智保留**：与「`Society.beings` 只增不删」同源，`minds ⊆ beings` 恒真。
5. **`being.born`/`being.died` 无生产者**：`population_system` 不在本切片可写范围，故摘要里的
   births/deaths 在真实运行中恒 0；字段结构与计数逻辑正确，但**没有数据来源**。这是当前最明确的功能缺口。
6. **`SYSTEM_COGNITION = SystemId::new(15)`**：与注册系统同号空间（1..=999），不再是 `>=1000` 的非注册通道；
   `applier` 的 `SetBeingIntent` 通道检查放宽为「intake(1000) 或 cognition(15)」。
7. **目录名用 `s9`** 而非契约写的 `b9`（避免与可能的 b9 agent 撞车）。

## 7. 未验证与风险

- **模型在线路径完全没碰**（属第二批）；「同 tick 谁先」只测了 cognition 让位方向。
- **`being.born`/`being.died` 没有生产者**（§6.5），摘要的两个字段在真实运行中是常量 0。
- 只跑了 `cargo check --workspace --all-targets` 与各 crate 的测试；**没有跑整仓 `cargo test --workspace`**
  （`tests/performance`、`tests/fault-injection/harness` 依赖 world-sim，行为变化可能影响其阈值——未测）。
- **人口曲线未被门禁复现**：本切片没有重跑 `.tmp\*\poprun` 的人口 harness；
  「迁移代替饿死」目前只有单元级证据（`records=404 alive=404 dead=0 at_farm=404`），
  与 JOB-0008 的 691/18/327 之间**没有可复现的对照实验**。
- 跨平台无取证（无 CI、无 WSL、无 docker）。

## 8. 安全与性能

`cognition` 与 `chronicle` 都零 IO（`io-free` 红线机器证明，48 个文件 0 命中），
无 `Instant::now`/`SystemTime`，无 `unsafe`。
`cognition.rs` 里 `decision table` 是 O(1) 逻辑，但整轮为每个 being 决策是 O(beings)；
`tests/cognition.rs` 27 个测试里最慢的 10 000 tick 用例约 17 秒（debug），不影响 C1 基线（release 另有基线）。

## 9. 关闭

允许后续 job 依赖：`decide_intent` 与 `Society.intents_decided_at` 已冻结，模型侧提案可与之共存（同 tick 由
`intake` 先落、cognition 让位）；`Narrative.minds` 可被 JOB-0013 的导出包携带。
**不得**据本文件把 JOB-0009 标为 completed——四张 CAP 都是「部分」。
回滚点：`05a1593`。

## 10. 变异证明

私有副本 `.tmp\s9-mut` + 私有 target `.tmp\target-s9-mut`，每条后 `cargo clean -p world-sim` 重建，
全部变异**可编译**。还原证明：504 文件清单 SHA-256 `ab28342e…`，基线时 repo == 副本，每次变异还原后逐字节相等。

| # | 变异 | 结果（原始失败文本） |
|---|------|----------------------|
| 1 | 关掉饥饿分支（`>=` → `> 100%`，永假） | 18 passed / **9 failed**：`a_hungry_crowd_migrates_instead_of_starving` → `the barren site must be empty once cognition can decide to leave it  left: 52  right: 0`；`hunger_outranks_exhaustion` → `left: Rest right: Forage`。finding：离线世界不再觅食，52 个饥饿者死在荒地上 |
| 2 | cognition 无条件覆盖（删 `intent_decided_at == Some(tick)` 跳过） | 26 / **1 failed**：`cognition must not overwrite an intent that was already decided this tick, but it proposed … SetBeingIntent { intent: Move }`。finding：同 tick 覆盖模型提案 |
| 3 | chronicle 每 tick 追加（删已存在摘要守卫） | 6 / **2 failed**：`tick 0 must carry exactly one digest, not zero and not two  left: 2  right: 1` |
| 4 | `decide_intent` 恒 `Idle` | 15 / **12 failed**：`the_decision_table_is_walked_in_order left Idle right Forage` 等 |
| 5 | only-when-empty（有任何意图就跳过） | 23 / **4 failed**：`an intent from an earlier tick must not freeze the being for good`；`after ten thousand ticks the log must be full, not empty  left: 1 right: 32` |
| 6 | `PushMemory` 不淘汰 | 25 / **2 failed**：`left: 40  right: 32`；`being AEAA… kept 10000 memories, above the cap of 32` |

变异 5 与变异 2 是一对：**过期的意图必须被替换**（变异 5 红），**但同 tick 的意图必须被尊重**（变异 2 红）。
只有两条同时成立，「模型说过的 tick 归模型、其余的 tick 归本地决策」才是真的。

## 11. 第二批：模型散文接入世界（旁路存储）—— 2026-11-17

第一批只做到「模型意图 → 提案 → 世界接受」。本切片补的是**模型产出的叙事文字**怎么落地。
架构裁定（主理人冻结，未复议）：`state_hash = blake3(postcard(WorldState))`，**模型自由文本永不进
`WorldState`**。世界状态里只留确定性事实（已接受/已拒绝、kind、主体指纹）；文字落在**旁路存储**
`(world_id, tick, sequence) → text + text_hash`，不进快照 payload、不进 `state_hash`。

### 11.1 接线方式

```
tick 之外（app-api）                      tick 之内（world-sim，未改动语义）
──────────────────────────────────        ────────────────────────────────────
AiPump::dispatch  → narrative_request     submit_proposal(envelope)
   ↓ 真实模型（JSON schema 约束）             ├─ 过期        → STALE_PROPOSAL
AiPump::drain     → parse_narrative_reply    ├─ 指纹不符    → STALE_PROPOSAL
   ↓ 解析成功 + 文本非空 + 过 schema          ├─ kind 未知   → INVALID_ARGUMENT
PendingNarrative{proposal_id, text}         └─ payload 畸形 → INVALID_ARGUMENT
   ↓ 与 ProposalEnvelope 按 proposal_id 配对
submit_narrated：
   session.submit_proposal(同一信封)  ← 世界先裁决
   if Accepted → NarrativeStore::append   ← 只有被接受才落文字
   else        → NarrativeAttach::refuse(world 的 code)，不落字
```

新增/改动文件（全部在写作用域内）：

| 文件 | 性质 | 作用 |
|------|------|------|
| `crates/world-store/src/narrative.rs` | 新增 | 旁路表 + `NarrativeRow`/`NarrativeStore`/`NarrativeError`，`NARRATIVE_SCHEMA_VERSION=1` |
| `crates/world-store/src/layout.rs` | 改 | `NARRATIVE_FILE="narrative.sqlite"` + `WorldPaths::narratives()`（独立文件，不动 save index/snapshot） |
| `crates/world-store/src/lib.rs` | 改 | `pub mod narrative;` + 再导出 |
| `crates/world-ai/src/narrative.rs` | 新增 | `parse_narrative_reply`（schema/大小/控制字符/intent 五道校验）、`narrative_request`（`json_schema=Some(...)`、`NARRATIVE_MAX_TOKENS=160`）、`NarrativeReply`、`NarrativeError` |
| `crates/world-ai/src/lib.rs` | 改 | `pub mod narrative;` |
| `crates/app-api/src/narrative.rs` | 新增 | `NarratedCandidate`、`NarrativeAttach`、`submit_narrated`（裁决先于落字） |
| `crates/app-api/src/ai.rs` | 改 | `AiPump.narrative`（默认 false）、`PendingNarrative` 队列、`drain_narrative`、`dispatch` 走 `narrative_request` |
| `crates/app-api/src/workspace.rs` | 改 | `pump_ai` 按 `proposal_id` 配对文字与信封、`OpenWorld.narratives` 懒开、`set_ai_narrative`/`narrative_report` |
| `crates/app-api/src/lib.rs` | 改 | `pub mod narrative;` + 再导出 |

关键约束的落地位置：

- **模型不是事实**：文字永不构造信封；信封只由 `proposal_from_response` 用同一 `BeingActionPayload`
  （18 字节，`payload.len() == BEING_ACTION_PAYLOAD_LEN`）生成，模型无法借文字扩大 payload。
- **先裁决后落字**：`submit_narrated` 里 `submit_proposal` 在前，`append` 只在 `Accepted` 分支。
- **默认关闭**：`AiPump.narrative=false`，所以 183 条既有测试的输出逐字节不变（11.6 给出证据）。
- **tick 内零 IO**：`NarrativeStore` 只在 `ai_world_turn`（app-api 的世界线程，tick 之外）打开，
  且只在确有文字时懒开；world-sim 一个字节未动。
- **不改快照格式**：`SUPPORTED_SCHEMA_VERSIONS` 与 `SchemaVersion` 未改，旁路表版本号
  `NARRATIVE_SCHEMA_VERSION` 独立，避免被读成快照版本。
- **隐藏思维链防护**：可用性判据是「解析成功 + 文本非空 + 过 schema」，不是 `FinishReason`
  （`FinishReason::Unknown` 在任何分支都不参与判断）；`proposal_from_response` 已有的
  `completion_tokens == 0 || text.trim().is_empty() → AI_EMPTY_COMPLETION` 仍是第一道闸。
  凭据只从环境变量读，未写入仓库/日志/夹具/错误消息（本切片没碰 anthropic 端点实现）。

### 11.2 真机一次真实往返（原始输出）

环境：`<legacy-repo>\apps\desktop\models\llama-server\llama-server.exe`（LM Studio b49650a，`version: 0.4.1-dev
(build 1, commit b49650a)`），cwd = 该二进制目录，`-ngl 0 -c 2048 --threads 4`，
模型 `D:\LM Moxing\hugging-quants\Llama-3.2-1B-Instruct-Q8_0-GGUF\llama-3.2-1b-instruct-q8_0.gguf`，
`/health` = `200 {"status":"ok"}`。测试：`crates/app-api/tests/narrative_real_model.rs`，
`#[ignore]` 门控，缺环境变量时 `exit(3)`（不是静默跳过）。

```
RUNNING real-model narrative test against http://127.0.0.1:18080 (llama-server=...llama-server.exe, gguf=...q8_0.gguf)
request: request_id=narr-real-1 max_tokens=160 schema=Some("being_narrative")
--- raw reply from the real model ---
{"intent": "idle", "text": "I am simply waiting for the hunger to drop."}
--- finish=Stop prompt_tokens=218 completion_tokens=22 total_ms=1467 request_id=narr-real-1 ---
validated: intent=Idle text_bytes=43
proposal: id=ai-0555675c171099ae6a82cea0d5152c9b subject=AEAAAAAAAAAAAAAAAAAAAAAAAB kind=being_action base_tick=4200 expires_at=4260 payload_len=18
submission: submitted=1 accepted=1 rejected=0 expired=0
attach: attached=1 refused=0 last_code=None
--- stored row ---
tick=4200 sequence=0 proposal_id=ai-0555675c171099ae6a82cea0d5152c9b subject=AEAAAAAAAAAAAAAAAAAAAAAAAB kind=being_action text_hash=53bd200e6165ecde8340952dd1399c250c4489f6b700a753ccf21926afaed9ed intact=true
text: I am simply waiting for the hunger to drop.
test a_real_model_sentence_lands_in_the_side_channel ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.49s
```

读法：真实模型的 43 字节散文经 `parse_narrative_reply` 校验后成为 tick 4200 的第 0 条旁路行，
`text_hash = blake3(text) = 53bd200e…`，而信封 payload 仍是 18 字节（**文字没有进信封，也没有进世界**）。
模型说的是「等饥饿消退」，语义上并不聪明（该 being 正饿），但这恰好是重点：**这是叙事附件，不是事实**，
世界对错由 world-sim 的规则决定，不由这句话决定。

**在最终树上复跑确认**（2026-11-17 01:32，同一台 llama-server，`temperature=0`）：回复逐字相同
（`{"intent": "idle", "text": "I am simply waiting for the hunger to drop."}`）、
`text_hash` 仍是 `53bd200e…d9ed`、`attached=1`、`intact=true`，只是 `total_ms` 由 1467 变 1505。
两次独立运行的散文与 hash 完全一致，说明这条链路在 `temperature=0` 下是可复现的。

### 11.3 四种拒绝路径

| # | 路径 | 触发方式（测试） | 稳定错误码 | 落字? |
|---|------|------------------|------------|-------|
| 1 | 过期提案 | 信封 `expires_at_tick < now`，`WorldSession` 先拒 | `STALE_PROPOSAL`（world-sim 既有码） | 否 |
| 2 | 重复提案 | 同一 `proposal_id` 第二次提交（`submit_proposal` 幂等返回首判） | `DUPLICATE_NARRATIVE`（旁路表 UNIQUE `(world_id, proposal_id)`） | 否（仍 1 行） |
| 3 | 超大 payload | 正文 4×`NARRATIVE_MAX_BYTES` | `NARRATIVE_TOO_LARGE`（world-ai，模型回复层面即拒，信封不产生） | 否 |
| 4 | 非法 schema | `{"intent":"forage"}` 缺 `text`、非 JSON、`text` 非字符串 | `NARRATIVE_SCHEMA_INVALID`（world-ai） | 否 |

四条都被拒且**不落字**；1、2 由世界/存储拒绝，3、4 在模型回复进入世界之前就被拒（此时仍提交确定性
`fallback_proposal`，世界不停摆）。原始 stdout 见 11.3.1。

#### 11.3.1 原始输出

```
cargo test -p app-api --test narrative -- --nocapture --test-threads=1
```
四条拒绝路径的原始 stdout（2026-11-17 01:29 采集，当次 `narrative` 10 passed / 0 failed）：

```
[refusal 1 expired/stale] code=Some("STALE_PROPOSAL") refused=1 attached=0 submission=submitted:1 accepted:0 expired:1 rows:0
[refusal 2 duplicate] code=Some("DUPLICATE_NARRATIVE") refused=1 attached=0 rows:1 text:"The first telling."
[refusal 3 too large] last_error=Some("NARRATIVE_TOO_LARGE") attached=0 store_file_exists:false
[refusal 4 schema invalid] last_error=Some("NARRATIVE_SCHEMA_INVALID") attached=0 store_file_exists:false
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

读法（四条各自证明了什么）：

1. `submission=submitted:1 accepted:0 expired:1` —— 信封确实**提交进了世界**，是世界侧判它过期
   （`expired` 计数而不是 `rejected`），`attached=0` 且 `rows:0` 说明旁路**一个字都没落**。散文没被拒绝，
   是**先被世界拒绝、于是根本没写**——顺序正确。
2. 第二次同一 `proposal_id`：世界侧对它幂等返回首判（`submitted` 不再增长），旁路表
   `UNIQUE (world_id, proposal_id)` 拒绝了第二行 → `DUPLICATE_NARRATIVE`，且 `rows:1`、原文仍是
   `"The first telling."`（第一段没被覆盖）。
3. `store_file_exists:false` —— 拒绝发生在模型回复进入世界之前（world-ai 层），连旁路文件都不曾被创建，
   同时确定性 `fallback_proposal` 仍然提交，世界不停摆。
4. 同上，缺 `text` 字段的回复被 `NARRATIVE_SCHEMA_INVALID` 挡在门外。

> 说明（重要，避免把环境问题当成能力）：第一次跑这段时出现 `5 failed`，失败集与变异①完全一致
> （`left: 1056 right: 1024`、`left: "AI_MALFORMED_JSON" right: "NARRATIVE_SCHEMA_INVALID"`）。
> 根因不是代码，是**变异①还原后 cargo 链接了变异期的过期 rlib**（文件 SHA-256 已逐字节还原，
> 但 mtime 与构建记录撞上，cargo 认为无需重编）。把三个还原文件的 mtime 显式刷新后重跑即 10/10 全绿。
> 教训：变异还原之后必须强制重建，否则「红」可能来自构建缓存而不是代码。

### 11.4 确定性不受污染

`crates/app-api/tests/narrative_determinism.rs`：同 world_id（0x7c）、同 world_seed（99）、同起始 tick
（1000）、两个 being（Ayla/Borin），逐 tick 各提交一条信封。两次运行唯一差别是旁路里有没有文字：
`off` 不打开旁路、`narrated` 每次接受后写一条。比较每 tick 之后
`Fingerprint::of(session.world()).to_hex()`（= `blake3(postcard(WorldState))`）。

断言三条：`attached_without == 0`；`attached_with == TICKS*2 == 24`；逐 tick 相等且整表相等。
另有 `the_hash_list_is_stable_across_repeated_runs` 防止「两次运行都恒定 → 比较无意义」
（断言相邻 tick 的 hash 必须不同）。

#### 11.4.1 两个 hash 列表

```
cargo test -p app-api --test narrative_determinism -- --nocapture --test-threads=1
```
原始输出（同 world_id=0x7c、同 world_seed=99、start_tick=1000、12 个 tick、两个 being，
`off` = 不开旁路，`on` = 每个被接受的提案都落一条散文）：

```
--- determinism: same seed, narrative off vs on ---
world_id=0x7c world_seed=99 start_tick=1000 ticks=12
tick   1001  off=e25eea8e7d17b098970cc479ccff2914f6eef244f468caaa48d1b826b69d25e9  on=e25eea8e7d17b098970cc479ccff2914f6eef244f468caaa48d1b826b69d25e9  equal=true
tick   1002  off=4706c4e227e53ca1d0030ced502580ee1b5b99ce7f21ad07ce6ac4f739a0a01e  on=4706c4e227e53ca1d0030ced502580ee1b5b99ce7f21ad07ce6ac4f739a0a01e  equal=true
tick   1003  off=d5e5ec402023d555b260dfe17921d667b6f6bbaa1193c77021398245452cf886  on=d5e5ec402023d555b260dfe17921d667b6f6bbaa1193c77021398245452cf886  equal=true
tick   1004  off=2edc0b20363caddabda1ee5e04625ab50dac8d80abefd747aad6c0b51e7ec000  on=2edc0b20363caddabda1ee5e04625ab50dac8d80abefd747aad6c0b51e7ec000  equal=true
tick   1005  off=7f5600841f91f0a4f6e0e08ced482afd4667b51b2ca6dcf8e6329e15b7e78028  on=7f5600841f91f0a4f6e0e08ced482afd4667b51b2ca6dcf8e6329e15b7e78028  equal=true
tick   1006  off=a23ed7c087c910bbf57e59d9f076c040d811e1ee6b04cc2379f36f7414119ca9  on=a23ed7c087c910bbf57e59d9f076c040d811e1ee6b04cc2379f36f7414119ca9  equal=true
tick   1007  off=e736cf0854087ea326610cf88b01b90ee66ed16e7a897103060be5f2e64bff64  on=e736cf0854087ea326610cf88b01b90ee66ed16e7a897103060be5f2e64bff64  equal=true
tick   1008  off=8b2720419ea3df03f3eee2a5286294e7cb5465d4a27d852d1876d967697e30ef  on=8b2720419ea3df03f3eee2a5286294e7cb5465d4a27d852d1876d967697e30ef  equal=true
tick   1009  off=8269d680244ab65bedd291f680c53f3193b20ac0452b0e1ceccac324b706c35e  on=8269d680244ab65bedd291f680c53f3193b20ac0452b0e1ceccac324b706c35e  equal=true
tick   1010  off=dd9695770ba87caa3c8b73304d1700bc023c8ba26e77288e913d8f01ad6b1fe5  on=dd9695770ba87caa3c8b73304d1700bc023c8ba26e77288e913d8f01ad6b1fe5  equal=true
tick   1011  off=813eff085206eb69344d262d07809eabaf431b6373d7a20cefac07628a5c8cb1  on=813eff085206eb69344d262d07809eabaf431b6373d7a20cefac07628a5c8cb1  equal=true
tick   1012  off=8039a06e02e8feebb17bfd0e83eaa90c8122bd58cb72e49f61625ae9bf71f6f0  on=8039a06e02e8feebb17bfd0e83eaa90c8122bd58cb72e49f61625ae9bf71f6f0  equal=true
test result: ok. 2 passed; 0 failed
```

12 个 tick 逐行相等，整表相等；`attached_without == 0`、`attached_with == 24`（2 being × 12 tick），
叙述运行的 24 条旁路行全部 `is_intact()`，非叙述运行**从未创建** `narrative.sqlite`。

**反向对照（让上面的相等不是空洞的）** —— `a_sentence_inside_the_state_would_move_the_hash`：
把 43 字节的句子塞进一份 `WorldState` 的**克隆**（`polluted.meta.name.push_str(text)`），
同一个 hash 函数、同一个状态对象，只差这句话：

```
--- red-line sensitivity ---
clean   state_hash=30d2296e4187935c9ac02b577e125bc6b76d1f8d187dbafa7351d56488a000a6
polluted state_hash=494604a6e23a0f3160b7b37f9cce99d6fb578e69183818c44d72d6f69c14cfea
same state object, only meta.name differs by 43 bytes
```

即：**文字一旦真的进了 `WorldState`，`state_hash` 当场就变**；而它现在不在里面，所以 12 个 tick 一模一样。
顺带一个结构性事实：`WorldSession` 只暴露 `pub fn world(&self) -> &WorldState`（`crates/world-sim/src/session.rs:580`），
**没有 `world_mut()`**，所以 `app-api` 即使想误写也拿不到可变世界——红线不只是纪律，也是 API 面。

注：该测试不依赖任何模型（旁路里的文字是测试自己构造的字符串），所以它证明的是**旁路写文字这件事**
不污染 `state_hash`；模型本身的不确定性不在比较范围内，也不需要——因为文字从不进 `WorldState`，
模型换了、回复变了，`state_hash` 的输入都不变。

### 11.5 变异证明

| # | 变异 | 状态 | 结果（原始失败文本） |
|---|------|------|----------------------|
| 1 | 去掉 schema 校验（`parse_narrative_reply` 直接返回原文 + intent） | **已执行，红** | `narrative`: `5 passed; 5 failed`；`a_reply_outside_the_agreed_schema_is_refused_and_falls_back` / `an_oversized_sentence_is_refused_before_it_reaches_the_world` / `the_four_refusal_codes_are_stable_strings` / `the_size_cap_is_measured_in_bytes_of_the_sentence_only` / `a_model_sentence_reaches_the_side_channel_only_after_the_world_accepts` 全红（`assertion left == right failed`，逐条 `narrative.rs:305/468/487/525/552`） |
| 3 | 旁路表主键 `(world_id,tick,sequence)` → `(world_id,sequence)` | **已执行，红** | `narrative_determinism`: `the_same_seed_produces_the_same_state_hash_list_with_and_without_prose` → `assertion left == right failed: the narrated run stores one sentence per being per tick  left: 2  right: 24`。**结论：tick 是承重列**，去掉后每 tick 的 `next_sequence` 都从 0 重来，第 2 个 tick 起每次写入都撞主键被拒（24 条只落了 2 条），文字互相覆盖/丢失 |
| 2 | 把文本塞进 `WorldState`（破坏红线） | **已执行，红（等价形式）** | `WorldSession` 只给 `&WorldState`，没有 `world_mut()`，而 `crates/world-sim` 不在本切片写作用域，所以无法把句子真的写进**运行中的**状态；改为把句子写进状态的**克隆**再比 hash：`a_sentence_inside_the_state_would_move_the_hash` -> `clean state_hash=30d2296e4187935c9ac02b577e125bc6b76d1f8d187dbafa7351d56488a000a6` vs `polluted state_hash=494604a6e23a0f3160b7b37f9cce99d6fb578e69183818c44d72d6f69c14cfea`（差 43 字节 -> hash 必变），测试通过；同时断言真实 session 的 `meta.name` 仍是 `"Determinism"`、重跑 hash 列表不变。**结论：只要句子进 `WorldState`，11.4 的逐 tick 相等立刻不可能成立**，红线机制有效。仍未证明的是「运行中通过公开 API 误写」这条路径——因为它**不存在**（无 `world_mut`），这本身是设计上的正面结论。 |

变异 1 与变异 3 的还原：`world-ai/src/narrative.rs` SHA-256 `6C3A5080…`、`world-store/src/narrative.rs`
`5DDE0057…`、`world-sim/src/session.rs` `C47F8501…`、`app-api/src/narrative.rs` `89ABC263…`，还原后逐字节相等。
（`session.rs` 与 `app-api/narrative.rs` 是为变异 2 做的改动，已在不可编译发生前还原并核对。）

### 11.6 偏差与发现

1. **临时目录名曾用时钟，被 boundary 抓到**：`crates/world-store/src/narrative.rs:558` 的
   `an_on_disk_store_survives_reopening` 用 `SystemTime::now()` 起唯一目录名，`boundary-check` 报
   `nondeterministic-clock`，`violations=1`。改为仓库既有惯例：模块内
   `static SCRATCH_COUNTER: AtomicU64` + `fetch_add(1, Ordering::Relaxed)`
   （与 `crates/world-store/src/snapshot.rs:70-71`、`:481-485` 一致），目录名 = `world-store-narrative-{pid}-{counter}`。
   重跑 `boundary-check: OK ... violations=0`、`cargo test -p world-store` 全绿。
   注：`tools/boundary-check` 是 Rust 包不是 python 脚本，正确入口是
   `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json`。
2. **旁路是独立文件 `narrative.sqlite`，不是 save index 里的表**：与存档生命周期解耦，丢散文不丢存档，
   也不碰 `saves/sqlite.rs` 的迁移与 pragma。代价：`docs/05` §9.1 的目录树没有这个文件（`docs/**` 不在
   写作用域），属需要回写的文档漂移。
3. **`AiStatusDto` / `AiPumpReport` 一个字段没加**（`studio-host` 依赖它们的形状）：叙事计数走
   `Workspace::narrative_report()` 新 getter，开关走 `Workspace::set_ai_narrative(bool)`。
4. **本文件 §1 的 CAP 编号与 `docs/06-feature-matrix.md` 不一致（旋转）**：§1 写「CAP-075 事件提案/
   CAP-076 命运锚/CAP-077 编年史」，而 matrix 是「CAP-075 命运弧/CAP-076 事件与叙事/CAP-077 Being 心智」。
   本文件 §11.8 一律按 **matrix** 判定，旧表未改（避免与第一批记录自相矛盾）。
5. **`narrative_real_model` 用 `#[ignore]` 而非「跳过并打印 OK」**：契约 §4.8 反对把「什么都没验证」
   变成绿勾；缺环境变量时 `exit(3)`，与 `model-client` 的真机测试同规。
6. **单 subject 单次调用：未改节流**。`AiPump` 仍是每 subject 每 tick 一个请求、`PROPOSAL_MAX_TOKENS`
   语义不变（叙事模式用 `NARRATIVE_MAX_TOKENS=160`）；没有并发多提案。

### 11.7 未验证与风险

- **变异 2 只做到「等价形式」**（见 11.5）：用状态的**克隆** + 一句话证明 `state_hash` 必变，而不是把句子真的写进运行中的 `WorldState`——后者在 `app-api` 里**没有入口**（`WorldSession` 只暴露 `&WorldState`，无 `world_mut()`），要造入口就得改 `world-sim`（不在写作用域）。因此「运行中误写」这条路径没有被实证地走通一次，只被 API 面本身挡住了。
- **没有第二个模型/第二个后端**：只用 llama-server b49650a + Llama-3.2-1B-Q8；Anthropic 端点的
  「隐藏思维链 → 200 + 空文本 + `output_tokens=0`」只靠既有 `AI_EMPTY_COMPLETION` 闸和「不看
  `FinishReason`」的代码约束保证，**没有真机复现**。
- **没有流式**：一次性 `complete`。
- **没有并发多提案/多 subject 同时出字**：测试都是顺序提交。
- **旁路无清理/保留策略**：`narrative.sqlite` 只增不删，没有 per-world 上限、没有随存档世代裁剪；
  长期运行会单调增长（已知风险，未实现）。
- **UI 未接**：`apps/studio` 不在写作用域，散文目前只能由代码/测试读取，没有界面入口。
- **整仓 `cargo test --workspace` 未跑**：本次只跑了自己写作用域内的三个 crate ——
  `app-api`（**196 passed / 1 ignored**，较基线 183 增 13：`narrative` 10 + `narrative_determinism` 3）、
  `world-ai`（112）、`world-store`（70+13+17+1 doctest）。原因：`world-sim` 全程由并发单元 u-nature
  施工（本次窗口内它至少两次把整树改到不可编译：`E0433 nature` 缺模块声明、
  `E0277 u32::from(FULL_SCALE_BP)`），全仓测试的绿/红不能归因于本切片，故不跑、不引用。
  本切片对 `world-sim` 的依赖是**只读的既有提案通道**（`submit_proposal`/`subject_fingerprint`/
  `Fingerprint::of`），没有改动它一行。
- **`text_hash` 无外部校验链**：只在本表内自证（`is_intact`），没有把 hash 写进任何可审计的外部账本。

### 11.8 CAP 判定（按 `docs/06-feature-matrix.md:78-80`，不因「接了」而给「已交付」）

| CAP | 矩阵当前 | 本切片后的诚实判定 | 剩下的缺口 |
|-----|----------|--------------------|------------|
| **CAP-075** 命运弧/天道/抉择/人生剧情 | 部分（缺口：没有任何产生锚的机制） | **仍为「部分」** | 叙事文字有了来源（每个被接受的 being 行动可带一句模型散文），但**没有命运锚**、没有弧线、没有抉择结构；散文与命运弧之间没有任何连接 |
| **CAP-076** 事件提案、律法提案、世界叙事 | 部分（缺口：律法提案与 `NarrativeLayer` 散文叙事未实现——`chronicle_system` 只写 24 字节摘要） | **仍为「部分」，但缺口性质变了** | 散文叙事**已落地为旁路**（`(world_id,tick,sequence)` + `text_hash`，只在 Accepted 后写），不再是「未实现」；但**律法提案仍完全没有**，`NarrativeLayer` 作为世界内可查询图层仍不存在（裁定散文不进状态，故永远不会是状态里的层），且无保留策略、无 UI 读取、无导出格式 |
| **CAP-077** Being 脑/记忆/知识/信念/情绪/目标/关系 | 部分（缺口：无长期人格、`mood` 不被读、无知识/信念表示、无关系图、无检索） | **仍为「部分」（本切片对这张 CAP 没有推进）** | 散文是**模型嗓音**，不是 being 的记忆：没有把文字写回 mind、没有检索、没有关系图、`mood` 仍未参与决策。本切片刻意不碰 world-sim 的心智结构 |

一句话：本切片把「叙事是附件、世界是账本」落地了，**只推进 CAP-076 的那一条缺口**，
且推进后仍不足以把它判成「已交付」。

### 11.9 关闭

**不得**据本文件把 JOB-0009 标为 completed——四张 CAP 仍是「部分」，CAP-076 的缺口只是换了一种形态。
可被后续 job 依赖的冻结面：`NarrativeStore` 的表结构键 `(world_id,tick,sequence)` 与 `(world_id,proposal_id)`
双唯一键、`NarrativeAttach`/`NarrativeError::code()` 的四个稳定码、`set_ai_narrative`/`narrative_report` 两个
`app-api` 新入口。回滚点沿用第一批：`05a1593`（本切片未提交，`git checkout` 即可丢弃）。

## 12. 架构裁定复议（2026-11-17 03:29，用户当面追问「这是前端看到的吗、标准做法是什么」）

§11 写的是「主理人冻结，未复议」。用户在 03:29 直接质询了这条裁定，所以它**已经复议过一轮**，
本节的结论取代 §11 里「未复议」四个字。

### 12.1 用户问到的三件事，与我的回答

1. **前端看到的是不是这个？** 不是。今天前端**看不到**这段文字：`world-store::NarrativeStore` 有
   `rows_for_tick`/`rows_for_world`/`count`/`contains_proposal`，`app-api` 的 workspace 持有
   `Option<NarrativeStore>` 并负责落文，但 **宿主没有任何读叙事的 IPC 命令**，`apps/studio/src/**`
   也没有界面。所以现状是「写进去了、谁也拿不到」。
2. **标准做法是什么？** 权威状态与表现层分离（事件溯源 / CQRS 的 read-model 一侧）：存档里存
   「某 tick 某主体做了某事并被接受」这类确定性事实；散文属于表现层，可缓存、可丢弃、可用另一个模型
   重新生成；两层靠 `(world_id, tick, sequence)` / `proposal_id` 对上；想「固化」就固化**哈希**，
   而不是固化正文（git 存 blob 的 sha256 是同一个套路）。
3. **为什么正文不能进 `WorldState`？** `state_hash = blake3(postcard(WorldState))` 是全仓确定性的地基。
   正文一进状态，同 seed 换机器或换模型版本就得到不同 hash → 回放对不上、存档不可交换、
   `tests/kernel-vectors`（44 条）与 `tests/world-golden`（234 条）全部要重生成、「同 seed 两跑相等」
   这条护栏直接失效。

### 12.2 我给出的三个方案与用户的裁定

| 方案 | 世界状态 | 旁路 | 代价 |
| --- | --- | --- | --- |
| **A** 只留「接受这件事」 | 无文本 | text + text_hash | 弱承诺：世界不为一句话背书 |
| **B** 把 `text_hash` 记进世界事件载荷 | 「接受 + 该文本的哈希」 | text | 可验证「旁路里这段就是当初那段」；仍是完全确定 |
| **C** 正文进 `WorldState` | 全部正文 | 不需要 | 回放/金样/CI 三处一起崩 |

用户回复：**「你看着搞，而且这一切都是文字可能会上UI」**——即交我裁量，并明确**文字要能被界面显示**。

### 12.3 我裁定的实施顺序（并说明为什么先做读路径、而不是先做 B）

1. **先做读路径（本裁定之后的第一个切片）**：`app-api` 查询入口 + 宿主 IPC 命令 + Studio 界面。
   理由：用户要的是「文字能上UI」。今天连一条读命令都没有，B 做得再漂亮也只是往一个没人能打开的
   抽屉里塞哈希。
2. **B 暂缓，代价已算清**：把 `text_hash` 放回世界事件载荷需要给 `WorldState` 加字段（或改既有
   payload 布局），而 postcard 编码是整段无标签的——**加一个字段会让所有历史的 `state_hash` 一起变**：
   44 条内核向量、234 条世界金样、`tests/population/baseline.json` 的两条臂（`adbbce2f…`、`f1c4521a…`）
   全部要重生成或重定基线，等于一次 `SchemaVersion` 5→6。我判断这个代价**现在不值**：读路径带来的
   用户可见价值大得多，而旁路表本身已经有 `text_hash` 且 `NarrativeRow::is_intact()` 会在读时重算
   校验——篡改能被发现，只是「世界」不为它背书而已。
3. **读路径要顺带把这件事说清**：界面上的散文必须标明它是**模型嗓音（旁路）**，不是世界状态。否则用户
   会以为改几句话就能改世界。

### 12.4 这一节的状态

- 已落地：`docs/05` §9.6「叙事两层契约（D-NARR-1）」把两层、键、拒绝码、读路径现状与「固化 hash 而
  非正文」的道理写成契约文本。
- **未落地**：读路径（app-api 查询 + 宿主 IPC + UI）与方案 B。两者都还没有代码，不得据本节勾掉任何 CAP。
- CAP-076 的判定**维持「部分」**：散文有落点、无读出口、无保留策略、无导出格式。

## 13. 数字漂移说明（绑定提交 `0ee27ae`）

本文件 §3 的 `world-sim` 数字（**315 passed / 15 target**）是 `e78b3e4` 上的实测值，此后 `world-sim` 被四个
job 继续改动，同一命令在今天的工作树上已不是这个数：

| job | 对 `world-sim` 的改动 | 之后实测 |
| --- | --- | --- |
| JOB-0014 | 新增 `trade_system`（id 17），补 `being.born`/`being.died` 生产者 | 334 passed |
| JOB-0018 | 新增 `nature_world_system`（18）/`nature_life_system`（19） | 436 passed / 17 target |
| JOB-0023 | `population_system` 生育前置、`movement_system` 的 `Forage`/`Socialize` 目的地 | **445 passed / 0 failed / 17 target** |

`just verify`、`just test-replay`、`just test-fault-injection`、`just test-e2e-rebuild` 四条收口门禁在
`0ee27ae` 上全部 exit 0；整仓 `cargo test --workspace --all-targets` 为 141 target / **2310 passed** / 0 failed / 8 ignored。
本 job 自己新增的 `tests/cognition.rs`（27）与 `tests/chronicle.rs`（8）在 `0ee27ae` 上仍然全绿，
`SchemaVersion` 仍为 5、`kernel-vectors` 仍 44 向量、`world-golden` 仍 234 向量——即 JOB-0009 引入的状态布局没有被后来的 job 改动。

§12 的三条裁定（散文不进 `WorldState`、`text_hash` 进事件载荷暂缓、先做读路径）在 JOB-0025 交付后**全部有代码支撑**：
读路径已通（`narrative_query` 第 15 条 IPC + Studio 面板），旁路与世界的边界由 `intact` 重算与「缺库即报错」守住。
