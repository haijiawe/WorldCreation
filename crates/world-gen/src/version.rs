//! The generator version gate (`docs/05-domain-runtime-contracts.md` §2.2).
//!
//! The version *newtype* itself lives in [`world_domain`] — there is exactly one
//! definition of [`GeneratorVersion`] in the workspace, so a snapshot version can
//! never be passed where a generator version belongs. What is missing upstream is
//! the constant for the version this build implements, so it is pinned here.
//!
//! # Rule: refuse, never recompute
//!
//! Same seed and same recipe under a *different* generator version produce a
//! different world; that is what makes it a new version. Re-running the generator
//! for a stored world would therefore silently replace it. The only accepted
//! behaviour is [`require_current`], which refuses a version mismatch with
//! [`GenError::GeneratorVersionMismatch`]. There is no "recompute anyway" entry
//! point in this crate on purpose.
//!
//! The old implementation recorded the same rule as a thrown error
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

/// Alias of [`CURRENT`] with an unambiguous name at the crate root.
pub const CURRENT_GENERATOR_VERSION: GeneratorVersion = CURRENT;

/// Whether `version` is the version this build implements.
///
/// Exactly one version is supported today: there is no migration code, so an
/// older *and* a newer version are both refused rather than guessed at.
#[must_use]
pub const fn is_current(version: GeneratorVersion) -> bool {
    version.get() == CURRENT.get()
}

/// Refuse any version other than [`CURRENT`].
///
/// # Errors
///
/// Returns [`GenError::GeneratorVersionMismatch`] when `found` is not [`CURRENT`].
/// The error names the found version and the one this build implements, because
/// the caller needs both to decide between "upgrade the build" and "migrate the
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
        // The number itself is not the contract; being the version this build
        // implements is. Pinning the literal here would only have to be edited
        // by every future bump.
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
