"""本批（p3-training-honesty）新增的「诚实化」契约：构造数据标记 + 已测量/未测量。

两半各自钉住一件事：

1. **构造数据标记**：`PROVENANCE.json` 存在且可解析，`synthetic` 是布尔 true；默认路径
   （导出数据集）**拒绝**它并报 `synthetic-input`，只有显式 `allow_synthetic=True` 才放行，
   且那是调用方自己写下的决定。写坏了的标记一律报错——写坏的标记会被当成「已标注」，
   比没有标记更危险。
2. **已测量 / 未测量**：`eval` 与 `progress` 的文档必须同时说明「哪些数是真的」和
   「哪些量根本没测、为什么」。被篡改（清空清单、抹掉原因、改状态词）会被拒。

数据文件本身一个字节都没改：这里校验的是标记和说明，不是内容。
"""

from __future__ import annotations

import json
from pathlib import Path

import pytest

from worldcreation_training.cli import main as cli_main
from worldcreation_training.dataset import (
    FIXTURE_PROVENANCE_KEYS,
    FIXTURE_PROVENANCE_NAME,
    assert_not_synthetic,
    export_dataset,
    read_archive,
    read_fixture_provenance,
)
from worldcreation_training.errors import DataError
from worldcreation_training.evalreport import (
    MEASURED_FIELDS,
    MEASURED_STATUS,
    NOT_MEASURED,
    evaluate_dataset,
    validate_eval_report,
)
from worldcreation_training.growth import export_growth_dataset, read_growth_archive
from worldcreation_training.progress import NOT_MEASURED as PROGRESS_NOT_MEASURED
from worldcreation_training.progress import Progress

FIXTURE_DIR = Path(__file__).resolve().parent / "fixtures" / "growth_archive_from_api"


def run_cli(*argv, capsys):
    code = cli_main(list(argv))
    return code, capsys.readouterr()

def test_the_fixture_carries_a_machine_readable_synthetic_marker():
    """标记必须是机器可读的：解析得出来，键齐全，synthetic 是布尔真值。"""
    document = json.loads((FIXTURE_DIR / FIXTURE_PROVENANCE_NAME).read_text(encoding="utf-8"))
    for key in FIXTURE_PROVENANCE_KEYS:
        assert key in document, f"{FIXTURE_PROVENANCE_NAME} 缺键 {key}"
    assert document["synthetic"] is True
    assert document["reason"].strip(), "没有原因就等于没说"


def test_the_reader_hands_the_marker_back_with_the_scan():
    """读取端把标记带出来，而不是丢掉：两个归档读取器都要带。"""
    provenance = read_fixture_provenance(FIXTURE_DIR)
    assert provenance is not None and provenance["synthetic"] is True
    assert read_growth_archive(FIXTURE_DIR).provenance == provenance
    # read_archive 要求目录里有 *.jsonl，这份 fixture 正好有 journal.jsonl
    assert read_archive(FIXTURE_DIR).provenance == provenance


def test_a_directory_without_the_marker_is_treated_as_real(tmp_path):
    """没有标记 = 声称自己是真的。这条是默认值，也是这份文件存在的理由。"""
    (tmp_path / "journal.jsonl").write_text("{}\n", encoding="utf-8")
    assert read_fixture_provenance(tmp_path) is None


def test_the_fixture_cannot_be_exported_as_if_it_were_real_data(tmp_path):
    """把 fixture 当真数据用：必须报错，不能静默接受。"""
    with pytest.raises(DataError) as excinfo:
        export_growth_dataset(FIXTURE_DIR, tmp_path / "out")
    assert excinfo.value.code == "synthetic-input"
    assert "构造数据" in excinfo.value.message
    assert not (tmp_path / "out" / "growth_samples.jsonl").exists(), "报错了就不许留下产物"


def test_the_sft_exporter_refuses_a_synthetic_archive_too(tmp_path):
    """两条导出路径都要拒绝：只堵一条等于没堵。"""
    with pytest.raises(DataError) as excinfo:
        export_dataset(FIXTURE_DIR, tmp_path / "out")
    assert excinfo.value.code == "synthetic-input"


def test_the_opt_in_is_explicit_and_does_not_change_the_default(tmp_path):
    """放行必须由调用方写出来；同一个目录，不写参数报错、写了参数成功。"""
    with pytest.raises(DataError):
        export_growth_dataset(FIXTURE_DIR, tmp_path / "refused")
    manifest = export_growth_dataset(FIXTURE_DIR, tmp_path / "allowed", allow_synthetic=True)
    assert manifest["sample_count"] == 3


def test_a_broken_marker_is_an_error_not_a_silent_accept(tmp_path):
    """写坏了的标记比没有标记更危险：它会被当成「已标注」，所以必须报错。"""
    for body in ('{"synthetic": tru', '{"synthetic": true}', '[1,2,3]'):
        directory = tmp_path / f"bad-{abs(hash(body))}"
        directory.mkdir()
        (directory / FIXTURE_PROVENANCE_NAME).write_text(body, encoding="utf-8")
        with pytest.raises(DataError) as excinfo:
            read_fixture_provenance(directory)
        assert excinfo.value.code == "fixture-provenance"


def test_synthetic_false_is_not_a_licence_to_export_anything():
    """synthetic=false 就是「这是真数据」，标记本身不阻止导出。"""
    assert_not_synthetic({"synthetic": False}, where="x", purpose="测试")
    assert_not_synthetic(None, where="x", purpose="测试")
    with pytest.raises(DataError):
        assert_not_synthetic({"synthetic": True, "reason": "r"}, where="x", purpose="测试")


def test_the_eval_document_says_what_it_measured_and_what_it_did_not(exported_dataset, tmp_path):
    """文档里必须同时有「数出来的」和「没测的」，两份都要能机器读。"""
    dataset, _ = exported_dataset(worlds=3, per_world=10)
    adapter = tmp_path / "adapter"
    adapter.mkdir()
    (adapter / "adapter_config.json").write_text("{}", encoding="utf-8")

    document = evaluate_dataset(dataset, adapter).document
    measured = document["measured"]
    assert measured["status"] == MEASURED_STATUS
    assert tuple(measured["fields"]) == MEASURED_FIELDS
    assert [item["metric"] for item in measured["not_measured"]] == [
        item["metric"] for item in NOT_MEASURED
    ]
    for item in measured["not_measured"]:
        assert item["reason"].strip(), f"{item['metric']} 没有给原因就等于没说"


def test_every_field_the_eval_claims_to_measure_really_exists(exported_dataset, tmp_path):
    """白名单里的路径必须真的能在文档里走通，否则「已测量」就是空话。"""
    dataset, _ = exported_dataset(worlds=3, per_world=10)
    adapter = tmp_path / "adapter"
    adapter.mkdir()
    (adapter / "adapter_config.json").write_text("{}", encoding="utf-8")
    document = evaluate_dataset(dataset, adapter).document

    for path in MEASURED_FIELDS:
        node = document
        for part in path.split("."):
            assert isinstance(node, dict) and part in node, f"{path} 在文档里断在 {part!r}"
            node = node[part]


def test_a_document_that_hides_its_unmeasured_metrics_is_refused(exported_dataset, tmp_path):
    """把 not_measured 删掉或改空：必须被拒，否则「未测量」可以被悄悄抹掉。"""
    dataset, _ = exported_dataset(worlds=3, per_world=10)
    adapter = tmp_path / "adapter"
    adapter.mkdir()
    (adapter / "adapter_config.json").write_text("{}", encoding="utf-8")
    document = evaluate_dataset(dataset, adapter).document

    with_hidden = json.loads(json.dumps(document))
    with_hidden["measured"]["not_measured"] = []
    with pytest.raises(DataError) as excinfo:
        validate_eval_report(with_hidden)
    assert excinfo.value.code == "eval-report-document"

    with_reason_removed = json.loads(json.dumps(document))
    with_reason_removed["measured"]["not_measured"][0]["reason"] = "   "
    with pytest.raises(DataError) as excinfo:
        validate_eval_report(with_reason_removed)
    assert excinfo.value.code == "eval-report-document"

    with_wrong_status = json.loads(json.dumps(document))
    with_wrong_status["measured"]["status"] = "assumed"
    with pytest.raises(DataError):
        validate_eval_report(with_wrong_status)


def test_the_text_output_announces_the_unmeasured_count_without_naming_a_score(
    exported_dataset, tmp_path, capsys
):
    """文本输出报条数，但不写 loss/perplexity 这些词——那条既有断言不能改弱。"""
    dataset, _ = exported_dataset(worlds=3, per_world=10)
    adapter = tmp_path / "adapter"
    adapter.mkdir()
    (adapter / "adapter_config.json").write_text("{}", encoding="utf-8")

    code, captured = run_cli(
        "eval", "--dataset", str(dataset), "--adapter", str(adapter), capsys=capsys
    )
    assert code == 0
    printed = captured.out
    assert f"not_measured {len(NOT_MEASURED)} metrics" in printed
    for word in ("loss", "perplexity", "accuracy", "bleu", "score="):
        assert word not in printed


# --- progress --------------------------------------------------------------


def test_the_progress_document_carries_its_unmeasured_list():
    """进度文档自己说清哪些量测不到，读的人不必去翻 README。"""
    document = Progress(4).to_document()
    assert [item["metric"] for item in document["not_measured"]] == [
        item["metric"] for item in PROGRESS_NOT_MEASURED
    ]
    for item in document["not_measured"]:
        assert item["reason"].strip()


def test_the_progress_text_output_prints_every_unmeasured_metric(capsys):
    code, captured = run_cli("progress", "--total-steps", "10", "--step", "4", capsys=capsys)
    assert code == 0
    for item in PROGRESS_NOT_MEASURED:
        assert f"not_measured {item['metric']}: " in captured.out


def test_a_state_document_without_the_unmeasured_list_still_round_trips():
    """not_measured 是说明不是状态：旧的状态文件不会因此变成不可读。"""
    document = Progress(4).to_document()
    del document["not_measured"]
    rebuilt = Progress.from_document(document)
    assert rebuilt.to_document()["not_measured"], "重建后必须自己把说明补回来"
    assert rebuilt.total_steps == 4


def test_the_unmeasured_list_cannot_be_mutated_through_the_document():
    """调用方改文档不能污染模块常量，否则下一份文档会说谎。"""
    document = Progress(4).to_document()
    document["not_measured"].clear()
    assert Progress(4).to_document()["not_measured"]