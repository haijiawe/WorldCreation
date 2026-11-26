# JOB-0078 契约：把「现状」四层搬上界面，并让界面缺失的那一类错误能被门禁抓到

- 状态：completed
- 能力：无新增 CAP——本 job 是**读口的补齐**（C-UI 系列），CAP-044/096 等状态不变
- 起始 HEAD：`3ca77e1`
- 归属：`app-api`（新读模型 + 第 31 条命令）+ `apps/studio`（容器、四个面板、设计系统打磨）+ `tools/dev`（新门禁）

## 这个 job 要解决什么

世界状态有九组同构的视图（`docs/05` 的 lens），但界面上只露出过五组
（`world_layer_view` 的 politics / military / exploration / stage / industry）。剩下四组
**后端一直有真数据、界面一格都没有**：

1. **地理**——`Region.x/y` 是「六条纬度带 × 三层内陆深度」的确定性格点（JOB-0064 已经用它
   算曼哈顿距离），`Location.food_capacity` / `regen_per_tick` / `food_stock` 全都在状态里；
2. **经济**——`Market` / `GoodLedger` / `tax_bp` / `Market::chartered_at`（JOB-0077）/ 
   `Economy.purses` / `Polity.treasury` 都已经落地；
3. **生态**——`Ecology.species` / `biomass` / `trophic_code` / 每个 `Location` 的生物量；
4. **文明**——`Civilization.stage` / `discovered`，加上 `TECH_POPULATION_REQUIREMENT` 与
   `TECH_CONTACT_POPULATION` 两道门槛。

同时，界面这一侧有一类**编译器抓不到、测试也抓不到**的错误：JSX 里写了一个 CSS 从来没有
定义过的类名。它不会报错，页面只是「哪里不太对」。这类漂移已经被人工抓到过一次
（`transfer-item*` vs `transfer-attempts*`），不该有第二次。

## 必须遵守的不变量

1. **这一族读当前状态，不读事实日志。** 因此它的答案**没有 `coverage` 判决**——`coverage`
   回答的是「这一段窗口里的事实读不读得出来」，而这里没有窗口。两族必须分家：
   新代码全部在 `crates/app-api/src/state_view/`，`crates/app-api/src/views/coverage.rs`
   一个字节都不改。
2. **不动 `WorldState`、不升 `SchemaVersion`、不重生成金样。** 这是只读投影，任何一条世界
   状态布局的改动都会把六臂基线与 33 个世界金样一起拖下水，而那与本 job 的目标无关。
3. **`ErrorCode` 十元闭集不新增。** 新语义走 `INVALID_ARGUMENT` + `details.reason`。
4. **命令必须走既有的会话线程模型。** `Workspace` 不暴露 `&WorldState`（世界在自己的线程里），
   所以新命令只能是 `Command` 枚举的一个变体 + `sync_channel(1)` + `recv_timeout`。
5. **空 `world_id` 一律拒绝，不回落当前世界。** 与 `world_layer_view` 逐字一致——两族共用
   同一条前端错误路径，悄悄回落会让人分不清自己正在看哪个世界。
6. **界面不许编数据。** 没有名字表的编号就显示编号（`climate_code`、`trophic_code`），
   默认值不许冒充实测值，截断的窗口必须写明是窗口。
7. **`i64` 在运行时是 `number`，不是 `bigint`。** 生成物把它写成 `bigint`（ts-rs 默认），
   但 serde 发的是 JSON number。所有数量字段按 `number | bigint` 处理，只经 `String()`
   出字面量，**绝不跨这条边界做算术**（`bigint + number` 会抛 TypeError）。
8. **不许降低既有断言的强度。** 新面板常驻挂载会让「什么都没到 Tauri」这类断言变红，
   正确修法是注入替身，不是把断言删掉或改成 `not.toHaveBeenCalledTimes(1)`。
9. **界面新增的每个类名都必须有样式，或明确判定为语义钩子。** 后者要在代码里写清理由，
   不能靠「反正看起来还行」。
10. **门禁绿是必要条件，不是证明。** `ui-class-check.py` 是静态文本比对：它看不到运行期
    拼出来的类名，也看不到「类名存在但被后加载的同特异性规则覆盖」。这一点必须写进文档，
    否则下一个人会把绿当成完备性保证。

## 不属于本 job 的事

- **不改世界模型。** 四层都是既有状态的投影；任何「这里应该还有个字段」都另开一单。
- **不做 `bigint` 生成物映射的修复。** 那要改 `packages/contracts` 的生成器与
  `FROZEN_EXPORTED_TYPES`，牵动全部 78 个类型的 wire 语义；本 job 只在容器里做一次带注释
  的让步，并在 `docs/11` 记成债。
- **不给 `worldmedia://` 注册协议处理器、不补 `media_cancel`**（JOB-0076 的残留）。
- **不做发布链**（自动更新与版本差升级；代码签名按用户 2026-11-21 的明确指示跳过）。
- **不动 CAP-044 第三条缺口**（120 g 运力在新路网下重测）。

## 验收命令

```
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets --no-fail-fast
cargo clippy --manifest-path apps/studio/src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path apps/studio/src-tauri/Cargo.toml
pnpm -C apps/studio exec tsc --noEmit
pnpm -C apps/studio exec vitest run
pnpm -C apps/studio exec vite build
python tools/dev/ui-class-check.py
just verify
just test-replay
just test-fault-injection
just test-population
just test-e2e-rebuild && just test-e2e
```

## 回滚点

`3ca77e1`。本 job 不改世界状态、不改快照、不改金样，所以回滚只需要 `git checkout 3ca77e1`
——不存在「数据已经按新格式写过」的那种不可逆状态。
