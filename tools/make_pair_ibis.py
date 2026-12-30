#!/usr/bin/env python3
"""Write examples/ibis/lvds_cell.ibs from the transistors of examples/ibis/lvds_cell.lib.

The output steers one current from one pin to the other. Its tables are measured at one pin while
the other one has its usual load, 50 ohms to 1.2 V, as each half of a line with 100 ohms at its end
is. So they hold for this load, see docs/guide/ibis.md. Name the program with OHMIC or build it in
target/release first.
"""

import argparse
import os

from make_ibis import CORNERS, FOLDER, LENGTH, MOST_TIMES, ramp, simulate, table

ROOT = FOLDER.parent.parent
LOAD = 50.0
MIDDLE = 1.2
MOST_CURRENTS = 80
# The loop that holds the middle has settled before the input switches.
SWITCH = 20e-9
OUTPUT = "Xcell p n in vdd 0 lvds_cell"
INPUT = "Xcell p n vdd 0 lvds_input"


def measure(program, corner, statements, cell=OUTPUT):
    return simulate(program, corner, statements, "lvds_cell.lib", cell)


def currents(program, corner, cell, level):
    """The current into the first pin over its voltage."""
    supply = corner[0]
    statements = f"""Vin in 0 {supply if level else 0}
Rin in 0 1k
Vp p 0 0
Rn n middle {LOAD}
Vn middle 0 {MIDDLE}
.dc Vp {-supply} {2 * supply} {supply / 200}
.save i(Vp)"""
    return [(row[0], -row[1]) for row in measure(program, corner, statements, cell)]


def capacitance(program, corner, cell):
    statements = f"""Vin in 0 {corner[0]}
Rin in 0 1k
Vp p 0 {MIDDLE} ac 1
Vn n 0 {MIDDLE}
.ac lin 1 100meg 100meg
.save i(Vp)"""
    row = measure(program, corner, statements, cell)[0]
    return -row[2] / (2 * 3.141592653589793 * 100e6)


def edge(program, corner, rises):
    supply = corner[0]
    start, end = (0, supply) if rises else (supply, 0)
    statements = f"""Vin in 0 pwl(0 {start} {SWITCH - 5e-12} {start} {SWITCH + 5e-12} {end})
Rp p middle {LOAD}
Rn n middle {LOAD}
Vn middle 0 {MIDDLE}
.tran 2p {SWITCH + LENGTH} {SWITCH} 5p
.save v(p)"""
    return [(row[0] - SWITCH, row[1]) for row in measure(program, corner, statements)]


def over_supply(curves):
    return [sorted((corner[0] - v, i) for v, i in curve) for curve, corner in zip(curves, CORNERS)]


def head(name, kind, farads, extra=""):
    values = "  ".join(f"{value * 1e12:.4f}pF" for value in farads)
    supplies = "  ".join(f"{corner[0]}V" for corner in CORNERS)
    temperatures = "  ".join(str(corner[1]) for corner in CORNERS)
    return f"""[Model]          {name}
Model_type       {kind}
{extra}C_comp           {values}
[Voltage Range]  {supplies}
[Temperature Range] {temperatures}
"""


def output(program):
    volts = [round(-3.3 + 0.05 * step, 4) for step in range(199)]
    low, high = ([currents(program, corner, OUTPUT, level) for corner in CORNERS] for level in (False, True))
    edges = {rises: [edge(program, corner, rises) for corner in CORNERS] for rises in (True, False)}
    text = head("LVDS_OUT", "Output", [capacitance(program, corner, OUTPUT) for corner in CORNERS])
    text += f"[Pulldown]\n{table(low, volts, MOST_CURRENTS, 'V')}\n"
    text += f"[Pullup]\n{table(over_supply(high), volts, MOST_CURRENTS, 'V')}\n"
    text += f"[Ramp]\ndV/dt_r  {ramp(edges[True])}\ndV/dt_f  {ramp(edges[False])}\nR_load = {LOAD:g}\n"
    times = [round(0.02e-9 * step, 14) for step in range(int(LENGTH / 0.02e-9) + 1)]
    for rises, curves in edges.items():
        rows = table(curves, times, MOST_TIMES, "s")
        name = "Rising" if rises else "Falling"
        text += f"[{name} Waveform]\nR_fixture = {LOAD:g}\nV_fixture = {MIDDLE}\n{rows}\n"
    return text


def receiver(program):
    curves = [currents(program, corner, INPUT, False) for corner in CORNERS]
    volts = [round(-3.3 + 0.05 * step, 4) for step in range(77)]
    ground = [[(v, i if v < MIDDLE else 0.0) for v, i in curve] for curve in curves]
    power = over_supply([[(v, i if v > MIDDLE else 0.0) for v, i in curve] for curve in curves])
    farads = [capacitance(program, corner, INPUT) for corner in CORNERS]
    text = head("LVDS_IN", "Input", farads, "Vinl = 1.0V\nVinh = 1.4V\n")
    return text + "".join(
        f"[{name}]\n{table(rows, volts, 30, 'V')}\n" for name, rows in (("GND Clamp", ground), ("POWER Clamp", power))
    )


HEADER = """[IBIS Ver]       4.2
[File Name]      lvds_cell.ibs
[File Rev]       1.0
[Source]         Simulated with Ohmic from the transistors in lvds_cell.lib by tools/make_pair_ibis.py
[Notes]          A made-up chip for the examples of Ohmic. No product behaves like this.
                 typ is 3.3 V and 50 degrees, min 3.0 V, 100 degrees and slow transistors,
                 max 3.6 V, 0 degrees and fast transistors.
[Component]      Link
[Manufacturer]   Ohmic
[Package]
R_pkg            50m         40m         60m
L_pkg            1nH         0.8nH       1.2nH
C_pkg            0.3pF       0.25pF      0.35pF
[Pin]  signal_name  model_name
1      TX+          LVDS_OUT
2      TX-          LVDS_OUT
3      RX+          LVDS_IN
4      RX-          LVDS_IN
5      RT+          LVDS_IN
6      RT-          LVDS_IN
7      VDD          POWER
8      VSS          GND
[Diff Pin] inv_pin  vdiff   tdelay_typ  tdelay_min  tdelay_max
1      2            NA      0ns         NA          NA
3      4            100mV   NA          NA          NA
5      6            100mV   NA          NA          NA
|  The pins 5 and 6 have their termination in the chip.
[Series Pin Mapping] pin_2 model_name
5      6            R100
|
[Model]          R100
Model_type       Series
[Voltage Range]  3.3V  3.0V  3.6V
[R Series]       100ohm  90ohm  110ohm
|
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.parse_args()
    program = os.environ.get("OHMIC", str(ROOT / "target" / "release" / "ohmic"))
    text = f"{HEADER}{output(program)}|\n{receiver(program)}[End]\n"
    (FOLDER / "lvds_cell.ibs").write_text(text)


if __name__ == "__main__":
    main()
