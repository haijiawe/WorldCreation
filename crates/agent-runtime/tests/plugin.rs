//! CAP-095's manifest half: parsing untrusted plugin declarations without touching the filesystem,
//! bounding every dimension of the input, and refusing a manifest whose declared permissions are
//! wider than what the host granted that plugin.

use agent_runtime::{
    Capability, CapabilityGrant, FsScope, MANIFEST_SCHEMA_VERSION, MAX_MANIFEST_BYTES,
    MAX_MANIFEST_PERMISSIONS, MAX_NESTING_DEPTH, MAX_PERMISSION_HOSTS, MAX_PLUGIN_ID_BYTES,
    MAX_PLUGIN_NAME_BYTES, MAX_PLUGIN_VERSION_BYTES, MAX_STRING_BYTES, ManifestErrorCode,
    PluginManifest, PluginRegistry,
};

/// The smallest manifest a plugin can ship.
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

/// A well-formed manifest parses, and every field survives the round trip it will need for the
/// audit record. Parsing is a pure function: the same bytes give the same manifest, twice.
#[test]
fn a_well_formed_manifest_parses_and_round_trips() {
    let manifest = PluginManifest::parse_str(MINIMAL).expect("the minimal manifest is valid");
    assert_eq!(manifest.schema_version(), MANIFEST_SCHEMA_VERSION);
    assert_eq!(manifest.id(), "fetch_issue");
    assert_eq!(manifest.name(), "Fetch Issue");
    assert_eq!(manifest.version(), "0.1.0");
    assert!(manifest.capabilities().is_empty());

    // Deterministic: parsing twice yields the same canonical text.
    let again = PluginManifest::parse_str(MINIMAL).expect("valid");
    assert_eq!(manifest.to_json_string(), again.to_json_string());
    // And the canonical text parses back to the same manifest.
    let reparsed =
        PluginManifest::parse_str(&manifest.to_json_string()).expect("canonical text parses");
    assert_eq!(reparsed.to_json_string(), manifest.to_json_string());

    // Permissions survive with their canonical form.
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

/// Bytes that are not UTF-8 are refused before any JSON work, so a malformed encoding cannot reach
/// the parser and cannot produce a partially parsed manifest.
#[test]
fn non_utf8_bytes_are_refused() {
    let mut bytes = MINIMAL.as_bytes().to_vec();
    bytes.push(0xff);
    assert_eq!(
        PluginManifest::parse(&bytes).expect_err("not UTF-8").code(),
        ManifestErrorCode::NotUtf8
    );

    // A lone continuation byte in the middle is refused too.
    let mut spliced = MINIMAL.as_bytes().to_vec();
    spliced.insert(10, 0x80);
    assert_eq!(
        PluginManifest::parse(&spliced)
            .expect_err("not UTF-8")
            .code(),
        ManifestErrorCode::NotUtf8
    );
}

/// The byte bound is checked before decoding, so an oversized payload costs one length comparison
/// rather than an allocation followed by a parse.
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

    // Exactly at the bound gets past the size gate. The padding is trailing whitespace, which JSON
    // allows, so this manifest is accepted — the point is that the bound is inclusive and not off by
    // one in the restrictive direction.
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

/// Deep nesting is refused with its own code, before the value is walked field by field. The bound
/// is the crate's shared [`MAX_NESTING_DEPTH`], so a plugin cannot pick a deeper limit than the
/// rest of the runtime.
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

    // Absurd nesting must not blow the stack either: it is refused, whichever code wins.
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

/// An over-long string is refused with the crate's shared string bound, so a manifest cannot smuggle
/// a megabyte of text past a `name` field.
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

    // The narrower per-field bound is applied as well: a name inside the generic bound but over
    // the field bound is refused as an invalid name, not silently truncated.
    let medium = "a".repeat(MAX_PLUGIN_NAME_BYTES + 1);
    let text = format!(
        r#"{{"schema_version":1,"id":"p","name":"{medium}","version":"0.1.0","permissions":[]}}"#
    );
    assert_eq!(code(&text), ManifestErrorCode::InvalidName);
}

/// The manifest is a closed schema: an unknown key is refused rather than ignored, so a field that
/// looks authoritative (`"sandbox": false`, `"network": "all"`) cannot sit in the file while the
/// parser quietly drops it.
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

    // A near-miss of a real key is unknown too, so a typo cannot silently disable a permission.
    let typo = r#"{
      "schema_version": 1,
      "id": "p",
      "name": "P",
      "version": "0.1.0",
      "permission": []
    }"#;
    assert_eq!(code(typo), ManifestErrorCode::UnknownField);

    // The refusal names the offending key, sanitised, so the message cannot carry control
    // characters from the input.
    let error = PluginManifest::parse_str(text).expect_err("unknown key");
    let detail = error.detail().expect("an unknown field carries a detail");
    assert!(detail.contains("sandbox"), "detail was {detail:?}");
}

/// Every required field has to be present, and the schema version is not optional: a manifest from
/// an older or newer format must not be guessed at.
///
/// `permissions` is deliberately *not* in that list: a plugin that declares nothing is legal, and
/// it then holds no capabilities at all.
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

    // No permissions key: accepted, and the plugin declares nothing.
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
/// and restrictive enough that an id cannot carry a path or a display string.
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

    // A normal identifier is accepted.
    let text = r#"{"schema_version":1,"id":"fetch_issue_2","name":"P","version":"0.1.0","permissions":[]}"#;
    PluginManifest::parse_str(text).expect("a snake_case id is valid");
}

/// The version is a plain `MAJOR.MINOR.PATCH`: no pre-release tags, no build metadata, no ranges.
/// Anything a resolver might interpret is refused rather than half-understood.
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

/// The display name is free text but not arbitrary bytes: it must be non-empty, bounded, and free
/// of control characters that would corrupt a one-line audit record.
#[test]
fn the_display_name_is_bounded_and_control_free() {
    let text = r#"{"schema_version":1,"id":"p","name":"","version":"0.1.0","permissions":[]}"#;
    assert_eq!(code(text), ManifestErrorCode::InvalidName);

    let text = format!(
        r#"{{"schema_version":1,"id":"p","name":"{}","version":"0.1.0","permissions":[]}}"#,
        "a".repeat(MAX_PLUGIN_NAME_BYTES + 1)
    );
    assert_eq!(code(&text), ManifestErrorCode::InvalidName);

    // Control characters are refused. The strings below are JSON escapes, so what reaches the parser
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

    // Non-ASCII display text is fine: it is a name, not an identifier.
    let text =
        r#"{"schema_version":1,"id":"p","name":"抓取 Issue","version":"0.1.0","permissions":[]}"#;
    PluginManifest::parse_str(text).expect("a Unicode display name is allowed");
}

/// The permission list is a closed vocabulary, bounded in count, and each entry has a shape. A
/// manifest cannot invent a permission (`"capability": "everything"`), nor smuggle a host list into
/// a permission that ignores it.
#[test]
fn the_permission_list_is_a_bounded_closed_vocabulary() {
    // One entry over the count bound. The count is checked before the entries are interpreted, so
    // this is the code a caller sees rather than a duplicate complaint from inside the list.
    let mut entries: Vec<String> = Vec::new();
    for index in 0..=MAX_MANIFEST_PERMISSIONS {
        entries.push(format!(
            r#"{{"capability":"network","hosts":["h{index}.example.com"]}}"#
        ));
    }
    let text = manifest_with_permissions(&format!("[{}]", entries.join(",")));
    assert_eq!(code(&text), ManifestErrorCode::TooManyPermissions);

    // An unknown capability name is refused.
    let text = manifest_with_permissions(r#"[{"capability":"everything"}]"#);
    assert_eq!(code(&text), ManifestErrorCode::UnknownPermission);
    let text = manifest_with_permissions(r#"[{"capability":"Network","hosts":["a.example.com"]}]"#);
    assert_eq!(code(&text), ManifestErrorCode::UnknownPermission);

    // The permission entry is a closed object too.
    let text = manifest_with_permissions(r#"[{"capability":"process","sandbox":false}]"#);
    assert_eq!(code(&text), ManifestErrorCode::UnknownField);
    // `process` takes no further field, so a bare entry is the valid form.
    let text = manifest_with_permissions(r#"[{"capability":"process"}]"#);
    PluginManifest::parse_str(&text).expect("a bare process permission is valid");

    // A host list on a capability that has no hosts is refused, not ignored.
    let text = manifest_with_permissions(r#"[{"capability":"process","hosts":["a.example.com"]}]"#);
    assert_eq!(code(&text), ManifestErrorCode::UnknownField);
}

/// A declared network permission must name real hosts by the same rules CAP-094 uses, so the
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

    // The bound on hosts per permission.
    let hosts: Vec<String> = (0..=MAX_PERMISSION_HOSTS)
        .map(|index| format!(r#""h{index}.example.com""#))
        .collect();
    let text = manifest_with_permissions(&format!(
        r#"[{{"capability":"network","hosts":[{}]}}]"#,
        hosts.join(",")
    ));
    assert_eq!(code(&text), ManifestErrorCode::TooManyHosts);

    // An empty host list is not "any host": it names nothing, and is reported as a missing field
    // because the list is present but carries no hosts.
    let text = manifest_with_permissions(r#"[{"capability":"network","hosts":[]}]"#);
    assert_eq!(code(&text), ManifestErrorCode::MissingField);
}

/// The filesystem scope is a closed vocabulary with two values, and an unknown one is refused
/// rather than mapped onto the nearest known scope.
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

    // A missing scope is a shape error, not a default.
    let text = manifest_with_permissions(r#"[{"capability":"filesystem"}]"#);
    assert_eq!(code(&text), ManifestErrorCode::MissingField);
}

/// The JSON itself must be an object with the right value types. A top-level array, a string
/// version where a number belongs, and a permissions object instead of an array are all refused.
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

/// The registry refuses a manifest that asks for more than the host granted, and refuses the whole
/// plugin: a partially installed plugin whose permission list says more than it may do would be a
/// lie in the audit record.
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

    // Process is refused by any default grant.
    let shell = plugin("run_shell", r#"[{"capability":"process"}]"#);
    assert_eq!(
        registry
            .register(shell)
            .expect_err("process not granted")
            .code(),
        ManifestErrorCode::PermissionNotGranted
    );

    // A manifest inside the grant is accepted, and its effective permissions are the declared set.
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

/// Two plugins are independent: one plugin's refusal does not change the other's permissions, and
/// registering the second does not widen or narrow the first.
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

    // A second plugin asking for something the grant refuses.
    let greedy = plugin("run_shell", r#"[{"capability":"process"}]"#);
    assert!(registry.register(greedy).is_err());

    let after = registry
        .effective_permissions("fetch_issue")
        .expect("still registered")
        .clone();
    assert_eq!(before, after, "a refused neighbour changed nothing");

    // A third plugin with a different permission set is admitted alongside, without merging.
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

    // The ids are enumerable in a stable order.
    let ids: Vec<&str> = registry.ids().collect();
    assert_eq!(ids, vec!["fetch_issue", "write_note"]);
}

/// Two manifests with the same id cannot coexist: the registry keys on the id, so a second one is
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

/// The registry can parse and register in one step, and a refused text leaves the registry exactly
/// as it was.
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
/// and control-free so it cannot corrupt the audit record it is written into.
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

    // A detail long enough to matter is truncated on a character boundary.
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

    // A control character in a key cannot reach the detail verbatim.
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

/// A manifest declaring the same capability twice is refused: the audit record would otherwise
/// show two entries for one claim.
#[test]
fn a_duplicate_permission_is_refused() {
    let text = manifest_with_permissions(
        r#"[{"capability":"filesystem","scope":"scratch"},{"capability":"filesystem","scope":"scratch"}]"#,
    );
    assert_eq!(code(&text), ManifestErrorCode::DuplicatePermission);

    // The two scopes are different permissions and both are allowed.
    let text = manifest_with_permissions(
        r#"[{"capability":"filesystem","scope":"scratch"},{"capability":"filesystem","scope":"asset_read"}]"#,
    );
    let manifest = PluginManifest::parse_str(&text).expect("two scopes");
    assert_eq!(manifest.capabilities().len(), 2);
}

/// A capability declaration that a `CapabilitySet` refuses surfaces as the manifest's own closed
/// code, not as a leaked `CapabilityError` alias.
#[test]
fn capability_errors_are_mapped_to_manifest_codes() {
    // The manifest bound and the capability-set bound are the same number on purpose: the manifest
    // reports its own field rather than a limit imposed downstream of it.
    assert_eq!(
        MAX_MANIFEST_PERMISSIONS,
        agent_runtime::MAX_CAPABILITIES_PER_TOOL
    );

    let many_permissions: Vec<String> = (0..=MAX_MANIFEST_PERMISSIONS)
        .map(|_| r#"{"capability":"filesystem","scope":"scratch"}"#.to_owned())
        .collect();
    let text = manifest_with_permissions(&format!("[{}]", many_permissions.join(",")));
    assert_eq!(code(&text), ManifestErrorCode::TooManyPermissions);

    // Inside the count bound, an over-wide declaration is a duplicate.
    let doubled =
        manifest_with_permissions(r#"[{"capability":"process"},{"capability":"process"}]"#);
    assert_eq!(code(&doubled), ManifestErrorCode::DuplicatePermission);

    // An invalid host inside an otherwise well-shaped permission keeps its own code.
    let bad_host = manifest_with_permissions(r#"[{"capability":"network","hosts":["127.0.0.1"]}]"#);
    assert_eq!(code(&bad_host), ManifestErrorCode::InvalidHost);
}
