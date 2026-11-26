# JOB-0000B-doc-fixes — 蓝图文档补口

- **job_id**：JOB-0000B-doc-fixes
- **status**：done（纯文档批次，无代码）
- **依赖**：JOB-0000（蓝图）、JOB-0000A（readiness）
- **发起依据**：用户在两轮评审后批准把结论写进文档

## goal

把两轮评审（功能覆盖 / 性能与技术栈）指出的缺口写进蓝图，使 JOB-0001 之后不再以错误默认值开工：

1. 补第四个取证根 `packages/fate-legacy`（CAP-070..080 命理域的真实来源）；
2. 快照编码由 canonical JSON 改为确定性二进制，并给出字节级规则与 hash 口径；
3. 投影传输按载荷分档，给出上限、错误码与 typed array 路径；
4. 补每游戏小时算力预算与固定降级顺序；
5. 修订 C1/C2/C3 并新增 P1–P6 指标（含样本量与 1,000,000 场景判据）；
6. 补里程碑 M1–M5、子批次规则、内容资产目录与工具（`just new-system`、`worldctl`）；
7. 修正 `06` 号重复的 13.4 编号。

## non_goals

- 不写业务代码，不创建 Cargo/pnpm 工程，不加 lockfile。
- 不改 JOB-0000 / JOB-0000A 的历史 verification。
- 不替代 JOB-0001 的 `contract.md`。
- 不替用户决定 OPEN-05（模型选型）、OPEN-07（星历许可）、OPEN-12（存档大小上限）。
- 不改 `docs/adr/*`：编码与并行的实现级细节由 `docs/10` 承载；若被判定为架构性变更，另开 ADR 批次。

## owned_paths

```text
docs/00-code-derived-baseline.md
docs/01-architecture.md
docs/02-directory-rules.md
docs/03-implementation-plan.md
docs/04-contracts-and-verification.md
docs/05-domain-runtime-contracts.md
docs/06-feature-matrix.md
docs/07-studio-ui-and-projection.md
docs/09-open-decisions.md
docs/10-performance-budgets-and-transport.md   (新增)
README.md
AGENTS.md
jobs/JOB-0000B-doc-fixes/
```

## forbidden_paths

```text
apps/ crates/ packages/ services/ tests/ sidecars/ tools/   (本批不得创建)
docs/adr/
docs/08-security-capabilities.md
docs/dependency-rules.json    (本批不改；rayon 规则以 docs/02 §8 记录，落地时随边界检查一并补)
jobs/JOB-0000-blueprint/  jobs/JOB-0000A-readiness/  jobs/JOB-0001-workspace/
```

## contracts_changed

| 契约 | 变化 |
|---|---|
| `05` §9.2 快照 | payload 由 canonical JSON 改为确定性二进制；文件头加 `payload_len`；JSON 降级为导出格式 |
| `05` §9.4 回放 | 结束校验由 canonical hash 改为 payload hash（未压缩二进制字节的 blake3） |
| `01` §9 | C1/C2/C3 数值重写；新增 P1–P6 |
| `06` §13 | 13.4 重号改为 13.6；新增 13.7（fate-legacy 取证根）；13.0 补取证根口径 |
| `09` | 新增 OPEN-19（编码器选择）、OPEN-20（提案过期时钟语义）、OPEN-21（自动保存节奏） |

## invariants

- 确定性链语义不变（固定整数 tick、counter RNG、显式 stage、单写者）：本批只换编码载体，不改语义。
- `world-sim` 唯一写 WorldState、`ModelPort` 唯一模型入口、agent 独立库，三条边界不变。
- 目标数值一律标注“目标 / 未实测”，不得写成已达成。
- 每处改动可追溯到一条评审发现（见 verification 的变更清单）。

## acceptance_commands

本批无构建产物，验收为静态检查：

```text
python -c "import json;json.load(open('docs/dependency-rules.json',encoding='utf-8'))"
CAP 唯一性 = 95 且无重复编号
docs/*.md 内标题编号无重复
docs/*.md 内相对链接全部可解析
关键标记存在（见 verification.md §2）
```

## rollback

- 改动前的原文件备份在 `%TEMP%\wc-doc-backup-<timestamp>\`，整目录覆盖回去即回滚。
- 本批无代码、无 schema 迁移、无外部依赖，回滚无副作用。

## 剩余风险

- 二进制编码的体积/耗时是量级估算，需 JOB-0002 实测；若实测反而更慢，按 D-SNAP-1 的决策点重新评估，而不是悄悄回退。
- `fate-legacy` → CAP-070..080 的归属按目录与文件名语义推断，JOB-0010 需逐文件核对。
- `1,000,000` 星球判据为初值，需压测确认或明确改为“不支持”。
- 本批未更新 `dependency-rules.json` 的 rayon 规则，边界检查落地前该规则只存在于 `docs/02` §8。