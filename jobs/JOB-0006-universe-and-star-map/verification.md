# JOB-0006 宇宙生成与星图 —— 验收记录

| 项 | 值 |
| --- | --- |
| 判定 | **completed**（2026-11-16，两切片均交付） |

> **绑定提交：`e78b3e4`**（"Land nine batches: model sidecar, universe, economy, society, cognition, fate, agent, training, release"）。
> §3 的数字是在该提交的工作树上跑出来的；四条收口门禁 —— `just verify`（exit 0）、`just test-replay`（exit 0，4 条金样）、`just test-fault-injection`（exit 0，3/3 窗口 PASS）、`just test-e2e-rebuild`（exit 0，新鲜度门禁通过、真实窗口 `list_worlds` 往返）—— 均在该提交上通过；整仓 `cargo test --workspace --all-targets` 为 1743 passed / 0 failed / 4 ignored。
> 若要在别的提交上引用本文数字，先在那个提交上重跑同一组门禁。任何后续改动（尤其 `crates/world-sim/**`、`crates/world-gen/**`、`crates/world-domain/**`、`assets/content/**`）都要求重跑并把新输出贴回来。

状态：completed（2026-11-16，两切片均交付）

## 1. 结果

**通过。** 两个切片都落地：`world-gen` 的宇宙生成与三层 `PlanetLod`（第一切片），以及
`app-api::universe_map` 视图 + 星图页 `UniversePage`（第二切片）。

- 派生链只有一处：`world_seed_of_single_star(seed) == derive_star_seed(seed, 0)`，即"第 0 个系统的第 0 颗行星"
  与 JOB-0003 的单星生成路径是同一个 `WorldSeed`，不存在两套派生。这是本批次最容易写错的地方，已由测试钉住。
- `PlanetRecord.detail: Option<Box<WorldOutput>>` 直接装整份世界，故 `world-gen/src/output.rs` 与
  `tests/world-golden` 一个字都没改（金样 234 向量保持不变）。
- **`detail` 永不过 IPC**：`universe_map` 只发 `StarRow`/`PlanetRow`，焦点行星的 `detail` 只用来取
  `generator_version`/`dataset_version` 两个整数。
- 星图页按契约实现了五态与游标分页，且 `PlanetRow` 的 key 集合有独立断言（见 §3 的 M3）。

## 2. 变更清单

| 文件 | 变更 |
|---|---|
| `crates/world-gen/src/universe.rs` | 新增（945 行）：`Universe`/`StarSystem`/`StarRecord`/`PlanetRecord`/`PlanetLod`、`generate_universe`、`derive_star_seed`、`lod_for` |
| `crates/world-gen/src/layers/planet.rs` | 新增（412 行）：粗粒度行星分类 `PlanetClass`（原 `PlanetKind`，见 §6） |
| `crates/world-gen/src/layers/mod.rs` | 加 `pub mod planet;` 与 re-export（收口 `#[path]` 绕道） |
| `crates/world-gen/src/lib.rs` | `pub use layers::planet;` + re-export（外部路径 `world_gen::planet::*` 不变） |
| `crates/world-gen/tests/universe.rs` | 新增（336 行 / 13 测试） |
| `crates/world-gen/tests/planet_lod.rs` | 新增（303 行 / 12 测试） |
| `crates/app-api/src/universe/mod.rs` | 新增（564 行）：`universe_map`、游标、预算、totals |
| `crates/app-api/src/universe/tests.rs` | 新增（160 行） |
| `crates/app-api/tests/universe_map.rs` | 新增（552 行 / 21 集成测试） |
| `crates/app-api/Cargo.toml` | 加 `world-gen`（依赖规则本就允许，见 §6） |
| `apps/studio/src-tauri/src/lib.rs` | `universe_map` 命令 + 三种参数形状合并 |
| `apps/studio/src/universe/**` | 新增 8 文件：types/client/errors/useUniverseMap/UniversePage + 3 个测试 |
| `apps/studio/src/App.tsx`、`App.test.tsx`、`styles.css` | 导航与样式（只追加） |

## 3. 实测证据

以下命令我（主理人）在 `D:\WorldCreation` 亲自跑过：

| 命令 | 结果 |
|---|---|
| `cargo test -p world-gen --all-targets` | **174 passed / 0 failed**（12 个 target：42 lib + 13 celestial + 13 config + 9 feedback + 8 l2_l3 + 13 l4 + 21 l5_l6 + 11 meta + 10 pipeline + 12 seeds + 9 planet_lod + 13 universe） |
| `cargo test -p app-api --all-targets` | 39 lib + 19 projection + **21 universe_map** |
| `pnpm -C apps/studio typecheck` | exit 0 |
| `pnpm -C apps/studio test` | **11 files / 167 tests passed**（114 旧 + 53 新） |
| `pnpm -C apps/studio build` | exit 0，42 modules，`index-*.js` 285.46 kB / gzip 85.79 kB |
| `pnpm -C apps/studio lint` | exit 0 |
| `cargo test --manifest-path apps/studio/src-tauri/Cargo.toml` | 16 passed（12 旧 + 4 新） |
| `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | exit 0，`violations=0` |

性能（子代理 v1 的 dev profile 测量，25 次取样排序取分位；含宇宙生成 + 编码）：

| 形状 | P50 | P95 | max | 单页字节 | 占预算 |
|---|---|---|---|---|---|
| 默认 8×4 | 1.205 ms | 3.857 ms | 4.998 ms | 7,589 B | 2.9% |
| 最坏 64×12 | 12.400 ms | 17.038 ms | 17.902 ms | 160,369 B | 61.2% |

release profile 下 P95 分别为 0.269 ms / 1.389 ms。契约 §4.3 的预算是 P95 < 50 ms，两者都远在预算内。

**变异证据**（v1 在私有镜像 `.tmp\v1-mut\` + 私有 target 上做，真树未改，还原后 SHA-256 相等）：

| 变异 | 失败断言（原始文本节选） |
|---|---|
| M1 `planet_row` 把 `kind` 硬编码 `"rocky"` | `planet_rows_mirror_the_generator_record_field_by_field` — `left: "rocky" right: "barren"` |
| M2 `next_cursor` 恒 `None` | 3 条红：`more systems follow`；`every system appears exactly once, in order` — `left: [0,1,2] right: [0,1,2,3,4,5,6,7]`；`left: None right: Some("s7")` |
| M3 给 `PlanetRow` 加 `detail_json` 字段 | `planet_rows_carry_no_world_content` — key 集合 left 含 `detail_json`；**且页从 7,589 B 涨到 15,043 B** |

M3 是这一批最有价值的一条：它证明**体积断言单独不够**——15,043 B 仍在 256 KiB 预算内，只有 key 集合断言能拦住
"把整个世界塞进列表行"这种退化。

## 4. 行为覆盖

**CAP 号取自 `docs/06-feature-matrix.md` §2 注册表**（不是凭记忆填的；第一版填错过，见 §6-10）。

| CAP | 能力（注册表原文） | 判定 | 证据 / 缺口 |
|---|---|---|---|
| CAP-014 | 行星/星球/宇宙 seed 派生 | **已交付（扩展）** | JOB-0003 时只覆盖单星；本批次把它扩到 1..=64 系统 × 0..=12 行星，同 seed 字节一致、第 0 系统与单星路径同源、`0xFF` 与 `0xDEADBEEFCAFEF00D` 边界 seed 有测试。**并行派生路径仍不存在**，故"顺序/并行一致"只验了顺序侧 |
| CAP-015 | Planet LOD、焦点缓存、非焦点聚合 | **部分** | 三层 `PlanetLod`（`Full`/`Reduced`/`Aggregate`）已实现并被变异钉住（`Aggregate` 带 `detail` 会红）；`Full` 一次最多一个且必须带整份 `WorldOutput`，非焦点行星只有摘要字段。**没有焦点缓存**：每次调用重新生成宇宙（P95 1.4–3.9 ms），这既避免了缓存失效 bug，也意味着"缓存命中率"这个指标不存在 |
| CAP-016 | 星图、聚焦、切换、宇宙索引 UI | **部分** | `universe_map` 视图 + `UniversePage` 已交付：游标分页（缺省 16/上限 64）、五态、`detail` 永不过 IPC、单页 ≤256 KiB。"切换不在 tick 中"成立（视图是纯读）。**缺**：星图没有图形化（只有表格/列表）、没有缩放层级、没有"10 万星投影"的实测（上限是 64×12=768 行） |
| CAP-007 | 世界树、平行世界/人生分叉、世界差异 | **未交付** | 注册表 Job 列写 `0004/0006`，但本批次做的是"一个宇宙里的多颗行星"，**不是**世界树/分叉。没有任何 fork 种子、父子节点或 diff 代码。这条登记本身需要更正（见 §6-10） |
| CAP-019 | 世界名称/物种描述等 AI 增强 | **未交付** | 注册表 Job 列写 `0005/0006`；本批次的命名全部走确定性音节生成器（`NameResolver`），没有 AI 参与。AI 命名属 JOB-0005 的后续切片，至今未做 |
| CAP-023 | 跨尺度投影、世界尺度、资源账本 | **未交付** | 属 JOB-0007 的账本侧（那边也只做了本地市场，见其 §4） |

## 5. 确定性和恢复

- 同 seed 生成同一宇宙：`same_seed_same_universe` 与 `two_hundred_seeds_are_distinct` 覆盖，`0xFF`/`0xDEADBEEF...` 等边界 seed 也在内。
- 第 0 系统的第 0 颗行星与单星世界**同源**：`world_seed_of_single_star(seed) == derive_star_seed(seed, 0)`，并由
  `new --seed 1` 的 `output_blake3 = e530242e...` 与 `tests/world-golden` 第 192 行逐字相同交叉验证（由 `worldctl` 的
  golden 测试覆盖）。
- 无墙钟、无浮点：`universe.rs`/`planet.rs` 里 `deterministic-code scan matched 0 red-line token(s)`。
- 星图页不缓存宇宙：每次调用重新生成（P95 1.4–3.9 ms，见 §3），因此不存在"缓存与状态不同步"这一类 bug。代价是
  每次翻页都重新生成一次，若将来系统数上限提高需重新测量。

## 6. 偏差

1. **`PlanetKind` → `PlanetClass`**：与 `layers::celestial::PlanetKind`（八变体物理分类）同名会让 `use` 冲突。改名后
   serde wire 不变（字段名仍是 `kind`），故 `tests/world-golden` 不移动。
2. **`#[path = "layers/planet.rs"]` 绕道已收口**：第一切片时 `layers/mod.rs` 是禁改文件，`lib.rs` 用 `#[path]` 挂载；
   收口时把声明搬进 `layers/mod.rs`，`lib.rs` 只留 `pub use layers::planet;`。
3. **`UniverseShape` 是显式入参，不是 `WorldRecipe` 字段**：改 recipe 会动内容包 schema 与 234 条金样，代价远超本批次。
   列为技术债：宇宙形状目前不能按世界配置（恒 8×4）。
4. **宇宙层错误借用 `Layer::Celestial`**：`Layer` 是冻结枚举，加变体会动所有穷尽 match。
5. **`universe_map` 的体积超限不丢行**：超 256 KiB 直接 `PROJECTION_PAYLOAD_TOO_LARGE`，故 `truncated_planets` 恒 0
   （前端仍实现 > 0 分支并有测试）。契约原文设想"截断行星行"，实现选择了"整页拒绝"，因为静默丢行星比报错更难诊断。
6. **`generator_version`/`dataset_version` 取自焦点行星的 `detail`**：取不到即 `ApiError::internal`。这让 universe_map 在
   "没有焦点行星"的宇宙里会失败——目前 `lod_for` 保证 system 0 / orbit 0 恒为 `Full`，故实际不可达，但耦合是真的。
7. **游标合法区间 `1..=systems-1`**：`index == 0` 会被判非法，因为首页不该带游标（否则重放第一页）。
8. **前端手写 DTO 副本**：`apps/studio/src/universe/types.ts` 与生成物尚未合并（收口条件写在文件头：6 个类型进
   `contracts-gen` 的 `exported_types` + `just generate` + 扩 `FROZEN_EXPORTED_TYPES`，再改 import）。
9. **第一版 §4 的 CAP 号是错的，已按注册表重写**：初稿凭记忆把「宇宙与星图」写成 CAP-007，而 CAP-007 是**世界树/分叉**；
   CAP-019 是 AI 增强命名，本批次并没有做。这与 JOB-0003 的 `verification.md` §10.3 是同一类错误（见那一节的教训）。
   现在 §4 的每一行都抄自 `docs/06-feature-matrix.md` §2 注册表原文，**并且把注册表登记有误的地方写明**：注册表把 CAP-007
   与 CAP-019 的 Job 列写成 `0006`，但本批次没有交付它们——需要的是更正注册表，不是给 0006 记功。
10. **`crates/app-api/Cargo.toml` 加 `world-gen` 依赖**：`docs/dependency-rules.json` 的 app-api `allowed_dependencies`
   本就含 `world-gen`，属机械补齐（此前只是没人用），已带注释。

## 7. 未验证与风险

1. **跨平台确定性没有取证**：本机无 WSL 发行版、无 docker，`D1` 只能在 Windows x64 上成立。
2. **CI 从未真跑**：仓库无 remote。
3. **星图页没有可视化图形**：只有表格/列表；契约 §4.3 没有要求图形，但 CAP-007 的"星图"语义上更强。
4. **性能只在两台状态不同的机器上量过**（v1 的 dev 测量 + 我的 release 复测），且宇宙生成使用固定 8×4/64×12 两种形状，
   未测"64 系统 × 12 行星 × 多次翻页"的累计延迟。
5. **`truncated_planets` 恒 0 的分支未在真实超限数据上触发**（只有合成测试）。
6. **UI 与真 IPC 的联调只到"命令能取到数据"**：星图页的分页/五态在 mock 客户端上测，端到端断言仍是 smoke 级别。

## 8. 安全与性能

- 星图视图不返回 `WorldOutput`，webview 拿不到 L0–L6 细节（M3 变异证明 key 集合断言拦得住）。
- 无新增 Tauri 权限：`capabilities/default.json` 仍只有 `core:default`。
- 单页上限 256 KiB，最坏形状实测 160,369 B（61.2%），余量足够；`limit` 上限 64、行星数上限 24（8×12 中的一页）。

## 9. 关闭

- 回滚点：本批次开始前的最后一次提交（JOB-0004 收口，`05a1593`）。
- 遗留技术债：宇宙形状不可配置（§6-3）、宇宙层错误类型借用（§6-4）、前端 DTO 副本（§6-8）、星图无可视化（§7-3）。
- 下一批次：JOB-0007（自然与经济，本批次同期已开工）、JOB-0008/0009/0010/0011/0012/0013。
