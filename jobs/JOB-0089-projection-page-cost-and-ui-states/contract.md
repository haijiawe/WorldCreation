# JOB-0089-projection-page-cost-and-ui-states 契约

## 1. 身份与状态

- job_id：JOB-0089
- 状态：completed（2026-11-22；本契约与实现同批落盘，理由是范围小、可观察结果先定、验收在 verification 里逐条对）
- owner：mobai
- 开始日期：2026-11-22
- 依赖 job / 外部决策：JOB-0088（时间窗与地点筛选的界面来源）；docs/07 §4 的 §5.3 冻结投影契约
- 是否可与其他 job 并行：yes；原因：只改 `event_page` 内部的取数路径与三处界面样式，不动 DTO、不动 schema
- 并行时不会触碰的其他 owned paths：`crates/world-sim`、`packages/contracts`、`apps/studio/src/pages/world` 的业务逻辑

## 2. 目标

让 `event_feed` 取一页的开销与语料是否已排序无关地降下来，并让三处界面状态可辨：

1. 语料已升序时，取一页不再对整条语料排序（20 万条语料、500 行一页：97 ms → 5.6 ms）。
2. `.button:disabled` 在全站可辨：禁用按钮降透明度、保留 `cursor: not-allowed`、悬停不再变强调色。
3. 时间窗三处观感：读数回到标签旁、0 条的空桶不画柱子、均匀分布不再糊成一整条色块。

### 对应 capability

- `CAP-022`：编年史、时间线、世界记忆投影——本批只改它取一页的成本，不改 wire 形状与顺序。
- 界面三条无独立 CAP，归 `docs/07` §5 视觉与交互基线。

### 非目标

- 不做 `ProjectionRequest` 的服务端时间/地点过滤：§5.3 的请求形状是冻结的，且前端实测 20 万条筛一遍 10–15 ms，不值得为它改 wire。
- 不改 `event_feed` 的行序、游标语义、`limit` 上限（§5.3 规则 9 不变）。
- 不引入虚拟滚动或 Canvas 重写地图。
- 修 approvals 页 h1/h2 重复（属 JOB-0079 的 IA 范围），只在 verification 里记录。

## 3. 范围与所有权

### Owned paths

```text
crates/app-api/src/projection.rs
crates/app-api/tests/projection.rs
apps/studio/src/map/map.css
apps/studio/src/map/MapTimeline.tsx
apps/studio/src/styles.css
```

### Forbidden paths

```text
crates/world-sim/**
packages/contracts/**（含 generated/bindings.ts）
apps/studio/src/pages/world/**
docs/05-*.md（§5.3 冻结契约正文）
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：no
- 说明：`ProjectionRequest`/`EventRow` 一字未改，`bindings.ts` 无需重生成，`FROZEN_PROJECTION_VIEWS` 不动。

## 4. 输入与约束

- 必读文档：`docs/07` §4（投影协议）、`docs/05` §5.3（冻结契约）
- 当前数据/快照版本：SchemaVersion 9（本批不动）
- 不可违反的不变量：
  1. `event_feed` 行序仍是 `(tick desc, sequence desc)`，分页不重不漏。
  2. 快路径与排序路径对同一语料必须产出逐行相同的结果。
  3. 界面不新增硬编码颜色；禁用态用透明度，不新造令牌。
- 未决事项及采用的默认：语料是否恒为升序——不假设，运行时检查一遍，不升序就退回排序。
- 安全能力：无权限面变更。
- 禁止引入的依赖/技术：不引入排序/虚拟化库。

## 5. 设计摘要

- 模块与依赖边：`event_page`（`crates/app-api/src/projection.rs`）→ `is_ascending_by_key`（同文件私有助手）。不新增跨 crate 依赖。
- 状态写者：无（纯读）。
- 新命令/事件/proposal：无。
- 失败与降级：语料不升序 → 全量排序（旧行为），行为等价，只损失性能。
- 性能规模与最坏输入：20 万条语料、`limit=500`；最坏仍是 O(n log n)（交错语料）。
- 回滚方案：`git revert` 单条提交即可，无数据迁移。

### 行为提取表

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `event_page` 每页 `collect` + `sort_by` 整条语料 | 每页 O(n log n)，n 为全语料 | 先 O(n) 判断是否升序；升序则反向迭代，不复制不排序 | `event_feed_ascending_fast_path_returns_the_same_rows_as_sorting` |
| `event_feed_paging_follows_the_same_order_without_duplicates`（交错 fixture） | 交错语料仍按 `(tick desc, sequence desc)` | 同上，走排序路径 | 既有 20 条 projection 测试全绿 |
| `MapTimeline` 读数用 `flex` + `gap` | 一句读数被拆成七八截 | 改普通行内流 | 预览页 CDP 量测 + 截图 |
| `.map-timeline__bar` `min-height: 2px` | 0 条的桶也留一根短横 | 空桶加 `--empty`，`min-height: 0` 且透明 | 预览页量到 0×31 与透明 |
| `.button` 无 `:disabled` 规则 | 禁用按钮与可用按钮同貌，悬停还变强调色 | `.button:disabled` 降透明度 + `not-allowed`；`.button:hover:not(:disabled)` | 预览页截图（亮暗两版） |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：`cargo test -p app-api --test projection` 21 条（含新增快路径等价性）。
- 边界/失败：交错语料仍走排序；`limit` 1/2/3/10 逐档对照。
- 确定性/golden：本批不动 RNG/tick 顺序，`kernel-vectors`/`world-golden` 应零变化。
- 回放/存档：不涉及。
- 权限/安全：不涉及。
- UI/E2E：预览壳挂 `MapTimeline`（34 条聚簇 + 200 条均匀 + 禁用按钮），亮暗两版 CDP 截图 + `getBoundingClientRect` 量测。
- 性能：临时计时探针量 `projection_query`（5 次取最小），升序 vs 交错 × 5 万/20 万条。

### 验收命令（从仓库根运行）

```text
just check-generated
just check-boundaries
just lint
just test
just verify
```

### 完成定义

- 六条验收命令真实退出码记入 verification。
- `bindings.ts` 无 diff；golden 无 diff。
- 新增测试在无修复的旧代码上会失败（快路径用例对旧代码无意义，故以「交错/升序双路径等价」为判据）。
- 未完成项保留为后续（approvals 页标题重复）。

## 7. 风险与恢复

- 主要风险：升序判断写成「只看 tick」会让 sequence 乱序的语料走错路径。
- 失败检测：等价性测试用交错 fixture（`fixture()` 的追加序是 2,0,3,1）与升序副本逐档对照。
- 回滚步骤：`git revert <commit>`。
- 备份/数据恢复：无状态改动。
- 需要人工确认的门：无。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`event_page` 快路径；`is_ascending_by_key` 可在别处复用。
- 下一 job 入口：事件流若要服务端过滤，需先解冻 §5.3 请求形状。
- 若阻塞：不适用。
