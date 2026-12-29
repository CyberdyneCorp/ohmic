"""Specifications: limits, conditions and yield."""

from pathlib import Path

import pytest

import ohmic
from conftest import ROOT

EXAMPLES = ROOT / "examples" / "specifications"
NETLIST = """Divider
.param v=10
V1 in 0 {v}
R1 in out {agauss(1k, 30, 3)}
R2 out 0 {agauss(1k, 30, 3)}
.op
.meas op level find v(out)
.end
"""


def specification(folder: Path, text: str) -> Path:
    (folder / "a.cir").write_text(NETLIST)
    path = folder / "a.spec"
    path.write_text(f".netlist a.cir\n{text}\n")
    return path


def test_a_failure_at_one_condition_is_no_exception() -> None:
    report = ohmic.verify(EXAMPLES / "zener_regulator.spec")
    assert not report.passed
    assert (report.status, report.title, report.points) == ("missed", "Zener regulator", 4)
    assert report.yield_ is None
    output, power = report.limits
    assert (output.measurement, output.unit, output.status) == ("output", "V", "missed")
    assert output.max == pytest.approx(5.355)
    assert output.worst is not None
    assert output.worst.value == pytest.approx(4.0)
    assert output.worst.margin == pytest.approx(-0.845)
    assert report.conditions[output.worst.condition - 1].values == {"supply": 8.0, "load": 220.0}
    assert [spread.missed for spread in output.conditions] == [1, 0, 0, 0]
    assert power.status == "pass"
    # The same condition alone.
    alone = ohmic.verify(EXAMPLES / "zener_regulator.spec", condition=1)
    assert alone.points == 1
    assert alone.limits[0].worst is not None
    assert alone.limits[0].worst.value == output.worst.value


def test_corners_have_names() -> None:
    report = ohmic.verify(EXAMPLES / "amplifier_corners.spec")
    assert report.passed
    assert len(report.conditions) == 27
    assert {condition.corner for condition in report.conditions} == {"typical", "slow", "fast"}


def test_the_yield_does_not_depend_on_threads(tmp_path: Path) -> None:
    text = ".samples 600 seed=4 confidence=99.9%\n.limit level min=4.95 max=5.05 unit=V"
    path = specification(tmp_path, text)
    told: list[float] = []
    one, many = ohmic.verify(path, jobs=1, progress=told.append), ohmic.verify(path)
    assert told[-1] == 1.0
    assert told == sorted(told)
    assert one.yield_ is not None and many.yield_ is not None
    # 50 mV are 1.414 standard deviations, which gives 84.27 %.
    assert one.yield_.low < 0.8427 < one.yield_.high
    assert (one.yield_.good, one.yield_.samples) == (many.yield_.good, 600)
    spread = one.limits[0].conditions[0]
    assert spread.std_dev == many.limits[0].conditions[0].std_dev
    assert spread.std_dev == pytest.approx(0.03536, rel=0.12)
    other = ohmic.verify(path, seed=5).limits[0].conditions[0]
    assert other.mean != spread.mean


def test_mistakes_point_at_the_specification(tmp_path: Path) -> None:
    with pytest.raises(ohmic.NetlistError) as raised:
        ohmic.verify(specification(tmp_path, ".limit levle min=1"))
    [diagnostic] = raised.value.diagnostics
    assert (Path(diagnostic.path).name, diagnostic.line, diagnostic.column) == ("a.spec", 2, 8)
    good = specification(tmp_path, ".limit level min=1")
    for condition, sample, seed in ((0, None, None), (2, None, None), (None, 1, None), (None, None, 1)):
        with pytest.raises(ValueError):
            ohmic.verify(good, condition=condition, sample=sample, seed=seed)
    with pytest.raises(FileNotFoundError):
        ohmic.verify(tmp_path / "missing.spec")


def test_an_exception_stops_the_run(tmp_path: Path) -> None:
    def stop(_: float) -> None:
        raise KeyError("enough")

    path = specification(tmp_path, ".samples 1000000\n.limit level min=1")
    with pytest.raises(KeyError):
        ohmic.verify(path, progress=stop)
