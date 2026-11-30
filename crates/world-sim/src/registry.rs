//! 驱动器执行的那组经过校验、已排序的系统。
//!
//! 注册顺序不是业务规则。[`SystemRegistry::new`] 会把系统
//! 按 `(stage, SystemId)` 排序，并拒绝那些会让执行
//! 产生歧义或不健全的配置：
//!
//! * 两个系统使用同一个 [`world_domain::SystemId`]；
//! * 某个描述符会被 [`world_domain::SystemMetaDescriptor::validate`] 拒绝；
//! * 节奏为零个 tick，永远不会运行；
//! * 同一 stage 的两个系统在某个 lens 上冲突，且其中至少一个
//!   声明 `parallel_safe: true`。
//!
//! 同一系统在 `reads` 与 `writes` 中都列出同一个 lens *不*算错误：那正是
//! 读-改-写型系统的样子，而 [`world_domain::SystemMetaDescriptor::validate`]
//! 也正是出于同样理由允许它。健全性规则针对的是两个*不同*的系统，它们
//! 可能被并行调度器同时运行，而这正是
//! [`SystemRegistry::parallel_conflicts`] 所枚举的情形。
//!
//! 在同一 stage 内，系统按 [`world_domain::SystemId`] 升序运行。本切片中所有系统都串行运行，
//! 这就是六个出货系统都声明 `parallel_safe: false` 的原因。

use core::fmt;

use world_domain::{Stage, StateLens, SystemId, SystemMetaDescriptor};

use crate::error::RegistryError;
use crate::system::System;

/// 同一 stage 的两个系统意见不一致的那一个 state lens。
///
/// 只有当两个系统中至少一个是 `parallel_safe` 时冲突才有影响，因为
/// 未来的调度器可能就此并发运行这一对。[`SystemRegistry::new`] 会把这种
/// 情况变成 [`RegistryError::ParallelUnsafe`]；串行的对则可以自由冲突。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParallelConflict {
    /// 两个系统共同所属的 stage。
    pub stage: Stage,
    /// 该对中较小的 [`SystemId`]。
    pub a: SystemId,
    /// 该对中较大的 [`SystemId`]。
    pub b: SystemId,
    /// 访问模式发生冲突的那个 lens。
    pub lens: StateLens,
    /// 在 `lens` 上冲突的是哪种访问模式。
    pub kind: ConflictKind,
}

/// 使同一 stage 的两个系统在某个 lens 上冲突的访问模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictKind {
    /// 两个系统都写该 lens；最后写入者会以不确定的方式胜出。
    WriteWrite,
    /// 一个系统写该 lens 而另一个读它；读者可能观察到
    /// 只应用了一半的 tick。
    WriteRead,
}

impl ConflictKind {
    /// 用于给共享同一对、同一 lens 的冲突排序的稳定等级。
    const fn rank(self) -> u8 {
        match self {
            Self::WriteWrite => 0,
            Self::WriteRead => 1,
        }
    }
}

/// 一组有序、经过校验的模拟系统集合。
pub struct SystemRegistry {
    systems: Vec<Box<dyn System>>,
}

impl SystemRegistry {
    /// 校验 `systems`，先按 stage、再按 system id 排序。
    ///
    /// # Errors
    ///
    /// 遇到重复 id、无效描述符、不可能的
    /// 节奏，或 `parallel_safe` 系统与其同 stage 同伴之间的 lens 冲突时，返回 [`RegistryError`]。
    pub fn new(mut systems: Vec<Box<dyn System>>) -> Result<Self, RegistryError> {
        for system in &systems {
            let meta = system.meta();
            meta.validate()
                .map_err(|source| RegistryError::InvalidDescriptor {
                    id: meta.id,
                    source,
                })?;
            if meta.cadence.ticks() == 0 {
                return Err(RegistryError::ZeroCadence { id: meta.id });
            }
        }

        let mut seen: Vec<u16> = Vec::with_capacity(systems.len());
        for system in &systems {
            let id = system.meta().id;
            if seen.contains(&id.get()) {
                return Err(RegistryError::DuplicateSystemId { id });
            }
            seen.push(id.get());
        }

        systems.sort_by_key(|system| (system.meta().stage, system.meta().id));

        // 系统已按 stage 排序，因此一旦同伴越过 `a` 所处的 stage，后面的任何一对
        // 都不可能共享它。各对按 `(stage, a, b)` 顺序访问，其冲突按
        // `(lens, kind)` 顺序访问，因此报出的错误是读者在
        // `parallel_conflicts` 中（限于涉及 parallel-safe 系统的对）最先能找到的那个冲突。
        for (index, first) in systems.iter().enumerate() {
            let first_meta = first.meta();
            for second in &systems[index + 1..] {
                let second_meta = second.meta();
                if second_meta.stage != first_meta.stage {
                    break;
                }
                if !first_meta.parallel_safe && !second_meta.parallel_safe {
                    continue;
                }
                let Some((lens, _kind)) =
                    lens_conflicts(first_meta, second_meta).into_iter().next()
                else {
                    continue;
                };
                let (id, peer) = if first_meta.parallel_safe {
                    (first_meta.id, second_meta.id)
                } else {
                    (second_meta.id, first_meta.id)
                };
                return Err(RegistryError::ParallelUnsafe {
                    id,
                    stage: first_meta.stage,
                    peer,
                    lens,
                });
            }
        }

        Ok(Self { systems })
    }

    /// 按执行顺序遍历每一个系统。
    pub fn systems(&self) -> impl Iterator<Item = &dyn System> + '_ {
        self.systems.iter().map(|system| system.as_ref())
    }

    /// 按执行顺序遍历某一个 stage 的系统。
    pub fn systems_at(&self, stage: Stage) -> impl Iterator<Item = &dyn System> + '_ {
        let start = self
            .systems
            .partition_point(|system| system.meta().stage < stage);
        let end = self
            .systems
            .partition_point(|system| system.meta().stage <= stage);
        self.systems[start..end]
            .iter()
            .map(|system| system.as_ref())
    }

    /// 列出同一 stage 的两个系统之间的每一处 lens 冲突。
    ///
    /// 结果先按 stage、再按 `(a, b)` 系统 id 对、再按 lens
    /// 判别值排序，最后按 `kind.rank()` 排序——同一对、同一 lens 上，[`ConflictKind::WriteWrite`] 冲突
    /// 排在同对的 [`ConflictKind::WriteRead`] 冲突之前。该
    /// 顺序是全序，因此足够稳定、可以断言。两个系统都写的 lens
    /// 即使其中一个也读它，也只按 [`ConflictKind::WriteWrite`] 报告一次：
    /// 调度器必须避开的正是该 lens 上最强的冲突。
    ///
    /// 串行系统之间的冲突是合法的。只有涉及这样一个系统的冲突
    /// ——其描述符设定了 `parallel_safe`——才会被拒绝，[`SystemRegistry::new`] 正是这么做的。
    #[must_use]
    pub fn parallel_conflicts(&self) -> Vec<ParallelConflict> {
        let mut conflicts = Vec::new();
        for (index, first) in self.systems.iter().enumerate() {
            let first_meta = first.meta();
            for second in &self.systems[index + 1..] {
                let second_meta = second.meta();
                if second_meta.stage != first_meta.stage {
                    break;
                }
                for (lens, kind) in lens_conflicts(first_meta, second_meta) {
                    conflicts.push(ParallelConflict {
                        stage: first_meta.stage,
                        a: first_meta.id,
                        b: second_meta.id,
                        lens,
                        kind,
                    });
                }
            }
        }
        conflicts.sort_by_key(|conflict| {
            (
                conflict.stage,
                conflict.a.get(),
                conflict.b.get(),
                conflict.lens.code(),
                conflict.kind.rank(),
            )
        });
        conflicts
    }

    /// 已注册系统的数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.systems.len()
    }

    /// 没有任何系统注册时返回 `true`。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.systems.is_empty()
    }
}

/// 列出两个描述符之间的 lens 冲突，按 lens 判别值排序。
///
/// 这一对是无序的：每条规则都从两侧各求值一次，因此
/// 交换参数调用会得到相同的冲突。两个系统都写的 lens 只按
/// [`ConflictKind::WriteWrite`] 报告一次；交叉的读/写情形则按
/// [`ConflictKind::WriteRead`].
fn lens_conflicts(
    first: &SystemMetaDescriptor,
    second: &SystemMetaDescriptor,
) -> Vec<(StateLens, ConflictKind)> {
    let mut conflicts = Vec::new();
    for lens in first.writes {
        if second.writes.contains(lens) {
            conflicts.push((*lens, ConflictKind::WriteWrite));
        } else if second.reads.contains(lens) {
            conflicts.push((*lens, ConflictKind::WriteRead));
        }
    }
    for lens in first.reads {
        // `first` 也写的 lens 已在上面作为 `WriteWrite` 报告过了；
        // 写包含读，因此不会重复报告。
        if second.writes.contains(lens) && !first.writes.contains(lens) {
            conflicts.push((*lens, ConflictKind::WriteRead));
        }
    }
    conflicts.sort_by_key(|(lens, kind)| (lens.code(), kind.rank()));
    conflicts
}

impl fmt::Debug for SystemRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut list = f.debug_list();
        for system in &self.systems {
            let meta = system.meta();
            list.entry(&(meta.id, meta.stage, meta.cadence.ticks()));
        }
        list.finish()
    }
}
