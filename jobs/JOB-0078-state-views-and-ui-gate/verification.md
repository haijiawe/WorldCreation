# JOB-0078 验收记录：把「现状」四层搬上界面，并让界面缺失的那一类错误能被门禁抓到

- 判定：**completed**
- 能力：无新增 CAP（读口补齐）；CAP-044、CAP-096 等状态不变
- 起始 HEAD：`3ca77e1`
- 落地提交：`47bf2a6`
- 规模：`79 个文件，+14,374 / −2,884（79 files changed, 14374 insertions(+), 2884 deletions(-)）`

## 1. 交付了什么

### 1.1 后端：一族新的只读投影（第 31 条命令）

| 文件 | 行数 | 字节 |
| --- | ---: | ---: |
| `crates/app-api/src/state_view/mod.rs` | — | 8,078 |
| `crates/app-api/src/state_view/geography.rs` | — | 7,291 |
| `crates/app-api/src/state_view/economy.rs` | — | 7,619 |
| `crates/app-api/src/state_view/ecology.rs` | — | 3,294 |
| `crates/app-api/src/state_view/civilization.rs` | — | 5,317 |
| `crates/app-api/tests/state_view.rs` | 725 | 27,372 |

`world_state_view(world_id, layer)` 的封套是 `{ layer, world_id, tick, view }`。
**没有 `coverage` 字段**，这是刻意的：`coverage` 回答的是「这一段窗口里的事实读不读得出来」，
而这四层读的是当前状态，根本没有窗口。两族分家写在 `mod.rs` 的模块文档里，
`crates/app-api/src/views/coverage.rs` 一个字节都没改。

四个 body：`GeographyView`（region/location 逐行 + 栅格尺寸 + 总承载与总存粮）、
`EconomyView`（国库、货币总量、钱包前 50 行、市场逐行含 `chartered_at`、粮与餐总量）、
`EcologyView`（物种逐行 + 总量 + 按营养级分组）、`CivilizationView`（阶段、起始 tick、
已发现科技、下一项科技的**两条**门槛）。`NextTechRow.blocked_by` 是三个字面量
`"population"` / `"contact"` / `"none"`，两条都不满足时报 `"population"`——与模拟侧
`civilization_stage_system` 的检查顺序一致（先看人口）。

契约面：冻结导出类型 **63 → 78**（`tools/dev/contracts-gen/src/main.rs` 与
`packages/contracts/src/contract.test.ts` 两侧逐项一致，我用脚本对过），
`bindings.ts` 1944 → **2337 行**。

### 1.2 前端：一个容器 + 四个面板 + 第 8 个页签

| 文件 | 行数 | 字节 |
| --- | ---: | ---: |
| `apps/studio/src/state/client.ts` | 472 | 17,234 |
| `apps/studio/src/state/errors.ts` | 334 | 13,128 |
| `apps/studio/src/state/StateViewPanel.tsx` | 360 | 13,567 |
| `apps/studio/src/state/state.css` | 355 | 9,819 |
| `apps/studio/src/state/geography/GeographyPanel.tsx` | 486 | 20,664 |
| `apps/studio/src/state/geography/EcologyPanel.tsx` | 259 | 10,726 |
| `apps/studio/src/state/geography/geo.css` | 309 | 8,688 |
| `apps/studio/src/state/economy/EconomyPanel.tsx` | 706 | 30,466 |
| `apps/studio/src/state/economy/economy.css` | 493 | 12,663 |
| `apps/studio/src/state/civilization/CivilizationPanel.tsx` | 375 | 14,986 |
| `apps/studio/src/state/civilization/civilization.css` | 401 | 9,699 |
| 四个测试文件 | — | 18,509 + 8,702 + 15,864 + 11,957 + 10,858 + 15,908 + 12,415 |

挂载点是世界页的第 8 个页签「现状」（插在「诊断」与「五层」之间），内部四层切换，
与「五层」同构——而不是在世界页顶层再加四个页签。容器只取当前层，四个面板是
**纯展示组件**（props 只有 body，不发请求、不管加载与错误）。

### 1.3 设计系统打磨（一个人只改 CSS，零 `.tsx`）

七个 CSS 文件 +678 / −225：`theme/tokens.css` 160 行/7,648 B、`theme/widgets.css` 427 行/9,950 B、
`styles.css` 1,717 行/40,917 B，另加 `cards.css`、`pages/world.css`、`approvals/approvals.css`、
`models/models.css`。

新增 24 条令牌并把 6 个旧名改成指向新阶（不留第二套数字）：七档字号阶、五档行距
（正文 **1.45 → 1.6**，这是「中文行距太挤」的根因）、`--font-numeric: tabular-nums`、
两级阴影、两档行高、滚动条取值。替换 **69 处**硬编码字号、**122 条**间距声明。
三条全局规则：焦点环（2px + 2px offset，并对 `.dock__body`/`.layer-table` 两个裁剪容器
内缩成 `-2px` 以免被切）、细滚动条（全仓仅此一处定义）、`prefers-reduced-motion` 全关。

### 1.4 新门禁 `tools/dev/ui-class-check.py`

三类检查，任一失败 exit 1：孤儿类（JSX 用了、CSS 没定义）、死样式（CSS 定义了、
前端任何字符串字面量都没提到）、已知漂移名（`transfer-item`）。已并入 `just lint`。
最终读数：`OK (652 css classes, 550 jsx tokens, 0 orphans, 0 dead blocks)`。

## 2. 行为证据

### 2.1 四层都读得到真数据（浏览器里核对过）

用演示世界（`realistic_earth`，seed 3，tick 4000，767 存活 / 18 地点）：
地理层列出 18 个地点与各自承载；经济层显示国库与市场（含 JOB-0077 刚做的
`chartered_at` 挂牌 tick）；生态层列出物种与按营养级分组的生物量;
文明层显示当前阶段、起始 tick 与下一项科技的两条门槛进度。

### 2.2 面板不编数据（四条硬纪律，都有测试钉住）

| 纪律 | 做法 | 钉住它的测试 |
| --- | --- | --- |
| 没有名字表的编号只显示编号 | `climate_code` / `trophic_code` 原样显示数字 | 文明的测试 `not.toMatch(/生产\|消费\|顶级/)` |
| 字段名撒谎时列头要纠正 | `regen_per_tick` 实际每 6 tick 才跑一次（`resource_system::RUN_EVERY_TICKS = 6`），列头写「**每 6 tick 再生（克）**」 | 地理测试断言列头文本 |
| 百分比不进位 | `Math.floor`，因为 1999/2000 若进位会先宣布 100% 却仍卡在门外 | 文明的 2000 门槛边界测试 |
| 截断的窗口必须写明 | `purses` 只取前 50 行，文案写「明细之和不等于居民手中的钱」 | 经济的截断测试 |

价格列头写「价格（内部刻度）」，全文件不出现「金币 / 元」——模型里没有货币单位。

### 2.3 `i64` 在运行时是 `number`，不是 `bigint`

这是本 job 撞到的一处**契约谎言**：`bindings.ts` 按 ts-rs 默认把 `i64` 生成为 `bigint`，
但 Rust 侧是裸 `i64` 且没有自定义序列化器，serde 发的是 JSON number，
**运行时前端拿到的是 `number`**。生成物自己也在 `bindings.ts:64` 的注释里承认了这个坑，
只给 `last_latency_ms` 单独覆盖成 `number`。

处理方式：所有数量字段按 `number | bigint` 处理，解码时两种都接受
（`readQuantity`），出字面量只经 `formatQuantity` 做纯 `String()`，
**绝不跨这条边界做算术**（`bigint + number` 会直接抛 TypeError）。
生成物本身没去改——那要动 78 个类型的 wire 语义，另开一单。

全仓只在一处让步：`EMPTY_STATE_VIEWS` 字面量末尾一次
`as unknown as Readonly<StateViewBody>`，注释写明「末尾那次断言是对生成物 `bigint`
谎言的唯一让步」。**没有把 `BigInt(0)` 散落全仓。**

## 3. 这一轮最重要的发现：prop 四环接缝

`stateViewClient` 这个 prop 需要在**四个环**上全部出现才算通：声明（`Props`）→
解构（组件参数表）→ 转发（中间组件）→ 造节点（真正传给面板）。本轮漏了两次：

| # | 漏在哪 | 症状 | 怎么发现的 |
| --- | --- | --- | --- |
| 5 | `WorldPage` 内层 `WorldFrame` 的**解构表** | `tsc` 报 `TS6133 'stateViewClient' is declared but its value is never read` + `TS2552 Cannot find name 'stateViewClient'` | 编译器 |
| 6 | `App.tsx` **完全没有这个 prop** | 测试往 `<App>` 上注入替身被静默丢弃，`WorldPage` 用模块默认的真客户端，`invoke` 被打了一次 | 测试 |

第 6 条是**没有任何编译器或静态检查能抓到**的：`App` 的 props 里没有这个字段，
JSX 多传一个未知属性在 TypeScript 里不报错（它不是 excess property check 的场景），
运行时 React 直接忽略。唯一的发现途径是「断言『什么都没到 Tauri』的测试变红」。

加上此前的四次（槽位被路由函数丢弃、槽位 `worldId` 是「偏好」不是「选中」、顶栏丢读数、
`onOverview` 声明了没解构），这是**同族接缝缺陷的第六次**。六次都在
「谁的写作用域都不覆盖」的那一行上——所以集成必须由做集成的人自己写，
不能指望各单元在自己的边界内把它接对。

## 4. 变异与反向验证

门禁本身也需要反向验证，否则「绿」可能只是它从来没查过。

**`ui-class-check.py` 的负向控制**（改动前后各跑一次）：

1. 删掉 `apps/studio/src/state/economy/economy.css` 里我刚补的 `.economy-market__chartered`
   规则 → 门禁立刻从 `OK` 变 `FAIL`，报出该孤儿。恢复后复绿。
2. 给 `apps/studio/src/pages/WorldPage.tsx` 临时加一个 `className="world-page"`
   （被删掉的那个真孤儿）→ 门禁报孤儿。恢复后复绿。
3. `KNOWN_DRIFT` 项：在任意 CSS 里搜 `transfer-item` 应当 0 命中；这条检查目前是
   「防复发」而不是「当前有红」。

**孤儿类检查的三次口径修正**（每一条都是假阳性逼出来的，写进脚本注释）：

1. 只读 `className=` 位置 → 漏掉 `cx('ds-panel', …)` 与三元
   `className={selected ? 'nav__tab nav__tab--active' : 'nav__tab'}`，
   死样式检查因此造了 30 条假阳性 → 死样式改用「任意字符串字面量」。
2. 不做 BEM 感知 → 23 条假阳性（`.card-detail` 其实被 `.card-detail__ids` 覆盖）→ 加块前缀比对。
3. 死样式只比原始 token → `nav__tab` 被识别但块名 `nav` 不算「被提到」，
   于是 `.nav__tab` 整块被误报为死样式 → 死样式检查也必须对称地比块前缀。

## 5. 门禁（安静树，`CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-main`）

```
| 命令 | 退出码 | 读数 |
| --- | ---: | --- |
| `cargo fmt --all -- --check` | 0 | — |
| `cargo clippy --workspace --all-targets --all-features -D warnings` | 0 | 0 warning |
| `cargo test --workspace --all-targets --no-fail-fast` | 0 | 全部 `test result: ok` |
| `cargo clippy --manifest-path apps/studio/src-tauri/Cargo.toml --all-targets -D warnings` | 0 | 0 warning |
| `cargo test --manifest-path apps/studio/src-tauri/Cargo.toml` | 0 | 41 passed |
| `pnpm -C apps/studio exec tsc --noEmit` | 0 | 0 诊断 |
| `pnpm -C apps/studio exec vitest run` | 0 | **65 文件 / 930 测试** |
| `pnpm -C apps/studio exec vite build` | 0 | JS 648.00 kB（gzip 188.18 kB） |
| `python tools/dev/ui-class-check.py` | 0 | `OK (652 css classes, 550 jsx tokens, 0 orphans, 0 dead blocks)` |
| `just verify` | 0 | boundary 755 文件 0 违规、`kernel-vectors` 3418 B / 44 向量、`world-golden` 234 向量 / 33 世界、contracts 27、studio 65 文件 / 930、python **689 passed** |
| `just test-replay` | 0 | — |
| `just test-fault-injection` | 0 | 三窗口全过 |
| `just test-population` | 0 | 8 + 3 + 4 + 2 passed |
| `just test-e2e-rebuild` | 0 | `freshness: OK - the binary is 6.1s newer than the newest input` |
| `just test-e2e` | 0 | `E2E SMOKE: PASS ready_in=0.43s freshness=ok` |

**两条金样都没有重生成**（`kernel-vectors` 仍 3418 B / 44 向量，`world-golden` 仍
234 向量 / 33 世界），因为这一批没有动世界状态、没有动 `SchemaVersion`（仍是 7）。

`test-e2e-rebuild` 第一次是**失败**的，原因与代码无关：我先前为演示启动的
`studio-host.exe`（pid 20368）还占着文件，tauri 删不掉它；随后出现两份同名产物，
`test-e2e` 以 `ambiguous-artifact` 拒绝判定（exit 2）。关掉进程、删掉
`apps/studio/src-tauri/target/debug/` 那份陈旧副本后两道都过。**这是门禁在正确地
拒绝给一个它无法确认的结论背书，不是假绿也不是代码问题。**
```

## 6. 偏差（做了什么与契约不同的事）

1. **`WorldPage` 的 `world-page` 类名被删掉。** 契约说不许编数据、不许有孤儿类名；
   这个类全仓只出现一次、没有任何规则、没有选择器以它为前缀、也没有测试断言它，
   而 `.studio__page` 已负责样式、`data-testid="studio-world"` 已负责定位。
   删掉多余钩子比给它编一条假样式诚实。方案 B（判定为纯语义钩子并只写注释）
   在此不适用——它连语义都是空的。
2. **`economy-market__chartered` 是我补的，不是面板单元补的。** 它的 JSX 里
   `<span className="economy-market__chartered">` 包着两种内容（挂牌 tick 文本 或
   未挂牌胶囊），而 CSS 只定义了 `.economy-market__unchartered`。我在该块之前插入
   规则并注释说明两者不是一对反义词。
3. **`.world-overview` 从死规则改成 `.panel.world-overview`（提权）。** 主题单元
   发现面板 CSS 在打包顺序里排在 `styles.css` 之前，同类特异性 (0,1,0) 被 `.panel`
   覆盖，规则写了等于没写。同类隐患另查出两处（`.card-edit__source`、
   `.world-selector__facts` 都是 `<p>`，会被 `.panel p` 的 (0,1,1) 压掉 margin），
   一并提权。
4. **`App.test.tsx` 注入替身而不是改断言。** 4 条红里 3 条是
   `expect(invokeMock).not.toHaveBeenCalled()`，原因是新页签常驻挂载会读一次。
   注入 `createStubStateViewClient()`（空世界，是「什么都没长出来」的真实读数），
   断言一字未改。
5. **`worldIa.test.tsx` 改了页签名字列表。** 从 `'诊断', '五层'` 改成
   `'诊断', '现状', '五层'`。这是**我故意新增的页签**，断言必须跟着改；改完仍是
   逐个相等的完整列表，不是「包含」，强度没降。
6. **`stateViewClient` 从 `WorldPage` 一路补到 `App`。** 单元只交到 `WorldPage`，
   `App` 层这四环由我做（见 §3）。
7. **主题单元只改 CSS，`advance__actions` 落在 `styles.css` 而不是新文件。**
   `advance/**` 至今没有 CSS 入口（没有组件 import），要独立成文件得在
   `AdvanceControl.tsx` 加一行 import，那超出了它「零 .tsx」的授权。

## 7. 未验证 / 已知缺口

1. **门禁看不到「类名存在但被级联覆盖」。** `ui-class-check.py` 只查「有没有」，
   不查「生效不生效」。`.world-overview` 那个真 bug 是靠主题单元读打包顺序
   加实测计算值抓到的，不是靠门禁。**这条盲区必须写进文档，否则下一个人会把绿
   当成完备性保证。**
2. **门禁看不到运行期拼出来的类名。** 含 `${}` 的动态片段被标 `dynamic: True` 后
   跳过（静态求不出全名）。`transfer-attempts__status--${status}` 这类由测试用
   `TEMPLATED_CLASSES` 表人工列全。
3. **`i64` → `bigint` 的生成物映射没修。** 运行时是 `number`、契约说是 `bigint`，
   靠容器一层注释与 `number | bigint` 的处理兜着。要根治得改 `contracts-gen` 与
   78 个类型的 wire 语义。
4. **四层的真数据只在演示世界上看过一次。** 没有跨 archetype 的前端回归
   （不像人口曲线有六臂基线）。这一层没有自动化视觉回归。
5. **没有真窗口点击验证新面板。** 四层的内容与交互由 jsdom 测试 + 浏览器截图确认，
   但没有做到「点击每一行、看每个 tooltip」这种程度。
6. **`StateViewPanel` 没有 `role="tabpanel"`。** 它只实现了 `tablist`/`tab`/`aria-selected`；
   完整 tabs 模式还差 `aria-controls` + `tabpanel` 一对。

## 8. 与前序 job 的关系

- **JOB-0064**（真路网）是地理层的前提：`Region.x/y` 是那一批才进状态的。
  本 job 把这对坐标画成了栅格，并明写「栅格坐标不是经纬度」。
- **JOB-0077**（市场挂牌 + 钱包）是经济层的前提：`Market::chartered_at` 与
  `Economy.purses` 都是那一批加的。经济层因此能区分「有账本未挂牌」这一真实状态。
- **JOB-0059 / 0060**（五层面板与它们的宿主通道）是这一族的先例：
  `world_layer_view` 的容器模式、`ProjectionFailure` 的错误路径、`LAYER_LABELS`
  的中文名，本 job 全部沿用。两族分成两个命令、两个 client，理由是 `coverage` 只属于
  事实日志那一族。
- **JOB-0075**（界面铺开）留下的 12 个孤儿类名与本 job 的门禁直接相关：
  其中 `panel__error` 是最严重的（错误文案与正文同形，玩家看不出失败），
  这一轮给了它危险色左边线 + 12% 底，并实测确认 `outline` 不会被裁切。

## 9. 结论

四层「现状」读口从零到能看：后端一族新的只读投影（第 31 条命令、15 个新契约类型），
前端一个容器 + 四个面板 + 第 8 个页签，全部挂在不改世界状态的位置上
（`SchemaVersion` 仍是 7、两条金样未重生成、六臂基线未动）。

顺带把「界面写了类名却没样式」这类错误变成了门禁，它当场抓出两个真孤儿。

最值得记的不是新增了哪几个面板，而是**接缝缺陷已经连续犯了六次**，其中两次在这一轮。
这类错误的共同点是：它不落在任何单元的作用域里，编译器看不到、静态检查看不到，
只有「断言了什么都不该发生」的测试能看到。
