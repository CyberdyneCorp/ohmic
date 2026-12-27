"""Loading netlists, changing values, and sweeps."""

import itertools
from collections.abc import Iterable
from fractions import Fraction
from pathlib import Path

import numpy as np
import pytest

import ohmic
from conftest import FILTER

DIVIDER = """Divider
.param r=1k total={r+1k}
V1 a 0 10
R1 a b {r}
R2 b 0 1k
.op
.meas op level find v(b)
"""


def level(result: ohmic.Result) -> float:
    return result["op"].measurements["level"]


def test_what_a_circuit_says_about_itself() -> None:
    circuit = ohmic.Circuit(DIVIDER, params={"R": "3k"})
    assert (circuit.title, circuit.dialect) == ("Divider", "ngspice")
    assert circuit.analyses == ("op",)
    assert circuit.parameters == {"r": 3000.0, "total": 4000.0, "temper": 27.0}
    assert circuit.diagnostics == ()


def test_files_include_others(tmp_path: Path) -> None:
    (tmp_path / "parts.inc").write_text("R2 b 0 1k\n")
    netlist = tmp_path / "main.cir"
    netlist.write_text(DIVIDER.replace("R2 b 0 1k", ".include parts.inc"))
    for path in (netlist, str(netlist)):
        assert level(ohmic.Circuit.open(path).run()) == pytest.approx(5)
    text = ohmic.Circuit(netlist.read_text(), path=tmp_path / "typed.cir")
    assert level(text.run()) == pytest.approx(5)


def test_dialects_read_numbers_in_their_way() -> None:
    text = "Dialect\nV1 a 0 1\nR1 a 0 2x\n"
    assert ohmic.Circuit(text, dialect="hspice").op()["i(v1)"] == pytest.approx(-0.5e-6)
    assert ohmic.Circuit(text).op()["i(v1)"] == pytest.approx(-0.5)
    with pytest.raises(ValueError, match="`spice` is not a dialect; use ngspice"):
        ohmic.Circuit(text, dialect="spice")  # type: ignore[arg-type]


def test_values_give_a_new_circuit() -> None:
    circuit = ohmic.Circuit(DIVIDER)
    changed = circuit.with_values(r="4k")
    assert level(changed.run()) == pytest.approx(2)
    assert changed.parameters["total"] == 5000
    assert level(circuit.run()) == pytest.approx(5)
    # One device alone, which later changes of parameters keep.
    altered = circuit.with_values({"R2[r]": 3000, "v1[dc]": 20})
    assert level(altered.run()) == pytest.approx(15)
    assert level(altered.with_values({"r": 2e3}).run()) == pytest.approx(12)
    assert level(altered.with_analyses("op").run()) == pytest.approx(15)
    hot = circuit.with_values(temper=85)
    assert hot.parameters["temper"] == 85


def test_numbers_of_many_kinds() -> None:
    circuit = ohmic.Circuit(DIVIDER)
    for value in (4000, 4e3, "4k", " 4K ", np.float32(4000), np.int64(4000), Fraction(4000)):
        assert circuit.with_values(r=value).parameters["r"] == 4000


@pytest.mark.parametrize(
    ("values", "error", "message"),
    [
        ({"q": 1}, ValueError, "the netlist has no parameter `q`"),
        ({"q1[r]": 1}, ValueError, "there is no parameter `r` on `q1`"),
        ({"r1[q]": 1}, ValueError, "there is no parameter `q` on `r1`"),
        ({"r": "1k5"}, ValueError, "`r`: `1k5` is not a number"),
        ({"r": float("nan")}, ValueError, "`r`: a value must be finite"),
        ({"r": float("inf")}, ValueError, "`r`: a value must be finite"),
        ({"r": None}, TypeError, "`r`: "),
        ({"r": 1, "R": 2}, ValueError, "`R` is given twice"),
        ({"": 2}, ValueError, "a name is empty"),
        ([1], TypeError, "expected a mapping"),
    ],
)
def test_wrong_values(values: object, error: type[Exception], message: str) -> None:
    with pytest.raises(error, match=message):
        ohmic.Circuit(DIVIDER).with_values(values)  # type: ignore[arg-type]


def test_a_name_given_twice() -> None:
    circuit = ohmic.Circuit(DIVIDER)
    with pytest.raises(ValueError, match="`@R1.R.` is given twice"):
        circuit.with_values({"r1[r]": 5, "@R1[R]": 7})
    with pytest.raises(ValueError, match="`r1.r.` is given twice"):
        circuit.with_values({"r1[r]": 5}, **{"@R1[r]": 7})
    with pytest.raises(ValueError, match="`@R1.R.` is given twice"):
        circuit.sweep({"r1[r]": [5], "@R1[R]": [7]})
    with pytest.raises(ValueError, match="`r` is given twice"):
        ohmic.Circuit(DIVIDER).with_values({"R": 1}, r=2)


def test_a_mapping_makes_all_combinations() -> None:
    values: dict[str, Iterable[float | str]] = {
        "r": [1e3, "4k"],
        "v1[dc]": np.array([10.0, 20.0]),
    }
    results = ohmic.Circuit(DIVIDER).sweep(values)
    assert [result.values for result in results] == [
        {"r": 1e3, "v1[dc]": 10},
        {"r": 4e3, "v1[dc]": 10},
        {"r": 1e3, "v1[dc]": 20},
        {"r": 4e3, "v1[dc]": 20},
    ]
    np.testing.assert_allclose([level(result) for result in results], [5, 2, 10, 4], rtol=1e-8)


def test_a_list_gives_every_point() -> None:
    points = [{"r": 1e3}, {"r2[r]": 4e3}, {}]
    results = ohmic.Circuit(DIVIDER).sweep(points)
    assert [result.values for result in results] == points
    np.testing.assert_allclose([level(result) for result in results], [5, 8, 5], rtol=1e-8)
    assert ohmic.Circuit(DIVIDER).sweep([]) == []


def test_the_number_of_threads_changes_nothing() -> None:
    circuit = ohmic.Circuit(FILTER + ".tran 10u 1m\n")
    values = {"r": np.linspace(100, 2000, 40)}
    [alone, many] = [circuit.sweep(values, jobs=jobs) for jobs in (1, 7)]
    for one, other in zip(alone, many, strict=True):
        assert one.values == other.values
        np.testing.assert_array_equal(one["tran"]["v(out)"], other["tran"]["v(out)"])


def test_steps_of_the_netlist() -> None:
    circuit = ohmic.Circuit(DIVIDER + ".step param r 1k 4k 1k\n")
    assert [result.values["r"] for result in circuit.sweep()] == [1e3, 2e3, 3e3, 4e3]
    # They multiply other values, and give way to those of the same name.
    assert len(circuit.sweep({"r2[r]": [1, 2]})) == 8
    assert [result.values["r"] for result in circuit.sweep({"r": [7]})] == [7]
    assert len(circuit.with_values(r=1).sweep({"r2[r]": [1, 2]})) == 2
    for run in (circuit.run, circuit.op, lambda: circuit.tran(1, 2)):
        with pytest.raises(ValueError, match="4 points with `.step`; use sweep"):
            run()
    fixed = ohmic.Circuit(DIVIDER + ".step param r 1k 4k 1k\n", params={"r": 1e3})
    assert level(fixed.run()) == pytest.approx(5)


def test_a_device_cannot_be_swept_twice() -> None:
    circuit = ohmic.Circuit(DIVIDER + ".step V1 1 3 1\n")
    assert [result.values["v1[dc]"] for result in circuit.sweep()] == [1, 2, 3]
    with pytest.raises(ValueError, match="`v1` is swept by the netlist as well"):
        circuit.sweep({"v1[dc]": [5]})


def test_alter_blocks() -> None:
    text = DIVIDER + ".alter heavy\nR2 b 0 3k\n"
    circuit = ohmic.Circuit(text, dialect="hspice")
    results = circuit.sweep()
    assert [result.name for result in results] == [None, "heavy"]
    assert [level(result) for result in results] == pytest.approx([5, 7.5])
    # Changed values reach every block.
    changed = [level(result) for result in circuit.with_values(r="3k").sweep()]
    assert changed == pytest.approx([2.5, 5])
    with pytest.raises(ValueError, match="2 points with `.alter`"):
        circuit.run()
    with pytest.warns(ohmic.NetlistWarning, match="`.alter` blocks have no effect"):
        circuit.run(".dc V1 0 1 1")


@pytest.mark.parametrize(
    ("values", "error", "message"),
    [
        ({"r": []}, ValueError, "`r` has no values"),
        ({"r": 5}, TypeError, "`r`: a sweep needs a list of values"),
        ({"r": "1k"}, TypeError, "`r`: a sweep needs a list of values"),
        ({"r": range(1_000_001)}, ValueError, "1000000 points|1,000,000 points"),
        ({"q": [1]}, ValueError, "no parameter `q`"),
        (7, TypeError, "a mapping of names to values, or a list of them"),
        ([7], TypeError, "expected a mapping"),
    ],
)
def test_wrong_sweeps(values: object, error: type[Exception], message: str) -> None:
    with pytest.raises(error, match=message):
        ohmic.Circuit(DIVIDER).sweep(values)  # type: ignore[arg-type]


def test_values_that_never_end_are_refused() -> None:
    circuit = ohmic.Circuit(DIVIDER)
    with pytest.raises(ValueError, match="more than 1000000 points"):
        circuit.sweep({"r": itertools.count(1)})
    with pytest.raises(ValueError, match="more than 1000000 points"):
        circuit.sweep({"r": value} for value in itertools.count(1))


def test_analyses_by_name_and_as_text() -> None:
    circuit = ohmic.Circuit(FILTER + ".tran 10u 1m\n.tran 10u 2m\n.ac dec 1 1 10\n")
    result = circuit.run()
    assert [analysis.name for analysis in result] == ["tran", "tran", "ac"]
    assert len(result) == 3 and result[-1].name == "ac"
    assert "AC" in result and "tran" in result and "dc" not in result and 5 not in result
    assert result[0] in result and result[0] not in circuit.run()
    with pytest.raises(KeyError, match="several `tran` analyses; choose one by its number"):
        result["tran"]
    with pytest.raises(KeyError, match="no `dc` analysis; there are: tran, tran, ac"):
        result["dc"]
    with pytest.raises(IndexError):
        result[3]
    assert [analysis.name for analysis in circuit.run("AC")] == ["ac"]
    assert [analysis.name for analysis in circuit.run(["ac", ".op"])] == ["op", "ac"]
    with pytest.raises(ValueError, match="no `.noise` analysis"):
        circuit.run("noise")
    written = circuit.run("dc V1 0 1 1\n\n.tran 1u\n+ 3m\n")
    assert [analysis.name for analysis in written] == ["dc", "tran"]
    assert written["tran"]["time"][-1] == 3e-3
    others = circuit.with_analyses([".op", ".dc V1 0 1 1"])
    assert others.analyses == ("op", "dc")
    assert circuit.analyses == ("tran", "tran", "ac")


@pytest.mark.parametrize(
    "text",
    ["R5 a 0 1", ".param r=5", "op\nR5 a 0 1", ".include x", "", "+ 5", ".tran 1 2\rR5 a 0 1"],
)
def test_only_analyses_can_be_added(rc: ohmic.Circuit, text: str) -> None:
    for refused in (rc.run, rc.with_analyses):
        with pytest.raises(ValueError, match="is not an analysis|no analysis is given"):
            refused(text)


def test_names_cannot_add_words(rc: ohmic.Circuit) -> None:
    for name in ("V1 0 1 1", "", "V1\nR5", "V1\t0", "a b)"):
        with pytest.raises((ValueError, ohmic.NetlistError)):
            rc.dc(name, 0, 1, 1)
    with pytest.raises(ValueError, match="use dec, oct or lin"):
        rc.ac("log", 1, 1, 10)  # type: ignore[arg-type]
    with pytest.raises(TypeError, match="text or a sequence of texts"):
        rc.run(["op", 5])  # type: ignore[list-item]


def test_only_some_signals() -> None:
    circuit = ohmic.Circuit(FILTER + ".tran 10u 1m\n.ac dec 1 1 10\n")
    result = circuit.run(signals=["V(out)", "v(in,out)"])
    assert result["tran"].keys() == ["time", "v(out)", "v(in,out)"]
    assert result["ac"].keys() == ["frequency", "v(out)", "v(in,out)"]
    # It would have to know every node.
    with pytest.raises(KeyError):
        circuit.run("tran", signals=["v(out)"])["tran"]["@r1[i]"]
    with pytest.warns(ohmic.SimulationWarning, match="no result has the signal `v.nope.`"):
        circuit.run("tran", signals=["v(out)", "v(nope)"])
    with pytest.raises(TypeError, match="signals is a list"):
        circuit.run(signals="v(out)")
    with pytest.raises(ValueError, match="signals is empty"):
        circuit.run(signals=[])
