//! 玄幻层测试的共享断言。
//!
//! 只放两件东西：错误码「目录」的自检、以及「每个错误码都被真实触发过」的检查。
//! 规范编码这类东西各测试文件自己写（见 `tests/yijing_contract.rs` 的理由：
//! 用 `Debug`/`serde` 的输出做幂等断言，序列化器的排版一变就会测成假绿）。

#![allow(dead_code)]

use fate_engine::mystic::MysticCode;

/// 校验一个封闭错误码集合的目录本身是干净的：无重复变体、拼写唯一、带模块前缀。
pub fn assert_code_inventory<C>(module: &str, all: &[C])
where
    C: MysticCode + Ord,
{
    let mut sorted = all.to_vec();
    sorted.sort();
    let before = sorted.len();
    sorted.dedup();
    assert_eq!(
        before,
        sorted.len(),
        "{module}: ALL 里有重复变体——封闭集合不能有别名"
    );

    let mut spellings: Vec<&'static str> = all.iter().map(|code| code.as_str()).collect();
    let total = spellings.len();
    spellings.sort_unstable();
    spellings.dedup();
    assert_eq!(
        total,
        spellings.len(),
        "{module}: as_str() 拼写有重复——报告与审计过滤会分不开"
    );

    for code in all {
        let spelling = code.as_str();
        assert!(!spelling.is_empty(), "{module}: 空拼写");
        assert!(
            spelling.starts_with(module),
            "{module}: 拼写 {spelling} 缺模块前缀 {module}"
        );
        assert!(
            spelling
                .chars()
                .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_'),
            "{module}: 拼写 {spelling} 不是 snake_case ASCII"
        );
    }
}

/// 断言 `seen`（测试里真实触发到的码）覆盖了 `all`（`ALL` 常量）里的每一条。
///
/// 这是 AGENTS.md「每条错误码都要有测试证明可达」的机械版本：
/// 少了哪一条、报错信息里就直接列出它的拼写，不需要人肉对表。
pub fn assert_all_codes_reachable<C>(module: &str, seen: &[C], all: &[C])
where
    C: MysticCode + Ord,
{
    assert_code_inventory(module, all);

    let mut seen_sorted = seen.to_vec();
    seen_sorted.sort();
    seen_sorted.dedup();

    let missing: Vec<&'static str> = all
        .iter()
        .filter(|code| !seen_sorted.contains(code))
        .map(|code| code.as_str())
        .collect();
    assert!(
        missing.is_empty(),
        "{module}: 下列错误码没有任何测试触达，等于未验证：{missing:?}"
    );

    for code in &seen_sorted {
        assert!(
            all.contains(code),
            "{module}: 触发了一个不在 ALL 里的码 {}",
            code.as_str()
        );
    }
}
