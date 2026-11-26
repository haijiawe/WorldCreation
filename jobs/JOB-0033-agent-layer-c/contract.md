# JOB-0033-agent-layer-c 契约

> 施工单元：`u-agent-c`；父任务：JOB-0033（Agent 层能力移植批次）。
> 本契约在开工前冻结；实测结果与偏差记入 `jobs/JOB-0033-agent-layer-c/verification.md`。

## 1. 身份与状态

- job_id：JOB-0033-agent-layer-c
- 状态：in_progress（代码与门禁已完成，判定 partial，见 verification §1）
- owner：u-agent-c（受 lead 委派）
- 开始日期：2026-11-17
- 依赖 job / 外部决策：`JOB-0011-agent-runtime`（本 crate 既有切片：capability / chat / content / scene / importer）、`JOB-0009-being-and-narrative`（CAP-078 的旧语义来源）。CAP-118 的 HTTP 路由由 app-api 侧单元负责，不在本 job。
- 是否可与其他 job 并行：yes；原因：只新增 4 个 src 模块与 4 个 tests，既有文件只动 `crates/agent-runtime/src/lib.rs` 的 8 处注册行；不触碰 `crates/world-sim/**`、`crates/app-api/**`、`apps/**`。
- 并行时不会触碰的其他 owned paths：`crates/app-api/**`、`apps/**`、`crates/world-sim/**`、`crates/world-domain/**`、`crates/mcp-client/**`、`crates/model-client/**`、`tools/**`、`tests/**`、`docs/**`、`README.md`、`justfile`、`assets/**`。

## 2. 目标

在 `crates/agent-runtime` 内提供两条**纯逻辑**能力，使调用方（未来的 app-api / studio 路由与世界接线）只靠传参即可完成：日常编年聚合与群聊轮次推进（CAP-078 的逻辑侧）、满意度提交校验与按时间窗统计（CAP-118 的逻辑侧）；任何时刻都不做 IO、不读系统时间、不新增依赖。

### 对应 capability

- `CAP-078`（日常编年、日志、聊天、群聊、Copilot）：本 job 只交付纯逻辑侧 —— `DailyChronicle`（按 tick 归并、条目有界、稳定排序）、`GroupChat`（成员/轮次/发言有界/离场/禁言状态机）、`CopilotGate`（提案 + 引用来源 + 越权即拒，复用 `CapabilityRegistry::adjudicate` 与 `CapabilityAuditLog`）。UI（`apps/**`）、路由（`crates/app-api/**`）、模型调用与离线模板渲染不在本 job。
- `CAP-118`（用户满意度反馈与统计）：本 job 只交付纯逻辑侧 —— `Rating`（1..=5 必填/范围）、`SatisfactionEntry`（封闭拒绝原因）、`SatisfactionLog`（有界环形存储、淘汰计数）、`SatisfactionWindow` + `SatisfactionStats`（调用方给 tick 区间，`count/mean/p50/p90/min/max/histogram`）。HTTP 路由、持久化、UI 不在本 job。

### 非目标

- 本批明确不做：HTTP/DB/文件持久化；`SystemTime` / `env::var` / 任何 IO；模型调用、prompt 组装、离线模板文案生成；群聊 UI 与 Tauri 命令；满意度面板；`apps/**` 与 `crates/app-api/**` 的任何改动。
- 不属于本批但发现的问题记录位置：`verification.md` §6 偏差 与 §7 未验证。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/agent-runtime/src/chronicle.rs
crates/agent-runtime/src/group_chat.rs
crates/agent-runtime/src/copilot.rs
crates/agent-runtime/src/satisfaction.rs
crates/agent-runtime/src/lib.rs        （仅新增 4 条 pub mod 与 4 条 pub use，共 24 行）
crates/agent-runtime/tests/chronicle.rs
crates/agent-runtime/tests/group_chat.rs
crates/agent-runtime/tests/copilot.rs
crates/agent-runtime/tests/satisfaction.rs
jobs/JOB-0033-agent-layer-c/contract.md
jobs/JOB-0033-agent-layer-c/verification.md
```

### Forbidden paths（即使相关也不改）

```text
crates/app-api/**
apps/**
crates/world-sim/**
crates/world-domain/**
crates/mcp-client/**
crates/model-client/**
tools/**
tests/**
docs/**
README.md
justfile
assets/**
D:\NPC/**（旧工程，只读取证）
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：no。新增类型没有被既有快照/事件引用；`Tick` 只作为入参；无 RNG。
- 若 yes：不适用。

## 4. 输入与约束

- 必读文档：`docs/06-feature-matrix.md`（CAP-078 第 203 行、CAP-118 第 233 行）、`docs/dependency-rules.json`（`agent-runtime` 的 `io_free: true`）、`docs/03-*.md` 落地表（由主理人更新，本单元不改）。
- 相关 ADR：0009 / 0011（CAP-078 与 CAP-118 的矩阵归属列）。
- 当前数据/快照版本：不涉及。
- 不可违反的不变量：
  1. 零 IO：不得出现 `std::fs` / `std::net` / `std::time::SystemTime` / `env::var`；`boundary-check` 的 `io-free scan agent-runtime: ... 0 io hit(s)` 必须保持 0。
  2. 时间由调用方以 `world_domain::time::Tick` 传入，存储由调用方持有；模块内部不读时钟、不落盘。
  3. 确定性：不得让 `HashMap` 迭代顺序影响输出；不用随机；排序键必须显式（`FactKind` 声明序 + `EntityId` + 文本）。
  4. 不新增 crate、不新增外部依赖（`tests/dependency_freeze.rs` 机器校验），不用 `unsafe`（crate 级 `#![forbid(unsafe_code)]`）。
  5. 每个错误码集合封闭（`const ALL`），每条都有测试证明可达。
  6. 每条有界集合必须真的拒或淘汰，且测试覆盖溢出策略。
- 未决事项及采用的默认：旧 TS 的 `rating` 夹取与 `comment` 截断要不要保留？默认**改为拒绝**（显式错误码），理由：静默改写用户输入会让统计与审计不可信；详见 verification §6。
- 安全能力：本 job 不声明新能力；copilot 的权限判定完全复用 `CapabilityRegistry` / `CapabilityAuditLog`。
- 禁止引入的依赖/技术：任何 IO 库、`rand`、`chrono`/`time`、依赖 `HashMap` 输出顺序、`unsafe`。

## 5. 设计摘要

- 模块与依赖边：`chronicle` / `group_chat` / `copilot` / `satisfaction` → `capability`（copilot）、`content::Source` + `Confidence`（copilot）、`importer::scan`（文本硬发现）、`plugin::ManifestErrorCode`（copilot 的 manifest 映射）、`world_domain::time::Tick`、`world_domain::id::EntityId`（chronicle 的 subject）。全部是 crate 内既有边，无新依赖。
- 状态写者：调用方。`DailyChronicle` / `SatisfactionLog` / `GroupChat` / `CopilotGate` 都是调用方持有的值；模块内无全局、无静态可变状态。
- 新命令/事件/proposal：`Fact`（编年条目输入）、`CopilotProposal` + `CopilotPermit`（提案与准入凭证）；不新增世界事件。
- 失败与降级：一切失败都是 `Result<_, XxxError>`，错误码封闭；拒绝时不改变状态（`record` / `submit` / `post` / `admit` 的失败路径均不写入）。copilot 的「未声明工具」不写审计（不伪造审计行）。
- 性能规模与最坏输入：chronicle `512` 条 entry × `16` facts；satisfaction `10_000` 条；group chat `256` 条消息、`16` 成员、`64` 轮。插入/淘汰为线性（`Vec::remove(0)` 是 O(n)，在 10k 上限下可接受，见 verification §8）。
- 回滚方案：删除 4 个 src + 4 个 tests 与 `lib.rs` 的 24 行注册即可回到 HEAD 状态；无数据迁移。

### 行为提取表（领域 job 必填）

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `apps/desktop/src/features/being/engine/chronicle/dailyChronicleService.ts` `recordAction` 的 `list.length > 200 → list.shift()` | 单日条目有硬上限，超出丢最旧 | `MAX_CHRONICLE_ENTRIES = 512`，满则淘汰最早 tick 并 `dropped += 1` | `entries_are_bounded_and_evict_the_oldest` |
| 同上 `DayEntry{hour,type,text,...}` 按 NPC 分桶 | 每个 NPC 有自己的日志 | `DailyChronicle::for_subject(EntityId)` 拒绝他者 fact（`WrongSubject`） | `a_subject_scoped_chronicle_refuses_another_subject` |
| 同上 `highlights: entries.slice(0,12)`、`templated()` 文案 | 编年对「代表性条目」有确定性选择，并有离线模板降级 | 本 job 只交付**排序后的条目与统计**（`entries_in` / `summary_in` / `by_kind`）；文案渲染留给表现层 | `facts_are_merged_per_tick_in_canonical_order`、`recording_order_does_not_change_the_bytes` |
| `apps/desktop/src/features/group/components/ChatSetup.tsx` 的 `participants.filter(!is_player).length < 2 → 拒绝` | 至少 2 位非玩家生灵才能开局 | `start()` 要求 Active ≥ `MIN_GROUP_ACTIVE_MEMBERS = 2` | `start_requires_two_active_members_and_only_from_the_lobby` |
| `GroupChatRoom.tsx` 的 `max_turns: 10`、`turn_number` | 轮次预算与发声顺序 | `max_rounds ∈ 1..=64`，超过预算 `Finished`；轮转按加入顺序在 Active 间进行 | `the_room_finishes_after_the_round_budget`、`turns_rotate_over_the_active_members_in_join_order` |
| 同上 `is_active`、离开/静音 UI 语义 | 非活跃成员不发言 | `MemberState::{Active,Muted,Left}`；muted/left 拒绝发言并把回合让出 | `a_muted_or_departed_member_cannot_speak_and_the_turn_moves_on` |
| `apps/desktop/src/features/copilot/tools/*` 执行器 | 工具调用受权限约束 | 只做 `CopilotGate::admit`：未声明→`UndeclaredTool`；`adjudicate` 任一 deny→`PermissionNotGranted`，且每条 outcome 都写审计 | `an_undeclared_tool_is_refused_without_fabricating_an_audit_event`、`a_denied_capability_is_audited_and_maps_to_the_manifest_code` |
| `apps/agent-os/src/api/routers/satisfaction.ts` POST 必填 `rating`（缺失 422） | 缺 rating 拒绝 | `SatisfactionEntry::new(.., rating: Option<u8>, ..)`：`None → MissingRating`，先于 session/comment | `entry_checks_the_rating_before_the_session` |
| 同上 `Math.max(1, Math.min(5, rating))` | 越界被夹取 | **改为**拒绝：`Rating::new` 只接受 1..=5，否则 `RatingOutOfRange` | `rating_accepts_exactly_one_through_five` |
| 同上 `comment.slice(0,200)` | 超长被截断 | **改为**拒绝：>200 字节 → `FieldTooLong` | `entry_validates_session_and_comment_bounds` |
| `apps/agent-os/src/api/state.ts:446` `SATISFACTION_MAX_ENTRIES = 10_000` + `splice(0, len-MAX)` | 有界环形，最旧先淘汰 | `MAX_SATISFACTION_ENTRIES = 10_000`，`record` 满则 `remove(0)` 且 `dropped += 1` | `store_evicts_the_oldest_entry_when_full` |
| 同上 GET `hours` 的 `filter(timestamp > cutoff)` | 按时间窗过滤 | `SatisfactionWindow` 半开 `[from, to)`，窗口由调用方给 tick；`stats_in` 单趟直方图 | `windows_are_half_open`、`adjacent_windows_tile_without_double_counting` |
| 同上 `avg_rating = Math.round(sum/count*10)/10` | 一位小数均值 | `mean_milli_rating = sum*1000/count`（整数定点，无浮点，可精确断言） | `statistics_are_exact_and_order_independent` |
| 旧工程未提供 | — | 新增 `p50` / `p90`（nearest-rank）与 `histogram[5]` | `percentile_uses_nearest_rank` |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：4 个 tests 文件共 44 个 `#[test]`（satisfaction 12、chronicle 9、group_chat 12、copilot 11）。
- 边界/失败：每条有界集合的溢出（chronicle 512/16、satisfaction 10_000、group 16/64/256）、每条错误码可达（`every_error_code_is_reachable` × 4）、校验顺序（rating→session、room→member→state→turn、applied→session→tool→grant）。
- 确定性/golden：`recording_order_does_not_change_the_bytes`（三种插入顺序 → `serde_json` 字节相同）；`statistics_are_exact_and_order_independent`（正序/逆序 → 相等 stats）。
- 回放/存档：`serde_round_trips_and_revalidates`（`SatisfactionLog` JSON round-trip 字节稳定 + 反序列化重新校验）。
- 权限/安全：copilot 的 3 条审计测试；文本硬发现（`ControlCharacter` / `ForbiddenMarkup`）4 条。
- UI/E2E：不做（非目标）。
- 性能（如有）：不做基准；上限规模记录在 verification §8。

### 验收命令（从仓库根运行）

```text
cargo test -p agent-runtime --all-targets
cargo clippy -p agent-runtime --all-targets --all-features -- -D warnings
cargo fmt -p agent-runtime -- --check
cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json
cargo test --workspace
```

全部在 `CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-agentc` 下执行；真实退出码见 verification §3。

### 完成定义

- 对应 CAP 有真实入口和证据：**部分满足** —— 纯逻辑入口有，路由/UI/持久化入口没有（见 verification §7）。
- 无越界依赖，生成物无 diff：满足（boundary-check 0 violation）。
- 涉及状态时 golden/replay/round-trip 通过：满足（字节稳定 + serde round-trip）。
- 涉及 AI 时离线和坏输出不会阻塞 tick：本 job 不调模型；坏输入全部返回封闭错误码。
- `verification.md` 已写实测/推断/未验证/偏差：满足。
- 未完成项明确保留为后续 job：见 verification §7。

## 7. 风险与恢复

- 主要风险：有界集合被静默放宽（变异 M1/M2/M4 证明测试能抓）；校验顺序被重构打乱（M3/M5 证明能抓）；未来有人把 IO/时钟塞进这 4 个模块（boundary-check 的 io-free 扫描兜底，但只是文本近似）。
- 失败检测：上述 5 条变异都在对应测试上红；门禁四条 + workspace。
- 回滚步骤：`git checkout -- crates/agent-runtime/src/lib.rs` 并删除 4 个 src + 4 个 tests（或 revert 本 job 的提交）。
- 备份/数据恢复：无持久数据。
- 需要人工确认的门：`docs/06` 的 CAP-078 / CAP-118 证据列需要主理人补本 job 的落地位置与 partial 判定。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`crates/agent-runtime/src/{chronicle,group_chat,copilot,satisfaction}.rs` 及 4 条 re-export；`crates/agent-runtime/tests/{chronicle,group_chat,copilot,satisfaction}.rs` 作为下游路由的测试范本。
- 下一 job 入口：`crates/app-api` 的满意度路由（CAP-118 的 HTTP 侧）与 studio/UI（CAP-078 的表现侧）需要各自 job；它们只应调用本 job 的纯逻辑 API，不应复制校验。
- 若阻塞：不阻塞；partial 是范围决定，不是失败。

## 9. 冻结契约

### 冻结常量

```text
chronicle:    MAX_CHRONICLE_ENTRIES=512  MAX_FACTS_PER_ENTRY=16  MAX_FACT_TEXT_BYTES=512
group_chat:   MAX_GROUP_MEMBERS=16  MAX_GROUP_ROUNDS=64  MAX_GROUP_MESSAGES=256
              MAX_GROUP_ID_BYTES=64  MAX_GROUP_NAME_BYTES=64  MAX_GROUP_TEXT_BYTES=1024
              MIN_GROUP_ACTIVE_MEMBERS=2
copilot:      MAX_PROPOSAL_SOURCES=8(=content::MAX_SOURCES)  MAX_PROPOSAL_ID_BYTES=64
              MAX_PROPOSAL_SUMMARY_BYTES=2048  MAX_PROPOSAL_TOOL_BYTES=64
              MAX_PROPOSAL_SESSION_BYTES=64
satisfaction: MAX_SATISFACTION_ENTRIES=10000  MAX_SATISFACTION_SESSION_BYTES=64
              MAX_SATISFACTION_COMMENT_BYTES=200  RATING_MIN=1  RATING_MAX=5  RATING_BUCKETS=5
```

### 冻结校验顺序

```text
SatisfactionEntry::new : rating(None→MissingRating; 越界→RatingOutOfRange) → session → comment
Chronicle::record      : wrong-subject → (tick 已有 entry ? 每 tick 16 上限 : 淘汰最旧 tick)
GroupChat::post        : state(Talking) → member 存在 → Left → Muted → 当前发言者 → 文本校验
GroupChat::start       : Finished → 非 Lobby → Active≥2
CopilotGate::admit     : applied → session → (Answer 直接放行) → tool 存在 → 已声明 → adjudicate 审计
```

### 冻结签名（下游只应依赖这些）

```text
Fact::new(tick: Tick, kind: FactKind, subject: EntityId, text: impl Into<String>) -> Result<Fact, ChronicleError>
DailyChronicle::{new, for_subject, record(Fact), from_facts(&[Fact]), entry(Tick),
                 entries_in(ChronicleWindow), summary_in(ChronicleWindow)}
SatisfactionEntry::new(tick, session, rating: Option<u8>, comment) -> Result<Self, SatisfactionError>
SatisfactionLog::{new, submit(..), record(SatisfactionEntry), stats_in(SatisfactionWindow),
                  entries, len, dropped}
GroupChat::{new(GroupId, Vec<GroupMember>, u32), join, start, post(&GroupId, Tick, text),
            mute, unmute, leave, close}
CopilotProposal::new(id, kind, summary, sources: Vec<Source>, tool: Option<String>) -> Result<Self, CopilotError>
CopilotGate::{new(CapabilityGrant), declare(&str, CapabilitySet), set_grant,
              admit(&CopilotProposal, &str, Tick)}
```

### 冻结错误码

```text
ChronicleErrorCode    7 条（ALL） chronicle_*     TooManyFacts 只在每 tick 上限触发
GroupErrorCode       17 条（ALL） group_*         MemberState / GroupState 各有自己的 ALL:3
CopilotErrorCode     13 条（ALL） copilot_*       PermissionNotGranted → ManifestErrorCode::PermissionNotGranted
SatisfactionErrorCode 8 条（ALL） satisfaction_*  TooManyEntries 只经反序列化到达
```

偏差记录：见 verification §6（含「session 过长改判 InvalidSession」「旧夹取/截断改为拒绝」）。
