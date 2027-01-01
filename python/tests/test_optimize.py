"""The search for values that keep the limits of a specification."""

from pathlib import Path

import pytest

import ohmic
from conftest import ROOT

NETLIST = """Divider
.param v=10 r1=1k r2=1k
V1 in 0 {v}
R1 in out {r1}
R2 out 0 {r2}
.op
.meas op level find v(out)
.meas op error param='abs(level-3.21)'
.end
"""


def specification(folder: Path, text: str) -> Path:
    (folder / "a.cir").write_text(NETLIST)
    path = folder / "a.spec"
    path.write_text(f".netlist a.cir\n{text}\n")
    return path


def test_the_values_keep_the_limits() -> None:
    path = ROOT / "examples" / "optimization" / "sallen_key.spec"
    told: list[float] = []
    found = ohmic.optimize(path, progress=told.append)
    assert found.passed
    assert found.report.passed
    assert (found.ending, found.objective) == ("met", None)
    assert found.simulations == found.tried < 300
    assert told == sorted(told)
    assert told[-1] == 1.0
    # The values alone give the same.
    circuit = ohmic.Circuit.open(path.with_suffix(".cir"), params=found.values)
    worst = found.report.limits[0].worst
    assert worst is not None
    assert circuit.run()["ac"].measurements["cutoff"] == worst.value


def test_an_objective_and_any_number_of_threads(tmp_path: Path) -> None:
    text = ".variable r1 min=1k max=10k series=E12\n.variable r2 min=1k max=10k series=E12"
    path = specification(tmp_path, f"{text}\n.minimize error")
    found = ohmic.optimize(path, jobs=1)
    assert found.ending == "exhausted"
    values = [1, 1.2, 1.5, 1.8, 2.2, 2.7, 3.3, 3.9, 4.7, 5.6, 6.8, 8.2, 10]
    best = min(abs(10 * b / (a + b) - 3.21) for a in values for b in values)
    assert found.objective == pytest.approx(best, abs=1e-6)
    again = ohmic.optimize(path, jobs=3)
    assert (again.values, again.objective) == (found.values, found.objective)


def test_limits_that_cannot_hold_are_no_exception(tmp_path: Path) -> None:
    path = specification(tmp_path, ".variable r1 min=1k max=10k\n.limit level min=6")
    found = ohmic.optimize(path, simulations=40, seed=3)
    assert not found.passed
    assert found.report.status == "missed"
    assert found.tried <= 40
    assert found.values == {"r1": 1000.0}


def test_mistakes_are_exceptions(tmp_path: Path) -> None:
    with pytest.raises(ohmic.NetlistError, match="no parameter or element"):
        ohmic.optimize(specification(tmp_path, ".variable r9 min=1 max=2\n.limit level min=1"))
    with pytest.raises(ValueError, match="variable"):
        ohmic.optimize(specification(tmp_path, ".limit level min=1"))
