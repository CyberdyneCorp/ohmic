"""The programs in the documentation print what the text says."""

import os
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

import pytest

from conftest import ROOT

GUIDE = ROOT / "docs" / "library" / "python.md"
README = ROOT / "python" / "README.md"
FENCE = "```python\n"


@dataclass
class Example:
    line: int
    program: str
    promised: str | None


def examples(page: Path) -> list[Example]:
    text = page.read_text()
    found = []
    at = text.find(FENCE)
    while at >= 0:
        program, after = text[at + len(FENCE) :].split("\n```\n", 1)
        after = after.lstrip()
        start = "It prints:\n\n```text\n"
        printed = after[len(start) :].split("\n```", 1)[0] if after.startswith(start) else None
        found.append(Example(text[:at].count("\n") + 1, program, printed))
        at = text.find(FENCE, at + 1)
    return found


def run(example: Example, folder: Path) -> str:
    # Pictures go to files.
    environment = {**os.environ, "MPLBACKEND": "agg"}
    command = [sys.executable, "-W", "error::UserWarning", "-c", example.program]
    ran = subprocess.run(
        command, capture_output=True, text=True, check=False, cwd=folder, env=environment
    )
    assert ran.returncode == 0, ran.stderr
    return ran.stdout.rstrip()


def test_the_guide_has_its_examples() -> None:
    assert len(examples(GUIDE)) >= 8


@pytest.mark.parametrize("example", examples(GUIDE), ids=lambda example: f"line-{example.line}")
def test_an_example_of_the_guide(example: Example, tmp_path: Path) -> None:
    if "matplotlib" in example.program:
        pytest.importorskip("matplotlib")
    assert example.promised is not None, "say what it prints"
    assert run(example, tmp_path) == example.promised


def test_the_readme(tmp_path: Path) -> None:
    [example] = examples(README)
    assert run(example, tmp_path)
