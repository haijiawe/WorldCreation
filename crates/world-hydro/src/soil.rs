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
//! 不是这个世界的实测。坡度坡长因子 `LS` 固定 0.3（缓坡基准），没有地形数据；
//! 侵蚀也没有存量——没有「表土厚度」状态，所以它只折当年地力，不会让一块地越种越薄。
//! 细则见 `crates/world-hydro/CALIBRATION.md` §3.6 与 `crates/world-sim/CALIBRATION.md` §3.6。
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

/// 坡度坡长因子 `LS`，基点；本批固定 `0.3`（缓坡基准，没有地形数据）。
pub const SLOPE_LENGTH_BP: i32 = 3_000;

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

/// 年侵蚀率，`t/(ha·yr) × 100`。
///
/// `A = R · K · LS · C · P`，其中 `P = 1`（没有水土保持措施）、`LS` 取
/// [`SLOPE_LENGTH_BP`]。`cover_bp` 是地面保护度（10,000 = 完全覆盖），
/// 被夹到 `0 … 10,000`，所以任何越界输入都不会让侵蚀率变负。
#[must_use]
pub fn annual_loss_t_per_ha_x100(profile: SoilProfile, cover_bp: i32) -> i64 {
    let erosivity = rain_erosivity(profile.annual_precip_mm);
    let cover = i64::from(cover_bp.clamp(0, 10_000));
    let uncovered_bp = 10_000 - cover;
    // R × (K/1e4) × (LS/1e4) × (C/1e4) 以 t/ha 计；再 ×100 换成 0.01 t/ha。
    let product = erosivity
        .saturating_mul(profile.erodibility_k_x1e4)
        .saturating_mul(i64::from(SLOPE_LENGTH_BP))
        .saturating_mul(uncovered_bp);
    product / 10_000_000_000
}

/// 侵蚀之后的有效地力，基点。
///
/// `penalty_bp = min(4,000, loss_x100 / 5)`：每 `1 t/(ha·yr)` 折 0.2%，封顶 40%。
/// 封顶是故意的——侵蚀可以把地力压到六成，但不该把一块地判死；「越种越薄」需要表土厚度状态，
/// 本批没有。
#[must_use]
pub fn fertility_after_erosion_bp(profile: SoilProfile, cover_bp: i32) -> i32 {
    let loss = annual_loss_t_per_ha_x100(profile, cover_bp);
    let penalty = i32::try_from(loss / 5).unwrap_or(i32::MAX).min(4_000);
    profile.fertility_bp * (10_000 - penalty) / 10_000
}

/// 耕地地力：该气候码在 [`ARABLE_COVER_BP`] 下的有效地力，基点。
///
/// 表外气候返回 [`UNKNOWN_SOIL_BP`]。
#[must_use]
pub fn farming_soil_bp(climate_code: u8) -> i32 {
    profile_for_climate(climate_code)
        .map(|profile| fertility_after_erosion_bp(profile, ARABLE_COVER_BP))
        .unwrap_or(UNKNOWN_SOIL_BP)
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
}
