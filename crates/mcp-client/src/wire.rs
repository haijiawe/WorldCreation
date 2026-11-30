//! 本客户端能够报告的运行时失败的封闭词汇表。
//!
//! 一个失败*模式*一个代码，而不是一个调用点一个代码：「子进程死了」「帧被截成两半」、
//! 「调用超出了它的预算」是四个不同的运维事实，调用方（审计日志、重试策略、测试）
//! 必须能在不解析消息文本的前提下把它们区分开。
//!
//! 该集合是封闭且稳定的。[`WireCode::ALL`] 是唯一的真值来源，每个代码都有
//! 恰好一个小写下划线写法，而 `the_wire_codes_are_stable` 把这些写法钉住，
//! 使重命名无法悄悄改变一行日志或下游 `match` 的含义。

use std::fmt;

/// 一组封闭的传输层失败模式。
///
/// Spec *形状*违规有自己的词汇表（[`crate::spec::SpecError`]）；这里列的是
/// 只有在子进程存在之后、或即将存在时才会出错的那些。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WireCode {
    /// `Command::spawn` 失败，或子进程无法被放进 job 对象。
    SpawnFailed,
    /// `initialize` 握手未能在启动预算内完成。
    StartTimeout,
    /// 单个请求未能在单次调用预算内完成。
    CallTimeout,
    /// 连接静默的时间超过空闲预算，因此被拆除。
    IdleTimeout,
    /// 客户端仍在使用时，子进程就退出了（或关闭了它的 stdout）。
    ProcessExited,
    /// 一帧没有以换行符结束，或 stdout 在帧中途结束，或某帧不是 UTF-8。
    BrokenFrame,
    /// 单个帧超出了配置的字节上限。
    FrameTooLarge,
    /// 完整的一帧不是 JSON。
    MalformedJson,
    /// 一条完整且格式良好的 JSON-RPC 消息，其形状与该类消息不符。
    UnexpectedPayload,
    /// `initialize` 结果没有携带可用的 `protocolVersion`。
    HandshakeRefused,
    /// 服务器选择了一个本客户端不支持的 `protocolVersion`。
    ProtocolVersionMismatch,
    /// 服务器用 JSON-RPC `error` 对象应答了一个请求。
    JsonRpcError,
    /// 服务器发来一个本客户端不予服务的*请求*方法；它以
    /// `-32601` 应答，并记录为一条 [`crate::client::Notice`]。非致命。
    UnknownMethod,
    /// 一条应答携带的 `id` 没有对应的等待者。非致命。
    UnknownResponseId,
    /// 连接已经死亡；后续调用不触碰管道直接拒绝。
    AlreadyDead,
    /// 管道的读写在操作系统层面失败。
    IoError,
}

impl WireCode {
    /// 每个代码，按声明顺序排列。
    pub const ALL: [Self; 16] = [
        Self::SpawnFailed,
        Self::StartTimeout,
        Self::CallTimeout,
        Self::IdleTimeout,
        Self::ProcessExited,
        Self::BrokenFrame,
        Self::FrameTooLarge,
        Self::MalformedJson,
        Self::UnexpectedPayload,
        Self::HandshakeRefused,
        Self::ProtocolVersionMismatch,
        Self::JsonRpcError,
        Self::UnknownMethod,
        Self::UnknownResponseId,
        Self::AlreadyDead,
        Self::IoError,
    ];

    /// 日志与审计记录中使用的稳定小写下划线写法。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SpawnFailed => "spawn_failed",
            Self::StartTimeout => "start_timeout",
            Self::CallTimeout => "call_timeout",
            Self::IdleTimeout => "idle_timeout",
            Self::ProcessExited => "process_exited",
            Self::BrokenFrame => "broken_frame",
            Self::FrameTooLarge => "frame_too_large",
            Self::MalformedJson => "malformed_json",
            Self::UnexpectedPayload => "unexpected_payload",
            Self::HandshakeRefused => "handshake_refused",
            Self::ProtocolVersionMismatch => "protocol_version_mismatch",
            Self::JsonRpcError => "json_rpc_error",
            Self::UnknownMethod => "unknown_method",
            Self::UnknownResponseId => "unknown_response_id",
            Self::AlreadyDead => "already_dead",
            Self::IoError => "io_error",
        }
    }

    /// 观察到该代码是否意味着连接再也无法使用。
    ///
    /// 有三个代码是*消息级*的：管道仍然完好，只是一次交换失败了。一个用 JSON-RPC 错误
    /// 应答调用的服务器是在正常行事，因此 `json_rpc_error` 不得杀掉连接；
    /// 一个向客户端索要它并不具备的能力的服务器会收到 `-32601` 应答，连接照旧
    /// 维持（`unknown_method`）；一条过期应答的 `id` 会被丢弃
    /// （`unknown_response_id`）。其余一切都是「管道已完结」的判定。
    pub const fn ends_connection(self) -> bool {
        !matches!(
            self,
            Self::JsonRpcError | Self::UnknownMethod | Self::UnknownResponseId
        )
    }
}

impl fmt::Display for WireCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::WireCode;
    use std::collections::BTreeSet;

    /// 冻结的写法。改动其中任何一个都会改变一行日志、一条审计记录或
    /// 下游的 `match`，因此这是破坏性变更，必须是对本测试的一次可见修改。
    #[test]
    fn the_wire_codes_are_stable() {
        let expected = [
            "spawn_failed",
            "start_timeout",
            "call_timeout",
            "idle_timeout",
            "process_exited",
            "broken_frame",
            "frame_too_large",
            "malformed_json",
            "unexpected_payload",
            "handshake_refused",
            "protocol_version_mismatch",
            "json_rpc_error",
            "unknown_method",
            "unknown_response_id",
            "already_dead",
            "io_error",
        ];
        assert_eq!(
            WireCode::ALL.len(),
            expected.len(),
            "a new WireCode must be added to this list too"
        );
        for (code, spelling) in WireCode::ALL.iter().zip(expected.iter()) {
            assert_eq!(
                code.as_str(),
                *spelling,
                "the closed code set and its spellings have drifted apart"
            );
            assert_eq!(
                code.to_string(),
                *spelling,
                "Display must be the spelling, not a sentence"
            );
        }
        let unique: BTreeSet<&str> = WireCode::ALL.iter().map(|code| code.as_str()).collect();
        assert_eq!(
            unique.len(),
            WireCode::ALL.len(),
            "two codes must never share a spelling"
        );
        for code in WireCode::ALL {
            assert!(
                code.as_str()
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte == b'_'),
                "{} must stay lower_snake for log compatibility",
                code.as_str()
            );
        }
    }

    #[test]
    fn only_the_three_message_level_codes_keep_the_connection_alive() {
        for code in WireCode::ALL {
            let expected = !matches!(
                code,
                WireCode::JsonRpcError | WireCode::UnknownMethod | WireCode::UnknownResponseId
            );
            assert_eq!(
                code.ends_connection(),
                expected,
                "{} is on the wrong side of the fatal/recoverable line",
                code.as_str()
            );
        }
    }
}
