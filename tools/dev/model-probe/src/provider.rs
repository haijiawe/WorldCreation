//! Which model endpoint a run talks to, and how the probe opens it.
//!
//! The probe itself never speaks HTTP: [`Ports::open`] returns one
//! [`model_client::ModelPort`], and every measured call goes through that trait.
//! That is what lets the whole suite run against
//! [`model_client::mock::MockModelPort`] with no socket and no model.
//!
//! Two providers, two tiers: a self-hosted `llama-server` is the **local** tier
//! (in §8's evidence, a CPU-only one at 2138 ms per proposal), and the hosted
//! Messages API is the **cloud** tier. P5 is judged separately for each, because
//! they are different machines.

use std::sync::Arc;

use model_client::ModelPort;
use model_client::anthropic::AnthropicMessagesPort;
use model_client::llama::LlamaServerPort;

use crate::error::ToolError;

/// The environment variable the hosted provider's key is read from.
///
/// Defined once here so the help text, the report and the tests cannot drift
/// apart; `model-client` names the same variable for its own adapter.
pub const API_KEY_ENV: &str = "WORLDCREATION_MODEL_API_KEY";

/// The model channel a run measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Provider {
    /// A self-hosted, OpenAI-compatible `llama-server`.
    Llama,
    /// The hosted Anthropic Messages API.
    Anthropic,
}

impl Provider {
    /// Parses the `--provider` value; case-insensitive, exact otherwise.
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "llama" => Some(Self::Llama),
            "anthropic" => Some(Self::Anthropic),
            _ => None,
        }
    }

    /// The name the report and the CLI use.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Llama => "llama",
            Self::Anthropic => "anthropic",
        }
    }

    /// The P5 tier this provider stands for.
    pub(crate) const fn tier(self) -> Tier {
        match self {
            // Self-hosted: the tier §8 measured at 2138 ms on CPU.
            Self::Llama => Tier::Local,
            // Hosted: the tier the 2000 ms budget is usually quoted for.
            Self::Anthropic => Tier::Cloud,
        }
    }
}

/// A P5 tier: the two answers the probe refuses to merge into one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tier {
    /// CPU / self-hosted (`--provider llama`).
    Local,
    /// Hosted API (`--provider anthropic`).
    Cloud,
}

impl Tier {
    /// The machine-readable name (`"local"` / `"cloud"`).
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Cloud => "cloud",
        }
    }

    /// The name the honest P5 sentence uses when it addresses a human.
    pub(crate) const fn zh_label(self) -> &'static str {
        match self {
            Self::Local => "CPU/本地档",
            Self::Cloud => "云端档",
        }
    }
}

/// Where the measured [`ModelPort`] comes from.
///
/// Production uses [`LivePorts`]; tests substitute a scripted implementation.
pub(crate) trait Ports: Send + Sync {
    /// Opens the port for one run, or explains why this environment cannot.
    fn open(
        &self,
        provider: Provider,
        base_url: &str,
        model: &str,
        timeout_ms: u64,
    ) -> Result<Arc<dyn ModelPort>, ToolError>;
}

/// The real ports: `model-client`'s two adapters.
#[derive(Debug, Clone, Default)]
pub(crate) struct LivePorts {
    /// The key from the environment, if any. Only the hosted provider needs it.
    api_key: Option<String>,
}

impl LivePorts {
    /// Builds the live port factory for `api_key`.
    pub(crate) fn new(api_key: Option<String>) -> Self {
        Self { api_key }
    }
}

impl Ports for LivePorts {
    fn open(
        &self,
        provider: Provider,
        base_url: &str,
        model: &str,
        timeout_ms: u64,
    ) -> Result<Arc<dyn ModelPort>, ToolError> {
        match provider {
            Provider::Llama => {
                // `try_new` validates the URL up front; a base URL that no HTTP
                // client could use is a usage error, not a run of 30 failures.
                let port = LlamaServerPort::try_new(base_url, model).map_err(|error| {
                    ToolError::usage(format!("--base-url is unusable: {error}"))
                })?;
                Ok(Arc::new(port.with_timeout(timeout_ms)))
            }
            Provider::Anthropic => {
                // Checked here, not at the first request: a missing key is an
                // environment error (exit 2), not 30 failed requests (exit 1).
                if self
                    .api_key
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or("")
                    .is_empty()
                {
                    return Err(ToolError::environment(format!(
                        "--provider anthropic needs {API_KEY_ENV} in the environment; it is not set"
                    )));
                }
                let port = AnthropicMessagesPort::new(base_url, model).with_timeout(timeout_ms);
                if !port.has_api_key() {
                    // `AnthropicMessagesPort` reads the variable itself; catching the
                    // divergence here keeps the exit code honest.
                    return Err(ToolError::environment(format!(
                        "--provider anthropic needs {API_KEY_ENV} in the environment; the adapter did not see it"
                    )));
                }
                Ok(Arc::new(port))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_names_round_trip() {
        assert_eq!(Provider::parse("llama"), Some(Provider::Llama));
        assert_eq!(Provider::parse(" Anthropic "), Some(Provider::Anthropic));
        assert_eq!(Provider::parse("openai"), None);
        assert_eq!(Provider::Llama.label(), "llama");
        assert_eq!(Provider::Anthropic.label(), "anthropic");
    }

    #[test]
    fn each_provider_belongs_to_one_tier_only() {
        assert_eq!(Provider::Llama.tier(), Tier::Local);
        assert_eq!(Provider::Anthropic.tier(), Tier::Cloud);
        assert_eq!(Tier::Local.label(), "local");
        assert_eq!(Tier::Cloud.label(), "cloud");
        assert_eq!(Tier::Local.zh_label(), "CPU/本地档");
        assert_eq!(Tier::Cloud.zh_label(), "云端档");
    }

    #[test]
    fn a_llama_port_opens_for_a_valid_local_url() {
        let ports = LivePorts::new(None);
        let port = ports
            .open(Provider::Llama, "http://127.0.0.1:18080", "m", 1_000)
            .expect("a local URL should open");
        let _: Arc<dyn ModelPort> = port;
    }

    /// Opens a port, insisting that it be refused; `expect_err` cannot be used
    /// because the success side is a `dyn ModelPort`, which has no `Debug`.
    fn refusal(provider: Provider, base_url: &str) -> ToolError {
        match LivePorts::new(None).open(provider, base_url, "m", 1_000) {
            Ok(_) => panic!("expected --base-url {base_url} to be refused"),
            Err(error) => error,
        }
    }

    #[test]
    fn an_unusable_base_url_is_a_usage_error() {
        let error = refusal(Provider::Llama, "ftp://127.0.0.1:18080");
        assert_eq!(error.exit(), crate::error::Exit::UsageOrEnvironment);
        assert!(error.message().contains("--base-url"), "{error}");
    }

    #[test]
    fn the_hosted_provider_without_a_key_is_an_environment_error() {
        let error = refusal(Provider::Anthropic, "https://api.anthropic.com");
        assert_eq!(error.exit(), crate::error::Exit::UsageOrEnvironment);
        assert!(error.message().contains(API_KEY_ENV), "{error}");
    }
}
