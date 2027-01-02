"""Errors and warnings."""

import warnings
from pathlib import Path

import pytest

import ohmic
from conftest import FILTER


def test_errors_have_their_place(tmp_path: Path) -> None:
    (tmp_path / "parts.inc").write_text("* parts\nR2 b 0 5zz5\n")
    main = tmp_path / "main.cir"
    main.write_text("Mistakes\nV1 a 0 1\nR1 a b 1k5\n.include parts.inc\n.print tran v(zz)\n")
    with pytest.raises(ohmic.NetlistError) as caught:
        ohmic.Circuit.open(main)
    errors = [found for found in caught.value.diagnostics if found.severity == "error"]
    places = [(Path(found.path).name, found.line, found.column, found.code) for found in errors]
    assert places == [("main.cir", 3, 8, "E0202"), ("parts.inc", 2, 8, "E0202")]
    lines = str(caught.value).splitlines()
    assert lines == [str(found) for found in errors]
    assert lines[0].startswith(f"{main}:3:8: error[E0202]: `1k5` is neither a number nor a param")
    assert errors[0].message.startswith("`1k5`")
    assert errors[0] == errors[0] and errors[0] != errors[1]
    assert len({errors[0], errors[1]}) == 2
    assert isinstance(caught.value, ohmic.OhmicError)


def test_errors_of_text_and_of_analyses(rc: ohmic.Circuit) -> None:
    with pytest.raises(ohmic.NetlistError, match=r"^<netlist>:2:4: error"):
        ohmic.Circuit("t\nR1 {a 0 1\n")
    with pytest.raises(ohmic.NetlistError, match=r"^<analyses>:1:5: error.*`v9`"):
        rc.dc("v9", 0, 1, 1)
    with pytest.raises(ohmic.NetlistError, match="no parameter `q` to override"):
        ohmic.Circuit(FILTER, params={"q": 1})
    with pytest.raises(ValueError, match="`r1` is a value of a device|with_values"):
        ohmic.Circuit(FILTER, params={"r1[r]": 1})


def test_sources_take_the_place_of_compiled_models(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    source = tmp_path / "verilog-a" / "part" / "part.va"
    source.parent.mkdir(parents=True)
    source.write_text(
        '`include "disciplines.vams"\nmodule part(p, n);\ninout p, n;\nelectrical p, n;\n'
        "analog I(p, n) <+ V(p, n) / 50;\nendmodule\n"
    )
    monkeypatch.setenv("KIT", str(tmp_path))
    text = "t\nV1 a 0 1\n.model m part\nN1 a 0 m\n.osdi $KIT/osdi/part.osdi\n.op\n"
    with warnings.catch_warnings():
        warnings.simplefilter("error")
        circuit = ohmic.Circuit(text)
    assert circuit.op()["i(v1)"] == pytest.approx(-0.02)
    assert len(circuit.notes) == 1 and str(source) in circuit.notes[0]
    source.unlink()
    with pytest.raises(ohmic.NetlistError, match="`N` element") as caught:
        ohmic.Circuit(text)
    assert [found.code for found in caught.value.diagnostics] == ["E0607", "W0404"]


def test_a_path_is_not_a_netlist(tmp_path: Path) -> None:
    with pytest.raises(ValueError, match="use Circuit.open to read a file"):
        ohmic.Circuit("filter.cir")
    with pytest.raises(FileNotFoundError, match="cannot read `.*filter.cir`"):
        ohmic.Circuit.open(tmp_path / "filter.cir")
    with pytest.raises(IsADirectoryError):
        ohmic.Circuit.open(tmp_path)


def test_warnings_point_at_the_caller() -> None:
    text = FILTER + ".print tran v(zz)\n.tran 10u 1m\n"
    with pytest.warns(ohmic.NetlistWarning, match=r"^<netlist>:6:13: warning\[W0704\]") as caught:
        circuit = ohmic.Circuit(text)
    assert [warning.filename for warning in caught] == [__file__]
    assert [found.code for found in circuit.diagnostics] == ["W0704"]
    # Nothing is said twice.
    circuit.with_values(r=5).run()
    circuit.sweep({"r": [1, 2]})
    circuit.ac("dec", 1, 1, 10)


def test_options_of_the_command_line_give_a_warning() -> None:
    with pytest.warns(ohmic.NetlistWarning, match="only has an effect in `ohmic run`"):
        ohmic.Circuit(FILTER + ".options acct\n.op\n")


def test_warnings_can_be_errors() -> None:
    with warnings.catch_warnings():
        warnings.simplefilter("error", ohmic.OhmicWarning)
        with pytest.raises(ohmic.NetlistWarning):
            ohmic.Circuit(FILTER + ".print tran v(zz)\n.tran 10u 1m\n")


def test_warnings_about_results_come_once() -> None:
    text = "Floating\n.param r=1\nV1 a 0 1\nR1 a b {r}\nL1 b 0 1m\n"
    text += "L2 c d 1m\nK1 L1 L2 0.9\nR2 c d 50\n"
    circuit = ohmic.Circuit(text)
    with pytest.warns(ohmic.SimulationWarning, match="nothing connects `c` to ground") as caught:
        circuit.sweep({"r": [1, 2, 3]}, "op")
    assert len(caught) == 1


def test_scripts_are_not_run(tmp_path: Path) -> None:
    file = tmp_path / "written"
    script = f".control\nop\necho hello > {file}\nshell touch {file}\n.endc\n"
    with pytest.warns(ohmic.NetlistWarning, match="W0101.*`.control` script"):
        circuit = ohmic.Circuit(FILTER + script)
    assert float(circuit.op()["v(out)"]) == pytest.approx(1)
    with pytest.raises(ValueError, match="asks for no analysis"):
        circuit.run()
    assert not file.exists()


def test_a_failed_analysis_is_an_exception() -> None:
    circuit = ohmic.Circuit("Conflict\nV1 a 0 1\nV2 a 0 2\nR1 a 0 1k\n")
    with pytest.raises(ohmic.SimulationError, match="^op: .*no unique solution at `v2`"):
        circuit.op()
    result = circuit.run("op", check=False)
    assert result.error is None
    assert result["op"].error == "the circuit has no unique solution at `v2`"
    with pytest.raises(KeyError):
        result["op"]["v(a)"]


def test_a_failed_point_keeps_the_others() -> None:
    text = "Points\n.param r=1k\nV1 a 0 1\nR1 a b {r}\nR2 b 0 {1/(r-2)}\n.op\n"
    circuit = ohmic.Circuit(text)
    values = {"r": [1, 2, 3, 4]}
    with pytest.raises(ohmic.SimulationError, match=r"point 1 \(r=2\).*\(1 of 4 points") as caught:
        circuit.sweep(values)
    checked = caught.value.results
    unchecked = circuit.sweep(values, check=False)
    for results in (checked, unchecked):
        assert [result.error is None for result in results] == [True, False, True, True]
        assert len(results[1]) == 0
        assert float(results[2]["op"]["v(b)"]) == pytest.approx(0.25)


def test_what_was_computed_before_a_failure_is_there() -> None:
    # The voltage leaves the range of numbers.
    text = "Explosion\nB1 0 a i=v(a)*v(a)\nC1 a 0 1 ic=1\n.tran 10m 2 uic\n"
    with pytest.raises(ohmic.SimulationError, match="^tran: ") as caught:
        ohmic.Circuit(text).run()
    [result] = caught.value.results
    [table] = result["tran"].tables.values()
    assert not table.complete
    time = table["time"]
    assert 0.5 < time[-1] < 1.1
    early = time < 0.5
    assert table["v(a)"][early] == pytest.approx(1 / (1 - time[early]), rel=2e-2)


def test_deep_nesting_does_not_end_python() -> None:
    for depth in (100, 100_000):
        text = "Deep\nR1 a 0 {" + "(" * depth + "1" + ")" * depth + "}\nV1 a 0 1\n"
        try:
            ohmic.Circuit(text).op()
        except ohmic.NetlistError:
            pass


def test_a_failed_test_of_a_module_keeps_the_results(tmp_path: Path) -> None:
    module = "module bench(input logic a);\ninitial #1 assert (a);\nendmodule\n"
    (tmp_path / "bench.sv").write_text(module)
    text = "t\n.hdl bench.sv\nV1 a 0 0\nR1 a 0 1k\nN1 a bench\n.tran 1n 5n\n"
    (tmp_path / "bench.cir").write_text(text)
    circuit = ohmic.Circuit.open(tmp_path / "bench.cir")
    with pytest.warns(ohmic.FailedTestWarning, match="the assertion in `bench` failed"):
        result = circuit.run()
    [failure] = result["tran"].failures
    assert "bench.sv:2:12" in failure
    assert result.error is None
    assert len(result["tran"]) > 0
