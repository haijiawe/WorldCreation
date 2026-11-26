//! S0–S2：宇宙背景、大尺度结构、星系目录（`jobs/r7b-cosmos-catalog/design.md`）。
//!
//! # 这三层为什么只挂在 [`crate::WorldOutput`] 上，不进 `WorldState`
//!
//! S0–S2 是 `(种子, 常数)` 的纯函数：永不改变、没有逐 tick 消费者、重放时重新算一遍必得
//! 同一个值。把它们写进快照等于存一个能被推导出来的常量，还要连带升 `SchemaVersion`、让所有
//! 既有存档变成废纸。先例是 [`crate::provenance_section`]：整段溯源用同样的理由挡在快照之外
//! （`docs/14:192`）。**因此本批不升 `SchemaVersion`。**
//!
//! # 一个世界一条目录
//!
//! 一次生成只走一条焦点路径，所以每一层只有一个目录实例，种子取自
//! [`crate::seeds::LayerSeeds`] 上属于自己那一格。三条随机流各自独占一个合成 entity id
//! （[`crate::seeds::seed_entity`]，最高字节 `0xFF`），因此 S0/S1/S2 之间、以及它们
//! 与 L0–L6 的真实实体流之间都不会撞车。
//!
//! # 与 L0 的关系：种子相同，流不同
//!
//! L0 也读 `LayerSeeds::cosmos`，但它开的是 `Universe` 实体的流；本模块用的是
//! `seed_entity(COSMOS_LEVEL, 0)` 这个合成 id，所以「同一个种子」不会让两边抽到同一串数，
//! 也不会让 S0 的目录内容渗进 L0–L6 的任何产物（重钉金样时四类计数器必须一位不动）。
//!
//! # 本模块一律整数
//!
//! `AGENTS.md` §3.1 禁止领域代码调用依赖平台 libm 的超越函数。本模块**一个都没有**：
//! CMB 温度是整数乘除（[`cmb_milli_kelvin`]），红移↔宇宙时是冻结锚点表上的分段线性插值，
//! 位置与质量来自整数抽样。所以不需要给 `world-math` 加任何新函数。
//!
//! # S1 的作用是零，这件事要照实说
//!
//! S1 的晕表对焦点行星**零影响**：下游链条 `cosmos → large_scale → galaxy → star → planet`
//! 只消费 `large_scale` 这个**种子本身**，不消费它的目录内容。它唯一的辩护是
//! `docs/13` §R7 的出口只要求目录「存在且确定」，不要求它「有用」。它也没有空间成团性——
//! 那来自引力演化，不做 N 体就没有参照，所以 S1 只能判 D1（见 `design.md` §3.2）。

use core::fmt;

use serde::{Deserialize, Serialize};
use world_rng::{Purpose, RngKey, RngStream};

use crate::config::WorldSeed;
use crate::error::GenError;
use crate::layers::{GENERATION_TICK, SYSTEM_WORLD_GENERATION};
use crate::seeds::{LayerSeeds, Scale, seed_entity};
use crate::types::Layer;

/// 本结构自身的版本，从 1 起；改结构时 +1。
///
/// 与 [`crate::PROVENANCE_SCHEMA`] 不同：那一个记的是溯源段的形状，这一个记的是目录的形状。
pub const CATALOG_SCHEMA: u16 = 1;

/// CMB 今日温度，单位毫开（2.725 K）。
///
/// 一手来源：NASA FIRAS 页面原文「a temperature of 2.725 +/- 0.002 K」
/// （`lambda.gsfc.nasa.gov/product/cobe/firas_overview.html`）。
pub const CMB_TODAY_MILLI_KELVIN: i64 = 2725;

/// CMB 今日温度的实测误差，单位毫开（±0.002 K）。
pub const CMB_TODAY_TOLERANCE_MILLI_KELVIN: i64 = 2;

/// 哈勃常数，单位 10⁻³ km/s/Mpc（67.4 存作 67,400）。
///
/// 一手来源：Planck 2018 VI 摘要原文「H_0 = (67.4 ± 0.5) km/s/Mpc」（arXiv:1807.06209）。
pub const HUBBLE_CONSTANT_KM_S_MPC_MILLI: u32 = 67_400;

/// 哈勃常数的实测误差（±0.5 km/s/Mpc），同一单位。
pub const HUBBLE_CONSTANT_TOLERANCE_MILLI: u32 = 500;

/// 物质密度参数，单位 10⁻⁶（0.315）。
///
/// 一手来源：Planck 2018 VI 摘要原文「Ω_m = 0.315 ± 0.007」。
pub const OMEGA_MATTER_MICRO: u32 = 315_000;

/// 物质密度参数的实测误差（±0.007），同一单位。
pub const OMEGA_MATTER_TOLERANCE_MICRO: u32 = 7_000;

/// 暗能量密度参数，单位 10⁻⁶（0.685）。
///
/// **这是推导值，不是独立实测。** Planck 2018 VI 摘要给的是「空间平坦的六参数 ΛCDM」前提与
/// Ω_m；Ω_Λ 由平坦条件 `Ω_Λ = 1 - Ω_m` 推出。测试
/// `omega_lambda_is_derived_from_flatness` 钉着这条等式，`design.md` §2.6 也照这个口径写。
pub const OMEGA_LAMBDA_MICRO: u32 = 685_000;

/// 锚点表覆盖的最高红移（1,100，复合期的整数近似）。
pub const MAX_REDSHIFT_MICRO: i64 = 1_100_000_000;

/// 红移按 1.15 倍几何递增的锚点表：`(宇宙时, 红移)` 的冻结样本。
///
/// # 这张表怎么来的
///
/// 用平坦 ΛCDM 的 `t(z) = (1/H₀)∫₀^z dz′ / [(1+z′)E(z′)]`、`E(z)=√(Ω_m(1+z)³+Ω_Λ)`，
/// 代入本模块登记的 `H₀` / `Ω_m` / `Ω_Λ`，用换元 `x = ln(1+z)` 后做 Simpson 积分，取 78 个
/// 等比红移点。脚本是**一次性离线工具**，不进仓库：表已经冻结，要复算就把脚本重写一遍，
/// 步骤记在 `jobs/r7b-cosmos-catalog/verification.md`。
///
/// 均匀红移的锚点在低红移段过于稀疏：`z ∈ [0, 1100]` 里几乎全部宇宙时都花在 `z < 10` 那
/// 一小段，所以锚点按等比（每段 ×1.15）铺，而不是按红移或按宇宙时均匀铺。
///
/// # 两条硬约束
///
/// 1. **宇宙时严格递减**（红移随宇宙时递减）。`cosmic_time_is_strictly_decreasing` 钉着它，
///    否则插值会给出负的温度增量。
/// 2. **首端是今日**：`age_kyr = 13,796,235`（13.796 Gyr），与 Planck 2018 的
///    `13.797 Gyr` 相差不到 1 Myr。
///
/// # 已知代价
///
/// 锚点用千纪年整数，所以在宇宙时小于 86,000 年（红移高于约 3,400）的那一段，表中相邻点
/// 会落到同一个整数上。这段区间里的红移由夹取给出近似值；本仓的采样区间是
/// `[0.472 Myr, 13.796 Gyr]`，不包含它。要往更高红移延伸，得先换成更细的年龄单位（并重钉）。
pub const COSMIC_TIME_ANCHORS: [CosmicTimeAnchor; 78] = [
    CosmicTimeAnchor {
        redshift_micro: 0,
        age_kyr: 13796235,
    },
    CosmicTimeAnchor {
        redshift_micro: 26814,
        age_kyr: 13414797,
    },
    CosmicTimeAnchor {
        redshift_micro: 30836,
        age_kyr: 13358861,
    },
    CosmicTimeAnchor {
        redshift_micro: 35461,
        age_kyr: 13294939,
    },
    CosmicTimeAnchor {
        redshift_micro: 40780,
        age_kyr: 13221958,
    },
    CosmicTimeAnchor {
        redshift_micro: 46897,
        age_kyr: 13138725,
    },
    CosmicTimeAnchor {
        redshift_micro: 53932,
        age_kyr: 13043914,
    },
    CosmicTimeAnchor {
        redshift_micro: 62022,
        age_kyr: 12936069,
    },
    CosmicTimeAnchor {
        redshift_micro: 71325,
        age_kyr: 12813593,
    },
    CosmicTimeAnchor {
        redshift_micro: 82024,
        age_kyr: 12674757,
    },
    CosmicTimeAnchor {
        redshift_micro: 94327,
        age_kyr: 12517709,
    },
    CosmicTimeAnchor {
        redshift_micro: 108476,
        age_kyr: 12340483,
    },
    CosmicTimeAnchor {
        redshift_micro: 124748,
        age_kyr: 12141036,
    },
    CosmicTimeAnchor {
        redshift_micro: 143460,
        age_kyr: 11917283,
    },
    CosmicTimeAnchor {
        redshift_micro: 164979,
        age_kyr: 11667154,
    },
    CosmicTimeAnchor {
        redshift_micro: 189726,
        age_kyr: 11388669,
    },
    CosmicTimeAnchor {
        redshift_micro: 218185,
        age_kyr: 11080035,
    },
    CosmicTimeAnchor {
        redshift_micro: 250912,
        age_kyr: 10739765,
    },
    CosmicTimeAnchor {
        redshift_micro: 288549,
        age_kyr: 10366818,
    },
    CosmicTimeAnchor {
        redshift_micro: 331832,
        age_kyr: 9960757,
    },
    CosmicTimeAnchor {
        redshift_micro: 381607,
        age_kyr: 9521924,
    },
    CosmicTimeAnchor {
        redshift_micro: 438847,
        age_kyr: 9051603,
    },
    CosmicTimeAnchor {
        redshift_micro: 504675,
        age_kyr: 8552177,
    },
    CosmicTimeAnchor {
        redshift_micro: 580376,
        age_kyr: 8027227,
    },
    CosmicTimeAnchor {
        redshift_micro: 667432,
        age_kyr: 7481574,
    },
    CosmicTimeAnchor {
        redshift_micro: 767547,
        age_kyr: 6921212,
    },
    CosmicTimeAnchor {
        redshift_micro: 882679,
        age_kyr: 6353131,
    },
    CosmicTimeAnchor {
        redshift_micro: 1015081,
        age_kyr: 5785016,
    },
    CosmicTimeAnchor {
        redshift_micro: 1167343,
        age_kyr: 5224846,
    },
    CosmicTimeAnchor {
        redshift_micro: 1342445,
        age_kyr: 4680430,
    },
    CosmicTimeAnchor {
        redshift_micro: 1543811,
        age_kyr: 4158941,
    },
    CosmicTimeAnchor {
        redshift_micro: 1775383,
        age_kyr: 3666512,
    },
    CosmicTimeAnchor {
        redshift_micro: 2041690,
        age_kyr: 3207941,
    },
    CosmicTimeAnchor {
        redshift_micro: 2347944,
        age_kyr: 2786537,
    },
    CosmicTimeAnchor {
        redshift_micro: 2700135,
        age_kyr: 2404110,
    },
    CosmicTimeAnchor {
        redshift_micro: 3105156,
        age_kyr: 2061087,
    },
    CosmicTimeAnchor {
        redshift_micro: 3570929,
        age_kyr: 1756705,
    },
    CosmicTimeAnchor {
        redshift_micro: 4106568,
        age_kyr: 1489263,
    },
    CosmicTimeAnchor {
        redshift_micro: 4722554,
        age_kyr: 1256374,
    },
    CosmicTimeAnchor {
        redshift_micro: 5430937,
        age_kyr: 1055210,
    },
    CosmicTimeAnchor {
        redshift_micro: 6245577,
        age_kyr: 882709,
    },
    CosmicTimeAnchor {
        redshift_micro: 7182414,
        age_kyr: 735751,
    },
    CosmicTimeAnchor {
        redshift_micro: 8259776,
        age_kyr: 611282,
    },
    CosmicTimeAnchor {
        redshift_micro: 9498742,
        age_kyr: 506405,
    },
    CosmicTimeAnchor {
        redshift_micro: 10923554,
        age_kyr: 418445,
    },
    CosmicTimeAnchor {
        redshift_micro: 12562087,
        age_kyr: 344975,
    },
    CosmicTimeAnchor {
        redshift_micro: 14446400,
        age_kyr: 283829,
    },
    CosmicTimeAnchor {
        redshift_micro: 16613360,
        age_kyr: 233103,
    },
    CosmicTimeAnchor {
        redshift_micro: 19105364,
        age_kyr: 191141,
    },
    CosmicTimeAnchor {
        redshift_micro: 21971169,
        age_kyr: 156514,
    },
    CosmicTimeAnchor {
        redshift_micro: 25266844,
        age_kyr: 128003,
    },
    CosmicTimeAnchor {
        redshift_micro: 29056870,
        age_kyr: 104573,
    },
    CosmicTimeAnchor {
        redshift_micro: 33415401,
        age_kyr: 85351,
    },
    CosmicTimeAnchor {
        redshift_micro: 38427711,
        age_kyr: 69604,
    },
    CosmicTimeAnchor {
        redshift_micro: 44191868,
        age_kyr: 56722,
    },
    CosmicTimeAnchor {
        redshift_micro: 50820648,
        age_kyr: 46194,
    },
    CosmicTimeAnchor {
        redshift_micro: 58443745,
        age_kyr: 37599,
    },
    CosmicTimeAnchor {
        redshift_micro: 67210307,
        age_kyr: 30589,
    },
    CosmicTimeAnchor {
        redshift_micro: 77291853,
        age_kyr: 24875,
    },
    CosmicTimeAnchor {
        redshift_micro: 88885631,
        age_kyr: 20221,
    },
    CosmicTimeAnchor {
        redshift_micro: 102218475,
        age_kyr: 16433,
    },
    CosmicTimeAnchor {
        redshift_micro: 117551247,
        age_kyr: 13350,
    },
    CosmicTimeAnchor {
        redshift_micro: 135183934,
        age_kyr: 10843,
    },
    CosmicTimeAnchor {
        redshift_micro: 155461524,
        age_kyr: 8805,
    },
    CosmicTimeAnchor {
        redshift_micro: 178780752,
        age_kyr: 7149,
    },
    CosmicTimeAnchor {
        redshift_micro: 205597865,
        age_kyr: 5803,
    },
    CosmicTimeAnchor {
        redshift_micro: 236437545,
        age_kyr: 4710,
    },
    CosmicTimeAnchor {
        redshift_micro: 271903177,
        age_kyr: 3822,
    },
    CosmicTimeAnchor {
        redshift_micro: 312688653,
        age_kyr: 3102,
    },
    CosmicTimeAnchor {
        redshift_micro: 359591951,
        age_kyr: 2517,
    },
    CosmicTimeAnchor {
        redshift_micro: 413530744,
        age_kyr: 2042,
    },
    CosmicTimeAnchor {
        redshift_micro: 475560356,
        age_kyr: 1656,
    },
    CosmicTimeAnchor {
        redshift_micro: 546894409,
        age_kyr: 1344,
    },
    CosmicTimeAnchor {
        redshift_micro: 628928570,
        age_kyr: 1090,
    },
    CosmicTimeAnchor {
        redshift_micro: 723267856,
        age_kyr: 884,
    },
    CosmicTimeAnchor {
        redshift_micro: 831758034,
        age_kyr: 717,
    },
    CosmicTimeAnchor {
        redshift_micro: 956521739,
        age_kyr: 582,
    },
    CosmicTimeAnchor {
        redshift_micro: 1100000000,
        age_kyr: 472,
    },
];

/// 一个 `(宇宙时, 红移)` 锚点：分段线性插值的顶点。
///
/// 字段顺序是编码顺序：只追加，不重排。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CosmicTimeAnchor {
    /// 红移，单位 10⁻⁶。
    pub redshift_micro: i64,
    /// 宇宙时（自大爆炸起），单位千纪年（10³ 年）。
    ///
    /// 为什么不是兆年：今日宇宙时 13.796 Gyr 用兆年是 13,796——只有 5 位有效数字，而红移
    /// 从 10⁹ 一路降到 0 的整段曲线都压在这 5 位里；在 z ≈ 100 处相邻两个取值（16.977 与
    /// 16.978 Myr）会撞成同一个整数，插值直接失去分辨率。千纪年把同一段拉宽 1,000 倍。
    pub age_kyr: i64,
}

/// 宇宙纪：宇宙背景所处的阶段。
///
/// # 这是本仓的闭集，不是宇宙学的唯一分法
///
/// 前三个是 ΛCDM 的物理分界（辐射-物质相等 z ≈ 3400、物质-暗能量相等 z ≈ 0.3）；第四个
/// [`Self::Structured`] 是本仓为「有结构可看」加的表现分界，**不是物理事实**。
///
/// 闭集而不是字符串：宇宙纪是封闭的物理分界，用字符串只会让非法值在运行时才暴露
/// （与 [`crate::provenance_section::LayerProvenance::resolution`] 用字符串的理由正好相反：
/// 那里的粒度天然开放）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum CosmicEpoch {
    /// 辐射主导（红移高于 3,400）。
    RadiationDominated = 0,
    /// 物质主导（红移 0.3 到 3,400 之间）。
    MatterDominated = 1,
    /// 暗能量主导（红移低于 0.3，但仍高于本仓采样上限）。
    DarkEnergyDominated = 2,
    /// 结构形成后：红移已落到本仓采样上限以下（本仓选择的表现分界）。
    Structured = 3,
}

impl CosmicEpoch {
    /// 全部宇宙纪，按物理顺序。
    pub const ALL: [Self; 4] = [
        Self::RadiationDominated,
        Self::MatterDominated,
        Self::DarkEnergyDominated,
        Self::Structured,
    ];

    /// 稳定机器可读名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RadiationDominated => "radiation_dominated",
            Self::MatterDominated => "matter_dominated",
            Self::DarkEnergyDominated => "dark_energy_dominated",
            Self::Structured => "structured",
        }
    }

    /// 由红移判定宇宙纪。
    ///
    /// 分界点：3,400（辐射-物质相等，本仓整数近似）、0.3（物质-暗能量相等）与
    /// [`MAX_REDSHIFT_MICRO`]（本仓采样上限）。
    #[must_use]
    pub const fn of_redshift(redshift_micro: i64) -> Self {
        if redshift_micro > 3_400_000_000 {
            Self::RadiationDominated
        } else if redshift_micro > MAX_REDSHIFT_MICRO {
            Self::MatterDominated
        } else if redshift_micro > 300_000 {
            Self::DarkEnergyDominated
        } else {
            Self::Structured
        }
    }
}

impl fmt::Display for CosmicEpoch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// S0：宇宙背景。三个输出量 `(t, z, T)`，外加登记在案的四个常数。
///
/// 字段顺序是编码顺序：只追加，不重排。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CosmicBackground {
    /// 宇宙时（自大爆炸起），单位千纪年。**红移由它查表得出，不单独抽。**
    pub age_kyr: i64,
    /// 红移，单位 10⁻⁶。
    pub redshift_micro: i64,
    /// CMB 温度，单位毫开。**由 [`cmb_milli_kelvin`] 从红移算出，不单独抽。**
    pub cmb_milli_kelvin: i64,
    /// 宇宙纪。
    pub epoch: CosmicEpoch,
    /// 哈勃常数，单位 10⁻³ km/s/Mpc（登记值，见 [`HUBBLE_CONSTANT_KM_S_MPC_MILLI`]）。
    pub hubble_constant_milli: u32,
    /// 物质密度参数，单位 10⁻⁶。
    pub omega_matter_micro: u32,
    /// 暗能量密度参数，单位 10⁻⁶（推导值，见 [`OMEGA_LAMBDA_MICRO`]）。
    pub omega_lambda_micro: u32,
    /// CMB 今日温度，单位毫开。
    pub cmb_today_milli_kelvin: i64,
}

/// 给定红移算 CMB 温度，单位毫开。
///
/// # 纯整数：`T = T₀ (1 + z)`
///
/// `T_mK = 2725 × (1,000,000 + z_micro) / 1,000,000`，全程 `i64` 整数乘除。
/// **没有任何超越函数**（没有 `pow`、没有 `powf`、没有 `exp`），所以 `AGENTS.md` §3.1 的红线
/// 不构成障碍，也不需要 `world-math` 提供任何东西。中间量在 z ≤ 1,100 时最大约 3.0×10⁹，
/// 远在 `i64` 之内。
///
/// 负红移（物理上不存在）按 0 处理，而不是回绕成负温度。
#[must_use]
pub const fn cmb_milli_kelvin(redshift_micro: i64) -> i64 {
    let z = if redshift_micro < 0 {
        0
    } else {
        redshift_micro
    };
    CMB_TODAY_MILLI_KELVIN * (1_000_000 + z) / 1_000_000
}

/// 在 [`COSMIC_TIME_ANCHORS`] 上做分段线性插值：给定宇宙时（千纪年）求红移（10⁻⁶）。
///
/// # 为什么是分段线性，不是分段常数、也不是多项式拟合
///
/// 分段常数会在段边界让红移跳变，CMB 温度跟着跳，直接违反设计卡 S0 的「年龄与红移一致」；
/// 多项式拟合要 `powi`/`powf`，撞 `AGENTS.md` §3.1 的红线，且跨 10⁹ 量级的端点误差无法控制。
/// 分段线性两者的代价都没有：一张常量表 + 一次查表 + 一次插值。
///
/// 超出首端（宇宙时大于今日）夹到红移 0；超出末端（宇宙时小于表底）夹到
/// [`MAX_REDSHIFT_MICRO`]。红移随宇宙时单调，所以夹住是安全的方向。
#[must_use]
pub fn redshift_at_age_kyr(age_kyr: i64) -> i64 {
    let first = COSMIC_TIME_ANCHORS[0];
    if age_kyr >= first.age_kyr {
        return first.redshift_micro;
    }
    let last = COSMIC_TIME_ANCHORS[COSMIC_TIME_ANCHORS.len() - 1];
    if age_kyr <= last.age_kyr {
        return last.redshift_micro;
    }
    let mut index = 0;
    while index + 1 < COSMIC_TIME_ANCHORS.len() {
        let upper = COSMIC_TIME_ANCHORS[index];
        let lower = COSMIC_TIME_ANCHORS[index + 1];
        if age_kyr <= upper.age_kyr && age_kyr >= lower.age_kyr {
            let span = upper.age_kyr - lower.age_kyr;
            if span == 0 {
                return lower.redshift_micro;
            }
            let offset = upper.age_kyr - age_kyr;
            let delta = lower.redshift_micro - upper.redshift_micro;
            // 乘法先做、除法后做：offset ≤ span ≤ 1.4×10⁷，delta ≤ 1.1×10⁹，
            // 积 ≤ 1.6×10¹⁶，在 i64 之内。
            return upper.redshift_micro + offset * delta / span;
        }
        index += 1;
    }
    last.redshift_micro
}

/// S1 的一个「晕」：位置 + 质量 + 分组标签。
///
/// # 它是什么，不是什么
///
/// 这是**统计代理**，不是 N 体演化的产物：一个盒子里撒 N 个点，质量为某个分布的一次抽样。
/// 空间成团性（纤维 / 空洞）来自初始功率谱的引力演化，本仓既不存功率谱也不演化，所以
/// **本类型不代表任何已被物理验证的结构**。见模块文档与 `design.md` §3.2。
///
/// 字段顺序是编码顺序：只追加，不重排。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HaloProxy {
    /// 在盒子里的位置，单位 kpc，三轴均为 `0..=100_000`（盒子边长 100 Mpc）。
    pub position_kpc: [i32; 3],
    /// 质量，单位 10⁶ M☉。
    pub mass_million_solar: u32,
    /// 分组标签。**不是物理分类**：它只按盒子象限切四份，方便 UI 分组，与「纤维 / 空洞」
    /// 这些天体物理结构没有对应关系（本仓不声称做过这种分类）。
    pub group: HaloGroup,
}

/// 晕表的分组标签：按盒子象限切四份，纯 UI 分组。
///
/// 名字故意不叫「纤维 / 空洞」：那些词会让人以为做过引力演化。本仓没有，所以连英文单词都不出现
/// （`design.md` §3.2 要求这些词在 `crates/` 保持零命中，免得有人顺着名字以为这里做过物理）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum HaloGroup {
    /// 盒子第一象限。
    QuadrantA = 0,
    /// 盒子第二象限。
    QuadrantB = 1,
    /// 盒子第三象限。
    QuadrantC = 2,
    /// 盒子第四象限。
    QuadrantD = 3,
}

impl HaloGroup {
    /// 全部分组。
    pub const ALL: [Self; 4] = [
        Self::QuadrantA,
        Self::QuadrantB,
        Self::QuadrantC,
        Self::QuadrantD,
    ];

    /// 由坐标判定象限（x、y 两轴都按盒子中点 `50_000 kpc` 切）。
    #[must_use]
    pub const fn of_position(position_kpc: [i32; 3]) -> Self {
        let x = position_kpc[0] >= 50_000;
        let y = position_kpc[1] >= 50_000;
        match (x, y) {
            (false, false) => Self::QuadrantA,
            (false, true) => Self::QuadrantB,
            (true, false) => Self::QuadrantC,
            (true, true) => Self::QuadrantD,
        }
    }

    /// 稳定机器可读名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::QuadrantA => "quadrant_a",
            Self::QuadrantB => "quadrant_b",
            Self::QuadrantC => "quadrant_c",
            Self::QuadrantD => "quadrant_d",
        }
    }
}

/// 盒子边长，单位 Mpc。
pub const LARGE_SCALE_BOX_MPC: u32 = 100;

/// 晕表里晕的数量。
///
/// 设计卡给的是「分辨率 ≥1 Mpc、盒子 100–1000 Mpc」；1 Mpc 的格在 100 Mpc 盒子上是 100³，
/// 512 个点是它的一小部分。**上界 1,000 Mpc 会把格数推到 10⁹ 量级**，所以取下界。
pub const HALO_COUNT: usize = 512;

/// [`HALO_MASS_QUANTILES`] 的权重之和，抽样时作为除数使用。
pub const HALO_MASS_WEIGHT_TOTAL: u32 = 1_000_003;

/// 晕质量的整数分位表：按对数等距的 32 个质量格，`weight` 与 `M^{1-α}` 成正比。
///
/// # 这张表是「本仓选择」，不是实测
///
/// 形状（幂律 `dN/dM ∝ M^-α`，`α = 1.8`，跨越 `10⁸..10¹³ M☉`）有文献可引，但**本批没有取到
/// 可直接引用的一手原文**，所以登记为未核实（`design.md` §3.2、§6.2）。归一化（权重和为
/// [`HALO_MASS_WEIGHT_TOTAL`]）同样是本仓选择。**不是「相对某个真实参照校准过」的值。**
///
/// 权重用整数而不是浮点：抽样时累加整数，做到哪一格是确定的，不会因为累加顺序或舍入
/// 产生「同一个种子两次给出不同的晕」。
pub const HALO_MASS_QUANTILES: [MassQuantile; 32] = [
    MassQuantile {
        mass_million_solar: 100,
        weight: 257055,
    },
    MassQuantile {
        mass_million_solar: 145,
        weight: 190983,
    },
    MassQuantile {
        mass_million_solar: 210,
        weight: 141893,
    },
    MassQuantile {
        mass_million_solar: 305,
        weight: 105422,
    },
    MassQuantile {
        mass_million_solar: 442,
        weight: 78324,
    },
    MassQuantile {
        mass_million_solar: 640,
        weight: 58192,
    },
    MassQuantile {
        mass_million_solar: 928,
        weight: 43235,
    },
    MassQuantile {
        mass_million_solar: 1346,
        weight: 32122,
    },
    MassQuantile {
        mass_million_solar: 1951,
        weight: 23865,
    },
    MassQuantile {
        mass_million_solar: 2829,
        weight: 17731,
    },
    MassQuantile {
        mass_million_solar: 4101,
        weight: 13174,
    },
    MassQuantile {
        mass_million_solar: 5946,
        weight: 9787,
    },
    MassQuantile {
        mass_million_solar: 8620,
        weight: 7272,
    },
    MassQuantile {
        mass_million_solar: 12496,
        weight: 5403,
    },
    MassQuantile {
        mass_million_solar: 18116,
        weight: 4014,
    },
    MassQuantile {
        mass_million_solar: 26264,
        weight: 2982,
    },
    MassQuantile {
        mass_million_solar: 38075,
        weight: 2216,
    },
    MassQuantile {
        mass_million_solar: 55200,
        weight: 1646,
    },
    MassQuantile {
        mass_million_solar: 80025,
        weight: 1223,
    },
    MassQuantile {
        mass_million_solar: 116016,
        weight: 909,
    },
    MassQuantile {
        mass_million_solar: 168192,
        weight: 675,
    },
    MassQuantile {
        mass_million_solar: 243835,
        weight: 502,
    },
    MassQuantile {
        mass_million_solar: 353498,
        weight: 373,
    },
    MassQuantile {
        mass_million_solar: 512481,
        weight: 277,
    },
    MassQuantile {
        mass_million_solar: 742964,
        weight: 206,
    },
    MassQuantile {
        mass_million_solar: 1077105,
        weight: 153,
    },
    MassQuantile {
        mass_million_solar: 1561523,
        weight: 114,
    },
    MassQuantile {
        mass_million_solar: 2263803,
        weight: 84,
    },
    MassQuantile {
        mass_million_solar: 3281928,
        weight: 63,
    },
    MassQuantile {
        mass_million_solar: 4757944,
        weight: 47,
    },
    MassQuantile {
        mass_million_solar: 6897785,
        weight: 35,
    },
    MassQuantile {
        mass_million_solar: 10000000,
        weight: 26,
    },
];

/// 晕质量分位表的一格：代表质量 + 整数权重。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MassQuantile {
    /// 代表质量，单位 10⁶ M☉。
    pub mass_million_solar: u32,
    /// 相对权重（整数，可叠加）。
    pub weight: u32,
}

/// S1：大尺度结构目录。
///
/// **对焦点行星零影响**：下游只消费 `LayerSeeds::large_scale` 这个种子本身，不消费本结构的
/// 内容。见模块文档。
///
/// 字段顺序是编码顺序：只追加，不重排。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LargeScaleStructure {
    /// 盒子边长，单位 Mpc。
    pub box_mpc: u32,
    /// 晕表，长度为 [`HALO_COUNT`]。
    pub halos: Vec<HaloProxy>,
}

/// 星系形态的三值闭集。
///
/// 设计卡 S2 只给「形态 3 类」，没有给名字。本仓取旋涡 / 椭圆 / 不规则，并把「哪一类」
/// 与质量解耦：把形态写成质量的函数会凭空造出一条天体物理结论。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum GalaxyMorphology {
    /// 旋涡星系。
    Spiral = 0,
    /// 椭圆星系。
    Elliptical = 1,
    /// 不规则星系。
    Irregular = 2,
}

impl GalaxyMorphology {
    /// 全部形态。
    pub const ALL: [Self; 3] = [Self::Spiral, Self::Elliptical, Self::Irregular];

    /// 稳定机器可读名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Spiral => "spiral",
            Self::Elliptical => "elliptical",
            Self::Irregular => "irregular",
        }
    }
}

/// 恒星形成率的三段：早期 / 中期 / 近期。
///
/// # 为什么是三段而不是一个数
///
/// 设计卡 S2 要的是「恒星形成率（历史三段）」：同一颗星系在早、中、晚三个时期各有一个值。
/// 三段分别由三次独立抽样决定，**不做**「按指数衰减」之类的平滑——那会凭空造出一条物理
/// 结论，而本仓没有任何校准数据支持它。
///
/// 字段顺序是编码顺序：只追加，不重排。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StarFormationRate {
    /// 早期（高红移）恒星形成率，单位 10⁻³ M☉/yr。
    pub early_milli_solar_per_year: u32,
    /// 中期恒星形成率，单位 10⁻³ M☉/yr。
    pub middle_milli_solar_per_year: u32,
    /// 近期恒星形成率，单位 10⁻³ M☉/yr。
    pub late_milli_solar_per_year: u32,
}

/// S2 星系目录里的一颗星系。
///
/// 字段顺序是编码顺序：只追加，不重排。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GalaxyEntry {
    /// 目录内序号（`0..GALAXY_COUNT`）。
    pub index: u16,
    /// 恒星质量，单位 10⁶ M☉，落在设计卡给的 `10⁸..10¹³ M☉` 之内。
    pub stellar_mass_million_solar: u32,
    /// 形态。
    pub morphology: GalaxyMorphology,
    /// 金属丰度，单位 10⁻⁶（以太阳金属丰度为 1，即 1.0 Z☉ = 1,000,000）。
    pub metallicity_micro: u32,
    /// 恒星形成率，拆成三段，见 [`StarFormationRate`]。
    pub star_formation: StarFormationRate,
}

/// S2 星系目录里星系的数量。
///
/// **这是本仓选择**：设计卡 S2 只给「星系质量 10⁸–10¹³ M☉」与「形态 3 类」，**没有给数量**。
/// 128 是 2 的幂、索引好读；更重要的是没有对应的消费者——`app-api` 的星图是恒星级视图，
/// 没有星系级目录视图，再多也没有地方显示（`design.md` §4.3）。
pub const GALAXY_COUNT: usize = 128;

/// S2：星系目录。
///
/// 字段顺序是编码顺序：只追加，不重排。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GalaxyCatalog {
    /// 星系表，长度为 [`GALAXY_COUNT`]，按 `index` 升序。
    pub galaxies: Vec<GalaxyEntry>,
}

/// S0–S2 三段目录。
///
/// 字段顺序是编码顺序：只追加，不重排。本类型挂在 [`crate::WorldOutput::catalog`] 的**末尾**，
/// 不进 `WorldState`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CosmosCatalog {
    /// 本段自身的结构版本（[`CATALOG_SCHEMA`]）。
    pub schema: u16,
    /// S0 宇宙背景。
    pub cosmos: CosmicBackground,
    /// S1 大尺度结构。
    pub large_scale: LargeScaleStructure,
    /// S2 星系目录。
    pub galaxy: GalaxyCatalog,
}

impl CosmosCatalog {
    /// 为一次生成构造三段目录。
    ///
    /// 三段的种子各自取自 `LayerSeeds` 上属于自己那一格，互不读取，所以「改任一层种子，
    /// 只有那一层的目录变」是结构上成立的，不是靠约定。
    ///
    /// # Errors
    ///
    /// [`GenError::Rng`]：随机流取尽（每次生成最多几千次抽取，正常不会发生）。
    pub fn build(seeds: &LayerSeeds) -> Result<Self, GenError> {
        Ok(Self {
            schema: CATALOG_SCHEMA,
            cosmos: CosmicBackground::build(seeds.cosmos)?,
            large_scale: LargeScaleStructure::build(seeds.large_scale)?,
            galaxy: GalaxyCatalog::build(seeds.galaxy)?,
        })
    }

    /// 目录是否自洽：结构版本、条数、红移与温度的一致性、序号连续性。
    ///
    /// 这**不是**「物理正确」的断言——S1 的成团性没有参照，这里查不出来。「能过这条检查」
    /// 在这里恰好什么也证明不了，它只挡住「条数不对」「温度用错常数」这类结构性错误。
    #[must_use]
    pub fn is_consistent(&self) -> bool {
        self.schema == CATALOG_SCHEMA
            && self.large_scale.halos.len() == HALO_COUNT
            && self.galaxy.galaxies.len() == GALAXY_COUNT
            && self.cosmos.cmb_milli_kelvin == cmb_milli_kelvin(self.cosmos.redshift_micro)
            && self.cosmos.epoch == CosmicEpoch::of_redshift(self.cosmos.redshift_micro)
            && self
                .galaxy
                .galaxies
                .iter()
                .enumerate()
                .all(|(position, galaxy)| usize::from(galaxy.index) == position)
    }
}

impl CosmicBackground {
    /// 从 S0 种子抽一次宇宙时，再由它查出红移与 CMB 温度。
    ///
    /// # 为什么只抽一个数
    ///
    /// 红移与宇宙时是同一件事的两种说法。分别抽两个数会得到「年龄与红移不一致」的组合——
    /// 那正是设计卡 S0 的验收要挡的东西。所以只抽宇宙时，其余全部是它的函数。
    ///
    /// # Errors
    ///
    /// [`GenError::Rng`]：随机流取尽。
    pub fn build(seed: WorldSeed) -> Result<Self, GenError> {
        let mut stream = catalog_stream(seed, Scale::S0);
        let age_kyr = draw_age_kyr(&mut stream)?;
        let redshift_micro = redshift_at_age_kyr(age_kyr);
        Ok(Self {
            age_kyr,
            redshift_micro,
            cmb_milli_kelvin: cmb_milli_kelvin(redshift_micro),
            epoch: CosmicEpoch::of_redshift(redshift_micro),
            hubble_constant_milli: HUBBLE_CONSTANT_KM_S_MPC_MILLI,
            omega_matter_micro: OMEGA_MATTER_MICRO,
            omega_lambda_micro: OMEGA_LAMBDA_MICRO,
            cmb_today_milli_kelvin: CMB_TODAY_MILLI_KELVIN,
        })
    }
}

impl LargeScaleStructure {
    /// 从 S1 种子在 100 Mpc 盒子里撒 [`HALO_COUNT`] 个晕。
    ///
    /// 每个晕取三次坐标抽样 + 一次质量分位抽样，顺序固定，所以结果只取决于种子。
    ///
    /// # Errors
    ///
    /// [`GenError::Rng`]：随机流取尽。
    pub fn build(seed: WorldSeed) -> Result<Self, GenError> {
        let mut stream = catalog_stream(seed, Scale::S1);
        let mut halos = Vec::with_capacity(HALO_COUNT);
        // 盒子边长 100 Mpc = 100,000 kpc，坐标取 0..=100_000。
        let span_kpc = LARGE_SCALE_BOX_MPC * 1_000;
        for _ in 0..HALO_COUNT {
            let mut position_kpc = [0_i32; 3];
            for axis in &mut position_kpc {
                *axis = i32::try_from(stream.next_u32_below(span_kpc + 1)?).map_err(|_| {
                    GenError::Invariant {
                        layer: Layer::MetaPhysics,
                        rule: "halo coordinates stay inside the 100 Mpc box",
                    }
                })?;
            }
            halos.push(HaloProxy {
                position_kpc,
                mass_million_solar: draw_halo_mass(&mut stream)?,
                group: HaloGroup::of_position(position_kpc),
            });
        }
        Ok(Self {
            box_mpc: LARGE_SCALE_BOX_MPC,
            halos,
        })
    }
}

impl GalaxyCatalog {
    /// 从 S2 种子生成 [`GALAXY_COUNT`] 颗星系。
    ///
    /// 每颗星系的状态全部来自它**自己的**子流（`derive_galaxy_seed(seed, index)`），因此
    /// 放大或缩小 [`GALAXY_COUNT`] 不会改动既有前缀。
    ///
    /// # Errors
    ///
    /// [`GenError::Rng`]：随机流取尽。
    pub fn build(seed: WorldSeed) -> Result<Self, GenError> {
        let mut galaxies = Vec::with_capacity(GALAXY_COUNT);
        for index in 0..GALAXY_COUNT {
            let child = crate::seeds::derive_galaxy_seed(seed, index as u64);
            galaxies.push(galaxy_entry(child, index as u16)?);
        }
        Ok(Self { galaxies })
    }
}

/// 生成单颗星系：它只取决于自己的子种子与序号，所以放大 `GALAXY_COUNT` 不动既有前缀。
///
/// # Errors
///
/// [`GenError::Rng`]：随机流取尽。
pub fn galaxy_entry_at(child: WorldSeed, index: u16) -> Result<GalaxyEntry, GenError> {
    galaxy_entry(child, index)
}

/// `index` 号星系的全部字段：一次抽样，顺序固定。
///
/// # Errors
///
/// [`GenError::Rng`]：随机流取尽。
fn galaxy_entry(child: WorldSeed, index: u16) -> Result<GalaxyEntry, GenError> {
    let mut stream = catalog_stream(child, Scale::S2);
    // 恒星质量：10⁸..10¹³ M☉，存作 10⁶ M☉ 单位的 100..=10,000,000。
    let stellar_mass_million_solar = 100 + stream.next_u32_below(9_999_901)?;
    let morphology = GalaxyMorphology::ALL[usize::try_from(stream.next_u32_below(3)?).unwrap_or(0)];
    // 金属丰度：0.005..=0.03 Z☉，存作 10⁻⁶ 单位的 5,000..=30,000。
    let metallicity_micro = 5_000 + stream.next_u32_below(25_001)?;
    let star_formation = StarFormationRate {
        early_milli_solar_per_year: 1 + stream.next_u32_below(9_999)?,
        middle_milli_solar_per_year: 1 + stream.next_u32_below(9_999)?,
        late_milli_solar_per_year: 1 + stream.next_u32_below(9_999)?,
    };
    Ok(GalaxyEntry {
        index,
        stellar_mass_million_solar,
        morphology,
        metallicity_micro,
        star_formation,
    })
}

/// 为某一尺度开一条目录流：合成 entity id + [`Purpose::Fate`]。
///
/// # 为什么又借 `Fate`
///
/// `world_rng::Purpose` 是冻结闭集，里面没有宇宙学 / 星系 / 大尺度的 purpose，新增一个要改
/// `Purpose::ALL` 的长度并做跨 crate 登记。借用是安全的：三层的 entity id 分别是
/// `seed_entity(COSMOS_LEVEL, 0)`、`seed_entity(LARGE_SCALE_LEVEL, 0)`、
/// `seed_entity(GALAXY_LEVEL, 0)`，互不相同，也不等于 L0 的 `Universe` 实体。
/// 这是第二次借 `Fate`（第一次在 `seeds.rs`）；将来若 S1/S2 真接进模拟，应当一次性
/// 新增 `Cosmology` purpose 并重钉。
fn catalog_stream(seed: WorldSeed, scale: Scale) -> RngStream {
    RngStream::new(RngKey::from_parts(
        seed.get(),
        SYSTEM_WORLD_GENERATION,
        seed_entity(scale.level(), 0),
        GENERATION_TICK,
        Purpose::Fate,
        0,
    ))
}

/// 抽一次宇宙时：在锚点表覆盖的区间里均匀取一个整千纪年。
///
/// 均匀取而不是「按宇宙时加权」：本仓没有「世界处在哪个宇宙时刻更可能」的先验，均匀是
/// 唯一不往世界里偷偷塞分布的选法。区间是 `[最年轻锚点, 今日]`。
fn draw_age_kyr(stream: &mut RngStream) -> Result<i64, GenError> {
    let youngest = COSMIC_TIME_ANCHORS[COSMIC_TIME_ANCHORS.len() - 1].age_kyr;
    let today = COSMIC_TIME_ANCHORS[0].age_kyr;
    let span = u32::try_from(today - youngest).map_err(|_| GenError::Invariant {
        layer: Layer::MetaPhysics,
        rule: "the anchor table spans less than u32::MAX kilo-years",
    })?;
    let offset = stream.next_u32_below(span)?;
    Ok(youngest + i64::from(offset))
}

/// 按 [`HALO_MASS_QUANTILES`] 抽一个晕质量（单位 10⁶ M☉）。
///
/// 累加整数权重直到越过抽样点——没有浮点、没有除法误差，同一个种子两次得到同一个质量。
fn draw_halo_mass(stream: &mut RngStream) -> Result<u32, GenError> {
    let point = stream.next_u32_below(HALO_MASS_WEIGHT_TOTAL)?;
    let mut running = 0_u32;
    for quantile in &HALO_MASS_QUANTILES {
        running = running.saturating_add(quantile.weight);
        if point < running {
            return Ok(quantile.mass_million_solar);
        }
    }
    Ok(HALO_MASS_QUANTILES[HALO_MASS_QUANTILES.len() - 1].mass_million_solar)
}
