"""Which part matters most, and what a fault does."""

import math
from pathlib import Path

import pytest

import ohmic
from conftest import ROOT

NETLIST = """Divider
V1 in 0 10
R1 in out 3k
R2 out 0 1k
.op
.meas op level find v(out)
.meas op current find i(v1)
.end
"""


def specification(folder: Path, text: str) -> Path:
    (folder / "a.cir").write_text(NETLIST)
    path = folder / "a.spec"
    path.write_text(f".netlist a.cir\n{text}\n")
    return path


def test_the_largest_effect_is_first(tmp_path: Path) -> None:
    text = ".tolerance r2 tol=5% sigma=3\n.tolerance r1 tol=1%\n.limit level target=2.5 tol=1%"
    told: list[float] = []
    found = ohmic.rank(specification(tmp_path, text), progress=told.append)
    assert found.passed
    assert not found.assumed
    assert told[-1] == 1.0
    (level,) = found.measurements
    assert [effect.part for effect in level.effects] == ["r2", "v1", "r1"]
    first = level.effects[0]
    assert first.up == pytest.approx(10 * 1050 / 4050 - 2.5, rel=1e-6)
    assert (first.origin, first.state, first.counted) == ("specification", "linear", True)
    assert found.tighten_first == [("level", "r2")]
    assert level.margin is not None
    assert level.margin < 0
    every = ohmic.rank(specification(tmp_path, text), all=True, jobs=2)
    assert [ranked.measurement for ranked in every.measurements] == ["level", "current"]


def test_faults_are_sorted_and_unnoticed_ones_listed() -> None:
    path = ROOT / "examples" / "what_if" / "regulator.spec"
    found = ohmic.faults(path, jobs=2)
    assert found.nominal.result == "pass"
    assert not found.passed
    assert found.has_ratings
    sizes = [fault.beyond for fault in found.faults if fault.result == "missed"]
    assert sizes == sorted(sizes, reverse=True)
    results = {(fault.part, fault.fault): fault for fault in found.faults}
    assert results["m1", "g open"].result == "not known"
    assert results["m1", "g open"].not_known
    assert results["r4", "short"].overloads[0][:2] == ("m1", "pd_max")
    assert ("c1", "open") in {(fault.part, fault.fault) for fault in found.unnoticed}
    assert "v1" in found.left_out
    # Every part with faults has a value that can drift, or is a transistor or a subcircuit.
    assert found.without_drift == []


def test_a_limit_without_a_value_is_worst(tmp_path: Path) -> None:
    path = specification(tmp_path, ".meas op half find v(in) when v(out)=99\n.limit half min=1")
    found = ohmic.faults(path)
    assert math.isinf(found.nominal.beyond)
    assert found.nominal.missed == [("half", 1, None)]


def test_mistakes_are_exceptions(tmp_path: Path) -> None:
    with pytest.raises(ohmic.NetlistError, match="no element or parameter"):
        ohmic.rank(specification(tmp_path, ".tolerance r9 tol=1%\n.limit level min=1"))
    with pytest.raises(ValueError, match="limit"):
        ohmic.faults(specification(tmp_path, ".faults open=1meg"))
