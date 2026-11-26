# JOB-0002-deterministic-kernel 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | **completed** |

## 1. 结果

- 状态：completed
- 完成时间：2026-11-16
- 对应 contract：`jobs/JOB-0002-deterministic-kernel/contract.md`
- 结论：确定性内核已落地并可执行地自证——7 路并行（K1 domain / K2 rng / K3 math / K4 store / K5 wire / K6 tooling / K7 packaging）产出 `world-domain`、`world-rng`、`world-math`、`world-store` 四个可运行 crate 与两个开发工具，`tests/kernel-vectors` 用 44 条跨 crate 金样把它们钉在一起。三处实现被有意改坏后断言确实变红（RNG 轮数、RNG 键 purpose、向量金样），因此「同输入 → 同字节 → 同 hash」不是文档声明而是可复现结果。**跨平台（Linux）一致性未取证**：本机无 WSL 发行版、无 Docker、仓库无 remote，故 D1 的「Windows/Linux 同 hash」仍属推断。**本节数字已按 g5 对抗审计结论更正**：原写「41 条」实为 44 条（格式不一致导致 3 行被静默丢弃）、原写「338 passed」不可复现（见 §10）。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/world-domain/**` | 新增 `macros/error/id/time/version/units/stage/envelope` 模块 + `tests/envelope_contract.rs` | K1：ID、tick/revision、单位、stage 词汇、三类信封 |
| `crates/world-rng/**` | 新 crate：`philox`、`threefry`、`key`（类型态 builder）、`draws`、`purpose`、`sample`、`error` + KAT/确定性/采样三组集成测试 | K2：计数器 RNG 与键派生，Philox4x32-10 冻结 |
| `crates/world-math/**` | 新 crate：`transcendental`（libm 包装）、`fixed`（Q20 量化）、`int`（i128 中间运算） + 66 条 frozen 向量 | K3：`docs/10` §6 指定的确定性数学边界 |
| `crates/world-store/**` | 新 crate：`header`、`codec`、`bits`、`snapshot`、`synthetic` + `benches/snapshot_bench.rs` | K4：55 字节头 + postcard 快照容器与内容 hash |
| `crates/app-api/src/error.rs` | 新增 `STALE_REVISION`、`SNAPSHOT_VERSION_UNSUPPORTED`、`PROJECTION_PAYLOAD_TOO_LARGE` 与 `is_retryable()` | K5：`docs/01` §9 / `docs/10` §5 要求的 wire 错误码 |
| `tools/dev/contracts-gen/src/main.rs` | +13/−3：`wire_values!` 穷尽 match 扩到 10 码 | K5 连带：不改会直接 `error[E0004]` |
| `packages/contracts/src/generated/bindings.ts` | 由 `just generate` 重生成（非手改） | 契约生成物跟随错误码扩展 |
| `packages/contracts/src/contract.test.ts` | `FROZEN_ERROR_CODES` 扩到 10 条 | 冻结码表回归 |
| `tools/dev/new-system/**` | 新工具：`cli`、`paths`、`modfile`、`render`、`diff`、`stage`、`error` + 78 测试 | K6：system 骨架脚手架（`docs/03` §7 工具项） |
| `crates/world-domain/src/id.rs` | `EntityKind` 8 → 11 变体（追加 `Region=8`、`Location=9`、`CreatureSpecies=10`）；修正「top three bits」注释为「top eight bits」 | 主理人：`docs/05` §2.1 需要这三类，追加不破坏既有 id |
| `tests/kernel-vectors/**` | 新 workspace 成员：`render()` 生成 44 条向量 + `golden/kernel-vectors.txt` + `--check/--write` CLI + 4 条 shape/编码测试 | 主理人：跨 crate 确定性基线（`docs/01` §9.1）；行格式与计数由 r1-vectors 修正 |
| `justfile` | 新增 `kernel-vectors`、`kernel-vectors-update`、`new-system` recipe；`verify` 插入 `kernel-vectors` | 让基线进入门禁 |
| `docs/dependency-rules.json` | modules 15 → 18（`world-rng`、`world-math`、`kernel-vectors`）；`world-gen/sim/ai/store/app-api` 允许依赖相应扩展；`world-domain/world-ai/fate-engine` 禁 `rayon` | 新 crate 必须在规则表内，否则检查器报未声明 |
| `Cargo.toml` / `Cargo.lock` | members +5；workspace deps 增 `blake3 = "1.8"`、`libm = "=0.2.16"` | 精确钉版（K3/K4 实测结论） |
| `docs/02`、`docs/04`、`docs/05`、`docs/09`、`docs/10`、`docs/01`、`docs/03`、`README.md` | 冻结记录与导航更新（详见 §6 偏差与 K7 报告） | 文档必须与已冻结的实现一致 |
| `tests/packaging/**`、`jobs/JOB-0001A-packaging/**` | K7 新增：NSIS 安装验证脚本、本地 CI 等价脚本、契约与验证记录 | 无 remote 无法跑 CI，用本地五 job 等价替代 |

## 3. 实测证据

全部命令从仓库根 `D:\WorldCreation` 执行，`CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-main`，Windows 11 10.0.26300 / rustc 1.96.0 / node 24 / pnpm 10 / just 1.59.0。

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| `just verify` | 0 | setup-check → check-generated → check-boundaries → kernel-vectors → lint → test 全通 | 本机 |
| `just check-generated` | 0 | 生成物零 diff | 本机 |
| `just check-boundaries` | 0 | `boundary-check: OK modules=18 modules_present=10 packages=9 dependency_edges=6 files_scanned=67 violations=0` | 本机 |
| `just kernel-vectors` | 0 | `kernel-vectors: OK …golden/kernel-vectors.txt (3418 bytes, 44 vectors)` | 本机 |
| `cargo test -p world-domain -p world-rng -p world-math -p world-store -p app-api -p kernel-vectors -p boundary-check -p contracts-gen -p new-system --all-targets` | 0 | **386 passed / 0 failed / 1 ignored**，逐 target 见 §3.1；这是 2026-11-16 在 JOB-0002 九个包上的可复现口径（原表曾写 `cargo test --all-targets` 338 passed，该数字不可复现，见 §10） | 本机 |
| `cargo fmt --all -- --check` | 0 | 无 diff | 本机 |
| `cargo clippy --all-targets --all-features -- -D warnings` | 0 | 无警告 | 本机 |
| `pnpm -r test` | 0 | studio 13 tests、contracts 12 tests | 本机 |
| `just test-e2e` | 0 | `E2E SMOKE: PASS exe=studio-host.exe ready_in=0.89s startup_correlation=studio-1a1e08ba379-0 command_correlation=studio-1a1e08ba3d7-1 exit=0` | 本机（debug 构建） |
| K2 官方 KAT 复现 | 全部通过 | Random123 `kat_vectors` + `old_kat_vectors` 共 **188 条**（含 3+3 canonical 与 52+130 历史）逐条位相等 | 本机 |
| K2 变异：`ROUNDS 10→9` | 101 | `assertion left == right failed: philox4x32-10 canonical kat_vectors entry 0 … left: [1881715144, 3596176448, 1327518139, 1993761422] right: [1713891541, 3781805453, 3159862348, 2600524760]` | 本机 |
| K2 变异：删每轮 key advance | 101 | `left: [0, 0, 0, 0]` | 本机 |
| K2 基准（release + lto fat，10M ops，best-of-5 / median-of-3） | — | Philox4x32-10 **7.5 ns/op**（133 Mops/s）vs Threefry4x32-20 **20.7 ns/op**（48 Mops/s）= 2.75–2.95×；依赖链 14.4 vs 30.8 ns；`size_of::<RngKey>() = 64` B | i5-14600KF |
| K3 wrapper vs libm | 全部通过 | 43 个函数、约 3,575 次位比较；`libm` 解析为 **0.2.16** | 本机 |
| K4 编码器体积（3 次运行，字节完全相同） | — | bincode/postcard = **1.057×**（1 KiB × 1176）、**1.117×**（1 MiB × 1）、**1.129×**（1 MiB × 84：66.59 MiB vs 75.20 MiB） | 本机 |
| K4 替换故障注入 | 全部通过 | 可重试两次后成功 / 重试耗尽 / 不可重试立即失败且旧字节不变；Windows 只读目标 → `ACCESS_DENIED` 非重试 | 本机 |
| K5 变异：`"STALE_REVISION"` → `_TYPO` | 失败 4 条 | vitest 4 failed；删 `ERROR_CODES` 该行 → 2 failed | 本机 |
| K5 冻结码表 | 通过 | `just check-generated` 零 diff；`cargo test -p app-api` 9 passed | 本机 |
| K6 `new-system` 实证 | 0 | scratch 副本生成 system 后 `cargo test` 48 lib + 5 integration 通过；护栏 7 类输入全 exit 2；`--dry-run` 不写盘 | 本机 |
| 主理人变异：`Purpose::Terrain`→`Climate` | `--check` **1** / `cargo test` **101** | `golden: rng.key.block = 4af69769 …` vs `actual: 8d3afaf9 f560637b 83c32efe 69f5de1f`；还原后 `--check` 0 | 本机 |
| 主理人复查：EntityKind 扩展 | 通过 | `cargo test -p world-domain` 47 lib + 5 integration；`EntityKind` 不在生成的 TS bindings 内，前端无需重生成 | 本机 |
| K7 NSIS 打包 | 0 | `WorldCreation Studio_0.1.0_x64-setup.exe` 2,298,264 B；静默安装 → 安装后 exe smoke `PASS ready_in=0.69s` → 静默卸载清空目录/注册表/快捷方式 | 本机 |
| K7 本地 CI 等价 | 0（17 步） | rust 210.2 s、node 13 tests、contracts、boundaries 35 文件 0 红线、desktop PASS | 本机 |

### 3.1 测试计数的可复现口径

`cargo test` 对每个测试 target（lib、每个 integration、每个 doctest 目标）各打印一行 `test result:`。上面那一行的来源是：

```text
cargo test -p world-domain -p world-rng -p world-math -p world-store -p app-api -p kernel-vectors -p boundary-check -p contracts-gen -p new-system --all-targets
→ 20 行 test result，求和 386 passed / 0 failed / 1 ignored，退出码 0
```

为什么要换口径：原表写「`cargo test --all-targets` → 338 passed」，事后在同一棵树上**复现不出** 338（单跑 406、`just verify` 内 446、静态 `#[test]` 计数 346），原因有三：①门禁运行时树在被并行 job 改动；②`world-content`/`world-gen` 加入后全仓 target 数增加；③`--all-targets` 会把 bench/doctest 目标也算进来，与静态计数口径不同。因此本文件改用**包集合固定的命令 + 逐 target 行求和**，任何人重跑都能得到同一个总数（新增测试会让总数变大，这本身就是可解释的）。

已单独核对过的分项（与 7 路上报一致）：`world-store` 46 lib + 17 integration；`world-math` 36 + 1 ignored（frozen 向量重生成器）；`world-domain` 65 lib（含 calendar 18）+ 5 integration；`world-rng` 19 determinism + 10 KAT + 12 sampling；`new-system` 78；`app-api` 6。

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| `CAP-004` 确定性模拟内核 | **部分覆盖**：RNG/tick/ID/量化/快照 hash 全部有实现与向量；**System 的 `run` 与真实 tick 循环未实现**（属 JOB-0004） | `tests/kernel-vectors/golden/kernel-vectors.txt` 44 条；§3.1 的九包测试命令 386 passed |
| `CAP-001`（部分）世界身份与 schema 进快照 | 覆盖 | 快照头含 `schema_version`，`read_snapshot` 对未知版本返回 `SnapshotVersionUnsupported`；`SNAPSHOT_VERSION_UNSUPPORTED` wire 码已生成 |
| contract §6 正向测试 | 全部有 | RNG KAT、键派生隔离、`Tick` 单调/溢出、量化往返、信封 serde 往返、快照 write→read→hash 一致 |
| contract §6 边界/失败测试 | 全部有 | 非法 tick、NaN/Infinity、未知 schema、长度不符、hash 不符、空 payload、截断文件、未知 `EntityKind` tag |
| contract §6 golden | 有 | `--check` 与 `--write` 分离；`golden.rs` 4 条测试含「无 BOM/无 CR/以 LF 结尾」 |
| contract §6 回放 | 未覆盖（本批非目标） | 只做快照容器 round-trip |
| contract §6 权限/安全 | 通过 | 四个新 crate 的实际依赖树不含 `tokio`/`reqwest`/`rusqlite`/`rayon`/`tauri`；边界检查器 `violations=0` |
| contract §6 UI/E2E 回归 | 通过 | `just test-e2e` PASS |

## 5. 确定性和恢复

- Golden/hash：`tests/kernel-vectors/golden/kernel-vectors.txt` 44 条向量钉住 RNG 分组函数与派生键、libm 包装位型、Q20 量化、实体 id 布局与分配器序列、两个信封的 canonical JSON 与 blake3、快照容器字节（`header_len=55`、`file_len=1079`、`payload_hash`、`file_blake3`）。`rng.philox4x32_10.zero = 6627e8d5 e169c58d bc57ac4c 9b00dbd8` 与 Random123 官方 KAT 一致；**这个交叉验证的强度取决于取证来源**：本机 `.tmp/kat/kat_vectors.txt` 是我从 `raw.githubusercontent.com/DEShawResearch/random123` 的 `main` 分支下载的官方测试向量文件，与仓库内 `tests/data/kat_vectors_data.rs` 逐条比对一致，故属外部参照而非自证；但它仍是「本地文件」，不是 CI 里当场拉取的第三方数据。
- 回放：本批不做。可重放的前提（输入段格式、`context_hash` 校验、`payload_hash` 比对）已在 `docs/05` §9.4 冻结，实现属 JOB-0004。
- 存档 round-trip：`snapshot_container.rs` 17 条集成测试覆盖写入→读回→再写字节一致；替换写入的 3 类故障注入覆盖「旧文件不被破坏」。
- 故障注入：postcard/bincode 的 codec 不匹配、`schema_version` 不支持、payload 长度不符、hash 不符、截断、空 payload、只读目标目录，全部返回显式错误且不静默修正。
- 未覆盖的边界：1 GB payload 未压测；Defender 实时扫描干扰未模拟；真实「文件被其他进程占用」的重试未复现（只做了只读目录）；`N→N+1` schema 迁移器未实现（本批按 contract 只留 `SNAPSHOT_VERSION_UNSUPPORTED` 路径）。

## 6. 偏差

- 与 contract 的范围偏差：
  1. **`tools/dev/contracts-gen/src/main.rs` 被改**（+13/−3），contract 把它列在 owned paths 但注明「除本批指定的一处」，K5 实际需要它来穷尽 match。
  2. **`EntityKind` 从 8 扩到 11**：contract 未列该变更，但 `docs/05` §2.1 的示例集需要 `Region`/`Location`/`CreatureSpecies`，若等 JOB-0003 再做则会与已冻结的 ID 布局和既有测试冲突。追加式变更（新 code 8/9/10）不破坏任何既有 id。
  3. **新增 `tests/kernel-vectors` 与 `just kernel-vectors` recipe**：contract 提到 `tests/kernel-vectors/**` 属共同产物，但未定义 workspace 成员与 recipe，由主理人补齐。
  4. **`docs/dependency-rules.json` 加 `rayon` 到 `world-domain`/`world-ai`/`fate-engine` 的 forbidden_technologies**：`docs/02` §8.2 原文写「JSON 目前不约束 rayon」，本批把它变成机器强制。
  5. **K7 打包（`jobs/JOB-0001A-packaging`）在 JOB-0002 期间完成**：因无 git remote，CI 无法真跑，改由 K7 做 NSIS 真实打包 + 本地五 job 等价，作为「CI 不可达」的替代证据。
  6. **`crates/world-store` 的 bench 从 `src/bin/` 移到 `benches/`**：`src/bin/snapshot-bench.rs` 的 `Instant::now()` 会被边界检查器判为确定性红线（确实命中了 2 条 violation），而 bench 需要墙钟计时。
- 为什么：以上 1/2/3/6 是「不改就无法通过门禁或无法满足已冻结契约」；4 是把文档里的软约束变成硬约束；5 是环境限制下的最优替代。
- 对架构/依赖/数据格式的影响：新增 3 个 crate 与 2 个开发工具的依赖边，全部登记在 `docs/dependency-rules.json`（modules 15 → 18）；快照格式冻结为「55 字节头 + postcard + v1 不压缩」，`schema_version = 1`；`ErrorCode` 从 7 个扩到 10 个 wire 码（**这是对外契约的破坏性扩展**，但仍在 0.1.0 且无外部消费者）。
- 谁批准：主理人（依 `docs/02` §6 job 并行规则与 contract §5「需要人工确认的门」）。RNG 与编码器的冻结属 ADR 级决定，已按 contract 要求把证据写入 `docs/05` §5.1 / §9.2 与 `docs/10` §2。

## 7. 未验证与风险

- 未运行项及原因：
  - **Linux/跨平台 hash 一致（D1）**：`wsl.exe -l -v` 报无已安装发行版、Docker 不可用、仓库无 remote → 无法在本机取证。`world-math` 的 libm 包装与 `blake3` 都应是跨平台的，但**没有实测**。
  - **GitHub Actions 从未真跑**：无 remote。`ci.yml` 只在本地做结构校验（YAML 可解析 + 结构断言），并抓到过一个真 bug（step name 含 `: ` 导致 `ScannerError`，已修）。
  - NSIS 安装包在**无 WebView2 的干净机**上的安装、升级路径、回滚、代码签名、MSI/便携包。
  - 1 GB 快照的实际吞吐（`docs/10` P1 ≤3 s 是目标值，非实测）。
  - 真实窗口下的 `INVALID_ARGUMENT` 全链路（前端目前只发 `studio`，Rust 侧靠单测覆盖透传）。
- 推断项：跨平台位一致（libm 0.2.16 的查表实现与 blake3 的 SIMD 分支理论上与平台无关，但未实测）；`world-store` 在 1 GB payload 下的内存峰值；K2 的键派生组合正确性（有性质测试，无公开 golden）。
- 已知风险：
  - `#![forbid(unsafe_code)]` 下无法调用 `ReplaceFileW`，`world-store` 只能用 `std::fs::rename`——即 `docs/10` §7 的 MoveFileExW **回退路径**。真正的原子替换语义待后续 job 评估。
  - `new-system` 生成的 `SystemId::new(1)` 是占位，两个 system 会同 id 且无注册表唯一性检查（K6 已声明）。
  - `EntityKind` 追加到 11 后，`from_counters([u128; 11])` 的 JSON 形状变化属**内部状态**（不在 wire 契约内），但若有外部工具读过 `[u128; 8]` 会断。
- 下一 job 必须处理的问题（交给 JOB-0003/0004）：① 用真实 `WorldState` 跑通一次 `write_snapshot`→`load`→`replay` 全链路（1 GB 级）；② `SystemId` 注册表唯一性；③ 确定性数学库的 Linux CI 取证（需用户提供 WSL 或远程）；④ `EntityKind` 与 `AreaId`/`RegionId` 的关系在生成阶段定清。

## 8. 安全与性能

- 权限/工具/路径：本批不读用户数据目录、不做网络、不引入 capability。全部写入限于仓库内路径与 `.tmp/`。
- 敏感数据：无。
- 性能是否达到 contract 目标：contract 只要求「编码器三向对比 + 记录真实数字」，未承诺绝对吞吐。已达成：体积比确定性可复现（三次运行字节完全相同）。**耗时不是可靠依据**：小载荷（1 KiB / 1 MiB）区间 132.8–208.1 ms 互相重叠、胜负翻转，并行编译争用使数值浮动 1.5–2.3×，K4 已主动撤回先前「postcard 快 27%/74%」的结论。最近一次 `just verify` 内联 bench 在 64 MiB 档测得 postcard 1732.21 ms（38.4 MiB/s）对 bincode 3166.99 ms（23.7 MiB/s），但这是**单次、与其他编译/测试并发**的读数，与前几次的方向不完全一致，故仍不作为冻结依据。编码器选择**只依据体积 + bincode 3.0.0 墓碑 + 配置面**——这是有意的保守取舍。
- 若未达到：`docs/10` 的 P1（1 GB ≤3 s）、C1（P99 ≤40 ms）等目标值本批**未压测**，不构成阻塞，但必须在 JOB-0004 用真实 `WorldState` 补齐；若届时超标，候选优化顺序写在 `docs/10` §4（cadence → LOD → 稀释 AI → BACKPRESSURE）。

## 9. 关闭

- 是否允许后续 job 依赖本结果：**yes**（`world-domain`/`world-rng`/`world-math`/`world-store` 的类型与金样可被 JOB-0003 起直接使用），但有两条前置：JOB-0003 不得改动已冻结的 ID 布局与信封字段；JOB-0004 必须在真实状态上重跑快照与解码器基准。
- 标记 completed 的依据：contract §6 的**七条**验收命令（`check-generated`、`check-boundaries`、`lint`、`test`、`kernel-vectors`、`test-e2e`、`verify`）每一条都有一次真实退出码为 0 的记录（见 §3）；三处变异证明断言有牙（§3）；`just verify` 在最终树上为 0。原文误写「九条」，contract §6 只列了七条。
- 回滚点：`git revert` 到 JOB-0001 的 `9448c2c`；本批新增 crate 均为独立目录，删除不影响既有代码。实际收口提交见 `git log`（提交信息含 `JOB-0002`）。
- 需要重新评估的 ADR/未决事项：OPEN-19 已关闭（postcard 冻结）；OPEN-17（跨平台 snapshot hash 一致=是）**仍无实测支撑**，需要 Linux 环境后才能关闭；`docs/09` 的 OPEN-20（`expires_at_tick` 用固定 tick 数）已在 `docs/10` 记录，实现属 JOB-0005。
## 10. 收口后的对抗审计与更正（2026-11-16）

本批标记 completed 之后，主理人又派了一个只读对抗审计（g5-audit），专门找「本文件写了但实际不成立」的地方。审计发现了真问题，全部已在本文件与本批代码中更正。这一节存在的目的，是让后来的读者知道**哪些断言曾经是假的**，以及现在用什么替代。

| 审计发现 | 原本的主张 | 事实 | 处理 |
|---|---|---|---|
| 计数口径 | 「`cargo test --all-targets` 338 passed」 | 同树复现不出（406 / 446 / 静态 346），且门禁期间树在变动 | 改为包集合固定的命令 + 逐 target 求和，见 §3.1（386 passed / 1 ignored） |
| 向量条数 | 「41 条向量」 | 实现写 `"{key}= {value}"`（等号前无空格），`main.rs` 用 `contains(" = ")` 计数，静默丢掉 3 行（`rng.key.purpose_biome.u32`、`domain.envelope.proposal.blake3`、`store.snapshot.payload_hash`）；`golden.rs` 用同一 filter 且只断言 `>= 40` | r1-vectors 统一格式常量、计数精确化、补 4 类测试（行格式正则、键唯一、三个曾丢的键必须存在、`" = "` 行数等于钉死常量）；golden 3418 B / **44 条** |
| 确定性扫描覆盖面 | 「确定性红线已机器强制」 | 扫描器只收 `crates/world-*/{src,tests}`，`benches/`、`crates/app-api`、`tests/kernel-vectors` 全在盲区；needle 仅 8 个，漏 `chrono::Utc::now`、`std::thread::sleep`、`tokio::time::sleep`、`quanta`、`coarsetime` | r3-boundary-hardening 扩到 `{src,tests,benches}`、扩 needle、加 `deterministic_scan` 配置与带理由的 `wall_clock_allow`（world-store 的重试退避 sleep 有明确理由并可审阅） |
| `include_str!` 误报 | — | `crates/world-content` 的 `include_str!("../../../assets/content/…")` 被「跨 crate 相对导入」规则判为逃逸，实际是编译期内联资产不是模块导入 | 主理人裁定为误报：checker 跳过 `include_str!`/`include_bytes!`/`include!` 内部匹配，并加双向自测；**不为 world-content 加豁免名单** |
| `just new-system` | 「`just new-system <crate> <name>` 可用」 | `*ARGS` 粘成单一 `--crate` 槽，两种写法都 exit 1 | r2 改成真 just 参数 `new-system CRATE NAME [STAGE]`，补 `exit $LASTEXITCODE` 与 `[no-exit-message]` |
| 注释与实现不符 | 「payload 压缩」 | v1 不压缩，`file_len = 55 + payload_len` 实测（1079 = 55 + 1024） | r6 改掉 `world-store` 四处 `compressed_payload` 注释与三处同源错误说法 |
| 无牙断言 | 「信封 wire 形状已固化」 | `envelope_contract.rs` 只有 `assert!(!json.is_empty())`；`golden.rs` 有 `assert_eq!(render(), render())` 恒真 | r6 换成精确字节断言，并用「改字段名 → exit 101」证明有牙 |
| `RngKey` 尺寸 | 「small (60 bytes)」 | 实测 64 B、align 16 | r6 改注释 + 加 `size_of == 64 && align_of == 16` 断言 |
| e2e 新鲜度 | 「`just test-e2e` PASS 即证明当前树可运行」 | 脚本用的是 2026-11-15 18:06Z 构建的旧 exe 且不重建，纯 PASS 是假绿 | r5 加新鲜度门禁（旧则 exit 4 并打印 stale 文件）、`-Rebuild`、`-ExePath` 豁免须显式打印后果；并修掉 justfile「原生退出码被 `pwsh -Command` 吞成 1」的问题 |

**审计驳回项（有意不改）**：g5 曾主张给 `world-store`/`app-api` 也加 `tokio`/`rusqlite` 禁令。这是把「本批范围承诺」误读成「永久架构规则」——`docs/02-directory-rules.md` 的永久规则允许 `world-store` 最终用 `rusqlite`、`app-api` 作为组合根持有异步运行时。加禁令会破坏设计，故驳回，并在 §6 偏差里记下这个范围差异。

**仍然为假的部分（不要读成本文已解决）**：
- Linux/跨平台 hash 一致（D1 / OPEN-17）**依旧没有实测**。
- GitHub Actions **依旧从未真跑**（仓库无 remote）。
- 1 GB 快照吞吐、加载时间、回放速度**仍是目标值**。
- 安装包字节不可复现（makensis 时间戳），门禁只断结构。
- `-ExePath` 指向仓库外二进制时，其来源**无法验证**，脚本会明说这一点。
