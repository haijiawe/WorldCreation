//! 系统接缝：一个模拟系统能观察什么、能发出什么。
//!
//! 系统是它所收到 state 的纯函数。它拿到一个不可变的
//! [`SystemContext`]——世界 state、当前 tick、本 tick 中已提交的
//! 事件，以及一个 [`RngScope`]，后者只能从以它自己的
//! [`SystemId`] 为键的流中抽取——并把它的意图写进 [`crate::change::ChangeSet`]。
//!
//! 该作用域刻意不暴露时钟、环境、文件系统，也不暴露
//! 其他系统的随机性：系统的唯一输入是 `world_seed`、它自己的 id、它正在
//! 推理的实体、tick，以及用途。

use core::marker::PhantomData;

use world_domain::{EntityId, EventEnvelope, SystemId, SystemMetaDescriptor, Tick};
use world_rng::{Purpose, RngKey, RngStream};

use crate::change::ChangeSet;
use crate::error::SystemError;
use crate::state::WorldState;

/// 一个模拟 stage 的实现。
///
/// 实现者注册在 [`crate::registry::SystemRegistry`] 里，后者按 stage 与 id
/// 排序。`run` 以 `&self` 调用，因此系统可以共享不可变
/// 配置，但不得保留自己的每 tick 可变缓存。
pub trait System {
    /// 系统的静态描述：id、stage、声明的 lens、节奏、版本。
    fn meta(&self) -> &SystemMetaDescriptor;

    /// 规划本 tick 的改动。
    ///
    /// 实现不得改动 `out` 以外的任何东西；内核不提供对世界的
    /// 可变访问。返回错误会中止整个 tick。
    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError>;
}

/// 系统在一个 tick 内可以读取的一切。
pub struct SystemContext<'a> {
    /// 到目前为止本 tick 已提交的世界。
    ///
    /// 系统按提交顺序运行，因此靠后的系统能看到靠前的系统
    /// 已经落地的改动。系统永远不会看到自己待处理的 [`ChangeSet`]。
    pub state: &'a WorldState,
    /// 正在被模拟的 tick。
    pub tick: Tick,
    /// 以本系统、本 tick 及其点名的实体为键的随机流。
    pub rng: RngScope<'a>,
    /// 同一 tick 中更早提交的事件，按序列号升序。
    pub events: &'a [EventEnvelope],
}

/// 系统对确定性随机性的私有视图。
///
/// 作用域由世界种子与系统 id 推导而来，因此两个系统永远无法
/// 抽到同一条流，一个系统也无法触及属于另一个系统的流。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RngScope<'a> {
    world_seed: u64,
    system_id: SystemId,
    tick: Tick,
    marker: PhantomData<&'a ()>,
}

impl<'a> RngScope<'a> {
    /// 为一个系统在一个 tick 上创建作用域。
    ///
    /// 只有内核构造作用域；系统通过
    /// [`SystemContext`].
    #[must_use]
    pub const fn new(world_seed: u64, system_id: SystemId, tick: Tick) -> Self {
        Self {
            world_seed,
            system_id,
            tick,
            marker: PhantomData,
        }
    }

    /// 本作用域每一条流所派生自的世界种子。
    #[must_use]
    pub const fn world_seed(&self) -> u64 {
        self.world_seed
    }

    /// 本作用域所属的系统。
    #[must_use]
    pub const fn system_id(&self) -> SystemId {
        self.system_id
    }

    /// 本作用域所属的 tick。
    #[must_use]
    pub const fn tick(&self) -> Tick {
        self.tick
    }

    /// 在抽取索引 `0` 处打开 `(entity, purpose)` 的流。
    ///
    /// 键恰好是
    /// `(world_seed, system_id, entity.raw(), tick.get(), purpose, 0)`，因此同样的六个
    /// 输入总是产生同一条流，而两种不同的用途永远不会共享一条。
    #[must_use]
    pub fn stream(&self, entity: EntityId, purpose: Purpose) -> RngStream {
        RngStream::new(RngKey::from_parts(
            self.world_seed,
            self.system_id.get(),
            entity.raw(),
            self.tick.get(),
            purpose,
            0,
        ))
    }
}
