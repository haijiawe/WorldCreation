# JOB-0107 验收记录：物质层界面

本文件按 AGENTS.md 的要求分「已实测 / 推断 / 未验证 / 偏差 / 剩余风险」五类。凡是没跑过的，就写没跑过。

## 1. 交付身份

- 工单：JOB-0107（物质层界面），出自 `docs/12-material-world-design.md:172` 的阶段表。
- 实现提交：待绑定（见 §8）。
- 回滚点：`212ca06861c078e4fa1c1612d96032cc1c4c1f19`（「JOB-0105：把验收记录绑定到 8d17108」之后的工作区，此时物质层只有数据没有读口）。

## 2. 已实测

### 2.1 交付物

| 层 | 文件 | 变化 |
| --- | --- | --- |
| 后端 | `crates/app-api/src/state_view/mod.rs` | `StateLayerKind` 加第五层 `Material`；`NAMES` 五元组、`ALL`、`as_str()`、`parse()`、`unknown_layer()`、`StateView::Material` 与 `view()` 分支全同步；模块文档「四层」改五层 |
| 后端 | `crates/app-api/src/state_view/material.rs`（新建，720 行） | 九个读模型 DTO + `pub(super) fn build(state)`，一遍扫地块/建筑/田块/畜群/矿脉/载具六张表 |
| 后端 | `crates/app-api/tests/state_view.rs` | 新增 `material_world()` 夹具 + 三条测试 |
| 契约 | `tools/dev/contracts-gen/src/main.rs` | 登记九个类型，导出类型 93 → 102 |
| 契约 | `packages/contracts/src/generated/bindings.ts` | 重生成（3,190 行） |
| 契约 | `packages/contracts/src/contract.test.ts` | `FROZEN_EXPORTED_TYPES` 按生成结果整段重写 |
| 前端 | `apps/studio/src/state/material/MaterialPanel.tsx`（新建，376 行） | 「物质」页签的本体：总览指标、地区与地点计数、六类明细 |
| 前端 | `apps/studio/src/state/client.ts` | `STATE_LAYERS` 加 `material`、`STATE_LAYER_LABELS` 加中文名、`MaterialView` 的解码器 |
| 前端 | `apps/studio/src/state/StateViewPanel.tsx` | 第五个页签的挂载与状态传递 |
| 前端 | `apps/studio/src/state/economy/EconomyPanel.tsx` | 经济页新增「货物目录」表（七列，按类别分组） |
| 前端 | `apps/studio/src/map/WorldMap.tsx` | 物质图层的六类标记（建筑实心点、田块方块、矿脉三角、地块/畜群/载具数字） |
| 前端 | `apps/studio/src/map/MapSection.tsx` | 把 `MaterialView.regions` 按 region id 挂到格子上 |
| 前端 | `apps/studio/src/map/LocationInterior.tsx` | 地点面板补六类计数、作品种类分组、田块与畜群两张分组表 |
| 前端 | `apps/studio/src/pages/WorldPage.tsx` | 把物质层传给地图与世界页 |
| 样式 | `apps/studio/src/state/state.css`、`state/economy/economy.css`、`map/map.css` | 物资页、货物目录、地图标记与地点分组的新类名（没有新建 css 文件） |
| 宿主 | `apps/studio/src-tauri/src/lib.rs` | `state_view_sizes()` 补 `StateView::Material` 一臂（行数取地点数、总量取地块数），否则宿主编译不过 |
| 测试 | `apps/studio/src/state/material/MaterialPanel.test.tsx`（新建）等六份 | 见 §2.4 |

### 2.2 九个读模型 DTO 与十三个合计

全部 `deny_unknown_fields`，u64 字段走十进制字符串：

| DTO | 内容 |
| --- | --- |
| `MaterialView` | `regions`、`locations`、`parcels`、`structures`、`fields`、`herds`、`deposits`、`vehicles` 八张表 + 十三个 `total_*` |
| `RegionMaterialRow` | 按区域的六类实体计数 |
| `LocationMaterialRow` | 按地点的六类计数，含 `parcel_area_bp`、`field_area_bp`、`head_count`、`deposit_remaining_g`、`vehicle_load_g` |
| `ParcelKindRow` | `kind_code` + `kind` + `parcel_count` + `area_bp` |
| `StructureWorkRow` | `work` + `code` + `name_zh` + `kind` + `structure_count` + `built_count` + `building_count` |
| `FieldCropRow` | `crop` + `code` + `name_zh` + `field_count` + `area_bp` + `average_growth_bp` + `harvests_total` |
| `HerdBreedRow` | `breed` + `code` + `name_zh` + `herd_count` + `head_count` + `average_condition_bp` |
| `DepositGoodRow` | `good` + `code` + `name_zh` + `deposit_count` + `remaining_g` + `mined_g` |
| `VehicleWorkRow` | `work` + `code` + `name_zh` + `vehicle_count` + `load_g` + `average_condition_bp` |

十三个合计：`parcel_count`、`parcel_area_bp`、`structure_count`、`built_structure_count`、`field_count`、`field_area_bp`、`herd_count`、`head_count`、`deposit_count`、`deposit_remaining_g`、`deposit_mined_g`、`vehicle_count`、`vehicle_load_g`。

### 2.3 边界口径（写进代码也写进测试）

- 明细一律按目录 code 升序；地块按 `kind_code` 升序（urban 0 → arable 1 → pasture 2 → woodland 3 → mine 4），不是按名字排。
- 地点行与区域行只对状态里真实存在的地点/区域出行；指向不存在地点的「孤儿」实体不进行，但**照旧进明细表与总量**——它们确实存在，只是所在地已经没了。
- 目录里查不到的 code 给 `unknown-<id>` 与空的 `name_zh`，不 panic、不编名字。
- `average_bp` 用四舍五入，样本为零时给 0（界面另写「没有样本」，不冒充 0%）。
- `area_bp` 是万分比份额，同一地点合计不超过 10,000（`applier.rs` 早就这么强制），界面按 `X.Y%` 显示并注明分母是各地点自己的土地，不编亩或公顷。

### 2.4 新增测试

**后端 `cargo test -p app-api --test state_view`：22 passed**（原有 19 + 新增 3）

| 测试 | 断言 |
| --- | --- |
| `material_rows_count_what_stands_on_each_location` | 五块地里挂在 location 99 的那块不进行但进明细与总量；地块按用途码排序；建筑分建成/在建；田块两种作物；畜群两头羊；矿脉 reserve 4,000 / mined 500；两辆板车载重 50 与 0 |
| `a_code_the_catalog_does_not_know_is_named_instead_of_panicking` | 未知作品码 7 渲染成 `unknown-7`，`name_zh` 为空，不 panic |
| `a_material_row_refuses_fields_it_does_not_know` | 多一个字段即反序列化失败（`deny_unknown_fields`） |

**前端 `pnpm exec vitest run`：82 文件 / 1,215 条全绿**（0106 是 81 文件 / 1,186，净增 1 文件 29 条）

| 文件 | 条数 | 覆盖 |
| --- | --- | --- |
| `state/material/MaterialPanel.test.tsx`（新建） | 11 | 空世界说「这是空，不是读不出来」且仍列十三个零合计；十三个合计上屏、面积按份额念；bigint 面积不落成「未测量」；页面写明面积是份额、明细是全世界聚合；按区域六类计数；按地点六类计数并标出所在地点；地块用途中文名与用途码；未知用途码原样显示；六类明细各带中文名；未知作品印 `unknown-7`；平均值的 0% 注明可能没样本 |
| `state/economy/EconomyPanel.test.tsx` | +5 | 空目录说「规格表里没有一种货」；按类别分组、组内按 code 升序、七列上屏；`mass_kg_per_unit == 0` 时每吨价恰为「质量未知」且整行不含「0 元」；保质期 0 写「不腐坏」、营养 0 的脚注写「0‰ 表示不能吃」；表外类别归「未分类」且不丢行 |
| `map/MapSection.test.tsx` | +2 | 物质层的区域计数传到格子上的六类标记、全 0 的区域不画标记、图例存在；物质层读不出来时地图照画，图例写「这是缺数据，不是没有实体」 |
| `map/LocationInterior.test.tsx` | +11 | 六类计数与面积份额一次说全；没读到时不冒充「这里没有实体」；正在读时只说正在读；作品种类按中文名/类别/总数/建成/在建列出；未知作品印 unknown id；全世界没有建筑时说没有；田块按作物列面积份额与成熟度；畜群按品种列头数与体况；没有田块与读不到分开说；没有作物与牲畜时各自说没有 |

**契约**：`cargo test -p contracts-gen` 6 passed（含 `declarations_are_sorted_by_typescript_name`）；`pnpm -C packages/contracts exec vitest run` 27 passed（冻结名单 102 个名字）。

**前端类型**：`cd apps/studio; pnpm exec tsc --noEmit` 无输出、exit 0。

**界面类名**：`python tools/dev/ui-class-check.py` OK（885 css classes / 764 jsx tokens / 0 orphans / 0 dead blocks）。

### 2.5 零重钉

| 金样 | 值 | 是否变化 |
| --- | --- | --- |
| 冲突表 | 726 | 没变（没加系统、没动镜头） |
| SchemaVersion | 17 | 没变（只加读模型，不动 `WorldState`） |
| 系统数 | 46 | 没变 |
| 物化哈希 | `a41e05b6786679e7555f2dc0bb0b005d9845f97c2642859f4721d06d0f1891bc` | 没变 |
| 内容包摘要 | `0fa3e99af84ab069c927f1e037a8b468a16e5e2ba027c16c7a0a5881e92b15d4` | 没变（`assets/content/**` 一个字节没碰） |
| kernel-vectors | 4,086 B / 50 向量 | 没变 |
| world-golden | 234 向量 / 33 世界 | 没变 |
| 六组对照 | `tests/population/baseline.json` | 没变（本单不碰仿真） |

这是本单最该强调的一条：**只加读口与界面，就能让物质层第一次被看见，仿真逐位不变**。

### 2.6 两条命令名是契约的一部分

`StateLayerKind::NAMES` 的五元组是 `["geography","economy","ecology","civilization","material"]`，前端 `STATE_LAYERS` 与它逐字对应；`client.test.ts` 的「命令名与五层顺序是契约的一部分」这条测试就是钉这件事的。新增一层要同时改 Rust 的 `NAMES`/`ALL`/`as_str`/`parse` 与前端的三处。

### 2.7 四条仓库门禁

四条仓库门禁全部 exit 0（0107 收尾时实测）：

| 门禁 | 命令 | 结果 |
| --- | --- | --- |
| 全仓 | `just verify` | **exit 0**：189 段 / 3,586 passed / 0 failed / 9 ignored（0106 是 3,583，+3 就是新增的三条读模型测试）；contracts 27；studio **82 文件 / 1,215 条**（0106 是 81 / 1,186，净增 1 文件 29 条）；python 689 in 18.43s；ui-class 885 css / 764 jsx，0 orphans / 0 dead blocks；kernel-vectors 4,086 B / 50 向量；world-golden 234 向量 / 33 世界零 diff |
| 人口 | `just test-population` | **exit 0**：9 段 / 21 passed（baseline 36.97 s、budget 27.06 s、coverage 0.76 s、migration 10.43 s、money 1.38 s、movement 1.36 s） |
| 重放 | `just test-replay` | **exit 0**：2 段 / 20 passed（`session_persistence` 16 + `worldctl` golden 4） |
| 打包 | `just test-e2e-rebuild` | **exit 0**，在最终提交树上一共跑了两次：补 `Material` 臂之后 `ready_in=0.67s`，`cargo fmt` 把那一臂拆成多行之后再跑一次 `ready_in=0.65s`，两次都是 `E2E SMOKE: PASS exe=studio-host.exe freshness=ok exit=0` |

四次失败与修复（按发生顺序，都是真问题，不是放宽断言）：

1. **第一次 `just verify` 倒在 `cargo fmt --check`**：子代理新写的几处换行不符合 rustfmt（`tools/dev/contracts-gen/src/main.rs` 的 `use` 顺序与 `insert(...)` 拆行、`crates/app-api/tests/state_view.rs` 的两处 `for ... in [...]`）。`cargo fmt --all` 解决，第二次 exit 0。
2. **`just test-e2e-rebuild` 倒在 `studio-host` 编译**：`error[E0004]: non-exhaustive patterns: &StateView::Material(_) not covered` —— `apps/studio/src-tauri/src/lib.rs` 的 `state_view_sizes()` 对 `StateView` 做穷尽 match，新加的第五层没人管。**这个 crate 是独立 workspace，`just verify` 根本不编译它**，所以只有 e2e 会撞到。修法是补一臂（行数取 `locations.len()`、总量取 `total_parcel_count`）并顺手把上面那段中文文档补上「物质层看地点（总量是地块数）」；`cargo check --all-targets` 与 `cargo test --lib`（42 passed）在 `apps/studio/src-tauri` 里单独跑绿，再跑 e2e 通过。
3. 同一 crate 的 `cargo fmt --all --check` 也要在**它自己的目录**里跑：主仓的 `cargo fmt --all` 不覆盖这份独立 workspace，补的那一臂在主仓 fmt 眼里是「不需要拆行」、在它自己眼里是「必须拆行」。已在 `apps/studio/src-tauri` 里 fmt 过。

这条教训值得记：**新加一个枚举变体，光跑仓库门禁不够，独立 workspace 里的穷尽 match 只有在 e2e 打包时才会现形。**

## 3. 推断（有依据但没逐条实测）

1. 「物资页零后端缺口」这个判断来自读码：`crates/app-api/src/state_view/economy.rs` 的 `GoodDefRow` 早就带 `base_price_per_tonne`，所以货物目录不需要新命令。已实测的是这条表能渲染（5 条测试），**没实测**的是真实 WebView 里 28 行同时上屏的观感。
2. 界面上的「质量未知」判据用 `mass_kg_per_unit === 0`，与后端「按份计」的约定一致（JOB-0098）。依据是契约字段语义，**没实测**过某个货种真的被写成 0 之后再上屏的完整链路（测试里是构造的 fixture）。
3. 地图图层把六类计数压在一格里，依据是 0107 契约的「region 上六类计数」。**推断**这种密度在宽屏可读；窄屏换行没测。

## 4. 未验证

1. **没有在真实 WebView 里点过。**四条命令都是命令行跑的（tsc / vitest / ui-class-check / contracts vitest），`just test-e2e-rebuild` 只证明宿主能起来、`list_worlds` 能往返，不点物质页。
2. **器物履历没做**（契约里的 D 项目标降级）：需要「选中一件东西」的状态与一条历史链，而 `StateView` 是快照读模型，没有实体选中态。这条写进 docs/11。
3. **物质层不推流**：与其他四层一致，读的是快照；世界在跑时不会自动刷新，要切页签重新读。
4. **没有量过大地图性能**：33 个世界、每格六项标记，没做过帧率或绘制耗时测量。
5. **没测用户包换过之后物质层的样子**：`catalog` 来自世界内冻结目录，理论上与界面无关，但没有构造过「用户包的 works/crops 与内置不同」的世界去看界面。

## 5. 偏差

1. **契约里的 D 项（器物履历只读抽屉）没做**，理由见 §4.2；docs/12 的阶段表行已写明「不做」并在 docs/11 记为缺口。
2. **「按作品种类分组」在地点粒度上做不到**：后端的 `structure_groups`/`field_groups`/`herd_groups` 的 key 只有 `work`/`crop`/`breed`，是全世界按 code 聚合；地点粒度只有计数行。界面因此做成「本地点计数 + 三张（全世界）分组表」，标题就写「（全世界）」，正文另加一句口径说明，没有假装是本地清单。这是后端读模型形状带来的限制，不是界面偷懒。
3. **改了两处既有的「四层写死」断言**（`client.test.ts`、`StateViewPanel.test.tsx` 的 `toHaveLength(4)`）：加第五层必然破，已改成五层并补「物质」标签断言。`App.test.tsx` 与 `shell.a11y.test.tsx` 的导航页签一个没动——物质是 state 面板里的第五个 tab，不是顶层页签。
4. **`area_bp` 的注释说「千分之一」，实际是万分比**：`crates/world-sim/src/material.rs` 里那句注释与 `BasisPoints` 类型及 `applier.rs` 的 `<= 10_000` 约束不符；界面按万分比解释（10,000 = 100%），本单没去改那句注释（属物质层语义，另案）。
5. **表外 `category` 归「未分类（原码）」**：只写「未分类」会让两个未知类别撞成同名分组，所以标题带原码。
6. **货物目录行数不写死**：按 `view.catalog` 实际长度渲染，不硬编码 28。
7. **宿主的日志维度是随便挑的**：`state_view_sizes()` 对物质层给「行数 = 地点数、总量 = 地块数」，纯粹是为了日志里能看出这一块多大，不代表任何业务口径。其他四层的取法也各不相同（地理看地点/食物容量、经济看钱包/货币供给……），本来就是各挑各的。

## 6. 剩余风险

1. **读模型的形状是接口**：`LocationMaterialRow` 有十几个字段，一旦前端依赖了某个字段的语义（比如 `parcel_area_bp` 是万分比），改后端就是破契约。已用 `deny_unknown_fields` 把「多字段」挡住，但「字段含义变了」挡不住。
2. **孤儿实体进总量不进地点行**：如果将来有大量实体指向已删地点，总量与逐地点之和会对不上，读者可能误判为 bug。
3. **`unknown-<id>` 是兜底不是修复**：目录与状态不一致时界面会显示 `unknown-7`，人看见会以为是数据坏了——它确实是数据不一致，只是没崩。
4. **N 层页签的扩展成本**：每加一层要动 Rust 四处 + 前端三处 + 两份冻结测试。第六层之前应该先想清楚「层」到底该怎么组织。

## 7. 复核入口

```
cargo test -p app-api --test state_view                 # 22 passed
cargo test -p contracts-gen                             # 6 passed
cd apps/studio && pnpm exec tsc --noEmit                # exit 0
cd apps/studio && pnpm exec vitest run                  # 82 文件 / 1215 条
python tools/dev/ui-class-check.py                      # 885 css / 764 jsx
cd packages/contracts && pnpm exec vitest run           # 27 passed
```

## 8. 绑定

- 实现提交：`37c3839f593a404220f1567db5df64d75a7bd453`（「JOB-0107：物质层第一次能被看见」）。
- 回滚点：`212ca06861c078e4fa1c1612d96032cc1c4c1f19`。回滚时把这一个提交整体 revert 即可——本单没有改写任何既有金样，`tests/population/baseline.json`、`tests/kernel-vectors/golden/kernel-vectors.txt`、`tests/world-golden/golden/world-golden.txt`、`crates/app-api/src/materialise.rs` 的物化哈希常量一个字节都没动，所以回滚不会连带其他工单。
- 工作区状态：提交后 `git status` 干净。
- 一句话结论：物质层从「状态里有、界面上没有」变成「能按地区、按地点、按种类看见」，而且**只加读口与界面就把事办了**——仿真逐位不变，这就是读模型与仿真解耦的直接证据。
