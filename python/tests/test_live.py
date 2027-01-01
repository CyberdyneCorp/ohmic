"""Transient analyses that run in slices beside a program."""

import math
import threading
import time

import numpy as np
import pytest

import ohmic
from conftest import ENDLESS

PIN = """A pin and a capacitor
Vpin pin 0   external rser=1k
C1   pin 0   1u ic=0
"""


def test_slices_follow_a_source() -> None:
    live = ohmic.Circuit(PIN).live("10u", 1)
    assert (live.time, live["v(pin)"], live.ended) == (0, 0, False)
    live.drive("Vpin", [(0, 0), ("1u", 5)])
    tables = [live.go_on(1e-3 * slice) for slice in range(1, 6)]
    assert live.time == 5e-3
    times = np.concatenate([table["time"] for table in tables])
    level = np.concatenate([table["v(pin)"] for table in tables])
    assert np.all(np.diff(times) > 0)
    # The middle of the ramp counts as the jump.
    exact = 5 * (1 - np.exp(-(times[times > 1e-6] - 0.5e-6) / 1e-3))
    assert np.abs(level[times > 1e-6] - exact).max() < 1e-3
    assert level[-1] == live["v(pin)"]


def test_an_open_pin_leaves_the_capacitor_alone() -> None:
    live = ohmic.Circuit(PIN).live("10u", 1)
    live.drive("vpin", [(0, 0), ("1u", 5)])
    live.go_on("1m")
    held = live["v(pin)"]
    live.set_resistance("vpin", math.inf)
    live.go_on("9m")
    assert live["v(pin)"] == pytest.approx(held, rel=1e-6)
    live.set_resistance("vpin", "1k")
    live.go_on("20m")
    assert live["v(pin)"] == pytest.approx(5, abs=1e-3)


def test_the_end_and_times_that_have_passed() -> None:
    live = ohmic.Circuit(PIN).live("10u", "2m")
    assert not live.go_on("1m").complete, "the analysis goes on"
    passed = live.go_on("1m")
    assert len(passed["time"]) == 0
    assert not passed.complete
    assert live.go_on("5m").complete
    assert live.ended
    assert live.time == 2e-3
    assert live["v(pin)"] == 0
    with pytest.raises(ValueError, match="has ended"):
        live.go_on("6m")


def test_mistakes() -> None:
    live = ohmic.Circuit(PIN).live("10u", "2m")
    with pytest.raises(KeyError):
        live["v(nowhere)"]
    with pytest.raises(ValueError):
        live.drive("c1", [(0, 1)])
    with pytest.raises(ValueError):
        live.drive("vpin", [(2, 1), (1, 1)])
    with pytest.raises(ohmic.SimulationError, match="negative"):
        live.set_resistance("vpin", -1)
    # None of them ends the analysis.
    live.go_on("1m")


def test_a_circuit_can_live_twice() -> None:
    circuit = ohmic.Circuit(PIN)
    one, other = circuit.live("10u", 1), circuit.live("10u", 1)
    one.drive("vpin", [(0, 5)])
    one.go_on("9m")
    other.go_on("9m")
    assert one["v(pin)"] > 4.9
    assert other["v(pin)"] == 0


def test_a_second_thread_is_refused_and_does_not_wait() -> None:
    live = ohmic.Circuit(ENDLESS).live("1n", 10)
    ended = []

    def work() -> None:
        live.go_on("30m")
        ended.append(live.time)

    thread = threading.Thread(target=work)
    thread.start()
    refused = 0
    while thread.is_alive():
        try:
            live.time  # noqa: B018
        except RuntimeError:
            refused += 1
        time.sleep(0.001)
    thread.join()
    assert refused > 0
    assert ended == [30e-3]
