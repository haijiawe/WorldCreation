# JOB-0038-training-orchestration 验证记录

> 施工单元 `u-training-lora`。工作树起点 `D:\WorldCreation` HEAD `c7ab15c`，干净。
> 本记录里每一条命令都是在 `D:\WorldCreation\services\training` 下执行的，退出码是
> 命令自己的退出码（不经过管道尾码）。原始输出留档在 `_gates/` 与 `_mutations/`。

## 0. 绑定提交

| 项 | 值 |
|---|---|
| 落地提交 | **`ce6575a`** |
| 前一个已知绿提交 | `d6e5321` |
| 整仓测试 | `cargo test --workspace --all-targets --no-fail-fast` → **163 target / 2826 passed / 0 failed / 8 ignored** |
| 六条收口门禁 | `just verify` exit 0（264 s）、`just test-replay` exit 0、`just test-fault-injection` exit 0（`result=PASS windows=3/3 repeats=1`）、`just test-population` exit 0（四臂 `BIT-IDENTICAL`）、`just test-e2e-rebuild` exit 0（`freshness: OK`） |
| 世界状态 | `SchemaVersion` 仍 **5**；kernel-vectors `3418 bytes / 44 vectors`、world-golden `234 vectors / 33 archetype/seed worlds` 均未重生成 |
| 判定 | **completed**（本 job 范围内实现、测试、变异、文档全部落地）；CAP-112 仍 **partial** |

## 1. 结果

- 状态：`completed`（本 job 范围内实现、测试、变异、文档全部落地）
- 对应 capability 判定：`partial` —— CAP-112 只补上训练服务侧可复现切片，
  GPU 训练、真实 LoRA、worker 池、UI、真模型评估**都没做**（见 §7）
- 完成时间：2026-11-18
- 对应 contract：[contract.md](contract.md)
- 结论：`services/training` 现在能产出**逐字节确定**的训练交付制品（`plan-export`）、
  能驱动**不可逆取消**的进度状态机（`progress`）、能在**无模型**条件下算出
  5 项可数检查并拒绝伪造分数（`eval-audit`）、能在**真子进程被真杀**之后明确报
  `run-state-inconsistent` 而不是静默重启（`run-state`）。测试 391 → **615 passed**，
  既有测试一条未改；六条变异全红且还原后 SHA-256 逐字节一致。

## 2. 变更清单

| 路径 | 变更 | 说明 |
|---|---|---|
| `services/training/worldcreation_training/artifact.py` | 新增 586 行 | `build_plan`/`write_plan`/`load_plan`/`validate_plan_document`/`compute_plan_hash`，三份制品 + `plan_hash`；无时钟、无绝对路径、无探测 |
| `services/training/worldcreation_training/progress.py` | 新增 337 行 | `Progress` 状态机（6 阶段），取消单向幂等，取消后 `advance` 抛 `progress-cancelled`；ETA 由总步数 × 每步秒数算出，`None` = 诚实未知 |
| `services/training/worldcreation_training/runstate.py` | 新增 795 行 | `begin`/`record_step`/`write_checkpoint`/`finish`/`abandon`/`inspect`，独占锁 + 状态自哈希 + checkpoint 绑定；未完成状态默认拒绝 |
| `services/training/worldcreation_training/evalmetrics.py` | 新增 607 行 | `audit_dataset` 5 项可数检查；缺 adapter → exit 3；空 split 长度是 `null` 不是 `0` |
| `services/training/worldcreation_training/cli.py` | 修改 +395 / −6 | 新增 5 个子命令；6 行删除全是文档串与导入表重排，既有 handler 逻辑未动 |
| `services/training/worldcreation_training/__init__.py` | 修改 +80 / −5 | 文档串重写、导出名扩充；`__all__` 仍 `sorted()` |
| `services/training/tests/test_artifact.py` | 新增 525 行 / 43 tests | 确定性、无时间戳、哈希绑定、schedule 算术、陈旧/缺失草稿 |
| `services/training/tests/test_progress.py` | 新增 475 行 / 57 tests | 阶段、basis points、ETA、取消幂等、**取消后拒绝推进**、无时钟 AST |
| `services/training/tests/test_runstate.py` | 新增 743 行 / 65 tests | 锁、自哈希、恢复策略、**4 条真实子进程 + 真杀** |
| `services/training/tests/test_evalaudit.py` | 新增 585 行 / 51 tests | 5 项检查、缺 adapter=3、**输出不含 loss/perplexity/accuracy/bleu** |
| `services/training/README.md` | 修改 +174 / −16 | 标题/状态行、退出码表、四章新内容、未验证清单；新增子命令命令行示例 |
| `jobs/JOB-0038-training-orchestration/contract.md` | 新增 | 契约 |
| `jobs/JOB-0038-training-orchestration/verification.md` | 新增 | 本文件 |
| `jobs/JOB-0038-training-orchestration/run_mutations.py` | 新增 | 变异台（6 条，含还原后 SHA-256 核对） |
| `jobs/JOB-0038-training-orchestration/demo_orchestration.py` | 新增 | 端到端复现脚本（0..9 步断言，退出码即判定） |
| `jobs/JOB-0038-training-orchestration/capture_gates.py` | 新增 | 把 26 条门禁命令的原始输出与退出码落到 `_gates/` |
| `jobs/JOB-0038-training-orchestration/_gates/` | 新增（生成物） | 26 个 `.txt` 原始输出 + `digests.json` + `demo.txt` |
| `jobs/JOB-0038-training-orchestration/_mutations/` | 新增（生成物） | `M1..M6.pytest.txt` 原始失败文本、`.mutated.py`、`.restore.txt` |

没有触碰 `crates/**`、`apps/**`、`packages/**`、`tools/**`、仓库根 `tests/**`、
`docs/**`、仓库根 `README.md`、`justfile`。`tests/conftest.py` **未修改**。

`git diff --numstat -- services/training` 实测：

```text
174  16  services/training/README.md
 80   5  services/training/worldcreation_training/__init__.py
395   6  services/training/worldcreation_training/cli.py
```

`cli.py` 的 6 行删除全是文档串改写与导入表重排（`git diff -U0` 逐行确认为
`"""` 段落与 `environment unavailable` 说明），既有的 `export`/`plan`/`run`/
`eval`/`report`/`config`/`growth-export`/`growth-verify` 八个 handler 的**逻辑
一行未动**（`test_cli.py`/`test_growth_cli.py` 全绿即为证）。

## 3. 实测证据（原始退出码）

### 3.1 门禁表

| 命令 | 退出码 | 关键输出 | 留档 |
|---|---|---|---|
| `python -m pytest -q --no-header` | 0 | `615 passed in 9.53s` | `_gates/pytest_full.txt` |
| `python -m pytest -q --no-header`（5 个相关文件） | 0 | `248 passed in 3.41s` | `_gates/pytest_new.txt` |
| `python -m worldcreation_training --help` | 0 | 列出 13 个子命令（含 5 个新增） | `_gates/help_root.txt` |
| `... eval-audit --help` | 0 | 14 行 | `_gates/help_eval_audit.txt` |
| `... plan-export --help` | 0 | 30 行（含 10 个 knob） | `_gates/help_plan_export.txt` |
| `... plan-verify --help` | 0 | 9 行 | `_gates/help_plan_verify.txt` |
| `... progress --help` | 0 | 18 行 | `_gates/help_progress.txt` |
| `... run-state --help` | 0 | 23 行（`--action` 6 个 choices） | `_gates/help_run_state.txt` |
| `... export --archive <a> --out <ds>` | 0 | `EXPORT OK 120 samples` / `split train 80 eval 40` | `_gates/export.txt` |
| `... plan-export … --out plan-a --json` | 0 | `PLAN OK hash 44db3fd9…` | `_gates/plan_export_a.txt` |
| `... plan-export … --out plan-b --json` | 0 | 同上，字节相同 | `_gates/plan_export_b.txt` |
| `... config … --out config-a` | 0 | `CONFIG OK hash 43170117…` | `_gates/config_a.txt` |
| `... config … --out config-b` | 0 | 同上，字节相同 | `_gates/config_b.txt` |
| `... eval-audit … --json` | 0 | 5 项 check 全 pass，`exit_code 0` | `_gates/eval_audit.txt` |
| `... eval-audit --adapter <不存在> --json` | **3** | `ERROR adapter-missing: …`（stdout 空） | `_gates/eval_audit_missing_adapter.txt` |
| `... eval --dataset <ds> --adapter <ad>` | 0 | 占位声明仍在，无分数 | `_gates/eval_placeholder.txt` |
| `... progress --total-steps 30 --step 12 --seconds-per-step 0.9 --json` | 0 | `eta_seconds 16.2` / `fraction_basis_points 4000` | `_gates/progress_running.txt` |
| `... progress … --cancel "user pressed stop" --after-cancel advance --json` | **1** | `ERROR progress-cancelled: progress: cancelled; refusing to advance (cancel is one-way)` | `_gates/progress_cancel_refuses_advance.txt` |
| `... progress … --cancel stop --after-cancel acknowledge --json` | 0 | `phase cancelled` | `_gates/progress_help_after_cancel_acknowledge.txt` |
| `... run-state --action inspect --plan <p>`（空目录） | 0 | `present false` / `consistent true` | `_gates/run_state_inspect_absent.txt` |
| `... run-state --action begin --plan <p>` | 0 | `action fresh step 0/30` | `_gates/run_state_begin.txt` |
| `... run-state --action step --step 12` | 0 | `step 12` | `_gates/run_state_step.txt` |
| `... run-state --action checkpoint --step 12` | 0 | 写 `checkpoint.json` | `_gates/run_state_checkpoint.txt` |
| `... run-state --action begin --plan <p>`（重跑） | **1** | `ERROR run-state-inconsistent: a previous run stopped at step 12 of 30 (phase 'running') and never finished. …` | `_gates/run_state_begin_after_crash.txt` |
| `... run-state --action begin --on-interrupt resume` | 0 | `action resume step 12`, `interruptions 1` | `_gates/run_state_resume.txt` |
| `... plan-verify --plan plan-a --json` | 0 | `PLAN VERIFY OK` | `_gates/run_state_plan_verify.txt` |
| `python jobs/…/demo_orchestration.py` | 0 | 9 项 check 全 `[OK]`，`failures: 0` | `_gates/demo.txt` |
| `python jobs/…/run_mutations.py` | 0 | `all 6 mutations applied, observed red, and restored byte-identically` | 终端 + `_mutations/*.restore.txt` |

基线对照：改动前 `python -m pytest -q` → `391 passed in 6.78s`。改动后 **615 passed**，
`391 + 224`。既有 9 个测试文件全绿（`test_cli.py`/`test_config.py`/`test_dataset.py`/
`test_growth.py`/`test_growth_cli.py`/`test_no_spawn.py`/`test_plan.py`/
`test_redact.py`/`test_report.py` 共 399 passed，其中 `test_no_spawn.py` 32 条）。

### 3.2 `plan_hash` / `config_hash` 复现（两次独立进程）

`_gates/digests.json` 原文（两次 `plan-export` 分别写到 `plan-a`/`plan-b`）：

```text
train_plan.json       16f238f9f7d12eb134a73934c2bf10bc60fc5cbd1f874cee6e8c8c72c111a43e
                      16f238f9f7d12eb134a73934c2bf10bc60fc5cbd1f874cee6e8c8c72c111a43e   same=True
trainer_command.json  5273d0747d4f11a78a6a2711537d5259c14adc89fc7e02bb47abec903972bc8c
                      5273d0747d4f11a78a6a2711537d5259c14adc89fc7e02bb47abec903972bc8c   same=True
peft_config.json      2925e11a2ce4367095462904d3272f1574540df366798beacf99e82fc40dd006
                      2925e11a2ce4367095462904d3272f1574540df366798beacf99e82fc40dd006   same=True
train_config.json     4fea64b5d6730327c1344fc740bec90ff9e97a5ec34f35eb0d763eb9055c4ed9
                      4fea64b5d6730327c1344fc740bec90ff9e97a5ec34f35eb0d763eb9055c4ed9   same=True

plan_hash    44db3fd9d5c27dcd443060635e95569ba002404d6fc3a3e84503983bc2b0ba5e
config_hash  4317011722c299862b24f23a6a99d86eb0aebc6ca5cb2c9a3ad73fa0385b147d
```

`demo_orchestration.py` 在**另一台进程、另一个临时目录**里复跑了同一组命令，得到
同一个 `plan_hash 44db3fd9…` 与 `config_hash 43170117…`，三个制品字节相同
（`_gates/demo.txt` 的 `=== summary ===` 段）。`eval-audit` 的 `--json` 两次 stdout
sha256 也相同：`5d9d6e13cfb42de3e1b2569702ef94037a3a63ce0dc1adde3c030bbe7ca475f6`。

### 3.3 `plan-export` 产物的形状（`_gates/plan_export_a.txt` 节选）

```json
"schedule": {
  "micro_batch_size": 1, "gradient_accumulation_steps": 8,
  "effective_batch_size": 8, "world_size": 1,
  "steps_per_epoch": 10, "total_steps": 30, "warmup_steps": 0,
  "eval_every_steps": 10, "checkpoint_every_steps": 10
},
"estimate": {
  "params_billions": 7.0, "estimated_vram_gib": 5.86,
  "estimated_step_seconds": 0.865, "estimated_total_hours": 0.007208
}
```

`steps_per_epoch = ceil(80 / (1 × 8)) = 10`，`total_steps = 10 × 3 = 30` —— 只数
train split 的 80 条，不数 120 条全部样本。这条算术由
`test_a_dataset_without_train_samples_cannot_be_planned` 反向钉住（变异 M4）。

## 4. 行为覆盖

| CAP / 判据 | 结果 | 证据 |
|---|---|---|
| 计划物化：两份 `train_plan.json` 逐字节相同 | pass | `_gates/digests.json` 的 `identical` 全 `true` |
| 计划物化：制品不含时间戳 | pass | `test_artifact.py` 用 `\d{4}-\d{2}-\d{2}` 正则 + `exported_at`/`created_at`/`timestamp` 三键缺席 + AST 断言无 `time`/`datetime`/`calendar`/`zoneinfo` 导入 |
| 计划物化：`plan_hash` 可复算且能抓篡改 | pass | `test_a_tampered_document_is_refused_by_its_own_hash`；变异 M3 |
| 计划物化：陈旧/缺失草稿被 `plan-verify` 抓到 | pass | `test_plan_verify_reports_a_stale_draft`（exit 1 + `peft_config.json:plan-hash-mismatch`） |
| 进度：阶段机走完 `pending→running→completed` | pass | `test_progress.py` 57 passed |
| 进度：ETA 由已知总步数算，不读时钟 | pass | `eta_seconds(0.9)` = 16.2；`eta_seconds(None) is None`；AST 无 `time` 导入 |
| 取消：单向且幂等 | pass | `request_cancel()` 首次 `True` 之后 `False`；11 条测试覆盖 |
| 取消：**取消后必须拒绝继续** | pass | CLI exit **1** `progress-cancelled`（`_gates/progress_cancel_refuses_advance.txt`）；变异 M2 让取消变提示，11 条测试红 |
| 评估：5 项可数检查都能算 | pass | `_gates/eval_audit.txt`：`adapter-present`/`completion-format` 40/40/`eval-split-nonempty` 40/`length-coverage` 40/40/`redaction-residue` 0 |
| 评估：**缺模型必须 exit 3 而不是 0.0** | pass | `_gates/eval_audit_missing_adapter.txt` exit **3**，stdout 空；变异 M1 让它返 0，3 条测试红 |
| 评估：输出不含 loss/perplexity/accuracy/bleu | pass | `test_evalaudit.py` 断言 7 个词（含 `rouge`/`f1`/`score=`）一个都不出现 |
| 评估：未测量的长度是 `null` 不是 `0` | pass | `test_an_empty_split_reports_null_lengths_never_zero`；变异 M6 红 |
| 崩溃：真子进程被真杀后状态不一致 | pass | `test_a_real_kill_leaves_an_interrupted_state`（`Popen.kill()`，断言 `poll() is None` 后才杀） |
| 崩溃：重跑明确报不一致并退非 0 | pass | `_gates/run_state_begin_after_crash.txt` exit **1**；变异 M5 让它静默 reset，8 条测试红 |
| 崩溃：`--on-interrupt resume` 从检查点续 | pass | `_gates/run_state_resume.txt` exit 0，`step 12`、`interruptions 1` |
| 崩溃：锁窗口（加锁但未写状态）也是错误 | pass | `test_a_real_kill_before_the_state_is_written_leaves_only_a_lock` |
| 封闭错误码集合完整 | pass | 4 个模块各自的 codes 元组断言 sorted+unique+长度（7/6/9/7） |
| 零 spawn | pass | `tests/test_no_spawn.py` 32 passed，新增 4 个模块自动进入扫描 |
| 零第三方依赖 | pass | 4 个新模块只 import stdlib（`hashlib`/`json`/`math`/`os`/`pathlib`/`dataclasses`/`typing`/`__future__`） |
| 不读世界数据目录 | pass | grep `AppData|com\.worldcreation|world\.sqlite|\.wcsnap|<data_dir>` 零命中 |

## 5. 确定性和恢复

- **Golden/hash**：`plan_hash` = `sha256(canonical-json(document − plan_hash))`；
  `config_hash` 沿用 JOB-0012 的算法。两者在同一输入下两次独立**进程**运行相同
  （§3.2）。`state_hash`/`payload_hash` 同样是规范化 JSON 的 SHA-256，且
  `runstate.py` 在读回文件时**重算并比对**，改一个字节 → `run-state-corrupt`。
- **回放**：`demo_orchestration.py` 是可重跑的端到端脚本，退出码即判定；它在
  临时目录里重建归档 → 导出 → 物化 → 审计 → 进度 → 崩溃/恢复，9 项 check 全
  `[OK]`（`_gates/demo.txt`）。
- **存档 round-trip**：`Progress.from_document(progress.to_document())` 保相位与步数；
  `runstate.read_state`/`read_checkpoint` 读回后重算哈希，不一致即拒。
- **故障注入**：六条变异（§5.1）+ 四条真实子进程杀进程测试 + 一条「改动一条消息
  后 `eval` 仍不产分数」的反向断言。
- **未覆盖的边界**：见 §7 —— 没有真训练进程，所以「训练器写回 step」「训练器写
  checkpoint」这两条路径只有本包的 `record_step`/`write_checkpoint` 被直接测过，
  没有真实训练器参与。

### 5.1 变异表（`run_mutations.py`，六条全红，还原逐字节一致）

| ID | 类型 | 改了哪一行 | 退出码 | 抓到的测试 | 原始失败文本（节选） |
|---|---|---|---|---|---|
| M1 | **改语义换通过** | `evalmetrics.py`：缺 adapter 时 `raise EnvironmentUnavailable(code="adapter-missing")` → `return {...digest "0"*64, file_count 0, ...}` | 1 | `test_a_missing_adapter_is_exit_3_not_a_zero`、`test_a_missing_adapter_writes_no_audit_file`、`test_eval_audit_of_a_missing_adapter_exits_3_and_prints_no_json` | `E  Failed: DID NOT RAISE EnvironmentUnavailable` / `E  AssertionError: assert 1 == 3` |
| M2 | **改语义换通过** | `progress.py`：删掉 `self._phase = "cancelling"`，取消只记 reason | 1 | 11 条，含 `test_a_cancel_is_one_way_and_advance_is_refused_after_it`、`test_advance_only_works_while_running[cancelling]`/`[cancelled]`、`test_progress_after_cancel_advance_exits_1_with_the_refusal` | `E  Failed: DID NOT RAISE DataError` / `E  AssertionError: assert 'running' == 'cancelling'` |
| M3 | 篡改证据 | `artifact.py`：`compute_plan_hash` 直接 `return "0"*64` | 1 | `test_renaming_the_dataset_changes_the_hash`、`test_the_same_document_hashes_differently_when_one_field_changes`、`test_a_tampered_document_is_refused_by_its_own_hash`、`test_plan_verify_reports_a_stale_draft` | `E  AssertionError: assert '0000…0000' != '0000…0000'` / `E  AssertionError: assert 0 == 1` |
| M4 | 算术 | `artifact.py`：`train_samples = summary.sample_count`（数全部样本而不是 train split） | 1 | `test_a_dataset_without_train_samples_cannot_be_planned` | `E  Failed: DID NOT RAISE DataError` |
| M5 | **改语义换通过** | `runstate.py`：崩溃分支前插 `on_interrupt = "reset"`，把「报不一致」降级成「静默重来」 | 1 | 8 条，含 `test_a_second_begin_on_an_unfinished_run_is_refused`、**`test_a_real_kill_leaves_an_interrupted_state`（真子进程 + 真杀）**、`test_resume_continues_from_the_checkpoint_and_counts_the_interruption`、`test_run_state_begin_then_inspect_then_refusal` | `E  Failed: DID NOT RAISE DataError` / `E  AssertionError: assert 'fresh' == 'resume'` / `E  AssertionError: assert 0 == 1` |
| M6 | **改语义换通过** | `evalmetrics.py`：空 split 的 `"min": None` → `"min": 0` | 1 | `test_an_empty_split_reports_null_lengths_never_zero` | `E  assert 0 is None` |

六条全部 `restored=True`，`_mutations/M*.restore.txt` 里成对记录变异前后 SHA-256：

```text
artifact.py     before 773e650d019768133ae0813ff1acd0235a166ce98fb94011cc49fcf17b3eaaf7
                after  773e650d019768133ae0813ff1acd0235a166ce98fb94011cc49fcf17b3eaaf7
progress.py     before 4c5e0da0a7f6477cd8aab64cd9af9e0c8608c94e179e59dec4b07d2a1297f8b3  (同)
runstate.py     before e5bb654ed55ded47a2c4c9c3bb74fb27b8afca6c925720c766ae9bde6f90ce51  (同)
evalmetrics.py  before 27bb40eb53d23df0df2c6e596e17b6cc5950390a1bbffe6a2fb81bafccac5a28  (同)
```

`run_mutations.py` 自身退出码 0；若任一变异没被应用、没变红、或还原不一致，它退 1。
**这次记录的第一次运行确实退 1**：M5 的锚点在 `runstate.py` 里找不到（原文件是
CRLF 行尾，锚点字符串是 LF），驱动器报 `M5: anchor found 0 times, skipped` 并
`not applied: M5`。把 `runstate.py` 规范化成 LF（与包内其余 13 个文件一致）后重跑，
六条全红。这个失败没有掩盖：它被记录在案，也是 `run_mutations.py` 会因「变异未
应用」而退 1 的实证。

## 6. 偏差

- **与 contract 的范围偏差**：无。四件交付物（物化、进度/取消、诚实评估、
  崩溃恢复）全部落地，写作用域严格限制在 `services/training/**` 与
  `jobs/JOB-0038-training-orchestration/**`。
- **实现上的两处自选决定**（不是范围偏差，但需要主事人知道）：
  1. `eval-audit` 的 `RESIDUE_RULES` 只用了 4 条（`r3`/`r4`/`r5`/`r7`），
     **故意排除 `r6-opaque-id`**：SFT 数据集里每条 completion 都合法携带
     32-hex `being_id` 与 36-hex `payload_hex`，把 `r6` 算作残留会让检查恒红。
     `r1`-allowlist 与 `r2`-dictionary 需要审计手里没有的输入，同样排除，并在
     输出里写明「pattern rules only」。
  2. `runstate.abandon()` 返回的文档里带 `abandon_reason`，但**不落盘**：
     `STATE_KEYS` 是冻结形状，多一个字段会让旧读者拒收文件。放弃原因只出现在
     本次调用的返回值里。
- **为什么**：两处都是「不让检查变成恒真/恒假」与「不破坏冻结形状」的直接后果。
- **对架构/依赖/数据格式的影响**：无新依赖、无新 crate、不改任何冻结的
  `sft.jsonl`/`manifest.json`/`train_config.json` 形状；新增的三个制品是**新文件**，
  与既有制品并列，不替换。
- **谁批准**：job 内自决，主事人在 `docs/06`/`docs/03`/`README.md` 同步时复核。

## 7. 未验证与风险

- **没有真 GPU**：`plan.py` 的 CUDA 探测只有 `WORLDCREATION_TRAINING_CUDA` 这条
  环境变量 seam 与 ctypes 探测代码，本 job 一个字节都没在真卡上跑过；
  `estimated_vram_gib 5.86` 是启发性公式，不是测量值。
- **没有真训练**：没有训练循环、没有 LoRA 权重、没有 optimizer、没有 checkpoint
  文件。`trainer_command.json` 里的 `train_sft.py` **在仓库里不存在**，那份 argv
  从未被执行过；`adapter_model.safetensors` 在测试里是几字节的假文件，只用于
  「目录在不在」这条门禁。**没有任何训练器消费过这三份制品。**
- **没有联网**：全程离线，没有模型下载，没有 HF hub 调用。
- **没有 UI**：CAP-112 的 `training` 页面不在本 job。
- **没有 worker 池**：没有多进程/多机调度，`WORLD_SIZE=1` 是常量。
- **`eval` 从未在真模型上跑过**：`eval` 仍是占位；`eval-audit` 的 5 项检查是
  文件级计数，**不评估质量**。一个格式完全合规、长度落在训练集范围内的
  completion 可以毫无意义，审计看不出来。红蓝 `r1`/`r2` 未覆盖，所以形状外的
  泄漏（昵称、音译、未列方言）在这里不可见。
- **`progress` 不测量任何东西**：`--seconds-per-step` 是调用者给的估计，没有真实
  训练器喂步数，所以它的 ETA 是作者估计不是观测。
- **`run-state` 依赖宿主自律**：本包不 spawn 训练器，所以它只能靠「`finish` 缺席」
  判断崩溃；一个在 `finish` 之后才死的训练器看起来是 completed。
- **CRLF/LF 教训**：`runstate.py` 最初是 CRLF，导致变异锚点匹配不到。已统一为 LF
  （与包内其余文件一致），但仓库里没有 `.gitattributes` 强制行尾，后续可能复发。
- **下一 job 必须处理**：①真训练器（哪怕 CPU 上 1 步）来消费 `train_plan.json`；
  ②`docs/06` 的 CAP-112 判定与证据列更新；③`docs/02` §4.1 规则 9 的「数据集/模型
  制品契约」需要把这三个新文件名写进去，否则它们只是实现私约。

## 8. 安全与性能

- **权限/工具/路径**：只读显式传入的 `--dataset`/`--adapter`/`--out`/`--plan`；
  产品代码不 spawn 任何进程（`tests/test_no_spawn.py` 32 条守住）。写操作全部
  是「同目录 `.tmp` → fsync → `os.replace`」，与 JOB-0012 既有做法一致。
- **敏感数据**：`eval-audit` 会对 prompt+completion 跑 4 条脱敏规则并把**计数**写进
  报告，报告里不含原文；`adapter_digest` 只存「相对路径 + 文件 SHA-256」，不含
  绝对路径。数据集里的 `being_id` 是 32-hex 世界内 id，不是人名。
- **崩溃/中断语义**：`run.lock` 用 `O_CREAT|O_EXCL` 独占创建，两进程不能同时拥有
  一个 run；`resume` 必须找到 `plan_hash` 匹配的 checkpoint，且 checkpoint 不能
  落后于已记录步数（`run-state-checkpoint-mismatch`）。
- **性能**：本 job 没有性能目标（无训练）。测试套件 `615 passed in 9.53s`，比基线
  6.78s 慢 2.75s，全部来自新增的 224 条测试（含 4 条真实子进程启动）。单条
  `plan-export` 在 120 条样本的数据集上是毫秒级，没有做基准化。
- **是否阻塞后续**：不阻塞。后续 job 依赖本结果的前提是「不把这三份制品当成
  已验证的训练集成」—— 见 §7。

## 9. 关闭

- **是否允许后续 job 依赖本结果**：yes，但**只允许依赖「格式 + 确定性 + 退出码
  语义」这三件事**。不允许把 `train_plan.json` 当成「训练能跑通」的证据，也不
  允许把 `eval-audit` 的计数当成质量指标。
- **标记 completed 的依据**：contract 第 5 节的 7 条自检全部实测通过（§3/§4），
  六条变异全红且还原逐字节一致（§5.1），端到端 demo 退出码 0（`_gates/demo.txt`）。
- **回滚点**：本 job 只新增文件 + `cli.py`/`__init__.py`/`README.md` 三处修改；
  回滚即删除 4 个新模块、4 个新测试、`jobs/JOB-0038-*`，并 `git checkout` 那三个
  被改文件。**没有修改任何冻结数据形状**，所以回滚不会留下孤儿制品。
- **需要主事人同步的文档**：
  1. `docs/06-feature-matrix.md:251` CAP-112 行：证据列加
     `services/training` 的 `plan-export`/`plan-verify`/`progress`/`run-state`/
     `eval-audit`；判定**仍不能是 completed**（GPU 训练、真 LoRA、worker 池、UI、
     真模型评估全缺）。
  2. `docs/03-implementation-plan.md`：新增一行 JOB-0038 落地记录（测试 391 → 615）。
  3. 仓库根 `README.md:49`：`services/training` 的测试计数当前写 **266**，应为 **615**。
  4. 可选：`docs/02` §4.1 规则 9 的制品契约加上 `train_plan.json` /
     `trainer_command.json` / `peft_config.json` 三个文件名。
