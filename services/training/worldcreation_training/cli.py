"""Command line entry point.

    python -m worldcreation_training export --archive <dir> --out <dir> [--eval-every N]
    python -m worldcreation_training plan   --dataset <dir> --base-model <id> [--json]
    python -m worldcreation_training run    --dataset <dir> --base-model <id> --out <dir> --dry-run
    python -m worldcreation_training eval   --dataset <dir> --adapter <dir> [--out <path>] [--json]
    python -m worldcreation_training eval-audit --dataset <dir> --adapter <dir> [--json]
    python -m worldcreation_training report --dataset <dir> [--out <path>] [--json]
    python -m worldcreation_training config --dataset <dir> --base-model <id> [--out <path>] [--json]
    python -m worldcreation_training plan-export --dataset <dir> --base-model <id> --out <dir> [--json]
    python -m worldcreation_training progress (--total-steps N | --out <dir>) [--step K] [--archive <dir>] [--json]
    python -m worldcreation_training run-state --out <dir> --action <action> [--json]
    python -m worldcreation_training growth-export --archive <dir> --out <dir> [--eval-every N]
    python -m worldcreation_training growth-verify --archive <dir> --dataset <dir> [--json]

Exit codes (contract 4.2): 0 success, 1 invalid data/config, 2 usage error,
3 environment unavailable (no GPU, too little VRAM, missing model artefact).
``report`` uses 0 even when it *finds* problems (a finding is not a failure);
``config`` writes its document either way and uses 3/1 only to report an unmet
hard gate. ``eval-audit`` uses 1 for a failed check, because "the audit ran and
the answer is wrong" is a finding a caller has to be able to fail on.

``growth-verify`` is a gate, not a report: it exits 1 when the export no longer
matches the growth archive, because "the dataset was not tampered with" is an
attestation a caller has to be able to fail on. That asymmetry with ``report`` is
deliberate and documented in the README.

``report`` is read-only with respect to the dataset: it reads ``sft.jsonl`` and
``manifest.json`` and never rewrites them. ``config`` writes one JSON document
and starts nothing. ``plan-export`` writes the three hand-off artefacts and starts
nothing either: the argv draft it writes is a *draft*, and the package never
imports :mod:`subprocess`.

**No path in this module starts a training process.** ``run`` without
``--dry-run`` is refused with exit 2 instead of doing something surprising; with
``--dry-run`` it generates and validates ``train_config.json`` and prints
``DRY RUN OK``. ``tests/test_no_spawn.py`` enforces the absence of spawn calls by
scanning the AST of every module in this package.

``progress`` and ``eval`` both measure rather than simulate. ``progress`` reads a
``run_state.json`` record (``--out``) and/or an exported dataset or journal
archive (``--archive``); a number it cannot compute is omitted from its document,
never printed as zero, and the text output says which artefact each counter came
from. ``eval`` computes dataset conformance, duplicate, redaction and length
metrics from ``sft.jsonl`` against the adapter digest; it runs no model and
prints no score.

All printed text is ASCII: the Windows console here is GBK and a stray emoji in
an error path would turn a clean exit code into a UnicodeEncodeError.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path
from typing import Any, Sequence

from . import __version__
from .artifact import (
    ARTIFACT_NAMES,
    PLAN_NAME,
    build_plan,
    load_plan,
    plan_summary_lines,
    write_plan,
)
from .config import (
    CONFIG_NAME,
    ConfigBundle,
    TrainKnobs,
    build_config,
    config_summary_lines,
    render_config,
    write_config,
)
from .dataset import (
    DEFAULT_EVAL_EVERY,
    MANIFEST_NAME,
    export_dataset,
)
from .errors import DataError, TrainingError, UsageError
from .evalreport import (
    DISCLAIMER as EVAL_REPORT_DISCLAIMER,
    EVAL_REPORT_NAME,
    TITLE as EVAL_REPORT_TITLE,
    eval_summary_lines,
    evaluate_dataset,
    render_eval_report,
    write_eval_report,
)
from .evalmetrics import (
    DEFAULT_OVERLONG_CHARS,
    EVAL_AUDIT_NAME,
    audit_dataset,
    audit_summary_lines,
    render_eval_audit,
    write_eval_audit,
)
from .growth import (
    DEFAULT_ANON_SALT,
    GROWTH_JSONL_NAME,
    GROWTH_MANIFEST_NAME,
    export_growth_dataset,
    growth_summary_lines,
    verify_growth_dataset,
    verify_summary_lines,
)
from .measure import measure_archive, measure_run_state, measurement_lines
from .plan import (
    Budget,
    exit_code_for_plan,
    plan,
    validate_train_config,
    write_train_config,
)
from .progress import PROGRESS_SCHEMA_VERSION, Progress
from .report import (
    REPORT_NAME,
    build_dataset_report,
    render_report,
    report_summary_lines,
    write_dataset_report,
)
from .runstate import (
    INTERRUPT_POLICIES,
    RUN_STATE_ACTIONS,
    abandon as abandon_run_state,
    begin as begin_run_state,
    finish as finish_run_state,
    inspect as inspect_run_state,
    record_step as record_run_state_step,
    status_summary_lines,
    write_checkpoint as write_run_checkpoint,
)


def _emit(text: str = "", *, stream: Any = None) -> None:
    """Print ASCII-only text so a GBK console can never raise mid-report."""
    target = stream if stream is not None else sys.stdout
    safe = text.encode("ascii", "backslashreplace").decode("ascii")
    target.write(safe + "\n")
    target.flush()


def _add_budget_arguments(parser: argparse.ArgumentParser) -> None:
    parser.add_argument("--epochs", type=int, default=Budget.epochs, help="training epochs (1-20)")
    parser.add_argument("--batch-size", type=int, default=Budget.batch_size, dest="batch_size")
    parser.add_argument("--grad-accum", type=int, default=Budget.grad_accum, dest="grad_accum")
    parser.add_argument(
        "--max-seq-len", type=int, default=Budget.max_seq_len, dest="max_seq_len"
    )
    parser.add_argument(
        "--learning-rate", type=float, default=Budget.learning_rate, dest="learning_rate"
    )
    parser.add_argument("--lora-rank", type=int, default=Budget.lora_rank, dest="lora_rank")
    parser.add_argument(
        "--lora-alpha", type=int, default=Budget.lora_alpha, dest="lora_alpha"
    )
    parser.add_argument(
        "--max-vram-gib", type=float, default=Budget.max_vram_gib, dest="max_vram_gib"
    )
    parser.add_argument(
        "--max-minutes", type=float, default=Budget.max_minutes, dest="max_minutes"
    )


def budget_from_args(args: argparse.Namespace) -> Budget:
    """Build a :class:`Budget` from CLI flags, keeping every unset default intact."""
    base = Budget()
    return Budget(
        max_vram_gib=getattr(args, "max_vram_gib", base.max_vram_gib),
        max_minutes=getattr(args, "max_minutes", base.max_minutes),
        epochs=getattr(args, "epochs", base.epochs),
        batch_size=getattr(args, "batch_size", base.batch_size),
        grad_accum=getattr(args, "grad_accum", base.grad_accum),
        max_seq_len=getattr(args, "max_seq_len", base.max_seq_len),
        learning_rate=getattr(args, "learning_rate", base.learning_rate),
        lora_rank=getattr(args, "lora_rank", base.lora_rank),
        lora_alpha=getattr(args, "lora_alpha", base.lora_alpha),
        seed=getattr(args, "seed", base.seed),
        method=getattr(args, "method", base.method),
        min_samples=base.min_samples,
    )


def _add_knob_arguments(parser: argparse.ArgumentParser) -> None:
    """Flags for ``config``.

    The defaults are **not** :class:`Budget`'s: contract 5.1.2 freezes the config
    hyperparameters (``micro_batch_size=1``, ``learning_rate=2e-4``) and those
    win over the first slice's planning defaults, which describe a different
    question ("can this machine run it" vs "what exactly would run").
    """
    knobs = TrainKnobs()
    parser.add_argument("--epochs", type=int, default=knobs.epochs)
    parser.add_argument(
        "--micro-batch-size", type=int, default=knobs.micro_batch_size, dest="micro_batch_size"
    )
    parser.add_argument(
        "--grad-accum",
        type=int,
        default=knobs.gradient_accumulation_steps,
        dest="grad_accum",
    )
    parser.add_argument(
        "--learning-rate", type=float, default=knobs.learning_rate, dest="learning_rate"
    )
    parser.add_argument(
        "--warmup-ratio", type=float, default=knobs.warmup_ratio, dest="warmup_ratio"
    )
    parser.add_argument(
        "--max-seq-len", type=int, default=knobs.max_seq_len, dest="max_seq_len"
    )
    parser.add_argument("--seed", type=int, default=knobs.seed)
    parser.add_argument("--lora-rank", type=int, default=knobs.r, dest="lora_rank")
    parser.add_argument("--lora-alpha", type=int, default=knobs.alpha, dest="lora_alpha")
    parser.add_argument(
        "--lora-dropout", type=float, default=knobs.dropout, dest="lora_dropout"
    )


def knobs_from_args(args: argparse.Namespace) -> TrainKnobs:
    """Build :class:`TrainKnobs` from CLI flags, keeping unset defaults intact."""
    base = TrainKnobs()
    return TrainKnobs(
        r=getattr(args, "lora_rank", base.r),
        alpha=getattr(args, "lora_alpha", base.alpha),
        dropout=getattr(args, "lora_dropout", base.dropout),
        target_modules=base.target_modules,
        epochs=getattr(args, "epochs", base.epochs),
        micro_batch_size=getattr(args, "micro_batch_size", base.micro_batch_size),
        gradient_accumulation_steps=getattr(args, "grad_accum", base.gradient_accumulation_steps),
        learning_rate=getattr(args, "learning_rate", base.learning_rate),
        warmup_ratio=getattr(args, "warmup_ratio", base.warmup_ratio),
        max_seq_len=getattr(args, "max_seq_len", base.max_seq_len),
        seed=getattr(args, "seed", base.seed),
        bf16=base.bf16,
        gradient_checkpointing=base.gradient_checkpointing,
    )


def _out_file(out: Path | None, default_dir: Path, filename: str) -> Path:
    """Resolve ``--out`` to a file path.

    A path that exists as a directory, or one with no suffix, is treated as the
    directory to write ``filename`` into; anything else is the file itself.
    """
    if out is None:
        return default_dir / filename
    candidate = Path(out)
    if candidate.is_dir() or not candidate.suffix:
        return candidate / filename
    return candidate


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="worldcreation_training",
        description=(
            "WorldCreation training support: export SFT datasets and judge training "
            "feasibility. This slice never starts a training process."
        ),
    )
    parser.add_argument("--version", action="version", version=f"worldcreation_training {__version__}")
    subparsers = parser.add_subparsers(dest="command", required=True, metavar="COMMAND")

    export_parser = subparsers.add_parser(
        "export", help="export SFT jsonl + manifest from an accepted-proposal archive"
    )
    export_parser.add_argument("--archive", required=True, type=Path, help="world archive directory")
    export_parser.add_argument("--out", required=True, type=Path, help="dataset output directory")
    export_parser.add_argument(
        "--eval-every",
        type=int,
        default=DEFAULT_EVAL_EVERY,
        dest="eval_every",
        help=f"one eval world per N worlds (default {DEFAULT_EVAL_EVERY}, minimum 2)",
    )
    export_parser.set_defaults(handler=_cmd_export)

    plan_parser = subparsers.add_parser(
        "plan", help="judge whether this machine can run the job (read-only)"
    )
    plan_parser.add_argument("--dataset", required=True, type=Path, help="dataset directory")
    plan_parser.add_argument("--base-model", required=True, dest="base_model", help="base model id")
    plan_parser.add_argument("--json", action="store_true", dest="as_json", help="print JSON")
    _add_budget_arguments(plan_parser)
    plan_parser.set_defaults(handler=_cmd_plan)

    run_parser = subparsers.add_parser(
        "run", help="generate and validate a train config; only --dry-run is supported"
    )
    run_parser.add_argument("--dataset", required=True, type=Path, help="dataset directory")
    run_parser.add_argument("--base-model", required=True, dest="base_model", help="base model id")
    run_parser.add_argument("--out", required=True, type=Path, help="run output directory")
    run_parser.add_argument(
        "--dry-run",
        action="store_true",
        dest="dry_run",
        help="required: only generate and validate train_config.json",
    )
    run_parser.add_argument("--json", action="store_true", dest="as_json", help="print JSON")
    _add_budget_arguments(run_parser)
    run_parser.set_defaults(handler=_cmd_run)

    eval_parser = subparsers.add_parser(
        "eval",
        help="measure dataset conformance, duplicates, residue and lengths; runs no model",
    )
    eval_parser.add_argument("--dataset", required=True, type=Path, help="dataset directory")
    eval_parser.add_argument("--adapter", required=True, type=Path, help="adapter directory")
    eval_parser.add_argument(
        "--out",
        type=Path,
        default=None,
        help=f"file or directory to write the report to (default: print only, no {EVAL_REPORT_NAME})",
    )
    eval_parser.add_argument(
        "--json",
        action="store_true",
        dest="as_json",
        help="print the report document as JSON, write nothing",
    )
    eval_parser.set_defaults(handler=_cmd_eval)

    eval_audit_parser = subparsers.add_parser(
        "eval-audit",
        help="count format compliance, length coverage and redaction residue; runs no model",
    )
    eval_audit_parser.add_argument("--dataset", required=True, type=Path, help="dataset directory")
    eval_audit_parser.add_argument(
        "--adapter", required=True, type=Path, help="adapter directory from a finished run"
    )
    eval_audit_parser.add_argument(
        "--out",
        type=Path,
        default=None,
        help=f"file or directory to write the audit to (default: ./{EVAL_AUDIT_NAME})",
    )
    eval_audit_parser.add_argument(
        "--overlong-chars",
        type=int,
        default=DEFAULT_OVERLONG_CHARS,
        dest="overlong_chars",
        help=f"completion length counted as overlong (default {DEFAULT_OVERLONG_CHARS})",
    )
    eval_audit_parser.add_argument(
        "--json", action="store_true", dest="as_json", help="print JSON, write nothing"
    )
    eval_audit_parser.set_defaults(handler=_cmd_eval_audit)

    report_parser = subparsers.add_parser(
        "report", help="write a dataset health report (read-only; findings are not failures)"
    )
    report_parser.add_argument("--dataset", required=True, type=Path, help="dataset directory")
    report_parser.add_argument(
        "--out",
        type=Path,
        default=None,
        help=f"file or directory to write (default: <dataset>/{REPORT_NAME})",
    )
    report_parser.add_argument("--json", action="store_true", dest="as_json", help="print JSON")
    report_parser.set_defaults(handler=_cmd_report)

    config_parser = subparsers.add_parser(
        "config", help="write a reproducible training config with a config_hash"
    )
    config_parser.add_argument("--dataset", required=True, type=Path, help="dataset directory")
    config_parser.add_argument("--base-model", required=True, dest="base_model", help="base model id")
    config_parser.add_argument(
        "--out",
        type=Path,
        default=None,
        help=f"file or directory to write (default: ./{CONFIG_NAME})",
    )
    config_parser.add_argument("--json", action="store_true", dest="as_json", help="print JSON")
    _add_knob_arguments(config_parser)
    config_parser.set_defaults(handler=_cmd_config)

    plan_export_parser = subparsers.add_parser(
        "plan-export",
        help="write train_plan.json + trainer_command.json + peft_config.json (deterministic)",
    )
    plan_export_parser.add_argument("--dataset", required=True, type=Path, help="dataset directory")
    plan_export_parser.add_argument(
        "--base-model", required=True, dest="base_model", help="base model id"
    )
    plan_export_parser.add_argument("--out", required=True, type=Path, help="artefact output directory")
    plan_export_parser.add_argument("--json", action="store_true", dest="as_json", help="print JSON")
    _add_knob_arguments(plan_export_parser)
    plan_export_parser.set_defaults(handler=_cmd_plan_export)

    plan_verify_parser = subparsers.add_parser(
        "plan-verify", help="validate an artefact directory and attest its plan hashes"
    )
    plan_verify_parser.add_argument(
        "--plan", required=True, type=Path, help="train_plan.json (or the directory holding it)"
    )
    plan_verify_parser.add_argument(
        "--out",
        type=Path,
        default=None,
        help="directory holding the two drafts (default: the plan's own directory)",
    )
    plan_verify_parser.add_argument("--json", action="store_true", dest="as_json", help="print JSON")
    plan_verify_parser.set_defaults(handler=_cmd_plan_verify)

    progress_parser = subparsers.add_parser(
        "progress",
        help="report progress measured from run_state.json and/or a dataset or journal archive",
    )
    progress_source = progress_parser.add_mutually_exclusive_group()
    progress_source.add_argument(
        "--total-steps",
        type=int,
        default=None,
        dest="total_steps",
        help="planned step count; a caller claim, not an observation (use --out to measure)",
    )
    progress_source.add_argument(
        "--out",
        type=Path,
        default=None,
        help="run output directory: step and total_steps are read from run_state.json",
    )
    progress_parser.add_argument(
        "--archive",
        type=Path,
        default=None,
        help="exported dataset or journal archive to count (samples, bytes, kinds, ticks)",
    )
    progress_parser.add_argument(
        "--step",
        type=int,
        default=0,
        help="advance this many steps; only valid with --total-steps (default 0)",
    )
    progress_parser.add_argument(
        "--seconds-per-step",
        type=float,
        default=None,
        dest="seconds_per_step",
        help="measured per-step cost; omit to get an honest null ETA",
    )
    progress_parser.add_argument("--cancel", default=None, help="request a cancel with this reason")
    progress_parser.add_argument(
        "--after-cancel",
        choices=("none", "acknowledge", "advance"),
        default="none",
        dest="after_cancel",
        help="what to do after a cancel request (advance proves the refusal)",
    )
    progress_parser.add_argument("--json", action="store_true", dest="as_json", help="print JSON")
    # The parser is stashed so a handler can report a usage error in argparse's own
    # form (usage line plus exit 2) when no source at all was named.
    progress_parser.set_defaults(handler=_cmd_progress, _progress_parser=progress_parser)

    run_state_parser = subparsers.add_parser(
        "run-state", help="inspect or drive an output directory's run state (crash recovery)"
    )
    run_state_parser.add_argument("--out", required=True, type=Path, help="run output directory")
    run_state_parser.add_argument(
        "--action",
        required=True,
        choices=RUN_STATE_ACTIONS,
        help="what to read or write; 'inspect' is read-only",
    )
    run_state_parser.add_argument("--plan", type=Path, default=None, help="train_plan.json to bind to")
    run_state_parser.add_argument(
        "--total-steps", type=int, default=None, dest="total_steps", help="planned step count"
    )
    run_state_parser.add_argument("--step", type=int, default=None, help="current optimizer step")
    run_state_parser.add_argument(
        "--on-interrupt",
        choices=INTERRUPT_POLICIES,
        default="fail",
        dest="on_interrupt",
        help="what 'begin' does when a previous run did not finish",
    )
    run_state_parser.add_argument(
        "--cancel-reason",
        default="",
        dest="cancel_reason",
        help="reason recorded by --action abandon",
    )
    run_state_parser.add_argument("--json", action="store_true", dest="as_json", help="print JSON")
    run_state_parser.set_defaults(handler=_cmd_run_state)

    growth_export_parser = subparsers.add_parser(
        "growth-export",
        help="export redacted growth samples + provenance manifest from a growth journal",
    )
    growth_export_parser.add_argument(
        "--archive", required=True, type=Path, help="growth journal directory (*.jsonl)"
    )
    growth_export_parser.add_argument("--out", required=True, type=Path, help="dataset output directory")
    growth_export_parser.add_argument(
        "--eval-every",
        type=int,
        default=DEFAULT_EVAL_EVERY,
        dest="eval_every",
        help=f"one eval world per N worlds (default {DEFAULT_EVAL_EVERY}, minimum 2)",
    )
    growth_export_parser.add_argument(
        "--anon-salt",
        default=DEFAULT_ANON_SALT,
        dest="anon_salt",
        help="salt for the being pseudonym (caller input, never written to any artifact)",
    )
    growth_export_parser.add_argument(
        "--exported-at",
        default=None,
        dest="exported_at",
        help="explicit UTC stamp YYYY-MM-DDTHH:MM:SSZ; the tool never reads the clock",
    )
    growth_export_parser.set_defaults(handler=_cmd_growth_export)

    growth_verify_parser = subparsers.add_parser(
        "growth-verify",
        help="re-derive the growth export from its archive and attest it (gate: exit 1 on drift)",
    )
    growth_verify_parser.add_argument(
        "--archive", required=True, type=Path, help="growth journal directory (*.jsonl)"
    )
    growth_verify_parser.add_argument("--dataset", required=True, type=Path, help="dataset directory")
    growth_verify_parser.add_argument(
        "--anon-salt",
        default=DEFAULT_ANON_SALT,
        dest="anon_salt",
        help="the salt the export was produced with (must match, or every sample fails)",
    )
    growth_verify_parser.add_argument(
        "--eval-every",
        type=int,
        default=None,
        dest="eval_every",
        help="override the manifest's eval_every for the re-derivation (diagnostic only)",
    )
    growth_verify_parser.add_argument("--json", action="store_true", dest="as_json", help="print JSON")
    growth_verify_parser.set_defaults(handler=_cmd_growth_verify)

    return parser


# --- handlers ---------------------------------------------------------------


def _cmd_export(args: argparse.Namespace) -> int:
    manifest = export_dataset(args.archive, args.out, eval_every=args.eval_every)
    _emit(f"EXPORT OK {manifest['sample_count']} samples")
    _emit(f"worlds {len(manifest['worlds'])} content_hashes {len(manifest['content_hashes'])}")
    _emit(f"split train {manifest['split_counts']['train']} eval {manifest['split_counts']['eval']}")
    _emit(f"skipped rejected {manifest['skipped']['rejected']} other_kind {manifest['skipped']['other_kind']}")
    _emit(f"dataset_hash {manifest['dataset_hash']}")
    _emit(f"wrote {Path(args.out) / 'sft.jsonl'}")
    _emit(f"wrote {Path(args.out) / MANIFEST_NAME}")
    return 0


def _print_plan(train_plan: Any) -> None:
    _emit(f"feasible {train_plan.feasible}")
    _emit(f"reasons {','.join(train_plan.reasons) if train_plan.reasons else '-'}")
    _emit(
        f"dataset samples {train_plan.dataset.sample_count} "
        f"train {train_plan.dataset.split_counts['train']} eval {train_plan.dataset.split_counts['eval']}"
    )
    _emit(f"dataset_hash {train_plan.dataset.dataset_hash}")
    _emit(f"params_billions {train_plan.params_billions}")
    _emit(
        f"estimate steps {train_plan.estimated['steps']} "
        f"minutes {train_plan.estimated['minutes']} vram_gib {train_plan.estimated['vram_gib']}"
    )
    cuda = train_plan.cuda
    _emit(
        f"cuda available {cuda.available} devices {cuda.device_count} "
        f"vram_gib {cuda.total_vram_gib} source {cuda.source} name {cuda.name or '-'}"
    )


def _cmd_plan(args: argparse.Namespace) -> int:
    train_plan = plan(args.dataset, base_model=args.base_model, budget=budget_from_args(args))
    if args.as_json:
        _emit(json.dumps(train_plan.to_dict(), ensure_ascii=True, indent=2))
    else:
        _print_plan(train_plan)
    return exit_code_for_plan(train_plan)


def _cmd_run(args: argparse.Namespace) -> int:
    if not args.dry_run:
        raise UsageError(
            "run: this slice never starts training; re-run with --dry-run "
            "to generate and validate train_config.json",
            code="dry-run-required",
        )
    train_plan = plan(args.dataset, base_model=args.base_model, budget=budget_from_args(args))
    if not train_plan.feasible:
        _print_plan(train_plan)
        _emit("not writing train_config.json: plan is not feasible")
        return exit_code_for_plan(train_plan)

    config = dict(train_plan.config)
    config["output_dir"] = str(Path(args.out).expanduser().resolve())
    validate_train_config(config, require_output_dir=True)
    written = write_train_config(args.out, config)
    if args.as_json:
        _emit(json.dumps(config, ensure_ascii=True, indent=2))
    _print_plan(train_plan)
    _emit(f"wrote {written}")
    _emit("DRY RUN OK")
    return 0


def _cmd_eval(args: argparse.Namespace) -> int:
    """Measure the dataset an adapter would be evaluated on; never invent a score.

    Exit 0 means the report was produced: a dataset with duplicate rows or wide
    lengths is a measurement, not a failure. Exit 1 means an input is missing or
    unusable. The adapter is checked before the dataset so a missing artefact is
    reported as such instead of as a dataset problem.
    """
    dataset_dir = Path(args.dataset)
    adapter_dir = Path(args.adapter)
    if not dataset_dir.is_dir():
        raise DataError(f"eval: dataset directory not found: {dataset_dir}", code="dataset-missing")
    if not adapter_dir.is_dir():
        raise DataError(f"eval: adapter directory not found: {adapter_dir}", code="adapter-missing")
    report = evaluate_dataset(dataset_dir, adapter_dir)
    document = report.document
    if args.as_json:
        _emit(render_eval_report(document).rstrip("\n"))
        return report.exit_code

    dataset_block = document["dataset"]
    adapter_block = document["adapter"]
    adapter_files = ",".join(adapter_block["files"][:8]) if adapter_block["files"] else "-"
    _emit(EVAL_REPORT_TITLE)
    _emit(EVAL_REPORT_DISCLAIMER)
    _emit(f"dataset {dataset_dir}")
    _emit(f"adapter {adapter_dir}")
    _emit(
        f"samples {dataset_block['sample_count']} "
        f"eval_samples {dataset_block['split_counts']['eval']}"
    )
    _emit(f"dataset_hash {dataset_block['dataset_hash']}")
    _emit(f"adapter_files {adapter_block['file_count']} {adapter_files}")
    for line in eval_summary_lines(report):
        _emit(line)
    if args.out is not None:
        written = write_eval_report(
            _out_file(args.out, Path.cwd(), EVAL_REPORT_NAME), document
        )
        _emit(f"wrote {written}")
    return report.exit_code


def _cmd_eval_audit(args: argparse.Namespace) -> int:
    """Count what can be counted without a model; never invent a score.

    Exit 1 means a check *failed* (that is a finding), exit 3 means the adapter
    artefact is absent (that is an environment problem, and the one case a
    placeholder must never answer with zeros).
    """
    audit = audit_dataset(
        args.dataset, args.adapter, overlong_chars=args.overlong_chars
    )
    if args.as_json:
        _emit(render_eval_audit(audit.document).rstrip("\n"))
        return audit.exit_code
    target = _out_file(args.out, Path.cwd(), EVAL_AUDIT_NAME)
    written = write_eval_audit(target, audit.document)
    for line in audit_summary_lines(audit):
        _emit(line)
    _emit(f"wrote {written}")
    return audit.exit_code


def _cmd_plan_export(args: argparse.Namespace) -> int:
    """Write the three hand-off artefacts. Deterministic: no clock, no path, no probe.

    This is the command that makes ``plan`` inspectable by another process: the
    trainer receives one JSON plan, one PEFT-shaped draft and one argv draft, all
    bound to the same ``plan_hash``.
    """
    artifact = build_plan(
        args.dataset, base_model=args.base_model, knobs=knobs_from_args(args)
    )
    if args.as_json:
        _emit(json.dumps(artifact.document, ensure_ascii=True, indent=2))
        if args.out is not None:
            write_plan(args.out, artifact)
        return 0

    written = write_plan(args.out, artifact)
    for line in plan_summary_lines(artifact):
        _emit(line)
    for path in written:
        _emit(f"wrote {path}")
    return 0


def _cmd_plan_verify(args: argparse.Namespace) -> int:
    """Re-validate a written artefact and attest that all three files agree.

    A gate, like ``growth-verify``: exit 1 when the drafts do not carry the plan's
    own hash, because a trainer acting on a stale draft is exactly the accident
    this check exists to prevent.
    """
    plan_source = Path(args.plan)
    plan_dir = plan_source if plan_source.is_dir() else plan_source.parent
    plan_file = plan_dir / PLAN_NAME if plan_source.is_dir() else plan_source
    document = load_plan(plan_file)
    drafts_dir = Path(args.out) if args.out is not None else plan_dir

    mismatches: list[str] = []
    present: list[str] = []
    for name in ARTIFACT_NAMES[1:]:
        candidate = drafts_dir / name
        if not candidate.is_file():
            mismatches.append(f"{name}:missing")
            continue
        present.append(name)
        try:
            draft = json.loads(candidate.read_text(encoding="utf-8"))
        except json.JSONDecodeError:
            mismatches.append(f"{name}:json")
            continue
        if not isinstance(draft, dict) or draft.get("plan_hash") != document["plan_hash"]:
            mismatches.append(f"{name}:plan-hash-mismatch")

    report = {
        "plan_hash": document["plan_hash"],
        "total_steps": document["schedule"]["total_steps"],
        "files": list(ARTIFACT_NAMES),
        "present": present,
        "mismatches": mismatches,
        "verified": not mismatches,
    }
    if args.as_json:
        _emit(json.dumps(report, ensure_ascii=True, indent=2))
    else:
        _emit(f"PLAN VERIFY {'OK' if report['verified'] else 'FAILED'}")
        _emit(f"plan_hash {report['plan_hash']} total_steps {report['total_steps']}")
        _emit(f"present {','.join(present) if present else '-'}")
        _emit(f"mismatches {','.join(mismatches) if mismatches else '-'}")
    return 0 if report["verified"] else 1


def _cmd_progress(args: argparse.Namespace) -> int:
    """Report progress, measured from artifacts when the caller points at one.

    Three modes, and the document says which ran:

    * ``--out`` -- step, total and phase are read from ``run_state.json`` by
      :func:`worldcreation_training.measure.measure_run_state`, so a printed step
      was observed. ``--step`` is refused here: a measured step is not a knob.
    * ``--archive`` alone -- nothing about a step machine can be measured, so the
      document reports the archive counters only (``measured_only: true``) rather
      than inventing a denominator for a run nobody described.
    * ``--total-steps`` -- the step count is the caller's claim, so
      ``measurement`` is ``None`` and the text output says so in as many words.

    ``--archive`` may also accompany ``--out`` or ``--total-steps`` to report the
    counters of the data the run produced. ``--seconds-per-step`` stays a
    caller-supplied number: omitting it prints ``eta_seconds: null`` -- an unknown
    ETA reported as unknown. ``--after-cancel advance`` proves the refusal by
    exiting 1 with ``progress-cancelled`` instead of quietly stepping.
    """
    if args.total_steps is None and args.out is None and args.archive is None:
        parser = getattr(args, "_progress_parser", None)
        message = (
            "progress: pass --out <dir> or --archive <dir> to measure, or --total-steps N "
            "to report a caller claim; with none of them there is nothing to report"
        )
        if parser is not None:
            parser.error(message)  # argparse form: usage on stderr, exit 2
        raise UsageError(message, code="progress-source")

    measurements: list[dict[str, Any]] = []
    if args.total_steps is None and args.out is None:
        # Archive only: a step machine with no run to describe would need a
        # denominator nobody supplied, so this mode reports counters alone.
        if args.step:
            raise UsageError(
                "progress: --step needs --total-steps or --out; an archive has no step",
                code="progress-steps",
            )
        document: dict[str, Any] = {
            "schema_version": PROGRESS_SCHEMA_VERSION,
            "measured_only": True,
            "measurement": [measure_archive(args.archive)],
        }
        if args.as_json:
            _emit(json.dumps(document, ensure_ascii=True, indent=2))
        else:
            for line in measurement_lines(document["measurement"][0]):
                _emit(line)
        return 0

    if args.out is not None:
        state = measure_run_state(args.out)
        if not state["present"]:
            raise DataError(
                f"progress: no run_state.json under {Path(args.out)}; there is nothing to "
                "measure, and reporting 0 steps would claim there is",
                code="measure-run-state-missing",
            )
        if args.step:
            raise UsageError(
                "progress: --step cannot be combined with --out; the step is read from "
                "run_state.json, not advanced by hand",
                code="progress-steps",
            )
        measurements.append(state)
        total_steps = state["total_steps"]
        measured_step = state["step"]
        measured_phase = state["phase"]
    else:
        total_steps = args.total_steps
        measured_step = args.step
        measured_phase = None

    progress = Progress(total_steps)
    progress.start()
    if measured_step:
        progress.advance(measured_step)
    # A measured terminal phase is mirrored, not overruled: the state machine is
    # reporting the same run the state file describes.
    if measured_phase == "completed":
        progress.finish()
    elif measured_phase == "failed":
        progress.fail("run_state.json records phase failed")
    elif measured_phase == "cancelled":
        progress.request_cancel("run_state.json records phase cancelled")
        progress.acknowledge_cancel()

    if args.archive is not None:
        measurements.append(measure_archive(args.archive))

    # ``cancel_accepted`` is always present so the printed shape does not depend
    # on whether a cancel happened: a caller can diff two documents field by field.
    cancel_accepted = False
    if args.cancel is not None:
        cancel_accepted = progress.request_cancel(args.cancel)
        if args.after_cancel == "acknowledge":
            progress.acknowledge_cancel()
        elif args.after_cancel == "advance":
            progress.advance(1)
    document: dict[str, Any] = dict(progress.to_document())
    document["cancel_accepted"] = cancel_accepted
    document["eta_seconds"] = progress.eta_seconds(args.seconds_per_step)
    document["fraction_basis_points"] = progress.fraction_basis_points()
    # ``None`` means "nothing was measured", which is different from measuring
    # zero; the key is always present so the shape stays stable.
    document["measurement"] = measurements or None
    if args.as_json:
        _emit(json.dumps(document, ensure_ascii=True, indent=2))
    else:
        _emit(f"PROGRESS {document['phase']} step {document['step']}/{document['total_steps']} "
              f"({document['fraction_basis_points']} bp)")
        _emit(
            "eta_seconds "
            + ("unknown" if document["eta_seconds"] is None else str(document["eta_seconds"]))
        )
        _emit(
            f"cancel_requested {document['cancel_requested']} "
            f"cancel_reason {document['cancel_reason'] if document['cancel_reason'] else '-'}"
        )
        if measurements:
            for measurement in measurements:
                for line in measurement_lines(measurement):
                    _emit(line)
        else:
            _emit(
                "measured none: --total-steps and --step are the caller's claim; pass "
                "--out <dir> or --archive <dir> to report measured numbers"
            )
        # 文档里的 not_measured 块也打出来：读者不必加 --json 才知道哪些量没测。
        for item in document["not_measured"]:
            _emit(f"not_measured {item['metric']}: {item['reason']}")
    # A cancelled run reports success: cancelling is a valid, requested outcome.
    return 0


def _run_state_plan_binding(args: argparse.Namespace) -> tuple[str, int]:
    """Resolve ``--plan`` to ``(plan_hash, total_steps)``.

    The state document is bound to a plan hash on purpose: a state file that
    describes a different plan is not resumable, and silently reusing it would
    continue the wrong run.
    """
    if args.plan is None:
        raise UsageError(
            "run-state: --plan <train_plan.json> is required; the state is bound to a "
            "plan hash",
            code="run-state-document",
        )
    plan_source = Path(args.plan)
    plan_file = (plan_source / PLAN_NAME) if plan_source.is_dir() else plan_source
    document = load_plan(plan_file)
    total = int(document["schedule"]["total_steps"])
    if args.total_steps is not None and args.total_steps != total:
        raise UsageError(
            f"run-state: --total-steps {args.total_steps} disagrees with the plan's "
            f"{total}",
            code="run-state-document",
        )
    return str(document["plan_hash"]), total


def _cmd_run_state(args: argparse.Namespace) -> int:
    """Inspect or drive the crash-recovery state of one output directory."""
    out = Path(args.out)
    if args.action == "inspect":
        status = inspect_run_state(out)
        if args.as_json:
            _emit(json.dumps(status, ensure_ascii=True, indent=2))
        else:
            for line in status_summary_lines(status):
                _emit(line)
        return 0 if status["consistent"] else 1

    plan_hash, total_steps = _run_state_plan_binding(args)

    if args.action == "begin":
        recovery = begin_run_state(
            out,
            plan_hash=plan_hash,
            total_steps=total_steps,
            on_interrupt=args.on_interrupt,
        )
        document: dict[str, Any] = recovery.to_document()
        if args.as_json:
            _emit(json.dumps(document, ensure_ascii=True, indent=2))
        else:
            _emit(f"RUN STATE begin {recovery.action} step {recovery.step}/{recovery.total_steps}")
            _emit(f"plan_hash {plan_hash} interruptions {document['state']['interruptions']}")
            for line in status_summary_lines(inspect_run_state(out)):
                _emit(line)
        return 0

    if args.action == "step":
        if args.step is None:
            raise UsageError("run-state: --action step needs --step", code="run-state-document")
        updated = record_run_state_step(out, plan_hash=plan_hash, step=args.step)
        if args.as_json:
            _emit(json.dumps(updated, ensure_ascii=True, indent=2))
        else:
            _emit(f"RUN STATE step {updated['step']}/{updated['total_steps']}")
        return 0

    if args.action == "checkpoint":
        if args.step is None:
            raise UsageError(
                "run-state: --action checkpoint needs --step", code="run-state-document"
            )
        written = write_run_checkpoint(
            out,
            plan_hash=plan_hash,
            total_steps=total_steps,
            step=args.step,
            payload={"step": args.step, "plan_hash": plan_hash},
        )
        if args.as_json:
            _emit(json.dumps({"checkpoint": str(written), "step": args.step}, ensure_ascii=True, indent=2))
        else:
            _emit(f"RUN STATE checkpoint step {args.step}")
            _emit(f"wrote {written}")
        return 0

    if args.action == "finish":
        completed = finish_run_state(out, plan_hash=plan_hash)
        if args.as_json:
            _emit(json.dumps(completed, ensure_ascii=True, indent=2))
        else:
            _emit(f"RUN STATE finish {completed['phase']} "
                  f"step {completed['step']}/{completed['total_steps']}")
        return 0

    if args.action == "abandon":
        ended = abandon_run_state(out, plan_hash=plan_hash, reason=args.cancel_reason or "")
        if args.as_json:
            _emit(json.dumps(ended, ensure_ascii=True, indent=2))
        else:
            _emit(f"RUN STATE abandon {ended['phase']} step {ended['step']}/{ended['total_steps']}")
        return 0

    raise UsageError(  # pragma: no cover - argparse restricts the closed set
        f"run-state: unknown action {args.action!r}", code="run-state-document"
    )


def _cmd_report(args: argparse.Namespace) -> int:
    """Build the dataset report; exit 0 even when the report finds problems.

    With ``--json`` the report goes to stdout and **nothing is written**, which
    is what makes the read-only proof trivial: two runs over the same dataset
    directory leave every byte identical. Without it the contract's default
    destination is ``<dataset>/dataset_report.json``; ``--out`` overrides.
    """
    report = build_dataset_report(args.dataset)
    if args.as_json:
        _emit(render_report(report).rstrip("\n"))
        return 0
    target = _out_file(args.out, Path(args.dataset), REPORT_NAME)
    written = write_dataset_report(target, report)
    for line in report_summary_lines(report):
        _emit(line)
    _emit(f"wrote {written}")
    return 0


def _cmd_config(args: argparse.Namespace) -> int:
    """Build and (unless ``--json``-only) write the reproducible training config.

    The document is written even when a hard gate fails: a config describes a
    future run, and the exit code -- not the absence of a file -- reports whether
    this machine can run it today.
    """
    bundle: ConfigBundle = build_config(
        args.dataset, base_model=args.base_model, knobs=knobs_from_args(args)
    )
    if args.as_json:
        _emit(render_config(bundle.config).rstrip("\n"))
        if args.out is not None:
            write_config(_out_file(args.out, Path.cwd(), CONFIG_NAME), bundle.config)
        return bundle.exit_code

    target = _out_file(args.out, Path.cwd(), CONFIG_NAME)
    written = write_config(target, bundle.config)
    for line in config_summary_lines(bundle):
        _emit(line)
    _emit(f"wrote {written}")
    return bundle.exit_code


def _cmd_growth_export(args: argparse.Namespace) -> int:
    """Write the redacted growth samples and their provenance manifest."""
    manifest = export_growth_dataset(
        args.archive,
        args.out,
        eval_every=args.eval_every,
        anon_salt=args.anon_salt,
        exported_at=args.exported_at,
    )
    for line in growth_summary_lines(manifest):
        _emit(line)
    _emit(f"wrote {Path(args.out) / GROWTH_JSONL_NAME}")
    _emit(f"wrote {Path(args.out) / GROWTH_MANIFEST_NAME}")
    return 0


def _cmd_growth_verify(args: argparse.Namespace) -> int:
    """Attest the export against the archive; a drift is a failure, not a finding."""
    verification = verify_growth_dataset(
        args.archive,
        args.dataset,
        anon_salt=args.anon_salt,
        eval_every=args.eval_every,
    )
    if args.as_json:
        _emit(json.dumps(verification.document, ensure_ascii=True, indent=2))
    else:
        for line in verify_summary_lines(verification):
            _emit(line)
    return verification.exit_code


def main(argv: Sequence[str] | None = None) -> int:
    """Run one CLI invocation and return its contract exit code."""
    parser = build_parser()
    args = parser.parse_args(argv)
    try:
        return int(args.handler(args))
    except TrainingError as exc:
        _emit(f"ERROR {exc.code}: {exc.message}", stream=sys.stderr)
        return exc.exit_code


if __name__ == "__main__":  # pragma: no cover
    raise SystemExit(main())