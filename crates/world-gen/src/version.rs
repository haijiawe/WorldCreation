//! 生成器版本闸门（`docs/05-domain-runtime-contracts.md` §2.2）。
//!
//! 版本 *newtype* 本身位于 [`world_domain`]——工作区里 [`GeneratorVersion`] 恰好只有
//! 一处定义，因此快照版本永远不会
//! 被传到本该放生成器版本的位置。上游缺少的是
//! 本构建所实现版本的常量，所以它被钉在这里。
//!
//! # 规则：只拒绝，绝不重算
//!
//! 相同种子与相同配方在*不同的*生成器版本下会产生
//! 不同的世界；这正是它成为新版本的原因。为已存储的世界重跑生成器
//! 因此会静默替换它。唯一被接受的行为是
//! [`require_current`]，它以 [`GenError::GeneratorVersionMismatch`]
//! 拒绝版本不匹配。这个 crate 里刻意不提供
//! “照样重算”的入口。
//!
//! 旧实现把同一条规则记作一个抛出的错误
//! (`VirtualWorldEngine.ts:241-248`: "禁止静默重算，请走显式迁移").

use crate::error::GenError;

pub use world_domain::GeneratorVersion;

/// 本构建实现的世界生成器版本。
///
/// 变更史（升版本都是对世界内容的语义变更，必须配一条显式迁移说明）：
///
/// * `1` — 初版。
/// * `2` — JOB-0064：每个气候带带上世界格点坐标。
/// * `3` — R2：种子链分层（七层各用自己的层种子开流）+ `WorldOutput` 末尾追加
///   `provenance` 溯源段。
/// * `4` — R7b：`WorldOutput` 末尾再追加 `catalog`（S0–S2 宇宙背景 / 大尺度结构 /
///   星系目录），`PROVENANCE_SCHEMA` 1→2（多三条数据集出处）。七层的产物一位没变
///   （金样的 biosphere / civilization / narrative / feedback 四类计数器不动），
///   变的是世界多装了一段目录。`SchemaVersion` 不变——目录不进 `WorldState`。
pub const CURRENT: GeneratorVersion = GeneratorVersion::new(4);

/// [`CURRENT`] 的别名，在 crate 根部给出一个无歧义的名称。
pub const CURRENT_GENERATOR_VERSION: GeneratorVersion = CURRENT;

/// `version` 是否为本构建所实现的版本。
///
/// 今天只支持恰好一个版本：没有迁移代码，因此
/// 更旧*和*更新的版本都会被拒绝，而不是去猜。
#[must_use]
pub const fn is_current(version: GeneratorVersion) -> bool {
    version.get() == CURRENT.get()
}

/// 拒绝除 [`CURRENT`] 以外的任何版本。
///
/// # Errors
///
/// 当 `found` 不是 [`CURRENT`] 时返回 [`GenError::GeneratorVersionMismatch`]。
/// 错误会写明找到的版本与本构建所实现的版本，因为
/// 调用方两者都需要，才能在“升级构建”与“迁移快照”之间取舍。
/// snapshot".
pub fn require_current(found: GeneratorVersion) -> Result<GeneratorVersion, GenError> {
    if is_current(found) {
        Ok(CURRENT)
    } else {
        Err(GenError::GeneratorVersionMismatch {
            found,
            expected: CURRENT,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_is_reported_as_such_and_is_current() {
        // 数字本身不是契约；成为本构建
        // 所实现的版本才是。把字面量钉在这里，只会要在
        // 每次将来升版本时都改一遍。
        assert!(CURRENT.get() >= 1, "versions are one-based");
        assert_eq!(CURRENT_GENERATOR_VERSION, CURRENT);
        assert!(is_current(CURRENT));
    }

    #[test]
    fn older_and_newer_versions_are_refused() {
        let older = CURRENT.get().saturating_sub(1);
        let newer = CURRENT.get().saturating_add(1);
        for raw in [older, newer, 0, u32::MAX] {
            let version = GeneratorVersion::new(raw);
            assert!(!is_current(version));
            match require_current(version) {
                Err(GenError::GeneratorVersionMismatch { found, expected }) => {
                    assert_eq!(found, version);
                    assert_eq!(expected, CURRENT);
                }
                other => panic!("expected a version mismatch, got {other:?}"),
            }
        }
        assert_eq!(require_current(CURRENT), Ok(CURRENT));
    }
}
