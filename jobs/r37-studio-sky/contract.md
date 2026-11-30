# R37 Studio 公历与日照显示（sky_view + 此刻的天空条）

- 状态：进行中（2026-11-29）
- 上游：R33（真实公历）、R34（太阳时间）、R35（城市坐标）、R36（节气与月相）
- 依赖 job / 外部决策：用户 2026-11-29 定顺序“1 城市坐标 → 2 节气月相 → 3 Studio”，本批是第 3 步
- 对应 `CAP-*`：`CAP-017`（世界本地历、时区、日长、纪元投影）；设计格 `S6-E0`
- 目标 D 级：**D2**（沿用 R33–R36 的参照口径；UI 不改变证据等级）

## 1. 范围

### 做

1. `app-api` 新增 `pub mod sky`：
   - `SkyViewDto { world_id, tick, revision, civil_time, civil_date, civil_weekday, tz_minutes, solar_term, moon, cities }`；
   - 行类型 `SkyTermRow`、`SkyMoonRow`、`CitySkyRow`；
   - `sky_view_dto(world_id, state) -> Result<SkyViewDto, SkyWatchError>`：复用 `world-sim::almanac::sky_watch` 与 `astro::city_solar`；城市缺参照坐标时该行降级 `polar="unknown"` + `note`。
2. `Workspace::sky_view`：新增 `Command::SkyView` 与 `sky_view_of`，与 `state_view` 同一条 worker 通道、同一套 `world_id` 解析与 `REPLY_TIMEOUT`。
3. Tauri 新命令 `sky_view`（`rename_all = "snake_case"`）并入 `generate_handler!`。
4. `contracts-gen` 登记四个新类型并重生成 `packages/contracts/src/generated`。
5. 前端 `apps/studio/src/sky/`：`client.ts`（`invoke` 只在一处、snake_case `world_id`、逐字段解码）、`SkyStrip.tsx`（五态）、`SkyStrip.test.tsx`、`sky.css`；挂到 `WorldPage` 的 `WorldBar` 之后。
6. 文档：`docs/07` §3.2、`docs/06` CAP-017、`docs/13` R37 段、`AGENTS.md` §0。

### 不做

- 不做月相图形、日出曲线、日照历史图表。
- 不处理夏令时（沿用 R35 的标准时固定偏移）。
- 不把每城坐标换成“该城覆盖 location 的坐标”：状态里的 location 没有经纬度。
- 不统一世界历与公历两个「年」：世界条的「日历」仍显示 `第 N 年第 D 天`，公历只在天空条与 `worldctl info` 出现。
- 不改 schema、快照、RNG、tick 或任何 `state_hash`。

## 2. 口径

| 项 | 口径 | 说明 |
|---|---|---|
| 公历 | `world_domain::civil`，纪元 1978-01-01 | 与 R33 相同 |
| 节气/月相 | `world_sim::almanac::sky_watch` | 与 R36 相同；月相仍是均值近似 |
| 城市日照 | `world_sim::astro::city_solar` | 与 R35 相同；标准时固定偏移 |
| 24 小时日 | 只支持 24 小时本地日 | 其它日长以 `INTERNAL` 失败返回原因，不截断 |
| `tick` / `revision` | 十进制字符串 | 与所有既有信封一致 |

## 3. 允许修改的路径

- `crates/app-api/src/sky.rs`（新增）、`crates/app-api/src/lib.rs`、`crates/app-api/src/workspace.rs`
- `crates/app-api/tests/sky_view.rs`（新增）
- `apps/studio/src-tauri/src/lib.rs`
- `tools/dev/contracts-gen/src/main.rs`、`packages/contracts/src/generated/*`
- `apps/studio/src/sky/*`（新增）、`apps/studio/src/pages/WorldPage.tsx`
- `docs/06`、`docs/07`、`docs/13`、`AGENTS.md`、`jobs/r37-studio-sky/*`

## 4. 验收命令

- `cargo test -p app-api --lib sky`
- `cargo test -p app-api --test sky_view`
- `cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2`
- `cargo clippy -p app-api --all-targets -- -D warnings`
- `cargo run -q -p contracts-gen -- --out packages/contracts/src/generated` + `just check-generated`
- `cd apps/studio; npx tsc --noEmit; npx vitest run`

## 5. 回滚

删除 `crates/app-api/src/sky.rs`、`apps/studio/src/sky/`，回退 `workspace.rs` 的 `SkyView` 命令与 Tauri `sky_view`、`WorldPage` 的挂载，再重生成契约。此批不改状态，回滚不需要迁移。
