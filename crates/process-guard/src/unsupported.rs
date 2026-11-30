//! 所有不具备 kill-on-close 机制的平台的实现后端。
//!
//! 这不是一个等着被填上的桩。Windows 的 job 对象是内核特性，
//! 没有可移植的等价物：POSIX 进程组可以被发信号，
//! 但创建它的进程死亡并不会关闭该组，而调用 `setsid` 的
//! 孙进程照样会离开该组。与其装作有，
//! 本 crate 在此类平台上编译成下面的实现，并以公开 API 的说法
//! 讲清它值多少：
//!
//! * [`crate::PLATFORM_GUARDS_ON_CLOSE`] 为 `false`；
//! * [`crate::ProcessGuard::kill_on_close_is_armed`] 回答 `false`；
//! * [`crate::ProcessGuard::spawn`] 是一次什么都不保护的普通 spawn；
//! * [`crate::ProcessGuard::attach`] 接受子进程并什么都不做；
//! * [`crate::ProcessGuard::terminate_tree`] 报告成功，什么也不杀。
//!
//! 需要在此类平台上获得硬保证的调用方必须自行安排
//! （一个监管进程，或一个按 cgroup 或 service unit 跟踪进程树的服务管理器）。
//! 本模块的意义在于：在这样的平台上构建出的产物，
//! 不可能误以为它拥有这层保证。
//!
//! 该类型不持有任何句柄或资源：丢弃它不释放任何东西，
//! 这正是「没有保证」的含义。

use std::process::{Child, Command};

use crate::GuardError;

/// 一个不持有任何东西、也不承诺任何东西的守卫。
pub(crate) struct Guard;

impl std::fmt::Debug for Guard {
    /// 明确说明该后端背后没有操作系统对象。
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Guard(no-op: this platform has no kill-on-close)")
    }
}

/// 不创建任何东西即成功。
///
/// 函数签名与 Windows 后端保持一致，好让本 crate 的公开 API 在各个平台上
/// 完全相同：调用方不必为自己的代码写 `cfg`，只需为
/// 自己的期望写。
pub(crate) fn create() -> Result<Guard, GuardError> {
    Ok(Guard)
}

impl Guard {
    /// 完全按 `std` 的方式 spawn 命令，且什么都不保护。
    ///
    /// 在这个平台上既没有可以创建子进程的挂起状态，也没有
    /// 可以安置它的 job，因此诚实的实现就是最朴素的那个。需要知道的调用方
    /// 可以询问 [`crate::PLATFORM_GUARDS_ON_CLOSE`] 或
    /// [`Guard::kill_on_close_is_armed`]；本调用不作任何假装，
    /// 也没有理由在 `std` 不会失败的地方失败。
    pub(crate) fn spawn(&self, mut command: Command) -> Result<Child, GuardError> {
        command
            .spawn()
            .map_err(|source| GuardError::Spawn { source })
    }

    /// 同 [`Guard::spawn`]，把调用方的创建标志原样透传。
    ///
    /// 本平台没有 job，也没有挂起状态，但这些标志属于调用方
    /// 对平台进程创建的请求，而不是本 crate 作出的承诺：
    /// 丢弃它们会悄悄改变调用方的行为，因此它们会被应用，除此之外别无主张。
    /// 只有 Windows 有创建标志，这也是它只存在于该后端 Windows 构建中的原因。
    #[cfg(windows)]
    pub(crate) fn spawn_with_flags(
        &self,
        mut command: Command,
        creation_flags: u32,
    ) -> Result<Child, GuardError> {
        use std::os::windows::process::CommandExt;

        command.creation_flags(creation_flags);
        command
            .spawn()
            .map_err(|source| GuardError::Spawn { source })
    }

    /// 接受子进程，什么都不做。
    ///
    /// `child` *按设计*未使用：没有 job 可以安置它。保留该参数，
    /// 是为了让能在 Windows 上编译的调用在这里也能编译。
    pub(crate) fn attach(&self, child: &Child) -> Result<(), GuardError> {
        let _ = child;
        Ok(())
    }

    /// 报告成功；什么也没武装，因此这是诚实的答案。
    pub(crate) fn kill_on_close_is_armed(&self) -> Result<bool, GuardError> {
        Ok(false)
    }

    /// 报告成功，什么也不终止。
    ///
    /// 刻意不实现成「杀掉子进程」：该类型从未被告知过一棵
    /// 进程树，杀掉一个进程却声称杀掉了一棵树，比什么都不做
    /// 是更糟的谎言。
    pub(crate) fn terminate_tree(&self) -> Result<(), GuardError> {
        Ok(())
    }
}
