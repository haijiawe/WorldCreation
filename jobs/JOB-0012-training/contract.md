# JOB-0012 训练与模型管理（第一批切片：训练数据集导出 + 训练作业骨架）

- 状态：**partial —— 两批切片已交付**（2026-11-16；第一批=数据集导出 + 训练作业骨架，第二批=`report` 数据集体检 + `config` 训练配置；见 `verification.md`）。真实 LoRA 训练、模型下载与校验（CAP-111）、评估打分、进度流属后续切片
- owner：主理人 + t1-training（第一批）、t2-training（第二批）
- 回滚点：`05a1593`

## 1. 目标

本批次要回答的问题只有一个：**「这台机器能不能在本项目的纪律下训练出可用的模型增量」**。第一批切片先交付前后两端都能对接的骨架——数据从哪来、作业长什么样、产物如何被 `model-client` 识别——把「有没有 GPU、训得动不动」留成显式门控，而不是假装跑通。

| CAP | 能力 | 本切片交付 |
| --- | --- | --- |
| CAP-080 | 成长记录与训练数据收集 | `dataset export`：从存档/事件流抽 SFT 样本，输出 jsonl + manifest（含来源 hash） |
| CAP-112 | LoRA/全量训练、进度、取消、评估 | Python 包骨架：`plan`（预算与可行性判定）、`run --dry-run`（生成并校验配置，不训练）、`eval` 占位；**真实训练不执行** |
| CAP-110/111 | 模型扫描/切换、下载/校验 | **不做**（归 JOB-0005 与后续切片） |

## 2. 非目标

- 不下载模型、不跑真实 GPU 训练、不做进度流、不做取消（只留接口）。
- 不碰 Rust 侧任何 crate；不改 `docs/**`、`jobs/**`、`justfile`、根 `Cargo.toml`（主理人接线）。
- 不把任何密钥/令牌写进配置文件或日志。

## 3. 所有权

- 可写：`services/training/**`（新建；Python 包 `worldcreation_training`）、`services/training/tests/**`。
- 只由主理人改：`docs/dependency-rules.json`、`.gitignore`。

## 4. 冻结接缝

### 4.1 数据集（jsonl，每行一个样本）

```json
{"schema_version":1,"world_id":"<32 hex>","sample_id":"<world_id>:<tick>:<sequence>",
 "split":"train|eval","kind":"being_action",
 "prompt":"<text>","completion":"<text>",
 "source":{"tick":123,"sequence":7,"proposal_id":"...","accepted":true},
 "content_hash":"<64 hex of the content pack used>"}
```

- `sample_id` 必须唯一且稳定（同一存档导出两次逐字节相同，除 `exported_at` 外）。
- 只从**已被接受**的 proposal 抽样本；被拒绝的不进数据集（否则等于教模型犯错）。
- `split` 按 `world_id` 哈希切分，保证同一世界的样本不跨 split（防泄漏）。语义是 **`eval_every N`（每 N 个 world 取 1 个进 eval）**，不是样本百分比——3 个 world 的语料会得到 20/10 这种「阶梯」，那是正确行为，验收不得按百分比卡。默认 `N=10`，可通过 `--eval-every N` 改。
- 导出目录结构：`<out>/sft.jsonl`、`<out>/manifest.json`（含 `dataset_hash`、样本数、split 计数、来源 world 列表、`content_hash` 集合）。

### 4.2 训练作业

```python
# worldcreation_training.plan
def plan(dataset_dir: Path, *, base_model: str, budget: Budget | None = None, probe: DeviceProbe | None = None) -> TrainPlan: ...
# TrainPlan: feasible: bool, reasons: list[str], config: dict, estimated: {"steps": int, "minutes": float, "vram_gib": float}
```

- `plan` 必须**只读**：不写盘、不联网、不启进程。
- 可行性判定至少要有三条硬门：显卡不存在 → `feasible=False, reasons=["no-cuda-device"]`；显存 < 估计值 → `"insufficient-vram"`；样本数 < 100 → `"dataset-too-small"`。
- `run --dry-run` 只生成 `train_config.json` 并校验（字段白名单 + 范围检查），然后打印 `DRY RUN OK` 退出 0；**任何路径都不得启动训练进程**。
- `eval` 只校验输入存在并打印计划，退出 0。
- 退出码：0 成功、1 数据/配置无效、2 用法错误、3 环境不满足（无 GPU 等）。

### 4.3 CLI

```
python -m worldcreation_training export --archive <dir> --out <dir> [--eval-every N]
python -m worldcreation_training plan --dataset <dir> --base-model <id> [--json]
python -m worldcreation_training run --dataset <dir> --base-model <id> --out <dir> --dry-run
python -m worldcreation_training eval --dataset <dir> --adapter <dir>
```

依赖只允许：标准库 + `pytest`（测试）。**不要**在此切片引入 `torch`/`transformers`/`peft`（报告里说明后续切片会加，并给出理由）。

### 4.4 收口裁决（2026-11-16，主理人）

- **`plan` 的两个可选参数予以承认**：`budget: Budget | None = None`（缺省走内置 `Budget`）与 `probe: DeviceProbe | None = None`（注入假设备的测试接缝）。生产与 CLI 路径不传 `probe`，行为与冻结签名一致。`WORLDCREATION_TRAINING_CUDA=none|1` 这个环境接缝**保留**，并已写入 §4.2。
- **GPU 探测必须在进程内完成**：契约原意是「`plan` 不得启动进程」，实现用 `ctypes` 直接调 `nvcuda.dll` 的 `cuInit`/`cuDeviceGetCount`/`cuDeviceGet`/`cuDeviceTotalMem_v2`/`cuDeviceGetName`，不 shell `nvidia-smi`（`test_no_spawn.py` 的 AST 禁令会拦住任何 `subprocess` 调用点）。这条从此是显式约束，不是隐含约定。
- **只比 total VRAM，不比 free VRAM**：`cuMemGetInfo` 在没有 CUDA context 时返回 201，取不到 free；因此显存判定按总量比估计值，**估计偏乐观**，必须在 manifest/报告里如实标注。
- **小 fixture 与 100 样本门并存**：验收脚本必须接受「30 样本 fixture 上的 `plan`/`run --dry-run` 必然 exit 1（`dataset-too-small`）」，并用 120 样本 fixture 演示 `DRY RUN OK`。这是数据门在起作用，不是缺陷。
- **额外的 reason 保留**：`exceeds-vram-budget`、`exceeds-time-budget`（数据/预算门，exit 1）与 `dry-run-required`（用法错误，exit 2）都是增强，语义与三条硬门不冲突，保留并写进 README。
- **归档读取格式仍是待对齐契约**：`<archive>/worlds/<world_id>/proposals.jsonl` 是依据 `docs/05` §9.1 与 `world-domain/src/proposal.rs` 设计的，**尚未与 world-store 的真实输出比对**；真实归档一旦落地必须回来对一次，否则 JOB-0012 的输入是猜的。

## 5. 验收命令

```powershell
Set-Location D:\WorldCreation\services\training
python -m pytest -q          # 0 失败；测试数 >= 20
python -m worldcreation_training --help    # 0
```

必须有的测试：样本只含被接受的 proposal；`sample_id` 唯一；同输入两次导出除 `exported_at` 外字节相同；split 不跨世界；manifest `dataset_hash` 对内容变化敏感（改一个样本就变）；`plan` 在无 CUDA 环境返回 `feasible=False` 且 `reasons` 含 `no-cuda-device`；`run --dry-run` 不产生训练进程（用 `subprocess` 计数断言）；配置文件字段白名单拒绝未知键；样本数 <100 时 `dataset-too-small`。

## 6. 报告要求

- 「本机是否具备训练能力」的实测结论（`nvidia-smi` 输出或"无此命令"），并明确 `plan` 的 `feasible` 判定依据。
- 数据集到 `model-client` 的对接说明：训练产物如何被 `ModelPort` 加载（本切片只写契约，不实现）。
- 明确列出未验证项：真实训练、显存估计精度、样本质量。

## 5. 第二批切片：数据集体检与训练配置（CAP-110 / CAP-111，2026-11-16 冻结）

第一批切片交付了「导出 + 三条硬门 + dry-run 不启动训练进程」，`eval` 子命令目前是**明说的占位**（`EVAL PLAN (placeholder: this slice evaluates nothing)`）。第二批补两件**有真实消费者、且不需要 GPU 也能证明**的事：**数据集体检报告**与**可复现的训练配置**。

明确不做：真实训练、真实评测打分、模型权重管理、模型卡（无权重时生成模型卡等于写空头文件，不做）。

### 5.1 冻结接缝

#### 5.1.1 `report` 子命令 → `dataset_report.json`

```
python -m worldcreation_training report --dataset <dir> [--out <path>] [--json]
```

**只读**（不写 dataset 目录），默认把报告写到 `<dataset>/dataset_report.json`；`--out` 可改路径；`--json` 打到 stdout。退出码：`0` 报告生成成功（**即使报告里发现问题**）、`1` 数据错误（dataset 不可读/缺 manifest）、`2` 用法错误。

报告结构（键名冻结，**不许改名**）：

> **2026-11-20 修订：`schema_version` 1 → 2（JOB-0059）。** 起因是 JOB-0012 的
> 一条未验证项：「字符长度是码点不是 token」。v1 的 `length.*_chars` 与
> `fractions.completion_chars` 只用码点，而 4096/8192 这两个上限本来就是
> **token 预算**——用码点去比 token 上限，是在拿一把错的尺子量一个对的阈值。
> v2 把三种单位并排给出（码点 / UTF-8 字节 / 估计 token），并把
> `prompt-too-long`、`completion-too-long`、`over_4096_both`、`over_8192_both`
> 改成按**估计 token** 计数；同时新增末尾 `units` 块，把每种单位的定义写进
> 报告本身。
>
> 兼容性：v1 的全部键**键名、键序、含义不变**，新键只做插入与末尾追加，
> 因此只认识 v1 的读取器仍能找到它要的一切。`schema_version` 变化是提示
> 「数字含义变严了」，不是「结构不兼容」。
>
> 仍然不是真实 tokenizer 计数：本服务运行时零依赖（纯标准库），没有词表。
> 估计公式是 `ceil(ascii_chars / 4) + non_ascii_codepoints`，写在
> `units.tokens_estimate` 里，键名也带 `_estimate`——**绝不当测量值呈现**。

```json
{
  "schema_version": 2,
  "dataset_hash": "<hex>",
  "manifest_hash": "<hex>",
  "sample_count": 0,
  "split_counts": {"train": 0, "eval": 0},
  "kind_counts": {"being_action": 0},
  "source": {"world_count": 0, "content_hashes": ["<hex>"], "content_hash_count": 1},
  "length": {
    "prompt_chars": {"min": 0, "max": 0, "p50": 0, "p95": 0, "mean": 0.0},
    "prompt_bytes": {"min": 0, "max": 0, "p50": 0, "p95": 0, "mean": 0.0},
    "prompt_tokens_estimate": {"min": 0, "max": 0, "p50": 0, "p95": 0, "mean": 0.0},
    "completion_chars": {"min": 0, "max": 0, "p50": 0, "p95": 0, "mean": 0.0},
    "completion_bytes": {"min": 0, "max": 0, "p50": 0, "p95": 0, "mean": 0.0},
    "completion_tokens_estimate": {"min": 0, "max": 0, "p50": 0, "p95": 0, "mean": 0.0}
  },
  "fractions": {
    "completion_chars": {"min": 0.0, "max": 0.0, "mean": 0.0},
    "completion_tokens_estimate": {"min": 0.0, "max": 0.0, "mean": 0.0},
    "over_4096_both": 0,
    "over_8192_both": 0
  },
  "duplicates": {
    "exact_prompt_count": 0,
    "exact_prompt_completion_count": 0,
    "distinct_prompt_count": 0
  },
  "leakage": {"worlds_in_both_splits": [], "clean": true},
  "warnings": [
    {"code": "duplicate-prompts", "detail": "...", "count": 0}
  ],
  "units": {
    "chars": "<what a code point is, and what it is not>",
    "bytes": "<what a UTF-8 byte is, and why a CJK glyph costs 3>",
    "tokens_estimate": "<the formula, spelled out>",
    "counters": "<which thresholds are counted in estimated tokens>"
  }
}
```

规则：

- `p50`/`p95` 用 **nearest-rank**（与 `tools/dev/model-probe` 同口径），索引不小于 0、不大于 `n-1`；`mean` 保留 3 位小数。
- `leakage.clean` 为 `false` 时 `warnings` 必须含 `{"code": "split-leakage", ...}`，且退出码**仍为 0**（报告的问题是数据集问题，不是工具失败）。
- 警告码是**封闭集合**，只允许：`split-leakage`、`duplicate-prompts`、`duplicate-samples`、`empty-completion`、`completion-too-long`、`prompt-too-long`、`single-world`、`kind-imbalance`。新增码必须改契约。
- `warnings` 顺序必须确定（按 `code` 字典序，同级按 `count` 降序）。

#### 5.1.2 `config` 子命令 → `train_config.json`

```
python -m worldcreation_training config --dataset <dir> --base-model <id> [--budget-*] [--out <path>] [--json]
```

在 `plan` 的基础上产出一份**可以直接交给训练脚本**的配置，并给它一个可复现的哈希。**仍然不许启动任何训练进程**（`test_no_spawn.py` 的 AST 禁令继续生效）。

```json
{
  "schema_version": 1,
  "config_hash": "<hex>",
  "base_model": "<id>",
  "dataset": {
    "path": "<dir 的逻辑名，不是绝对路径>",
    "dataset_hash": "<hex>",
    "sample_count": 0,
    "split_counts": {"train": 0, "eval": 0},
    "content_hashes": ["<hex>"]
  },
  "method": "sft-lora",
  "lora": {"r": 16, "alpha": 32, "dropout": 0.05, "target_modules": ["q_proj", "k_proj", "v_proj", "o_proj"]},
  "training": {
    "epochs": 3,
    "micro_batch_size": 1,
    "gradient_accumulation_steps": 8,
    "learning_rate": 0.0002,
    "warmup_ratio": 0.03,
    "max_seq_len": 2048,
    "seed": 42,
    "bf16": true,
    "gradient_checkpointing": true
  },
  "plan": {"estimated_vram_gib": 0.0, "estimated_step_hours": 0.0, "reason_codes": []},
  "created_by": {"tool": "worldcreation-training", "schema_version": 1}
}
```

规则：

- `config_hash` = 对**除 `config_hash` 之外的全部键**按 `json.dumps(sort_keys=True, separators=(",",":"), ensure_ascii=False)` 序列化后的 UTF-8 字节求 SHA-256，小写十六进制。**同输入必须同哈希**，改任何一个超参必须变哈希。
- `dataset.path` 写逻辑名（dataset 目录名），**禁止写绝对路径**（防止配置泄漏用户名/盘符，也让配置可搬移）。
- `lora.target_modules` 与 `training.*` 的默认值就是上表，**改动必须同时改 `README.md` 与至少一个测试**。
- `plan.reason_codes` 沿用 `plan` 的三条硬门码；`config` 遇到硬门不满足时**仍然产出配置**（配置是给未来用的），但退出码为 `3`（环境不可用）并在 `reason_codes` 里写明。
- 超参合理性护栏（必须有测试）：`r` 为 2 的幂、`alpha == 2*r`、`0 < dropout < 1`、`epochs >= 1`、`micro_batch_size * gradient_accumulation_steps <= 64`、`0 < learning_rate <= 1e-3`、`max_seq_len` 为 128 的倍数且 `<= 8192`。任一不满足 → 退出码 `2` + 明确错误码（`bad-lora-rank` 等，集合封闭）。

### 5.2 所有权

可写：`services/training/**`（全部）。

只由主理人改：根配置、`docs/**`、`jobs/**`、`justfile`、`docs/dependency-rules.json`、`crates/**`、`apps/**`、`assets/**`。

**硬约束**：依赖只准标准库 + pytest（**不许** numpy/torch/transformers/peft）；不联网；不建仓库内 venv；不写 dataset 目录（`report` 只读，`config` 只写 `--out` 或 cwd）。

### 5.3 必须存在的证明

1. **`report` 只读**：跑前后 dataset 目录下每个文件的 sha256 与 mtime 不变（含 `sft.jsonl`、`manifest.json`）。
2. **报告确定性**：同一 dataset 跑两次 `--json`，除路径外**逐字节相等**（键序固定）。
3. **泄漏检出**：构造一个把同一 `world_id` 放进两个 split 的 fixture → `leakage.clean == false`、`warnings` 含 `split-leakage`、退出码仍 `0`。
4. **重复检出**：同一 prompt 出现 3 次（不同 completion）→ `duplicates.exact_prompt_count == 3`、`distinct_prompt_count` 相应、`warnings` 含 `duplicate-prompts`。
5. **分位口径**：给定已知长度序列（例如 1..=100），`p50 == 50`、`p95 == 95`（nearest-rank，不是插值）。
6. **配置可复现**：同一 `(dataset, base_model, budget)` 两次 `config` → `config_hash` 相等；改 `--epochs` 一次 → 哈希必须变。
7. **哈希算法正确**：独立用 `hashlib.sha256` 对 `json.dumps(sort_keys=True, separators=(",",":"))` 重算，与工具输出相等（证明没有把 `config_hash` 自己算进去）。
8. **配置不含绝对路径**：`config["dataset"]["path"]` 不含 `\`、不含盘符、不是 `/` 开头。
9. **护栏**：`r=3`、`alpha != 2r`、`dropout=0`、`max_seq_len=100` 各自退出码 `2` 且错误码正确。
10. **`eval` 的诚实性**：`eval` 子命令的输出里**必须**仍明确声明它不产分数（不许因为本切片加了 `report`/`config` 就把它悄悄说成能评测）；有测试钉住那句声明。
11. **不 spawn**：`test_no_spawn.py` 的 AST 禁令覆盖到新模块（`report.py`/`config.py`），且真的能抓到 `subprocess`/`os.system`/`ctypes` 之外的进程启动。

### 5.4 验收命令

```
cd services/training
python -m pytest -q
python -m worldcreation_training report --dataset <fixture> --json
python -m worldcreation_training config --dataset <fixture> --base-model <id> --json
```

期望：pytest 全绿（基线 **147 passed**，不许减少）；两条 CLI 退出码符合 §5.1 的规定。

### 5.5 变异（3 条，私有副本 + 还原证明）

1. 把 `p95` 的 nearest-rank 改成线性插值 → 证明 5 必须变红。
2. 把 `config_hash` 的计算改成包含自身（先写占位再哈希）→ 证明 6/7 必须变红。
3. 把 `leakage` 检查去掉 → 证明 3 必须变红。

### 5.6 明确不做

- 真实训练、真实评测打分、权重管理、模型卡、数据集版本升级迁移。
- 不改第一批的 `export`/`plan`/`run --dry-run` 语义（`--eval-every` 的语义也不改）。
