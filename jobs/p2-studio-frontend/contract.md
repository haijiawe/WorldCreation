# p2-studio-frontend 契约

> 本文件由委派 brief 派生，只记录本批的范围与判据；brief 原文见 lead 的派发说明。

## 1. 身份与状态

- job_id：`p2-studio-frontend`（非 JOB-* 前缀，见 `AGENTS.md` §5「批次目录命名」）
- 状态：ready
- owner：p2-studio-frontend（子代理）
- 开始日期：2026-11-27
- 依赖 job / 外部决策：无（纯前端，不依赖 `r8-water-storage`）
- 是否可与其他 job 并行：yes；原因：只写 `apps/studio/src/**` 与 `docs/11-open-work.md`，与 cargo target dir 零交集
- 并行时不会触碰的其他 owned paths：`crates/**`、`tests/population/**`、`justfile`、根 `package.json` 的 `dependencies`

## 2. 目标

在不碰任何 Rust、不改任何依赖、不手改生成物的前提下：(a) 用实证订正 `docs/11-open-work.md` 里已交付却仍标未做的行；(b) 判明宗教/习俗/体育三层 Studio 缺口的前端可做边界；(c) 判明 ESLint 进场是否越界。

### 对应 capability

- `CAP-080`（成长记录收集）：仅核对状态，不实现
- `CAP-118`（满意度）：不实现（属 P1 的 `app-api` 一路）
- JOB-0036 社会扩展三层（宗教/习俗/体育）：**只做前端可做性判定**

### 非目标

- 不实现宗教/习俗/体育的读模型（`crates/app-api` 属 P1 单一写点，本批一行不改）
- 不引入 ESLint/Prettier 依赖（见 `verification.md` §6 偏差）
- 不改任何既有断言
- 不改 `justfile`、不改根 `package.json` 的 `dependencies`/`devDependencies`

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
apps/studio/src/**                       （前端源码，含 *.test.tsx）
docs/11-open-work.md                     （只订正有实证的过期行）
jobs/p2-studio-frontend/contract.md
jobs/p2-studio-frontend/verification.md
```

### Forbidden paths（即使相关也不改）

```text
crates/**                                整个 Rust 侧（P1 与 r8 在改）
packages/contracts/src/generated/**      just generate 的产物
apps/studio/src-tauri/**                 Rust 侧，独立 workspace
tests/population/**                      lead 的地盘
justfile                                 整仓门禁唯一入口
package.json 的 dependencies             加 ESLint 需先 hand_back
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：**no**
- 说明：本批不新增任何 DTO。前端只读 `packages/contracts/src/generated/bindings.ts` 里已生成的类型。

## 4. 输入与约束

- 必读文档：`jobs/backlog-parallelism/analysis.md`（§2 并行组、§5 过期待办）、`docs/11-open-work.md` §3.2/§3.4/§3.7
- 相关 ADR：无
- 当前数据/快照版本：`SchemaVersion` 24（本批不碰）
- 不可违反的不变量：前端只依赖生成的 TS 契约；不改弱断言；注释一律中文
- 未决事项及采用的默认：ESLint 是否进场 —— 默认**不进场**，只出分析（见 §6 验收命令旁注）
- 安全能力：无新增能力
- 禁止引入的依赖/技术：ESLint、Prettier 及其插件

## 5. 设计摘要

- 模块与依赖边：`apps/studio/src/**` → `packages/contracts`（只读）
- 状态写者：无（纯读）
- 新命令/事件/proposal：无
- 失败与降级：不适用
- 性能规模与最坏输入：不适用
- 回滚方案：`docs/11-open-work.md` 的订正可逐条 revert；前端无代码改动则无需回滚

### 行为提取表（领域 job 必填）

本批不涉及领域行为，此表不适用。

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：不新增（本批未改前端代码，见 `verification.md` §6）
- 边界/失败：同上
- 确定性/golden：不适用（不改模拟行为）
- 回放/存档：不适用
- 权限/安全：不适用
- UI/E2E：不适用
- 性能（如有）：不适用

### 验收命令（从仓库根运行）

```text
pnpm -r test
pnpm -r lint
cargo run --quiet -p repo-map -- --out docs/agent-map.md
```

每项必须记录真实退出码；不能只写「全绿」。

### 完成定义

- `docs/11` 每条订正都有 `文件:行号` 实证，没实证的保持原文并注明未核实。
- 生成物零 diff（`packages/contracts/src/generated/**` 未触碰）。
- `verification.md` 已分列实测/推断/未验证/偏差/剩余风险。

## 7. 风险与恢复

- 主要风险：把「类型存在」当成「已交付」而误订正文档
- 失败检测：每条订正都要求「真实消费点」（调用方 / handler 注册 / 挂载点），不是类型定义
- 回滚步骤：逐条 revert `docs/11-open-work.md` 的对应行
- 备份/数据恢复：不适用
- 需要人工确认的门：ESLint 进场若被判定为不越界，仍需 lead 批准后才能改依赖

## 8. 交接

- 完成后哪些路径供下一 job 使用：`docs/11-open-work.md` 的订正后状态；宗教/习俗/体育三层的前端可做性结论
- 下一 job 入口：P1（`crates/app-api` 三个新视图）必须先跑 `just generate` 出 DTO，前端才能建面板骨架
- 若阻塞：blocker / evidence / unblock_condition / resume_trigger / owner_gate 见 `verification.md` §7
