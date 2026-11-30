//! 星图读取通道（`jobs/JOB-0006-universe-and-star-map/contract.md` §4.3）。
//!
//! [`universe_map`] 返回 §4.3 星图的一页：[`world_gen::Universe`] 的各星系及其恒星，
//! 外加每颗行星的一行粗粒度记录。它是一份*读取*投影：它组合生成器，从不修改世界，
//! 也从不开启会话（那是 [`crate::projection`] 的职责）。
//!
//! # 不得越过此边界的内容
//!
//! `PlanetRecord::detail` 是完整的 `WorldOutput` —— 七层，单颗行星就有数百 KB。
//! §4.3 明确要求地图只携带地图、而非世界，因此 [`PlanetRow`] 只复制摘要字段，
//! 别的一概不取；[`UniverseTotals`] 回答"有多少颗行星"时不列出任何一字节内容。
//! `tests/universe_map.rs` 同时钉住字段集合与编码后的大小。
//!
//! # 每次重新生成，绝不缓存
//!
//! §4.3 要求每次调用都重新生成宇宙，因为目前还不存在宇宙存储（那是后续切片）。
//! 默认形态（8 星系 × 4 行星）配合默认原型，使单次调用留在 §4.3 预算内（"64 × 12
//! 时 P95 < 50 ms，含生成与编码"）；该形态刻意*不*作为请求字段，这样调用方无法请求
//! 比契约实测更慢的宇宙。
//!
//! # 契约映射
//!
//! | §4.3 规则 | 由谁强制 |
//! | --- | --- |
//! | `universe_seed` 为十进制 `u64`，且永不为 `"0"` | [`parse_universe_seed`] |
//! | `limit` 默认为 [`DEFAULT_LIMIT`]；`0` 与 `> `[`MAX_LIMIT`] 均为 `INVALID_ARGUMENT` | [`effective_limit`] |
//! | `cursor` 为上一页铸造的 `s<system_index>` | [`parse_cursor_index`]、[`check_cursor_range`] |
//! | 仅当存在后续星系时才给出 `next_cursor` | [`build_page`] |
//! | `detail` 永不跨越 IPC | [`planet_row`] |
//! | `mean_temperature_milli_c` 为 Q20 原始值，永不为浮点 | [`planet_row`] |
//! | 超过 256 KiB 预算的页报错，而非丢弃行 | [`enforce_payload_budget`] |
//! | `truncated_planets` 保持诚实 | [`build_page`]（恒为 `0`：不丢弃任何内容） |

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::error::{ApiError, ErrorCode};
use crate::projection::MAX_PAGE_BYTES;
use world_gen::{PlanetLod, PlanetRecord, StarSystem, Universe, UniverseSeed};

/// 默认页大小：§4.3 将其固定为 16 个星系。
pub const DEFAULT_LIMIT: u32 = 16;

/// §4.3 允许的最大页：64 个星系。更大的 `limit` 会被拒绝，绝不静默截断，
/// 因为静默截断的页看起来就像一页短小的末页。
pub const MAX_LIMIT: u32 = 64;

/// 供无关联 id 的调用方（测试及任何非宿主调用方）使用的关联 id。
pub const UNBOUND_CORRELATION_ID: &str = "universe_map";

/// 本模块在超预算错误中报告的视图名。
const VIEW: &str = "universe_map";

/// 本模块铸造的每个游标的前缀：`s<system_index>`。
const CURSOR_PREFIX: &str = "s";

/// 一个星图请求（§4.3.1）。
///
/// 该请求刻意不携带形态参数：§4.3 将生成形态固定为默认形态，因此客户端无法请求一个
/// 比契约实测预算更昂贵的宇宙。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct UniverseMapRequest {
    /// 宇宙种子，以十进制 `u64` 字符串表示。
    ///
    /// 是文本而非数字：超过 2^53 的 JSON 数字为双精度浮点，会舍入 `u64` 种子。
    /// `"0"` 会被拒绝 —— 生成器在种子 0 处没有宇宙。
    pub universe_seed: String,
    /// 上一页的 `next_cursor`，首页则为 `None`。
    #[serde(default)]
    pub cursor: Option<String>,
    /// 每页请求的星系数量；`None` 表示 [`DEFAULT_LIMIT`]。
    #[serde(default)]
    pub limit: Option<u32>,
}

/// 星图的一页（§4.3.1）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct UniverseMapPage {
    /// 种子，以规范十进制回显，客户端无需再做规范化。
    pub universe_seed: String,
    /// 生成本图所用焦点世界的生成器版本。
    pub generator_version: u32,
    /// 焦点世界的内容数据集版本。
    pub dataset_version: u32,
    /// **整个**宇宙的计数，而非本页。
    pub totals: UniverseTotals,
    /// 本页的星系，`system_index` 升序且连续。
    pub systems: Vec<StarSystemRow>,
    /// 下一页的游标。当本页到达最后一个星系时为 `None` —— 包括本页恰好装满的情况。
    pub next_cursor: Option<String>,
    /// 为适配载荷预算而被丢弃的行星数。
    ///
    /// 本切片中恒为 `0`：超预算的页会以 `PROJECTION_PAYLOAD_TOO_LARGE` 失败，而非丢行，
    /// 因此该计数从无内容可报。此字段之所以存在，是因为 §4.3 将其冻结。
    pub truncated_planets: u32,
}

/// 全宇宙计数（§4.3.1）：地图的"这有多大"一行。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct UniverseTotals {
    /// 恒星系数量。
    pub systems: u32,
    /// 所有星系的行星总数。
    pub planets: u32,
    /// 拥有完整 `WorldOutput` 的行星数。
    pub full: u32,
    /// 以降低 LOD 生成的行星数。
    pub reduced: u32,
    /// 以聚合 LOD 生成的行星数。
    pub aggregate: u32,
}

/// 地图中的一个恒星系（§4.3.1）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct StarSystemRow {
    /// 在宇宙中的位置；等于生成器 systems 中的索引。
    pub system_index: u32,
    /// 该星系的世界种子，以十进制字符串表示，供后续"打开这个世界"使用。
    pub world_seed: String,
    /// 该恒星。
    pub star: StarRow,
    /// 轨道顺序排列的行星，`orbit_index` 升序。
    pub planets: Vec<PlanetRow>,
}

/// 地图中的一颗恒星（§4.3.1）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct StarRow {
    /// 显示名称。
    pub name: String,
    /// 光谱型，以其单字母符号表示（`"O"`..`"M"`）。
    pub spectral_class: String,
    /// 光度，单位为太阳的千分之一（`1000` = 太阳）。
    pub luminosity_milli: u32,
    /// 年龄，单位为十亿年的千分之一。
    pub age_gyr_milli: u32,
}

/// 地图中的一颗行星（§4.3.1）。
///
/// 只是摘要，绝非世界：此处没有 `detail`，也绝不允许有（见模块文档）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PlanetRow {
    /// 稳定标识，26 个大写 base32 字符（§5.3.1）。
    pub planet_id: String,
    /// 显示名称。
    pub name: String,
    /// 在其星系内基于 0 的轨道位置。
    pub orbit_index: u8,
    /// `"full" | "reduced" | "aggregate"`.
    pub lod: String,
    /// `"rocky" | "gas_giant" | "ice" | "ocean" | "barren"`.
    pub kind: String,
    /// 平均地表温度，以所存储的 Q20 定点原始值表示。
    ///
    /// 既非摄氏度也非浮点：线缆名称由 §4.3 冻结，单位为生成器的 `Fixed` 原始整数，
    /// 转换成 `f64` 会舍入所存储的值。
    pub mean_temperature_milli_c: i64,
    /// 质量，单位为地球质量的千分之一。
    pub mass_earth_milli: u32,
    /// 行星是否有生物圈。在聚合 LOD 下恒为 `false`，生成器尚未探查到那一层。
    pub has_life: bool,
}

/// §4.3.1 星图的一页。
///
/// # 错误
///
/// - 当种子不是规范的十进制 `u64` 或为 `"0"`、`limit` 为 `0` 或达到/超过 [`MAX_LIMIT`]、
///   或游标不是本模块铸造（形态错误、前导零、`s0`，或指向最后一个星系之后）时，返回
///   `INVALID_ARGUMENT`。
/// - 若生成器无法构建宇宙，或焦点世界缺失（属生成器不变量，而非输入错误），返回
///   `INTERNAL`。
/// - 若编码后的页超过 [`MAX_PAGE_BYTES`]，返回 `PROJECTION_PAYLOAD_TOO_LARGE`；
///   调用方应请求更少的星系。
pub fn universe_map(request: &UniverseMapRequest) -> Result<UniverseMapPage, ApiError> {
    universe_map_with_correlation_id(request, UNBOUND_CORRELATION_ID)
}

/// 带宿主关联 id 的 [`universe_map`]。
///
/// 校验顺序固定，使一个含多处缺陷的请求总是报告同一个：先种子，再 `limit`，再游标的
/// 语法，然后（宇宙已存在且其大小已知后）游标的范围，最后是载荷预算。只报告第一个失败。
pub fn universe_map_with_correlation_id(
    request: &UniverseMapRequest,
    correlation_id: &str,
) -> Result<UniverseMapPage, ApiError> {
    let seed = parse_universe_seed(&request.universe_seed, correlation_id)?;
    let limit = effective_limit(request.limit, correlation_id)?;

    // 先语法后生成：畸形的游标无需做功即可判定。
    let cursor_text = request.cursor.as_deref();
    let cursor_index = match cursor_text {
        Some(text) => Some(parse_cursor_index(text, correlation_id)?),
        None => None,
    };

    let universe = Universe::generate_defaults(seed).map_err(|error| {
        ApiError::internal(
            format!(
                "the generator could not build universe seed {}: {error}",
                seed.get()
            ),
            correlation_id,
        )
    })?;

    let total_systems = saturating_u32(universe.system_count());
    let start = match (cursor_index, cursor_text) {
        (Some(index), Some(text)) => {
            check_cursor_range(index, total_systems, text, correlation_id)?
        }
        _ => 0,
    };

    let (generator_version, dataset_version) = versions_of(&universe, correlation_id)?;
    let page = build_page(&universe, start, limit, generator_version, dataset_version);

    enforce_payload_budget(page, limit, correlation_id)
}

// ---------------------------------------------------------------------------
// 请求校验
// ---------------------------------------------------------------------------

/// 解析 `universe_seed`（§4.3：十进制 `u64`，永不为 `"0"`）。
///
/// 接受的形式是规范形式 —— 仅十进制数字、无符号、无空白、无前导零 —— 与
/// [`crate::projection`] 对线缆上每个 `u64` 施加的纪律相同，因此一个种子只有唯一的
/// 文本形式。`"0"` 由 [`UniverseSeed::new`] 拒绝，那是生成器自身的规则。
fn parse_universe_seed(text: &str, correlation_id: &str) -> Result<UniverseSeed, ApiError> {
    let Some(raw) = parse_canonical_u64(text) else {
        return Err(ApiError::invalid_argument(
            format!(
                "universe_seed must be a canonical decimal u64 (digits only, no sign, no \
                 whitespace, no leading zeros), got \"{}\"",
                brief(text)
            ),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "field": "universe_seed",
            "value": brief(text),
        })));
    };

    UniverseSeed::new(raw).map_err(|_| {
        ApiError::invalid_argument(
            format!(
                "universe_seed must be at least 1: seed \"{}\" has no universe",
                brief(text)
            ),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "field": "universe_seed",
            "value": brief(text),
            "minimum": 1,
        }))
    })
}

/// 将 `limit` 解析为本次调用使用的页大小（§4.3：默认 16，最大 64）。
fn effective_limit(requested: Option<u32>, correlation_id: &str) -> Result<u32, ApiError> {
    let limit = requested.unwrap_or(DEFAULT_LIMIT);
    if limit == 0 {
        return Err(
            ApiError::invalid_argument("limit must be at least 1, got 0", correlation_id)
                .with_details(serde_json::json!({
                    "field": "limit",
                    "value": 0,
                    "minimum": 1,
                })),
        );
    }
    if limit > MAX_LIMIT {
        return Err(ApiError::invalid_argument(
            format!("limit {limit} exceeds the maximum page size {MAX_LIMIT}"),
            correlation_id,
        )
        .with_details(serde_json::json!({
            "field": "limit",
            "value": limit,
            "maximum": MAX_LIMIT,
        })));
    }
    Ok(limit)
}

/// 解析游标的语法：`s<规范十进制系统索引>`。
///
/// 范围单独检查（[`check_cursor_range`]），因为它需要宇宙。
fn parse_cursor_index(text: &str, correlation_id: &str) -> Result<u32, ApiError> {
    let Some(digits) = text.strip_prefix(CURSOR_PREFIX) else {
        return Err(bad_cursor(
            text,
            "does not start with 's' (a cursor is 's<system_index>' from the previous next_cursor)",
            correlation_id,
        ));
    };
    let Some(index) = parse_canonical_u32(digits) else {
        return Err(bad_cursor(
            text,
            "does not contain a canonical decimal system index (no sign, no leading zeros)",
            correlation_id,
        ));
    };
    Ok(index)
}

/// 检查已解析的游标命名的是上一页本可停下的某个星系。
///
/// `0` 与 `>= total` 一样被拒绝：本模块铸造的任何 `next_cursor` 都不可能是 `s0`
/// （第一页无需游标），接受它会重放第一页，而这正是分页纪律所禁止的重复。
fn check_cursor_range(
    index: u32,
    total_systems: u32,
    text: &str,
    correlation_id: &str,
) -> Result<u32, ApiError> {
    let last_resume = total_systems.saturating_sub(1);
    if index == 0 || index > last_resume {
        return Err(bad_cursor(
            text,
            &format!(
                "points at system {index}, outside the resume range 1..={last_resume} of this \
                 universe's {total_systems} systems"
            ),
            correlation_id,
        ));
    }
    Ok(index)
}

fn bad_cursor(text: &str, why: &str, correlation_id: &str) -> ApiError {
    ApiError::invalid_argument(format!("cursor \"{}\" {why}", brief(text)), correlation_id)
        .with_details(serde_json::json!({
            "field": "cursor",
            "value": brief(text),
            "why": why,
        }))
}

// ---------------------------------------------------------------------------
// 页面组装
// ---------------------------------------------------------------------------

/// 从已生成的宇宙构建一页。
fn build_page(
    universe: &Universe,
    start: u32,
    limit: u32,
    generator_version: u32,
    dataset_version: u32,
) -> UniverseMapPage {
    let total_systems = saturating_u32(universe.system_count());
    let start_index = start as usize;
    let end_index = start_index
        .saturating_add(limit as usize)
        .min(universe.systems.len());

    let systems: Vec<StarSystemRow> = universe.systems[start_index..end_index]
        .iter()
        .map(system_row)
        .collect();

    // 只有存在后续星系时才给出游标：恰好结束于最后一个星系的页就是最后一页，为它
    // 发送游标只会交给客户端一个必须取回又丢弃的页。
    let next_cursor =
        (end_index < universe.systems.len()).then(|| encode_cursor(saturating_u32(end_index)));

    UniverseMapPage {
        universe_seed: universe.seed.get().to_string(),
        generator_version,
        dataset_version,
        totals: totals(universe, total_systems),
        systems,
        next_cursor,
        truncated_planets: 0,
    }
}

/// 供 [`UniverseMapPage::totals`] 使用的全宇宙计数。
fn totals(universe: &Universe, systems: u32) -> UniverseTotals {
    let mut full = 0u32;
    let mut reduced = 0u32;
    let mut aggregate = 0u32;

    for planet in universe.systems.iter().flat_map(|system| &system.planets) {
        match planet.lod {
            PlanetLod::Full => full += 1,
            PlanetLod::Reduced => reduced += 1,
            PlanetLod::Aggregate => aggregate += 1,
        }
    }

    UniverseTotals {
        systems,
        planets: full.saturating_add(reduced).saturating_add(aggregate),
        full,
        reduced,
        aggregate,
    }
}

fn system_row(system: &StarSystem) -> StarSystemRow {
    StarSystemRow {
        system_index: system.index,
        world_seed: system.world_seed.get().to_string(),
        star: StarRow {
            name: system.star.name.clone(),
            spectral_class: system.star.spectral_class.as_str().to_string(),
            luminosity_milli: system.star.luminosity_milli,
            age_gyr_milli: system.star.age_gyr_milli,
        },
        planets: system.planets.iter().map(planet_row).collect(),
    }
}

/// 复制一颗行星的摘要字段；[`PlanetRecord::detail`] 从不读取。
fn planet_row(planet: &PlanetRecord) -> PlanetRow {
    PlanetRow {
        planet_id: planet.id.to_string(),
        name: planet.name.clone(),
        orbit_index: planet.orbit_index,
        lod: planet.lod.as_str().to_string(),
        kind: planet.kind.as_str().to_string(),
        // Q20 原始值，逐位保留。`f64` 摄氏度读数会将其舍入，而 §4.3 要求的是存储中的
        // 值，不是显示近似值。
        mean_temperature_milli_c: planet.mean_temperature_c.raw(),
        mass_earth_milli: planet.mass_earth_milli,
        has_life: planet.has_life,
    }
}

/// 从宇宙中唯一的焦点世界读取两个版本字段。
///
/// §4.3 将 `generator_version`/`dataset_version` 放在页里而不放在请求里，因此诚实的来源
/// 就是刚刚生成的输出：它说明实际是什么生成了这张地图。没有焦点世界意味着生成器破坏了
/// 其"恰好一个完整行星"的不变量，这属于 `INTERNAL` 失败，而非输入错误。
fn versions_of(universe: &Universe, correlation_id: &str) -> Result<(u32, u32), ApiError> {
    let detail = universe
        .focus_planet()
        .and_then(|planet| planet.detail())
        .ok_or_else(|| {
            ApiError::internal(
                "the generated universe has no focused world, so generator_version and \
                 dataset_version cannot be reported",
                correlation_id,
            )
        })?;

    Ok((detail.generator_version.get(), detail.dataset_version.get()))
}

// ---------------------------------------------------------------------------
// 预算
// ---------------------------------------------------------------------------

/// 拒绝编码后超过 [`MAX_PAGE_BYTES`] 的页。
///
/// §4.3 允许实现要么报告、要么丢弃行星行。本实现选择报告，原因有二：丢弃行会让地图
/// 悄然变得不完整（这是地图唯一不能犯的错），而且 [`crate::projection`] 对超大的页
/// 也已采用同样方式应答，因此客户端只有一条恢复路径 —— 请求更少的行。这一选择正是
/// [`UniverseMapPage::truncated_planets`] 恒为 `0` 的原因。
fn enforce_payload_budget(
    page: UniverseMapPage,
    limit: u32,
    correlation_id: &str,
) -> Result<UniverseMapPage, ApiError> {
    let encoded = serde_json::to_vec(&page).map_err(|error| {
        ApiError::internal(
            format!("the universe map page could not be encoded: {error}"),
            correlation_id,
        )
    })?;
    let actual_bytes = encoded.len();

    if actual_bytes <= MAX_PAGE_BYTES {
        return Ok(page);
    }

    let systems_in_page = saturating_u32(page.systems.len());
    let suggested_limit = (limit / 2).max(1);

    Err(ApiError::new(
        ErrorCode::ProjectionPayloadTooLarge,
        format!(
            "the {VIEW} page with limit {limit} encodes to {actual_bytes} bytes, over the \
                 {MAX_PAGE_BYTES} byte budget; ask for fewer systems (for example limit \
                 {suggested_limit}) instead of truncating planets"
        ),
        correlation_id,
    )
    .with_details(serde_json::json!({
        "view": VIEW,
        "limit": limit,
        "max_bytes": MAX_PAGE_BYTES,
        "actual_bytes": actual_bytes,
        "systems_in_page": systems_in_page,
        "suggested_limit": suggested_limit,
    })))
}

// ---------------------------------------------------------------------------
// 小的共用规则
// ---------------------------------------------------------------------------

fn encode_cursor(system_index: u32) -> String {
    format!("{CURSOR_PREFIX}{system_index}")
}

/// 解析一个 `u64`，其唯一接受的文本形式为 `value.to_string()`。
///
/// 这一比较即可拒绝符号、前后空白与前导零，因此 `"01"` 与 `"1"` 永不会为同一页命名
/// 两个不同的游标。
fn parse_canonical_u64(text: &str) -> Option<u64> {
    let value = text.parse::<u64>().ok()?;
    (value.to_string() == text).then_some(value)
}

fn parse_canonical_u32(text: &str) -> Option<u32> {
    let value = text.parse::<u32>().ok()?;
    (value.to_string() == text).then_some(value)
}

/// 在调用方可控的文本进入错误消息或 `details` 之前将其缩短。
///
/// 游标或种子从某种意义上说是攻击者可控的，因为它直接来自 webview；
/// 把数 KB 的内容回显到一行日志里对谁都没有帮助。
fn brief(text: &str) -> String {
    const MAX: usize = 64;
    if text.len() <= MAX {
        return text.to_string();
    }
    let mut end = MAX;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &text[..end])
}

fn saturating_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests;
