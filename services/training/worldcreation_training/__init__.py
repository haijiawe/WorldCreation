"""Training support for WorldCreation (JOB-0012 first slice, JOB-0038 orchestration).

What lives here, and nothing else:

* :func:`~worldcreation_training.dataset.export_dataset` -- turn *accepted*
  proposals from a world archive into a leak-free SFT jsonl dataset plus a
  manifest that records its provenance (CAP-080).
* :func:`~worldcreation_training.plan.plan` -- decide whether this machine can
  actually train such a dataset, using explicit gates instead of optimism
  (CAP-112). ``run --dry-run`` generates and validates ``train_config.json``.
* :func:`~worldcreation_training.growth.export_growth_dataset` -- turn a growth
  journal (conversation/reflection events) into *redacted* SFT samples that each
  carry a verifiable provenance block, plus
  :func:`~worldcreation_training.growth.verify_growth_dataset`, which re-derives
  the export and fails when it no longer matches its source (CAP-080).
* :func:`~worldcreation_training.artifact.build_plan` -- materialise the plan as
  three deterministic files (``train_plan.json``, ``trainer_command.json``,
  ``peft_config.json``) bound to one ``plan_hash``, so an external trainer can be
  handed something instead of a printout.
* :class:`~worldcreation_training.progress.Progress` -- the phase/step/cancel
  state machine as pure arithmetic over a known step total.
* :mod:`~worldcreation_training.runstate` -- run state, checkpoints and the
  crash-recovery decision (``fail`` / ``reset`` / ``resume``), plus the tamper
  evidence that makes the decision safe to automate.
* :func:`~worldcreation_training.evalmetrics.audit_dataset` -- *counts* what a
  file can prove about a finished run (format compliance, length coverage,
  redaction residue). It is not loss, perplexity or accuracy and does not claim
  to be: evaluating a model needs a model runtime, which this package never loads.

**No function in this package starts a training process**; real training, model
download, progress streaming from a live loop and cancellation delivery belong to
the host. ``tests/test_no_spawn.py`` proves it by scanning this package's AST.
"""

from __future__ import annotations

from .artifact import (
    ARTIFACT_NAMES,
    INVOCATION_NAME,
    PEFT_NAME,
    PLAN_NAME,
    PlanArtifact,
    build_plan,
    compute_plan_hash,
    load_plan,
    validate_plan_document,
    write_plan,
)
from .dataset import (
    BEING_ACTION_KIND,
    DATASET_SCHEMA_VERSION,
    MANIFEST_NAME,
    JSONL_NAME,
    DatasetSummary,
    decode_being_action_payload,
    encode_being_action_payload,
    export_dataset,
    load_dataset,
    split_for_world,
)
from .errors import DataError, EnvironmentUnavailable, TrainingError, UsageError
from .evalmetrics import (
    AUDIT_CHECKS,
    EVAL_AUDIT_NAME,
    EvalAudit,
    adapter_digest,
    audit_dataset,
    validate_eval_audit,
    write_eval_audit,
)
from .growth import (
    DEFAULT_ANON_SALT,
    GROWTH_JSONL_NAME,
    GROWTH_MANIFEST_NAME,
    GrowthVerification,
    being_anon,
    export_growth_dataset,
    verify_growth_dataset,
)
from .plan import (
    Budget,
    CudaProbe,
    TrainPlan,
    estimate_params_billions,
    estimate_vram_gib,
    exit_code_for_plan,
    plan,
    probe_cuda,
    validate_train_config,
    write_train_config,
)
from .progress import Progress
from .runstate import (
    INTERRUPT_POLICIES,
    RunRecovery,
    abandon,
    begin,
    finish,
    inspect,
    read_checkpoint,
    read_state,
    record_step,
    write_checkpoint,
)

__version__ = "0.1.0"

__all__ = [
    "ARTIFACT_NAMES",
    "AUDIT_CHECKS",
    "BEING_ACTION_KIND",
    "Budget",
    "CudaProbe",
    "DATASET_SCHEMA_VERSION",
    "DEFAULT_ANON_SALT",
    "DataError",
    "DatasetSummary",
    "EVAL_AUDIT_NAME",
    "EnvironmentUnavailable",
    "EvalAudit",
    "GROWTH_JSONL_NAME",
    "GROWTH_MANIFEST_NAME",
    "GrowthVerification",
    "INTERRUPT_POLICIES",
    "INVOCATION_NAME",
    "JSONL_NAME",
    "MANIFEST_NAME",
    "PEFT_NAME",
    "PLAN_NAME",
    "PlanArtifact",
    "Progress",
    "RunRecovery",
    "TrainPlan",
    "TrainingError",
    "UsageError",
    "__version__",
    "abandon",
    "adapter_digest",
    "audit_dataset",
    "being_anon",
    "begin",
    "build_plan",
    "compute_plan_hash",
    "decode_being_action_payload",
    "encode_being_action_payload",
    "estimate_params_billions",
    "estimate_vram_gib",
    "exit_code_for_plan",
    "export_dataset",
    "export_growth_dataset",
    "finish",
    "inspect",
    "load_dataset",
    "load_plan",
    "plan",
    "probe_cuda",
    "read_checkpoint",
    "read_state",
    "record_step",
    "split_for_world",
    "validate_eval_audit",
    "validate_plan_document",
    "validate_train_config",
    "verify_growth_dataset",
    "write_checkpoint",
    "write_eval_audit",
    "write_plan",
    "write_train_config",
]