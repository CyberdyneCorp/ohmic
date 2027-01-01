"""THIRD-PARTY.md names every crate that the module contains."""

import re
import subprocess
from pathlib import Path

FOLDER = Path(__file__).resolve().parents[1]


def linked() -> set[str]:
    """The crates of others that are linked into the module on this platform."""
    options = ["--locked", "--edges", "normal,no-proc-macro", "--prefix", "none", "--format", "{p}"]
    command = ["cargo", "tree", "--manifest-path", str(FOLDER / "Cargo.toml"), *options]
    ran = subprocess.run(command, capture_output=True, text=True, check=True)
    names = {line.split()[0] for line in ran.stdout.splitlines() if line}
    return {name for name in names if not name.startswith("ohmic-")}


def test_every_crate_in_the_module_is_listed_with_its_licence() -> None:
    text = (FOLDER / "THIRD-PARTY.md").read_text()
    rows = [line.split("|")[1:3] for line in text.splitlines() if line.startswith("| `")]
    listed = {name for crates, _ in rows for name in re.findall("`([^`]+)`", crates)}
    assert linked() - listed == set(), "add them to THIRD-PARTY.md"
    # Another platform can need fewer or more of them.
    known = set(re.findall('^name = "(.+)"$', (FOLDER / "Cargo.lock").read_text(), re.MULTILINE))
    assert listed - known == set(), "remove them from THIRD-PARTY.md"
    for file in re.findall(r"\]\((.+?)\)", text):
        assert (FOLDER / file).exists(), file
