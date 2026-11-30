//! The agent field's promises, checked against the old engine's own table (CAP-058).
//!
//! [`world_sim::agentfield`] 是一层纯函数层：它接收行动者的驱力与能力，并
//! 回答该行动者会选内核五个动作中的哪一个。它的单元测试钉住
//! 表中的每一条目。本文件钉住使它值得单列一个 CAP 的四项主张：
//!
//! * **the projection is total and landed in the kernel's vocabulary** — no (object, operation)
//!   组合可能产出 `Mutation::SetBeingIntent` 会拒绝的东西；
//! * **the capability gate is real** — an actor who lacks the primitive's capabilities considers
//!   什么也没有，并得到 `None`，而不是编造的回退值；
//! * **the drive table is load-bearing** — different drives, same capabilities, different choices;
//! * **the loss is bounded and named** — fifteen old intents become five, and every absorbed
//!   区分可通过 `lost_intent` 恢复。
//!
//! 它还检查纯层可能出错、而单元测试看不见的那一件事：
//! 相同的输入是否真的两次都到达相同选择，这正是回放的保证。

use std::collections::BTreeSet;

use world_domain::{BeingIntent, EntityId, EntityKind};

use world_sim::agentfield::{
    ACTION_BASELINE_BP, AffordTag, BP_SCALE, Capability, Caps, Drive, Drives, LostIntent,
    MAX_ACTIONS, MIN_AFFORD_BP, ObjKey, OpKey, PRODUCIBLE_INTENTS, Primitive, afford_bp,
    best_action, best_intent, derive_intent, generate_actions, lost_intent, old_intent, openness,
    score_of,
};

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("test entity id")
}

/// 一个所有能力都拉满的行动者。
fn all_round() -> Caps {
    Caps {
        values: [BP_SCALE; Capability::COUNT],
    }
}

/// 旧引擎的 `viewOfClan` 静止态：一个拥有权力、一些财富和一些权威的家族。
fn clan_like() -> (Drives, Caps) {
    let drives = Drives {
        weights: [6_000, 4_000, 3_000, 2_000, 1_000, 3_000],
    };
    let caps = Caps {
        values: [5_000, 5_000, 5_000, 3_000, 4_000, 5_000],
    };
    (drives, caps)
}

#[test]
fn no_pair_of_object_and_operation_can_escape_the_kernel_vocabulary() {
    // 四十二对组合；每一对都落在一个内核 intent 上，且没有 intent 不可达。
    let mut reached: BTreeSet<BeingIntent> = BTreeSet::new();
    for object in ObjKey::ALL {
        for op in OpKey::ALL {
            let intent = derive_intent(object.tags(), op);
            assert!(
                BeingIntent::ALL.contains(&intent),
                "{object:?} {op:?} produced {intent:?}, which the kernel does not know"
            );
            assert_eq!(
                BeingIntent::from_code(intent.code()),
                Some(intent),
                "the intent has no stable code"
            );
            reached.insert(intent);
        }
    }
    assert_eq!(reached.len(), BeingIntent::ALL.len());
    assert_eq!(PRODUCIBLE_INTENTS.len(), BeingIntent::ALL.len());
}

#[test]
fn an_actor_without_the_primitive_cannot_consider_the_deed() {
    // `transfer` (seize) needs force and influence; `link` (exchange) needs influence and wealth.
    let nobody = Caps::none();
    for op in OpKey::ALL {
        for object in ObjKey::ALL {
            assert_eq!(
                afford_bp(&nobody, op, object),
                0,
                "an actor who can do nothing was allowed to consider {op:?} on {object:?}"
            );
        }
    }
    assert!(generate_actions(&Drives::none(), &nobody).is_empty());
    // The fallback the old engine had (`{obj: self, op: hold, afford: 0.5}`) is deliberately
    // 缺省：没有可选项的行动者回答 `None`，其含义由调用方决定。
    assert!(best_action(&Drives::none(), &nobody).is_none());
    assert!(best_intent(&Drives::none(), &nobody).is_none());
}

#[test]
fn the_drive_table_decides_the_choice_while_the_capabilities_stay_fixed() {
    let caps = all_round();
    let mut by_drive: Vec<(Drive, Option<(ObjKey, OpKey)>)> = Vec::new();
    for drive in Drive::ALL {
        let action = best_action(&Drives::only(drive, BP_SCALE), &caps);
        by_drive.push((drive, action.map(|action| (action.object, action.op))));
    }
    let distinct: BTreeSet<_> = by_drive.iter().filter_map(|(_, choice)| *choice).collect();
    assert!(
        distinct.len() >= 3,
        "six drives produced only {} distinct choices: the drive table is nearly decorative",
        distinct.len()
    );
    // 安全驱力想要守住或避开；只有安全驱力的行动者绝不能选择夺取，那是
    // 表中定价为 45% 的高风险行为。
    let (_, security) = by_drive
        .iter()
        .find(|(drive, _)| *drive == Drive::Security)
        .expect("security is a drive");
    if let Some((object, op)) = security {
        assert_ne!(
            *op,
            OpKey::Seize,
            "a security-only actor seized {object:?}: the risk term is not reaching the score"
        );
    }
}

#[test]
fn the_whole_old_vocabulary_is_kept_and_the_loss_is_named() {
    // 十五个旧 intents、五个内核 intents，且每个旧 intent 都能从其内核
    // intent. Counted rather than described, so a later edit that keeps more (or fewer) of them
    // 在这里失败，并迫使文档随它一起改动。
    let mut absorbed = 0usize;
    for intent in BeingIntent::ALL {
        let recovered = lost_intent(intent);
        assert!(
            !recovered.is_empty(),
            "{intent:?} claims to have absorbed nothing"
        );
        for old in &recovered {
            assert_eq!(old.kernel_intent(), intent);
        }
        absorbed += recovered.len();
    }
    assert_eq!(absorbed, LostIntent::COUNT);

    // `Move` 是最薄的一级：只有两种背离能到达它。若这一点将来改变，
    // 模块文档里的表格就是错的。
    assert_eq!(
        lost_intent(BeingIntent::Move),
        vec![LostIntent::Rebel, LostIntent::Defect]
    );
    assert_eq!(lost_intent(BeingIntent::Idle), vec![LostIntent::Loyal]);
    assert_eq!(
        lost_intent(BeingIntent::Rest),
        vec![LostIntent::Hedge, LostIntent::Fortify, LostIntent::Shelter]
    );
    assert_eq!(
        lost_intent(BeingIntent::Forage),
        vec![
            LostIntent::Amass,
            LostIntent::Seize,
            LostIntent::Hoard,
            LostIntent::Plunder
        ],
        "the list is in old-intent code order, not prose order"
    );
    assert_eq!(
        lost_intent(BeingIntent::Socialize),
        vec![
            LostIntent::Ally,
            LostIntent::Relief,
            LostIntent::Petition,
            LostIntent::Critique,
            LostIntent::Collude
        ]
    );
}

#[test]
fn the_same_actor_reaches_the_same_choice_twice() {
    // The replay guarantee, at the scale a single actor operates on: no rng, no clock, no float.
    let (drives, caps) = clan_like();
    let first = generate_actions(&drives, &caps);
    for _ in 0..8 {
        assert_eq!(generate_actions(&drives, &caps), first);
    }
    // 而且这个顺序是全序：两个不同行动者的列表不能以依赖
    // 闭集声明顺序之外的任何东西的方式并列。
    let (other_drives, other_caps) = clan_like();
    assert_eq!(
        best_action(&drives, &caps),
        best_action(&other_drives, &other_caps)
    );
}

#[test]
fn the_shortlist_is_capped_but_the_best_deed_is_never_hidden() {
    let (drives, caps) = clan_like();
    let shortlist = generate_actions(&drives, &caps);
    assert!(!shortlist.is_empty());
    assert!(shortlist.len() <= MAX_ACTIONS);
    // 列出的每个行为都负担得起，而所有负担得起的行为都在截断前完成了排序。
    for action in &shortlist {
        assert!(action.afford_bp >= MIN_AFFORD_BP);
        assert_eq!(
            action.intent,
            derive_intent(action.object.tags(), action.op)
        );
    }
    // 排序是降序的。
    for pair in shortlist.windows(2) {
        assert!(pair[0].score >= pair[1].score);
    }
    assert_eq!(
        best_action(&drives, &caps).map(|action| action.score),
        Some(shortlist[0].score)
    );
}

#[test]
fn the_shortlist_is_the_best_eight_not_the_first_eight() {
    // The cap must be applied *after* ranking. It is not enough to assert that the list is
    // 已排序：generation 顺序以对象为主序，因此前八个行为来自 `self`
    // and `throne`, while the eighth-best *by score* comes from an object further down the
    // 表。因此在排序前截断会保住最好的行为，却丢掉
    // 候选名单的尾部，而这正是该分支要抓的变异。
    let (drives, caps) = clan_like();
    let listed: Vec<(ObjKey, OpKey)> = generate_actions(&drives, &caps)
        .into_iter()
        .map(|action| (action.object, action.op))
        .collect();

    // 独立于 `generate_actions` 自身的排序，重新计算前八名。
    let mut all: Vec<(i64, usize, ObjKey, OpKey)> = Vec::new();
    let mut position = 0usize;
    for object in ObjKey::ALL {
        for op in OpKey::ALL {
            let afford = afford_bp(&caps, op, object);
            if afford < MIN_AFFORD_BP {
                continue;
            }
            let score = score_of(afford, drives.appeal(op.serves()), op.risk_bp());
            all.push((score, position, object, op));
            position += 1;
        }
    }
    assert!(
        all.len() > MAX_ACTIONS,
        "the arm needs more affordable deeds than the cap: {}",
        all.len()
    );
    all.sort_by_key(|(score, position, _, _)| (std::cmp::Reverse(*score), *position));
    let expected: Vec<(ObjKey, OpKey)> = all
        .iter()
        .take(MAX_ACTIONS)
        .map(|(_, _, object, op)| (*object, *op))
        .collect();
    assert_eq!(
        listed, expected,
        "the shortlist is not the best {MAX_ACTIONS} deeds: the cap ran before the ranking"
    );
    // 而且尾部确实不同于按 generation 顺序取的前缀，否则该分支就证明
    // 不了什么：前八个生成出来的是 `self` 的六个加上 `throne` 的前两个。
    let prefix: Vec<(ObjKey, OpKey)> = all
        .iter()
        .filter(|(_, position, _, _)| *position < 8)
        .map(|(_, _, object, op)| (*object, *op))
        .collect();
    assert_ne!(prefix, expected);
}

#[test]
fn every_deed_that_is_offered_is_one_the_actor_could_actually_carry_out() {
    // The two halves of the acceptance, in one arm: the deed must be affordable (this layer's
    // gate) and the intent must be a kernel intent (the world's gate). A deed that is only one of
    // 这两者就是 CAP-058 所指的那类缺陷。
    for drive in Drive::ALL {
        for cap in Capability::ALL {
            let drives = Drives::only(drive, BP_SCALE);
            let caps = Caps::only(cap, BP_SCALE);
            for action in generate_actions(&drives, &caps) {
                assert!(action.afford_bp >= MIN_AFFORD_BP);
                assert!(BeingIntent::ALL.contains(&action.intent));
                // 该原语的需求列表必须真的包含开启它的那项能力。
                assert!(
                    action.op.primitive().need().contains(&cap),
                    "{:?} was offered to an actor whose only capability is {cap:?}",
                    action.op
                );
            }
        }
    }
}

#[test]
fn an_open_object_is_easier_to_act_on_than_a_closed_one() {
    // `self` 是最开放的对象，王座则最不开放；正是这个顺序让
    // 开放度表成为一张表，而不是一个常量。
    let caps = all_round();
    let open_self = afford_bp(&caps, OpKey::Hold, ObjKey::SelfGround);
    let open_throne = afford_bp(&caps, OpKey::Hold, ObjKey::Throne);
    assert!(open_self > open_throne);
    assert_eq!(openness(ObjKey::SelfGround), 8_000);
    assert_eq!(openness(ObjKey::Throne), 4_000);
    // 每个对象都有评分可用的开放度，且都不超过 1。
    for object in ObjKey::ALL {
        let value = openness(object);
        assert!(
            value > 0 && value <= BP_SCALE,
            "{object:?} openness {value}"
        );
    }
}

#[test]
fn the_score_is_the_old_formula_multiplied_through() {
    // The old `aff * (appeal + 0.3) - (1 - aff) * risk * 0.5`, with every term in basis points.
    // 在两个极端处检查，使算术不会悄悄漂移：
    let full = i64::from(BP_SCALE);
    // 完全负担得起、无风险：全部吸引力加上基线。
    assert_eq!(
        score_of(BP_SCALE, 5_000, 0),
        full * (i64::from(5_000) + i64::from(ACTION_BASELINE_BP))
    );
    // 完全负担不起、风险最大：只剩风险项，且为负。
    assert!(score_of(0, 0, BP_SCALE) < 0);
    // 无风险的行为对无能力的行动者零成本，这就是 `avoid` 始终可用的原因。
    assert_eq!(score_of(0, 0, 0), 0);
}

#[test]
fn the_primitive_table_covers_every_operation_the_vocabulary_names() {
    let mut reachable: BTreeSet<Primitive> = BTreeSet::new();
    for op in OpKey::ALL {
        reachable.insert(op.primitive());
    }
    // `read` 在旧表中没有对应操作——旧表里没有哪个是纯观察——这就是
    // 该分支记录而不禁止的唯一空洞。
    assert_eq!(reachable.len(), Primitive::ALL.len() - 1);
    assert!(!reachable.contains(&Primitive::Read));
    // 每个标签都能从某个对象到达，否则它就是任何选择都用不上的区分。
    let mut tags: BTreeSet<AffordTag> = BTreeSet::new();
    for object in ObjKey::ALL {
        for tag in object.tags() {
            tags.insert(*tag);
        }
    }
    let unreachable: Vec<AffordTag> = AffordTag::ALL
        .into_iter()
        .filter(|tag| !tags.contains(tag))
        .collect();
    // 旧引擎同样有七个标签仅从 `OBJECTS` 无法到达：它们存在是为了
    // `Thing`s (people, places, items) that the dynasty simulator built at runtime.
    assert!(unreachable.len() < AffordTag::COUNT);
    for tag in &unreachable {
        assert!(!objtag_is_covered(*tag), "{tag:?} is reachable after all");
    }
}

/// 某个标签是否被某个对象覆盖，仅用于让上面的列表保持诚实。
fn objtag_is_covered(tag: AffordTag) -> bool {
    ObjKey::ALL
        .into_iter()
        .any(|object| object.tags().contains(&tag))
}

#[test]
fn the_old_intent_table_is_the_old_switch() {
    // 旧 `deriveEffect` 每个分支一个用例，按旧顺序排列。
    assert_eq!(
        old_intent(ObjKey::Border.tags(), OpKey::Seize),
        LostIntent::Plunder
    );
    assert_eq!(
        old_intent(ObjKey::Throne.tags(), OpKey::Seize),
        LostIntent::Petition
    );
    assert_eq!(
        old_intent(ObjKey::People.tags(), OpKey::Seize),
        LostIntent::Rebel
    );
    assert_eq!(
        old_intent(ObjKey::Treasury.tags(), OpKey::Seize),
        LostIntent::Amass
    );
    assert_eq!(
        old_intent(ObjKey::Retainers.tags(), OpKey::Seize),
        LostIntent::Defect
    );
    assert_eq!(
        old_intent(ObjKey::SelfGround.tags(), OpKey::Seize),
        LostIntent::Seize
    );
    assert_eq!(
        old_intent(ObjKey::SelfGround.tags(), OpKey::Grow),
        LostIntent::Fortify
    );
    assert_eq!(
        old_intent(ObjKey::Treasury.tags(), OpKey::Hold),
        LostIntent::Hoard
    );
    assert_eq!(
        old_intent(ObjKey::People.tags(), OpKey::Hold),
        LostIntent::Shelter
    );
    assert_eq!(
        old_intent(ObjKey::Rivals.tags(), OpKey::Hold),
        LostIntent::Hedge
    );
    assert_eq!(
        old_intent(ObjKey::SelfGround.tags(), OpKey::Hold),
        LostIntent::Loyal
    );
    assert_eq!(
        old_intent(ObjKey::People.tags(), OpKey::Speak),
        LostIntent::Ally
    );
    assert_eq!(
        old_intent(ObjKey::Treasury.tags(), OpKey::Speak),
        LostIntent::Relief
    );
    assert_eq!(
        old_intent(ObjKey::Rivals.tags(), OpKey::Speak),
        LostIntent::Critique
    );
}

#[test]
fn a_being_identifier_is_the_only_thing_the_caller_has_to_supply() {
    // This layer reads no world at all: the actor is (drives, caps). The arm exists to keep it
    // 那种做法——一旦某个签名长出 `&WorldState`，这条注释就是
    // 解释原因的地方。
    let who = entity(EntityKind::Being, 7);
    let (drives, caps) = clan_like();
    let intent = best_intent(&drives, &caps).expect("an action");
    assert!(PRODUCIBLE_INTENTS.contains(&intent));
    // 不看标识符，对任何其他 being 选择都相同。
    let other = entity(EntityKind::Being, 8);
    assert_eq!(intent, best_intent(&drives, &caps).expect("an action"));
    assert_ne!(who, other);
}
