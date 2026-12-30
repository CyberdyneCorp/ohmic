#!/usr/bin/env python3
"""Write examples/ibis/io_cell.ibs from the transistors of examples/ibis/io_cell.lib.

Ohmic simulates the cell as the maker of a chip measures it for an IBIS file: the currents of
the output in both states and switched off, its capacitance, and its edges at two loads, in
three corners. Name the program with OHMIC or build it in target/release first.
"""

import argparse
import csv
import os
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FOLDER = ROOT / "examples" / "ibis"
# Supply, temperature and corner of the transistors for typ, min and max.
CORNERS = [(3.3, 50, 0), (3.0, 100, 1), (3.6, 0, -1)]
LOAD = 50.0
# The input switches at once, at the start of the waveforms.
SWITCH = 1e-9
LENGTH = 5e-9
MOST_CURRENTS = 50
MOST_TIMES = 70


def simulate(program, corner, statements, library="io_cell.lib", cell="Xcell pad in en core vdd 0 io_cell"):
    supply, temperature, slow = corner
    deck = f"""measurement
.include {FOLDER / library}
.temp {temperature}
.options reltol=1e-5
Vdd vdd 0 {supply}
{cell}
{statements}
.end
"""
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder)
        (path / "deck.cir").write_text(deck)
        command = [program, "run", "-q", "-p", f"slow={slow}", "-o", "out.csv", "deck.cir"]
        done = subprocess.run(command, cwd=path, capture_output=True, text=True, stdin=subprocess.DEVNULL)
        if done.returncode:
            raise SystemExit(done.stdout + done.stderr)
        with open(path / "out.csv", newline="") as file:
            rows = list(csv.reader(line for line in file if not line.startswith("#")))
    return [[float(value) for value in row] for row in rows[1:]]


def currents(program, corner, enable, level):
    """The current into the pad over its voltage, from below ground to above the supply."""
    supply = corner[0]
    statements = f"""Ven en 0 {supply if enable else 0}
Vin in 0 {supply if level else 0}
Vpad pad 0 0
.dc Vpad {-supply} {2 * supply} {supply / 200}
.save i(Vpad)"""
    return [(row[0], -row[1]) for row in simulate(program, corner, statements)]


def capacitance(program, corner):
    """That of the output while it is off, at half the supply."""
    supply = corner[0]
    statements = f"""Ven en 0 0
Vin in 0 0
Vpad pad 0 {supply / 2} ac 1
.ac lin 1 10meg 10meg
.save i(Vpad)"""
    row = simulate(program, corner, statements)[0]
    return -row[2] / (2 * 3.141592653589793 * 10e6)


def edge(program, corner, rises, voltage):
    supply = corner[0]
    start, end = (0, supply) if rises else (supply, 0)
    statements = f"""Ven en 0 {supply}
Vin in 0 pwl(0 {start} {SWITCH - 5e-12} {start} {SWITCH + 5e-12} {end})
Rload pad fixture {LOAD}
Vload fixture 0 {voltage}
.tran 2p {SWITCH + LENGTH} 0 5p
.save v(pad)"""
    return [(row[0] - SWITCH, row[1]) for row in simulate(program, corner, statements)]


def at(points, x):
    low, high = 0, len(points) - 1
    if x <= points[0][0]:
        return points[0][1]
    if x >= points[high][0]:
        return points[high][1]
    while high - low > 1:
        middle = (low + high) // 2
        low, high = (middle, high) if points[middle][0] <= x else (low, middle)
    (a, b), (c, d) = points[low], points[high]
    return b + (d - b) * (x - a) / (c - a)


def choose(curves, places, most):
    """Takes the places that miss the curves least when lines join them."""
    chosen = [places[0], places[-1]]
    sizes = [max(y for _, y in curve) - min(y for _, y in curve) for curve in curves]
    while len(chosen) < most:
        worst, where = 0.0, None
        for left, right in zip(chosen, chosen[1:]):
            for x in places[places.index(left) + 1 : places.index(right)]:
                part = (x - left) / (right - left)
                miss = 0.0
                for curve, size in zip(curves, sizes):
                    line = at(curve, left) + part * (at(curve, right) - at(curve, left))
                    miss = max(miss, abs(at(curve, x) - line) / size)
                if miss > worst:
                    worst, where = miss, x
        if where is None:
            break
        chosen = sorted([*chosen, where])
    return chosen


def table(curves, places, most, unit):
    lines = []
    for x in choose(curves, places, most):
        values = "".join(f" {at(curve, x):.4g}" for curve in curves)
        lines.append(f"{x:.4f}{values}" if unit == "V" else f"{x * 1e9:.4f}n{values}")
    return "\n".join(lines)


def tables_of_currents(program):
    """Pullup, pulldown and the two clamps over the voltages that IBIS prescribes."""
    off = [currents(program, corner, False, False) for corner in CORNERS]
    low = [currents(program, corner, True, False) for corner in CORNERS]
    high = [currents(program, corner, True, True) for corner in CORNERS]
    supplies = [corner[0] for corner in CORNERS]
    # The range is that of the typical supply, from -3.3 V to 6.6 V.
    volts = [round(-3.3 + 0.05 * step, 4) for step in range(199)]

    def without_clamps(curves, clamps):
        return [[(v, i - at(clamp, v)) for v, i in curve] for curve, clamp in zip(curves, clamps)]

    def over_supply(curves):
        turned = zip(curves, supplies)
        return [sorted((supply - v, i) for v, i in curve) for curve, supply in turned]

    def split(low_side):
        """Below half the supply the current is that of one clamp, above it that of the other."""
        found = []
        for curve, supply in zip(off, supplies):
            middle = at(curve, supply / 2)
            is_own = (lambda v, s=supply: v < s / 2) if low_side else (lambda v, s=supply: v > s / 2)
            found.append([(v, i - middle if is_own(v) else 0.0) for v, i in curve])
        return found

    up = over_supply(without_clamps(high, off))
    down = without_clamps(low, off)
    ground, power = split(True), over_supply(split(False))
    # The clamps begin to conduct outside of the supplies.
    ground_volts = [v for v in volts if v <= 0.5]
    power_volts = [v for v in volts if v <= 0.5]
    return {
        "Pulldown": table(down, volts, MOST_CURRENTS, "V"),
        "Pullup": table(up, volts, MOST_CURRENTS, "V"),
        "GND Clamp": table(ground, ground_volts, MOST_CURRENTS, "V"),
        "POWER Clamp": table(power, power_volts, MOST_CURRENTS, "V"),
    }


def edges(program):
    found = {}
    for rises in (True, False):
        for to_supply in (False, True):
            curves = [edge(program, corner, rises, corner[0] if to_supply else 0) for corner in CORNERS]
            found[rises, to_supply] = curves
    return found


def ramp(curves):
    """The voltage and the time from 20 % to 80 % of each edge."""
    values = []
    for curve in curves:
        first, last = curve[0][1], curve[-1][1]

        def when(part):
            wanted = first + part * (last - first)
            return next(t for t, v in curve if (v - wanted) * (last - first) >= 0 and t > 0)

        values.append(f"{0.6 * abs(last - first):.4f}/{(when(0.8) - when(0.2)) * 1e9:.4f}n")
    return "  ".join(values)


def waveforms(found):
    times = [round(0.02e-9 * step, 14) for step in range(int(LENGTH / 0.02e-9) + 1)]
    parts = []
    for (rises, to_supply), curves in found.items():
        name = "Rising" if rises else "Falling"
        fixture = [f"V_fixture = {CORNERS[0][0] if to_supply else 0}"]
        if to_supply:
            fixture += [f"V_fixture_min = {CORNERS[1][0]}", f"V_fixture_max = {CORNERS[2][0]}"]
        lines = "\n".join(fixture)
        body = table(curves, times, MOST_TIMES, "s")
        parts.append(f"[{name} Waveform]\nR_fixture = {LOAD:g}\n{lines}\n{body}")
    return "\n|\n".join(parts)


def model(name, kind, tables, found, farads, extra=""):
    values = "  ".join(f"{value * 1e12:.4f}pF" for value in farads)
    supplies = "  ".join(f"{corner[0]}V" for corner in CORNERS)
    temperatures = "  ".join(str(corner[1]) for corner in CORNERS)
    text = f"""[Model]          {name}
Model_type       {kind}
{extra}C_comp           {values}
[Voltage Range]  {supplies}
[Temperature Range] {temperatures}
"""
    text += "".join(f"[{key}]\n{rows}\n" for key, rows in tables.items())
    if found:
        text += f"[Ramp]\ndV/dt_r  {ramp(found[True, False])}\ndV/dt_f  {ramp(found[False, True])}\nR_load = {LOAD:g}\n"
        text += waveforms(found) + "\n"
    return text


def write(program):
    tables = tables_of_currents(program)
    farads = [capacitance(program, corner) for corner in CORNERS]
    found = edges(program)
    clamps = {key: tables[key] for key in ("GND Clamp", "POWER Clamp")}
    drain = {key: tables[key] for key in ("Pulldown", "GND Clamp", "POWER Clamp")}
    level = "Vinl = 0.8V\nVinh = 2.0V\n"
    parts = [
        model("IO", "I/O", tables, found, farads, level + "Polarity Non-Inverting\nEnable Active-High\n"),
        model("OUT", "Output", tables, found, farads, "Polarity Non-Inverting\n"),
        model("IN", "Input", clamps, None, farads, level),
    ]
    drain_edges = {
        (True, True): [edge_of_drain(program, corner, True) for corner in CORNERS],
        (False, True): [edge_of_drain(program, corner, False) for corner in CORNERS],
    }
    parts.append(open_drain(drain, drain_edges, farads))
    header = f"""[IBIS Ver]       4.2
[File Name]      io_cell.ibs
[File Rev]       1.0
[Source]         Simulated with Ohmic from the transistors in io_cell.lib by tools/make_ibis.py
[Notes]          A made-up chip for the examples of Ohmic. No product behaves like this.
                 typ is 3.3 V and 50 degrees, min 3.0 V, 100 degrees and slow transistors,
                 max 3.6 V, 0 degrees and fast transistors.
[Component]      Demo
[Manufacturer]   Ohmic
[Package]
R_pkg            100m        80m         120m
L_pkg            3nH         2.5nH       3.5nH
C_pkg            0.6pF       0.5pF       0.7pF
[Pin]  signal_name  model_name
1      DATA         DATA
2      CLK          OUT
3      RX           IN
4      IRQ          DRAIN
5      VDD          POWER
6      VSS          GND
7      CK+          OUT
8      CK-          OUT
9      RCK+         IN
10     RCK-         IN
[Diff Pin] inv_pin  vdiff   tdelay_typ  tdelay_min  tdelay_max
7      8            NA      20ps        0ps         40ps
9      10           200mV   NA          NA          NA
[Model Selector] DATA
IO     Both directions
OUT    Always on
"""
    text = header + "|\n" + "|\n".join(parts) + "[End]\n"
    (FOLDER / "io_cell.ibs").write_text(text)


def edge_of_drain(program, corner, rises):
    """Without its p transistor the cell releases a load at the supply by switching off."""
    supply = corner[0]
    start, end = (supply, 0) if rises else (0, supply)
    statements = f"""Ven en 0 pwl(0 {start} {SWITCH - 5e-12} {start} {SWITCH + 5e-12} {end})
Vin in 0 0
Rload pad fixture {LOAD}
Vload fixture 0 {supply}
.tran 2p {SWITCH + LENGTH} 0 5p
.save v(pad)"""
    return [(row[0] - SWITCH, row[1]) for row in simulate(program, corner, statements)]


def open_drain(tables, found, farads):
    text = model("DRAIN", "Open_drain", tables, None, farads)
    ramps = f"[Ramp]\ndV/dt_r  {ramp(found[True, True])}\ndV/dt_f  {ramp(found[False, True])}\nR_load = {LOAD:g}\n"
    return text + ramps + waveforms(found) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.parse_args()
    write(os.environ.get("OHMIC", str(ROOT / "target" / "release" / "ohmic")))


if __name__ == "__main__":
    main()
