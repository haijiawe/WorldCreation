# JOB-0034-training-growth 契约

> 施工单元 `u-training-growth`。写作用域只含 `services/training/**` 与
> `jobs/JOB-0034-training-growth/**`；本 job 不触碰 `crates/**`、`apps/**`、
> `tools/**`、仓库根的 `tests/**`、`docs/**`、`README.md`、`justfile`、`assets/**`。

## 1. 身份与状态

- job_id：`JOB-0034-training-growth`
- 状态：`in_progress`（交付时由 verification 判定为 `partial`）
- owner：`u-training-growth`
- 开始日期：2026-11-17
- 上游 job / 外部决策：`JOB-0012`（`services/training` 的 export/plan/run/eval/report/config 六个子命令与退出码约定）
- 是否与其它 job 并行：yes。同一批次内 `crates/world-sim/**`、`crates/agent-runtime/**`、
  `crates/app-api/**`、`apps/**` 由其它施工单元并行写入，本 job 不读写这些路径。
- 交付时会不会触及其它 owned paths：no。

## 2. 目标

给 CAP-080 补上**训练服务侧**的切片：把「成长记录」这一类世界事件采集为训练样本并导出，
导出物**脱敏**（名字、地点名、自由文本里的可识别标识都不出现），且每条样本带**可追溯
provenance**，provenance 用输入内容的 SHA-256 绑定，足以证明样本没有被事后替换。

一句话验收：拿一个含真实姓名/地名/邮箱/URL/路径/token 的成长日志跑
`python -m worldcreation_training growth-export`，产物里这些标识一个都不出现；
再跑 `growth-verify` 校验通过；把产物里一条消息改掉后 `growth-verify` 退出码变 1 并
指名是哪条样本、哪一项校验失败。

### 对应 capability

- `CAP-080` 成长记录与训练数据收集（`docs/06-feature-matrix.md:205`）——**本 job 只做
  `services/training` 一侧，判定 partial**。
- 复用、但不修改：`CAP-112` 的 CLI/退出码约定（`services/training` 的 0/1/2/3 表）。

### 非目标

- 不做 CAP-080 的 app-api 侧：没有真实成长事件的写入方（`crates/app-api` / `features/being-growth`），
  因此本 job 定义的成长日志格式**没有任何生产端**，只能由测试与 demo 构造。
- 不做训练、不做 LoRA、不引入任何依赖、不启动子进程（`tests/test_no_spawn.py` 继续守着）。
- 不改 `dataset.py` 的 `sft.jsonl`/`manifest.json` 冻结接口（contract 4.1）。

## 3. 范围与授权

### Owned paths（本 job 创建/修改）

```text
services/training/worldcreation_training/redact.py        新增
services/training/worldcreation_training/growth.py        新增
services/training/worldcreation_training/cli.py           修改（只加，不改既有子命令行为）
services/training/worldcreation_training/__init__.py      修改（只加导出名）
services/training/tests/conftest.py                       修改（只追加 growth 夹具）
services/training/tests/test_redact.py                    新增
services/training/tests/test_growth.py                    新增
services/training/tests/test_growth_cli.py                新增
services/training/README.md                               修改（只加 growth 章节与状态行）
jobs/JOB-0034-training-growth/**                          新增
```

### Forbidden paths（即使只读也不作为依据）

```text
crates/**        （并行写入；本 job 不定义也不消费其数据结构）
apps/**          （并行写入）
tools/**
tests/**         （仓库根的 Rust 集成测试）
docs/**          （文档由主理人同步，本 job 只读现状）
README.md justfile assets/**
```

### 不可逆边界

- 是否改变 DTO/schema/RNG/tick 顺序/兼容格式：**本 job 不改任何既有边界**。
  `sft.jsonl` 与 `manifest.json`（contract 4.1）原样不动；新增的是**另一个**输出对
  `growth_samples.jsonl` + `growth_manifest.json`，带自己的 `schema_version: 1`。
- 与 `crates/**` 的耦合：无。新增的成长日志格式是**提案**，与 `world-store` 的
  `exports/` 目录约定尚未对齐，这一条写进 verification 的未验证项。

## 4. 契约与约束

- 指定文档：`docs/06-feature-matrix.md`（CAP-080 行）、`docs/08-security-capabilities.md:87`
  （训练数据导出要有字段 allowlist 与来源记录，默认不含私密聊天与密钥）、
  `docs/05-domain-runtime-contracts.md` §9（世界目录布局）。
- 引用 ADR：无新增；本 job 没有做任何不可逆决定。
- 当前依赖/环境版本：Python ≥ 3.11，标准库 + `pytest`（`pyproject.toml` 的
  `dependencies = []` 不变）。
- **禁止**违反的仓规：
  - 只用 Python 标准库；不新增依赖；不 `subprocess`；不联网；不读环境变量里的凭据；
    不读写仓库外路径（包内代码路径全部来自 CLI 参数）。
  - 确定性：同输入两次导出必须字节相同。时间只允许来自显式参数
    （`--exported-at`），产物里注明它是调用方给的值（`exported_at_source`、`clock`）。
  - 不改既有 266 个测试的语义；新测试单独文件。
- 未决事项及采用默认：无 OPEN 项依赖。CAP-080 的「成长事件长什么样」在 docs 里没有规格，
  本 job 自行定义并明确标注为提案（见 §5 与 verification §7）。
- 安全与不变量：见 §5 的「行为抽取表」与 verification §8。

## 5. 设计摘要

- **模块**：`redact.py`（脱敏规则与字典）、`growth.py`（读成长日志 → 建样本 → 导出 → 校验），
  两者都不写世界状态。
- **状态写者**：无。本 job 只读归档目录、只写调用方指定的输出目录。
- **输入**：`--archive <dir>` 递归扫描 `*.jsonl`，每行一个成长事件；根上可选 `names.json`
  是脱敏字典。
- **输出**：`<out>/growth_samples.jsonl`（一行一样本）+ `<out>/growth_manifest.json`
  （计数、哈希、脱敏报告、切分与匿名策略），两个文件都原子写
  （`.tmp` → `fsync` → `os.replace`，沿用 `dataset.py` 的做法）。
- **失败与降级**：坏数据 → `DataError`（退出 1）；用法错误 → `UsageError`（退出 2）。
  低质量样本（`quality < 0.300`）、不支持的事件、空必填字段**不是错误**，进 `skipped`
  计数并出现在 manifest 里。
- **性能规模**：纯字符串与哈希运算，单进程内存内一次扫描；本 job 不声明任何性能目标
  （未测吞吐，见 verification §7）。
- **回滚**：删除新增文件 + 还原 `cli.py`/`__init__.py`/`conftest.py`/`README.md` 四处
  修改即可；既有 6 个子命令的行为未被改动，回滚后 266 个既有测试仍应全绿。

### 行为抽取表（本 job 自己的）

| 来源证据（可触发路径/测试） | 可观察行为 | 相关约束/不变量 | 测试或 golden |
|---|---|---|---|
| `growth-export --archive <含姓名地名的归档>` | 产物里 `沈墨白`/`青石镇`/`苍梧界`/邮箱/URL/路径/token 全部不出现 | `docs/08:87` 导出脱敏 | `tests/test_growth.py::test_the_export_carries_no_identifier_anywhere` |
| 同一归档导出两次 | `growth_samples.jsonl` 与 `growth_manifest.json` 字节相同（SHA-256 相同） | 确定性 | `test_growth.py::test_export_is_byte_identical_across_runs`；demo 步骤 4 |
| `--exported-at` 不给 | manifest `exported_at: null` + `exported_at_source: "unset"` + `clock` 说明 | 不许读墙钟 | `test_growth.py::test_the_manifest_admits_it_has_no_clock` |
| `roots` 同一 being 在不同世界 | `being_anon` 不同；同一 (world,being) 稳定 | 稳定哈希 | `test_growth.py::test_being_anon_is_a_stable_pseudonym_of_the_id_not_the_name` |
| 改产物里一条 `messages[*].content` 后 `growth-verify` | 退出 1，failure 含 `sample-hash-mismatch` + `content-mismatch` + `manifest-hash-mismatch` | 防事后替换 | `test_growth.py::test_sample_hash_detects_a_replaced_message`；demo 步骤 5 |
| 把某条 `input_hash` 改成别的值 | 退出 1，failure 含 `input-hash-mismatch`，且**不**含 `sample-hash-mismatch` | provenance 绑定输入 | `test_growth.py::test_an_edited_input_hash_is_detected` |
| 归档里 `quality = 0.299` | 该条不进样本，`skipped.low_quality` +1，退出 0 | 阈值 0.300 与旧工程一致 | `test_growth.py::test_quality_floor_matches_the_old_collector` |
| `--eval-every 1` | 退出 2，stderr `ERROR eval-every` | 与 `export` 同一用法约定 | `test_growth.py::test_eval_every_below_two_is_a_usage_error`、`test_growth_cli.py::test_a_bad_eval_every_exits_two` |
| `--archive` 不存在 | 退出 1，stderr `ERROR growth-archive-missing` | 数据问题不是用法问题 | `test_growth_cli.py::test_export_of_a_missing_archive_exits_one_with_a_coded_error` |

## 6. 验收与门禁

### 必须新增/更新的测试

- 单元：`tests/test_redact.py`（脱敏规则，含幂等与不可逆断言）
- 单元/集成：`tests/test_growth.py`（数据形状、provenance、哈希绑定、校验门禁）
- CLI：`tests/test_growth_cli.py`（退出码、`--help`、真实入口）
- 边界/失败：坏归档、坏 `names.json`、坏时间戳、坏 salt、空数据集、篡改产物
- 确定性/golden：同输入两次导出字节相同；`growth-verify` 对未篡改产物全绿
- 回放/存档：不适用（本 job 不写世界状态）
- 权限/安全：脱敏 7 条规则逐条命中；密钥/token/路径不出现在产物
- UI/E2E：不适用
- 性能：不适用（不声明目标）

### 门禁命令（从仓库根执行，或先 `cd services\training`）

```text
cd D:\WorldCreation\services\training
python -m pytest -q
python -m worldcreation_training --help
python -m worldcreation_training growth-export --help
python -m worldcreation_training growth-verify --help
```

每条都记录实测退出码；不允许只写「全绿」。

### 完成定义

- [x] 对应 CAP 有实际入口（`growth-export` / `growth-verify` 真跑通）
- [x] 没有越过写作用域的 diff
- [x] 确定性：同输入两次导出字节相同
- [x] `verification.md` 写清实测/推断/未验证/偏差
- [ ] CAP-080 **未**完整关闭：app-api 侧缺口已登记（判定 partial）

## 7. 回滚与指回

- 需要回滚：删除 §3 新增文件，还原 `cli.py`/`__init__.py`/`conftest.py`/`README.md`。
- 失败检测：`python -m pytest -q` 低于 391 passed，或 `growth-verify` 对 demo 归档退出 ≠ 0。
- 回滚步骤：`git checkout -- services/training/worldcreation_training/cli.py
  services/training/worldcreation_training/__init__.py services/training/tests/conftest.py
  services/training/README.md` 并删除 `growth.py`/`redact.py`/三个新测试文件。
- 数据/缓存恢复：无持久数据；输出目录由调用方指定，删掉即可。
- 需要人工确认的点：成长日志格式提案是否被 `world-store` 接受（见 verification §7）。

## 8. 交接

- 完成后这些路径可被下一 job 使用：`growth_samples.jsonl` / `growth_manifest.json`
  的字段与哈希算法（`growth.py` 的模块 docstring 是唯一权威来源）。
- 下一 job 入口：CAP-080 的 app-api 侧——让 `crates/app-api` 把真实成长事件写成
  本 job 的日志格式（或改格式后同步本 job 的读取器）。
- 阻塞项/待办：`blocker=None`；`evidence=verification.md`；
  `unblock_condition=crates/app-api 能产出成长日志`；
  `resume_trigger=该写入方落地后接一次真实归档的导出`；`owner_gate=主理人同步 docs/06 与 docs/03`。