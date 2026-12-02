# R68 验证：审计写失败时回滚已裁决命令

- 状态：**passed**
- 日期：2026-12-01
- 上游：R67（`8299fb5`）
- 契约：[`contract.md`](contract.md)
- 设计格：`S6-E12` / `S7-E12`（仍 D2，软件工程证据，不升 D3）
- 结论：R67 的“审计写失败返回 `INTERNAL`，但命令可能留在当前会话队列”这一剩余风险已补夹具与回滚；审计文件仍不是世界状态，不参与 `state_hash`。

## 1. 已实测

### 1.1 失效路径夹具

`crates/app-api/src/command.rs` 新增 `audit_write_failure_withdraws_the_fresh_command`：

1. 用 `seed_world_with` 造一个带 `Being` 的世界；
2. 把 `<world>/inputs/commands.actors` 做成**目录**，让 `CommandActorLog::append` 必然失败；
3. 以 operator 提交 `order_being`（`idle`），命令本身先被 `WorldSession::submit_command` 接受；
4. 断言返回 `ErrorCode::Internal`，`command_history` 为空、`commands_applied=0`、`commands_rejected=0`；
5. 删掉故障目录后同 `command_id` 重试，得到 `accepted=true`、`commands_applied=1`、`command_history` 恰 1 条。

这条夹具证明回滚同时清掉了队列、待写台账、幂等缓存与输入历史，而不是只把错误码改成 `INTERNAL`。

同一文件里还有 `duplicate_audit_failure_keeps_the_original_fresh_command`：先让同 id 接受并成功写审计，再把审计文件换成目录重复提交；断言返回 `INTERNAL` 后原命令的 `commands_applied`、`fresh_decisions` 与 `command_history` 都仍是 1。它覆盖的是“重复提交返回缓存裁决，不能把先前那条仍在队列里的命令误撤回”。

### 1.2 定向测试

`jobs/r68-audit-rollback/targeted-tests.txt`：

- `cargo test -p app-api command`：exit 0，`command::tests` 4 条全过（含两条新夹具）；
- `cargo test -p world-sim session`：exit 0，0 failed。

### 1.3 全量

`cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1`

- exit 0，**207 段 / 4,150 passed / 0 failed / 9 ignored / 1 filtered**（`jobs/r68-audit-rollback/test-all.txt`）。
- 比 R67 的 4,148 多 2 条：审计失败回滚主夹具，以及“同一 id 已接受后重复提交、审计再失败时不得撤回原命令”的保护夹具；段数未变。

### 1.4 六臂

`just test-population`：**145.3 秒 / exit 0**（`jobs/r68-audit-rollback/test-population.txt`）。

六条 `state_hash` 与 R67 逐位相同：

- `e5729176af81fdaa8a15fee9abb2b7114fd9fd7537d7b9b980dce52aabc0bcbc`
- `ec4eaf579be457df9eb76256dd0832b6b006287d6499fa1410ee1808593c5c24`
- `014663d3c740e509e8f789916a12bfca67b7fbdbc793731bb25fcff2e962cff2`
- `eb9f7123ffc89d06ae2e891eaba20d4107dcc05005b700ab2bcdda87c8016910`
- `a606e5c062aeba9906a93ddde9ee09c2b2a4e42af4fca5e79e085f47bde2b035`
- `9abc1b6d8c36166655f4178b21a34a3200e23a07bd747fc44113e030b4c569f3`

alive/births/deaths、逐地点死亡、粮食与运输计数均未变；band 宽度一条未改。

### 1.5 其他门禁

| 命令 | 结果 | 证据 |
|---|---|---|
| `cargo clippy --workspace --all-targets -- -D warnings` | exit 0 | `clippy.txt` |
| `cargo fmt --all --check` | exit 0 | `fmt-check.txt` |
| `git diff --check` | exit 0 | `diff-check.txt` |
| `just check-generated` | exit 0 | `check-generated.txt` |
| `just check-boundaries` | exit 0（890 文件 / 0 violations） | `check-boundaries.txt` |
| `just check-repo-map` | exit 0（161 行） | `check-repo-map.txt` |
| `just check-assets` | exit 0（15 json / 117,280 字节） | `check-assets.txt` |
| `node jobs/grid-audit-v2/verify-grid-audit.mjs` | 16 PASS / 0 FAIL | `grid-audit.txt` |

R68 文档回填（`docs/15` 的 S6-E12/S7-E12 指针、`docs/06` CAP-122、`AGENTS.md`/`README.md`/`HANDOVER.md`）完成后重新跑过一次审计：573 处证据路径全部存在，分布仍是 `D1 63 / D2 36 / D3 1 / N/A 44`，合计 16 PASS / 0 FAIL。

## 2. 推断

- 回滚只清会话内存，不触碰 `WorldState`、快照、`commands.wcin`、`commands.decisions` 或 `commands.actors`，因此不影响 `state_hash` 与 replay；六臂逐位不变支持这一点。
- 审计追加失败在真实磁盘上通常意味着同一文件系统后续 `save` 也会失败；本批仍按“审计失败即整次提交失败”处理，不尝试把命令落地。

## 3. 未验证 / 剩余风险

- 没有做真实 CLI 的审计故障注入：`worldctl command` 在独立进程里只暴露退出码与 `info`，看不到退出前的内存队列；本批用 `WorldSession` 级夹具直接证明队列被清空。
- `commands.actors` 仍未分段、无记录上限，追加时读全文件去重；命令量很大时是 O(n) I/O。这是 R67 的容量边界，R68 未改。
- `worldctl access add --token` 仍把 token 放在命令行参数里；token 只存 BLAKE3 摘要，但发放瞬间会进入 shell 历史/进程参数。
- `withdraw_command` 只用于 `advance` 之前；若未来有人在命令落地后调用，它不会回滚 `landed_commands`。当前唯一调用点是 `submit_player_command_authenticated` 的审计失败分支。
- 重复提交保护用“提交前后 `fresh_decisions.len()` 是否增加”判断本次是否新增裁决；当前每次成功裁决恰好追加 1 条。若未来改为一次提交写多条记录或在提交中途清空该列表，这个判断需要同步改。

## 4. 偏差

- R67 契约写“不改 `world-sim`”；R68 为了做真正的回滚，新增了 `WorldSession::withdraw_command`。这是本批明确扩大的 owned path，已在 `contract.md` §1 登记；世界状态、schema、快照与命令日志格式未变。
- 没有新增真实 CLI e2e；原因见 §3 第一条。

## 5. 回滚

删除 `submit_player_command_authenticated` 里的 `withdraw_command` 调用即可回到 R67 行为；`WorldSession` 的公开 API 与所有世界语义不变。工作区回滚到 `8299fb5` 即可丢弃本批。
