# JOB-0113 契约：内容包里的文档能改了

## 1. 身份

- 工单：JOB-0113（内容包机制的第四步，接 JOB-0095「内容包 v1」、JOB-0105「装进口袋」、JOB-0106「界面里能看能管」）。
- 触发：`docs/11` §21.1 记着「界面管生命周期不管内容」——能列包、能导入导出、能建世界，但不能改包里任何一份文档。这一单补的正是那一格。
- 回滚点：JOB-0111 的绑定提交 `e2f90839513b2b284c2e6542942a02611d269a1e`。

## 2. 目标

- **A 能读。** 给定包名与包内相对路径，返回该文档的原始文本、字节数与 sha256。不裁剪、不补换行、不重排缩进——作者改一个字段不该把整份文档重排。
- **B 能写。** 给定包名、路径与新文本，校验通过后落盘，并重算 manifest 里那一行的 sha256/字节数与整个包的 `content_hash`。
- **C 写坏了必须拒绝。** 校验顺序固定：路径安全 → 合法 JSON → 临时副本上跑 `world_content::load_from_dir` 的三关结构校验 → 换目录落盘 → 回读自检。任何一步失败都要把旧目录换回来，绝不留下半写的包。
- **D manifest 只读。** 直接改 `manifest.json` 一律拒绝——摘要由程序算，不让人手写。
- **E 界面上能改。** 内容包详情里选中一份文档，编辑、保存、还原、重新读取；失败时说清是哪一关挡住的。

## 3. 范围与所有权

**Owned**

- `crates/app-api/src/content/documents.rs`（新建）：读写两条路径与九条单测。
- `crates/app-api/src/content/mod.rs`（DTO、七个新原因码）、`store.rs`（共享入口调整）、`crates/app-api/src/lib.rs`。
- `apps/studio/src-tauri/src/lib.rs`（两条 IPC：`read_content_pack_file`、`write_content_pack_file`）。
- `apps/studio/src/content/{client.ts,client.test.ts,ContentPacksPanel.tsx,ContentPacksPanel.test.tsx,content.css}`。
- 契约三处：`tools/dev/contracts-gen/src/main.rs`、`packages/contracts/src/contract.test.ts`、`packages/contracts/src/generated/bindings.ts`。

**Forbidden**

- 不改 `crates/world-sim/**`（本单不涉仿真）、不升 `SchemaVersion`（仍 17）、不改 `assets/content/**`。
- 不做「新建一份文档」「删除一份文档」「改文件名」——本单只改既有文档的内容。
- 不做富文本/表单编辑：只给文本框。字段级表单要等「可导出字段元数据」，见 docs/11 §21.2。

## 4. 输入与约束

1. 路径必须是包内相对路径，且经 `crate::export::paths` 的路径安全检查（挡 `..` 与绝对路径）。
2. 文本必须是合法 UTF-8；写入前必须能被 `serde_json` 解析（这个包的每一份文档都是 JSON）。
3. 单份文档有大小上限（`MAX_FILE_BYTES`），超过报 `pack-file-too-large`。
4. 临时目录放在应用数据目录下、`content-packs/` 之外——换目录要求同一卷，而放进 `content-packs/` 会让列包把半成品当成坏包报出来。
5. 写完必须回读：包级摘要与那一行的 sha256 都要对得上，否则整次写入作废并把旧目录换回来。

## 5. 行为提取

| 场景 | 期望 |
| --- | --- |
| 读 `templates/goods.json` | 返回磁盘上的原文、字节数、sha256 |
| 读不存在的文件 | `unknown-pack-file` |
| 读 `../../etc/passwd` | `invalid-pack-path` |
| 读一张图片 | `pack-file-not-utf8` |
| 写合法 JSON 且结构通过 | 落盘 + manifest 重算 + 回读成功 |
| 写半截 JSON | `invalid-pack-json`，文件不动 |
| 写结构不合法（如配方自环） | `pack-content-rejected`，文件不动 |
| 写 `manifest.json` | `pack-manifest-read-only` |
| 写不存在的文件 | `unknown-pack-file` |

## 6. 验收命令

- `cargo test -p app-api --lib content::documents`（9 条）
- `cargo test -p contracts-gen`、`pnpm -C packages/contracts exec vitest run`
- `pnpm -C apps/studio exec vitest run src/content`
- `just verify`、`just test-population`、`just test-replay`、`just test-e2e-rebuild`

## 7. 交付物

- 读写两条命令与 15 个原因码（原 8 + 新 7）。
- 界面上能编辑并保存一份文档。
- 契约类型 106 → 108（`ContentPackFileContent` 与写入结果）。
- 文档与 README。

## 8. 风险与回滚

- 风险一：**写坏包**。缓解是临时副本 + 换目录 + 回读自检；这是本单最危险的部位。
- 风险二：manifest 由程序重写，手改过的格式（缩进、键序）会被统一，diff 会变大。
- 风险三：文本编辑没有字段级校验提示，作者只能靠「保存失败」发现问题。
- 回滚：`git revert` 本单实现提交；内容包目录是用户数据，回滚代码不会破坏它。
