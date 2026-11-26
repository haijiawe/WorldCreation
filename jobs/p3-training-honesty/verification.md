# p3-training-honesty 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | partial |

## 1. 结果

- 状态：partial（三件事全部落地并通过门禁；`docs/11` 本身按边界不可改，见 §6）
- 完成时间：本次运行（第 1 次）
- 对应 contract：`jobs/p3-training-honesty/contract.md`
- 结论：`eval` 与 `progress` 的文档现在机器可读地区分「真数出来的」与「没测的、为什么没测」；仓库里唯一的 fixture 带上 `synthetic: true` 标记，两条导出路径默认拒绝它。既有 688 条测试一条没改弱，总数变为 704 passed / 1 skipped。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `services/training/worldcreation_training/evalreport.py` | 新增 `MEASURED_FIELDS` / `NOT_MEASURED` / `_measured_block()`；文档加 `measured` 块；`validate_eval_report` 校验该块；摘要加两行 | §3.1 |
| `services/training/worldcreation_training/progress.py` | 新增 `NOT_MEASURED` / `not_measured_block()`；`PROGRESS_KEYS` 与 `to_document` 加 `not_measured`；`from_document` 不强制它 | §3.2 |
| `services/training/worldcreation_training/dataset.py` | 新增 `FIXTURE_PROVENANCE_NAME` / `read_fixture_provenance` / `assert_not_synthetic`；`ArchiveScan.provenance`；`export_dataset(..., allow_synthetic=False)` | §3.3 |
| `services/training/worldcreation_training/growth.py` | `GrowthScan.provenance`；`read_growth_archive` 带出标记；`export_growth_dataset(..., allow_synthetic=False)` | §3.3 |
| `services/training/worldcreation_training/cli.py` | `progress` 文本输出逐条打印 `not_measured` | §3.2 |
| `services/training/tests/fixtures/growth_archive_from_api/PROVENANCE.json` | 新增标记文件（569 B） | §3.3 |
| `services/training/tests/test_honesty_markers.py` | 新增 16 条测试 | §3.1–3.3 |
| `services/training/tests/test_growth_archive_from_api.py` | 两处 `export_growth_dataset` 加 `allow_synthetic=True` | 见 §6 偏差 1 |
| `services/training/README.md` | 改写 `eval` 一节（不再是 placeholder）、`progress` 未测量项、fixture 标记说明 | 文档同步 |
| `jobs/p3-training-honesty/contract.md` | 新建 | 契约 |
| `jobs/p3-training-honesty/verification.md` | 新建（本文件） | 验证记录 |

合计修改 **11 个文件**（上限 12）。

## 3. 实测证据

### 3.1 §1 四条核实的逐条结论

| # | docs/11:120 的说法 | 判定 | 证据 |
|---|---|---|---|
| 1 | `eval` 是占位 | **不属实（已过期）** | `cli.py:616-656` 的 `_cmd_eval` 调 `evalreport.evaluate_dataset`，后者真读 `sft.jsonl` 算 conformance / duplicates / redaction / lengths（`evalreport.py:390-449`）；`evalreport.py:1-33` 明写「no model, no score」；`tests/test_cli.py:237-334` 有五条测试钉住这些计数来自文件。**本批未改其测量逻辑** |
| 2 | `progress` 不测量任何东西 | **部分属实** | `cli.py:751-881`：`--out` 走 `measure.measure_run_state`、`--archive` 走 `measure.measure_archive`，两者都真读盘（`measure.py:154-352`）；只有 `--total-steps` 模式是调用方声称，而它已在输出里写 `measured none`（`cli.py:876-879`，被 `tests/test_progress.py:543-553` 钉住）。缺的是「测不到什么」没说 |
| 3 | fixture 全是构造数据 | **属实** | `tests/fixtures/growth_archive_from_api/journal.jsonl` 为 4 行手写记录（`journal.jsonl:1-4`），`names.json:1-10` 手写词典；`tests/conftest.py:1-5` 自述 synthetic。**但此前没有任何机器可读标记**——这正是本批补的 |
| 4 | VRAM/step-hours 是估算 | **属实** | `plan.py:283-299` 的 `estimate_vram_gib` / `estimate_minutes` 是启发式；`README.md:175-185` 自述「All four are approximations and must be replaced by measurement once a real run exists」。**本批未改**（本机没有真实训练可用，改了只会把估算伪装成测量） |
### 3.2 `eval` 改前 vs 改后（真实输出）

改前（`python -m worldcreation_training eval --dataset ... --adapter ...`，exit 0）：

```text
EVAL REPORT (no model is run)
no model is run: every number below is a count, or a ratio of two counts, taken from files on disk
...
units lengths tokens_estimate (not a tokenizer count): chars are code points; ratios are basis points
```

改后（同一输入，exit 0）：

```text
EVAL REPORT (no model is run)
no model is run: every number below is a count, or a ratio of two counts, taken from files on disk
...
units lengths tokens_estimate (not a tokenizer count): chars are code points; ratios are basis points
measured conformance.rows conformance.schema.conformant conformance.schema.violations conformance.completion_format.conformant conformance.completion_format.violations duplicates.distinct_prompt_completion duplicates.exact_duplicate_rows duplicates.distinct_prompts duplicates.duplicate_prompt_rows duplicates.cross_split_overlap_rows redaction.total redaction.flagged_rows lengths.prompt_tokens_estimate lengths.completion_tokens_estimate lengths.prompt_chars lengths.completion_chars lengths.budget adapter.digest
not_measured 5 metrics: no model runtime in this package; see --json measured.not_measured for each reason
```

改后 `--json` 的 `measured` 块（真实输出，节选字段值）：

```json
{
  "status": "measured",
  "fields": ["conformance.rows", "...", "adapter.digest"],
  "not_measured": [
    {"metric": "loss", "reason": "needs a forward pass through the base model and the adapter; this service may not import a model runtime"},
    {"metric": "perplexity", "reason": "derived from loss, so it inherits the same refusal"},
    {"metric": "accuracy", "reason": "needs a reference answer per eval row plus a model to produce a prediction; the dataset carries neither"},
    {"metric": "bleu", "reason": "a text-similarity score against references; no reference set exists and computing it needs a model output"},
    {"metric": "adapter-quality", "reason": "a judgement, not a count; well-formed and in-distribution output can still be wrong about the world"}
  ],
  "note": "fields 里的每一项都是从 sft.jsonl / adapter 目录数出来的计数或比值；not_measured 里的每一项都没有算，也不打算在这里算"
}
```

**未测量项只进 JSON**：`tests/test_cli.py:362` 钉死了文本输出里不许出现 `loss`/`perplexity`/`accuracy`/`bleu`/`score=`。**该断言未改弱**，文本只报条数。

### 3.3 `progress` 改前 vs 改后（真实输出）

改前（`progress --total-steps 10 --step 4`，exit 0）：

```text
PROGRESS running step 4/10 (4000 bp)
eta_seconds unknown
cancel_requested False cancel_reason -
measured none: --total-steps and --step are the caller's claim; pass --out <dir> or --archive <dir> to report measured numbers
```

改后（同一命令，exit 0）：

```text
PROGRESS running step 4/10 (4000 bp)
eta_seconds unknown
cancel_requested False cancel_reason -
measured none: --total-steps and --step are the caller's claim; pass --out <dir> or --archive <dir> to report measured numbers
not_measured elapsed-seconds: no instant is recorded anywhere: run_state.json has no date field and this module may not import the stdlib module that reads one
not_measured throughput-samples-per-second: a rate needs two instants; neither the run state nor the archive records a pair for the same run
not_measured eta_seconds: computed only from a caller-supplied --seconds-per-step; with none it is null rather than derived from a guess
not_measured samples-processed: a trainer would have to report it; this package never starts one, so sample counts here are counts of files on disk, never of work done
```

`--json` 新增键（同一次运行）：

```json
"not_measured": [
  {"metric": "elapsed-seconds", "reason": "..."},
  {"metric": "throughput-samples-per-second", "reason": "..."},
  {"metric": "eta_seconds", "reason": "..."},
  {"metric": "samples-processed", "reason": "..."}
]
```
### 3.4 fixture 标记的机器可读形态 + 误用实测

`services/training/tests/fixtures/growth_archive_from_api/PROVENANCE.json`（569 B）：

```json
{
  "synthetic": true,
  "reason": "手写的构造归档：用来钉住 Rust 生产端的行格式，不是任何真实世界的记录",
  "generated_by": "手写于 services/training/tests/test_growth_archive_from_api.py 的引入提交",
  "schema_version": 1,
  "not_a_real_world": true,
  "consumers_must_reject": "dataset.export_dataset / growth.export_growth_dataset 会以 synthetic-input 拒绝",
  "data_files": ["journal.jsonl", "names.json"],
  "data_content_unchanged": "加这份标记时 journal.jsonl 与 names.json 一个字节都没动"
}
```

误把 fixture 当真数据用，实测：

```text
$ python -m worldcreation_training growth-export --archive tests\fixtures\growth_archive_from_api --out ..\..\.tmp\p3-honesty\misuse-out
ERROR synthetic-input: tests\fixtures\growth_archive_from_api: 这是构造数据（PROVENANCE.json 里 synthetic=true， 原因：手写的构造归档：...），不能用来导出成长数据集；要跑真数据请指向真实世界归档，而不是 fixture
EXITCODE=1
left behind: directory not created

$ python -m worldcreation_training export --archive tests\fixtures\growth_archive_from_api --out ..\..\.tmp\p3-honesty\misuse-out2
ERROR synthetic-input: ... 不能用来导出 SFT 数据集；...
EXITCODE=1
```

**报错且不留下任何产物文件**（上表 `left behind: directory not created`）。

fixture 数据文件未被改动（大小 + SHA-256）：

```text
journal.jsonl   1377 B  1C80FD27FA801908D1196EF3916290C0F64599D4494F07F042B407C5082BE571
names.json       224 B  321BA64BF278524A73151A272CEB738B8C9450884CB8F7BC18A6776F4C46C2C4
PROVENANCE.json  569 B  8D3BF8532AEDB8A469C451DCC949E7934FFB3BD5C20A5B10501DBE1775E3B794  <- 本批新增
```

标记写坏了也是错误，不是「没有标记」：`{"synthetic": tru```（坏 JSON）、`{"synthetic": true}```（缺键）、`[1,2,3]```（非对象）三种都被 `read_fixture_provenance` 以 `fixture-provenance` 拒绝，见 `tests/test_honesty_markers.py::test_a_broken_marker_is_an_error_not_a_silent_accept`。

### 3.5 门禁

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| `python -m pytest tests -q --basetemp=..\..\.tmp\pytest-base`（改前基线） | **0** | `688 passed, 1 skipped in 12.55s` | Windows / Python 3.15 / 本机 |
| `python -m pytest tests -q --basetemp=..\..\.tmp\pytest-base`（改后） | **0** | `704 passed, 1 skipped in 17.47s` | 同上 |
| `python -m ruff check . --select E4,E7,E9,F`（`justfile:89`/`justfile:99` 的真实门禁） | **0** | `All checks passed!` | 同上 |
| `python -m ruff check .`（默认全规则，contract §6 要求的那条） | **1** | `Found 75 errors.` —— **改动前就存在**，见 §6 偏差 2 | 同上 |

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| 既有 688 条（CAP-080/110/111/112） | 全绿，**一条未改弱** | `688 passed` 基线 → `704 passed`（+16 新增） |
| `eval` 的 measured 块存在且可机器读 | pass | `test_the_eval_document_says_what_it_measured_and_what_it_did_not` |
| `MEASURED_FIELDS` 每条路径真能在文档里走通 | pass | `test_every_field_the_eval_claims_to_measure_really_exists` |
| 清空 not_measured / 抹掉原因 / 改状态词 → 被拒 | pass | `test_a_document_that_hides_its_unmeasured_metrics_is_refused` |
| 文本输出报条数但不出现 score 词 | pass | `test_the_text_output_announces_the_unmeasured_count_without_naming_a_score` |
| `progress` 文档带 not_measured | pass | `test_the_progress_document_carries_its_unmeasured_list` |
| `progress` 文本逐条打印未测量项 | pass | `test_the_progress_text_output_prints_every_unmeasured_metric` |
| 旧状态文件（无 not_measured）仍可 round-trip | pass | `test_a_state_document_without_the_unmeasured_list_still_round_trips` |
| 文档被外部修改不污染模块常量 | pass | `test_the_unmeasured_list_cannot_be_mutated_through_the_document` |
| fixture 标记存在且 synthetic 是布尔真值 | pass | `test_the_fixture_carries_a_machine_readable_synthetic_marker` |
| 两个读取器都带出标记 | pass | `test_the_reader_hands_the_marker_back_with_the_scan` |
| 无标记 = 声称是真的 | pass | `test_a_directory_without_the_marker_is_treated_as_real` |
| 两条导出路径都拒绝构造数据 | pass | `test_the_fixture_cannot_be_exported_as_if_it_were_real_data`、`test_the_sft_exporter_refuses_a_synthetic_archive_too` |
| 放行需显式，默认不变 | pass | `test_the_opt_in_is_explicit_and_does_not_change_the_default` |
| 写坏的标记报错 | pass | `test_a_broken_marker_is_an_error_not_a_silent_accept` |
| synthetic=false 不阻止导出 | pass | `test_synthetic_false_is_not_a_licence_to_export_anything` |
## 5. 确定性和恢复

- Golden/hash：无金样变更。`EVAL_REPORT_SCHEMA_VERSION` 与 `PROGRESS_SCHEMA_VERSION` 均保持 1（新字段是加性的，`EVAL_REPORT_KEYS` 的顺序断言由 `tests/test_cli.py:263` 覆盖并通过）。
- 回放：`growth-verify` 的 rederive 比对未改动；仓内 fixture 的导出仍逐字节确定（`test_growth_archive_from_api.py` 断言两次导出 `first_manifest == second_manifest` 且 jsonl 字节相同，仍通过）。
- 存档 round-trip：`Progress.to_document()` / `from_document()` 往返由 `test_a_state_document_without_the_unmeasured_list_still_round_trips` 覆盖。
- 故障注入：坏 JSON / 缺键 / 非对象三种标记损坏见 §3.4；`not_measured` 被清空/抹原因/改状态词见 §4。
- 未覆盖的边界：`--total-steps` 与 `--out` 同时给出时的未测量清单一致性（形状固定，风险低）。

## 6. 偏差

- **与 contract 的范围偏差 1**：修改了 `tests/test_growth_archive_from_api.py` 的两行，给 `export_growth_dataset` 加上 `allow_synthetic=True`。
  - 为什么：这个 fixture 现在带 `synthetic: true`，而该测试的**目的**是钉住读取端的行格式，不是导出策略。改成显式传参而不是放宽 `assert_not_synthetic` 的默认值，是为了让「默认拒绝」这条不变。测试的**断言一条没动**（仍然断言 3 个样本、manifest 计数、`sample_hash`、`being_anon`、redaction 结果）。
  - 对架构/依赖/数据格式的影响：无。新增参数默认 False，CLI 不暴露它，等价于「只有测试能放行」。
  - 谁批准：contract §3.3 要求「在读取处校验」，该测试是唯一读该 fixture 的正式入口；属实现所需，未扩大范围。
- **与 contract 的范围偏差 2**：`python -m ruff check .`（不带 `--select`）exit 1，报 75 条。
  - 为什么：这 75 条是**存量债**，分布在 26 个文件上（`evalreport.py` 11、`report.py` 8、`growth.py` 7、`redact.py`/`artifact.py` 各 4，其余散落），多数是 `ISC004`（隐式字符串拼接）与 `I001`（import 排序）。仓库真实门禁是 `justfile:89`/`justfile:99` 的 `--select E4,E7,E9,F`，那条 **exit 0**。按 brief 的 12 文件上限与「不许顺手扩大范围」，本批**没有**去清这些存量。
  - 对架构/依赖/数据格式的影响：无。
  - 谁批准：无（未做）。
- **`docs/11-open-work.md:120` 未修改**：该文件在禁止修改清单里（只允许 `services/training/**` 与 `jobs/p3-training-honesty/*.md`）。核实结论是这条**已经部分过期**（`eval` 与 `progress` 的一半早就不成立了），但按边界不越界，改为在 §3.1 里留证据，交由 lead 处理。
- **没有偏差的项**：除上面三条，实际改动与 contract 完全一致。

## 7. 未验证与风险

- **未运行项及原因**：
  - 没有真实模型 / adapter / 真实世界归档 → 所有测量都对着构造数据跑。
  - 没有 GPU 训练 → VRAM 与 step-hours 仍是估算，**本批未试图让它们看起来像测量值**。
- **推断项**：`progress` 的「墙钟与吞吐不可测」是基于 `runstate.STATE_KEYS`（`runstate.py:119-128`，无任何时间戳字段）与 `progress.py` 不导入时间模块得出的**结构性**结论；将来若 run_state 记录时间戳，这条推断会失效，需要回来改 `NOT_MEASURED`（`test_honesty_markers.py` 会因清单漂移而报警）。
- **已知风险**：
  1. `NOT_MEASURED` 与 `MEASURED_FIELDS` 是**硬编码清单**。新增一个真测量字段却忘了登记，下游会以为它没测；`validate_eval_report` 只能挡住篡改，挡不住「忘了加」。
  2. `allow_synthetic=True` 是一个「测试专用」的旁路。它默认 False 且 CLI 不暴露，但库调用方仍可自己写；这是有意的（否则测试无法覆盖读取端），代价是它不是硬隔离。
  3. 标记只覆盖 `PROVENANCE.json` 这一种形态。`.tmp/` 下由测试临时生成的归档不带标记，仍按「真数据」处理——它们不出仓库，风险低但存在。
- **下一 job 必须处理的问题**：`docs/11-open-work.md:120` 需要按 §3.1 的结论改写（`eval` 已不是占位、`progress` 已部分测量）；这不在本批边界内。

## 8. 安全与性能

- 权限/工具/路径：只改 `services/training/**` 与 `jobs/p3-training-honesty/**`。未触碰 `crates/**`、`apps/**`、`packages/**`、`justfile`、`tests/population/**`。
- 敏感数据：无。fixture 里的名字（Mira / Corin / Greywater Mill）是虚构的英文占位，不是真实个人信息。
- 性能是否达到 contract 目标：不涉及。新增逻辑是常量表 + 一次文件读取，未见可测量影响（测试总时长 12.55s → 17.47s，主要是新增 16 条测试与既有测试的重跑）。
- 若未达到：不适用。

## 9. 关闭

- 是否允许后续 job 依赖本结果：**yes**（三件事均已实测通过；`measured` / `not_measured` 的形状可依赖）。
- 标记 partial 而非 completed 的依据：三件功能事全部完成并取证，但 (1) `docs/11-open-work.md:120` 这条过期记录**按边界未改**，事实源与代码仍不一致，需 lead 收口；(2) `ruff check .`（默认全规则）exit 1 属存量债，本批未处理。
- 回滚点：见 `contract.md` §8。
- 需要重新评估的 ADR/未决事项：无新增不可逆边界。`EVAL_REPORT_KEYS` 与 `PROGRESS_KEYS` 各加了一个键，两者都是加性变更且 schema_version 未变——若下游有「键集合必须逐字节相等」的假设，需在下次评审时确认。