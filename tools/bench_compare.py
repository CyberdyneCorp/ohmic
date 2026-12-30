#!/usr/bin/env python3
"""Time Ohmic beside ngspice and RustSpice, and measure how far each is off.

Speed alone says little, because every program chooses its own time steps. Each
result is therefore compared with a reference: a run of ngspice with a small
step and tight tolerances. Ohmic repeats the reference, and the column `ref`
shows how far the two references are apart; smaller errors mean nothing.

Programs run in turn, one at a time. The time is user and system CPU time,
which other programs on the machine disturb less than elapsed time. Name the
programs with NGSPICE and RUSTSPICE or have them on PATH; absent ones are left
out.

`--more` takes other circuits, with BSIM4, PSP103 and digital parts. For PSP103, `--models`
names a folder that has `psp103.va` and, compiled by OpenVAF for ngspice, `psp103.osdi`
in any of its folders. Without them that circuit is left out.

`--large` takes circuits with up to 300,000 elements. A reference would take minutes there,
so `--no-reference` belongs to it, and the error is then the distance from ngspice.
`--before` names another build of Ohmic, which takes its turn beside the present one.
"""

import argparse
import bisect
import json
import math
import os
import pickle
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from array import array
from pathlib import Path

from bench_circuits import CIRCUITS, LARGE, MORE

# Tolerances of the references. ngspice gives up on some circuits with anything
# tighter than the first, and on the rectifier with that as well.
TIGHT = [
    {"reltol": 1e-6, "vntol": 1e-8, "abstol": 1e-13, "chgtol": 1e-15},
    {"reltol": 1e-5, "vntol": 1e-7},
]


def with_options(text, options):
    """Add an options line after the title."""
    title, rest = text.split("\n", 1)
    words = " ".join(f"{key}={value}" if value != "" else key for key, value in options.items())
    return f"{title}\n.options {words}\n{rest}" if options else text


def with_step(text, divisor):
    """Limit the time step of `.tran` to a part of its output step."""
    def limited(match):
        number, unit = re.fullmatch(r"([\d.]+)([a-z]*)", match[1]).groups()
        return f".tran {match[1]} {match[2]} 0 {float(number) / divisor:g}{unit}"
    return re.sub(r"\.tran (\S+) (\S+)", limited, text)


def commands(ohmic, before, ngspice, rustspice):
    """Return {program: (deck options, command for a deck and an output)}."""
    run = lambda program: ({}, lambda deck, raw: [program, "run", "-q", "-j", "1", "-o", raw, deck])
    table = {"ohmic": run(ohmic)}
    if before:
        table["before"] = run(before)
    if ngspice:
        table["ngspice"] = ({}, lambda deck, raw: [ngspice, "-b", "-r", raw, deck])
        table["ngspice-klu"] = ({"klu": ""}, table["ngspice"][1])
    if rustspice:
        table["rustspice"] = ({}, lambda deck, raw: [
            rustspice, "run", "-q", "--device", "cpu", "--threads", "1", "--raw", raw, deck])
    return table


def peak_memory(process):
    """The most memory a running process has used so far, in KiB."""
    # The figure of `wait4` would include Python, from which the process began.
    try:
        status = Path(f"/proc/{process}/status").read_text()
    except OSError:
        return 0
    found = re.search(r"VmHWM:\s+(\d+)", status)
    return int(found[1]) if found else 0


def execute(command, folder, limit):
    """Run a command in a folder; return CPU seconds, wall seconds, peak MiB, exit code and output."""
    start = time.perf_counter()
    with tempfile.TemporaryFile() as log:
        child = subprocess.Popen(command, cwd=folder, stdout=log, stderr=log, stdin=subprocess.DEVNULL)
        memory = 0
        while True:
            pid, status, usage = os.wait4(child.pid, os.WNOHANG)
            if pid:
                break
            if time.perf_counter() - start > limit:
                child.kill()
                os.wait4(child.pid, 0)
                child.returncode = -9
                return math.nan, limit, math.nan, -9, "stopped at the time limit"
            memory = max(memory, peak_memory(child.pid))
            time.sleep(0.001)
        child.returncode = os.waitstatus_to_exitcode(status)
        log.seek(0)
        output = log.read().decode(errors="replace")
    wall = time.perf_counter() - start
    return usage.ru_utime + usage.ru_stime, wall, memory / 1024, child.returncode, output


def read_signals(path, probe):
    """Yield the scale and one signal of every plot that has it."""
    data, at = Path(path).read_bytes(), 0
    while (end := data.find(b"Binary:\n", at)) >= 0:
        lines = data[at:end].decode().splitlines()
        head = dict(line.split(":", 1) for line in lines if ":" in line and line[0] not in "\t ")
        width = 2 if "complex" in head["Flags"] else 1
        rows, count = int(head["No. Points"]), int(head["No. Variables"])
        names = [line.split()[1].lower() for line in lines if line[:1] == "\t" and line.split()][-count:]
        start = end + len(b"Binary:\n")
        at = start + 8 * width * rows * count
        if probe not in names or rows == 0:
            continue
        flat = array("d")
        flat.frombytes(data[start:at])
        column, stride = names.index(probe) * width, count * width
        signal = flat[column::stride]
        if width == 2:
            signal = [complex(*pair) for pair in zip(signal, flat[column + 1 :: stride])]
        yield flat[0::stride], signal


def interpolate(xs, ys, x):
    right = min(max(bisect.bisect_left(xs, x), 1), len(xs) - 1)
    x0, x1 = xs[right - 1], xs[right]
    return ys[right] if x1 == x0 else ys[right - 1] + (ys[right] - ys[right - 1]) * (x - x0) / (x1 - x0)


def period(times, values):
    """Mean period over the second half, from the rising crossings of the middle."""
    half = len(times) // 2
    middle = (max(values[half:]) + min(values[half:])) / 2
    marks = [
        times[k - 1] + (middle - values[k - 1]) * (times[k] - times[k - 1]) / (values[k] - values[k - 1])
        for k in range(half, len(times)) if values[k - 1] < middle <= values[k]
    ]
    return (marks[-1] - marks[0]) / (len(marks) - 1) if len(marks) > 2 else math.nan


def error(kind, reference, result):
    """Root mean square error over the range, or the relative error of a period."""
    if reference is None:
        return math.nan
    (rx, ry), (x, y) = reference, result
    if kind == "period":
        exact = period(rx, ry)
        return abs(period(x, y) - exact) / exact
    if kind == "wave":
        points = [rx[0] + (rx[-1] - rx[0]) * k / 4000 for k in range(1, 4001)]
        pairs = [(interpolate(rx, ry, p), interpolate(x, y, p)) for p in points]
        size = max(ry) - min(ry)
    else:
        # An operating point has no scale, and its first column is any node. A
        # sweep may lack its last point or place one a rounding error away.
        pairs = [(ry[0], y[0])] if len(ry) == len(y) == 1 else []
        for at, value in zip(x, y) if not pairs else ():
            near = bisect.bisect_left(rx, at - 1e-6 * abs(at) - 1e-12)
            if near < len(rx) and abs(rx[near] - at) <= 1e-5 * abs(at) + 1e-11:
                pairs.append((ry[near], value))
        if len(pairs) < 0.99 * len(ry):
            return math.nan
        size = max(abs(value) for value in ry)
    return math.sqrt(sum(abs(a - b) ** 2 for a, b in pairs) / len(pairs)) / size


class Bench:
    """Runs circuits in a folder of its own."""

    def __init__(self, programs, folder, limit, models):
        self.programs, self.folder, self.limit = programs, Path(folder), limit
        self.models = models

    def with_model(self, program, circuit, text):
        """Let a program find the model in Verilog-A that a circuit needs."""
        (self.folder / ".spiceinit").write_text(
            f"osdi '{self.models[circuit.model + '.osdi']}'\n" if circuit.model else "\n")
        if not circuit.model or program.startswith("ngspice"):
            return text
        title, rest = text.split("\n", 1)
        return f'{title}\n.hdl "{self.models[circuit.model + ".va"]}"\n{rest}'

    def run(self, program, circuit, text):
        """Run once; return the measurements, and the signal or a reason."""
        options, command = self.programs[program]
        deck, raw = self.folder / f"{program}.cir", self.folder / f"{program}.raw"
        raw.unlink(missing_ok=True)
        deck.write_text(with_options(self.with_model(program, circuit, text), options))
        cpu, wall, memory, code, output = execute(command(str(deck), str(raw)), self.folder, self.limit)
        signal = next(read_signals(raw, circuit.probe), None) if raw.exists() else None
        raw.unlink(missing_ok=True)
        if code or signal is None:
            words = re.findall(r".*(?:rror|time limit|too small).*", output)
            return None, (words or output.splitlines() or ["no result"])[0].strip()[:150]
        return (cpu, wall, memory), signal

    def reference(self, circuit, divisor, store):
        """The reference and the distance between the two programs that made it."""
        kept = store and store / f"{circuit.name}-{divisor:g}.pickle"
        if kept and kept.exists():
            text, signal, distance = pickle.loads(kept.read_bytes())
            if text == circuit.text:
                return signal, distance
        plain = with_step(circuit.text, divisor)
        if "noise" not in circuit.probe:
            plain = plain.replace("\n.end\n", f"\n.save {circuit.probe}\n.end\n")
        for options in TIGHT:
            text = with_options(plain, options)
            made = [self.run(name, circuit, text) for name in ("ngspice-klu", "ohmic") if name in self.programs]
            failed = [signal for numbers, signal in made if numbers is None]
            if not failed:
                break
        if failed:
            print(f"no reference for {circuit.name}: {failed[0]}")
            return None, math.nan
        signals = [signal for _, signal in made]
        distance = error(circuit.kind, signals[0], signals[-1])
        if kept:
            store.mkdir(parents=True, exist_ok=True)
            kept.write_bytes(pickle.dumps((circuit.text, signals[0], distance)))
        return signals[0], distance

    def compare(self, circuit, options, divisor, repeats, reference):
        """Run every program in turn, `repeats` times."""
        text = with_options(circuit.text, options)
        text = with_step(text, divisor) if divisor else text
        samples, signals, refusals = {name: [] for name in self.programs}, {}, {}
        for _ in range(repeats):
            for name in self.programs:
                if name in refusals:
                    continue
                numbers, signal = self.run(name, circuit, text)
                if numbers is None:
                    refusals[name] = signal
                else:
                    samples[name].append(numbers)
                    signals[name] = signal
        if reference is None:
            reference = next((signals[name] for name in ("ngspice-klu", "ngspice", "before") if name in signals), None)
        rows = {}
        for name, signal in signals.items():
            if name in refusals:
                continue
            cpu, wall, memory = zip(*samples[name])
            spread = (max(cpu) - min(cpu)) / statistics.median(cpu)
            rows[name] = {
                "cpu": statistics.median(cpu), "least": min(cpu), "spread": spread,
                "wall": min(wall), "memory": max(memory), "points": len(signal[0]),
                "error": error(circuit.kind, reference, signal),
            }
        return rows, refusals


def show(circuit, distance, rows, refusals):
    for name, row in rows.items():
        print(
            f"{circuit.name:20} {name:12} cpu {row['cpu'] * 1e3:8.1f} ms  spread {row['spread'] * 100:3.0f} %  "
            f"wall {row['wall'] * 1e3:8.1f} ms  {row['memory']:6.1f} MiB  {row['points']:7} points  "
            f"error {row['error']:.1e}  ref {distance:.0e}"
        )
    for name, reason in refusals.items():
        print(f"{circuit.name:20} {name:12} failed: {reason}")
    sys.stdout.flush()


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("circuits", nargs="*", help="names, or parts of names, of circuits")
    parser.add_argument("--more", action="store_true", help="BSIM4, PSP103 and digital circuits in place of the others")
    parser.add_argument("--large", action="store_true", help="circuits of the size of a layout in place of the others")
    parser.add_argument("--models", type=Path, help="folder with psp103.va and psp103.osdi")
    parser.add_argument("--ohmic", default="target/release/ohmic")
    parser.add_argument("--before", type=Path, help="another build of Ohmic to compare with")
    parser.add_argument("--no-reference", action="store_true", help="measure errors from ngspice at the same tolerances")
    parser.add_argument("--repeat", type=int, default=5)
    parser.add_argument("--reltol", type=float, help="tolerance, for programs that read it")
    parser.add_argument("--step-divisor", type=float, default=0,
                        help="limit time steps to the output step divided by this")
    parser.add_argument("--reference-divisor", type=float, default=10)
    parser.add_argument("--references", type=Path, help="keep the references in this folder")
    parser.add_argument("--limit", type=float, default=60, help="seconds that one run may take")
    parser.add_argument("--json", type=Path, help="write the numbers to this file")
    arguments = parser.parse_args()
    find = lambda variable, program: os.environ.get(variable) or shutil.which(program)
    before = arguments.before and str(arguments.before.resolve())
    programs = commands(str(Path(arguments.ohmic).resolve()), before, find("NGSPICE", "ngspice"), find("RUSTSPICE", "rustspice"))
    names = arguments.circuits
    circuits = LARGE if arguments.large else MORE if arguments.more else CIRCUITS
    chosen = [c for c in circuits if not names or any(name in c.name for name in names)]
    models = {path.name: path.resolve() for path in arguments.models.rglob("*.*")} if arguments.models else {}
    for circuit in chosen:
        if circuit.model and not {f"{circuit.model}.va", f"{circuit.model}.osdi"} <= models.keys():
            print(f"{circuit.name} is left out: `--models` names no folder with {circuit.model}.va and {circuit.model}.osdi")
            chosen = [other for other in chosen if other is not circuit]
    options = {"reltol": arguments.reltol} if arguments.reltol else {}
    print(f"load average {os.getloadavg()[0]:.1f}, {os.cpu_count()} cores")
    numbers = {}
    with tempfile.TemporaryDirectory() as folder:
        bench = Bench(programs, folder, arguments.limit, models)
        for circuit in chosen:
            reference, distance = None, math.nan
            if not arguments.no_reference:
                reference, distance = bench.reference(circuit, arguments.reference_divisor, arguments.references)
            rows, refusals = bench.compare(
                circuit, options, arguments.step_divisor, arguments.repeat, reference)
            show(circuit, distance, rows, refusals)
            numbers[circuit.name] = {"reference": distance, "programs": rows, "failed": refusals}
    if arguments.json:
        arguments.json.write_text(json.dumps(numbers, indent=1))


if __name__ == "__main__":
    main()
