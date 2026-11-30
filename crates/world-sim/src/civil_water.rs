//! 文明层调水（R46，`S7-E3` D1 → D2）。
//!
//! # 为什么单独一个模块
//!
//! 取水与供水是 **S6 区域层**的账（[`crate::water`] 的 `advance_day`：一块地自己的产流、
//! 许可、蓄水、缺口）。**S7 文明层**要回答的是另一件事：一块缺水、另一块有余量时，水能不能
//! 送过去、送多少、路上损失多少、送不到怎么报缺。它是「跨块」的裁决，不是单块的水文，
//! 所以不塞进 `hydrology_system` 的单块循环。
//!
//! # 账怎么记（三条不变量）
//!
//! - **调入** `transferred_in_ml_day[to]` 直接进站点供给，**不进蓄水**；
//! - **调出** `transferred_out_ml_day[from]` 与路上损失 `transfer_lost_ml_day[from]` 一起
//!   从 `stored_ml[from]` 取走；
//! - 守恒 `Σ 调出 = Σ 调入 + Σ 路上损失`（`WaterNet::closure_error` 的 T 断言）。
//!
//! 于是 C 断言是 `abstracted + transferred_in == supplied + lost`，D 断言是
//! `runoff − abstracted − to_channel − transferred_out − transfer_lost == ΔS`。
//!
//! # 参数是 SEEDED，不是实测
//!
//! 5% 输水损失、10% 生态预留、1 m³ 最小调水量都是**业务约束/量级参照**：没有某一条真实
//! 干渠的输水损失率可引，也没给任何流域做过调度校准。所以本模块只到 D2，`docs/15` 的
//! `S7-E3` `gap` 保留「真实输水损失率未校准」。

use crate::water::{SUBCATCHMENTS, WaterNet};

/// `water.transfer` 事件 kind（R46）。
pub const EVENT_KIND_WATER_TRANSFER: &str = "water.transfer";

/// 跨块输水损失率，ppm（5%）。
///
/// **SEEDED（量级参照）**：明渠/管道长距离输水的损失量级；不是本仓任何一条干渠的实测。
pub const TRANSFER_LOSS_PPM: i64 = 50_000;

/// 生态/应急预留，ppm（10%）。
///
/// **SEEDED（业务约束）**：蓄水不调空，留一成给生态与应急；不是实测。
pub const RESERVE_PPM: i64 = 100_000;

/// 最小调水量，毫升（1 m³）。
///
/// 低于 1 m³ 的跨块调水不值得记账，也不值得发事件。
pub const MIN_TRANSFER_ML: i64 = 1_000_000;

/// 一笔跨块调水：从 `from` 块取 `volume_ml` 原水，路上损失 `loss_ml`，净到 `to` 块
/// `volume_ml − loss_ml`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UtilityTransfer {
    /// 水源子流域。
    pub from: u8,
    /// 受水子流域。
    pub to: u8,
    /// 调出原水，毫升。
    pub volume_ml: i64,
    /// 路上损失，毫升。
    pub loss_ml: i64,
}

impl UtilityTransfer {
    /// 净到水量，毫升。
    #[must_use]
    pub fn incoming_ml(&self) -> i64 {
        self.volume_ml - self.loss_ml
    }
}

/// 一天的调水计划。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TransferPlan {
    /// 实际调水对，按「缺口降序、块号升序」的目标块顺序排列。
    pub transfers: Vec<UtilityTransfer>,
    /// 调完之后仍然送不到的水量，毫升（缺口不抹平）。
    pub unserved_ml: i64,
}

impl TransferPlan {
    /// 计划是否为空（没有可调的水，也没有缺口）。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.transfers.is_empty()
    }

    /// 净到水合计，毫升。
    #[must_use]
    pub fn delivered_ml(&self) -> i64 {
        self.transfers
            .iter()
            .map(UtilityTransfer::incoming_ml)
            .sum()
    }
}

/// 从当天水账里算一份调水计划。
///
/// 输入只读：`water.sites` 的缺口、`water.stored_ml` 与 `water.storage_capacity_ml`。
///
/// 规则（稳定、可重放）：
///
/// 1. 缺口块按 `shortfall` 降序、块号升序；
/// 2. 水源块按可调余量 `stored − capacity × RESERVE_PPM` 降序、块号升序；
/// 3. 逐个缺口块从水源块取水，`volume` 同时受「净到水不超过缺口」与「调出 + 损失不超过
///    余量」两条约束；
/// 4. 低于 [`MIN_TRANSFER_ML`] 的不调；调完仍差的部分记进 `unserved_ml`。
#[must_use]
pub fn plan_transfers(water: &WaterNet) -> TransferPlan {
    // 缺口按块汇总：只算**生活用水缺口**（`domestic_demand − supplied`，且不超过总缺口）。
    // 农业缺口不进调水计划：跨区调水保居民喝水，不补贴灌溉，否则连通的网会把所有站点补满。
    let mut shortfall = [0_i64; SUBCATCHMENTS];
    for site in water.sites.values() {
        let block = usize::from(site.subcatchment);
        if let Some(slot) = shortfall.get_mut(block) {
            let domestic_gap = site
                .domestic_demand_ml_day
                .saturating_sub(site.supplied_ml_day)
                .max(0);
            let gap = domestic_gap.min(site.shortfall_ml_day.max(0));
            *slot = slot.saturating_add(gap);
        }
    }
    // 可调余量：蓄水扣掉生态预留，负的按 0 算。
    let mut available = [0_i64; SUBCATCHMENTS];
    for (block, slot) in available.iter_mut().enumerate() {
        let capacity = water.storage_capacity_ml.get(block).copied().unwrap_or(0);
        let stored = water.stored_ml.get(block).copied().unwrap_or(0);
        let reserve = capacity.saturating_mul(RESERVE_PPM) / 1_000_000;
        *slot = (stored - reserve).max(0);
    }

    let mut sinks: Vec<usize> = (0..SUBCATCHMENTS)
        .filter(|block| shortfall[*block] > 0)
        .collect();
    sinks.sort_by(|a, b| shortfall[*b].cmp(&shortfall[*a]).then(a.cmp(b)));
    let mut sources: Vec<usize> = (0..SUBCATCHMENTS)
        .filter(|block| available[*block] >= MIN_TRANSFER_ML)
        .collect();
    sources.sort_by(|a, b| available[*b].cmp(&available[*a]).then(a.cmp(b)));

    let mut remaining = available;
    let mut transfers = Vec::new();
    let mut unserved = 0_i64;
    for sink in sinks {
        let mut need = shortfall[sink];
        for &source in &sources {
            if need <= 0 {
                break;
            }
            if source == sink {
                continue;
            }
            let cap = remaining[source];
            if cap < MIN_TRANSFER_ML {
                continue;
            }
            // 两条上限：
            // - 净到水 ≤ 缺口：volume × (1e6 − ppm) / 1e6 ≤ need；
            // - 调出 + 损失 ≤ 余量：volume × (1e6 + ppm) / 1e6 ≤ cap。
            let max_for_need = need.saturating_mul(1_000_000) / (1_000_000 - TRANSFER_LOSS_PPM);
            let max_for_cap = cap.saturating_mul(1_000_000) / (1_000_000 + TRANSFER_LOSS_PPM);
            let volume = max_for_need.min(max_for_cap);
            if volume < MIN_TRANSFER_ML {
                continue;
            }
            let loss = volume.saturating_mul(TRANSFER_LOSS_PPM) / 1_000_000;
            let incoming = volume - loss;
            if incoming <= 0 {
                continue;
            }
            let Ok(from) = u8::try_from(source) else {
                continue;
            };
            let Ok(to) = u8::try_from(sink) else {
                continue;
            };
            transfers.push(UtilityTransfer {
                from,
                to,
                volume_ml: volume,
                loss_ml: loss,
            });
            remaining[source] = cap - volume - loss;
            need -= incoming;
        }
        unserved = unserved.saturating_add(need);
    }
    TransferPlan {
        transfers,
        unserved_ml: unserved,
    }
}

/// 把调水计划落到水账上，返回改写后的 `WaterNet`。
///
/// 不做新的裁决：`plan` 已经限好「净到水 ≤ 缺口」与「调出 + 损失 ≤ 余量」，这里只做记账。
/// 调入按目标块内站点 id 升序分配，与 `advance_day` 的分配顺序一致。
#[must_use]
pub fn apply_transfers(mut water: WaterNet, plan: &TransferPlan) -> WaterNet {
    for transfer in &plan.transfers {
        let from = usize::from(transfer.from);
        let to = usize::from(transfer.to);
        if from >= SUBCATCHMENTS || to >= SUBCATCHMENTS || from == to {
            continue;
        }
        let incoming = transfer.incoming_ml();
        if incoming <= 0 {
            continue;
        }
        water.transferred_out_ml_day[from] =
            water.transferred_out_ml_day[from].saturating_add(transfer.volume_ml);
        water.transfer_lost_ml_day[from] =
            water.transfer_lost_ml_day[from].saturating_add(transfer.loss_ml);
        water.transferred_out_ml_year[from] =
            water.transferred_out_ml_year[from].saturating_add(transfer.volume_ml);
        water.transfer_lost_ml_year[from] =
            water.transfer_lost_ml_year[from].saturating_add(transfer.loss_ml);
        water.stored_ml[from] =
            water.stored_ml[from].saturating_sub(transfer.volume_ml + transfer.loss_ml);
        water.transferred_in_ml_day[to] = water.transferred_in_ml_day[to].saturating_add(incoming);
        water.transferred_in_ml_year[to] =
            water.transferred_in_ml_year[to].saturating_add(incoming);

        // 按站点 id 升序分配：只补生活用水缺口，先扣缺口，再记年度累计。
        let mut left = incoming;
        for site in water.sites.values_mut() {
            if left <= 0 {
                break;
            }
            if usize::from(site.subcatchment) != to {
                continue;
            }
            let domestic_gap = site
                .domestic_demand_ml_day
                .saturating_sub(site.supplied_ml_day)
                .max(0);
            let take = left.min(site.shortfall_ml_day.max(0)).min(domestic_gap);
            if take <= 0 {
                continue;
            }
            site.supplied_ml_day = site.supplied_ml_day.saturating_add(take);
            site.shortfall_ml_day = site.shortfall_ml_day.saturating_sub(take);
            site.supplied_ml_year = site.supplied_ml_year.saturating_add(take);
            site.shortfall_ml_year = site.shortfall_ml_year.saturating_sub(take);
            left -= take;
        }
        // left 理论上是 0：`plan` 限了「净到水 ≤ 缺口」。真出现正数说明缺口在计划之后变了，
        // 这里不抹平也不改账——多出来的水留在 transferred_in 里，由 T 断言与 C 断言暴露。
    }
    water
}

/// 编码 `water.transfer` 的负载：`from(u8) | to(u8) | volume_ml(i64) | loss_ml(i64) | unserved_ml(i64)`。
#[must_use]
pub fn encode_water_transfer(
    from: u8,
    to: u8,
    volume_ml: i64,
    loss_ml: i64,
    unserved_ml: i64,
) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(26);
    bytes.push(from);
    bytes.push(to);
    bytes.extend_from_slice(&volume_ml.to_le_bytes());
    bytes.extend_from_slice(&loss_ml.to_le_bytes());
    bytes.extend_from_slice(&unserved_ml.to_le_bytes());
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::water::WaterSite;
    use std::collections::BTreeMap;
    use world_domain::{EntityId, EntityKind};

    fn site_id(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Location, counter).expect("测试地点 id")
    }

    fn site_at(block: u8, demand: i64, supplied: i64) -> WaterSite {
        WaterSite {
            subcatchment: block,
            demand_ml_day: demand,
            supplied_ml_day: supplied,
            shortfall_ml_day: demand - supplied,
            demand_ml_year: demand,
            supplied_ml_year: supplied,
            shortfall_ml_year: demand - supplied,
            // 测试里把整笔需求都当生活用水：调水的上限只认这一笔。
            domestic_demand_ml_day: demand,
        }
    }

    /// 一块缺水、一块满库、一块半库：只有满库那块该出水。
    #[test]
    fn a_short_block_draws_from_the_full_one() {
        let mut water = WaterNet::default();
        for block in 0..SUBCATCHMENTS {
            water.stored_ml[block] = 0;
            water.storage_capacity_ml[block] = 100_000_000;
        }
        // 第 0 块蓄水 90,000,000（容量 100,000,000，预留 10% → 可调 80,000,000）
        water.stored_ml[0] = 90_000_000;
        // 第 1 块缺水 3,000,000
        let mut sites = BTreeMap::new();
        sites.insert(site_id(1), site_at(1, 5_000_000, 2_000_000));
        water.sites = sites;
        // 初始的 200 万供给来自本地取水：C 断言的左边要配平。
        water.abstracted_ml_day[1] = 2_000_000;

        let plan = plan_transfers(&water);
        assert_eq!(plan.transfers.len(), 1, "只有第 0 块有可调余量");
        let transfer = plan.transfers[0];
        assert_eq!(transfer.from, 0);
        assert_eq!(transfer.to, 1);
        // 净到水刚好补满缺口：volume × (1 − 5%) = 3,000,000，所以调出 3,157,894。
        assert_eq!(transfer.volume_ml, 3_157_894);
        assert_eq!(transfer.loss_ml, 157_894);
        assert_eq!(transfer.incoming_ml(), 3_000_000);
        assert_eq!(plan.unserved_ml, 0);

        let after = apply_transfers(water, &plan);
        assert_eq!(after.stored_ml[0], 90_000_000 - 3_315_788);
        assert_eq!(after.transferred_out_ml_day[0], 3_157_894);
        assert_eq!(after.transfer_lost_ml_day[0], 157_894);
        assert_eq!(after.transferred_in_ml_day[1], 3_000_000);
        assert_eq!(after.sites[&site_id(1)].supplied_ml_day, 5_000_000);
        assert_eq!(after.sites[&site_id(1)].shortfall_ml_day, 0);
        assert_eq!(after.closure_error(), None, "C 与 T 断言必须成立");
    }

    /// 没有余量：一块也不调，缺口原样留着。
    #[test]
    fn no_surplus_means_no_transfer() {
        let mut water = WaterNet::default();
        for block in 0..SUBCATCHMENTS {
            water.stored_ml[block] = 0;
        }
        let mut sites = BTreeMap::new();
        sites.insert(site_id(1), site_at(1, 1_000_000, 0));
        water.sites = sites;
        let plan = plan_transfers(&water);
        assert!(plan.transfers.is_empty());
        assert_eq!(plan.unserved_ml, 1_000_000);
    }

    /// 余量不足：调一点，剩下的缺口不抹平。
    #[test]
    fn a_small_surplus_leaves_the_rest_unserved() {
        let mut water = WaterNet::default();
        for block in 0..SUBCATCHMENTS {
            water.storage_capacity_ml[block] = 1_000_000_000;
            water.stored_ml[block] = 0;
        }
        // 第 2 块可调 10,000,000（蓄水 110,000,000，预留 100,000,000）
        water.stored_ml[2] = 110_000_000;
        let mut sites = BTreeMap::new();
        sites.insert(site_id(1), site_at(1, 100_000_000, 0));
        water.sites = sites;

        let plan = plan_transfers(&water);
        assert_eq!(plan.transfers.len(), 1);
        let transfer = plan.transfers[0];
        // 余量上限：volume × 1.05 ≤ 10,000,000 → volume ≤ 9,523,809
        assert_eq!(transfer.volume_ml, 9_523_809);
        assert_eq!(transfer.loss_ml, 476_190);
        let incoming = transfer.incoming_ml();
        assert!(incoming <= 10_000_000, "净到水不许超过余量");
        assert_eq!(plan.unserved_ml, 100_000_000 - incoming);
    }

    /// 调水的 T 守恒：调出 = 调入 + 损失，长度不对时 closure_error 报错。
    #[test]
    fn the_transfer_ledger_must_balance() {
        let mut water = WaterNet::default();
        // 账要自洽：调入 90 必须落到站点供给里，否则 C 断言先报。
        let mut sites = BTreeMap::new();
        sites.insert(site_id(1), site_at(1, 90, 90));
        water.sites = sites;
        water.transferred_out_ml_day[0] = 100;
        water.transferred_in_ml_day[1] = 90;
        water.transfer_lost_ml_day[0] = 10;
        assert_eq!(water.closure_error(), None);

        water.transfer_lost_ml_day[0] = 9;
        assert!(water.closure_error().is_some(), "少 1 毫升也要报");

        water.transfer_lost_ml_day[0] = 0;
        water.transferred_out_ml_day.pop();
        assert!(water.closure_error().is_some(), "数组长度不齐必须报");
    }

    /// 参数口径固定：5% 与 10% 是 SEEDED，不是实测。
    #[test]
    fn the_parameters_are_seeded_by_design() {
        assert_eq!(TRANSFER_LOSS_PPM, 50_000);
        assert_eq!(RESERVE_PPM, 100_000);
        assert_eq!(MIN_TRANSFER_ML, 1_000_000);
    }
}
