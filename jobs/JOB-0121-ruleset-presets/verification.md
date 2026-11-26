# JOB-0121 验收：命名规则集预设

## 已实测

| 检查 | 命令 | 结果 |
| --- | --- | --- |
| 内容层校验 | `cargo test -p world-content` | 32 passed / 0 failed（含 5 条预设校验：id 非法、id 重复、`name_zh` 空白、`rules` 写错并点出预设 id、未知键） |
| 应用层单测 | `cargo test -p app-api --lib` | 306 passed / 0 failed（含 `a_chosen_ruleset_layers_on_top_of_the_pack_rules`、`the_standard_ruleset_materialises_the_same_world_as_no_ruleset`、`an_unknown_ruleset_is_refused_with_the_available_ids`） |
| 契约一致性 | `just verify` 的 `check-generated` | 通过（`WorldStateDto.world_ruleset` 与 `WorldStateViewDto.revision` 都已在 `packages/contracts/src/generated/bindings.ts`） |
| 四条门禁 | `just verify` | 见下节读数 |

## 金样重钉（逐处解释）

* `tests/kernel-vectors/golden/kernel-vectors.txt`：4 行变化 —— 两条信封的 `schema_version` 20 → 21，
  以及两条随之变化的 `blake3`（信封字节里带着 schema）。向量条数仍是 50。
* `tests/world-golden/golden/world-golden.txt`：**1 行**变化 —— `world.dataset.content_hash`，
  因为内容包多了 `templates/rulesets.json`（manifest 只列文档清单与哈希，多一份文档就换一次
  包哈希）。生成器本身没改，其余 233 个向量逐字节不变。
* `crates/app-api/src/materialise.rs` 的 `REALISTIC_EARTH_SEED_ONE_STATE_HASH`：重钉为
  `a911ab49f4615c27fbcfe64890c857b91e91ed93b272f203a36dbdc1f40d2321`。变化来自两处字节：
  `WorldState` 末尾多一个 `world_ruleset: None`（postcard 里是一个 `0` 字节）与 `SchemaVersion` 21；
  规则读数一位没变——`a_pack_without_a_rules_section_materialises_the_default_rules` 仍钉着这点。
* `tests/population/baseline.json`：六组**只有 `state_hash` 换**，计数逐位不变
  （691/20/329、929/65/136、932/65/133、980/12/32、976/36/60、913/65/152）。原因是同样的字节变化；
  `state_hash` 本来不是硬门禁，重钉是为了让「这次跑的是不是记录里那一版」还查得出来。

## 未验证

* 界面这一半是在子代理交回之后补做的（见 §「界面一半」），补做的部分有测试；但**没有在真
  Tauri 窗口里点过一遍**——所有前端用例都在 jsdom + 桩客户端下跑。
* 没有新增「列出预设」的只读命令：界面走既有的 `read_content_pack_file` 读同一份文档，
  再在客户端解析（理由写在「偏差」第二条）。
* `apps/studio/src-tauri` 是独立 workspace，`just verify` 不编译它，本单也没跑它的测试。

## 偏差

* 原计划「新增只读 IPC 列出预设」改成「前端读同一份文档再解析」：包在载入时已经由
  `world-content` 校验过 `templates/rulesets.json`（id 形状与唯一性、`name_zh` 非空、`rules`
  段与包 `rules` 同一套校验），而界面只需要一个提示性的选项表——权威判定仍在宿主
  `materialise_with_pack_and_ruleset`（点错 id 会报 `unknown-ruleset` 并列出可用 id）。多一条
  命令就要多一处命令注册、契约登记与测试，换来的只是省掉一次本地解析。
* clippy 对 `create_world` / `create_world_of` 报了 `too_many_arguments`（8/7）。处理方式是加
  `#[allow(clippy::too_many_arguments)]` 并写明理由（参数逐个对应 IPC 字段），没有为凑数拆结构体。

## 剩余风险

* 预设只在建世界时可选定，落地后就固定；「中途换规则集」没有实现，也不打算实现（会破坏
  逐位可重放）。
* 内容包升级换了同名预设的规则内容时，旧世界仍记 `world_ruleset = "harsh"`，但实际规则是
  当时那一版——`state_hash` 能证明世界没变，语义上要靠内容包版本号去解释。

## 界面一半（子代理交回后补做）

子代理 `impl-ruleset` 跑到 14 分 36 秒后无声失败，后端半成品留在工作树上，界面一半没动。
接手后补的部分：

| 文件 | 做了什么 |
| --- | --- |
| `apps/studio/src/content/rulesets.ts` | 新增 `parseRulesets(text)`：把 `templates/rulesets.json` 的原文读成 `{ id, nameZh }[]`，形状不对的行跳过、同 id 只留第一条、整份读不懂就当没有预设 |
| `apps/studio/src/content/client.ts` | `ContentPackClient` 加 `readRulesets(packId)`：走既有 `read_content_pack_file` 读固定路径，只把 `unknown-pack-file`（老包没有这份文档）当空数组，其它失败照抛 |
| `apps/studio/src/content/ContentPacksPanel.tsx` | 打开一个包就重读它的预设并把选择清空；建世界表单加下拉框（首项「不选」= 按包自己的 `rules` 段），选中后 `createWorld` 带 `ruleset` |

前端测试（21 + 6 + 15 = 42 条，`src/content` 三个文件全绿）：

| 用例 | 钉住什么 |
| --- | --- |
| `parseRulesets` 六条 | 顺序、读不懂、单行形状不对、id 字符集与 32 字节上限、同 id 去重、名字修空白 |
| `readRulesets` 两条 | 固定读 `templates/rulesets.json` 且带 `pack_id`；`unknown-pack-file` → `[]`，其它原因照抛 |
| 面板两条 | 下拉框列出包里那两条、选 `harsh` 后 `createWorld({ ruleset: 'harsh' })`；读失败时只剩「不选」而建世界照常（`ruleset: null`） |

同时把原有那条「用这个包建世界」的断言补上 `ruleset: null`——载荷现在确实多带了这一个键。

## 绑定

| 项 | 值 |
| --- | --- |
| 实现提交 | `0280ecb7acc34be216c8d450980df95445d6ce68`（JOB-0121：世界开局可以选一套命名规则集） |
| 回滚点 | `f8463eb038a3da1ddc989f4d50a19cdbedf9083e`（JOB-0122 的实现提交，本单之后） |
| 内容 | 21 个文件，+867 / −62 |
| 金样 | kernel-vectors 4 行、world-golden 1 行、`REALISTIC_EARTH_SEED_ONE_STATE_HASH`、`tests/population/baseline.json` 六条 state_hash |
| 界面一半的提交 | `398a138`（10 个文件，+403 / −11；只动 `apps/studio/src/content/**` 与文档，零金样） |

回滚办法：`git revert 0280ecb` 一次即可回到「开局只有包自带规则」的样子；金样会跟着回滚，不需要单独重钉。
