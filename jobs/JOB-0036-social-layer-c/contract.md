# JOB-0036 契约：社会层第三批（宗教 / 习俗语言 / 体育英雄）

> 状态：**completed（判定 partial）** 2026-11-18。开工前为冻结契约，收口后本节即为验收前提。
> 执行单元：`u-social-c` 起手，因运行时截断未交收；**主理人接手补齐**（修 5 处编译错误、
> 3 处 clippy、补 1 条把上界钉在查询处的测试、跑 6 条变异、写本文件与全部 docs 同步）。

## 1. 范围

| CAP | 能力 | 最小可验收 | 本批次判定 |
|---|---|---|---|
| CAP-061 | 宗教、教派、神化、Dharma 终结 | 教派冲突不重复、信仰状态可追溯 | partial |
| CAP-063 | 语言、文字、习俗、禁忌 | 区域/族群映射完整、违反事件有界 | partial |
| CAP-064 | 体育竞赛、英雄、传奇 | 赛果确定、英雄状态与死亡一致 | partial |

`docs/06-feature-matrix.md` 的注册表把这三条登记在 JOB-0008（社会层第一批）名下，而 0008 只做了派系与
文明阶段；本批次是它们的**第一个实现切片**，因此判定只能是「部分」。

## 2. 只许动这些路径

- `crates/world-sim/src/religion.rs`（新增，事实层与规则）
- `crates/world-sim/src/customs.rs`（新增，含语言与禁忌）
- `crates/world-sim/src/sports.rs`（新增，竞赛/英雄/传奇）
- `crates/world-sim/src/systems/religion_system.rs`（新增，id 25）
- `crates/world-sim/src/systems/customs_system.rs`（新增，id 26）
- `crates/world-sim/src/systems/sports_system.rs`（新增，id 27）
- `crates/world-sim/src/lib.rs`、`crates/world-sim/src/systems/mod.rs`（只加模块声明与注册）
- `crates/world-sim/tests/{religion,customs,sports}.rs`（新增）
- `crates/world-sim/tests/registry_validation.rs`（只改系统数与冲突集字面量）
- `jobs/JOB-0036-social-layer-c/**`

**禁止**：`docs/**`（由主理人同步）、`crates/world-domain/**`、`crates/world-store/**`、
`crates/app-api/**`、`apps/**`、`assets/**`。

## 3. 不可违反的不变量

1. **不升 `SchemaVersion`**（收口时仍为 5）。三条能力的全部状态都必须落在 `Narrative` 事实日志里，
   不许给 `WorldState` 加字段：加字段等于重生成 44 条 kernel 向量 + 234 条 world-golden，
   并让「同 seed 两跑相等」的全部历史哈希一起变。范本是 JOB-0026 的 `law_system`、`information_system`
   与 JOB-0032 的 `culture_system`：`writes` 只有 `StateLens::Narrative`。
2. **确定性红线**：不许 `Instant::now` / `SystemTime` / `thread_rng` / `rand` / 睡眠。
   一切随机取自 `cx.rng.stream(subject, Purpose)`，一切时间取自世界时钟。
3. **`io_free` 不得破**：`world-sim` 声明 `io_free: true`，不许出现 `std::fs`、`File`、`read_dir`。
   **临时 dump 脚本不许进仓库**（上一批曾留下 `tests/zzz_dump_conflicts.rs` 被 boundary 抓成红线）。
4. **事实有界**：每个事实 kind 的载荷长度必须固定且校验完整（要么整条接受，要么拒绝，不许截断）；
   任何「每人每单位时间至多一条」的上界必须在**查询处**生效，不能只靠写入端自觉。
5. **顺序确定**：候选集一律按 `EntityId` / id 升序；同一状态两次跑必须产出同一条日志。
6. **注册表自洽**：`ALL_META.len() == registry.len()`，`parallel_conflicts` 字面量由临时 dump 生成，
   **不许手改数字**。系统 id 从 25 起，stage 一律 `Stage::ResolveDomains`，`parallel_safe: false`。

## 4. 验收命令（收口时必须全绿）

```powershell
cargo test -p world-sim --all-targets --no-fail-fast
cargo fmt -p world-sim -- --check
cargo clippy -p world-sim --all-targets --all-features -- -D warnings
cargo run -q -p kernel-vectors -- --check
cargo run -q -p world-golden -- --check
cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json
```

## 5. 回滚点

`d6e5321`（本批次之前最后一次提交）。全部改动都在工作区，`git checkout` 即回到已知绿。
