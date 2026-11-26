# JOB-0027 — 卡片界面（CAP-079 已交付的卡片库，做成看得见的界面）

- 状态：completed（2026-11-17 交付；CAP-079 判定维持**部分**——编辑/删除/资源引用仍未做，见 `verification.md` §8）
- 归属能力：CAP-079（角色卡 / 世界卡导出物）的「可见」缺口；不改变卡片文件格式
- 上游依赖（已交付，不要改）：CAP-079 冻结的卡片库
  `crates/app-api/src/export/cards/{mod.rs,ops.rs,schema.rs,artifact.rs}`、宿主五条卡片命令、`docs/06` §1.1 的 CAP-079 行
- 上游契约文本：`docs/06-capability-matrix.md`（CAP-079 行）、`docs/03-implementation-plan.md`（落地表）、
  `docs/07-studio-ui-and-projection.md` §3（五态）与 §9.6（旁路/导出物标注口径）

## 1. 目标

CAP-079 的卡片库已经交付：能创建、能读回、能导出、能导入，文件格式冻结
（`CARD_SCHEMA_VERSION = 1`、manifest 7 键、无时间戳），但**只有库没有界面**。用户的原话是
「这一切都是文字，可能会上 UI」——所以这一批的验收标准不是再交一层库，而是**页面上真的能看见卡片文本**。

```
cards/ 目录  →  app-api list_character_cards  →  宿主第 16 条命令  →  Studio 角色卡面板
   (已有)           (本 job 新增)                    (本 job 新增)         (本 job 新增)
```

**这不是新能力，是把已交付的东西变得可见。** 不改卡片文件格式、不改确定性规则、
不让卡片参与模拟或写进存档。

## 2. 写作用域（严格）

可写：

- `crates/app-api/src/**`（仅限 cards 相关的只读列表与必要的类型导出）
- `apps/studio/src-tauri/src/**`
- `apps/studio/src/**`
- `packages/contracts/**`（**只允许**由生成器产生的改动；本 job 实际零改动）
- `jobs/JOB-0027-card-ui/**`

禁止：`crates/world-sim/**`、`crates/world-domain/**`、`crates/world-store/**`、`docs/**`、`README.md`、
`tests/population/**`、`tools/**`。**不要动 git**（不提交、不切分支、不 stash）。

## 3. 冻结的对外形状（施工必须逐字对齐，不许自行改名）

### 3.1 app-api

```rust
pub fn list_character_cards(
    data_dir: &Path,
    world_id_hex: &str,
    correlation_id: &str,
) -> Result<CharacterCardList, ApiError>;
```

- 纯读：不建目录、不写快照、不推进 tick、不触发模型。
- `cards/` 目录不存在 → `Ok` 空列表（**不创建目录**）。
- 排序：`card_id` 升序（ASCII 字节序），与 `read_dir` 的遍历顺序无关，两次调用结果相同。
- 坏卡片**不许让整个列表失败**，也**不许静默跳过**：那一行仍然出现，标记为不可读并带上原因词。
- 世界不存在 → 与既有 `get_character_card` 相同的 `world-not-found` 拒绝（不是空列表）。

### 3.2 wire 形状（serde，snake_case，`deny_unknown_fields`）

```json
{
  "world_id": "0f2c…",
  "total": 2,
  "unreadable": 1,
  "cards": [
    {
      "card_id": "QPAICD6HPI5SQA44EZW25M4IQWL443F5",
      "readable": true,
      "name": "Ilya",
      "epithet": "the Quiet",
      "created_by": "manual",
      "being_bound": false,
      "problem": null
    },
    {
      "card_id": "character-not-a-card",
      "readable": false,
      "name": null,
      "epithet": null,
      "created_by": null,
      "being_bound": false,
      "problem": "card-id-invalid"
    }
  ],
  "correlation_id": "corr-list-001"
}
```

- `total` = `cards.len()`；`unreadable` = `cards` 中 `readable == false` 的条数。
- `problem` 的取值只用两个**闭集**：`CARD_REASONS` 的 31 个词之一（拒因里带了 reason 时），
  否则是 `ErrorCode::as_str()` 的拼写（如 `INTERNAL`）。`problem` 为 `None` **当且仅当** `readable == true`。
- 不可读行**不带任何文本字段**（`name`/`epithet`/`created_by` 都是 `null`）：不显示空名字，也不猜内容。

### 3.3 宿主 IPC 命令（第 16 条）

```rust
#[tauri::command(rename_all = "snake_case")]
fn list_character_cards(
    app: tauri::AppHandle,
    workspace: tauri::State<'_, Mutex<Workspace>>,
    world_id: String,
) -> Result<CharacterCardList, ApiError>
```

- 命令名固定 `list_character_cards`；错误信封复用既有 `ApiError`，**错误码闭集不许新增**。
- 与其余五条卡片命令一样：取 `correlation_id`、取 `data_dir`、拿 workspace 锁、委托 `call_list_character_cards`。
- 顶部注释从「Fifteen commands」改为「Sixteen commands」，`generate_handler!` 与两处冻结断言同步，
  **不放宽断言**。

### 3.4 前端模块 `apps/studio/src/cards/`

| 文件 | 职责 |
| --- | --- |
| `client.ts` | Tauri 接缝：`listCards({worldId})` / `getCard({worldId, cardId})`；严格解码 + 运行时校验；`createStubCardsClient` 供测试注入 |
| `errors.ts` | 封闭错误码/拒因 → 中文文案；31 个 reason 词全覆盖，未知词显式降级而不是静默 |
| `useCards.ts` | 列表与详情的五态状态机（loading / empty / ready / error / backpressure），单调 token 丢弃过期响应 |
| `CardList.tsx` | 列表：名字、称号/原型、创建来源（手动/AI/数值推算）、是否可读、坏卡标记 |
| `CardDetail.tsx` | 选中后逐字展示卡片全部文本字段，不截断、不改写、不补全 |
| `CardsPanel.tsx` | 挂到 `WorldPage` 的面板：标题、口径声明、五态、列表 + 详情 |

- 挂在 `WorldPage`：与「世界 / 事件 / AI / 叙事」并列，顺序为 世界 → 人物 → 事件 → 叙事 → **卡片** → AI。
- 面板必须显式标注：**卡片是导出物，不是世界状态**（与叙事面板「不是世界状态」同一口径）。
- 前端**不许**直接读文件系统或 Tauri 之外的 IO；一切经 client 接缝，测试可注入 stub。
- TypeScript wire 类型手写 + 运行时校验：卡片类型不在 `packages/contracts/src/generated/bindings.ts` 里
  （生成器只覆盖 projections/AI/app-info），手改生成物是被禁止的，所以沿用 JOB-0025 的做法。

## 4. 硬约束

1. 不升 `SchemaVersion`（仍是 5）；不改卡片文件格式（`CARD_SCHEMA_VERSION` 仍 1、manifest 仍 7 键、**不许出现时间戳**）。
2. 宿主命令数从 15 变成 16；顶部注释与冻结断言必须同步，**不许放宽断言**。
3. 前端不新增依赖、不引入新的 CSS 框架；样式只用 `styles.css` 既有 token 与类名。
4. 不许在 UI 里伪造卡片文本：没有卡时显示空态，读失败显示错误态，坏卡不许补一个假名字。
5. 私有 target：`$env:CARGO_TARGET_DIR='D:\WorldCreation\.tmp\target-uicards'`（不要用 `.tmp\target-main`，
   也不要删别人的 target）。`apps/studio/src-tauri` 是**独立 workspace**，跑道它的 cargo 必须先 `cd apps\studio\src-tauri`。
6. 顺序纪律：**先编译 → 测试绿 → 变异 → 最后写文档**。

## 5. 验收（每条都要有可复核的证据）

1. **空目录**：没有 `cards/` 的世界 → `total: 0`、`cards: []`，**且列完之后目录仍然不存在**（列表不建目录）。
2. **坏卡不静默**：把某张卡的 `card.json` 写坏 → 该行仍然出现、`readable: false`、`problem` 是冻结原因词；
   另一张好卡照常可读（一张坏卡不毒化整个列表）。
3. **非卡片目录**：手建 `character-not-a-card/` → 该行出现并标记 `card-id-invalid`，不是被跳过。
4. **排序确定**：三张卡打乱创建顺序 → 列表按 `card_id` 升序，与创建/遍历顺序无关。
5. **跨世界隔离**：世界 A 的卡不出现在世界 B 的列表里，且列表不会替 B 建 `cards/`。
6. **拒因**：世界不存在 → `world-not-found`；`cards/` 位置被文件占住 → `not-a-directory`。
7. **宿主层**：第 16 条命令注册、`rename_all = "snake_case"`、薄适配器、拒因透传四条断言都在。
8. **前端**：`client.ts` / `errors.ts` / `CardList.tsx` / `CardDetail.tsx` 各有 vitest 覆盖，
   至少包含空态、错误态、坏卡标记、文本逐字展示四种；`WorldPage` 里有一条「页面上真的看得见卡片正文」的断言。
9. **≥3 条真变异**，每条要真让测试变红，附原始失败文本；活下来的变异如实说明原因。
10. 文档：`jobs/JOB-0027-card-ui/{contract.md,verification.md}`，UTF-8 无 BOM、LF、结尾有换行。

## 6. 非目标（本 job 明确不做）

- 卡片**编辑**、**删除**、**重命名**：只读列表 + 只读详情。
- 角色卡的**资源引用**（头像/立绘/音频等）：卡片格式仍只有文本字段。
- 世界卡的界面：`export_world_card` / `import_world_card` 已有库，本 job 只做角色卡列表；
  `import_world_card` 至今未注册为宿主命令，本 job 不改这一点。
- `packages/contracts` 的生成器扩展：不为卡片类型新增 codegen，前端手写 + 运行时校验。
- 任何 `docs/**` 改动：需要主理人同步的三处列在 `verification.md` §9。

## 7. 已知的坑

- 后端排序必须真的按 `card_id`，不能靠文件系统凑巧按名字返回（NTFS 恰好按名字序，所以「删掉排序」
  这条变异在 NTFS 上测不出来 —— 见 `verification.md` §5 的幸存者说明）。
- 坏卡必须**保留行**：`retain(|c| c.readable)` 这类写法会让「坏卡标记」的验收整体失效。
- 前端 `invoke` 在测试里必须 mock；`App.test.tsx` 有一条「一次 IPC 都不许发」的断言，
  新面板的 client 必须从 `App` 一层注入下去，否则它会成为唯一漏出来的 IPC 调用。
- 列表 effect 是异步的：空态断言要 `findBy`/`waitFor`，同步 `getByTestId` 会先看到 loading。
- PowerShell 的 `Copy-Item` 会保留备份文件的 `LastWriteTime`，还原变异后 cargo 可能认为目标「没有变」而
  跳过重新编译 —— 还原后必须 touch 一下或 `cargo clean -p <crate>`。
