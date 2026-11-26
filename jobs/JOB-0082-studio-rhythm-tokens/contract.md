# JOB-0082 — Studio 节奏层：字号档、页头小标、读数卡分层、动效曲线

状态：completed
起始 HEAD：`bfaa884`（JOB-0081 已绑定）
回滚点：`bfaa884`
能力判定：**不推进能力账本**。这是视觉节奏层的可逆实现细节（AGENTS.md 第 47 行「可逆实现
细节……可在 job 中决定并记录」），不改变任何契约、状态或数据。

## 1. 本 job 解决的四个问题

| # | 问题 | 来源 |
| --- | --- | --- |
| 1 | 读数卡的主读数与次读数同字号（都是 15px / 400）——一屏五张卡，眼睛没有落点 | 换皮后世界页实拍 `.tmp/preview/v8-light.png` |
| 2 | 五个页面的页头直接从 h1 开始，缺「这是哪一类页面」的小标；参考项目 Mino 用 eyebrow 承担这个角色 | Mino 的 `docs/UI-UX-说明书.md`（11px / 800 / 0.18em） |
| 3 | 读数卡底色是就地手搓的第五种底（`color-mix(in srgb, panel 88%, bg)`），与 `--color-inset` 同值但不共源 | `apps/studio/src/pages/world.css` |
| 4 | 全站过渡只有时长没有曲线（只有 `--duration-fast: 120ms`，没有 easing 令牌），判词换态瞬切 | `apps/studio/src/theme/tokens.css` 动效块 |

参考项目的取舍是**搬手感不搬系统**：Mino 没有字号阶、没有间距阶、圆角一物一值、反馈全靠
toast。本 job 只搬三样能量化的东西——一个 22px 读数档、一条页头小标、两档时长加一条曲线。

## 2. 不可违反的不变量

1. **只加档，不改比例**：字号阶新增 `--text-2xl: 1.375rem`（22px），既有档位一律不动。28px
   已经被页面 h1 与世界页判词占住，Mino 的 34px `.stat` 直接搬过来会与 h1 抢第一眼。
2. **小标是标签不是标题**：`.studio__kicker` 用 `<p>`，不新增 heading——否则屏幕阅读器会
   把「观测」「治理」读成章节，页面大纲多出五个空章。
3. **不为节奏动语义色与对比度**：JOB-0081 的六个对比度修正不得回退；橙色只留给判词与强调链接，
   小标用 `--color-muted`。
4. **底色回到唯一来源**：读数卡底色用 `--color-inset`，组件里不再手搓 `color-mix`。
5. **时长必须配曲线**：新增的 `--duration-base: 180ms` 配 `--ease-out`；`prefers-reduced-motion:
   reduce` 由 `styles.css` 末尾那段 `!important` 全局兜底覆盖，新过渡无需另写。
6. **不留死样式**：新增类必须在 JSX 里有调用点。`ui-class-check` 的 0 孤儿是门禁，不是目标。
7. **不碰 Rust、不碰 IPC 契约、不改信息架构**：审批页「页面 h1 与面板 h2 同名」仍是 IA 缺陷
   （JOB-0079 的范围），本批只记录。
8. **注释与文档一律中文**，提交说明中文。

## 3. 不属于本 job

- P1 未做项（专家列为第二波）：`world.css` 里的散数（`minmax(220px,320px)`、`10px 12px`、
  `6px 14px`、`3px 12px`，其中 10px 不在间距阶上应改 12）、可点击卡片的 hover 微位移、
  `.ds-stat` 的 `--hero` 修饰（必须同批改一个调用点，否则 `ui-class-check` 判死样式）、
  `--elev-1` 往低透明度大 blur 调。
- 审批页的 h1/h2 重复、真实 Tauri 窗口截图、设置页与语言切换。

## 4. 验收命令

```text
cd apps/studio; npx tsc --noEmit -p tsconfig.json
cd apps/studio; npx vitest run --reporter=dot
python tools/dev/ui-class-check.py
```

Rust 侧门禁本批**未运行**：`git diff --name-only` 全为 `.tsx/.ts/.css`，`.rs` 一字未改。

## 5. 写作用域

- 前端：`apps/studio/src/**`（`theme/tokens.css`、`styles.css`、`pages/world.css`、
  `state/state.css`，以及五个页头组件）。
- 文档：`docs/03-implementation-plan.md`、`docs/07-studio-ui-and-projection.md`、`README.md`、
  `jobs/JOB-0082-*/`。
- 截图与探针留在 `.tmp/`（已 gitignore），不入库。

## 6. 完成定义

- 字号阶有 22px 档，且读数卡首行实测为 16px / 600、次行 15px / 400。
- 五个页头都有小标，实测 12px / 600 / 0.12em / `--color-muted`。
- 读数卡底色来自 `--color-inset`（探针读到 `color(srgb 0.9908 0.9820 0.9653)`）。
- 两套皮肤下的世界页截图成立。
- `tsc` / `vitest` / `ui-class-check` 三关 exit 0。
- `verification.md` 按模板九节分「已实测 / 推断 / 未验证 / 偏差 / 剩余风险」。
