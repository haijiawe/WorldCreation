//! 星图模块的单元测试（JOB-0006 §4.3）。
//!
//! 它们放在 `mod.rs` 旁边而不是里面，因为其中几个钉住了
//! 私有辅助函数 —— 规范小数解析、`Fixed` 原始值转换以及
//! 游标语法 —— 而 `tests/` 里的集成测试够不到这些。把它们
//! 留在 crate 内但单独成文件，也让 `mod.rs` 只放出货代码。而
//! 契约层面的行为（分页、payload 预算、针对一个真实
//! 生成的 universe 的线上形状）由 `crates/app-api/tests/universe_map.rs` 覆盖。

use super::*;

fn request(seed: &str) -> UniverseMapRequest {
    UniverseMapRequest {
        universe_seed: seed.to_string(),
        cursor: None,
        limit: None,
    }
}

#[test]
fn seed_accepts_canonical_decimals_and_refuses_every_other_shape() {
    for accepted in ["1", "42", "18446744073709551615"] {
        assert_eq!(
            parse_universe_seed(accepted, "t")
                .map(UniverseSeed::get)
                .ok(),
            accepted.parse::<u64>().ok(),
            "{accepted} should be accepted"
        );
    }

    for refused in [
        "", "0", "00", " 1", "1 ", "+1", "-1", "01", "1e3", "abc", "0x1",
    ] {
        let error = parse_universe_seed(refused, "t").expect_err(refused);
        assert_eq!(error.code, ErrorCode::InvalidArgument, "{refused}");
        assert_eq!(error.correlation_id, "t");
        assert!(error.details.is_some(), "{refused} should carry details");
    }

    // 比 u64::MAX 大一的值超出了线上类型，绝不能回绕。
    assert!(parse_universe_seed("18446744073709551616", "t").is_err());
}

#[test]
fn seed_zero_names_the_minimum_in_its_own_message() {
    let error = parse_universe_seed("0", "t").expect_err("zero has no universe");
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert!(
        error.message.contains("at least 1"),
        "unexpected message: {}",
        error.message
    );
    let details = error.details.expect("details");
    assert_eq!(details["field"], "universe_seed");
    assert_eq!(details["minimum"], 1);
}

#[test]
fn limit_defaults_to_sixteen_and_bounds_are_inclusive() {
    assert_eq!(effective_limit(None, "t").expect("default"), DEFAULT_LIMIT);
    assert_eq!(effective_limit(Some(1), "t").expect("min"), 1);
    assert_eq!(
        effective_limit(Some(MAX_LIMIT), "t").expect("max"),
        MAX_LIMIT
    );

    let zero = effective_limit(Some(0), "t").expect_err("zero is refused");
    assert_eq!(zero.code, ErrorCode::InvalidArgument);
    assert_eq!(zero.details.expect("details")["minimum"], 1);

    let too_big = effective_limit(Some(MAX_LIMIT + 1), "t").expect_err("too big");
    assert_eq!(too_big.code, ErrorCode::InvalidArgument);
    assert_eq!(too_big.details.expect("details")["maximum"], MAX_LIMIT);
}

#[test]
fn cursor_grammar_refuses_everything_it_did_not_mint() {
    assert_eq!(parse_cursor_index("s1", "t").ok(), Some(1));
    assert_eq!(parse_cursor_index("s63", "t").ok(), Some(63));

    for refused in [
        "", "s", "1", "S1", "s01", "s+1", "s-1", "s 1", "s1 ", "s1.0",
    ] {
        let error = parse_cursor_index(refused, "t").expect_err(refused);
        assert_eq!(error.code, ErrorCode::InvalidArgument, "{refused}");
        assert_eq!(error.details.as_ref().expect("details")["field"], "cursor");
    }
}

#[test]
fn cursor_range_refuses_the_first_page_and_anything_past_the_last_system() {
    // 十个系统：上一页只可能停在 1..=9。
    assert_eq!(check_cursor_range(1, 10, "s1", "t").ok(), Some(1));
    assert_eq!(check_cursor_range(9, 10, "s9", "t").ok(), Some(9));

    for refused in [0u32, 10, 99] {
        let text = format!("s{refused}");
        let error = check_cursor_range(refused, 10, &text, "t").expect_err(&text);
        assert_eq!(error.code, ErrorCode::InvalidArgument, "{text}");
    }

    // 只有单个系统的 universe 根本没有任何续读点。
    assert!(check_cursor_range(1, 1, "s1", "t").is_err());
}

#[test]
fn cursor_round_trips_through_its_own_encoding() {
    for index in [1u32, 7, 63] {
        let encoded = encode_cursor(index);
        assert_eq!(encoded, format!("s{index}"));
        assert_eq!(parse_cursor_index(&encoded, "t").ok(), Some(index));
    }
}

#[test]
fn brief_shortens_long_text_on_a_char_boundary() {
    assert_eq!(brief("short"), "short");
    let long = "ü".repeat(100);
    let shortened = brief(&long);
    assert!(shortened.ends_with("..."));
    assert!(
        shortened.len() <= 67,
        "unexpected length {}",
        shortened.len()
    );
    assert!(shortened.is_char_boundary(shortened.len() - 3));
}

#[test]
fn a_generated_page_keeps_systems_and_planets_in_order() {
    let page = universe_map(&request("7")).expect("page");
    assert_eq!(page.universe_seed, "7");
    assert!(!page.systems.is_empty());

    for (position, system) in page.systems.iter().enumerate() {
        assert_eq!(system.system_index as usize, position);
        let mut previous_orbit = None;
        for planet in &system.planets {
            if let Some(previous) = previous_orbit {
                assert!(
                    planet.orbit_index > previous,
                    "orbits must ascend within a system"
                );
            }
            previous_orbit = Some(planet.orbit_index);
        }
    }

    assert_eq!(page.truncated_planets, 0);
    assert_eq!(total_planets(&page), page.totals.planets);
    assert_eq!(page.totals.full, 1, "exactly one focused world");
}

fn total_planets(page: &UniverseMapPage) -> u32 {
    page.systems
        .iter()
        .map(|system| saturating_u32(system.planets.len()))
        .sum()
}
