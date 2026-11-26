# JOB-0037-agent-ui-and-approval 契约

## 1. 身份与状态

- job_id：JOB-0037-agent-ui-and-approval
- 状态：in_progress（主理人直接施工，2026-11-18）
- owner：主理人（`crates/agent-runtime/src/approval_queue.rs`、`crates/agent-runtime/tests/approval_queue.rs`、`crates/agent-runtime/src/lib.rs` 的 re-export 段）
- 开始日期：2026-11-17
- 依赖 job / 外部决策：JOB-0011（agent-runtime 安全核心）、`docs/08-security-capabilities.md` §6（审批 UI 要求）、`docs/09-open-decisions.md` OPEN-22（agent-runtime 如何接进产品路径）
- 是否可与其他 job 并行：no（它要动 `crates/agent-runtime/src/lib.rs`，与任何 agent-runtime 相关 job 都会撞；且本轮已发生四个单元抢同一文件的事故）
- 并行时不会触碰的其他 owned paths：`crates/world-sim/**`、`crates/app-api/**`、`apps/**`

## 2. 目标

让宿主能够驱动一次**真的审批**：把待批请求列出来、让操作者批准或拒绝、并让「拒绝」成为一等结局且永久留痕。

### 对应 capability

- `CAP-107`：审批与人工介入（本切片只做队列这一侧，UI 面板另行排期）
- `CAP-119`：Agent 运行面板（本切片提供它唯一需要的状态机）

### 非目标

- 不做 Studio 界面（`apps/studio/src/**` 一行不改）：本轮 `agent-runtime` 仍是 UNREACHABLE LIBRARY，没有任何 Cargo 依赖者，做界面等于给不存在的数据源造假面板。
- 不做 `app-api` 路由：见 OPEN-22，接线方式未定。
- 不做持久化：队列在内存里，跨进程恢复不属于本切片。

### 不属于本批但发现的问题记录位置

`docs/09-open-decisions.md` OPEN-22（agent-runtime 接线方式）。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/agent-runtime/src/approval_queue.rs      （新建）
crates/agent-runtime/tests/approval_queue.rs    （新建）
crates/agent-runtime/src/lib.rs                 （只加 mod 与 re-export）
```

### Forbidden paths（即使相关也不改）

```text
crates/agent-runtime/src/approval.rs            （既有 ledger，只读消费）
crates/agent-runtime/src/decision.rs            （Decision 名字冲突，只做别名导入）
crates/app-api/**
apps/studio/**
crates/world-sim/**
docs/**                                          （本轮不动文档正文）
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：no
- 若 yes：—（`agent-runtime` 不参与 `WorldState`，`SchemaVersion` 仍 5）

## 4. 输入与约束

- 必读文档：`docs/08-security-capabilities.md` §5/§6、`docs/04-contracts-and-verification.md` §9、`jobs/JOB-0011-agent-runtime/verification.md`
- 相关 ADR：OPEN-22（agent-runtime 接线）
- 当前数据/快照版本：`SchemaVersion::CURRENT == 5`（本切片不碰）
- 不可违反的不变量：
  - `agent-runtime` 是 `io_free`：不读时钟、不碰文件系统、不睡；每个时间点都是调用方传入的 `Tick`。
  - 队列授权 ≠ 放行。批准只在队列里把人话记下来；真正放行仍必须走 `AgentRuntime::grant_approval` 写 ledger，否则审批 UI 就成了第二条无需审计的授权通道。
  - 拒绝必须带封闭词表里的理由，且理由要活到审计里。
  - 审计只追加，永不改写、永不丢弃。
- 未决事项及采用的默认：
  - 队列满了（`MAX_AUDIT`）时**拒绝新提交**而不是丢历史：丢历史会让审计在最要紧的时候失效。
  - 提交要预留「这条请求日后能被裁决」的空间，否则会出现一个永远 Pending、点一次报一次错的僵尸请求。
- 安全能力：`Approval` 是宿主签发的凭证；队列不签发凭证，只管请求状态。
- 禁止引入的依赖/技术：`tokio`、`reqwest`、任何异步运行时、任何时钟（`std::time`、`chrono`）、任何文件/网络访问。

## 5. 设计摘要

- 模块与依赖边：`agent-runtime` → `world-domain`（只取 `Tick`）、`agent-runtime::approval`（只取 `Approval`）。零新外部依赖。
- 状态机：`Pending → Approved | Denied | Expired`，三者都是终态；`Expired` 由时钟（调用方传入的 `Tick`）而非决定驱动。
- 界限：`MAX_PENDING = 256`、`MAX_NOTE_BYTES = 512`、`MAX_AUDIT = 1024`。
- 封闭码表：`DenialReason` 6 条（`approval_operator_declined` 等）、`ApprovalQueueError` 8 条（`approval_queue_*`）、`ApprovalRequestState` 4 条、`AuditKind` 4 条，全部有 `ALL` 常量与唯一 wire code。
- `decide()` 检查顺序固定为：**存在 → 终态 → 调用形状（`MissingReason`/`UnexpectedReason`）→ 过期**。理由：对已终态的请求报「你忘了理由」会掩盖「什么都改不了」这一事实。

## 6. 验收标准

```text
cargo test -p agent-runtime --all-targets                     （全绿）
cargo test -p agent-runtime --test approval_queue -- --test-threads=1
cargo fmt -p agent-runtime -- --check
cargo clippy -p agent-runtime --all-targets --all-features -- -D warnings
cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json
```

- 至少 25 条测试（22 单元 + 25 集成），覆盖四态、幂等、上限、审计满、过期两条路径、错误码唯一性、确定性。
- 至少 5 条变异，且**每条都真的红**（编译不过不算），变异驱动器必须 `try/finally` 保证还原。

## 7. 回滚点

`d6e5321`（本切片开工时的 HEAD）；本切片不改变任何已跟踪文件的行为，只新增模块与 re-export。
