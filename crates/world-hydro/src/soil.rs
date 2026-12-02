//! 土壤质地与侵蚀（R48；设计格 `S6-E4` / `S7-E4`）。
//!
//! # 这一段做什么
//!
//! 两件事，都是**纯函数**：
//!
//! 1. **土壤质地**：15 个气候码（`world_sim::state::CLIMATE_CODE_MAX` 上那张从热带雨林到冰盖
//!    的冻结表）各对应一套质地、年降水参照、USLE 可蚀性 `K` 与未侵蚀地力。土壤不是状态，
//!    它是气候的确定函数——同一个气候码在任何世界、任何 tick 都得到同一份剖面。
//! 2. **侵蚀率**：USLE 的简化形式 `A = R · K · LS · C · P`，全部定点整数。降雨侵蚀力 `R`
//!    用分段线性插值逼近 `0.0489 · P^1.61`，因为领域代码不许调 libm 的 `pow`。
//!
//! # 为什么不是 D3
//!
//! 表值是**生物群区的量级参照**（Whittaker 生物群区图的年降水、FAO 的质地与 K 值范围），
//! 不是这个世界的实测。R48 的固定 `LS = 0.3` 仍作为兼容路径保留；R77 起，
//! `farming_system` 与 `worldctl info.soil` 用 R76 派生的 `Region` 坡度计算
//! `LS = (100/22.13)^0.5 · (65.41 sin²θ + 4.56 sinθ + 0.065)`，所以陡坡比平地
//! 保留更少地力。坡长 100 m、指数 0.5 是模型假设，不是地块实测。
//!
//! R78 起再加一层**表土厚度**：每个区域的耕地表土按世界年扣掉 `A / 13`
//! （1 mm 表土 = 13 t/ha，容重 1.3 t/m³），低于 200 mm 后按 200→50 mm 线性折产。
//! 厚度是可持久化状态，但初始 300 mm 与折产阈值同样是模型假设，不是田间实测；
//! 细见 `crates/world-hydro/CALIBRATION.md` §3.9 与 `crates/world-sim/CALIBRATION.md` §3.10。
//!
//! # 单位
//!
//! * 年降水：毫米/年；
//! * 可蚀性 `K`：USLE 的 `t·ha·h/(ha·MJ·mm)`，本模块用 `×1e4` 的整数（0.45 → 4,500）；
//! * 侵蚀率：`t/(ha·yr)`，本模块用 `×100` 的整数（89.26 → 8,926）；
//! * 肥力与覆盖度：基点（10,000 = 1.0）。

/// 简化的 USDA 质地五类。
///
/// 取五类而不是十二类，是因为这个引擎只需要「保水、保肥、可蚀」这三件事的差别：
/// 砂土下渗快、保肥差；粉砂壤土最肥也最容易被面蚀带走；黏土保肥但下渗慢。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SoilTexture {
    /// 砂土：粗颗粒、下渗快、可蚀性低、保肥差。
    Sand = 0,
    /// 壤质砂土：干旱与半干旱的过渡质地。
    LoamySand = 1,
    /// 粉砂壤土：温带最肥沃、也最容易被面蚀带走。
    SiltLoam = 2,
    /// 黏壤土：地中海与季风区的重质地。
    ClayLoam = 3,
    /// 黏土：湿热区强风化、淋溶后的重黏。
    Clay = 4,
}

impl SoilTexture {
    /// 全部五类，按 [`Self::code`] 顺序。
    pub const ALL: [Self; 5] = [
        Self::Sand,
        Self::LoamySand,
        Self::SiltLoam,
        Self::ClayLoam,
        Self::Clay,
    ];

    /// 稳定编码。
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// 稳定代码名（与文档、报表同一套写法）。
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Sand => "sand",
            Self::LoamySand => "loamy_sand",
            Self::SiltLoam => "silt_loam",
            Self::ClayLoam => "clay_loam",
            Self::Clay => "clay",
        }
    }
}

/// 一个气候档的土壤剖面。
///
/// # 这是参照值，不是实测
///
/// `annual_precip_mm` 是该生物群区的年降水**量级**，`erodibility_k_x1e4` 是 FAO 质地分类的
/// `K` 值范围中点。它们的作用是让「雨林与荒漠的土不一样」这件事在引擎里有据可依，
/// 不是声称这个世界的某个格点测到了 2,400 mm。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SoilProfile {
    /// 质地。
    pub texture: SoilTexture,
    /// 该气候的年均降水参照，毫米。
    pub annual_precip_mm: i64,
    /// USLE 可蚀性 `K × 1e4`。
    pub erodibility_k_x1e4: i64,
    /// 未侵蚀时的地力，基点（10,000 = 1.0）。
    pub fertility_bp: i32,
}

/// 15 档气候码的土壤剖面，下标即 `climate_code`。
///
/// 顺序与 `world_sim::economy::CLIMATE_YIELD_BP` 完全一致：从热带雨林（0）到冰盖（13），
/// 最后是高原（14）。两个表分开写而不是合成一张，是因为它们的来源不同：产量表是
/// JOB-0102 的作物参数，本表是生物群区的土壤参照。
pub const SOIL_BY_CLIMATE: [SoilProfile; 15] = [
    // 0 tropical_rainforest
    SoilProfile {
        texture: SoilTexture::Clay,
        annual_precip_mm: 2_400,
        erodibility_k_x1e4: 1_800,
        fertility_bp: 7_500,
    },
    // 1 tropical_monsoon
    SoilProfile {
        texture: SoilTexture::ClayLoam,
        annual_precip_mm: 1_800,
        erodibility_k_x1e4: 2_800,
        fertility_bp: 9_000,
    },
    // 2 tropical_savanna
    SoilProfile {
        texture: SoilTexture::LoamySand,
        annual_precip_mm: 1_000,
        erodibility_k_x1e4: 1_200,
        fertility_bp: 6_000,
    },
    // 3 desert_hot
    SoilProfile {
        texture: SoilTexture::Sand,
        annual_precip_mm: 150,
        erodibility_k_x1e4: 300,
        fertility_bp: 3_500,
    },
    // 4 desert_cold
    SoilProfile {
        texture: SoilTexture::LoamySand,
        annual_precip_mm: 120,
        erodibility_k_x1e4: 1_200,
        fertility_bp: 3_500,
    },
    // 5 steppe
    SoilProfile {
        texture: SoilTexture::SiltLoam,
        annual_precip_mm: 350,
        erodibility_k_x1e4: 4_500,
        fertility_bp: 8_000,
    },
    // 6 mediterranean
    SoilProfile {
        texture: SoilTexture::ClayLoam,
        annual_precip_mm: 650,
        erodibility_k_x1e4: 2_800,
        fertility_bp: 9_000,
    },
    // 7 humid_subtropical
    SoilProfile {
        texture: SoilTexture::Clay,
        annual_precip_mm: 1_400,
        erodibility_k_x1e4: 1_800,
        fertility_bp: 8_500,
    },
    // 8 oceanic
    SoilProfile {
        texture: SoilTexture::SiltLoam,
        annual_precip_mm: 900,
        erodibility_k_x1e4: 4_500,
        fertility_bp: 10_000,
    },
    // 9 continental_humid
    SoilProfile {
        texture: SoilTexture::SiltLoam,
        annual_precip_mm: 750,
        erodibility_k_x1e4: 4_500,
        fertility_bp: 9_500,
    },
    // 10 continental_dry
    SoilProfile {
        texture: SoilTexture::LoamySand,
        annual_precip_mm: 300,
        erodibility_k_x1e4: 1_200,
        fertility_bp: 5_000,
    },
    // 11 subarctic
    SoilProfile {
        texture: SoilTexture::LoamySand,
        annual_precip_mm: 400,
        erodibility_k_x1e4: 1_200,
        fertility_bp: 5_500,
    },
    // 12 tundra
    SoilProfile {
        texture: SoilTexture::Sand,
        annual_precip_mm: 250,
        erodibility_k_x1e4: 300,
        fertility_bp: 3_000,
    },
    // 13 ice_cap
    SoilProfile {
        texture: SoilTexture::Sand,
        annual_precip_mm: 100,
        erodibility_k_x1e4: 300,
        fertility_bp: 0,
    },
    // 14 highland
    SoilProfile {
        texture: SoilTexture::LoamySand,
        annual_precip_mm: 600,
        erodibility_k_x1e4: 1_200,
        fertility_bp: 5_500,
    },
];

/// 表外气候码的地力：比 15 档的中位数（6,000）保守一点。
///
/// 为什么不是 10,000（「不折减」）：内容层可以新增气候，而新增气候默认不该比已知最肥的地方
/// 还肥。与 `economy::UNKNOWN_CLIMATE_YIELD_BP` 同一个思路——未知不是错误，但也不该白拿好处。
pub const UNKNOWN_SOIL_BP: i32 = 7_000;

/// 耕地的地面保护度，基点：`C = 1 − 0.80 = 0.20`。
pub const ARABLE_COVER_BP: i32 = 8_000;

/// 林地的地面保护度，基点：`C = 1 − 0.995 = 0.005`。
pub const WOODLAND_COVER_BP: i32 = 9_950;

/// 旧版固定坡度坡长因子 `LS`，基点；R48 的缓坡基准，保留给旧诊断/测试。
///
/// R77 起世界里的耕地走 [`farming_soil_bp_with_slope`]；本常量不再代表“所有地都是缓坡”。
pub const SLOPE_LENGTH_BP: i32 = 3_000;

/// USLE 参考坡长，米：标准小区 22.13 m 的 100 m 田块近似。
///
/// 它只用于说明 [`slope_length_factor_bp`] 的 `L` 假设，不参与运行时计算。
pub const SLOPE_LENGTH_M: i32 = 100;

/// 坡度坡长因子的上限，基点（`30_000` = 3.0）。
///
/// 极端坡度输入不应把侵蚀率放大到无意义；R76 的 15 条参照剖面最大 379 bp，
/// 远低于这个上限。
pub const MAX_SLOPE_LENGTH_BP: i32 = 30_000;

/// `(L / 22.13)^0.5` 的整数近似：`L = 100 m` 时为 2.1257。
const LENGTH_FACTOR_BP: i64 = 21_257;

/// 初始耕地表土厚度，0.01 mm（`30_000` = 300.00 mm）。
///
/// 这是**根区可用表土**的建模口径，不是这个世界某个土壤剖面的实测深度。
/// R78 之前没有厚度状态；R78 用它做多年侵蚀的起点。
pub const INITIAL_TOPSOIL_MM_X100: i32 = 30_000;

/// 开始折产的厚度阈值，0.01 mm（`20_000` = 200.00 mm）。
///
/// 表土还厚时，侵蚀只通过 R48 的当年地力折减影响收成；低于这个阈值才额外
/// 按厚度线性折产。
pub const SHALLOW_TOPSOIL_MM_X100: i32 = 20_000;

/// 折产归零的厚度，0.01 mm（`5_000` = 50.00 mm）。
pub const MIN_TOPSOIL_MM_X100: i32 = 5_000;

/// 表土容重，`0.1 t/m³`（`13` = 1.3 t/m³）。
///
/// 用来把 USLE 的 `t/(ha·yr)` 换成厚度：1 mm 表土覆盖 1 ha、容重 1.3 t/m³
/// 时质量是 13 t，所以 `loss_mm_x100 = A_x100 / 13`。
pub const BULK_DENSITY_X10: i64 = 13;

/// 表土厚度的合法上界，0.01 mm；applier 用它挡住越界写入。
pub const MAX_TOPSOIL_MM_X100: i32 = INITIAL_TOPSOIL_MM_X100;

/// 降雨侵蚀力 `R` 的插值节点：`(年降水 mm, R)`。
///
/// 节点值由 `R = 0.0489 · P^1.61`（Renard & Freimund 简化式）在节点上算出后取整。
/// 用表插值而不是直接算幂，是因为领域代码禁止依赖平台 libm 的 `pow`。
const EROSIVITY_NODES: [(i64, i64); 8] = [
    (100, 81),
    (300, 475),
    (500, 1_077),
    (750, 2_078),
    (1_000, 3_306),
    (1_500, 6_310),
    (2_000, 10_073),
    (2_500, 14_100),
];

/// 按气候码取土壤剖面；表外返回 `None`。
#[must_use]
pub fn profile_for_climate(climate_code: u8) -> Option<SoilProfile> {
    SOIL_BY_CLIMATE.get(usize::from(climate_code)).copied()
}

/// 年降水对应的降雨侵蚀力 `R`，`MJ·mm/(ha·h·yr)`。
///
/// 表内分段线性插值，表外按端点段的斜率延长；非正降水返回 0。
#[must_use]
pub fn rain_erosivity(annual_precip_mm: i64) -> i64 {
    if annual_precip_mm <= 0 {
        return 0;
    }
    let first = EROSIVITY_NODES[0];
    if annual_precip_mm < first.0 {
        // 表下沿走「过原点的直线」而不是续第一段斜率：那一段斜率太陡，50 mm 会算成负数。
        return first.1 * annual_precip_mm / first.0;
    }
    let last = EROSIVITY_NODES[EROSIVITY_NODES.len() - 1];
    if annual_precip_mm >= last.0 {
        let previous = EROSIVITY_NODES[EROSIVITY_NODES.len() - 2];
        let slope_gain = last.1 - previous.1;
        let slope_span = last.0 - previous.0;
        return last.1 + slope_gain * (annual_precip_mm - last.0) / slope_span;
    }
    for pair in EROSIVITY_NODES.windows(2) {
        let (low_p, low_r) = pair[0];
        let (high_p, high_r) = pair[1];
        if annual_precip_mm >= low_p && annual_precip_mm < high_p {
            let span = high_p - low_p;
            return low_r + (high_r - low_r) * (annual_precip_mm - low_p) / span;
        }
    }
    // 走到这里说明节点表不是升序的，属于编码错误；返回最后一档而不是 panic。
    last.1
}

/// 由坡度求 USLE 坡度坡长因子 `LS`，基点（10,000 = 1.0）。
///
/// `slope_bp` 是 `tanθ` 的基点表示。坡度先夹到 `0 … 10_000`（0…100%），
/// 再用整数 `isqrt` 求 `sinθ = s / sqrt(1 + s²)`：根号内先乘 `1e6` 以保留
/// 分母精度，`sinθ` 用 `1e9` 定点，不依赖平台 libm。
/// `L = 100 m`、`m = 0.5`，结果夹到 `0 … MAX_SLOPE_LENGTH_BP`。
///
/// 这是 R77 的桥：R76 给出 `Region` 的坡度，R48 的 USLE 需要 `LS`。
#[must_use]
pub fn slope_length_factor_bp(slope_bp: i32) -> i32 {
    let slope = i64::from(slope_bp.clamp(0, 10_000));
    let squared = slope.saturating_mul(slope);
    // sqrt(1 + s²) 放大 1e3 倍：sqrt((1e8 + slope²) × 1e6)。
    let denominator = (100_000_000_i64 + squared)
        .saturating_mul(1_000_000)
        .isqrt();
    let sin_bp = if denominator == 0 {
        0
    } else {
        slope.saturating_mul(1_000_000_000_000) / denominator
    };
    let sin = i128::from(sin_bp);
    // S = 65.41 sin²θ + 4.56 sinθ + 0.065，先算到 1e9。
    let steepness_x1e9 =
        6_541_i128 * sin * sin / 100_000_000_000 + 456_i128 * sin / 100 + 65_000_000;
    let factor = i128::from(LENGTH_FACTOR_BP) * steepness_x1e9 / 1_000_000_000;
    i32::try_from(factor)
        .unwrap_or(i32::MAX)
        .clamp(0, MAX_SLOPE_LENGTH_BP)
}

/// 按五个 USLE 因子直接计算年侵蚀率，`t/(ha·yr) × 100`。
///
/// 这是 R82 敏感度工具与 R48–R81 运行时共用的唯一公式：
///
/// ```text
/// A = R × (K/1e4) × (LS/1e4) × (C/1e4) × (P/1e4)
/// ```
///
/// `erosivity` 是 `R` 的原始单位，`k_x1e4` / `ls_bp` / `uncovered_bp` / `practice_bp`
/// 都是放大 10,000 倍的定点。`uncovered_bp` 是 `C`（未覆盖率），不是覆盖度；
/// 先夹到 `0…10_000`。负输入按 0 处理，结果不会为负。
#[must_use]
pub fn annual_loss_from_factors(
    erosivity: i64,
    k_x1e4: i64,
    ls_bp: i64,
    uncovered_bp: i32,
    practice_bp: i32,
) -> i64 {
    let erosivity = erosivity.max(0);
    let k = k_x1e4.max(0);
    let ls = ls_bp.max(0);
    let uncovered = i64::from(uncovered_bp.clamp(0, 10_000));
    let practice = i64::from(practice_bp.clamp(0, 10_000));
    // R × (K/1e4) × (LS/1e4) × (C/1e4) × (P/1e4) 以 t/ha 计；再 ×100 换成 0.01 t/ha。
    let product = erosivity
        .saturating_mul(k)
        .saturating_mul(ls)
        .saturating_mul(uncovered);
    let scaled = i128::from(product) * i128::from(practice);
    i64::try_from(scaled / 100_000_000_000_000).unwrap_or(i64::MAX)
}

/// 按给定 `LS` 与水土保持因子计算年侵蚀率，`t/(ha·yr) × 100`；内部共用。
fn annual_loss_with_ls(profile: SoilProfile, cover_bp: i32, ls_bp: i64, practice_bp: i32) -> i64 {
    let uncovered_bp = 10_000 - cover_bp.clamp(0, 10_000);
    annual_loss_from_factors(
        rain_erosivity(profile.annual_precip_mm),
        profile.erodibility_k_x1e4,
        ls_bp,
        uncovered_bp,
        practice_bp,
    )
}

/// 水土保持因子 `P_bp`，由地块改良度换算（R79 的 `Generic` 兼容路径）。
///
/// `P = 1 − improved/2`：0 → 10,000（P=1），5,000 → 7,500（P=0.75），
/// 10,000 → 5,000（P=0.50）。0.50 是模型假设，不是田间试验；越界改良度
/// 夹到 `0…10_000`，所以 `P` 不会低于 0.5，也不会高于 1。
#[must_use]
pub fn support_practice_factor_bp(improved_bp: i32) -> i32 {
    10_000 - improved_bp.clamp(0, 10_000) / 2
}

/// `PracticeBook` 里 `generic` 的代码：R79 旧行为。
pub const PRACTICE_GENERIC_CODE: u8 = 0;

/// `PracticeBook` 里 `contour` 的代码：等高耕作（R81）。
pub const PRACTICE_CONTOUR_CODE: u8 = 1;

/// 目前认识的最高措施代码。
pub const MAX_PRACTICE_CODE: u8 = PRACTICE_CONTOUR_CODE;

/// 等高耕作满改良度的 `P_bp`，按 USDA AH-537（1978）表 13 的坡度分档。
///
/// 表 13 只给 1–25% 的等高耕作值：1–2% 0.60、3–8% 0.50、9–12% 0.60、
/// 13–16% 0.70、17–20% 0.80、21–25% 0.90。按整数百分点分档：1.00–2.99%
/// 读作 1–2%，3.00–8.99% 读作 3–8%，以此类推；`<1%` 与 `>25%` 没有表值，
/// 返回 10,000（不做），**不外推**；调用方
/// [`support_practice_factor_bp_with_practice`] 在这两个区间回退到 `generic`。
/// 默认世界多数坡度低于 1%，因此等高耕作在默认世界不会产生表值效果；这是
/// 数据定义域问题，不是“措施无效”。
#[must_use]
pub fn contour_p_bp(slope_bp: i32) -> i32 {
    match slope_bp.max(0) {
        100..=299 => 6_000,
        300..=899 => 5_000,
        900..=1_299 => 6_000,
        1_300..=1_699 => 7_000,
        1_700..=2_099 => 8_000,
        2_100..=2_599 => 9_000,
        _ => 10_000,
    }
}

/// 水土保持因子，带措施类型（R81）。
///
/// `generic`（0）保持 R79 的 [`support_practice_factor_bp`] 逐位不变；
/// `contour`（1）在表 13 的定义域（1–25%）内从 `P=1` 线性插值到
/// [`contour_p_bp`] 的满改良值：
///
/// `P = 10_000 − (10_000 − base_bp) × improved_bp / 10_000`
///
/// 定义域外（`<1%` 或 `>25%`）**回退到 `generic`**，而不是把 `contour` 当成
/// `P=1`：等高耕作在平地/陡坡上没有可用的表值，不能因此把玩家已经投入的改良度
/// 判成无效；回退是“这项措施不适用”，不是“没有改良”。
///
/// 未知代码按 `generic` 处理（命令与 applier 会先拒绝未知代码；这里只保证
/// 数学函数不会因坏输入产生负数或越界）。
#[must_use]
pub fn support_practice_factor_bp_with_practice(
    improved_bp: i32,
    practice_code: u8,
    slope_bp: i32,
) -> i32 {
    let improved = improved_bp.clamp(0, 10_000);
    if practice_code != PRACTICE_CONTOUR_CODE {
        return support_practice_factor_bp(improved);
    }
    let base = contour_p_bp(slope_bp);
    if base == 10_000 {
        // 表外：等高耕作没有定义，保留 R79 的通用改良模型。
        return support_practice_factor_bp(improved);
    }
    let reduction = i64::from(10_000 - base) * i64::from(improved) / 10_000;
    i32::try_from(i64::from(10_000) - reduction).unwrap_or(0)
}

/// 年侵蚀率，`t/(ha·yr) × 100`。
///
/// `A = R · K · LS · C · P`，其中 `P = 1`（没有水土保持措施）、`LS` 取
/// [`SLOPE_LENGTH_BP`]。`cover_bp` 是地面保护度（10,000 = 完全覆盖），
/// 被夹到 `0 … 10,000`，所以任何越界输入都不会让侵蚀率变负。
///
/// 这是 R48 的固定 `LS` 兼容路径；世界里的耕地用
/// [`annual_loss_t_per_ha_x100_with_slope`]。
#[must_use]
pub fn annual_loss_t_per_ha_x100(profile: SoilProfile, cover_bp: i32) -> i64 {
    annual_loss_with_ls(profile, cover_bp, i64::from(SLOPE_LENGTH_BP), 10_000)
}

/// 年侵蚀率，带 R76 派生的坡度，`t/(ha·yr) × 100`。
///
/// 与 [`annual_loss_t_per_ha_x100`] 同一公式，只把固定 `LS` 换成
/// [`slope_length_factor_bp`]。`slope_bp` 缺失/非正按 0 处理。
#[must_use]
pub fn annual_loss_t_per_ha_x100_with_slope(
    profile: SoilProfile,
    cover_bp: i32,
    slope_bp: i32,
) -> i64 {
    annual_loss_with_ls(
        profile,
        cover_bp,
        i64::from(slope_length_factor_bp(slope_bp)),
        10_000,
    )
}

/// 年侵蚀率，带坡度与水土保持因子，`t/(ha·yr) × 100`。
///
/// `practice_bp` 是 USLE 的 `P` 因子（10,000 = 1.0，5,000 = 0.5），
/// 由 [`support_practice_factor_bp`] 从地块改良度换算。夹到 `0…10,000`，
/// 所以越界输入不会得到负侵蚀或“反侵蚀”。
#[must_use]
pub fn annual_loss_t_per_ha_x100_with_slope_and_practice(
    profile: SoilProfile,
    cover_bp: i32,
    slope_bp: i32,
    practice_bp: i32,
) -> i64 {
    annual_loss_with_ls(
        profile,
        cover_bp,
        i64::from(slope_length_factor_bp(slope_bp)),
        practice_bp,
    )
}

/// 由年侵蚀量算侵蚀后的有效地力，基点。
///
/// `penalty_bp = min(4,000, loss_x100 / 5)`：每 `1 t/(ha·yr)` 折 0.2%，封顶 40%。
/// 这是 R48/R77 的折减逻辑，R82 把它抽成可复用纯函数；旧包装逐位不变。
/// `loss_x100` 是 `0.01 t/(ha·yr)`，负值按 0 处理。
#[must_use]
pub fn fertility_after_loss_bp(profile: SoilProfile, loss_x100: i64) -> i32 {
    let loss = loss_x100.max(0);
    let penalty = i32::try_from(loss / 5).unwrap_or(i32::MAX).min(4_000);
    profile.fertility_bp * (10_000 - penalty) / 10_000
}

/// 侵蚀之后的有效地力，基点；固定 `LS` 兼容路径。
///
/// `penalty_bp = min(4,000, loss_x100 / 5)`：每 `1 t/(ha·yr)` 折 0.2%，封顶 40%。
/// 封顶是故意的——侵蚀可以把地力压到六成，但不该把一块地判死；R78 的“越种越薄”
/// 由表土厚度另行折减，不在这一层叠加第二个 40% 上限。
#[must_use]
pub fn fertility_after_erosion_bp(profile: SoilProfile, cover_bp: i32) -> i32 {
    fertility_after_loss_bp(profile, annual_loss_t_per_ha_x100(profile, cover_bp))
}

/// 侵蚀之后的有效地力，带 R76 派生的坡度，基点。
#[must_use]
pub fn fertility_after_erosion_bp_with_slope(
    profile: SoilProfile,
    cover_bp: i32,
    slope_bp: i32,
) -> i32 {
    fertility_after_loss_bp(
        profile,
        annual_loss_t_per_ha_x100_with_slope(profile, cover_bp, slope_bp),
    )
}

/// 侵蚀之后的有效地力，带坡度与水土保持因子，基点。
#[must_use]
pub fn fertility_after_erosion_bp_with_slope_and_practice(
    profile: SoilProfile,
    cover_bp: i32,
    slope_bp: i32,
    practice_bp: i32,
) -> i32 {
    fertility_after_loss_bp(
        profile,
        annual_loss_t_per_ha_x100_with_slope_and_practice(profile, cover_bp, slope_bp, practice_bp),
    )
}

/// 耕地地力：该气候码在 [`ARABLE_COVER_BP`] 下的有效地力，基点；固定 `LS` 兼容路径。
///
/// 表外气候返回 [`UNKNOWN_SOIL_BP`]。
#[must_use]
pub fn farming_soil_bp(climate_code: u8) -> i32 {
    profile_for_climate(climate_code)
        .map(|profile| fertility_after_erosion_bp(profile, ARABLE_COVER_BP))
        .unwrap_or(UNKNOWN_SOIL_BP)
}

/// 耕地地力，带 R76 派生的坡度，基点。
///
/// 这是 `farming_system` 与 `worldctl info.soil` 使用的路径：同一个气候码在陡坡上
/// 比在平地上保留更少地力。表外气候仍返回 [`UNKNOWN_SOIL_BP`]。
#[must_use]
pub fn farming_soil_bp_with_slope(climate_code: u8, slope_bp: i32) -> i32 {
    profile_for_climate(climate_code)
        .map(|profile| fertility_after_erosion_bp_with_slope(profile, ARABLE_COVER_BP, slope_bp))
        .unwrap_or(UNKNOWN_SOIL_BP)
}

/// 一年侵蚀会让表土薄多少，0.01 mm。
///
/// `A` 的单位是 `0.01 t/(ha·yr)`；1 mm 表土 = 13 t/ha，所以
/// `loss_mm_x100 = A / 13`。整数向下取整：`A < 13`（不到 0.13 t/ha·yr）记 0。
#[must_use]
pub fn annual_topsoil_loss_mm_x100(annual_loss_t_per_ha_x100: i64) -> i64 {
    annual_loss_t_per_ha_x100.max(0) / BULK_DENSITY_X10
}

/// 由表土厚度反算累计侵蚀量，`t/(ha·yr) × 100`。
///
/// 累计量与厚度是同一件事：`(初始厚度 − 当前厚度) × 13`。
/// 厚度高于初始值时按 0 处理，不制造“负侵蚀”。
#[must_use]
pub fn cumulative_topsoil_loss_t_per_ha_x100(topsoil_mm_x100: i32) -> i64 {
    let depth = i64::from(topsoil_mm_x100.max(0));
    let initial = i64::from(INITIAL_TOPSOIL_MM_X100);
    (initial - depth).max(0) * BULK_DENSITY_X10
}

/// 表土厚度对产量的折减，基点。
///
/// `depth >= 200 mm` 不折；`depth <= 50 mm` 归零；中间按
/// `(depth − 50) / (200 − 50)` 线性。厚度先夹到 `0 … 300 mm`，
/// 越界输入不会得到超过 10,000 的“增产”。
#[must_use]
pub fn topsoil_depth_factor_bp(topsoil_mm_x100: i32) -> i32 {
    let depth = topsoil_mm_x100.clamp(0, MAX_TOPSOIL_MM_X100);
    if depth >= SHALLOW_TOPSOIL_MM_X100 {
        return 10_000;
    }
    if depth <= MIN_TOPSOIL_MM_X100 {
        return 0;
    }
    let span = i64::from(SHALLOW_TOPSOIL_MM_X100 - MIN_TOPSOIL_MM_X100);
    let above = i64::from(depth - MIN_TOPSOIL_MM_X100);
    i32::try_from(above * 10_000 / span).unwrap_or(0)
}

/// 耕地地力，同时带坡度、表土厚度与水土保持因子，基点。
///
/// `practice_bp` 由 [`support_practice_factor_bp`] 从地块改良度换算；
/// 表外气候仍返回 [`UNKNOWN_SOIL_BP`]。
#[must_use]
pub fn farming_soil_bp_with_slope_depth_and_practice(
    climate_code: u8,
    slope_bp: i32,
    topsoil_mm_x100: i32,
    practice_bp: i32,
) -> i32 {
    let Some(profile) = profile_for_climate(climate_code) else {
        return UNKNOWN_SOIL_BP;
    };
    let base = fertility_after_erosion_bp_with_slope_and_practice(
        profile,
        ARABLE_COVER_BP,
        slope_bp,
        practice_bp,
    );
    let factor = i64::from(topsoil_depth_factor_bp(topsoil_mm_x100));
    i32::try_from(i64::from(base).saturating_mul(factor) / 10_000).unwrap_or(0)
}

/// 耕地地力，同时带坡度与当前表土厚度，基点。
///
/// 先走 R77 的 `farming_soil_bp_with_slope`（当年侵蚀折减），再乘
/// [`topsoil_depth_factor_bp`]（累计厚度折减）。表外气候仍返回
/// [`UNKNOWN_SOIL_BP`]；未知气候没有厚度折减，避免把“没登记”当成“土被冲光”。
/// 这是 `P=1` 的兼容路径；R79 世界路径用
/// [`farming_soil_bp_with_slope_depth_and_practice`]。
#[must_use]
pub fn farming_soil_bp_with_slope_and_depth(
    climate_code: u8,
    slope_bp: i32,
    topsoil_mm_x100: i32,
) -> i32 {
    farming_soil_bp_with_slope_depth_and_practice(climate_code, slope_bp, topsoil_mm_x100, 10_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_climate_code_up_to_the_max_has_a_profile() {
        for code in 0..=14_u8 {
            let profile = profile_for_climate(code).expect("0…=14 都该有剖面");
            assert!(profile.annual_precip_mm > 0);
            assert!(profile.erodibility_k_x1e4 > 0);
            assert!(profile.fertility_bp <= 10_000);
        }
        assert_eq!(profile_for_climate(15), None);
        assert_eq!(profile_for_climate(u8::MAX), None);
    }

    #[test]
    fn the_table_covers_all_five_textures() {
        for texture in SoilTexture::ALL {
            assert!(
                SOIL_BY_CLIMATE.iter().any(|p| p.texture == texture),
                "{} 一次都没出现",
                texture.name()
            );
            assert_eq!(SoilTexture::ALL[usize::from(texture.code())], texture);
        }
    }

    #[test]
    fn rain_erosivity_rises_with_precipitation() {
        let mut previous = 0;
        for precip in [
            50, 100, 200, 300, 500, 750, 1_000, 1_500, 2_000, 2_500, 3_000,
        ] {
            let current = rain_erosivity(precip);
            assert!(
                current > previous,
                "{precip} mm 的侵蚀力 {current} 没有超过前一档 {previous}"
            );
            previous = current;
        }
    }

    #[test]
    fn rain_erosivity_hits_the_table_nodes() {
        for (precip, expected) in EROSIVITY_NODES {
            assert_eq!(rain_erosivity(precip), expected, "{precip} mm 该命中节点");
        }
        assert_eq!(rain_erosivity(0), 0);
        assert_eq!(rain_erosivity(-100), 0);
    }

    #[test]
    fn a_denser_cover_erodes_less() {
        let profile = profile_for_climate(8).expect("oceanic");
        let bare = annual_loss_t_per_ha_x100(profile, 0);
        let arable = annual_loss_t_per_ha_x100(profile, ARABLE_COVER_BP);
        let woodland = annual_loss_t_per_ha_x100(profile, WOODLAND_COVER_BP);
        assert!(bare > arable, "裸地必须比耕地冲得多");
        assert!(arable > woodland, "耕地必须比林地冲得多");
        assert_eq!(woodland.max(0), woodland);
    }

    #[test]
    fn the_erosion_penalty_is_capped_at_forty_percent() {
        let worst = SoilProfile {
            texture: SoilTexture::SiltLoam,
            annual_precip_mm: 2_500,
            erodibility_k_x1e4: 4_500,
            fertility_bp: 10_000,
        };
        assert_eq!(fertility_after_erosion_bp(worst, 0), 6_000);
        let mild = profile_for_climate(3).expect("desert_hot");
        assert!(fertility_after_erosion_bp(mild, ARABLE_COVER_BP) > 3_400);
    }

    #[test]
    fn dry_land_keeps_more_of_its_fertility_than_the_rainforest() {
        let desert = farming_soil_bp(3);
        let rainforest = farming_soil_bp(0);
        let oceanic = farming_soil_bp(8);
        assert!(desert > 3_400, "荒漠砂土几乎没有侵蚀，地力不该被砍");
        assert!(rainforest < oceanic, "雨林黏土的折减必须比海洋性粉砂壤重");
        assert_eq!(farming_soil_bp(13), 0, "冰盖没有土");
        assert_eq!(farming_soil_bp(200), UNKNOWN_SOIL_BP);
    }

    #[test]
    fn slope_length_factor_is_monotone_and_capped() {
        let flat = slope_length_factor_bp(0);
        assert!((1_300..=1_450).contains(&flat), "平地 LS={flat}");
        let reference = slope_length_factor_bp(300);
        assert!(
            (5_400..=5_700).contains(&reference),
            "3% 坡度的 LS={reference}"
        );
        let steep = slope_length_factor_bp(1_000);
        assert!(steep > reference, "10% 的 LS={steep} 应大于 3%");
        assert_eq!(slope_length_factor_bp(10_000), MAX_SLOPE_LENGTH_BP);
        assert_eq!(
            slope_length_factor_bp(50_000),
            MAX_SLOPE_LENGTH_BP,
            "越界坡度必须夹到上限"
        );
    }

    #[test]
    fn a_steeper_slope_erodes_more() {
        let profile = profile_for_climate(8).expect("oceanic");
        let flat = annual_loss_t_per_ha_x100_with_slope(profile, ARABLE_COVER_BP, 0);
        let steep = annual_loss_t_per_ha_x100_with_slope(profile, ARABLE_COVER_BP, 1_000);
        assert!(steep > flat, "陡坡侵蚀 {steep} 应大于平地 {flat}");
    }

    #[test]
    fn flat_land_keeps_more_fertility_than_steep_land() {
        let flat = farming_soil_bp_with_slope(8, 0);
        let steep = farming_soil_bp_with_slope(8, 1_000);
        assert!(flat > steep, "平地地力 {flat} 应高于陡坡 {steep}");
        assert_eq!(
            farming_soil_bp_with_slope(200, 1_000),
            UNKNOWN_SOIL_BP,
            "表外气候不能因为坡度而猜一个地力"
        );
    }

    #[test]
    fn the_legacy_fixed_ls_path_is_unchanged() {
        let profile = profile_for_climate(8).expect("oceanic");
        for cover in [0, ARABLE_COVER_BP, WOODLAND_COVER_BP] {
            assert_eq!(
                annual_loss_t_per_ha_x100(profile, cover),
                annual_loss_with_ls(profile, cover, i64::from(SLOPE_LENGTH_BP), 10_000),
                "旧固定 LS 包装不能悄悄改语义"
            );
        }
    }

    #[test]
    fn topsoil_loss_and_depth_are_inverse() {
        // 7,418 × 0.01 t/ha = 74.18 t/ha；1 mm = 13 t/ha，所以 5.70 mm。
        assert_eq!(annual_topsoil_loss_mm_x100(7_418), 570);
        assert_eq!(annual_topsoil_loss_mm_x100(0), 0);
        assert_eq!(annual_topsoil_loss_mm_x100(-5), 0);
        assert_eq!(cumulative_topsoil_loss_t_per_ha_x100(29_430), 7_410);
        assert_eq!(cumulative_topsoil_loss_t_per_ha_x100(30_000), 0);
        assert_eq!(
            cumulative_topsoil_loss_t_per_ha_x100(35_000),
            0,
            "高于初始厚度不能反算出负侵蚀"
        );
    }

    #[test]
    fn topsoil_depth_factor_has_the_declared_shape() {
        assert_eq!(topsoil_depth_factor_bp(30_000), 10_000);
        assert_eq!(topsoil_depth_factor_bp(20_000), 10_000);
        assert_eq!(topsoil_depth_factor_bp(12_500), 5_000);
        assert_eq!(topsoil_depth_factor_bp(5_000), 0);
        assert_eq!(topsoil_depth_factor_bp(0), 0);
        assert_eq!(
            topsoil_depth_factor_bp(60_000),
            10_000,
            "越界厚度必须夹到初始值"
        );
    }

    #[test]
    fn a_steeper_slope_loses_more_topsoil() {
        let profile = profile_for_climate(8).expect("oceanic");
        let flat = annual_topsoil_loss_mm_x100(annual_loss_t_per_ha_x100_with_slope(
            profile,
            ARABLE_COVER_BP,
            0,
        ));
        let steep = annual_topsoil_loss_mm_x100(annual_loss_t_per_ha_x100_with_slope(
            profile,
            ARABLE_COVER_BP,
            1_000,
        ));
        assert!(steep > flat, "陡坡年损失 {steep} 应大于平地 {flat}");
    }

    #[test]
    fn a_shallower_topsoil_yields_less() {
        let deep = farming_soil_bp_with_slope_and_depth(8, 0, 30_000);
        let threshold = farming_soil_bp_with_slope_and_depth(8, 0, 20_000);
        let middle = farming_soil_bp_with_slope_and_depth(8, 0, 12_500);
        let dead = farming_soil_bp_with_slope_and_depth(8, 0, 5_000);
        assert_eq!(deep, threshold, "200 mm 以上不该额外折产");
        assert_eq!(middle, deep / 2, "125 mm 应折到一半");
        assert_eq!(dead, 0, "50 mm 以下没有可用的根区表土");
        assert_eq!(
            farming_soil_bp_with_slope_and_depth(200, 0, 5_000),
            UNKNOWN_SOIL_BP,
            "表外气候不能因为厚度而猜一个地力"
        );
    }

    #[test]
    fn support_practice_maps_improvement_to_the_declared_p_factor() {
        assert_eq!(support_practice_factor_bp(0), 10_000);
        assert_eq!(support_practice_factor_bp(5_000), 7_500);
        assert_eq!(support_practice_factor_bp(10_000), 5_000);
        assert_eq!(
            support_practice_factor_bp(20_000),
            5_000,
            "越界改良度必须夹到 P=0.50"
        );
        assert_eq!(
            support_practice_factor_bp(-1),
            10_000,
            "负改良度不能得到 P>1"
        );
    }

    #[test]
    fn contour_p_table_matches_the_usda_slope_bands() {
        assert_eq!(contour_p_bp(-1), 10_000);
        assert_eq!(contour_p_bp(0), 10_000);
        assert_eq!(contour_p_bp(99), 10_000);
        assert_eq!(contour_p_bp(100), 6_000);
        assert_eq!(contour_p_bp(299), 6_000);
        assert_eq!(contour_p_bp(300), 5_000);
        assert_eq!(contour_p_bp(899), 5_000);
        assert_eq!(contour_p_bp(900), 6_000);
        assert_eq!(contour_p_bp(1_299), 6_000);
        assert_eq!(contour_p_bp(1_300), 7_000);
        assert_eq!(contour_p_bp(1_699), 7_000);
        assert_eq!(contour_p_bp(1_700), 8_000);
        assert_eq!(contour_p_bp(2_099), 8_000);
        assert_eq!(contour_p_bp(2_100), 9_000);
        assert_eq!(contour_p_bp(2_599), 9_000);
        assert_eq!(contour_p_bp(2_600), 10_000);
    }

    #[test]
    fn contour_interpolates_from_one_to_the_table_and_generic_is_unchanged() {
        assert_eq!(
            support_practice_factor_bp_with_practice(0, PRACTICE_CONTOUR_CODE, 300),
            10_000
        );
        assert_eq!(
            support_practice_factor_bp_with_practice(5_000, PRACTICE_CONTOUR_CODE, 300),
            7_500
        );
        assert_eq!(
            support_practice_factor_bp_with_practice(10_000, PRACTICE_CONTOUR_CODE, 300),
            5_000
        );
        assert_eq!(
            support_practice_factor_bp_with_practice(10_000, PRACTICE_CONTOUR_CODE, 100),
            6_000
        );
        assert_eq!(
            support_practice_factor_bp_with_practice(10_000, PRACTICE_CONTOUR_CODE, 99),
            5_000,
            "表外回退到 generic，而不是把改良判成无效"
        );
        for improved in [0, 1, 2_500, 5_000, 7_500, 10_000, 20_000, -1] {
            assert_eq!(
                support_practice_factor_bp_with_practice(improved, PRACTICE_GENERIC_CODE, 300,),
                support_practice_factor_bp(improved),
                "generic 必须与 R79 逐位相同"
            );
        }
        let mut previous = 10_001;
        for improved in (0..=10_000).step_by(500) {
            let p = support_practice_factor_bp_with_practice(improved, PRACTICE_CONTOUR_CODE, 300);
            assert!(p <= previous, "P 必须随改良度单调不增");
            assert!((0..=10_000).contains(&p));
            previous = p;
        }
    }

    #[test]
    fn full_practice_halves_the_annual_loss() {
        let profile = profile_for_climate(8).expect("oceanic");
        let none = annual_loss_t_per_ha_x100_with_slope_and_practice(
            profile,
            ARABLE_COVER_BP,
            300,
            10_000,
        );
        let full =
            annual_loss_t_per_ha_x100_with_slope_and_practice(profile, ARABLE_COVER_BP, 300, 5_000);
        assert_eq!(full, none / 2, "P=0.50 应正好把侵蚀减半");
        assert_eq!(
            annual_loss_t_per_ha_x100_with_slope_and_practice(
                profile,
                ARABLE_COVER_BP,
                300,
                10_000,
            ),
            annual_loss_t_per_ha_x100_with_slope(profile, ARABLE_COVER_BP, 300),
            "P=1 必须与 R78 路径逐位相同"
        );
    }

    #[test]
    fn practice_raises_the_fertility_and_the_harvest_soil_bp() {
        let none = farming_soil_bp_with_slope_depth_and_practice(8, 300, 30_000, 10_000);
        let full = farming_soil_bp_with_slope_depth_and_practice(8, 300, 30_000, 5_000);
        assert!(full > none, "改良后地力 {full} 应高于未改良 {none}");
        assert_eq!(
            farming_soil_bp_with_slope_depth_and_practice(8, 300, 30_000, 10_000),
            farming_soil_bp_with_slope_and_depth(8, 300, 30_000),
            "P=1 必须与 R78 路径逐位相同"
        );
    }
}
