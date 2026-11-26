# JOB-0083 审批页标题去重与节奏收尾

状态：已交付（2026-11-21）
能力判定：**不推进能力账本**——本批只改界面结构与尺寸，不新增命令、不改投影、不改世界状态。

起始 HEAD：`c72f920`
回滚点：`c72f920`（`git reset --hard c72f920` 后重跑 `tsc` / `vitest` / `ui-class-check` 即回到本批之前）

## 本 job 解决的 N 件事

| # | 问题 | 判据 |
|---|---|---|
| 1 | 审批队列页一屏两个同名标题：页面 `h1`「审批队列」+ 面板 `h2`「审批队列」，副标题与面板 `panel__note` 是同一句话 | 页面渲染后「审批队列」文本恰好出现 1 次、「进程级队列」1 次、`h2` 0 个；面板单独渲染时仍有自己的 `h2` |
| 2 | JOB-0082 留下的 `.ds-stat--hero` 没做：一屏所有读数等重，驾驶舱没有主数字 | 顶栏 tick 读数值 22px / 600（`--text-2xl`），世界名读数仍 16px（`--text-md`） |
| 3 | `world.css` 散着 10px / 14px / 18px 这类半档间距，相邻卡片差 1–2px；`minmax()` 写死 px，用户放大字号时轨道不跟着长 | 间距属性只剩 `var(--space-N)` 与 1/2/3/6px 发丝级；轨道用 rem |
| 4 | `--elev-1` 是「`0 1px 2px` 细描边式投影」，在暖纸底上像一圈脏边 | 改成低透明度 + 大模糊 + 负扩散（`0 2px 10px -6px`），两套皮肤同形制 |

## 不可违反的不变量

1. 标题归页面：面板不许在两个同名标题里再画一个 `h2`；但也不能直接删掉面板标题——面板被单独渲染（测试、别处嵌入）时必须自洽。
2. 去重是**条件行为**，不是删代码：`titled` 默认 `true`，只有页面传 `false`。
3. 主读数一屏只有一个：`--hero` 只允许出现在顶栏 tick 上，不许第二处。
4. 间距收敛只动 `world.css` 的 `margin` / `padding` / `gap`，不动字号、颜色、圆角、断点。
5. 发丝级（1/2/3/6px）保持 px：它们是视觉修正，不在阶上是刻意的（见 `tokens.css` 间距段注释）。
6. 不新增依赖、不碰 Rust、不改 IPC 契约、不改任何断言强度。
7. 注释与文档一律中文。

## 不属于本 job

- 可点击卡的 `hover translateY(-1px)`：本仓可点的东西都是 `button`（WorldTabs / WorldPulse / LayersSection / BeingListPanel / panelStates），没有「可点击的卡片」这个落点；硬加等于给按钮做卡片位移，是假的手感。理由记在 verification §7。
- 其它页面（媒体 / 星图 / 应用信息 / 状态页）的间距收敛：它们各自有自己的散数，需要单独一批 + 单独截图。
- 审批页更深的 IA 问题（裁决区与筛选区在同一张面板里混排）。

## 验收命令

```powershell
cd apps/studio; npx tsc --noEmit -p tsconfig.json     # 期望 exit 0
cd apps/studio; npx vitest run --reporter=dot         # 期望 69 文件 / 984 passed
cd .; python tools/dev/ui-class-check.py              # 期望 690 类 / 581 token / 0 孤儿 / 0 死样式
```

## 写作用域

`apps/studio/src/{App.tsx,approvals/ApprovalsPage.tsx,approvals/ApprovalsPanel.tsx,approvals/ApprovalsPage.test.tsx,theme/tokens.css,theme/widgets.css,pages/world.css}` + 文档（`docs/03`、`docs/07`、`README.md`）+ 本 job 目录。

## 完成定义

四条判据都在真实页面上取证（截图 + 探针量测），门禁三条 exit 0，文档与 `README` 各记一段，verification 九节齐全且提交哈希已绑定。
