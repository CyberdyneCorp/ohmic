"""Results against closed forms."""

import math

import numpy as np
import pytest

import ohmic

BOLTZMANN = 1.380649e-23


def test_operating_point_is_a_single_number(rc: ohmic.Circuit) -> None:
    op = rc.op()
    assert op.name == "op"
    assert op.scale is None
    assert op["v(out)"].shape == ()
    assert op["v(out)"].dtype == np.float64
    assert float(op["v(out)"]) == pytest.approx(1.0)
    assert f"{op['v(out)']:.3f}" == "1.000"


def test_transient_is_an_exponential(rc: ohmic.Circuit) -> None:
    tran = rc.tran("10u", 5e-3)
    time, output = tran.scale, tran["v(out)"]
    assert time is not None
    assert time.shape == output.shape
    assert (time[0], time[-1]) == (0.0, 5e-3)
    np.testing.assert_allclose(output, 1 - np.exp(-time / 1e-3), atol=2e-3)
    np.testing.assert_array_equal(tran["time"], time)


def test_arguments_of_a_transient() -> None:
    circuit = ohmic.Circuit("Discharge\nR1 a 0 1k\nC1 a 0 1u ic=5\n")
    assert circuit.tran("10u", "1m")["v(a)"][-1] == pytest.approx(0, abs=1e-6)
    tran = circuit.tran("10u", "1m", max_step="5u", uic=True)
    assert tran["v(a)"][-1] == pytest.approx(5 * math.exp(-1), rel=1e-3)
    assert tran.scale is not None
    assert np.diff(tran.scale).max() <= 5.001e-6
    late = circuit.tran("10u", "1m", "0.5m", uic=True)
    assert late.scale is not None
    assert late.scale[0] >= 0.5e-3 * (1 - 1e-9)


def test_arguments_of_a_transient_in_every_dialect() -> None:
    text = "Charge\nV1 a 0 pulse(0 1 0 1n 1n 1 2)\nR1 a b 1k\nC1 b 0 1u\n"
    for dialect in ("ngspice", "pspice", "ltspice"):
        tran = ohmic.Circuit(text, dialect=dialect).tran("10u", "1m", "0.5m", "5u")
        assert tran.scale is not None
        assert tran.scale[0] == pytest.approx(0.5e-3, rel=1e-2)
    hspice = ohmic.Circuit(text, dialect="hspice")
    assert hspice.tran("10u", "1m")["v(b)"][-1] == pytest.approx(1 - math.exp(-1), rel=1e-3)
    # There, more numbers would be the step and stop of a second part.
    with pytest.raises(ValueError, match="no start and no max_step in the dialect of HSPICE"):
        hspice.tran("10u", "1m", "0.5m")
    with pytest.raises(ValueError, match="no start and no max_step in the dialect of HSPICE"):
        hspice.tran("10u", "1m", max_step="5u")


def test_losses_and_ratings_are_tables() -> None:
    circuit = ohmic.Circuit(
        "Heat\nV1 a 0 10\nR1 a b 30 bv_max=10\nR2 b 0 20\n.losses\n.ratings derate=0.5\n.op\n"
        ".meas losses heat find loss(r1)\n"
    )
    op = circuit.op()
    assert set(op.tables) == {"op", "losses", "ratings"}
    assert op["v(b)"] == pytest.approx(4)
    assert op.tables["losses"]["loss(r1)"] == pytest.approx(1.2)
    assert op.tables["losses"].unit("loss(r1)") == "W"
    assert op.measurements["heat"] == pytest.approx(1.2)
    ratings = op.tables["ratings"]
    assert ratings["use(r1)"] == pytest.approx(60)
    assert math.isnan(float(ratings["use(r2)"]))
    assert [float(ratings[name]) for name in ("failed", "unchecked")] == [1, 1]
    tran = circuit.tran("1u", "1m")
    assert tran.tables["losses"]["energy(r1)"] == pytest.approx(1.2e-3)


def test_small_signals_are_complex(rc: ohmic.Circuit) -> None:
    ac = rc.ac("dec", 10, 1, "100k")
    frequency, output = ac.scale, ac["V(OUT)"]
    assert frequency is not None
    assert frequency.dtype == np.float64
    assert output.dtype == np.complex128
    exact = 1 / (1 + 2j * np.pi * frequency * 1e-3)
    np.testing.assert_allclose(output, exact, rtol=1e-9)
    np.testing.assert_allclose(ac["vdb(out)"], 20 * np.log10(abs(exact)), rtol=1e-8, atol=1e-9)
    np.testing.assert_allclose(ac["vp(out)"], np.angle(exact), rtol=1e-8)
    np.testing.assert_allclose(ac["v(in,out)"], 1 - exact, rtol=1e-6, atol=1e-12)


def test_dc_sweeps_a_source() -> None:
    circuit = ohmic.Circuit("Divider\nV1 a 0 1\nR1 a b 1k\nR2 b 0 3k\n")
    dc = circuit.dc("v1", 0, 5, 0.5)
    assert dc.scale is not None
    np.testing.assert_allclose(dc.scale, np.arange(11) / 2, atol=1e-12)
    np.testing.assert_allclose(dc["v(b)"], np.arange(11) * 0.375, atol=1e-9)
    nested = circuit.run(".dc V1 0 2 1 R1 1k 3k 2k")["dc"]
    np.testing.assert_allclose(nested["v(b)"], [0, 0.75, 1.5, 0, 0.5, 1], atol=1e-9)


def test_noise_of_a_resistor() -> None:
    circuit = ohmic.Circuit("Noise\nV1 a 0 dc 0 ac 1\nR1 a b 1k\nC1 b 0 1p\n")
    noise = circuit.noise("v( b )", "V1", "dec", 5, 1, "1k")
    density = math.sqrt(4 * BOLTZMANN * 300.15 * 1e3)
    np.testing.assert_allclose(noise["onoise_spectrum"], density, rtol=1e-4)
    assert set(noise.tables) == {"noise", "integrated noise"}
    assert noise["onoise_total"].shape == ()
    assert float(noise["onoise_total"]) == pytest.approx(density * math.sqrt(999), rel=1e-3)
    assert noise.scale is not None


OTHERS = {
    ".tf v(out) V1": "tf",
    ".sens v(out)": "sens",
    ".pz in 0 out 0 vol pz": "pz",
    ".disto dec 2 1 10": "disto",
    ".pss 1k 0 out 128 5": "pss",
    ".hb 1k 5": "hb",
}


@pytest.mark.parametrize("statement", OTHERS)
def test_every_other_analysis_runs_as_text(statement: str) -> None:
    circuit = ohmic.Circuit(
        "Filter\nV1 in 0 dc 0 ac 1 distof1 1 sin(0 1 1k)\nR1 in out 1k\nC1 out 0 1u\n"
    )
    name = OTHERS[statement]
    result = circuit.run(statement)
    assert [analysis.name for analysis in result] == [name]
    assert len(result[name].keys()) > 0


def test_ports_and_periodic_noise() -> None:
    ports = "Ports\nV1 a 0 dc 0 ac 1 sin(0 0.1 1k) portnum 1 z0 50\nR1 a b 50\n"
    ports += "V2 b 0 dc 0 portnum 2 z0 50\n"
    result = ohmic.Circuit(ports).run(["sp lin 1 1k 1k", ".pnoise v(b) V1 dec 1 1 10 fund=1k"])
    # A resistor as large as the impedance of the ports reflects a third.
    assert complex(result["sp"]["s_1_1"][0]) == pytest.approx(1 / 3)
    assert "pnoise" in result["pnoise"].tables


def test_loop_gain_has_its_margins() -> None:
    circuit = ohmic.Circuit(
        "Loop\nE1 a 0 0 fb 1k\nR1 a out 1k\nC1 out 0 1u\nVloop out fb 0\n.stb Vloop dec 5 1 1meg\n"
    )
    loop = circuit.run()["stb"]
    frequency = loop.scale
    assert frequency is not None
    expected = 1e3 / (1 + 2j * math.pi * frequency * 1e-3)
    np.testing.assert_allclose(loop["loop_gain"], expected, rtol=1e-9)
    margin = 180 - math.degrees(math.atan(math.sqrt(1e6 - 1)))
    assert float(loop.tables["stbinfo"]["phase_margin"]) == pytest.approx(margin)


def test_a_signal_in_several_tables_must_be_chosen() -> None:
    circuit = ohmic.Circuit("Steady\nV1 a 0 sin(0 1 1k)\nR1 a b 1k\nR2 b 0 1k\n")
    pss = circuit.run(".pss 1k 0 b 128 5")["pss"]
    with pytest.raises(KeyError, match="several tables; choose one, as in tables"):
        pss["v(b)"]
    with pytest.raises(ValueError, match="several tables with a scale"):
        _ = pss.scale
    assert pss.tables["pss"]["v(b)"].dtype == np.float64
    harmonics = pss.tables["pssfreq"]
    assert abs(harmonics["v(b)"][1]) == pytest.approx(0.5, rel=1e-6)


def test_measurements_and_fourier() -> None:
    circuit = ohmic.Circuit(
        "Square\nV1 a 0 pulse(-1 1 0 1n 1n 0.499999m 1m)\nR1 a 0 1k\n"
        ".tran 1u 5m 0 1u\n.four 1k v(a)\n"
        ".meas tran top max v(a)\n.meas tran never when v(a)=7\n"
    )
    with pytest.warns(ohmic.SimulationWarning, match="measurement `never`: ") as caught:
        tran = circuit.run()["tran"]
    assert len(caught) == 1
    assert caught[0].filename == __file__
    assert tran.measurements["top"] == pytest.approx(1)
    assert math.isnan(tran.measurements["never"])
    [square] = tran.fourier
    assert (square.signal, square.frequency) == ("v(a)", 1e3)
    np.testing.assert_allclose(square.frequencies, 1e3 * np.arange(1, 10))
    np.testing.assert_allclose(square.magnitudes[::2], 4 / np.pi / np.arange(1, 10, 2), rtol=1e-2)
    exact = 100 * math.sqrt(sum(1 / n**2 for n in (3, 5, 7, 9)))
    assert square.thd == pytest.approx(exact, rel=1e-2)
    assert square.dc == pytest.approx(0, abs=1e-2)
    assert square.phases.shape == (9,)


DIODE = "Diode\n.model dm d is=1f\nV1 a 0 0.6\nD1 a 0 dm\nR1 a b {r}\nC1 b 0 1n\n.param r=1k\n"


def test_values_of_devices() -> None:
    circuit = ohmic.Circuit(DIODE)
    op = circuit.op()
    current = 1e-15 * math.exp(0.6 / (BOLTZMANN * 300.15 / 1.602176634e-19))
    assert float(op["@d1[id]"]) == pytest.approx(current, rel=1e-3)
    assert op["@D1[gd]"].shape == ()
    dc = circuit.dc("V1", 0, 0.6, 0.1)
    assert dc["@d1[id]"].shape == (7,)
    assert dc["@d1[id]"][-1] == pytest.approx(current, rel=1e-3)
    assert "@D1[id]" in op and "@d1[id]" in op.tables["op"] and "@d1[id]" in dc
    assert op.unit("@d1[id]") == ""
    assert "@d1[nothing]" not in op and "@d7[id]" not in op and "d1[id]" not in op
    with pytest.raises(KeyError, match="there is no"):
        op.unit("@d7[id]")
    with pytest.raises(KeyError, match="there is no"):
        op["@d1[nothing]"]
    with pytest.raises(KeyError, match="there is no"):
        op["@d7[id]"]
    with pytest.raises(KeyError, match="there is no"):
        circuit.ac("dec", 1, 1, 10)["@d1[id]"]


def test_values_of_devices_agree_with_those_that_a_netlist_saves() -> None:
    text = DIODE.replace("0.6", "0 sin(0 0.7 1k)") + ".save all @d1[id] @r1[i]\n.tran 10u 2m\n"
    for result in ohmic.Circuit(text).sweep({"r": [10, 1000]}):
        tran = result["tran"]
        saved = {name: tran[name] for name in ("@d1[id]", "@r1[i]")}
        bare = ohmic.Circuit(text.replace(".save", "*"), params=result.values).run()["tran"]
        for name, values in saved.items():
            assert name in tran.keys()
            assert name in bare and name not in bare.keys()
            np.testing.assert_array_equal(bare[name], values)
        # The same through a point of a sweep.
        [point] = ohmic.Circuit(text.replace(".save", "*")).sweep([result.values])
        np.testing.assert_array_equal(point["tran"]["@r1[i]"], saved["@r1[i]"])


def test_tables_are_like_mappings(rc: ohmic.Circuit) -> None:
    tran = rc.tran("0.1m", "1m")
    names = ["time", "v(in)", "i(v1)", "v(out)"]
    assert list(tran) == tran.keys() == names
    assert len(tran) == 4
    assert "V(out)" in tran and "v(nope)" not in tran
    assert dict(tran).keys() == set(names)
    [table] = tran.tables.values()
    assert (table.name, table.complete, len(table)) == ("tran", True, 4)
    assert [tran.unit(name) for name in names] == ["s", "V", "A", "V"]
    assert dict(table)["v(out)"] is tran["v(out)"]
    with pytest.raises(KeyError, match="no `v.nope.` in the tran results; it has time, v"):
        tran["v(nope)"]
    with pytest.raises(KeyError):
        tran.unit("v(nope)")


def test_arrays_are_shared_and_cannot_be_written(rc: ohmic.Circuit) -> None:
    tran = rc.tran("0.1m", "1m")
    assert tran["v(out)"] is tran["v(out)"]
    for name in ("time", "v(out)", "v(in,out)"):
        with pytest.raises(ValueError, match="read-only"):
            tran[name][0] = 1
    with pytest.raises(ValueError, match="read-only"):
        rc.op()["v(out)"][()] = 1
    # They live on without their results.
    output = tran["v(out)"]
    last = output[-1]
    del tran
    assert output[-1] == last


def test_repr(rc: ohmic.Circuit) -> None:
    assert repr(rc) == '<Circuit "A filter" from <netlist>>'
    [result] = rc.sweep({"r": ["2k"]}, "op")
    assert repr(result) == "<Result r=2000.0: op>"
    assert repr(result["op"]) == "<Analysis op: op>"
    assert repr(result["op"].tables["op"]) == "<Table op: 3 signals, 1 rows>"
