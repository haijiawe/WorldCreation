//! 家庭关系 v1：婚姻、监护与继承顺序。
//!
//! 本模块只放**纯规则**：从 `WorldState` 读事实、返回候选或继承人，不写状态。
//! 状态写入在 [`crate::systems::family_system`]、[`crate::systems::aging_system`]
//! 与 [`crate::applier`]。
//!
//! 边界：没有离婚、再婚、收养、遗嘱、遗产税；`Household` 仍是出生户，不是住址。

use serde::{Deserialize, Serialize};
use world_domain::{EntityId, Tick};

use crate::birth::{Household, Sex};
use crate::state::WorldState;

/// 成年年龄：婚姻与监护的门槛（R47 起由 `state.rules.civil.adult_from_years` 覆盖）。
pub const ADULT_FROM_YEARS: u32 = 18;

/// 婚配允许的最大年龄差（作者设定，不是普查；R47 起可配）。
pub const MAX_SPOUSE_AGE_GAP: u32 = 10;

/// 每个日界最多新结的婚姻数，避免开局一日尖峰（R47 起可配）。
pub const MAX_MARRIAGES_PER_DAY: usize = 16;

/// 男性可婚年龄上限，岁（R47 起可配）。
pub const MARRY_TO_YEARS_MALE: u32 = 59;

/// 女性可婚年龄上限，岁（R47 起可配）。
pub const MARRY_TO_YEARS_FEMALE: u32 = 49;

/// 一段异性婚姻。字段顺序是状态线格式的一部分，只追加、不重排。
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct Marriage {
    /// 婚姻序号，从 1 起。
    pub id: u32,
    /// 较小的一方（按 `EntityId` 原始值）。
    pub first: EntityId,
    /// 较大的一方。
    pub second: EntityId,
    /// 成婚 tick。
    pub started_tick: Tick,
    /// 结束 tick；`None` 表示仍在婚姻中。
    pub ended_tick: Option<Tick>,
}

impl Marriage {
    /// 是否仍在婚姻中（只看结束标记，不看生死）。
    #[must_use]
    pub const fn is_active(self) -> bool {
        self.ended_tick.is_none()
    }

    /// 是否涉及某人。
    #[must_use]
    pub fn involves(self, being: EntityId) -> bool {
        self.first == being || self.second == being
    }

    /// 另一方；不涉及某人时返回 `None`。
    #[must_use]
    pub fn other(self, being: EntityId) -> Option<EntityId> {
        if self.first == being {
            Some(self.second)
        } else if self.second == being {
            Some(self.first)
        } else {
            None
        }
    }
}

/// 某人的整岁；没有生命台账时返回 `None`，调用方不得当成成年人。
#[must_use]
pub fn age_years(state: &WorldState, being: EntityId) -> Option<u32> {
    state
        .society
        .lives
        .get(&being)
        .map(|life| life.years(state.rules.days_per_year))
}

/// 某人是否活着。
#[must_use]
pub fn is_alive(state: &WorldState, being: EntityId) -> bool {
    state
        .society
        .beings
        .get(&being)
        .is_some_and(|person| person.alive)
}

/// 某人的有效婚姻。
#[must_use]
pub fn active_marriage(state: &WorldState, being: EntityId) -> Option<Marriage> {
    state
        .society
        .marriages
        .values()
        .copied()
        .find(|marriage| marriage.is_active() && marriage.involves(being))
}

/// 某人的有效配偶；没有则 `None`。
#[must_use]
pub fn spouse_of(state: &WorldState, being: EntityId) -> Option<EntityId> {
    active_marriage(state, being).and_then(|marriage| marriage.other(being))
}

/// 某人所在的出生户。
#[must_use]
pub fn household_of(state: &WorldState, being: EntityId) -> Option<&Household> {
    state
        .society
        .households
        .values()
        .find(|household| household.members.contains(&being))
}

/// 是否未成年人；没有生命台账按未成年算，宁可漏配也不把儿童写进婚姻。
#[must_use]
pub fn is_minor(state: &WorldState, being: EntityId) -> bool {
    let adult_from = state.rules.civil.adult_from_years;
    age_years(state, being).is_none_or(|years| years < adult_from)
}

/// 出生记录里的父母；没有记录返回 `(None, None)`。
#[must_use]
fn parents_of(state: &WorldState, being: EntityId) -> (Option<EntityId>, Option<EntityId>) {
    state
        .society
        .births
        .get(&being)
        .map_or((None, None), |record| (record.father, record.mother))
}

/// 两人是否近亲：彼此是父母/子女，或同父同母的兄弟姐妹。
///
/// 更远的亲属（表亲、祖孙）不排除；完整亲属图仍 OPEN-45。
#[must_use]
pub fn are_close_kin(state: &WorldState, a: EntityId, b: EntityId) -> bool {
    if a == b {
        return true;
    }
    let (father_a, mother_a) = parents_of(state, a);
    let (father_b, mother_b) = parents_of(state, b);
    if father_a == Some(b) || mother_a == Some(b) || father_b == Some(a) || mother_b == Some(a) {
        return true;
    }
    matches!((father_a, father_b), (Some(left), Some(right)) if left == right)
        || matches!((mother_a, mother_b), (Some(left), Some(right)) if left == right)
}

/// 某人当前的监护人。
#[must_use]
pub fn guardian_of(state: &WorldState, ward: EntityId) -> Option<EntityId> {
    state
        .society
        .guardians
        .get(&ward)
        .copied()
        .filter(|guardian| is_alive(state, *guardian))
}

/// 孤儿是否需要监护人：出生记录里的父母都不在世。
#[must_use]
pub fn orphan_needs_guardian(state: &WorldState, being: EntityId) -> bool {
    if !is_alive(state, being) || !is_minor(state, being) {
        return false;
    }
    let (father, mother) = parents_of(state, being);
    let father_alive = father.is_some_and(|id| is_alive(state, id));
    let mother_alive = mother.is_some_and(|id| is_alive(state, id));
    !father_alive && !mother_alive
}

/// 同户监护人候选：活着、成年、不是本人、不是近亲（兄弟姐妹/父母子女）。
///
/// 按出生日早、id 小排序，最年长者优先。没有候选返回空。
#[must_use]
pub fn guardian_candidates(state: &WorldState, ward: EntityId) -> Vec<EntityId> {
    let Some(household) = household_of(state, ward) else {
        return Vec::new();
    };
    let mut candidates: Vec<(i64, EntityId)> = household
        .members
        .iter()
        .copied()
        .filter(|member| *member != ward)
        .filter(|member| is_alive(state, *member) && !is_minor(state, *member))
        .filter(|member| !are_close_kin(state, ward, *member))
        .map(|member| {
            let birth_day = state
                .society
                .births
                .get(&member)
                .map_or(i64::MAX, |record| record.birth_day);
            (birth_day, member)
        })
        .collect();
    candidates.sort_unstable();
    candidates.into_iter().map(|(_, id)| id).collect()
}

/// 往结果里补一层继承人，跳过死者、同 tick 已判死者、非活人与重复。
fn extend_layer(
    result: &mut Vec<EntityId>,
    layer: impl IntoIterator<Item = EntityId>,
    dead: EntityId,
    excluded: &[EntityId],
    state: &WorldState,
) {
    for id in layer {
        if id != dead && !excluded.contains(&id) && is_alive(state, id) && !result.contains(&id) {
            result.push(id);
        }
    }
}

/// 第一层之一：有效配偶。
fn spouse_layer(state: &WorldState, dead: EntityId) -> Option<EntityId> {
    spouse_of(state, dead)
}

/// 第一层之一：子女，按 `Society.births` 的稳定遍历顺序。
fn children_layer(state: &WorldState, dead: EntityId) -> Vec<EntityId> {
    state
        .society
        .births
        .iter()
        .filter(|(_, record)| record.father == Some(dead) || record.mother == Some(dead))
        .map(|(child, _)| *child)
        .collect()
}

/// 第二层：同户存活成员。
fn household_layer(state: &WorldState, dead: EntityId) -> Vec<EntityId> {
    household_of(state, dead)
        .map(|household| household.members.iter().copied().collect())
        .unwrap_or_default()
}

/// 第三层：同地点存活者。
fn location_layer(state: &WorldState, dead: EntityId) -> Vec<EntityId> {
    let Some(location) = state
        .society
        .beings
        .get(&dead)
        .map(|person| person.location)
    else {
        return Vec::new();
    };
    state
        .society
        .beings
        .iter()
        .filter(|(_, person)| person.location == location)
        .map(|(id, _)| *id)
        .collect()
}

/// 继承顺序，第一层由 [`crate::rules::InheritanceRule`] 决定（R47）。
///
/// - `SpouseFirst`（默认）：配偶 → 子女；
/// - `ChildrenFirst`：子女 → 配偶；
/// - `EqualSplit`：配偶与子女同层，一起进结果；
///
/// 三者都没有时才退到同户、再退到同地点。`excluded` 是同一 tick 已被判死、
/// 但 mutation 尚未落地的 being；他们不得继承。返回顺序稳定、无重复；
/// 全家都没有时返回空，调用方再回退国库（或按税率先扣税）。
#[must_use]
pub fn heirs(state: &WorldState, dead: EntityId, excluded: &[EntityId]) -> Vec<EntityId> {
    use crate::rules::InheritanceRule;

    let mut result = Vec::new();
    let spouse = spouse_layer(state, dead);
    let children = children_layer(state, dead);
    match state.rules.civil.inheritance_rule {
        InheritanceRule::SpouseFirst => {
            extend_layer(&mut result, spouse, dead, excluded, state);
            if result.is_empty() {
                extend_layer(&mut result, children, dead, excluded, state);
            }
        }
        InheritanceRule::ChildrenFirst => {
            extend_layer(&mut result, children, dead, excluded, state);
            if result.is_empty() {
                extend_layer(&mut result, spouse, dead, excluded, state);
            }
        }
        InheritanceRule::EqualSplit => {
            extend_layer(&mut result, spouse, dead, excluded, state);
            extend_layer(
                &mut result,
                children_layer(state, dead),
                dead,
                excluded,
                state,
            );
        }
    }
    if result.is_empty() {
        extend_layer(
            &mut result,
            household_layer(state, dead),
            dead,
            excluded,
            state,
        );
    }
    if result.is_empty() {
        extend_layer(
            &mut result,
            location_layer(state, dead),
            dead,
            excluded,
            state,
        );
    }
    result
}

/// 哪些人可以作为配偶：活着、有出生台账、成年、无有效配偶、不超过本文明的可婚上限。
#[must_use]
fn marriage_eligible(state: &WorldState, being: EntityId, sex: Sex, max_age: u32) -> bool {
    let Some(record) = state.society.births.get(&being) else {
        return false;
    };
    if record.sex != sex || !is_alive(state, being) || spouse_of(state, being).is_some() {
        return false;
    }
    let Some(age) = age_years(state, being) else {
        return false;
    };
    age >= state.rules.civil.adult_from_years && age <= max_age
}

/// 本日可新结的婚姻候选，按地点、年龄、id 稳定排序后贪心配对。
///
/// 只返回 `first < second` 的对，且最多 `rules.civil.max_marriages_per_day` 对。
/// 年龄差上限、男女可婚上限都读 [`crate::rules::CivilLaw`]。
/// 不用 RNG：同一状态每次调用结果相同。
#[must_use]
pub fn marriage_candidates(state: &WorldState) -> Vec<(EntityId, EntityId)> {
    let law = state.rules.civil;
    let max_pairs = law.max_marriages_per_day as usize;
    let mut pairs = Vec::new();
    for location in state.physical.locations.keys() {
        let mut men = Vec::new();
        let mut women = Vec::new();
        for (id, person) in &state.society.beings {
            if person.location != *location {
                continue;
            }
            if marriage_eligible(state, *id, Sex::Male, law.marry_to_years_male) {
                men.push((age_years(state, *id).unwrap_or(u32::MAX), *id));
            } else if marriage_eligible(state, *id, Sex::Female, law.marry_to_years_female) {
                women.push((age_years(state, *id).unwrap_or(u32::MAX), *id));
            }
        }
        men.sort_unstable();
        women.sort_unstable();
        let mut used = vec![false; women.len()];
        for (man_age, man) in men {
            if pairs.len() >= max_pairs {
                return pairs;
            }
            let mut best: Option<(u32, usize)> = None;
            for (index, (woman_age, woman)) in women.iter().enumerate() {
                if used[index] || are_close_kin(state, man, *woman) {
                    continue;
                }
                let gap = man_age.abs_diff(*woman_age);
                if gap > law.spouse_max_age_gap {
                    continue;
                }
                if best.is_none_or(|(best_gap, _)| gap < best_gap) {
                    best = Some((gap, index));
                }
            }
            if let Some((_, index)) = best {
                used[index] = true;
                let woman = women[index].1;
                let (first, second) = if man < woman {
                    (man, woman)
                } else {
                    (woman, man)
                };
                pairs.push((first, second));
            }
        }
    }
    pairs
}

/// 下一个婚姻号；空表从 1 起。
#[must_use]
pub fn next_marriage_id(state: &WorldState) -> u32 {
    state
        .society
        .marriages
        .keys()
        .next_back()
        .copied()
        .unwrap_or(0)
        .saturating_add(1)
}

/// 给测试或诊断造一条出生记录；只在本模块测试使用。
#[cfg(test)]
fn test_record(
    sex: Sex,
    father: Option<EntityId>,
    mother: Option<EntityId>,
) -> crate::birth::BirthRecord {
    use crate::birth::BirthBazi;

    crate::birth::BirthRecord {
        birth_day: 0,
        birth_hour: 0,
        birth_minute: 0,
        sex,
        father,
        mother,
        ancestral_virtue: 0,
        bazi: BirthBazi {
            pillars: [[0, 0]; 4],
            element_counts: [0; 5],
        },
        household_id: 0,
    }
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EntityKind, Grams};

    use super::*;
    use crate::state::{Being, Location, WorldState};

    fn being(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Being, counter).expect("being id")
    }

    fn test_state() -> WorldState {
        let mut state = WorldState::default();
        let location = EntityId::from_parts(EntityKind::Location, 1).expect("location");
        state.physical.locations.insert(
            location,
            Location {
                id: location,
                region: EntityId::from_parts(EntityKind::Region, 1).expect("region"),
                name: "here".to_owned(),
                food_stock: Grams::new(1),
                food_capacity: Grams::new(10),
                regen_per_tick: Grams::new(1),
            },
        );
        state
    }

    fn put_person(state: &mut WorldState, id: EntityId, alive: bool) {
        let location = *state.physical.locations.keys().next().expect("location");
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("B{counter}", counter = id.raw()),
                location,
                hunger: BasisPoints::ZERO,
                energy: BasisPoints::ZERO,
                alive,
            },
        );
        state
            .society
            .lives
            .insert(id, crate::aging::Life::new(30 * 365, 98 * 365));
    }

    fn with_people(records: &[(EntityId, Sex, Option<EntityId>, Option<EntityId>)]) -> WorldState {
        let mut state = test_state();
        for (id, sex, father, mother) in records {
            put_person(&mut state, *id, true);
            state
                .society
                .births
                .insert(*id, test_record(*sex, *father, *mother));
        }
        state
    }

    #[test]
    fn marriage_candidates_pair_adults_and_skip_siblings() {
        let a = being(1);
        let b = being(2);
        let c = being(3);
        let d = being(4);
        let mut state = with_people(&[
            (a, Sex::Male, None, None),
            (b, Sex::Female, None, None),
            (c, Sex::Male, None, None),
            (d, Sex::Female, Some(a), None),
        ]);
        // d 是 a 的女儿，不能与 a；b 与 c 可以。
        state.society.births.get_mut(&d).expect("d").father = Some(a);
        let pairs = marriage_candidates(&state);
        assert_eq!(pairs, vec![(a, b), (c, d)]);
    }

    #[test]
    fn heirs_put_spouse_before_children_and_household() {
        let father = being(1);
        let mother = being(2);
        let child = being(3);
        let sibling = being(4);
        let mut state = with_people(&[
            (father, Sex::Male, None, None),
            (mother, Sex::Female, None, None),
            (child, Sex::Female, Some(father), Some(mother)),
            (sibling, Sex::Male, None, None),
        ]);
        state.society.marriages.insert(
            1,
            Marriage {
                id: 1,
                first: father,
                second: mother,
                started_tick: Tick::ZERO,
                ended_tick: None,
            },
        );
        state.society.households.insert(
            1,
            Household {
                id: 1,
                founded_tick: Tick::ZERO,
                members: [father, mother, child, sibling].into_iter().collect(),
            },
        );
        let found = heirs(&state, father, &[]);
        assert_eq!(found, vec![mother]);
        let excluded = [mother];
        let found = heirs(&state, father, &excluded);
        assert_eq!(found, vec![child]);
    }

    #[test]
    fn orphan_gets_oldest_adult_in_household() {
        let dead_father = being(10);
        let dead_mother = being(11);
        let child = being(12);
        let young_uncle = being(13);
        let old_aunt = being(14);
        let mut state = with_people(&[
            (dead_father, Sex::Male, None, None),
            (dead_mother, Sex::Female, None, None),
            (child, Sex::Female, Some(dead_father), Some(dead_mother)),
            (young_uncle, Sex::Male, None, None),
            (old_aunt, Sex::Female, None, None),
        ]);
        state
            .society
            .beings
            .get_mut(&dead_father)
            .expect("father")
            .alive = false;
        state
            .society
            .beings
            .get_mut(&dead_mother)
            .expect("mother")
            .alive = false;
        state
            .society
            .lives
            .insert(young_uncle, crate::aging::Life::new(20 * 365, 98 * 365));
        state
            .society
            .lives
            .insert(old_aunt, crate::aging::Life::new(40 * 365, 98 * 365));
        state
            .society
            .lives
            .insert(child, crate::aging::Life::new(5 * 365, 98 * 365));
        state
            .society
            .births
            .get_mut(&young_uncle)
            .expect("young")
            .birth_day = -20 * 365;
        state
            .society
            .births
            .get_mut(&old_aunt)
            .expect("old")
            .birth_day = -40 * 365;
        state.society.households.insert(
            1,
            Household {
                id: 1,
                founded_tick: Tick::ZERO,
                members: [child, young_uncle, old_aunt].into_iter().collect(),
            },
        );
        assert!(orphan_needs_guardian(&state, child));
        assert_eq!(
            guardian_candidates(&state, child),
            vec![old_aunt, young_uncle]
        );
    }

    #[test]
    fn no_family_heirs_falls_back_to_location() {
        let dead = being(20);
        let neighbor = being(21);
        let mut state = with_people(&[
            (dead, Sex::Male, None, None),
            (neighbor, Sex::Female, None, None),
        ]);
        state.society.beings.get_mut(&dead).expect("dead").alive = false;
        assert_eq!(heirs(&state, dead, &[]), vec![neighbor]);
    }

    fn family_fixture() -> (WorldState, EntityId, EntityId, EntityId) {
        let father = being(1);
        let mother = being(2);
        let child = being(3);
        let mut state = with_people(&[
            (father, Sex::Male, None, None),
            (mother, Sex::Female, None, None),
            (child, Sex::Female, Some(father), Some(mother)),
        ]);
        state.society.marriages.insert(
            1,
            Marriage {
                id: 1,
                first: father,
                second: mother,
                started_tick: Tick::ZERO,
                ended_tick: None,
            },
        );
        (state, father, mother, child)
    }

    #[test]
    fn children_first_hands_the_estate_to_the_child() {
        use crate::rules::InheritanceRule;
        let (mut state, father, mother, child) = family_fixture();
        state.rules.civil.inheritance_rule = InheritanceRule::ChildrenFirst;
        assert_eq!(heirs(&state, father, &[]), vec![child]);
        // 没有子女时才回落到配偶。
        assert_eq!(heirs(&state, mother, &[]), vec![child]);
        let mut without_child = state;
        without_child
            .society
            .beings
            .get_mut(&child)
            .expect("child")
            .alive = false;
        assert_eq!(heirs(&without_child, father, &[]), vec![mother]);
    }

    #[test]
    fn equal_split_puts_spouse_and_children_in_one_layer() {
        use crate::rules::InheritanceRule;
        let (mut state, father, mother, child) = family_fixture();
        state.rules.civil.inheritance_rule = InheritanceRule::EqualSplit;
        assert_eq!(heirs(&state, father, &[]), vec![mother, child]);
    }

    #[test]
    fn the_adulthood_threshold_comes_from_the_law() {
        let (mut state, father, mother, _) = family_fixture();
        // 把成年门槛抬到 40 岁：30 岁的两个人都不再是「成年」，婚姻候选为空。
        state.rules.civil.adult_from_years = 40;
        assert!(is_minor(&state, father));
        assert!(marriage_candidates(&state).is_empty());
        // 降回 14 岁：仍是成年。
        state.rules.civil.adult_from_years = 14;
        assert!(!is_minor(&state, mother));
    }
}
