# g1-stale-next-batch 契约

## 1. 身份与状态

- job_id：g1-stale-next-batch
- 状态：completed
- owner：dev-agent（subagent `g1-stale-next-batch`，由 lead 派发）
- 开始日期：2026-11-27
- 依赖 job / 外部决策：R3（`jobs/` 历史 JOB-0126）、R4（JOB-0127）、R6（`jobs/r6-water-grid-market/`）、R7a（`jobs/r7a-seir-habitat/`）、R7b（`jobs/r7b-cosmos-catalog/`）均已收口
- 是否可与其他 job 并行：yes；原因：本批只改 `docs/15` 的 gap / next_batch / updated_on 三列与两个 job 文档，不碰 crates / tests / docs 其它文件
- 并行时不会触碰的其他 owned paths：R10 正在改的 `crates/world-sim` 与 `crates/app-api`；本批一行都不读改，也不跑 cargo

## 2. 目标

把 `docs/15-144-grid-audit.csv` 里 39 个指向已收口批次（R3 / R6 / R7）的过期 `next_batch` 逐格判定为「已补 / 仍在 / 不做」，并改写 `next_batch` / `gap` / `updated_on`，让下一个人查表时看到的是当前真缺口。

### 对应 capability

- 本批不新增 CAP。它修的是 `docs/14` §5.1 规定的 144 格审计表本身，属于证据登记维护，不是新能力。

### 非目标

- 不补任何实现。判 A 的格只登记已有证据，判 B 的格只把待办指向真实批次。
- 不改 `project_level`。39 格里没有一格的 D 级因本次判定而改变（见 `verification.md` §6）。
- 不改 `jobs/grid-audit-v2/verify-grid-audit.mjs`。改校验脚本去迁就数据是本末倒置。
- 不碰 `crates/**`、`tests/**`、`docs/` 下其它文件、`jobs/grid-audit-v2/**`。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
docs/15-144-grid-audit.csv
jobs/g1-stale-next-batch/contract.md
jobs/g1-stale-next-batch/verification.md
```

### Forbidden paths（即使相关也不改）

```text
crates/**                 ← R10 正在改 world-sim / app-api
tests/**
docs/ 下其它文件            ← 只改 15 这一份
jobs/grid-audit-v2/**     ← 校验脚本不许改
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：no
- 若 yes：无。

## 4. 输入与约束

- 必读文档：`AGENTS.md`、`docs/13-world-engine-core-rewrite.md`（R3–R7b 各节）、`docs/14-execution-spec-v2.md` §5.1、`jobs/grid-audit-v2/verify-grid-audit.mjs`
- 相关 ADR：无新增
- 当前数据/快照版本：`SchemaVersion` 25、`GeneratorVersion` 4（本批不动）
- 不可违反的不变量：
  - CSV 表头逐字等于 `docs/14` §5.1 的列定义；
  - 每行恰好 15 字段；
  - 144 个 cell_id 恰好覆盖 S0-E0 … S7-E17；
  - 五个证据列非空；
  - `project_level` 取值域 `{N/A, D1, D2, D3}`；
  - `gap` 不含「待完善」类空话。
- 未决事项及采用的默认：无
- 安全能力：无（纯文档批）
- 禁止引入的依赖/技术：无

## 5. 设计摘要

- 模块与依赖边：无代码。
- 状态写者：无。
- 新命令/事件/proposal：无。
- 失败与降级：校验器任一 FAIL 即视为本批失败，不允许改脚本换绿灯。
- 性能规模与最坏输入：无。
- 回滚方案：改前已把原表备份到 `.tmp/backup-docs-15-144-grid-audit-before-g1.csv`（45,658 字节 / 145 行，与改前逐字节一致）。回滚即把备份复制回 `docs/15-144-grid-audit.csv`。

### 行为提取表（领域 job 必填）

本批不是领域 job，无行为提取。

## 6. 测试与验收

### 必须新增/更新的测试

本批不新增测试。判据由现有校验脚本承担。

### 验收命令（从仓库根运行）

```text
node jobs/grid-audit-v2/verify-grid-audit.mjs
```

每项记录真实退出码；实测见 `verification.md` §3。

### 完成定义

- 39 格逐格有 `文件:行号` 或「零命中」证据；
- 校验器 PASS 15 / FAIL 0 且退出码 0；
- 表的其它 11 列零改动；
- `verification.md` 已写实测/推断/未验证/偏差。

## 7. 风险与恢复

- 主要风险：把仍有缺口的格误判成 A，等于把待办抹掉——比过期标记更危险。对策：判 A 要求同时找到实现与测试，否则一律判 B。
- 失败检测：校验器 + 改动后逐格复核 `文件:行` 是否存在且在范围内。
- 回滚步骤：`Copy-Item .tmp/backup-docs-15-144-grid-audit-before-g1.csv docs/15-144-grid-audit.csv`
- 备份/数据恢复：同上。
- 需要人工确认的门：D 级是否该动（本批判定不动，理由见 `verification.md` §7）。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`docs/15-144-grid-audit.csv`
- 下一 job 入口：判 B 的 31 格里的具体新批次名，见 `verification.md` §2
- 若阻塞：无
