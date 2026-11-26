# p3-training-honesty — 把占位评测换成真测量

| 项 | 值 |
| --- | --- |
| 批次 | p3-training-honesty |
| 来源 | `docs/11-open-work.md:120`（§3.4「算法与内容深度」第 5 条） |
| 目标 D 级 | D2（有代码、参数、失败路径与测试；无真实数据，详见 §4） |
| 允许修改 | `services/training/**`、`jobs/p3-training-honesty/**` |
| 禁止修改 | `crates/**`、`apps/**`、`packages/**`、`justfile`、`tests/population/**` |
| 上限 | 最多修改 12 个文件；共 3 次运行（本次第 1 次） |

## 1. 起因

`docs/11-open-work.md:120` 记着：

> **训练侧没有真训练器**：`eval` 是占位、`progress` 不测量任何东西、fixture 全是构造数据、VRAM/step-hours 是估算。

本批**不训练任何模型**（本机没有可用的训练环境、没有模型权重），只做三件可验证的诚实化。

## 2. 先核实，再改

核实结论见 `verification.md` §3.1。**结论与 docs/11 不一致的地方不改代码**，只指出：

- `eval` **已经不是占位**（`cli.py:616-656` 调 `evalreport.evaluate_dataset`，真读 `sft.jsonl` 算四族计数）。
  过期待办比缺功能更危险，所以这条**记为「不属实（已过期）」**，本批不改它的测量逻辑。
- `progress` 的 `--out` / `--archive` 两条路径**已经真测量**（`measure.py`）；只有 `--total-steps`
  模式不测量，而它自己已经在输出里写明 `measured none`。判定**「部分属实」**。

## 3. 要做的三件事

### 3.1 `eval` 诚实化

如果它现在是占位：**要么真的算，要么显式报「未测量」**。

- 不许为了看起来完整而编造数值。
- 输出 schema 的字段名要能让下游一眼看出哪个是真算的、哪个是缺的。

**落地**：文档新增顶层 `measured` 块（`EVAL_REPORT_KEYS` 中位于 `lengths` 与 `units` 之间）：

| 键 | 内容 |
| --- | --- |
| `status` | 固定 `"measured"`，只有这一个值 |
| `fields` | 本文件真数出来的字段路径白名单（`MEASURED_FIELDS`，18 条） |
| `not_measured` | `{metric, reason}` 列表（`NOT_MEASURED`，5 条），每一条都写明为什么不算 |
| `note` | 一句话说明两块的分工 |

`validate_eval_report` 拒绝：清空 `not_measured`、抹掉原因、改状态词、`fields` 漂移。

### 3.2 `progress` 诚实化

同上原则：测量能测的，或显式报「不可测量」并说明为什么。

**落地**：`PROGRESS_KEYS` 新增 `not_measured`，4 项各带原因（`elapsed-seconds`、
`throughput-samples-per-second`、`eta_seconds`、`samples-processed`）。
`from_document` 不要求它存在（它是说明不是状态），`to_document` 永远补回来。

### 3.3 fixture 标记

给构造数据加机器可读标记，并在读取处校验：下游**不可能**误以为是真实数据；
误用要报错而不是静默接受。

**落地**：`tests/fixtures/growth_archive_from_api/PROVENANCE.json`（`synthetic: true`）。
两个归档读取器（`dataset.read_archive`、`growth.read_growth_archive`）把标记带在 scan 上；
两个导出器（`export_dataset`、`export_growth_dataset`）默认**拒绝**并抛 `synthetic-input`（exit 1）。
放行需要显式 `allow_synthetic=True`，只有测试会写。标记写坏了（JSON 坏 / 缺键 / 非对象）报错，
**不**退回「没有标记」——写坏的标记会被当成「已标注」，比没有更危险。

## 4. 硬约束

1. **不许改弱任何既有断言**。基线 `688 passed` 必须仍全绿。→ 实测 `704 passed`（688 + 新增 16），一条未改弱。
2. **不许编造数值**。「未测量」是合法且优先的返回值。
3. **不许为让 fixture 看起来真而改数据内容**，只加标记。→ `journal.jsonl` / `names.json` 字节未变。
4. **注释与 docstring 一律中文**（`AGENTS.md` §5）。
5. **每完成一件事就写 `verification.md`**。

## 5. 限制

- 本次运行最多修改 **12 个文件**。
- 这是本 brief 的第 **1** 次运行（上限 3 次）。

## 6. 验收命令

```powershell
Set-Location "E:\GitHub\我的项目\WorldCreation-main\services\training"
python -m pytest tests -q --basetemp=..\..\.tmp\pytest-base
python -m ruff check .
```

另按仓库真实门禁口径跑一次：`python -m ruff check . --select E4,E7,E9,F`（`justfile:89`、`justfile:99`）。

## 7. 验收标准

| # | 标准 |
| --- | --- |
| A1 | `eval` 的输出能区分「真算的」与「未测量的」，且未测量项带原因 |
| A2 | `progress` 的输出能说明哪些量测不到、为什么 |
| A3 | fixture 带机器可读标记，误用报错且不留下产物 |
| A4 | 既有 688 条测试全绿，无一条改弱 |
| A5 | `ruff check . --select E4,E7,E9,F` exit 0 |

## 8. 回滚

删除 `PROVENANCE.json`、还原 `evalreport.py` / `progress.py` / `dataset.py` / `growth.py` / `cli.py` /
`README.md` / `tests/test_growth_archive_from_api.py`，删除 `tests/test_honesty_markers.py`。
无持久化格式变更（`EVAL_REPORT_SCHEMA_VERSION` 与 `PROGRESS_SCHEMA_VERSION` 均保持 1，新字段是加性的）。
