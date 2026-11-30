# r65-age-specific-mortality 契约

## 1. 身份与状态

- job_id：`r65-age-specific-mortality`
- 状态：passed
- owner：dev-agent
- 开始日期：2026-11-30
- 依赖 job / 外部决策：R29 给疾病 v1 五档 CFR `[10,2,5,15,60]`，但那是设计默认；R57 把 `S6-E7e`（疾病与健康）列为有 D3 路径的格子。用户要求补真实年龄别 CFR/MMR/NMR。
- 是否可与其他 job 并行：no；会改 `world-sim::health` 的 CFR，改变疾病死亡与六臂哈希
- 并行时不会触碰的其他 owned paths：—

## 2. 目标

1. 把五档 CFR 从设计默认换成 CDC 2016–2017 流感季「有症状病例 / 死亡」表的年龄别值，四舍五入到整基点，最低 1 bp。
2. 给孕产妇死亡比与婴儿死亡率补一份可核对的参照文件，锁住 `5/100000` 与 `2.4/1000`。
3. 保留治疗折减、孕产妇年龄倍数、婴儿日风险折算等作者规则，并写清它们不是真实临床校准。

### 对应 capability

- `S6-E7e`：疾病与健康；本批补参数参照，不新增疾病种类、医院、疫苗或接触网络。

### 非目标

- 不声称整格 D3：CDC 表的分母是“有症状病例”，不是全部感染；MMR/NMR 只有国别量级。
- 不改 SEIR 机制、免疫 180 天、医疗床位、暴露减精力、死亡账本或 `DeathCause`。
- 不改 schema、快照、RNG、tick。

## 3. 范围与所有权

### Owned paths

```text
crates/world-sim/src/health.rs
crates/world-sim/tests/data/influenza_cfr_cdc_2016_2017.json
crates/world-sim/tests/data/maternal_infant_mortality_switzerland.json
docs/13-world-engine-core-rewrite.md
docs/14-execution-spec-v2.md
docs/16-remaining-work-queue.md
jobs/r65-age-specific-mortality/
```

### Forbidden paths

```text
crates/world-sim/src/{birth,session,systems}/**
crates/world-domain/**
crates/world-store/**
crates/app-api/**
apps/studio/**
docs/15-144-grid-audit.csv
docs/design/world-engine-20261124/**
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：no。
- 改变 `CASE_FATALITY_BP_BY_AGE` 常量；所有疾病死亡概率与六臂哈希会变。

## 4. 输入与约束

- 必读文档：`AGENTS.md`、`docs/13` R29、`docs/15` `S6-E7e`、`docs/18` §3.2、`crates/world-sim/CALIBRATION.md` §3.4。
- 真实参照：CDC “Estimated influenza disease burden, by age group — United States, 2016-2017 influenza season”；WHO 2020 瑞士 MMR 量级；UN IGME 2023 瑞士 NMR 量级。
- 不可违反的不变量：概率是整数基点；无浮点进入裁决；未知年龄走 18–49 档；治疗折减仍是 40%。
- 未决事项及采用的默认：CDC 有症状病例口径作为“一次感染”的上界；MMR/NMR 沿用瑞士量级。

## 5. 设计摘要

- CDC 五档：0–4 `0.529 bp` → 1；5–17 `0.194` → 1；18–49 `1.469` → 1；50–64 `5.075` → 5；65+ `90.047` → 90。
- 新常量 `[1,1,1,5,90]`；旧 `[10,2,5,15,60]` 不再使用。
- 总 CFR 13.083 bp 只作为参照表校验，不作为五档平均。
- MMR `5/100000`、NMR `2.4/1000` 锁进参照 JSON，并由单测对齐。

## 6. 测试与验收

### 必须新增/更新的测试

- `cfr_constants_are_the_rounded_cdc_2016_2017_bands`：读 CDC JSON，逐档对齐。
- `maternal_and_infant_constants_match_the_reference_file`：读瑞士 MMR/NMR JSON，对齐常量。
- 年龄档边界 `/5/18/50/65/未知` 的期望改为 `1/1/1/5/90`。
- 全量、六臂、clippy/fmt。

### 验收命令

```text
cargo test -p world-sim health::tests -- --test-threads=1
cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1
just test-population
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
git diff --check
```

### 完成定义

- 五档 CFR 与 CDC JSON 对齐；MMR/NMR 与参照 JSON 对齐。
- 作者规则与未验证边界写清。
- `verification.md` 写实测/推断/未验证/偏差；不声称 D3。

## 7. 风险与恢复

- 主要风险：CDC 表是“有症状病例”分母，不能当成全部感染的真实病死率；文档与 D 级必须写清。
- 失败检测：常量与 JSON 不一致；全量/六臂哈希变化未重钉。
- 回滚：`git revert` 本批；CFR 回到 `[10,2,5,15,60]`。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`CASE_FATALITY_BP_BY_AGE` 与两份 JSON 作为 E7e 的参数证据；真实世界疾病死亡由 R66 汇总。
