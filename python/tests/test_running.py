"""Stopping, progress, threads and memory."""

import gc
import os
import resource
import signal
import subprocess
import sys
import threading
import time
from collections.abc import Iterator
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np
import pytest

import ohmic
from conftest import ENDLESS, FILTER

# How long stopping may take on a busy machine. It is about 0.05 s on a quiet one.
SOON = 2.0


@pytest.fixture(autouse=True)
def ctrl_c() -> Iterator[None]:
    """A shell starts what runs in its background with interrupts ignored. The endless analyses
    below would then fill the memory."""
    before = signal.signal(signal.SIGINT, signal.default_int_handler)
    yield
    signal.signal(signal.SIGINT, before)


def interrupt_after(seconds: float) -> threading.Timer:
    timer = threading.Timer(seconds, os.kill, (os.getpid(), signal.SIGINT))
    timer.start()
    return timer


@pytest.mark.parametrize("points", [1, 100])
def test_an_interrupt_stops_a_long_analysis(points: int) -> None:
    circuit = ohmic.Circuit(ENDLESS + ".param unused=1\n")
    timer = interrupt_after(0.3)
    started = time.monotonic()
    with pytest.raises(KeyboardInterrupt):
        circuit.sweep({"r1[r]": np.arange(1, points + 1)}, signals=["v(a)"])
    assert 0.25 < time.monotonic() - started < 0.3 + SOON
    timer.join()
    # The circuit can go on.
    assert circuit.with_values({"r1[r]": 5}).op()["v(a)"] == pytest.approx(0)


def test_stopping_does_not_take_longer_with_time() -> None:
    circuit = ohmic.Circuit(ENDLESS + ".param unused=1\n")
    pressed: list[float] = []

    def press() -> None:
        pressed.append(time.monotonic())
        os.kill(os.getpid(), signal.SIGINT)

    # Long enough for tables whose copies would take over a second.
    timer = threading.Timer(1.5, press)
    timer.start()
    with pytest.raises(KeyboardInterrupt):
        circuit.sweep({"unused": range(100)}, signals=["v(a)"])
    waited = time.monotonic() - pressed[0]
    timer.join()
    assert waited < 1


def test_many_threads_are_not_too_many() -> None:
    circuit = ohmic.Circuit(FILTER)
    started = time.monotonic()
    assert len(circuit.sweep({"r": [1, 2]}, "op", jobs=100_000)) == 2
    assert time.monotonic() - started < SOON


def test_an_exception_of_the_callback_stops_it() -> None:
    class Enough(Exception):
        pass

    def stop(done: float) -> None:
        raise Enough(done)

    started = time.monotonic()
    with pytest.raises(Enough) as caught:
        ohmic.Circuit(ENDLESS).run(progress=stop)
    assert time.monotonic() - started < SOON
    assert 0 <= caught.value.args[0] < 0.01


def test_progress_rises_to_one() -> None:
    circuit = ohmic.Circuit(FILTER + ".tran 1u 200m 0 1u\n.op\n.tran 1u 200m 0 1u\n")
    seen: list[float] = []
    circuit.run(progress=seen.append)
    assert seen == sorted(seen)
    assert seen[-1] == 1.0
    assert all(0 <= done <= 1 for done in seen)
    seen.clear()
    values = {"r": np.linspace(1e3, 2e3, 30)}
    circuit.sweep(values, "tran", signals=["v(out)"], progress=seen.append)
    assert seen == sorted(seen)
    assert seen[-1] == 1.0


def test_other_threads_run_meanwhile() -> None:
    stopped = threading.Event()
    counted = 0

    def stop(_: float) -> None:
        if stopped.is_set():
            raise InterruptedError

    def simulate() -> None:
        with pytest.raises(InterruptedError):
            ohmic.Circuit(ENDLESS).run(progress=stop)

    thread = threading.Thread(target=simulate)
    thread.start()
    started = time.monotonic()
    while time.monotonic() - started < 0.3:
        counted += 1
    assert thread.is_alive()
    stopped.set()
    thread.join(SOON)
    assert not thread.is_alive()
    assert counted > 1000


def test_threads_share_circuits_and_results(rc: ohmic.Circuit) -> None:
    alone = rc.tran("1u", "2m")

    def work(number: int) -> bool:
        resistance = 1e3 * (1 + number % 4)
        changed = rc.with_values(r=resistance).op()["@r1[r]"]
        same = np.array_equal(rc.tran("1u", "2m")["v(out)"], alone["v(out)"])
        drop = np.array_equal(alone["v(in,out)"], alone["v(in)"] - alone["v(out)"])
        return bool(same and drop and changed == resistance and len(alone["@r1[i]"]) > 100)

    with ThreadPoolExecutor(8) as pool:
        assert all(pool.map(work, range(64)))


def test_a_child_process_can_simulate() -> None:
    code = "import ohmic; print(float(ohmic.Circuit('t\\nV1 a 0 3\\nR1 a 0 1\\n').op()['v(a)']))"
    ran = subprocess.run([sys.executable, "-c", code], capture_output=True, text=True, check=True)
    assert ran.stdout == "3.0\n"


def resident() -> int:
    """The memory in use now, in bytes."""
    pages = int(Path("/proc/self/statm").read_text().split()[1])
    return pages * resource.getpagesize()


@pytest.mark.skipif(not Path("/proc/self/statm").exists(), reason="reads /proc")
def test_memory_stays_the_same_over_many_runs() -> None:
    circuit = ohmic.Circuit(FILTER + ".tran 1u 10m 0 1u\n")

    def runs(count: int) -> None:
        for number in range(count):
            changed = circuit.with_values(r=1e3 + number)
            tran = changed.run()["tran"]
            assert len(tran["v(out)"]) > 10_000 and len(tran["v(in,out)"]) > 10_000
            with pytest.raises(ohmic.NetlistError):
                changed.dc("v9", 0, 1, 1)
        changed.sweep({"r": [1, 2, 3]})
        gc.collect()

    runs(40)
    before = resident()
    runs(200)
    # One run holds about 0.4 MB, so that a leak would be 80 MB.
    assert resident() - before < 16e6
