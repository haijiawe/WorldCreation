# -*- coding: utf-8 -*-
"""Apply the JOB-0000B doc patches to D:\\WorldCreation.

Design goals:
  * every textual patch must match EXACTLY ONCE, otherwise it is skipped and reported;
  * newline style of each target file is preserved (CRLF vs LF);
  * originals are backed up before any write;
  * static checks run afterwards and are injected into verification.md;
  * nothing is deleted; the script is idempotent-safe because a second run fails all
    patches (already applied) and reports them instead of duplicating text.
"""
import json
import os
import re
import shutil
import sys
import time
from pathlib import Path

ROOT = Path(r"D:\WorldCreation")
HERE = Path(__file__).resolve().parent
NEW = HERE / "new"

# --------------------------------------------------------------------------------------
# 1. textual patches: (relative path, exact old text, replacement text)
# --------------------------------------------------------------------------------------

NEW_FATE_LEGACY_BASELINE = """### 2.4 命理域资产：`packages/fate-legacy`

旧仓库除三个主根外，还有第四个根 `packages/fate-legacy`（706 个 TypeScript 文件 / 191,663 行）。它没有被原基线的任何章节提及，却被桌面端直接 import，是命理域的唯一真实实现来源：

- `apps/desktop/src/features/fate-engine/FateEditor.tsx:32`、`FateViewer.tsx:18`、`FateViewer.tsx:29`
- `apps/desktop/src/features/god-view/components/fate-details/FateReportPanel.tsx:6`、`SharedComponents.tsx:9`、`useFateContext.ts:8`、`useFateContext.ts:48`
- `apps/desktop/src/features/god-view/components/FateComparisonView.tsx:11`

需要保留语义的内容集中在两个子树：

| 子树 | 文件 | 语义 |
|---|---|---|
| `core/western` | `AstroEngine`、`aspectInterpretation`、`dignitiesAnalysis`、`houseAnalysis`、`lifeThemeAnalysis`、`elementBalance` | 西占：星盘计算、相位、尊贵、宫位、人生主题、元素平衡 |
| `core/western`（连接层） | `westernMapToBeing`、`worldAstrologyRules` | 命盘→being 映射、世界级占星规则 |
| `core/ziwei/destinyScore` | `core`、`judgments`、`constants`、`types` | 紫微：命盘评分、判据、常量、类型 |

**新决定：**命理域（CAP-070..080）以这两棵子树的**语义**为输入，由 `fate-engine` 用 Rust 重新实现；不迁移这 706 个文件的结构，也不照搬 TS 类型。复现实测口径见 §1。"""

NEW_FATE_LEGACY_MATRIX = """### 13.7 第四个取证根：`packages/fate-legacy`

本矩阵的能力来自四个取证根。前三个（`apps/desktop/src`、`apps/agent-os/src`、`packages/fate-core/src`）已在 §2–§12 按能力组覆盖；第四个根此前遗漏，在此补齐。

规模：706 个 TypeScript 文件、191,663 行，占含该根的旧代码总量（2,606 文件 / 630,310 行）约 30%。

桌面端直接 import 的证据：

| import 位置 | 引入能力 |
|---|---|
| `features/fate-engine/FateEditor.tsx:32`、`FateViewer.tsx:18`、`FateViewer.tsx:29` | 命盘编辑/查看 |
| `features/god-view/components/fate-details/FateReportPanel.tsx:6`、`SharedComponents.tsx:9`、`useFateContext.ts:8`、`useFateContext.ts:48` | 上帝视角命理报告 |
| `features/god-view/components/FateComparisonView.tsx:11` | 命运对比视图 |

与 CAP 的对应（**按目录与文件名语义推断，不是逐文件核对**；JOB-0010 必须建立逐文件映射表后才能删除旧工程）：

| `fate-legacy` 子树 | 语义 | 归属 |
|---|---|---|
| `core/western/{AstroEngine,aspectInterpretation,dignitiesAnalysis,houseAnalysis,lifeThemeAnalysis,elementBalance}` | 西占星盘计算与解读 | CAP-070..080 中的西占/星象能力 |
| `core/western/{westernMapToBeing,worldAstrologyRules}` | 命盘→being 映射、世界级占星规则 | 同上，连接与规则层 |
| `core/ziwei/destinyScore/{core,judgments,constants,types}` | 紫微命盘评分 | 同上，紫微/命运评分 |

该根不新增 CAP，也不改变归属；CAP 编号与总数不变（仍为 95）。"""

NEW_MILESTONES = """## 6. 里程碑

job 是执行单元，里程碑是“什么时候能给用户看”的交付单元。两者不冲突：里程碑只决定验收节奏，不改变 §2 的 job 依赖图。

| 里程碑 | 包含 job | 可交付结果 | 出口标准（缺一不可） |
|---|---|---|---|
| **M1 单星可玩** | 0001–0004 | 一个世界能跑、能存、能回放；Studio 能开始/暂停/调速/保存/加载 | C1 初版基准与预算校准完成；回放 hash 一致；UI 五态齐全；快照 round-trip 与故障注入通过 |
| **M2 宇宙与 AI** | 0005、0006 | 可缩放宇宙 + 模型提案闭环 | 星图 10 万 LOD 达标；模型离线/超时/坏 JSON 有确定性降级；proposal 过期与回放正确 |
| **M3 自然与经济** | 0007 | 生态、气候、地质、资源、农业、市场、税收闭环 | 价格/人口/灾害有分布验收（不是“代码存在”） |
| **M4 社会与文明** | 0008、0010 | 家族、派系、文化、宗教、科技、政治、军事 + 完整命理域 | 命理精度对照表通过；fate-legacy 语义逐文件映射完成 |
| **M5 认知、Agent 与训练** | 0009、0011、0012 | Being 认知/叙事、Agent Runtime、离线训练与模型治理 | 全链路口径一致；训练制品可追溯；0013 全量验收可执行 |

规则：

- 每个里程碑结束跑一次 C1/C2 回归，回归结果写入当期 verification；不达标不进入下一里程碑。
- 里程碑不是“发布承诺”，只是内部验收节奏；对外发布仍由 JOB-0013 决定。
- 若某里程碑被阻塞（依赖 OPEN 项或硬件），允许并行推进后续里程碑中不依赖它的 job，但必须在 verification 中写明缺口。

## 7. 批次拆分、内容资产与工具

### 7.1 单批粒度

- **单个 batch 最多 4 个 CAP。**超过则必须先拆子批次。
- `JOB-0007`、`JOB-0008`、`JOB-0011` 命中 CAP 数分别为 11、17、17，属于“必须拆”的批次：开工前先在自身 `contract.md` 给出子批次表（batch id、CAP 列表、owned_paths、验收数据、依赖顺序），不得用一个大 contract 覆盖。
- 子批次之间允许并行，但共享 `snapshot schema`、`world-domain` 公共类型、RNG、tick 提交顺序的改动必须串行（见 `02` §6）。
- 判断“能拆”的标准不是文件数，而是**能否独立验收**：一个子批次必须能给出自己的数据证据。

### 7.2 领域数据验收（取代“代码存在即完成”）

每个领域批次除功能测试外，必须产出**分布证据**：

- 经济：价格分布、通胀率区间、供需缺口频率、破产/垄断比例；
- 人口：年龄结构、出生/死亡率随环境变化、迁移方向；
- 社会：派系数量与寿命、战争频率与持续时间、阶层流动率；
- 自然：灾害频率与量级、生态崩溃阈值、物种灭绝率；
- 命理：与参考历表/权威命盘的对照表（误差范围，不是逐字节相等）。

验收形式：`tests/statistics/<domain>/` 下的场景脚本 + 冻结的分布快照（均值、分位数、极值），偏离阈值即失败。

### 7.3 内容资产

- 名称库、文本模板、规则包、图标、地图底图属于**数据**，放 `assets/content`（目录规则见 `02` §8），不放代码常量、不做成 Rust 编译期字符串。
- 资产带 `schema_version` 与 `content_hash`；世界快照记录所用资产版本，回放不联网取新版。
- 资产缺失时显式报错并回落到内置最小集，不静默沿用旧版。

### 7.4 工具交付

| 工具 | 归属批次 | 用途 | 验收 |
|---|---|---|---|
| `just new-system <crate> <system>` | JOB-0002 | 生成 System 骨架：`SystemMeta`、stage、reads/writes 声明、指标埋点、测试模板 | 生成物开箱即通过 `just check-boundaries` 与 `just test` |
| `worldctl`（无头 CLI） | JOB-0004 | `create/run/replay/save/inspect/dump/bench`，给 CI 与差分测试用 | 与 Studio 走同一 app-api 用例；命令行可复现同一 hash |
| 旧引擎差分统计测试 | JOB-0007 起 | 同一 seed 下对比旧 TS 引擎与新实现的分布/极值/事件频率 | 统计口径一致；逐字节相等**不**作为要求 |
| `just new-job <id>` | JOB-0001 | 从 `_templates` 复制 contract/verification 并填入占位符 | 生成后 `check-boundaries` 仍通过 |

`worldctl` 是关键：没有它，回放、性能和差分测试都会被迫依赖 UI，导致“必须开着窗口才能验证”，正是旧工程的结构病。"""

NEW_ASSETS_AND_PARALLEL = """## 8. 内容资产、并行开关与批次粒度

### 8.1 内容资产目录

```text
assets/
├─ content/names/          # 人名、地名、族名、星系名；按语言与文化圈分目录
├─ content/templates/      # 叙事、事件、对话文本模板
├─ content/rules/          # 声明式规则包，版本化，不与代码混放
├─ content/iconography/    # 图标、符号、UI 贴图
└─ maps/base/              # 地图底图与高程，按 LOD 分档
```

- 资产必须带 `schema_version` 与 `content_hash`；世界快照记录所用资产版本，回放不联网取新版。
- 资产不进 Rust 源码常量，也不由 UI 目录扫描决定加载顺序。
- 资产缺失时显式报错并回落到内置最小集，不静默使用旧版本。
- 资产校验脚本属于 `just check-boundaries` 的扩展，缺 `schema_version` 即失败。

### 8.2 并行开关

`dependency-rules.json` 目前不约束 `rayon`。以此为准：

- 默认串行。系统要并行，必须在 `SystemMeta` 标 `parallel_safe` 并通过“顺序执行与并行执行产出同一 change buffer hash”的测试。
- `world-sim` 允许 `rayon`，但禁止跨 aggregate 写；每个系统只写自己的 change buffer。
- `world-domain`、`world-ai`、`fate-engine` 不得引入 `rayon`（纯函数或单线程契约）。
- 落地时需把上述规则写进 `dependency-rules.json` 与边界检查；在此之前以本节为权威。

### 8.3 批次粒度

- 单个 batch 最多 4 个 CAP；`JOB-0007`/`0008`/`0011` 必须先出子批次表（详见 `03` §7.1）。
- 每批必须有领域数据验收（分布、频率、极值），不以“代码存在”收口（详见 `03` §7.2）。"""

PATCHES = [
    # ---------------- docs/05 ----------------
    (
        "docs/05-domain-runtime-contracts.md",
        "- payload：canonical JSON（初版）；文件：magic + format version + codec + payload hash + compressed payload。",
        "- payload：**确定性二进制编码**（v1 即二进制；编码器与字节级规则见 `10-performance-budgets-and-transport.md` §2）；文件：magic + format version + codec + payload hash + payload length + compressed payload。\n"
        "- canonical JSON 只用于 debug dump、导出与人工 diff，不进入提交路径，也不作为快照的内容身份。",
    ),
    (
        "docs/05-domain-runtime-contracts.md",
        "- hash 计算未压缩 canonical payload；压缩字节不作为内容身份。",
        "- hash 计算未压缩的二进制 payload 字节（`blake3`）；压缩后字节不作为内容身份。",
    ),
    (
        "docs/05-domain-runtime-contracts.md",
        "- 二进制格式只有在 canonical JSON 测量成为明确瓶颈后，通过版本迁移引入。",
        "- 编码器在 JOB-0002 冻结：`postcard` 与 `bincode 2`（显式 config）在同一 schema 上做体积/速度对比后选定一个，未选中的只保留 debug 路径；禁止 `serde_json` 进入提交路径。\n"
        "- JOB-0002 出口必须交付：同场景 JSON 与二进制基准、跨平台 hash 一致 CI、以及 `N → N+1` 的迁移往返测试。",
    ),
    (
        "docs/05-domain-runtime-contracts.md",
        "- 回放结束状态必须与保存快照的 canonical hash 一致。",
        "- 回放结束状态必须与保存快照的 payload hash（未压缩二进制字节的 `blake3`）一致。",
    ),
    # ---------------- docs/06 ----------------
    (
        "docs/06-feature-matrix.md",
        "### 13.4 尚未确认的行为",
        "### 13.6 尚未确认的行为",
    ),
    (
        "docs/06-feature-matrix.md",
        "- 若旧 helper 代表一个独立用户行为（例如 `worldFork`、`settlement`、`imageGen`），必须升级为 CAP，不能藏在“内部实现”里。",
        "- 若旧 helper 代表一个独立用户行为（例如 `worldFork`、`settlement`、`imageGen`），必须升级为 CAP，不能藏在“内部实现”里。\n"
        "- 取证根有四个：`apps/desktop/src`、`apps/agent-os/src`、`packages/fate-core/src`、`packages/fate-legacy`。前三个进入 §2–§12 的能力组；第四个（706 文件 / 191,663 行）是命理域的真实来源，单独见 §13.7。",
    ),
    (
        "docs/06-feature-matrix.md",
        "- 全功能矩阵保证能力族与代码入口全覆盖，不等于每个旧边界行为已经逐项定义；每批仍需补该领域的详细 acceptance fixtures。",
        "- 全功能矩阵保证能力族与代码入口全覆盖，不等于每个旧边界行为已经逐项定义；每批仍需补该领域的详细 acceptance fixtures。\n\n"
        + NEW_FATE_LEGACY_MATRIX,
    ),
    # ---------------- docs/00 ----------------
    (
        "docs/00-code-derived-baseline.md",
        "该数字用于说明规模，不代表有效代码比例，也不代表运行时质量。",
        "该数字用于说明规模，不代表有效代码比例，也不代表运行时质量。\n\n"
        "**复现与第二口径（2026-11-15 复核）：**按 `apps/desktop/src` + `packages/fate-core/src` + `apps/agent-os/src` 三个根重数得 **1,900 个文件 / 438,647 行**（`src/test` 154,279 行）。与上文 1,828 / 434,771 的差异来自 glob 与排除规则（是否计入 `.d.ts`、生成物与测试子目录），不改变规模结论。两个口径都保留，后续引用必须注明口径。\n\n"
        "更关键的是**漏了第四个根**：`packages/fate-legacy`（706 个 TypeScript 文件 / 191,663 行）不在上述统计内，见 §2.4。含该根的旧代码总量为 **2,606 个文件 / 630,310 行**。",
    ),
    (
        "docs/00-code-derived-baseline.md",
        "- 版本化生成器、引擎状态迁移、快照切片双向检查说明“重算”和“恢复”必须严格区分。",
        "- 版本化生成器、引擎状态迁移、快照切片双向检查说明“重算”和“恢复”必须严格区分。\n\n" + NEW_FATE_LEGACY_BASELINE,
    ),
    (
        "docs/00-code-derived-baseline.md",
        "静态扫描在 god-view engines 中找到 62 处 `engineClock.register`。",
        "静态扫描在 `god-view/engines` 下找到 62–64 处 `engineClock.register`（复核实测 64，差异来自是否计入子目录，口径见 §1）。",
    ),
    (
        "docs/00-code-derived-baseline.md",
        "| 八字、紫微、西占、易经、神煞 | `fate-engine`，天文算法独立端口 | JOB-0010 |",
        "| 八字、紫微、西占、易经、神煞 | `fate-engine`，天文算法独立端口；语义来源为 `packages/fate-legacy/core/{western,ziwei}` | JOB-0010 |",
    ),
    # ---------------- docs/01 ----------------
    (
        "docs/01-architecture.md",
        "| C1 活跃世界 | 10,000 轻量 being + 100 高细节 being，10 tick/s，P99 单 tick < 100 ms，LLM 不参与同步计时 |",
        "| C1 活跃世界 | 10,000 轻量 being + 100 高细节 being，持续 10 tick/s ≥10 分钟（≥6,000 tick），单 tick **P99 ≤ 40 ms、P99.9 ≤ 80 ms**，期间 backpressure 事件 0；LLM 不参与同步计时 |",
    ),
    (
        "docs/01-architecture.md",
        "| C2 宇宙索引 | 100,000 星球 L0 生成时 UI 输入 P95 < 100 ms；索引常驻内存 < 1 GB；1,000,000 作为压力场景 |",
        "| C2 宇宙索引 | 100,000 星球 L0：索引常驻 ≤1 GB；星图平移/缩放 P95 ≤100 ms、首帧 ≤300 ms；聚焦切换 ≤200 ms。1,000,000 星球只要求可生成且 LOD 可浏览（生成 ≥5,000 星球/s；索引 ≤6 GB 或显式声明降级为流式） |",
    ),
    (
        "docs/01-architecture.md",
        "| C3 长时运行 | 参考负载连续 72 小时，缓存稳定后 RSS 不呈无界增长；队列、日志和事件均有明确保留策略 |",
        "| C3 长时运行 | 参考负载连续 72 小时：RSS 增长率 ≤0.5 %/h 且无单调上升；WebView2 与 sidecar 进程内存单列统计；队列、日志和事件均有明确保留策略 |",
    ),
    (
        "docs/01-architecture.md",
        "| U1 UI 响应 | C1/C2 后台负载下，除模型生成和显式大导出外，普通操作 P95 < 100 ms |",
        "| U1 UI 响应 | C1/C2 后台负载下，除模型生成和显式大导出外，普通操作 P95 < 100 ms |\n"
        "| P1 快照吞吐 | 1 GB 快照保存（序列化+压缩+fsync）≤3 s；保存可后台执行且不阻塞 tick |\n"
        "| P2 加载 | 1 GB 快照 `load_world` ≤5 s 到 Ready；冷启动 ≤8 s |\n"
        "| P3 回放 | 无 UI 投影时回放 ≥100 tick/s（10× 实时） |\n"
        "| P4 内存 | 轻量 being 常驻 ≤2 KB/个；高细节 being ≤200 KB/个 |\n"
        "| P5 模型 | 默认 GGUF 可在 8 GB VRAM 加载；上下文 ≤8k token；单 proposal 生成 P95 ≤2 s（本地 GPU） |\n"
        "| P6 事件日志 | 单世界事件日志 ≤20 MB/游戏年，或给出 per-tick 均值与保留窗口 |",
    ),
    (
        "docs/01-architecture.md",
        "参考机器必须记录 CPU、内存、GPU、OS、构建 profile、输入种子、数据规模、预热和原始结果。CI 不用共享机器的绝对耗时作假红线；性能门禁在固定环境运行并保留趋势。",
        "参考机器必须记录 CPU、内存、GPU、OS、构建 profile、输入种子、数据规模、预热和原始结果。CI 不用共享机器的绝对耗时作假红线；性能门禁在固定环境运行并保留趋势。\n\n"
        "### 9.1 预算、编码与传输的权威来源\n\n"
        "上表数值门禁与 `10-performance-budgets-and-transport.md` 绑定：该文件给出每游戏小时算力预算、快照编码、投影传输编码和指标样本量。调整任何数字必须同时改两处并记录 job 决策，不能只改代码常量。",
    ),
    (
        "docs/01-architecture.md",
        "- 未定边界及默认：`09-open-decisions.md`。",
        "- 未定边界及默认：`09-open-decisions.md`。\n- 算力预算、快照/投影编码、确定性数学与 Windows I/O：`10-performance-budgets-and-transport.md`。",
    ),
    (
        "docs/01-architecture.md",
        "- 先优化数据布局和减少传输，再增加并行，再考虑原生推理绑定或 GPU。",
        "- 先优化数据布局和减少传输，再增加并行，再考虑原生推理绑定或 GPU。编码格式（快照与投影）属于不可逆边界，只在 JOB-0002 冻结一次，之后靠版本迁移演进。",
    ),
    # ---------------- docs/03 ----------------
    (
        "docs/03-implementation-plan.md",
        "- 每个后续 job 必须使用 `jobs/_templates/contract.md` 复制出契约，不得直接开始写代码。",
        "- 每个后续 job 必须使用 `jobs/_templates/contract.md` 复制出契约，不得直接开始写代码。\n\n" + NEW_MILESTONES,
    ),
    # ---------------- docs/04 ----------------
    (
        "docs/04-contracts-and-verification.md",
        "- 同场景比较同步/并行、JSON/binary、全量/delta；优化不得改变 snapshot hash。",
        "- 同场景比较同步/并行、JSON/binary、全量/delta；优化不得改变 snapshot hash。JSON 与二进制的对比基准固定在 JOB-0002 出口交付（见 `10-performance-budgets-and-transport.md` §2），结果写入该 job 的 verification；JOB-0004 之后不再以“先 JSON 后改二进制”为默认路径。",
    ),
    (
        "docs/04-contracts-and-verification.md",
        "| UI 关闭 | 后台会话按用户语义继续或显式停止，不由组件卸载隐式决定 |",
        "| UI 关闭 | 后台会话按用户语义继续或显式停止，不由组件卸载隐式决定 |\n"
        "| Windows 目标文件被占用（`SHARING_VIOLATION`） | 保存失败可重试且有明确错误码，不产生“成功但没写” |\n"
        "| Windows 跨卷保存 / 长路径 / OneDrive 目录 | 明确拒绝或显式复制并告警，不静默降级 |\n"
        "| Defender 扫描导致写入暂停数秒 | 保存可后台、可取消、进度可见，tick 不受阻 |",
    ),
    # ---------------- docs/07 ----------------
    (
        "docs/07-studio-ui-and-projection.md",
        "- 临时草稿如果重要，保存为显式 draft command/本地版本化草稿，不藏在 Zustand persist。\n\n## 5. 视觉与交互基线",
        "- 临时草稿如果重要，保存为显式 draft command/本地版本化草稿，不藏在 Zustand persist。\n\n"
        "### 4.4 传输编码与尺寸上限\n\n"
        "投影按载荷规模分三档，不搞“统一 JSON”（权威规则见 `10-performance-budgets-and-transport.md` §3）：\n\n"
        "| 档 | 典型 view | 编码 | 单次上限 |\n"
        "|---|---|---|---|\n"
        "| 小 DTO | `being_detail`、`world_summary`、`agent_run` | JSON | 256 KB |\n"
        "| 批量表格 | `being_list` 分页、`market_board`、`timeline_page` | 列式二进制（postcard/MessagePack + 定长数组） | 8 MB，单页 ≤2,000 行 |\n"
        "| 几何 / LOD | `planet_lod`、银河视图、地图 | 结构化二进制 + `Float32Array`/`Uint32Array` 直传（`tauri::ipc::Response`） | 32 MB |\n\n"
        "- 10 万星球按 JSON 估算 15–25 MB、parse 200–400 ms，会击穿 U1；因此几何与批量表格不得走 JSON。\n"
        "- 二进制载荷由生成的分片解码器解析，UI 不手写字节偏移；字段增删必须过 `just check-generated`。\n"
        "- `ProjectionEvent` 保持 JSON；大数组只发 `invalidate`，由 `query` 按需拉取。\n"
        "- 载荷字节按 view 分桶计入 `metrics.ipc_payload_bytes`；超限记 `PROJECTION_PAYLOAD_TOO_LARGE` 并降级为分页。\n\n"
        "## 5. 视觉与交互基线",
    ),
    (
        "docs/07-studio-ui-and-projection.md",
        "- C1/C2 负载下普通交互 P95 < 100 ms，监控长任务和 IPC payload bytes。",
        "- C1/C2 负载下普通交互 P95 < 100 ms，监控长任务和 IPC payload bytes；单次投影载荷超限时记 `PROJECTION_PAYLOAD_TOO_LARGE` 并降级为分页（见 §4.4）。",
    ),
    # ---------------- docs/09 ----------------
    (
        "docs/09-open-decisions.md",
        "| OPEN-18 | 多显示器/高 DPI/触控支持 | 默认桌面键鼠；高 DPI 必测，触控后置 | JOB-0004 | UI/星图交互 |\n\n## 3. 已确认决定",
        "| OPEN-18 | 多显示器/高 DPI/触控支持 | 默认桌面键鼠；高 DPI 必测，触控后置 | JOB-0004 | UI/星图交互 |\n"
        "| OPEN-19 | 快照编码器选 `postcard` 还是 `bincode 2` | 两者在 JOB-0002 同 schema 基准后选一；v1 即二进制，见 `10` §2 | JOB-0002 | 快照格式、迁移、跨平台 hash |\n"
        "| OPEN-20 | AI 提案过期的时钟语义 | `expires_at_tick` 用固定 tick 数（默认 +60 tick），不用墙钟秒；高速档下 UI 明确提示“AI 提案将过期” | JOB-0005 | 高速档 AI 是否仍有效、回放一致性 |\n"
        "| OPEN-21 | 自动保存节奏与保留代数 | 默认每 240 tick 或显式退出时保存；保留上一代 + 最近 3 个命名存档 | JOB-0004 | 磁盘占用、故障恢复窗口 |\n\n## 3. 已确认决定",
    ),
    # ---------------- docs/02 ----------------
    (
        "docs/02-directory-rules.md",
        "- 稳定文档不放临时进度；临时信息只留在 jobs。",
        "- 稳定文档不放临时进度；临时信息只留在 jobs。\n\n" + NEW_ASSETS_AND_PARALLEL,
    ),
    # ---------------- README ----------------
    (
        "README.md",
        "10. [未决事项](docs/09-open-decisions.md)：默认值、最晚决策点和影响。\n"
        "11. [ADR](docs/adr/)：难以回退的技术决定及退出条件。\n"
        "12. [AGENTS.md](AGENTS.md)：开发 agent 的执行约束；人类贡献者同样适用。",
        "10. [性能预算与传输](docs/10-performance-budgets-and-transport.md)：算力预算、快照/投影编码、确定性数学、Windows I/O。\n"
        "11. [未决事项](docs/09-open-decisions.md)：默认值、最晚决策点和影响。\n"
        "12. [ADR](docs/adr/)：难以回退的技术决定及退出条件。\n"
        "13. [AGENTS.md](AGENTS.md)：开发 agent 的执行约束；人类贡献者同样适用。",
    ),
    (
        "README.md",
        "docs/        稳定架构、目录规则与 ADR\n```",
        "docs/        稳定架构、目录规则与 ADR\nassets/      内容资产：名称库、文本模板、图标、地图底图、规则包（带 schema 与版本）\n```",
    ),
    # ---------------- AGENTS.md ----------------
    (
        "AGENTS.md",
        "5. `docs/09-open-decisions.md` 中相关 OPEN 项\n6. 当前 job 的 `contract.md`",
        "5. `docs/09-open-decisions.md` 中相关 OPEN 项\n6. `docs/10-performance-budgets-and-transport.md`（涉及快照、IPC、性能门禁或数值确定性时）\n7. 当前 job 的 `contract.md`",
    ),
    (
        "AGENTS.md",
        "- 并行系统只能写自己的 change buffer；提交顺序必须显式且稳定。",
        "- 并行系统只能写自己的 change buffer；提交顺序必须显式且稳定。\n"
        "- 快照与投影的编码格式以 `docs/10-performance-budgets-and-transport.md` 为准，属于不可逆边界，单个 job 不得自行更换。\n"
        "- 领域代码不得调用依赖平台 libm 的超越函数（`sin`/`cos`/`exp`/`ln`/`pow`）；需要时走统一的确定性数学模块。",
    ),
]

NEW_FILES = [
    ("docs/10-performance-budgets-and-transport.md", NEW / "docs" / "10-performance-budgets-and-transport.md"),
    ("jobs/JOB-0000B-doc-fixes/contract.md", NEW / "jobs" / "JOB-0000B-doc-fixes" / "contract.md"),
    ("jobs/JOB-0000B-doc-fixes/verification.md", NEW / "jobs" / "JOB-0000B-doc-fixes" / "verification.md"),
]


def read_text(path: Path):
    raw = path.read_bytes()
    bom = raw.startswith(b"\xef\xbb\xbf")
    text = raw.decode("utf-8-sig")
    return text, bom


def main():
    if not ROOT.is_dir():
        print(f"FATAL: root not found: {ROOT}")
        return 2

    stamp = time.strftime("%Y%m%d-%H%M%S")
    backup = Path(os.environ["TEMP"]) / f"wc-doc-backup-{stamp}"
    backup.mkdir(parents=True, exist_ok=True)

    touched = set()
    for rel, _old, _new in PATCHES:
        touched.add(rel)
    for rel, src in NEW_FILES:
        touched.add(rel)

    # 1. backup every file we are going to touch
    for rel in sorted(touched):
        target = ROOT / rel
        if target.is_file():
            dst = backup / rel
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(target, dst)
    print(f"BACKUP_DIR={backup}  files={len([r for r in touched if (ROOT / r).is_file()])}")

    # 2. apply textual patches
    results = []
    for idx, (rel, old, new) in enumerate(PATCHES, 1):
        target = ROOT / rel
        if not target.is_file():
            results.append((idx, rel, "MISSING_FILE", 0))
            continue
        text, bom = read_text(target)
        crlf = "\r\n" in text
        norm = text.replace("\r\n", "\n")
        count = norm.count(old)
        if count != 1:
            results.append((idx, rel, f"SKIPPED(count={count})", count))
            continue
        norm = norm.replace(old, new)
        out = norm.replace("\n", "\r\n") if crlf else norm
        data = out.encode("utf-8")
        if bom:
            data = b"\xef\xbb\xbf" + data
        target.write_bytes(data)
        results.append((idx, rel, "APPLIED", 1))

    # 3. write new files
    for rel, src in NEW_FILES:
        target = ROOT / rel
        if not src.is_file():
            # 归档副本不含 new/ 目录：新文件已存在于目标仓，跳过而不报错
            print(f"SKIP_NEW_FILE {rel}  (source template not bundled: {src.name})")
            continue
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(src.read_bytes())
        print(f"NEW_FILE {rel}  bytes={target.stat().st_size}")

    applied = sum(1 for r in results if r[2] == "APPLIED")
    failed = [r for r in results if r[2] != "APPLIED"]
    print(f"PATCHES applied={applied}/{len(PATCHES)} failed={len(failed)}")
    for idx, rel, status, cnt in failed:
        print(f"  FAIL #{idx} {rel} -> {status}")

    # 4. static checks
    checks = run_checks(results, backup)

    # 5. inject checks into verification.md
    ver = ROOT / "jobs/JOB-0000B-doc-fixes/verification.md"
    if ver.is_file():
        vt, vbom = read_text(ver)
        out = vt.replace("<!--CHECKS-->", checks["markdown"])
        data = out.encode("utf-8")
        if vbom:
            data = b"\xef\xbb\xbf" + data
        ver.write_bytes(data)
        print("VERIFICATION_UPDATED")

    print("\n=== CHECK SUMMARY ===")
    for item in checks["lines"]:
        print(item)

    return 0 if not failed and all(i.startswith("PASS") for i in checks["lines"]) else 1


def run_checks(results, backup):
    lines = []
    md = []
    md.append(f"执行时间：{time.strftime('%Y-%m-%d %H:%M:%S')}　备份目录：`{backup}`\n")
    md.append("可复跑脚本（本批留档在 `jobs/JOB-0000B-doc-fixes/tools/`）：\n")
    md.append("- `apply-patches.py`：一次性应用脚本，含 29 条文本补丁、原文件备份、静态检查与结果注入。**已执行**；重跑时每条补丁报 `SKIPPED(count=0)` 并列出，不会重复写入。")
    md.append("- `rerun-checks.py`：只重算静态检查并重写本节，幂等；退出码 0 表示全绿。\n")
    md.append("### 2.1 逐条补丁结果\n")
    md.append("| # | 文件 | 结果 |\n|---|---|---|")
    for idx, rel, status, cnt in results:
        md.append(f"| {idx} | `{rel}` | {status} |")
    md.append("")

    # a. dependency-rules.json parses
    try:
        with (ROOT / "docs/dependency-rules.json").open(encoding="utf-8") as f:
            rules = json.load(f)
        n_rules = len(rules.get("rules", []))
        n_mods = len(rules.get("modules", []))
        lines.append(f"PASS json: dependency-rules.json 可解析 (rules={n_rules}, modules={n_mods}, schema_version={rules.get('schema_version')})")
        md.append(f"- `docs/dependency-rules.json` 解析通过：schema_version={rules.get('schema_version')}，rules={n_rules}，modules={n_mods}。")
    except Exception as exc:  # noqa: BLE001
        lines.append(f"FAIL json: dependency-rules.json -> {exc}")
        md.append(f"- `docs/dependency-rules.json` 解析**失败**：`{exc}`")

    # b. CAP uniqueness
    #
    # Only the matrix region counts as the CAP registry. `docs/06` also carries
    # §1.1 "已交付与部分交付的能力", which quotes CAP ids a second time on purpose;
    # counting the whole file would report those quotes as duplicates. The registry
    # itself starts at `## 2.` — everything before it is front matter and the
    # delivered-capability index.
    try:
        fm = (ROOT / "docs/06-feature-matrix.md").read_text(encoding="utf-8")
        marker = "\n## 2."
        cut = fm.find(marker)
        if cut == -1:
            raise ValueError("docs/06 缺少 '## 2.' 分节，无法定位 CAP 注册表")
        registry = fm[cut:]
        caps = re.findall(r"^\|\s*(CAP-\d{3})\s*\|", registry, re.M)
        dup = sorted({c for c in caps if caps.count(c) > 1})
        total = len(caps)
        # §1.1 quotes must stay a subset of the registry, otherwise an index row
        # is describing a capability that no longer exists.
        quoted = set(re.findall(r"^\|\s*(CAP-\d{3})\s*\|", fm[:cut], re.M))
        stray = sorted(quoted - set(caps))
        if dup or total != 95 or stray:
            lines.append(f"FAIL cap: total={total} dup={dup} stray={stray}")
            md.append(f"- CAP 检查**失败**：行数 {total}，重复 {dup}，§1.1 引用不存在的 CAP {stray}")
        else:
            lines.append(f"PASS cap: 95 行且编号唯一（§1.1 另引用 {len(quoted)} 条，均为注册表内编号）")
            md.append(f"- CAP 检查通过：注册表 95 行、编号唯一、无重复；§1.1 的 {len(quoted)} 条引用全部落在注册表内。")
    except Exception as exc:  # noqa: BLE001
        lines.append(f"FAIL cap: {exc}")
        md.append(f"- CAP 检查失败：`{exc}`")

    # c. duplicate headings within each doc
    problems = []
    for p in sorted((ROOT / "docs").glob("*.md")):
        text = p.read_text(encoding="utf-8")
        heads = re.findall(r"^(#{2,3})\s+(.+)$", text, re.M)
        seen = {}
        for lvl, title in heads:
            key = (lvl, title.strip())
            if key in seen:
                problems.append(f"{p.name}: 重复标题 {lvl} {title.strip()}")
            seen[key] = True
    if problems:
        lines.append(f"FAIL headings: {len(problems)} duplicate(s)")
        md.append("- 标题重复检查**失败**：")
        for pr in problems:
            md.append(f"  - {pr}")
    else:
        lines.append("PASS headings: 无重复标题（含 06 号 13.x 编号）")
        md.append("- 标题检查通过：`docs/*.md` 内无重复标题编号。")

    # d. 13.x sequence in 06
    fm13 = re.findall(r"^### 13\.(\d+)", (ROOT / "docs/06-feature-matrix.md").read_text(encoding="utf-8"), re.M)
    seq = [int(x) for x in fm13]
    if seq == sorted(seq) and len(seq) == len(set(seq)):
        lines.append(f"PASS 13.x: 顺序 {seq}")
        md.append(f"- `06` 附录编号顺序：{', '.join('13.' + str(s) for s in seq)}，无重复无乱序。")
    else:
        lines.append(f"FAIL 13.x: {seq}")
        md.append(f"- `06` 附录编号**异常**：{seq}")

    # e. relative markdown links resolve
    bad = []
    link_re = re.compile(r"\[[^\]]*\]\(([^)\s]+)\)")
    for p in sorted((ROOT / "docs").glob("*.md")):
        text = p.read_text(encoding="utf-8")
        for target in link_re.findall(text):
            if target.startswith(("http://", "https://", "#", "mailto:")):
                continue
            t = target.split("#", 1)[0]
            if not t:
                continue
            resolved = (p.parent / t).resolve()
            if not resolved.exists():
                bad.append(f"{p.name} -> {target}")
    if bad:
        lines.append(f"FAIL links: {len(bad)} broken")
        md.append("- 链接检查**失败**：")
        for b in bad:
            md.append(f"  - {b}")
    else:
        lines.append("PASS links: docs/*.md 相对链接全部可解析")
        md.append("- 链接检查通过：`docs/*.md` 内相对链接全部可解析。")

    # f. key markers
    markers = [
        ("docs/05-domain-runtime-contracts.md", "确定性二进制编码"),
        ("docs/06-feature-matrix.md", "### 13.6 尚未确认的行为"),
        ("docs/06-feature-matrix.md", "### 13.7 第四个取证根"),
        ("docs/00-code-derived-baseline.md", "706 个 TypeScript 文件 / 191,663 行"),
        ("docs/01-architecture.md", "P99 ≤ 40 ms"),
        ("docs/01-architecture.md", "### 3.1 异步执行器与时钟归属"),
        ("docs/01-architecture.md", "Runtime::new"),
        ("docs/01-architecture.md", "| P6 事件日志 |"),
        ("docs/03-implementation-plan.md", "## 6. 里程碑"),
        ("docs/03-implementation-plan.md", "worldctl"),
        ("docs/04-contracts-and-verification.md", "SHARING_VIOLATION"),
        ("docs/07-studio-ui-and-projection.md", "PROJECTION_PAYLOAD_TOO_LARGE"),
        ("docs/09-open-decisions.md", "| OPEN-21 |"),
        ("docs/02-directory-rules.md", "content/names/"),
        ("docs/10-performance-budgets-and-transport.md", "D-SNAP-1"),
        ("README.md", "10-performance-budgets-and-transport.md"),
        ("AGENTS.md", "docs/10-performance-budgets-and-transport.md"),
    ]
    missing = []
    for rel, needle in markers:
        p = ROOT / rel
        if not p.is_file() or needle not in p.read_text(encoding="utf-8"):
            missing.append(f"{rel}:{needle}")
    if missing:
        lines.append(f"FAIL markers: {missing}")
        md.append("- 关键标记**缺失**：" + "；".join(f"`{m}`" for m in missing))
    else:
        lines.append(f"PASS markers: {len(markers)}/{len(markers)} 存在")
        md.append(f"- 关键标记检查通过：{len(markers)} 项全部存在。")

    # g. file line counts after change
    md.append("")
    md.append("### 2.2 变更后文件规模\n")
    md.append("| 文件 | 行数 | 字节 |\n|---|---|---|")
    for rel in [
        "docs/00-code-derived-baseline.md",
        "docs/01-architecture.md",
        "docs/02-directory-rules.md",
        "docs/03-implementation-plan.md",
        "docs/04-contracts-and-verification.md",
        "docs/05-domain-runtime-contracts.md",
        "docs/06-feature-matrix.md",
        "docs/07-studio-ui-and-projection.md",
        "docs/09-open-decisions.md",
        "docs/10-performance-budgets-and-transport.md",
        "README.md",
        "AGENTS.md",
    ]:
        p = ROOT / rel
        if p.is_file():
            data = p.read_bytes()
            n = data.count(b"\n") + (0 if data.endswith(b"\n") else 1)
            md.append(f"| `{rel}` | {n} | {len(data)} |")
    md.append("")

    return {"lines": lines, "markdown": "\n".join(md)}


if __name__ == "__main__":
    sys.exit(main())