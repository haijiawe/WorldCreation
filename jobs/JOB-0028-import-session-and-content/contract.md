# JOB-0028 — Agent 层三条能力：导入、内容技能、会话与流式（CAP-090 / CAP-092 / CAP-100）

- 状态：completed（2026-11-17 交付；三条能力均判**部分**，缺的都是 IO/UI 那一层，见 `verification.md` §8）
- 归属能力：CAP-090（小说/文本/共享资料导入）、CAP-092（内容生成、连续性检查、研究、前端工具）、CAP-100（会话、消息、流式聊天）
- 上游依赖（已交付，不要改）：JOB-0009、JOB-0011（Agent 运行时骨架：12 步闸门、`CapabilityGrant`、`AgentTool`、`Schema`）
- 上游契约文本：`docs/dependency-rules.json` 的 `agent-runtime` 条目（`io_free: true`）、`docs/06-feature-matrix.md` 三条 CAP 行

## 1. 目标

三条能力在 `docs/06-feature-matrix.md` 里都登记为 Agent 层「未开工」，而 Agent 层是
`crates/agent-runtime`——一个在 `docs/dependency-rules.json` 里被标成 `io_free: true` 的 crate：
`boundary-check` 会扫描它的每一个 `.rs` 文件（含 `tests/`）并断言零 IO 命中。

所以本 job 的做法是**把纯逻辑做全，把 IO 留成明确缺口**，而不是为了「看起来做完了」去破坏 io-free 红线：

```
字节流 → 编码判定 → 危险体检 → 分块 → 部分失败报告        (CAP-090，纯函数，收 &[u8])
        工具 schema → 能力裁决 → 审计 → 结构校验 → 来源标注 (CAP-092，纯函数，收 &str)
        会话状态机 → 分片排序/去重 → 断流恢复 → 纯退避函数  (CAP-100，纯状态，不读时钟)
```

这三段都与既有做法一致：`mcp-client` 拿走全部 MCP 的进程/管道 IO，`agent-runtime/src/mcp.rs` 只做策略。

**这不是新 crate，也不是新框架**：三个模块接在既有的 `ToolRegistry`、`CapabilityRegistry`、
`CapabilityAuditLog`、`ManifestErrorCode`、`Schema` 上，复用它们已有的语义，不另造平行的词汇表。

## 2. 写作用域（严格）

可写：

- `crates/agent-runtime/src/importer.rs`（新增）
- `crates/agent-runtime/src/content.rs`（新增）
- `crates/agent-runtime/src/chat.rs`（新增）
- `crates/agent-runtime/src/lib.rs`（只加 `pub mod` 与 `pub use`，不改既有条目）
- `crates/agent-runtime/tests/import.rs`（新增）
- `crates/agent-runtime/tests/content.rs`（新增）
- `crates/agent-runtime/tests/chat.rs`（新增）
- `jobs/JOB-0028-import-session-and-content/**`

禁止：其它任何 crate、`crates/agent-runtime/Cargo.toml`（依赖清单是冻结的，见
`tests/dependency_freeze.rs`）、`crates/agent-runtime/tests/` 里的既有文件、`docs/**`、`README.md`、
`tools/**`、`justfile`、`apps/**`、`packages/**`、`tests/**`、`assets/**`。

## 3. 封闭码表（每条码有稳定字符串，不许自由文本）

### 3.1 CAP-090 `ImportErrorCode`（9 条）

| 变体 | 字符串 | 语义 |
| --- | --- | --- |
| `TooLarge` | `import_too_large` | 输入超过 `MAX_IMPORT_BYTES`（8 MiB），在解码前就拒 |
| `UnsupportedEncoding` | `import_unsupported_encoding` | 形状判定为 GB18030，但本 crate 没有 GB 解码器，**拒绝而不是猜** |
| `InvalidEncoding` | `import_invalid_encoding` | 既不是 UTF-8/UTF-16 BOM，也不像 GB18030 |
| `InvalidUtf8` | `import_invalid_utf8` | 防御码：`detect` 已证明是 UTF-8 才会走到这里，实际不可达 |
| `InvalidUtf16` | `import_invalid_utf16` | UTF-16 体长度为奇数，或存在未配对的代理项 |
| `ChunkLimitTooSmall` | `import_chunk_limit_too_small` | 分块上限 < `MIN_CHUNK_BYTES`（256） |
| `ChunkLimitTooLarge` | `import_chunk_limit_too_large` | 分块上限 > `MAX_CHUNK_BYTES`（256 KiB） |
| `TooManyChunks` | `import_too_many_chunks` | 分块数超过 `MAX_CHUNKS`（65536） |
| `RejectedContent` | `import_rejected_content` | 某个分块踩到策略拒绝的体检项；**只拒该块**，其余照收 |

### 3.2 CAP-090 `ImportFinding`（8 条体检项）

| 变体 | 字符串 | 硬拒（`HARD`） |
| --- | --- | --- |
| `ZeroWidth` | `import_zero_width` | 否 |
| `BidiControl` | `import_bidi_control` | 是 |
| `ControlCharacter` | `import_control_character` | 是 |
| `OverlongLine` | `import_overlong_line` | 否 |
| `ScriptInjection` | `import_script_injection` | 是 |
| `DataUri` | `import_data_uri` | 是 |
| `SuspiciousScheme` | `import_suspicious_scheme` | 是 |
| `ReplacementCharacter` | `import_replacement_character` | 否 |

### 3.3 CAP-092 `ContentErrorCode`（22 条）

| 分组 | 字符串 |
| --- | --- |
| 权限 | `content_permission_not_granted`（`manifest_code()` 映射到 `ManifestErrorCode::PermissionNotGranted`） |
| 注册/声明 | `content_tool_registration_failed`、`content_invalid_capability_declaration` |
| 入参 | `content_input_not_json`、`content_input_schema_invalid`、`content_input_too_long`、`content_invalid_session` |
| 工具 | `content_tool_not_registered`、`content_tool_failed` |
| 出参结构 | `content_output_too_long`、`content_output_not_json`、`content_output_not_object`、`content_output_missing_field`、`content_output_wrong_type`、`content_output_field_too_long`、`content_empty_text`、`content_too_many_sources`、`content_too_many_conflicts`、`content_malformed_confidence` |
| 内容安全 | `content_forbidden_markup`、`content_control_character` |
| 来源 | `content_unsourced_assertion` |

### 3.4 CAP-092 `ConflictKind`（2 条连续性冲突）

| 字符串 | 可判定子集 |
| --- | --- |
| `continuity_person_name_variant` | 同一位置的说话人名字相差一个字，或一方是另一方的前缀且多出 ≤2 字 |
| `continuity_timeline_regression` | 新文本的最大 `第N天` 小于既有文本的最大 `第N天` |

### 3.5 CAP-100 `ChatErrorCode`（12 条）

| 字符串 | 语义 |
| --- | --- |
| `chat_invalid_transition` | 当前状态不允许该迁移 |
| `chat_not_running` | 非 `Running` 状态收到分片 |
| `chat_delta_out_of_order` | 分片序号低于期望（防御码：已存序号恒连续，实际先命中 Duplicate） |
| `chat_delta_gap` | 分片序号跳过期望值 |
| `chat_delta_duplicate` | 该序号已存在（严格追加路径） |
| `chat_delta_conflict` | 同一序号来了不同内容（两条流） |
| `chat_delta_too_large` | 单分片超过 `MAX_DELTA_BYTES`（8 KiB） |
| `chat_too_many_deltas` | 分片数超过 `MAX_DELTAS`（4096） |
| `chat_ack_out_of_order` | 确认序号低于已确认序号 |
| `chat_ack_unknown_delta` | 确认一个尚未到达的序号 |
| `chat_too_many_parts` | 单条消息的 part 数超过 `MAX_PARTS_PER_MESSAGE`（32） |
| `chat_invalid_policy` | 重连策略参数越界 |

## 4. 冻结的对外形状（实现必须逐字对齐）

### 4.1 `importer`

```rust
pub struct ImportedText { pub text: String, pub encoding: TextEncoding, pub replaced_or_control_count: usize }
pub struct Chunk { pub id: ChunkId, pub text: String }
pub struct ChunkId(u32);                        // new(u32) / get() -> u32
pub struct ImportReport {                       // 部分失败
    pub encoding: TextEncoding,
    pub total_bytes: usize,
    pub accepted: Vec<Chunk>,
    pub failed: Vec<(ChunkId, ImportError)>,
}
pub fn detect(bytes: &[u8]) -> DetectedEncoding;
pub fn decode(bytes: &[u8]) -> Result<ImportedText, ImportError>;
pub fn scan(text: &str) -> ImportScan;
pub fn chunk(text: &str, max_bytes: usize) -> Result<Vec<Chunk>, ImportError>;
pub fn import(bytes: &[u8], policy: &ImportPolicy) -> Result<ImportReport, ImportError>;
```

不变式：`chunk` 之和**逐字节等于原文**；`detect` 的顺序是 BOM → 严格 UTF-8 → GB18030 形状 → Unknown
（顺序是保护，不是风格：GB18030 的字节文法与 UTF-8 有重叠，`looks_like_gb18030("中文".as_bytes()) == true`）。

### 4.2 `content`

```rust
pub enum ContentSkill { ContentGeneration, ContinuityCheck, ResearchAssistant, FrontendTools }
pub struct Confidence(u16);                     // 定点：10000 = 100%
pub struct Source { pub origin: String, pub confidence: Confidence }
pub struct Sourced { pub text: String, pub sources: Vec<Source> }
pub struct ValidatedOutput { pub skill: ContentSkill, pub text: String, pub sources: Vec<Source>,
                             pub conflict_count: usize, pub unsourced: bool }
pub fn validate_output(skill: ContentSkill, output: &str) -> Result<ValidatedOutput, ContentError>;
pub fn unsourced_indexes(items: &[Sourced]) -> Vec<usize>;
pub fn require_sources(items: &[Sourced]) -> Result<(), ContentError>;
pub fn check_continuity(existing: &str, incoming: &str) -> Result<ContinuityReport, ContentError>;

pub struct ContentRuntime { /* tools, capabilities, audit */ }
impl ContentRuntime {
    pub fn new(grant: CapabilityGrant) -> Result<Self, ContentError>;
    pub fn admit(&mut self, skill: ContentSkill, session: &str, tick: Tick) -> Result<(), ContentError>;
    pub fn run(&mut self, skill: ContentSkill, session: &str, tick: Tick, input_json: &str)
        -> Result<ValidatedOutput, ContentError>;
}
```

四个工具名固定：`content_generation`、`continuity_check`、`research_assistant`、`frontend_tools`。
`ContentSkill::capabilities()` 依次声明 `filesystem:scratch` / `filesystem:asset_read` /
`network:research.example.com` / `filesystem:asset_read`——**每个技能至少声明一条**，否则 `adjudicate`
返回空 Vec、一次审计都不会产生（这是「工具权限」这一列的证据基础）。

`run` 的顺序固定：JSON 解析 → `ToolRegistry` schema 校验 → 会话 id 校验 → `admit`（裁决 + 每条一个审计记录）
→ `tool.call` → `validate_output`。**坏入参不污染审计日志**（权限从未被尝试）。

### 4.3 `chat`

```rust
pub enum ConversationState { Idle, Running, Cancelling, Cancelled, Failed, Complete }
pub struct Conversation { /* state, BTreeMap<u64,String>, next_seq, acked, failure */ }
impl Conversation {
    pub fn cancel(&mut self) -> bool;                       // 幂等，一步到终态
    pub fn request_cancel(&mut self) -> Result<(), ChatError>;
    pub fn append_delta(&mut self, seq: u64, text: impl Into<String>) -> Result<(), ChatError>;
    pub fn deliver(&mut self, seq: u64, text: impl Into<String>)
        -> Result<DeliveryOutcome, ChatError>;              // 精确重复 → DuplicateIgnored
    pub fn ack(&mut self, seq: u64) -> Result<(), ChatError>;
    pub fn resume_from(&self, last_ack_seq: u64) -> Option<ResumeRange>;
    pub fn partial_text(&self) -> String;
}
pub struct ResumeRange { pub from: u64, pub to: u64 }
pub struct ReconnectPolicy { /* base_ticks, factor, max_ticks, max_attempts */ }
impl ReconnectPolicy {
    pub fn delay_ticks(&self, attempt: u32) -> u64;         // 纯函数，饱和乘 + 上限
    pub fn should_give_up(&self, attempt: u32) -> bool;     // attempt >= max_attempts
    pub fn backoff(&self, attempt: u32) -> Backoff;
}
pub enum Part { Text { text: String }, ToolCall { call: ToolCall }, ToolResult { call_id: String, text: String } }
pub struct ChatMessage { pub role: AgentRole, pub parts: Vec<Part> }
pub struct MessageLog { /* Vec<ChatMessage> */ }           // replay() 按消息序再按 part 序展开
```

不变式：`cancel()` 从任意状态出发都让 `is_terminal()` 为真；`BTreeMap` 保证重建文本与到达顺序无关；
`ReconnectPolicy` 不读时钟、不 sleep，退避序列在测试里可完全复现。

## 5. 硬约束

1. **io-free 不得破**：`cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json`
   必须仍报 `io-free scan agent-runtime: … 0 io hit(s)`（文件数从 37 涨到 43 是预期的）。
2. 不新增依赖（`tests/dependency_freeze.rs` 冻结了 `[dependencies]` 七项）；不 `unsafe`。
3. 不让 `HashMap` 迭代序影响结果：所有需要有序的计数用 `BTreeMap`，集合用排序后比较。
4. 不读时钟、不起进程、不读环境变量、不开 socket、不碰文件系统。
5. 基线不下降：`cargo test -p agent-runtime --all-targets` 施工前 **290 passed / 16 target**。
6. 不 `panic!`/`unwrap` 处理外部输入：坏输入一律走封闭码。
7. Markdown 交付物 UTF-8 无 BOM、LF、结尾有换行。
8. 私有 target：`D:\WorldCreation\.tmp\target-agentb`（**不要用 `.tmp\target-main`**，不删别人的 target）。

## 6. 验收（每条都有可复核证据，见 `verification.md` §4）

1. **CAP-090 编码**：UTF-8、UTF-8 BOM、UTF-16 LE/BE BOM 各解码成功且 BOM 被剥掉；GB18030 形状被识别但
   `UnsupportedEncoding` 拒绝；无 BOM 的 UTF-16 是**有记录的误判**（判成 InvalidEncoding），不是静默猜错。
2. **CAP-090 恶意内容**：零宽字符、双向控制符（U+202A..=U+202E、U+2066..=U+2069）、控制字符、超长无空格行、
   `<script`、活动 `data:` URI、自造协议各有一条断言，且计数可复现。
3. **CAP-090 大文件**：200 KiB 文本按 64 KiB 分成恰好 4 块，拼接**逐字节等于原文**；单行超限按字符边界切
   （CJK 每块 `chars * 3 == byte_len`）。
4. **CAP-090 部分失败**：一块带双向控制符、其余干净 → 其余块照收，失败块进 `failed` 并带 `import_bidi_control`；
   accepted/failed 的 id 恰好划分 `0..n`。
5. **CAP-092 工具权限**：`deny_all` 拒绝全部四个技能，`ContentErrorCode::PermissionNotGranted` 且
   `manifest_code() == Some(ManifestErrorCode::PermissionNotGranted)`（复用既有码，不另造）；
   窄授权只放行覆盖到的技能；每次裁决一条审计记录，`count_denied()` 与事件字段（session/tool/capability/tick/code）逐条对上。
6. **CAP-092 来源标注**：`{"text":"a draft","sources":[]}` 被**标记**为 `unsourced` 而不是被拒（草稿合法）；
   `unsourced_indexes` 精确指出第几条无来源，`require_sources` 报 `content_unsourced_assertion` 且 detail 含 `item 1`；
   `Confidence` 是 `u16` 基点，10001 被拒。
7. **CAP-092 坏输出**：11 种坏形状各命中一条封闭码；输出体/字段/来源数/冲突数/HTML 各有上限；12 个活动标记
   逐个被 `content_forbidden_markup` 拒绝；全程无 panic。
8. **CAP-092 连续性**：李明/李铭 → 1 条 `continuity_person_name_variant`；李明远→李明 算变体、李明→张三 不算；
   `第3天`→`第2天` → `continuity_timeline_regression`，detail 逐字为 `existing_day=3 incoming_day=2`；
   同样输入两次得到相等的报告（确定性）。
9. **CAP-100 取消**：遍历 6 个状态，`cancel()` 后 `is_terminal()` 恒真；第二次/第三次 `cancel()` 返回 `false`
   且不再改状态（幂等）。
10. **CAP-100 分片**：跳号 → `chat_delta_gap`；重号 → `chat_delta_duplicate`；乱序/超长/超量各有码；
    `partial_text()` 与 `rebuilt_partial_text()` 相等。
11. **CAP-100 断流恢复**：已收 0..3、ack 1 → `resume_from(1) == ResumeRange { from: 2, to: 3 }`；
    ack 到最新 → `None`；重复投递 `deliver` → `DuplicateIgnored` 且 `delta_count` 不变；同序号不同文本 →
    `chat_delta_conflict`；「干净流」与「重发流」最终 `Conversation` 相等。
12. **CAP-100 重连**：默认策略延迟为 `[1,2,4,8,16,32,64,64]`；`delay_ticks(u32::MAX) == 64`（有界，不挂）；
    `should_give_up(4)` 在 `max_attempts=4` 时为真；非法策略参数一律 `chat_invalid_policy`。
13. **part 顺序可回放**：`MessageLog::replay()` 按消息序再按 part 序展开，两次同样构造的日志相等。
14. **门禁**：四条全绿（见 §3 表），`io-free scan agent-runtime: 43 .rs file(s) … 0 io hit(s)`。
15. **变异**：≥5 条真变异、全部真红、附原始失败文本；三条能力各至少一条，其中「去重」「分块守恒」
    「双向控制符检测」这三条看起来最像装饰的守卫必须各有一条。

## 7. 非目标（本 job 明确不做）

1. **不做任何 IO**：不读文件、不 watch 目录、不连云端、不开 socket、不起进程、不读时钟。
   `decode` 收 `&[u8]`、`scan`/`chunk` 收 `&str`——文件从哪来是本模块**故意不知道**的事。
2. **不解码 GB18030**：没有 GB 表就不猜，返回 `UnsupportedEncoding`；要真支持需引入解码依赖，
   那是需要主理人单独批准的依赖变更。
3. **不调用模型**：`content_generation` 返回带风格标签的确定性占位文本，`research_assistant` 只转发
   调用方已经收集好的来源。真实生成/检索属于 `model-client` 与网络层。
4. **不持久化**：没有会话表、没有消息表、没有导入记录表。`MessageLog` 是内存结构。
5. **不做 UI**：Studio 的导入页、聊天面板、研究引用展示都不在本 job；本 job 只出契约与纯逻辑。
6. **不做完整性/加密**：导入不做哈希校验与去重指纹（那是 world-store 的职责域）。
7. **不碰 `docs/**`**：`docs/06` §1.1 的三行、`docs/03` 的批次表与落地表由主理人同步
   （清单在 `verification.md` §7）。
