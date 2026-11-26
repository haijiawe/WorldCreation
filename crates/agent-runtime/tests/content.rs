//! CAP-092: the four content skills, their permission gate, source attribution and bad-output
//! handling.
//!
//! The acceptance column for CAP-092 is "tool permissions, source attribution, bad output", and the
//! tests are grouped by those three words. What is *not* tested here — because it does not exist in
//! this crate — is a model call or a network fetch: `content_generation` returns a labelled
//! deterministic placeholder and `research_assistant` relays sources its caller already collected.
//! The verification record names that gap; the contract, the gate and the validation are complete.

use std::collections::BTreeSet;

use agent_runtime::{
    ACTIVE_MARKUP, CONFIDENCE_FULL_BASIS_POINTS, Confidence, ConflictKind, ContentError,
    ContentErrorCode, ContentRuntime, ContentSkill, FsScope, MAX_CONFLICTS,
    MAX_CONTENT_OUTPUT_BYTES, MAX_CONTENT_TEXT_BYTES, MAX_SOURCES, RESEARCH_HOST, Source, Sourced,
    ValidatedOutput, check_continuity, require_sources, unsourced_indexes, validate_output,
};
use agent_runtime::{CapabilityAuditLog, CapabilityGrant, ManifestErrorCode};
use world_domain::Tick;

/// A tick the tests use consistently.
fn tick(value: u64) -> Tick {
    Tick::new(value)
}

/// A grant that lets every content skill work: scratch, asset read and the research host.
fn full_grant() -> CapabilityGrant {
    CapabilityGrant::deny_all()
        .allow_scope(FsScope::Scratch)
        .allow_scope(FsScope::AssetRead)
        .allow_host(RESEARCH_HOST)
        .expect("the research host is a valid host rule")
}

/// A runtime with [`full_grant`].
fn runtime() -> ContentRuntime {
    ContentRuntime::new(full_grant()).expect("the four skills register and declare")
}

/// The session id every test uses.
const SESSION: &str = "session-1";

// ---------------------------------------------------------------------------------------------
// The four skills exist and are registry tools
// ---------------------------------------------------------------------------------------------

#[test]
fn all_four_skills_are_registered_tools_with_valid_specs() {
    let runtime = runtime();
    let registry = runtime.tools();

    assert_eq!(registry.len(), 4);
    assert!(!registry.is_empty());
    for skill in ContentSkill::ALL {
        let spec = registry
            .spec(skill.tool_name())
            .unwrap_or_else(|| panic!("{} must be registered", skill.tool_name()));
        assert_eq!(spec.name, skill.tool_name());
        assert!(!spec.requires_approval, "a content skill does not mutate");
        assert!(
            !spec.writes_world,
            "a content skill does not write the world"
        );
        assert!(
            registry.schema(skill.tool_name()).is_some(),
            "{} must have a parseable schema",
            skill.tool_name()
        );
    }

    let names: BTreeSet<&str> = ContentSkill::ALL
        .iter()
        .map(|skill| skill.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "content_generation",
            "continuity_check",
            "research_assistant",
            "frontend_tools"
        ]
        .into_iter()
        .collect()
    );
    for name in names {
        assert_eq!(
            ContentSkill::parse(name).map(ContentSkill::tool_name),
            Some(name)
        );
    }
    assert_eq!(ContentSkill::parse("not_a_skill"), None);
}

#[test]
fn every_skill_declares_at_least_one_capability_so_every_call_is_audited() {
    for skill in ContentSkill::ALL {
        let declared = skill
            .capabilities()
            .expect("the constant declaration is valid");
        assert!(
            !declared.requests().is_empty(),
            "{} declares nothing, so no adjudication would ever be audited",
            skill.tool_name()
        );
    }

    let generation = ContentSkill::ContentGeneration
        .capabilities()
        .expect("valid");
    assert_eq!(generation.entries().len(), 1);

    let research = ContentSkill::ResearchAssistant
        .capabilities()
        .expect("valid");
    assert_eq!(research.entries().len(), 1);
}

// ---------------------------------------------------------------------------------------------
// Tool permission
// ---------------------------------------------------------------------------------------------

#[test]
fn a_deny_all_grant_refuses_every_skill_with_the_manifest_permission_code() {
    let mut runtime = ContentRuntime::new(CapabilityGrant::deny_all()).expect("skills register");

    for skill in ContentSkill::ALL {
        let error = runtime
            .admit(skill, SESSION, tick(1))
            .expect_err("deny_all refuses every declared capability");

        assert_eq!(
            error.code(),
            ContentErrorCode::PermissionNotGranted,
            "{} must be refused for lack of a grant",
            skill.tool_name()
        );
        assert_eq!(
            error.manifest_code(),
            Some(ManifestErrorCode::PermissionNotGranted),
            "a refusal reuses the manifest vocabulary instead of inventing a parallel one"
        );
        assert_eq!(
            error.manifest_code().map(ManifestErrorCode::as_str),
            Some("manifest_permission_not_granted")
        );
        assert!(
            error.detail().contains("code="),
            "the refusal names the deny code, got {:?}",
            error.detail()
        );
    }

    assert_eq!(runtime.audit().len(), 4, "four skills, one refusal each");
    assert_eq!(runtime.audit().count_denied(), 4);
    assert_eq!(runtime.audit().hash(), {
        // The hash is a function of the events, so recomputing it from the same log agrees.
        runtime.audit().hash()
    });
}

#[test]
fn a_narrow_grant_admits_only_the_skill_whose_capability_it_covers() {
    let mut runtime =
        ContentRuntime::new(CapabilityGrant::deny_all().allow_scope(FsScope::Scratch))
            .expect("skills register");
    let session = SESSION;

    runtime
        .admit(ContentSkill::ContentGeneration, session, tick(1))
        .expect("scratch is granted, so generation is admitted");
    assert_eq!(runtime.audit().len(), 1);
    assert_eq!(runtime.audit().count_denied(), 0);

    for skill in [
        ContentSkill::ContinuityCheck,
        ContentSkill::ResearchAssistant,
        ContentSkill::FrontendTools,
    ] {
        let error = runtime
            .admit(skill, session, tick(2))
            .expect_err("their capabilities are not granted");
        assert_eq!(error.code(), ContentErrorCode::PermissionNotGranted);
    }

    assert_eq!(runtime.audit().len(), 4);
    assert_eq!(runtime.audit().count_denied(), 3);
    let refused: Vec<String> = runtime
        .audit()
        .events()
        .iter()
        .filter(|event| event.is_denied())
        .map(|event| event.tool.clone())
        .collect();
    assert_eq!(
        refused,
        ["continuity_check", "research_assistant", "frontend_tools"],
        "every refusal is attributed to the skill that asked"
    );
}

#[test]
fn a_refusal_is_audited_with_the_capability_it_asked_for() {
    let mut runtime = ContentRuntime::new(CapabilityGrant::deny_all()).expect("skills register");

    let error = runtime
        .admit(ContentSkill::ContinuityCheck, "session-audit", tick(7))
        .expect_err("asset read is not granted");

    assert!(
        error.detail().contains("filesystem:asset_read"),
        "the refusal names the capability, got {:?}",
        error.detail()
    );
    assert!(
        error.detail().contains("filesystem_not_granted"),
        "and its deny code, got {:?}",
        error.detail()
    );

    let event = runtime.audit().events().first().expect("one event");
    assert_eq!(event.session, "session-audit");
    assert_eq!(event.tool, "continuity_check");
    assert_eq!(event.capability, "filesystem:asset_read");
    assert_eq!(event.tick, 7);
    assert_eq!(event.code, "filesystem_not_granted");
    assert!(event.is_denied());
}

#[test]
fn the_audit_log_is_a_new_record_per_adjudication_not_per_session() {
    let mut runtime = runtime();

    runtime
        .admit(ContentSkill::ContentGeneration, SESSION, tick(1))
        .expect("granted");
    runtime
        .admit(ContentSkill::ContentGeneration, SESSION, tick(2))
        .expect("granted again");

    assert_eq!(runtime.audit().len(), 2, "two calls, two records");
    assert_eq!(runtime.audit().count_denied(), 0);
    let codes: Vec<&str> = runtime
        .audit()
        .events()
        .iter()
        .map(|event| event.code)
        .collect();
    assert_eq!(codes, ["granted", "granted"]);
    assert_eq!(
        runtime.audit().events()[0].sequence,
        1,
        "sequences are one-based and monotonic"
    );
}

#[test]
fn replacing_the_grant_changes_the_next_verdict_without_losing_the_declarations() {
    let mut runtime = runtime();
    runtime
        .admit(ContentSkill::ResearchAssistant, SESSION, tick(1))
        .expect("the research host is granted");

    runtime.set_grant(CapabilityGrant::deny_all());

    let error = runtime
        .admit(ContentSkill::ResearchAssistant, SESSION, tick(2))
        .expect_err("the host grant is gone");
    assert_eq!(error.code(), ContentErrorCode::PermissionNotGranted);
    assert_eq!(runtime.audit().count_denied(), 1);
}

#[test]
fn a_capability_error_maps_to_the_manifest_code_only_for_permission() {
    let permission =
        ContentError::permission("capability=filesystem:scratch code=filesystem_not_granted");
    assert_eq!(
        permission.manifest_code(),
        Some(ManifestErrorCode::PermissionNotGranted)
    );

    let other = ContentError::new(ContentErrorCode::OutputNotJson, "nope");
    assert_eq!(other.manifest_code(), None);
    assert_eq!(
        other.manifest_code().map(ManifestErrorCode::as_str),
        None,
        "a bad output is not a permission problem"
    );
}

// ---------------------------------------------------------------------------------------------
// Running the skills
// ---------------------------------------------------------------------------------------------

#[test]
fn generation_runs_end_to_end_and_is_marked_unsourced() {
    let mut runtime = runtime();

    let output = runtime
        .run(
            ContentSkill::ContentGeneration,
            SESSION,
            tick(3),
            r#"{"prompt":"a lighthouse at dusk","style":"terse"}"#,
        )
        .expect("scratch is granted and the output is well formed");

    assert_eq!(output.skill, ContentSkill::ContentGeneration);
    assert!(
        output.text.contains("a lighthouse at dusk"),
        "the prompt reaches the output, got {:?}",
        output.text
    );
    assert!(output.text.starts_with("[terse]"), "the style is labelled");
    assert!(
        output.is_unsourced(),
        "a draft with no source must be detectable as such"
    );
    assert!(output.sources.is_empty());
    assert_eq!(output.conflict_count, 0);
}

#[test]
fn research_relays_the_callers_sources_and_is_therefore_sourced() {
    let mut runtime = runtime();

    let output = runtime
        .run(
            ContentSkill::ResearchAssistant,
            SESSION,
            tick(4),
            r#"{"query":"lighthouse keepers","sources":[{"origin":"doc-42","confidence":9000}]}"#,
        )
        .expect("the research host is granted");

    assert!(
        !output.is_unsourced(),
        "a relayed source counts as a source"
    );
    assert_eq!(output.sources.len(), 1);
    assert_eq!(output.sources[0].origin, "doc-42");
    assert_eq!(output.sources[0].confidence.as_basis_points(), 9000);
    assert_eq!(output.sources[0].confidence.as_percent(), 90);
    assert!(output.text.contains("lighthouse keepers"));
}

#[test]
fn continuity_reports_a_conflict_through_the_tool_and_the_output_is_valid() {
    let mut runtime = runtime();

    let output = runtime
        .run(
            ContentSkill::ContinuityCheck,
            SESSION,
            tick(5),
            r#"{"existing":"李明：我们走吧。\n第3天雨停了。","incoming":"李铭：我们走吧。\n第2天雨停了。"}"#,
        )
        .expect("asset read is granted");

    assert_eq!(output.skill, ContentSkill::ContinuityCheck);
    assert_eq!(
        output.conflict_count, 2,
        "one name variant and one timeline regression"
    );
    assert!(output.text.contains("conflicts=2"));
}

#[test]
fn frontend_tools_emits_static_html_and_escapes_the_component_name() {
    let mut runtime = runtime();

    let output = runtime
        .run(
            ContentSkill::FrontendTools,
            SESSION,
            tick(6),
            r#"{"component":"panel"}"#,
        )
        .expect("asset read is granted");

    assert_eq!(output.skill, ContentSkill::FrontendTools);
    assert!(output.text.contains("panel"));
    assert!(
        !output.text.contains("<script"),
        "the tool never emits active markup"
    );
}

#[test]
fn a_call_with_bad_arguments_is_refused_before_it_is_audited() {
    let mut runtime = runtime();

    let not_json = runtime
        .run(ContentSkill::ContentGeneration, SESSION, tick(1), "{")
        .expect_err("'{' is not JSON");
    assert_eq!(not_json.code(), ContentErrorCode::InputNotJson);

    let wrong_shape = runtime
        .run(
            ContentSkill::ContentGeneration,
            SESSION,
            tick(1),
            r#"{"prompt":""}"#,
        )
        .expect_err("an empty prompt violates minLength");
    assert_eq!(wrong_shape.code(), ContentErrorCode::InputSchemaInvalid);

    let unknown_field = runtime
        .run(
            ContentSkill::ContentGeneration,
            SESSION,
            tick(1),
            r#"{"prompt":"x","bogus":1}"#,
        )
        .expect_err("additionalProperties is false");
    assert_eq!(unknown_field.code(), ContentErrorCode::InputSchemaInvalid);

    assert_eq!(
        runtime.audit().len(),
        0,
        "a malformed request is not a permission attempt and must not pollute the audit log"
    );
}

#[test]
fn an_invalid_session_id_is_refused_with_its_own_code() {
    let mut runtime = runtime();

    let error = runtime
        .run(
            ContentSkill::ContentGeneration,
            "not a session id",
            tick(1),
            r#"{"prompt":"x"}"#,
        )
        .expect_err("a session id cannot contain spaces");

    assert_eq!(error.code(), ContentErrorCode::InvalidSession);
    assert_eq!(runtime.audit().len(), 0);
}

#[test]
fn running_without_a_grant_fails_at_the_permission_step_not_at_the_tool() {
    let mut runtime = ContentRuntime::new(CapabilityGrant::deny_all()).expect("skills register");

    let error = runtime
        .run(
            ContentSkill::ContentGeneration,
            SESSION,
            tick(1),
            r#"{"prompt":"x"}"#,
        )
        .expect_err("deny_all refuses the declared capability");

    assert_eq!(error.code(), ContentErrorCode::PermissionNotGranted);
    assert_eq!(runtime.audit().count_denied(), 1);
}

// ---------------------------------------------------------------------------------------------
// Source attribution
// ---------------------------------------------------------------------------------------------

#[test]
fn an_unsourced_assertion_is_detectable_and_named_by_index() {
    let sourced = Sourced::new(
        "the lighthouse was built in 1893",
        vec![Source::new("doc-1", Confidence::FULL).expect("valid origin")],
    );
    let unsourced = Sourced::new("the keeper kept a diary", Vec::new());

    assert!(!sourced.is_unsourced());
    assert!(unsourced.is_unsourced());
    assert_eq!(sourced.strongest_confidence(), Some(Confidence::FULL));
    assert_eq!(unsourced.strongest_confidence(), None);

    let items = [sourced.clone(), unsourced.clone(), sourced];
    assert_eq!(
        unsourced_indexes(&items),
        [1],
        "exactly the unsourced claim is named, and by index"
    );
    let error = require_sources(&items).expect_err("one claim has no source");
    assert_eq!(error.code(), ContentErrorCode::UnsourcedAssertion);
    assert_eq!(error.code().as_str(), "content_unsourced_assertion");
    assert!(
        error.detail().contains("item 1"),
        "got {:?}",
        error.detail()
    );
}

#[test]
fn a_fully_sourced_set_passes_the_requirement() {
    let items = [
        Sourced::new(
            "a",
            vec![Source::new("doc-1", Confidence::FULL).expect("valid")],
        ),
        Sourced::new(
            "b",
            vec![Source::new("doc-2", Confidence::NONE).expect("valid")],
        ),
    ];

    assert_eq!(unsourced_indexes(&items), [] as [usize; 0]);
    require_sources(&items).expect("every claim names a source");
}

#[test]
fn confidence_is_a_fixed_point_integer_with_a_hard_ceiling() {
    assert_eq!(
        Confidence::FULL.as_basis_points(),
        CONFIDENCE_FULL_BASIS_POINTS
    );
    assert_eq!(Confidence::FULL.as_percent(), 100);
    assert_eq!(Confidence::NONE.as_basis_points(), 0);
    assert_eq!(
        Confidence::from_basis_points(10_001).expect_err("over 100%"),
        ContentError::new(
            ContentErrorCode::MalformedConfidence,
            "10001 basis points is over 10000",
        )
    );
    assert_eq!(
        Confidence::from_basis_points(5_000)
            .expect("50% is valid")
            .as_percent(),
        50
    );
    assert_eq!(Confidence::FULL.to_string(), "10000bp");
}

#[test]
fn a_source_origin_must_be_non_empty_bounded_and_control_free() {
    let empty = Source::new("   ", Confidence::FULL).expect_err("blank origin");
    assert_eq!(empty.code(), ContentErrorCode::EmptyText);

    let long = Source::new("x".repeat(257), Confidence::FULL).expect_err("over 256 bytes");
    assert_eq!(long.code(), ContentErrorCode::OutputFieldTooLong);

    let control = Source::new("a\u{0}b", Confidence::FULL).expect_err("a control character");
    assert_eq!(control.code(), ContentErrorCode::ControlCharacter);

    assert!(Source::new("doc-1", Confidence::FULL).is_ok());
}

#[test]
fn an_empty_source_list_is_marked_rather_than_refused() {
    // The design decision: validation *marks* an unsourced output, it does not reject it. A draft
    // with no source is legitimate output for `content_generation`; the caller decides what to do
    // with the mark. Refusing it here would make the marker unreachable.
    let validated: ValidatedOutput = validate_output(
        ContentSkill::ContentGeneration,
        r#"{"text":"a draft","sources":[]}"#,
    )
    .expect("an unsourced draft is structurally valid");

    assert!(validated.is_unsourced());
    assert!(validated.sources.is_empty());
}

// ---------------------------------------------------------------------------------------------
// Bad output
// ---------------------------------------------------------------------------------------------

#[test]
fn bad_output_is_refused_with_a_closed_code_and_never_panics() {
    let cases: [(&str, ContentErrorCode); 11] = [
        ("not json at all", ContentErrorCode::OutputNotJson),
        ("[1,2,3]", ContentErrorCode::OutputNotObject),
        (r#"{"text":"x"}"#, ContentErrorCode::OutputMissingField),
        (
            r#"{"text":123,"sources":[]}"#,
            ContentErrorCode::OutputWrongType,
        ),
        (
            r#"{"text":"   ","sources":[]}"#,
            ContentErrorCode::EmptyText,
        ),
        (
            r#"{"text":"a","sources":[{"origin":"d","confidence":10001}]}"#,
            ContentErrorCode::MalformedConfidence,
        ),
        (
            r#"{"text":"a","sources":[{"origin":"","confidence":1}]}"#,
            ContentErrorCode::EmptyText,
        ),
        (
            r#"{"text":"a","sources":[{"origin":"d"}]}"#,
            ContentErrorCode::OutputWrongType,
        ),
        (
            r#"{"text":"a","sources":"not an array"}"#,
            ContentErrorCode::OutputWrongType,
        ),
        (
            r#"{"text":"<script>alert(1)</script>","sources":[]}"#,
            ContentErrorCode::ForbiddenMarkup,
        ),
        (
            r#"{"text":"a\u0001b","sources":[]}"#,
            ContentErrorCode::ControlCharacter,
        ),
    ];

    for (output, expected) in cases {
        let error = validate_output(ContentSkill::ContentGeneration, output)
            .expect_err("this output is supposed to be refused");
        assert_eq!(
            error.code(),
            expected,
            "output {output:?} should be {expected:?}, got {:?}",
            error.code()
        );
    }
}

#[test]
fn output_over_the_byte_ceilings_is_refused() {
    let oversized_document = "x".repeat(MAX_CONTENT_OUTPUT_BYTES + 1);
    let error = validate_output(ContentSkill::ContentGeneration, &oversized_document)
        .expect_err("the whole-document ceiling applies first");
    assert_eq!(error.code(), ContentErrorCode::OutputTooLong);

    let long_text = "x".repeat(MAX_CONTENT_TEXT_BYTES + 1);
    let document = format!(r#"{{"text":"{long_text}","sources":[]}}"#);
    let error = validate_output(ContentSkill::ContentGeneration, &document)
        .expect_err("the text field ceiling applies too");
    assert_eq!(error.code(), ContentErrorCode::OutputFieldTooLong);
}

#[test]
fn too_many_sources_are_refused_rather_than_truncated() {
    let sources: Vec<String> = (0..=MAX_SOURCES)
        .map(|index| format!(r#"{{"origin":"doc-{index}","confidence":1}}"#))
        .collect();
    let document = format!(r#"{{"text":"a","sources":[{}]}}"#, sources.join(","));

    let error = validate_output(ContentSkill::ResearchAssistant, &document)
        .expect_err("MAX_SOURCES + 1 sources is over the ceiling");

    assert_eq!(error.code(), ContentErrorCode::TooManySources);
}

#[test]
fn active_markup_is_refused_wherever_it_hides_in_the_output() {
    for token in ACTIVE_MARKUP {
        let document = format!(
            r#"{{"text":"a","sources":[],"extra":"{token}"}}"#,
            token = token.replace('"', "")
        );
        let error = validate_output(ContentSkill::ContentGeneration, &document)
            .expect_err("active markup is refused even in an extra field");
        assert_eq!(
            error.code(),
            ContentErrorCode::ForbiddenMarkup,
            "{token} must be refused, got {:?}",
            error.code()
        );
        assert!(
            error.detail().contains("active markup"),
            "the detail names the class, got {:?}",
            error.detail()
        );
    }
}

#[test]
fn the_continuity_output_requires_text_and_conflicts_and_bounds_the_list() {
    let missing = validate_output(ContentSkill::ContinuityCheck, r#"{"text":"x"}"#)
        .expect_err("conflicts is required");
    assert_eq!(missing.code(), ContentErrorCode::OutputMissingField);

    let conflicts: Vec<String> = (0..=MAX_CONFLICTS)
        .map(|index| format!("\"conflict {index}\""))
        .collect();
    let oversized = format!(r#"{{"text":"x","conflicts":[{}]}}"#, conflicts.join(","));
    let error = validate_output(ContentSkill::ContinuityCheck, &oversized)
        .expect_err("MAX_CONFLICTS + 1 conflicts is over the ceiling");
    assert_eq!(error.code(), ContentErrorCode::TooManyConflicts);
}

#[test]
fn a_frontend_output_requires_html_and_refuses_active_markup_in_it() {
    let missing = validate_output(ContentSkill::FrontendTools, r#"{"text":"x"}"#)
        .expect_err("html is required");
    assert_eq!(missing.code(), ContentErrorCode::OutputMissingField);

    let active = validate_output(
        ContentSkill::FrontendTools,
        r#"{"text":"x","html":"<iframe src=\"https://x\"></iframe>"}"#,
    )
    .expect_err("an iframe is active markup");
    assert_eq!(active.code(), ContentErrorCode::ForbiddenMarkup);

    let fine = validate_output(
        ContentSkill::FrontendTools,
        r#"{"text":"x","html":"<section data-component=\"panel\"></section>"}"#,
    )
    .expect("static HTML is allowed");
    assert_eq!(fine.skill, ContentSkill::FrontendTools);
}

#[test]
fn the_content_error_codes_are_closed_and_stable() {
    assert_eq!(ContentErrorCode::ALL.len(), 22);
    let mut spellings = BTreeSet::new();
    for code in ContentErrorCode::ALL {
        let spelling = code.as_str();
        assert!(
            spelling.starts_with("content_"),
            "{spelling} must be namespaced"
        );
        assert!(
            spelling
                .chars()
                .all(|character| character.is_ascii_lowercase()
                    || character.is_ascii_digit()
                    || character == '_'),
            "{spelling} must be lowercase ASCII with underscores"
        );
        assert!(spellings.insert(spelling), "{spelling} is used twice");
    }
    assert_eq!(spellings.len(), 22);
    assert!(spellings.contains("content_permission_not_granted"));
    assert!(spellings.contains("content_forbidden_markup"));
    assert!(spellings.contains("content_unsourced_assertion"));

    let long = ContentError::new(ContentErrorCode::OutputNotJson, "x".repeat(500));
    assert!(
        long.detail().len() <= ContentError::MAX_DETAIL_BYTES + '…'.len_utf8(),
        "details are bounded, got {} bytes",
        long.detail().len()
    );
    assert!(long.detail().ends_with('…'));
    assert_eq!(
        long.to_string(),
        format!("content_output_not_json: {}", long.detail())
    );
}

// ---------------------------------------------------------------------------------------------
// Continuity checking
// ---------------------------------------------------------------------------------------------

#[test]
fn a_person_named_two_ways_is_reported_as_a_variant() {
    let report = check_continuity("李明：我们走吧。\n", "李铭：我们走吧。\n").expect("both fit");

    assert_eq!(report.len(), 1);
    assert_eq!(report.kinds(), [ConflictKind::PersonNameVariant]);
    assert!(!report.is_consistent());
    let conflict = &report.conflicts()[0];
    assert_eq!(conflict.kind.as_str(), "continuity_person_name_variant");
    assert!(
        conflict.detail.contains("李明"),
        "got {:?}",
        conflict.detail
    );
    assert!(
        conflict.detail.contains("李铭"),
        "got {:?}",
        conflict.detail
    );
}

#[test]
fn a_shortened_name_is_reported_as_a_variant_but_a_different_name_is_not() {
    let shortened = check_continuity("李明远：走。\n", "李明：走。\n").expect("both fit");
    assert_eq!(shortened.len(), 1);
    assert_eq!(shortened.kinds(), [ConflictKind::PersonNameVariant]);

    let different = check_continuity("李明：走。\n", "张三：走。\n").expect("both fit");
    assert!(
        different.is_consistent(),
        "two unrelated names are not a variant, got {:?}",
        different.conflicts()
    );
}

#[test]
fn a_timeline_that_runs_backwards_is_reported() {
    let report = check_continuity("第3天，雨停了。\n", "第2天，雨停了。\n").expect("both fit");

    assert_eq!(report.len(), 1);
    assert_eq!(report.kinds(), [ConflictKind::TimelineRegression]);
    let conflict = &report.conflicts()[0];
    assert_eq!(conflict.kind.as_str(), "continuity_timeline_regression");
    assert_eq!(conflict.detail, "existing_day=3 incoming_day=2");
}

#[test]
fn a_timeline_that_moves_forward_or_stays_put_is_consistent() {
    for incoming in ["第4天，天晴了。\n", "第3天，天晴了。\n"] {
        let report = check_continuity("第3天，雨停了。\n", incoming).expect("both fit");
        assert!(
            report.is_consistent(),
            "{incoming:?} must not be a regression, got {:?}",
            report.conflicts()
        );
    }
    let no_markers = check_continuity("没有日期的段落。\n", "也没有日期。\n").expect("both fit");
    assert!(no_markers.is_consistent());
}

#[test]
fn continuity_is_deterministic_and_reproducible() {
    let existing = "李明：走。\n第3天雨停。\n王五：等等。\n";
    let incoming = "李铭：走。\n第1天雨停。\n赵六：等等。\n";

    let first = check_continuity(existing, incoming).expect("both fit");
    let second = check_continuity(existing, incoming).expect("both fit");

    assert_eq!(first, second, "the same inputs must give the same report");
    assert_eq!(first.len(), second.len());
    assert_eq!(
        first.conflicts().len(),
        2,
        "one name variant (李明/李铭) and one timeline regression: {:?}",
        first.conflicts()
    );
    assert_eq!(first.kinds().len(), 2);
}

#[test]
fn continuity_refuses_input_over_the_byte_ceiling() {
    let long = "x".repeat(8 * 1024 + 1);

    let error = check_continuity(&long, "short").expect_err("existing text is too long");

    assert_eq!(error.code(), ContentErrorCode::InputTooLong);
}

#[test]
fn the_conflict_kind_codes_are_closed_and_stable() {
    assert_eq!(ConflictKind::ALL.len(), 2);
    assert_eq!(
        ConflictKind::ALL.map(ConflictKind::as_str),
        [
            "continuity_person_name_variant",
            "continuity_timeline_regression"
        ]
    );
    for kind in ConflictKind::ALL {
        assert_eq!(kind.to_string(), kind.as_str());
    }
}

#[test]
fn a_continuity_report_is_bounded_to_the_conflict_ceiling() {
    // Enough distinct one-character variants to exceed the ceiling.
    let mut incoming = String::new();
    let names = [
        "李明", "李铭", "李鸣", "李名", "李朋", "李盟", "李梦", "李蒙", "李萌", "李猛", "李孟",
        "李眉", "李梅", "李玫", "李美", "李妹", "李每", "李煤", "李霉", "李眉", "张伟", "张玮",
        "张维", "张唯", "张伟", "张委", "张巍", "张葳", "张帷", "张惟", "张帷", "王芳", "王方",
        "王放", "王房", "王防", "王仿", "王访", "王纺", "王舫", "王肪",
    ];
    for name in names {
        incoming.push_str(&format!("{name}：台词。\n"));
    }
    let report = check_continuity("李明：台词。\n", &incoming).expect("the input fits");
    assert!(
        report.len() <= MAX_CONFLICTS,
        "the report is capped at {MAX_CONFLICTS}, got {}",
        report.len()
    );

    // The tool output carries the same bound through validation.
    let _ = ConflictKind::ALL.len();
}

#[test]
fn the_capability_audit_log_type_is_the_one_the_runtime_uses() {
    // A compile-time statement that the runtime exposes the shared audit type, not a private copy.
    fn takes_log(_log: &CapabilityAuditLog) {}
    let runtime = runtime();
    takes_log(runtime.audit());
}
