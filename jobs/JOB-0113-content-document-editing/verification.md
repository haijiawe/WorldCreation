# JOB-0113 验收记录：内容包里的文档能改了

## 1. 交付身份

| 项目 | 值 |
| --- | --- |
| 工单 | JOB-0113（内容包机制第四步：接 JOB-0095 内容包 v1、JOB-0105 装进口袋、JOB-0106 界面里能看能管） |
| 实现提交 | `d47f4fda7378d505cde64341694ee6fe183c0794` |
| 绑定提交 | 本文件所在提交 |
| 回滚点 | `e2f90839513b2b284c2e6542942a02611d269a1e`（JOB-0111 的绑定提交） |
| 作者 | 子代理 impl-0113 落码，主理人复核、补文档与门禁 |

## 2. 交付物

| 文件 | 动作 | 说明 |
| --- | --- | --- |
| `crates/app-api/src/content/documents.rs` | 新建（669 行） | 读/写两条入口 + 6 个私有助手 + 9 条单测 |
| `crates/app-api/src/content/mod.rs` | 改 | 新 DTO `ContentPackFileContent`、7 个原因码、`pub mod documents;` |
| `crates/app-api/src/content/store.rs` | 改 | 把 `rewrite_manifest` 提为可复用的内部入口（重算 files 行与包级摘要） |
| `crates/app-api/src/lib.rs` | 改 | 导出 `content::documents` 的公开入口 |
| `apps/studio/src-tauri/src/lib.rs` | 改 | 两条 IPC 命令 `read_content_pack_file` / `write_content_pack_file` + 注册 + 冻结清单测试 |
| `apps/studio/src/content/client.ts` | 改（895 行，+211） | 命令常量、7 个原因码、两个解码器、`requirePackPath` 本地预检 |
| `apps/studio/src/content/ContentPacksPanel.tsx` | 改（1,123 行，+306） | 表格第四列「编辑」、行内编辑区、保存/还原/重新读取、行内问题块 |
| `apps/studio/src/content/content.css` | 改（+57） | 编辑区样式 |
| `apps/studio/src/content/client.test.ts` | 改（6 条新） | 载荷形状与本地预检 |
| `apps/studio/src/content/ContentPacksPanel.test.tsx` | 改（4 条新，总 12） | 编辑区开合、保存、失败提示、原因码文案（循环 8→15） |
| `tools/dev/contracts-gen/src/main.rs` | 改（+13） | 登记 `ContentPackFileContent` |
| `packages/contracts/src/contract.test.ts` | 改 | 冻结名单加一项 + 两条新测试（27 → 29） |
| `packages/contracts/src/generated/bindings.ts` | 重生成（3,254 行） | 契约单一来源 |

## 3. 接口与原因码

| 项目 | 值 |
| --- | --- |
| 读命令 | `read_content_pack_file { pack_id, path }` → `ContentPackFileContent` |
| 写命令 | `write_content_pack_file { pack_id, path, content }` → `ContentPackFileContent` |
| DTO | `ContentPackFileContent { pack_id, path, content, bytes: String, sha256 }`，`deny_unknown_fields`，`bytes` 走十进制字符串 |
| 原因码 | `invalid-pack-path`、`unknown-pack-file`、`pack-file-too-large`（512 MB）、`pack-file-not-utf8`、`invalid-pack-json`、`pack-content-rejected`、`pack-manifest-read-only` |

## 4. 写入口的固定顺序（每一关失败都不改盘）

| 步骤 | 检查 | 失败时 |
| --- | --- | --- |
| 1 | `check_pack_id`：包名必须是单个安全路径段，≤ 64 字节 | `invalid-pack-id` |
| 2 | `crate::export::paths::validate_relative`：挡 `..`、绝对路径、反斜杠转义 | `invalid-pack-path` |
| 3 | 拒 `manifest.json`（摘要由程序算，作者不能手改） | `pack-manifest-read-only` |
| 4 | 文件必须已存在（只改不建） | `unknown-pack-file` |
| 5 | 体量 ≤ 512 MB | `pack-file-too-large` |
| 6 | 必须是合法 JSON（`serde_json::from_str::<Value>`） | `invalid-pack-json` |
| 7 | 在临时副本上重写 manifest，再 `verify::verify_entries` 核字节一致 | `pack-content-rejected` |
| 8 | 临时树 `ContentPack::load_from_dir` 走结构 / 物质 / 配方图三关 | `pack-content-rejected` |
| 9 | 两次同卷 `rename` 换目录；第二次失败把旧目录换回来 | 原错误向上抛 |
| 10 | `read_pack` 回读，核对包级摘要与那一行 `bytes` / `sha256` | `pack-content-rejected` |

读入口**不要求包能 load**：作者往往正因为包读不出来才来改它，所以读只做路径安全与「文件存在」两件事。

## 5. 单测

### 5.1 后端 `crates/app-api/src/content/documents.rs`（9 条，实测通过）

| 测试 | 断言 |
| --- | --- |
| `reading_a_document_returns_the_exact_text_and_digest` | 读回的文本与盘上逐字节相同，`bytes` 与 `sha256` 与 manifest 那一行一致 |
| `reading_a_missing_document_reports_unknown_pack_file` | 不存在的路径报 `unknown-pack-file`，不给空字符串冒充 |
| `a_path_that_escapes_the_pack_is_rejected` | `../` 逃逸路径在读和写上都被拒 |
| `writing_a_valid_document_rewrites_the_manifest_digest` | 写完以后 manifest 那一行的 sha256/bytes 与包级 `content_hash` 都变了，且新摘要能被 `verify` 认 |
| `writing_invalid_json_is_rejected_and_leaves_the_file_alone` | 坏 JSON 被拒，盘上原文件与 manifest 一字节未变 |
| `writing_content_that_fails_structure_validation_is_rejected` | 合法 JSON 但结构不合格（例如货号重复）被拒，盘上未变 |
| `editing_the_manifest_directly_is_rejected` | 直接写 `manifest.json` 报 `pack-manifest-read-only` |
| `writing_a_missing_document_is_rejected` | 只能改既有文档，新建报 `unknown-pack-file` |
| `reading_a_binary_file_reports_not_text` | 非 UTF-8 内容报 `pack-file-not-utf8` |

### 5.2 前端（client 6 条 + 面板 4 条）

- `client.test.ts`：两条命令的载荷形状（只发必需键）、`bytes` 按十进制字符串解、`sha256` 十六进制校验、缺字段即失败、`requirePackPath` 拒绝绝对路径与 `..`、原因码映射到中文句子。
- `ContentPacksPanel.test.tsx`：点「编辑」打开编辑区并载入原文、保存成功后面板显示新摘要、保存失败显示原因码中文与「盘上没有改动」、15 个原因码逐个有中文文案（原 8 → 15）。

### 5.3 契约与生成

- `cargo test -p contracts-gen` **6 passed**（含 `declarations_are_sorted_by_typescript_name`）。
- `pnpm -C packages/contracts exec vitest run` **29 passed**（27 → 29：冻结名单加一项 + 两条新测试）。
- `packages/contracts/src/generated/bindings.ts` 重生成，导出类型 106 → **108**。

## 6. 金样与计数点：本单零重钉

| 金样 | 结果 |
| --- | --- |
| `kernel-vectors --check` | OK，**4,086 B / 50 向量零 diff** |
| `world-golden --check` | **234 向量 / 33 世界零 diff** |
| 冲突集 | 仍 **767**（本单不动 `crates/world-sim/**`，没加系统） |
| 注册表系统数 | 仍 **47** |
| `SchemaVersion` | 仍 **17** |
| 物化哈希 | 不变（`a41e05b6786679e7555f2dc0bb0b005d9845f97c2642859f4721d06d0f1891bc`） |
| 内容包摘要 | 不变（`0fa3e99af84ab069c927f1e037a8b468a16e5e2ba027c16c7a0a5881e92b15d4`）—— `assets/content/**` 没动 |
| `tests/population/baseline.json` | 未动（本单改的是宿主与界面，仿真一位不变） |

零重钉正是这一单要说的事：内容包能改，但**改的是数据，不是规则**。规则代码一行未动。

## 7. 四条仓库门禁

四条门禁与 JOB-0112 在**同一棵工作树**上合跑（工作区只有一份），因此 `just verify` 的 passed 里同时包含两单的新测试。

| 门禁 | 结果 |
| --- | --- |
| `just verify` | **exit 0**，189 段 / **3,631 passed** / 0 failed / 9 ignored；contracts 29、studio 83 文件 / 1,234、python 689 in 22.40s、ui-class 909 css / 788 jsx |
| `just test-population` | **exit 0**，9 段 / 21 passed，合计 93.95 s |
| `just test-replay` | **exit 0**，2 段 / 20 passed（16 + 4） |
| `just test-e2e-rebuild` | **exit 0**，`E2E SMOKE: PASS ready_in=0.68s` |

分项实测：`cargo test -p app-api --lib` **294 passed**（`content::documents` 的 9 条包含在里面）、studio vitest **83 文件 / 1,234 条**（比 JOB-0107 的 1,224 多 10 = client 6 + 面板 4）。**更正**：本记录初版写过一条 `cargo test -p app-api --test content`（36 passed），那条命令不存在——`crates/app-api/tests/` 下没有 `content.rs`，36 这个数字来自编译日志里 `agent-runtime` 的同名集成测试，被误记成本单的证据。内容包相关测试全部在 `app-api` 的 lib 里。

## 8. 推断

- 推断：写完回读核对能抓住「重写 manifest 算错摘要」这类错误，因为 `verify_entries` 会逐文件比字节与摘要；没有针对这一条单独构造注入实验。
- 推断：两次同卷 `rename` 之间的窗口极短，进程被杀会留下 `.content-edit-*` 临时目录而不是坏包；临时目录没有清理逻辑（见 §10）。
- 推断：面板里的原因码文案覆盖了后端全部 7 个新码，因为没有共享枚举，靠人工对齐——加码时容易漏（见 §10）。

## 9. 未验证

- **没有在真实 Tauri 窗口里点过**：面板单测用 mock client，`just test-e2e-rebuild` 只验启动与 `list_worlds`，没有点开编辑区保存。
- 没测超大文档（接近 512 MB 上限）的编辑体验，也没测大包（数十份文档）下打开详情的耗时。
- 没测「保存时包正被另一个世界用着」的行为：世界物化时已经把目录读进内存，理论上不影响，未实测。
- 没测 Windows 上文件被占用（编辑器外部打开同一文件）时的 `rename` 失败路径。
- 没测短时间连续保存两次（第二次的临时目录名含 correlation id，可能撞名）。

## 10. 偏差与已知缺口

| 项 | 现状 | 影响 |
| --- | --- | --- |
| 不能新建 / 删除 / 重命名文档 | 只能改既有文档的内容 | 想加一份新模板仍要手工建包（见 docs/11 §26） |
| 保存没有冲突检测 | 不比对打开时的 sha256，后保存的覆盖先保存的 | 单人编辑没问题，多人或外部编辑器同改会静默覆盖（见 docs/11 §26） |
| 只有纯文本编辑 | 没有字段级表单、没有语法高亮、没有校验预览 | 作者要自己会写 JSON |
| 不让改 `manifest.json` | 摘要由程序算 | 刻意设计，不是缺口 |
| 临时目录可能残留 | `.content-edit-*` 在异常退出时不会被清理 | 占盘，不影响正确性 |
| 原因码靠人工对齐 | 后端 7 个新码、前端一份中文表 | 加码时容易漏（已用循环测试覆盖当前 15 个） |

## 11. 风险

- 世界正跑着时改包：已物化的世界把目录内容读进了 `WorldState`，改包不影响它；但**从该包新建的世界**会拿到新内容，两个世界的内容包摘要不再相同。这是设计意图，但用户需要知道。
- 摘要重算依赖 `store::rewrite_manifest` 的单一实现；如果将来有人绕过它直接写文件，`verify` 会在下次校验时报 `content-hash-mismatch`。
- 编辑区把整份文档读进内存渲染，文档特别大时界面会卡。
- 保存失败时依赖「旧目录换回来」这一条保证盘上干净；如果 `rename` 本身失败（权限、占用），错误会向上抛且旧目录仍在原处。

## 12. 复核入口

```
cargo test -p app-api --lib content::documents
cargo test -p contracts-gen
pnpm -C packages/contracts exec vitest run
pnpm -C apps/studio exec vitest run src/content
cargo run -q -p kernel-vectors -- --check
cargo run -q -p world-golden -- --check
```

## 13. 绑定

- 实现提交：`d47f4fda7378d505cde64341694ee6fe183c0794`（「JOB-0113：内容包里的文档能改了」）。
- 绑定提交：本文件所在提交（「JOB-0113：把验收记录绑定到 d47f4fd」）。
- 回滚：`git revert d47f4fda` 只退回宿主与界面那两层（`crates/app-api/src/content`、`studio-tauri`、`studio/src/content`、契约生成物），仿真与金样一位不动，因此回滚不需要重钉任何东西；回滚点是 JOB-0112 的绑定提交 `96b42f81a3cfff5c8caaf8e6bffa543cd242a301`。
- 一句话结论：内容包终于能在界面里改内容，而改内容仍然改不动规则——本单零重钉就是这句话的证明。
