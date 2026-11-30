# r37-studio-sky 验收：Studio 公历与日照显示

## 1. 结论

**passed（D2）**。读模型、命令层、契约、前端组件、自动化门禁与**真实 Studio 窗口验证**全部通过。桌面验证发现并修掉了一个挂载位置错误：天空条初版挂在世界条之后，被 sticky 且含推进单元的 921px 世界条永久盖住（实测落点文档 1189px、滚动时始终在其下方），改挂到世界条内部（`WorldBar` 的 `skySlot`）并压到 242px 后首屏可见。详见 §6。

已成立的部分：`app-api::sky` 把 R36 的 `sky_watch`（公历 + 节气 + 月相）与 R35 的 `city_solar`（每城日出/正午/日落/昼长）合并成一屏 `SkyViewDto`；`Workspace::sky_view` 走与 `state_view` 同一条会话通道；Tauri 命令 `sky_view` 出宿主；Studio 的「此刻的天空」条挂在世界条内部，与世界条的「日历」并列。

- **不改 schema、不改任何 `state_hash`**：R37 只加读口与 UI，`WorldState`、`Snapshot`、RNG、tick 均未动。
- 契约由 `contracts-gen` 重生成（162 行新增），`just check-generated` OK。
- 前端 `npx tsc --noEmit` 0，`npx vitest run` **86 文件 / 1,297 passed**（新增 12 条）。
- 全量 Rust：**205 段 / 3,995 passed / 0 failed / 9 ignored / 1 filtered**。

**不声称 D3**：公历/节气/月相/日照的证据等级仍是 R33–R36 的 D2（月相为平均朔望近似、节气无章动、城市坐标是 15 个代表城市）；本批只负责显示，不新增校准。

## 2. 实现

| 项 | 值 |
|---|---|
| 读模型 | `app_api::sky::sky_view_dto(world_id, state) -> Result<SkyViewDto, SkyWatchError>` |
| 封套 | `SkyViewDto { world_id, tick, revision, civil_time, civil_date, civil_weekday, tz_minutes, solar_term, moon, cities }` |
| 行类型 | `SkyTermRow` / `SkyMoonRow` / `CitySkyRow`（四个结构体都 `#[serde(deny_unknown_fields)]`） |
| 城市状态 | `polar`: `normal` / `polar_day` / `polar_night` / `unknown`；缺参照时 `note` 写原因 |
| 命令层 | `Workspace::sky_view(data_dir, world_id, correlation_id)`；新增 `Command::SkyView`；与 `state_view` 同一 `REPLY_TIMEOUT` 与 `world_id` 解析 |
| Tauri | `#[tauri::command(rename_all = "snake_case")] fn sky_view(app, workspace, world_id: Option<String>) -> Result<SkyViewDto, ApiError>`，已进 `generate_handler!` |
| 前端传输 | `apps/studio/src/sky/client.ts`：`invoke` 只在一处、wire 用 `world_id`、逐字段解码（缺字段即 `SkyViewDecodeError`）、空 `world_id` 本地拒绝 |
| 前端组件 | `SkyStrip.tsx`：加载 / 空 / 就绪 / 错误 / 刷新五态；`tick` 来自 `world_overview` 行，变了才重取 |
| 挂载 | `WorldBar` 的 `skySlot`（世界条内部、事实行之后，世界条最后一行）；`skyClient` 与 `stateViewClient` 是两个独立接缝 |
| 失败 | 世界历不是 24 小时本地日 → `INTERNAL` + 底层原因（不截断）；单城失败 → 该行 `unknown`，不拖垮整屏 |

## 3. 证据

### 3.1 单测（实测）

| 命令 | 结果 |
|---|---|
| `cargo test -p app-api --lib sky` | **6 passed / 0 failed** |
| `cargo test -p app-api --lib` | **321 passed / 0 failed** |
| `cargo test -p app-api --test sky_view` | **3 passed / 0 failed** |
| `cd apps/studio; npx tsc --noEmit` | exit 0 |
| `cd apps/studio; npx vitest run` | **86 文件 / 1,297 passed** |
| `cargo clippy -p app-api --all-targets -- -D warnings` | exit 0 |
| `just check-generated` | OK |

### 3.2 `src/sky.rs` 的 6 条

| 用例 | 断言 |
|---|---|
| `default_world_projects_a_full_sky` | 默认时钟 tick 0 → `1978-01-01 00:00:00`、节气 index < 24、月相两个千分比 ≤1000 |
| `cities_project_daylight_including_polar_night` | 马瑙斯（赤道）`normal` 有日出；诺里尔斯克（69°N，1 月 1 日）`polar_night`，无日出但有太阳正午 |
| `a_city_without_reference_degrades_to_unknown` | 无参照 → `polar="unknown"`、`note="城市没有现实参照坐标"` |
| `city_rows_follow_the_clock_tick` | tick 12 与 0 的公历时刻不同；同一日的日出/正午/昼长不随观测时刻变化 |
| `a_48_hour_day_is_refused_instead_of_truncated` | `day_length_ticks=48` → `SkyWatchError::NonStandardDay { hours: 48 }` |
| `polar_name_covers_all_polar_states` | 三个 `PolarState` 映射到三个字符串 |

### 3.3 命令层 3 条（`tests/sky_view.rs`）

| 用例 | 断言 |
|---|---|
| `the_command_reads_civil_time_and_three_kinds_of_daylight` | 三城三态（normal / polar_night / unknown）；`1979-01-01 00:00:00` 是周一；第二次读 `session=reused` 且逐字段相同 |
| `a_missing_or_unknown_world_id_is_invalid_argument` | 空串 / `not-hex` / 不存在的 hex 都是 `INVALID_ARGUMENT` |
| `the_wire_keeps_ids_and_counts_in_their_declared_shapes` | `tick`/`revision` 是十进制字符串；日照分钟是数字；多一个字段 `serde` 拒绝 |

### 3.4 前端 12 条

- 组件 6 条：公历/星期/节气/月相/首城日照、极夜不编日出、无城市空态、失败错误态、概览未到时**不发请求**、`tick` 前进触发重取。
- 纯函数 4 条：分钟折日（含负值与跨日）、昼长、交节距离、星期（`null`/越界 → 「星期未知」）。
- 解码 2 条：别的世界的答案、缺 `polar` 字段。

### 3.5 全量回归（实测）

```text
cargo test --workspace --all-targets --jobs 2 -- \
  --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2
```

**205 段 / 3,995 passed / 0 failed / 9 ignored / 1 filtered**（原始输出 `.tmp/r37-test-all.txt`；R36 基线 204 段 / 3,986 passed，本批 +6 单测 +3 集成 = +9）。

### 3.6 状态未变（实测）

R37 不新增任何写路径，`worldctl info` 与 `almanac` 的读数与 R36 逐位一致：

```text
> worldctl info --world-dir .tmp\r35-world
state_hash = 6788cdbde7b6568cef25835cba271e1011238a7fd9620f31b70cdd0231e7f660

> worldctl almanac --world-dir .tmp\r35-world --tick 8760
{"civil_date":"1979-01-01","civil_time":"1979-01-01 00:00:00","civil_weekday":1,
 "kind":"almanac","minutes_since_term":14092,"minutes_to_next_term":7103,
 "moon_age_days_milli":2193,"moon_fraction_permille":74,
 "moon_illumination_permille":53,"moon_phase":"蛾眉月", ...}
```

## 4. 偏差与未验证

| 项 | 说明 |
|---|---|
| 桌面点击 | **已做**（2026-11-30）：`tauri dev` 需要 pnpm（本机无），用 debug exe + vite dev server 启动真实 Studio，再用 WebView2 远程调试（`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`）读真实 DOM 与截图。首次验证发现天空条**不可见**——挂在世界条之后被 sticky 的 921px 世界条永久盖住；改挂到世界条内部后复测：`top=552`、`height=242`、`data-state=ready`，首屏可见，内容为 `1979-01-01 00:00:00 · 周一` / 冬至 / 蛾眉月 5.3% / 七城日照。详见 §6 |
| 月相图形 | 只显示名字与照亮百分比，不画月相盘 |
| 夏令时 | 固定标准时偏移（沿用 R35），不做 DST |
| 城市坐标 | 用城中心参照坐标，不是该城覆盖 location 的坐标（location 没有经纬度） |
| 两个「年」 | 世界条「日历」仍是世界历（第 N 年第 D 天），公历只在天空条与 `worldctl info`；口径未统一 |
| 极区 | 极昼/极夜按 `PolarState` 照实标；未验证极区城市的日出分钟可跨日时的显示习惯（`formatMinuteOfDay` 已折回一天内） |
| 多世界纪元 | 所有世界共用 1978-01-01 纪元；多世界各自配纪元未做（需改 `WorldMeta` 并升 schema） |

## 5. 剩余风险

- 天空条依赖 `world_overview` 的 `tick`：概览读数失败时整条停在加载态，不会退回「用世界历猜一个公历」——这是有意的，但用户看到的是「一直加载」。若将来概览频繁失败，需要考虑独立的 tick 读取口。
- 48 小时日世界会在天空条显示错误（`INTERNAL`），而不是隐藏这一条。当前默认世界都是 24 小时日，但产品若允许自定义日长，这里要改成「明确的不可用说明」。
- 前端解码拒绝缺字段，意味着宿主与前端必须同版本发布；旧前端配新宿主（新增字段）会失败。这与 `state/client.ts` 的既有策略一致，不是本批新风险。

## 6. 桌面验证记录（2026-11-30）

环境：Windows，`studio-host.exe`（debug，含 `sky_view`）+ vite dev server（127.0.0.1:1420），数据目录 `.tmp/r37-studio-data`，世界 `cd2a6558…`（tick 8760）。

做法：`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222` 启动宿主，用 CDP 读真实窗口的 DOM 与布局，不占用用户鼠标键盘。

**第一次读到的（bug）**：

```text
skyCount=1  skyState=ready
rect = { top: -511, height: 507 }           # 视口坐标，文档位置 1189px
prevSibling = world-bar { top: 252, h: 921 }  # sticky, z-index 2
scrollY = 1700 → 天空条仍在世界条底下
```

即：组件渲染了、数据也读到了，但挂在 sticky 的 921px 世界条之后，**永远不可见**。世界条高 921 是因为它含 608px 的「推进世界」单元（`advanceSlot`）。

**修复**：

- `WorldBar` 新增 `skySlot`，天空条挂进世界条内部（事实行之后，世界条最后一行，`grid-column: 1 / -1`）；
- `sky.css` 把事实区从自适应网格改成固定三列、城市列表从换行改成单行横滚，高度 507px → **242px**。
- 同日第二步（`df9bf1a`）：把 608px 的推进单元整体移出世界条、落到「此刻」分区判词与概览之后，世界条 921 → **555px**，不再超过一屏，sticky 也不再盖住整页。

**复测（真实窗口）**：

```text
strip = { top: 552, h: 242, w: 576, visibleInViewport: true }
inBar = true
state = ready
text = 此刻的天空|公历|1979-01-01 00:00:00 · 周一|节气|冬至（9 天 18 小时前交节，距下一节 4 天 22 小时）|
       月相|蛾眉月 · 照亮 5.3%|马瑙斯|日出 05:55 · 日落 18:12 · 昼长 12 小时 18 分|正午 12:03|
       伊卢利萨特|极夜|正午 12:28|孟买|……
```

截图：[`studio-sky.png`](studio-sky.png)。

`world-bar` 总高 921 → 1176（多了天空条与间距）；世界条本身超过一屏是既有问题（含推进单元），本批没有改它。

