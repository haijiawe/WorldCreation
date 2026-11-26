//! Cross-module contract tests for the boundary envelopes.
//!
//! These live outside `src/` because they exercise several modules at once: an id
//! allocator, logical time, a revision, the envelopes and their serde representation. They
//! are the tests that would catch a change which keeps each module individually correct but
//! silently moves the documented wire shape.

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

/// Encode twice and require identical bytes; return the string for further assertions.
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

    // Field order is the documented declaration order, not a map iteration order.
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

    // The wire shape is a contract, not "some non-empty string". Each envelope must serialise to
    // exactly these bytes: every documented field, in declaration order, with the documented
    // value. A field that is added, renamed, reordered or re-encoded changes them. The previous
    // `assert!(!json.is_empty())` could never fail, so it protected none of this.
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

    // Parsed form: the top-level key set is exactly the documented one (no missing field, no
    // accidental extra field), and each required field carries its documented value rather than
    // `null` or a coerced representation.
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

    // `caused_by` is an `Option` and stays an explicit wire tag (`docs/10` §2.2 forbids implicit
    // defaults): a recorded cause serialises as an object here, and the absent case is pinned as
    // an explicit `null` (not an omitted key) in
    // `event_subjects_and_causes_round_trip_through_the_wire`.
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

    // The payload never leaks into the encoding as base64 or an array of numbers: it is a
    // lowercase hex string, so its bytes are unambiguous in every JSON implementation.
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

    // A payload from a newer build must be refused, not guessed at. Version 1 is
    // refused too: it is the pre-`Society.intents` state layout (see
    // `SchemaVersion::CURRENT`), so reading it as v2 would misparse rather than fail.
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

    // Unknown source tag.
    let bad_source = json.replace(r#""source":"user""#, r#""source":"robot""#);
    assert!(serde_json::from_str::<CommandEnvelope>(&bad_source).is_err());

    // Unknown field: a typo must not be silently dropped, or a replay could lose data.
    let extra = json.replace('{', r#"{"debug":true,"#);
    assert!(serde_json::from_str::<CommandEnvelope>(&extra).is_err());

    // A missing required field must fail rather than default.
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

    // Expiring exactly at the base tick is allowed (the proposal is evaluated at that tick);
    // expiring before it is not.
    assert!(build(10, 10).is_ok());
    assert!(build(10, 70).is_ok());
    assert!(build(10, 9).is_err());

    // The same invariant must hold when the window arrives over the wire.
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
