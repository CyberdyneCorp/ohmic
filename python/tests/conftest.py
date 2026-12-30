"""What several tests share."""

import os
import shutil
from pathlib import Path

import pytest

import ohmic

ROOT = Path(__file__).resolve().parents[2]

FILTER = """A filter
.param r=1k
V1 in  0   dc 1 ac 1 pulse(0 1 0 1n 1n 1 2)
R1 in  out {r}
C1 out 0   1u
"""

# Hours of work: only a reason to stop ends it.
ENDLESS = """Endless
V1 a 0 sin(0 1 1meg)
R1 a 0 1k
C1 a 0 1n
.tran 1n 10
"""


@pytest.fixture
def rc() -> ohmic.Circuit:
    """A resistor of 1 kOhm and a capacitor of 1 uF."""
    return ohmic.Circuit(FILTER)


@pytest.fixture(scope="session")
def program() -> str:
    """The command line program: OHMIC, or what `just release` built."""
    given = os.environ.get("OHMIC")
    if given:
        # A test may run it in another folder.
        return str(Path(shutil.which(given) or given).resolve())
    built = ROOT / "target" / "release" / "ohmic"
    found = str(built) if built.exists() else shutil.which("ohmic")
    if not found:
        pytest.skip("needs the program ohmic: name it with OHMIC")
    return found
