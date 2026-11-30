//! 边界信封的跨模块契约测试。
//!
//! 这些测试放在 `src/` 之外，因为它们同时覆盖多个模块：id 分配器、逻辑时间、修订号、
//! 信封及其 serde 表示。当某个改动让每个模块单独看都正确，却悄悄改变了文档规定的线形状时，
//! 正是这些测试能把它抓出来。

use world_domain::{
    CausedBy, CommandEnvelope, CommandId, ContextHash, EntityId, EntityIdAllocator, EntityKind,
    EventActor, EventEnvelope, EventId, EventSequence, KindId, Payload, ProposalEnvelope,
    ProposalId, Revision, SchemaVersion, Source, Tick, WorldId,
};

fn world() -> WorldId {
    WorldId::from_bytes([0x5a; 16])
}

fn kind() -> KindId {
    KindId::new("world.set_flag").expect("valid kind")
}

fn context_hash() -> ContextHash {
    ContextHash::from_text(
        "blake3:00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff",
    )
    .expect("valid hash")
}

/// 编码两次并要求字节完全一致；返回字符串供后续断言使用。
fn stable_json<T: serde::Serialize>(value: &T) -> String {
    let first = serde_json::to_string(value).expect("serialises");
    let second = serde_json::to_string(value).expect("serialises");
    assert_eq!(first, second, "same value must encode to the same bytes");
    first
}

#[test]
fn a_command_becomes_a_proposal_becomes_an_event_with_stable_bytes() {
    let mut allocator = EntityIdAllocator::new();
    let world_id = world();
    let subject: EntityId = allocator.allocate(EntityKind::Being).expect("counter");

    let command = CommandEnvelope::new(
        CommandId::new("cmd-0001").expect("valid"),
        world_id,
        Revision::new(7),
        Tick::new(120),
        Source::User,
        kind(),
        Payload::new(vec![0x01, 0x02]),
    );

    let proposal = ProposalEnvelope::new(
        ProposalId::new("prp-0001").expect("valid"),
        world_id,
        Tick::new(120),
        Tick::new(180),
        context_hash(),
        Source::Model,
        subject,
        kind(),
        Payload::new(vec![0xde, 0xad]),
    )
    .expect("valid window");

    let event = EventEnvelope::new(
        EventId::new("evt-0001").expect("valid"),
        world_id,
        Tick::new(120),
        EventSequence::new(3),
        kind(),
        EventActor::System(world_domain::SystemId::new(9)),
        subject,
        Payload::new(vec![0x7f]),
        Some(CausedBy::Proposal(
            ProposalId::new("prp-0001").expect("valid"),
        )),
    );

    let command_json = stable_json(&command);
    let proposal_json = stable_json(&proposal);
    let event_json = stable_json(&event);

    // 字段顺序是文档规定的声明顺序，而不是映射的遍历顺序。
    let command_keys: Vec<&str> = command_json
        .trim_start_matches('{')
        .trim_end_matches('}')
        .split(',')
        .map(|pair| pair.split(':').next().expect("key").trim_matches('"'))
        .collect();
    assert_eq!(
        command_keys,
        [
            "schema_version",
            "command_id",
            "world_id",
            "expected_revision",
            "issued_at_tick",
            "source",
            "kind",
            "payload",
        ]
    );

    // 线形状是契约，而不是“某个非空字符串”。每个信封必须精确序列化为下列字节：
    // 每个文档规定的字段，按声明顺序，取文档规定的值。字段的新增、改名、重排或重新编码
    // 都会改变这些字节。先前的 `assert!(!json.is_empty())` 永远不可能失败，因此完全起不到保护作用。
    assert_eq!(
        command_json,
        format!(
            r#"{{"schema_version":{},"command_id":"cmd-0001","world_id":"5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a","expected_revision":7,"issued_at_tick":120,"source":"user","kind":"world.set_flag","payload":"0102"}}"#,
            SchemaVersion::CURRENT.get()
        ),
        "command wire shape drifted"
    );
    assert_eq!(
        proposal_json,
        format!(
            r#"{{"schema_version":{},"proposal_id":"prp-0001","world_id":"5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a","base_tick":120,"expires_at_tick":180,"context_hash":"blake3:00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff","source":"model","subject_id":"AEAAAAAAAAAAAAAAAAAAAAAAAB","kind":"world.set_flag","payload":"dead"}}"#,
            SchemaVersion::CURRENT.get()
        ),
        "proposal wire shape drifted"
    );
    assert_eq!(
        event_json,
        format!(
            r#"{{"schema_version":{},"event_id":"evt-0001","world_id":"5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a","tick":120,"sequence":3,"kind":"world.set_flag","actor":{{"system":9}},"subject":"AEAAAAAAAAAAAAAAAAAAAAAAAB","payload":"7f","caused_by":{{"proposal":"prp-0001"}},"place":null}}"#,
            SchemaVersion::CURRENT.get()
        ),
        "event wire shape drifted"
    );

    // 解析后的形式：顶层键集合恰好是文档规定的集合（不缺字段，也不多出意外字段），
    // 且每个必需字段承载的是文档规定的值，而不是 `null` 或被强转后的表示。
    let command_value: serde_json::Value = serde_json::from_str(&command_json).expect("valid JSON");
    let command_object = command_value.as_object().expect("command is a JSON object");
    let mut command_field_names: Vec<&str> = command_object.keys().map(String::as_str).collect();
    command_field_names.sort_unstable();
    assert_eq!(
        command_field_names,
        [
            "command_id",
            "expected_revision",
            "issued_at_tick",
            "kind",
            "payload",
            "schema_version",
            "source",
            "world_id",
        ],
        "command field set drifted"
    );
    assert_eq!(
        command_object["schema_version"],
        serde_json::json!(SchemaVersion::CURRENT.get())
    );
    assert_eq!(command_object["command_id"], serde_json::json!("cmd-0001"));
    assert_eq!(
        command_object["world_id"],
        serde_json::json!("5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a")
    );
    assert_eq!(command_object["expected_revision"], serde_json::json!(7));
    assert_eq!(command_object["issued_at_tick"], serde_json::json!(120));
    assert_eq!(command_object["source"], serde_json::json!("user"));
    assert_eq!(command_object["kind"], serde_json::json!("world.set_flag"));
    assert_eq!(command_object["payload"], serde_json::json!("0102"));

    // `caused_by` 是 `Option`，并保留显式的线标签（`docs/10` §2.2 禁止隐式默认值）：
    // 有记录的原因在这里序列化为对象，而缺失的情况在
    // `event_subjects_and_causes_round_trip_through_the_wire` 中被固定为显式的 `null`（而非省略键）。
    let event_value: serde_json::Value = serde_json::from_str(&event_json).expect("valid JSON");
    let event_object = event_value.as_object().expect("event is a JSON object");
    assert_eq!(event_object.len(), 11, "event field set drifted");
    assert_eq!(
        event_object["caused_by"],
        serde_json::json!({ "proposal": "prp-0001" })
    );
    // 地点与 caused_by 一样是显式 wire tag：没有地点时写 `null`，不是省略键。
    assert_eq!(event_object["place"], serde_json::json!(null));
    let decoded: CommandEnvelope = serde_json::from_str(&command_json).expect("decodes");
    assert_eq!(decoded, command);
    assert_eq!(stable_json(&decoded), command_json);

    let decoded: ProposalEnvelope = serde_json::from_str(&proposal_json).expect("decodes");
    assert_eq!(decoded, proposal);

    let decoded: EventEnvelope = serde_json::from_str(&event_json).expect("decodes");
    assert_eq!(decoded, event);
    assert_eq!(stable_json(&decoded), event_json);

    // 载荷绝不会以 base64 或数字数组的形式泄漏到编码中：它是小写十六进制字符串，
    // 因此在任何 JSON 实现里其字节都无歧义。
    assert!(command_json.contains(r#""payload":"0102""#));
    assert!(proposal_json.contains(r#""payload":"dead""#));
    assert!(event_json.contains(r#""payload":"7f""#));
}

#[test]
fn schema_version_is_carried_and_forward_versions_are_rejected() {
    let command = CommandEnvelope::new(
        CommandId::new("cmd-0002").expect("valid"),
        world(),
        Revision::new(1),
        Tick::new(1),
        Source::LocalFallback,
        kind(),
        Payload::new(Vec::new()),
    );
    assert_eq!(command.schema_version(), SchemaVersion::CURRENT);

    let json = stable_json(&command);
    assert!(
        json.contains(&format!(
            r#""schema_version":{}"#,
            SchemaVersion::CURRENT.get()
        )),
        "the envelope carries the schema version this build implements"
    );

    // 来自更新构建的载荷必须拒绝，而不是猜测。版本 1 也拒绝：它是 `Society.intents`
    // 之前的状态布局（见 `SchemaVersion::CURRENT`），若按 v2 读取会解析错误而不是失败。
    let current = format!(r#""schema_version":{}"#, SchemaVersion::CURRENT.get());
    let future = json.replace(
        &current,
        &format!(r#""schema_version":{}"#, SchemaVersion::CURRENT.get() + 1),
    );
    assert_ne!(future, json, "the sample must carry the current version");
    let error = serde_json::from_str::<CommandEnvelope>(&future).expect_err("must reject");
    assert!(error.to_string().contains("schema"), "error was: {error}");
}

#[test]
fn envelopes_reject_unknown_tags_and_unknown_fields() {
    let command = CommandEnvelope::new(
        CommandId::new("cmd-0003").expect("valid"),
        world(),
        Revision::new(1),
        Tick::new(1),
        Source::User,
        kind(),
        Payload::new(vec![0x00]),
    );
    let json = stable_json(&command);

    // 未知来源标签。
    let bad_source = json.replace(r#""source":"user""#, r#""source":"robot""#);
    assert!(serde_json::from_str::<CommandEnvelope>(&bad_source).is_err());

    // 未知字段：拼写错误不得被静默丢弃，否则重放可能丢失数据。
    let extra = json.replace('{', r#"{"debug":true,"#);
    assert!(serde_json::from_str::<CommandEnvelope>(&extra).is_err());

    // 缺少必需字段必须失败，而不是走默认值。
    let missing = json.replace(r#""expected_revision":1,"#, "");
    assert!(serde_json::from_str::<CommandEnvelope>(&missing).is_err());
}

#[test]
fn proposal_windows_are_validated_on_construction_and_on_decode() {
    let build = |base: u64, expires: u64| {
        ProposalEnvelope::new(
            ProposalId::new("prp-0002").expect("valid"),
            world(),
            Tick::new(base),
            Tick::new(expires),
            context_hash(),
            Source::Model,
            EntityId::from_parts(EntityKind::Settlement, 4).expect("valid"),
            kind(),
            Payload::new(Vec::new()),
        )
    };

    // 恰好在基准 tick 过期是允许的（提案在该 tick 被裁决）；在此之前过期则不允许。
    assert!(build(10, 10).is_ok());
    assert!(build(10, 70).is_ok());
    assert!(build(10, 9).is_err());

    // 当时间窗口经线格式传来时，同一不变量也必须成立。
    let valid = stable_json(&build(10, 70).expect("valid"));
    let stale = valid.replace(r#""base_tick":10"#, r#""base_tick":100"#);
    assert!(serde_json::from_str::<ProposalEnvelope>(&stale).is_err());
}

#[test]
fn event_subjects_and_causes_round_trip_through_the_wire() {
    let entity = EntityId::from_parts(EntityKind::Being, 12).expect("valid");
    let event = EventEnvelope::new(
        EventId::new("evt-0002").expect("valid"),
        world(),
        Tick::new(42),
        EventSequence::new(9),
        kind(),
        EventActor::Entity(entity),
        entity,
        Payload::new(vec![0xab]),
        None,
    );
    let json = stable_json(&event);
    assert!(json.contains(r#""actor":{"entity":"#));
    assert!(json.contains(r#""caused_by":null"#));
    let decoded: EventEnvelope = serde_json::from_str(&json).expect("decodes");
    assert_eq!(decoded, event);
    assert_eq!(decoded.caused_by(), None);

    let with_cause = EventEnvelope::new(
        EventId::new("evt-0003").expect("valid"),
        world(),
        Tick::new(42),
        EventSequence::new(10),
        kind(),
        EventActor::User,
        entity,
        Payload::new(Vec::new()),
        Some(CausedBy::Command(
            CommandId::new("cmd-0004").expect("valid"),
        )),
    );
    let json = stable_json(&with_cause);
    assert!(json.contains(r#""caused_by":{"command":"cmd-0004"}"#));
    let decoded: EventEnvelope = serde_json::from_str(&json).expect("decodes");
    assert_eq!(decoded, with_cause);
}
