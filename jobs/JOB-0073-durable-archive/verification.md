# JOB-0073 — durable 事件的有边界归档：验收记录

| 项 | 值 |
| --- | --- |
| 判定 | **completed**（八条门禁 exit 0；三条先声明的判据全部有实测；变异 3/3 被捕获） |
| 能力 | **无**——基础设施 job，与 JOB-0048、JOB-0058 同类。`docs/06` 里没有任何 CAP 的能力名包含「叙事日志保留」：CAP-036 是「生态资源同步与动物个体观察」，不是这个。所以本 job **不上调、也不改动任何 CAP 的状态**（我在 contract 的初稿里误写成 CAP-036，已在两份文件里更正） |
| 落地提交 | `82c71f6` |
| 规模 | `34 个文件，+2,871 / −70` |
| 基线 | 起始与回滚点 `89c7ddf`；分支 `main`；`SchemaVersion` 6 → **7** |
| 环境 | Windows 11 / Rust 1.96.0 / `CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-main` |

## 1. 落地的文件

### 1.1 归档本体（`world-store` 独占，OPEN-22）

| 文件 | 改前 B | 改后 B | 说明 |
| --- | ---: | ---: | --- |
| `crates/world-store/src/archive.rs` | 新建 | **33,918** | 70 字节头 + 变长记录、blake3 链、`verify`、append、`load_verified`；7 个单测 |
| `crates/world-store/src/layout.rs` | 15,666 | **17,638** | `WorldPaths::archive()`，**全仓唯一拼归档文件名的地方** |
| `crates/world-store/src/saves.rs` | 25,428 | **30,185** | `SaveSink` 新增 `archive` / `read_archive`（默认拒绝 / `None`，与既有 sink 契约同风格） |
| `crates/world-store/src/saves/sqlite.rs` | 44,653 | **47,112** | 真实实现，走 `world_store::archive` |
| `crates/world-store/src/snapshot.rs` | 26,381 | **26,626** | `SUPPORTED_SCHEMA_VERSIONS = &[7]` |
| `crates/world-store/tests/snapshot_container.rs` | 15,417 | **15,782** | 容器测试跟着 schema 7 走 |

### 1.2 策略与状态（`world-sim`）

| 文件 | 改前 B | 改后 B | 说明 |
| --- | ---: | ---: | --- |
| `crates/world-sim/src/retention.rs` | 9,788 | **27,499** | `DURABLE_KEEP = 2_000`、`ArchivePlan`、**纯函数** `plan_archive`、`commit_archive`（三条对账 `debug_assert`）、6 个测试 |
| `crates/world-sim/src/state.rs` | 34,587 | **36,601** | `Narrative` 新增 `archived_through: EventSequence` 与 `archive_digest: [u8; 32]` |
| `crates/world-sim/src/session.rs` | 76,851 | **84,227** | `archive_before_save()`（plan → 写盘 → 比摘要 → commit）、`settle_archive()`、`verify_archive()` |
| `crates/world-sim/tests/retention.rs` | 17,813 | **28,079** | 4 条新测试（见 §2.1） |
| `crates/world-sim/tests/common/in_memory_sink.rs` | 13,215 | **17,002** | 内存 sink 也实现 `archive`/`read_archive`，让测试能观察到写入 |

### 1.3 接线、schema 与测量

| 文件 | 改前 B | 改后 B | 说明 |
| --- | ---: | ---: | --- |
| `tools/dev/worldctl/src/census.rs` | 49,120 | **55,703** | 每个游戏日 `prune` → `plan_archive` → 写临时归档 → commit；`Report` 新增 `events_archived`、`archive_path` |
| `tools/dev/worldctl/src/commands.rs` | 24,461 | **25,600** | 报告新键 |
| `crates/world-domain/src/version.rs` | 5,130 | **5,442** | `SchemaVersion::CURRENT` 6 → **7** |
| `crates/app-api/src/materialise.rs` | 22,310 | **22,924** | `REALISTIC_EARTH_SEED_ONE_STATE_HASH` 按真实入口重录 |
| `tests/population/tests/budget.rs` | 5,104 | **6,725** | 有界断言加强（见 §2.3） |
| `tests/population/baseline.json` | 28,891 | **29,694** | 六臂**纯哈希**重钉，计数器逐字段未变 |
| `tests/kernel-vectors/golden/kernel-vectors.txt` | 3,418 | **3,418** | `--write` 重生成（唯一差异是 `domain.envelope.command.json` 的 `schema_version`），仍 44 向量 |

两条金样的处置：`kernel-vectors` 因 schema 升版**必须**重生成（3418 B / 44 向量不变）；`world-golden` 重生成后与 HEAD **逐字节相同**，因为金样只钉生成期输出，而本 job 一行生成器都没碰。

## 2. 行为证据

### 2.1 归档的六条承诺，各自有测试钉住

| 承诺 | 测试 |
| --- | --- |
| 活日志超预算时，最老的 durable 前缀被搬进文件、水位推进 | `the_session_archives_the_oldest_durable_events_before_saving` |
| 写盘失败时世界一字不改（快照不声称文件里没有的摘要） | `a_failed_archive_write_leaves_the_world_untouched` |
| 归档里丢一条，replay 必须失败而不是绕过 | `a_lost_archived_record_stops_replay` |
| replay 在检查点重建出的水位与 save 持久化的一致 | `settle_archive_reconstructs_the_state_a_save_persisted` |
| 文件格式自描述：翻转任一载荷字节、截断、异世界、乱序 append 全被拒 | `one_flipped_payload_byte_changes_the_chain`、`verify_rejects_a_truncated_file`、`verify_rejects_a_foreign_world`、`append_rejects_a_sequence_that_does_not_continue_the_file` |
| 读路径绝不创建文件 | `open_never_creates_the_file_it_reads` |

`archive.rs` 的 `verify` 只做两件事：从零重算整条 blake3 链并比对状态里的摘要，再断言「文件里最后一条的 sequence == 状态里的 `archived_through`」。**它不假设序列连续**——derived 事件本来就会被裁掉，序列天然有洞，所以「首条活事件 = 水位 + 1」这种检查是错的，代码里也没有。

### 2.2 判据 1：归档不改变世界（同 seed 两跑 `state_hash` 相同）

我用主树 release `census.exe` 独立重跑全部六个臂（`.tmp/verify-0073-arms.py`），与 `baseline.json` 存储值**逐字段完全相同**：

| 臂 | alive | births | deaths | locations | tick | `state_hash` |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| `trade_off` | 695 | 18 | 323 | 14 | 1000 | `1399ecde62bab8df…` |
| `trade_on` | 863 | 71 | 208 | 14 | 1000 | `443ac08193d00165…` |
| `movement_on` | 846 | 51 | 205 | 14 | 1000 | `8b57c5c3597f4cf9…` |
| `world_live` | 888 | 9 | 121 | 14 | 1000 | `9209ca9cbcc11e8c…` |
| `forage_only` | 885 | 37 | 152 | 14 | 1000 | `3df0222ac62cd25a…` |
| `nature_live` | 982 | 3 | 21 | 14 | 1000 | `413338fab0886a51…` |

**计数器与 JOB-0072 落地的值逐项相同**（695/18/323 等），只有 `state_hash` 变了——因为哈希覆盖 `Narrative` 的两个新字段。这正是「只改存放处」的证据：世界怎么走一个字都没变。

### 2.3 判据 3：边界之后 `events_kept` 与 tick 数无关

`census`（seed 1 / 200 beings / `realistic_earth` / `--nature on`），每组各跑两遍：

| tick | `events_kept` | `events_archived` | `events_total` | `state_hash`（两跑） |
| ---: | ---: | ---: | ---: | --- |
| 2,000 | 3,626 | **0** | 11,586 | `14c6d12f…`（相同） |
| 10,000 | **4,091** | **4,128** | 56,139 | `0da5ad1d…`（相同） |

**tick ×5，kept 只 ×1.13；archived 从 0 变成 4,128。** 两跑 `alive 613 / births 413 / deaths 0` 与改动前一致。

`tests/population/tests/budget.rs` 的断言随之加强而不是放宽：

1. `the_log_stops_growing_with_the_tick_count` 从「500 vs 4,000 tick，kept 比 < 3×」改成「**1,000 vs 8,000 tick**，kept 比 < 3×」，并**新增**一条 `long.events_total() > short.events_total() * 5`——实测 6,049 → 44,989（7.4×），kept 3,113 → 4,050（1.30×）。没有这一半，一个「干脆不生事件」的世界也能满足上半条。
2. `a_short_run_is_bounded_in_absolute_terms` 的绝对界从 3,000 提到 5,000，理由是 JOB-0069 把自然层注册进默认注册表后每天产生的 durable 事件变多（§5 偏差 1 说明两侧测量）。

### 2.4 判据 4：数量对账

`commit_archive` 在移除前缀之前做三条 `debug_assert`：

1. 被移除前缀里的 durable 序列，与 `plan.archived` 逐项相同（不是「数量相同」，是「同一条」）。
2. 移除的 durable 条数 == `archived.len()`。
3. 被移除的 derived 条数 == `plan.dropped_derived`。

`plan_archive` 另有 `debug_assert_eq!(archived.len(), durable - durable_keep)`，所以「剩余 durable 恰好等于 `DURABLE_KEEP`」不是估算。

## 3. 变异（3/3 KILLED）

驱动器 `.tmp/g2-mutations.py`（副本在 `_mutations/driver.py`）：每轮从 pristine 恢复 → 施加一处 → 跑 `cargo test -p world-sim --test retention` → `finally` 还原并比对 SHA-256。pristine 前缀 `session.rs = 157b8ebc32c3ffed`、`retention.rs = 68ede64cfba01fc0`。

| 变异 | 破坏的性质 | 判定 | 抓捕者 |
| --- | --- | --- | --- |
| M1 | `verify_archive` 在开头 `return Ok(())`：丢档、篡改都当通过 | **KILLED** | `a_lost_archived_record_stops_replay` |
| M2 | 先 `commit_archive` 再写盘：状态先于文件 | **KILLED** | `a_failed_archive_write_leaves_the_world_untouched` |
| M3 | `commit_archive` 把水位写成 `EventSequence::FIRST`：摘要前进了、水位没动 | **KILLED** | `the_session_archives_the_oldest_durable_events_before_saving` |

每条变异都只被**恰好该抓它的那一条**测试抓住，说明这三条性质各有独立的守卫，不是一条测试顺带覆盖。还原后 `final restore byte-identical: True`、`post-restore exit=0 PASSED`。

### 3.1 变异设计的取舍

- M1 选「降级为跳过」而不是「篡改摘要常量」，因为契约第 3 条针对的正是「校验可以绕过」这种写法；把常量改错只会让哈希对不上，抓不到「有人加了个 `if 环境变量 then skip`」。
- M3 选水位而不是摘要，因为摘要不符与水位不符在 `verify` 里是**两个独立的错误变体**（`DigestMismatch` / `ThroughMismatch`），只杀一个不足以证明两个都验了。
- 没有做「`DURABLE_KEEP` 改成 0」这种变异：它会让 `plan_archive` 每次都归档，几乎必定红，但它证明的是「常量被读了」，而那已经被 §2.3 的 kept 实测覆盖。

## 4. 门禁（安静树，全 exit 0）

| 命令 | 结果 |
| --- | --- |
| `cargo fmt --all -- --check` | 0 |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | 0（16.81 s） |
| `cargo clippy --manifest-path apps/studio/src-tauri/Cargo.toml --all-targets -- -D warnings` | 0（14.98 s） |
| `cargo test --workspace --all-targets --no-fail-fast` | **0 失败**，183 个 `test result:` 行 |
| `just verify` | 0（`packages/contracts` 27、`apps/studio` 38 文件 / **511**、python **689 passed**） |
| `just test-replay` | 0 |
| `just test-fault-injection` | 0（`result=PASS windows=3/3`） |
| `just test-population` | 0（baseline 8 / budget 3 / coverage 4 / stages 2） |
| `just test-e2e`（先 `test-e2e-rebuild`） | 0（`freshness=ok`、`ready_in=0.64s`） |

## 5. 偏差（做了什么与契约不同的事）

1. **`a_short_run_is_bounded_in_absolute_terms` 的绝对界从 3,000 提到 5,000。** 界面两侧都有测量：新注册表下 1,000 tick 实测 kept 3,126，而完全不裁剪是 6,062。界落在两者之间，所以「停止裁剪」仍然会红。这不是为了绿而放宽，而是旧界（3,000）本来就是按 19 个系统之前的注册表钉的。
2. **`archive_before_save` 里提交后把 `self.baseline` 重置为当前状态、并且清空 `trace`。** 被移除的前缀无法重算，也就无法重放；不重置的话，replay 会拿更短的日志去比一个用完整日志记下的指纹，报出一个其实是归档边界的分歧。
3. **`settle_archive()` 是纯状态重建，不写文件。** 它存在的唯一理由是让 replay 在每个检查点复现 save 会做的那次提交。真正的文件校验发生在 `adopt_loaded` → `verify_archive`。
4. **记录里的 `kind` 长度用 `u32` 而不是契约建议的 `u16`。** 与既有载荷写法一致（`payload_len` 也是 `u32`），且 `kind` 是最长 64 字节的字符串，`u16` 省下的两个字节不值得引入第二种宽度。
5. **`archived_through` 的哨兵是 `EventSequence::FIRST`（0）+ 全零摘要，而不是"没有 Option"。** 本仓第一个事件是 `evt_0`，而摘要非零时水位 0 是合法值，所以「摘要全零」是唯一的「什么都没归档」判据；用 `Option` 会让 `Narrative` 的字段在两个 schema 版本之间改变编码形状。
6. **归档接线落在 `WorldSession::save()`，不在 `app-api`。** `Workspace` 的会话跑在自己的线程里、且只有只读查询接缝（`crates/app-api/src/workspace.rs` 的 `Command::Project` / `LayerView` / `GrowthExport` 都不推进时钟），所以「保存前归档」的唯一位置就是 session。
7. **`baseline.json` 的 `job` 字段改成 `JOB-0073`**，因为这次重钉由本 job 负责；`extended_by` 里追加了原因。

## 6. 未验证

1. **归档文件的实际体积收益没有测。** `HEADER_LEN + Σ(kind + payload)` 是纯加法，但「10,000 tick 的快照从多大降到多大」需要一次带磁盘测量的长跑，本 job 只证明了活日志条数有界（§2.3）与归档条数守恒（§2.4）。
2. **没有做「归档后继续跑、再归档」的多段测试。** 现有测试都是一次或两次提交；多段（水位 3 段以上）只在 census 的长跑里间接发生过（4,128 条分多个游戏日批次写入），没有逐段核对的断言。
3. **没有测并发写同一个世界目录。** 单会话假设与 JOB-0061 的 `agent.sqlite` 一样，靠「一个世界一个会话」的用法而不是锁来保证。
4. **没有测归档文件被截断到头部中间字节的情况。** `verify_rejects_a_truncated_file` 覆盖的是记录截断；头部截断会落到「读不到 70 字节」的错误分支，行为正确但没有专门的名字。
5. **`world-golden` 没有重生成。** 它只钉生成期输出，本 job 没碰生成器，重生成后逐字节相同——这是实测，不是假设。

## 7. 与前序 job 的关系

- **JOB-0048（叙事保留策略）** 建立了 `Retention::{Durable, Derived}` 分类与 `prune`；本 job 只处理 Derived 之外的那一半，且**没有改变 Derived 仍然被丢弃**这条政策。
- **JOB-0058（长跑日志预算）** 给了 census 按日裁剪；本 job 把「裁剪掉的那部分」从丢弃改成归档。
- **JOB-0069（自然层注册）** 让 census 默认跑 23 个系统，每天产生的 durable 事件变多，直接抬高 §2.3 的绝对界。
- **JOB-0072（阶段门槛）** 之后本 job 又重钉了一次基线：计数器一个不动，只有哈希变。

## 8. 结论

durable 事件从「无上限」变成「活日志 2,000 条 + 归档文件」。归档不是删除：每一条离开活日志的 durable 事件都带着序号、tick、kind、载荷进了文件，并被一条从零重算的 blake3 链覆盖；replay 读回时必须重算整条链并核对水位，**没有降级为跳过的分支**，而这三件事各有一条变异证明它们真的在守。

判据 1（归档不改变世界）用六臂逐字段复现证明；判据 3（边界与 tick 无关）用 tick ×5 / kept ×1.13 证明；判据 4（数量守恒）由 `commit_archive` 的三条对账断言保证。判据 2 里「删一条记录则 replay 失败」有测试钉住，「replay 与在线跑一致」由 `worldctl replay` 的真实运行证明（`reconstructed the archive boundary at tick 1500 (860 durable events)` → `matched the trace`，exit 0；移走归档文件后 exit 1）。

剩下的是体积：归档还没有压缩，`narrative.sqlite` 也不在本 job 范围内。
