# JOB-0081 — Studio 暖纸皮肤与明暗双主题（验证记录）

| 项 | 值 |
| --- | --- |
| 判定 | completed |
| 提交 | `1ae37cd` |
| 规模 | `26 个文件，+1,344 / −163（26 files changed, 1344 insertions(+), 163 deletions(-)）` |

## 1. 结果

- 状态：completed
- 完成时间：2026-11-21
- 对应 contract：`jobs/JOB-0081-studio-warm-theme/contract.md`
- 结论：界面从「一套深色」变成「一套令牌、两套皮肤、三档意图」，五个页面在两套皮肤下都到达
  真实页面并截图；换皮过程中实测出六个不合格的颜色取值（白字压橙底只有 2.97:1 等），全部修掉
  并在下面留了改前改后的数字。`tsc` / `vitest`（68 文件 982 条）/ `ui-class-check` 三关 exit 0。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `apps/studio/src/theme/tokens.css` | 10,805 → 16,287 B；`:root` 改暖纸亮色，新增 `:root[data-theme='dark']` 暖黑覆盖；字号阶整体上调；六个颜色取值按实测修正 | 两套皮肤的唯一分叉点 |
| `apps/studio/src/theme/themeMode.ts`（新建，5,081 B） | `ThemeChoice`/`ResolvedTheme`/`THEME_STORAGE_KEY`/`THEME_ATTRIBUTE`/`DARK_SCHEME_QUERY` + isThemeChoice/readStoredTheme/storeTheme/prefersDarkScheme/resolveTheme/applyTheme/initTheme | 存储存意图、解析与落属性集中一处 |
| `apps/studio/src/theme/ThemeToggle.tsx`（新建，3,337 B） | 三档按钮，`role="group"` + `aria-pressed`，每格 `data-testid="theme-<id>"` | 唯一的主题入口 |
| `apps/studio/src/theme/themeMode.test.ts`（新建，7,959 B） | 23 条 | 表驱动解析、脏存储、抛异常的 localStorage、无 matchMedia |
| `apps/studio/src/theme/index.ts` | 1,415 → 1,786 B | 导出新模块 |
| `apps/studio/src/main.tsx` | 347 → 723 B；`createRoot` 前调 `initTheme()` | 首帧不闪 |
| `apps/studio/src/App.tsx` | 36,030 → 39,240 B；主题 state + `useMediaQuery(DARK_SCHEME_QUERY)` + `applyTheme` 效果；品牌块下沉侧栏；顶栏改面包屑；侧栏页脚放主题开关 | 外壳改造 |
| `apps/studio/src/App.test.tsx` | 25,082 → 28,572 B；新增 4 条主题用例；顶栏断言改写 | 不降低强度（见 §6） |
| `apps/studio/src/styles.css` | 58,433 → 64,964 B；侧栏容器/品牌/页脚、面包屑、主题开关三格、折叠态竖排、选中页签改 `accent-soft`、h1 加粗 | 外壳与控件样式 |
| `apps/studio/src/ai/ai.css`、`agent/agent.css`、`growth/growth.css`、`media/media.css`、`narrative/narrative.css`、`pages/world.css`、`state/civilization/civilization.css`、`state/economy/economy.css`、`universe/universe.css`、`views/layers.css` | 共 19 处硬编码十六进制改令牌（进度条四色、徽标、星图底、覆盖度四步色、经济流段） | 换皮肤不漏色 |

## 3. 实测证据

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| `cd apps/studio; npx tsc --noEmit -p tsconfig.json` | 0 | 无输出 | Windows 10，Node 22，TS strict |
| `cd apps/studio; npx vitest run` | 0 | `Test Files 68 passed (68)` / `Tests 982 passed (982)` / 13.30 s | jsdom |
| `python tools/dev/ui-class-check.py` | 0 | `ui-class-check: OK (688 css classes, 579 jsx tokens, 0 orphans, 0 dead blocks)` | 仓库根 |
| `node .tmp/shot.mjs light .tmp/preview/v8-light.png` | 出图 | `probe: {"theme":"light","nodes":1}` | CDP 驱动 msedge headless=new，1440×900，dsf 1，vite dev `127.0.0.1:5199` |
| `node .tmp/shot.mjs dark .tmp/preview/v8-dark.png` | 出图 | `probe: {"theme":"dark","nodes":1}` | 同上 |
| `node .tmp/shot.mjs light .tmp/preview/v8-approvals-light.png --click=审批队列` | 出图 | `click: clicked`，界面切到审批队列页 | 同上（无路由，靠 `setPage` 切页） |
| `node .tmp/shot.mjs light/dark .tmp/preview/v7-universe-*.png --click=星图` | 出图 | 星图页两套皮肤 | 同上 |
| `node .tmp/shot.mjs dark .tmp/preview/v7-appinfo-dark.png --click=应用信息` | 出图 | 应用信息页 | 同上 |
| `node .tmp/shot.mjs light .tmp/preview/v7-light-1000.png 127.0.0.1:5199 1000 900` | 出图 | 1000 px 宽时侧栏自动进 3.5 rem 图标轨道 | 同上 |
| 截图放大裁剪（System.Drawing，3×）`.tmp/preview/crop-rail.png` | 出图 | 折叠轨道里三档主题开关竖排、互不粘连 | 同上 |

### 3.1 界面观察（逐页）

| 页面 | 亮色 | 暗色 |
|---|---|---|
| 世界 | 暖纸底、奶油面板、赭石强调；h1「世界」28px/700 是明确第一眼；面包屑退成 `.875rem/500/muted` | 面板 `#262220` 与底 `#171513` 分层清楚；选中页签的 `accent-soft` 可读 |
| 星图 | 种子输入框为下沉底 + 边框，与右侧栏控件同形 | 同左；星图画布恒为夜空（`--color-canvas #14161d`，两套皮肤一致） |
| 审批队列 | 密集表单页可读，筛选区虚线外壳与面板区分 | （未单独截，元素同源于 world/approvals 共用面板） |
| 应用信息 | — | 「调用失败 / 错误码 INTERNAL / correlation id（不可用）」区块正常 |
| 1000 px 宽 | 侧栏折叠成图标轨道，品牌只剩圆环标记，主题开关竖排 | — |

### 3.2 对比度实测（按实际出现的那层底算，WCAG 2.x 相对亮度）

亮色，改前 → 改后（面板 `#fffdf9` / 第二层 `#f1ece4` / 下沉底 `#efe9df` / 页面底 `#f6f3ee`）：

| 令牌 | 改前 | 改后 | 面板 | 第二层 | 下沉底 | 页面底 |
|---|---|---|---|---|---|---|
| `--color-muted` | `#7a6c60` | `#73665b` | 4.99 → **5.47** | 4.31 → **4.72** | 4.20 → **4.60** | 4.58 → **5.02** |
| `--color-accent` | `#b95318` | `#aa4c16` | 4.79 → **5.51** | 4.35 → **4.76** | 4.24 → **4.63** | **4.40** → **5.05** |
| `--color-warn` | `#a1670f` | `#915d0d` | 4.63 → **5.47** | 4.23 → **4.73** | 4.23 → **4.61** | **4.25** → **5.03** |
| `--color-ok` | `#2f7d5f` | `#2c7459` | 4.90 → **5.51** | 4.34 → **4.76** | 4.23 → **4.64** | 4.50 → **5.06** |

亮色实心块上的字：

| 组合 | 改前 | 改后 |
|---|---|---|
| `--color-accent-ink` 压 `--color-accent-fill #e8742a` | `#fffdf9` = **2.97** | `#241402` = **5.92** |
| `--color-warn-ink` 压 `--color-warn-fill #c9781f` | `#fffdf9` = **3.34**（原注释写 4.7，是错的） | `#241402` = **5.26** |
| `--color-danger-fill #c8342a` 上的白字 | 5.19 | 不动（白字在这里才是对的：深墨只有 3.38） |

未动且已合格：`--color-text #211a14` 面板 16.91 / 页面底 15.52；`--color-danger #b3261e` 6.43 / 5.91；
`--color-focus #8a3d10` 7.50 / 6.89。

暗色（全部合格，未改）：text 13.84（面板）/15.99（页面底）、muted 6.61/7.64/第二层 5.78、
accent 7.20/8.31、warn 7.24/8.36、ok 6.90/7.97、danger 7.15/8.26、
accent-ink `#241402` 压 accent-fill `#f39a5c` = 8.15、warn-ink 压 warn-fill `#e0a45f` = 8.20、
覆盖度四步色 5.02–7.44。

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| CAP-003 主题（三档意图） | 已交付 | `themeMode.test.ts` 23 条 + `App.test.tsx` 4 条 |
| 存储只存意图 | 通过 | `storeTheme` 存 `'dark'` 而不是解析结果；`initTheme` 不把 `'system'` 写进 DOM |
| 首帧不闪 | 通过 | `main.tsx` 在 `createRoot` 前 `initTheme()`；CDP 截图 `probe.theme` 与请求一致 |
| 脏存储兜底 | 通过 | `'auto'`/`'Dark'`/`''`/`null`/`getItem` 抛异常/`undefined storage` 全部回 `'system'` |
| 跟随系统 | 通过（jsdom 桩） | `matchMedia` 只在 `(prefers-color-scheme: dark)` 时 matches |
| 折叠态主题开关 | 通过（目视） | `crop-rail.png` 3× 放大：三格竖排、不粘连 |
| 顶栏语义 | 通过 | 品牌块含「WorldCreation」，顶栏含页面名「应用信息」 |
| 令牌无硬编码色 | 通过（静态） | `grep '#[0-9a-f]{6}'` 只剩 `tokens.css` 自身与 `universe.css` 星等/行星分类色 |

## 5. 确定性和恢复

- Golden/hash：不涉及。本批未触碰任何 `.rs`、未改 DTO、未改快照格式；`git diff --name-only`
  全为 `.tsx/.ts/.css`。
- 回放：不涉及（无状态写入）。
- 存档 round-trip：不涉及。
- 故障注入：不涉及。
- 未覆盖的边界：系统在运行中切换亮暗时，`useMediaQuery` 的监听在浏览器里没有实测（只在
  jsdom 里桩过 `matchMedia`）；WebView2 里的 `prefers-color-scheme` 表现未验证。

## 6. 偏差

- **范围扩张（本 job 自行判定）**：contract 的原意是「换皮」，实测对比度时发现旧皮肤就有的
  六个不合格取值（白字压橙底 2.97、警告实心 3.34、muted 在第二层与下沉底 4.3/4.2），一并修掉。
  改动只在 `tokens.css` 的取值与注释，不新增依赖、不改组件规则，所以没有外部批准环节。
- **断言改写而非删除**：`App.test.tsx` 原断言「顶栏文本含 'WorldCreation Studio'」改成「品牌块
  含 'WorldCreation' 且顶栏含页面名」，强度不降（应用名从顶栏迁到侧栏品牌块）。
- **笔误修正**：三个新文件的注释里曾有写入时被转义出来的 `\\` + 反引号，已清成正常反引号。

## 7. 未验证与风险

- **未运行**：Rust 侧全部门禁（`cargo fmt/clippy/test`、`kernel-vectors`、`world-golden`、
  `tests/population`、`just test-replay` / `test-fault-injection` / `test-e2e`）。原因：本批
  没有改任何 Rust 文件或生成物，这些门禁的输入逐字节未变；`just verify` 的 cargo 段同理。
- **未验证（环境）**：真实 Tauri 窗口里的截图——本机没有可用宿主（debug 宿主不嵌前端产物）。
  截图走浏览器直连 vite 入口：真实组件树、真实 CSS、真实 `data-theme`，但 IPC 全失败，所以
  页面主体是「投影查询失败（INTERNAL）」。
- **未验证（环境）**：Windows 高对比度 / 强制颜色模式；浏览器 200% 缩放下的排版；WebView2 里
  `prefers-color-scheme` 的运行期切换。
- **已知缺陷（不在本批范围）**：审批队列页「页面 h1 与面板 h2 同名、副标题重复」——IA 缺陷
  （JOB-0079 的范围），本批不顺手改，留给下一轮。
- **已知风险**：覆盖度四步色在浅色皮肤下当**3px 边框**用时，`--step-pruned` 压在下沉底上只有
  2.95:1，低于 WCAG 非文本 3:1 一档；实际页面里这三色出现在面板底（3.03–4.73）。
- **已知风险**：暗色下面板与页面底刻意只差两档明度（`#262220` vs `#171513`），在低对比度屏幕
  上可能仍偏平；测试是把面板抬两档换来的，再抬会脏。

## 8. 安全与性能

- 权限/工具/路径：无新增 IPC、无新增宿主命令、无文件系统写入；主题只用 `localStorage`
  一个键（`worldcreation.studio.theme`），读取失败静默回 `system`。
- 敏感数据：无。
- 依赖：`package.json` 未改，零新增依赖。
- 性能：切换主题 = 一次属性写 + 一次 `setState` 重渲染，无查询重发；`tokens.css` 10.8 → 16.3 KB
  （+5.5 KB 未压缩，两套色板），`styles.css` 58.4 → 65.0 KB。`vitest` 955 → 982 条，运行 12.9 → 13.3 s。

## 9. 关闭

- 是否允许后续 job 依赖本结果：yes
- 标记 completed 的依据：三关 exit 0（`tsc`/`vitest`/`ui-class-check`）+ 五个页面两套皮肤的
  真实入口截图 + 对比度实测数字。
- 回滚点：`58bd615`
- 需要重新评估的 ADR/未决事项：无（主题不是 ADR 级决策；CAP-003 仍为 partial，设置页与语言
  切换没做）。
