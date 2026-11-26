"""The load-bearing promise: this package cannot start a training process.

Contract 4.2 says no path may start training. A comment cannot enforce that, so
this module reads the package source as an AST and fails on every construct that
could launch a child process. ``ctypes`` is intentionally allowed: it is how the
CUDA probe talks to the driver in-process (``cuInit`` and friends create no
process), and banning it would push the probe back to shelling out.
"""

from __future__ import annotations

import ast
import inspect
from pathlib import Path

import pytest

import worldcreation_training
from worldcreation_training import cli

PACKAGE_DIR = Path(worldcreation_training.__file__).resolve().parent
SOURCE_FILES = sorted(PACKAGE_DIR.glob("*.py"))

FORBIDDEN_MODULES = {
    "subprocess",
    "multiprocessing",
    "pty",
    "asyncio.subprocess",
    "concurrent.futures.process",
}

FORBIDDEN_OS_CALLS = {
    "system",
    "popen",
    "fork",
    "forkpty",
    "posix_spawn",
    "posix_spawnp",
    "spawnl",
    "spawnle",
    "spawnlp",
    "spawnlpe",
    "spawnv",
    "spawnve",
    "spawnvp",
    "spawnvpe",
    "execl",
    "execle",
    "execlp",
    "execlpe",
    "execv",
    "execve",
    "execvp",
    "execvpe",
    "startfile",
}

FORBIDDEN_SUBPROCESS_CALLS = {
    "Popen",
    "run",
    "call",
    "check_call",
    "check_output",
    "getoutput",
    "getstatusoutput",
}


def parse(path: Path) -> ast.Module:
    return ast.parse(path.read_text(encoding="utf-8"), filename=str(path))


def test_the_package_has_source_to_scan():
    names = {path.name for path in SOURCE_FILES}
    # The ban must cover every module, so a new module that is not listed here
    # is a hole in the promise. report.py/config.py came with slice 2.
    assert {
        "cli.py",
        "config.py",
        "dataset.py",
        "errors.py",
        "plan.py",
        "report.py",
        "__init__.py",
    } <= names


@pytest.mark.parametrize("path", SOURCE_FILES, ids=lambda path: path.name)
def test_no_forbidden_module_is_imported(path):
    tree = parse(path)
    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            modules = [alias.name for alias in node.names]
        elif isinstance(node, ast.ImportFrom):
            modules = [node.module or ""]
        else:
            continue
        for module in modules:
            for forbidden in FORBIDDEN_MODULES:
                assert not (module == forbidden or module.startswith(forbidden + ".")), (
                    f"{path.name}:{node.lineno} imports {module!r}, which can start processes"
                )


@pytest.mark.parametrize("path", SOURCE_FILES, ids=lambda path: path.name)
def test_no_process_launching_call(path):
    tree = parse(path)
    for node in ast.walk(tree):
        if not isinstance(node, ast.Call):
            continue
        func = node.func
        if isinstance(func, ast.Attribute):
            owner = func.value
            owner_name = owner.id if isinstance(owner, ast.Name) else ""
            if owner_name == "os" and func.attr in FORBIDDEN_OS_CALLS:
                raise AssertionError(f"{path.name}:{node.lineno} calls os.{func.attr}()")
            if owner_name == "subprocess" and func.attr in FORBIDDEN_SUBPROCESS_CALLS:
                raise AssertionError(f"{path.name}:{node.lineno} calls subprocess.{func.attr}()")
            if owner_name == "multiprocessing":
                raise AssertionError(f"{path.name}:{node.lineno} calls multiprocessing.*")
        elif isinstance(func, ast.Name):
            if func.id in FORBIDDEN_SUBPROCESS_CALLS:
                raise AssertionError(f"{path.name}:{node.lineno} calls {func.id}()")


def test_the_dry_run_handler_never_starts_training():
    source = inspect.getsource(cli._cmd_run)
    assert "write_train_config" in source
    assert "DRY RUN OK" in source
    for forbidden in ("subprocess", "os.system", "os.popen", "Popen(", "multiprocessing"):
        assert forbidden not in source, f"_cmd_run must not mention {forbidden!r}"


def test_there_is_no_training_entry_point_at_all():
    """No module exposes a function whose name would suggest it trains."""
    suspicious = ("train_model", "start_training", "launch_training", "fit", "spawn_worker")
    for path in SOURCE_FILES:
        tree = parse(path)
        for node in ast.walk(tree):
            if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
                assert node.name not in suspicious, f"{path.name}:{node.lineno} defines {node.name}()"


def test_ctypes_is_only_used_for_the_cuda_probe():
    """Allow ctypes, but keep the blast radius visible."""
    users = []
    for path in SOURCE_FILES:
        tree = parse(path)
        imported = any(
            isinstance(node, ast.Import) and any(alias.name == "ctypes" for alias in node.names)
            for node in ast.walk(tree)
        )
        if imported:
            users.append(path.name)
    assert users in (["plan.py"], []), f"ctypes is expected only in plan.py, found {users}"