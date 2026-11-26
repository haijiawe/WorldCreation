# JOB-0027 验证记录 — 卡片界面

> **绑定提交：`f19cf8d`**（"Land JOB-0026/0027/0028: law and information, card UI, agent import"）。
> 本文件的数字是在该提交上跑出来的。四条收口门禁在该提交上均为 exit 0 —— `just verify`（含 fmt / clippy `-D warnings` /
> 生成物 / 边界 / 资产 / kernel-vectors / world-golden / pnpm：contracts 27、studio 287）、`just test-replay`（golden 4）、
> `just test-fault-injection`（`result=PASS windows=3/3`）、`just test-e2e-rebuild`（`E2E SMOKE: PASS`、`ready_in=0.69s`、`freshness=ok`）；
> 另有 `just test-population` exit 0（两臂 `BIT-IDENTICAL`）与整仓 `cargo test --workspace --all-targets --no-fail-fast`
> **146 个 target / 2470 passed / 0 failed / 8 ignored**（`0ee27ae` 时是 141 / 2310 / 8）。
> `SchemaVersion` 仍为 **5**，`kernel-vectors` 仍 3,418 B / 44 向量、`world-golden` 仍 234 向量 / 33 世界 —— 这三个 job 都没改 `WorldState` 布局。
> 若要在别的提交上引用本文数字，先在那个提交上重跑同一组门禁。

## 1. 身份与判定

| 项 | 值 |
| --- | --- |
| Job | JOB-0027-card-ui（CAP-079 卡片库的可见界面） |
| 基线 | `HEAD = 262ac22`（工作树里另有 JOB-0028 / JOB-0029 的未提交改动，**不是本 job 的**） |
| 私有 target | `D:\WorldCreation\.tmp\target-uicards`（未使用 `.tmp\target-main`，未删任何人的 target） |
| 交付日期 | 2026-11-17 |
| 结论 | 卡片文本已经可以在 Studio 的世界页上读到；门禁 8/9 绿，第 6 项被**别人的** lint 拦下（§6 偏差 D1） |
| CAP-079 判定 | **部分**（没有变成「已交付」：编辑/删除/资源引用都没有，世界卡界面也没有；理由见 §8） |
| 判定 | **completed**（门禁 8/9 绿，第 6 项被别人 lint 拦下）；CAP-079 仍判 **部分** |

一句话结论：这一批把「只有库没有界面」补成了「库 + 第 16 条命令 + 一个能逐字读出卡片正文的面板」，
并且是用测试真的渲染出卡片文本作为证据，**但没有人真的在 Tauri 桌面窗口里点过**（§7 未验证 U1）。

## 2. 交付物

### 2.1 代码

| 文件 | 行数 | 改动 |
| --- | --- | --- |
| `crates/app-api/src/export/cards/schema.rs` | 785 | +54：`CharacterCardSummary` / `CharacterCardList` 两个 wire 类型 |
| `crates/app-api/src/export/cards/ops.rs` | 785 | +218 −14：`list_character_cards` + `character_card_ids` / `character_card_summary` / `unreadable_summary` / `problem_of` / `read_verified_card` |
| `crates/app-api/src/export/cards/mod.rs` | 350 | +3 −2：re-export |
| `crates/app-api/src/export.rs` | 630 | +6 −6：re-export |
| `crates/app-api/src/export/cards/tests.rs` | 649 | +218 −3：7 条列表测试 + 5 个夹具 helper |
| `apps/studio/src-tauri/src/lib.rs` | 2464 | +65 −10：第 16 条命令、适配器、顶部注释、两处冻结断言、拒因测试 |
| `apps/studio/src/cards/client.ts` | 540 | 新增：Tauri 接缝 + 严格解码 + stub 客户端 |
| `apps/studio/src/cards/errors.ts` | 300 | 新增：31 个拒因词 + 错误码 → 中文文案 |
| `apps/studio/src/cards/useCards.ts` | 160 | 新增：列表/详情五态状态机 |
| `apps/studio/src/cards/CardList.tsx` | 112 | 新增：卡片列表（名字/称号/来源/可读性） |
| `apps/studio/src/cards/CardDetail.tsx` | 170 | 新增：逐字正文 + 导出物事实 |
| `apps/studio/src/cards/CardsPanel.tsx` | 64 | 新增：面板 + 口径声明 + 五态 |
| `apps/studio/src/pages/WorldPage.tsx` | 432 | +26：注入 `cardsClient`、挂载 `<CardsPanel>` |
| `apps/studio/src/App.tsx` | 344 | +12：`cardsClient` 接缝（否则 `App.test.tsx` 的「零 IPC」断言会破） |
| `apps/studio/src/styles.css` | 618 | +82：`.cards` 两栏布局 + 详情排版，只用既有 token |

测试文件（新增）：`client.test.ts` 373 行、`errors.test.ts` 209 行、`CardList.test.tsx` 216 行、
`CardDetail.test.tsx` 259 行、`CardsPanel.test.tsx` 264 行；修改 `WorldPage.test.tsx`（+131 −1）、
`App.test.tsx`（+14）。

`packages/contracts/**`：**零改动**。卡片类型不在生成器覆盖范围内（`bindings.ts` 只有 projections/AI/app-info），
所以前端手写类型 + 运行时校验（`parseCharacterCardList` / `parseCharacterCardView`），与 JOB-0025 的处理方式一致。

### 2.2 文档与原始证据

| 文件 | 内容 |
| --- | --- |
| `jobs/JOB-0027-card-ui/contract.md` | 范围、冻结 wire 形状、写作用域、验收、非目标 |
| `jobs/JOB-0027-card-ui/verification.md` | 本文件 |
| `jobs/JOB-0027-card-ui/gates/*.log` | 9 条门禁的原始输出（含失败的 clippy） |
| `jobs/JOB-0027-card-ui/mutations/*.log` | 5 条真变异 + 1 条幸存变异的原始失败文本 |
| `jobs/JOB-0027-card-ui/mutations/*.baseline` | 变异前的四个源文件快照（便于复核） |
| `jobs/JOB-0027-card-ui/ui-evidence-cards-panel.html` | jsdom 渲染出的真实面板 DOM（§4.4 引用它） |

## 3. 门禁表

| # | 门禁 | 退出码 | 关键数字 / 说明 |
| --- | --- | --- | --- |
| 1 | `cargo test -p app-api --all-targets` | **0** | **278 passed / 0 failed / 1 ignored / 14 target**（基线 271/1/14，+7 全是本 job 新增） |
| 2 | `cd apps\studio\src-tauri; cargo test --all-targets` | **0** | **29 passed / 0 failed / 2 target**（与基线持平：改的是既有冻结断言，没加新测试） |
| 3 | `cd apps\studio; npx vitest run` | **0** | **287 passed / 19 文件**（基线 207/14，+80 测试、+5 文件） |
| 4 | `cd apps\studio; npm run typecheck` | **0** | `tsc --noEmit` 无输出 |
| 5 | `cargo clippy -p app-api --all-targets --all-features -- -D warnings` | **101** | **不是本 job 的失败**：`crates/world-sim/src/law.rs:544`（JOB-0029 的未提交文件）。见 §6 D1 |
| 6 | `cargo clippy -p app-api --all-targets --all-features --no-deps -- -D warnings` | **0** | `app-api` 自身零 lint（补跑，用来把 D1 与本 job 隔离） |
| 7 | `cargo fmt -p app-api -- --check` | **0** | 无 diff |
| 8 | `just check-generated` | **0** | `check-generated: OK`（`.tmp/generated` 与 `packages/contracts/src/generated` 一致） |
| 9 | `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | **0** | `ui-world-state-writes scan: 53 UI source file(s) checked, 0 hit(s)`；io-free 红线 214 文件 0 命中 |

### 3.1 门禁 1 原始输出（尾）

```
test result: ok. 147 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.33s
...
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 21 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
```

14 个 `test result:` 行合计 **278 passed / 0 failed / 1 ignored**。

### 3.2 门禁 2 原始输出（尾）

```
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

     Running unittests src\main.rs (...)

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

### 3.3 门禁 3 原始输出（尾）

```
 Test Files  19 passed (19)
      Tests  287 passed (287)
   Duration  3.47s
```

本 job 的五个新套件：

```
✓ src/cards/errors.test.ts (17 tests) 10ms
✓ src/cards/CardList.test.tsx (11 tests) 88ms
✓ src/cards/CardDetail.test.tsx (17 tests) 128ms
✓ src/cards/client.test.ts (24 tests) 14ms
✓ src/cards/CardsPanel.test.tsx (8 tests) 212ms
✓ src/App.test.tsx (12 tests) 270ms
✓ src/pages/WorldPage.test.tsx (33 tests) 883ms
```

### 3.4 门禁 5 原始输出（失败，非本 job）

```
    Checking world-sim v0.1.0 (D:\WorldCreation\crates\world-sim)
error: manual implementation of `.is_multiple_of()`
   --> crates\world-sim\src\law.rs:544:17
    |
544 |     day != 0 && now.get() % day == 0
    |                 ^^^^^^^^^^^^^^^^^^^^ help: replace with: `now.get().is_multiple_of(day)`
    |
    = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.96.0/index.html#manual_is_multiple_of
    = note: `-D clippy::manual-is-multiple-of` implied by `-D warnings`
    = help: to override `-D warnings` add `#[allow(clippy::manual_is_multiple_of)]`

error: could not compile `world-sim` (lib) due to 1 previous error
```

### 3.5 门禁 8 / 9 原始输出

```
cargo run --quiet -p contracts-gen -- --out .tmp/generated
contracts-gen: wrote bindings.ts and index.ts to D:\WorldCreation\.tmp\generated
check-generated: OK
```

```
note: database_ownership scan: 5 database-file reference(s), 10 owned-table reference(s), 0 forbidden_tables hit(s) across 3 owner(s) [agent-runtime, training, world-store]
note: ui-world-state-writes scan: 53 UI source file(s) checked, 0 hit(s); UI must reach world state only through app-api commands
```

## 4. 行为覆盖（真实输出）

### 4.1 `list_character_cards` 的 7 条新测试（全部 ok）

```
test export::cards::tests::an_unknown_world_is_refused_before_any_listing ... ok
test export::cards::tests::an_absent_cards_directory_is_an_empty_list_and_is_not_created_by_listing ... ok
test export::cards::tests::a_file_where_the_card_root_belongs_is_refused ... ok
test export::cards::tests::a_directory_whose_name_is_not_a_card_id_is_marked_not_skipped ... ok
test export::cards::tests::a_broken_card_keeps_its_row_and_is_marked_unreadable ... ok
test export::cards::tests::one_world_does_not_see_another_worlds_cards ... ok
test export::cards::tests::the_list_is_ordered_by_card_id_whatever_order_the_cards_were_written ... ok
```

对照验收清单：

| 验收 | 测试 | 断言要点 |
| --- | --- | --- |
| 空目录且不建目录 | `an_absent_cards_directory_is_an_empty_list_and_is_not_created_by_listing` | `total == 0`、`cards` 空、**列完之后 `cards/` 仍然不存在** |
| 坏卡保留行并标记 | `a_broken_card_keeps_its_row_and_is_marked_unreadable` | `total == 2`、`unreadable == 1`、坏行 `readable == false` 且 `problem` ∈ `CARD_REASONS`、好卡不受影响 |
| 非卡片目录不跳过 | `a_directory_whose_name_is_not_a_card_id_is_marked_not_skipped` | 手工 `character-not-a-card/` → `problem == "card-id-invalid"` |
| 排序确定 | `the_list_is_ordered_by_card_id_whatever_order_the_cards_were_written` | 乱序创建三张卡，列表 = `card_id` 升序 |
| 跨世界隔离 | `one_world_does_not_see_another_worlds_cards` | 世界 B 看不到 A 的卡，且 B 没有长出 `cards/` |
| 拒因：世界不存在 | `an_unknown_world_is_refused_before_any_listing` | `reason == "world-not-found"`（不是空列表） |
| 拒因：位置被文件占住 | `a_file_where_the_card_root_belongs_is_refused` | `reason == "not-a-directory"` |

### 4.2 宿主层（第 16 条命令）

`apps/studio/src-tauri/src/lib.rs` 里三条既有冻结断言**收紧**后全绿（没有放宽）：

- `commands_with_multi_word_arguments_are_registered_under_snake_case_names`：`generate_handler!` 的字符串尾部
  现在逐字要求 `…get_character_card,list_character_cards,export_character_card,import_character_card,export_world_card]`，
  并逐条拼 `#[tauri::command(rename_all="snake_case")]fn{command}(` 检查；注释从「Fifteen commands」改为「Sixteen commands」。
- `the_card_commands_stay_thin_adapters_over_the_app_api`：新增 `("list_character_cards", "CharacterCardList")` 对，
  并新增 `source.contains("world_id:String,)->Result<CharacterCardList,ApiError>")`，失败信息
  `"list_character_cards(world_id) is the registered shape"`。
- `card_command_refusals_keep_the_api_reason_and_one_studio_line`：新增列表拒因块，
  注释写明「an absent world is still a refusal, not an empty card list」。

### 4.3 前端行为覆盖

| 验收 | 文件 / 测试 | 断言要点 |
| --- | --- | --- |
| 空态 | `CardsPanel.test.tsx`「renders the empty state…」 | `cards-empty` 文本含 `这个世界还没有角色卡`，且**不是** error 卡 |
| 错误态 | `CardsPanel.test.tsx`「renders a broken cards root….」 | `cards-error` + 错误码 + correlation，没有 `cards-empty` |
| backpressure | `CardsPanel.test.tsx`「renders backpressure…」 | 第一次抛 `BACKPRESSURE` → `cards-backpressure`；点「退避后重试」后 `attempt === 2` 且列表出现 |
| 坏卡标记 | `CardList.test.tsx` 4 条 | `data-readable="false"`、`读不出来` 徽章、原因词中文+原文、**没有**「查看全文」按钮、不编造名字 |
| 文本逐字 | `CardDetail.test.tsx`「renders the description byte for byte…」 | `textContent === DESCRIPTION`，保留 `\n\n` 与行尾两个空格，`not.toContain('…')` |
| 页面上真看得见 | `WorldPage.test.tsx`「shows a card's own text on the page once the reader opens it」 | 点「查看全文」后 `card-detail-description.textContent === CARD_DESCRIPTION`，同时世界面板仍在 |
| 隔离 | `WorldPage.test.tsx`「keeps a broken cards directory inside the card panel」 | `cards-error` 出现，而 world/being/event 三个面板都没有 error |
| 零 IPC | `App.test.tsx`（既有断言） | 注入 `cardsClient` 后 `expect(invokeMock).not.toHaveBeenCalled()` 仍成立 |

### 4.4 界面证据：渲染出来的面板 DOM

`jobs/JOB-0027-card-ui/ui-evidence-cards-panel.html` 是用**真实组件** `CardsPanel` + stub 客户端在 jsdom 里渲染后
`container.innerHTML` 的落盘结果（临时证据测试跑完即删，不在交付树里留测试文件）。节选：

```html
<section class="panel" data-testid="panel-cards"><h2>角色卡（导出物）</h2>
<p class="panel__note" data-testid="cards-scope-note"><strong>卡片是导出物，不是世界状态。</strong>
它们被写到 <code>worlds/&lt;world_id&gt;/cards/</code>，不参与模拟、不进存档；删掉卡片文件不会改变世界，世界变了也不会改写已经写出的卡片。</p>
...
<p class="hint" data-testid="cards-list-summary">这个世界有 2 张角色卡，其中 1 张读不出来。按 card_id 升序排列。</p>
...
<li class="rows__item" data-testid="cards-row-ABCDEFGHIJKLMNOPQRSTUVWXYZ234567" data-readable="true" data-selected="true">
  <h3 class="rows__title">Ilya</h3>
  <span data-testid="cards-provenance-…">创建来源：手动</span>
  <span data-testid="cards-epithet-…">称号/原型：the Quiet</span>
  <span data-testid="cards-bound-…">已绑定世界中的人物</span>
  <button type="button" class="button" data-testid="cards-select-…">查看全文</button>
</li>
<li class="rows__item" data-testid="cards-row-BROKEN0000000000000000000000000" data-readable="false">
  <h3 class="rows__title">（读不出来）BROKEN0000000000000000000000000</h3>
  <span class="badge badge--warn">读不出来</span>
  <p class="hint">card.json 读不出来（格式或字段不合法）（card-document-invalid）</p>
  <p class="hint">这一行没有可显示的文本：不显示空名字，也不猜它的内容。卡片文件坏了，世界存档没有。</p>
</li>
```

详情区（点选之后），正文与文件里一样带换行：

```html
<article … data-testid="card-detail" data-card-id="ABCDEFGHIJKLMNOPQRSTUVWXYZ234567">
  <h3 data-testid="card-detail-name">Ilya</h3>
  <h4>正文</h4>
  <p class="card-detail__description" data-testid="card-detail-description">A cartographer.
Maps the coast,
and the river delta.</p>
  <p class="hint" data-testid="card-detail-verbatim-note">以上正文逐字来自卡片文件，不截断、不改写、不补全。</p>
  <h4>标签</h4>
  <ul class="card-detail__tags" data-testid="card-detail-tags"><li><code>cartographer</code></li><li><code>coastal</code></li></ul>
```

这就是「页面上真的能看见卡片文本」的证据：正文的三个换行原样出现在 `<p>` 里（CSS 用 `white-space: pre-wrap`），
不是被 `<br>` 或摘要改写过的版本。

## 5. 变异表

| # | 变异（改哪里 → 改成什么） | 结果 | 抓住它的测试 | 原始失败文本 |
| --- | --- | --- | --- | --- |
| M1 | `ops.rs`：`card_ids.sort_unstable()` → `sort_unstable_by(\|a, b\| b.cmp(a))`（降序） | **红（杀掉）** | `the_list_is_ordered_by_card_id_…`、`a_broken_card_keeps_its_row_…` | 见 §5.1 |
| M2 | `ops.rs`：`let unreadable = cards.iter().filter(!readable).count()` → `cards.retain(readable); let unreadable = 0`（坏卡静默跳过） | **红（杀掉）** | `a_broken_card_keeps_its_row_and_is_marked_unreadable`、`a_directory_whose_name_is_not_a_card_id_is_marked_not_skipped` | 见 §5.2 |
| M3 | `CardDetail.tsx`：`{card.description}` → 超过 40 字截断 + `…` | **红（杀掉）** | `CardDetail.test.tsx`「renders the description byte for byte…」 | 见 §5.3 |
| M4 | `CardList.tsx`：`list.cards.map(…)` → `[...list.cards].sort(byName).map(…)`（前端重排） | **红（杀掉）** | `CardList.test.tsx`「renders the rows in the order it was given, without re-sorting」 | 见 §5.4 |
| M5 | `errors.ts`：`if (reason === REASON_NOT_A_DIRECTORY)` → `if (false && …)`（丢掉 not-a-directory 映射） | **红（杀掉）** | `errors.test.ts`「treats a cards root that is not a directory as a broken directory…」、`WorldPage.test.tsx`「keeps a broken cards directory inside the card panel」 | 见 §5.5 |
| M6 | `ops.rs`：删掉 `card_ids.sort_unstable();`（完全依赖目录遍历序） | **绿（幸存）** | — | 见 §5.6（如实说明原因） |

### 5.1 M1 原始失败文本

```
thread 'export::cards::tests::a_broken_card_keeps_its_row_and_is_marked_unreadable' panicked at crates\app-api\src\export\cards\tests.rs:557:5:
  left: ["MU77M4P6RQM4GVJORSTFSBJV3Y2PH473", "JHOQD5B224A32U25P4FTD6I443JPQGFT"]
 right: ["JHOQD5B224A32U25P4FTD6I443JPQGFT", "MU77M4P6RQM4GVJORSTFSBJV3Y2PH473"]
thread 'export::cards::tests::the_list_is_ordered_by_card_id_whatever_order_the_cards_were_written' panicked at crates\app-api\src\export\cards\tests.rs:515:5:
  left: ["ZFUENI2G3URE54LFPCFMKJNPJWCCUFAX", "WT7KOJU2UC3EHKRRZSYZ5XK3ZLX2NALK", "QPAICD6HPI5SQA44EZW25M4IQWL443F5"]
 right: ["QPAICD6HPI5SQA44EZW25M4IQWL443F5", "WT7KOJU2UC3EHKRRZSYZ5XK3ZLX2NALK", "ZFUENI2G3URE54LFPCFMKJNPJWCCUFAX"]
test result: FAILED. 26 passed; 2 failed; 0 ignored; 0 measured; 119 filtered out; finished in 0.07s
```

### 5.2 M2 原始失败文本

```
thread 'export::cards::tests::a_directory_whose_name_is_not_a_card_id_is_marked_not_skipped' panicked at crates\app-api\src\export\cards\tests.rs:595:5:
assertion `left == right` failed
  left: 1
 right: 2
thread 'export::cards::tests::a_broken_card_keeps_its_row_and_is_marked_unreadable' panicked at crates\app-api\src\export\cards\tests.rs:551:5:
assertion `left == right` failed: a broken card is still a card directory
  left: 1
 right: 2
test result: FAILED. 26 passed; 2 failed; 0 ignored; 0 measured; 119 filtered out; finished in 0.05s
```

### 5.3 M3 原始失败文本

```
 FAIL  src/cards/CardDetail.test.tsx > CardDetail / the text is shown verbatim > renders the description byte for byte, newlines and spacing included
AssertionError: expected 'A cartographer.\n\nMaps the coast  \n…' to be 'A cartographer.\n\nMaps the coast  \n…' // Object.is equality

- Expected
+ Received

  A cartographer.

  Maps the coast  
- and the river_that_runs_a_long_way_to_the_sea.
+ and th…
      Tests  1 failed | 16 passed (17)
```

注意：断言消息里 `expected` 和 `to be` 两个字符串**看起来一样**，因为 Vitest 把过长的行折叠了；
真正的差异在下面的 diff（`and th…` 那一行）。这条变异正是「详情把文本截断」这一类。

### 5.4 M4 原始失败文本

```
 FAIL  src/cards/CardList.test.tsx > CardList / the order is the backend’s > renders the rows in the order it was given, without re-sorting
AssertionError: expected [ …(3) ] to deeply equal [ …(3) ]

- Expected
+ Received

  [
-   "cards-row-CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC",
    "cards-row-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
    "cards-row-BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB",
+   "cards-row-CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC",
  ]
      Tests  1 failed | 10 passed (11)
```

### 5.5 M5 原始失败文本

```
 FAIL  src/cards/errors.test.ts > cards errors / mapping a rejection to panel copy > treats a cards root that is not a directory as a broken directory, not an empty world
AssertionError: expected '投影请求参数无效（INVALID_ARGUMENT）' to contain 'NOT_A_DIRECTORY'
 FAIL  src/pages/WorldPage.test.tsx > WorldPage / the card panel > keeps a broken cards directory inside the card panel
AssertionError: expected '投影请求参数无效（INVALID_ARGUMENT）投影查询的参数没有被接…' to contain '卡片目录损坏'
      Tests  2 failed | 48 passed (50)
```

### 5.6 幸存者 M6：删掉排序，测试仍然全绿（如实说明）

```
test result: ok. 28 passed; 0 failed; 0 ignored; 0 measured; 119 filtered out; finished in 0.06s
```

**为什么活得下来**：卡片目录名是 `character-<CARD_ID>`，而 NTFS 的 `read_dir` 恰好按目录名有序返回，
对全大写 base32 的 `card_id` 来说「目录名序」与「`card_id` 升序」**同序**。所以在 NTFS 上，
「不排序」与「排序」的观测结果完全一致，任何黑盒测试都无法区分（要区分只能在别的文件系统上跑，
ext4 的 htree 会按哈希序返回）；改成「按名字降序」就能抓住——这正是 M1 做的。

结论：`sort_unstable()` 保留为**跨文件系统的防御性排序**（Linux/macOS/网络盘/未来换 FS），
它当前在 NTFS 上不可测；这是真实的覆盖缺口，不是断言被放宽。

## 6. 偏差

### D1（唯一未绿门禁）`cargo clippy -p app-api --all-targets --all-features -- -D warnings` 退出码 101

失败点在 `crates/world-sim/src/law.rs:544`（`manual_is_multiple_of`），属于 **JOB-0029 的未提交新文件**：

- `git status --porcelain` 里 `crates/world-sim/src/law.rs` 是 `??`（未跟踪的新文件），本 job 从未写过 `crates/world-sim/**`；
- 该 lint 来自 `rustc/clippy 1.96.0`（比该文件编写时的工具链新），与卡片无关；
- 因为 `--all-features` 会连带编译依赖，`world-sim` 编译失败就中断了这条门禁；
- 把本 job 的 crate 单独隔离出来的等价门禁 `cargo clippy -p app-api --all-targets --all-features --no-deps -- -D warnings`
  **退出码 0**（见 §3 第 6 行），证明 `app-api` 自身零 lint。

**处理**：不越界改 `crates/world-sim/**`（合同禁止），如实上报给主理人由 JOB-0029 收尾。
在 JOB-0029 修掉那一行之后，第 5 条门禁应为 0。

### D2 `packages/contracts` 零改动是预期内的偏差

卡片 wire 类型没有进生成器。按合同「只允许生成器产生的改动」，本 job 不动 contracts，
改为前端手写类型 + 运行时校验（`client.ts` 里的 `parseCharacterCardList` / `parseCharacterCardView` 逐字段校验，
包括 `total === cards.length`、`unreadable === 不可读行数`、`readable` 与 `problem` 的互斥关系）。
`just check-generated` 退出码 0 证明没有手改生成物。

### D3 前端多改了 `App.tsx`

计划里只打算挂 `WorldPage`。实际必须先给 `App.tsx` 加 `cardsClient` 接缝，否则 `App.test.tsx` 里既有的
「一次 IPC 都不许发」断言会因为新面板默认走 Tauri client 而变红（实测报错：
`expected "vi.fn()" to not be called at all, but actually been called 1 times` / `Array [ "list_character_cards", Object { "world_id": "world-1" } ]`）。
这是既有测试设计要求的正确修法（把 client 从 `App` 注入下去），不是放宽断言。

## 7. 未验证

- **U1 没有在真 Tauri 应用里点过。** 界面证据来自 jsdom 里渲染的真实 React 组件（§4.4），
  `invoke` 走的是 stub client。没有启动 `tauri dev`、没有在桌面窗口里点「查看全文」、没有截图。
  因此「IPC → Rust → 文件 → 页面」这条真链路未被端到端验证；被验证的是组件与已冻结的 wire 形状。
- **U2 没有真实卡片数据。** 证据里用的卡片是测试夹具（`Ilya` / `the Quiet`），不是某个真实世界 `cards/` 目录里读出来的。
  后端的真目录行为由 Rust 单元测试覆盖（写真的 `card.json`、真的写坏它）。
- **U3 没有世界卡界面。** `world-card.json` 与 `export_world_card` 都在库里，但本 job 只做了角色卡列表/详情。
- **U4 没有大列表性能验证。** 列表一次返回该世界全部卡片（没有分页）；上千张卡时的渲染/传输未测。
- **U5 没有跨平台验证。** 排序在 NTFS 上与遍历序不可区分（§5.6），Linux/macOS 上未跑。
- **U6 无 a11y 专项检查。** 只在既有类名/结构内实现，没做屏幕阅读器实测。

## 8. CAP-079 判定

**维持「部分」。**

理由（逐条对照能力矩阵里的口径）：

- 已经能做的：创建角色卡、读回单张、导出/导入、列出某世界的全部卡片、在 Studio 页面上**看见**卡片的全部文本字段。
- 还差的（本 job 的非目标）：卡片**编辑**、**删除**、**资源引用**（头像/立绘/音频）；世界卡的界面；
  `import_world_card` 至今没有注册成宿主命令。
- 因此「卡片能创建、能导出、能在界面上看见」成立，但「卡片是可管理的资产」不成立。

建议把矩阵行里的证据从「库 + 5 条命令」更新为「库 + 6 条命令 + Studio 角色卡面板（只读）」，判定仍是 `部分`。

## 9. 主理人需同步（本 job 不许改 `docs/**`）

1. **`docs/06-capability-matrix.md` §1.1 的 CAP-079 行**
   - 现状文字若写「卡片导出/导入（无界面）」，改为「角色卡：创建 / 读取 / 导出 / 导入 / **列表** / **Studio 只读面板**；
     世界卡：导出 / 导入（无界面）」。
   - 「证据」列补：`crates/app-api/src/export/cards/ops.rs::list_character_cards`、
     宿主第 16 条命令 `list_character_cards`、`apps/studio/src/cards/**`。
   - 判定列保持 **部分**，缺口写清：编辑、删除、资源引用、世界卡界面。
2. **`docs/03-implementation-plan.md` 的落地表**
   - 新增一行 JOB-0027：交付物 `apps/studio/src/cards/**` + `list_character_cards`（app-api + 宿主），
     状态 completed，验收口径「页面上能逐字读出卡片正文」。
   - 若表里有「宿主命令数 = 15」之类的计数，改为 **16**（`get_app_info`、`list_worlds`、`projection_query`、
     `narrative_query`、`universe_map`、`ai_status`、`set_ai_enabled`、`export_world`、`import_world`、
     `export_fate_chart`、`create_character_card`、`get_character_card`、`list_character_cards`、
     `export_character_card`、`import_character_card`、`export_world_card`）。
3. **`docs/07-studio-ui-and-projection.md`**
   - 建议新增一节「角色卡面板（导出物）」，写明：五态（loading/empty/ready/error/backpressure）、
     空态文案「这个世界还没有角色卡」、坏卡必须保留行并标记原因词、
     正文逐字展示（不截断/不改写/不补全）、以及必须可见的口径声明「**卡片是导出物，不是世界状态**」。
   - 若文档里有「面板清单」，把卡片面板与叙事/AI 面板并列列出。

## 10. 结论

- 「有库没有界面」这个缺口已经补上：`list_character_cards`（纯读、确定性排序、坏卡保留行）+ 第 16 条宿主命令 +
  `apps/studio/src/cards/**` 五个模块 + 挂在 `WorldPage` 的面板，全部有测试覆盖（Rust +7、前端 +80）。
- 「页面上真的能看见卡片文本」有渲染证据（§4.4），**但没有真 Tauri 点击验证**（§7 U1），这一条必须如实计入交付说明。
- 门禁 9 条里 8 条绿；唯一红的 clippy 由 JOB-0029 的 `crates/world-sim/src/law.rs:544` 引起，
  隔离后 `app-api` 自身为 0（§6 D1）。
- 变异 6 条：5 条真红（附原始失败文本），1 条在 NTFS 上不可测（§5.6 已说明原因与保留理由）。
