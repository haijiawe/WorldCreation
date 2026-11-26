# JOB-0083 验收记录

| 项 | 值 |
|---|---|
| job | JOB-0083 审批页标题去重与节奏收尾 |
| 提交 | `b38e2c4` |
| 规模 | `12 个文件，+298 / −55（12 files changed, 298 insertions(+), 55 deletions(-)）` |
| 起始 HEAD / 回滚点 | `c72f920` / `c72f920` |
| 环境 | Windows 10.0.19045；Node v24.21.0；pnpm 9.15.0；rustc 1.96.0（本批未用）；Edge headless 经 CDP 驱动 vite 8.3.8（127.0.0.1:5199） |

## 1. 结果

四件事全部落地：审批页不再重复标题（一屏一个 `h1`）、顶栏 tick 成为唯一主读数（22px / 600）、`world.css` 间距回到阶上（只剩发丝级 px）、`--elev-1` 改成低透明度大模糊的形制。**不推进能力账本**：无新命令、无投影改动、无世界状态改动、无新依赖，`git diff --name-only` 全为 `.tsx` / `.ts` / `.css` / `.md`。

## 2. 变更清单

| 文件 | 改动 |
|---|---|
| `apps/studio/src/approvals/ApprovalsPanel.tsx` | `ApprovalsPanelProps` 增 `readonly titled?: boolean`（默认 `true`）；`h2` 与 `panel__note` 改为条件渲染 |
| `apps/studio/src/approvals/ApprovalsPage.tsx` | 传 `titled={false}`，并注明「标题与副标题归页面」 |
| `apps/studio/src/approvals/ApprovalsPage.test.tsx` | 新增（2 条）：页面内标题/副标题各出现 1 次且无 `h2`；面板单独渲染时保留自己的 `h2` 与说明 |
| `apps/studio/src/theme/widgets.css` | 新增 `.ds-stat--hero .ds-stat__value`（`--text-2xl` / 600 / `-0.01em`） |
| `apps/studio/src/App.tsx` | 顶栏 tick `Stat` 加 `className="ds-stat--hero"`（+2 行） |
| `apps/studio/src/theme/tokens.css` | `--elev-1` 亮色 `0 2px 10px -6px rgba(72,46,24,0.16), 0 1px 2px rgba(72,46,24,0.05)`；暗色 `0 2px 10px -6px rgba(0,0,0,0.55), 0 1px 2px rgba(0,0,0,0.3)`；两处注释重写 |
| `apps/studio/src/pages/world.css` | 46 处间距改 `var(--space-N)`、3 处 `minmax()` 改 rem（220px→14rem、320px→20rem、120px→7.5rem、168px→10.5rem） |
| `docs/03-implementation-plan.md` | JOB-0083 两行 |
| `docs/07-studio-ui-and-projection.md` | §5 新增四条规则（标题归属 / 主读数唯一 / 间距走阶 / 一级阴影形制） |
| `README.md` | JOB-0083 叙述段 |

## 3. 实测证据

```
cd apps/studio; npx tsc --noEmit -p tsconfig.json        → TSC EXIT=0
cd apps/studio; npx vitest run --reporter=dot            → Test Files 69 passed (69) / Tests 984 passed (984)，10.35 s
python tools/dev/ui-class-check.py                       → OK (690 css classes, 581 jsx tokens, 0 orphans, 0 dead blocks)，EXIT=0
```

读数（JOB-0082 收口时为 68 文件 / 982 条 / 689 类 / 580 token）：**+1 测试文件 +2 测试、+1 类 +1 token**。

探针（`.tmp/probe-hero.js`，在真实样式表上量，不是另造样式）：

```
eval: {"before":"22px","after":"22px","weight":"600","tracking":"-0.22px",
       "worldFontSize":"16px","statClass":"ds-stat ds-stat--default ds-stat--mono ds-stat--hero",
       "statBox":[146,61]}
```

对照探针（`.tmp/probe-compare.js`，暗色下两个顶栏读数块）证明 `--hero` 只改字，不加底、不加影：

```
world: bg rgb(18,17,16) border rgba(255,230,200,0.09) radius 6px shadow none box [91,61]
tick : bg rgb(18,17,16) border rgba(255,230,200,0.09) radius 6px shadow none box [55,61]
```

截图（CDP 驱动 headless Edge，1440×900，两套皮肤）：`.tmp/preview/v10-approvals-light.png`（132,768 B）、`v10-approvals-dark.png`（131,412 B）、`v11-world-light.png`（130,857 B）、`v11-world-dark.png`（129,377 B）、`v10-hero-light.png`（130,060 B）、`v10-compare-dark.png`（126,131 B）。观察：审批页只剩一个「审批队列」，面板直接以「入队不是批准」那段规则开头；两套皮肤下 tick 都是顶栏唯一的重数字。

## 4. 行为覆盖

- 页面级：标题出现次数（用 `container.textContent` 计数，不绑类名）、`h2` 数量为 0。
- 组件级：面板默认仍渲染 `h2` 与说明——这一条钉的是默认值，防止「为了让页面干净」把面板变成无名表单。
- 视觉级：主读数字号/字重由探针量测；两套皮肤由截图核对。
- 未覆盖：真实 Tauri 宿主（见 §7）。

## 5. 确定性和恢复

纯 CSS + 纯展示组件的条件分支，无随机、无时间、无 IO。回滚即 `git reset --hard c72f920`；无数据迁移、无 schema、无金样。

## 6. 偏差

1. **间距有 4 处被「归阶」改变了实际像素**：`14px→12px`（L16 顶部、L264、L311、L695）、`18px→16px`（L298）、`10px→12px`（L40、L128、L165、L190、L222、L295、L321、L349、L715、L753）。这是本条的目的（消除半档），但它确实让个别卡片松紧差 2px，截图复核未见对齐问题。
2. **`--hero` 的值在截图里是探针注入的**：真实宿主不可用（浏览器直连 vite，全部 IPC 失败），tick 永远处于缺值态，量不到有值时的字号。做法是把示例读数写进**同一个节点**再量真实样式表，不是另造元素；`before` 与 `after` 都是 22px，说明字号来自 `.ds-stat--hero` 而非注入内容。
3. **实现过程中的一次自造缺陷已修**：收敛脚本在合并 `padding: var(--space-3) var(--space-3)` 时把 `var()` 写丢，`padding` 变成 `--space-3`（两处，L16 / L165），已改回 `var(--space-3)`，并复查全文「不在 var() 里的 --space-N」为 0 处。记录在此是因为它一度让这两处内衬失效，而 `tsc`/`vitest` 都看不见 CSS 值。
4. 未做的 `hover translateY(-1px)`：见 §7 第 1 条。

## 7. 未验证与风险

1. **可点击卡的 hover 位移没做**：本仓可点击的东西都是 `button`（`WorldTabs.tsx:119`、`WorldPulse.tsx:214/249`、`LayersSection.tsx:102`、`BeingListPanel.tsx:72/83`、`panelStates.tsx`），没有「可点击卡片」这个落点。给按钮加卡片位移是假手感，故不做。
2. **真实 Tauri 宿主未跑**：仓库里没有 `studio-host.exe`（`Get-ChildItem -Recurse -Filter 'studio-host*.exe'` 排除 `.tmp` 后零命中），所有截图都是浏览器直连 vite，页面处于「投影查询失败（INTERNAL）」状态。因此「tick 有值时的顶栏高度」只在注入读数下核对过（读数块 146×61），未在真实数据下核对。
3. **只收敛了 `world.css`**：媒体、星图、应用信息、状态页的散数仍在（各文件 `grep` 可见 10px / 14px），需要各自一批 + 各自截图。
4. **1000px 折叠宽度未重截**：本批未改外壳宽度与断点，参照 JOB-0082 的 `v9-light-1000.png` 推断无变化。
5. **审批页仍有更深的 IA 混排**（筛选、裁决、错误三块在同一张面板里），本批只解决标题重复。
6. `--elev-1` 变软后，暗色下面板与页面底只差两档明度，边界更依赖边框——这是 JOB-0081 记过的已知取舍，本批未再拉大明度差。

## 8. 安全与性能

无新依赖、无网络、无 IPC 调用点新增、无持久化；改的是字重字号与内衬，不改变任何渲染规模（审批页 DOM 反而少了 2 个节点）。CSS 值全部是常量或既有令牌，无 `color-mix` 新增。

## 9. 关闭

四条判据均在真实页面取证（截图 + 探针），门禁三条 exit 0，`tsc` 0 错，测试 984 条全绿，文档与 README 已记。本 job 关闭；`--hero` 的第二处调用点、`hover` 位移、其它页间距、审批页 IA 混排列为后续。
