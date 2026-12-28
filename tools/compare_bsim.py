#!/usr/bin/env python3
"""Compare the BSIM transistors of Ohmic and ngspice at the points of the ngspice QA suite.

Name the test directories of an ngspice source tree, which are not part of this
project: `tests/bsim3`, `tests/bsim4`, or one of their folders with a `qaSpec`.
ngspice is a development tool only: name it with NGSPICE or have it on PATH.

Every bias point is one transistor with a source at each terminal, so nothing
but the model differs. Each program gives the current into every terminal, the
conductance and the capacitance from every terminal to every other one, and the
noise of the current at every terminal. The reference files hold a few of these.
The error of a value is relative to it. Values below the floors (0.1 pA, 0.1 pS,
1e-20 F and 1e-30 A^2/Hz, as in the QA suite) count as if they were that large.
The references are without `gmin`, so it is close to zero unless `--gmin` sets it.

`--card` and `--instance` add parameters, to compare Ohmic with ngspice where
there is no reference: `--card "version=4.5 rdsmod=1" --instance "nf=4"`.
"""

import argparse
import math
import os
import re
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from compare_ngspice import canonical, read_raw

PINS = "dgsb"
FLOORS = {"i": 1e-13, "g": 1e-13, "c": 1e-20, "n": 1e-30}
OPTIONS = ".options reltol=1e-6 abstol=1e-16 vntol=1e-10 gmin="


def assignments(text):
    """Read `name = (value)` pairs. The later one of the same name counts."""
    pairs = re.findall(r"([\w()]+)\s*=\s*(\([^)]*\)|\S+)", text)
    return {name.lower(): value.strip("()") for name, value in pairs}


def pin_voltages(text):
    """`V(g)=0.1,0.2` becomes ("g", [0.1, 0.2])."""
    name, values = re.fullmatch(r"V\((\w)\)=(\S+)", text.strip()).groups()
    return name, [float(value) for value in values.split(",")]


def read_spec(folder):
    """Return the settings of a `qaSpec` and its tests, each {key: [text]}."""
    common, tests, simulator = {}, [], None
    for line in (folder / "qaSpec").read_text().splitlines():
        line = line.split("//")[0].strip()
        if line.startswith("`"):
            simulator = line.split()[1] if line.startswith("`ifdef") else None
        elif line and simulator in (None, "ngspice"):
            key, _, value = line.partition(" ")
            if key == "test":
                tests.append({})
            (tests[-1] if tests else common).setdefault(key, []).append(value.strip())
    return common, tests


class Case:
    """One test: the transistor, its bias points and what the reference says."""

    def __init__(self, folder, common, test, args):
        self.folder, self.name = folder, f"{folder.parent.name}/{folder.name} {test['test'][0]}"
        # The other entry, for the opposite polarity, is not used by these suites.
        self.polarity, selection = common["nTypeSelectionArguments"][0].split(None, 1)
        self.card = assignments(selection)
        for source in test["modelParameters"]:
            self.card |= assignments(source if "=" in source else (folder / source).read_text())
        self.card |= assignments(args.card)
        self.instance = assignments(test["instanceParameters"][0]) | assignments(args.instance)
        temperatures = args.temp or test.get("temperature", common["temperature"])[0]
        self.temperatures = [float(value) for value in temperatures.split()]
        self.points = self.bias_points(test)
        self.frequency = test.get("freq", [None])[0]
        kinds = {output[0].lower() for output in test["outputs"][0].split()}
        self.kind = "noise" if "n" in kinds else "dc" if kinds == {"i"} else "ac"
        self.gmin = args.gmin
        self.changed = bool(args.card or args.instance or args.temp)
        self.reference = folder / "reference" / f"{test['test'][0]}.standard"

    @staticmethod
    def bias_points(test):
        fixed = dict(pin_voltages(part) for part in test["biases"][0].split())
        fixed = {pin: values[0] for pin, values in fixed.items()}
        points = [fixed]
        if "biasList" in test:
            listed, values = pin_voltages(test["biasList"][0])
            points = [fixed | {listed: value} for value in values]
        if "biasSweep" not in test:
            return points
        swept, (start, stop, step) = pin_voltages(test["biasSweep"][0])
        steps = [start + k * step for k in range(round((stop - start) / step) + 1)]
        return [point | {swept: value} for point in points for value in steps]

    def deck(self, temperature, copies, analysis):
        """A deck with one transistor for each of `copies`: (voltages, excited pin)."""
        lines = [self.name, f".model n {self.polarity}"]
        lines += [f"+ {name}={value}" for name, value in self.card.items()]
        size = " ".join(f"{name}={value}" for name, value in self.instance.items())
        for at, (point, excited) in enumerate(copies):
            nodes = " ".join(f"{pin}{at}" for pin in PINS)
            lines += [f"m{at} {nodes} n {size}"]
            lines += [f"v{pin}{at} {pin}{at} 0 dc {point[pin]:.12g} ac {int(pin == excited)}" for pin in PINS]
        return "\n".join([*lines, *analysis, f".temp {temperature}", OPTIONS + self.gmin, ".end", ""])


class Refused(Exception):
    """A program gave no results."""


def simulate(program, path, deck, folder, limit=600, start=""):
    """Run a deck and return {signal: values} of its analysis.

    `limit` is the longest time in seconds, and `start` what ngspice reads first.
    """
    folder = Path(tempfile.mkdtemp(dir=folder))
    (folder / ".spiceinit").write_text(start)
    source, out = folder / "deck.cir", folder / "out.raw"
    source.write_text(deck)
    command = [path, "run", "-q", "-o", out, source] if program == "ohmic" else [path, "-b", "-r", out, source]
    # The BSIM code of ngspice leaves files in the working directory.
    try:
        done = subprocess.run(command, capture_output=True, text=True, timeout=limit, cwd=folder)
    except subprocess.TimeoutExpired as reason:
        raise Refused(f"no result in {limit} s") from reason
    plots = read_raw(out) if out.exists() else {}
    if not plots:
        text = [line for line in (done.stderr or done.stdout).splitlines() if line.strip()]
        raise Refused(text[0].strip() if program == "ohmic" and text else " ".join(text)[-200:])
    names, columns = next(iter(plots.values()))
    shutil.rmtree(folder)
    return dict(zip(map(canonical, names), columns))


def currents(case, temperature, run):
    signals = run(case.deck(temperature, [(point, None) for point in case.points], [".op"]))
    rows = range(len(case.points))
    return [{f"i({pin})": -signals[f"i(v{pin}{at})"][0] for pin in PINS} for at in rows]


def admittances(case, temperature, run):
    """Conductances and capacitances, as currents into the terminals per volt."""
    sweep = case.frequency or f"lin 1 {1 / (2 * math.pi):.17g} {1 / (2 * math.pi):.17g}"
    copies = [(point, pin) for point in case.points for pin in PINS]
    signals = run(case.deck(temperature, copies, [f".ac {sweep}"]))
    frequencies = [abs(value) for value in signals["frequency"]]
    rows = []
    for at in range(len(case.points)):
        for step, frequency in enumerate(frequencies):
            row = {}
            for column, excited in enumerate(PINS):
                for pin in PINS:
                    value = -signals[f"i(v{pin}{4 * at + column})"][step]
                    sign = 1 if pin == excited else -1
                    row[f"g({pin},{excited})"] = value.real
                    row[f"c({pin},{excited})"] = sign * value.imag / (2 * math.pi * frequency)
            rows.append(row)
    return rows


def noises(case, temperature, run):
    """Noise density of each terminal current, in A^2/Hz."""
    rows = []
    for point in case.points:
        densities = {}
        for pin in PINS:
            analysis = [f"h1 out 0 v{pin}0 1", f".noise v(out) vg0 {case.frequency or 'lin 1 1 1'}"]
            signals = run(case.deck(temperature, [(point, "g")], analysis))
            densities[f"n({pin})"] = [abs(value) ** 2 for value in signals["onoise_spectrum"]]
        rows += [dict(zip(densities, values)) for values in zip(*densities.values())]
    return rows


def reference_rows(case):
    head, *lines = case.reference.read_text().splitlines()
    names = [name.lower() for name in head.split()[1:]]
    return [dict(zip(names, map(float, line.split()[1:]))) for line in lines if line.strip()]


def worst_error(values, expected):
    """The largest error of `values` for each kind of quantity: {kind: (error, place)}."""
    if len(values) != len(expected):
        raise Refused(f"{len(values)} rows instead of {len(expected)}")
    worst = {}
    for at, (row, right) in enumerate(zip(values, expected)):
        for name in right:
            error = abs(row[name] - right[name]) / max(abs(right[name]), FLOORS[name[0]])
            error = error if math.isfinite(error) else math.inf
            if error >= worst.get(name[0], (0.0, ""))[0]:
                worst[name[0]] = error, f"{name} row {at + 1} {right[name]:.3e}"
    return worst


def run_case(case, programs, folder):
    """Return the results of each program, or the reason why there are none."""
    measure = {"dc": currents, "ac": admittances, "noise": noises}[case.kind]
    results = {}
    for program, path in programs.items():
        try:
            results[program] = [
                row
                for temperature in case.temperatures
                for row in measure(case, temperature, lambda deck: simulate(program, path, deck, folder))
            ]
        except Refused as reason:
            results[program] = str(reason)
    if not case.changed and case.reference.exists():
        results["reference"] = reference_rows(case)
    return results


def compare(results):
    """Yield (what, worst errors or a reason) for each pair of results."""
    for program in ("ngspice", "ohmic"):
        if isinstance(results.get(program), str):
            yield program, results[program]
    for left, right in (("ngspice", "reference"), ("ohmic", "reference"), ("ohmic", "ngspice")):
        if isinstance(results.get(left), list) and isinstance(results.get(right), list):
            try:
                yield f"{left} / {right}", worst_error(results[left], results[right])
            except Refused as reason:
                yield f"{left} / {right}", str(reason)


def find_cases(args):
    folders = []
    for path in args.paths:
        found = sorted(spec.parent for spec in path.rglob("qaSpec"))
        if not found:
            sys.exit(f"{path} has no folder with a qaSpec")
        folders += found
    for folder in folders:
        common, tests = read_spec(folder)
        for test in tests:
            case = Case(folder.resolve(), common, test, args)
            if re.search(args.filter, case.name):
                yield case


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("paths", nargs="+", type=Path)
    parser.add_argument("--ohmic", help="the program; without it only ngspice is compared with the references")
    parser.add_argument("--filter", default="", help="a pattern for the cases, such as 'nmos noise'")
    parser.add_argument("--limit", type=float, default=1e-3, help="largest error between Ohmic and ngspice")
    parser.add_argument("--card", default="", help="more model parameters")
    parser.add_argument("--instance", default="", help="more instance parameters")
    parser.add_argument("--temp", default="", help="temperatures in Celsius instead of those of the tests")
    parser.add_argument("--gmin", default="1e-20", help="least conductance in siemens (%(default)s)")
    parser.add_argument("--jobs", type=int, default=4)
    args = parser.parse_args()
    ngspice = os.environ.get("NGSPICE") or shutil.which("ngspice")
    if not ngspice:
        print("ngspice was not found; set NGSPICE", file=sys.stderr)
        return 2
    programs = {"ngspice": ngspice} | ({"ohmic": str(Path(args.ohmic).resolve())} if args.ohmic else {})
    cases, failed, worst = list(find_cases(args)), 0, {}
    with tempfile.TemporaryDirectory() as folder, ThreadPoolExecutor(args.jobs) as pool:
        for case, results in zip(cases, pool.map(lambda case: run_case(case, programs, folder), cases)):
            good = True
            print(case.name)
            for what, errors in compare(results):
                if isinstance(errors, str):
                    good = False
                    print(f"  {what:19}  FAIL  {errors}")
                    continue
                for kind, (error, place) in errors.items():
                    fits = what != "ohmic / ngspice" or error <= args.limit
                    good &= fits
                    print(f"  {what:19}  {'ok  ' if fits else 'FAIL'}  {error:.1e}  at {place}")
                    worst[what, kind] = max(worst.get((what, kind), (0.0, "")), (error, case.name))
            failed += not good
    print(f"\n{len(cases)} cases, {failed} failed")
    for (what, kind), (error, name) in sorted(worst.items()):
        print(f"  {what:19}  {kind}  {error:.1e}  in {name}")
    return 1 if failed or not cases else 0


if __name__ == "__main__":
    sys.exit(main())
