# r64-birth-sex-ratio 契约

## 1. 身份与状态

- job_id：`r64-birth-sex-ratio`
- 状态：passed（v2：按 R66 真实阳数分布重校准）
- owner：dev-agent
- 开始日期：2026-11-30
- 依赖 job / 外部决策：R19 让性别由父母八字十六字 + 子女流年二字 + 祖德确定；R57 把 `S6-E7` 拆成 `E7a`–`E7e`，`E7c` 是性别与祖德。R66 先跑出 66 个真实出生，证明 v1（固定九阳中心）实际 59 男 / 7 女，本批据此重校准。
- 是否可与其他 job 并行：no；会改 `world-sim::birth` 与所有出生性别
- 并行时不会触碰的其他 owned paths：—

## 2. 目标

把性别判定从“单一阳数阈值”改成“十八字阳/阴位确定性混合桶 + 祖德阈值偏移”：桶阈值固定在 `131/256 = 51.17%` 男（约 105:100），祖德每 ±50 移动 8/256；纯阳反女、纯阴反男仍优先。R66 v1（固定九阳）真实 59 男 / 7 女、v2（父母中心）真实 27 男 / 40 女，两次都证明**真实八字阳数分布不是均匀的**，任何单一阈值都会随父母配对移动。

### 对应 capability

- `S6-E7c`：性别与祖德；本批补“真实出生样本上的比例校准”，不是全国出生登记校准。

### 非目标

- 不改“父母八字 + 子女流年 + 祖德”的输入，不引入随机数；同一组八字永远得到同一性别。
- 不声称已经用真实出生登记验证 105:100；R66 的 66/67 个出生是描述性样本。
- 不改 schema、RNG、tick、快照、`BirthRecord` 字段。

## 3. 范围与所有权

### Owned paths

```text
crates/world-sim/src/birth.rs
docs/13-world-engine-core-rewrite.md
docs/14-execution-spec-v2.md
docs/16-remaining-work-queue.md
jobs/r64-birth-sex-ratio/
```

### Forbidden paths

```text
crates/world-sim/src/{health,aging,systems}/**
crates/world-domain/**
crates/world-store/**
crates/app-api/**
apps/studio/**
docs/15-144-grid-audit.csv
docs/design/world-engine-20261124/**
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：no。
- 改变的是 `sex_from_parents` 的桶与阈值；所有出生性别与后续人口事件会变，六臂哈希必须重钉。

## 4. 输入与约束

- 必读文档：`AGENTS.md`、`docs/13` R19/R66、`docs/15` `S6-E7c`、`docs/18` §3.2。
- 现实参照：出生性别比 105:100（男/女）是常用人口学参照。
- 实测输入：R66 v1 66 个有父母记录的新生儿（旧规则 59 男 / 7 女）；R66 v2 67 个（父母中心规则 27 男 / 40 女）。两次都说明真实出生阳数分布不是均匀的。
- 不可违反的不变量：确定性；无全局 RNG；同一八字同一性别；纯阳/纯阴反转仍优先于桶。

## 5. 设计摘要

- 十八字（父母各八字 + 子女流年二字）组成 18 位阳/阴掩码，末尾补一个标记位后用 SplitMix64 终混（两次乘加异或），取高 8 位得 `0..256` 桶。
- 无祖德时阈值 `131/256`：桶 `<131` 男，否则女，即 51.17% 男（约 105:100）。
- 祖德 `tone = ancestral_virtue / 50` clamp 到 `-2..=2`；阈值 `131 + tone * 8`，即 ±2 把男性比例移到 44.9%–57.4%，保留祖德影响。
- 十八字全阳（18 阳）仍反女，全阴（0 阳）仍反男；这两种情况不看桶。
- SplitMix64 只做确定性混合，不引入随机数；桶值由父母与子女八字唯一决定。

## 6. 测试与验收

### 必须新增/更新的测试

- `hash_bucket_is_deterministic_and_virtue_shifts_it`：同一桶稳定；祖德 -100 把桶 120 从男翻女。
- `mixed_bucket_threshold_is_105_to_100`：枚举 256 个桶，断言 131 个男、51.17% 男。
- `birth::tests` 全过；R66 矩阵重跑后真实出生性别比接近 105:100；全量、六臂、clippy/fmt。

### 验收命令

```text
cargo test -p world-sim birth::tests --lib -- --test-threads=1
node jobs/r66-e7a-multiseed/run-matrix.mjs
node jobs/r66-e7a-multiseed/summarize.mjs
cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1
just test-population
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
git diff --check
```

### 完成定义

- 256 桶阈值 131/256，输入空间 51.17% 男；R66 真实出生性别比接近 104–106:100（小样本允许抽样偏差）。
- 主规则输入与祖德作用不变；确定性不破。
- `verification.md` 写实测/推断/未验证/偏差；不声称全国出生登记校准。

## 7. 风险与恢复

- 主要风险：把 R66 的 67 个出生当成总体校准；文档必须写明样本量与描述性。
- 失败检测：桶测试越界；R66 真实性别比远离 104–106:100。
- 回滚：`git revert` 本批 v3；回到 v2 的父母中心（真实 67.5:100）或 v1 的固定九阳（真实 89.4% 男）。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`sex_from_parents`/`sex_for_bucket`/`mixed_bucket` 作为 E7c 的确定性入口；R66 汇总真实出生性别计数。

