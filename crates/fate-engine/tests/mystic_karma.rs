//! CAP-071「因果轮回」——验收点「因果账目守恒」（docs/06 写作「消耗/收益守恒」）。
//!
//! 「守恒」在这里不是一句口号，而是两个可执行的判据：
//!
//! * 每一笔分录两侧金额各自成列，`audit()` 独立重算 `sum(debit) == sum(credit)`；
//! * 因此对**任意**账本、任意多方，`sum(各方 net) == 0`：没有业力凭空生出，也没有凭空消失。
//!
//! 另外钉住溢出策略：满仓**拒收**，不丢最旧的一条（丢历史 = 伪造账目）。

mod mystic_support;

use fate_engine::mystic::karma::{
    KarmaEntry, KarmaErrorCode, KarmaKind, KarmaLedger, MAX_KARMA_AMOUNT_MILLI, MAX_KARMA_ENTRIES,
    RebirthRealm, rebirth_realm_for,
};
use mystic_support::assert_all_codes_reachable;

/// 铺一本有借有贷、tick 递增、借贷不同方的账。
fn busy_ledger(entries: usize) -> KarmaLedger {
    let mut ledger = KarmaLedger::new();
    for step in 0..entries {
        let step_u64 = step as u64;
        ledger
            .post(
                step_u64 % 7 + 1,
                (step_u64 + 3) % 7 + 1,
                100 + step_u64 * 10,
                KarmaKind::ALL[step % KarmaKind::ALL.len()],
                step_u64,
            )
            .expect("合法分录（金额正、借贷不同方、tick 递增）必须被接受");
    }
    ledger
}

#[test]
fn two_sides_stay_equal_across_a_busy_ledger() {
    let ledger = busy_ledger(64);
    assert_eq!(ledger.len(), 64);
    assert!(!ledger.is_empty());

    // 测试侧独立重算，不信 audit() 自己的结论。
    let mut debit_total = 0u64;
    let mut credit_total = 0u64;
    for entry in ledger.entries() {
        assert_eq!(
            entry.debit_milli, entry.credit_milli,
            "每一笔分录的两侧金额都必须相等"
        );
        assert_eq!(entry.amount_milli(), entry.debit_milli);
        debit_total += entry.debit_milli;
        credit_total += entry.credit_milli;
    }
    assert_eq!(debit_total, credit_total, "借方合计必须等于贷方合计");

    let audit = ledger.audit();
    assert_eq!(audit.entries, 64);
    assert!(audit.is_balanced());
    assert_eq!(audit.total_debit_milli, debit_total);
    assert_eq!(audit.total_credit_milli, credit_total);
}

#[test]
fn party_nets_sum_to_zero() {
    let ledger = busy_ledger(50);
    let mut total: i128 = 0;
    for party in 0..=8u64 {
        total += ledger.net_of(party);
    }
    assert_eq!(
        total, 0,
        "全账本净额恒为 0：有借必有贷，这是「守恒」的第二种写法"
    );

    // 单独核对一个当事人：贷方入、借方出。
    let mut expected: i128 = 0;
    for entry in ledger.entries() {
        if entry.credit_party == 6 {
            expected += i128::from(entry.credit_milli);
        }
        if entry.debit_party == 6 {
            expected -= i128::from(entry.debit_milli);
        }
    }
    assert_eq!(ledger.net_of(6), expected);
}

#[test]
fn ledger_overflow_is_rejected_and_nothing_is_dropped() {
    let mut ledger = KarmaLedger::new();
    for step in 0..MAX_KARMA_ENTRIES as u64 {
        ledger
            .post(1, 2, 1, KarmaKind::MartialContest, step)
            .expect("未满仓时每一笔都该被接受");
    }
    assert_eq!(ledger.len(), MAX_KARMA_ENTRIES);

    let err = ledger
        .post(1, 2, 1, KarmaKind::MartialContest, MAX_KARMA_ENTRIES as u64)
        .unwrap_err();
    assert_eq!(err.code(), KarmaErrorCode::LedgerFull);
    assert_eq!(
        ledger.len(),
        MAX_KARMA_ENTRIES,
        "拒收之后条数必须不变——账本绝不静默丢弃最旧的一条"
    );

    let audit = ledger.audit();
    assert!(audit.is_balanced());
    assert_eq!(audit.total_debit_milli, MAX_KARMA_ENTRIES as u64);
    assert_eq!(audit.total_credit_milli, MAX_KARMA_ENTRIES as u64);
    assert!(
        audit.total_debit_milli < u64::MAX,
        "上限 × 单笔上限远在 u64 之内，加法不会溢出"
    );
}

#[test]
fn post_validates_amount_parties_and_order() {
    let mut ledger = KarmaLedger::new();

    assert_eq!(
        ledger
            .post(1, 2, 0, KarmaKind::Rebirth, 0)
            .unwrap_err()
            .code(),
        KarmaErrorCode::AmountOutOfRange,
        "零金额分录没有意义",
    );
    assert_eq!(
        ledger
            .post(1, 2, MAX_KARMA_AMOUNT_MILLI + 1, KarmaKind::Rebirth, 0)
            .unwrap_err()
            .code(),
        KarmaErrorCode::AmountOutOfRange,
    );
    assert_eq!(
        ledger
            .post(3, 3, 10, KarmaKind::Rebirth, 0)
            .unwrap_err()
            .code(),
        KarmaErrorCode::SelfDealing,
        "业力不能自己给给自己",
    );

    ledger
        .post(1, 2, 10, KarmaKind::Rebirth, 5)
        .expect("合法分录");
    assert_eq!(
        ledger
            .post(1, 2, 10, KarmaKind::Rebirth, 4)
            .unwrap_err()
            .code(),
        KarmaErrorCode::TickWentBackwards,
        "因果账目必须按时间有序",
    );
    ledger
        .post(1, 2, 10, KarmaKind::Rebirth, 5)
        .expect("同一 tick 内的第二笔必须允许（批量结算）");
    assert_eq!(ledger.len(), 2);
}

#[test]
fn from_entries_catches_tampered_books() {
    let good = KarmaEntry {
        debit_party: 1,
        credit_party: 2,
        debit_milli: 50,
        credit_milli: 50,
        kind: KarmaKind::MedicineCure,
        tick: 1,
    };
    let ledger = KarmaLedger::from_entries(vec![good]).expect("合法分录必须能重建");
    assert!(ledger.audit().is_balanced());

    // 只改贷方一笔：两侧不等，必须被抓。
    let tampered = KarmaEntry {
        credit_milli: 49,
        ..good
    };
    assert_eq!(
        KarmaLedger::from_entries(vec![tampered])
            .unwrap_err()
            .code(),
        KarmaErrorCode::UnbalancedEntry,
        "两侧金额分列存的意义就在这里：只改一侧是可表示的，因此可被抓",
    );

    assert_eq!(
        KarmaLedger::from_entries(vec![KarmaEntry {
            credit_party: 1,
            ..good
        }])
        .unwrap_err()
        .code(),
        KarmaErrorCode::SelfDealing,
    );
    assert_eq!(
        KarmaLedger::from_entries(vec![KarmaEntry {
            debit_milli: 0,
            credit_milli: 0,
            ..good
        }])
        .unwrap_err()
        .code(),
        KarmaErrorCode::AmountOutOfRange,
    );
    assert_eq!(
        KarmaLedger::from_entries(vec![
            KarmaEntry { tick: 5, ..good },
            KarmaEntry { tick: 4, ..good },
        ])
        .unwrap_err()
        .code(),
        KarmaErrorCode::TickWentBackwards,
    );

    let too_many: Vec<KarmaEntry> = (0..=MAX_KARMA_ENTRIES as u64)
        .map(|tick| KarmaEntry { tick, ..good })
        .collect();
    assert_eq!(
        KarmaLedger::from_entries(too_many).unwrap_err().code(),
        KarmaErrorCode::LedgerFull,
    );
}

#[test]
fn rebirth_realm_follows_net_karma_deterministically() {
    let probes = [
        (i64::MIN, RebirthRealm::Animal),
        (-1_000_001, RebirthRealm::Animal),
        (-1_000_000, RebirthRealm::HungryGhost),
        (-1, RebirthRealm::HungryGhost),
        (0, RebirthRealm::Human),
        (999_999, RebirthRealm::Human),
        (1_000_000, RebirthRealm::Asura),
        (2_999_999, RebirthRealm::Asura),
        (3_000_000, RebirthRealm::Heaven),
        (i64::MAX, RebirthRealm::Heaven),
    ];
    let mut previous: Option<RebirthRealm> = None;
    for (net, expected) in probes {
        for round in 0..10 {
            assert_eq!(
                rebirth_realm_for(net),
                expected,
                "net = {net} 第 {round} 轮：净额到五道的映射必须是纯函数",
            );
        }
        if let Some(previous) = previous {
            assert!(expected >= previous, "净额变大不能把当事人送到更低的道");
        }
        previous = Some(expected);
    }

    assert_eq!(RebirthRealm::ALL.len(), 5);
    for realm in RebirthRealm::ALL {
        assert!(!realm.as_str().is_empty());
        assert!(!realm.name_zh().is_empty());
    }
}

#[test]
fn ledger_reports_rebirth_realm_from_its_own_books() {
    let mut ledger = KarmaLedger::new();
    // 序号 1 在账面上净得 2500 毫 → 人道（0..1_000_000）。
    ledger
        .post(9, 1, 2_500, KarmaKind::MedicineCure, 1)
        .expect("合法分录");
    assert_eq!(ledger.net_of(1), 2_500);
    assert_eq!(ledger.rebirth_realm(1), RebirthRealm::Human);
    assert_eq!(ledger.net_of(9), -2_500);
    assert_eq!(ledger.rebirth_realm(9), RebirthRealm::HungryGhost);

    // 再记一笔把序号 1 抬到阿修罗道。
    ledger
        .post(9, 1, 800_000, KarmaKind::AlchemyTransmute, 2)
        .expect("合法分录");
    assert_eq!(ledger.net_of(1), 802_500);
    assert_eq!(ledger.rebirth_realm(1), RebirthRealm::Human);
    ledger
        .post(9, 1, 200_000, KarmaKind::MartialContest, 3)
        .expect("合法分录");
    assert_eq!(ledger.net_of(1), 1_002_500);
    assert_eq!(ledger.rebirth_realm(1), RebirthRealm::Asura);
    assert!(ledger.audit().is_balanced());
}

#[test]
fn every_karma_error_code_is_reachable() {
    let mut ledger = KarmaLedger::new();
    let mut seen = Vec::new();

    seen.push(
        ledger
            .post(1, 2, 0, KarmaKind::Rebirth, 0)
            .unwrap_err()
            .code(),
    );
    seen.push(
        ledger
            .post(1, 1, 10, KarmaKind::Rebirth, 0)
            .unwrap_err()
            .code(),
    );
    ledger
        .post(1, 2, 10, KarmaKind::Rebirth, 5)
        .expect("合法分录");
    seen.push(
        ledger
            .post(1, 2, 10, KarmaKind::Rebirth, 4)
            .unwrap_err()
            .code(),
    );

    let mut full = busy_ledger(MAX_KARMA_ENTRIES);
    seen.push(
        full.post(1, 2, 1, KarmaKind::Rebirth, MAX_KARMA_ENTRIES as u64)
            .unwrap_err()
            .code(),
    );

    let good = KarmaEntry {
        debit_party: 1,
        credit_party: 2,
        debit_milli: 50,
        credit_milli: 50,
        kind: KarmaKind::MedicineCure,
        tick: 1,
    };
    seen.push(
        KarmaLedger::from_entries(vec![KarmaEntry {
            credit_milli: 49,
            ..good
        }])
        .unwrap_err()
        .code(),
    );

    assert_all_codes_reachable("karma_", &seen, &KarmaErrorCode::ALL);
}
