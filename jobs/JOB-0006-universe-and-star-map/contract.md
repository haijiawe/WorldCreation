# JOB-0006 宇宙与星图（第一批切片：宇宙生成 + 星球 LOD 数据模型）

- 状态：**completed**（2026-11-16；两切片均已交付，见 verification.md。跨尺度投影与星图的图形化属后续批次）
- owner：主理人 + u1-universe（生成）+ v1-universe-view（视图与星图页）
- 回滚点：`05a1593`

## 1. 目标

把「一个世界」扩成「一个宇宙」，并把「星球细节随距离降低」变成可测的数据模型，而不是靠 UI 事后丢弃字段。

覆盖 CAP：

| CAP | 能力 | 本切片交付 |
| --- | --- | --- |
| CAP-014 | 行星/星球/宇宙 seed 派生（部分已在 JOB-0003 落地） | 由 `UniverseSeed` 派生多个恒星系与行星，**顺序无关**且与单星路径同种子同结果 |
| CAP-015 | Planet LOD、焦点缓存、非焦点聚合 | 三层 `PlanetLod { Full, Reduced, Aggregate }` 的数据模型与降级规则；**不引入缓存**，缓存属后续切片 |
| CAP-016 | 星图、聚焦、切换、宇宙索引 UI | **不在本切片**（等 `projection` 有 `universe_map` 视图后另行派发） |
| CAP-023 | 跨尺度投影、世界尺度、资源账本 | **不在本切片**（属 JOB-0007 经济账本） |

## 2. 非目标（本切片明确不做；第二切片见 §4.3，星图页在第二切片内做）

- 不做星图 UI、不做 `universe_map` 投影视图、不做 `app-api` 改动。
- 不做焦点缓存、不做增量重算、不做跨 tick 的 LOD 提升/降级调度。
- 不改 `WorldOutput` 的字段顺序（只允许追加），不改 `tests/world-golden` 的既有 234 条向量语义。
- 不动 `crates/world-sim/**`、`crates/world-store/**`、`crates/app-api/**`、`docs/**`、`jobs/**`、`justfile`、根 `Cargo.toml`（主理人负责接线）。

## 3. 所有权

- 可写：`crates/world-gen/src/universe.rs`（新建）、`crates/world-gen/src/layers/planet.rs`（新建）、`crates/world-gen/tests/universe*.rs`（新建）。
- 只追加：`crates/world-gen/src/lib.rs` 的模块声明与 re-export（2 行）；`crates/world-gen/src/output.rs` 若必须新增字段，只能**追加在末尾**并在报告里点明。
- 禁止：上述以外的任何文件。

## 4. 冻结接缝

### 4.1 类型

```rust
/// A universe is a deterministic set of star systems derived from one seed.
pub struct Universe {
    pub seed: UniverseSeed,
    pub systems: Vec<StarSystem>,
}

/// One star system; `index` is its stable position in the universe.
pub struct StarSystem {
    pub index: u32,
    /// The world seed for the system's primary habitable planet.
    pub world_seed: WorldSeed,
    pub star: StarRecord,
    pub planets: Vec<PlanetRecord>,
}

pub struct StarRecord {
    pub id: EntityId,
    pub name: String,
    pub spectral_class: SpectralClass,   // O,B,A,F,G,K,M
    pub luminosity_milli: u32,           // thousandths of Sol
    pub age_gyr_milli: u32,
}

pub struct PlanetRecord {
    pub id: EntityId,
    pub name: String,
    pub orbit_index: u8,
    pub lod: PlanetLod,
    pub kind: PlanetClass,               // Rocky, GasGiant, Ice, Ocean, Barren
    pub mean_temperature_c: Fixed,
    pub mass_earth_milli: u32,
    pub has_life: bool,
    /// Present only for `PlanetLod::Full`; `None` is the whole point of LOD.
    pub detail: Option<Box<WorldOutput>>,
}

pub enum PlanetLod { Full = 0, Reduced = 1, Aggregate = 2 }
```

### 4.2 规则

- `UniverseSeed(u64)`；系统 `i` 的 `world_seed` 必须由 `seeds::seed_entity` 那套前缀规则派生，**与 JOB-0003 单星路径同种子同结果**（可测断言）。
- 系统数量 `1..=64`，行星数量 `0..=12`，全部由 `WorldRecipe` 的 `universe_systems`/`planets_per_system`（若不存在则用常量默认，**不得**新增 recipe 字段而不通知主理人）。

### 4.2.1 收口裁决（2026-11-16，主理人）

- **模块位置**：`planet` 属于 `crates/world-gen/src/layers/`（它是一层的输出类型），因此声明写在 `layers/mod.rs` 里。实现初期为保证可编译曾在 `lib.rs` 用 `#[path]` 绕开，收口时已移正；`lib.rs` 保留 `pub use layers::planet;`，所以 `world_gen::planet::*` 这条外部路径不变。
- **粗粒度分类改名为 `PlanetClass`**：原先与 `layers::celestial::PlanetKind`（L1 的八变体物理分类，golden 已钉）同名。两者语义完全不同（前者是星图配色的五类投影，后者是物理类别），同 crate 两个 `PlanetKind` 会让后续消费方（`app-api` 星图）只能靠完整路径区分。改名只动类型名，`PlanetRecord.kind` **字段名不变**，`#[serde(rename_all = "snake_case")]` 的 wire 表示不变，因此不移动任何金样。
- **`UniverseShape` 作为显式入参**（而非 recipe 字段）：`WorldRecipe` 加字段会改内容包 schema 与 `preset` 的"一个事实只有一个家"划分，并强制重出 `tests/world-golden`。当前实现取 `UniverseShape { systems, planets_per_system }` 入参 + 常量默认，**接受**；把尺寸提升为 recipe 字段列为后续批次的技术债（见 §9）。
- **宇宙层错误仍借用 `Layer::Celestial`**：`Layer` 是冻结的闭枚举，为一条错误归属新增变体要跨 crate 决策；本批不动，记为技术债。
- `PlanetLod::Full` 的行星必须真的带 `detail`，`Reduced`/`Aggregate` 必须为 `None`；生成器**不生成** `Full` 超过 1 个（焦点星球），主理人在验收时核对。
- 全部整数/`Fixed`，禁止浮点进状态；禁止 `Instant::now`/`SystemTime`/`rand`/`Uuid::new_v4`（`just check-boundaries` 会抓）。
- 命名走 `NameResolver` 的 `ChannelId::StarName`/`PlaceName`，不得自造音节表。

### 4.3 第二切片：`universe_map` 视图与星图页（2026-11-16 冻结）

第一切片交付了宇宙的**数据模型**，但没有任何窗口能看到它。这一片补上唯一一条读取通道和一个页面。**仍然不做**：焦点缓存、跨尺度账本、把某个 `Full` 行星的整份 `WorldOutput` 送过 IPC。

#### 4.3.1 命令与 DTO（冻结）

```rust
// app-api::universe
pub fn universe_map(request: &UniverseMapRequest) -> Result<UniverseMapPage, ApiError>;

pub struct UniverseMapRequest {
    pub universe_seed: String,          // 十进制 u64，禁止 "0"、禁止前后空白、禁止前导 "+"
    pub cursor: Option<String>,         // 上一页返回的 next_cursor；"s<index>" 形式
    pub limit: Option<u32>,             // 缺省 16，上限 64，超上限 INVALID_ARGUMENT（不静默截断）
}

pub struct UniverseMapPage {
    pub universe_seed: String,
    pub generator_version: u32,
    pub dataset_version: u32,
    pub totals: UniverseTotals,         // 整个宇宙的计数，不受分页影响
    pub systems: Vec<StarSystemRow>,    // 按 system_index 升序连续
    pub next_cursor: Option<String>,    // 恰好填满 limit 时也是 None 只在还有后续时才给
    pub truncated_planets: u32,         // 因体积上限被丢掉的行数；非 0 时 UI 必须显示提示
}

pub struct UniverseTotals { pub systems: u32, pub planets: u32, pub full: u32, pub reduced: u32, pub aggregate: u32 }

pub struct StarSystemRow {
    pub system_index: u32,
    pub world_seed: String,             // 十进制 u64
    pub star: StarRow,
    pub planets: Vec<PlanetRow>,        // 按 orbit_index 升序
}

pub struct StarRow { pub name: String, pub spectral_class: String, pub luminosity_milli: u32, pub age_gyr_milli: u32 }

pub struct PlanetRow {
    pub planet_id: String,              // 26 位大写 base32 EntityId 文本
    pub name: String,
    pub orbit_index: u8,
    pub lod: String,                    // "full" | "reduced" | "aggregate"
    pub kind: String,                   // "rocky" | "gas_giant" | "ice" | "ocean" | "barren"
    pub mean_temperature_milli_c: i64,  // Fixed 的 Q20 raw —— 不是摄氏度浮点
    pub mass_earth_milli: u32,
    pub has_life: bool,
}
```

#### 4.3.2 规则

- **`detail` 永不过 IPC。** `PlanetRecord.detail` 是整份 `WorldOutput`（可达数百 KB），星图不需要它。任何「把 detail 序列化进 `PlanetRow`」的实现都是错的，`truncated_planets` 存在正是为了处理反向压力而不是悄悄截断行星行。
- **每次调用重新生成宇宙**，不缓存（缓存属后续切片）。因此本命令必须便宜：实测口径 = `universe_map` 在 64 系统 × 12 行星最大形状下 P95 < 50 ms（含生成与编码），由实现者测一次写进报告。
- 系统数量与行星数量由 `UniverseShape` 决定；本切片用默认形状（`DEFAULT_UNIVERSE_SYSTEMS=8`、`DEFAULT_PLANETS_PER_SYSTEM=4`），把形状做成请求参数属后续切片。
- `universe_seed = "0"` → `INVALID_ARGUMENT`（与 `ConfigError::ZeroSeed` 同义，但 API 层先拒）。
- 分页语义与投影三视图**一致**：`cursor` 只能来自上一页的 `next_cursor`；非法 `cursor`（非 `s<十进制>`、负数、前导零、越界）→ `INVALID_ARGUMENT`；`limit` 越界 → `INVALID_ARGUMENT`。
- DTO 里所有 u64（`world_seed`）用十进制字符串；`mean_temperature_milli_c` 是 `i64`，用**数字**（它是 Q20 raw，`i64` 在 2^53 内的世界温度值远小于该上限，仍要有一个测试钉住「不做有损转换」）。
- 体积：`limit` 上限下的最大页必须 < 256 KiB（与投影同一预算）；超了报 `PROJECTION_PAYLOAD_TOO_LARGE` 还是丢掉行星行由实现者选择，但**必须在报告里说明选了哪个并给出理由**，且 `truncated_planets` 必须诚实反映。

#### 4.3.3 星图页（Studio）

- 新页面「星图」，入口放在现有最小导航里（不引入路由库）。
- 五态同既有页面：loading / empty（无系统）/ ready / error / backpressure。
- 展示：种子输入框（十进制）、系统列表（每系统一行：恒星名 + 光谱型 + 行星条带）、行星条带按 `kind` 上色、`lod` 用不同描边、`has_life=true` 有明确标记、`truncated_planets > 0` 时显示提示。
- 「加载更多」走 `next_cursor`；**不得**一次请求超过 `limit` 上限。
- 只读页面：不提供「跳到这个星球」按钮（那需要世界物化，属后续切片）。
- 临时豁免：本切片允许在 `apps/studio/src/universe/types.ts` 手写 DTO 副本（与 AI 面板同样的处理），但**必须**有一个逐字段锁定的测试（字段名与类型全部列出），收口条件是我把 DTO 加进 `contracts-gen` 的 `exported_types` 并 `just generate`。

## 5. 验收命令

```powershell
$env:CARGO_TARGET_DIR='D:\WorldCreation\.tmp\target-u1'
cargo test -p world-gen --all-targets          # 必须 0 失败，且新增测试不少于 10 个
cargo clippy -p world-gen --all-targets --all-features -- -D warnings   # 0
cargo fmt -p world-gen -- --check                                       # 0
cargo doc -p world-gen --no-deps                                        # 0 警告
```

变异必须做（私有 target 目录，`D:\WorldCreation\.tmp\u1-mut`），并把每条失败的原始输出贴进报告：

1. 关掉「同种子派生 world_seed」的前缀规则 → 同种子的两次生成必须不同（测试要红）。
2. 允许 `PlanetLod::Aggregate` 带 `detail` → LOD 断言必须红。
3. 交换两个行星的 `orbit_index` → 顺序无关性测试必须红。

## 6. 报告要求

- 逐条列出：新增文件/行数、每个测试的名字、四条门禁的退出码、三条变异的原始失败文本、恢复后 SHA-256 相等的证明。
- 明确写出「本切片没有交付什么」（星图 UI、`universe_map` 视图、缓存、跨尺度账本）。