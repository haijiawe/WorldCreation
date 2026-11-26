# JOB-0038-training-orchestration 契约

> 施工单元 `u-training-lora`。写作用域只含 `services/training/**` 与
> `jobs/JOB-0038-training-orchestration/**`；本 job 不触碰 `crates/**`、`apps/**`、
> `packages/**`、`tools/**`、仓库根 `tests/**`、`docs/**`、`README.md`、`justfile`。

## 1. 身份与状态

- job_id：`JOB-0038-training-orchestration`
- 状态：`in_progress`（交付时由 verification 判定为 `partial`）
- owner：`u-training-lora`
- 开始日期：2026-11-17
- 工作树起点：`D:\WorldCreation` HEAD `c7ab15c`，干净
- 上游 job / 外部决策：`JOB-0012`（`services/training` 的 0/1/2/3 退出码表、
  `dataset.py` 的 `sft.jsonl`/`manifest.json` 冻结形状、`train_config.json` 的
  `config_hash`）、`JOB-0034`（`redact.py` 的 7 条脱敏规则，本 job 的
  `eval-audit` 复用其中 4 条作为残留检测）
- 是否与其它 job 并行：yes。同批次内 `crates/world-sim/**`、
  `crates/agent-runtime/**`、`crates/app-api/**`、`apps/**` 由其它施工单元写入，
  本 job 只读它们的既有文档、不读写这些路径。
- 交付时会不会触及其它 owned paths：no。

## 2. 目标

给 CAP-112 补上**训练服务侧**那一段**能真实跑、能真实复现**的切片。CAP-112
（`docs/06-feature-matrix.md:251`：LoRA/全量训练、进度、取消、评估；验收
GPU/CPU 场景、崩溃、指标）在注册表里原本**一行代码都没有**，证据列写的是旧工程
`cpp/*`、`training` 页面、workers。本 job 不补 UI、不补 worker 池、不跑真训练，
只交付四件在**无 GPU、无联网、无真模型**条件下能被外部复算的东西：

1. **训练计划的物化**：把 `config`/`plan` 已有的输出变成**可交给外部训练器**的
   确定性制品 —— `train_plan.json` + `trainer_command.json`（accelerate/peft
   风格 argv 草稿）+ `peft_config.json`，三份都绑同一个 `plan_hash`，同输入两次
   产出**逐字节相同**，且**不含时间戳、不含绝对路径**。
2. **进度与取消的纯逻辑**：`Progress` 状态机（阶段、步数、ETA 由已知总步数与
   调用者给的每步秒数算出，**不读时钟**），取消**单向且幂等**，且**取消后必须
   拒绝继续**（不是提示、不是可忽略）。
3. **评估的诚实占位**：真的算几个无模型也能算的指标（样本级格式合规率、长度
   分布与训练集一致性、脱敏残留计数），并写清它**不是** loss/perplexity/
   accuracy；同时把「为什么不能算」变成可执行检查 —— **找不到 adapter 目录必须
   exit 3，绝不许打印 0.0**。
4. **崩溃/中断的恢复语义**：进程被杀后重跑，要么从检查点续，要么明确报
   `run-state-inconsistent` 并退非 0；测试用**真实子进程 + 真杀**验证。

一句话验收（本 job 交付时已逐条实测，见 verification.md）：

```text
python -m worldcreation_training plan-export --dataset <ds> --base-model m-7b --out <a>
python -m worldcreation_training plan-export --dataset <ds> --base-model m-7b --out <b>
  -> <a> 与 <b> 的三个文件 sha256 两两相同，且 plan_hash 相同
python -m worldcreation_training eval-audit --dataset <ds> --adapter <不存在>
  -> exit 3，stderr 只有 adapter-missing，绝不出现 0.0/0/100%
python -m worldcreation_training progress --total-steps 30 --step 12 --cancel stop --after-cancel advance
  -> exit 1，ERROR progress-cancelled
# 子进程 begin -> 走到 step 12 -> 被 kill
python -m worldcreation_training run-state --out <dir> --action begin --plan <plan>
  -> exit 1，ERROR run-state-inconsistent，指名 step 12 of 30 并给出两条补救
```

### 对应 capability

- `CAP-112` LoRA/全量训练、进度、取消、评估（`docs/06-feature-matrix.md:251`）
  ——**本 job 只做 `services/training` 一侧，判定 `partial`**。
- 复用、但不修改：`CAP-111` 的 `config_hash`（`config.py`）、`CAP-110` 的
  `dataset_report.json`（`report.py`）、`CAP-080` 的 `redact.py` 规则表。

### 非目标

- **不做真实训练**：没有 LoRA 训练循环、没有反向传播、没有 optimizer、
  没有 `torch`/`transformers`/`peft`/`accelerate` 的导入。`trainer_command.json`
  是一份**给宿主进程的草稿**，本包永远不会执行它。
- **不做 worker 池、不做 UI**：CAP-112 的 UI 侧与 worker 池不在本 job。
- **不做模型下载、不做真实 LoRA 产物**：`adapter_model.safetensors` 在测试里是
  一个几字节的假文件，只用于证明「目录存在与否」这条门禁。
- **不引入任何第三方依赖**：纯 stdlib；`psutil`/`torch`/`transformers` 一律没有。
- **不 spawn 任何进程**：`subprocess` 只在**测试**里用于验证取消/崩溃语义；
  产品代码零 spawn，`tests/test_no_spawn.py` 用 AST 继续守着。
- **不读世界数据目录**：只读显式传入的 `--dataset`/`--adapter`/`--out`/`--plan`。

## 3. 范围与授权

### Owned paths（本 job 创建/修改）

```text
services/training/worldcreation_training/artifact.py     新增 586 行
services/training/worldcreation_training/progress.py     新增 337 行
services/training/worldcreation_training/runstate.py     新增 795 行
services/training/worldcreation_training/evalmetrics.py  新增 607 行
services/training/worldcreation_training/cli.py          修改（纯插入 5 个子命令）
services/training/worldcreation_training/__init__.py     修改（只重写文档串与导出名）
services/training/tests/test_artifact.py                 新增 525 行 / 43 tests
services/training/tests/test_progress.py                 新增 475 行 / 44 tests
services/training/tests/test_runstate.py                 新增 743 行 / 55 tests
services/training/tests/test_evalaudit.py                新增 585 行 / 47 tests
services/training/README.md                              修改（新增四章 + 未验证清单）
jobs/JOB-0038-training-orchestration/**                  新增
```

`tests/conftest.py` **未修改**：本 job 的四个测试文件只用既有夹具
（`exported_dataset`、`dataset_factory`、`make_sample`、`world_id_for`）。

### Forbidden paths（本 job 不写、不以之为依据）

`crates/**`、`apps/**`、`packages/**`、`tools/**`、仓库根 `tests/**`、
`docs/**`、仓库根 `README.md`、`justfile`、`assets/**`、`D:\NPC`（旧工程，
一个字节都没写）。

### 新增子命令与封闭集合

| 子命令 | 作用 | `--json` | 可能的退出码 |
|---|---|---|---|
| `plan-export` | 写三份确定性制品 | yes | 0 / 1（数据）/ 2（参数） |
| `plan-verify` | 复算 `plan_hash` 并核对两份草稿 | yes | 0 / 1（陈旧或缺失） |
| `eval-audit` | 5 项可数检查，不跑模型 | yes | 0 / 1（检查失败）/ 2 / 3（无 adapter） |
| `progress` | 驱动进度/取消状态机并打印文档 | yes | 0 / 1（取消后仍推进）/ 2 |
| `run-state` | 检查或驱动输出目录的崩溃恢复状态 | yes | 0 / 1（状态不一致）/ 2 / 3 |

封闭原因码（测试里断言排序、去重、完整性）：

```text
artifact.ARTIFACT_CODES      7  base-model, dataset-path-not-logical, no-train-samples,
                                 plan-document, plan-document-missing, plan-hash-mismatch,
                                 plan-path-not-logical
progress.PROGRESS_CODES      6  progress-cancelled, progress-complete, progress-phase,
                                 progress-state-document, progress-steps, progress-total-steps
runstate.STATE_CODES         9  run-state-checkpoint-mismatch, run-state-completed,
                                 run-state-corrupt, run-state-document,
                                 run-state-inconsistent, run-state-locked,
                                 run-state-plan-mismatch, run-state-terminal,
                                 state-interrupt-policy
evalmetrics.EVAL_CODES       7  adapter-missing, completion-format, dataset-missing,
                                 eval-audit-document, eval-split-empty, length-coverage,
                                 redaction-residue
evalmetrics.AUDIT_CHECKS     5  adapter-present, completion-format, eval-split-nonempty,
                                 length-coverage, redaction-residue
evalmetrics.FORMAT_VIOLATIONS 8 being-id-shape, completion-empty, completion-json,
                                 completion-keys, intent-code, payload-decode,
                                 payload-hex, prompt-missing
evalmetrics.RESIDUE_RULES    4  r3-email, r4-url, r5-filesystem-path, r7-secret-token
```

## 4. 不变量（实现与测试共同钉住）

1. **确定性**：`plan-export` 的产物不含时钟、不含绝对路径、不含探测结果；
   两次独立运行的三个文件逐字节相同。`plan_hash` 是
   `sha256(canonical-json(document 去掉 plan_hash))`。
2. **schedule 只数 train split**：`steps_per_epoch = ceil(train_samples /
   (micro_batch_size * grad_accum))`，不是 `sample_count`。数全部样本会把
   schedule 抬高，由 `test_a_dataset_without_train_samples_cannot_be_planned` 抓。
3. **取消不可逆**：`request_cancel()` 第一次返回 `True`，之后返回 `False`，
   且 `advance()` 在 `cancel_requested` 为真时抛 `progress-cancelled`。
4. **CTA 不读时钟**：`progress.eta_seconds(None)` 返回 `None`（诚实未知），
   `progress.py`/`artifact.py` 里没有 `time`/`datetime`/`calendar`/`zoneinfo` 导入
   （AST 断言）。
5. **诚实占位**：`eval-audit` 的输出不含 `loss`/`perplexity`/`accuracy`/`bleu`/
   `rouge`/`f1`/`score=`；空 split 的长度统计是 `null` 而不是 `0`；
   缺 adapter 是 exit 3 而不是 0。
6. **崩溃不自动重启**：`begin` 遇到未完成状态默认 exit 1 并指名步数与两条补救；
   只有显式 `--on-interrupt resume`/`reset` 才继续，且 `resume` 必须找到匹配
   `plan_hash` 的 checkpoint，`interruptions` 累加。
7. **零 spawn、零第三方依赖、零世界数据目录读取**：继续由
   `tests/test_no_spawn.py`（32 条）与 `grep` 门禁证明。
8. **写作用域**：`git status` 里属于本 job 的改动只落在上表 Owned paths。

## 5. 验收判据（本 job 自检清单）

- [x] `python -m pytest -q`（cwd=`services/training`）：**615 passed**，基线 391，
      既有测试一条未改（`git status` 中 `tests/` 的既有 10 个文件全部未修改）。
- [x] `tests/test_no_spawn.py` 32 passed —— 新增 4 个产品模块没有引入任何 spawn 路径。
- [x] `grep -E 'AppData|com\.worldcreation|world\.sqlite|\.wcsnap|<data_dir>'`
      在 `worldcreation_training/*.py` 与 `tests/*.py` 上零命中。
- [x] 五个新子命令 `--help` 均 exit 0；`--json` 两次调用逐字节相同。
- [x] `plan_hash` / `config_hash` 两次独立运行相同（§verification 3）。
- [x] 六条变异全红（含 4 条「改语义换通过」型），还原后 SHA-256 一致。
- [x] 崩溃恢复用真实子进程 + 真杀验证（`Popen.kill()`，4 条测试）。

## 6. 关闭条件（交主理人）

本 job 判定 `partial`，理由是本 job 明确不做 CAP-112 的 GPU 训练、真实 LoRA、
worker 池、UI 与真模型评估。主理人需要同步的三处文档：

- `docs/06-feature-matrix.md:251` 的 CAP-112 行：证据列可加上本 job 的子命令，
  判定列仍不能是 completed。
- `docs/03-implementation-plan.md`：新增一行 JOB-0038 的落地记录（391 → 615）。
- 仓库根 `README.md:49` 的 `services/training` 测试计数（当前仍写 266，应为 615）。
