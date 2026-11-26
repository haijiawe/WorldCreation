# JOB-0082 — Studio 节奏层：字号档、页头小标、读数卡分层、动效曲线（验证记录）

| 项 | 值 |
| --- | --- |
| 判定 | completed |
| 提交 | `edfca82` |
| 规模 | `13 个文件，+316 / −10（13 files changed, 316 insertions(+), 10 deletions(-)）` |

## 1. 结果

- 状态：completed
- 完成时间：2026-11-21
- 对应 contract：`jobs/JOB-0082-studio-rhythm-tokens/contract.md`
- 结论：参考项目 Mino 里能量化的三样东西搬进了 studio——一个 22px 读数档、一条页头小标、两档时长
  加一条缓动曲线；读数卡底色从就地手搓改回 `--color-inset`。五个页头都有小标，世界页读数卡
  首行实测 16px / 600、次行 15px / 400。`tsc` / `vitest`（68 文件 982 条）/
  `ui-class-check`（689 类、580 token、0 孤儿、0 死样式）三关 exit 0。
- **颜色层一个字没改**：JOB-0081 修掉的六个对比度缺陷不回退，本批只动尺寸、层次与曲线。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `apps/studio/src/theme/tokens.css` | 16,287 → 17,309 B；字号阶插入 `--text-2xl: 1.375rem`（22px）；动效块新增 `--duration-base: 180ms` 与 `--ease-out: cubic-bezier(0.2, 0.7, 0.3, 1)` | 读数档与曲线的唯一来源 |
| `apps/studio/src/styles.css` | 64,964 → 65,634 B；新增 `.studio__kicker`；两处字面 `ease` 改 `var(--ease-out)` | 页头小标 + 曲线收敛到令牌 |
| `apps/studio/src/pages/world.css` | 20,342 → 21,419 B；读数卡底色改 `var(--color-inset)`；新增 `.world-metric__row:first-child dd`（`--text-md` / 600 / `--leading-tight`）；判词过渡配 `--duration-base` + `--ease-out` | 主读数分层、去第五种底色 |
| `apps/studio/src/state/state.css` | 8,331 → 8,364 B；`color/background-color/border-color` 过渡改 `var(--ease-out)` | 同上 |
| `apps/studio/src/App.tsx` | 39,240 → 39,338 B；媒体页页头加 `<p class="studio__kicker">生成</p>`、应用信息页加「宿主」 | 页头小标 |
| `apps/studio/src/pages/WorldPage.tsx` | 24,911 → 24,960 B；加「观测」 | 同上 |
| `apps/studio/src/approvals/ApprovalsPage.tsx` | 1,757 → 1,806 B；加「治理」 | 同上 |
| `apps/studio/src/universe/UniversePage.tsx` | 9,397 → 9,446 B；加「观测」 | 同上 |

`git diff --stat HEAD`（提交前）：8 files changed, 58 insertions(+), 10 deletions(-)。零 `.rs` 改动。

## 3. 实测证据

环境：Windows；node v24.21.0；vite v8.3.8 dev 在 `http://127.0.0.1:5199/`（本机无 Tauri 宿主，
所以 IPC 全部失败——外壳与样式是真的，数据是假的）；截图用 CDP 驱动 headless Edge
（`.tmp/shot.mjs`，`Emulation.setEmulatedMedia` 钉 `prefers-color-scheme` 后再导航）。

```text
cd apps/studio; npx tsc --noEmit -p tsconfig.json
```
exit 0（无输出）。

```text
cd apps/studio; npx vitest run --reporter=dot
```
`Test Files 68 passed (68)` / `Tests 982 passed (982)`，11.95 s（另一次 11.73 s）。与 JOB-0081 收口时的
68 / 982 逐项相同——本批没有增删测试，也不该增删。

```text
cd D:\WorldCreation; python tools/dev/ui-class-check.py
```
`ui-class-check: OK (689 css classes, 580 jsx tokens, 0 orphans, 0 dead blocks)`，exit 0。
比 JOB-0081 的 688 / 579 各 +1：新增 `.studio__kicker` 一个类与一处 JSX 调用点——五个页头共用
同一个类，所以只 +1 个 token。

**尺寸实测**（CDP `Runtime.evaluate`，真实页面 + 真实样式表；宿主不可用时概览卡不挂载，所以用
`.tmp/probe-metric.js` 把最小 `.world-metrics` 样板 prepend 到 `#studio-main` 再量）：

```text
dd1   fontSize 16px  fontWeight 600  lineHeight 21.6px  fontVariantNumeric tabular-nums
dd2   fontSize 15px  fontWeight 400
cardBg color(srgb 0.990824 0.981961 0.965255)   // --color-inset 解析值 ≈ #fcfaf6
kicker fontSize 12px  fontWeight 600  letterSpacing 1.44px  color rgb(115,102,91)  marginBottom 4px
--ease-out cubic-bezier(0.2, 0.7, 0.3, 1)   --duration-base 180ms   --text-2xl 1.375rem
```

```1.44px / 12px = 0.12em`，与契约里的小标规则一致；`rgb(115,102,91)` 就是亮色的
`--color-muted #73665b`（JOB-0081 修正后的取值，在面板上 5.47:1）。

**截图**（`D:\WorldCreation\.tmp\preview\`，1440×900 除注明外）：

| 文件 | 内容 | 看什么 |
|---|---|---|
| `v9-light.png`（128,179 B） | 世界页亮色 | 小标「观测」在 h1 上方，不抢第一眼 |
| `v9-metric-light.png`（122,740 B） | 注入读数卡样板（亮） | 主读数 16px/600 vs 次行 15px/400 |
| `v9-metric-dark.png`（120,806 B） | 同上（暗） | 暗色下 inset 卡浮在面板上仍可读 |
| `v9-approvals-light.png`（130,786 B） | 审批队列亮色 | 小标「治理」；页面级重复仍在（见 §7） |
| `v9-media-dark.png`（128,366 B） | 媒体页暗色 | 小标「生成」 |
| `v9-light-1000.png`（117,076 B，1000×900） | 折叠轨道 | 3.5rem 轨道里小标仍在，主题开关竖排不粘 |

## 4. 行为覆盖

- 五个页头全部覆盖：世界「观测」、星图「观测」、媒体「生成」、审批队列「治理」、应用信息「宿主」。
- 两套皮肤都截：亮色 4 张、暗色 2 张；折叠轨道 1 张。
- 读数卡分层用探针在**真实样式表**上量，不靠读 CSS 源码推断——这是本批唯一「看不见的断言」，
  所以给了 computed style 的原值。
- 动效曲线覆盖三处（`.nav__tab`、另一处小页签、`state.css` 的三色过渡）加判词一处
  （`.world-pulse__verdict`）。**判词换态的动画本身没有录屏**：判词只在世界推进后换态，本机没有
  宿主，推不动世界。这条记为未验证（见 §7），只验证了 `transition` 的取值。

## 5. 确定性和恢复

- 本批是纯 CSS 与标记改动：不碰 tick、不碰 RNG、不碰快照格式、不碰投影载荷，所以没有确定性影响，
  也不需要重钉任何金样。
- 恢复方式：`git revert <本提交>` 即回到 `bfaa884` 的观感。新增的令牌与类都是**新增**，
  没有改名或删除既有令牌，回退不会留下悬空引用。
- `prefers-reduced-motion: reduce` 的全局兜底（`styles.css` 末尾）用 `!important` 把全站
  过渡与动画置 none，新增的 180ms 过渡自动被它覆盖，不需要额外分支。

## 6. 偏差

**无偏差**。contract §1 的四件事全部落地，§6 的六条完成定义逐条有证据（§3）。

一处**实现选择**记录在此：`.studio__kicker` 用 `<p>` 而不是 `<span>` 或 `<h2>`。
用 `<p>` 的理由是它语义上是一句话的标签、又不进文档大纲；用类而不是元素选择器，是因为要能
在任意页面复用而不引入新组件。

## 7. 未验证与风险

1. **判词换态动画未录屏**（§4）：只验证了 `transition` 取值，没看到实际换态。需要宿主推进世界
   才能复现，本机没有。
2. **真实 Tauri 窗口未截**：全部截图来自浏览器直连 vite 入口。样式与组件树是真的，但没有 IPC，
   数据态（列表、判词、读数卡的真实值）全部缺席——读数卡的样板是注入的。
3. **审批页的重复变三份**：小标「治理」+ h1「审批队列」+ 副标题，紧接面板再重复 h2「审批队列」+
   同一句副标题。这是既有 IA 缺陷（JOB-0079 范围），本批按契约不动组件树，但**小标让它更显眼**。
   下一批若做 IA 收口，这里是最直接的收益点。
4. **P1 未做**（contract §3）：`world.css` 的散数间距（`10px` 不在阶上）、可点击卡 hover 微位移、
   `.ds-stat` 的 `--hero` 修饰、`--elev-1` 的软度调整。
5. **Rust 门禁未运行**：`.rs` 一字未改，`git diff --name-only` 全为 `.tsx/.ts/.css`。这不是
   「跑过了没问题」，是「本批不涉及」。
6. **暗色对比度未重算**：本批没有动任何颜色令牌，JOB-0081 的实测数字继续有效；但如果后续改色，
   需要重跑那套脚本（脚本当时是临时写的，未留在仓库里）。
7. **推断而非实测的一条**：窄宽（1000px 折叠轨道）只截了世界页——其余四页的小标**按同类布局推断**
   不会另出问题，没有逐页截。这类推断在 CSS 层风险很低（小标是块级 `<p>`、无固定宽），但如果后续
   动页头容器，应当补截。

## 8. 安全与性能

- 无新增依赖、无新增 IPC、无新增网络请求；`package.json` 未动。
- 体积：CSS 合计 +2,802 B（`tokens 17,309 + styles 65,634 + world 21,419 + state 8,364` 对
  HEAD 的对应四项：令牌 +1,022、外壳 +670、世界页 +1,077、状态页 +33），TSX 合计 +245 B（五个页头各一行 `<p>`）。
- 运行期开销：新增的都是静态样式；`.world-metric__row:first-child dd` 是结构伪类，不引入
  JS 计算，也不改变渲染树形状。无性能风险。
- 小标是 `<p>` 而非 heading，不改变屏幕阅读器的跳转结构；颜色用的是已过 4.5:1 的 `--color-muted`。

## 9. 关闭

- 判定：completed。
- 三关 exit 0（`tsc` / `vitest` 982 / `ui-class-check` 689 类 0 孤儿）。
- 文档已同步：`docs/03` 两行、`docs/07` §5 三条事实、`README.md` 一段。
- 遗留：§7 的六条。其中第 3 条（审批页重复）建议并入下一批 IA 收口；第 4 条（P1 节奏项）是本
  job 主动切出去的第二波，不属于缺陷。
