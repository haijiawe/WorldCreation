# r66-e7a-multiseed 契约

## 1. 身份与状态

- job_id：`r66-e7a-multiseed`
- 状态：in_progress
- owner：dev-agent
- 开始日期：2026-11-30
- 依赖 job / 外部决策：R30 只跑了一个 seed 的 28 人十年；R45 只跑了一个 seed 的 1000 人一年；R57 把 `S6-E7a`（人口率）列为有 D3 路径的子格。用户要求补多 seed、多年回放。
- 是否可与其他 job 并行：no；会读大量世界目录，且 `worldctl info` 新增只读字段

## 2. 目标

给出 `S6-E7a` 的多 seed、多年人口率证据，而不是把单 seed 的 R30/R45 当成回放：

1. 28 人 × 3 年 × 8 个 seed（26,280 tick/世界）。
2. 1000 人 × 1 年 × 8 个 seed（8,760 tick/世界）。
3. 汇总每个世界的 alive/births/deaths、出生性别、事件/归档、`state_hash` 与耗时；两个臂各抽 seed 1 做一次 `replay --to`，要求 `first_divergence=null`。
4. 用“初始人口 × 年数”作近似人年，给出合并粗出生率/粗死亡率，并与瑞士 2024 参照（CBR 8.7‰、CDR 7.93‰）对照；不把噪声当校准通过。

### 对应 capability

- `S6-E7a`：人口率；本批只补回放矩阵与描述统计，不改生育/死亡机制。

### 非目标

- 不做 8 seed × 10 年两档（成本过高，且 28 人 10 年只有约 2–3 个出生，统计上仍不足）。
- 不声称已经 D3：没有分年龄生育率、真实生命表、家庭户迁移与多年校准。
- 不改 schema、快照、RNG、tick、生育/死亡规则；R64/R65 的规则变化由各自 job 负责。
- 不把 `birth_records` 当成出生数：出生数用 `being_count - 初始人口` 精确算；`newborns_by_sex` 只统计有父母记录的新生儿，包含出生当天。

## 3. 范围与所有权

### Owned paths

```text
tools/dev/worldctl/src/commands.rs（只读 info 字段）
crates/world-sim/src/session.rs（只修调用边界裁剪：R66 暴露的 replay 分叉）
jobs/r66-e7a-multiseed/
docs/13-world-engine-core-rewrite.md
docs/14-execution-spec-v2.md
docs/16-remaining-work-queue.md
AGENTS.md
README.md
HANDOVER.md
```

### Forbidden paths

```text
crates/world-sim/src/{birth,health,aging,systems}/**
crates/world-domain/**
crates/world-store/**
crates/app-api/**
apps/studio/**
assets/content/**
docs/15-144-grid-audit.csv
docs/design/world-engine-20261124/**
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：no。
- `worldctl info` 新增只读 `birth_records`、`newborns_by_sex`；不进入世界状态或快照。
- 世界目录只写 `.tmp/r66/`，不进入仓库。

## 4. 输入与约束

- 必读文档：`AGENTS.md`、`docs/13` R30/R45、`docs/15` `S6-E7a`、`docs/18` §3.2、`crates/world-sim/CALIBRATION.md`。
- 参照：瑞士 2024 CBR 8.7‰、CDR 7.93‰、出生时预期寿命 84.2 岁（`tests/data/demography_switzerland_2024.json`）。
- 不可违反的不变量：同一 seed/同一参数得到同一 `state_hash`；回放不得重新请求模型；世界目录不提交。
- 未决事项及采用的默认：8 seed 是成本与覆盖的折中；28 人 3 年只作死亡/寿命描述，1000 人 1 年作粗率主样本。

## 5. 设计摘要

- 脚本 `jobs/r66-e7a-multiseed/run-matrix.mjs` 用 release `worldctl`，并发 8，逐世界 `new` → `tick` → `info`。
- 出生数 `births = being_count - 初始人口`；死亡数 `deaths = 初始人口 + births - alive`。这不受出生台账 `birth_day` 边界影响。
- 人年近似 `初始人口 × 年数`；合并 CBR/CDR 用所有世界的 births/deaths 之和除以人年之和。
- `newborns_by_sex` 只作描述：只统计 `father`/`mother` 至少一边存在的出生记录（即世界内出生），包含出生当天；开局既有居民不计。
- 每个臂的 seed 1 再跑 `replay --to`，验证独立进程能从输入日志/快照复现同一末态。
- `WorldSession::advance` 的 retention 只在日边界发生；调用末尾和错误路径不再兜底裁剪，`replay_to` 也不再在 target 边界裁剪。否则一次 `advance(26_280)` 在 tick 10,000 撞预算时会先裁一次，而 replay 不在那里裁，导致同进程分叉。

## 6. 测试与验收

### 必须新增/更新的测试

- `worldctl info` 新字段的编译与现有 CLI 测试不回归。
- 矩阵 16/16 世界完成；两个 replay `first_divergence=null`。
- 全量、六臂、clippy/fmt。

### 验收命令

```text
node jobs/r66-e7a-multiseed/run-matrix.mjs
cargo test -p worldctl --test cli -- --test-threads=1
cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1
just test-population
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
git diff --check
```

### 完成定义

- `summary.json` 有 16 行世界结果与 2 条 replay；两条 `first_divergence=null`。
- 汇总 CBR/CDR、出生性别、死亡/出生计数、耗时；与瑞士参照的偏差写清，不把偏差当 bug 或校准通过。
- `verification.md` 写实测/推断/未验证/偏差；`S6-E7a` 仍 D2，除非用户另行裁定。

## 7. 风险与恢复

- 主要风险：把 28 人 3 年的 0–2 个出生当成人口率；文档必须以 1000 人臂为主样本。
- 失败检测：世界创建/推进 exit 非 0；replay 分叉；16 行缺行。
- 回滚：删除 `.tmp/r66/` 与 `summary.json`；代码只回滚 `info` 字段。
- 备份/数据恢复：世界目录可重跑；脚本幂等（先删后建）。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`summary.json` 作为 E7a 的回放证据；`run-matrix.mjs` 可复用为后续多年矩阵入口。
