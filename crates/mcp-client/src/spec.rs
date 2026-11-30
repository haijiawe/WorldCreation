//! 调用方能够要求启动器运行什么，以及这种要求被拒绝的封闭方式集合。
//!
//! 一个 [`ServerSpec`] 是*数据*：它指名一个可执行文件、一个显式工作目录、子进程可以继承的
//! 确切环境变量、服务器声明它所需的目录与主机名、三个超时，以及一个帧上限。这里没有任何东西
//! 触碰进程或文件系统；[`ServerSpec::validate`] 只是一次对字节与值形状的纯检查，
//! 因此一个不许做 IO 的策略层也能校验 spec
//! （`agent-runtime` 正是这么用它的）。
//!
//! # 如实陈述的权限模型
//!
//! 有三件事由启动器*强制*，因为它们是子进程创建方式本身的性质：工作目录是
//! spec 里给的那个（而不是调用方的）、环境是 `env_clear()` 加恰好那些白名单名字、
//! 以及可执行文件必须位于某个已声明目录之内。只有一件事是被*声明*的：
//! `allowed_directories` / `allowed_hosts` 说明服务器需要什么，`agent-runtime` 会拒绝注册
//! 该服务器，除非能力授予覆盖了这份声明 —— 但本 crate 并不沙箱化子进程，因此
//! 敌意服务器仍能打开其用户账户所能触达的任何路径或套接字。该缺口记录在
//! `jobs/JOB-0022-mcp-client/verification.md` 的「未验证」之下，而不是被粉饰过去。

use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

/// 可接受的可执行文件路径长度上限，单位为字节。
pub const MAX_EXECUTABLE_BYTES: usize = 1024;
/// 一个 spec 最多可携带多少个参数。
pub const MAX_ARGUMENTS: usize = 32;
/// 单个参数的长度上限，单位为字节。
pub const MAX_ARGUMENT_BYTES: usize = 512;
/// 一份白名单最多可容纳多少个环境变量名。
pub const MAX_ENVIRONMENT_NAMES: usize = 16;
/// 环境变量名的长度上限，单位为字节。
pub const MAX_ENVIRONMENT_NAME_BYTES: usize = 64;
/// 一个 spec 最多可声明多少个目录。
pub const MAX_ALLOWED_DIRECTORIES: usize = 8;
/// 一个 spec 最多可声明多少个主机名。
pub const MAX_ALLOWED_HOSTS: usize = 8;
/// 主机名的长度上限，单位为字节（DNS 名称的上限是 253）。
pub const MAX_HOST_BYTES: usize = 253;
/// 一个 spec 可配置的最大帧，单位为字节。
pub const MAX_FRAME_BYTES_LIMIT: usize = 16 * 1024 * 1024;
/// 一个 spec 可配置的最小帧；低于此值连一次 `initialize` 都放不下。
pub const MIN_FRAME_BYTES_LIMIT: usize = 64;
/// 一个 spec 可配置的最短超时。
pub const MIN_TIMEOUT: Duration = Duration::from_millis(1);
/// 一个 spec 可配置的最长超时。
pub const MAX_TIMEOUT: Duration = Duration::from_secs(600);

/// 默认启动预算：`initialize` 可以花多长时间。
pub const DEFAULT_START_TIMEOUT: Duration = Duration::from_secs(10);
/// 默认单次调用预算。
pub const DEFAULT_CALL_TIMEOUT: Duration = Duration::from_secs(30);
/// 默认空闲预算：管道可以静默多久之后被拆除。
pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(300);
/// 默认帧上限（每行一条 JSON-RPC 消息）。
pub const DEFAULT_MAX_FRAME_BYTES: usize = 1024 * 1024;

/// 本客户端支持的协议版本。
///
/// 单一版本，严格协商：服务器对 `initialize` 的应答必须等于该
/// 字符串。这里没有降级阶梯，因为一个悄悄接受旧版本的客户端等于声称了
/// 它并未测试过的兼容性。
pub const PROTOCOL_VERSION: &str = "2025-06-18";

/// 一个 [`ServerSpec`] 被拒绝的原因的封闭集合。
///
/// 每个变体命名的是被违反的*规则*，而不是违反它的那个值：该值会进入
/// `agent-runtime` 拒绝时那条不含 HTTP 的细节字符串，在那里它是有界的。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SpecError {
    /// 可执行文件路径为空。
    EmptyExecutable,
    /// 某个路径（可执行文件、工作目录、允许目录）不是绝对路径。
    PathNotAbsolute,
    /// 某个路径超过了它的字节上限。
    PathTooLong,
    /// 某个路径包含 NUL 字节。
    PathContainsNul,
    /// 可执行文件不在任何已声明的允许目录之内。
    ExecutableOutsideAllowedDirectories,
    /// 工作目录不在任何已声明的允许目录之内。
    WorkingDirectoryOutsideAllowedDirectories,
    /// 参数多于 [`MAX_ARGUMENTS`]。
    TooManyArguments,
    /// 某个参数长于 [`MAX_ARGUMENT_BYTES`]。
    ArgumentTooLong,
    /// 某个参数包含 NUL 字节。
    ArgumentContainsNul,
    /// 环境变量名多于 [`MAX_ENVIRONMENT_NAMES`]。
    TooManyEnvironmentNames,
    /// 某个环境变量名不是不超过其上限的纯 ASCII 标识符。
    InvalidEnvironmentName,
    /// 允许目录多于 [`MAX_ALLOWED_DIRECTORIES`]。
    TooManyAllowedDirectories,
    /// 允许主机多于 [`MAX_ALLOWED_HOSTS`]。
    TooManyAllowedHosts,
    /// 某个主机名不是小写点分 DNS 名称。
    InvalidHost,
    /// 某个超时值超出 `[`[`MIN_TIMEOUT`]`, `[`[`MAX_TIMEOUT`]`]` 区间。
    TimeoutOutOfRange,
    /// 帧上限超出 `[`[`MIN_FRAME_BYTES_LIMIT`]`, `[`[`MAX_FRAME_BYTES_LIMIT`]`]` 区间。
    FrameLimitOutOfRange,
}

impl SpecError {
    /// 每个代码，按声明顺序排列。
    pub const ALL: [Self; 16] = [
        Self::EmptyExecutable,
        Self::PathNotAbsolute,
        Self::PathTooLong,
        Self::PathContainsNul,
        Self::ExecutableOutsideAllowedDirectories,
        Self::WorkingDirectoryOutsideAllowedDirectories,
        Self::TooManyArguments,
        Self::ArgumentTooLong,
        Self::ArgumentContainsNul,
        Self::TooManyEnvironmentNames,
        Self::InvalidEnvironmentName,
        Self::TooManyAllowedDirectories,
        Self::TooManyAllowedHosts,
        Self::InvalidHost,
        Self::TimeoutOutOfRange,
        Self::FrameLimitOutOfRange,
    ];

    /// 日志与审计记录中使用的稳定小写下划线写法。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EmptyExecutable => "empty_executable",
            Self::PathNotAbsolute => "path_not_absolute",
            Self::PathTooLong => "path_too_long",
            Self::PathContainsNul => "path_contains_nul",
            Self::ExecutableOutsideAllowedDirectories => "executable_outside_allowed_directories",
            Self::WorkingDirectoryOutsideAllowedDirectories => {
                "working_directory_outside_allowed_directories"
            }
            Self::TooManyArguments => "too_many_arguments",
            Self::ArgumentTooLong => "argument_too_long",
            Self::ArgumentContainsNul => "argument_contains_nul",
            Self::TooManyEnvironmentNames => "too_many_environment_names",
            Self::InvalidEnvironmentName => "invalid_environment_name",
            Self::TooManyAllowedDirectories => "too_many_allowed_directories",
            Self::TooManyAllowedHosts => "too_many_allowed_hosts",
            Self::InvalidHost => "invalid_host",
            Self::TimeoutOutOfRange => "timeout_out_of_range",
            Self::FrameLimitOutOfRange => "frame_limit_out_of_range",
        }
    }

    /// 供人阅读的一行说明，不含违规的那个值。
    pub const fn describe(self) -> &'static str {
        match self {
            Self::EmptyExecutable => "the executable path is empty",
            Self::PathNotAbsolute => "every path in a spec must be absolute",
            Self::PathTooLong => "a path in the spec is longer than its byte cap",
            Self::PathContainsNul => "a path in the spec contains a NUL byte",
            Self::ExecutableOutsideAllowedDirectories => {
                "the executable is not inside one of the declared allowed directories"
            }
            Self::WorkingDirectoryOutsideAllowedDirectories => {
                "the working directory is not inside one of the declared allowed directories"
            }
            Self::TooManyArguments => "the spec carries more arguments than the cap allows",
            Self::ArgumentTooLong => "an argument is longer than its byte cap",
            Self::ArgumentContainsNul => "an argument contains a NUL byte",
            Self::TooManyEnvironmentNames => "the environment whitelist is longer than the cap",
            Self::InvalidEnvironmentName => {
                "an environment name is not a plain ASCII identifier within its cap"
            }
            Self::TooManyAllowedDirectories => "the spec declares more directories than the cap",
            Self::TooManyAllowedHosts => "the spec declares more hosts than the cap",
            Self::InvalidHost => "a host name is not a lower-case dotted DNS name",
            Self::TimeoutOutOfRange => "a timeout is outside the min/max range",
            Self::FrameLimitOutOfRange => "the frame cap is outside the min/max range",
        }
    }
}

impl fmt::Display for SpecError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl std::error::Error for SpecError {}

/// 启动器启动一个 MCP 服务器所需的全部信息，以及它必须遵守的各项限制。
///
/// 用 setter 构造，用 [`ServerSpec::validate`] 校验一次。字段是私有的，因此
/// 一个跳过校验的值不会被读成一个校验过的值：[`ServerSpec::new`] 只
/// 填入默认值，而启动器反正是会重新校验的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerSpec {
    executable: PathBuf,
    arguments: Vec<String>,
    environment_whitelist: Vec<String>,
    working_directory: PathBuf,
    allowed_directories: Vec<PathBuf>,
    allowed_hosts: Vec<String>,
    start_timeout: Duration,
    call_timeout: Duration,
    idle_timeout: Duration,
    max_frame_bytes: usize,
}

impl ServerSpec {
    /// 一个用 `executable` 运行、以 `working_directory` 同时作为工作目录与
    /// 唯一声明目录的 spec。
    ///
    /// 其余一切都是默认值：没有参数、空白名单环境、没有主机名、
    /// 三个默认超时和默认帧上限。
    pub fn new(executable: impl Into<PathBuf>, working_directory: impl Into<PathBuf>) -> Self {
        let working_directory = working_directory.into();
        Self {
            executable: executable.into(),
            arguments: Vec::new(),
            environment_whitelist: Vec::new(),
            allowed_directories: vec![working_directory.clone()],
            working_directory,
            allowed_hosts: Vec::new(),
            start_timeout: DEFAULT_START_TIMEOUT,
            call_timeout: DEFAULT_CALL_TIMEOUT,
            idle_timeout: DEFAULT_IDLE_TIMEOUT,
            max_frame_bytes: DEFAULT_MAX_FRAME_BYTES,
        }
    }

    /// 替换参数向量。参数原样传入；不经过 shell。
    pub fn with_arguments(mut self, arguments: impl IntoIterator<Item = String>) -> Self {
        self.arguments = arguments.into_iter().collect();
        self
    }

    /// 替换环境变量白名单。
    ///
    /// 这些是*名字*。只有当变量名出现在这里**并且**该变量在启动进程中存在时，
    /// 子进程才继承它；其余变量一律被清除。
    pub fn with_environment_whitelist(mut self, names: impl IntoIterator<Item = String>) -> Self {
        self.environment_whitelist = names.into_iter().collect();
        self
    }

    /// 替换整个已声明目录集合。
    ///
    /// 工作目录必须位于其中之一，因此一次丢掉它的替换会让
    /// [`ServerSpec::validate`] 以
    /// [`SpecError::WorkingDirectoryOutsideAllowedDirectories`] 失败。
    pub fn with_allowed_directories(
        mut self,
        directories: impl IntoIterator<Item = PathBuf>,
    ) -> Self {
        self.allowed_directories = directories.into_iter().collect();
        self
    }

    /// 替换已声明的主机名，并把它们转小写、去重。
    ///
    /// 在这里（而不是在 `validate` 里）做归一化，才能让能力层把
    /// spec 的主机列表与 [`CapabilitySet`](https://docs.rs) 作比较，而无需重新实现
    /// 同一套大小写折叠。
    pub fn with_allowed_hosts(mut self, hosts: impl IntoIterator<Item = String>) -> Self {
        let mut hosts: Vec<String> = hosts.into_iter().map(|host| host.to_lowercase()).collect();
        hosts.sort();
        hosts.dedup();
        self.allowed_hosts = hosts;
        self
    }

    /// 设置启动预算（`initialize` 握手）。
    pub fn with_start_timeout(mut self, timeout: Duration) -> Self {
        self.start_timeout = timeout;
        self
    }

    /// 设置单次调用预算。
    pub fn with_call_timeout(mut self, timeout: Duration) -> Self {
        self.call_timeout = timeout;
        self
    }

    /// 设置空闲预算。
    pub fn with_idle_timeout(mut self, timeout: Duration) -> Self {
        self.idle_timeout = timeout;
        self
    }

    /// 设置客户端可接受的单个最大帧（一行一条 JSON-RPC 消息）的字节数。
    pub fn with_max_frame_bytes(mut self, max_frame_bytes: usize) -> Self {
        self.max_frame_bytes = max_frame_bytes;
        self
    }

    /// 要启动的可执行文件。
    pub fn executable(&self) -> &Path {
        &self.executable
    }

    /// 参数向量，原样传递。
    pub fn arguments(&self) -> &[String] {
        &self.arguments
    }

    /// 子进程可以继承的环境变量名。
    pub fn environment_whitelist(&self) -> &[String] {
        &self.environment_whitelist
    }

    /// 交给子进程的工作目录。绝不从调用方继承。
    pub fn working_directory(&self) -> &Path {
        &self.working_directory
    }

    /// 服务器声明它所需的目录。
    pub fn allowed_directories(&self) -> &[PathBuf] {
        &self.allowed_directories
    }

    /// 服务器声明它所需的主机名。
    pub fn allowed_hosts(&self) -> &[String] {
        &self.allowed_hosts
    }

    /// `initialize` 预算。
    pub fn start_timeout(&self) -> Duration {
        self.start_timeout
    }

    /// 单次调用预算。
    pub fn call_timeout(&self) -> Duration {
        self.call_timeout
    }

    /// 空闲预算。
    pub fn idle_timeout(&self) -> Duration {
        self.idle_timeout
    }

    /// 可接受的最大帧，单位为字节。
    pub fn max_frame_bytes(&self) -> usize {
        self.max_frame_bytes
    }

    /// 纯粹地检查每一项约束。
    ///
    /// 检查顺序是固定且有文档的，因此有两个问题的 spec 总是报告
    /// 同一个：先可执行文件形状，再路径，再目录与工作目录的关系，
    /// 再参数，再环境变量白名单，再允许目录，再主机，最后
    /// 是超时与帧上限。
    ///
    /// # 错误
    ///
    /// 第一条命中的 [`SpecError`]。
    pub fn validate(&self) -> Result<(), SpecError> {
        self.validate_executable()?;
        self.validate_path_shape(&self.working_directory)?;
        for directory in &self.allowed_directories {
            self.validate_path_shape(directory)?;
        }

        if self.allowed_directories.len() > MAX_ALLOWED_DIRECTORIES {
            return Err(SpecError::TooManyAllowedDirectories);
        }
        if !self
            .allowed_directories
            .iter()
            .any(|directory| path_is_within(&self.executable, directory))
        {
            return Err(SpecError::ExecutableOutsideAllowedDirectories);
        }
        if !self
            .allowed_directories
            .iter()
            .any(|directory| path_is_within(&self.working_directory, directory))
        {
            return Err(SpecError::WorkingDirectoryOutsideAllowedDirectories);
        }

        if self.arguments.len() > MAX_ARGUMENTS {
            return Err(SpecError::TooManyArguments);
        }
        for argument in &self.arguments {
            if argument.len() > MAX_ARGUMENT_BYTES {
                return Err(SpecError::ArgumentTooLong);
            }
            if argument.contains('\0') {
                return Err(SpecError::ArgumentContainsNul);
            }
        }

        if self.environment_whitelist.len() > MAX_ENVIRONMENT_NAMES {
            return Err(SpecError::TooManyEnvironmentNames);
        }
        for name in &self.environment_whitelist {
            if !is_valid_environment_name(name) {
                return Err(SpecError::InvalidEnvironmentName);
            }
        }

        if self.allowed_hosts.len() > MAX_ALLOWED_HOSTS {
            return Err(SpecError::TooManyAllowedHosts);
        }
        for host in &self.allowed_hosts {
            if !is_valid_host(host) {
                return Err(SpecError::InvalidHost);
            }
        }

        for timeout in [self.start_timeout, self.call_timeout, self.idle_timeout] {
            if timeout < MIN_TIMEOUT || timeout > MAX_TIMEOUT {
                return Err(SpecError::TimeoutOutOfRange);
            }
        }
        if !(MIN_FRAME_BYTES_LIMIT..=MAX_FRAME_BYTES_LIMIT).contains(&self.max_frame_bytes) {
            return Err(SpecError::FrameLimitOutOfRange);
        }
        Ok(())
    }

    /// 单独校验 [`ServerSpec::executable`]。
    fn validate_executable(&self) -> Result<(), SpecError> {
        if self.executable.as_os_str().is_empty() {
            return Err(SpecError::EmptyExecutable);
        }
        if path_bytes(&self.executable) > MAX_EXECUTABLE_BYTES {
            return Err(SpecError::PathTooLong);
        }
        self.validate_path_shape(&self.executable)
    }

    /// 校验单个路径的绝对性与形状规则。
    fn validate_path_shape(&self, path: &Path) -> Result<(), SpecError> {
        if path_bytes(path) > MAX_EXECUTABLE_BYTES {
            return Err(SpecError::PathTooLong);
        }
        if path.as_os_str().to_string_lossy().contains('\0') {
            return Err(SpecError::PathContainsNul);
        }
        if !path.is_absolute() {
            return Err(SpecError::PathNotAbsolute);
        }
        Ok(())
    }
}

/// 路径的字节长度，采用有损方式：非 UTF-8 路径同样受约束。
fn path_bytes(path: &Path) -> usize {
    path.as_os_str().to_string_lossy().len()
}

/// 按字面判断 `child` 是否就是 `parent` 或位于其内。
///
/// 刻意按字面判断：做规范化需要文件系统，这会让校验变得
/// 不纯，也会让一个 spec 依赖于校验那一刻恰好存在什么。`..`
/// 分量只被 [`ServerSpec::validate`] 间接拒绝（它们被当作普通分量保留），
/// 因此本函数把它们视为普通名字 —— 一个写着
/// `/allowed/../etc` 的 spec 声明的就是 `/allowed/../etc`，而启动器设置的工作目录
/// 也正是它。
fn path_is_within(child: &Path, parent: &Path) -> bool {
    let mut child = child.components();
    for expected in parent.components() {
        match child.next() {
            Some(Component::Prefix(left)) => {
                let Component::Prefix(right) = expected else {
                    return false;
                };
                if !os_str_eq(left.as_os_str(), right.as_os_str()) {
                    return false;
                }
            }
            Some(Component::RootDir) => {
                if !matches!(expected, Component::RootDir) {
                    return false;
                }
            }
            Some(Component::CurDir) => {
                if !matches!(expected, Component::CurDir) {
                    return false;
                }
            }
            Some(Component::ParentDir) => {
                if !matches!(expected, Component::ParentDir) {
                    return false;
                }
            }
            Some(Component::Normal(left)) => {
                let Component::Normal(right) = expected else {
                    return false;
                };
                if !os_str_eq(left, right) {
                    return false;
                }
            }
            None => return false,
        }
    }
    true
}

/// 比较两个操作系统字符串，在 Windows 上忽略 ASCII 大小写。
fn os_str_eq(left: &std::ffi::OsStr, right: &std::ffi::OsStr) -> bool {
    if cfg!(windows) {
        left.to_string_lossy()
            .eq_ignore_ascii_case(&right.to_string_lossy())
    } else {
        left == right
    }
}

/// `name` 是否为一个环境变量可以承载的纯 ASCII 标识符。
fn is_valid_environment_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_ENVIRONMENT_NAME_BYTES
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        && !name.as_bytes()[0].is_ascii_digit()
}

/// `host` 是否为本客户端会在声明中接受的小写点分 DNS 名称。
///
/// 只看形状：不含通配符、不含端口、不含 scheme、不含大写、不含结尾点。点分四段数字
/// 会作为四个数字标签被接受，因为它按字面就是如此；服务器是否*可达*
/// 是 `agent-runtime` 的策略问题，而不是本 crate 的解析问题。
fn is_valid_host(host: &str) -> bool {
    if host.is_empty() || host.len() > MAX_HOST_BYTES {
        return false;
    }
    if host.starts_with('.') || host.ends_with('.') {
        return false;
    }
    host.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    })
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_FRAME_BYTES_LIMIT, MIN_FRAME_BYTES_LIMIT, MIN_TIMEOUT, PROTOCOL_VERSION, ServerSpec,
        SpecError, is_valid_environment_name, is_valid_host, path_is_within,
    };
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    fn absolute(name: &str) -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(format!("C:\\mcp\\{name}"))
        } else {
            PathBuf::from(format!("/mcp/{name}"))
        }
    }

    fn base() -> ServerSpec {
        ServerSpec::new(absolute("work").join("server.exe"), absolute("work"))
    }

    #[test]
    fn the_spec_codes_are_stable() {
        let expected = [
            "empty_executable",
            "path_not_absolute",
            "path_too_long",
            "path_contains_nul",
            "executable_outside_allowed_directories",
            "working_directory_outside_allowed_directories",
            "too_many_arguments",
            "argument_too_long",
            "argument_contains_nul",
            "too_many_environment_names",
            "invalid_environment_name",
            "too_many_allowed_directories",
            "too_many_allowed_hosts",
            "invalid_host",
            "timeout_out_of_range",
            "frame_limit_out_of_range",
        ];
        assert_eq!(SpecError::ALL.len(), expected.len());
        for (code, spelling) in SpecError::ALL.iter().zip(expected.iter()) {
            assert_eq!(code.as_str(), *spelling);
            assert_eq!(code.to_string(), *spelling);
            assert!(!code.describe().is_empty());
        }
        let unique: BTreeSet<&str> = SpecError::ALL.iter().map(|code| code.as_str()).collect();
        assert_eq!(unique.len(), SpecError::ALL.len());
    }

    #[test]
    fn the_default_spec_is_valid() {
        assert_eq!(base().validate(), Ok(()));
    }

    #[test]
    fn a_relative_path_is_refused() {
        let spec = ServerSpec::new(PathBuf::from("server.exe"), absolute("work"));
        assert_eq!(spec.validate(), Err(SpecError::PathNotAbsolute));
    }

    #[test]
    fn an_empty_executable_is_refused_before_anything_else() {
        let spec = ServerSpec::new(PathBuf::new(), absolute("work"));
        assert_eq!(spec.validate(), Err(SpecError::EmptyExecutable));
    }

    #[test]
    fn an_executable_outside_every_declared_directory_is_refused() {
        let spec = base().with_allowed_directories([absolute("elsewhere")]);
        assert_eq!(
            spec.validate(),
            Err(SpecError::ExecutableOutsideAllowedDirectories)
        );
    }

    #[test]
    fn a_working_directory_outside_every_declared_directory_is_refused() {
        let spec = ServerSpec::new(absolute("elsewhere").join("server.exe"), absolute("work"))
            .with_allowed_directories([absolute("elsewhere")]);
        assert_eq!(
            spec.validate(),
            Err(SpecError::WorkingDirectoryOutsideAllowedDirectories)
        );
    }

    #[test]
    fn the_working_directory_is_inside_the_default_allowed_set() {
        let spec = base();
        assert_eq!(spec.allowed_directories(), [absolute("work")]);
        assert_eq!(spec.working_directory(), absolute("work"));
    }

    #[test]
    fn arguments_are_bounded_and_free_of_nul() {
        let too_many: Vec<String> = (0..33).map(|index| index.to_string()).collect();
        assert_eq!(
            base().with_arguments(too_many).validate(),
            Err(SpecError::TooManyArguments)
        );
        assert_eq!(
            base().with_arguments(["x".repeat(513)]).validate(),
            Err(SpecError::ArgumentTooLong)
        );
        assert_eq!(
            base().with_arguments(["a\0b".to_owned()]).validate(),
            Err(SpecError::ArgumentContainsNul)
        );
        assert_eq!(base().with_arguments(["ok".to_owned()]).validate(), Ok(()));
    }

    #[test]
    fn environment_names_are_identifiers() {
        assert!(is_valid_environment_name("PATH"));
        assert!(is_valid_environment_name("_x1"));
        assert!(!is_valid_environment_name(""));
        assert!(!is_valid_environment_name("1PATH"));
        assert!(!is_valid_environment_name("PA TH"));
        assert!(!is_valid_environment_name("PATH=VALUE"));
        assert!(!is_valid_environment_name("PÄTH"));
        assert!(!is_valid_environment_name(&"A".repeat(65)));
        let spec = base().with_environment_whitelist(["ok".to_owned(), "not ok".to_owned()]);
        assert_eq!(spec.validate(), Err(SpecError::InvalidEnvironmentName));
    }

    #[test]
    fn environment_names_are_capped() {
        let names: Vec<String> = (0..17).map(|index| format!("VAR_{index}")).collect();
        assert_eq!(
            base().with_environment_whitelist(names).validate(),
            Err(SpecError::TooManyEnvironmentNames)
        );
    }

    #[test]
    fn hosts_are_lower_case_dotted_names() {
        assert!(is_valid_host("api.example.com"));
        assert!(is_valid_host("127.0.0.1"));
        assert!(is_valid_host("a"));
        assert!(!is_valid_host(""));
        assert!(!is_valid_host("API.example.com"));
        assert!(!is_valid_host("api.example.com."));
        assert!(!is_valid_host(".api.example.com"));
        assert!(!is_valid_host("api..example.com"));
        assert!(!is_valid_host("-api.example.com"));
        assert!(!is_valid_host("api.example.com:443"));
        assert!(!is_valid_host("https://api.example.com"));
        assert!(!is_valid_host(&format!("{}.com", "a".repeat(64))));
    }

    #[test]
    fn allowed_hosts_are_normalised_and_deduplicated() {
        let spec = base().with_allowed_hosts([
            "API.example.com".to_owned(),
            "api.example.com".to_owned(),
            "b.example.com".to_owned(),
        ]);
        assert_eq!(
            spec.allowed_hosts(),
            ["api.example.com".to_owned(), "b.example.com".to_owned()]
        );
        assert_eq!(spec.validate(), Ok(()));
    }

    #[test]
    fn allowed_hosts_are_capped() {
        let hosts: Vec<String> = (0..9)
            .map(|index| format!("h{index}.example.com"))
            .collect();
        assert_eq!(
            base().with_allowed_hosts(hosts).validate(),
            Err(SpecError::TooManyAllowedHosts)
        );
    }

    #[test]
    fn timeouts_and_the_frame_cap_are_bounded() {
        assert_eq!(
            base().with_call_timeout(Duration::ZERO).validate(),
            Err(SpecError::TimeoutOutOfRange)
        );
        assert_eq!(
            base()
                .with_idle_timeout(Duration::from_secs(601))
                .validate(),
            Err(SpecError::TimeoutOutOfRange)
        );
        assert_eq!(base().with_start_timeout(MIN_TIMEOUT).validate(), Ok(()));
        assert_eq!(
            base()
                .with_max_frame_bytes(MIN_FRAME_BYTES_LIMIT - 1)
                .validate(),
            Err(SpecError::FrameLimitOutOfRange)
        );
        assert_eq!(
            base()
                .with_max_frame_bytes(MAX_FRAME_BYTES_LIMIT + 1)
                .validate(),
            Err(SpecError::FrameLimitOutOfRange)
        );
        assert_eq!(
            base()
                .with_max_frame_bytes(MIN_FRAME_BYTES_LIMIT)
                .validate(),
            Ok(())
        );
    }

    #[test]
    fn every_path_is_capped_and_nul_free() {
        let long = format!("C:\\{}", "a".repeat(1024));
        assert_eq!(
            ServerSpec::new(PathBuf::from(&long), absolute("work")).validate(),
            Err(SpecError::PathTooLong)
        );
        assert_eq!(
            base()
                .with_allowed_directories([PathBuf::from("C:\\a\0b")])
                .validate(),
            Err(SpecError::PathContainsNul)
        );
    }

    #[test]
    fn too_many_directories_is_refused() {
        let directories: Vec<PathBuf> = (0..9)
            .map(|index| absolute(&format!("dir{index}")))
            .collect();
        assert_eq!(
            base().with_allowed_directories(directories).validate(),
            Err(SpecError::TooManyAllowedDirectories)
        );
    }

    #[test]
    fn containment_is_lexical_and_component_wise() {
        assert!(path_is_within(&absolute("work"), &absolute("work")));
        assert!(path_is_within(&absolute("work/child"), &absolute("work")));
        assert!(!path_is_within(&absolute("workshop"), &absolute("work")));
        assert!(!path_is_within(&absolute("work"), &absolute("work/child")));
        assert!(!path_is_within(Path::new("/etc/passwd"), &absolute("work")));
    }

    #[test]
    fn the_protocol_version_is_a_dated_revision() {
        assert_eq!(PROTOCOL_VERSION, "2025-06-18");
        assert!(
            PROTOCOL_VERSION.len() == 10 && PROTOCOL_VERSION.as_bytes()[4] == b'-',
            "a protocol revision is YYYY-MM-DD"
        );
    }
}
