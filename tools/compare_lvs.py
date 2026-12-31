#!/usr/bin/env python3
"""Compare the verdicts of `ohmic lvs` with those of Netgen on random circuits.

Each case is a schematic of small cells and a layout of the same circuit: flat, with other names, in
another order, with transistors in fingers and resistors in strips. Two of three layouts get a mistake: a
wire at another place, a short, an open, a missing device, another size or model, or exchanged pins.

    tools/compare_lvs.py --ohmic target/release/ohmic --netgen netgen-lvs
    tools/compare_lvs.py --ohmic target/release/ohmic --docker IMAGE    # with netgen-lvs in it

Prints how often the programs agree, and every case in which they do not. The exit code is 1 if Ohmic is wrong: if
it accepts what Netgen refuses, or refuses a layout without a mistake. Netgen 1.5.327 accepts a few layouts with one,
such as a finger with an end at nothing, and older versions add up the widths of fingers wrongly.
"""

import argparse
import collections
import concurrent.futures
import copy
import json
import os
import pathlib
import random
import shutil
import subprocess
import sys
import tempfile

NMOS, PMOS, POLY = "nch", "pch", "rpoly"

# Per cell: ports, and devices as (kind, model, nets, sizes). Capital letters are nets inside.
CELLS = {
    "inv": ("a y", [("m", NMOS, "y a vss vss", (1, 0.15)), ("m", PMOS, "y a vdd vdd", (2, 0.15))]),
    "nand2": ("a b y", [
        ("m", NMOS, "y a M vss", (2, 0.15)), ("m", NMOS, "M b vss vss", (2, 0.15)),
        ("m", PMOS, "y a vdd vdd", (2, 0.15)), ("m", PMOS, "y b vdd vdd", (2, 0.15))]),
    "nor2": ("a b y", [
        ("m", NMOS, "y a vss vss", (1, 0.15)), ("m", NMOS, "y b vss vss", (1, 0.15)),
        ("m", PMOS, "y a M vdd", (4, 0.15)), ("m", PMOS, "M b vdd vdd", (4, 0.15))]),
    "pass": ("a b y", [("m", NMOS, "a b y vss", (1, 0.18))]),
    "load": ("a y", [("r", POLY, "a y", (2000,)), ("c", "c", "y vss", (1e-13,))]),
}

# Netgen adds up the widths of fingers only where the setup says so, as those of the open PDKs do.
SETUP = """permute default
property default
foreach model {nch pch} {
    foreach circuit {-circuit1 -circuit2} {
        permute "$circuit $model" 1 3
        property "$circuit $model" parallel enable
        property "$circuit $model" parallel {l critical}
        property "$circuit $model" parallel {w add}
        property "$circuit $model" tolerance {l 0.01} {w 0.01}
    }
}
foreach circuit {-circuit1 -circuit2} {
    property "$circuit r" series enable
    property "$circuit r" series {value add}
    property "$circuit r" tolerance {value 0.01}
}
"""


def schematic(rng, gates):
    """A list of gates (cell, nets) over random nets, and the ports of the circuit."""
    nets = [f"in{i}" for i in range(rng.randint(2, 4))]
    ports = list(nets)
    found = []
    for index in range(gates):
        cell = rng.choice(list(CELLS))
        pins = CELLS[cell][0].split()
        out = f"n{index}"
        found.append((cell, [rng.choice(nets[-6:]) for _ in pins[:-1]] + [out]))
        nets.append(out)
    return found, ports + [nets[-1]]


def write_schematic(gates, ports):
    lines = ["* schematic"]
    for cell in sorted({cell for cell, _ in gates}):
        pins, devices = CELLS[cell]
        lines.append(f".subckt {cell} {pins} vdd vss")
        lines += [write_device(index, *device) for index, device in enumerate(devices)]
        lines.append(".ends")
    lines.append(f".subckt top {' '.join(ports)} vdd vss")
    lines += [f"X{index} {' '.join(nets)} vdd vss {cell}" for index, (cell, nets) in enumerate(gates)]
    return "\n".join([*lines, ".ends", ".end", ""])


def write_device(index, kind, model, nets, sizes):
    if kind == "m":
        return f"M{index} {nets} {model} w={sizes[0]:.6g}u l={sizes[1]:.6g}u"
    if kind == "r":
        return f"R{index} {nets} {sizes[0]:.6g}"
    return f"C{index} {nets} {sizes[0]:.6g}"


def flatten(gates):
    devices = []
    for index, (cell, nets) in enumerate(gates):
        pins, inside = CELLS[cell]
        place = dict(zip(pins.split(), nets)) | {"vdd": "vdd", "vss": "vss"}
        for kind, model, own, sizes in inside:
            devices.append([kind, model, [place.get(net, f"x{index}_{net}") for net in own.split()], list(sizes)])
    return devices


def draw(rng, devices):
    """Divides devices as a layout does, and exchanges pins."""
    found, strips = [], 0
    for kind, model, nets, sizes in devices:
        parts = rng.choice([1, 1, 2, 3])
        if kind == "m":
            shares = [sizes[0] / parts] * parts
            found += [[kind, model, list(nets), [share, sizes[1]]] for share in shares]
        elif kind == "r":
            chain = [nets[0]] + [f"strip{strips + at}" for at in range(parts - 1)] + [nets[1]]
            strips += parts
            found += [[kind, model, [a, b], [sizes[0] / parts]] for a, b in zip(chain, chain[1:])]
        else:
            found.append([kind, model, list(nets), list(sizes)])
    for device in found:
        first, last = (0, 2) if device[0] == "m" else (0, 1)
        if device[0] != "c" and rng.random() < 0.5:
            device[2][first], device[2][last] = device[2][last], device[2][first]
    rng.shuffle(found)
    return found


def spoil(rng, devices, ports):
    """Puts one mistake in. Returns its name."""
    nets = sorted({net for device in devices for net in device[2]})
    kind = rng.choice(["wire", "short", "open", "missing", "size", "model", "ports", "extra"])
    device = rng.choice(devices)
    if kind == "wire":
        pin = rng.randrange(len(device[2]))
        device[2][pin] = rng.choice([net for net in nets if net != device[2][pin]])
    elif kind == "short":
        kept, lost = rng.sample([net for net in nets if net not in ports], 2) if len(nets) > len(ports) + 4 else nets[:2]
        for other in devices:
            other[2] = [kept if net == lost else net for net in other[2]]
    elif kind == "open":
        pins = [(other, at) for other in devices for at in range(len(other[2]))]
        net = rng.choice(nets)
        pins = [(other, at) for other, at in pins if other[2][at] == net]
        for other, at in rng.sample(pins, max(1, len(pins) // 2)):
            other[2][at] = "loose"
    elif kind == "missing":
        devices.remove(device)
    elif kind == "extra":
        devices.append(copy.deepcopy(device))
    elif kind == "size":
        device[3][0] *= rng.choice([0.8, 1.1, 1.5])
    elif kind == "model":
        fets = [other for other in devices if other[0] == "m"]
        if fets:
            device = rng.choice(fets)
            device[1] = PMOS if device[1] == NMOS else NMOS
    else:
        ports[0], ports[1] = ports[1], ports[0]
    return kind


def write_layout(rng, devices, names, order):
    """`names` are the pins, and `order` the nets at them."""
    nets = sorted({net for device in devices for net in device[2]} | set(order))
    place = {net: f"a_{rng.randrange(10**6)}_{at}#" for at, net in enumerate(nets)}
    place |= dict(zip(order, names))
    lines = ["* layout", f".subckt top {' '.join(names)}"]
    lines += [
        write_device(at, kind, model, " ".join(place[net] for net in own), sizes)
        for at, (kind, model, own, sizes) in enumerate(devices)
    ]
    return "\n".join([*lines, ".ends", ".end", ""])


def make(folder, seed, gates):
    rng = random.Random(seed)
    circuit, ports = schematic(rng, rng.randint(2, gates))
    names = [*ports, "vdd", "vss"]
    devices = draw(rng, flatten(circuit))
    order = list(names)
    mistake = spoil(rng, devices, order) if seed % 3 else "none"
    folder.mkdir()
    (folder / "schematic.spice").write_text(write_schematic(circuit, ports))
    (folder / "layout.spice").write_text(write_layout(rng, devices, names, order))
    (folder / "setup.tcl").write_text(SETUP)
    return mistake


NETGEN = """cd "$1" && timeout 20 "$2" -batch lvs "layout.spice top" "schematic.spice top" setup.tcl comp.out \
>netgen.log 2>&1 || echo "exit $?" >>netgen.log"""


def run_netgen(work, options):
    jobs = str(options.jobs)
    each = ["xargs", "-0", "-n1", "-P", jobs, "-I{}", "sh", "-c", NETGEN, "sh", "{}"]
    if options.docker:
        user = f"{os.getuid()}:{os.getgid()}"
        mount = ["--network=none", "--user", user, "-e", "HOME=/tmp", "-v", f"{work}:/work", "-w", "/work"]
        prefix = ["docker", "run", "--rm", "-i", *mount, options.docker]
        root = pathlib.PurePosixPath("/work")
    else:
        prefix, root = [], work
    names = "\0".join(str(root / folder.name) for folder in sorted(work.iterdir()))
    subprocess.run([*prefix, *each, options.netgen], input=names.encode(), check=True)


def netgen_verdict(folder):
    """The verdict, or None if Netgen has not come to one."""
    try:
        text = (folder / "comp.out").read_text(errors="replace")
    except FileNotFoundError:
        return None
    # The last cell is the one that counts. Its result stands behind the comparison of its pins.
    result = text.rsplit("Subcircuit summary:", 1)[-1]
    # Netgen can end with "match uniquely" although it has marked pins as exchanged above.
    signs = ("do not match", "failed pin matching", "property errors", "**mismatch**")
    if any(sign in result.lower() for sign in signs):
        return "mismatch"
    return "match" if "Circuits match uniquely." in result else None


def ohmic_verdict(ohmic, folder):
    command = [ohmic, "lvs", folder / "layout.spice", folder / "schematic.spice", "--cell", "top", "--json"]
    ran = subprocess.run(command, capture_output=True, text=True, timeout=60)
    (folder / "ohmic.json").write_text(ran.stdout + ran.stderr)
    return json.loads(ran.stdout)["status"] if ran.returncode in (0, 3) else None


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--ohmic", default="target/release/ohmic", type=pathlib.Path)
    parser.add_argument("--netgen", default="netgen-lvs", help="the program, also inside of the image")
    parser.add_argument("--docker", metavar="IMAGE", help="run Netgen in this image")
    parser.add_argument("--cases", default=300, type=int)
    parser.add_argument("--gates", default=12, type=int, help="most cells of a schematic")
    parser.add_argument("--seed", default=0, type=int, help="number of the first case")
    parser.add_argument("--jobs", default=max(1, (os.cpu_count() or 2) // 2), type=int)
    parser.add_argument("--keep", type=pathlib.Path, metavar="DIR", help="put the cases into this new folder")
    options = parser.parse_args()
    if not options.docker and not shutil.which(options.netgen):
        print(f"SKIP: there is no `{options.netgen}`; name it with --netgen, or an image with --docker")
        return 2
    with tempfile.TemporaryDirectory() as temporary:
        work = (options.keep or pathlib.Path(temporary) / "cases").resolve()
        work.mkdir(parents=True)
        seeds = range(options.seed, options.seed + options.cases)
        mistakes = {f"case{seed:06}": make(work / f"case{seed:06}", seed, options.gates) for seed in seeds}
        run_netgen(work, options)
        with concurrent.futures.ThreadPoolExecutor(options.jobs) as pool:
            ohmic = options.ohmic.resolve()
            own = dict(zip(mistakes, pool.map(lambda name: ohmic_verdict(ohmic, work / name), mistakes)))
        table, unlike, wrong = collections.Counter(), 0, 0
        for name, mistake in mistakes.items():
            other = netgen_verdict(work / name)
            table[mistake, own[name], other] += 1
            if own[name] != other or other is None:
                unlike += 1
                wrong += None in (own[name], other) or own[name] == "match" or mistake == "none"
                print(f"{name} ({mistake}): ohmic {own[name]}, netgen {other}")
    print(f"{'mistake':<10} {'ohmic':<10} {'netgen':<10} cases")
    for (mistake, first, second), count in sorted(table.items(), key=str):
        print(f"{mistake:<10} {first!s:<10} {second!s:<10} {count}")
    print(f"{options.cases - unlike} of {options.cases} verdicts agree, and Ohmic is wrong or without a verdict in {wrong}")
    return int(wrong > 0)


if __name__ == "__main__":
    sys.exit(main())
