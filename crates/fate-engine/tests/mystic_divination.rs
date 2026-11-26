//! CAP-071「预言占卜」——验收点「占卜结果可复现」（docs/06 原文「预言不篡改历史」见
//! `tests/mystic_history.rs`）。
//!
//! 「可复现」的判据写死在这里：
//!
//! * 同一 `(seed, moment, question)` 连算 100 次，`to_canonical_bytes()` **逐字节相同**；
//! * 结果对三个输入分量**全部敏感**：改年/月/日/时、改问事类/问者/对象/tick，
//!   派生种子都会变——否则「时刻」在这些分量上等于没参与推导；
//! * 规范编码定长 77 字节，且把输入原样回传（回放只需这一串字节）。

mod mystic_support;

use fate_engine::mystic::divination::{
    CONFIDENCE_PER_CHANGING_BP, CONFIDENCE_QUIET_BP, DivinationErrorCode, DivinationQuestion,
    DivinationReading, ElementRelation, Omen, QuestionKind, divine, element_relation,
};
use fate_engine::yijing::CastMoment;
use mystic_support::assert_all_codes_reachable;

/// 参考时刻：2026-05-17 14 时。
fn reference_moment() -> CastMoment {
    CastMoment::new(2026, 5, 17, 14)
}

/// 参考问卜。
fn reference_question() -> DivinationQuestion {
    DivinationQuestion::new(QuestionKind::Providence, 11, 22, 1_000)
}

#[test]
fn same_inputs_are_byte_identical_over_100_rounds() {
    let moments = [
        reference_moment(),
        CastMoment::new(1, 1, 1, 0),
        CastMoment::new(1999, 12, 31, 23),
        CastMoment::new(9_999, 6, 15, 6),
    ];
    let questions = [
        reference_question(),
        DivinationQuestion::new(QuestionKind::Marriage, 7, 7, 0),
        DivinationQuestion::new(QuestionKind::Harvest, 3, 4, u64::MAX),
    ];

    for seed in [0u64, 1, 2, 7, 41, 20_241_116, u64::MAX] {
        for moment in moments {
            for question in questions {
                let baseline = divine(seed, &moment, &question).expect("合法输入必须可占");
                let bytes = baseline.to_canonical_bytes();
                for round in 0..100 {
                    let again = divine(seed, &moment, &question).expect("同一输入必须仍可占");
                    assert_eq!(
                        again.to_canonical_bytes(),
                        bytes,
                        "seed = {seed}, moment = ({}, {}, {}, {}), question = ({}), 第 {round} 轮不是逐字节相同",
                        moment.year,
                        moment.month,
                        moment.day,
                        moment.hour,
                        question.kind.as_str(),
                    );
                }
            }
        }
    }
}

#[test]
fn canonical_bytes_are_fixed_length_and_echo_the_inputs() {
    let seed = 12_345u64;
    let moment = reference_moment();
    let question = reference_question();
    let reading = divine(seed, &moment, &question).expect("合法输入");

    let bytes = reading.to_canonical_bytes();
    assert_eq!(
        bytes.len(),
        DivinationReading::CANONICAL_BYTES,
        "规范编码必须定长"
    );
    assert_eq!(DivinationReading::CANONICAL_BYTES, 77);
    assert_eq!(bytes[0..8], seed.to_le_bytes(), "0..8 是原样回传的 seed");

    assert_eq!(reading.seed, seed);
    assert_eq!(reading.moment, moment, "时刻必须原样回传");
    assert_eq!(reading.question, question, "问卜必须原样回传");
    assert_eq!(
        reading.hexagram.seed, reading.derived_seed,
        "起卦用的必须是派生种子，否则回放对不上"
    );

    // 同一份读数重编码两次也必须一样（编码本身是纯函数）。
    assert_eq!(reading.to_canonical_bytes(), bytes);
}

#[test]
fn every_input_component_changes_the_derived_seed() {
    let seed = 7u64;
    let moment = reference_moment();
    let question = reference_question();
    let baseline = divine(seed, &moment, &question).expect("合法输入");

    let mut candidates: Vec<(&str, DivinationReading)> = Vec::new();
    for (label, changed) in [
        (
            "year",
            CastMoment::new(moment.year + 1, moment.month, moment.day, moment.hour),
        ),
        (
            "month",
            CastMoment::new(moment.year, moment.month + 1, moment.day, moment.hour),
        ),
        (
            "day",
            CastMoment::new(moment.year, moment.month, moment.day + 1, moment.hour),
        ),
        (
            "hour",
            CastMoment::new(moment.year, moment.month, moment.day, moment.hour + 1),
        ),
    ] {
        candidates.push((label, divine(seed, &changed, &question).expect("合法输入")));
    }
    for kind in QuestionKind::ALL {
        if kind == question.kind {
            // 基准本身就是 Providence，跳过它自己。
            continue;
        }
        let changed =
            DivinationQuestion::new(kind, question.asker, question.subject, question.tick);
        candidates.push((
            kind.as_str(),
            divine(seed, &moment, &changed).expect("合法输入"),
        ));
    }
    for (label, changed) in [
        (
            "asker",
            DivinationQuestion::new(
                question.kind,
                question.asker + 1,
                question.subject,
                question.tick,
            ),
        ),
        (
            "subject",
            DivinationQuestion::new(
                question.kind,
                question.asker,
                question.subject + 1,
                question.tick,
            ),
        ),
        (
            "tick",
            DivinationQuestion::new(
                question.kind,
                question.asker,
                question.subject,
                question.tick + 1,
            ),
        ),
    ] {
        candidates.push((label, divine(seed, &moment, &changed).expect("合法输入")));
    }

    for (label, reading) in candidates {
        assert_ne!(
            reading.derived_seed, baseline.derived_seed,
            "改动 {label} 之后派生种子没变——该分量在这些取值上等于没参与推导",
        );
        assert_ne!(
            reading.to_canonical_bytes(),
            baseline.to_canonical_bytes(),
            "改动 {label} 之后规范字节没变",
        );
    }

    // 换 seed 也必须变。
    let other_seed = divine(seed + 1, &moment, &question).expect("合法输入");
    assert_ne!(other_seed.derived_seed, baseline.derived_seed);
}

#[test]
fn invalid_moments_and_questions_are_rejected() {
    let question = reference_question();
    let mut seen = Vec::new();

    for moment in [
        CastMoment::new(0, 1, 1, 0),
        CastMoment::new(2026, 0, 1, 0),
        CastMoment::new(2026, 13, 1, 0),
        CastMoment::new(2026, 1, 0, 0),
        CastMoment::new(2026, 1, 32, 0),
        CastMoment::new(2026, 1, 1, -1),
        CastMoment::new(2026, 1, 1, 24),
    ] {
        let err = divine(1, &moment, &question).unwrap_err();
        seen.push(err.code());
        assert_eq!(err.code(), DivinationErrorCode::InvalidMoment);
    }

    let nobody = DivinationQuestion::new(QuestionKind::Illness, 0, 5, 1);
    let err = divine(1, &reference_moment(), &nobody).unwrap_err();
    seen.push(err.code());
    assert_eq!(err.code(), DivinationErrorCode::InvalidQuestion);

    // 边界上的合法值必须被接受（否则「越界」判据是错的）。
    for moment in [
        CastMoment::new(1, 1, 1, 0),
        CastMoment::new(2026, 12, 31, 23),
        CastMoment::new(-44, 2, 28, 12),
    ] {
        divine(1, &moment, &question).expect("边界内的时刻必须合法");
    }

    assert_all_codes_reachable("divination_", &seen, &DivinationErrorCode::ALL);
}

#[test]
fn element_relation_follows_the_wuxing_cycle() {
    for from in 0..5u8 {
        let produces = (from + 1) % 5;
        let produced_by = (from + 4) % 5;
        let controls = (from + 2) % 5;
        let controlled_by = (from + 3) % 5;
        assert_eq!(element_relation(from, from), ElementRelation::Same);
        assert_eq!(
            element_relation(from, produces),
            ElementRelation::Produces,
            "木→火→土→金→水→木：{from} 生 {produces}",
        );
        assert_eq!(
            element_relation(from, produced_by),
            ElementRelation::ProducedBy,
            "{from} 被 {produced_by} 生",
        );
        assert_eq!(
            element_relation(from, controls),
            ElementRelation::Controls,
            "木克土：{from} 克 {controls}",
        );
        assert_eq!(
            element_relation(from, controlled_by),
            ElementRelation::ControlledBy,
            "{from} 被 {controlled_by} 克",
        );
    }

    // 越界输入按模归约：0..5 之外的元素序号不该 panic。
    assert_eq!(element_relation(5, 0), ElementRelation::Same);
    assert_eq!(element_relation(u8::MAX, u8::MAX), ElementRelation::Same);

    // 五种关系全部可达（目录自检）。
    let mut reached: Vec<ElementRelation> = Vec::new();
    for from in 0..5u8 {
        for to in 0..5u8 {
            reached.push(element_relation(from, to));
        }
    }
    reached.sort();
    reached.dedup();
    assert_eq!(reached, ElementRelation::ALL.to_vec());
}

#[test]
fn omen_and_odds_are_a_pure_lookup_on_the_relation() {
    for relation in ElementRelation::ALL {
        assert!(!relation.as_str().is_empty());
        assert_eq!(
            relation.omen(),
            match relation {
                ElementRelation::Produces => Omen::Auspicious,
                ElementRelation::Same | ElementRelation::ProducedBy => Omen::Neutral,
                ElementRelation::Controls | ElementRelation::ControlledBy => Omen::Inauspicious,
            }
        );
        let odds = relation.outcome_bp();
        assert!(odds <= 10_000, "bp 不能超过 10000：{odds}");
        assert!(odds >= 2_500, "最逆的一档是 2500：{odds}");
    }

    assert_eq!(ElementRelation::ALL.len(), 5);
    assert_eq!(Omen::ALL.len(), 3);
    for omen in Omen::ALL {
        assert!(!omen.as_str().is_empty());
        assert!(!omen.name_zh().is_empty());
    }
}

#[test]
fn reading_fields_agree_with_each_other() {
    for seed in 0..64u64 {
        let reading = divine(seed, &reference_moment(), &reference_question()).expect("合法输入");
        assert_eq!(reading.omen, reading.relation.omen(), "占断必须由关系推出");
        assert_eq!(
            reading.outcome_bp,
            reading.relation.outcome_bp(),
            "概率必须由关系推出"
        );
        assert_eq!(
            reading.relation,
            element_relation(
                reading.hexagram.primary_element,
                reading.question.kind.element()
            ),
            "关系必须正好是「卦之五行 vs 问事五行」",
        );
        let changing = u32::from(reading.hexagram.changing_count);
        assert_eq!(
            reading.confidence_bp,
            CONFIDENCE_QUIET_BP.saturating_sub(CONFIDENCE_PER_CHANGING_BP * changing),
            "清晰度必须由动爻数推出",
        );
        assert!(reading.confidence_bp <= CONFIDENCE_QUIET_BP);
    }
}

#[test]
fn every_question_kind_maps_to_a_valid_element() {
    for kind in QuestionKind::ALL {
        assert!(!kind.as_str().is_empty());
        assert!(
            kind.element() < 5,
            "问事类 {} 的五行序号 {} 越界",
            kind.as_str(),
            kind.element()
        );
    }
    let mut elements: Vec<u8> = QuestionKind::ALL
        .iter()
        .map(|kind| kind.element())
        .collect();
    elements.sort_unstable();
    elements.dedup();
    assert!(
        elements.len() >= 4,
        "六类问事至少要覆盖四种五行，否则关系表退化"
    );
}
