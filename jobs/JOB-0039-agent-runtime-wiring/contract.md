# JOB-0039 — 把 `agent-runtime` 接进产品路径：审批队列的窄接口

| 字段 | 值 |
|---|---|
| 状态 | `completed（判定 **partial**）` |
| 施工 | 主理人（lead）直接施工 —— 2026-11-18 |
| 施工单元 | 无。五个接替单元（`u-agent-wire`、`w2`、`p2`、`u-approval-api`、`uq1`）全部在启动后数秒内失败、零写入；本 job 由我亲手完成 |
| 归属 job | JOB-0037（审批队列本体）、JOB-0022（MCP）、JOB-0028（Agent 层 B）的上游 |
| 可选依赖（OPEN-22） | `docs/09-open-decisions.md` 的 **OPEN-22**，本 job 把它从「未决」推进到「已决（第一半）」 |
| 回滚点 | `6b69d04` |
| 是否可与其他 job 并行 | **否** —— 独占 `crates/app-api/Cargo.toml` 与 `src/lib.rs` 的模块表 |

## 1. 为什么需要这个 job

`agent-runtime` 是一个被完整测试的库：30 个源文件、471 条测试，2026-11-17 的可达性审计
（`jobs/JOB-0040-crate-reachability-audit/verification.md`）证明它是 **UNREACHABLE LIBRARY**
——全仓没有任何 `Cargo.toml` 依赖它，也没有任何产品路径的源码引用它。后果不是「少了一个
功能」，而是**它里面的每一个能力在产品里都不存在**：工具注册表、ACL、预算、能力审计、
MCP、剧本、编年、群聊、Copilot、满意度、导入、会话流式。

所以本 job 的目标不是「加一个 UI」，而是**先把这条路打通**，并让它只走一条受控的窄缝。

## 2. OPEN-22 的裁定（本 job 落地的那一半）

`docs/09` OPEN-22 的默认方向是「`app-api` 依赖它并建窄接口，**不由 UI 直接驱动**」。本 job
按此执行：

- `crates/app-api/Cargo.toml` 新增依赖 `agent-runtime`（`docs/dependency-rules.json` 早已
  在 `app-api` 的 `allowed_dependencies` 里声明这条边，所以不需要改规则文件）；
- 新建 `crates/app-api/src/approval.rs` 作为**唯一的**窄接口；
- **UI 仍然一行不碰 runtime**：宿主与前端都只看 app-api 的 DTO。

**未决的部分（留着，不许假装已决）**：`agent.sqlite` 还没有宿主。`docs/01` §6.2/§6.3
描述的 run/plan/tool/approval/trace 持久化在代码里不存在，`database-ownership` 也没有它的
owner。持久化切片落地时必须在 `docs/dependency-rules.json` 指定唯一 owner —— 候选是
`app-api`，因为它是目前唯一持有 runtime 的 crate。

## 3. 冻结的接口（`crates/app-api/src/approval.rs`）

### 3.1 常量

| 常量 | 值 | 含义 |
|---|---|---|
| `DEFAULT_APPROVAL_LIMIT` | `200` | 请求不带 `limit` 时的页大小 |
| `MAX_APPROVAL_LIMIT` | `1000` | 页大小上限；越界**夹取**不报错 |
| `APPROVAL_TOOL_NAMES` | 7 个名字 | 可被请求审批的工具名**编译期白名单** |
| `REASON_UNKNOWN_TOOL` | `"unknown-tool"` | |
| `REASON_UNKNOWN_SCOPE` | `"unknown-scope"` | |
| `REASON_EMPTY_WINDOW` | `"empty-window"` | |
| `REASON_UNKNOWN_DECISION` | `"unknown-decision"` | |
| `REASON_UNKNOWN_DENIAL_REASON` | `"unknown-denial-reason"` | |

`APPROVAL_TOOL_NAMES` 的 7 个名字是 `echo`、`spawn_entity`（`agent-runtime/src/tool.rs` 的
只读与世界写参考工具）、`content_generation`、`continuity_check`、`research_assistant`、
`frontend_tools`（内容技能）、`fetch_url`（能力审计钉住的网络工具）。

### 3.2 四个 wire 类型

```rust
pub struct ApprovalSubmitRequest { tool: String, granted_at: u64, expires_at: u64,
                                   scope: String, note: String }
pub struct ApprovalDecideRequest { id: u64, decision: String, at: u64, reason: Option<String> }
pub struct ApprovalRequestDto { id: u64, tool: String, scope: String, granted_at: u64,
                                expires_at: u64, state: String, decided_at: Option<u64>,
                                denial: Option<String>, note: String }
pub struct ApprovalBatch { rows: Vec<ApprovalRequestDto>, total: usize, pending: usize,
                           audit_total: usize, truncated: bool }
pub struct ApprovalDecisionDto { id: u64, state: String, denial: Option<String>, total: usize,
                                 pending: usize, audit_total: usize, expired: usize }
```

字段名与 `agent-runtime` 的 wire 名字逐字对齐（`one_shot` / `repeating`；`pending` /
`approved` / `denied` / `expired`；`approve` / `deny`；`approval_*` 原因码）。

### 3.3 `ApprovalService`

```rust
impl ApprovalService {
    pub fn new() -> Self;
    pub fn queue(&self) -> &ApprovalQueue;
    pub fn submit(&mut self, request: ApprovalSubmitRequest, correlation_id: &str)
        -> Result<ApprovalDecisionDto, ApiError>;
    pub fn batch(&self, limit: Option<u32>) -> ApprovalBatch;
    pub fn decide(&mut self, request: ApprovalDecideRequest, correlation_id: &str)
        -> Result<ApprovalDecisionDto, ApiError>;
    pub fn expire_due(&mut self, at: u64, correlation_id: &str)
        -> Result<ApprovalDecisionDto, ApiError>;
    pub fn granted_approval(&self, id: u64) -> Option<Approval>;
    pub fn request(&self, id: u64) -> Option<ApprovalRequestDto>;
}
```

另有五个纯函数用于 wire 解析：`approval_limit`、`static_tool_name`、`parse_scope`、
`denial_from_code`、`decision_from_wire`。

## 4. 不可违反的不变量

1. **队列授权 ≠ 放行。** `decide` 只记录「操作者答复了这件事」，它**不**把 `Approval` 推进
   任何 `AgentRuntime`。放行仍是一次显式的 `AgentRuntime::grant_approval`，由调用方拿自己的
   runtime 句柄执行。这样「审批 UI 能直写 ledger」就不会变成第二条没有审计的授权通道。
   证据：`crates/app-api/tests/approval.rs::a_queue_decision_never_grants_anything_by_itself`。
2. **拒绝必带理由，批准必不带。** `deny` 必须给 `DenialReason` 之一，`approve` 带理由被拒
   （`approval_queue_unexpected_reason`）。这是队列本体的规则，本层不改。
3. **审计只追加。** 审计满时拒绝新提交，绝不丢历史。证据：
   `a_full_audit_log_refuses_new_work`（700 轮 submit/decide，最终 `audit_total == total * 2`，
   `pending == 0`）。
4. **提交必须预留裁决空间。** 队列本体在 `submit` 时预留「每个待批项的裁决槽 + 本条两条」，
   所以任何被接受的请求都必然可裁决。本层不许绕过它。
5. **不新增 `ErrorCode`。** `ErrorCode` 是十元冻结闭集（`packages/contracts` 有孪生清单）。
   所有新语义走 `INVALID_ARGUMENT` + `details.reason`；`QueueFull` 是唯一可重试的一类，
   报 `BACKPRESSURE`。
6. **工具名必须编译期白名单。** `Approval::tool` 是 `&'static str`（工具不能把自己改成一个
   没被授予的名字），所以 IPC 来的字符串必须解析到 `APPROVAL_TOOL_NAMES`；表外一律拒，
   不许「猜一个最像的」。
7. **`limit` 夹取不报错。** 要更多页的读者要的是「尽量多」，不是错误。

## 5. 验收命令

```powershell
$env:CARGO_TARGET_DIR='D:\WorldCreation\.tmp\target-wire'
cargo test -p app-api --all-targets --no-fail-fast
cargo fmt -p app-api -- --check
cargo clippy -p app-api --all-targets --all-features -- -D warnings
cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json
```

## 6. 不许碰的路径

- `crates/agent-runtime/**` —— 它 `#![deny(missing_docs)]` 且 API 已冻结；本 job 只消费。
- `crates/world-sim/**`、`crates/world-domain/**` —— 本 job 不碰世界状态。
- `apps/studio/src/**` —— 本 job 不做 UI（宿主命令与面板是下一片）。
- `packages/contracts/**` —— TS 绑定由 Rust 生成，手改会与孪生清单分叉。
- `docs/**` —— 由主理人在收口时统一改（本条已在收口时执行）。

## 7. 本批次明确不交付

- 宿主 IPC 命令（`approval_submit` / `approval_decide` / …）与前端面板；
- 队列持久化（现在与 runtime 的 ledger 一样只在内存里）；
- 把队列答复接进一次真实的模型 turn（`ToolRegistry` 已有的工具不带 approval 参数）；
- `agent.sqlite`（见 §2）。
