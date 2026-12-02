# R69 验证：人口年龄结构与死因全账本只读投影

## 1. 结论

`passed`（只读诊断；不改 schema 38、快照格式、RNG、tick、任何系统调度或概率）。
`S6-E7a` / `S6-E7e` 仍 **D2**：本批只把 R66 的终点年龄结构与死因构成说清，不构成
D3 所需的“真实数据 + 校准记录 + 回放证据”。

## 2. 已实测

### 2.1 定向单测

```text
cargo test -p app-api state_view
```

结果：`state_view::demography` 3 条全过（年龄带边界、死因字节事件、缺失年龄不伪造），
同过滤下 `health` 3 条也全过；6 passed / 0 failed。日志 `targeted-state-view.txt`。

### 2.2 真实入口

`cargo build -p worldctl --release` **45.48 秒 exit 0**（`build-worldctl.txt`）。
`worldctl info` 在 `.tmp/r66` 的 16 个世界上输出 `demography`：

| 指标 | 读数 |
|---|---:|
| 世界 | 16 |
| 出生台账 | 8,292 |
| 存活 | 8,196 |
| 死亡 | 96 |
| 年龄缺失 | 0 |
| 死因未知 | 0 |
| Fate（7） | 94 |
| Disease（6） | 2 |

死亡年龄带：60–64 **1**、75–79 **16**、80–84 **76**、85+ **3**；其余 0。
95/96 死在 75+，说明 R66 的 CDR 11.070‰ 主要由老年命理收口贡献，不是疾病或
婴儿/孕产妇通道。逐世界与 18 个年龄带见 `summary.json` / `summary.md`。

### 2.3 全量

```text
cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- \
  --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1
```

结果：**207 段 / 4,153 passed / 0 failed / 9 ignored / 1 filtered**，`EXIT_CODE=0`（最终代码）。
日志 `test-all.txt`。第一次全量跑完后 `clippy` 抓到 `median` 的
`manual_is_multiple_of`，把 `ages.len() % 2 == 0` 改成 `ages.len().is_multiple_of(2)`
后整棵重跑；本结果是修复后的最终读数，不是旧树读数。

### 2.4 六臂

```text
just test-population
```

结果：**163.7 秒 exit 0**（最终代码；同日修复前的一次 222.8 秒也全过）。六条 `state_hash` 与 R68 逐位相同：
`e5729176…` / `ec4eaf57…` / `014663d3…` / `eb9f7123…` / `a606e5c0…` / `9abc1b6d…`；
alive/births/deaths 仍为 `746/0/254` 与 `988/0/12`，逐地点、粮食、运输未变。
本批不写状态、不改调度/RNG，这一结果符合预期。日志 `test-population.txt`。

## 3. 门禁

| 命令 | 结果 | 日志 |
|---|---|---|
| `cargo clippy --workspace --all-targets -- -D warnings` | 第一次因 `manual_is_multiple_of` 失败，改成 `is_multiple_of(2)` 后 **exit 0** | `clippy.txt` |
| `cargo fmt --all -- --check` | **exit 0** | `fmt-check.txt` |
| `git diff --check` | **exit 0**（仅 CRLF 提示） | `diff-check.txt` |
| `just check-generated` | **exit 0** | `check-generated.txt` |
| `just check-boundaries` | **exit 0**（violations=0） | `check-boundaries.txt` |
| `just check-repo-map` | **exit 0**（161 行与生成器一致） | `check-repo-map.txt` |
| `just check-assets` | **exit 0**（15 files / 117,280 bytes verified） | `check-assets.txt` |
| 144 格审计 | **16 PASS / 0 FAIL**；D1 63 / D2 36 / D3 1 / N/A 44 | `grid-audit.txt` |

### 3.1 clippy 的一次真实返工

第一次按旧写法 `cargo clippy --workspace --all-targets -D warnings` 调用时，本机
cargo/clippy 把 `-D` 当成了 `cargo check` 的参数，直接报 `unexpected argument '-D'`
（exit 1）；这是命令写法问题，不是代码通过。改用标准分隔符
`cargo clippy --workspace --all-targets -- -D warnings` 后，clippy 在
`crates/app-api/src/state_view/demography.rs:192` 抓到
`manual_is_multiple_of`（`ages.len() % 2 == 0`），exit 101。把该表达式改成
`ages.len().is_multiple_of(2)` 后重跑 clippy 才 exit 0；随后重跑全量、定向测试与
六臂，`test-all.txt` 末尾 `EXIT_CODE=0`。`clippy.txt` 保存的是最终通过版本，
首轮诊断文本记录在本节，不把“第一次就绿”写成事实。

## 4. 未验证 / 偏差 / 剩余风险

- **横截面不是人年**：`alive_count` / `dead_count` 是终点状态；`dead` 不是期间死亡
  人数，不能直接除以人年重算 CBR/CDR。R66 的人年与粗率仍以 `jobs/r66-e7a-multiseed/`
  为准。
- **死亡年龄是 `Life.age_days`**：死者不再老化，所以它是死亡时年龄；没有 `Life` 的
  人只进 `age_missing`，不按 0 岁处理。生产状态目前 `age_missing=0`。
- **死因关联**：按 `being.death_cause` 的 1 字节事件和 `subject` 关联；同一 subject
  若有多条，保留最后一条；坏 payload、未知码、无原因事件都进 `unknown_death_cause`，
  不猜。生产 16 个世界 `unknown_death_cause=0`。
- **未做真实生命表/分年龄生育率**：本批只读，不改默认命理死亡与 9‰ 出生锚点；
  E7a/E7e 的 D3 判定仍待用户裁定（是否接受 8 seed × 3 年 + 8 seed × 1 年矩阵，或
  必须 8 seed × 10 年两档）。
- **未做 Studio 面板**：只进 `worldctl info.demography`，不新增 `StateLayerKind` 层，
  不改 `packages/contracts` 生成物。

## 5. 回滚

删除 `crates/app-api/src/state_view/demography.rs`、`mod.rs` 的模块声明与
`tools/dev/worldctl/src/commands.rs` 的 `demography` 字段即可回到 R68 的可观测面；
不涉及状态迁移、快照兼容或数据恢复。
