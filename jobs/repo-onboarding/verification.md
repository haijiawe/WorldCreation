# repo-onboarding 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | completed |
| 状态 | completed |
| 完成时间 | 2026-12-01 |
| 对应 contract | `jobs/repo-onboarding/contract.md` |
| 结论 | 仓库已初始化版本控制并在 `main` 上有首次提交；`.gitignore` 补齐本地缓存目录；`HANDOVER.md` 按可核实事实重写（171 → 85 行）；`README.md` 顶部插入新人引导节，原有 1,061 行经 SHA256 比对逐字节未变。`just verify` 按 brief 要求未运行。 |

## 1. 变更清单

| 路径 | 变更 | 原因 |
| --- | --- | --- |
| `.gitignore` | 35 → 40 行，补 `.ruff_cache/`、`.mypy_cache/` 与两行中文说明 | 原文件未显式列出这两个目录，仅靠 ruff/pytest 自带的 `.gitignore`（内容为 `*`）隐式忽略；显式写出后不再依赖工具的隐式行为 |
| `HANDOVER.md` | 重写，171 → 85 行 | 原文所述仓库路径、分支、提交号、提交数、门禁数字、crate 数均已过期，会误导接手者 |
| `README.md` | 顶部插入 22 行「新人从这里开始（20 分钟）」，1,061 → 1,083 行 | 原文第 3 行即「历史状态（截至 2026-11-17）」，真正的当前入口到第 27 行才开始 |
| `jobs/repo-onboarding/contract.md` | 新建 | 本批契约 |
| `jobs/repo-onboarding/verification.md` | 新建 | 本文件 |
| `.git/**` | 新建 | `git init -b main` 产生 |

## 2. 实测证据

环境：Windows；仓库根 `E:\GitHub\我的项目\WorldCreation-main`；git 2.56.1.windows.1。

| 命令 | 退出码 | 关键输出 |
| --- | --- | --- |
| `git init -b main` | 0 | `Initialized empty Git repository in E:/GitHub/我的项目/WorldCreation-main/.git/` |
| `git status --short --untracked-files=all \| Measure-Object -Line` | 0 | 提交前 **1,760** 行 |
| `git add -A`（第 2 次） | 0 | 1,760 个文件进入暂存区 |
| `git commit -q -F .git/COMMIT_MSG_TMP.txt` | 0 | 首次提交成功 |
| `git ls-files \| Measure-Object -Line` | 0 | **1,761**（首次提交时 1,760；本文件随第二个提交入库后 +1） |
| `git count-objects -vH` | 0 | `in-pack: 2146`、`packs: 2`、**`size-pack: 12.19 MiB`** |
| `git rev-parse HEAD` | 0 | **`febd17ce8e0d28bb69c304425dc4a77de80d9b57`** |
| `git rev-list --count HEAD` | 0 | **1** |
| `git rev-parse --abbrev-ref HEAD` | 0 | `main` |

**忽略规则逐条核对**（`git check-ignore -q <path>` 全部 exit 0）：

| 路径 | 是否被忽略 |
| --- | --- |
| `target/` | 是 |
| `.tmp/` | 是 |
| `node_modules/` | 是 |
| `tests/population/target/` | 是（`**/target/`） |
| `.ruff_cache/` | 是（本批新增） |
| `apps/studio/src-tauri/gen/` | 是 |

**最大跟踪文件前 5**（`git ls-files` 后逐个 `Get-Item` 按 `Length` 降序）：

| 路径 | 大小 |
| --- | --- |
| `docs/design/world-engine-20261124/data/real/alptal_met.xlsx` | 2.41 MB |
| `docs/design/world-engine-20261124/data/real/alptal_runoff.xlsx` | 2.36 MB |
| `crates/world-sim/tests/registry_validation.rs` | 0.25 MB |
| `jobs/JOB-0031-scene-editing/evidence/G5-workspace.txt` | 0.19 MB |
| `docs/03-implementation-plan.md` | 0.18 MB |

**大于 10 MB 的跟踪文件：0 个**（`git diff --cached --name-only` 逐个测长后 `Where-Object { $_.Length -gt 10MB }` 计数为 0）。

## 3. 文档改动的前后对照

### 3.1 `HANDOVER.md`：删掉的过期事实与新增事实的依据

| 原文写的 | 实测 | 处置 |
| --- | --- | --- |
| 仓库在 `D:\WorldCreation` | 实际在 `E:\GitHub\我的项目\WorldCreation-main`；`D:\WorldCreation` 不存在 | 删除，改写为实际路径 |
| 分支 `main` / 提交 `48aca82` / 共 205 个提交 | 初始化后只有 1 个提交 | 删除，写明「本批才 `git init`，首次提交即起点」 |
| 远端 `origin` = GitHub 私有仓 | 本副本无远端 | 删除，写「暂无」 |
| `D:\NPC` 是另一套代码，别搞混 | 与本仓无关，属旧机器上下文 | 删除 |
| `E:\Tools\PortableGit\...` 与凭据文件说明 | 本副本无该文件，git 走系统 PATH | 删除 |
| 「最近一次全量门禁 JOB-0120：189 段 / 3,670 passed」作为当前状态 | R9 之后 `world-golden` 尚未重钉，R9 自述判定是 `partial` | 从前置位置降为「最近一次数字记在 `AGENTS.md` §0」，并写明本批没跑 `just verify` |
| 14 个 crate | `crates/` 下实际 15 个 | 改为 15 |
| §2「清理删了什么」（.tmp 44.4 GB、target 11.2 GB 等一次性历史） | 与接手者无关，且数字已不成立 | 整节删除 |
| 残留空目录 `.tmp\evidence-0060\archive-rfl2vrl3` | `Test-Path` 返回 `False`，已不存在 | 整节删除 |

新增事实与各自的依据（全部当场核对过）：

| 新事实 | 依据 |
| --- | --- |
| 15 个 crate | `crates/` 目录列举 |
| 49 个出货系统 | `crates/world-sim/src/systems/mod.rs:275` 的 `pub const ALL_META: [SystemMetaDescriptor; 49]` |
| `SchemaVersion` 25 | `crates/world-domain/src/version.rs` 的 `pub const CURRENT: Self = Self::new(25)` |
| `GeneratorVersion` 4 | `crates/world-gen/src/version.rs` 的 `pub const CURRENT: GeneratorVersion = GeneratorVersion::new(4)` |
| 152 个批次目录 | `jobs/` 目录计数 |
| `just verify` 的九步顺序 | `justfile` 的 `verify:` recipe |
| 工具链 `1.96.0` / Node `>=22 <25` / `pnpm@9.15.0` | `rust-toolchain.toml`、`package.json` |
| R 各批判定 | 逐份读 `jobs/<batch>/verification.md` 的判定行（见下） |
| 144 格分布 D1 84 / D2 16 / D3 0 / N/A 44 | `docs/13` §7.1 的「审计表落地情况」段 |

R 各批的判定（**逐份读取，不代替它们下结论**）：

| 批次目录 | `verification.md` 里的判定 |
| --- | --- |
| `r5a-parameter-pack-and-causality` | partial |
| `r6-water-grid-market` | partial |
| `r7a-seir-habitat` | partial |
| `r7b-cosmos-catalog` | completed |
| `r8-water-storage` | hand_back |
| `r9-food-economy-1to1` | partial |
| `r5-semantic-replay` / `r7a2-habitat-patch` | **无 `verification.md`**（分别只有 `analysis.md` / `design.md`），HANDOVER 中照实写「无记录」 |

初稿曾把 R3–R7 一律写成「已收口」，核对后撤回——那是没有依据的概括。

### 3.2 `README.md`：只加不改的证明

- 改动前基线：**1,061 行**、**169,939 字节**、SHA256 `72B42AFFF7F859188BB9BF0C05AFD13A1AAC42591D6B746D4A5A65D989DFF4A5`。
- 改动后：**1,083 行**（新增 22 行）。
- 剥离验证：把文件按 `\n` 切行，去掉插入的 22 行（同时去掉为它补的那个空行），重新拼接并补回结尾换行，得到 **1,061 行 / 169,939 字节 / SHA256 `72B42AFF…F4A5`**，与基线**逐字节相同**。
- 插入位置：第 1 行标题之后、原第 3 行「历史状态」之前；原第 3 行现在位于第 25 行。

新增节全文（22 行）：

```markdown
## 新人从这里开始（20 分钟）

第一次进这个仓库，按这个顺序走，别先翻 `docs/`：

1. 读 `AGENTS.md`（165 行）—— 规矩都在这里：批次固定顺序、架构红线、目录纪律、完成定义。
2. `just verify` 跑一遍，确认环境能用。跑之前**必须先设 `TMP`/`TEMP`**（见下），否则会看到一堆与代码无关的假红。
3. 读 `docs/agent-map.md` —— 任务 → 文件 → 门禁的索引，想改哪里先查这里。
4. 想改什么先查 `docs/11-open-work.md` —— 哪些做了、哪些没做，缺口都挂在 `jobs/*/verification.md` 上。
5. 开工用 `jobs/_templates/contract.md`，收口用 `jobs/_templates/verification.md`；`verification.md` 必须分离已实测 / 推断 / 未验证 / 偏差 / 剩余风险。

**环境陷阱**（`AGENTS.md` §4.1）：本机 `%TEMP%` 下编译出的 exe 跑不起来（退出码 101，不写文件），`just verify` 前必须把 `TMP`/`TEMP` 指到可执行目录：

```powershell
$env:TMP  = Join-Path $env:LOCALAPPDATA "wc-test-temp"
$env:TEMP = $env:TMP
New-Item -ItemType Directory -Path $env:TMP -Force | Out-Null
```

不设会看到 `model-client` 的 `sidecar_spawn` 4 条失败加全部 doctest 失败，**都不是代码问题**。根因未定位（最可能是安全软件策略），规避手段是确定的。

<!-- 本节由 jobs/repo-onboarding 插入；下面的历史状态段保持原样，不改动。 -->
```

## 4. 行为覆盖

| 项 | 结果 | 证据 |
| --- | --- | --- |
| `.git` 初始化 | 通过 | `git init -b main` exit 0；`git rev-parse --abbrev-ref HEAD` = `main` |
| 首次提交存在 | 通过 | `git rev-list --count HEAD` = 1；HEAD = `febd17ce…b57` |
| 跟踪文件数在 1,500–2,500 | 通过 | `git ls-files` = 1,761（提交后实测） |
| 仓库体积 < 200 MB | 通过 | `size-pack` = 12.19 MiB |
| 无 > 10 MB 单文件 | 通过 | 最大 2.41 MB；`>10MB` 计数 0 |
| 大目录未进入版本库 | 通过 | 六条 `git check-ignore` 全 exit 0 |
| `HANDOVER.md` ≤ 120 行 | 通过 | 85 行 |
| `HANDOVER.md` 无 `D:\WorldCreation` | 通过 | 全文检索零命中 |
| `HANDOVER.md` 无具体提交哈希 | 通过 | 全文检索零命中 |
| `README.md` 原有内容未变 | 通过 | 剥离后 SHA256 与基线逐字节相同 |
| `.ruff_cache/` 被忽略 | 通过 | `git check-ignore -q .ruff_cache/` exit 0 |

## 5. 确定性和恢复

- 首次提交哈希：`febd17ce8e0d28bb69c304425dc4a77de80d9b57`（`febd17c`）。
- 回滚点：删掉 `.git` 即回到初始化前；三份文档的改动前基线为 `HANDOVER.md` 171 行 / SHA256 `318F3585…C0F1`、`README.md` 1,061 行 / SHA256 `72B42AFF…F4A5`、`.gitignore` 35 行。

## 6. 偏差

- **首次 `git add -A` 失败过一次**（exit 128）：报 `crates/world-sim/src/systems/.population_system.rs.26052.<uuid>.tmpdir/population_system.rs.tmp` 不存在。那是并行的 R9 批次在编辑 `population_system.rs` 时留下的瞬时临时目录，在 `git add` 扫目录后、索引该文件前就消失了。同一目录在随后几秒内已不存在，重跑 `git add -A` exit 0。这不是本批改动引入的问题，但**说明与并行批次共用工作区时 `git add -A` 会撞上瞬时文件**。
- 首次提交里包含了并行的 R9 正在编辑的 `crates/world-sim/src/systems/population_system.rs` 的当时状态——这是「首次提交即全仓快照」的必然结果，不是本批修改了源码。提交之后该文件仍显示 `M`，属于 R9 进行中的改动，本批不碰。

## 7. 未验证与风险

**未运行项及原因**：

- **`just verify` 未运行**。brief 明确要求不跑（会与 R9 二阶段抢 Rust 编译锁）。因此本批**不声称当前门禁是绿的**，`HANDOVER.md` 也照此写。
- 未做跨平台检出验证（Linux/macOS 克隆后的行尾行为）。`.gitattributes` 已把文本统一为 `eol=lf`、`*.ps1` 保留 CRLF，但**没有在第二台机器上实际克隆验证过**。

**推断项**：

- 「1,760 个文件覆盖了全部需要入库的文件」是推断：忽略规则逐条核对过，但没有逐个目录人工清点。
- `HANDOVER.md` 中「R0、R1、R2、R3/R4 已收口」沿用 `docs/13` §7 的书面表述；`r5-semantic-replay` 与 `r7a2-habitat-patch` 没有 `verification.md`，无法从证据反推，已在表中标为「无记录」。

**已知风险**：

- 首次提交包含了并行批次的中间态文件（见 §6），将来回溯「首次提交里 `population_system.rs` 是什么」时需知道这一点。
- `HANDOVER.md` 里的数字（15 crate / 49 系统 / SchemaVersion 25 / GeneratorVersion 4 / 152 批次目录）是**本批当时的快照**，会随批次推进而漂移；文中已尽量指向权威文件而不是复制数字。

**下一批必须处理**：

- 远端未配置，无法 code review 与回滚到远端；配远端属于下一批。
- 提交历史从 1 开始，`jobs/` 里旧记录提到的历史提交号在本仓不可解析。

## 8. 安全与性能

- 权限/工具/路径：只写 `.gitignore`、`HANDOVER.md`、`README.md` 与 `jobs/repo-onboarding/`，未触碰源码。
- 敏感数据：未发现密钥、凭据或模型权重进入版本库；`.env`/`.env.local` 仍被忽略。
- 性能：仓库体积 12.19 MiB。

## 9. 关闭

- 是否允许后续 job 依赖本结果：yes
- 标记 completed 的依据：`.git` 存在且 `main` 上有两次提交；跟踪文件数 1,761、体积 12.19 MiB、无 > 10 MB 单文件；`README.md` 原有 1,061 行经 SHA256 比对逐字节未变；`HANDOVER.md` 85 行且每条事实可追到源码。
- 回滚点：首次提交 `febd17c`；删 `.git` 即回到初始化前。
- 需要重新评估的 ADR/未决事项：无。
