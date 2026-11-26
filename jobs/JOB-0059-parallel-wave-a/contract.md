# JOB-0059 并行波 A — 八个互不重叠的单元

- 状态：completed（施工完成；能力判定见各单元）
- 起始提交：`0bb6d60`（"Give every registered capability a status row, and correct my own tally"）
- 回滚点：`0bb6d60`（本批全部改动可整体丢弃，没有 `WorldState` 布局变更、没有 `SchemaVersion` 变更）
- 依据：`docs/11-open-work.md` §4「可派发单元」的波 1；用户 m16808「这些记一下，等一下让子代理推进」

## 为什么是这八个

`docs/11` 把未做项分成七类。本批挑的是**写作用域互不重叠、且不共享同一个正在施工的底层 crate** 的八个。上一批（JOB-0055）的教训是：写作用域不重叠并不等于能并行，`model-client` 与 `app-api` 都 path 依赖 `process-guard`，而 `guard-suspend` 正在那里改挂起标志，于是另外两个单元的门禁编不过。本批因此把 `process-guard` 单独列为一个单元，并预先知会两个依赖它的单元「若在 `crates/process-guard/**` 看到错误，那不是你的、不许改、写完就停」。

## 单元与写作用域

| 单元 | 写作用域（严格） | 交付 |
| --- | --- | --- |
| `appapi-views` | `crates/app-api/src/views/**`、`crates/app-api/tests/views_*.rs`、`src/lib.rs` 一行 | 政治/军事/探索/舞台/工业五层事实折叠成只读视图 |
| `fate-hexagram` | `crates/fate-engine/tests/**` | 用**执行旧 TS 引擎**的方式独立验证变卦与梅花易数 |
| `guard-suspend` | `crates/process-guard/**` | `CREATE_SUSPENDED` + `AssignProcessToJobObject` + `ResumeThread`，关掉 spawn→assign 窗口 |
| `training-growth` | `services/training/**` | `growth-verify` 流式化 + 报告长度单位诚实化 |
| `model-http` | `crates/model-client/**` | chunked 无长度、`bytes */total`、multipart 拒绝、206 total 不符 |
| `cards-edit` | `apps/studio/src/cards/**` | 角色卡「编辑=生成新卡」与删除（无后端命令则诚实禁用） |
| `worldctl-nature` | `tools/dev/worldctl/**` | `census` 增加默认关闭的 `--nature on` 臂并测自然层成本 |
| `jobs-verdicts` | `jobs/**/verification.md` | 59 份记录补结构化判定行 |

## 不可违反的不变量

1. **默认行为不得改变。** `census` 不带 `--nature` 时五臂的 `state_hash` 必须与 `tests/population/baseline.json` 逐位相同；`report` 的 v1 键名、键序、含义不变（新键只插入与末尾追加）。
2. **没有 `WorldState` 布局变更。** `SchemaVersion` 仍 5，`tests/kernel-vectors`（3,418 B / 44 向量）与 `tests/world-golden`（234 向量 / 33 世界）不重生成。
3. **判定行只转录记录自己的措辞。** 不许把「部分」升级成「completed」，也不许把没有结论的记录写成有结论。
4. **只读视图不写。** `app-api` 的五个视图是 `narrative.events` 的纯折叠：无 IO、无 SQLite、无写入。
5. **窗口关闭必须是行为性证据。** 读 `creation_flags` 只证明参数被传下去，不证明子进程没跑；判据是「比它自己更早的那个窗口」不再可观测。
6. **诚实缺口优于假能力。** 没有 `delete_character_card` 命令就不许有能点的删除按钮；没有 tokenizer 就把估计写进键名与 `units` 块，不当测量值呈现。
7. **每个单元在自己的私有 target 目录里跑，用完即删**；不许跑 `just verify` 或任何整仓门禁（会与别的单元撞）；不许 `git commit`。

## 不属于本 job

- 把五个视图接到宿主 IPC 与 UI（JOB-0060）。
- 把 `model-client` 的 sidecar 迁到 `spawn_with_flags`（需要保留 `CREATE_NO_WINDOW`，见 `jobs/JOB-0059-parallel-wave-a/verification.md` §6）。
- `import_world_card` 的宿主注册（Rust 侧已实现但未进 handler 列表）。
- 伪路网（CAP-044 结构性缺口，需 `SchemaVersion` 5→6）。
- `Narrative::events` 的 durable 事件上限。

## 验收命令

单元内（各自私有 target）：

```
cargo fmt -p <crate> -- --check
cargo clippy -p <crate> --all-targets --all-features -- -D warnings
cargo test  -p <crate> --all-targets
```

前端：`cd apps/studio; npx tsc --noEmit; npx vitest run`
训练侧：`just lint-python; just test-python`
全仓（仅主理人、安静树上）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo test --workspace --all-targets`，然后 `just verify`、`just test-replay`、`just test-fault-injection`、`just test-population`、`just test-e2e`（必要时先 `just test-e2e-rebuild`）。
