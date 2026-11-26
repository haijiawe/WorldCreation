# JOB-0080 验收记录

判定：**completed**（本 job 的四件事全部有实测；两处设计取舍明确留在 `docs/09`）
起始 HEAD：`4d8db0c`
提交：`0bc884a`
规模：`42 个文件，+1,897 / −406（42 files changed, 1897 insertions(+), 406 deletions(-)）`

## 1. 交付物与字节

### 1.1 后端

| 文件 | 改前 | 改后 | 内容 |
| --- | ---: | ---: | --- |
| `crates/world-sim/src/systems/market_system.rs` | 18,436 | 22,771 | 去掉第二次国库入账；工资只从国库搬进钱包；付不起不发；三条新单测替换旧断言 |
| `crates/world-sim/src/systems/bureaucracy_system.rs` | 17,336 | 17,736 | `write_corruption` 按国库余额设预算：每笔不超过余额，余额为 0 即停——空国库不再被偷成负数 |
| `crates/world-content/src/model.rs` | 23,648 | 24,407 | `TrophicCode::level()`：Producer/Decomposer→0、Primary→1、Secondary→2、Apex→3 |
| `crates/world-gen/src/layers/biosphere.rs` | 47,922 | 49,533 | `ZoneRoster::roles`（与 `species` 平行、等长）；`trophic_level()` 桥接函数 |
| `crates/app-api/src/materialise.rs` | 22,924 | 23,868 | `SpeciesRecord::trophic_code` 从生成器角色取值；重录 `REALISTIC_EARTH_SEED_ONE_STATE_HASH` |
| `tools/dev/worldctl/src/census.rs` | 55,703 | 56,884 | 归档暂存目录去重改为「进程内原子计数器 + `create_dir`」，不再只靠时钟 |
| `tests/world-golden/golden/world-golden.txt` | 17,496 | 17,496 | 营养级进入物种记录后 234 向量的摘要重生成（长度不变） |

### 1.2 测试

| 文件 | 改前 | 改后 | 内容 |
| --- | ---: | ---: | --- |
| `crates/world-sim/tests/charter.rs` | 13,332 | 14,497 | 交易测试先给钱包垫起始资金（工资只能搬不能印）；守恒断言改成「国库 + 全部钱包 = 开盘总额」，旧实现下会多出 20 文 |
| `crates/world-sim/tests/economy.rs` | 20,698 | 23,646 | 「税进了国库」改写成「税从国库搬出工资」；默认注册表加「国库不得为负」（修前 tick 1 就是 −42） |
| `tests/population/tests/money.rs` | — | 3,768 | 新建：600 tick 货币增长上限 + 「世界真的在交易」的两条反空转断言 |
| `tests/population/tests/budget.rs` | 6,726 | 8,442 | 两条判据按新事件率重标定（见 §4） |
| `tests/population/tests/baseline.rs` | 19,783 | 20,260 | 确定性比较只抹掉 `archive_path`（临时目录名天然不同） |
| `tests/population/baseline.json` | 31,280 | 31,841 | 六臂两轮重钉（第一轮纯哈希、第二轮只有 `nature_live` 计数器真的变） |

### 1.3 前端（两位专家交付，我复核）

| 文件 | 改前 | 改后 | 内容 |
| --- | ---: | ---: | --- |
| `apps/studio/src/styles.css` | 49,041 | 58,433 | P6 数值列登记表、P7 控件字体基线、P9 `.studio__page:focus`、P8 `.error-line__reason`、密度收紧 |
| `apps/studio/src/theme/tokens.css` | 10,805 | 10,805 | 七档字号 / 五档行距 / 控件半径等令牌（P7 的落脚点） |
| `apps/studio/src/state/economy/economy.css` | 12,663 | 13,046 | 修掉被 `.economy-table th, td { text-align: left }` 覆盖的 `.economy-table__num` |
| `apps/studio/src/state/StateViewPanel.tsx` | 13,568 | 13,820 | P8：自带第三张错误卡并入共享 `FailureCard` |
| `apps/studio/src/state/state.css` | 9,820 | 8,331 | 删掉随之失效的 `.state-panel__status--error/__error-*/__retry` |
| `apps/studio/src/pages/panelStates.tsx` | 5,718 | 8,163 | `FailureCard` 接受结构化 `kind`/`code`/`reason`，`ProjectionFailure` 天然满足 |
| `apps/studio/src/App.tsx` | 31,292 | 36,030 | P9：skip link + 五个页面 `<main id="studio-main">` + 导航 roving tabindex |
| `apps/studio/src/pages/WorldPage.tsx` | 24,880 | 24,911 | P9：世界页 `<main>` 可聚焦 |
| `apps/studio/src/universe/UniversePage.tsx` | 9,366 | 9,397 | 同上 |
| `apps/studio/src/approvals/ApprovalsPage.tsx` | 1,726 | 1,757 | 同上 |
| `apps/studio/src/universe/universe.css` | 5,618 | 8,445 | P7：星图 SVG 标签从 5/6/7/8「用户单位」抬到令牌档（落到屏幕只有 3–4.7px）+ 页面底色描边 |
| `apps/studio/src/pages/world.css` | 16,009 | 20,327 | 密度：解释块两栏、内衬与行距收紧 |
| `apps/studio/src/shell.a11y.test.tsx` | — | 6,217 | 新建：skip link 目标、导航 roving tabindex |
| `apps/studio/src/pages/failureShell.test.tsx` | — | 6,260 | 新建：错误态只剩一套外壳 |

其余 CSS（`ai/approvals/cards/diagnostics/growth/models/narrative/transfer/universe/views`）
是 P7 的字号令牌替换，逐文件 +30~+100 B。

### 1.4 文档

| 文件 | 改前 | 改后 | 内容 |
| --- | --- | --- | --- |
| `README.md` | 58,593 | 61,400 | 新增 JOB-0080 小节：四条在自己界面读数里抓到的真缺陷（双重入账 / 贪污负国库 / 营养级全 0 / 界面余项），并写明「剩下的慢速印钞是设计取舍」 |
| `docs/03-implementation-plan.md` | 115,418 | 117,080 | 交付表补 `bureaucracy_system.rs` 与 `charter.rs` 的守恒断言；门禁行的「变异 2/2」改 4/4，补 M3（只有 charter 抓得住）与 M4 |
| `docs/06-feature-matrix.md` | 114,423 | 115,336 | CAP-044 补「工资只搬运、国库不得为负」的证据；CAP-036 补营养级判据（捕食与取食事件第一次出现） |
| `docs/09-open-decisions.md` | 11,493 | 17,959 | 新增 OPEN-26（抽税靠印钞、货币没有回收口）与 OPEN-27（第一笔交易之前货物是免费的），各带取舍与代价 |
| `docs/11-open-work.md` | 31,139 | 33,701 | JOB-0080 小节从「三件事」扩成四件事，补贪污一条（同一批读数里「钱凭空变化」的另一方向） |

## 2. 判断依据

### 2.1 货币：重复入账已修，用两个方向证明

- **正向（同规模世界的增长掉下来了）**：`tests/population/tests/money.rs` 里 seed 3、
  realistic_earth、36 个起始居民，600 个 tick 货币总量只涨 **6,873**；重复入账存在时同规模
  世界约 **99,000**（165/tick × 600）。门禁上限 14,000 卡在两者之间。
- **反向（同样的钱不再进两次）**：单测 `tax_is_not_a_second_credit_to_the_treasury` 断言
  「没有居民时国库 delta 列表为空」；`wages_move_money_out_of_the_treasury_without_minting`
  断言「钱包 +50 与国库 −50 之和为 0」；`a_treasury_that_cannot_pay_pays_nothing` 断言
  「国库 10 < 工资 50 时，既没有 `SetBeingPurse` 也没有 `AddPolityTreasury`」。
- **界面侧的真读数**（JOB-0079 发现的）：576 个 tick 货币总量 624,202 → 719,242（+95,040），
  居民手里只多 1,061。这条数字是本 job 的起点证据。

### 2.2 贪污：空国库不再被偷成负余额

- **现象**：写 `tests/economy.rs` 的守恒断言时撞见第二条同族缺陷——默认注册表世界跑 50 个 tick，
  `polity.treasury` 在第 1 个 tick 就被偷成 **−42 文**。
- **根因**：`bureaucracy_system::write_corruption` 按概率给每个官僚抽一笔
  `CORRUPTION_MIN_AMOUNT + offset`，直接累加成负的国库变动，从不看国库里有没有这笔钱。
  记成负数不是「欠着」，是**凭空销毁货币**——和 `market_system` 凭空造币是同一个错误的两个方向。
- **修法**：进循环前取 `budget = treasury.get().max(0)`，每笔金额 `.min(budget)` 并从 budget 扣减，
  余额为 0 即 `break`。随机数只在真的会偷时才抽，所以「没钱可偷」的世界与「有钱可偷」的世界
  各自确定。
- **判据**：`crates/world-sim/tests/economy.rs` 的
  `the_default_registry_runs_a_populated_world_without_failing` 断言 50 个 tick 之后
  `treasury >= Money::ZERO`；修复前这条读数是 −42。
- **薄弱点**：四条变异（§3）都落在市场与消费侧，贪污这一处没有对应的变异，只有这条正向断言守着。
  记在 §6。

### 2.3 营养级：从生成器的生物圈角色一路带到 `SpeciesRecord`

- 生成器侧：`ZoneRoster::roles` 与 `ZoneRoster::species` 平行等长，push 点用同一个 `chosen`
  列表生成两个向量，`debug_assert_eq!` 对账长度。
- 映射：`TrophicCode::level()`——`Producer | Decomposer => 0`、`PrimaryConsumer => 1`、
  `SecondaryConsumer => 2`、`Apex => 3`。分解者记 0 的理由写在 doc 里：它吃死物，不在捕食链上。
- 物化侧：`materialise` 用 `zone.roles.get(position).copied().map_or(0, trophic_level)`。
- **行为证据**：`census` 报告里出现 `nature.predation 34`、`nature.herbivory 2053`——捕食与
  取食事件此前不存在（没有营养级就没有谁吃谁）。六臂里只有 `nature_live` 的计数器真的变了
  （`982/3/21`、shipped 62,555 → `824/5/181`、shipped 25,735），五个 `CensusOnly` 臂一字未变。
- **世界金样**：`world-golden -- --check` 首跑红（`world.binary_star.…output_blake3
  0c3bf9e8…` vs `df6b70ec…`），`--write` 后 17,496 B / 234 向量 / 33 世界，`--check` exit 0。

### 2.4 界面余项（P6/P7/P8/P9/P11/密度）

| 问题 | 结论 | 证据 |
| --- | --- | --- |
| P6 数值列未右对齐 | 修 | 登记表覆盖 **35 张层表 / 166 列 / 67 个数值列**，核对脚本结论「问题 0」；顺带修掉 `.economy-table__num` 被同特异度规则覆盖的真 bug |
| P7 字号 25 档 + 裸 Arial | 修 | **94 处** font-size 收进七档令牌、**10 处**行高收进行距令牌；除 `tokens.css` 外 `font-size: <数字>` **0 命中**；92 个 `<button>` 里 74 个没 className 的根因是缺控件字体基线，已补 |
| P8 错误态两套外壳 | 修 | `StateViewPanel` 的第三张卡并入 `FailureCard`，test-id 逐字保持；`state.css` 删掉失效规则 |
| P9 常驻外壳吃 Tab 停靠点 | 修（两层） | skip link + 导航 roving tabindex；jsdom 实测应用信息页停靠点 11 个、`<main>` 之前 2 个、导航只有 1 个（未做 roving 时为 5） |
| P11 概览 5 卡挤 4 列 | 修 | 卡片 4 列 2 行（孤儿行）→ **5 列 1 行**，面板高 490→333 |
| 分层分区首屏看不到地图 | 修 | `headHeight` **258 → 174（−33%）**，首张表 top 352→**269**，1600×1000 内可见首表；1100–1600 五个宽度扫描「两栏在任何宽度都不劣于单栏」 |

**未修的两条**（`docs/09` 与 `docs/11` 记录，不在本 job 假装完成）：
`StateViewPanel`/`LayerViewPanel` 内部层选择行仍是「假页签」（`role="tab"` 无 roving tabindex）；
`.ds-state` 外壳只有 `theme/ui.test.tsx` 在用，页面里没人引用。

### 2.5 门禁自身的两处修正

1. **census 归档暂存目录在并发下会重名（真 flake，不是假象）**：目录名原先只有 pid 与
   `SystemTime::now()` 的纳秒，而 Windows 的时钟粒度远粗于 1 ns，同进程两个线程并发跑同参数
   census（人口门禁就是这样跑各臂的）会读到同一个值 → 同一个目录 → 同一个归档文件，于是
   第二个 run 的 plan 往已有 records 里追加，报
   `archive sequence 4 does not continue from 34` 或 `produced digest … but the plan computed …`。
   修法：名字加进程内原子计数器，并用 `create_dir`（目录已存在即失败）失败换号重试——
   「目录必须是本次调用新建的」由文件系统保证，不靠时钟。改后 `tests/population` 全绿。
2. **`two_runs_of_the_same_seed_are_bit_identical` 比整个 `Report`**：`archive_path` 每次运行
   都是新临时目录，两跑必然不同。修法：只把 `archive_path` 抹成 `None`，其余逐字段比较照旧。

## 3. 变异（4/4 KILLED）

驱动器 `.tmp/money-mutations2.py`（第二版）。第一版 `.tmp/money-mutations.py` 只能改
`market_system.rs`，而 M3 的入账口在 `consumption_system.rs`，所以第二版支持「每条变异各自
落在不同文件」，并把 `cargo test -p world-sim --test charter` 加进矩阵。每轮：从 pristine 恢复
→ 施加一处 → 跑三条命令（`--lib -- market_system::`、`tests/population` 的 `--test money`、
`--test charter`）→ `finally` 恢复并按 SHA-256 核对。

pristine 指纹：`market_system.rs` 22,771 B sha256[:16]=`aff71654a04ba5ae`；
`consumption_system.rs` 15,937 B sha256[:16]=`451d9a9321c16886`。

| # | 变异 | 文件 | 判定 | 抓捕者 |
| --- | --- | --- | --- | --- |
| M1 | 市场侧把工资「铸」出国库（`Money::new(-paid.get())` → `Money::new(paid.get())`） | `market_system.rs` | KILLED | `wages_move_money_out_of_the_treasury_without_minting`（`left: 50, right: -50`）**且** `the_money_supply_no_longer_explodes`（600 tick 涨 42,042） |
| M2 | 去掉国库余额守卫（国库付不起也照发） | `market_system.rs` | KILLED | `a_treasury_that_cannot_pay_pays_nothing` **且** `the_money_supply_no_longer_explodes` |
| M3 | `consumption_system` 把同一笔货款记两次国库 | `consumption_system.rs` | KILLED | **只有** `charter` 的 `a_chartered_location_trades_and_moves_money`：`left: Money(792) right: Money(392)` |
| M4 | 发了工资却不从国库扣（工资凭空出现） | `market_system.rs` | KILLED | `wages_move_money_out_of_the_treasury_without_minting`（`left: 0, right: -50`）**且** `charter`（`left: Money(400) right: Money(392)`） |

逐条 exit 码矩阵（lib / money / charter）：M1 `101/101/101`、M2 `101/101/0`、
M3 `0/0/101`、M4 `101/101/101`；`restored identical: True`，post-restore 与 baseline
三条命令全部 `exit=0`。

**M3 是这一批里最要紧的一条**：市场单测与人口侧的 `money` 门禁在它下面**全绿**——两个测试
都只看市场那一侧，看不见消费系统把同一笔货款再记一次。只有 `charter` 的守恒断言
（「国库 + 全部钱包 = 开盘总额」）抓得住它。变异矩阵因此从两条扩到四条。

证据：`.tmp/money-mutations-2/{baseline,M1,M2,M3,M4,post-restore,pristine,summary}.txt`
（`.tmp` 按 `.gitignore` 不入库，所以正文把每条的关键读数抄在上面）。

**两次踩坑**：驱动器第一版给 `subprocess.run` 传 `text=True`，而 cargo 输出里混着中文，
Windows 控制台代码页是 GBK，读数线程抛 `UnicodeDecodeError`，证据被截成半截；改成拿 bytes
再按 utf-8 容错解码后重跑。第二版之前 `M3` 根本施加不了——驱动器写死了 `MARKET` 一个路径。

## 4. 门禁（安静树上，逐条实测）

16 步驱动脚本 `.tmp/gate-0080.ps1`（`CARGO_TARGET_DIR=.tmp/target-main`）在干净树上一次跑完，
原始输出 `.tmp/gate-0080.log`（结尾 `done`，每一步 `exit=0`）。

| 命令 | 结果 |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0 |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | exit 0 |
| `cargo test --workspace --all-targets --no-fail-fast` | exit 0；**188 个测试段 / 3,423 passed / 0 failed / 9 ignored**（由日志逐段求和） |
| `cargo clippy --manifest-path apps/studio/src-tauri/Cargo.toml --all-targets -- -D warnings` | exit 0 |
| `cargo test --manifest-path apps/studio/src-tauri/Cargo.toml` | exit 0（41 passed） |
| `cargo run -q -p kernel-vectors -- --check` | `OK … (3418 bytes, 44 vectors)` |
| `cargo run -q -p world-golden -- --check` | `ok: … matches the generator (234 vectors, 33 archetype/seed worlds)` |
| `cargo test -p app-api` | 全绿（`materialise` 的哈希见证重录后） |
| `cargo test --manifest-path tests/population/Cargo.toml` | baseline 8 / budget 3 / coverage 4 / money 1 / stages 2，全绿；`test-population: 60.8 s wall, exit 0` |
| `census` 预算曲线实测 | 200→kept 1,545；400→2,575；600→3,314（archived 0）；1,000→3,767（archived 1,057）；2,000→3,515（6,121）；4,000→3,303（23,926）；8,000→3,088（87,231） |
| `pnpm -C apps/studio exec tsc --noEmit` | exit 0 |
| `pnpm -C apps/studio exec vitest run` | `Test Files 67 passed (67)`、`Tests 955 passed (955)`；`packages/contracts` 另 27 |
| `python tools/dev/ui-class-check.py` | `ui-class-check: OK (676 css classes, 569 jsx tokens, 0 orphans, 0 dead blocks)` |
| `just verify` | exit 0（内部就是上面几项的合跑：cargo 测试、tsc、vitest 67/955、ui-class-check、pytest `689 passed in 18.68s`） |
| `just test-replay` | exit 0：`session_persistence` 16 passed、`worldctl golden` 4 passed |
| `just test-fault-injection` | 三个窗口全部 `result=PASS`（mid-snapshot-write / orphan-window / post-commit），`verify=PASS checks=17` |
| `just test-e2e` | `E2E SMOKE: PASS exe=studio-host.exe ready_in=0.68s freshness=ok exit=0` |

**budget.rs 的重标定（第 4 件交付）**：营养级让事件率上去了（`nature.predation`/`nature.herbivory`
都是 durable），两条旧判据因此与世界脱节：
- 「1,000 tick 不归档」——归档在 600 与 1,000 之间第一次触发，所以「短跑不被归档」改在
  **600 tick** 上验证（archived 0、kept 3,314）；1,000 tick 仍留作「绝对有界」（kept 3,767 < 5,000）。
- 「峰值只高一天」——旧上限 500 是 48 时标定的常数，现在是 593。新表述把它绑到世界自己的
  速率：`gap ∈ [10, 3 × 一天入账]`，一天入账由报告的 `events_total / tick * 24` 现算
  （4,000 tick 处一天 277，三倍 831 > 593；每 tick 裁剪会让 gap 落到 1–2 被下界拒绝，停止裁剪
  会成千被上界拒绝）。

## 5. 偏差与教训

1. **`REALISTIC_EARTH_SEED_ONE_STATE_HASH` 第一次录错**：我按 `worldctl new --name "Vespera"`
   录到 `6d7aa70a…`，而测试用的是默认名，真值是 `657a5009…`。世界名参与 `state_hash`，
   重录必须与测试同一入口同一参数。教训写进了常量文档。
2. **`market_system` 的第一次脚本补丁打乱了 Emit 段**（工资循环被吃、`// Emit phase` 出现
   两次、价格与库存循环错位），用 `edit` 按正确顺序重建。教训：脚本化的多段替换必须先在
   pristine 上验证锚点唯一并逐段核对，不能只核对首尾。
3. **变异驱动器两次踩同一类坑**：`text=True` 触发 GBK 解码失败（证据被截断）；
   `pwsh` 无 heredoc（`python - <<'PY'` 直接 ParserError）。此后一律「写 `.py` 文件再执行」。
4. **`worldctl tick` 会逐 tick 打印 JSON**：一次把整段输出灌进上下文，吃掉十几万 token 并
   触发截断落盘。此后一律 `| Select-Object -Last 3`。
5. **两位专家都改同一个 `styles.css`**：我逐项确认四份改动（P6 登记表、P7 控件基线、
   P9 焦点框、P8 `.error-line__reason`）都在，没有互相覆盖；这是并行写共享文件时必须做的复核。

## 6. 未验证

- **P9 的 59%/76%/89% 尚未用 CDP 真按 Tab 替换**：专家用的是 jsdom 扫停靠点（结论是「到主内容
  从 5 次 Tab 变 1 次 Tab + Enter」），视觉验收报告里的原始百分比仍待经验重测。
- **营养级的生态后果只在 `nature_live` 一臂上量过**：没有为「捕食压力对人口曲线的长期影响」
  单独做长跑对照（10,000 tick 以上）。
- **慢速印钞没做上限门禁**：只把它记进 `docs/09` OPEN-26 §2.3，没有断言「每 tick 印钞量」。
- **贪污那处没有变异**：`write_corruption` 的余额封顶只有 `tests/economy.rs` 的正向断言守着
  （国库 >= 0），没有像 M1–M4 那样「把上限拆掉看谁挂」。拆掉 `min(budget)` 后理论上 `economy.rs`
  会红，但没有实测记录，所以不算 KILLED。
- **`ui-class-check.py` 的两条盲区仍在**：运行期拼出来的类名、被级联覆盖的规则（后者在
  JOB-0080 里真的抓到过一次 `.economy-table__num`）。
- **未做**：`StateViewPanel`/`LayerViewPanel` roving tabindex、`.ds-state` 存留、
  `media_cancel`/`worldmedia://`、`DiagnosticsOp` 的 advance 计数器、`i64`→`bigint` 生成物映射。

## 7. 与前序 job 的关系

- **JOB-0079**：本 job 的四件事里三件来自它的视觉验收与界面实测（+95,040 的货币、营养级
  全 0、5 条 UI 余项），另一件是它留下的门禁校准问题。
- **JOB-0077（经济侧钱包与挂牌）**：`AddPolityTreasury` 的语义在那一批被扩展（允许负 delta），
  本 job 的「工资从国库搬进钱包」正是靠那条扩展才写得出来。
- **JOB-0073（durable 归档）**：`census` 的归档调用点本批只改暂存目录去重，plan/commit 的
  顺序与对账断言一字未动。
- **JOB-0072/0069（人口门禁与自然层注册）**：六臂基线的重钉纪律（先逐字段确认计数器、再写
  哈希）本批沿用，并在 `MAY_MOVE` 里只放行 `nature_live` 一臂。

## 8. 结论

四件事全部落地并有实测：货币的重复入账由两条独立变异钉住、营养级从生成器一路带到
`SpeciesRecord` 并被捕食事件证明生效、六条 UI 余项修掉四条加密度（两条按判断留下）、
人口门禁的两条判据按新速率重标定并保留两侧测量。两处取舍（慢速印钞、假页签）明确记账
而不是假装完成。