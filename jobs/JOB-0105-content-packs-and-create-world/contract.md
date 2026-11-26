# JOB-0105 契约：自定义内核二期（用户内容包与建世界入口）

## 1. 身份

| 项 | 值 |
| --- | --- |
| 工单 | JOB-0105 |
| 名称 | 自定义内核二期：用户内容包 CRUD、`.wcpack.zip` 导入导出、`content_hash` 校验、`create_world` 入口 |
| 阶段表出处 | `docs/12-material-world-design.md:170` |
| 上游提交 | `8039837e74879d6114a31fee2db28fffe7d30773`（JOB-0108 绑定提交） |
| 依赖 | JOB-0095（内容包内核：13 份文档与校验链）、JOB-0084 系（导出导入的路径安全与安装守卫） |

## 2. 目标

**A. 用户内容包住在数据目录里，能被内核直接读。** 包目录 `<data>/content-packs/<pack_id>/`，与 `worlds/`、`agent/` 平级（`world-store::layout::CONTENT_PACKS_DIR`）。目录结构与仓库里的 `assets/content/` 同构，因此 `world_content::load_from_dir` 直接读它，不引入第二套解析器。

**B. 包的增删查改走 IPC，不在界面里拼路径。** 新增 8 条命令（31 → 39）：`list_content_packs`、`read_content_pack`、`create_content_pack`、`delete_content_pack`、`import_content_pack`、`export_content_pack`、`verify_content_pack`、`create_world`。宿主侧每条只做「取数据目录 → 转调 `app_api::content` → 记一行日志」。

**C. 导入要过三关，顺序即安全属性。** ①路径安全：每条相对路径必须落在包目录之内，不允许绝对路径、反斜杠、点段、Windows 设备名，也不允许只差大小写的重名（挡 zip-slip 与大小写不敏感文件系统上的互相覆盖）；②字节一致：按 `manifest.files` 重算包级摘要，再用真实字节重算一遍，两层都对上；③结构可读：13 份必需文档齐备、各文档 `dataset_version` 与 manifest 一致、模板之间引用得通。三关全过才落盘，任一关失败整包拒绝，不留半个包。

**D. 归档格式只接受 STORED。** `.wcpack.zip` 是 zip，但 method 必须是 0（不压缩）；遇到 deflate 明确报 `unsupported-compression` 而不是尝试解压。写入侧同写 STORED、固定 DOS 时间戳，于是同一份代码读自己写的包不需要任何协商。

**E. `create_world` 把「用户包 → 世界」接上。** 宿主命令取包目录、调 `materialise_with_pack`、按 `worldctl` 同一套落盘顺序建世界（WorldDir → 生成 → 物化 → `state_hash` → 建目录 → 会话保存 → manifest），失败时靠 `WorldInstall` 守卫整棵子树回滚。

## 3. 范围与所有权

**Owned（本单可以改）**

- 新建 `crates/app-api/src/content/`：`mod.rs`（DTO 与原因码）、`zip.rs`（读写 STORED zip）、`verify.rs`（`content_hash` 两层校验）、`store.rs`（目录 CRUD、导入导出、manifest 重写、安装守卫）。
- `crates/app-api/src/lib.rs`、`crates/app-api/src/workspace.rs`、`crates/app-api/src/export/import.rs`（把 `WorldInstall` 提为 `pub(crate)` 并加 `arm()`）。
- `crates/world-store/src/layout.rs` 与 `lib.rs`（`CONTENT_PACKS_DIR`）。
- `apps/studio/src-tauri/src/lib.rs`（8 条命令与注册）。
- 契约三处：`tools/dev/contracts-gen/src/main.rs` 的导出名单、`packages/contracts/src/contract.test.ts` 的冻结名单、`packages/contracts/src/generated/bindings.ts`。

**Forbidden（本单不动）**

- 不动 `assets/content/**`，不动 `SchemaVersion`，不动任何系统的 `META`，不动金样。
- 不做前端面板（界面接线归 JOB-0106）。
- 不引入第三方 zip 依赖。

## 4. 输入与约束

1. `pack_id` 只允许 ASCII 字母、数字、`-`、`_`，不超过 64 字节，拒绝 Windows 设备名；它就是唯一标识（内置 manifest 没有 id/name 字段，凭空造显示名会让两处都要维护、两处都可能是假的）。
2. 单个文件上限 512 MiB（`export::paths::MAX_FILE_BYTES`），总量上限 2 GiB（`MAX_TOTAL_BYTES`）；归档文件本身再放宽 16 MiB 头寸（`ARCHIVE_HEADROOM`）。
3. `content_hash` 算法与 `tools/dev/boundary-check` 完全一致：按 path 升序拼 `path\tsha256\tbytes\n` 再取 sha256。两处实现不许各写一套。
4. 导入时必须显式比对 `dataset_version` 与当前二进制 `embedded()` 的版本——`load_from_dir` 本身不比对。
5. 导入用 `load_from_dir`（它把 `origin` 置为 `ContentOrigin::User`），不许用 `parse()`（它写死 `origin: Builtin`）。
6. 空白包不是空目录：内核要求 13 份必需文档，空白包是这 13 份 + 重写过的 manifest。
7. 所有 DTO `deny_unknown_fields`；wire 上的 u64 一律用 String，避免 JS 精度问题。
8. 注释与文档一律中文。

## 5. 行为提取

| 行为 | 证据 |
| --- | --- |
| 写入的归档能原样读回 | `content::zip::tests::a_written_archive_reads_back_with_the_same_entries` |
| 同一份内容写两次字节相同 | `content::zip::tests`（确定性用例） |
| deflate 条目在读取侧就被拒 | `content::zip::tests::an_entry_that_is_not_stored_is_refused_by_name` |
| deflate 条目在导入侧也被拒 | `content::store::tests::a_deflated_entry_is_refused_instead_of_being_inflated` |
| 逃出包目录的条目被拒 | `content::store::tests::an_entry_that_escapes_the_pack_directory_is_refused`（reason = `path-escape`） |
| 目录重算的摘要与既有 manifest 一致 | `content::verify::tests`（`0fa3e99a…b15d4` 三方相等） |
| 克隆内置包复现同一 content_hash | `content::store::tests::cloning_the_builtin_pack_reproduces_the_embedded_content_hash` |
| 空白包是最小可加载包 | `content::store::tests::a_blank_pack_is_the_minimal_pack_that_the_kernel_can_load` |
| 不兼容的 dataset_version 在落盘前就被拒 | `content::store::tests::an_incompatible_dataset_version_is_refused_before_the_pack_is_written` |
| 命令表冻结 | `apps/studio/src-tauri/src/lib.rs` 的冻结字面量测试 |
| 契约类型表冻结 | `packages/contracts/src/contract.test.ts`（93 个类型） |

## 6. 验收命令

```
just verify
just test-population
just test-replay
just test-e2e-rebuild
```

四条都必须 exit 0。另外本单要求 `kernel-vectors --check` 与 `world-golden --check` **零 diff**——内容包机制长在规则代码之外，加它不该让任何世界读数变一位。

## 7. 交付物

- `crates/app-api/src/content/{mod,zip,verify,store}.rs` 与 30 条单测。
- `crates/app-api/src/workspace.rs` 的 `create_world` 与 3 条单测。
- `apps/studio/src-tauri/src/lib.rs` 的 8 条命令与注册、冻结测试。
- 契约三处同步（导出 84 → 93 个类型）与重生成的 `bindings.ts`。
- `jobs/JOB-0105-content-packs-and-create-world/contract.md` 与 `verification.md`。
- 文档：`docs/12` 阶段表、`docs/03` 设计与门禁行、`docs/06` CAP-018、`docs/11` 新节、`docs/09` OPEN-32、`README.md`。

## 8. 风险与回滚点

**风险**

1. 自写 zip 读写器是新增攻击面：只接受 STORED 且逐条过路径校验，把「解压炸弹」与「滑动窗口越界」整类问题排除在外。
2. 克隆内置包用 `include_str!` 复刻 15 份文件，二进制多约 114 KB——这是为了不把 `world-content` 的私有嵌入读取函数变成公开 API。
3. `store.rs` 约 1,494 行，超过 `AGENTS.md` 的 600 行阈值；理由是目录 CRUD、导入导出、manifest 重写、安装守卫共用同一条「读树 → 校验 → 写树 → 复核」流水线，拆开要么复制流水线，要么把私有帮助函数变成第二处公开 API。
4. 内容包没有显示名字段，`pack_id` 就是显示名，也没有重命名。
5. `create_world` 的诊断算子记 `WorldOpen`，避免改诊断 wire 块与相关冻结测试。
6. 前端未接线：8 条命令与 TS 类型就绪，但 webview 侧没有面板（归 JOB-0106）。

**回滚点**：`8039837e74879d6114a31fee2db28fffe7d30773`（JOB-0108 的绑定提交）。回滚本单不影响任何世界读数——本单零重钉正是这一点的证据。
