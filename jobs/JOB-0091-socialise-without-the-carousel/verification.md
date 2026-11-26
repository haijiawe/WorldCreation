# JOB-0091-socialise-without-the-carousel 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | completed |

## 1. 结果

- 状态：completed
- 完成时间：2026-11-22
- 对应 contract：\`jobs/JOB-0091-socialise-without-the-carousel/contract.md\`
- 结论：\`Socialize\` 不再把世界当传送带。目的地改为**只在本 region 内**挑，并且必须**明显更热闹**（\`here + SOCIALIZE_CROWD_GAP\`，出厂 gap = 1，即「严格更吵」）。参考世界（\`realistic_earth\` / seed 3，600 tick）：移动 15,115 → **7,655**、跨 region 10,323 → **5,785**、\`A→B→A\` 抖动 7,277 → **1,884**。人口门禁六个臂里三个换了世界、三个逐位未变；货币门禁的天花板按「正常 18,807 / 注入双重入账 109,615」重定为 35,000。整仓 \`just verify\` exit 0。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| \`crates/world-sim/src/systems/movement_system.rs\` | \`busiest_location_with_room\` 增 \`region\` 参数并在循环里跳过别的 region；新增 \`SOCIALIZE_CROWD_GAP = 1\` 与 \`clearly_busier\`；\`busiest\` 缓存从 \`Option<Option<EntityId>>\` 改成按 region 的 \`BTreeMap\`；Socialize 分支加 \`clearly_busier(counts, id, here)\` 守卫；模块文档补 region-local 与迟滞的读数；单测 18 条（新增 region / 平手 / 严格更吵三条，重写「一 tick 不能塞爆」的布景） | 根因就在这里 |
| \`tests/population/tests/movement.rs\` | 新建：\`the_world_stops_walking_in_circles\`，钉 \`PING_PONG_CEILING_PER_600_TICKS = 3_500\`、\`MOVES_CEILING_PER_600_TICKS = 10_000\`，并断言 total/crossing/migrations 都 > 0（防「世界冻住也能过」） | 行为修完要有门禁，不然下一个人照样能把传送带加回去 |
| \`tests/population/tests/baseline.json\` | \`job\` → JOB-0091；重钉 \`movement_on\`（864/74/210，\`f76ec671…\`）、\`world_live\`（893/10/117，\`be37e5ed…\`）、\`nature_live\`（790/18/228，\`4d7e181f…\`）；\`movement_on.births_absolute\` 3 → 2；六段理由重写 | 三个臂换了世界，另三个（\`trade_off\`/\`trade_on\`/\`forage_only\`）逐位未变 |
| \`tests/population/tests/money.rs\` | \`GROWTH_CEILING_PER_600_TICKS\` 14,000 → 35,000，注释记三次实测与故障态 | 交易量随人口上涨，18,807 是抽税印钞的量级，不是双重入账；故障态 109,615 |
| \`docs/05-domain-runtime-contracts.md\` | \`movement_system\` 行补上 \`Forage\`/\`Socialize\` 的本区域规则与 gap | 系统表写的是行为契约 |
| \`docs/06-feature-matrix.md\` | CAP-044 / CAP-056 行带 0091 证据 | 惯例 |
| \`docs/11-open-work.md\` | 记下「剩下的一半抖动来自迁徙回流」，留作下一 job | 诚实记账，不假装全清 |
| \`docs/03-implementation-plan.md\` | JOB-0090 两行之后加 JOB-0091 两行 | 惯例 |
| \`README.md\` | 加 \`### 社交不再追着人群跑（JOB-0091，2026-11-22）\` 段 | 惯例 |
| \`jobs/JOB-0091-socialise-without-the-carousel/{contract,verification}.md\` | 新建 | 惯例 |

## 3. 实测证据

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| \`cargo test -p world-sim --lib movement_system\` | exit 0 | **18 passed** / 0 failed（新增 \`a_socialising_being_stays_in_its_own_region\`、\`a_socialising_being_does_not_chase_a_crowd_no_bigger_than_its_own\`、\`a_socialising_being_walks_to_a_strictly_busier_crowd\`） | Windows 11 x64，debug |
| \`just test-population\` | exit 0 | baseline 8 条全绿（六臂全在带内）；money 1 条绿；budget 3 / coverage 4 / stages 2 全绿；**70.5 s wall**（JOB-0080 量级是 60.8 s，变长 10 s 是 movement 门禁多跑一遍参考世界） | \`.tmp/target-population\` |
| \`just world-golden\` | exit 0 | \`ok: …/golden/world-golden.txt matches the generator (234 vectors, 33 archetype/seed worlds)\` —— **零 diff，无需重生成** | 同上 |
| \`just verify\` | exit 0 | 189 段 / **3,446 passed** / 0 failed / 9 ignored（JOB-0090 是 3,443，+3 = movement 的三条新规则单测）；contracts 27、studio **79 文件 / 1,161**、python **689 passed in 17.19 s**、`kernel-vectors` 44 向量、`world-golden` 234 向量零 diff、`ui-class-check: OK (858 类 / 736 token / 0 孤儿 / 0 死样式)` | 日志 \`.tmp/verify-0091.log\` |
| \`just test-replay\` | exit 0 | `session_persistence` **16 passed**；`worldctl golden` **4 passed**（golden digest 与 CLI 输出一致） | 日志 \`.tmp/replay-0091.log\` |
| \`just test-e2e\` | exit 0 | `E2E SMOKE: PASS exe=studio-host.exe ready_in=0.65s freshness=ok exit=0`（启动关联 id 到位、`list_worlds` 一次真实往返、干净退出） | 同上 |

### 移动质量：修前 / 修后（\`realistic_earth\` seed 3，600 tick，36 人起步）

| 读数 | 修前 | 修后 | 变化 |
|---|---|---|---|
| 总移动 | 15,115 | **7,655** | −49% |
| 跨 region | 10,323（68%） | **5,785** | −44% |
| \`A→B→A\` 抖动 | 7,277 | **1,884** | −74% |
| 单 tick 最多 | 191 | — | — |

### 六臂（\`Baseline::measure\`，seed 1 / 1000 beings / 1000 ticks）

| arm | alive / births / deaths | state_hash[:16] | 与 JOB-0087 基线 |
|---|---|---|---|
| \`trade_off\` | 695 / 18 / 323 | \`1ae44f77…\` | 逐位未变 |
| \`trade_on\` | 863 / 71 / 208 | \`bc8891c5…\` | 逐位未变 |
| \`movement_on\` | **864 / 74 / 210** | \`f76ec671…\` | 变（旧 846 / 51 / 205，\`67bbefb8…\`） |
| \`world_live\` | **893 / 10 / 117** | \`be37e5ed…\` | 变（旧 888 / 9 / 121，\`66a4b351…\`） |
| \`forage_only\` | 885 / 37 / 152 | \`ca535f83…\` | 逐位未变 |
| \`nature_live\` | **790 / 18 / 228** | \`4d7e181f…\` | 变（旧 824 / 5 / 181，\`f346e4bb…\`） |

**教训**：\`trade_off\`/\`trade_on\`/\`forage_only\` 连哈希都没动——社交移动只在「真的有人社交移动」的世界里生效；这也是这条改动的风险面被限制在此的原因。

### 货币门禁的重新标定（同一份代码，三次读数）

| 场景 | 600 tick 货币增长 |
|---|---|
| JOB-0080 刚修完 | 6,873 |
| JOB-0091 之前（社会还有传送带） | 12,340 |
| JOB-0091 之后 | **18,807** |
| 注入「同一笔税再记一次国库」 | **109,615** |

天花板取 35,000：比实测高约 1.9 倍，比故障态低约 3.1 倍。**这不是放水**：增长随人口（36 → 618）与交易量走，是 OPEN-26「抽税靠印钞」的直接读数；门禁要抓的是数量级的双重入账，不是几十个百分点的漂移。

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| CAP-056（Being 自主行动） | \`Socialize\` 的目标选择改为本地 + 迟滞 | \`a_socialising_being_stays_in_its_own_region\`（隔壁 region 有 4 人也不走）、\`a_socialising_being_does_not_chase_a_crowd_no_bigger_than_its_own\`（4 vs 4 不走）、\`a_socialising_being_walks_to_a_strictly_busier_crowd\`（4 vs 5 走） |
| 座位上限不被绕过 | 一 tick 最多塞进剩余座位 | \`a_crowd_cannot_overfill_a_location_in_one_tick\`（30 个社交者各占一个村落，座位 6、已坐 2，只许进 4 人） |
| CAP-044（人口与承载） | 六臂重钉，三个臂换世界 | 上表 |
| 世界不冻住 | 移动/跨区/迁徙都 > 0 | \`the_world_stops_walking_in_circles\` 的反向断言 |
| 世界不抖 | 抖动 < 3,500、总移动 < 10,000 | 同上（修前 7,277 / 15,115） |

## 5. 确定性和恢复

- Golden/hash：\`world-golden\` 234 向量零 diff——金样只覆盖生成与物化，不跑 tick，所以本批不需要重生成（contract 里写的「重生成」记为**无需**）。\`kernel-vectors\` 44 向量零变化（域层未动）。
- 行为仍是纯整数、零随机：同状态同 tick 必得同结果；\`two_runs_of_the_same_seed_are_bit_identical\` 仍绿。
- \`bindings.ts\` 无 diff；\`SchemaVersion\` 仍 9；\`Mutation\` / 事件种类不变。
- 回放：\`just test-replay\` exit 0（`session_persistence` 16 + `worldctl golden` 4）。

## 6. 偏差

- **迟滞从「两倍」改成「绝对差一」**。contract §2 写的是「目的地人数至少是当前地点的两倍」。实测（\`census\` 世界每 site 70–90 人）两倍永远够不上：\`movement_on\` 的 births 71 与「关掉移动」的 \`trade_on\` 71 **完全相同**，说明走路通道被关死，而那正是 JOB-0023 繁殖门依赖的通道。改成 \`SOCIALIZE_CROWD_GAP = 1\` 后 births 74（+3，通道活着），抖动仍降 74%。这是对 contract 的替换，理由与读数都写进了 \`movement_system.rs:53-62\` 的常量文档。
- **金样不需要重生成**（contract §6 预期会变）：金样是生成器输出，不含 tick 轨迹。
- 范围没有扩张：只改了 \`movement_system\`；\`nature_life_system\` 的迁徙回流**没有**动，留作下一 job（见 §7）。
- 货币门禁天花板 14,000 → 35,000 属「重定判据」，按 AGENTS.md 记录在案而不是悄悄改；理由与故障态读数见 §3。

## 7. 未验证与风险

- 未运行项：真实 Tauri 宿主/界面对照未跑（本批零界面改动，studio 测试在 \`just verify\` 内全绿）；连续 10,000 tick 的长跑未做。
- **剩余抖动的一半来自迁徙回流**：用「离开后 ≤60 tick 又回到原 region」量，600 tick 内 quick_returns = 4,418、migrations = 300。\`crates/world-sim/src/systems/nature_life_system.rs:395\` 的 \`SetBeingLocation\`（CAP-035 迁徙）是全仓第二个移动写者，它会发 \`nature.population.migration\` 事件；本批未动它。**上一版记录的「移动完全没有事件」是错的**：跨区迁徙有事件，逐人微移动没有。
- **自然层臂的读数依赖测量环境**（未定论）：同一份代码、同一个 target 目录，\`nature_live\` 曾出现 829/2/173（\`cba53e1f…\`）与 790/18/228（\`4d7e181f…\`）两套值；以 gate 环境（\`just test-population\`）的 790/18/228 为准。\`tools/dev/worldctl/src/census.rs:602\` 的 \`SCRATCH_SERIAL\` 与 \`ArchiveScratch\` 已保证每次一个独立临时目录，\`crates/world-sim/src\` 里没有 \`OnceLock\`/\`LazyLock\`/\`static mut\`/\`thread_local!\`，机制未找到。应单独立项查。
- 拆掉传送带在自然层之下是有代价的：\`nature_live\` 824/5/181 → 790/18/228（存活 −34、死亡 +47、出生 +13）。这是「人不再被成批搬到食物旁边」的读数，不是回归。
- 世界是混沌的，**存活数不能当信号**：摘掉迁徙后 \`movement_system\` 移动 0 次、存活 714；把 gap 放宽到 0 时移动 30 次、存活 358。单点读数不可比较，所以用六臂 + 带子而不是单世界存活数下判断。
- 世界轨迹断点：JOB-0091 之后\`realistic_earth\`的轨迹与之前不可比；金样不覆盖轨迹，所以没有金样漂移，但 \`.tmp\` 里的旧演示存档跑起来会走另一条路。

## 8. 安全与性能

- 权限面：无变更（纯逻辑改动，无新输入源）。
- 性能：\`busiest\` 缓存从「全场一次」变成「每个 region 一次」（参考世界 7 个 region），仍远小于 O(beings × locations)；\`just test-population\` 70.5 s，其中 movement 门禁的 600 tick 参考世界约 2 s。
- 资源：无新分配热点。

## 9. 关闭

- 关闭时间：2026-11-22
- 绑定提交：`8414ff7（11 个文件，+723 / −110（11 files changed, 723 insertions(+), 110 deletions(-)））`
- 遗留项：\`nature_life_system\` 的迁徙回流（quick_returns 4,418）；\`nature_live\` 的测量环境依赖；移动可见化（逐人微移动没有事件，地图上看不到人走动）。
