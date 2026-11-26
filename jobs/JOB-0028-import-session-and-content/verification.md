# JOB-0028 验收报告：Agent 层三条能力（CAP-090 / CAP-092 / CAP-100）

> **绑定提交：`f19cf8d`**（"Land JOB-0026/0027/0028: law and information, card UI, agent import"）。
> 本文件的数字是在该提交上跑出来的。四条收口门禁在该提交上均为 exit 0 —— `just verify`（含 fmt / clippy `-D warnings` /
> 生成物 / 边界 / 资产 / kernel-vectors / world-golden / pnpm：contracts 27、studio 287）、`just test-replay`（golden 4）、
> `just test-fault-injection`（`result=PASS windows=3/3`）、`just test-e2e-rebuild`（`E2E SMOKE: PASS`、`ready_in=0.69s`、`freshness=ok`）；
> 另有 `just test-population` exit 0（两臂 `BIT-IDENTICAL`）与整仓 `cargo test --workspace --all-targets --no-fail-fast`
> **146 个 target / 2470 passed / 0 failed / 8 ignored**（`0ee27ae` 时是 141 / 2310 / 8）。
> `SchemaVersion` 仍为 **5**，`kernel-vectors` 仍 3,418 B / 44 向量、`world-golden` 仍 234 向量 / 33 世界 —— 这三个 job 都没改 `WorldState` 布局。
> 若要在别的提交上引用本文数字，先在那个提交上重跑同一组门禁。

> **绑定提交：`262ac22`**（"Refresh the README and bind the acceptance records to 0ee27ae"）

- 施工单元：`u-agent-b`（Agent 层并行臂）
- 时间：2026-11-17
- 契约：[`contract.md`](contract.md)
- 私有构建目录：`D:\WorldCreation\.tmp\target-agentb`（未使用 `.tmp\target-main`，未触碰他人 target）

## 1. 身份与判定

| 项 | 值 |
|---|---|
| 任务 | JOB-0028 — 小说/文本/共享资料导入（CAP-090）、内容技能（CAP-092）、会话与流式（CAP-100） |
| 起点 | HEAD `262ac22`，`agent-runtime` 基线 **290 passed / 16 target** |
| 现状 | 三条能力的**纯逻辑与封闭码契约**已交付；三条 CAP 均判**部分** |
| 判定 | **部分 ×3** |
| 是否升 `SchemaVersion` | 否（不动 `WorldState`） |
| 是否改 golden | 否（无 golden 涉及） |

判定理由：`agent-runtime` 在 `docs/dependency-rules.json` 里是 `io_free: true`，`boundary-check`
扫描它每个 `.rs` 文件（含 `tests/`）并断言零 IO 命中。因此本 job 的边界从一开始就不是「把三条能力做完」，
而是「把三条能力的**可判定部分**做到底，把 IO 明确留成缺口」。这与 `mcp-client` 拿走 MCP 全部进程/管道 IO、
`agent-runtime/src/mcp.rs` 只做策略的既有分工一致。三条 CAP 的「最小验收」列（大文件/编码/恶意内容/部分失败、
工具权限/来源标注/坏输出、重连/取消/断流恢复）全部有测试与真实断言值支撑；缺的那一层（文件读取、模型调用、
真实传输、UI）不在本 crate 的能力范围内，逐条写在 §8。

## 2. 交付物

### 2.1 新增源码

| 文件 | 行数 | 内容 |
|---|---:|---|
| `crates/agent-runtime/src/importer.rs` | 1068 | CAP-090：`detect`/`decode`/`scan`/`chunk`/`import`，`TextEncoding`/`DetectedEncoding`、`ImportErrorCode`(9)、`ImportFinding`(8)、`ImportScan`(BTreeMap 计数)、`Chunk`/`ChunkId`、`ImportPolicy`、`ImportReport`(部分失败) |
| `crates/agent-runtime/src/content.rs` | 1396 | CAP-092：四个技能 + 4 个 `ToolSpec`/`Schema`、`ContentRuntime`(schema→裁决→审计→调用→校验)、`ContentErrorCode`(22)、`Confidence`(u16 基点)/`Source`/`Sourced`、`validate_output`、`check_continuity`(2 类冲突) |
| `crates/agent-runtime/src/chat.rs` | 886 | CAP-100：`Conversation` 六状态机、`append_delta`/`deliver`/`ack`/`resume_from`、`ReconnectPolicy`(纯函数退避)、`Part`/`ChatMessage`/`MessageLog`(可回放) |
| `crates/agent-runtime/src/lib.rs` | 165 | 加 3 个 `pub mod` 与 3 段 `pub use`（只增不改） |

### 2.2 新增测试

| 文件 | 行数 | 测试数 | 覆盖 |
|---|---:|---:|---|
| `crates/agent-runtime/tests/import.rs` | 700 | 35 | 编码判定/误判、8 条体检、分块守恒与边界（含 65536/65537 两侧）、部分失败、码表稳定性 |
| `crates/agent-runtime/tests/content.rs` | 879 | 36 | 四工具注册、四级授权、审计逐条、来源标注、11 种坏输出、连续性确定性 |
| `crates/agent-runtime/tests/chat.rs` | 826 | 34 | 六状态、取消幂等、乱序/重复/跳号、恢复区间、去重、退避上限、part 顺序 |

### 2.3 交付文档与原始证据

| 文件 | 内容 |
|---|---|
| `jobs/JOB-0028-import-session-and-content/contract.md` | 范围、封闭码表（5 张）、冻结对外形状、硬约束 8 条、验收 15 条、非目标 7 条 |
| `jobs/JOB-0028-import-session-and-content/verification.md` | 本文件 |
| `jobs/JOB-0028-import-session-and-content/gates/agent-runtime-test.log` | 门禁 1 原始输出（30,858 B） |
| `jobs/JOB-0028-import-session-and-content/gates/agent-runtime-clippy.log` | 门禁 2 原始输出 |
| `jobs/JOB-0028-import-session-and-content/gates/agent-runtime-fmt.log` | 门禁 3 原始输出（空文件 = `--check` 无差异） |
| `jobs/JOB-0028-import-session-and-content/gates/boundary-check.log` | 门禁 4 原始输出（含 io-free 扫描行） |
| `jobs/JOB-0028-import-session-and-content/mutations/m1..m6-*.log` | 六条变异的原始失败输出 |

## 3. 门禁

| # | 门禁 | 命令 | 结果 |
|---|---|---|---|
| 1 | 单元 + 集成测试 | `cargo test -p agent-runtime --all-targets` | **exit 0**，`395 passed / 0 failed / 19 target`（基线 290 / 16，**未下降**） |
| 2 | clippy | `cargo clippy -p agent-runtime --all-targets --all-features -- -D warnings` | **exit 0**，无告警 |
| 3 | fmt | `cargo fmt -p agent-runtime -- --check` | **exit 0**，无差异 |
| 4 | 边界 | `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | **exit 0**，`violations=0`，`io-free scan agent-runtime: 43 .rs file(s) … 0 io hit(s)` |

### 3.1 测试数字：旧 → 新（逐 target 真实计数）

| target | 旧 | 新 |
|---|---:|---:|
| `src/lib.rs`（unittests） | 115 | 115 |
| `tests/capability.rs` | 17 | 17 |
| `tests/capability_audit.rs` | 13 | 13 |
| `tests/chat.rs` | — | **34** |
| `tests/content.rs` | — | **36** |
| `tests/dependency_freeze.rs` | 5 | 5 |
| `tests/frozen_api.rs` | 6 | 6 |
| `tests/import.rs` | — | **35** |
| `tests/mcp_gate.rs` | 7 | 7 |
| `tests/memory.rs` | 10 | 10 |
| `tests/network_policy.rs` | 14 | 14 |
| `tests/plan.rs` | 12 | 12 |
| `tests/plugin.rs` | 21 | 21 |
| `tests/security_rules.rs` | 27 | 27 |
| `tests/session_lifecycle.rs` | 8 | 8 |
| `tests/skill.rs` | 10 | 10 |
| `tests/source_hygiene.rs` | 7 | 7 |
| `tests/tool_dispatch.rs` | 8 | 8 |
| `tests/trace_audit.rs` | 10 | 10 |
| **合计** | **290 / 16 target** | **395 / 19 target**（+105 = 35 + 36 + 34） |

### 3.2 门禁 1 原始输出（每个 target 的结算行）

```
Running unittests src\lib.rs (.tmp\target-agentb\debug\deps\agent_runtime-b26c9fdf080e643b.exe)
test result: ok. 115 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
Running tests\capability.rs (...)
test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
Running tests\capability_audit.rs (...)
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
Running tests\chat.rs (...)
test result: ok. 34 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
Running tests\content.rs (...)
test result: ok. 36 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
Running tests\dependency_freeze.rs (...)
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
Running tests\frozen_api.rs (...)
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
Running tests\import.rs (...)
test result: ok. 35 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.03s
Running tests\mcp_gate.rs (...)
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
Running tests\memory.rs (...)
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
Running tests\network_policy.rs (...)
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
Running tests\plan.rs (...)
test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
Running tests\plugin.rs (...)
test result: ok. 21 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
Running tests\security_rules.rs (...)
test result: ok. 27 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
Running tests\session_lifecycle.rs (...)
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
Running tests\skill.rs (...)
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
Running tests\source_hygiene.rs (...)
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
Running tests\tool_dispatch.rs (...)
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
Running tests\trace_audit.rs (...)
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

### 3.3 门禁 2 / 3 原始输出

```
Checking agent-runtime v0.1.0 (D:\WorldCreation\crates\agent-runtime)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 1.29s
```

`cargo fmt -p agent-runtime -- --check` 退出 0，`gates/agent-runtime-fmt.log` 为 0 字节（无差异可打印）。

### 3.4 门禁 4 原始输出（关键的 io-free 那一行）

```
boundary-check: OK modules=26 modules_present=26 packages=23 dependency_edges=49 npm_edges=0 files_scanned=445 violations=0
note: io-free scan world-domain: 12 .rs file(s) under [crates/world-domain/**], 0 io hit(s)
note: io-free scan world-rng: 12 .rs file(s) under [crates/world-rng/**], 0 io hit(s)
note: io-free scan world-math: 5 .rs file(s) under [crates/world-math/**], 0 io hit(s)
note: io-free scan world-gen: 36 .rs file(s) under [crates/world-gen/**], 0 io hit(s)
note: io-free scan world-sim: 68 .rs file(s) under [crates/world-sim/**], 0 io hit(s)
note: io-free scan world-ai: 14 .rs file(s) under [crates/world-ai/**], 0 io hit(s)
note: io-free scan fate-engine: 22 .rs file(s) under [crates/fate-engine/**], 0 io hit(s)
note: io-free scan agent-runtime: 43 .rs file(s) under [crates/agent-runtime/**], 0 io hit(s)
note: io-free red line: 8 module(s) declare io_free: true, 212 .rs file(s) scanned, 0 io site(s) found, 0 excused by deterministic_scan.io_allow; ...
note: deterministic-code scan matched 0 red-line token(s)
```

`agent-runtime` 从 **37 → 43** 个 `.rs` 文件（24 个 `src/` + 19 个 `tests/`），命中数仍是 **0**。
这是本 job 最重要的一条证据：三条新能力全部落在纯逻辑侧，红线没有被「为了做全」而破。
（同一条输出里 `world-sim` 的文件数会随后续批次变动，不是本 job 的稳定证据；本 job 只需 `agent-runtime` 那一行为 `43 … 0 io hit(s)`。）

## 4. 行为覆盖

### 4.1 覆盖清单（验收项 → 证据测试）

| 验收项（contract §6） | 测试 | 位置 |
|---|---|---|
| CAP-090 编码：纯 UTF-8 / BOM / UTF-16 LE+BE | `a_plain_utf8_document_decodes_as_utf8_without_a_bom`、`a_utf8_bom_is_recognised_and_stripped_from_the_text`、`utf16le_and_utf16be_boms_are_both_decoded_and_ordered_correctly` | `tests/import.rs:22`、`:33`、`:46` |
| CAP-090 编码误判：GB18030 只判形状、UTF-8 优先、无 BOM UTF-16 是有记录的误判 | `gb18030_is_detected_by_shape_but_refused_rather_than_guessed`、`a_four_byte_gb18030_sequence_still_satisfies_the_shape_check`、`valid_utf8_wins_over_the_gb18030_shape_so_cjk_is_never_misread`、`a_utf16_document_without_a_bom_is_a_documented_misjudgement_not_a_guess` | `tests/import.rs:69`、`:89`、`:98`、`:172` |
| CAP-090 编码失败：非法字节、坏 UTF-16、超限文档 | `bytes_that_are_neither_valid_utf8_nor_plausible_gb18030_are_rejected_as_invalid`、`a_truncated_or_unpaired_utf16_body_is_rejected_with_the_utf16_code`、`a_document_over_the_byte_ceiling_is_refused_before_any_decoding` | `tests/import.rs:113`、`:127`、`:139` |
| CAP-090 恶意内容：零宽/双向控制/控制符/替换符/超长行/脚本/data URI/可疑协议 | `zero_width_and_bidi_characters_are_counted_separately`、`bidirectional_control_characters_are_flagged_as_hard`、`control_characters_and_replacement_characters_are_reported`、`a_line_longer_than_the_ceiling_is_reported_as_one_overlong_line`、`script_shapes_data_uris_and_made_up_schemes_are_all_counted`、`clean_text_has_no_findings_at_all` | `tests/import.rs:231`、`:247`、`:265`、`:279`、`:290`、`:335` |
| CAP-090 确定性 | `the_scan_is_deterministic_and_ordered` | `tests/import.rs:321` |
| CAP-090 大文件分块守恒 | `two_hundred_kibibytes_chunk_back_to_the_exact_original_bytes`、`chunk_ids_are_zero_based_and_contiguous` | `tests/import.rs:350`、`:383` |
| CAP-090 分块边界 | `chunking_prefers_line_boundaries_so_no_line_is_split_needlessly`、`a_single_over_long_line_is_split_on_character_boundaries_never_inside_one`、`chunk_limits_are_enforced_at_both_ends`、`an_empty_document_yields_no_chunks_and_a_newline_only_document_yields_one`、`the_chunk_ceiling_is_a_real_bound_not_a_suggestion`、`the_chunk_ceiling_refuses_the_chunk_after_the_last_one` | `tests/import.rs:396`、`:413`、`:437`、`:451`、`:467`、`:478` |
| CAP-090 部分失败 | `one_bad_chunk_does_not_lose_the_rest_of_the_document` | `tests/import.rs:495` |
| CAP-090 完整导入 + 策略 | `a_complete_import_reproduces_the_decoded_text_and_reports_its_encoding`、`the_default_policy_accepts_soft_findings_and_refuses_hard_ones`、`a_stricter_policy_can_refuse_the_soft_findings_too`、`the_rejection_list_is_sorted_and_deduplicated_so_policies_compare_equal` | `tests/import.rs:550`、`:568`、`:588`、`:604` |
| CAP-090 码表封闭 | `the_import_error_codes_are_closed_and_stable`、`the_encoding_names_are_closed_and_stable`、`the_finding_codes_are_closed_stable_and_ascii` | `tests/import.rs:626`、`:666`、`:190` |
| CAP-092 四工具注册 | `all_four_skills_are_registered_tools_with_valid_specs`、`every_skill_declares_at_least_one_capability_so_every_call_is_audited` | `tests/content.rs:48`、`:96` |
| CAP-092 工具权限 | `a_deny_all_grant_refuses_every_skill_with_the_manifest_permission_code`、`a_narrow_grant_admits_only_the_skill_whose_capability_it_covers`、`a_refusal_is_audited_with_the_capability_it_asked_for`、`the_audit_log_is_a_new_record_per_adjudication_not_per_session`、`replacing_the_grant_changes_the_next_verdict_without_losing_the_declarations`、`a_capability_error_maps_to_the_manifest_code_only_for_permission` | `tests/content.rs:124`、`:163`、`:203`、`:231`、`:258`、`:274` |
| CAP-092 四个技能跑通 | `generation_runs_end_to_end_and_is_marked_unsourced`、`research_relays_the_callers_sources_and_is_therefore_sourced`、`continuity_reports_a_conflict_through_the_tool_and_the_output_is_valid`、`frontend_tools_emits_static_html_and_escapes_the_component_name` | `tests/content.rs:296`、`:324`、`:348`、`:369` |
| CAP-092 坏入参不污染审计 | `a_call_with_bad_arguments_is_refused_before_it_is_audited`、`an_invalid_session_id_is_refused_with_its_own_code`、`running_without_a_grant_fails_at_the_permission_step_not_at_the_tool` | `tests/content.rs:390`、`:426`、`:443` |
| CAP-092 来源标注 | `an_unsourced_assertion_is_detectable_and_named_by_index`、`a_fully_sourced_set_passes_the_requirement`、`confidence_is_a_fixed_point_integer_with_a_hard_ceiling`、`a_source_origin_must_be_non_empty_bounded_and_control_free`、`an_empty_source_list_is_marked_rather_than_refused` | `tests/content.rs:464`、`:493`、`:510`、`:534`、`:548` |
| CAP-092 坏输出 | `bad_output_is_refused_with_a_closed_code_and_never_panics`、`output_over_the_byte_ceilings_is_refused`、`too_many_sources_are_refused_rather_than_truncated`、`active_markup_is_refused_wherever_it_hides_in_the_output`、`the_continuity_output_requires_text_and_conflicts_and_bounds_the_list`、`a_frontend_output_requires_html_and_refuses_active_markup_in_it`、`the_content_error_codes_are_closed_and_stable` | `tests/content.rs:567`、`:619`、`:633`、`:646`、`:669`、`:684`、`:705` |
| CAP-092 连续性检查 | `a_person_named_two_ways_is_reported_as_a_variant`、`a_shortened_name_is_reported_as_a_variant_but_a_different_name_is_not`、`a_timeline_that_runs_backwards_is_reported`、`a_timeline_that_moves_forward_or_stays_put_is_consistent`、`continuity_is_deterministic_and_reproducible`、`continuity_refuses_input_over_the_byte_ceiling`、`the_conflict_kind_codes_are_closed_and_stable`、`a_continuity_report_is_bounded_to_the_conflict_ceiling` | `tests/content.rs:747`、`:768`、`:782`、`:793`、`:807`、`:826`、`:835`、`:850` |
| CAP-100 取消幂等 + 有限步到终态 | `cancel_reaches_a_terminal_state_from_every_state_in_one_step`、`cancel_is_idempotent_and_never_leaves_a_terminal_state`、`a_cancel_request_is_the_cooperative_half_and_is_repeatable`、`every_state_has_a_stable_name_and_exactly_three_are_terminal`、`transitions_out_of_a_terminal_state_are_refused`、`starting_twice_is_refused_and_a_failure_keeps_its_reason` | `tests/chat.rs:74`、`:107`、`:131`、`:153`、`:185`、`:211` |
| CAP-100 分片顺序 | `deltas_are_accepted_only_in_contiguous_order`、`a_skipped_sequence_is_a_gap_not_a_guess`、`a_repeated_sequence_is_a_duplicate_and_not_a_second_copy`、`a_lower_sequence_is_reported_as_a_duplicate_because_stored_sequences_are_contiguous`、`a_delta_over_the_byte_ceiling_is_refused`、`the_delta_count_ceiling_is_enforced_before_the_map_grows_past_it`、`a_delta_outside_the_running_state_is_refused_with_its_own_code`、`the_partial_text_is_rebuildable_from_the_stored_deltas` | `tests/chat.rs:252`、`:271`、`:294`、`:313`、`:337`、`:349`、`:371`、`:392` |
| CAP-100 断流恢复 + 去重 | `resume_names_exactly_the_unacknowledged_tail`、`resume_from_the_newest_sequence_has_nothing_to_send`、`resume_from_before_the_first_delta_returns_the_whole_stream`、`an_acknowledgement_cannot_run_ahead_of_the_stream_or_backwards`、`a_redelivered_delta_is_ignored_not_stored_twice`、`a_repeat_with_different_text_is_a_conflict_between_two_streams`、`a_clean_stream_and_a_flaky_stream_converge_on_the_same_conversation`、`the_delivery_outcomes_have_stable_names` | `tests/chat.rs:416`、`:437`、`:447`、`:463`、`:480`、`:501`、`:518`、`:544` |
| CAP-100 重连退避（纯函数、有上限） | `the_default_policy_doubles_up_to_its_ceiling`、`the_backoff_ceiling_holds_for_an_absurd_attempt_number`、`giving_up_is_decided_by_the_attempt_number_alone`、`the_policy_refuses_values_that_would_make_it_a_time_bomb` | `tests/chat.rs:558`、`:570`、`:589`、`:616` |
| CAP-100 part 顺序可回放可比较 | `a_message_replays_its_parts_in_order`、`a_log_replays_every_part_in_message_then_part_order`、`two_logs_built_the_same_way_compare_equal`、`a_message_cannot_hold_more_parts_than_its_ceiling`、`a_tool_call_part_keeps_the_call_it_carries` | `tests/chat.rs:698`、`:725`、`:771`、`:792`、`:814` |

### 4.2 关键断言的真实语义（带具体数字与字符串）

**CAP-090 — 分块守恒。** 200 KiB（204800 B）文本按 64 KiB 上限分块 → `chunks.len() == 4`，每块 `byte_len() <= 65536`，
拼接结果与原文 `assert_eq!(rebuilt, original)` **并且** `assert_eq!(rebuilt.as_bytes(), original.as_bytes())`，
`total == original.len() == 204800`（`tests/import.rs:361-379`）。块数上限两侧都是真的：`"x".repeat(255) + "\n"`（256 B）
重复 **65536** 次、上限 256 → `assert_eq!(chunks.len(), MAX_CHUNKS)` 通过（`tests/import.rs:467`，上界不是差一错误）；
同一份文本再加一行（65537 块）→ `chunk` 返回 `ImportErrorCode::TooManyChunks`，拼写 `import_too_many_chunks`
（`tests/import.rs:478`，界外被拒而不是静默丢弃）。
CJK 单行超限时按字符边界切，每块满足 `chars * 3 == byte_len`（`tests/import.rs:413`）。

**CAP-090 — 体检计数。** `<script src="x"></script>` → `ScriptInjection == 2`（开标签 + 闭标签各一次）；
`data:text/html;base64,AAAA` → `DataUri == 1`，而 `data:image/png;base64,AAAA` → `DataUri == 0`（惰性媒体类型不算活动）；
`javascript:alert(1)` → `SuspiciousScheme == 1`，`ftp://example.com/file` → `1`，`https://example.com/page` → `0`
（只有 http/https 是文档可以链接的协议）。超限行按 `chars().count() > 4096` 判定，一行算一个 `OverlongLine`。
U+202A 落在 `\u{202A}..=\u{202E} | \u{2066}..=\u{2069}` → `BidiControl`，且 `is_hard() == true`。

**CAP-090 — 部分失败。** 512 字节分块、文档里混入 `<script>alert('injected')</script>` 一行 →
`first_failure() == Some(ImportErrorCode::RejectedContent)`、`code().as_str() == "import_rejected_content"`、
干净块照收；先断言两边 id **互不重叠**（`accepted` 里没有一个出现在 `failed`），再把并集排序后**逐项等于 `0..n`**（`tests/import.rs:530-545`），
即「要么被接受要么被拒，没有块消失也没有块被判两次」。

**CAP-092 — 权限。** `CapabilityGrant::deny_all()` 下四个技能各被拒一次：
`error.code() == ContentErrorCode::PermissionNotGranted`、
`error.manifest_code() == Some(ManifestErrorCode::PermissionNotGranted)`、
`manifest_code().as_str() == "manifest_permission_not_granted"`、`detail()` 含 `code=`；
审计日志 `len() == 4` 且 `count_denied() == 4`（`tests/content.rs:124-160`）。窄授权（只有 `filesystem:scratch`）
只放行 `content_generation`，另外三个的审计事件 `tool` 逐项等于
`["continuity_check", "research_assistant", "frontend_tools"]`，拒绝 detail 含 `filesystem:asset_read` 与 `filesystem_not_granted`。
坏入参（`"{"`、`{"prompt":""}`、多余字段）在审计**之前**就被拒，`audit().len() == 0`。

**CAP-092 — 来源标注。** `{"text":"a draft","sources":[]}` 被**标记**为 `unsourced` 而不是被拒（草稿合法）；
`unsourced_indexes(&items) == [1]` 精确指出第 2 条无来源；`require_sources` 报
`content_unsourced_assertion`，detail 含 `item 1`。`Confidence` 是 `u16` 基点：`FULL == 10000`、`as_percent() == 100`、
`from_basis_points(10001)` 被拒为 `content_malformed_confidence`。`research_assistant` 把调用方给的
`doc-42`/9000 bp 原样转发 → `as_percent() == 90`。

**CAP-092 — 坏输出与连续性。** 11 种坏形状各命中一条封闭码（含 `content_forbidden_markup`、
`content_output_missing_field`、`content_malformed_confidence`），全程无 panic；12 个活动标记
（`<script`/`<iframe`/`<object`/`<embed`/`<style`/`javascript:`/`vbscript:`/`data:text/html`/`onerror=`/…）
逐个被拒，detail 含 `active markup`。连续性：`李明` vs `李铭` → 1 条 `continuity_person_name_variant`；
`李明远` → `李明` 算变体（≤2 字前缀差），`李明` → `张三` 不算；`第3天` → `第2天` →
`continuity_timeline_regression`，`conflict.detail == "existing_day=3 incoming_day=2"`；同输入两次
`assert_eq!(first, second)`（报告可比较）。

**CAP-100 — 取消。** 遍历 `ConversationState::ALL`（6 个）逐个 `cancel()`，`is_terminal()` 恒为真，
非终态的 3 个落到 `Cancelled`、已是终态的 3 个保持原状；`transitioned == !state.is_terminal()`。
第二次、第三次 `cancel()` 返回 `false` 且状态不变（幂等）。

**CAP-100 — 分片与恢复。** 收下 0..3、`ack(1)` 后 `resume_from(1) == ResumeRange { from: 2, to: 3 }`、
`len() == 2`、`contains(2) && contains(3) && !contains(1)`；`resume_from(u64::MAX) == None`。
跳号 2（期望 1）→ `chat_delta_gap`；重号 1 → `chat_delta_duplicate`；同序号不同文本 →
`chat_delta_conflict` 且保留原文本；重复投递 `deliver(1, "b")` → `duplicate_ignored`，
`delta_count()` 不变；「干净流（0,1,2,3）」与「重发流（0,1,1,2,3）」最终 `assert_eq!(clean, flaky)`。

**CAP-100 — 退避。** `ReconnectPolicy::default()` = base 1 / factor 2 / max 64 / max_attempts 6，
`(0..8).map(delay_ticks)` 逐项等于 `[1, 2, 4, 8, 16, 32, 64, 64]`；`delay_ticks(u32::MAX) == 64`
（饱和乘 + 上限，不会挂）；`ReconnectPolicy::new(2, 3, 100, 4)`：`backoff(3) == Backoff { delay_ticks: 54, should_give_up: false }`
（2 × 3³ = 54）、`backoff(4) == { delay_ticks: 100, should_give_up: true }`；六种非法参数
（base 0、factor 1、factor 17、max<base、max_attempts 0、max_attempts 33）一律 `chat_invalid_policy`。

## 5. 变异表

脚本 `D:\WorldCreation\.tmp\run-mutations.ps1` 用 `[System.IO.File]::ReadAllText/WriteAllText` +
`UTF8Encoding($false)` 做**逐字节还原**。六条变异全部真红（exit 101），`filtered out` 说明只跑了被瞄准的那一条。
还原后重跑 `cargo test -p agent-runtime --all-targets`：**394 passed / 0 failed**（当时的树）；
其后补了 1 条分块数越界测试（`the_chunk_ceiling_refuses_the_chunk_after_the_last_one`），最终为 **395 passed / 0 failed**。
变异是在补测之前的代码上做的，靶测试与 `src/**` 的变异点都没有被补测改动过。

| # | 能力 | 变异 | 靶测试 | 原始失败文本（节选） | 日志 |
|---|---|---|---|---|---|
| m1 | CAP-090（装饰守卫：分块守恒） | `importer.rs`：`for line in text.split_inclusive('\n')` → `split('\n')` | `two_hundred_kibibytes_chunk_back_to_the_exact_original_bytes` | `panicked at crates\agent-runtime\tests\import.rs:372:5: assertion `left == right` failed: chunks must concatenate byte for byte` / `left: "line: the quick brown fox … and again.line: …"`（换行被吃掉，共 201507 字符）/ `right: "line: the quick brown fox … and again.\nline: …"`（共 208113 字符） | `mutations/m1-chunk-conservation.log` |
| m2 | CAP-090（装饰守卫：双向控制符检测） | `importer.rs`：`'\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => bidi += 1,` → `=> {}` | `bidirectional_control_characters_are_flagged_as_hard` | `panicked at crates\agent-runtime\tests\import.rs:251:9: assertion `left == right` failed: '\u{202a}' must be reported as a bidi control` / `left: 0` / `right: 1` | `mutations/m2-bidi-detection.log` |
| m3 | CAP-092（来源标注） | `content.rs`：`Sourced::is_unsourced()` 体 `self.sources.is_empty()` → `false` | `an_unsourced_assertion_is_detectable_and_named_by_index` | `panicked at crates\agent-runtime\tests\content.rs:472:5: assertion failed: unsourced.is_unsourced()` | `mutations/m3-unsourced-detection.log` |
| m4 | CAP-092（坏输出：活动标记） | `content.rs`：`if let Some(token) = first_markup(candidate) {` → `first_markup("")` | `bad_output_is_refused_with_a_closed_code_and_never_panics` | `panicked at crates\agent-runtime\tests\content.rs:608:14: this output is supposed to be refused: ValidatedOutput { skill: ContentGeneration, text: "<script>alert(1)</script>", sources: [], conflict_count: 0, unsourced: true }` | `mutations/m4-forbidden-markup.log` |
| m5 | CAP-100（装饰守卫：重复投递去重） | `chat.rs`：`return Ok(DeliveryOutcome::DuplicateIgnored);` → `return Ok(DeliveryOutcome::Applied);` | `a_redelivered_delta_is_ignored_not_stored_twice` | `panicked at crates\agent-runtime\tests\chat.rs:489:5: assertion `left == right` failed` / `left: Applied` / `right: DuplicateIgnored` | `mutations/m5-delta-dedup.log` |
| m6 | CAP-100（退避上限/放弃判定） | `chat.rs`：`attempt >= self.max_attempts` → `attempt > self.max_attempts` | `giving_up_is_decided_by_the_attempt_number_alone` | `panicked at crates\agent-runtime\tests\chat.rs:594:5: assertion failed: policy.should_give_up(4)` | `mutations/m6-backoff-ceiling.log` |

无存活变异。三条能力各至少一条（CAP-090 两条、CAP-092 两条、CAP-100 两条），其中 m1（分块守恒）、
m2（双向控制符）、m5（去重）正是「看起来最像装饰」的三个守卫，全部真红。
m6 额外证明 `should_give_up` 的边界是 `>=` 而不是 `>`：改一个比较符就让 `max_attempts=4` 时的第 4 次尝试被误放行。

## 6. 偏差

1. **`Conversation::complete()` 改名为 `finish()`。** `tests/source_hygiene.rs` 禁止 `src/**` 出现字面量
   `.complete(`（沿用 JOB-0011 对模型客户端的禁令）。改名保留了「只从 `Running` 到 `Complete`」的语义，
   也避免了用 `#[allow]` 绕过守卫。
2. **`ImportErrorCode::InvalidUtf8` 与 `ChatErrorCode::DeltaOutOfOrder` 是防御码，实际不可达。**
   `decode` 只有在 `detect` 已证明是 UTF-8 后才会解 UTF-8；`Conversation` 已存序号恒连续（先命中
   `DeltaDuplicate` 再谈 `< next_seq`）。两条码都保留在封闭集里并在测试中显式记为「防御码」——
   宁可有一条永不触发的码，也不要出现「未知失败」。
3. **模块文档里不能写 `std::fs` 这类字面量。** 第一版 `importer.rs` 的 `//!` 注释列了
   `std::fs`、`std::net`、`std::process`，`tests/source_hygiene.rs::the_crate_never_touches_world_state_or_storage`
   直接变红（它扫**原始文本**，包括注释）。改成「filesystem, network, process, socket and database-driver paths」。
   这不是妥协，是那条守卫的正确行为：注释里的路径也会被读者当成可复制粘贴的写法。
4. **GB18030 只判形状、不解码。** 没有 GB 解码依赖，`decode` 返回 `UnsupportedEncoding` 而不是猜。
   测试 `gb18030_is_detected_by_shape_but_refused_rather_than_guessed` 把这个「拒」钉死；
   `valid_utf8_wins_over_the_gb18030_shape_so_cjk_is_never_misread` 反向钉住了
   `looks_like_gb18030("中文".as_bytes()) == true` 这一事实——GB18030 字节文法与 UTF-8 重叠，
   所以**判定顺序**（BOM → UTF-8 → GB → Unknown）才是保护，不是可选项。
5. **`Confidence` 用 `u16` 基点而非 `f64`。** 定点整数让「90%」在任何平台都是 `9000`，
   且 `from_basis_points(10001)` 能确定性被拒（`content_malformed_confidence`）。

## 7. 未验证 / 已知缺口 / 主理人需同步清单

### 7.1 未验证

1. **没有任何真实 IO 路径**：没有读过一个真实文件、没有开过一个 socket、没有起过一个进程。
   `import`/`scan`/`chunk` 收的是 `&[u8]`/`&str`，上游真要接文件时这一层未被任何测试覆盖。
2. **没有 fuzz / 属性测试**：分块守恒测的是固定样本（200 KiB、超长 CJK 行、65536 块边界），
   不是「任意输入都守恒」的随机验证。
3. **没有性能测量**：8 MiB 上限下 `decode`/`scan`/`chunk` 的耗时、内存峰值未测（本 crate 禁读时钟，
   测量只能在外部做）。
4. **GB18030 判定率未标定**：只用人工构造的字节序列验证了形状文法，没有真实 GB18030 语料，
   误判率未知（且真实解码根本不存在）。
5. **没有并发**：三个模块全是同步纯逻辑，`Conversation` 不是线程安全的，多路复用未被考虑或验证。
6. **没有 UI**：导入页、聊天面板、来源引用的展示都没做，所以「用户看得到吗」全部未验证。
7. **`content_generation` / `research_assistant` 不产生真实内容**：前者返回 `[{style}] {prompt}` 占位，
   后者只转发调用方给的来源。它们的「输出质量」不可评，只能评契约。

### 7.2 主理人需同步清单（本 job 无 `docs/**` 写权限）

**(a) `docs/06-feature-matrix.md` §1.1（已交付与部分交付的能力表）新增三行**，建议逐字采用：

```
| CAP-090 | 小说/文本/共享资料导入 | 0028 | 部分 | `importer`：BOM/严格 UTF-8/UTF-16 判定与解码、8 条封闭体检码（零宽/双向控制/控制符/超长行/`<script`/活动 `data:`/可疑协议/替换符）、行边界分块（200 KiB 按 64 KiB 切 4 块逐字节回原文）、部分失败 `ImportReport{accepted,failed}`；**缺口：不读文件（收 `&[u8]`）、GB18030 只判形状不解码（`import_unsupported_encoding`）、无 Studio 导入页、无进度/取消** |
| CAP-092 | 内容生成、连续性检查、研究、前端工具 | 0028 | 部分 | 四个技能接 `ToolRegistry` schema + `CapabilityRegistry::adjudicate` + 逐次 `CapabilityAuditLog`（拒绝复用 `manifest_permission_not_granted`）；22 条封闭 `ContentErrorCode`；`Sourced` 来源标注（`Confidence` 为 u16 基点）与 `content_unsourced_assertion`；连续性冲突 2 类（人名变体、时间线回退，`existing_day=3 incoming_day=2`）；**缺口：不调模型（生成是确定性占位）、不联网检索（只转发调用方来源）、无前端技能产物与 UI** |
| CAP-100 | 会话、消息、流式聊天 | 0028 | 部分 | `Conversation` 六状态机（`cancel()` 从任意状态一步到终态且幂等）、分片严格序号（gap/duplicate/conflict 各有码）、`resume_from` 给出未确认区间、重复投递 `duplicate_ignored` 去重、`ReconnectPolicy` 纯函数退避 `[1,2,4,8,16,32,64,64]` 有上限；**缺口：无真实 SSE/WebSocket 传输、无会话/消息持久化、无聊天 UI、取消未传播到 sidecar** |
```

同时在 §1.1 的表头说明里补一句：这三行由 **JOB-0028** 于 2026-11-17 首次登记（此前只存在于注册表 §10/§11，
读者会误以为没开工）。§10 第 205 行、§11 第 207/219 行的注册表行本身**不需要改**——它们的「最小验收」列
（大文件、编码、恶意内容、部分失败 / 工具权限、来源标注、坏输出 / 重连、取消、断流恢复）已经与本 job 的
证据一一对应；若要更醒目，可在该列后加脚注「纯逻辑已交付，IO 见 JOB-0028 verification §8」。

**(b) `docs/03-implementation-plan.md` §2 批次总览表**在 JOB-0025 行之后新增：

```
| JOB-0028 | Agent 层三条能力（CAP-090/092/100，**已交付（部分）** 2026-11-17；三条 CAP 全判「部分」：导入不读文件、内容不调模型、聊天无传输） | 封闭错误码 + 纯逻辑状态机；io-free 红线不破（`agent-runtime` 43 文件 0 io hit） | 0011 |
```

**(c) `docs/03` §2「进行中的批次与已落地的部分」表**新增一行：

```
| JOB-0028 | `cargo test -p agent-runtime --all-targets` **395 passed / 0 failed / 19 target**（基线 290 / 16，+105 = 35 import + 36 content + 34 chat）；clippy `-D warnings` / fmt exit 0；boundary `modules=26 packages=23 dependency_edges=49 files_scanned=445 violations=0` 且 `io-free scan agent-runtime: 43 .rs file(s) … 0 io hit(s)`；六条变异真红（分块守恒、双向控制符、无来源检测、活动标记、分片去重、退避上限） |
```

**(d)** 若要把 JOB-0028 计入「2026-11-17 新增交付（均 `partial`）」那句列举（`docs/03:48`），
在 JOB-0020 之后加「JOB-0028 Agent 层三条能力」。

## 8. 判定（逐 CAP）

| CAP | 施工前 | 施工后 | 判定 |
|---|---|---|---|
| CAP-090 小说/文本/共享资料导入 | 未开工（注册表登记，`crates/**` 无对应实现） | 解码/体检/分块/部分失败 + 35 条测试 | **部分** |
| CAP-092 内容生成、连续性检查、研究、前端工具 | 未开工 | 四技能骨架 + 权限/审计/来源/坏输出/连续性 + 36 条测试 | **部分** |
| CAP-100 会话、消息、流式聊天 | 未开工 | 六状态机 + 分片/恢复/去重/退避/part 回放 + 34 条测试 | **部分** |

**CAP-090 缺的是「谁把字节交进来」这一层**：真实文件读取与目录监视（如果归 `agent-api`/`app-api`，
它必须自己拥有 IO 并调用 `import(&bytes, &policy)`）、GB18030 真实解码（需新依赖，须单独批准）、
Studio 的导入页与导入进度/取消。

**CAP-092 缺的是「模型与网络」这一层**：真实生成（`model-client` 的 `ModelPort`，只能在 `app-api` 里接，
本 crate 连 `model_client::` 字面量都被 `source_hygiene` 禁止）、真实研究检索（网络客户端）、
前端技能的真实产物与渲染、技能与产物的持久化。

**CAP-100 缺的是「传输与持久化」这一层**：真实 SSE/WebSocket 传输（`app-api`）、会话与消息落库、
聊天 UI、以及把 `cancel()` 传到 sidecar 的 `CancelToken`（`model-client`）。

三条都是**部分**，而且缺口的形状完全一致：**纯逻辑在 `agent-runtime`，IO/UI 在它之外**。
这不是「没做完」的托词——`io_free` 是机器断言的红线，本 job 选择了守住它，并把缺口的形状写死在这里。

## 9. 结论

- 三条 Agent 层能力从「注册表里未开工」推进到「纯逻辑与封闭码契约已交付、判定部分」，判定口径与前 27 个 job 一致。
- 测试 **290 → 395**（+105），target **16 → 19**；clippy `-D warnings`、`fmt --check`、`boundary-check` 全绿；
  `io-free scan agent-runtime: 43 .rs file(s) … 0 io hit(s)` —— 文件数涨了 6 个，命中数仍是 0。
- 六条变异全部真红，每条都记了原始失败文本（含 `left`/`right` 值），没有一条靠「换一个更容易的变异」充数。
- 值得下游注意的两条硬事实：
  1. **GB18030 的字节文法与 UTF-8 重叠**（`looks_like_gb18030("中文".as_bytes()) == true`），
     所以编码判定顺序是安全属性，不是实现细节；谁改顺序，CJK 文档就会被误判。
  2. **`Conversation` 已存序号恒连续**，因此「乱序」在严格追加路径上永远先表现为「重复」；
     `chat_delta_out_of_order` 是防御码。写客户端时不要依赖它来发现乱序。
- 诚实清单：本 job **没有**任何真实 IO、没有 fuzz、没有性能数字、没有 UI、没有真实模型输出。
  它能证明的是「契约与纯逻辑成立」，不能证明「功能可用」。
