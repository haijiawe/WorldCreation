# JOB-0106 验收记录：自定义编辑器界面（内容包页面）

## 1. 身份

- 工单：JOB-0106（docs/12 阶段表「自定义编辑器 UI」）。
- 实现提交：见第 8 节。回滚点：`212ca06861c078e4fa1c1612d96032cc1c4c1f19`（JOB-0105 的绑定提交）。
- 交付形态：studio 前端页面，不改 Rust、不改 `assets/content/**`。

## 2. 已实测

### 2.1 交付物

| 文件 | 规模 | 内容 |
| --- | --- | --- |
| `apps/studio/src/content/client.ts` | 778 行 | 8 条命令常量、8 个原因码、`ContentPackClient`、`createTauriContentPackClient()`、8 个解码器、`describeContentPackReason()`、`isValidPackId()` |
| `apps/studio/src/content/ContentPacksPanel.tsx` | 875 行 | 列表 / 详情 / 操作区 + `ContentPacksPage` |
| `apps/studio/src/content/content.css` | 38 行 | 4 条页面级布局规则（`.content__head` / `.content__form` 等） |
| `apps/studio/src/content/ContentPacksPanel.test.tsx` | 8 条 | 组件行为 |
| `apps/studio/src/content/client.test.ts` | 12 条 | 传输层形状与解码 |
| `apps/studio/src/App.tsx` | 改动 | `StudioPage` 加 `content`、`ICON_CONTENT`、`ContentRoute`、`DEFAULT_CONTENT_PACK_CLIENT`、`contentClient` |
| `apps/studio/src/App.test.tsx`、`shell.a11y.test.tsx` | 改动 | 三个页签冻结数组各加一项 |

### 2.2 页签位置

`NAV_PAGES` = world → **content** → media → universe → approvals → app-info。新页插在「世界」之后，`approvals` 与 `app-info` 仍相邻、`app-info` 仍收尾，`shell.a11y.test.tsx` 里 8 条方向键断言一字未动。

### 2.3 八条命令的载荷形状（逐条断言）

| 动作 | 发出的参数 |
| --- | --- |
| 列表 | 无参数（`invoke` 只收到命令名） |
| 读 / 删 / 校验 | 只有 `pack_id` |
| 新建 | `pack_id` + `source`（builtin / blank） |
| 导入 | `source`，`pack_id` 缺省时不发这个键 |
| 导出 | `pack_id` + `destination` |
| 建世界 | `archetype` / `seed` / `content_pack`，`name` 留空时不发 |

### 2.4 解码与拒绝

- 字节数与摘要必须是字符串：`10.5 KB` 与 `D:/x` 一律抛 `ContentPackDecodeError`。
- `rejected` 缺失即认为宿主与前端不同版，解码失败（它是契约的一部分）。
- 包名规则：ASCII 字母数字 `-` `_`，≤ 64 字节；不合法时在 `invoke` 之前拒绝并给 `invalid-pack-id`，一次往返都不花。65 个字符必须被拒（已测）。

### 2.5 组件行为（8 条组件测试）

| 测试 | 断言 |
| --- | --- |
| 正常列出 | 一行里同时有 `2 个文件`、字节文案、来源、可载入 |
| 空列表 | `content-packs-empty` 可见，无任何 `-row-` 行 |
| 读不成包的目录 | `-rejected-<id>` 与原因原文逐字呈现 |
| 导入失败 | 标题含「同名的包已经存在」，正文不出现裸原因码 |
| 页面壳 | `#studio-main`、`content-page`、`h1 内容包`、kicker 内容 |
| 八个原因码 | 每个都有非空且互不相同的标题/解释/下一步 |
| 删除 | 第一次点只换成确认（`remove` 未调用），确认后才调一次 |
| 建世界 | 成功后显示世界 id、名字、包名 |

### 2.6 专项门禁

| 命令 | 结果 |
| --- | --- |
| `cd apps/studio; pnpm exec tsc --noEmit` | exit 0，0 错误 |
| `cd apps/studio; pnpm exec vitest run` | **81 文件 / 1,186 passed**（新增 20 条：面板 8 + 传输层 12） |
| `python tools/dev/ui-class-check.py` | exit 0，**867 css classes / 746 jsx tokens，0 orphans / 0 dead blocks** |

### 2.7 四条仓库门禁

| 门禁 | 结果 |
| --- | --- |
| `just verify` | **exit 0**：189 段 / **3,583 passed** / 0 failed / 9 ignored；contracts 27；studio **81 文件 / 1,186**；python 689 in 20.92s；ui-class 867/746；kernel-vectors 4,086 B / 50 向量；world-golden 234 向量零 diff |
| `just test-population` | **exit 0**：9 段 / 21 passed（baseline 40.39 s、budget 23.17 s、coverage 0.82 s、migration 8.50 s、money 1.56 s、movement 1.49 s） |
| `just test-replay` | **exit 0**：16 + 4 |
| `just test-e2e-rebuild` | **exit 0**：`E2E SMOKE: PASS exe=studio-host.exe ready_in=0.69s`，freshness ok |

### 2.8 零重钉

| 金样 | 值 | 是否变 |
| --- | --- | --- |
| 冲突表 | 726 | 不动 |
| `SchemaVersion` | 17 | 不动 |
| 系统数 | 46 | 不动 |
| 物化哈希 | `a41e05b6786679e7555f2dc0bb0b005d9845f97c2642859f4721d06d0f1891bc` | 不动 |
| kernel-vectors | 4,086 B / 50 向量 | 零 diff |
| world-golden | 234 向量 / 33 世界 | 零 diff |
| 六组基线 | `baseline.json` 未改 | 8 条带宽测试全过 |
| 内容包摘要 | `0fa3e99a…` | 不动 |

这一单零重钉是**结构上的必然**：只改 `apps/studio/src/**`，规则代码与内容包一个字节都没动。

## 3. 推断

1. 界面上的「是否可载入」等价于摘要校验通过。它不检查 `dataset_version` 是否与当前二进制一致——那个在后端 `read_pack` 加载时才判，所以列表里显示「可载入」的包仍可能在点开时被拒。
2. 八类原因码覆盖了后端 `content/mod.rs` 里全部 `REASON_*` 常量。后端若新增一类而不改前端，界面会显示原始码而不是中文标题（解码不会失败）。
3. 页签插入「世界」之后不影响其余页面的路由状态，因为 `StudioPage` 是纯标签联合、没有路由库。

## 4. 未验证

1. 没有在真实 WebView 里点过一遍：所有断言都跑在 jsdom + 桩客户端上，真实 `invoke` 的往返没有手工走过。
2. 没有量过包很多时（例如 50 个）列表的耗时，N+1 次调用的实际代价未知。
3. 没有验证过「导入一个 WinRAR 默认压缩的包」在界面上的表现，只保证后端会拒（`unsupported-compression`），前端的表现是「未校验」还是错误卡没有实测。
4. 没有验证删除正在被某个世界使用的包之后，世界页的表现（后端刻意允许删，因为世界已经冻结了自己的目录）。

## 5. 偏差

1. **范围减半**：docs/12 定的是「八个分区（商品/配方/物种/家畜/作物/建筑/载具/世界规则）+ 校验与预览」，实际交付的是包的生命周期管理。表单要可导出的字段元数据，预览要规则集编译，两者都没有，见 `docs/11` §21.2。
2. 页签插在「世界」之后而不是末尾，为的是不动 `shell.a11y.test.tsx` 里 8 条顺序断言；代价是内容包不是最后一页。
3. 「是否可载入」靠 N+1 次 `read_content_pack` 补读，列表 DTO 没有这个字段。
4. 详情是子面板而不是抽屉：仓库里没有可复用的抽屉组件，自造一个要引入焦点陷阱与 Esc 语义。
5. 删除用行内两步确认，不用 `window.confirm`（WebView 里会阻塞、测试点不到）。
6. 世界档案下拉写死 11 个 `Archetype::ALL` 名字（契约没有导出这个枚举）。
7. 建世界成功后不自动切页、不改外壳 `worldId`。
8. 原因码只进散文，`ErrorCode` 仍是冻结的十个之一；原始 reason 作为一行元数据出现。
9. 新增 4 条 CSS 规则（`.content__*`），因为「label 竖排 + 输入框下限宽度」在全局类里没有等价物；已过 class 检查。

## 6. 剩余风险

1. **界面管不了内容**：用户能在界面里造包、拷包、导入导出，但改不了包里的 JSON。这不是遗漏，是规则集编译未做的直接后果。
2. 档案清单硬编码：后端加档案时前端会静默少一个选项。
3. N+1 调用在包多时线性变慢。
4. 真实 WebView 未测（见 §4.1）。
5. `create_world` 成功后世界并不立刻出现在「世界」页，用户要自己切页；文案已提示，但没有强制刷新。

## 7. 复核入口

- 契约：`jobs/JOB-0106-content-editor-ui/contract.md`。
- 页面：`apps/studio/src/content/ContentPacksPanel.tsx`。
- 传输层：`apps/studio/src/content/client.ts`。
- 后端语义（本单未改）：`crates/app-api/src/content/mod.rs`、`crates/app-api/src/content/store.rs`。
- 缺口清单：`docs/11-open-work.md` §21。

## 8. 绑定

实现提交：`e4cce776087cf9a98b9b36f457684ed40e219ef0`（「JOB-0106：内容包在界面里能看能管了」），回滚点 `212ca06861c078e4fa1c1612d96032cc1c4c1f19`。