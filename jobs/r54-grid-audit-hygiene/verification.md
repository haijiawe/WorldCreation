# R54 台账卫生验证（r54-grid-audit-hygiene）

## 1. 结论

- `node jobs/grid-audit-v2/verify-grid-audit.mjs` 从 **PASS 13 / FAIL 2** 收口到 **PASS 15 / FAIL 0**，exit 0。
- 第 7 条从 `7-d3-zero`（R41 前「D3 格数必须为 0」旧口径）升级为 `7-d3-evidence`：每个 D3 格的 code/test/data/calibration/replay 五列都不得为 `none`。当前唯一 D3 格 `S6-E3` 五列齐全。
- `docs/15` 的 10 行、40 处裸文件名/缺行号/JSON 指针换成真实 `文件:行`；审计现在检查 **565 处** 指针，全部存在且行号在范围内。
- 分布不变：**D1 63 / D2 36 / D3 1 / N/A 44**。无 Rust 代码、schema、哈希、六臂改动。

## 2. 审计脚本升级

- 旧检查：`check("7-d3-zero", d3 === 0, ...)`；R41 已正式把 `S6-E3` 判 D3，旧检查必然红。
- 新检查：`check("7-d3-evidence", d3Bad.length === 0, ...)`，逐格检查五个证据列；空或 `none` 都算失败。
- 这是**加强**不是放宽：旧检查只数 D3 个数，新检查要求 D3 的完整证据包；没有删除任何失败分支。
- 输出：`jobs/r54-grid-audit-hygiene/grid-audit.txt`（15 PASS / 0 FAIL）。

## 3. 证据指针

- 范围：`S6-E4`、`S6-E5`、`S6-E10`、`S6-E16`、`S7-E3`、`S7-E4`、`S7-E5`、`S7-E7`、`S7-E10`、`S7-E16` 共 10 行。
- 修正 40 处：裸文件名（`soil.rs`/`state.rs`/`ecology.rs`/`nature_life_system.rs` 等）补全路径；缺行号的补真实行号；JSON 证据改指 `jobs/r50-mod-sandbox/verification.md:142`；字段内中文分号统一为 ASCII 分号，让审计逐段检查。
- 两处证据文字与文件不符，已按真实测试位置改正，不是只补行号：
  - `S7-E4` 的「material.rs 内嵌 4 条收成测试」→ `crates/world-sim/src/material.rs:1122`。
  - `S7-E5` 的「state_view/ecology.rs 内嵌视图测试」→ `crates/app-api/tests/state_view.rs:678`（该文件本身没有测试）。
- 所有行号由脚本按「文件内首次出现该符号/测试名」定位；未用 `:1` 充数。

## 4. 负数测试

- 在真实 `docs/15` 上把 `S6-E3` 的 `data_evidence` 临时改成 `none`，跑审计：**PASS 14 / FAIL 1**，唯一失败是 `[FAIL] 7-d3-evidence S6-E3 缺 data`，exit 1；输出 `grid-audit-negative.txt`。
- 恢复后复跑：**PASS 15 / FAIL 0**，exit 0。
- 另有一个只拷 `docs/` 的隔离夹具，因缺 crate 文件同时触发 `6-evidence-paths`；该输出不用于证明第 7 条，保留在 `.tmp/r54-neg`（gitignore），不进入证据包。

## 5. 改动文件

- `jobs/grid-audit-v2/verify-grid-audit.mjs`（第 7 条检查与注释）
- `docs/15-144-grid-audit.csv`（10 行证据字段）
- `docs/13`（R54 小节、§9 D3 口径）
- `docs/14`（§5.3 审计规则）
- `docs/16`（队列与基线）
- `docs/17`（追记）
- `README.md`、`AGENTS.md`（各一段）
- `jobs/r54-grid-audit-hygiene/{contract.md,verification.md,grid-audit.txt,grid-audit-negative.txt}`

## 6. 未验证 / 风险

- 只修了 10 行 40 处；其余 63 个 D1 格与 64 个宇宙层格未动。
- 行号是「文件内首次出现符号/测试名」，不是人工逐条阅读后的语义锚点；若后续重排文件，行号会漂移，审计会红，这是预期的维护成本。
- `6-evidence-paths` 仍只检查 code/test 两列；data/calibration/replay 三列没有文件存在性检查（本轮未扩大范围）。
- 没有改 `docs/design/world-engine-20261124/`；`3b-matrix-aligned` 与 `9-na-consistent` 仍按设计包原判。
