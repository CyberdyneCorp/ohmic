#!/usr/bin/env python3
"""Time a sweep over many values of a resistor on one thread and on several.

Ohmic runs the sweep itself. ngspice changes the resistor in a script, and uses
several threads as several processes that share out the points. RustSpice has no
sweep on its command line, so it starts once per point. The last value of the
output shows that all of them simulated the same circuits.

Name the programs with NGSPICE and RUSTSPICE or have them on PATH.
"""

import argparse
import os
import re
import resource
import shutil
import statistics
import subprocess
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from bench_circuits import COMMON_EMITTER
from bench_compare import read_signals

PROBE = "v(out)"


def values(count):
    return [1000 + 9000 * k / (count - 1) for k in range(count)]


def deck(load, extra=""):
    text = COMMON_EMITTER.replace("rl out 0 10k", f"rl out 0 {load}")
    text = re.sub(r"\.tran .*", ".tran 20n 0.2m", text)
    return text.replace(".end\n", f"{extra}.end\n")


def call(command, folder):
    done = subprocess.run(command, cwd=folder, capture_output=True, text=True, stdin=subprocess.DEVNULL)
    if done.returncode:
        raise SystemExit(f"{command[0]} failed:\n{done.stdout[-500:]}{done.stderr[-500:]}")
    return done.stdout


def ohmic(program, folder, loads, threads):
    text = deck("{load}", f".param load={loads[0]}\n.save {PROBE}\n")
    (folder / "sweep.cir").write_text(text)
    points = "load=" + ",".join(map(repr, loads))
    call([program, "sweep", "-q", "-j", str(threads), "-p", points, "-o", "sweep.raw", "sweep.cir"], folder)
    return [signal[-1] for _, signal in read_signals(folder / "sweep.raw", PROBE)]


def ngspice(program, folder, loads, threads):
    def share(index):
        part = loads[index::threads]
        loop = (
            f".control\nforeach load {' '.join(map(repr, part))}\nalter rl = $load\ntran 20n 0.2m\n"
            f"let last = {PROBE}[length({PROBE})-1]\necho \"last $&last\"\ndestroy all\nend\nquit\n.endc\n"
        )
        path = folder / f"part{index}.cir"
        path.write_text(deck(loads[0], f".save {PROBE}\n{loop}"))
        found = re.findall(r"^last (\S+)", call([program, "-b", path.name], folder), re.M)
        return [float(value) for value in found]
    with ThreadPoolExecutor(threads) as pool:
        parts = list(pool.map(share, range(threads)))
    return [parts[k % threads][k // threads] for k in range(len(loads))]


def rustspice(program, folder, loads, threads):
    def point(index):
        path, raw = folder / f"p{index}.cir", folder / f"p{index}.raw"
        path.write_text(deck(loads[index]))
        call([program, "run", "-q", "--device", "cpu", "--threads", "1", "--raw", raw.name, path.name], folder)
        last = next(read_signals(raw, PROBE))[1][-1]
        raw.unlink()
        return last
    with ThreadPoolExecutor(threads) as pool:
        return list(pool.map(point, range(len(loads))))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--ohmic", default="target/release/ohmic")
    parser.add_argument("--points", type=int, default=100)
    parser.add_argument("--threads", type=int, default=os.cpu_count(), help="threads of the second run")
    parser.add_argument("--repeat", type=int, default=5)
    arguments = parser.parse_args()
    programs = {
        "ohmic": (ohmic, str(Path(arguments.ohmic).resolve())),
        "ngspice": (ngspice, os.environ.get("NGSPICE") or shutil.which("ngspice")),
        "rustspice": (rustspice, os.environ.get("RUSTSPICE") or shutil.which("rustspice")),
    }
    programs = {name: pair for name, pair in programs.items() if pair[1]}
    loads = values(arguments.points)
    print(f"load average {os.getloadavg()[0]:.1f}, {os.cpu_count()} cores")
    samples, lasts = {}, {}
    with tempfile.TemporaryDirectory() as folder:
        for _ in range(arguments.repeat):
            for threads in (1, arguments.threads):
                for name, (run, program) in programs.items():
                    before = resource.getrusage(resource.RUSAGE_CHILDREN)
                    start = time.perf_counter()
                    lasts[name] = run(program, Path(folder), loads, threads)
                    wall = time.perf_counter() - start
                    after = resource.getrusage(resource.RUSAGE_CHILDREN)
                    cpu = after.ru_utime + after.ru_stime - before.ru_utime - before.ru_stime
                    samples.setdefault((name, threads), []).append((wall, cpu))
    for (name, threads), taken in samples.items():
        wall, cpu = zip(*taken)
        assert len(lasts[name]) == len(loads), name
        distance = max(abs(a - b) for a, b in zip(lasts[name], lasts["ohmic"]))
        print(
            f"{name:10} {threads} threads  wall {statistics.median(wall) * 1e3:7.0f} ms "
            f"({min(wall) * 1e3:.0f} to {max(wall) * 1e3:.0f})  cpu {statistics.median(cpu) * 1e3:7.0f} ms  "
            f"last value within {distance:.1e} V of Ohmic"
        )


if __name__ == "__main__":
    main()
