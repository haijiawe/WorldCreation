//! CAP-095 的清单侧：解析不可信的 plugin 声明而不触碰文件系统，
//! 为输入的每一维设界，并拒绝声明权限比宿主
//! 授予该 plugin 的范围更宽的清单。

use agent_runtime::{
    Capability, CapabilityGrant, FsScope, MANIFEST_SCHEMA_VERSION, MAX_MANIFEST_BYTES,
    MAX_MANIFEST_PERMISSIONS, MAX_NESTING_DEPTH, MAX_PERMISSION_HOSTS, MAX_PLUGIN_ID_BYTES,
    MAX_PLUGIN_NAME_BYTES, MAX_PLUGIN_VERSION_BYTES, MAX_STRING_BYTES, ManifestErrorCode,
    PluginManifest, PluginRegistry,
};

/// plugin 所能交付的最小清单。
const MINIMAL: &str = r#"{
  "schema_version": 1,
  "id": "fetch_issue",
  "name": "Fetch Issue",
  "version": "0.1.0",
  "permissions": []
}"#;

fn manifest_with_permissions(permissions: &str) -> String {
    format!(
        r#"{{
  "schema_version": 1,
  "id": "fetch_issue",
  "name": "Fetch Issue",
  "version": "0.1.0",
  "permissions": {permissions}
}}"#
    )
}

fn code(text: &str) -> ManifestErrorCode {
    PluginManifest::parse_str(text)
        .expect_err("this manifest must be refused")
        .code()
}

/// 格式良好的清单能被解析，其每个字段都能在它将要用于
/// 审计记录的往返中保持不变。解析是纯函数：同样的字节给出同样的清单，两次皆然。
#[test]
fn a_well_formed_manifest_parses_and_round_trips() {
    let manifest = PluginManifest::parse_str(MINIMAL).expect("the minimal manifest is valid");
    assert_eq!(manifest.schema_version(), MANIFEST_SCHEMA_VERSION);
    assert_eq!(manifest.id(), "fetch_issue");
    assert_eq!(manifest.name(), "Fetch Issue");
    assert_eq!(manifest.version(), "0.1.0");
    assert!(manifest.capabilities().is_empty());

    // 确定性：解析两次得到相同的规范文本。
    let again = PluginManifest::parse_str(MINIMAL).expect("valid");
    assert_eq!(manifest.to_json_string(), again.to_json_string());
    // 并且该规范文本解析回同一份清单。
    let reparsed =
        PluginManifest::parse_str(&manifest.to_json_string()).expect("canonical text parses");
    assert_eq!(reparsed.to_json_string(), manifest.to_json_string());

    // 权限连同其规范形式一起保留。
    let with_network = PluginManifest::parse_str(&manifest_with_permissions(
        r#"[{"capability":"network","hosts":["API.GitHub.com","example.com"]}]"#,
    ))
    .expect("valid manifest");
    assert_eq!(with_network.capabilities().len(), 1);
    match &with_network.capabilities().entries()[0] {
        Capability::Network { hosts } => {
            assert_eq!(
                hosts,
                &vec!["api.github.com".to_owned(), "example.com".to_owned()]
            );
        }
        other => panic!("expected a network capability, found {other:?}"),
    }
}

/// 非 UTF-8 字节在任何 JSON 处理之前就被拒绝，因此坏编码无法抵达
/// 解析器，也无法产出解析了一半的清单。
#[test]
fn non_utf8_bytes_are_refused() {
    let mut bytes = MINIMAL.as_bytes().to_vec();
    bytes.push(0xff);
    assert_eq!(
        PluginManifest::parse(&bytes).expect_err("not UTF-8").code(),
        ManifestErrorCode::NotUtf8
    );

    // 中间孤立的续接字节同样被拒绝。
    let mut spliced = MINIMAL.as_bytes().to_vec();
    spliced.insert(10, 0x80);
    assert_eq!(
        PluginManifest::parse(&spliced)
            .expect_err("not UTF-8")
            .code(),
        ManifestErrorCode::NotUtf8
    );
}

/// 字节上限在解码之前检查，因此超大的 payload 只需一次长度比较，
/// 而不是一次分配再加一次解析。
#[test]
fn an_oversized_manifest_is_refused_before_decoding() {
    let mut huge = MINIMAL.as_bytes().to_vec();
    huge.resize(MAX_MANIFEST_BYTES + 1, b' ');
    assert_eq!(
        PluginManifest::parse(&huge)
            .expect_err("over the size bound")
            .code(),
        ManifestErrorCode::TooLarge
    );

    // 恰好等于上限可以过大小闸门。填充是尾部空白，JSON
    // 允许它，所以这份清单被接受——要点是上限取闭，而不是在限制方向上
    // 差一。
    let mut at_bound = MINIMAL.as_bytes().to_vec();
    assert!(at_bound.len() < MAX_MANIFEST_BYTES);
    at_bound.resize(MAX_MANIFEST_BYTES, b' ');
    match PluginManifest::parse(&at_bound) {
        Ok(manifest) => assert_eq!(manifest.id(), "fetch_issue"),
        Err(error) => assert_ne!(
            error.code(),
            ManifestErrorCode::TooLarge,
            "a manifest at the bound must not be refused as oversized"
        ),
    }
}

/// 深层嵌套以其专属错误码被拒绝，且发生在逐字段遍历该值之前。该上限
/// 是 crate 共享的 [`MAX_NESTING_DEPTH`]，因此 plugin 无法挑选比运行时
/// 其余部分更深的限制。
#[test]
fn deep_nesting_is_refused_with_a_bound() {
    let mut nested = String::new();
    for _ in 0..(MAX_NESTING_DEPTH + 4) {
        nested.push('[');
    }
    for _ in 0..(MAX_NESTING_DEPTH + 4) {
        nested.push(']');
    }
    assert_eq!(
        PluginManifest::parse_str(&nested)
            .expect_err("too deep")
            .code(),
        ManifestErrorCode::TooDeep
    );

    // 荒唐的嵌套也不得撑爆栈：无论哪个错误码胜出，它都被拒绝。
    let mut absurd = String::new();
    for _ in 0..400 {
        absurd.push('[');
    }
    for _ in 0..400 {
        absurd.push(']');
    }
    let error = PluginManifest::parse_str(&absurd).expect_err("absurd nesting");
    assert!(
        matches!(
            error.code(),
            ManifestErrorCode::TooDeep | ManifestErrorCode::Malformed
        ),
        "found {:?}",
        error.code()
    );
}

/// 过长字符串以 crate 共享的字符串上界被拒绝，因此清单无法把一兆字节文本
/// 偷塞过 `name` 字段。
#[test]
fn an_over_long_string_is_refused_with_a_bound() {
    let long_name = "a".repeat(MAX_STRING_BYTES + 1);
    let text = format!(
        r#"{{"schema_version":1,"id":"p","name":"{long_name}","version":"0.1.0","permissions":[]}}"#
    );
    assert_eq!(
        PluginManifest::parse_str(&text)
            .expect_err("over the string bound")
            .code(),
        ManifestErrorCode::StringTooLong
    );

    // 更窄的逐字段上限同样生效：一个在通用上限内但超出
    // 字段上限的名字按无效名字被拒绝，而不是被静默截断。
    let medium = "a".repeat(MAX_PLUGIN_NAME_BYTES + 1);
    let text = format!(
        r#"{{"schema_version":1,"id":"p","name":"{medium}","version":"0.1.0","permissions":[]}}"#
    );
    assert_eq!(code(&text), ManifestErrorCode::InvalidName);
}

/// 清单是封闭 schema：未知键被拒绝而非忽略，因此某个字段
/// looks authoritative (`"sandbox": false`, `"network": "all"`) cannot sit in the file while the
/// 解析器会不声不响地把它丢掉。
#[test]
fn unknown_fields_are_refused_not_ignored() {
    let text = r#"{
      "schema_version": 1,
      "id": "p",
      "name": "P",
      "version": "0.1.0",
      "permissions": [],
      "sandbox": false
    }"#;
    assert_eq!(code(text), ManifestErrorCode::UnknownField);

    // 真键的近似拼写也算未知，因此一个笔误无法悄悄关掉某项权限。
    let typo = r#"{
      "schema_version": 1,
      "id": "p",
      "name": "P",
      "version": "0.1.0",
      "permission": []
    }"#;
    assert_eq!(code(typo), ManifestErrorCode::UnknownField);

    // 拒绝会点名出错的键（经清洗），因此消息不会携带来自输入的
    // 控制字符。
    let error = PluginManifest::parse_str(text).expect_err("unknown key");
    let detail = error.detail().expect("an unknown field carries a detail");
    assert!(detail.contains("sandbox"), "detail was {detail:?}");
}

/// 每个必填字段都必须存在，schema 版本也不是可选的：来自
/// 更旧或更新格式的清单不得被猜测。
///
/// `permissions` is deliberately *not* in that list: a plugin that declares nothing is legal, and
/// 于是它一项能力也不持有。
#[test]
fn missing_fields_and_unsupported_versions_are_refused() {
    for text in [
        r#"{"id":"p","name":"P","version":"0.1.0","permissions":[]}"#,
        r#"{"schema_version":1,"name":"P","version":"0.1.0","permissions":[]}"#,
        r#"{"schema_version":1,"id":"p","version":"0.1.0","permissions":[]}"#,
        r#"{"schema_version":1,"id":"p","name":"P","permissions":[]}"#,
    ] {
        assert_eq!(code(text), ManifestErrorCode::MissingField, "for {text}");
    }

    // 没有权限键：被接受，该 plugin 什么都不声明。
    let silent = r#"{"schema_version":1,"id":"p","name":"P","version":"0.1.0"}"#;
    let manifest = PluginManifest::parse_str(silent).expect("permissions are optional");
    assert!(manifest.capabilities().is_empty());

    for version in ["0", "2", "99"] {
        let text = format!(
            r#"{{"schema_version":{version},"id":"p","name":"P","version":"0.1.0","permissions":[]}}"#
        );
        assert_eq!(
            code(&text),
            ManifestErrorCode::UnsupportedSchemaVersion,
            "for schema_version {version}"
        );
    }
}

/// The identifier is what the registry keys on, so it is the strictest field: snake_case, bounded,
/// 而且足够严格，使 id 无法携带路径或展示字符串。
#[test]
fn the_plugin_id_must_be_a_bounded_snake_case_identifier() {
    for id in [
        "",
        "Fetch Issue",
        "fetch-issue",
        "fetchIssue",
        "fetch.issue",
        "fetch/issue",
        "../escape",
        "fetch issue",
        "9lives",
    ] {
        let text = format!(
            r#"{{"schema_version":1,"id":"{id}","name":"P","version":"0.1.0","permissions":[]}}"#
        );
        assert_eq!(code(&text), ManifestErrorCode::InvalidId, "for id {id:?}");
    }

    let long_id = "a".repeat(MAX_PLUGIN_ID_BYTES + 1);
    let text = format!(
        r#"{{"schema_version":1,"id":"{long_id}","name":"P","version":"0.1.0","permissions":[]}}"#
    );
    assert_eq!(code(&text), ManifestErrorCode::InvalidId);

    // 普通标识符被接受。
    let text = r#"{"schema_version":1,"id":"fetch_issue_2","name":"P","version":"0.1.0","permissions":[]}"#;
    PluginManifest::parse_str(text).expect("a snake_case id is valid");
}

/// 版本是朴素的 `MAJOR.MINOR.PATCH`：没有预发布标签、没有构建元数据、没有范围。
/// 任何解析器可能自行解释的东西都被拒绝，而不是被半懂不懂地接受。
#[test]
fn the_version_must_be_a_plain_semver_triple() {
    for version in [
        "",
        "1",
        "1.0",
        "1.0.0.0",
        "v1.0.0",
        "1.0.0-alpha",
        "1.0.0+build",
        "1.0.x",
        " 1.0.0",
        "-1.0.0",
        "1.-1.0",
        "99999999999.0.0",
    ] {
        let text = format!(
            r#"{{"schema_version":1,"id":"p","name":"P","version":"{version}","permissions":[]}}"#
        );
        assert_eq!(
            code(&text),
            ManifestErrorCode::InvalidVersion,
            "for version {version:?}"
        );
    }

    let long_version = "1".repeat(MAX_PLUGIN_VERSION_BYTES + 1);
    let text = format!(
        r#"{{"schema_version":1,"id":"p","name":"P","version":"{long_version}","permissions":[]}}"#
    );
    assert_eq!(code(&text), ManifestErrorCode::InvalidVersion);

    for version in ["0.0.0", "1.0.0", "01.002.0003"] {
        let text = format!(
            r#"{{"schema_version":1,"id":"p","name":"P","version":"{version}","permissions":[]}}"#
        );
        PluginManifest::parse_str(&text).expect(version);
    }
}

/// 展示名是自由文本但不是任意字节：它必须非空、有界，且不含
/// 会破坏单行审计记录的控制字符。
#[test]
fn the_display_name_is_bounded_and_control_free() {
    let text = r#"{"schema_version":1,"id":"p","name":"","version":"0.1.0","permissions":[]}"#;
    assert_eq!(code(text), ManifestErrorCode::InvalidName);

    let text = format!(
        r#"{{"schema_version":1,"id":"p","name":"{}","version":"0.1.0","permissions":[]}}"#,
        "a".repeat(MAX_PLUGIN_NAME_BYTES + 1)
    );
    assert_eq!(code(&text), ManifestErrorCode::InvalidName);

    // 控制字符被拒绝。下面的字符串是 JSON 转义，因此抵达解析器的是
    // is a real newline / tab / NUL inside the name rather than invalid JSON.
    for name in [
        "line\\nbreak",
        "tab\\there",
        "nul\\u0000here",
        "bell\\u0007",
    ] {
        let text = format!(
            r#"{{"schema_version":1,"id":"p","name":"{name}","version":"0.1.0","permissions":[]}}"#
        );
        assert_eq!(code(&text), ManifestErrorCode::InvalidName, "for {name:?}");
    }

    // 非 ASCII 展示文本无妨：那是名字，不是标识符。
    let text =
        r#"{"schema_version":1,"id":"p","name":"抓取 Issue","version":"0.1.0","permissions":[]}"#;
    PluginManifest::parse_str(text).expect("a Unicode display name is allowed");
}

/// 权限列表是封闭词表、有数量上限，且每项都有形状。一个
/// manifest cannot invent a permission (`"capability": "everything"`), nor smuggle a host list into
/// 会忽略它的权限。
#[test]
fn the_permission_list_is_a_bounded_closed_vocabulary() {
    // 一项超出数量上限。数量在解释各项之前检查，因此
    // 调用方看到的是这个错误码，而不是列表内部重复的抱怨。
    let mut entries: Vec<String> = Vec::new();
    for index in 0..=MAX_MANIFEST_PERMISSIONS {
        entries.push(format!(
            r#"{{"capability":"network","hosts":["h{index}.example.com"]}}"#
        ));
    }
    let text = manifest_with_permissions(&format!("[{}]", entries.join(",")));
    assert_eq!(code(&text), ManifestErrorCode::TooManyPermissions);

    // 未知能力名被拒绝。
    let text = manifest_with_permissions(r#"[{"capability":"everything"}]"#);
    assert_eq!(code(&text), ManifestErrorCode::UnknownPermission);
    let text = manifest_with_permissions(r#"[{"capability":"Network","hosts":["a.example.com"]}]"#);
    assert_eq!(code(&text), ManifestErrorCode::UnknownPermission);

    // 权限项也是封闭对象。
    let text = manifest_with_permissions(r#"[{"capability":"process","sandbox":false}]"#);
    assert_eq!(code(&text), ManifestErrorCode::UnknownField);
    // `process` 不再接受其他字段，因此裸项就是合法形式。
    let text = manifest_with_permissions(r#"[{"capability":"process"}]"#);
    PluginManifest::parse_str(&text).expect("a bare process permission is valid");

    // 给没有宿主的能力加宿主列表会被拒绝，而不是忽略。
    let text = manifest_with_permissions(r#"[{"capability":"process","hosts":["a.example.com"]}]"#);
    assert_eq!(code(&text), ManifestErrorCode::UnknownField);
}

/// 声明的网络权限必须按 CAP-094 的同一套规则点出真实宿主，因此
/// manifest cannot declare a wildcard, an IP literal, a local name, a URL, or userinfo.
#[test]
fn a_declared_host_must_be_a_plain_host() {
    for host in [
        "*.example.com",
        "*",
        "127.0.0.1",
        "0x7f.0.0.1",
        "localhost",
        "exämple.com",
        "https://example.com",
        "example.com/path",
        "user@example.com",
        "",
        ".example.com",
    ] {
        let text = manifest_with_permissions(&format!(
            r#"[{{"capability":"network","hosts":["{host}"]}}]"#
        ));
        assert_eq!(
            code(&text),
            ManifestErrorCode::InvalidHost,
            "for host {host:?}"
        );
    }

    // 每项权限的宿主数量上限。
    let hosts: Vec<String> = (0..=MAX_PERMISSION_HOSTS)
        .map(|index| format!(r#""h{index}.example.com""#))
        .collect();
    let text = manifest_with_permissions(&format!(
        r#"[{{"capability":"network","hosts":[{}]}}]"#,
        hosts.join(",")
    ));
    assert_eq!(code(&text), ManifestErrorCode::TooManyHosts);

    // 空宿主列表不是“任意宿主”：它什么都没点名，并被报为缺失字段，
    // 因为列表存在却不含宿主。
    let text = manifest_with_permissions(r#"[{"capability":"network","hosts":[]}]"#);
    assert_eq!(code(&text), ManifestErrorCode::MissingField);
}

/// 文件系统 scope 是只有两个值的封闭词表，未知值被拒绝，
/// 而不是被映射到最接近的已知 scope。
#[test]
fn the_filesystem_scope_is_a_closed_vocabulary() {
    for scope in ["scratch", "asset_read"] {
        let text = manifest_with_permissions(&format!(
            r#"[{{"capability":"filesystem","scope":"{scope}"}}]"#
        ));
        let manifest = PluginManifest::parse_str(&text).expect(scope);
        assert_eq!(manifest.capabilities().len(), 1);
    }

    for scope in ["world_write", "scratch ", "Scratch", "", "asset"] {
        let text = manifest_with_permissions(&format!(
            r#"[{{"capability":"filesystem","scope":"{scope}"}}]"#
        ));
        assert_eq!(
            code(&text),
            ManifestErrorCode::InvalidScope,
            "for scope {scope:?}"
        );
    }

    // 缺失 scope 是形状错误，不是默认值。
    let text = manifest_with_permissions(r#"[{"capability":"filesystem"}]"#);
    assert_eq!(code(&text), ManifestErrorCode::MissingField);
}

/// JSON 本身必须是对象且值类型正确。顶层数组、把字符串
/// 当版本的数字位置、以及用对象代替数组的 permissions，全部被拒绝。
#[test]
fn the_shape_of_the_document_is_enforced() {
    assert_eq!(code("[]"), ManifestErrorCode::Malformed);
    assert_eq!(code("\"manifest\""), ManifestErrorCode::Malformed);
    assert_eq!(code("null"), ManifestErrorCode::Malformed);
    assert_eq!(code(""), ManifestErrorCode::Malformed);
    assert_eq!(code("not json at all"), ManifestErrorCode::Malformed);

    let text = r#"{"schema_version":"1","id":"p","name":"P","version":"0.1.0","permissions":[]}"#;
    assert_eq!(code(text), ManifestErrorCode::Malformed);

    let text = r#"{"schema_version":1,"id":"p","name":"P","version":"0.1.0","permissions":{}}"#;
    assert_eq!(code(text), ManifestErrorCode::Malformed);

    let text = r#"{"schema_version":1,"id":"p","name":"P","version":"0.1.0","permissions":[]}"#;
    PluginManifest::parse_str(text).expect("the exact minimal shape is valid");
}

/// 注册表拒绝索要超过宿主授予的清单，并拒绝整个
/// plugin：一个权限列表写得比它实际能做的更多的半装 plugin，会是
/// 审计记录里的谎言。
#[test]
fn a_manifest_wider_than_the_grant_is_refused_whole() {
    let grant = CapabilityGrant::deny_all()
        .allow_host("api.github.com")
        .expect("valid rule")
        .allow_scope(FsScope::Scratch);

    let mut registry = PluginRegistry::new(grant);
    assert!(registry.is_empty());

    let too_wide = plugin(
        "fetch_issue",
        r#"[{"capability":"network","hosts":["api.github.com","evil.example"]}]"#,
    );
    let error = registry
        .register(too_wide)
        .expect_err("evil.example is not granted");
    assert_eq!(error.code(), ManifestErrorCode::PermissionNotGranted);
    assert!(registry.is_empty(), "no partial registration");
    assert!(!registry.is_registered("fetch_issue"));

    // 任何默认授予都拒绝 Process。
    let shell = plugin("run_shell", r#"[{"capability":"process"}]"#);
    assert_eq!(
        registry
            .register(shell)
            .expect_err("process not granted")
            .code(),
        ManifestErrorCode::PermissionNotGranted
    );

    // 授予范围内的清单被接受，其有效权限就是声明集。
    let allowed = plugin(
        "fetch_issue",
        r#"[{"capability":"network","hosts":["api.github.com"]},{"capability":"filesystem","scope":"scratch"}]"#,
    );
    registry.register(allowed).expect("inside the grant");
    assert!(registry.is_registered("fetch_issue"));
    assert_eq!(registry.len(), 1);
    let effective = registry
        .effective_permissions("fetch_issue")
        .expect("registered");
    assert_eq!(effective.len(), 2);
}

/// 两个 plugin 相互独立：一个被拒绝不改变另一个的权限，
/// 注册第二个也不放宽或收窄第一个。
#[test]
fn two_plugins_do_not_change_each_others_permissions() {
    let grant = CapabilityGrant::deny_all()
        .allow_host("api.github.com")
        .expect("valid rule")
        .allow_scope(FsScope::Scratch)
        .allow_scope(FsScope::AssetRead);

    let mut registry = PluginRegistry::new(grant);
    let first = plugin(
        "fetch_issue",
        r#"[{"capability":"network","hosts":["api.github.com"]}]"#,
    );
    registry.register(first).expect("inside the grant");
    let before = registry
        .effective_permissions("fetch_issue")
        .expect("registered")
        .clone();

    // 第二个 plugin 索要授予所拒绝的东西。
    let greedy = plugin("run_shell", r#"[{"capability":"process"}]"#);
    assert!(registry.register(greedy).is_err());

    let after = registry
        .effective_permissions("fetch_issue")
        .expect("still registered")
        .clone();
    assert_eq!(before, after, "a refused neighbour changed nothing");

    // 第三个 plugin 以不同权限集被并行接纳，不发生合并。
    let writer = plugin(
        "write_note",
        r#"[{"capability":"filesystem","scope":"asset_read"}]"#,
    );
    registry.register(writer).expect("inside the grant");
    assert_eq!(registry.len(), 2);
    assert_eq!(
        registry
            .effective_permissions("fetch_issue")
            .expect("registered"),
        &before
    );
    assert_eq!(
        registry
            .effective_permissions("write_note")
            .expect("registered")
            .len(),
        1
    );

    // id 可按稳定顺序枚举。
    let ids: Vec<&str> = registry.ids().collect();
    assert_eq!(ids, vec!["fetch_issue", "write_note"]);
}

/// 同 id 的两份清单不能共存：注册表以 id 为键，因此第二份会被拒绝。
/// refused rather than replacing the first (a silent replacement would swap the permissions under
/// a name the host already trusted).
#[test]
fn a_duplicate_plugin_id_is_refused() {
    let grant = CapabilityGrant::deny_all()
        .allow_host("api.github.com")
        .expect("valid rule");
    let mut registry = PluginRegistry::new(grant);

    registry
        .register(plugin(
            "fetch_issue",
            r#"[{"capability":"network","hosts":["api.github.com"]}]"#,
        ))
        .expect("first registration");
    let error = registry
        .register(plugin(
            "fetch_issue",
            r#"[{"capability":"network","hosts":["api.github.com"]}]"#,
        ))
        .expect_err("the id is taken");
    assert_eq!(error.code(), ManifestErrorCode::DuplicatePluginId);
    assert_eq!(registry.len(), 1);
}

/// 注册表可以在一步内解析并注册，且被拒绝的文本让注册表
/// 保持原样。
#[test]
fn register_bytes_is_all_or_nothing() {
    let grant = CapabilityGrant::deny_all()
        .allow_host("api.github.com")
        .expect("valid rule");
    let mut registry = PluginRegistry::new(grant);

    assert_eq!(
        registry
            .register_bytes(b"{\"schema_version\":1}")
            .expect_err("malformed")
            .code(),
        ManifestErrorCode::MissingField
    );
    assert!(registry.is_empty());

    registry
        .register_bytes(
            manifest_with_permissions(r#"[{"capability":"network","hosts":["api.github.com"]}]"#)
                .as_bytes(),
        )
        .expect("valid manifest inside the grant");
    assert_eq!(registry.len(), 1);
}

/// Every manifest error code is a distinct stable `manifest_*` spelling, and the detail is bounded
/// 并且不含控制字符，因此无法破坏它被写入的那条审计记录。
#[test]
fn manifest_error_codes_are_closed_stable_and_bounded() {
    let mut spellings: Vec<&'static str> = ManifestErrorCode::ALL
        .iter()
        .map(|code| code.as_str())
        .collect();
    let total = spellings.len();
    spellings.sort_unstable();
    spellings.dedup();
    assert_eq!(spellings.len(), total, "codes must be distinct");
    for spelling in &spellings {
        assert!(spelling.starts_with("manifest_"), "{spelling}");
    }

    // 长到值得关注的 detail 会在字符边界上被截断。
    let long_key = "k".repeat(200);
    let text = format!(
        r#"{{"schema_version":1,"id":"p","name":"P","version":"0.1.0","permissions":[],"{long_key}":0}}"#
    );
    let error = PluginManifest::parse_str(&text).expect_err("unknown key");
    let detail = error.detail().expect("detail");
    assert!(
        detail.len() <= agent_runtime::plugin::MAX_ERROR_DETAIL_BYTES,
        "detail is {} bytes",
        detail.len()
    );

    // 键中的控制字符无法原样进入 detail。
    let text = "{\"schema_version\":1,\"id\":\"p\",\"name\":\"P\",\"version\":\"0.1.0\",\"permissions\":[],\"bad\\u0007key\":0}";
    let error = PluginManifest::parse_str(text).expect_err("unknown key");
    let detail = error.detail().expect("detail");
    assert!(
        !detail.chars().any(char::is_control),
        "detail was {detail:?}"
    );
}

fn plugin(id: &str, permissions: &str) -> PluginManifest {
    let text = format!(
        r#"{{
  "schema_version": 1,
  "id": "{id}",
  "name": "Plugin {id}",
  "version": "0.1.0",
  "permissions": {permissions}
}}"#
    );
    PluginManifest::parse_str(&text).expect("test manifest must be valid")
}

/// 声明同一能力两次的清单被拒绝：否则审计记录会
/// 为同一声明显示两条条目。
#[test]
fn a_duplicate_permission_is_refused() {
    let text = manifest_with_permissions(
        r#"[{"capability":"filesystem","scope":"scratch"},{"capability":"filesystem","scope":"scratch"}]"#,
    );
    assert_eq!(code(&text), ManifestErrorCode::DuplicatePermission);

    // 这两个 scope 是不同的权限，两者都被允许。
    let text = manifest_with_permissions(
        r#"[{"capability":"filesystem","scope":"scratch"},{"capability":"filesystem","scope":"asset_read"}]"#,
    );
    let manifest = PluginManifest::parse_str(&text).expect("two scopes");
    assert_eq!(manifest.capabilities().len(), 2);
}

/// `CapabilitySet` 拒绝的能力声明会以清单自己的封闭
/// 错误码呈现，而不是泄漏出来的 `CapabilityError` 别名。
#[test]
fn capability_errors_are_mapped_to_manifest_codes() {
    // 清单上限与 capability-set 上限故意取同一数字：清单
    // 报告自己的字段，而不是下游强加的限额。
    assert_eq!(
        MAX_MANIFEST_PERMISSIONS,
        agent_runtime::MAX_CAPABILITIES_PER_TOOL
    );

    let many_permissions: Vec<String> = (0..=MAX_MANIFEST_PERMISSIONS)
        .map(|_| r#"{"capability":"filesystem","scope":"scratch"}"#.to_owned())
        .collect();
    let text = manifest_with_permissions(&format!("[{}]", many_permissions.join(",")));
    assert_eq!(code(&text), ManifestErrorCode::TooManyPermissions);

    // 在数量上限内，过宽的声明属于重复。
    let doubled =
        manifest_with_permissions(r#"[{"capability":"process"},{"capability":"process"}]"#);
    assert_eq!(code(&doubled), ManifestErrorCode::DuplicatePermission);

    // 形状良好的权限中的无效宿主保留自己的错误码。
    let bad_host = manifest_with_permissions(r#"[{"capability":"network","hosts":["127.0.0.1"]}]"#);
    assert_eq!(code(&bad_host), ManifestErrorCode::InvalidHost);
}
