# JOB-0074 验收记录 —— 右侧常驻的 Agent 栏

| 项目 | 内容 |
| --- | --- |
| 判定 | **completed** |
| 能力 | CAP-080 仍为 **partial**（本 job 关掉的是「审批没有常驻入口」这条 UI 缺口） |
| 提交 | `d23c169` |
| 规模 | `11 个文件，+1,350 / −7` |
| 起始 | `30de944` |
| 环境 | Windows / Rust 1.96.0 / Node 24.21.0 / pnpm 9.15.0 |

## 1. 交付物

### 1.1 文件

| 文件 | 改前 | 改后 | 说明 |
| --- | ---: | ---: | --- |
| `apps/studio/src/agent/AgentDock.tsx` | — | 19,157 B / 484 行 | 新增，栏本体 |
| `apps/studio/src/agent/AgentDock.test.tsx` | — | 10,893 B / 289 行 | 新增，13 条测试 |
| `apps/studio/src/App.tsx` | 16,110 B | 16,204 B | 挂载 `<AgentDock>` 于页面三元之外 |
| `apps/studio/src/App.test.tsx` | 16,703 B | 16,965 B | 六处 `<App>` 渲染补 `approvalsClient` 替身 |
| `apps/studio/src/styles.css` | 22,547 B | 28,651 B | 网格布局 + `.dock*` 全量样式 |

Rust 侧 **一行未改**。

### 1.2 栏里有什么

四段，全部只报事实：

1. `agent-dock-ai` —— 模型与开关：`enabled` / `mode` / `model_id` / `queued` / `in_flight`，以及「启用 AI / 关闭 AI」按钮。
2. `agent-dock-queue` —— 待审批，最多摊开 `DOCK_PENDING_ROWS = 3` 条，每行可批准或带闭集原因驳回，另有「完整队列」跳到审批页。
3. `agent-dock-submit` —— 复用 `ApprovalsSubmitForm`，就地入队一条请求。
4. `agent-dock-scope-note` —— 明写这一栏做不到什么：「没有对话、没有正在思考」。

## 2. 行为证据

十三条测试全部通过，逐条对应不变量：

| 测试 | 钉住的不变量 |
| --- | --- |
| `mount 各读一次` | 不轮询：挂载只发一次 `approval_list` + 一次 `ai_status` |
| `空队列与读不出来长得不一样` | 空队列（`agent-dock-queue-empty`）与读失败（`agent-dock-error`）是两种状态 |
| `队列读不出来给原因词` | 失败显示 `details.reason` 而不是 0 |
| `批准只发 decision 不带原因` | 批准路径不得带 `reason` 字段 |
| `驳回必须带闭集原因` | 驳回一定带 `DENIAL_REASONS` 里的值 |
| `裁决完立刻重读` | 写动作后重读，不靠定时器 |
| `提交回执说入队不是已批准` | 队列授权 ≠ 放行 |
| `写动作失败显示原因` | 同上，写路径也要原因词 |
| `折叠再展开` | 折叠态只是收窄，不卸载、不重读 |
| `AI 开关发送反值` | 发送的是当前值的反面，不是当前值 |
| `无 onOpenApprovals 不给死按钮` | 没有跳转能力就不渲染按钮 |
| `有则能跳` | 有回调就能跳到审批页 |
| `最多摊开三条` | `DOCK_PENDING_ROWS = 3` |

## 3. 界面证据（真跑，不是快照）

演示世界的读数是真实数据：`worldctl new --seed 3 --archetype realistic_earth` + `worldctl tick --ticks 4000` + `worldctl save`（schema 7），
宿主以 `WORLDCREATION_DATA_DIR=D:\WorldCreation\.tmp\demo-data` 启动。

截图里可见：tick 4000 / revision 4000、生灵 767 存活共 771、地点 18、日历第 1 年第 166 天；
右栏顶部「模型与开关：AI 已关闭 / disabled / 未接模型 / 队列 0 / 在飞 0」，其下「待审批 0 · 完整队列」以及「没有待审批的请求。队列是空的，不是读不出来」。

证据文件：`.tmp/demo-shots/20-final.png`（1600×1000）。

## 4. 门禁

| 命令 | 结果 |
| --- | --- |
| `pnpm -C apps/studio exec tsc --noEmit` | exit 0 |
| `pnpm -C apps/studio exec vitest run` | **39 files / 524 passed**（改前 38 / 511，+1 文件 +13 测试） |
| `pnpm -C apps/studio build` | `dist/assets/index-BpxILVzI.css` 18.20 kB、`index-C7JOqtuI.js` 468.31 kB |
| `cargo test --manifest-path apps/studio/src-tauri/Cargo.toml` | **41 passed**（与改前一致） |
| `just verify` | 见 §4.1 |

### 4.1 `just verify`

| 步骤 | 结果 |
| --- | --- |
| `just setup-check` | python 3.14.5 / ruff 0.16.3 |
| `just check-generated` | 生成物未改动，OK |
| `just check-boundaries` | `modules=26 packages=23 dependency_edges=50 files_scanned=639 violations=0` |
| `just check-assets` | `dataset_version=1 listed_files=8 json_files=8 bytes_verified=98354 violations=0` |
| `just kernel-vectors` | `OK (3418 bytes, 44 vectors)` |
| `just world-golden` | `matches the generator (234 vectors, 33 archetype/seed worlds)` |
| `packages/contracts` | 1 file / 27 passed |
| `apps/studio` | **39 files / 524 passed** |
| `just test-python` | **689 passed in 14.22s** |

`just verify` 最终 **exit 0**。

## 5. 三条偏差（都是我先写错、后来改的）

1. **`.studio` 去掉了 `max-width: 1280px`。** 第一版保留原来单栏的宽度上限，1600 宽的窗口里栏落在 1075–1395 px，右边留一整条纯黑。用户要的是「右边固定」，栏必须贴窗口边缘，所以宽度上限改成由窗口决定。
2. **栏内审批表单从两列改单列。** `approvals__form-grid` 原本是 `repeat(auto-fit, minmax(150px, 1fr))`，22rem 里能挤下两列，但会撑出横向滚动条；同时标签与控件原本同行排列（「工具 echo」读起来像一句话），改为上下排列。
3. **`App.test.tsx` 补替身而不是放宽断言。** 栏常驻后一挂载就调生产 `approval_list`，三条 `expect(invokeMock).not.toHaveBeenCalled()` 因此变红。改法是给六处 `<App>` 渲染注入空队列的 `createStubApprovalClient()`——空队列是真实状态，断言强度不变。

## 6. 一条环境事实（此前误判过，记在这里）

**debug 版宿主不嵌前端产物，它连 `devUrl`。** `apps/studio/src-tauri/tauri.conf.json` 的 `build.devUrl` 是 `http://127.0.0.1:1420`，
debug 构建启动后窗口直接去拉这个地址；没有 vite dev server 时窗口里是「无法访问此页面 / ERR_CONNECTION_REFUSED」，看起来就是一片黑。

我一度判定「二进制里搜不到 `index-C7JOqtuI.js`，所以前端没嵌进去」——**这个判据是错的**：tauri 把前端资源压缩后嵌入，
文件名不以明文出现，ASCII 搜索得 False 不能证明没嵌入。`cargo clean -p studio-host` 重编后仍然 False，正好反证了这一点。

正确的两条入口：

- 开发看效果：先 `pnpm -C apps/studio exec vite --port 1420 --strictPort`，再启动 debug 宿主；
- 独立运行：构建 release（`cargo build --release` 或 `tauri build`），此时才走 `frontendDist: "../dist"`。

## 7. 未验证

1. 真实 IPC 端到端（本机环境下无法在无头驱动里点按钮；截图只能证明渲染与读路径）。
2. 审批过期（`expire_due` 没有命令）。
3. 待审批条目超过 3 条时的滚动与「完整队列」跳转（测试用替身覆盖了渲染，未用真实队列验证）。
4. 窄窗口（< 960 px）下的栏折叠行为——`minWidth` 是 960，未在更窄处实测。
5. 用户 m21127 报的「滚动时整窗变黑一次」仍未定性；本 job 期间未复现，且它与「debug 连不上 devUrl」是两件事。

## 8. 与前序 job 的关系

- **JOB-0067**（审批与成长面板）建立了 `ApprovalsPanel` 与 `ApprovalsSubmitForm`，本 job 直接复用表单，不复制一份。
- **JOB-0061（C3）** 提供了 `approval_submit/list/decide` 三条命令与 `agent.sqlite` 持久化；本 job 没有新增命令，只是把既有的三条搬到常驻栏。
- **JOB-0059/0060** 的五个 `world_layer_view` 面板在左列；右栏的加入让 `.studio` 从单栏变成两行网格，`.studio__nav` 跨两列。

## 9. 结论

栏已常驻、可裁决、可入队、可折叠，且每一格都对应一次真实 IPC 读。它**不假装**有对话，因为宿主确实没有那条命令。
CAP-080 仍记 partial：反思回路、quality 实测、叙事日志上限都还没做。
