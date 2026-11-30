//! `world_state_view`：五块「状态读模型」的契约测试。
//!
//! 与 `views` 那一族（政治/军事/探索/阶段/工业）不同，这五块读的是 `WorldState` 的**当前**
//! 字段，不经过事件日志，因此没有 `coverage` 可言。测试也因此不构造事件流：直接往
//! [`WorldState`] 里插 region / location / being / market / species，以及物质层的地块 /
//! 建筑 / 田块 / 畜群 / 矿脉 / 载具，再让读模型把它们折成行，断言的是「状态里有什么，
//! DTO 里就该有什么」。
//!
//! 只有最后两条测试走 [`Workspace::state_view`]，因为「未知层」和「世界怎么被打开」的承诺是
//! 命令层的，不看工作线程就验证不了。

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use app_api::state_view::{
    CivilizationView, EcologyView, EconomyView, FLOW_WINDOW_TICKS, GeographyView,
    LocationMaterialRow, MAX_PURSE_ROWS, MaterialEntityRow, MaterialView, ParcelKindRow,
    REASON_UNKNOWN_STATE_LAYER, StateLayerKind, StateView, StateViewRequest, state_view_dto,
};
use app_api::workspace::Workspace;
use serde_json::json;
use world_domain::{
    BasisPoints, EntityId, EntityKind, EventActor, EventEnvelope, EventId, EventSequence, Grams,
    KindId, Money, Payload, Revision, SystemId, Tick, WorldId,
};
use world_sim::geo::reference_city_for_climate;
use world_sim::material::{Deposit, Field, Herd, Parcel, ParcelKind, Structure, Vehicle};
use world_sim::nature::EVENT_KIND_MIGRATION;
use world_sim::nature::race::migration_payload;
use world_sim::society::{CivilizationStage, TechNode};
use world_sim::state::{
    Being, City, GoodId, GoodLedger, Location, Market, Region, SpeciesRecord, WorldState,
};
use world_sim::systems::movement_system::{
    EVENT_KIND_MOVES, MovedStep, movement_payload, read_movement_payload,
};
use world_sim::systems::population_system::capacity_for;
use world_sim::{WorldSession, default_registry};
use world_store::{SqliteSaveSink, WorldPaths};

const WORLD_BYTE: u8 = 0x77;

fn world_id() -> WorldId {
    WorldId::from_bytes([WORLD_BYTE; 16])
}

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("fixture entity ids are valid")
}

/// 两片 region、三个 location、四个活人加一个死人的地理夹具。
///
/// 数字是刻意挑的：`capacity_for` 对 2600g / 1600g / 352g 分别给出 162 / 100 / 22 个座位，
/// 而 2952g 的总容量与 150g 的总库存让「求和」这件事有具体数字可断言。
fn two_regions() -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_id = world_id();
    state.meta.name = "State View Basin".to_string();
    state.meta.tick = Tick::new(2_500);
    state.meta.revision = Revision::new(1);

    let north = entity(EntityKind::Region, 1);
    state.physical.regions.insert(
        north,
        Region {
            id: north,
            name: "Northern Reach".to_string(),
            climate_code: 3,
            food_capacity: Grams::new(2_600),
            x: 0,
            y: 0,
        },
    );
    let south = entity(EntityKind::Region, 2);
    state.physical.regions.insert(
        south,
        Region {
            id: south,
            name: "Southern Shore".to_string(),
            climate_code: 7,
            food_capacity: Grams::new(352),
            x: 2,
            y: 1,
        },
    );

    let kaifeng = entity(EntityKind::Location, 1);
    state.physical.locations.insert(
        kaifeng,
        Location {
            id: kaifeng,
            region: north,
            name: "Kaifeng".to_string(),
            food_stock: Grams::new(100),
            food_capacity: Grams::new(2_600),
            regen_per_tick: Grams::new(5),
        },
    );
    let linan = entity(EntityKind::Location, 2);
    state.physical.locations.insert(
        linan,
        Location {
            id: linan,
            region: north,
            name: "Lin'an".to_string(),
            food_stock: Grams::new(50),
            food_capacity: Grams::new(1_600),
            regen_per_tick: Grams::new(3),
        },
    );
    let quanzhou = entity(EntityKind::Location, 3);
    state.physical.locations.insert(
        quanzhou,
        Location {
            id: quanzhou,
            region: south,
            name: "Quanzhou".to_string(),
            food_stock: Grams::new(0),
            food_capacity: Grams::new(352),
            regen_per_tick: Grams::new(1),
        },
    );

    // 活人：两个在 Kaifeng、一个在 Lin'an；死人也在 Lin'an（不该被算进任何计数）；
    // 还有一个活人站在一个不存在的地点（不该凭空归到任何 region 名下）。
    for (counter, at, alive) in [
        (1u128, kaifeng, true),
        (2, kaifeng, true),
        (3, linan, true),
        (4, linan, false),
        (5, entity(EntityKind::Location, 99), true),
    ] {
        let id = entity(EntityKind::Being, counter);
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("B{counter}"),
                location: at,
                hunger: BasisPoints::new(0),
                energy: BasisPoints::new(10_000),
                alive,
            },
        );
    }
    state
}

fn view_of(state: &WorldState, kind: StateLayerKind) -> StateView {
    state_view_dto(kind, world_id(), state).view
}

/// 一次「某人从哪走到哪」的步，事件负载里的最小单位。
fn step(from: EntityId, to: EntityId, being: u128) -> MovedStep {
    MovedStep {
        from,
        to,
        being: entity(EntityKind::Being, being),
    }
}

fn geography(state: &WorldState) -> GeographyView {
    match view_of(state, StateLayerKind::Geography) {
        StateView::Geography(view) => view,
        other => panic!("geography 层必须回地理视图，实际是 {other:?}"),
    }
}

fn economy(state: &WorldState) -> EconomyView {
    match view_of(state, StateLayerKind::Economy) {
        StateView::Economy(view) => view,
        other => panic!("economy 层必须回经济视图，实际是 {other:?}"),
    }
}

fn ecology(state: &WorldState) -> EcologyView {
    match view_of(state, StateLayerKind::Ecology) {
        StateView::Ecology(view) => view,
        other => panic!("ecology 层必须回生态视图，实际是 {other:?}"),
    }
}

fn civilization(state: &WorldState) -> CivilizationView {
    match view_of(state, StateLayerKind::Civilization) {
        StateView::Civilization(view) => view,
        other => panic!("civilization 层必须回文明视图，实际是 {other:?}"),
    }
}

fn material(state: &WorldState) -> MaterialView {
    match view_of(state, StateLayerKind::Material) {
        StateView::Material(view) => view,
        other => panic!("material 层必须回物质视图，实际是 {other:?}"),
    }
}

/// 一个空世界对五层都必须回答「空集合」，而不是报错——面板第一次打开时看到的就是它。
#[test]
fn empty_world_answers_every_layer_with_empty_collections() {
    let state = WorldState::default();

    let geography = geography(&state);
    assert!(geography.regions.is_empty());
    assert!(geography.locations.is_empty());
    assert_eq!(geography.grid_columns, 0, "没有 region 就没有网格列");
    assert_eq!(geography.grid_rows, 0);
    assert_eq!(geography.total_food_capacity_g, 0);
    assert_eq!(geography.total_food_stock_g, 0);

    let economy = economy(&state);
    assert_eq!(economy.treasury, 0);
    assert_eq!(economy.money_supply, 0);
    assert_eq!(economy.purse_count, 0);
    assert!(economy.purses.is_empty());
    assert!(economy.markets.is_empty());
    assert_eq!(economy.total_grain_stock_g, 0);
    assert_eq!(economy.total_meal_stock_g, 0);

    let ecology = ecology(&state);
    assert_eq!(ecology.species_count, 0);
    assert!(ecology.species.is_empty());
    assert_eq!(ecology.total_biomass_g, 0);
    assert!(ecology.biomass_by_trophic.is_empty());

    let civilization = civilization(&state);
    assert_eq!(civilization.stage, "band");
    assert_eq!(civilization.stage_since_tick, "0");
    assert_eq!(civilization.stage_ordinal, 0);
    assert!(civilization.discovered.is_empty());
    assert_eq!(civilization.population, 0);

    let material = material(&state);
    assert!(material.regions.is_empty(), "没有 region 就没有 region 行");
    assert!(
        material.locations.is_empty(),
        "没有 location 就没有 location 行"
    );
    assert!(material.parcels.is_empty());
    assert!(material.structures.is_empty());
    assert!(material.fields.is_empty());
    assert!(material.herds.is_empty());
    assert!(material.deposits.is_empty());
    assert!(material.vehicles.is_empty());
    assert_eq!(material.total_parcel_count, 0);
    assert_eq!(material.total_parcel_area_bp, 0);
    assert_eq!(material.total_structure_count, 0);
    assert_eq!(material.total_built_structure_count, 0);
    assert_eq!(material.total_field_count, 0);
    assert_eq!(material.total_field_area_bp, 0);
    assert_eq!(material.total_herd_count, 0);
    assert_eq!(material.total_head_count, 0);
    assert_eq!(material.total_deposit_count, 0);
    assert_eq!(material.total_deposit_remaining_g, 0);
    assert_eq!(material.total_deposit_mined_g, 0);
    assert_eq!(material.total_vehicle_count, 0);
    assert_eq!(material.total_vehicle_load_g, 0);
}

/// region 行上的 `location_count` / `alive_beings` 是聚合出来的，不是状态里存的。
#[test]
fn regions_count_their_locations_and_their_living_beings() {
    let state = two_regions();
    let geography = geography(&state);

    assert_eq!(geography.regions.len(), 2);
    assert_eq!(geography.regions[0].name, "Northern Reach");
    assert_eq!(geography.regions[0].location_count, 2, "北岸有两个地点");
    assert_eq!(
        geography.regions[0].alive_beings, 3,
        "两个在 Kaifeng、一个在 Lin'an"
    );
    assert_eq!(geography.regions[1].name, "Southern Shore");
    assert_eq!(geography.regions[1].location_count, 1);
    assert_eq!(geography.regions[1].alive_beings, 0, "Quanzhou 没人");

    // 行序按 id 升序：夹具的 counter 递增，所以先北后南。
    let ids: Vec<&str> = geography
        .regions
        .iter()
        .map(|row| row.id.as_str())
        .collect();
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    assert_eq!(ids, sorted, "regions 必须按 id 升序");

    assert_eq!(geography.regions[0].climate_code, 3);
    assert_eq!(geography.regions[0].food_capacity_g, 2_600);
    assert_eq!(geography.regions[0].x, 0);
    assert_eq!(geography.regions[1].x, 2);
    assert_eq!(geography.regions[1].y, 1);
}

/// 地点行要带出它所属 region 的名字，并且 `seats` 与 `capacity_for` 一致。
#[test]
fn location_rows_carry_their_region_name_and_their_seats() {
    let state = two_regions();
    let geography = geography(&state);

    assert_eq!(geography.locations.len(), 3);
    let kaifeng = &geography.locations[0];
    assert_eq!(kaifeng.name, "Kaifeng");
    assert_eq!(kaifeng.region_name, "Northern Reach");
    assert_eq!(kaifeng.region, entity(EntityKind::Region, 1).to_base32());
    assert_eq!(kaifeng.food_stock_g, 100);
    assert_eq!(kaifeng.food_capacity_g, 2_600);
    assert_eq!(kaifeng.regen_per_tick_g, 5);
    assert_eq!(kaifeng.alive_beings, 2);
    assert_eq!(kaifeng.seats, capacity_for(Grams::new(2_600)));
    // R10：`food_capacity` 改成一年产量、每人常备 73 公斤，2,600 公斤的年产量
    // 折成 35 个座位（旧口径下同一块地是 325 座，那是「两天产量」的读法）。
    assert_eq!(kaifeng.seats, 35);

    let linan = &geography.locations[1];
    assert_eq!(linan.region_name, "Northern Reach");
    assert_eq!(linan.alive_beings, 1, "Lin'an 的死者不该被算进来");
    // 1,600 公斤年产量 ÷ 73 公斤/人 = 21 座（旧口径是 200 座）。
    assert_eq!(linan.seats, 21);

    let quanzhou = &geography.locations[2];
    assert_eq!(quanzhou.region_name, "Southern Shore");
    assert_eq!(quanzhou.alive_beings, 0);
    // 352 公斤年产量 ÷ 73 公斤/人 = 4 座（旧口径是 44 座）。
    assert_eq!(quanzhou.seats, 4);

    let ids: Vec<&str> = geography
        .locations
        .iter()
        .map(|row| row.id.as_str())
        .collect();
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    assert_eq!(ids, sorted, "locations 必须按 id 升序");
}

/// 总量与网格尺寸：`grid_columns/rows` 是 `max(x|y) + 1`，两个总量是各自的求和。
#[test]
fn geography_totals_sum_the_state_and_size_the_grid() {
    let state = two_regions();
    let geography = geography(&state);

    let capacity: i64 = geography
        .regions
        .iter()
        .map(|row| row.food_capacity_g)
        .sum();
    assert_eq!(capacity, 2_952, "2600 + 352");
    assert_eq!(geography.total_food_capacity_g, 2_952);

    let stock: i64 = geography.locations.iter().map(|row| row.food_stock_g).sum();
    assert_eq!(stock, 150, "100 + 50 + 0");
    assert_eq!(geography.total_food_stock_g, 150);

    assert_eq!(geography.grid_columns, 3, "max(x)=2，所以三列");
    assert_eq!(geography.grid_rows, 2, "max(y)=1，所以两行");
}

/// 城市是状态里的独立实体：城市行回显覆盖地点、活人与现实参照，地点行回显所属城市；
/// 没有城市的旧状态地点仍是 `None`，不编造归属。
#[test]
fn cities_are_real_entities_and_locations_echo_their_city() {
    let mut state = two_regions();
    let north = entity(EntityKind::Region, 1);
    let south = entity(EntityKind::Region, 2);
    let quanzhou = entity(EntityKind::Location, 3);

    let north_city = entity(EntityKind::Settlement, 1);
    state.physical.cities.insert(
        north_city,
        City {
            id: north_city,
            region: north,
            name: "Northern Reach城".to_string(),
            founded_tick: Tick::new(0),
            locations: [
                entity(EntityKind::Location, 1),
                entity(EntityKind::Location, 2),
            ]
            .into_iter()
            .collect(),
            reference: reference_city_for_climate(3),
        },
    );
    let south_city = entity(EntityKind::Settlement, 2);
    state.physical.cities.insert(
        south_city,
        City {
            id: south_city,
            region: south,
            name: "Southern Shore城".to_string(),
            founded_tick: Tick::new(42),
            locations: [quanzhou].into_iter().collect(),
            reference: None,
        },
    );

    let geography = geography(&state);
    assert_eq!(geography.cities.len(), 2, "两座城市都要出现在投影里");
    let first = &geography.cities[0];
    assert_eq!(first.id, north_city.to_base32(), "城市按 id 升序");
    assert_eq!(first.region_name, "Northern Reach");
    assert_eq!(first.name, "Northern Reach城");
    assert_eq!(first.founded_tick, "0");
    assert_eq!(first.location_count, 2);
    assert_eq!(first.alive_beings, 3, "Kaifeng 两人 + Lin'an 一个活人");
    let reference = reference_city_for_climate(3).expect("climate 3 has a reference");
    assert_eq!(
        first.reference_name.as_deref(),
        Some(reference.name.as_str())
    );
    assert_eq!(
        first.reference_country_code.as_deref(),
        Some(reference.country_code.as_str())
    );
    assert_eq!(
        first.reference_latitude_micro_deg,
        Some(reference.latitude_micro_deg)
    );
    assert_eq!(
        first.reference_longitude_micro_deg,
        Some(reference.longitude_micro_deg)
    );

    let second = &geography.cities[1];
    assert_eq!(second.founded_tick, "42");
    assert_eq!(second.location_count, 1);
    assert_eq!(second.alive_beings, 0, "Quanzhou 没有活人");
    assert!(second.reference_name.is_none(), "没有参照就明说没有");

    let north_locations: Vec<&app_api::state_view::LocationRow> = geography
        .locations
        .iter()
        .filter(|row| row.region_name == "Northern Reach")
        .collect();
    assert_eq!(
        north_locations.len(),
        2,
        "Northern Reach 的两个地点都在地点表"
    );
    for row in north_locations {
        assert_eq!(row.city.as_deref(), Some(north_city.to_base32().as_str()));
        assert_eq!(row.city_name.as_deref(), Some("Northern Reach城"));
    }
    let quanzhou_row = geography
        .locations
        .iter()
        .find(|row| row.name == "Quanzhou")
        .expect("Quanzhou 在地点表");
    assert_eq!(
        quanzhou_row.city.as_deref(),
        Some(south_city.to_base32().as_str())
    );
    assert_eq!(quanzhou_row.city_name.as_deref(), Some("Southern Shore城"));
}

/// 账本先于挂牌：`chartered_at` 还是 `None` 时，地点照样算「有市场」。
#[test]
fn a_market_ledger_without_a_charter_is_still_a_market() {
    let mut state = two_regions();
    let kaifeng = entity(EntityKind::Location, 1);
    state.economy.markets.insert(kaifeng, Market::new(kaifeng));

    let geography = geography(&state);
    let row = &geography.locations[0];
    assert!(row.has_market, "有账本就是市场，还没挂牌不算没有");
    assert_eq!(row.chartered_at, None);
    assert!(!geography.locations[1].has_market, "Lin'an 没有市场");

    let economy = economy(&state);
    assert_eq!(economy.markets.len(), 1);
    assert_eq!(economy.markets[0].location, kaifeng.to_base32());
    assert_eq!(economy.markets[0].location_name, "Kaifeng");
    assert_eq!(economy.markets[0].region_name, "Northern Reach");
    assert_eq!(economy.markets[0].chartered_at, None);
    assert!(economy.markets[0].goods.is_empty());
}

/// 挂牌之后，地点行与市场行都必须报出那个 tick 的十进制字符串。
#[test]
fn a_chartered_market_reports_the_tick_it_was_chartered() {
    let mut state = two_regions();
    let kaifeng = entity(EntityKind::Location, 1);
    let mut market = Market::new(kaifeng);
    market.chartered_at = Some(Tick::new(42));
    state.economy.markets.insert(kaifeng, market);

    let geography = geography(&state);
    assert!(geography.locations[0].has_market);
    assert_eq!(geography.locations[0].chartered_at.as_deref(), Some("42"));

    let economy = economy(&state);
    assert_eq!(economy.markets[0].chartered_at.as_deref(), Some("42"));
    assert_eq!(
        economy.markets[0].tax_bp,
        world_sim::economy::DEFAULT_TAX_BP.get(),
        "市场行的税率就是账本里的税率"
    );
}

/// 货币总量是「国库 + 所有钱包」——这是 `state.rs` 自己声明的恒等式。
#[test]
fn money_supply_is_the_treasury_plus_every_purse() {
    let mut state = two_regions();
    state.polity.treasury = Money::new(1_000);
    let (first, second, third) = (
        entity(EntityKind::Being, 1),
        entity(EntityKind::Being, 2),
        entity(EntityKind::Being, 3),
    );
    state.economy.purses.insert(first, Money::new(250));
    state.economy.purses.insert(second, Money::new(500));
    state.economy.purses.insert(third, Money::new(250));

    let economy = economy(&state);
    let purses: i64 = economy.purses.iter().map(|row| row.money).sum();
    assert_eq!(purses, 1_000);
    assert_eq!(economy.treasury, 1_000);
    assert_eq!(economy.money_supply, economy.treasury + purses);
    assert_eq!(economy.money_supply, 2_000);
    assert_eq!(economy.purse_count, 3);

    // 按余额降序；同为 250 的两个钱包再按 id 升序。
    let order: Vec<i64> = economy.purses.iter().map(|row| row.money).collect();
    assert_eq!(order, vec![500, 250, 250]);
    assert_eq!(economy.purses[0].being, second.to_base32());
    assert_eq!(economy.purses[1].being, first.to_base32());
    assert_eq!(economy.purses[2].being, third.to_base32());

    // 夹具里三个钱包的主人都是活的，名字由 `display_name` 给出。
    assert_eq!(economy.purses[0].name.as_deref(), Some("B2"));
    assert!(economy.purses[0].alive);
}

/// 超过 50 个钱包时只回 50 行，但 `purse_count` 报的是真实总数，且留下的是最富的那些。
#[test]
fn purses_are_capped_at_fifty_rows_and_still_report_the_full_count() {
    let mut state = WorldState::default();
    for counter in 1..=60u128 {
        let id = entity(EntityKind::Being, counter);
        let money = i64::try_from(counter).expect("60 装得进 i64");
        state.economy.purses.insert(id, Money::new(money));
    }

    let economy = economy(&state);
    assert_eq!(economy.purses.len(), MAX_PURSE_ROWS);
    assert_eq!(MAX_PURSE_ROWS, 50, "上限是契约的一部分");
    assert_eq!(economy.purse_count, 60, "被截断的只是行，不是计数");
    assert_eq!(economy.purses[0].money, 60);
    assert_eq!(economy.purses[MAX_PURSE_ROWS - 1].money, 11, "60 - 49 = 11");

    let money: Vec<i64> = economy.purses.iter().map(|row| row.money).collect();
    assert!(
        money.windows(2).all(|pair| pair[0] >= pair[1]),
        "截断后的窗口仍必须按余额降序：{money:?}"
    );
    assert!(
        !money.contains(&1),
        "最穷的那个钱包被截掉了，但它仍算在 purse_count 与 money_supply 里"
    );
    assert_eq!(economy.money_supply, 1_830, "1 + 2 + … + 60");

    // 这些钱包的主人在 `society.beings` 里并不存在：名字必须是 None，不能编。
    assert_eq!(economy.purses[0].name, None);
    assert!(!economy.purses[0].alive);
}

/// good code 的稳定名来自 `economy::GoodSpec`；未知 code 必须变成字符串，而不是 panic。
#[test]
fn good_rows_name_known_codes_and_number_unknown_ones() {
    let mut state = two_regions();
    let kaifeng = entity(EntityKind::Location, 1);
    let mut market = Market::new(kaifeng);
    market.goods.insert(
        GoodId::GRAIN,
        GoodLedger {
            stock: Grams::new(600),
            produced_last: Grams::new(40),
            consumed_last: Grams::new(10),
            price: Money::new(20),
        },
    );
    market.goods.insert(
        GoodId::MEAL,
        GoodLedger {
            stock: Grams::new(300),
            produced_last: Grams::new(5),
            consumed_last: Grams::new(2),
            price: Money::new(50),
        },
    );
    // `u16` 允许一个货架里出现当前版本还不认识的货：读模型不能说「不可能」。
    market.goods.insert(
        GoodId::new(99),
        GoodLedger {
            stock: Grams::new(7),
            produced_last: Grams::new(0),
            consumed_last: Grams::new(0),
            price: Money::new(0),
        },
    );
    state.economy.markets.insert(kaifeng, market);

    let economy = economy(&state);
    let goods = &economy.markets[0].goods;
    assert_eq!(goods.len(), 3);
    let codes: Vec<u16> = goods.iter().map(|row| row.code).collect();
    assert_eq!(codes, vec![0, 1, 99], "按 good code 升序");
    let names: Vec<&str> = goods.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(names, vec!["grain", "meal", "unknown-99"]);

    assert_eq!(goods[0].stock_g, 600);
    assert_eq!(goods[0].produced_last_g, 40);
    assert_eq!(goods[0].consumed_last_g, 10);
    assert_eq!(goods[0].price, 20);
    assert_eq!(goods[1].stock_g, 300);
    assert_eq!(goods[2].price, 0, "从未报价就是 0，读模型不改写它");

    assert_eq!(economy.total_grain_stock_g, 600);
    assert_eq!(economy.total_meal_stock_g, 300);
}

/// 三个营养级各自汇总：物种数累加、生物量累加，互不串味。
#[test]
fn the_catalog_lists_every_builtin_good_with_its_totals() {
    let mut state = two_regions();
    let kaifeng = entity(EntityKind::Location, 1);
    let mut market = Market::new(kaifeng);
    market.goods.insert(
        world_sim::state::GoodId::BREAD,
        world_sim::state::GoodLedger {
            stock: world_domain::Grams::new(500),
            ..Default::default()
        },
    );
    state.economy.markets.insert(kaifeng, market);
    let view = economy(&state);
    assert_eq!(
        view.catalog.len(),
        usize::from(world_sim::state::GoodId::COUNT)
    );
    let bread = view
        .catalog
        .iter()
        .find(|row| row.code == world_sim::state::GoodId::BREAD.code())
        .expect("bread is in the catalogue");
    assert_eq!(bread.name_zh, "馒头");
    assert_eq!(bread.total_stock_g, 500);
    assert_eq!(bread.market_count, 1);
    assert!(bread.perish_ticks > 0, "bread rots");
    assert!(bread.nutrition_bp > 0, "bread feeds");
    let timber = view
        .catalog
        .iter()
        .find(|row| row.code == world_sim::state::GoodId::TIMBER.code())
        .expect("timber");
    assert_eq!(timber.total_stock_g, 0);
    assert_eq!(timber.market_count, 0);
    assert_eq!(timber.perish_ticks, 0, "wood keeps");
    // 价格要能按质量比较（JOB-0099）：木料一件 50 公斤、基准价 30，所以每吨 600。
    assert_eq!(timber.mass_kg_per_unit, 50);
    assert_eq!(timber.base_price_per_tonne, 600);
    // 食物也声明了质量（JOB-0099）：一个库存单位就是一公斤，于是每吨价也拿得出来。
    // 馒头基准价 18 钱/公斤 → 每吨 18 000 钱；谷物 6 钱/公斤 → 6 000 钱/吨，
    // 与木料 600 钱/吨同一把尺子（现实里粮比木材贵约五倍，这里正好十倍）。
    assert_eq!(bread.mass_kg_per_unit, 1);
    assert_eq!(bread.base_price_per_tonne, 18_000);
    let grain = view
        .catalog
        .iter()
        .find(|row| row.code == world_sim::state::GoodId::GRAIN.code())
        .expect("grain");
    assert_eq!(grain.mass_kg_per_unit, 1);
    assert_eq!(grain.base_price_per_tonne, 6_000);
    assert_eq!(grain.nutrition_bp, 600, "one kilogram feeds a person-day");
}

#[test]
fn trophic_levels_are_summed_separately() {
    let mut state = WorldState::default();
    // 顺序刻意打乱：`ecology.species` 要保持插入序，`biomass_by_trophic` 才按 code 升序。
    for (counter, name, trophic, biomass) in [
        (1u128, "wolf", 2u8, 30i64),
        (2, "grass", 0, 1_000),
        (3, "hare", 1, 200),
        (4, "moss", 0, 500),
    ] {
        let id = entity(EntityKind::CreatureSpecies, counter);
        state.ecology.species.push(SpeciesRecord {
            id,
            name: name.to_string(),
            trophic_code: trophic,
        });
        state.ecology.biomass.insert(id, Grams::new(biomass));
    }
    state.ecology.species_count = 4;

    let ecology = ecology(&state);
    assert_eq!(ecology.species_count, 4);
    assert_eq!(ecology.total_biomass_g, 1_730, "30 + 1000 + 200 + 500");

    let roster: Vec<&str> = ecology
        .species
        .iter()
        .map(|row| row.name.as_str())
        .collect();
    assert_eq!(
        roster,
        vec!["wolf", "grass", "hare", "moss"],
        "物种名册保持状态自己的顺序，不重排"
    );
    assert_eq!(ecology.species[1].biomass_g, 1_000);
    assert_eq!(ecology.species[1].trophic_code, 0);
    assert_eq!(
        ecology.species[1].id,
        entity(EntityKind::CreatureSpecies, 2).to_base32()
    );

    let trophic: Vec<(u8, u32, i64)> = ecology
        .biomass_by_trophic
        .iter()
        .map(|row| (row.trophic_code, row.species, row.biomass_g))
        .collect();
    assert_eq!(trophic, vec![(0, 2, 1_500), (1, 1, 200), (2, 1, 30)]);
}

/// `blocked_by` 必须说清是哪道闸关着：人口优先，其次接触。
#[test]
fn next_tech_reports_which_gate_is_closed() {
    // 空世界：连 Fire 都要求 1 个人口，而这里一个活人也没有。
    let empty = civilization(&WorldState::default());
    let next = empty.next_tech.expect("空世界还没解锁任何技术");
    assert_eq!(next.tech, "fire");
    assert_eq!(next.ordinal, 0);
    assert_eq!(next.population_requirement, 1);
    assert_eq!(next.population_now, 0);
    assert!(!next.contact_ok);
    assert_eq!(next.blocked_by, "population");

    // 夹具：4 个活人，够 Fire 的 1 个，但没人聚到 10 个，也没有能接触的聚落。
    let state = two_regions();
    let view = civilization(&state);
    let next = view.next_tech.expect("夹具还没解锁任何技术");
    assert_eq!(view.population, 4, "死人不算人口");
    assert_eq!(next.population_now, 4);
    assert!(next.population_requirement <= next.population_now);
    assert!(!next.contact_ok);
    assert_eq!(next.blocked_by, "contact");

    // 把 10 个活人堆到同一个地点：接触闸打开，于是没有闸关着了。
    let mut crowded = state;
    let kaifeng = entity(EntityKind::Location, 1);
    for counter in 100..110u128 {
        let id = entity(EntityKind::Being, counter);
        crowded.society.beings.insert(
            id,
            Being {
                id,
                name: format!("C{counter}"),
                location: kaifeng,
                hunger: BasisPoints::new(0),
                energy: BasisPoints::new(10_000),
                alive: true,
            },
        );
    }
    let next = civilization(&crowded)
        .next_tech
        .expect("夹具还没解锁任何技术");
    assert_eq!(next.population_now, 14);
    assert!(next.contact_ok);
    assert_eq!(next.blocked_by, "none");
}

/// 全解锁之后没有「下一个」，而且 `discovered` 按 ordinal 升序铺满。
#[test]
fn a_fully_discovered_ladder_has_no_next_tech() {
    let mut state = WorldState::default();
    state.civilization.stage = CivilizationStage::Empire;
    state.civilization.stage_since = Tick::new(7);
    for tech in TechNode::ALL {
        state.civilization.discovered.insert(*tech);
    }

    let view = civilization(&state);
    assert_eq!(view.next_tech, None);
    assert_eq!(view.stage, "empire");
    assert_eq!(view.stage_ordinal, 4);
    assert_eq!(view.stage_since_tick, "7");
    assert_eq!(view.discovered.len(), TechNode::COUNT);
    let ordinals: Vec<u8> = view.discovered.iter().map(|row| row.ordinal).collect();
    let mut sorted = ordinals.clone();
    sorted.sort_unstable();
    assert_eq!(ordinals, sorted, "discovered 按 ordinal 升序");
    assert_eq!(view.discovered[0].tech, "fire");
    assert_eq!(view.discovered[4].tech, "steam_power");
    assert_eq!(view.discovered[TechNode::COUNT - 1].tech, "spaceflight");
}

/// 未知层是调用方的错，因此是 `INVALID_ARGUMENT` 带稳定的 `details.reason`。
#[test]
fn an_unknown_layer_is_invalid_argument_with_the_stable_reason() {
    let dir = TempDataDir::new("unknown-layer");
    let mut workspace = Workspace::new();

    let request = StateViewRequest {
        world_id: String::new(),
        layer: "geographyy".to_string(),
    };
    let error = workspace
        .state_view(dir.path(), &request, "corr-unknown")
        .expect_err("未知层必须被拒");

    assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
    let details = error.details.expect("拒绝要带上原因");
    assert_eq!(details["reason"], REASON_UNKNOWN_STATE_LAYER);
    assert_eq!(details["reason"], json!("unknown-layer"));
    assert_eq!(
        details["accepted"],
        json!([
            "geography",
            "economy",
            "ecology",
            "civilization",
            "material"
        ]),
        "拒绝里要列出五个合法层名"
    );

    // 层名先于 world_id 解析：层合法、world_id 缺失时，抱怨的必须是 world_id。
    let request = StateViewRequest {
        world_id: String::new(),
        layer: "ecology".to_string(),
    };
    let error = workspace
        .state_view(dir.path(), &request, "corr-missing-world")
        .expect_err("缺 world_id 必须被拒");
    assert_eq!(error.code.as_str(), "INVALID_ARGUMENT");
    assert!(
        error.message.contains("world_id"),
        "拒绝应当点名 world_id，实际是 {:?}",
        error.message
    );
    assert!(error.details.is_none(), "这一条不带 details 理由");
}

/// 命令层：打开磁盘上的世界，回显层名、世界 id 与 tick，第二次复用同一个会话。
#[test]
fn the_command_reads_the_open_world_and_reports_its_layer_and_tick() {
    let dir = seeded("command");
    let mut workspace = Workspace::new();
    let hex = world_id().to_hex();

    let request = StateViewRequest {
        world_id: hex.clone(),
        layer: "geography".to_string(),
    };
    let answer = workspace
        .state_view(dir.path(), &request, "corr-geography")
        .expect("已保存的世界必须读得出来");
    assert_eq!(answer.session.as_str(), "opened", "第一次读会打开世界");
    assert_eq!(answer.view.layer, "geography");
    assert_eq!(answer.view.world_id, hex);
    assert_eq!(answer.view.tick, "2500");
    let StateView::Geography(view) = &answer.view.view else {
        panic!("geography 层必须回地理视图");
    };
    assert_eq!(view.regions.len(), 2);
    assert_eq!(view.locations.len(), 3);
    assert_eq!(view.total_food_capacity_g, 2_952);

    // 同一个世界再读一次经济层：会话被复用，视图换成市场那些行。
    let request = StateViewRequest {
        world_id: hex.clone(),
        layer: "economy".to_string(),
    };
    let answer = workspace
        .state_view(dir.path(), &request, "corr-economy")
        .expect("同一个世界的第二层也必须读得出来");
    assert_eq!(answer.session.as_str(), "reused");
    assert_eq!(answer.view.layer, "economy");
    assert_eq!(answer.view.tick, "2500");
    let StateView::Economy(view) = &answer.view.view else {
        panic!("economy 层必须回经济视图");
    };
    assert_eq!(view.markets.len(), 1, "夹具里 Kaifeng 挂了牌");
    assert_eq!(view.markets[0].location_name, "Kaifeng");
    assert_eq!(view.money_supply, view.treasury);

    // 封套一旦序列化，`view` 就是五个 body 之一，而不是 `{"Geography": {...}}`。
    let wire = serde_json::to_value(&answer.view).expect("封套必须可序列化");
    assert_eq!(wire["layer"], "economy");
    assert_eq!(wire["tick"], "2500");
    assert!(
        answer.view.revision.parse::<u64>().is_ok(),
        "封套的 revision 必须是十进制字符串，实际是 {:?}",
        answer.view.revision
    );
    assert!(wire["view"].get("markets").is_some());
    assert!(wire["view"].get("regions").is_none());
}

/// 封套的 `revision` 是「世界有没有变」的版本戳（JOB-0122）：它直接抄 `meta.revision`，
/// 不另设计数器，也不改状态。前端把这一份读数记下来，之后只比较这个数字就知道要不要重拉。
#[test]
fn the_envelope_carries_the_revision_of_the_state_it_read() {
    let state = two_regions();
    let dto = state_view_dto(StateLayerKind::Geography, world_id(), &state);

    assert_eq!(dto.tick, "2500", "tick 仍是世界时钟");
    assert_eq!(dto.revision, "1", "revision 直接抄 meta.revision");
    assert_eq!(
        dto.revision,
        state.meta.revision.to_string(),
        "不许另算一份"
    );

    let wire = serde_json::to_value(&dto).expect("封套必须可序列化");
    assert_eq!(wire["revision"], "1", "wire 上是十进制字符串，不是数字");
    assert_eq!(wire["tick"], "2500");
}

/// 版本戳必须比 tick 细：同一 tick 内的第二次提交也要让它变。
///
/// 只用 `tick` 做判据会漏掉「批处理里连续写了几次、时钟还没走」的情况，前端就会一直
/// 显示旧数据；这条测试把这个差别钉住，同时钉住读模型没有副作用。
#[test]
fn a_commit_at_the_same_tick_still_moves_the_version_stamp() {
    let mut state = two_regions();
    let before = state_view_dto(StateLayerKind::Material, world_id(), &state);

    state.meta.revision = Revision::new(2);
    let after = state_view_dto(StateLayerKind::Material, world_id(), &state);

    assert_eq!(before.tick, after.tick, "同一 tick 内两次读，tick 不变");
    assert_eq!(before.revision, "1");
    assert_eq!(after.revision, "2", "同一 tick 内提交一次，版本戳必须变");
    assert_eq!(
        state.meta.revision,
        Revision::new(2),
        "读模型只读状态，不许顺手改它"
    );
}

/// 落盘用的临时数据目录；`Drop` 里清掉，免得测试之间互相看见。
struct TempDataDir {
    path: PathBuf,
}

impl TempDataDir {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = format!(
            "app-api-state-view-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&path).expect("create the temporary data dir");
        Self { path }
    }

    fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl Drop for TempDataDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// 把夹具世界（外加一个 Kaifeng 的市场）写进一份新存档，好让工作线程从目录里打开它。
fn seeded(label: &str) -> TempDataDir {
    let dir = TempDataDir::new(label);
    let mut state = two_regions();
    let kaifeng = entity(EntityKind::Location, 1);
    let mut market = Market::new(kaifeng);
    market.chartered_at = Some(Tick::new(9));
    state.economy.markets.insert(kaifeng, market);

    let paths = WorldPaths::under_data_dir(dir.path(), &world_id().to_hex());
    let sink =
        SqliteSaveSink::open(&paths.index(), &paths.snapshots()).expect("open a fresh save index");
    let registry = default_registry().expect("build the default registry");
    let mut session = WorldSession::new(state, registry, sink);
    session.save().expect("commit the seed save");
    dir
}

/// 往活日志里塞一条事件：测试只关心 kind 与 payload，其余字段给固定值。
fn push_event(state: &mut WorldState, tick: u64, kind: &str, payload: Vec<u8>) {
    let sequence = u32::try_from(state.narrative.events.len()).expect("a fixture log is short") + 1;
    let tick = Tick::new(tick);
    state.narrative.events.push(EventEnvelope::new(
        EventId::new(format!("evt_{sequence}")).expect("fixture event ids are valid"),
        world_id(),
        tick,
        EventSequence::new(sequence),
        KindId::new(kind).expect("fixture kinds are valid"),
        EventActor::System(SystemId::new(3)),
        entity(EntityKind::Location, 1),
        Payload::new(payload),
        None,
    ));
}

#[test]
fn recent_moves_are_folded_into_region_flows() {
    let mut state = two_regions();
    let kaifeng = entity(EntityKind::Location, 1);
    let linan = entity(EntityKind::Location, 2);
    let quanzhou = entity(EntityKind::Location, 3);
    let north = entity(EntityKind::Region, 1);
    let south = entity(EntityKind::Region, 2);

    // 一个 tick 里的三段走法（逐人记名）：两段在同一个区里换地方（不该出现在地图上），
    // 一段跨区，三个人一起走。
    let mut steps = Vec::new();
    for counter in 1..=3_u128 {
        steps.push(step(kaifeng, quanzhou, counter));
    }
    steps.push(step(linan, kaifeng, 4));
    steps.push(step(kaifeng, linan, 5));
    push_event(
        &mut state,
        2_499,
        EVENT_KIND_MOVES,
        movement_payload(&steps),
    );
    push_event(
        &mut state,
        2_495,
        EVENT_KIND_MIGRATION,
        migration_payload(north, south, 2, 200),
    );

    let flows = geography(&state).flows;
    assert_eq!(
        flows.len(),
        1,
        "同区移动不进地图，只剩一条跨区流：{flows:?}"
    );
    assert_eq!(flows[0].from_region, north.to_base32());
    assert_eq!(flows[0].to_region, south.to_base32());
    assert_eq!(flows[0].count, 5, "3 个走路的加 2 个迁徙的");
}

#[test]
fn movement_outside_the_window_is_not_a_flow() {
    let mut state = two_regions();
    let kaifeng = entity(EntityKind::Location, 1);
    let quanzhou = entity(EntityKind::Location, 3);
    let moves = movement_payload(&[step(kaifeng, quanzhou, 1)]);

    let too_old = 2_500 - FLOW_WINDOW_TICKS - 1;
    push_event(&mut state, too_old, EVENT_KIND_MOVES, moves.clone());
    assert!(
        geography(&state).flows.is_empty(),
        "窗口之外的一次移动不该画成箭头"
    );

    let just_inside = 2_500 - FLOW_WINDOW_TICKS;
    push_event(&mut state, just_inside, EVENT_KIND_MOVES, moves);
    assert_eq!(geography(&state).flows.len(), 1, "窗口边界上是算数的");
}

#[test]
fn a_move_with_an_unknown_endpoint_is_dropped() {
    let mut state = two_regions();
    let kaifeng = entity(EntityKind::Location, 1);
    let nowhere = entity(EntityKind::Location, 99);
    push_event(
        &mut state,
        2_499,
        EVENT_KIND_MOVES,
        movement_payload(&[step(kaifeng, nowhere, 1)]),
    );
    assert!(
        geography(&state).flows.is_empty(),
        "地点查不到 region 时宁可少画，也不猜它在哪"
    );
}

#[test]
fn every_step_names_the_being_so_a_path_can_be_rebuilt() {
    let mut state = two_regions();
    let kaifeng = entity(EntityKind::Location, 1);
    let quanzhou = entity(EntityKind::Location, 3);
    let walker = entity(EntityKind::Being, 7);
    push_event(
        &mut state,
        2_499,
        EVENT_KIND_MOVES,
        movement_payload(&[step(kaifeng, quanzhou, 7)]),
    );
    let steps = state
        .narrative
        .events
        .iter()
        .find(|event| event.kind().as_str() == EVENT_KIND_MOVES)
        .and_then(|event| read_movement_payload(event.payload()))
        .expect("the movement payload is ours");
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].being, walker, "事件里留着是谁走的");
    assert_eq!(steps[0].from, kaifeng);
    assert_eq!(steps[0].to, quanzhou);
}

/// 一个装了点东西的物质世界：五块地（其中一块挂在不存在的点上）、两栋建筑（一栋在工地）、
/// 两块田（两种作物）、两群羊、一条矿脉、两辆板车。
fn material_world() -> WorldState {
    let mut state = two_regions();
    let kaifeng = entity(EntityKind::Location, 1);
    let linan = entity(EntityKind::Location, 2);
    let quanzhou = entity(EntityKind::Location, 3);
    let nowhere = entity(EntityKind::Location, 99);

    let urban = entity(EntityKind::Parcel, 1);
    let arable = entity(EntityKind::Parcel, 2);
    let pasture = entity(EntityKind::Parcel, 3);
    let mine = entity(EntityKind::Parcel, 4);
    let orphan = entity(EntityKind::Parcel, 5);
    for (id, at, kind, area) in [
        (urban, kaifeng, ParcelKind::URBAN, 2_000),
        (arable, kaifeng, ParcelKind::ARABLE, 3_000),
        (pasture, linan, ParcelKind::PASTURE, 2_000),
        (mine, quanzhou, ParcelKind::MINE, 2_000),
        (orphan, nowhere, ParcelKind::WOODLAND, 1_000),
    ] {
        state.material.parcels.insert(
            id,
            Parcel {
                id,
                location: at,
                kind,
                area_bp: BasisPoints::new(area),
                holder: None,
                rent_bp: BasisPoints::ZERO,
                improved_bp: BasisPoints::ZERO,
                arrears_days: 0,
            },
        );
    }

    let hut = entity(EntityKind::Structure, 1);
    let granary = entity(EntityKind::Structure, 2);
    for (id, work, progress, built_at) in [
        (hut, 0u16, 10_000, Some(Tick::new(10))),
        (granary, 2, 5_000, None),
    ] {
        state.material.structures.insert(
            id,
            Structure {
                id,
                location: kaifeng,
                parcel: urban,
                work,
                owner: None,
                condition_bp: BasisPoints::new(10_000),
                progress_bp: BasisPoints::new(progress),
                built_at,
                stores: BTreeMap::new(),
            },
        );
    }

    for (counter, crop, area, growth, harvests) in
        [(1u128, 0u16, 3_000, 5_000, 2u32), (2, 1, 1_000, 10_000, 0)]
    {
        let id = entity(EntityKind::Field, counter);
        state.material.fields.insert(
            id,
            Field {
                id,
                location: kaifeng,
                parcel: arable,
                crop,
                area_bp: BasisPoints::new(area),
                growth_bp: BasisPoints::new(growth),
                harvests,
            },
        );
    }

    for (counter, head, condition) in [(1u128, 4u32, 8_000), (2, 2, 9_000)] {
        let id = entity(EntityKind::Herd, counter);
        state.material.herds.insert(
            id,
            Herd {
                id,
                location: linan,
                parcel: pasture,
                breed: 1,
                head_count: head,
                condition_bp: BasisPoints::new(condition),
                fed_bp: BasisPoints::new(0),
                age_ticks: 0,
            },
        );
    }

    let vein = entity(EntityKind::Deposit, 1);
    state.material.deposits.insert(
        vein,
        Deposit {
            id: vein,
            location: quanzhou,
            parcel: mine,
            good: GoodId::ORE,
            reserve_g: Grams::new(4_000),
            mined_g: Grams::new(500),
        },
    );

    for (counter, cargo, condition) in [(1u128, 50i64, 10_000), (2, 0, 5_000)] {
        let id = entity(EntityKind::Vehicle, counter);
        let mut loaded = BTreeMap::new();
        if cargo > 0 {
            loaded.insert(GoodId::GRAIN, Grams::new(cargo));
        }
        state.material.vehicles.insert(
            id,
            Vehicle {
                id,
                structure: hut,
                location: quanzhou,
                work: 6,
                cargo: loaded,
                condition_bp: BasisPoints::new(condition),
                // 这几辆车是停在原地的盘点对象：world-sim 给 Vehicle 加了在途行程
                // 字段后，旧夹具必须显式写 None，才与「车就在 quanzhou」的设定一致。
                in_transit: None,
            },
        );
    }
    state
}

#[test]
fn material_rows_count_what_stands_on_each_location() {
    let state = material_world();
    let view = material(&state);

    // 总量把孤儿的哪块地也算进去：它确实在状态里，只是找不到地点。
    assert_eq!(view.total_parcel_count, 5);
    assert_eq!(view.total_parcel_area_bp, 10_000);
    assert_eq!(view.total_structure_count, 2);
    assert_eq!(view.total_built_structure_count, 1);
    assert_eq!(view.total_field_count, 2);
    assert_eq!(view.total_field_area_bp, 4_000);
    assert_eq!(view.total_herd_count, 2);
    assert_eq!(view.total_head_count, 6);
    assert_eq!(view.total_deposit_count, 1);
    assert_eq!(view.total_deposit_remaining_g, 3_500);
    assert_eq!(view.total_deposit_mined_g, 500);
    assert_eq!(view.total_vehicle_count, 2);
    assert_eq!(view.total_vehicle_load_g, 50);

    // 明细表：地块按用途、建筑按作品、田按作物、畜按品种、矿按货、车按作品。
    let parcels: Vec<(String, u32, i64)> = view
        .parcels
        .iter()
        .map(|row| (row.kind.clone(), row.parcel_count, row.area_bp))
        .collect();
    assert_eq!(
        parcels,
        vec![
            ("urban".to_string(), 1, 2_000),
            ("arable".to_string(), 1, 3_000),
            ("pasture".to_string(), 1, 2_000),
            ("woodland".to_string(), 1, 1_000),
            ("mine".to_string(), 1, 2_000),
        ]
    );

    let wheat = view
        .fields
        .iter()
        .find(|row| row.crop == 0)
        .expect("小麦那一行必须存在");
    assert_eq!(wheat.code, "wheat");
    assert_eq!(wheat.field_count, 1);
    assert_eq!(wheat.average_growth_bp, 5_000);
    assert_eq!(wheat.harvests_total, 2);

    let sheep = view
        .herds
        .iter()
        .find(|row| row.breed == 1)
        .expect("羊那一行必须存在");
    assert_eq!(sheep.head_count, 6);
    assert_eq!(sheep.average_condition_bp, 8_500);

    let carts = view
        .vehicles
        .iter()
        .find(|row| row.work == 6)
        .expect("板车那一行必须存在");
    assert_eq!(carts.vehicle_count, 2);
    assert_eq!(carts.load_g, 50);
    assert_eq!(carts.average_condition_bp, 7_500);

    // 地点行只对真实存在的地点出行；孤儿地块不在任何一行里，但仍在总量里。
    assert_eq!(view.locations.len(), 3);
    let at_kaifeng = view
        .locations
        .iter()
        .find(|row| row.location_name == "Kaifeng")
        .expect("Kaifeng 必须有一行");
    assert_eq!(at_kaifeng.parcel_count, 2);
    assert_eq!(at_kaifeng.structure_count, 2);
    assert_eq!(at_kaifeng.built_structure_count, 1);
    assert_eq!(at_kaifeng.field_count, 2);

    // 地点行自带的分组只算这一地点：开封有两座建筑（窝棚已落成、粮仓在建）与两块田
    // （小麦、亚麻），没有畜群；临安只有一群羊，建筑与田块都是空的。行序按 code 升序。
    let works: Vec<(u16, u32, u32)> = at_kaifeng
        .structure_groups
        .iter()
        .map(|row| (row.work, row.structure_count, row.built_count))
        .collect();
    assert_eq!(works, vec![(0, 1, 1), (2, 1, 0)]);
    let crops: Vec<(u16, u32, i64)> = at_kaifeng
        .field_groups
        .iter()
        .map(|row| (row.crop, row.field_count, row.area_bp))
        .collect();
    assert_eq!(crops, vec![(0, 1, 3_000), (1, 1, 1_000)]);
    assert!(
        at_kaifeng.herd_groups.is_empty(),
        "开封没有畜群，地点分组不该借用临安的羊"
    );

    let at_linan = view
        .locations
        .iter()
        .find(|row| row.location_name == "Lin'an")
        .expect("Lin'an 必须有一行");
    assert_eq!(at_linan.head_count, 6);
    let breeds: Vec<(u16, u32, u32)> = at_linan
        .herd_groups
        .iter()
        .map(|row| (row.breed, row.herd_count, row.head_count))
        .collect();
    assert_eq!(breeds, vec![(1, 2, 6)]);
    assert!(
        at_linan.structure_groups.is_empty() && at_linan.field_groups.is_empty(),
        "临安只有牧地，建筑与田块分组都该是空的"
    );

    // 泉州只有矿脉与板车：三份地点分组都空，但也确实是「这一地点没有」，不是没统计。
    let at_quanzhou = view
        .locations
        .iter()
        .find(|row| row.location_name == "Quanzhou")
        .expect("Quanzhou 必须有一行");
    assert!(at_quanzhou.structure_groups.is_empty());
    assert!(at_quanzhou.field_groups.is_empty());
    assert!(at_quanzhou.herd_groups.is_empty());
    assert_eq!(at_quanzhou.deposit_count, 1);
    assert_eq!(at_quanzhou.vehicle_count, 2);

    // 顶层那三份仍是全世界全量，与地点行里的分组是两种范围。
    assert_eq!(view.structures.len(), 2);
    assert_eq!(view.fields.len(), 2);
    assert_eq!(view.herds.len(), 1);

    // 区域行把两个地点的计数合在一起。
    let north = view
        .regions
        .iter()
        .find(|row| row.region_name == "Northern Reach")
        .expect("北区必须有一行");
    assert_eq!(north.location_count, 2);
    assert_eq!(north.parcel_count, 3);
    assert_eq!(north.herd_count, 2);
    assert_eq!(north.head_count, 6);
    let south = view
        .regions
        .iter()
        .find(|row| row.region_name == "Southern Shore")
        .expect("南区必须有一行");
    assert_eq!(south.deposit_remaining_g, 3_500);
    assert_eq!(south.vehicle_load_g, 50);
}

#[test]
fn every_piece_of_material_is_listed_under_its_location_in_a_fixed_order() {
    // 多造一件「地点已经不在」的建筑：它应当只出现在全世界口径的表里，
    // 不该被硬塞进任何地点行的分组。
    let mut state = material_world();
    let stray = entity(EntityKind::Structure, 9);
    state.material.structures.insert(
        stray,
        Structure {
            id: stray,
            location: entity(EntityKind::Location, 98),
            parcel: entity(EntityKind::Parcel, 5),
            work: 5,
            owner: None,
            condition_bp: BasisPoints::new(10_000),
            progress_bp: BasisPoints::new(10_000),
            built_at: Some(Tick::new(3)),
            stores: BTreeMap::new(),
        },
    );
    let view = material(&state);

    // 每件器物只挂在它自己的地点下：行上的 entities 长度必须等于六个计数之和。
    for row in &view.locations {
        let expected = row.parcel_count
            + row.structure_count
            + row.field_count
            + row.herd_count
            + row.deposit_count
            + row.vehicle_count;
        assert_eq!(
            row.entities.len() as u32,
            expected,
            "地点 {} 的逐件明细必须与它的计数对得上",
            row.location_name
        );
    }

    let at_kaifeng = view
        .locations
        .iter()
        .find(|row| row.location_name == "Kaifeng")
        .expect("Kaifeng 必须有一行");

    // 顺序固定：地块 → 建筑 → 田块；同种之内按 id 升序。
    let kinds: Vec<&str> = at_kaifeng
        .entities
        .iter()
        .map(|row| row.entity_kind.as_str())
        .collect();
    assert_eq!(
        kinds,
        vec![
            "parcel",
            "parcel",
            "structure",
            "structure",
            "field",
            "field"
        ]
    );
    let names: Vec<&str> = at_kaifeng
        .entities
        .iter()
        .map(|row| row.entity_kind_name.as_str())
        .collect();
    assert_eq!(names, vec!["地块", "地块", "建筑", "建筑", "田块", "田块"]);

    // 每件器物还带着自己的分组码，界面据此把分组行拆成组内个体。
    // 地块是用途码（宅地 0、耕地 1），建筑是作品 id（窝棚 0、粮仓 2），
    // 田块是作物 id（小麦 0、亚麻 1）——顺序与上面 kinds 一致。
    let groups: Vec<u16> = at_kaifeng
        .entities
        .iter()
        .map(|row| row.group_code)
        .collect();
    assert_eq!(
        groups,
        vec![0, 1, 0, 2, 0, 1],
        "开封六件器物的分组码必须与它们的种类、作品、作物对得上"
    );

    // 分组行的键与实体的分组码是同一组数：展开时按等于过滤才取得到人。
    let works: Vec<u16> = at_kaifeng
        .structure_groups
        .iter()
        .map(|row| row.work)
        .collect();
    for piece in at_kaifeng
        .entities
        .iter()
        .filter(|row| row.entity_kind == "structure")
    {
        assert!(
            works.contains(&piece.group_code),
            "建筑 {} 的分组码 {} 不在分组行 {:?} 里，展开会是空的",
            piece.label,
            piece.group_code,
            works
        );
    }
    let crops: Vec<u16> = at_kaifeng.field_groups.iter().map(|row| row.crop).collect();
    for piece in at_kaifeng
        .entities
        .iter()
        .filter(|row| row.entity_kind == "field")
    {
        assert!(
            crops.contains(&piece.group_code),
            "田块 {} 的分组码 {} 不在分组行 {:?} 里，展开会是空的",
            piece.label,
            piece.group_code,
            crops
        );
    }

    // 第一件是 urban 那块地：id 能直接拿去查履历。
    assert_eq!(
        at_kaifeng.entities[0].entity_id,
        entity(EntityKind::Parcel, 1).to_base32()
    );
    assert_eq!(at_kaifeng.entities[0].label, "urban");

    // 已落成的说「已落成」，还在工地的报进度；两者都不编造没发生的事。
    let hut = at_kaifeng
        .entities
        .iter()
        .find(|row| row.entity_id == entity(EntityKind::Structure, 1).to_base32())
        .expect("窝棚必须列在 Kaifeng 下");
    assert!(
        hut.note.contains("已落成"),
        "落成的建筑要点明：{}",
        hut.note
    );
    let granary = at_kaifeng
        .entities
        .iter()
        .find(|row| row.entity_id == entity(EntityKind::Structure, 2).to_base32())
        .expect("粮仓必须列在 Kaifeng 下");
    assert!(
        granary.note.contains("施工中 50.0%"),
        "半成的工地要报进度：{}",
        granary.note
    );
    assert!(!granary.label.is_empty(), "作品名不能是空的");

    // 孤儿地块不在任何地点下，但不许从总量里消失（它确实在状态里）。
    let orphan = entity(EntityKind::Parcel, 5).to_base32();
    assert!(
        view.locations
            .iter()
            .flat_map(|row| row.entities.iter())
            .all(|row| row.entity_id != orphan),
        "找不到地点的地块不该被硬塞进某个地点"
    );
    assert_eq!(view.total_parcel_count, 5);

    // 孤儿建筑同理：顶层全量表里数得到它，任何地点行的分组里都找不到它。
    assert!(
        view.structures.iter().any(|row| row.work == 5),
        "孤儿建筑仍要出现在全世界的建筑表里"
    );
    assert!(
        view.locations
            .iter()
            .flat_map(|row| row.structure_groups.iter())
            .all(|row| row.work != 5),
        "找不到地点的建筑不该被塞进某个地点的分组"
    );

    // 孤儿地块的实体行随它一起不出现在地点行里，但它的分组（林地 = 用途码 3）
    // 在全世界的地块表里仍然数得到——分组码没有因为「没有地点」而被丢掉。
    assert!(
        view.parcels
            .iter()
            .any(|row| row.kind_code == ParcelKind::WOODLAND.code()),
        "孤儿林地的用途行必须还在顶层地块表里"
    );

    // 分组码不是地点分组表独有的：矿脉与载具没有地点级分组行，同样带着正确的码。
    let at_quanzhou = view
        .locations
        .iter()
        .find(|row| row.location_name == "Quanzhou")
        .expect("Quanzhou 必须有一行");
    let ore = at_quanzhou
        .entities
        .iter()
        .find(|row| row.entity_kind == "deposit")
        .expect("矿脉必须列在 Quanzhou 下");
    assert_eq!(
        ore.group_code,
        GoodId::ORE.code(),
        "矿脉的分组码是货号，展开时才对得上矿种那一行"
    );
    for vehicle in at_quanzhou
        .entities
        .iter()
        .filter(|row| row.entity_kind == "vehicle")
    {
        assert_eq!(vehicle.group_code, 6, "板车的分组码是作品 id，两辆都该是 6");
    }

    // 畜群在临安：两群羊的品种码都是 1，且与分组行上的 breed 相同。
    let at_linan = view
        .locations
        .iter()
        .find(|row| row.location_name == "Lin'an")
        .expect("Lin'an 必须有一行");
    let breeds: Vec<u16> = at_linan.herd_groups.iter().map(|row| row.breed).collect();
    for herd in at_linan
        .entities
        .iter()
        .filter(|row| row.entity_kind == "herd")
    {
        assert_eq!(herd.group_code, 1, "羊群的品种码是 1");
        assert!(
            breeds.contains(&herd.group_code),
            "畜群的分组码 {} 不在分组行 {:?} 里",
            herd.group_code,
            breeds
        );
    }
}

/// 每一件器物的分组码都要与状态里的真值一致，而不是各写一套编号。
///
/// 这里不复制一份实现，而是从 `WorldState` 直接取期望值：地块对 ParcelKind 的
/// 持久 code，建筑与载具对作品 id，田块对作物 id，畜群对品种 id，矿脉对货号。
/// 界面按「等于分组行上的键」过滤个体，所以任何一处错位都会让展开出来是空的。
#[test]
fn every_entity_row_carries_the_group_code_of_its_own_group() {
    let state = material_world();
    let view = material(&state);

    let mut expected: BTreeMap<String, u16> = BTreeMap::new();
    for parcel in state.material.parcels.values() {
        expected.insert(parcel.id.to_base32(), u16::from(parcel.kind.code()));
    }
    for structure in state.material.structures.values() {
        expected.insert(structure.id.to_base32(), structure.work);
    }
    for field in state.material.fields.values() {
        expected.insert(field.id.to_base32(), field.crop);
    }
    for herd in state.material.herds.values() {
        expected.insert(herd.id.to_base32(), herd.breed);
    }
    for deposit in state.material.deposits.values() {
        expected.insert(deposit.id.to_base32(), deposit.good.code());
    }
    for vehicle in state.material.vehicles.values() {
        expected.insert(vehicle.id.to_base32(), vehicle.work);
    }

    let mut checked = 0usize;
    for row in &view.locations {
        for piece in &row.entities {
            let want = expected
                .get(&piece.entity_id)
                .unwrap_or_else(|| panic!("地点行里出现了状态中不存在的实体 {}", piece.entity_id));
            assert_eq!(
                piece.group_code, *want,
                "地点 {} 的{}（{}）分组码对不上",
                row.location_name, piece.entity_kind_name, piece.label
            );
            checked += 1;
        }
    }
    assert!(checked > 0, "夹具里必须有器物，否则这条断言什么也没测到");
}

#[test]
fn a_code_the_catalog_does_not_know_is_named_instead_of_panicking() {
    let mut state = material_world();
    let unknown_field = entity(EntityKind::Field, 99);
    state.material.fields.insert(
        unknown_field,
        Field {
            id: unknown_field,
            location: entity(EntityKind::Location, 1),
            parcel: entity(EntityKind::Parcel, 2),
            crop: 999,
            area_bp: BasisPoints::new(100),
            growth_bp: BasisPoints::ZERO,
            harvests: 0,
        },
    );

    let view = material(&state);
    let row = view
        .fields
        .iter()
        .find(|row| row.crop == 999)
        .expect("未知作物也要有一行");
    assert_eq!(row.code, "unknown-999");
    assert!(row.name_zh.is_empty());
}

#[test]
fn a_material_row_refuses_fields_it_does_not_know() {
    let row = json!({
        "kind_code": 1,
        "kind": "arable",
        "parcel_count": 3,
        "area_bp": 6_000
    });
    let parsed: ParcelKindRow = serde_json::from_value(row).expect("四个字段必须能解析");
    assert_eq!(parsed.parcel_count, 3);

    let extra = json!({
        "kind_code": 1,
        "kind": "arable",
        "parcel_count": 3,
        "area_bp": 6_000,
        "mystery": true
    });
    assert!(
        serde_json::from_value::<ParcelKindRow>(extra).is_err(),
        "多出一个字段必须被拒绝"
    );

    // 逐件明细（JOB-0109）同样只认它自己的字段；分组码（JOB-0119）是其中之一。
    let piece = json!({
        "entity_id": "PARCELAAAAAAAAAAAAAAAAAAAAA",
        "entity_kind": "parcel",
        "entity_kind_name": "地块",
        "label": "urban",
        "note": "已改良 0.0% · 欠租 0 天",
        "group_code": 0
    });
    let parsed: MaterialEntityRow = serde_json::from_value(piece).expect("六个字段必须能解析");
    assert_eq!(parsed.entity_kind_name, "地块");
    assert_eq!(parsed.group_code, 0, "分组码要原样读出来");

    // 少了分组码就必须报错：GUI 拿它决定「展开这一组看得见谁」，缺了会静默展开成空。
    let without_group = json!({
        "entity_id": "PARCELAAAAAAAAAAAAAAAAAAAAA",
        "entity_kind": "parcel",
        "entity_kind_name": "地块",
        "label": "urban",
        "note": "已改良 0.0% · 欠租 0 天"
    });
    assert!(
        serde_json::from_value::<MaterialEntityRow>(without_group).is_err(),
        "逐件明细缺分组码必须被拒绝"
    );

    let mut with_extra = json!({
        "entity_id": "PARCELAAAAAAAAAAAAAAAAAAAAA",
        "entity_kind": "parcel",
        "entity_kind_name": "地块",
        "label": "urban",
        "note": "已改良 0.0% · 欠租 0 天",
        "group_code": 0
    });
    with_extra["history"] = json!(["编出来的历史"]);
    assert!(
        serde_json::from_value::<MaterialEntityRow>(with_extra).is_err(),
        "逐件明细里塞一份假履历必须被拒绝"
    );

    // 地点行新增了本地点分组（structure_groups / field_groups / herd_groups），
    // 它同样 deny_unknown_fields：拿一条真行序列化、再塞一个多余字段，必须被拒绝。
    let rows = material(&material_world());
    let mut location = serde_json::to_value(&rows.locations[0]).expect("地点行必须能序列化");
    assert!(
        location.get("structure_groups").is_some(),
        "地点行必须带上本地点建筑分组"
    );
    location["mystery"] = json!(1);
    assert!(
        serde_json::from_value::<LocationMaterialRow>(location).is_err(),
        "地点行里塞一个不认识的字段必须被拒绝"
    );
}
