//! 契约 §4.4 承诺的精确参数向量与 base URL。
//!
//! 这些都是纯函数，因此测试也是纯的：不启动进程、不访问网络、
//! 不读写文件系统。它们钉死的是*顺序*与*精确性*——每个元素都
//! 按序出现，不静默添加也不静默丢弃——因为
//! 一个错误的 `llama.cpp` 标志会导致服务器启动后行为异常。

use std::path::PathBuf;

use model_client::sidecar::{
    DEFAULT_CONTEXT_TOKENS, DEFAULT_HOST, DEFAULT_PORT, DEFAULT_STARTUP_TIMEOUT_MS, SidecarConfig,
};

/// 由 [`SidecarConfig::new`] 构造的配置，即应用了所有默认值。
fn minimal() -> SidecarConfig {
    SidecarConfig::new(
        PathBuf::from(r"C:\tools\llama-server\llama-server.exe"),
        PathBuf::from(r"C:\models\tiny\model.gguf"),
    )
}

/// 契约 §4.4 为上述默认配置钉死的元素向量。
fn minimal_args() -> Vec<String> {
    vec![
        "--model".to_owned(),
        r"C:\models\tiny\model.gguf".to_owned(),
        "--host".to_owned(),
        "127.0.0.1".to_owned(),
        "--port".to_owned(),
        "18080".to_owned(),
        "-c".to_owned(),
        "4096".to_owned(),
        "--no-webui".to_owned(),
    ]
}

#[test]
fn new_applies_the_documented_defaults() {
    let config = minimal();
    assert_eq!(config.host, DEFAULT_HOST);
    assert_eq!(config.port, DEFAULT_PORT);
    assert_eq!(config.context_tokens, DEFAULT_CONTEXT_TOKENS);
    assert_eq!(config.startup_timeout_ms, DEFAULT_STARTUP_TIMEOUT_MS);
    assert_eq!(
        config.gpu_layers, None,
        "no -ngl unless someone asks for GPU layers"
    );
    assert_eq!(
        config.threads, None,
        "no -t unless someone asks for a thread count"
    );
    assert!(
        config.extra_args.is_empty(),
        "no extra arguments by default"
    );
}

#[test]
fn minimal_config_produces_the_exact_argument_vector() {
    assert_eq!(minimal().to_args(), minimal_args());
}

#[test]
fn gpu_layers_and_threads_add_ngl_and_t_in_that_order() {
    let mut config = minimal();
    config.gpu_layers = Some(12);
    config.threads = Some(6);

    let mut expected = minimal_args();
    expected.extend([
        "-ngl".to_owned(),
        "12".to_owned(),
        "-t".to_owned(),
        "6".to_owned(),
    ]);
    assert_eq!(config.to_args(), expected);
}

#[test]
fn extra_args_are_appended_verbatim_and_last() {
    let mut config = minimal();
    config.gpu_layers = Some(0);
    config.extra_args = vec![
        "--jinja".to_owned(),
        "--log-disable".to_owned(),
        "--chat-template".to_owned(),
        "template with spaces".to_owned(),
    ];

    let mut expected = minimal_args();
    expected.extend(["-ngl".to_owned(), "0".to_owned()]);
    expected.extend(config.extra_args.iter().cloned());
    assert_eq!(config.to_args(), expected);
}

#[test]
fn a_model_path_with_a_space_stays_one_unquoted_element() {
    let spaced = r"C:\models\my models\tiny llama.gguf";
    let config = SidecarConfig::new(
        PathBuf::from(r"C:\tools\llama-server\llama-server.exe"),
        PathBuf::from(r"C:\models\my models\tiny llama.gguf"),
    );

    let args = config.to_args();
    assert_eq!(args[0], "--model");
    assert_eq!(
        args[1], spaced,
        "the path must stay a single element; splitting it is the child's job to never do"
    );
    assert_eq!(
        args.len(),
        minimal_args().len(),
        "a space must not create extra elements"
    );
    assert!(
        !args.iter().any(|arg| arg.contains('"')),
        "to_args() is unquoted; quoting is the shell's business, not ours: {args:?}"
    );
}

#[test]
fn base_url_is_host_and_port_only() {
    assert_eq!(minimal().base_url(), "http://127.0.0.1:18080");

    let mut config = minimal();
    config.host = "127.0.0.2".to_owned();
    config.port = 19080;
    assert_eq!(config.base_url(), "http://127.0.0.2:19080");
}
