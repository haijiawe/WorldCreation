# JOB-0034-training-growth 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | **partial** |


> **绑定提交：`8e7ca95`**。
>
> **判定：partial**（主理人口径，与 §7 一致）。
>
> **主理人独立复核**（2026-11-17 19:59，`D:\WorldCreation\services\training`）：`python -m pytest -q` → **391 passed in 5.47 s**（基线 266）；`python -m worldcreation_training --help`、`growth-export --help`、`growth-verify --help` 三条均 exit 0。
>
> `growth.py` 1,187 行超过 `AGENTS.md` 的 600 行建议上限：本仓库已有先例（`crates/world-sim/src/law.rs` 1,127 行、`crates/agent-runtime/src/scene.rs` 1,871 行），且它给了拆分切点。**我接受现状**，但记为技术债：下次动这个文件时按 §6 的切点拆开。
>
> **我点出的两条待办**：①`app-api` 侧成长事件写入方（否则这条 CAP 永远停在构造数据上）；②成长日志格式必须先写进 `docs/05` §9 再实现写入方，不许让训练侧的提案变成事实契约。
>
## 1. 身份与判定

- job_id：`JOB-0034-training-growth`
- 施工单元：`u-training-growth`
- 对应 contract：[contract.md](contract.md)
- 对应 capability：`CAP-080`（训练服务侧切片）
- 仓库：`D:\WorldCreation`；训练包：`services\training`（Python 包 `worldcreation_training`）
- 验证时间：2026-11-17
- **判定：`partial`**。理由见 §8/§9：`services/training` 一侧的采集、脱敏、provenance、
  校验门禁都已实现并实测通过；CAP-080 的 app-api 侧（把真实世界成长事件喂进来）本 job
  不做，所以这条 CAP 不能标记 completed。

## 2. 交付物

| 路径 | 变更 | 说明 |
|---|---|---|
| `services/training/worldcreation_training/redact.py` | 新增 246 行 | 7 条封闭脱敏规则 + 名称字典，`RedactionOutcome` 只有 `(text, applied)`，无可逆表 |
| `services/training/worldcreation_training/growth.py` | 新增 1187 行 | 读成长日志 → 建样本（脱敏+provenance）→ 原子导出 → 重导校验 |
| `services/training/worldcreation_training/cli.py` | 修改 | 新增 `growth-export`、`growth-verify` 两个子命令；既有 6 个子命令未改 |
| `services/training/worldcreation_training/__init__.py` | 修改 | 导出 7 个新名字，`__all__` 保持 `sorted()` 顺序 |
| `services/training/tests/conftest.py` | 修改（只追加） | growth 夹具与 8 个泄漏标识常量；既有夹具未改 |
| `services/training/tests/test_redact.py` | 新增 271 行 / 28 tests | 脱敏规则、幂等、不可逆 |
| `services/training/tests/test_growth.py` | 新增 883 行 / 72 tests | 数据形状、provenance、哈希绑定、导出与校验 |
| `services/training/tests/test_growth_cli.py` | 新增 314 行 / 21 tests | 真实 CLI 入口、退出码、`--help` |
| `services/training/README.md` | 修改 | 标题/状态行、退出码不对称段、新增 growth 章节、未验证清单 |
| `jobs/JOB-0034-training-growth/demo_growth_export.py` | 新增 | 复现端到端证据（只写 `_demo/`） |
| `jobs/JOB-0034-training-growth/run_mutations.py` | 新增 | 变异台，含还原后 SHA-256 核对 |
| `jobs/JOB-0034-training-growth/_mutations/` | 新增（生成物） | `M1..M4.pytest.txt` 原始失败文本、`M1..M4.mutated.py`、`M1..M4.restore.txt` |

没有触碰 `crates/**`、`apps/**`、`tools/**`、仓库根 `tests/**`、`docs/**`、`README.md`、
`justfile`、`assets/**`。

## 3. 门禁表（原始退出码）

全部在 `D:\WorldCreation\services\training` 下执行。

| 命令 | 退出码 | 关键输出 |
|---|---|---|
| `python -m pytest -q` | 0 | `391 passed in 5.74s`（同一状态下多次运行 5.45s / 5.63s / 5.74s） |
| `python -m pytest tests/test_redact.py -q` | 0 | `28 passed in 0.04s` |
| `python -m pytest tests/test_growth.py -q` | 0 | `72 passed in 1.04s` |
| `python -m pytest tests/test_growth_cli.py -q` | 0 | `21 passed in 0.53s` |
| `python -m pytest tests/test_no_spawn.py -q` | 0 | `24 passed in 0.18s`（既有「无 spawn / 无新依赖」门禁仍绿） |
| `python -m worldcreation_training --help` | 0 | 列出 `growth-export`、`growth-verify` |
| `python -m worldcreation_training growth-export --help` | 0 | 含 `--archive`/`--out`/`--eval-every`/`--anon-salt`/`--exported-at` 与「never reads the clock」 |
| `python -m worldcreation_training growth-verify --help` | 0 | 含 `--archive`/`--dataset`/`--anon-salt`/`--eval-every`/`--json` |
| `python jobs/JOB-0034-training-growth/demo_growth_export.py` | 0 | 六步全通过，见 §4 |

基线对照：改动前 `python -m pytest -q` → `266 passed in 4.13s`。改动后 391 passed，
**+125 条新增测试，既有 266 条一条没改**（`git status` 里既有测试文件无修改）。

`git diff --numstat -- services/training` 实测：

```text
123  16  services/training/README.md
214   1  services/training/tests/conftest.py
22   0  services/training/worldcreation_training/__init__.py
101   0  services/training/worldcreation_training/cli.py
```

- `cli.py` 与 `__init__.py` 是**纯插入**（0 删除），既有 6 个子命令的 handler 与 `__all__`
  旧条目未动。
- `conftest.py` 的 1 行「删除」是原文件末尾**无换行**的 `return _make`：追加时被替换成
  「同一行 + 换行 + 新增内容」，所以既有的夹具与断言一行没变（新夹具全部在
  `dataset_factory` 之后追加，`test_no_spawn.py` 的 24 条仍绿）。
- `README.md` 的 16 行删除是有意的：标题/状态行与退出码不对称那段被改写以纳入
  `growth-verify`，README 不受测试约束。

## 4. 行为覆盖（真实输出）

### 4.1 端到端 demo（`demo_growth_export.py`，真实 CLI 入口）

归档：2 个世界 × (conversation + reflection)，文本里塞进 8 个泄漏标识
（being 名 `沈墨白`、地名 `青石镇`、世界名 `苍梧界`、邮箱、URL、Windows 路径、
`sk-live-` token、32 hex id），另有一个不在 allowlist 里的 `subject_name` 字段。

步骤 1 `growth-export`（exit 0）：

```text
GROWTH EXPORT OK 4 samples
kinds growth_conversation 2 growth_reflection 2
split train 2 eval 2
worlds 2 source_records 4
skipped other_kind 0 unsupported_event 0 low_quality 0 empty_field 0
redaction rules 7 dictionary_entries 3 replacements r1-field-allowlist 2 r2-name-dictionary 18 r3-email 2 r4-url 2 r5-filesystem-path 2 r6-opaque-id 2 r7-secret-token 2
dataset_hash d574ca69bf12d361abb542387711f7d96ca8172d7927d179614ec606cd2b889c
exported_at unset
```

步骤 2 未篡改产物 `growth-verify`（exit 0）：

```text
GROWTH VERIFY OK samples 4
dataset_hash d574ca69bf12d361abb542387711f7d96ca8172d7927d179614ec606cd2b889c
checks manifest_present true manifest_schema true dataset_hash true sample_ids_unique true sample_hash true input_hash_binding true rederived_bytes_equal true
```

步骤 3 泄漏扫描（`growth_samples.jsonl` 全文包含判断）：

```text
being name   present=False
place name   present=False
world name   present=False
e-mail       present=False
url          present=False
path         present=False
secret       present=False
hex id       present=False
provenance keys: source event_id event_kind tick sequence being_anon input_hash input_hash_algo sample_hash sample_hash_algo source_file source_line redaction
sample_hash: 36b26302319ac053ba8aa314d76f8c33040951792353a81a89e350e312c6903f
input_hash : f921aed42f228a60524d062ee0ff252e205c264562c001fa0c06736dcd9ad92b
```

步骤 4 确定性（同归档导出到两个目录，未被篡改的两次）：

```text
growth_samples.jsonl     d574ca69bf12d361abb542387711f7d96ca8172d7927d179614ec606cd2b889c == d574ca69bf12d361abb542387711f7d96ca8172d7927d179614ec606cd2b889c -> True
growth_manifest.json     7e1ce0d075d9ccea45928ba2c52e4e5c8a9af6900f746f270cdf90711a8a773c == 7e1ce0d075d9ccea45928ba2c52e4e5c8a9af6900f746f270cdf90711a8a773c -> True
```

步骤 5 篡改一条消息后 `growth-verify`（exit **1**）：

```text
GROWTH VERIFY FAILED samples 4 failures 3
dataset_hash 04bfbf759deaf60208cdc4f18e286e2953b86241cc5bfc8f3a07d16dcd11c81d
checks manifest_present true manifest_schema true dataset_hash false sample_ids_unique true sample_hash false input_hash_binding true rederived_bytes_equal false
failure content-mismatch 7bc48e6ad97e6deb2fc39f0ad714744e:100:conv-1 :: the exported line differs from the line re-derived from the archive
failure manifest-hash-mismatch - :: manifest dataset_hash does not match growth_samples.jsonl; the samples file was edited after export
failure sample-hash-mismatch 7bc48e6ad97e6deb2fc39f0ad714744e:100:conv-1 :: sample_hash '36b26302319ac053ba8aa314d76f8c33040951792353a81a89e350e312c6903f' does not match the recomputed acfb4494395b3abd68e1ba9e12626fee0dae86ea5cd0b00122d97d728be21a55
```

注意 `input_hash_binding` 仍为 `true`：被改的是消息，不是 provenance 输入，两项校验
分工不同（这一点由 `test_an_edited_input_hash_is_detected` 反向验证）。

步骤 6 未被篡改的那份仍然 exit 0：`GROWTH VERIFY OK samples 4`。

### 4.2 实际产物的数据形状（demo 步骤 1 写出的 `growth_samples.jsonl` 第 1 行）

> `_demo/` 是生成物，已被删除以免把「被篡改过的那份」当证据提交；重跑
> `python jobs/JOB-0034-training-growth/demo_growth_export.py` 即可原样重建
> （含被篡改的 `_demo/dataset/` 与未被篡改的 `_demo/dataset-again/` 两份）。

```json
{"schema_version":1,"world_id":"7bc48e6ad97e6deb2fc39f0ad714744e",
 "sample_id":"7bc48e6ad97e6deb2fc39f0ad714744e:100:conv-1","split":"train",
 "kind":"growth_conversation",
 "messages":[{"role":"system","content":"你是[being]，性格沉静。你住在[place]。"},
             {"role":"user","content":"[being]，你还记得[place]的北门吗？写信到 [email]"},
             {"role":"assistant","content":"记得。[place]的北门三年前塌过。见 [url] 或 [path] [secret]。"}],
 "provenance":{"source":"growth_journal","event_id":"conv-1","event_kind":"conversation",
   "tick":100,"sequence":0,"being_anon":"96f2e71158d440cb961f30719701ed6a",
   "input_hash":"f921aed42f228a60524d062ee0ff252e205c264562c001fa0c06736dcd9ad92b",
   "input_hash_algo":"sha256:canonical-json(growth-input)",
   "sample_hash":"36b26302319ac053ba8aa314d76f8c33040951792353a81a89e350e312c6903f",
   "sample_hash_algo":"sha256:canonical-json({schema_version,world_id,sample_id,split,kind,messages})",
   "source_file":"growth.jsonl","source_line":1,
   "redaction":{"rules":["r2-name-dictionary","r3-email","r4-url","r5-filesystem-path","r7-secret-token"],
                "dictionary_entries":3,
                "applied_counts":{"r2-name-dictionary":5,"r3-email":1,"r4-url":1,"r5-filesystem-path":1,"r7-secret-token":1}}}}
```

（真实文件是 ASCII 转义的单行 JSON；这里为可读性折行。`ensure_ascii=True` 是既有
`dataset.py` 的约定，测试 `test_every_line_is_single_line_ascii_jsonl` 钉住。）

manifest（`growth_manifest.json`，18 个键，顺序冻结）：

```text
schema_version 1 / exported_at null / exported_at_source "unset"
clock "the tool never reads the system clock; exported_at is the caller's value"
dataset_hash d574ca69... / dataset_hash_algo / jsonl "growth_samples.jsonl"
sample_count 4 / split_counts{train 2, eval 2} / kind_counts{growth_conversation 2, growth_reflection 2}
worlds[2] / eval_every 10 / split_policy / anon_scheme / source_files 2 / source_records 4
skipped{other_kind 0, unsupported_event 0, low_quality 0, empty_field 0}
redaction{rules[7], rule_count 7, dictionary_entries 3, placeholder_style "[type]",
          identifiers_dropped[being_name, place_name, world_name], applied_counts{7 条}}
```

### 4.3 CAP-080 两条点名验收的对应证据

| 注册表要求 | 实现 | 证据 |
|---|---|---|
| 导出脱敏 | 7 条封闭规则；名字→`[being]`/`[place]`/`[world]`；邮箱/URL/路径/32-64 hex/密钥→`[email]`/`[url]`/`[path]`/`[id]`/`[secret]`；非 allowlist 字段整条丢弃 | §4.1 步骤 3 八个 `present=False`；`test_the_export_carries_no_identifier_anywhere` |
| 脱敏规则有测试，含「同一样本脱敏两次结果相同」 | 幂等靠「已存在占位符不再重写」实现 | `test_a_second_pass_over_redacted_text_changes_nothing`、`test_redacting_the_same_sample_twice_gives_identical_bytes`、`test_redaction_in_the_export_is_idempotent_under_re_export` |
| 含「脱敏后不可逆推」 | 输出只有类型化占位符，`RedactionOutcome` 只有 `(text, applied)`，无反向表；`being_anon` 由 128-bit id 派生而非名字 | `test_the_outcome_carries_no_mapping_back_to_the_original`、`test_names_are_gone_in_every_encoded_form`（bigram 级断言）、`test_two_records_differing_only_by_name_export_identically`、`test_being_anon_does_not_depend_on_the_name` |
| 样本来源可追溯：世界 id / being id 稳定哈希 / tick / 来源事件 / 输入摘要 | provenance 13 个字段全部具备 | `test_every_sample_carries_world_tick_event_and_input_digest`、`test_sample_and_provenance_key_order_is_frozen` |
| provenance 能证明样本未被事后替换（SHA-256 绑定输入） | `input_hash` = SHA-256(canonical-json(输入))；`sample_hash` = SHA-256(canonical-json(样本内容))；`dataset_hash` = SHA-256(文件字节) | §4.1 步骤 5；`test_sample_hash_detects_a_replaced_message`、`test_an_edited_input_hash_is_detected`、`test_input_hash_changes_when_the_input_changes` |

## 5. 变异表（原始失败文本）

工具：`python jobs/JOB-0034-training-growth/run_mutations.py`（退出 0：
`all mutations applied, observed and restored`）。每条变异独立施加 → 只跑三个新测试文件
→ 还原 → 用 SHA-256 核对比特一致。原始 pytest 文本留在 `_mutations/M*.pytest.txt`。

文件基线哈希：

```text
worldcreation_training/redact.py 26e199943e142401b6f627a6874e29b9f7c0fbea1f571480faece27bc4b58767
worldcreation_training/growth.py 95f8dcd50727f66f01d17250953a861ca3c5fc00d39748c0bc64fe5af3d75e7b
```

| 编号 | 改了什么 | 期望抓到的性质 | 抓到它的测试 | 结果 |
|---|---|---|---|---|
| M1 | `redact_text` 里去掉名称字典与 5 条模式规则的调用（只剩 r1 字段 allowlist）→ 脱敏对自由文本变成空操作 | 「脱敏其实是空操作」 | `test_every_text_rule_actually_fires_on_the_leaky_sample`（`assert () == ('r2-name-dic...secret-token')`）、`test_the_export_carries_no_identifier_anywhere`、`test_names_are_gone_in_every_encoded_form` 等 24 条 | `24 failed, 97 passed in 1.57s`，退出 1，还原 `restored=True` |
| M2 | `input_digest` 直接返回 `"0"*64`（常量） | 「provenance 摘要不绑定输入」 | `test_input_hash_changes_when_the_input_changes`（`assert '0000...' != '0000...'`）、`test_input_hash_is_not_a_constant_across_records`（`assert 1 > 1`）、`test_input_digest_is_deterministic_and_order_independent`、`test_an_edited_input_hash_is_detected` | `4 failed, 117 passed in 1.61s`，退出 1，还原 `restored=True` |
| M3 | `sample_content_hash` 的投影去掉 `messages` 键 | `sample_hash` 必须覆盖消息内容（否则换掉一条消息检测不到） | `test_sample_hash_detects_a_replaced_message`（`assert 'sample-hash-mismatch' in {'content-mismatch','manifest-hash-mismatch'}`）、`test_sample_content_hash_covers_the_messages_and_the_split` | `2 failed, 119 passed in 1.39s`，退出 1，还原 `restored=True` |
| M4 | `being_anon` 的哈希材料里去掉 `being_id`（只剩 world + salt） | 同一世界内不同 being 不能塌缩成同一个假名 | `test_being_anon_is_a_stable_pseudonym_of_the_id_not_the_name`（`assert '5cb922184a7acd467da19fbcb9a55d7f' != '5cb922184a7acd467da19fbcb9a55d7f'`） | `1 failed, 120 passed in 1.40s`，退出 1，还原 `restored=True` |

原始失败文本（M1 首条 / M2 首条）：

```text
___________ test_every_text_rule_actually_fires_on_the_leaky_sample ___________
>       assert outcome.rules == (
            "r2-name-dictionary", "r3-email", "r4-url",
            "r5-filesystem-path", "r6-opaque-id", "r7-secret-token",
        )
E       AssertionError: assert () == ('r2-name-dic...secret-token')
E         Right contains 6 more items, first extra item: 'r2-name-dictionary'
tests\test_redact.py:82: AssertionError
```

```text
_______________ test_input_hash_changes_when_the_input_changes ________________
>       assert hash_one != hash_two
E       AssertionError: assert '0000000000000000000000000000000000000000000000000000000000000000' != '0000000000000000000000000000000000000000000000000000000000000000'
tests\test_growth.py:222: AssertionError
```

还原核对（`_mutations/M*.restore.txt` 内容示例）：

```text
file worldcreation_training/redact.py
before 26e199943e142401b6f627a6874e29b9f7c0fbea1f571480faece27bc4b58767
after  26e199943e142401b6f627a6874e29b9f7c0fbea1f571480faece27bc4b58767
byte_identical True
```

变异后重跑全量：`391 passed in 5.63s`（与变异前同一哈希状态下一致，证明还原干净）。

## 6. 偏差

- **范围偏差：无**。写作用域严格等于 contract §3 的 owned paths。
- 设计与 contract 目标的一处**解释性决定**（不是范围偏差，登记在此以免误读）：
  新增独立输出对 `growth_samples.jsonl`/`growth_manifest.json`，而不是把成长样本塞进
  既有 `sft.jsonl`/`manifest.json`。原因：contract 4.1 的 SFT 数据集接口是冻结边界，
  加字段等于改不可逆 seam。影响：调用方要处理两种数据集目录；不改变既有行为。
- **文件规模偏差，按 AGENTS.md 需说明内聚理由**：`growth.py` 1187 行 > 600 行上限。
  内聚理由：读日志、建样本、导出、校验四段共用同一组冻结常量（`SAMPLE_KEYS`、
  `PROVENANCE_KEYS`、`MANIFEST_KEYS` 三个键序元组、`INPUT_HASH_ALGO`/`SAMPLE_HASH_ALGO`/
  `DATASET_HASH_ALGO` 三个算法字符串）和同一个 `canonical_json`；`verify` 的语义是
  「用导出器重新导一遍并逐字节比对」，拆成两个模块会把「导出器与校验器用同一套哈希」
  这条不变量降级为约定。拆分会把 40+ 常量重复两处或制造循环导入。
  **这是可复审的决定**：若主理人要求提交前拆分，建议切在「读归档」（≈1–592 行）与
  「建样本+导出+校验」（≈594–1187 行）之间，`redact.py` 已经独立。
- 未经批准的事项：无（本 job 没有碰任何不可逆边界）。

## 7. 未验证

- **CAP-080 的 app-api 侧完全未做**：没有任何代码把真实世界的成长事件写入本 job 的日志
  格式；`crates/app-api`、`apps/**` 的 growthHandlers 都不在本 job 作用域。demo 与测试里
  的归档全部是构造的，**从来没有读取过一个真实世界的产物**。
- **成长日志格式没有与 `world-store` 对齐**：`docs/05` §9 的
  `<app_data>/worlds/<world_id>/{snapshots,inputs,exports,logs,artifacts}` 布局里没有
  「成长日志」这一项；本 job 假设 `worlds/<world_id>/growth.jsonl` + 根上 `names.json`，
  这是提案，不是契约。若 `world-store` 最终放在别处，读取器要改。
- **脱敏质量未用人读判过**：规则是模式匹配 + 名称字典。词典没收录的昵称、转写形式、
  方言称呼不会被抓。真实散文上的漏检率**未测**，也无对照集。
- **性能未测**：没有吞吐/内存数字，不声明目标。规模只到 demo 的 4 条与测试的几十条。
- **`quality` 阈值只对齐了旧工程的 0.3 过滤**，样本本身的训练价值未评估；没有真实
  训练运行来证明这批样本有用。
- **未验证 `growth-verify` 对超大文件的表现**（当前一次性读入内存）。
- **未做跨平台路径验证**：脱敏的路径规则只覆盖 Windows 盘符/UNC 与 POSIX 绝对路径两类
  形状；测试在 Windows 上跑，未在 Linux/macOS 上跑过 `python -m pytest`。
- **既有 266 个测试未被改动**这一点靠 `git status` 与测试名字复核，没有用
  「逐条对比断言文本」的机械证明。

## 8. 判定

`partial`。

- CAP-080 的两条点名验收（导出脱敏、样本来源可追溯 + 防事后替换）在 `services/training`
  一侧**已实现、已有测试、已用真实 CLI 入口实测**：391 passed（基线 266，+125），
  两个新子命令 `--help` 退出 0，端到端 demo 六步全绿，四条变异全部被抓且还原比特一致。
- 但 CAP-080 注册表把 `app-api` 也写在责任列（`docs/06-feature-matrix.md:205`），
  而「把真实世界事件喂进来」这一半本 job 明确不做。按 AGENTS.md「能力矩阵中对应 CAP
  已登记实际证据」的完成定义，CAP-080 尚不能标 completed。
- 因此**不能**声称 CAP-080 已完成；只能说训练服务侧切片完成。

## 9. 结论

交付一个自洽、可复现、可回滚的训练服务侧切片，缺口清晰且只有一个方向（上游没有生产者）。

- 可被后续 job 依赖的部分：`growth_samples.jsonl` / `growth_manifest.json` 的字段与三个
  哈希算法（`growth.py` 模块 docstring 是唯一权威来源）；`growth-verify` 可以作为
  数据集进入训练前的门禁（退出 1 = 漂移）。
- 回滚点：删除新增文件 + 还原 `cli.py`/`__init__.py`/`conftest.py`/`README.md` 四处修改，
  既有 6 个子命令行为未变。
- 需要主理人同步的文档（本 job 无权修改 `docs/**`）：
  1. `docs/06-feature-matrix.md:205` 的 CAP-080 行：证据列补
     `services/training: growth-export/growth-verify（391 passed，2026-11-17）`，
     状态标 **partial**，缺口写「app-api 侧无成长事件写入方」。
  2. `docs/03-*` 落地表：CAP-080 记 +125 测试（266→391）、2 个新子命令、
     7 条脱敏规则、13 个 provenance 字段、3 个哈希绑定、2 个新输出文件；
     未验证项照 §7 抄（真实归档、脱敏漏检率、性能）。
  3. 若采纳本 job 的成长日志格式，需要在 `docs/05` §9 的世界目录布局里补
     `growth.jsonl` + `names.json` 两项，并说明写入方是 `crates/app-api`。
- 需要重新评估的 ADR/未决事项：成长日志格式（`docs/05` §9 扩展）与 `growth.py` 的
  单模块 1187 行是否拆分（§6 已给拆分切点）。