# JOB-0060 验收记录：并行波 B（三单元）

| 判定 | partial |
| --- | --- |

- 起始提交：`751d3e5`
- 生效提交：`7ad1ce9`
- 验收日期：2026-11-20
- 环境：Windows，`CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-main`，node v24.21.0、pnpm 9.15.0、python 3.14.5、ruff 0.16.3
- 契约：`jobs/JOB-0060-parallel-wave-b/contract.md`

判定是 partial 而不是 completed：三个单元本身都交付并验收了，但这一波**没有把任何能力上调**。B1 让五层事实第一次有了一条可达的 IPC 路径，`apps/studio/src` 里仍然没有任何 `invoke("world_layer_view")`；B3 把 `eval` 从占位改成实测，训练侧的模型往返仍然一次都没跑过。能力账（`docs/06` §1.1）相应只改 Job 列与缺口句。

## 1 单元与文件

### 1.1 三单元

| 单元 | 写作用域 | 判定 | 一句话 |
| --- | --- | --- | --- |
| B1 `views-ipc` | `crates/app-api/src/{layer_view.rs,workspace.rs,lib.rs}`、`apps/studio/src-tauri/src/lib.rs`、`tools/dev/contracts-gen/**`、`packages/contracts/**` | 完成 | 五层事实第一次有 IPC 命令；契约由生成器扩面到 63 个类型 |
| B2 `sidecar-flags` | `crates/model-client/**` | 完成 | 侧车进 kill-on-close job，且 `CREATE_NO_WINDOW` 用内核行为证明没丢 |
| B3 `training-progress` | `services/training/**` | 完成（我修完它断掉的步数） | `eval` 不再打印 placeholder，`progress` 从产物测量 |

### 1.2 文件字节（改前 = `git cat-file -p HEAD:<path>` 的长度）

| 文件 | 改前 | 改后 | 变化 |
| --- | ---: | ---: | --- |
| `crates/app-api/src/layer_view.rs` | — | 15,118 | 新建 |
| `crates/app-api/src/workspace.rs` | 41,060 | 55,424 | +14,364 |
| `crates/app-api/src/lib.rs` | 2,925 | 3,110 | +185 |
| `apps/studio/src-tauri/src/lib.rs` | 121,014 | 127,413 | +6,399 |
| `tools/dev/contracts-gen/src/main.rs` | 29,005 | 35,412 | +6,407 |
| `packages/contracts/src/contract.test.ts` | 14,466 | 15,201 | +735 |
| `packages/contracts/src/generated/bindings.ts` | 14,367 | 38,619 | +24,252（生成物） |
| `crates/model-client/src/sidecar/handle.rs` | 22,975 | 29,708 | +6,733 |
| `crates/model-client/tests/sidecar_spawn.rs` | 36,575 | 46,712 | +10,137 |
| `services/training/worldcreation_training/measure.py` | — | 15,068 | 新建 |
| `services/training/worldcreation_training/evalreport.py` | — | 24,168 | 新建 |
| `services/training/worldcreation_training/cli.py` | 37,420 | 44,453 | +7,033 |
| `services/training/tests/test_measure.py` | — | 6,945 | 新建 |
| `services/training/tests/test_cli.py` | 12,354 | 16,378 | +4,024 |
| `services/training/tests/test_evalaudit.py` | 23,613 | 23,584 | −29 |
| `services/training/tests/test_progress.py` | 16,087 | 19,887 | +3,800 |

## 2 每个单元真正证明了什么

### 2.1 B1：五层事实可达，且契约是生成出来的

- `LayerKind` 五个取值（`politics`/`military`/`exploration`/`stage`/`industry`）各有一条从 `Workspace::layer_view` 到宿主命令 `world_layer_view` 的路径；宿主 doc 从 `Eighteen` 改成 `Nineteen`，且既有那条钉住 handler 列表的 snake_case 测试同步通过。
- **先校验 layer 再校验 world_id**：`layer=politcs`（拼错）+ 不存在的 world 必须报 `INVALID_ARGUMENT` 且 `details.reason == "unknown-layer"`，而不是 `WORLD_NOT_FOUND`。理由写进代码注释：拼错的参数名不该有打开存档的副作用。
- **契约两处冻结清单同步**：`FROZEN_EXPORTED_TYPES` 与 `contract.test.ts` 都从 18 涨到 63；`export type` 计数从 18 到 63，旧 18 个类型逐字节未变、零删除。`contracts-gen` 的 6 条测试通过。
- 实测：`cargo test -p app-api --all-targets` **382 passed / 0 failed / 1 ignored**（基线 373，+9）；宿主 `cargo test --manifest-path apps/studio/src-tauri/Cargo.toml` **41 passed**；`pnpm -C packages/contracts test` **27 passed**；`tsc --noEmit` 0；`cargo test -p contracts-gen` **6 passed**。

### 2.2 B2：`CREATE_NO_WINDOW` 抵达 creator，用内核而不是字符串证明

`creation_flags` 是**覆盖不累加**（`self.flags = flags`，无 getter），所以把侧车从 `hide_window()` + `Command::spawn` 换成 `guard.spawn_with_flags(...)` 时，一个不小心的 `spawn_with_flags(command, 0)` 会静默丢掉隐藏窗口，每次启动弹一个控制台。

证明办法不是 grep 源码，而是让内核说话（`crates/model-client/tests/sidecar_spawn.rs:1045` `a_spawned_sidecar_runs_on_its_own_console_not_on_ours`）：

1. 读本进程控制台代码页（本机 936）；
2. 用 RAII 的 `ConsoleCodePage` 把本进程改成 437；
3. **对照**：普通 `Command::spawn` 出来的子进程必须继承 437；
4. **被测**：侧车必须有它自己的控制台，因此不报 437。

负向对照真跑过：把调用改成 `spawn_with_flags(command, 0)`，该测试立刻红，消息是 `CREATE_NO_WINDOW did not reach the process creator`（`left: 437 right: 437`）。`include_str!` 的源码校验只作第二道保险，不作为主证据。

guard 的生命周期是结构性的：`spawn_child()` 先建 `ProcessGuard` 再 spawn，`child`/`guard`/`degradation` 三元组一起进 `SidecarHandle`；`terminate_tree()` 借用 guard，没有 guard 时返回 `Ok(())`。降级路径（guard 起不来）才回落到 `set_hidden_window`，并把原因写进 `guard_degradation()`，`is_guarded()` 可查。

实测：`cargo test -p model-client --all-targets` **156 passed / 5 ignored / 0 failed**（基线 154，+2 为新增测试，无测试消失）。

### 2.3 B3：`eval` 不再打印 placeholder，`progress` 不再凭空

真实入口取证（同一份 36 记录的训练档案）：

```
progress --archive …     range 3 journal file(s)… 10698 byte(s)
                         accepted 30 / rejected 6 / tick_first 100 / tick_last 901 / tick_span 801
                         kinds being_action=36
export   --archive --out EXPORT OK 30 samples
                         dataset_hash 77affbcc9a6965842bcb1b565dadbd95c63a554abd3a0c1c2712976dcee0e9c8
eval     --dataset --adapter
                         schema_conformant 30/30 (10000 bp)
                         completion_format_conformant 30/30
                         exact_duplicate_rows 0
                         cross_split_overlap 0 of 10
                         residue flagged_rows 0 total 0
                         length prompt tokens_estimate p50 29 max 29 | completion p50 38 max 39
                         budget short 4096 rows_over 0 | long 8192 rows_over 0
                         units … chars are code points
```

`eval` 现在要求同时给 `--dataset` 与 `--adapter`（只给 `--archive` 是用法错误 exit 2）；它**不跑模型**，只测数据集与适配器契约的形态。CLI 帮助文本里 `placeholder` 两处已消失（`cli.py` 的 `eval` 与 `progress` 子命令）。

`evalmetrics.py:30` 那条既定约定被守住：**不可计算的字段缺席，而不是写零**。这一条正是 M1 变异的靶子。

## 3 变异：5/5 KILLED

驱动器 `.tmp/training-mutations.py`（副本在 `_mutations/driver.py`），pristine `measure.py` SHA-256[:16] = `330472360c98a827`、`evalreport.py` = `3171345b15b235cb`。每轮从 pristine 恢复 → 施加一处 → `python -m pytest tests -q` → `finally` 还原 → 核对字节。

| # | 变异 | 结果 | 抓捕者 |
| --- | --- | --- | --- |
| M1 | `measure`：空 `events` 键而不是省略 | KILLED | `tests/test_measure.py::test_a_journal_measurement_counts_records_kinds_and_ticks` |
| M2 | `measure`：accepted 与 rejected 互换 | KILLED | 同上 |
| M3 | `measure`：把 max 当 `tick_first`、min 当 `tick_last` | KILLED | 同上 + `test_journal_ticks_come_from_the_records_not_the_clock`（2 红） |
| M4 | `evalreport`：无论行内容都宣称零重复 | KILLED | `tests/test_cli.py::test_eval_duplicate_fraction_is_measured_not_assumed`，且文档自检另报 `eval-report: duplicate rows disagree with the distinct pair count` |
| M5 | `evalreport`：无论行内容都宣称零脱敏残留 | KILLED | `tests/test_cli.py::test_eval_counts_redaction_residue_instead_of_asserting_none` |

`restored identical: True`、post-restore exit 0。

### 3.1 第一轮 4/5，存活的是 M5（要记下来）

第一轮 M5 **SURVIVED**：没有任何一条测试种下过含个人信息的行，所以「恒返回零残留」与「真的算了」在测试眼里一模一样。修法不是放宽断言，而是在 `services/training/tests/test_cli.py` 里补一条种地址的用例（prompt 含 `mobai@example.com`，断言 `flagged_rows == 1`、`total >= 1`、`counts["r3-email"] >= 1`、`basis_points == 2500`）。第二轮 5/5。

写那条测试时我把键名猜成顶层 `"residue"`，`KeyError` 之后才发现真正的顶层键是 **`redaction`**（`evalreport.py:419`），`residue` 只是它里面的一个子键。**规则集**：`RESIDUE_RULES = ("r3-email","r4-url","r5-filesystem-path","r7-secret-token")`（`evalmetrics.py:116`）。

## 4 门禁（安静树上，逐条 exit 0）

```
cargo fmt --all -- --check                                    exit 0
cargo clippy --workspace --all-targets --all-features -D warnings   exit 0（0 warning）
cargo test --workspace --all-targets --no-fail-fast          179 target / 3214 passed / 0 failed / 8 ignored
just verify                                                  exit 0
just test-replay                                             exit 0（16 + 4 passed）
just test-fault-injection                                    exit 0（result=PASS windows=3/3 repeats=1）
just test-population                                         exit 0（8 + 3 + 3 passed）
just test-e2e                                                exit 0（freshness=ok, ready_in=0.45s）
```

`just verify` 的关键行：`setup-check: OK`（python 3.14.5 / ruff 0.16.3）、`check-generated: OK`、`boundary-check: OK modules=26 packages=23 dependency_edges=50 files_scanned=591 violations=0`、`kernel-vectors: OK (3418 bytes, 44 vectors)`、`world-golden: ok (234 vectors, 33 worlds)`、`packages/contracts` 27 passed、`apps/studio` **403 passed（29 files）**、python **688 passed**。

`test-e2e` 之前先跑了 `just test-e2e-rebuild`（`freshness: OK - the binary is 27.7s newer than the newest input`）。

### 4.1 两次首跑红，两次都是我的

1. **`cargo fmt --all -- --check` 首跑红**：`tools/dev/contracts-gen/src/main.rs:65` 的 `use` 折行不合格式。原因是子代理只跑了自己 crate 的 fmt（`-p app-api`、宿主 `--manifest-path`），漏了整仓 `--all`。这与 JOB-0055 是同一个坑。
2. **`just verify` 首跑 exit 1**：`tests/test_growth_stream.py::test_a_raising_verification_leaves_no_temp_directory_behind` 报
   `AssertionError: assert set() == {WindowsPath('.../Temp/wc-growth-verify-_mw71nhc')}`。
   根因不是代码：我在后台起 `just verify` 之后**同时**跑了变异驱动器，它也跑 pytest，两个进程共用系统临时目录前缀 `wc-growth-verify-*`，一边的清理扫掉了另一边的诊断目录。单独重跑 exit 0（688 passed in 33.70s）。

   **教训与 JOB-0056 §7 同源，但这次是更好的例子**：干扰不必来自「有人在改文件」，两个互不相关的**测试进程同时读写同一个临时命名空间**就足够。门禁的唯一隔离手段是「安静树 + 一次只跑一套」。

## 5 集成时我改的东西

- `cargo fmt --all`（吸收子代理漏跑的整仓格式）。
- B3 的四处断点（见 §1.2 与 §3.1）：两处测试断言写错、一处夹具 tick 期望写错、三条 ruff F541；删除它遗留的探针脚本 `services/training/_probe_eval.py`。
- 主理人自有文档：`docs/09-open-decisions.md` 新增 **OPEN-23**（世界「有地图」的决策：气候带带确定性格点、路距取曼哈顿、超 `MAX_HOPS` 视为不可达；代价与不做的事都写清），`docs/11-open-work.md` 新增 §7「G1 路网：已声明的实施细则」（五步 + 先写死的判据）。

## 6 偏差

1. **B1 的 `LayerView` 是 `#[serde(untagged)]`**：TS 侧因此无法校验 `layer` 字段与 `view` 形状一致。选它是为了避开 `clippy::large_enum_variant`（五个 `Box` 变体），代价是前端拿到一个「能解析但可能对不上」的类型；真正的护栏是宿主在 Rust 侧按 `layer` 选变体，前端不参与。
2. **B1 没有载荷大小上限**：`projection_query` 有 `ProjectionPayloadTooLarge`，这条路径没有 cursor / limit。politics 一层是十八个行向量，目前不会爆，但这是已知的不对称。
3. **B2 的非 Windows 分支本机不可验证**：`guard.spawn(command)` 那条路径在本机被 cfg 掉。
4. **B3 的 `eval` 不跑模型**：它是数据集/适配器契约的形态测量，不是模型质量测量。名字里没有 `model`，帮助文本写了 `runs no model`。
5. **B3 改变了 `tests/test_evalaudit.py` 的 −29 字节**：既有断言随新的实测输出调整了一处文案，不是删测试。
6. **子代理删掉了我历史门禁日志**：B2 清理时用 `.tmp/gate-*.log` 这个过宽通配，删掉了 `gate-verify.log`（262 KB）等历史日志。全部在 `.gitignore` 的 `/.tmp` 内、被跟踪文件 0，但这是我这边的取证损失。

## 7 未验证

- **`apps/studio/src` 里没有任何 `invoke("world_layer_view")`**：命令注册了、契约生成了、面板没写。这一波证明的是「可达」，不是「可见」。
- **宿主测试有一次未定位的 flake**：B1 报告早段约 8 连跑中出现 1 次 `40 passed; 1 failed`，之后 187 连跑全绿，没抓到测试名。我自己的门禁跑里没有再出现。
- **无真实 IPC 端到端**：`test-e2e` 打的是 `list_worlds`，不是 `world_layer_view`。
- **侧车降级路径**（guard 起不来时的 `set_hidden_window`）没有被真实触发过，只有单元层面的构造。
- **训练侧仍然一次模型往返都没跑过**：`eval` 只吃文件。

## 8 与前序 job 的关系 / 能力账

- 接 **JOB-0059**（波 A 造出 `app-api/src/views/**` 但无任何调用者）与本 job 的 `contract.md`。
- 接 **JOB-0057**（把 `trade_system` 的运力标定、`sampling.rs` 的字段改名）——那一批的「先声明判据再动手」写法被本批的 G1 §7 沿用。
- `docs/06` §1.1 只改 Job 列与缺口句、**不上调任何状态**：CAP-024 / 046 / 065 / 066 / 067 / 068 / 069 的缺口从「无投影」收紧为「有 IPC、无 UI」；CAP-110 的缺口从「侧车无 kill-on-close」收紧为「侧车已进 job、降级路径未验」；CAP-112 的缺口从「`eval` 是占位」收紧为「`eval` 实测、模型往返未跑」。

## 9 结论

三个单元都交付，且各有一条**不能靠读代码冒充**的证据：B1 是宿主 handler 列表测试 + 契约生成器两处冻结清单同步；B2 是控制台代码页 437 的内核行为（含负向对照）；B3 是真实 CLI 在真实档案上的输出，以及 5/5 的变异。

两处首跑红都不是代码问题，都是我自己把两套东西同时跑在一个共享命名空间里。这一条比本批任何一行代码都更值得记住。
