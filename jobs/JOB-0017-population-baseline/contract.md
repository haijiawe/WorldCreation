# JOB-0017-population-baseline 契约

> 本批还的是一笔**取证债**：`CAP-050`（人口动态）与 `CAP-044`（跨区贸易）的若干设计决定，
> 是拿「某次跑出来的数字」当依据做出来的 —— 706 / 759 / 691 / 673 / 327 —— 而这些数字的产生者
> 是 `tools/dev/worldctl/src/bin/census.rs` 这个**单点工具**：没有基线文件、没有容差、没有门禁。
> 换 seed、换机器、或上游系统被无关改动影响，没有任何东西会告诉你"这个数字变了"。
> 本批把人口测量变成**可重复、有基线、有容差、进门禁**的断言，并且**不改历史文档**

## 1. 身份与状态

- job_id：JOB-0017-population-baseline
- 状态：completed（证据见 `verification.md`）
- owner：u-census-gate（子代理），主理人 lead 统一提交
- 开始日期：2026-11-17
- 依赖 job：JOB-0007（economy）、JOB-0008（society：人口曲线 691/18/327）、
  JOB-0014（trade：ablation 706 vs 759）
- 是否可与其他 job 并行：yes。本批**只读** `crates/world-sim`，只写
  `tools/dev/worldctl/**`、`tests/population/**`、`justfile` 与本 job 目录
- 并行时不会触碰的其他 owned paths：`crates/**`（全部，含 `world-sim`）、`apps/studio/**`、
  `assets/**`、`docs/**`

## 2. 目标

把「人口曲线」从**某次跑出来的数字**变成**门禁可复现的断言**，具体到可以验收的五条：

1. 计数逻辑是**结构化结果**，测试能调用、能断言，而不是只能 `println!` 后解析 stdout；
2. 有**checked in 的基线文件**，固定 seed 与全部参数，记录两条对照臂的 alive / births / deaths /
   每地点死亡分布 / `state_hash`；
3. 断言用**有理由的容差**（不是"等于基线"）—— 无关改动不许炸，真行为变化必须炸；
4. **两条臂都有基线**：trade off 与 trade on（JOB-0014 §3.2 已证明两者差 706 vs 759）；
5. `state_hash` 在**同 seed 两跑之间严格相等**（确定性，不是容差）。

### 对应 capability

- `CAP-050`：人口动态、聚合人口、承载容量（`docs/06-feature-matrix.md:51`）—— 本批不改它，
  但把它的证据从"一次性数字"升级为"门禁断言"
- `CAP-044`：商业公会、贸易、运输（`docs/06-feature-matrix.md:57`）—— 该行的 706 / 759 /
  shipped 45,206 等数字由本批的基线钉住

### 非目标

- **不修 `world-sim`**。若基线漂移的原因是实现有 bug，本批只报告"基线 vs 实现差多少、疑似原因"，
  由主理人决定，不在本批改 `crates/**`。
- **不改历史文档**。JOB-0008 / JOB-0014 的 `verification.md`、`docs/06-feature-matrix.md` 里的
  数字一律不动；与实测的差异写进 `verification.md` §4。
- **不做参数扫描**。基线只钉一个点：`realistic_earth` / seed 1 / 1,000 being / 1,000 tick。
  跨 seed 的分布只在 `verification.md` 里作为容差理由的依据记录，不进基线、不进断言。
- **不进 `verify`**。1,000 tick × 4 跑约 1 分钟，属于慢门禁：提供 `just test-population`，
  但**故意不**挂进 `just verify`，也**故意不**进 `cargo test --workspace`。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
tools/dev/worldctl/src/**          （census 从 bin 里的单点工具搬成 lib 模块 + 薄 CLI 壳）
tools/dev/worldctl/tests/**        （新的 census 集成测试，8 being / 5 tick，快）
tools/dev/worldctl/Cargo.toml      （[[bin]] census —— 前一个单元已加，本批不动）
tests/population/**                （新建；独立 workspace，空 [workspace] 表隔离）
justfile                           （新增 test-population recipe）
jobs/JOB-0017-population-baseline/**
```

### Forbidden paths（即使相关也不改）

```text
crates/world-sim/**      crates/world-domain/**   crates/world-store/**
crates/app-api/**        crates/world-ai/**       crates/model-client/**
crates/fate-engine/**    crates/process-guard/**  apps/studio/**   assets/**
docs/**                  其他 jobs/** 的 verification.md / contract.md
```

## 4. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| A1 | `worldctl::census::run(&Parameters) -> Result<Report, ToolError>` 存在，`Report` 带 alive / births / deaths / 每地点死亡 / 每地点粮食 / transport 四计数 / `state_hash`，19 个字段与旧 JSON 键一一对应 | `tools/dev/worldctl/tests/census.rs` 断言字段与恒等式 |
| A2 | `census` 二进制是同一函数之上的薄壳：一个 JSON 对象进 stdout、错误进 stderr、退出码 0/1/2 | 同上测试（`CARGO_BIN_EXE_census`） |
| A3 | `tests/population/baseline.json` checked in，写明 `realistic_earth` / seed 1 / 1,000 being / 1,000 tick / spawn even / movement off / forage off，含两条臂的全部数字与哈希 | 文件本身 + `the_baseline_documents_the_ablation_it_claims` |
| A4 | 同 seed 两跑 `state_hash` **严格相等**（`assert_eq!`），且整份 `Report` 相等 | `two_runs_of_the_same_seed_are_bit_identical` |
| A5 | 两条臂的 alive / births / deaths / 每地点死亡 / transport 都落在**写明理由**的容差内 | `both_arms_stay_inside_the_committed_baseline_bands`（失败时逐条打印 measured / baseline / delta / band / 理由） |
| A6 | 基线漂移时 `just test-population` **非零退出**，且 recipe 注释写明实测耗时 | 假红 + 真红证据见 `verification.md` §3 |
| A7 | `tests/population` 不被 `cargo test --workspace` 捡到、不被 `boundary-check` 要求登记 | 空 `[workspace]` 表 + 实测证据 |
| A8 | 历史文档数字与实测的差异被如实报告，**不修改历史文档** | `verification.md` §4 |

## 5. 风险与已接受代价

- **代价 1（已知）**：基线钉的是**一个 seed 的一个点**。它能抓"行为变了"，不能抓"这个 seed 恰好
  特别"。跨 seed 的分布（seed 1–5 alive 674–852）说明单点不是总体，这一点写在 `verification.md` §5。
- **代价 2（已知）**：容差是**人选的**，不是统计推导的。每个 band 都附了实测锚点（±1% 队列变化、
  forage 通道开关、trade 开关），但锚点本身只有一个 seed。
- **代价 3（已知）**：`state_hash` 对**任何**上游常量重调都敏感（它哈希整个世界状态），所以
  基线哈希只作为**provenance 打印**，不做硬断言；硬断言的是"两跑相等"。
- **风险 1**：`tests/population` 是独立 workspace，意味着 `cargo test --workspace` 看不到它 ——
  收益是不拖慢常规门禁，代价是它只有 `just test-population` 会跑。已在 recipe 注释里写明。
