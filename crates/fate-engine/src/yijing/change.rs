//! 变卦与变易链：从本卦 + 动爻推出之卦，并按纪元演化。
//!
//! 本模块是旧 `packages/fate-core/src/world/yijing/worldHexagram.ts:60-133` 的确定性移植：
//!
//! | 本模块 | 旧工程 |
//! |---|---|
//! | [`HexagramReading::transformed_index`](super::HexagramReading::transformed_index) | `buildReading` 的 `transformedIndex`（`YijingSystem.ts:60-101`） |
//! | [`primal_hex_evolution`] | `primalHexEvolution`（`worldHexagram.ts:78-101`） |
//! | [`era_hexagram_at`] | `eraHexagramAt`（`worldHexagram.ts:107-113`） |
//! | [`situation_verdict`] | `situationVerdict`（`worldHexagram.ts:119-133`） |
//!
//! # 之卦的定义（与旧工程一致）
//!
//! 之卦 = **一次性翻转全部动爻**后得到的那一卦。旧 `buildReading` 是
//! 「复制 `yangArr`、把每个动爻位取反、再反查卦序」，因此之卦与本卦之间
//! 只差在动爻位上——不存在「先变一爻、再变一爻」的中间卦。变易链（[`primal_hex_evolution`]）
//! 才是一条累积翻转的路径：链上第 `k` 环 = 本卦翻转前 `k` 个动爻（按爻位升序）。
//!
//! 六爻全静时没有之卦：旧 `transformedIndex` 是 `null`，本实现是 [`None`]，
//! 链长退化为 1（只有本卦）。
//!
//! # 确定性
//!
//! 全部是整数与查表：没有 `f64`、没有随机源、没有 IO、没有时钟。同一
//! [`HexagramReading`] 恒得同一条链（`Vec` 长度 = `changing_count + 1`，
//! 无 `HashMap` 迭代序）。

use super::{HexagramReading, hexagram_of_lines};

/// 变易链的最大长度：本卦 + 最多 6 个动爻。
pub const ERA_CHAIN_MAX: usize = 7;

/// 变易链上的一环（旧 `EraHexagram`，`worldHexagram.ts:19-24`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EraHexagram {
    /// 纪元序号：`0` = 本卦，`1..=changing_count` = 累积翻转后的卦。
    pub era: u8,
    /// 该纪元的文王序，`1..=64`。
    pub index: u8,
    /// 进入本纪元时翻转的那一爻（爻位 `1..=6`）；本卦为 [`None`]。
    pub changed_line: Option<u8>,
}

/// 本卦 → 变易链（旧 `primalHexEvolution`）。
///
/// 链首恒为本卦（`changed_line == None`），其后按动爻位**升序**逐爻累积翻转：
/// 第 `k` 环是「本卦翻转前 `k` 个动爻」。因此：
///
/// * 六爻全静 → 链长 1，只有本卦；
/// * 链长恒等于 `changing_count + 1`；
/// * 链尾恒等于 [`HexagramReading::transformed_index`]（之卦）。
///
/// # 例子
///
/// ```text
/// 乾为天（六爻皆阳）+ 二爻动 → 链：乾(本卦) → 天火同人(之卦)
/// ```
#[must_use]
pub fn primal_hex_evolution(reading: &HexagramReading) -> Vec<EraHexagram> {
    let mut chain = Vec::with_capacity(usize::from(reading.changing_count) + 1);
    chain.push(EraHexagram {
        era: 0,
        index: reading.primary_index,
        changed_line: None,
    });

    // 累积翻转：每一环都在上一环的基础上再翻一爻（旧实现是就地改 `yangArr`）。
    let mut cursor = [false; 6];
    for (offset, line) in reading.lines.iter().enumerate() {
        cursor[offset] = line.yang;
    }
    for (slot, position) in reading.changing_lines[..usize::from(reading.changing_count)]
        .iter()
        .enumerate()
    {
        let position = *position;
        cursor[position as usize - 1] = !cursor[position as usize - 1];
        chain.push(EraHexagram {
            era: u8::try_from(slot + 1).expect("动爻最多 6 个，纪元序号必可放进 u8"),
            index: hexagram_of_lines(cursor),
            changed_line: Some(position),
        });
    }
    chain
}

/// 取变易链上第 `era` 环（旧 `eraHexagramAt`）。
///
/// 越界**夹取**到链首/链尾（旧实现 `Math.max(0, Math.min(len - 1, floor(era)))`），
/// 不 panic、不报错。
///
/// 与旧实现的差异：旧接口的 `era` 是 `f64`（内部 `Math.floor`），本实现是 `i64`。
/// 整数纪元的取值与旧实现逐位等价；旧 API 允许的小数纪元（如 `1.7` → 第 1 环）
/// 在本实现里由调用方先取整表达。
#[must_use]
pub fn era_hexagram_at(reading: &HexagramReading, era: i64) -> EraHexagram {
    let chain = primal_hex_evolution(reading);
    let last = i64::try_from(chain.len() - 1).expect("链长最大 7，必可放进 i64");
    let index = usize::try_from(era.clamp(0, last)).expect("夹取后必为非负");
    chain[index]
}

/// 时局与本卦变易链的关系（旧 `situationVerdict` 的 `kind`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SituationKind {
    /// 合道：时局就是本卦（链首）。
    Harmonious,
    /// 变易已至：时局落在链上第 1 环或之后（即已经变过）。
    ChangingArrived,
    /// 乖离：时局不在本卦的变易链上。
    Divergent,
    /// 无卦：本卦或时局缺一。
    NoHexagram,
}

/// 一次时局判定的结构化结果。
///
/// 与旧实现的差异：旧 `situationVerdict` 返回 `{ kind, note }`，`note` 是中文展示句。
/// 本实现只返回结构化的 [`SituationKind`] 与命中纪元，句子由调用方渲染——
/// 把展示文案钉进纯函数内核会让「改文案」变成行为变更。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SituationVerdict {
    /// 判定类别。
    pub kind: SituationKind,
    /// 时局在变易链上的纪元（`0` = 本卦）；仅在 [`SituationKind::Harmonious`] /
    /// [`SituationKind::ChangingArrived`] 时为 [`Some`]。
    pub era: Option<u8>,
    /// 时局的文王序（缺卦时为 [`None`]）。
    pub situation_index: Option<u8>,
}

/// 判定时局是否在本卦的变易链上（旧 `situationVerdict`）。
///
/// 规则（逐条照抄旧实现）：
///
/// 1. 本卦或时局任一为空 → [`SituationKind::NoHexagram`]；
/// 2. 时局卦序 == 链首卦序 → [`SituationKind::Harmonious`]（`era = 0`）；
/// 3. 时局卦序在链上第 `k >= 1` 环 → [`SituationKind::ChangingArrived`]（`era = k`）；
/// 4. 否则 → [`SituationKind::Divergent`]。
///
/// 若同一卦序在链上出现多次（可能：翻转不同爻位落回同一卦），取**首个**命中的纪元。
#[must_use]
pub fn situation_verdict(
    situation: Option<&HexagramReading>,
    primal: Option<&HexagramReading>,
) -> SituationVerdict {
    let (Some(situation), Some(primal)) = (situation, primal) else {
        return SituationVerdict {
            kind: SituationKind::NoHexagram,
            era: None,
            situation_index: situation.map(|s| s.primary_index),
        };
    };

    let chain = primal_hex_evolution(primal);
    for link in &chain {
        if link.index == situation.primary_index {
            return SituationVerdict {
                kind: if link.era == 0 {
                    SituationKind::Harmonious
                } else {
                    SituationKind::ChangingArrived
                },
                era: Some(link.era),
                situation_index: Some(situation.primary_index),
            };
        }
    }
    SituationVerdict {
        kind: SituationKind::Divergent,
        era: None,
        situation_index: Some(situation.primary_index),
    }
}
