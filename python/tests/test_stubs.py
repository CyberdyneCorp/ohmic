"""The stub files describe the module as it is."""

import ast
import inspect
import subprocess
import sys
from pathlib import Path
from typing import Any

import pytest

import ohmic
import ohmic._ohmic

STUB = Path(__file__).resolve().parents[1] / "package" / "ohmic" / "_ohmic.pyi"


def test_stubs_match_the_module() -> None:
    pytest.importorskip("mypy")
    command = [sys.executable, "-m", "mypy.stubtest", "ohmic"]
    ran = subprocess.run(command, capture_output=True, text=True, check=False)
    assert ran.returncode == 0, ran.stdout + ran.stderr


def described(tree: ast.Module | ast.ClassDef, module: Any, path: str) -> list[tuple[str, Any, Any]]:
    """The docstring of every public name in the stub and in the module."""
    found = []
    for node in tree.body:
        if isinstance(node, ast.ClassDef | ast.FunctionDef) and not node.name.startswith("__"):
            real = getattr(module, node.name)
            name = f"{path}.{node.name}"
            found.append((name, ast.get_docstring(node), inspect.getdoc(real)))
            if isinstance(node, ast.ClassDef):
                found += described(node, real, name)
    return found


def test_docstrings_are_those_of_the_module() -> None:
    found = described(ast.parse(STUB.read_text()), ohmic._ohmic, "ohmic")
    assert len(found) > 40
    for name, written, real in found:
        assert real, f"{name} has no docstring"
        assert written == real, name


def test_everything_public_is_described() -> None:
    for name in ohmic.__all__:
        value = getattr(ohmic, name)
        if name != "__version__":
            assert value.__module__ == "ohmic"
            assert inspect.getdoc(value)
