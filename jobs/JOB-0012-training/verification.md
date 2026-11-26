# JOB-0012 训练与模型管理 —— 验收记录

| 项 | 值 |
| --- | --- |
| 判定 | **partial**（两批切片均已交付） |

> **绑定提交：`e78b3e4`**（"Land nine batches: model sidecar, universe, economy, society, cognition, fate, agent, training, release"）。
> §3 的数字是在该提交的工作树上跑出来的；四条收口门禁 —— `just verify`（exit 0）、`just test-replay`（exit 0，4 条金样）、`just test-fault-injection`（exit 0，3/3 窗口 PASS）、`just test-e2e-rebuild`（exit 0，新鲜度门禁通过、真实窗口 `list_worlds` 往返）—— 均在该提交上通过；整仓 `cargo test --workspace --all-targets` 为 1743 passed / 0 failed / 4 ignored。
> 若要在别的提交上引用本文数字，先在那个提交上重跑同一组门禁。任何后续改动（尤其 `crates/world-sim/**`、`crates/world-gen/**`、`crates/world-domain/**`、`assets/content/**`）都要求重跑并把新输出贴回来。

## 1. 结果

**两批切片均已交付，本批次标 `partial`**（真实训练、模型下载与评估仍属后续切片）。

- 第一批切片：数据集导出（`export`）、`manifest.json` 的 `dataset_hash`、`plan` 的三条硬门、`run --dry-run` 绝不启动训练进程。
- 第二批切片：数据集体检（`report`）与训练配置（`config`），`eval` 仍是**有测试钉死的占位**。

## 2. 变更清单

第一批切片（`services/training/**`）：`worldcreation_training/{__init__,__main__,cli,dataset,plan,errors}.py`、
`tests/{test_dataset,test_plan,test_cli,test_no_spawn}.py`、`pyproject.toml`、`README.md`。

第二批切片新增：`worldcreation_training/report.py`、`worldcreation_training/config.py`、
`tests/test_report.py`、`tests/test_config.py`。
第二批切片修改：`cli.py`（两个子命令 + `eval` 的诚实声明行）、`tests/conftest.py`（只追加 helper/fixture）、
`tests/test_cli.py`（eval 诚实测试）、`tests/test_no_spawn.py`（源码扫描名单加入两个新模块）、`README.md`。

**未动**（mtime 仍为 08:35–08:42）：`dataset.py`、`plan.py`、`errors.py`、`__init__.py`、`__main__.py`、
`pyproject.toml`、`tests/test_dataset.py`、`tests/test_plan.py`。`crates/**`、`apps/**`、`assets/**`、
`docs/**`、`jobs/**`、`justfile`、根配置、`docs/dependency-rules.json` 一律未碰。

## 3. 实测证据

主理人亲自复跑（`cwd=services/training`，`PYTHONIOENCODING=utf-8`）：

| 命令 | 结果 |
|------|------|
| `python -m pytest -q` | **266 passed**（exit 0） |
| `python -m worldcreation_training --help` | exit 0，`usage: worldcreation_training [-h] [--version] COMMAND ...` |

分文件（交付单元报告，2026-11-16）：`test_cli` 32、`test_config` 76、`test_dataset` 37、`test_no_spawn` 20、
`test_plan` 63、`test_report` 38。

第一批切片基线 **147 passed**；第二批后收集数变为 151 个测试 id 是因为 `test_no_spawn.py` 对 `SOURCE_FILES`
做了参数化，新增两个模块多出 4 个 id——**不是改测试凑数**，`dataset.py`/`plan.py` 与其测试均未改。

第二批验收命令原始行为（单元报告，可用 `D:\WorldCreation\.tmp\t2-fixture\` 复跑）：

| 命令 | 关键输出 |
|------|----------|
| `report --dataset … --json` | `dataset_hash dfb74855…`、`sample_count 120`、`split_counts {train:80, eval:40}`、`length.prompt_chars p50 113`、`length.completion_chars p50 151 / p95 156`、`fractions.completion_chars mean 0.5742`、`duplicates` 全 0、`leakage.clean true`、`warnings []`，exit 0 |
| `config --dataset … --base-model Qwen2.5-1.5B-Instruct --json` | `config_hash 9372238c…b448`、`lora {r:16, alpha:32, dropout:0.05}`、`training {epochs:3, micro_batch_size:1, gradient_accumulation_steps:8, learning_rate:0.0002, max_seq_len:2048}`、`plan.estimated_vram_gib 2.04`，exit 0 |
| `report` 只读性 | 对 dataset 目录做 sha256+size+mtime_ns 前后快照：**existing files unchanged: True**；`--json` 时一个字节都不写；默认模式只新增 `dataset_report.json` |
| 两次 `--json` 逐字节相等 | report 1292 B sha256 `696d8b0b…65a0`；config 1253 B sha256 `20395913…483`，均 `IDENTICAL True` |
| 泄漏 fixture | `leakage {worlds_in_both_splits: ["76407a20…"], clean: false}`、`warnings [{code:"split-leakage", count:1}]`、**exit 0** |
| `config_hash` 独立重算 | `hashlib.sha256(json.dumps(全部键去掉 config_hash, sort_keys=True, separators=(",",":"), ensure_ascii=False))` 得到同一摘要；把 `config_hash` 改成 `"0"*64` 再算仍得同一摘要（该字段不把自己算进去）；`--epochs 4` 得不同摘要 |
| `dataset.path` | 渲染为逻辑名 `main`，不含 `:` `\\` `/`；输出里不出现绝对路径字符串 |

## 4. 行为覆盖

- **`report` 的统计口径**：`p50`/`p95` 用 nearest-rank（`1..=100` 上 p50=50、p95=95；线性插值会得 50.5/95.05，有测试钉死）。
- **8 个封闭警告码**：`split-leakage`、`duplicate-prompts`、`duplicate-samples`、`empty-completion`、
  `completion-too-long`、`prompt-too-long`、`single-world`、`kind-imbalance`；发现问题**退出码仍 0**。
- **`config_hash` 构造**：对「除 `config_hash` 之外的全部键」做 `sort_keys=True, separators=(",",":"), ensure_ascii=False` 的 SHA-256，再按契约键序组装文档。
- **11 个封闭护栏码**：契约 7 条（`bad-lora-rank`/`bad-lora-alpha`/`bad-lora-dropout`/`bad-epochs`/`bad-batch-accum`/`bad-learning-rate`/`bad-max-seq-len`）
  + 4 条有真实入口的扩展（`bad-seed`、`bad-warmup-ratio`、`bad-lora-target-modules`、`bad-training-flag`），全部 `UsageError` → 退出码 2。
- **`eval` 不产分数**：`test_eval_still_declares_that_it_produces_no_scores` 断言输出里不出现 `loss`/`perplexity`/`accuracy`/`bleu`/`score=`。
- **无 spawn / 无新依赖**：`test_no_spawn.py` 的源码扫描集合显式含 `config.py`、`report.py`（否则新增模块是禁令的漏洞）；
  两个新模块只 import 标准库（`hashlib/json/math/os/pathlib/stat/dataclasses/statistics`）。

## 5. 确定性和恢复

同数据集、同参数两次运行产出**逐字节相同**的 `dataset_report.json` 与 `train_config.json`（见 §3）。
`report` 对数据集目录是只读的（前后快照相等），因此重跑不改变任何输入。
没有随机性：`--json` 路径不读时钟、不写时间戳（时间戳只在默认写盘模式里出现，且不被哈希覆盖）。

## 6. 偏差

1. **`config` 的硬门退出码取 3**：契约 §5.1.2 原文「硬门不满足时仍产出配置，但退出码为 3（环境不可用）」按字面执行——
   **任何**未满足的硬门（含 `dataset-too-small`）都退 3；而 `plan` 保持 §4.2 的 1。已在 README「Hard gates」注明这处不对称。
2. **`report` 默认写 `<dataset>/dataset_report.json`** 与契约 §5.2「不写 dataset 目录」字面冲突；取 §5.1.1 的显式默认，
   并保证既有文件（`sft.jsonl`/`manifest.json`）永不修改、`--json` 时一个字节都不写。
3. **`fractions.completion_chars` 定义**为 `completion_chars / (prompt_chars + completion_chars)`，两者都为 0 时取 `0.0`，保留 4 位小数。
4. **`over_4096_both`/`over_8192_both`** 按字面「both」：prompt 与 completion **各自**都超阈值才计数（不是两者之和）。
5. **过长告警阈值**：`prompt-too-long`/`completion-too-long` 在 `> 8192` 字符触发（与 `max_seq_len` 上限对齐），恰好 8192 不告警。
6. **`kind-imbalance`** 仅在存在 ≥2 种 kind 且主 kind 占比 > 90% 时触发；单一 kind 不告警（当前 export 只产 `being_action`）。
7. **`duplicates.exact_prompt_count`** 是「prompt 重复出现的**样本条数**」，不是「重复组数」。
8. **`report` 要求 manifest 存在**（缺失 → `DataError(code="manifest-missing")` → 退出 1），因为它要报 `manifest_hash`。
9. **`config` 复用 plan 的估算器但不动 `Budget.validate()`**：护栏以 config 自己的 11 码为准，避免两套校验打架。
10. **统计实现不改 `dataset.py` API**：报告在 `load_dataset()` 校验通过后重读 `sft.jsonl` 做统计。

## 7. 未验证与风险

- 全部 fixture 是**构造数据**；没有用真实采集归档跑过 `export → report → config` 全链路（真实归档依赖 app-api 的导出能力）。
- 字符长度统计是 **Unicode 码点**，不是 token；与真实 tokenizer 的 `max_seq_len` 语义可能有偏差。
- `plan.estimated_vram_gib` / `estimated_step_hours` 是解析式估算，**未在真机上实测**。
- `config_hash` 只承诺「同一配置同一哈希」，**不代表权重、训练结果或数据质量**。
- 无 GPU 环境，`CUDA=none` 是唯一走过的环境门分支。
- 整个 `services/training/` 仍是未跟踪目录（`git status` 显示 `??`），所以本记录的数字**无法从提交复现**，只能从工作区复现。

## 8. 安全与性能

无网络、无子进程（`test_no_spawn.py` 用 AST 证明）、无 `ctypes`（只允许在 `plan.py`）。
pytest 全量 266 个测试约 5 秒。

## 9. 关闭

允许后续 job 依赖：`dataset_report.json` 与 `train_config.json` 的字段已冻结，可作为训练流水线的输入契约；
`eval` 的占位声明必须在实现评估时同步移除。
回滚点：`05a1593`。

## 10. 第二批切片的变异证明

私有副本 `D:\WorldCreation\.tmp\t2-mut\training`，`patch.py` 以 `<file>.orig` 保留原字节并打印 SHA-256；
每次还原后与仓库 17 个文件逐一比对 `differences: 0`，副本内全量 `266 passed`。

| # | 变异 | 结果 |
|---|------|------|
| 1 | `percentile_nearest_rank` 改线性插值 | **2 failed**：`assert percentile_nearest_rank([1,2,3,4], 50) == 2` → `assert 2.5 == 2`；连带 `test_p50_and_p95_on_1_to_100_are_50_and_95` |
| 2 | `config_hash` 把自己算进去 | **10 failed**，含 `config-hash-mismatch: train-config: config_hash does not match the document` |
| 3 | 删掉泄漏检查 | **1 failed**：`assert report["leakage"]["clean"] is False` → `assert True is False` |
