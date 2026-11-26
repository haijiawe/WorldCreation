# JOB-0089-projection-page-cost-and-ui-states 验收

## 1. 结果

完成（completed）。三件事都落地并被真实入口验证过：

1. `event_feed` 取一页不再无条件对整条语料排序。语料已按 `(tick, sequence)` 升序时（正常世界的追加序）直接反向迭代；只有交错语料（导入/重放的样本）才退回旧的全量排序。**20 万条语料、`limit=500` 一页：97.00 ms → 5.63 ms；5 万条：20.41 ms → 2.82 ms**（debug 构建，5 次取最小）。
2. `.button:disabled` 在全站可辨：降透明度到 0.5、`cursor: not-allowed`、悬停不再变强调色。改前全站只有 `.dock__icon:disabled` 与 `.world-selector__select:disabled` 有禁用样式，`.button` 一条都没有。
3. 时间窗三处观感：读数回到「时间窗」标签旁（改前被 `space-between` 推到面板最右，且被 `flex` + `gap` 拆成七八截）、0 条的空桶不画柱子（改前 `min-height: 2px` 留一根短横）、均匀分布的一排满高柱靠 2px 缝分隔（改前 1px 糊成一整条色块）。

同时回答了「地图与事件要不要换编程语言」：**不用**。重活已经在 Rust 里；浏览器侧的天花板是 DOM 节点数（1600 区 17,622 个节点、首帧 274 ms），不是语言。详见 §8。

## 2. 变更清单

| 路径 | 类型 | 说明 |
|---|---|---|
| `crates/app-api/src/projection.rs` | 改 | `event_page` 加升序快路径；新增私有 `is_ascending_by_key` |
| `crates/app-api/tests/projection.rs` | 改 | 新增 `event_feed_ascending_fast_path_returns_the_same_rows_as_sorting`（该文件 20 → 21 条） |
| `apps/studio/src/styles.css` | 改 | `.button:hover` → `:hover:not(:disabled)`；新增 `.button:disabled` |
| `apps/studio/src/map/map.css` | 改 | 读数改行内流、head 改 `flex-start`、空桶 `--empty`、柱色 `border-strong`、缝 1px→2px、滑块禁用态 |
| `apps/studio/src/map/MapTimeline.tsx` | 改 | 0 条的桶加 `map-timeline__bar--empty` |
| `jobs/JOB-0089-projection-page-cost-and-ui-states/contract.md` | 新增 | 契约 |
| `jobs/JOB-0089-projection-page-cost-and-ui-states/verification.md` | 新增 | 本文件 |

零契约改动：`ProjectionRequest` / `EventRow` / `bindings.ts` / `FROZEN_PROJECTION_VIEWS` 一字未动。零 `world-sim` 改动，SchemaVersion 仍 9，金样与六臂基线不需要重钉。

### 契约之外的两处判断

1. **不做 `ProjectionRequest` 的服务端时间/地点过滤**。§5.3 的请求形状是冻结的，而前端实测 20 万条筛一遍 10–15 ms，仍在 60fps 边界内——为它解冻 wire 形状是拿契约换边际收益。记入「下一步」，不是「已完成」。
2. **不假设语料恒为升序**。`is_ascending_by_key` 每页 O(n) 检查一遍，不升序就退回排序。理由：正常世界是追加序，但导入与重放的样本可能交错，猜错会静默改变分页顺序。

## 3. 实测证据

### 3.1 环境

- 仓库 `D:\WorldCreation`，Windows，`.tmp/target-main` 作为 `CARGO_TARGET_DIR`
- 起始 HEAD `45fb68c`（JOB-0088 绑定提交）
- git 2.56.1（`E:\Tools\PortableGit`）

### 3.2 后端性能（`crates/app-api/tests/tmp_bench_events.rs`，临时探针，测完已删）

方法：把 `fixture()` 的语料复制成 5 万 / 20 万条，`limit=500`，每档跑 5 次取最小值，先做一次热身。`projection_query` 与直接调 `event_page` 两条口径都量，取 `event_page` 的数字（不含 IPC 与序列化）。debug 构建。

| 语料 | 路径 | 5 次最小 |
|---|---:|---:|
| 50,000 | 全量排序（旧） | 20.41 ms |
| 50,000 | 升序快路径（新） | 2.82 ms |
| 200,000 | 全量排序（旧） | 97.00 ms |
| 200,000 | 升序快路径（新） | 5.63 ms |

加速比 7.2×（5 万）/ 17.2×（20 万）。剩余成本主要是每行 `event_row` 的两次 `place_name` 哈希查找与 `summary_text` 的 `format!`，与语料规模无关，只与 `limit` 有关。

### 3.3 前端筛选（真实纯函数，`src/tmp-bench.test.ts`，临时探针，测完已删）

V8 下 10 次取最小：

| 事件数 | `tickRange` | `bucketCounts(32)` | `bucketBounds(32)` | `eventsInWindow`(1%) | `filterEventsByPlace`(2 个 id) |
|---:|---:|---:|---:|---:|---:|
| 5,000 | 0.27 ms | 0.39 ms | 0.01 ms | 0.27 ms | 0.08 ms |
| 50,000 | 2.76 ms | 3.70 ms | 0.01 ms | 2.41 ms | 0.76 ms |
| 200,000 | 10.78 ms | 14.74 ms | 0.00 ms | 9.83 ms | 3.46 ms |

线性，且 20 万条下最贵的一项 14.74 ms 仍在 60fps（16.7 ms）边界内。成本主要是每行 `BigInt` 解析与比较——**不是语言问题**，换成 TS 之外的任何语言做同样的事也还是「每行解析字符串」。

### 3.4 浏览器 DOM 规模（`apps/studio/bench-map.html` + `bench-map.tsx`，临时壳，测完已删）

真实 Chromium（Edge 通过 CDP 驱动），`WorldMap` 挂 n×n 网格、`flushSync` 渲染后量，1440×900：

| 网格 | 区域数 | DOM 节点（`#bench-root *`） | 挂载 | 首帧 |
|---:|---:|---:|---:|---:|
| 12×12 | 144 | 1,606 | 25.0 ms | 80.4 ms |
| 24×24 | 576 | 6,358 | 53.0 ms | 118.7 ms |
| 40×40 | 1,600 | 17,622 | 116.9 ms | 274.3 ms |

节点数与区域数近似线性（约 11 节点/区），时间随节点数超线性增长。截图 `.tmp/preview/bench-12.png` / `bench-24.png` / `bench-40.png`。

### 3.5 界面取证（真实浏览器 + 真实组件与样式表）

一次性预览壳 `apps/studio/timeline-preview.html` + `timeline-preview.tsx`（**已删除**），挂真实 `MapTimeline` 与真实 `.button`：34 条聚簇事件、200 条均匀事件、可用/禁用两颗按钮。CDP 以 `Emulation.setEmulatedMedia` 钉 `prefers-color-scheme` 后截图。

量测探针（`.tmp/probe-bars.js`，通过 CDP `Runtime.evaluate`）读数：

- `.map-timeline__bars` 高度 34px、共 64 根柱、非零柱 5 根
- count=12 的柱：`h:33 w:31 bg:rgba(84,60,40,0.16)`（亮）/ `rgba(255,230,200,0.16)`（暗）
- 0 条的桶：`h:0 w:31 bg:rgba(0,0,0,0)` —— 改前是 `h:2`

截图：`.tmp/preview/v16-timeline-light.png`、`v16-timeline-dark.png`（修复前）、`v17-*`、`v18-timeline-light.png`、`v18-timeline-dark.png`（最终，亮暗各一）。

视觉核对：读数「时间窗 全部时间 · 命中 34 / 已加载 34 条」单行紧随标签；200 条均匀数据下 32 根柱有 2px 缝、读得出刻度；禁用按钮明显变淡且悬停不变色。

### 3.6 门禁

| 命令 | 结果 | 关键输出 |
|---|---|---|
| `cd apps/studio; npx tsc --noEmit -p tsconfig.json` | exit 0 | `TSC_EXIT=0` |
| `npx vitest run --reporter=dot` | exit 0 | `Test Files 79 passed (79)` / `Tests 1161 passed (1161)`，13.49 s |
| `python tools/dev/ui-class-check.py` | exit 0 | `ui-class-check: OK (858 css classes, 736 jsx tokens, 0 orphans, 0 dead blocks)`（改前 857 / 735），`CLASS_EXIT=0` |
| `cargo test -p app-api --test projection` | exit 0 | `21 passed; 0 failed` |
| `just verify` | exit 0 | 工作区 **189 段 / 3,436 passed / 0 failed / 9 ignored**（JOB-0088 为 3,435，+1 就是新的快路径等价性用例）、contracts 27、studio **79 文件 / 1,161**、python **689 passed in 19.22 s**、`check-generated: OK`、`kernel-vectors: OK (3418 bytes, 44 vectors)`、`world-golden: matches the generator (234 vectors, 33 archetype/seed worlds)`、`ui-class-check: OK (858 / 736 / 0 / 0)`；日志 `.tmp/verify-0089.log`，末行 `VERIFY_EXIT=0` |

第一次 `just verify` 是 exit 1，原因是新增测试未格式化（`just lint` 里的 `cargo fmt --check` 报出 `ascending.narrative.events.iter().map(EventEnvelope::sequence)` 那段）。跑 `cargo fmt --all` 后 `git status` 显示没有额外文件被格式化，重跑后见上表。**这不是「改了断言换绿灯」**：格式化不改语义。

## 4. 行为覆盖

| 契约里的可观察行为 | 覆盖方式 | 结果 |
|---|---|---|
| 升序语料取一页与排序结果逐行相同 | `event_feed_ascending_fast_path_returns_the_same_rows_as_sorting`，`limit` 1/2/3/10 四档 | 通过 |
| 交错语料仍按 `(tick desc, sequence desc)`、分页不重不漏 | 既有 `event_feed_paging_follows_the_same_order_without_duplicates` 等 20 条 | 通过 |
| 新测试「在旧代码上会失败」不成立（旧代码无快路径概念） | 改为等价性判据：先断言 fixture 与原语料的行序**不相等**（保证 fixture 确实交错，否则测试空转），再逐档比对两条路径 | 通过 |
| `.button:disabled` 可辨 | CDP 截图（亮暗两版）+ 视觉核对 | 通过 |
| 读数紧跟标签、空桶不画柱、均匀分布靠缝分隔 | CDP 量测（`h:0` / `h:33` / `gap:2px`）+ 截图 | 通过 |

## 5. 确定性与恢复

- 本批不动 RNG、tick 顺序、快照格式、SchemaVersion。
- `kernel-vectors` 44 向量与 `world-golden` 234 向量 / 33 世界零 diff（`just verify` 内含）。
- 六臂基线不需要重钉（零 `world-sim` 改动）。
- 回滚：`git revert` 单条提交，无数据迁移。

## 6. 偏差

无偏差。

（说明一处自我修正：临时探针 `crates/app-api/tests/tmp_bench_events.rs` 与 `apps/studio/src/tmp-bench.test.ts` 在 `.tmp` 被忽略、在 `src` 的会被 `just lint` 与 `tsc` 看到，所以在跑门禁前就删了；三个临时文件 `bench-map.html` / `bench-map.tsx` / `timeline-preview.*` 也已删除。证据留在 `.tmp/preview/` 的截图里。）

## 7. 未验证与风险

- **真实 Tauri 宿主未跑**。所有界面证据来自真实组件 + 真实样式表 + 一次性预览壳 + CDP，不是打包后的应用。宿主里 `invoke` 可用时的数据形状差异可能暴露本次没看到的问题。
- **服务端时间/地点过滤未做**。事件分区仍然只能筛「已加载的那一页行」，界面文案保持「命中 X / 已加载 Y 条」。要做需要解冻 §5.3 的请求形状。
- **审批页 h1 与面板 h2 重复**（页面标题「审批队列」与面板标题同名、副标题与面板内说明同句）。属 JOB-0079 的 IA 范围，本批只记录。
- `event_page` 的剩余每行成本（两次 `place_name` 哈希查找 + `format!`）未优化。`limit` 500 时约 2–3 ms/页，可接受。
- 性能数字来自 debug 构建。release 下两条路径都会更快，但**加速比主要来自「不排序」这个算法差异**，不会因构建配置消失。

## 8. 安全与性能

- 权限面：无变化。`event_feed` 仍是只读投影，不写任何文件、不新增 IPC 命令。
- 最坏输入：20 万条交错语料仍走全量排序（O(n log n)），即旧行为，不会退化得比改前更差。
- 内存：快路径不再为每页复制整条语料（`collect` 到 `Vec<&EventEnvelope>`），20 万条时省 1.6 MB 临时分配与一次全量排序的写放大。
- **为什么不用换编程语言**：三张表合起来说明——①前端筛选 20 万条 10–15 ms（BigInt 解析，线性）；②浏览器侧 1600 区 17,622 节点、首帧 274 ms，瓶颈是 DOM 节点数与样式重算；③后端一页 97 ms 的大头是「每页对全语料排序」，属算法问题，已在 Rust 里修掉 17×。换语言既不减少 DOM 节点，也不改变「每行解析字符串」这步；真要继续提速，手段是虚拟滚动/Canvas 重绘地图与把 `BigInt` 比较换成等长十进制字符串比较，都不是换栈。

## 9. 关闭

- 完成定义全部满足。
- 验收记录已绑定提交：36d9487（10 个文件，+399 / −13（10 files changed, 399 insertions(+), 13 deletions(-)））
- 后续入口：服务端事件过滤需先解冻 `docs/05` §5.3；审批页标题重复归 JOB-0079。
