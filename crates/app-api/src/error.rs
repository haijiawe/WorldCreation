//! 应用 API 的稳定错误面。
//!
//! 这些编码是公开契约的一部分：UI、CLI 与测试都按它们
//! 进行匹配。新增变体是契约变更；重命名则是破坏性变更。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// 稳定的、机器可读的错误编码。
///
/// 刻意以 SCREAMING_SNAKE_CASE 序列化：它们是线上取值，而非显示文本。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    /// 调用方传入的参数在结构上错误或超出范围。
    InvalidArgument,
    /// 能力检查拒绝了该调用。
    PermissionDenied,
    /// 收到的模型 proposal 针对的 tick 已不再适用。
    StaleProposal,
    /// 模型后端不可用（离线、崩溃、未配置）。
    ModelUnavailable,
    /// 模拟跟不上所要求的速度。
    Backpressure,
    /// 快照未通过完整性检查。
    SnapshotCorrupt,
    /// 调用方的 `expected_revision` 已不再匹配实时修订号。
    ///
    /// 见 `docs/05-domain-runtime-contracts.md` §6.1：命令信封
    /// 携带 `expected_revision`，不匹配意味着调用方是依据
    /// 一个此后已经推进的世界状态做出决定的。
    StaleRevision,
    /// 快照由一个本构建无法读取的 `schema_version` 写入。
    ///
    /// 见 `docs/10-performance-budgets-and-transport.md` §2.4：未知版本
    /// 一律拒绝，绝不逐字段猜测。读取它需要更新的
    /// 构建或一次迁移，而不是重试。
    SnapshotVersionUnsupported,
    /// 投影 payload 超出了其视图的传输预算。
    ///
    /// 见 `docs/10-performance-budgets-and-transport.md` §3：调用方降级为
    /// 对同一数据的分页 / 窗口化请求。
    ProjectionPayloadTooLarge,
    /// 其他一切情况。细节在 `message` 中，绝不在编码中。
    Internal,
}

impl ErrorCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            ErrorCode::InvalidArgument => "INVALID_ARGUMENT",
            ErrorCode::PermissionDenied => "PERMISSION_DENIED",
            ErrorCode::StaleProposal => "STALE_PROPOSAL",
            ErrorCode::ModelUnavailable => "MODEL_UNAVAILABLE",
            ErrorCode::Backpressure => "BACKPRESSURE",
            ErrorCode::SnapshotCorrupt => "SNAPSHOT_CORRUPT",
            ErrorCode::StaleRevision => "STALE_REVISION",
            ErrorCode::SnapshotVersionUnsupported => "SNAPSHOT_VERSION_UNSUPPORTED",
            ErrorCode::ProjectionPayloadTooLarge => "PROJECTION_PAYLOAD_TOO_LARGE",
            ErrorCode::Internal => "INTERNAL",
        }
    }

    /// UI 在刷新本地视图后，是否可以重试*同一个逻辑请求*，
    /// 还是说该编码对该请求是终局性的。
    ///
    /// 这条分界线是刻意且狭窄的：只有当调用方能依据
    /// 失败本身所指的信息确定性地重建一个有效请求——更新的 `Revision`、更小的页——
    /// 且无需新的权威决定时，编码才是可重试的。任何需要新决定的东西
    /// （新的 proposal 内容、新的能力授予、更新的构建）都必须回到
    /// 用户或规划器那里，否则自动重试循环会
    /// 在一个无法改变的状况上永远空转。
    /// 在一个无法改变的状况上永远空转。
    ///
    /// 它是冻结数据，而非实现可以重新解释的策略；
    /// 重试终局性编码的 UI 已超出契约。
    ///
    /// | 编码 | 可重试 | 原因 |
    /// | --- | --- | --- |
    /// | `INVALID_ARGUMENT` | 否 | 校验是确定性的；同一请求会再次失败 |
    /// | `PERMISSION_DENIED` | 否 | 能力授予不会因等待而出现 |
    /// | `STALE_PROPOSAL` | 否 | proposal 绑定于 `base_tick`/`context_hash`；重发即重新裁决，自动重试会打转（`docs/05` §6.2） |
    /// | `MODEL_UNAVAILABLE` | 是 | 后端故障是暂时的；恢复后再重试 |
    /// | `BACKPRESSURE` | 是 | 模拟是落后，而非出错；稍后或放慢后重试 |
    /// | `SNAPSHOT_CORRUPT` | 否 | 重读同一批字节会再次失败；恢复方式是回退到上一个已验证的 generation，而非重试（`docs/10` §2.3） |
    /// | `STALE_REVISION` | 是 | 已记录的路径是“刷新，然后以新的 `expected_revision` 重试该命令”（`docs/05` §6.1） |
    /// | `SNAPSHOT_VERSION_UNSUPPORTED` | 否 | 需要更新的构建或迁移，而不是时间（`docs/10` §2.4） |
    /// | `PROJECTION_PAYLOAD_TOO_LARGE` | 是 | 已记录的回落方式是对同一数据的分页 / 窗口化请求（`docs/10` §3） |
    /// | `INTERNAL` | 否 | 按构造即未分类：盲目重试就是猜测，因此 UI 将其呈现出来 |
    pub const fn is_retryable(self) -> bool {
        match self {
            ErrorCode::ModelUnavailable
            | ErrorCode::Backpressure
            | ErrorCode::StaleRevision
            | ErrorCode::ProjectionPayloadTooLarge => true,
            ErrorCode::InvalidArgument
            | ErrorCode::PermissionDenied
            | ErrorCode::StaleProposal
            | ErrorCode::SnapshotCorrupt
            | ErrorCode::SnapshotVersionUnsupported
            | ErrorCode::Internal => false,
        }
    }
}

/// 跨进程边界返回的唯一错误形状。
///
/// `correlation_id` 让用户可见的故障能追溯回一条日志记录；
/// 它始终存在，嵌套成因中也一样。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ApiError {
    pub code: ErrorCode,
    pub message: String,
    pub correlation_id: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub details: Option<serde_json::Value>,
}

impl ApiError {
    pub fn new(
        code: ErrorCode,
        message: impl Into<String>,
        correlation_id: impl Into<String>,
    ) -> Self {
        ApiError {
            code,
            message: message.into(),
            correlation_id: correlation_id.into(),
            details: None,
        }
    }

    pub fn invalid_argument(message: impl Into<String>, correlation_id: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidArgument, message, correlation_id)
    }

    pub fn internal(message: impl Into<String>, correlation_id: impl Into<String>) -> Self {
        Self::new(ErrorCode::Internal, message, correlation_id)
    }

    pub fn with_details(mut self, details: serde_json::Value) -> Self {
        self.details = Some(details);
        self
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} [{}]: {}",
            self.code.as_str(),
            self.correlation_id,
            self.message
        )
    }
}

impl std::error::Error for ApiError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_serialize_as_wire_values() {
        let json = serde_json::to_string(&ErrorCode::StaleProposal).expect("serialize");
        assert_eq!(json, "\"STALE_PROPOSAL\"");
        let json = serde_json::to_string(&ErrorCode::InvalidArgument).expect("serialize");
        assert_eq!(json, "\"INVALID_ARGUMENT\"");
    }

    #[test]
    fn api_error_omits_absent_details() {
        let err = ApiError::invalid_argument("bad view_mode", "corr-1");
        let value = serde_json::to_value(&err).expect("serialize");
        assert!(value.get("details").is_none());
        assert_eq!(value["code"], "INVALID_ARGUMENT");
        assert_eq!(value["correlation_id"], "corr-1");
    }

    #[test]
    fn display_carries_code_and_correlation_id() {
        let err = ApiError::new(ErrorCode::Backpressure, "tick budget exceeded", "corr-9");
        let text = err.to_string();
        assert!(text.contains("BACKPRESSURE"));
        assert!(text.contains("corr-9"));
    }

    /// 每个编码及其冻结的线上字符串，按声明顺序排列。本表
    /// 是 `packages/contracts/src/contract.test.ts` 中 `FROZEN_ERROR_CODES`
    /// 在 Rust 侧的孪生体：线上词汇只能由人有意地
    /// 同时修改两份列表时才会改变。
    const FROZEN_WIRE_CODES: [(ErrorCode, &str); 10] = [
        (ErrorCode::InvalidArgument, "INVALID_ARGUMENT"),
        (ErrorCode::PermissionDenied, "PERMISSION_DENIED"),
        (ErrorCode::StaleProposal, "STALE_PROPOSAL"),
        (ErrorCode::ModelUnavailable, "MODEL_UNAVAILABLE"),
        (ErrorCode::Backpressure, "BACKPRESSURE"),
        (ErrorCode::SnapshotCorrupt, "SNAPSHOT_CORRUPT"),
        (ErrorCode::StaleRevision, "STALE_REVISION"),
        (
            ErrorCode::SnapshotVersionUnsupported,
            "SNAPSHOT_VERSION_UNSUPPORTED",
        ),
        (
            ErrorCode::ProjectionPayloadTooLarge,
            "PROJECTION_PAYLOAD_TOO_LARGE",
        ),
        (ErrorCode::Internal, "INTERNAL"),
    ];

    #[test]
    fn every_code_has_one_distinct_frozen_wire_string() {
        assert_eq!(FROZEN_WIRE_CODES.len(), 10, "the vocabulary has ten codes");
        for (code, wire) in FROZEN_WIRE_CODES {
            assert_eq!(code.as_str(), wire, "as_str() for {code:?}");
            let json = serde_json::to_string(&code).expect("serialize");
            assert_eq!(json, format!("\"{wire}\""), "serde wire value for {code:?}");
        }
        let mut wires: Vec<&str> = FROZEN_WIRE_CODES.iter().map(|(_, wire)| *wire).collect();
        wires.sort_unstable();
        wires.dedup();
        assert_eq!(wires.len(), 10, "no two codes may share a wire string");
    }

    #[test]
    fn wire_strings_round_trip_back_to_their_variant() {
        // UI 会把这些字符串发回来；`as_str` 或 serde
        // 重命名中的一处笔误，就会把被接受的请求变成解析失败。
        for (code, wire) in FROZEN_WIRE_CODES {
            let parsed: ErrorCode =
                serde_json::from_value(serde_json::Value::String(wire.to_owned()))
                    .expect("deserialize");
            assert_eq!(parsed, code, "{wire} must parse back to {code:?}");
        }
    }

    #[test]
    fn retry_classification_is_frozen() {
        // 可重试与终局必须划分全部十个编码：`is_retryable` 文档中的表
        // 与这条断言必须同步变动。
        let retryable = [
            ErrorCode::ModelUnavailable,
            ErrorCode::Backpressure,
            ErrorCode::StaleRevision,
            ErrorCode::ProjectionPayloadTooLarge,
        ];
        for (code, _) in FROZEN_WIRE_CODES {
            assert_eq!(
                code.is_retryable(),
                retryable.contains(&code),
                "is_retryable() for {code:?}"
            );
        }
        assert_eq!(
            FROZEN_WIRE_CODES
                .iter()
                .filter(|(code, _)| code.is_retryable())
                .count(),
            retryable.len(),
            "four of the ten codes are retryable after a refresh"
        );
    }
}
