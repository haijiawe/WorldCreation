//! CAP-072「历史神化」+ CAP-071「预言」——验收点「历史事实不可（静默）改写」。
//!
//! 这条判据分三层证明：
//!
//! 1. **结构层**：`Chronicle` 的事实只能经 `record_fact` 追加，没有任何 `&mut` 通道；
//!    本测试把事实快照与指纹钉住，追加 100 条神化后逐字段比对。
//! 2. **审计层**：每条神话 / 预言带一份 `FactEcho`；`audit()` 逐条比对，不一致即
//!    `FactRewritten`。变异④把 `audit()` 掏空成 `Ok(())`，本文件的
//!    `audit_detects_a_rewritten_fact` 就会红。
//! 3. **载入层**：`from_parts` 是唯一的持久化重建入口，它把全部不变式重验一遍。

mod mystic_support;

use fate_engine::mystic::history::{
    Chronicle, FactEcho, HistoricalFact, HistoryErrorCode, Impact, MAX_FACTS, MAX_MYTHS,
    MAX_PROPHECIES, MAX_TEXT_BYTES, MythRecord, MythicEvent, ProphecyRecord,
};
use mystic_support::assert_all_codes_reachable;

fn fact(id: u64, tick: u64, event: MythicEvent, impact: Impact) -> HistoricalFact {
    HistoricalFact {
        id,
        tick,
        event,
        impact,
    }
}

/// 一册有 20 条事实的史册（id = 1..=20，tick = id * 10）。
fn seeded_chronicle(entries: u64) -> Chronicle {
    let mut chronicle = Chronicle::new();
    for index in 0..entries {
        let id = index + 1;
        chronicle
            .record_fact(fact(
                id,
                id * 10,
                MythicEvent::ALL[usize::try_from(index).expect("小序号") % MythicEvent::ALL.len()],
                Impact::ALL[usize::try_from(index).expect("小序号") % Impact::ALL.len()],
            ))
            .expect("合法事实");
    }
    chronicle
}

#[test]
fn facts_are_append_only_and_myths_never_touch_them() {
    let mut chronicle = seeded_chronicle(20);
    assert_eq!(chronicle.fact_count(), 20);

    let snapshot: Vec<HistoricalFact> = chronicle.facts().to_vec();
    let digest = chronicle.facts_digest();
    assert_ne!(digest, 0, "指纹必须反映事实内容");

    for index in 1..=20u64 {
        let myth = chronicle
            .apotheosize(index, "传说", 1_000 + index)
            .expect("既有事实可以神化");
        assert_eq!(myth.fact_id, index);
        let prophecy = chronicle
            .prophesy(index, "预言", 2_000 + index, 7)
            .expect("既有事实可以有预言");
        assert_eq!(prophecy.fact_id, index);
    }

    assert_eq!(chronicle.myth_count(), 20);
    assert_eq!(chronicle.prophecy_count(), 20);
    assert_eq!(
        chronicle.facts(),
        snapshot.as_slice(),
        "追加 20 条神化 + 20 条预言之后，事实必须逐字段不变"
    );
    assert_eq!(chronicle.fact_count(), 20, "神化不得新增事实");
    assert_eq!(
        chronicle.facts_digest(),
        digest,
        "事实指纹必须不变——神话层与预言层不参与指纹，正好用来证明它没被动过"
    );
    chronicle.audit().expect("原样追加之后审计必须通过");
}

#[test]
fn audit_detects_a_rewritten_fact() {
    let truth = fact(7, 10, MythicEvent::Battle, Impact::Major);
    let myth = MythRecord {
        fact_id: 7,
        title: "七战".to_owned(),
        tick: 11,
        echo: FactEcho::of(&truth),
    };
    let prophecy = ProphecyRecord {
        fact_id: 7,
        text: "七战将起".to_owned(),
        tick: 9,
        prophet: 3,
        echo: FactEcho::of(&truth),
    };

    // 先确认「没改过的」能载入。
    Chronicle::from_parts(vec![truth], vec![myth.clone()], vec![prophecy.clone()])
        .expect("一致的三份切片必须能载入");

    // ① 神话回声被改（disk 上有人动了 echo）。
    let mut tampered_myth = myth.clone();
    tampered_myth.echo.tick = 99;
    let err = Chronicle::from_parts(vec![truth], vec![tampered_myth], Vec::new()).unwrap_err();
    assert_eq!(
        err.code(),
        HistoryErrorCode::FactRewritten,
        "echo 与事实不一致必须被抓：{}",
        err
    );
    assert!(err.to_string().contains('7'), "错误必须点名事实 id：{err}");

    // ② 影响面被降级（把灾变记成小事，是「静默改写」的典型形态）。
    let mut downgraded = myth.clone();
    downgraded.echo.impact = Impact::Minor;
    assert_eq!(
        Chronicle::from_parts(vec![truth], vec![downgraded], Vec::new())
            .unwrap_err()
            .code(),
        HistoryErrorCode::FactRewritten,
    );

    // ③ 反过来：事实本身被改（tick 从 10 改成 1000），回声还停在旧值。
    let rewritten = HistoricalFact {
        tick: 1_000,
        ..truth
    };
    assert_eq!(
        Chronicle::from_parts(vec![rewritten], vec![myth], Vec::new())
            .unwrap_err()
            .code(),
        HistoryErrorCode::FactRewritten,
        "改写事实一侧同样必须被抓",
    );

    // ④ 预言侧也走同一条审计。
    let mut tampered_prophecy = prophecy;
    tampered_prophecy.echo.event = MythicEvent::Usurpation;
    assert_eq!(
        Chronicle::from_parts(vec![truth], Vec::new(), vec![tampered_prophecy])
            .unwrap_err()
            .code(),
        HistoryErrorCode::FactRewritten,
    );
}

#[test]
fn from_parts_rejects_every_persistence_defect() {
    let truth = fact(1, 10, MythicEvent::Battle, Impact::Major);
    let good_myth = MythRecord {
        fact_id: 1,
        title: "一战".to_owned(),
        tick: 11,
        echo: FactEcho::of(&truth),
    };
    let good_prophecy = ProphecyRecord {
        fact_id: 1,
        text: "一战".to_owned(),
        tick: 9,
        prophet: 1,
        echo: FactEcho::of(&truth),
    };

    // 容量三项。
    let too_many_facts: Vec<HistoricalFact> = (0..=MAX_FACTS as u64)
        .map(|id| fact(id, id, MythicEvent::Battle, Impact::Minor))
        .collect();
    assert_eq!(
        Chronicle::from_parts(too_many_facts, Vec::new(), Vec::new())
            .unwrap_err()
            .code(),
        HistoryErrorCode::ChronicleFull,
    );

    let too_many_myths: Vec<MythRecord> = (0..=MAX_MYTHS as u64)
        .map(|fact_id| MythRecord {
            fact_id,
            title: "传说".to_owned(),
            tick: 0,
            echo: FactEcho::of(&truth),
        })
        .collect();
    assert_eq!(
        Chronicle::from_parts(Vec::new(), too_many_myths, Vec::new())
            .unwrap_err()
            .code(),
        HistoryErrorCode::MythCapReached,
        "容量检查在审计之前，所以神话可以指向不存在的事实",
    );

    let too_many_prophecies: Vec<ProphecyRecord> = (0..=MAX_PROPHECIES as u64)
        .map(|fact_id| ProphecyRecord {
            fact_id,
            text: "预言".to_owned(),
            tick: 0,
            prophet: 1,
            echo: FactEcho::of(&truth),
        })
        .collect();
    assert_eq!(
        Chronicle::from_parts(Vec::new(), Vec::new(), too_many_prophecies)
            .unwrap_err()
            .code(),
        HistoryErrorCode::ProphecyCapReached,
    );

    // 事实层：id 重复、tick 倒退。
    assert_eq!(
        Chronicle::from_parts(vec![truth, truth], Vec::new(), Vec::new())
            .unwrap_err()
            .code(),
        HistoryErrorCode::DuplicateFact,
    );
    assert_eq!(
        Chronicle::from_parts(
            vec![
                fact(1, 10, MythicEvent::Battle, Impact::Major),
                fact(2, 9, MythicEvent::Battle, Impact::Major)
            ],
            Vec::new(),
            Vec::new(),
        )
        .unwrap_err()
        .code(),
        HistoryErrorCode::TickWentBackwards,
    );

    // 神话层：重复、空文本、超长文本。
    assert_eq!(
        Chronicle::from_parts(
            vec![truth],
            vec![good_myth.clone(), good_myth.clone()],
            Vec::new(),
        )
        .unwrap_err()
        .code(),
        HistoryErrorCode::DuplicateMyth,
    );
    assert_eq!(
        Chronicle::from_parts(
            vec![truth],
            vec![MythRecord {
                title: "   ".to_owned(),
                ..good_myth.clone()
            }],
            Vec::new(),
        )
        .unwrap_err()
        .code(),
        HistoryErrorCode::TextEmpty,
    );
    assert_eq!(
        Chronicle::from_parts(
            vec![truth],
            vec![MythRecord {
                title: "长".repeat(MAX_TEXT_BYTES + 1),
                ..good_myth
            }],
            Vec::new(),
        )
        .unwrap_err()
        .code(),
        HistoryErrorCode::TextTooLong,
    );

    // 预言层：重复。
    assert_eq!(
        Chronicle::from_parts(
            vec![truth],
            Vec::new(),
            vec![good_prophecy.clone(), good_prophecy.clone()],
        )
        .unwrap_err()
        .code(),
        HistoryErrorCode::DuplicateProphecy,
    );

    // 引用不存在的事实。
    assert_eq!(
        Chronicle::from_parts(
            vec![truth],
            vec![MythRecord {
                fact_id: 999,
                ..MythRecord {
                    fact_id: 1,
                    title: "传说".to_owned(),
                    tick: 1,
                    echo: FactEcho::of(&truth),
                }
            }],
            Vec::new(),
        )
        .unwrap_err()
        .code(),
        HistoryErrorCode::UnknownFact,
    );
    assert_eq!(
        Chronicle::from_parts(
            Vec::new(),
            Vec::new(),
            vec![ProphecyRecord {
                fact_id: 999,
                text: "预言".to_owned(),
                tick: 1,
                prophet: 1,
                echo: FactEcho::of(&truth),
            }],
        )
        .unwrap_err()
        .code(),
        HistoryErrorCode::UnknownFact,
    );
}

#[test]
fn record_fact_rejects_duplicate_ids_and_backwards_ticks() {
    let mut chronicle = Chronicle::new();
    chronicle
        .record_fact(fact(1, 100, MythicEvent::Battle, Impact::Major))
        .expect("首条");

    assert_eq!(
        chronicle
            .record_fact(fact(1, 200, MythicEvent::Battle, Impact::Major))
            .unwrap_err()
            .code(),
        HistoryErrorCode::DuplicateFact,
        "同一 id 再入册是「改写」的变形，必须拒收",
    );
    assert_eq!(
        chronicle
            .record_fact(fact(2, 99, MythicEvent::Battle, Impact::Major))
            .unwrap_err()
            .code(),
        HistoryErrorCode::TickWentBackwards,
    );
    chronicle
        .record_fact(fact(2, 100, MythicEvent::Battle, Impact::Major))
        .expect("同 tick 的新事实允许");
    assert_eq!(chronicle.fact_count(), 2);
}

#[test]
fn apotheosize_and_prophesy_gates() {
    let mut chronicle = seeded_chronicle(3);

    let err = chronicle
        .apotheosize(99, "传说", 1)
        .expect_err("不存在的事实");
    assert_eq!(err.code(), HistoryErrorCode::UnknownFact);
    assert!(err.to_string().contains("99"));

    assert_eq!(
        chronicle.apotheosize(1, " ", 1).unwrap_err().code(),
        HistoryErrorCode::TextEmpty,
    );
    assert_eq!(
        chronicle
            .apotheosize(1, &"长".repeat(MAX_TEXT_BYTES + 1), 1)
            .unwrap_err()
            .code(),
        HistoryErrorCode::TextTooLong,
    );

    chronicle.apotheosize(1, "传说", 1).expect("首次神化");
    assert_eq!(
        chronicle.apotheosize(1, "又一次", 2).unwrap_err().code(),
        HistoryErrorCode::DuplicateMyth,
        "同一事实只能神化一次（重复神化等于改写传说层）",
    );

    assert_eq!(
        chronicle.prophesy(99, "预言", 1, 1).unwrap_err().code(),
        HistoryErrorCode::UnknownFact,
    );
    assert_eq!(
        chronicle.prophesy(2, "", 1, 1).unwrap_err().code(),
        HistoryErrorCode::TextEmpty,
    );
    chronicle.prophesy(2, "预言", 1, 1).expect("首次预言");
    assert_eq!(
        chronicle.prophesy(2, "又一则", 2, 2).unwrap_err().code(),
        HistoryErrorCode::DuplicateProphecy,
    );

    // 文本长度按**字节**算：ASCII 的 256 字节正好是上限。
    chronicle
        .apotheosize(3, &"a".repeat(MAX_TEXT_BYTES), 3)
        .expect("正好上限的文本合法");
}

#[test]
fn caps_are_enforced_when_appending() {
    let mut chronicle = seeded_chronicle(MAX_FACTS as u64);
    assert_eq!(chronicle.fact_count(), MAX_FACTS);
    assert_eq!(
        chronicle
            .record_fact(fact(
                MAX_FACTS as u64 + 1,
                MAX_FACTS as u64,
                MythicEvent::Battle,
                Impact::Minor
            ))
            .unwrap_err()
            .code(),
        HistoryErrorCode::ChronicleFull,
    );
    assert_eq!(chronicle.fact_count(), MAX_FACTS, "满仓拒收不得丢旧事实");

    for index in 1..=MAX_MYTHS as u64 {
        chronicle
            .apotheosize(index, "传说", 0)
            .expect("未满仓时都能追加");
    }
    assert_eq!(chronicle.myth_count(), MAX_MYTHS);
    assert_eq!(
        chronicle
            .apotheosize(MAX_MYTHS as u64 + 1, "传说", 0)
            .unwrap_err()
            .code(),
        HistoryErrorCode::MythCapReached,
    );

    for index in 1..=MAX_PROPHECIES as u64 {
        chronicle
            .prophesy(index, "预言", 0, 1)
            .expect("未满仓时都能追加");
    }
    assert_eq!(chronicle.prophecy_count(), MAX_PROPHECIES);
    assert_eq!(
        chronicle
            .prophesy(MAX_PROPHECIES as u64 + 1, "预言", 0, 1)
            .unwrap_err()
            .code(),
        HistoryErrorCode::ProphecyCapReached,
    );

    assert_eq!(
        chronicle.fact_count(),
        MAX_FACTS,
        "神话/预言满仓也不得新增事实"
    );
    chronicle.audit().expect("满仓之后审计仍必须通过");
}

#[test]
fn myth_records_echo_the_fact_at_creation_time() {
    let mut chronicle = Chronicle::new();
    let truth = fact(5, 500, MythicEvent::BeastTide, Impact::Cataclysmic);
    chronicle.record_fact(truth).expect("合法事实");

    let myth = chronicle.apotheosize(5, "兽潮", 501).expect("神化");
    assert_eq!(myth.fact_id, 5);
    assert_eq!(myth.echo, FactEcho::of(&truth));
    assert!(myth.echo.matches(&truth));
    assert_eq!(myth.title, "兽潮");
    assert_eq!(
        myth.tick, 501,
        "神话自己的 tick 是神化发生时间，不是事实时间"
    );

    let prophecy = chronicle.prophesy(5, "兽潮将至", 499, 42).expect("预言");
    assert_eq!(prophecy.echo, FactEcho::of(&truth));
    assert_eq!(prophecy.prophet, 42);
    assert_eq!(prophecy.tick, 499);

    // 回声覆盖三个字段：任一字段不同即不匹配。
    assert!(!FactEcho::of(&truth).matches(&HistoricalFact { tick: 501, ..truth }));
    assert!(!FactEcho::of(&truth).matches(&HistoricalFact {
        event: MythicEvent::Battle,
        ..truth
    }));
    assert!(!FactEcho::of(&truth).matches(&HistoricalFact {
        impact: Impact::Minor,
        ..truth
    }));
}

#[test]
fn every_history_error_code_is_reachable() {
    let truth = fact(1, 10, MythicEvent::Battle, Impact::Major);
    let mut seen = Vec::new();

    // 逐一触发 TextEmpty / TextTooLong / UnknownFact / DuplicateMyth / DuplicateProphecy
    let mut chronicle = seeded_chronicle(2);
    seen.push(chronicle.apotheosize(1, " ", 1).unwrap_err().code());
    seen.push(
        chronicle
            .apotheosize(1, &"长".repeat(MAX_TEXT_BYTES + 1), 1)
            .unwrap_err()
            .code(),
    );
    seen.push(chronicle.apotheosize(99, "传说", 1).unwrap_err().code());
    chronicle.apotheosize(1, "传说", 1).expect("神化");
    seen.push(chronicle.apotheosize(1, "又一", 2).unwrap_err().code());
    chronicle.prophesy(1, "预言", 1, 1).expect("预言");
    seen.push(chronicle.prophesy(1, "又一", 2, 1).unwrap_err().code());
    seen.push(
        chronicle
            .record_fact(fact(1, 20, MythicEvent::Battle, Impact::Major))
            .unwrap_err()
            .code(),
    );
    seen.push(
        chronicle
            .record_fact(fact(9, 1, MythicEvent::Battle, Impact::Major))
            .unwrap_err()
            .code(),
    );

    // 容量三项。神话/预言的容量检查在「事实是否存在」之前，但要让检查真的走到
    // 容量分支，必须先让所有引用都能解析——所以多备一条事实，用它撞上限。
    let mut full = seeded_chronicle(MAX_FACTS as u64);
    seen.push(
        full.record_fact(fact(
            MAX_FACTS as u64 + 1,
            0,
            MythicEvent::Battle,
            Impact::Minor,
        ))
        .unwrap_err()
        .code(),
    );
    let mut myths = seeded_chronicle(MAX_MYTHS as u64 + 1);
    for index in 1..=MAX_MYTHS as u64 {
        myths.apotheosize(index, "传说", 0).expect("神化");
    }
    seen.push(
        myths
            .apotheosize(MAX_MYTHS as u64 + 1, "传说", 0)
            .unwrap_err()
            .code(),
    );
    let mut prophecies = seeded_chronicle(MAX_PROPHECIES as u64 + 1);
    for index in 1..=MAX_PROPHECIES as u64 {
        prophecies.prophesy(index, "预言", 0, 1).expect("预言");
    }
    seen.push(
        prophecies
            .prophesy(MAX_PROPHECIES as u64 + 1, "预言", 0, 1)
            .unwrap_err()
            .code(),
    );

    // FactRewritten：回声被改。
    let mut tampered = MythRecord {
        fact_id: 1,
        title: "传说".to_owned(),
        tick: 1,
        echo: FactEcho::of(&truth),
    };
    tampered.echo.tick = 999;
    seen.push(
        Chronicle::from_parts(vec![truth], vec![tampered], Vec::new())
            .unwrap_err()
            .code(),
    );

    assert_all_codes_reachable("history_", &seen, &HistoryErrorCode::ALL);
}
