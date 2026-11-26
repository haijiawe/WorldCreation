# JOB-0106 契约：自定义编辑器界面（内容包页面）

## 1. 身份

- 工单：JOB-0106，docs/12 阶段表「自定义编辑器 UI」。
- 范围：内容包的可见与可管（列表、详情、新建、删除、导入、导出、校验、用它建世界），只读浏览包内文件清单，不在界面里改包内容。
- 前置：JOB-0105 已把 8 条内容包命令与 create_world 落到宿主侧（31 → 39 条），本单只把它们接进 studio。
- 依赖：`packages/contracts` 的导出类型（0105 那批）。

## 2. 目标

- A：studio 新增第 6 页「内容包」（id `content`），位置在「世界」之后，`data-testid="nav-content"`。
- B：页面列出每个包的目录名、文件数、字节数、来源（内置/用户）、content_hash、是否可载入（摘要校验是否通过）。
- C：详情子面板逐个列出包内文件（路径、sha256、字节数），并把校验结果（声明摘要/实际摘要/问题清单）原样呈现。
- D：六个操作可用：新建（复制内置包 / 空白最小包）、删除（行内两步确认）、导入归档、导出归档、重新校验、用该包建世界。
- E：八类失败原因码翻成中文标题、解释与下一步，原始原因码只作为元数据出现。

## 3. 范围与所有权

### 拥有（Owned）

- `apps/studio/src/content/client.ts`：8 条命令常量、8 个原因码常量、`ContentPackClient` 接口与 `createTauriContentPackClient()`、8 个解码器、`describeContentPackReason()`、`isValidPackId()`。
- `apps/studio/src/content/ContentPacksPanel.tsx`：`ContentPacksPanel`（列表/详情/操作）与 `ContentPacksPage`（自带 `#studio-main` 与页头）。
- `apps/studio/src/content/content.css`：四条页面级布局规则。
- `apps/studio/src/content/ContentPacksPanel.test.tsx`（8 条）与 `client.test.ts`（12 条）。
- `apps/studio/src/App.tsx`：`StudioPage` 加 `content`、`ICON_CONTENT`、`ContentRoute`、`DEFAULT_CONTENT_PACK_CLIENT`、`contentClient` 属性。
- `apps/studio/src/App.test.tsx` 与 `apps/studio/src/shell.a11y.test.tsx`：三个页签冻结数组各加一项。

### 禁止（Forbidden）

- 不改 `crates/**`：8 条命令的语义、DTO 形状、原因码集合都由 JOB-0105 定，本单一个字段都不许动。
- 不重生成 `bindings.ts`，不碰 codegen 与 `contract.test.ts`。
- 不在界面里编辑包内文件内容（没有文本编辑器、没有八分区表单）：这是本单明确不做的部分，见第 8 节。
- 不改 `state/**`、`map/**`（那是 JOB-0107 的范围）。
- 不写内联样式绕过 class 检查。

## 4. 输入与约束

1. 载荷键一律 snake_case（`pack_id` / `source` / `destination` / `archetype` / `seed` / `name` / `content_pack`），与 Rust 侧 `rename_all` 对齐。
2. 字节数与摘要都是字符串：`total_bytes` 是十进制字符串，`content_hash` 是十六进制，解码器必须拒绝 `10.5 KB` 与 `D:/x` 这类形状。
3. 包名规则与后端一致：ASCII 字母、数字、连字符、下划线，最长 64 字节；不合法时在 `invoke` 之前就拒绝，一次往返都不花。
4. 可选参数不发空键：`import_content_pack` 不给包名时不能出现 `pack_id: undefined`，`create_world` 的 `name` 留空时同样不发。
5. `rejected` 是契约的一部分（读不成包的目录要单独列出），缺字段说明宿主与前端不同版，解码直接失败。
6. 每个包的「是否可载入」不在列表 DTO 里：读完列表后对每个包补一次 `read_content_pack` 取 `verification.matches`，单个包补读失败显示「未校验」而不是让整页失败。
7. 八类原因码必须都有标题、解释、下一步三句中文，且互不相同。
8. 删除这类不可撤销操作要二次确认，且确认只用行内状态，不用 `window.confirm`（WebView 里会阻塞、测试点不到）。
9. 页签插入位置不能破坏 `shell.a11y.test.tsx` 里对顺序敏感的方向键断言：新页插在「世界」之后，`approvals` 与 `app-info` 仍相邻、`app-info` 仍收尾。

## 5. 行为提取

| 用户动作 | 界面行为 | 宿主调用 |
| --- | --- | --- |
| 打开「内容包」页 | 并行拉列表，再并行补校验 | `list_content_packs` + N × `read_content_pack` |
| 看某个包 | 展开详情子面板，列文件与三份摘要 | 复用已取到的 detail |
| 新建包 | 填包名 + 选来源（内置/空白） | `create_content_pack` |
| 删除包 | 第一次点只换成确认，确认后才发 | `delete_content_pack` |
| 导入归档 | 填归档路径（可填目标包名） | `import_content_pack` |
| 导出归档 | 填落盘路径 | `export_content_pack` |
| 重新校验 | 只重跑摘要，不动磁盘 | `verify_content_pack` |
| 用包建世界 | 填档案、种子、世界名（可空） | `create_world` |
| 任一失败 | 中文标题 + 解释 + 下一步，原文原因码作元数据 | — |

## 6. 验收命令

- `cd apps/studio; pnpm exec tsc --noEmit`
- `cd apps/studio; pnpm exec vitest run`
- `python tools/dev/ui-class-check.py`
- `just verify` / `just test-population` / `just test-replay` / `just test-e2e-rebuild`

前三条是本单的专项门禁（类型、组件与传输层、类名卫生），后四条是仓库级门禁。本单不改 Rust 与 `assets/content/**`，因此冲突表、物化哈希、kernel-vectors、world-golden 与六组基线都应零变动。

## 7. 交付物

1. `apps/studio/src/content/client.ts`（8 命令 + 8 原因码 + 解码器 + 客户端工厂）。
2. `apps/studio/src/content/ContentPacksPanel.tsx`（列表/详情/操作 + 页面壳）。
3. `apps/studio/src/content/content.css`。
4. `apps/studio/src/content/ContentPacksPanel.test.tsx` 8 条。
5. `apps/studio/src/content/client.test.ts` 12 条。
6. `apps/studio/src/App.tsx` 与两个冻结测试的页签增补。
7. 本契约与 `verification.md`。

## 8. 风险与回滚点

- 回滚点：JOB-0105 的绑定提交 `212ca06861c078e4fa1c1612d96032cc1c4c1f19`。
- 风险一：`read_content_pack` 的 N+1 次调用。包多时列表会变慢；后端正文字段可解，未做。
- 风险二：世界档案下拉写死了 11 个 `Archetype::ALL` 名字（契约没有导出这个枚举），后端加档案时前端必须手动同步。
- 风险三：建世界成功后不自动切页、不改外壳 `worldId`（`worldId` 由 props 决定，前端单方面改会与路由状态打架）。
- 风险四：这页只提供包的生命周期管理，不提供内容编辑——「八分区编辑器」仍未做，见 `docs/11-open-work.md`。