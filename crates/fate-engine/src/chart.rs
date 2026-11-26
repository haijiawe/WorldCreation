//! 冻结的数据契约：`BirthInput` / `FateChart` / `BaziChart` / `Pillar` / `ZiweiChart` / `Palace`。
//!
//! 字段名与顺序严格照抄 `jobs/JOB-0010-fate-engine/contract.md` §5，不得改动。
//!
//! 序列化：所有命盘类型派生 [`serde::Serialize`]（确定性字节可直接用 postcard/bincode
//! 等编码器做逐字节比较）。**不**派生 `Deserialize`——[`Palace`] 的
//! `name: &'static str` / `stars: Vec<&'static str>` 无法从字节流反序列化到 `'static`；
//! 契约 §5 只要求「同一输入 100 次字节全等」，本条不构成缺口。

use serde::Serialize;
use world_domain::{LocalDateTime, WorldClock, WorldId};

use crate::constants::{
    BRANCH_COUNT, EARTHLY_BRANCHES, ELEMENT_COUNT, ELEMENT_NAMES, HEAVENLY_STEMS, STEM_COUNT,
};

/// 出生输入（契约 §5，字段顺序冻结）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct BirthInput {
    /// 命主所属世界。
    pub world_id: WorldId,
    /// 世界历本地时刻；`day_of_year` 为 0 基。
    pub local: LocalDateTime,
    /// 该世界的时钟参数（决定一天多少小时、一年多少天、时区偏移）。
    pub clock: WorldClock,
    /// 东经毫度：`[-180_000, 180_000]`，东正西负。
    pub longitude_east_milli: i32,
    /// 北纬毫度：`[-90_000, 90_000]`，北正南负。
    pub latitude_north_milli: i32,
}

/// 命盘整体（契约 §5）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FateChart {
    /// 计算所用的输入原样回填。
    pub input: BirthInput,
    /// 八字四柱 + 五行计数。
    pub bazi: BaziChart,
    /// 紫微十二宫；日历无法安置出生时辰时为 `None`。
    pub ziwei: Option<ZiweiChart>,
}

/// 一柱干支。`stem` 为天干编码（0=甲..9=癸），`branch` 为地支编码（0=子..11=亥）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct Pillar {
    /// 天干编码，`0..STEM_COUNT`。
    pub stem: u8,
    /// 地支编码，`0..BRANCH_COUNT`。
    pub branch: u8,
}

impl Pillar {
    /// 由天干/地支编码构造；编码越界返回 `None`。
    pub const fn new(stem: u8, branch: u8) -> Option<Self> {
        if (stem as usize) < STEM_COUNT && (branch as usize) < BRANCH_COUNT {
            Some(Self { stem, branch })
        } else {
            None
        }
    }

    /// 天干名（如 `"甲"`）；编码越界返回 `"?"`。
    pub fn stem_name(&self) -> &'static str {
        HEAVENLY_STEMS
            .get(usize::from(self.stem))
            .copied()
            .unwrap_or("?")
    }

    /// 地支名（如 `"子"`）；编码越界返回 `"?"`。
    pub fn branch_name(&self) -> &'static str {
        EARTHLY_BRANCHES
            .get(usize::from(self.branch))
            .copied()
            .unwrap_or("?")
    }

    /// `(天干名, 地支名)`。
    pub fn as_str(&self) -> (&'static str, &'static str) {
        (self.stem_name(), self.branch_name())
    }

    /// 干支连写（如 `"甲子"`）。
    pub fn to_gz(&self) -> String {
        let mut out = String::with_capacity(6);
        out.push_str(self.stem_name());
        out.push_str(self.branch_name());
        out
    }
}

impl std::fmt::Display for Pillar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.stem_name())?;
        f.write_str(self.branch_name())
    }
}

/// 八字（契约 §5）：四柱 + 五行计数。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BaziChart {
    /// 年柱（立春换年）。
    pub year_pillar: Pillar,
    /// 月柱（节令月，立春起寅）。
    pub month_pillar: Pillar,
    /// 日柱（23:00 后按次日，`ziRule = standard`）。
    pub day_pillar: Pillar,
    /// 时柱（五鼠遁）。
    pub hour_pillar: Pillar,
    /// 五行计数，顺序固定为 **木、火、土、金、水**；口径为「四柱干支本气各计 1」，
    /// 因此总和恒为 8（见 [`crate::constants::ELEMENT_NAMES`]）。
    pub element_counts: [u16; ELEMENT_COUNT],
}

impl BaziChart {
    /// 四柱数组，顺序为年月日时。
    pub const fn pillars(&self) -> [Pillar; 4] {
        [
            self.year_pillar,
            self.month_pillar,
            self.day_pillar,
            self.hour_pillar,
        ]
    }

    /// 四柱干支连写，例如 `"癸巳 甲子 丁酉 甲辰"`。
    pub fn to_gz_string(&self) -> String {
        let mut out = String::with_capacity(4 * 6 + 3);
        for (index, pillar) in self.pillars().iter().enumerate() {
            if index > 0 {
                out.push(' ');
            }
            out.push_str(pillar.stem_name());
            out.push_str(pillar.branch_name());
        }
        out
    }

    /// 某个五行的计数（0 木、1 火、2 土、3 金、4 水）。
    pub fn element_count(&self, element: u8) -> Option<u16> {
        self.element_counts.get(usize::from(element)).copied()
    }

    /// 五行计数中最多的元素（并列时取编码更小者，保证确定性）。
    pub fn dominant_element(&self) -> Option<&'static str> {
        let mut best: Option<(usize, u16)> = None;
        for (index, count) in self.element_counts.iter().enumerate() {
            match best {
                Some((_, best_count)) if *count <= best_count => {}
                _ => best = Some((index, *count)),
            }
        }
        best.and_then(|(index, _)| ELEMENT_NAMES.get(index).copied())
    }
}

/// 紫微斗数命盘（契约 §5）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ZiweiChart {
    /// 十二宫，长度恒为 12，索引 0 为命宫。
    pub palaces: Vec<Palace>,
    /// 身宫所在宫位在 [`Self::palaces`] 中的索引，`0..=11`。
    pub body_palace: u8,
}

/// 一宫（契约 §5）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Palace {
    /// 宫位序号，`0..=11`，0 = 命宫。
    pub index: u8,
    /// 宫名，取自 [`crate::constants::PALACE_NAMES`]。
    pub name: &'static str,
    /// 落在本宫的**主星**名（紫微星系 6 + 天府星系 8），按布星顺序排列。
    pub stars: Vec<&'static str>,
}

impl Palace {
    /// 本宫是否身宫。
    pub fn is_body_palace(&self, chart: &ZiweiChart) -> bool {
        chart.body_palace == self.index
    }
}

/// 十二宫长度常量，便于断言。
pub const PALACE_COUNT: usize = BRANCH_COUNT;
