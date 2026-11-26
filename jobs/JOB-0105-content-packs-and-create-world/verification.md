# JOB-0105 验收记录：自定义内核二期

## 1. 身份

| 项 | 值 |
| --- | --- |
| 工单 | JOB-0105 |
| 实现提交 | 见 §8 绑定 |
| 回滚点 | `8039837e74879d6114a31fee2db28fffe7d30773`（JOB-0108 绑定提交） |
| 资料 | `jobs/JOB-0105-content-packs-and-create-world/contract.md` |

## 2. 已实测

### 2.1 交付物

| 文件 | 内容 |
| --- | --- |
| `crates/app-api/src/content/mod.rs` | 9 个 DTO（全部 `deny_unknown_fields`，u64 上 wire 一律 String）、8 个原因码、模块文档、3 条 DTO 测试 |
| `crates/app-api/src/content/zip.rs` | 自写 STORED-only zip 读写（固定 DOS 时间戳、拒 zip64/加密/注释/重名/坏 CRC/截断），8 条测试 |
| `crates/app-api/src/content/verify.rs` | `content_hash` 两层校验（清单摘要 + 真实字节），8 条测试 |
| `crates/app-api/src/content/store.rs` | 目录 CRUD、导入导出、manifest 重写、安装守卫，13 条测试 |
| `crates/app-api/src/workspace.rs` | `create_world` + `Command::CreateWorld` + `CreatedWorldAnswer`，3 条测试 |
| `crates/app-api/src/export/import.rs` | `WorldInstall` 提为 `pub(crate)` 并加 `arm()`，供 `create_world` 复用同一套落盘守卫 |
| `crates/world-store/src/layout.rs` + `lib.rs` | `CONTENT_PACKS_DIR = "content-packs"` 与再导出 |
| `apps/studio/src-tauri/src/lib.rs` | 8 条命令（31 → 39）、8 个薄适配、注册、冻结测试更新、1 条新扫描测试 |
| `tools/dev/contracts-gen/src/main.rs` + `packages/contracts/src/contract.test.ts` | 导出类型 84 → 93 |
| `packages/contracts/src/generated/bindings.ts` | 重生成（+222 行） |
| `crates/world-store/src/archive.rs` | 范围外的必要修复：模块文档里两段 4 空格缩进的布局表被 rustdoc 当 doctest 编译，包进 text 代码块。HEAD 上 `cargo test -p world-store` 本就 2 failed（CI 跑 `--all-targets` 不跑 doctest，所以一直没暴露） |

### 2.2 命令表（31 → 39）

| 命令 | 作用 |
| --- | --- |
| `list_content_packs` | 列出 content-packs 下的包，坏包进 `rejected` 而不是整条调用失败 |
| `read_content_pack` | 读一份包的详情（文件清单 + manifest 摘要） |
| `create_content_pack` | 空白包或克隆内置包 |
| `delete_content_pack` | 删包并描述删掉了什么 |
| `import_content_pack` | 从 `.wcpack.zip` 导入（三关校验） |
| `export_content_pack` | 导出成 `.wcpack.zip`，不覆盖已存在文件 |
| `verify_content_pack` | 只校验，不落盘 |
| `create_world` | 用指定内容包建世界并把它设为当前会话 |

### 2.3 三层校验与归档约束

| 关 | 拦什么 | 用例 |
| --- | --- | --- |
| 路径安全 | 逃出包目录、绝对路径、反斜杠、点段、Windows 设备名、只差大小写的重名、包内符号链接 | `an_entry_that_escapes_the_pack_directory_is_refused`、`a_symlink_inside_a_pack_is_refused` |
| 字节一致 | 清单与实际字节对不上、文件被改而 manifest 没重算、缺文件、多文件 | `a_tampered_file_is_reported_even_though_the_manifest_still_looks_right`、`a_manifest_edited_without_rehashing_is_reported`、`a_missing_and_an_unlisted_file_are_both_reported` |
| 结构可读 | 13 份必需文档、dataset_version 一致、模板互引 | `a_blank_pack_is_the_minimal_pack_that_the_kernel_can_load`、`an_incompatible_dataset_version_is_refused_before_the_pack_is_written` |

归档侧：`an_entry_that_is_not_stored_is_refused_by_name`（读取侧）、`a_deflated_entry_is_refused_instead_of_being_inflated`（导入侧）、`duplicate_names_are_refused_even_though_zip_allows_them`、`an_archive_claiming_zip64_is_refused`、`a_corrupted_payload_fails_the_crc_check`、`a_truncated_archive_is_refused_instead_of_panicking`、`two_writes_of_the_same_entries_are_byte_identical`。

### 2.4 单测

`just verify` 日志里 `content::` 开头的用例共 **30** 条，全部 ok：DTO 3、zip 8、verify 8、store 11。workspace 侧 `create_world` 3 条：`a_world_created_from_the_builtin_pack_lands_on_disk_and_becomes_the_open_session`、`creating_a_world_with_an_unknown_pack_leaves_no_world_behind`、`a_world_created_from_a_cloned_pack_records_the_user_origin`。

### 2.5 零重钉（本单最重要的读数）

| 金样 | 结果 |
| --- | --- |
| kernel-vectors | **4,086 B / 50 向量，零 diff** |
| world-golden | **234 向量 / 33 世界，零 diff** |
| 冲突表 | 不变（726，没有新增系统） |
| 物化哈希 | 不变（`a41e05b6…`） |
| 六组对照 | 不变（`baseline.json` 未动，8 条带宽测试全过） |
| SchemaVersion | 不变（17） |
| `assets/content/**` | 未动，`content_hash` 仍是 `0fa3e99a…` |

这是本单的设计意图：内容包机制长在规则代码之外，加它不该让任何世界读数变一位。零重钉就是证据，不是偷懒。

### 2.6 四条门禁

| 门禁 | 结果 |
| --- | --- |
| `just verify` | **exit 0**：189 段 / **3,583 passed** / 0 failed / 9 ignored；contracts 27；studio 79 文件 / 1,166；python 689（21.77 s）；ui-class 865 css classes / 743 jsx tokens |
| `just test-population` | **exit 0**：9 段 / 21 passed（baseline 37.88 s、budget 29.03 s、coverage 0.78 s、migration 10.31 s、money 1.46 s、movement 1.39 s） |
| `just test-replay` | **exit 0**：16 + 4 |
| `just test-e2e-rebuild` | **exit 0**：`E2E SMOKE: PASS exe=studio-host.exe ready_in=0.68s`，freshness ok、`list_worlds` 往返一次、干净退出 |

`just verify` 一次通过，没有需要修的失败。

## 3. 推断

1. **格式化与压缩的取舍是安全的**：只接受 STORED 意味着不必实现 inflate，于是「解压炸弹」与「滑动窗口越界」这两类整类问题不存在。代价是归档比 deflate 大——内容包是几百 KB 的 JSON，可接受。
2. **`pack_id` 就是身份**这件事在缺显示名字段时是可用的：内置 manifest 本来就没有 id/name，造一个显示名只会制造第二个真相。
3. **`create_world` 复用 `WorldInstall` 守卫**比新写一套回滚可靠：同一段「目录建了就保证失败会删」的代码已经在导入世界路径上被崩溃注入验证过。

## 4. 未验证

1. **外部工具产出的 deflate 归档没有正例**：只验证了「明确拒绝」，没验证 WinRAR/7-Zip 默认压缩的包被拒时错误信息对用户是否可懂。
2. **大包**：没有实测接近 512 MiB / 2 GiB 上限的包；上限逻辑有单测，但没有端到端的真实大文件。
3. **非 ASCII 路径**：`pack_id` 限 ASCII，但包内文件名允许 UTF-8；没有在真实 Windows 文件系统上测中文文件名往返。
4. **多包共存的实际世界**：只用内置包与克隆包建过世界，没有建过「两个用户包分别建两个世界再互相切换」。
5. **前端没有面板**：8 条命令与 TS 类型就绪，但 webview 侧零调用，所以「用户能否真的完成一次导入」在界面上尚未验证（归 JOB-0106）。

## 5. 偏差

1. **前端未接线**：本单只做后端；界面归 JOB-0106。
2. **内容包无显示名字段**：`pack_id` 即显示名，无重命名。
3. **「空白包」不是空目录**：13 份必需文档 + 重写 manifest，`file_count` 报 12。
4. **克隆内置包用 `include_str!` 复刻 15 份文件**：二进制多约 114 KB，换来 `world-content` 的私有嵌入读取函数不必变成公开 API。
5. **zip 写出器是自写的**：固定 DOS 时间戳、STORED、不支持 zip64/加密/注释，只保证与自己及外部 STORED 归档互通。
6. **`create_world` 的诊断算子记 `WorldOpen`**：避免改诊断 wire 块与相关冻结测试。
7. **`store.rs` 1,494 行超 600 行阈值**：单一关注点「内容包如何落盘与搬运」，拆开会复制流水线或扩大公开 API。
8. **`archive.rs` 的文档修复在本单范围外**：HEAD 上 `cargo test -p world-store` 本就 2 failed（doctest），不修则门禁红。

## 6. 剩余风险

1. 自写 zip 解析器是新增攻击面；只接受 STORED 且逐条过路径校验把主要类别排除了，但「畸形但长度自洽」的头部仍需 fuzz 才能说安全。
2. `MAX_TOTAL_BYTES = 2 GiB` 与 `MAX_FILE_BYTES = 512 MiB` 对内容包而言极宽松；真正的防线是「13 份必需文档 + 结构校验」，上限只防意外。
3. 导入是「先解到临时树再整体搬入」，大包时会短暂占用双倍磁盘。
4. 删除是直接删目录，没有回收站语义。
5. 内容包与世界之间的绑定只体现在世界自己的 `WorldState.material.catalog`；包被删掉后既有世界仍能跑（这是刻意的），但用户可能以为删包会让世界坏掉。

## 7. 复核入口

```text
cargo test -p app-api content::
cargo test -p app-api workspace::
cargo test -p world-store
cd packages/contracts; pnpm exec vitest run
just verify
```

## 8. 绑定

| 项 | 值 |
| --- | --- |
| 实现提交 | `8d17108a4bd87c42bbfe536be414803a0b527a48`（JOB-0105：内容包能装进口袋了） |
| 回滚点 | `8039837e74879d6114a31fee2db28fffe7d30773`（JOB-0108 绑定提交） |
| 本记录提交 | 本文件所在的绑定提交（说明为「JOB-0105：把验收记录绑定到 8d17108」） |

