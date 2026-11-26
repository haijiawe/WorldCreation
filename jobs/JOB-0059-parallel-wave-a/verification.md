# JOB-0059 并行波 A — 验收记录

> 判定：**completed**（本批施工完成）／能力：CAP-011、CAP-024、CAP-044、CAP-046、CAP-068、CAP-069、CAP-074、CAP-079、CAP-110 仍各判「部分」，理由见 §7。

| 项 | 值 |
| --- | --- |
| 判定 | **completed**（本批施工完成）；能力不因本批升级 |
| 绑定提交 | `6e16612` |
| 起始提交 | `0bb6d60` |
| 单元数 | 8（5 个 Rust crate、1 个前端目录、1 个 Python 服务、1 个文档目录） |
| 整仓测试 | **179 target / 3,203 passed / 0 failed / 8 ignored**（本批起点 175 target / 3,138 passed） |
| 六道门禁 | `verify` 0、`test-replay` 0、`test-fault-injection` 0（`windows=3/3`）、`test-population` 0、`test-e2e` 0（`freshness=ok`、`ready_in=0.44s`） |
| `SchemaVersion` | 仍 **5**；kernel-vectors 3,418 B / 44 向量、world-golden 234 向量 / 33 世界**未重生成** |

## 1. 八单元交付表

| 单元 | 判定 | 关键数字 |
| --- | --- | --- |
| `appapi-views` | 完成 | 新建 12 文件 128,678 B；`app-api` 347 → **373 passed**（+26）；`lib.rs` +1 行 2,910 → 2,925 B |
| `fate-hexagram` | 完成（**前提被推翻**，见 §6.1） | 新建 `tests/yijing_old_engine_vectors.rs` 40,563 B / 15 test；`fate-engine` **149 passed** |
| `guard-suspend` | 完成 | `process-guard` **15 passed**；`--all-features` clippy 对该 crate 是空门禁（§6.3） |
| `training-growth` | 完成 | `just test-python` 615 → **659 passed**；`REPORT_SCHEMA_VERSION` 1 → 2 |
| `model-http` | 完成 | `fetch.rs` 66,056 → **75,765 B**；`model-client` 全绿；变异 2/2 KILLED |
| `cards-edit` | 完成 | studio 26 文件 / 360 test → **29 文件 / 403 test**（+43）；`tsc` 0 |
| `worldctl-nature` | 完成 | `census` 46,057 B（+377/−21）；默认路径 `state_hash` 逐位不变 |
| `jobs-verdicts` | 完成 | 63 份记录里带判定行者 **4 → 63**，+188 行 / 0 删除 |

## 2. 文件与字节数

### `crates/app-api/src/views/`（新建）

| 文件 | 字节 | 测试 |
| --- | ---: | ---: |
| `mod.rs` | 3,539 | — |
| `coverage.rs` | 8,507 | 由各层测试覆盖 |
| `politics.rs` | 22,326 | 5 |
| `exploration.rs` | 12,145 | 5 |
| `military.rs` | 9,902 | 5 |
| `industry.rs` | 7,442 | 6 |
| `stage.rs` | 7,149 | 5 |

`tests/views_politics.rs` 14,678、`views_military.rs` 11,283、`views_stage.rs` 10,870、`views_industry.rs` 10,717、`views_exploration.rs` 10,120。

### `crates/process-guard/`

| 文件 | 字节 |
| --- | ---: |
| `src/windows.rs` | 21,397（+挂起/恢复/线程快照） |
| `src/lib.rs` | 20,055 |
| `src/unsupported.rs` | 4,425 |
| `src/bin/tree_fixture.rs` | 13,703 |
| `tests/suspended_spawn.rs`（新建） | 22,908 |
| `Cargo.toml` | 2,463 |

### 其余

`crates/model-client/src/fetch.rs` 75,765、`tests/model_fetch.rs` 65,601、`src/lib.rs` 2,311；
`tools/dev/worldctl/src/census.rs` 46,057、`src/bin/census.rs` 8,219；
`services/training/worldcreation_training/{growth,report,evalmetrics}.py` 62,606 / 23,595 / 24,073、`tests/{test_growth_stream,test_report}.py` 22,637 / 24,583、`README.md` 34,314；
`apps/studio/src/cards/` 新增 `cardLimits.ts` 10,971、`cardLimits.test.ts` 10,370、`cardDraft.ts` 4,282、`CardDraftFields.tsx` 4,758、`CardEditForm.tsx` 8,385、`CardEditForm.test.tsx` 13,065、`CardDeleteControl.tsx` 3,872、`CardDeleteControl.test.tsx` 3,045；改 `client.ts` 29,436、`CardCreateForm.tsx` 5,287、`CardsPanel.tsx` 6,461、`CardsPanel.test.tsx` 17,335。

## 3. 行为证据

### 3.1 挂起窗口真的关掉了（`guard-suspend`）

决定性的一条是**变异构建**：`mutation-no-resume` 保留 `CREATE_SUSPENDED` + assign、只跳过 `ResumeThread`。一个「会打印、会建孙进程」的夹具，整条命里**一个字都没打印**（`recv_timeout(1500ms)` 收不到任何输出），却已经在我们的 job 里——`terminate_tree()` 之后它的 pid 从 `tasklist` 消失（5/5 轮，101.9–130.9 ms）。能打印的进程必然已经打印过，所以「假挂起」与「assign 发生在跑起来之后」这两种解释不可能同时成立。读 `creation_flags` 的测试做不到这一点。

对照（证明那个窗口真实存在过）：`Command::spawn` 起同一夹具，**等它打印完首行之后**才 `attach`，然后 `drop(guard)` → 子进程 130.86 ms 后消失，**孙进程活下来**。

正向 20 轮：`guard.spawn(--immediate)`，子进程首行 `IN-JOB=true` 后立刻建孙进程，两个 pid 都消失于我们自己的 `terminate_tree()`（118.4–229.3 ms）。

### 3.2 五条视图的缺口信号不可含糊（`appapi-views`）

`Coverage::verdict()` 五态：`payloads_unreadable` → `log_pruned` → `log_gapped` → `no_facts_written` → `complete`。`is_empty_log()` 与 `is_completely_pruned()`（日志空**但** `events_committed > 0`）分开，才让「什么都没发生」与「历史没了」可区分。每层用**该 crate 自己的解码器**（`FactDecoder = fn(&EventEnvelope) -> bool`）重跑一遍只为**计数**拒收，视图侧不手写任何字节布局。

`retention_of` 只把 `being.contact` 与 `narrative.tick_digest` 归为 `Derived`；五个层的 21 个 kind 全是 `Durable`，所以 `retention::prune(&mut state, 0)` 之后 `plan.drop == 0`、事实仍在——测试钉住了这条，因此这五层的 `pruned_events > 0` 只可能来自策略之外的改写，必须报出来而不是假设不可能。

### 3.3 自然层不贵，贵的是它让更多人活着（`worldctl-nature`）

| 臂 | 系统数 | tick/s | mean ms/tick | alive | births | deaths |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `--nature off` | 17 | **506.8** | **1.97** | 962 | 9 | 47 |
| `--nature on` | 19 | **310.8** | **3.22** | **1,927** | 927 | 0 |
| off，2,000 beings（等体量对照） | 17 | 242.7 | 4.12 | 1,752 | 0 | 248 |

原始 1.63×，但 on 臂最终人数是 2.0×（均值 1.49×）。按「每活人每 tick」折算：off@1000 2.01 µs、off@2000 2.20 µs、on@1000 2.20 µs——**都在噪声内**。所以「自然层贵 1.63×」必须读成「一个一米五大的世界贵 1.63×」。

默认路径没变：`--nature` 省略 / `--nature off` / 基线三者的 `state_hash` 同为 `34dd030b974dfa913134570d62ed9048626969c7682f7cfcd4777c069480a83a`，`tests/population/baseline.json` **未修改**（`git diff --quiet -- tests/` 为 0）。

### 3.4 旧引擎是**真跑过**的，不是转述（`fate-hexagram`）

node **v24.21.0** 的内置 type-stripping 直接执行 `.ts`；三个源文件复制到脚手架后**只**给相对 import 加 `.ts` 后缀，`Compare-Object` 证明除这些 import 行外逐字节相同。产出的权威常量：`MULBERRY32_STREAM` 7 种子 × 6、`CASTS` 30 条（含 `4294967295`、`2^32+7`、`2^53-1`）、`SEED_DIGEST` **2,000 条**（1000 种子 × 2 法）= `3574f425286da08c`、`MEIHUA` 14 个时刻、`MEIHUA_DIGEST` **2,400 个时刻** = `4a2cf1c48d1f9ec1`、`HEXAGRAM_TABLE` 64 卦全名、`EVOLUTION` 6 链 17 步、`ERA_CLAMP` 9 个纪元、`VERDICTS` **384 条**（直方图 `[6, 8, 370, 0]`）。Rust 侧只做重算与比对。

既有 `tests/yijing_change.rs`（注释自称「独立的 Python 复刻」）与 `tests/yijing_meihua.rs`（自称 hand-derived）**都不是旧引擎输出**——这是本单元的实质增量。

### 3.5 流式校验不是「看起来流式」（`training-growth`）

| 方式 | 做法 | 结果 |
| --- | --- | --- |
| 插桩读取器 | 记录每次 `read()` 长度 | 单次 ≤ **65,536 B**；总读取 = 2 × 文件大小 |
| tracemalloc | 400 行 705,562 B vs 4,000 行 7,077,763 B | 770,970 B → **769,870 B**（文件 ×10，峰值持平） |
| 进程峰值工作集 | 子进程只做 verify | 100,000 行：**119.5 MB → 40.8 MB**（文件 ×25，峰值 +4.7 MB） |

被放弃的方案记在案：先写的 heapq 外部归并版在 `test_an_injected_sample_is_detected` 上失败——乱序行无法按 id 归并，只能「降级跳过检查」，而**降级就是静默停止检查**。改成按键随机访问的私有 SQLite 索引后，分类与旧版逐条一致且与行序无关。

### 3.6 卡片编辑的诚实边界（`cards-edit`）

`import_world_card` 在 `crates/app-api/src/export/cards/ops.rs:317` 有实现，但 `apps/studio/src-tauri/src/lib.rs:168-190` 的 handler 列表里**没有它**；`delete_character_card` 在整个 Rust 侧**不存在**。所以删除按钮是永久禁用的，理由写的是「不是没选卡片，也不是权限问题，是真的没有东西可调用」，并给出可执行替代（手工删 `worlds/<world_id>/cards/character-<card_id>/`，安全因为卡片是导出制品、不进模拟）。

「编辑」= 用同一 `client.createCard` 路径生成新卡（id 由内容派生），提交前就提示「不是就地编辑/是另一张卡」，提交后区分两种真实结果：id 不同 = 新卡已写入且旧卡原样留着；内容未改 = id 必然相同 = 这次没有新增卡片。

## 4. 变异（`model-http` 的两个，我亲手跑）

| 变异 | 位置 | 结果 | 抓捕者 |
| --- | --- | --- | --- |
| M1 范围单位改成大小写敏感 `if unit != "bytes"` | `crates/model-client/src/fetch.rs:1397` | **KILLED** | `fetch::tests::the_content_range_parser_accepts_every_legal_shape`（`Bytes 5000-9999/10000` 一行 panic `refused: MalformedHeader`） |
| M2 去掉 multipart 嗅探 | `crates/model-client/src/fetch.rs:1367` | **KILLED** | `a_multipart_byteranges_answer_is_refused_instead_of_appended`（part 文件被追加而非按 `MultipartBody` 拒绝） |

pristine `crates/model-client/src/fetch.rs` 75,765 B / `sha256 1efc85bcc2c422e2…`，两轮后逐字节还原（`restored identical: True`）。证据在 `_mutations/`。

## 5. 门禁（安静树上，逐条）

```
cargo fmt --all -- --check                                   exit 0（无输出）
cargo clippy --workspace --all-targets --all-features -D warnings
                                                             exit 0（0 warning）
cargo test --workspace --all-targets --no-fail-fast          179 target / 3203 passed / 0 failed / 8 ignored
just verify                                                  exit 0
just test-replay                                             exit 0
just test-fault-injection                                    exit 0（windows=3/3）
just test-population                                         exit 0
just test-e2e                                                exit 0（freshness=ok, ready_in=0.44s）
```

`just verify` 内含 `setup-check`（`python 3.14.5` / `ruff 0.16.3`）、`check-generated`、`check-boundaries`、`check-assets`、`packages/contracts` 27 passed、`apps/studio` 403 passed / 29 files、Python 659 passed。

`test-e2e` 首跑 **exit 4**（`stale_by=37.3m`，`newest_input=crates/app-api/tests/views_industry.rs`）——门禁在做它该做的事。`test-e2e-rebuild` 随后 **exit 2**（`ambiguous-artifact`：`apps/studio/src-tauri/target/debug/studio-host.exe` 08:04 的旧件与 `.tmp/target-main/debug/studio-host.exe` 09:02 的新件同时存在）。删掉那份 08:04 的构建产物后 `test-e2e` PASS。

## 6. 偏差（六条，都请留意）

1. **`fate-hexagram` 的任务前提是错的，我认了。** 我在 `docs/11` 写「变卦与梅花易数未移植」，实际两者在 HEAD `9e70e31` 上已是提交过的实现（`crates/fate-engine/src/yijing/{change,meihua}.rs`）。单元因此从「移植」改成「用真跑旧引擎的方式独立验证既有移植」，结论是逐位一致、`src/` 零改动。`docs/11` 的那条已按更正记录处理。
2. **`梅花易数` 有一处有意分歧**：旧引擎在「无时刻」时静默退化为蓍草法（旧源码注释自认「权宜」），Rust 改成「seed → 两个数 → `cast_by_numbers`」。这是新增路径，未做等价断言。
3. **`guard-suspend` 新增了 `ProcessGuard::spawn_with_flags`（纯增量 API）。** 原因是实测到一个跨 crate 地雷：std 的 `CommandExt::creation_flags` 是 `self.flags = flags`（**覆盖不累加**，且无 getter），而 `crates/model-client/src/sidecar/handle.rs:437-442` 的 `hide_window()` 正是先 `creation_flags(CREATE_NO_WINDOW)` 再 `spawn`——将来把 sidecar 迁到 `guard.spawn(command)` 会**静默丢掉** `CREATE_NO_WINDOW`，每次启动弹控制台窗口。配了行为性测试：用 `CREATE_BREAKAWAY_FROM_JOB` 调用，内核以 `os error 5`（拒绝访问）在 `CreateProcessW` 阶段失败，证明调用方 flag 真的抵达了 creator。
4. **`--all-features` 的 clippy 对 `process-guard` 是空门禁。** 该 feature 组合会打开 `force-noop-backend`，`windows.rs` 根本不参与编译。该单元额外跑了真实 backend 的 clippy（exit 0）与四种 feature 组合的 test。**引用这个 crate 的 clippy 结论时必须说明这一点。**
5. **`training-growth` 把 `REPORT_SCHEMA_VERSION` 从 1 升到 2**，属契约级变更。我按「改契约要留痕」的做法修订了 `jobs/JOB-0012-training/contract.md` §5.1.1：v1 的键名、键序、含义全部不变，新键只插入与末尾追加，`schema_version` 变化提示的是「数字含义变严了」（4096/8192 本来就是 token 预算，用码点去比是拿错尺子），不是结构不兼容。仍然不是真实 tokenizer 计数——运行时零依赖，没有词表，估计公式写进报告的 `units.tokens_estimate`，键名也带 `_estimate`。
6. **`worldctl-nature` 的 `--nature` 是 `Layers` 选择而不是 `Parameters` 字段**：`tests/population/src/lib.rs:279` 与 `tests/population/tests/coverage.rs` 在写作用域外以完整结构体字面量构造 `Parameters`，加字段会直接打断第 4 道门禁。计时数据放在 `Report` 旁的新 `Measured`/`Timing` 里，因为 `tests/worldctl/tests/census.rs` 断言两次运行 `==`。

## 7. 能力判定为什么都不上调

- **CAP-024 / CAP-046 / CAP-068 / CAP-069**：本批给了它们**读模型**（`views::{stage,industry,military,exploration,politics}`），但没有宿主 IPC 命令、没有 UI 面板。能力仍「部分」。
- **CAP-011 / CAP-074**：本批证明「移植与旧引擎逐位一致」，但**没有证明卦表本身等于传世文王序典籍**（只抽查了 1/2/3/39/63/64 六卦），也没有第三方梅花权威向量。
- **CAP-044**：伪路网（`hops_between` 仍是 region 序号差的伪度量）没动，农村供给仍是真瓶颈（92% 的 tick 没有余粮，需求 2.6× 供给）。
- **CAP-079**：编辑落地了，删除仍无后端命令。
- **CAP-110**：报告单位诚实了，但 `export_growth_dataset` 仍把样本列表与整份 jsonl 留在内存里，2 GB 归档的**导出侧**没流式化。

## 8. 未验证 / 仍不覆盖

- `app-api` 的 `display_name` 六个分支里有四个（location / region / from / destination）只以 `None` 被走过——测试只插了有名字的 being 与 faction。
- 「部分裁剪」（日志非空且 `pruned_events > 0`）未覆盖；窗口截断只测了 24 天的氛围窗口，政治 12 年与锚点 1,200 天的窗口未测。
- `process-guard`：session 0 未验证；job 级内存/CPU/进程数限额未做；三层以上的更深进程树未测（继承语义覆盖任意深度是**推断**）。
- `model-http` 的 206 语义只对着假服务器与 `model_fetch_real.rs` 的本地 httptest 跑过，没有对真实 CDN 的不支持区间行为取证。
- `training-growth` 没有 2 GB 端到端（用 119.5 MB 实测 + 峰值平台化外推）；`report`/`eval-audit` 的整文件读取未改。
- 自然层成本是单 seed、单 archetype、1,000 tick、单机、默认 release profile；per-run 波动 ±5–10%，所以 1.63× 稳、9% 残差不稳。
- `census` 仍无 per-system 计时（`SystemRegistry` 不暴露插桩，加它要改 `crates/world-sim/**`）。

## 9. 结论

八个单元全部落地，整仓从 175 target / 3,138 passed 变成 **179 target / 3,203 passed**，六道门禁全 0，`SchemaVersion` 与两条金样都没动。

本批最值钱的不是新增的测试数，是三条被推翻或被钉住的事实：变卦与梅花易数**早就实现了**（我的盘点写错了）；自然层的 1.63× **不是每 tick 变贵**，是它让更多人活着；`std::process::CommandExt::creation_flags` **覆盖不累加**，所以「把 sidecar 迁到 `guard.spawn`」这一步会静默丢掉 `CREATE_NO_WINDOW`——这条不写下来，下一批一定会踩。
