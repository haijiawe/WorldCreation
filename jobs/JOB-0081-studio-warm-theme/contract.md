# JOB-0081 — Studio 暖纸皮肤与明暗双主题

状态：completed
起始 HEAD：`58bd615`（JOB-0080 已绑定）
回滚点：`58bd615`
能力判定：CAP-003 从「主题 UI 未实现」推进到 **主题已交付、设置与语言仍未实现**（该 CAP 仍为
partial，账本口径见 `docs/06-feature-matrix.md` 第 13 行）。

## 1. 本 job 解决的四件事

| # | 问题 | 来源 |
| --- | --- | --- |
| 1 | 界面只有一套深色皮肤：`tokens.css` 只有一个 `:root`，没有亮色可选，也不跟随系统 | JOB-0080 收尾后的界面实拍 |
| 2 | 应用名与页面名挤在顶栏同一行；侧栏没有品牌位、没有页脚，分隔线只到内容高度就断 | v4 截图（`.tmp/preview/v4-light.png`） |
| 3 | 正文字号 14.4px、h1 22.4px，标题与正文只差一档；中文行距在 JOB-0078 修过，字号没跟上 | 截图与原型 `.tmp/preview/studio-warm-v2.html` 对照 |
| 4 | 十二个组件样式文件里十九处硬编码十六进制（成功绿、四条进度条、星图底、覆盖度四步色） | `grep '#[0-9a-f]\\{6\\}'` |

## 2. 不可违反的不变量

1. **换皮肤只换取值，不换规则**：组件 CSS 不得因为明暗而分叉；唯一的分叉点是 `tokens.css`
   里的两个色板块（`:root` 与 `:root[data-theme='dark']`）。
2. **存储只存意图**：`localStorage` 里存 `system | light | dark`，不存解析结果——存结果会把
   用户钉死在某套皮肤上，之后换系统主题应用却不跟。
3. **首帧不闪**：`initTheme()` 必须在 `createRoot` 之前跑，否则暗色用户先看到一帧白底。
4. **令牌单一来源**：组件 CSS 里不得出现十六进制；数据可视化色（星等、行星分类）是唯一例外，
   但取值也必须写在 `tokens.css` 里并命名。
5. **文字对比度 ≥ 4.5:1**，按它**实际出现的那层底**算（面板 `#fffdf9`、第二层 `#f1ece4`、
   下沉底 `#efe9df`、页面底 `#f6f3ee` 四层都要过），实心块上的字同样 ≥ 4.5:1。
6. **不降低既有断言强度**：顶栏那条「应用名在顶栏里」的断言改成「品牌块里有应用名，顶栏里
   有页面名」，不是删掉。
7. **注释与文档一律中文**，提交说明中文。

## 3. 不属于本 job

- 不改信息架构与路由：审批页「页面 h1 与面板 h2 同名、副标题重复」是 IA 缺陷（JOB-0079 的范围），
  本批只记录（见 `verification.md` §7），不动组件树。
- 不动 Rust：本批 `.rs` 一字未改，Rust 门禁因此未运行，理由写在 `verification.md` §7。
- 不做「设置」页与语言切换（CAP-003 剩下的那一半）。
- 不做真实 Tauri 窗口内截图：本机没有可用宿主，截图走浏览器直连 vite 入口（真实入口、真实
  组件树、真实 CSS，只是没有 IPC）。

## 4. 验收命令

```text
pnpm -C apps/studio exec tsc --noEmit
pnpm -C apps/studio exec vitest run
python tools/dev/ui-class-check.py
```

Rust 侧门禁（`just verify` 的 cargo 段、replay、fault-injection、population）本批**未运行**：
本批没有触碰任何 `.rs`，`git diff --stat` 里只有 `.tsx/.ts/.css`。

## 5. 写作用域

- 前端：`apps/studio/src/**`（令牌、主题模块、外壳与各页面样式）。
- 文档：`docs/06-feature-matrix.md`、`docs/07-studio-ui-and-projection.md`、`docs/11-open-work.md`、
  `README.md`、`jobs/JOB-0081-*/`。
- 截图与原型留在 `.tmp/`（已 gitignore），不入库。

## 6. 完成定义

- 三档主题（自动/亮/暗）可用，选择跨刷新保留，首帧不闪。
- 两套皮肤下五个页面的截图都到达真实页面。
- 四种浅底上的文字对比度全部 ≥ 4.5:1，有实测数字。
- `tsc`、`vitest`、`ui-class-check` 三关全 exit 0。
- `verification.md` 分「已实测 / 推断 / 未验证 / 偏差 / 剩余风险」。
