"""Redaction rules (CAP-080, JOB-0034).

The registry row for CAP-080 says the export must be redacted ("导出脱敏"). These
tests hold four separate claims apart, because they fail for different reasons:

* every rule actually fires -- a rule that never matches is a no-op, and a no-op
  "redaction" is exactly the bug a green suite loves to hide;
* redaction is idempotent -- "same sample redacted twice, same bytes";
* redaction is irreversible -- the identifier is gone in *every* encoded form,
  and two records that differ only by a name produce identical output;
* the rule set is closed -- no rule the manifest does not list can shape a sample.
"""

from __future__ import annotations

import dataclasses

import pytest

from conftest import (
    GROWTH_BEING_NAME,
    GROWTH_EMAIL,
    GROWTH_HEX_ID,
    GROWTH_PLACE_NAME,
    GROWTH_SECRET,
    GROWTH_URL,
    GROWTH_WORLD_NAME,
)
from worldcreation_training.redact import (
    PLACEHOLDERS,
    REDACTION_RULES,
    RedactionDictionary,
    RedactionOutcome,
    redact_fields,
    redact_text,
)


def leaky_dictionary() -> RedactionDictionary:
    return RedactionDictionary(
        being_names=[GROWTH_BEING_NAME],
        place_names=[GROWTH_PLACE_NAME],
        world_names=[GROWTH_WORLD_NAME],
    )


def leaky_text() -> str:
    return (
        f"{GROWTH_BEING_NAME}住在{GROWTH_PLACE_NAME}，世界是{GROWTH_WORLD_NAME}。"
        f"联系 {GROWTH_EMAIL}，详见 {GROWTH_URL}，"
        f"或打开 D:\\workspace\\notes\\secret.txt 与 {GROWTH_HEX_ID}，"
        f"令牌 {GROWTH_SECRET}。"
    )


def bigrams(value: str) -> list[str]:
    """Overlapping two-character slices: the smallest useful "trace" unit."""
    return [value[index : index + 2] for index in range(len(value) - 1)]


# --- the rule set is closed and every rule fires -----------------------------


def test_the_rule_set_is_closed_and_matches_the_manifest():
    assert REDACTION_RULES == (
        "r1-field-allowlist",
        "r2-name-dictionary",
        "r3-email",
        "r4-url",
        "r5-filesystem-path",
        "r6-opaque-id",
        "r7-secret-token",
    )
    # R1 drops a field instead of rewriting it, so it has no placeholder; every
    # other rule must have exactly one, or a sample would leak through a rule
    # that fires but writes the original text back.
    assert set(PLACEHOLDERS) == set(REDACTION_RULES) - {"r1-field-allowlist"}


def test_every_text_rule_actually_fires_on_the_leaky_sample():
    outcome = redact_text(leaky_text(), leaky_dictionary())
    assert outcome.rules == (
        "r2-name-dictionary",
        "r3-email",
        "r4-url",
        "r5-filesystem-path",
        "r6-opaque-id",
        "r7-secret-token",
    )
    assert all(count >= 1 for count in outcome.applied.values())


def test_the_empty_dictionary_still_redacts_free_text_patterns():
    """A world with no names.json still must not leak an e-mail or a token."""
    outcome = redact_text(leaky_text(), RedactionDictionary())
    assert "r2-name-dictionary" not in outcome.applied
    assert outcome.applied["r3-email"] == 1
    assert outcome.applied["r7-secret-token"] == 1
    assert GROWTH_EMAIL not in outcome.text


# --- names ---------------------------------------------------------------


def test_every_identifier_is_replaced_by_its_typed_placeholder():
    outcome = redact_text(leaky_text(), leaky_dictionary())
    assert "[being]" in outcome.text
    assert "[place]" in outcome.text
    assert "[world]" in outcome.text
    assert "[email]" in outcome.text
    assert "[url]" in outcome.text
    assert "[path]" in outcome.text
    assert "[id]" in outcome.text
    assert "[secret]" in outcome.text


def test_names_are_gone_in_every_encoded_form():
    """No plaintext, no prefix, no case-folded remnant of a name survives."""
    outcome = redact_text(leaky_text(), leaky_dictionary())
    lowered = outcome.text.lower()
    for identifier in (GROWTH_BEING_NAME, GROWTH_PLACE_NAME, GROWTH_WORLD_NAME):
        assert identifier not in outcome.text
        assert identifier.lower() not in lowered
        for slice_ in bigrams(identifier):
            assert slice_ not in outcome.text, f"{slice_!r} survived redaction"
    assert GROWTH_EMAIL not in outcome.text
    assert GROWTH_SECRET not in outcome.text
    assert GROWTH_HEX_ID not in outcome.text


def test_name_matching_is_case_insensitive():
    dictionary = RedactionDictionary(being_names=["Alice"])
    outcome = redact_text("ALICE and alice and Alice", dictionary)
    assert outcome.text == "[being] and [being] and [being]"
    assert outcome.applied["r2-name-dictionary"] == 3


def test_name_matching_is_longest_first():
    dictionary = RedactionDictionary(place_names=["青石镇", "青石"])
    outcome = redact_text("青石镇的青石", dictionary)
    assert outcome.text == "[place]的[place]"
    assert outcome.applied["r2-name-dictionary"] == 2


def test_being_wins_over_place_when_two_categories_share_a_name():
    dictionary = RedactionDictionary(being_names=["沈墨白"], place_names=["沈墨白"])
    assert redact_text("沈墨白", dictionary).text == "[being]"


def test_the_dictionary_counts_its_entries_and_normalises_them():
    dictionary = RedactionDictionary(
        being_names=[" 沈墨白 ", "", "沈墨白"], place_names=["青石镇"]
    )
    assert dictionary.entries == 2
    assert dictionary.being_names == ("沈墨白",)
    assert dictionary.is_empty() is False
    assert RedactionDictionary().is_empty() is True


def test_a_non_string_dictionary_entry_is_rejected_not_coerced():
    with pytest.raises(ValueError):
        RedactionDictionary(being_names=[123])  # type: ignore[list-item]


# --- idempotence ------------------------------------------------------------


def test_redacting_the_same_sample_twice_gives_identical_bytes():
    dictionary = leaky_dictionary()
    first = redact_text(leaky_text(), dictionary)
    second = redact_text(leaky_text(), dictionary)
    assert first.text == second.text
    assert first.applied == second.applied


def test_a_second_pass_over_redacted_text_changes_nothing():
    dictionary = leaky_dictionary()
    once = redact_text(leaky_text(), dictionary)
    twice = redact_text(once.text, dictionary)
    assert twice.text == once.text
    assert twice.applied == {}


def test_an_existing_placeholder_is_not_redacted_again():
    """A dictionary entry spelled like a placeholder must not eat the placeholder."""
    dictionary = RedactionDictionary(being_names=["being"])
    outcome = redact_text("[being] said being left", dictionary)
    assert outcome.text == "[being] said [being] left"
    assert outcome.applied["r2-name-dictionary"] == 1


def test_redact_fields_is_idempotent_per_field():
    dictionary = leaky_dictionary()
    values = {"system": f"你是{GROWTH_BEING_NAME}", "user": f"住在{GROWTH_PLACE_NAME}"}
    first, first_counts = redact_fields(values, dictionary)
    second, second_counts = redact_fields(first, dictionary)
    assert second == first
    assert first_counts == {"r2-name-dictionary": 2}
    assert second_counts == {}


# --- irreversibility --------------------------------------------------------


def test_the_outcome_carries_no_mapping_back_to_the_original():
    """The API can only hand back text and counts -- there is nothing to reverse."""
    names = [field.name for field in dataclasses.fields(RedactionOutcome)]
    assert names == ["text", "applied"]
    outcome = redact_text(leaky_text(), leaky_dictionary())
    assert not hasattr(outcome, "reverse")
    assert not hasattr(outcome, "originals")
    # Every value in ``applied`` is a count, never a replacement string.
    assert all(isinstance(count, int) and not isinstance(count, bool) for count in outcome.applied.values())
    assert all(count >= 1 for count in outcome.applied.values())
    # The redacted text never contains the original text as a substring.
    assert leaky_text() not in outcome.text


def test_two_records_differing_only_by_name_export_identically():
    """This is the falsifiable form of "不可逆推": the name is not an input at all."""
    dictionary = RedactionDictionary(
        being_names=["沈墨白", "李长风"], place_names=[GROWTH_PLACE_NAME]
    )
    template = "{}说：{place}的雨还没停。"
    first = redact_text(template.format("沈墨白", place=GROWTH_PLACE_NAME), dictionary)
    second = redact_text(template.format("李长风", place=GROWTH_PLACE_NAME), dictionary)
    assert first.text == second.text == "[being]说：[place]的雨还没停。"
    assert first.applied == second.applied


def test_redaction_does_not_encode_the_name_anywhere_in_the_output():
    """No hex digest of the name, no length hint encoded as a run of placeholders."""
    dictionary = RedactionDictionary(being_names=[GROWTH_BEING_NAME])
    outcome = redact_text(GROWTH_BEING_NAME * 3, dictionary)
    assert outcome.text == "[being][being][being]"


# --- individual pattern rules ----------------------------------------------


@pytest.mark.parametrize(
    "text, placeholder",
    [
        ("reach me at a.b+c@example.co.uk now", "[email]"),
        ("see https://example.com/x?y=1 for details", "[url]"),
        ("open D:\\workspace\\notes\\secret.txt please", "[path]"),
        ("open \\\\server\\share\\file.txt please", "[path]"),
        ("open /var/log/world.log please", "[path]"),
        ("id " + "f" * 64 + " ends", "[id]"),
        ("id " + "0" * 32 + " ends", "[id]"),
        ("token sk-live-ABCDEFGH12345678 ends", "[secret]"),
        ("header Bearer abcdefgh12345678 ends", "[secret]"),
    ],
)
def test_each_pattern_rule_redacts_its_shape(text, placeholder):
    outcome = redact_text(text, RedactionDictionary())
    assert placeholder in outcome.text
    assert outcome.applied


def test_a_plain_sentence_is_left_alone():
    text = "今天下了很久的雨，北门没有开。"
    outcome = redact_text(text, leaky_dictionary())
    assert outcome.text == text
    assert outcome.applied == {}


def test_an_empty_string_is_a_noop():
    outcome = redact_text("", leaky_dictionary())
    assert outcome.text == ""
    assert outcome.applied == {}