#!/usr/bin/env python3
"""Time and memory of `ohmic lvs` for a block that is called many times, and for one large flat circuit.

The block is made of random inverters and NAND gates. The layout has its devices and calls in another order and
other names of internal nets. Each circuit is compared as it is and with `--flat`, and once more with one wrong gate.

    tools/bench_lvs.py --ohmic target/release/ohmic                          # 1000 calls of 1000 transistors
    tools/bench_lvs.py --ohmic target/release/ohmic --other old/ohmic        # also the times of another version
    tools/bench_lvs.py --ohmic target/release/ohmic --core 4 --runs 9        # on one core of the processor

The exit code is 1 if a verdict is wrong.
"""

import argparse
import os
import pathlib
import random
import statistics
import subprocess
import sys
import tempfile
import time

INPUTS = ["a", "b", "c", "d"]
SUPPLIES = ["vdd", "vss"]


def gates(rng, count):
    """At least `count` transistors as (drain, gate, source, bulk, model, width), and the last output."""
    nets, devices = list(INPUTS), []
    while len(devices) < count:
        out, middle, width = f"n{len(nets)}", f"m{len(nets)}", rng.choice([1, 2, 3])
        one, two = rng.choice(nets[-40:]), rng.choice(nets[-40:])
        if rng.random() < 0.5:
            devices.append((out, one, "vss", "vss", "nch", width))
            devices.append((out, one, "vdd", "vdd", "pch", 2 * width))
        else:
            devices.append((out, one, middle, "vss", "nch", width))
            devices.append((middle, two, "vss", "vss", "nch", width))
            devices += [(out, gate, "vdd", "vdd", "pch", width) for gate in (one, two)]
        nets.append(out)
    return devices, nets[-1]


def draw(rng, devices, out):
    """The same devices in another order, with other names of the nets inside."""
    inner = sorted({net for device in devices for net in device[:4]} - {*INPUTS, *SUPPLIES, out})
    places = rng.sample(range(len(inner)), len(inner))
    names = {net: f"a_{place}#" for net, place in zip(inner, places)}
    return [(*(names.get(net, net) for net in nets), model, width)
            for *nets, model, width in rng.sample(devices, len(devices))]


def write_cell(name, devices, out):
    lines = [f".subckt {name} {' '.join(INPUTS)} y vdd vss"]
    for at, (*nets, model, width) in enumerate(devices):
        nets = " ".join("y" if net == out else net for net in nets)
        lines.append(f"M{at} {nets} {model} w={width}u l=0.15u")
    return [*lines, ".ends"]


def write_calls(calls):
    """Calls of the block, each at some outputs of those before it."""
    lines = [f".subckt top {' '.join(INPUTS)} y vdd vss"]
    lines += [f"X{at} {' '.join(nets)} vdd vss block" for at, nets in enumerate(calls)]
    return [*lines, ".ends"]


def spoil(devices):
    """Puts a gate at another net."""
    drain, gate, *others = devices[len(devices) // 2]
    wrong = (drain, "a" if gate != "a" else "b", *others)
    return [*devices[: len(devices) // 2], wrong, *devices[len(devices) // 2 + 1 :]]


def circuits(folder, size, calls):
    """Writes the schematic, the layout and a wrong layout. `calls` of 0 makes the circuit flat."""
    rng = random.Random(size + calls)
    devices, out = gates(rng, size)
    drawn = draw(rng, devices, out)
    nets, order = list(INPUTS), []
    for at in range(calls):
        nets.append("y" if at + 1 == calls else f"t{at}")
        order.append([rng.choice(nets[-9:-1]) for _ in INPUTS] + [nets[-1]])
    shuffled = rng.sample(order, len(order))
    for name, own, used in (("schematic", devices, order), ("layout", drawn, shuffled), ("wrong", spoil(drawn), shuffled)):
        cells = [*write_cell("block", own, out), *write_calls(used)] if calls else write_cell("top", own, out)
        (folder / f"{name}.spice").write_text("\n".join([f"* {name}", *cells, ""]))


def run(command):
    """The seconds, megabytes and last line of a command."""
    start = time.monotonic()
    process = subprocess.Popen(command, stdout=subprocess.PIPE, text=True)
    lines = process.stdout.read().split("\n")
    usage = os.wait4(process.pid, 0)[2]
    return time.monotonic() - start, usage.ru_maxrss / 1024, [line for line in lines if line][-1]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--ohmic", default="target/release/ohmic", type=pathlib.Path)
    parser.add_argument("--other", type=pathlib.Path, help="another version, which needs no `--flat`")
    parser.add_argument("--block", default=1000, type=int, help="transistors of the block")
    parser.add_argument("--calls", default=1000, type=int, help="calls of the block")
    parser.add_argument("--large", default=50000, type=int, help="transistors of the flat circuit")
    parser.add_argument("--runs", default=3, type=int)
    parser.add_argument("--core", help="run on this core with taskset")
    parser.add_argument("--keep", type=pathlib.Path, metavar="DIR", help="put the netlists into this new folder")
    options = parser.parse_args()
    pin = ["taskset", "-c", options.core] if options.core else []
    programs = [("as it is", [options.ohmic, "lvs"]), ("--flat", [options.ohmic, "lvs", "--flat"])]
    if options.other:
        programs.append(("other", [options.other, "lvs"]))
    is_right = True
    with tempfile.TemporaryDirectory() as temporary:
        for title, size, calls in (("calls", options.block, options.calls), ("flat", options.large, 0)):
            folder = (options.keep or pathlib.Path(temporary)) / title
            folder.mkdir(parents=True)
            circuits(folder, size, calls)
            for layout, verdict in (("layout", "MATCH"), ("wrong", "MISMATCH")):
                files = [folder / f"{layout}.spice", folder / "schematic.spice", "--cell", "top"]
                found = {name: [] for name, _ in programs}
                for _ in range(options.runs):
                    for name, command in programs:
                        found[name].append(run([*pin, *command, *files]))
                for name, runs in found.items():
                    times, memory, lines = zip(*runs)
                    is_right &= all(line.split(":")[0] == verdict for line in lines)
                    print(f"{title:6} {layout:7} {name:9} {min(times):8.3f} s at best, {statistics.median(times):8.3f} s "
                          f"in the middle, {max(memory):6.0f} MB  {lines[0]}", flush=True)
    return 0 if is_right else 1


if __name__ == "__main__":
    sys.exit(main())
