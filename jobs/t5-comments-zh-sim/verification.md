# T5 英文注释转中文（world-sim 八个事实层模块）验证记录

| 项 | 值 |
| --- | --- |
| 判定 | **完成**（8 个目标文件已全量中文化，门禁全绿） |
| 对应 contract | `jobs/t5-comments-zh-sim/contract.md` |
| 收口日期 | 2026-11-27 |

## 1. 结果

`crates/world-sim/src/` 下 8 个模块的纯英文注释全部译为中文，代码行为零变化。截图给出的进度条指向的 8 个文件（session / state / religion / culture / cognition / life / underworld / sports）全部收口。

合计：**8 个文件、1976 增 / 1976 删**，增删完全对称，说明改动是逐行替换而非增删代码。

## 2. 变更清单

| 路径 | 增/删行 | 说明 |
| --- | --- | --- |
| `crates/world-sim/src/session.rs` | 414 / 414 | 会话状态机文档与测试注释 |
| `crates/world-sim/src/state.rs` | 7 / 7 | 剩余 4 段 schema 测试注释 |
| `crates/world-sim/src/religion.rs` | 281 / 281 | 宗教事实层全文 |
| `crates/world-sim/src/culture.rs` | 261 / 261 | 文化事实层全文 |
| `crates/world-sim/src/cognition.rs` | 265 / 265 | 认知/离线意图层全文 |
| `crates/world-sim/src/life.rs` | 261 / 261 | 生命周期事实层全文 |
| `crates/world-sim/src/underworld.rs` | 241 / 241 | 地下世界事实层全文 |
| `crates/world-sim/src/sports.rs` | 246 / 246 | 竞技/英雄/传说层全文 |
| `jobs/t5-comments-zh-sim/contract.md` | 新增 | 本批契约 |
| `jobs/t5-comments-zh-sim/verification.md` | 新增 | 本记录 |

## 3. 实测证据

| 命令/入口 | 退出码 | 关键输出 | 环境 |
| --- | --- | --- | --- |
| 改前 `cargo check -p world-sim --all-targets` | 0 | Finished dev profile | `TMP/TEMP=LOCALAPPDATA\wc-test-temp`，`CARGO_TARGET_DIR=.tmp/t5-target` |
| 改前 `cargo test -p world-sim --lib` | 0 | 857 passed / 0 failed | 同上 |
| 改后 `cargo test -p world-sim` | 0 | lib 857 + 集成 10/10/2/4/3 + doctest 2，全部 0 failed | 同上 |
| 改后 `cargo test -p world-sim --doc` | 0 | 2 passed / 0 failed | 同上 |
| 改后 `cargo clippy -p world-sim --all-targets -- -D warnings` | 0 | Finished，无警告 | 同上 |
| 改后 `cargo fmt --all --check` | 0 | 无 diff | 同上 |
| `.tmp/t5-tools/check-diff.ps1` | 0 | `NON_COMMENT_DIFF_LINES=0` | 对 8 个文件、1976 组增删行逐条判定 |
| `git diff --numstat` | 0 | 8 个文件全部 `n / n` 对称 | 证明无增删行 |

### 3.1 逐文件残留（口径：行首 `//`/`///`/`//!` 且不含中文字符）

残留全部是**非散文**：符号引用、`//! \`\`\`text` 图块、doctest 示例代码、复杂度记号、配置键名。

| 文件 | 已翻译行 | 残留行 | 残留性质 |
| --- | --- | --- | --- |
| `session.rs` | 414 | 7 |
| `state.rs` | 7 | 8 |
| `religion.rs` | 281 | 1 |
| `culture.rs` | 261 | 6 |
| `cognition.rs` | 265 | 5 |
| `life.rs` | 261 | 2 |
| `underworld.rs` | 241 | 5 |
| `sports.rs` | 241 | 1 |

## 4. 行为覆盖

| 项 | 结果 | 证据 |
| --- | --- | --- |
| 编译 | 通过 | `cargo check -p world-sim --all-targets` exit 0 |
| 单元测试 | 通过 | 857 passed / 0 failed |
| 集成测试 | 通过 | 10 + 10 + 2 + 4 + 3 passed，0 failed |
| doctest | 通过 | 2 passed / 0 failed（`culture`、`underworld` 的文档示例） |
| clippy（`-D warnings`） | 通过 | exit 0 |
| 格式 | 通过 | `cargo fmt --all --check` exit 0 |
| Diff 只含注释 | 通过 | `NON_COMMENT_DIFF_LINES=0` |

## 5. 确定性和恢复

- 回滚点：`git checkout -- crates/world-sim/src/{session,state,religion,culture,cognition,life,underworld,sports}.rs`
- 映射留档：`.tmp/t5-maps/` 下的 JSON 记录每条「原行号 → 中文替换行」，可按行号回放核对
- Golden / hash / 回放：未涉及（注释不承载语义，快照格式与 `SchemaVersion` 25 未动）

## 6. 偏差

1. **翻译过程中一度把 14 处英文注释的多行合并成了更少的行**（session.rs 净减 14 行）。发现后已全部按原文行数拆回，最终 numstat 完全对称（414/414）。这是本批唯一的返工。
2. **并行子代理多次被上游终止**。从 DSH 会话日志确认：失败会话的 `turn/end` 为 `{"kind":"error","error":{"message":"terminated","code":"UNKNOWN"}}`，且最后一步 `assistant/attempt` 只有 `block-start → reasoning-chunks → finish(error)`，没有任何 text 块——模型在产出第一个 token 前就被掐断。并发 6 个 / 4 个时必现，单开则正常。工作是靠「先写映射 JSON 再套用」扛过来的：子代理崩了，已产出的映射仍可复用。
3. 残留的 5–8 行英文均为符号引用、示例代码或复杂度记号，按 contract 非目标保留。

## 7. 剩余风险

- 中文注释的技术含义由人工/子代理翻译给出，未做逐句语义复核；风险限于表述，不影响可执行语义（diff 无代码行）。
- 未运行 `just verify` 全量门禁（会与其他批次抢编译锁）；本批只声明 `world-sim` 范围内的检查结果。

## 8. 第二轮：英文残留清查（2026-11-27 追加）

提交 `e2cadad` 之后又按用户要求做了一次全量英文清查，按「注释行、剔除反引号内容与 \`\`\` 代码块」的口径重新统计，并按仓库既有译法分三类处理。

### 8.1 清查口径与结论

| 分类 | 数量 | 处理 |
| --- | --- | --- |
| 整句英文散文 | 2（`state.rs` 两处 `Added in [STATE_SCHEMA_VERSION] ...`）| 全部译为中文 |
| 中文句里夹可译普通名词 | 50 余处（`flush`/`baseline`/`bug`/`pending`/`running`/`manifest`/`noop`/`newtype`/`lens`/`subject`/`mutation`/`applier`/`crowd`/`kind`/`map`/`multiplier`/`actor`/`envelope`/`re-export`/`location`/`panic`/`diff`/`verification`）| 译为中文，括号内保留原词作对照 |
| 无中文的非空注释行 | 24 | 全部是符号引用、表格分隔线、气候代码表、文件路径列举，不需要翻译 |

### 8.2 刻意保留英文的部分

以下术语**不译**，理由是仓库既有风格与一致性：

- `proposal`、`sink`、`payload`、`generation`、`retention`、`intents`、`lens`、`store`：`AGENTS.md` §3.2 与已提交的 `crates/app-api/src/narrative.rs` 就是这么中英混排的，单方面改成中文会与全仓不一致。
- `being`、`tick`、`schema`、`world`、`crate`、`postcard`：`AGENTS.md` §1 的名词表与跨 crate 契约术语。
- `JOB-*`、`CAP-*`、`OPEN-*`：编号。
- 类型名、字段名、crate 名、错误码、枚举变体、`STATE_SCHEMA_VERSION` 等标识符。

### 8.3 第二轮实测

| 命令 | 退出码 | 结果 |
| --- | --- | --- |
| `git diff --numstat`（第二轮 6 个文件） | 0 | 82 增 / 82 删，逐文件对称 |
| `.tmp/t5-tools/check-diff.ps1` | 0 | `NON_COMMENT_DIFF_LINES=0` |
| `cargo fmt --all --check` | 0 | 无 diff |
| `cargo test -p world-sim` | 0 | 全部 0 failed |
| `cargo clippy -p world-sim --all-targets -- -D warnings` | 0 | 无警告 |

### 8.4 残留英文词频（终态）

中文行里出现的英文统计：`being` 227、`tick` 210、`JOB-` 45、`code` 45、`proposal` 25、`CAP-` 15、`postcard` 11、`schema` 9，其余均为个位数，且绝大多数属于 8.2 的保留清单。
