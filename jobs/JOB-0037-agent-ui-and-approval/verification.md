# JOB-0037-agent-ui-and-approval 验证记录

## 0. 绑定提交

| 项 | 值 |
|---|---|
| 落地提交 | **`ce6575a`** |
| 前一个已知绿提交 | `d6e5321` |
| 整仓测试 | `cargo test --workspace --all-targets --no-fail-fast` → **163 target / 2826 passed / 0 failed / 8 ignored** |
| 六条收口门禁 | `just verify` exit 0（264 s）、`just test-replay` exit 0、`just test-fault-injection` exit 0（`result=PASS windows=3/3 repeats=1`）、`just test-population` exit 0（四臂 `BIT-IDENTICAL`）、`just test-e2e-rebuild` exit 0（`freshness: OK`） |
| 世界状态 | `SchemaVersion` 仍 **5**；kernel-vectors `3418 bytes / 44 vectors`、world-golden `234 vectors / 33 archetype/seed worlds` 均未重生成 |
| 判定 | **partial**（CAP-107、CAP-119 均判**部分**） |

## 1. 结果

- 状态：partial（CAP-107、CAP-119 均判**部分**）
- 完成时间：2026-11-18
- 对应 contract：`jobs/JOB-0037-agent-ui-and-approval/contract.md`
- 结论：宿主侧的**审批请求队列**已交付并有 47 条测试与 5 条全红的变异支撑——待批请求可枚举、批准与拒绝都是一等结局、拒绝必须带封闭词表里的理由、审计只追加不丢。但它**还没有任何产品路径**：`agent-runtime` 至今没有任何 `Cargo.toml` 依赖者（JOB-0040 已取证），所以「操作者在界面上点拒绝」这件事今天做不到。CAP-107/119 因此都只能是「部分」。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/agent-runtime/src/approval_queue.rs` | 新建，992 行，sha256 `174fd983…efe350f` | 审批请求生命周期 + 只追加审计 |
| `crates/agent-runtime/tests/approval_queue.rs` | 新建，25 条集成测试 | 只走公开 API 的宿主契约 |
| `crates/agent-runtime/src/lib.rs` | +9 行：`pub mod approval_queue;` 与 re-export 块 | 冻结公开面；`Decision` 因与 `crate::decision::Decision` 重名而别名为 `ApprovalDecision` |

`crates/agent-runtime/src/approval.rs`、`crates/agent-runtime/src/decision.rs`、`crates/app-api/**`、`apps/studio/**`、`crates/world-sim/**` 一行未改。

## 3. 实测证据

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| `cargo test -p agent-runtime --all-targets` | **exit 0** | **25 个 test binary / 515 passed / 0 failed**（逐 target：140+25+17+13+34+9+36+11+5+6+12+35+7+10+14+12+21+12+26+27+8+10+7+8+10） | Windows，`CARGO_TARGET_DIR=.tmp\target-aq` |
| `cargo test -p agent-runtime --test approval_queue` | exit 0 | `25 passed` | 同上 |
| `cargo test -p agent-runtime --lib approval_queue` | exit 0 | `22 passed; 118 filtered out` | 同上 |
| `cargo fmt -p agent-runtime -- --check` | exit 0 | 无输出 | 同上 |
| `cargo clippy -p agent-runtime --all-targets --all-features -- -D warnings` | exit 0 | 无警告 | 同上 |
| `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | 见 §7 | `io-free scan agent-runtime: 55 .rs, 0 io hit(s)` | `.tmp\target-main` |

合计测试数：22 单元（`src` 内 `#[cfg(test)]`）+ 25 集成（`tests/approval_queue.rs`）= **47 条**，其中 25 条是只走公开 API 的宿主契约。

`agent-runtime` 基线（JOB-0033 结束时）是 468 passed / 24 target；本切片后为 **515 passed / 25 target**（+47：+22 单元、+25 集成；target 数 +1 是新增的 `tests/approval_queue.rs`）。

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| CAP-107 拒绝是一等结局 | 通过 | `a_denial_is_a_recorded_outcome_not_an_absence`（`tests`）、`denying_recorded_with_a_reason_so_the_refusal_survives`（单元） |
| CAP-107 拒绝不可被洗成批准 | 通过 | `a_denial_cannot_be_laundered_into_an_approval`；变异 M1 使其红（见 §5） |
| CAP-107 拒绝必须说明理由 | 通过 | `a_denial_without_a_reason_is_refused_and_changes_nothing`、`an_approval_that_carries_a_denial_reason_is_refused_as_contradictory` |
| CAP-107 审计只追加 | 通过 | `the_audit_is_append_only_and_ordered`（截取前缀后继续操作，前缀逐项不变） |
| CAP-107 审计满不丢历史 | 通过 | `a_full_audit_refuses_new_work_instead_of_dropping_history`：填满 1024 条后新提交返回 `AuditFull`，`audit().len()` 仍 1024，头尾逐条相同 |
| CAP-107 不会造出无法裁决的僵尸请求 | 通过 | `a_request_that_is_admitted_can_always_be_decided`（本次新增，见 §6 偏差 1） |
| CAP-119 四态可达 | 通过 | `the_queue_reaches_all_four_states`、`every_request_state_is_reachable_and_only_pending_is_not_terminal` |
| CAP-119 待批列表可枚举 | 通过 | `deciding_removes_a_request_from_the_pending_list`、`pending_count()` 语义 |
| CAP-119 过期由时钟推进 | 通过 | `an_expired_request_cannot_be_approved_and_becomes_expired`、`expire_due_sweeps_only_the_pending_requests_whose_window_closed`、`expire_due_never_touches_a_decided_request` |
| CAP-119 上限有界 | 通过 | `the_pending_queue_is_bounded_at_exactly_the_limit`、`a_full_pending_queue_accepts_again_after_a_decision`、`a_note_at_the_limit_is_accepted_and_one_byte_over_is_refused` |
| CAP-119 幂等提交 | 通过 | `submitting_the_same_pending_approval_twice_returns_the_same_id`（两条）、`ids_are_unique_and_strictly_increasing` |
| 关闭词表完整性 | 通过 | `the_denial_reason_set_is_closed_complete_and_unique`、`the_request_state_set_is_closed_and_complete`、`every_error_variant_is_reachable_and_has_a_unique_code` |
| 确定性 | 通过 | `the_queue_is_deterministic_for_the_same_call_sequence`：同一调用序列跑两次，`(pending_count, len, audit)` 逐项相等 |

## 5. 变异

驱动器 `D:\WorldCreation\.tmp\aq-mutations2.py`（**不进仓库**），口径：备份原文 → 改一处 → 跑 `--lib` 与 `--test approval_queue`（`--test-threads=1`）→ `finally` 无条件写回 → 逐次核对 sha256。证据在 `D:\WorldCreation\.tmp\aq-mutations2\evidence\`。

基线：`cargo test -p agent-runtime --test approval_queue` 25 passed，src sha256 `0db52ab9…`（改动前）。

| # | 变异 | 结果 | 原始失败文本 |
|---|---|---|---|
| M1 | `Decision::Deny` 记录成 `Approved`/`AuditKind::Approved` | **KILLED**（8 红） | `denying_recorded_with_a_reason_so_the_refusal_survives`：`assertion left == right failed  left: Approved  right: Denied`；`every_request_state_is_reachable_and_only_pending_is_not_terminal`：`left: [Approved, Approved, Expired, Pending]  right: [Approved, Denied, Expired, Pending]` |
| M2 | `expire_due` 只写审计不写状态 | **KILLED**（5 红） | `expire_due_sweeps_only_the_pending_requests_whose_window_closed`：`left: Pending  right: Expired`；`every_request_state_is_reachable_…`：`left: [Approved, Denied, Pending, Pending]  right: [Approved, Denied, Expired, Pending]` |
| M3 | `submit` 的审计守卫退回成「只看当前条目」（`audit.len() >= MAX_AUDIT`） | **KILLED**（1 红） | `a_request_that_is_admitted_can_always_be_decided`：`assertion left == right failed: a second pending request would push its own decision out of the log  left: Ok(512)  right: Err(AuditFull)` |
| M4 | 删掉 note 长度守卫 | **KILLED**（3 红） | `an_over_long_note_is_refused`：`too long: 0`；`a_note_at_the_limit_is_accepted_and_one_byte_over_is_refused`：`left: Ok(0)  right: Err(TextTooLong)` |
| M5 | 删掉终态守卫 | **KILLED**（6 红） | `an_expired_window_cannot_be_approved_and_becomes_expired`：`left: Expired  right: AlreadyDecided`；`deciding_twice_is_refused_and_the_first_decision_stands`：`already decided: ()` |

**5/5 全红，还原逐字节相同**（`final restore byte-identical: True (174fd983…efe350f)`）。

**M3 的历史值得记下来**：第一版守卫写的是 `if self.audit.len() >= MAX_AUDIT`，M3 把守卫整个删掉时**五条变异只有四条红、M3 存活**——因为那个守卫只有在审计「刚好满」时才有区别，而当时没有任何测试造出那个边界。我因此把守卫改成**预留裁决空间**（见 §6 偏差 1）并补了 `a_request_that_is_admitted_can_always_be_decided`，M3 才真红。这一条是本切片唯一一次「变异存活 → 发现真实设计缺陷 → 改实现 + 补测试」的闭环，不是补测试凑数。

## 6. 偏差

1. **`submit` 的审计守卫从「这条能否记下」改成「这条日后能否被裁决」**。原实现 `if self.audit.len() >= MAX_AUDIT` 只保证提交这一步能写进审计；一旦审计在提交后满，被接受的请求就永远停在 `Pending`：UI 会一直把它渲染成可操作，而每次点击都返回 `AuditFull`。现实现是 `if self.audit.len() + self.pending_count() + 2 > MAX_AUDIT`——为每个待批请求预留它的裁决条目，再加本条自己的两条。影响：审计接近满时 `submit` 会更早返回 `AuditFull`（更保守），`MAX_PENDING` 的实际可用上限在审计满之前会先被这条挡住。这不是保守过头，而是「宁可不接受，也不要造一个谁也裁决不了的请求」。
2. **`ApprovalQueueError::NoteTooLong` 更名为 `TextTooLong`**，wire code 为 `approval_queue_text_too_long`。由并行单元 `uq1` 提出，我采纳：`note` 是字段名不是概念名，错误码里用概念名更容易在宿主侧统一。纯改名，无语义变化。
3. **`Decision` 以 `ApprovalDecision` 的名字 re-export**。`crate::decision::Decision` 已占裸名（那是 agent 决策枚举），两个 `Decision` 同时出现在 `agent_runtime::*` 会让人写错。队列的枚举只在审批语境下有意义，别名后调用点自解释。
4. **`decide()` 的检查顺序是「存在 → 终态 → 形状 → 过期」**，因此对已过期请求传 `Decision::Deny` 且 `reason: None` 返回 `MissingReason` 而不是 `Expired`。这是有意的：过期只能经 `expire_due` 或 `decide` 的过期分支进入终态，而调用形状错误应该在造成任何状态变化之前就被指出。已在 `decide` 的注释里写明理由。
5. **`submit` 的幂等只比对 `Approval`**，不比对 `requested_at`/`note`：重试可能带不同理由，但同一个待批请求不该因为理由变了就变成两条。代价是第二次的理由被丢弃——这是取舍，已在文档注释里写。
6. **id 从 0 开始**（`next_id: u64 = 0`）。`uq1` 提醒过宿主若用 0 当「无 id」哨兵会踩坑；`agent-runtime` 的 `Tick` 也是从 0 起，仓内没有「0 表示无」的约定，故不改。
7. **不含 `AuditEntry` 的工具名快照**：审计条目只有 `id/kind/at/denial`，靠 `get(id)` 回查请求拿工具名。当前不可达（请求永不裁剪），但若将来为了省内存裁剪 `requests`，审计就无法独立回答「谁」。已记为下一切片的设计前瞻。

## 7. 未验证与风险

- **无产品路径**：`agent-runtime` 没有任何 `Cargo.toml` 依赖者（JOB-0040 已机检取证），队列写好了也没有宿主会驱动它。审批面板、`app-api` 路由、`agent.sqlite` 归属全部没做。
- **未跑整仓门禁**：本轮有并行单元在写 `crates/world-sim/**`（`religion.rs`/`customs.rs`/`sports.rs`）与 `services/training/**`，boundary 当前因为别人的临时 dump 文件（`crates/world-sim/tests/zzz_dump_conflicts.rs:19` 的 `std::fs::write`）是红的——不是本切片的失败，等全树静默后由主理人复跑。
- **无持久化**：队列在内存里，进程退出即丢；崩溃恢复、跨会话续批都没有。
- **无并发**：`ApprovalQueue` 不是 `Sync` 的设计（`&mut self` 单线程驱动），宿主若要并发访问必须自己加锁，本切片没有给出推荐的锁粒度。
- **未与 `ApprovalLedger` 做端到端联调**：目前只有注释层面的分工（队列管状态、ledger 管凭证），没有一条测试驱动「队列批准 → 交给 `grant_approval` → 工具调用被放行」的完整链路。
- **UI 未做**：按契约不做假面板。

## 8. 安全与性能

- 权限/工具/路径：不涉及文件系统、网络、子进程；`agent-runtime` 仍 `io_free`（55 个 `.rs`，0 io hit）。
- 敏感数据：`note` 是操作者手写的自由文本，最多 512 B，会原样进审计。它**不脱敏**——如果操作者在备注里写了密钥，审计里就会有。宿主写备注前应自行过滤；本切片不替宿主做这个决定（`app-api` 的 `diagnostics::redact` 是脱敏与审计的既有先例，接线时应复用）。
- 性能：全部是 `Vec` 上的线性扫描。`get()`/`decide()` 是 O(n)（n ≤ `MAX_AUDIT` = 1024），`pending()` 是 O(n) 分配。没有基准测试——对一个最多 1024 项、由人手点击驱动的队列，这不是瓶颈。
- 若未达到：无性能目标。

## 9. 关闭

- 是否允许后续 job 依赖本结果：**yes**（公开 API 已冻结，见 contract §5）
- 标记 completed 的依据：CAP-107/119 都是「部分」，**不得**据本文件把 JOB-0037 标为 completed。完成它需要：(a) `app-api` 依赖 `agent-runtime` 并给出窄接口（OPEN-22 的裁决）；(b) Studio 审批面板；(c) 与 `ApprovalLedger` 的端到端联调测试。
- 回滚点：`d6e5321`
- 需要重新评估的 ADR/未决事项：OPEN-22（agent-runtime 接线方式与 `agent.sqlite` 的 `database-ownership` 归属）
