#!/usr/bin/env python3
"""Take designs through OpenROAD and compare their layouts, timing and power with Ohmic.

The designs are in `openroad_designs.py`: a counter of 75 cells, and others of up to some thousand.

The tools and the cells of the platforms come from the official Docker image of
OpenROAD-flow-scripts. Containers have no network, and files go in and out as a
stream. The models of the transistors are not in the image: name the folders of an
installed PDK with --models and --cells. ngspice is a development tool only: name it
with NGSPICE or have it on PATH.

    layout    synthesis, placement, clock tree, routing, and extraction with OpenRCX
    nets      `.parasitics` with the file of OpenRCX: messages, and the capacitance and
              resistances of each net
    characterize  a Liberty file from `ohmic characterize` for the cells of the design and others
    registers the design with transistors and wires: the flip-flops and outputs after each clock
              period against the Verilog source in Icarus Verilog, and the edges against ngspice
    trace     the paths that end last in that simulation, against the same paths in OpenSTA
    delays    all paths of the counter that switch alone, against the paths of OpenSTA with the
              shipped library and with that of Ohmic, with and without wires
    corners   slow, typical and fast transistors with their temperature and supply, and other wires
    options   corners of the file, coupling, `rcfreq` and `rcerror`
    power     the same for the power, with the edges of the simulation as activity
    library   the whole flow once more with the library of Ohmic

Each step needs the ones before it. Everything is kept in the folder --work.
"""

import argparse
import bisect
import io
import json
import os
import re
import resource
import shutil
import statistics
import subprocess
import sys
import tarfile
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field, replace
from pathlib import Path
from time import monotonic

from compare_ngspice import read_plots
from openroad_designs import BENCHES, FIRST, SUPPLIES, expected, port_kind, register, samples, waves_of_inputs

IMAGE = "openroad/orfs:26Q4-928-ge6d1da77a"
FLOW = "/OpenROAD-flow-scripts/flow"
SCRIPTS = Path(__file__).parent / "openroad"
EDGE, LOAD = 0.05e-9, 10e-15  # as in constraint.sdc
# macOS refuses a bound for the address space, and its `time` has no format.
LINUX = sys.platform == "linux"
MEMORY = 20 << 30  # for each simulation


@dataclass(frozen=True)
class Corner:
    section: str  # of the library with the models
    celsius: float
    supply: float
    stretch: float = 1.0  # of the clock period
    wires: str = "typ"  # which of three values: the image has one, and the others are made from it


@dataclass(frozen=True)
class Platform:
    name: str
    library: str  # the Liberty file, below the folder of the platform
    corners: dict
    pins: dict  # what the supply pins of the cells are connected with
    energy: str
    models: str  # statements for the netlist, with {models} and {section}
    ngspice: tuple  # what to replace in them for ngspice, and by what
    spare: tuple  # cells that the flow wants beside those of the design
    fast: float  # a clock period in ns that needs larger cells
    utilization: int  # percent; the power grid needs a minimum size


PLATFORMS = {
    "sky130hd": Platform(
        "sky130hd",
        "lib/sky130_fd_sc_hd__tt_025C_1v80.lib",
        {
            "slow": Corner("ss", 100, 1.6, 2.5, "max"),
            "typical": Corner("tt", 25, 1.8),
            "fast": Corner("ff", -40, 1.95, 1, "min"),
        },
        {"VPWR": "VDD", "VPB": "VDD", "VGND": "VSS", "VNB": "VSS"},
        "both",
        '.lib "{models}/sky130.lib.spice" {section}',
        ("", ""),
        tuple(
            f"sky130_fd_sc_hd__{name}"
            for name in "conb_1 buf_1 buf_2 buf_4 buf_8 clkbuf_1 clkbuf_2 clkbuf_4 clkbuf_8 inv_1 inv_2 "
            "nand2_1 nor2_1 and2_1 or2_1 xor2_1 xnor2_1 mux2_1 o21ai_1 a21oi_1 dfrtp_1 dfrtp_2".split()
        ),
        1.2,
        30,
    ),
    "ihp-sg13g2": Platform(
        "ihp-sg13g2",
        "lib/sg13g2_stdcell_typ_1p20V_25C.lib",
        {
            "slow": Corner("mos_ss", 125, 1.08, 2.5, "max"),
            "typical": Corner("mos_tt", 25, 1.2),
            "fast": Corner("mos_ff", -40, 1.32, 1, "min"),
        },
        {"VDD": "VDD", "VSS": "VSS"},
        "rise",
        '.hdl "{models}/../../verilog-a/psp103/psp103.va"\n.lib "{models}/cornerMOSlv.lib" {section}',
        (r'\.hdl "(.*)/models/.*', r".control\npre_osdi \1/osdi/psp103.osdi\n.endc"),
        tuple(
            f"sg13g2_{name}"
            for name in "tiehi tielo buf_1 buf_2 buf_4 buf_8 inv_1 inv_2 nand2_1 nor2_1 and2_1 or2_1 "
            "xor2_1 xnor2_1 mux2_1 o21ai_1 a21oi_1 dfrbpq_1 dfrbpq_2".split()
        ),
        0.8,
        10,
    ),
}


# --- Containers -------------------------------------------------------------


def in_container(files, script, out, log, minutes=20):
    """Runs a script with the files in /work and unpacks what it leaves in /work/out."""
    stream = io.BytesIO()
    with tarfile.open(fileobj=stream, mode="w") as tar:
        for name, path in files.items():
            tar.add(path, name)
    command = [
        *("docker", "run", "--rm", "-i", "--name", f"ohmic-openroad-{os.getpid()}"),
        *("--network", "none", "--cpus", "4", "--memory", "16g", IMAGE, "bash", "-c"),
        f"mkdir -p /work/out && tar -x -C /work && . {FLOW}/../env.sh > /dev/null && {{\n{script}\n}} "
        "< /dev/null >&2; status=$?; tar -c -C /work/out . && exit $status",
    ]
    with open(log, "wb") as text:
        done = subprocess.run(
            command, input=stream.getvalue(), stdout=subprocess.PIPE, stderr=text, timeout=60 * minutes
        )
    out.mkdir(parents=True, exist_ok=True)
    if done.stdout:
        with tarfile.open(fileobj=io.BytesIO(done.stdout)) as tar:
            tar.extractall(out, filter="data")
    if done.returncode:
        sys.exit(f"the container failed, see {log}")
    return log.read_text(errors="replace")


def messages(text):
    """Warnings and errors of the tools, each kind once with its count."""
    counts = {}
    for line in text.splitlines():
        if re.match(r"\s*(\[(WARNING|ERROR)|Warning:|ERROR:)", line):
            counts[line.strip()] = counts.get(line.strip(), 0) + 1
    return counts


def openroad(script, variables):
    settings = " ".join(f"{name}='{value}'" for name, value in variables.items())
    return f"{settings} openroad -exit /work/{script}"


def flow(args, out, library=None, period=None):
    """From the source to the finished layout, perhaps with another library and clock."""
    platform, bench = args.platform, args.bench
    out.mkdir(parents=True, exist_ok=True)
    folder = f"{FLOW}/designs/src" if bench.in_image else "/work"
    sources = " ".join(f"{folder}/{name}" for name in bench.sources)
    text = (
        f"export DESIGN_NAME = {bench.name}\nexport PLATFORM = {platform.name}\n"
        f"export VERILOG_FILES = {sources}\nexport SDC_FILE = /work/constraint.sdc\n"
        f"export CORE_UTILIZATION = {bench.utilization or platform.utilization}\n"
    )
    files = {} if bench.in_image else {name: SCRIPTS / name for name in bench.sources}
    if library:
        files["ohmic.lib"] = library
        text += "export LIB_FILES = /work/ohmic.lib\n"
    files |= {name: out / name for name in ("config.mk", "constraint.sdc")}
    files["config.mk"].write_text(text)
    names = f"set design {bench.name}\nset period {period or bench.periods[platform.name]}\n"
    files["constraint.sdc"].write_text(names + (SCRIPTS / "constraint.sdc").read_text())
    results = f"/work/run/results/{platform.name}/{bench.name}/base"
    script = (
        f"mkdir -p /work/out/source && cp {sources} /work/out/source\n"
        f"cd {FLOW} && make DESIGN_CONFIG=/work/config.mk WORK_HOME=/work/run NUM_CORES=4 finish "
        f"{results}/6_final.cdl; status=$?\n"
        f"cp {results}/6_final.* {results}/1_synth.v /work/out; "
        f"cp -r /work/run/reports/{platform.name}/{bench.name}/base /work/out/reports; "
        f"cp -r /work/run/logs/{platform.name}/{bench.name}/base /work/out/logs; [ $status = 0 ]"
    )
    return in_container(files, script, out, out / "flow.log", minutes=60)


def layout(args):
    out = args.work / "layout"
    text = flow(args, out)
    for line, count in messages(text).items():
        print(f"  {count} x {line}")
    root = f"{FLOW}/platforms/{args.platform.name}"
    script = []
    for name, extract, spef in (
        ("wires", "", ""),
        ("places", "", "-coordinates"),
        ("single", "-coupling_threshold 0.001 -max_res 0.001", ""),
    ):
        variables = {"LIBRARY": f"{root}/{args.platform.library}", "LAYOUT": "/work", "OUT": "/work/out"}
        variables |= {"RULES": f"{root}/rcx_patterns.rules", "NAME": name}
        variables |= {"EXTRACT_OPTIONS": extract, "SPEF_OPTIONS": spef}
        script.append(openroad("extract.tcl", variables))
    library = f"cp {root}/{args.platform.library} /work/out/shipped.lib"
    files = {"extract.tcl": SCRIPTS / "extract.tcl", "6_final.odb": out / "6_final.odb"}
    in_container(files, " && ".join([*script, library]), out, out / "extract.log")
    cells = re.findall(r"^ (\w+) (\S+)\s*\(\.", (out / "6_final.v").read_text(), re.M)
    kinds = sorted({kind for kind, _ in cells})
    print(f"{len(cells)} cells of {len(kinds)} kinds: {' '.join(kinds)}")


# --- Netlists ---------------------------------------------------------------


def statements(path):
    """The lines of a netlist with their continuations."""
    text = re.sub(r"\n\+", " ", path.read_text())
    return [line for line in text.splitlines() if line.strip() and line[0] != "*"]


@dataclass
class Design:
    ports: list
    cells: dict = field(default_factory=dict)  # instance: (kind, {pin: net})
    spelled: dict = field(default_factory=dict)  # the nets with the backslashes of the netlist

    def flip_flops(self):
        """(cell, register of the source, pin D, pin Q) of each."""
        for cell, (_, pins) in self.cells.items():
            if register(cell) and "Q" in pins:
                yield cell, register(cell), f"{cell}:D", f"{cell}:Q"


def read_ports(path):
    ports = {}
    for line in statements(path):
        words = line.split()
        if words[0].lower() == ".subckt":
            ports[words[1]] = [word for word in words[2:] if "=" not in word]
    return ports


def read_design(args):
    """The netlist that OpenROAD writes, without the cells that only fill gaps.

    Its instances have their pins in the order of the netlists of the PDK.
    """
    work, cells, supplies = args.work, args.cells, set(args.platform.pins)
    ports = read_ports(cells)
    design = None
    for line in statements(work / "layout/6_final.cdl"):
        words = line.replace("\\", "").split()
        if words[0].upper() == ".SUBCKT":
            design = Design(words[2:])
        design.spelled |= dict(zip(words, line.split()))
        if words[0][0] != "X":
            continue
        if set(ports[words[-1]]) - supplies:
            pins = ports[words[-1]]
            if len(pins) != len(words) - 2:
                sys.exit(f"{words[0]} has {len(words) - 2} pins, and {words[-1]} has {len(pins)}")
            design.cells[words[0][1:]] = (words[-1], dict(zip(pins, words[1:-1])))
    return design


@dataclass
class Net:
    name: str
    total: float
    pins: list = field(default_factory=list)  # (node, direction)
    capacitors: list = field(default_factory=list)  # (node, other or None, farads)
    resistors: list = field(default_factory=list)  # (node, node, ohms)


def read_spef(path):
    """A small reader of its own, for what OpenRCX writes, to compare Ohmic with."""
    names, nets, part = {}, [], ""

    def full(word):
        head, colon, tail = word.partition(":")
        return names.get(head, head) + colon + tail

    for line in path.read_text().replace("\\", "").splitlines():
        words = line.split()
        if not words:
            continue
        if words[0] in ("*NAME_MAP", "*PORTS", "*CONN", "*CAP", "*RES", "*END"):
            part = words[0]
        elif words[0] == "*D_NET":
            nets.append(Net(full(words[1]), float(words[2]) * 1e-12))
        elif part == "*NAME_MAP":
            names[words[0]] = words[1]
        elif part == "*CONN" and words[0] in ("*P", "*I"):
            nets[-1].pins.append((full(words[1]), words[2]))
        elif part == "*CAP":
            other = full(words[2]) if len(words) == 4 else None
            nets[-1].capacitors.append((full(words[1]), other, float(words[-1]) * 1e-12))
        elif part == "*RES":
            nets[-1].resistors.append((full(words[1]), full(words[2]), float(words[3])))
    return {net.name: net for net in nets}


# --- Simulations ------------------------------------------------------------


def limited(command, folder, minutes, jobs=1):
    """Runs a program with bounds for its time and memory, and gives its result and what it took."""
    before, began = resource.getrusage(resource.RUSAGE_CHILDREN), monotonic()

    def limit():
        if LINUX:
            resource.setrlimit(resource.RLIMIT_AS, (MEMORY, MEMORY))
        resource.setrlimit(resource.RLIMIT_CPU, (60 * minutes * jobs, 60 * minutes * jobs))

    # `time` tells the memory of this program; `getrusage` has only the largest of all so far.
    timed = ["/usr/bin/time", "-f", "peak memory %M kB", *command] if LINUX else command
    done = subprocess.run(timed, cwd=folder, capture_output=True, text=True, errors="replace", preexec_fn=limit)
    after = resource.getrusage(resource.RUSAGE_CHILDREN)
    seconds = after.ru_utime + after.ru_stime - before.ru_utime - before.ru_stime
    peak = re.search(r"peak memory (\d+) kB", done.stderr)
    load = os.getloadavg()[0]
    wall = f", {monotonic() - began:.1f} s on {jobs} cores" if jobs > 1 else ""
    memory = f"{int(peak[1]) / 1024:.0f} MiB" if peak else "memory not measured"
    return done, f"{seconds:.1f} s of processor time{wall}, {memory}, load average {load:.1f}"


def count_points(raw):
    """Puts the number of points into a file that ngspice could not finish, and returns it."""
    head, mark, numbers = (raw.read_bytes() if raw.exists() else b"").partition(b"Binary:\n")
    variables = re.search(rb"No. Variables: (\d+)", head)
    if not mark or not variables:
        return 0
    size = 8 * int(variables[1])
    points = len(numbers) // size
    head = re.sub(rb"(No. Points: )\d+ *", rb"\g<1>%d" % points, head)
    raw.write_bytes(head + mark + numbers[: points * size])
    return points


class Unfinished(Exception):
    """A simulation without a result, for example because it reached the bound of its time."""


def is_result_of(raw, path, text, layout):
    """Whether a file has the result of this netlist, which names files of the layout, and of the present layout."""
    if not raw.exists() or not path.exists() or path.read_text() != text:
        return False
    files = [file for file in (layout / "6_final.cdl", layout / "wires.spef") if file.exists()]
    return all(file.stat().st_mtime < raw.stat().st_mtime for file in files)


def simulate(args, deck, text, program="ohmic", minutes=20):
    """Runs a deck and gives its messages and the signals of its first analysis."""
    folder = args.work / "decks"
    folder.mkdir(exist_ok=True)
    deck = f"{deck}{args.suffix}"
    path, raw = folder / f"{deck}.cir", folder / f"{deck}.raw"
    if program != "ohmic" and args.platform.ngspice[0]:
        text = re.sub(*args.platform.ngspice, text)
    if program != "ohmic" and args.design != "counter":
        text = text.replace("\n.tran ", "\n.options klu\n.tran ")  # the usual solver takes longer for large matrices
    if (args.reuse or path in args.done) and is_result_of(raw, path, text, args.work / "layout"):
        _, names, columns = next(iter(read_plots(raw)))
        return "", dict(zip(names, columns))
    path.write_text(text)
    args.done.add(path)
    raw.unlink(missing_ok=True)
    # Only a finished simulation gets the name that `--reuse` looks for.
    part = folder / f"{deck}.part.raw"
    part.unlink(missing_ok=True)
    if program == "ohmic":
        command = [args.ohmic, "run", path.name, "-o", part.name, "-j", str(args.jobs)]
    else:
        command = [args.ngspice, "-b", "-r", part.name, path.name]
    done, cost = limited(command, folder, minutes, args.jobs if program == "ohmic" else 1)
    (folder / f"{deck}.log").write_text(done.stdout + done.stderr + cost + "\n")
    if done.returncode and program != "ohmic" and count_points(part):
        print(f"  {deck}: stopped before its end")
        done.returncode = 0
    if done.returncode or not part.exists():
        part.unlink(missing_ok=True)
        raise Unfinished(f"{program} failed on {path} after {cost}:\n{done.stderr[-3000:]}")
    part.rename(raw)
    _, names, columns = next(iter(read_plots(raw)))
    print(f"  {deck}: {cost}, {len(columns[0])} points")
    return done.stderr, dict(zip(names, columns))


# --- Nets -------------------------------------------------------------------


def anchor(net):
    """The node that keeps the name of the net in Ohmic: its port, or else the pin that drives it."""
    ports = [node for node, _ in net.pins if ":" not in node]
    return (ports or [node for node, way in net.pins if way == "O"])[0]


def solve(net, currents):
    """Voltages of a net whose anchor is at 0 V, with these currents out of its nodes."""
    nodes = sorted({node for a, b, _ in net.resistors for node in (a, b)} - {anchor(net)})
    places = {node: place for place, node in enumerate(nodes)}
    size = len(nodes)
    rows = [[0.0] * size + [-currents.get(node, 0.0)] for node in nodes]
    for a, b, ohms in net.resistors:
        for one, other in ((a, b), (b, a)):
            if one in places:
                rows[places[one]][places[one]] += 1 / ohms
                if other in places:
                    rows[places[one]][places[other]] -= 1 / ohms
    for at in range(size):
        for row in range(size):
            if row != at and rows[row][at]:
                factor = rows[row][at] / rows[at][at]
                rows[row] = [x - factor * y for x, y in zip(rows[row], rows[at])]
    return {node: rows[at][size] / rows[at][at] for node, at in places.items()}


def wires_only(design, spef, nets, supplies, more):
    """The design with cells that only draw 1 uA from each signal pin, as the main circuit."""
    kinds = {kind: list(pins) for kind, pins in design.cells.values()}
    lines = ["* wires of the design", f'.parasitics "{spef}"']
    for kind, pins in kinds.items():
        sinks = [f"I{pin} {pin} 0 1u" for pin in pins if pin not in supplies]
        lines += [f".subckt {kind} {' '.join(pins)}", *sinks, ".ends"]
    for name, (kind, pins) in design.cells.items():
        lines.append(f"X{name} {' '.join(pins.values())} {kind}")
    for index, net in enumerate(nets.values()):
        lines.append(f"V{index} {net.name} 0 0 ac {{sel == {index}}}")
    connected = {net for _, pins in design.cells.values() for net in pins.values()}
    alone = sorted(connected - set(nets) - {"VDD", "VSS"})  # outputs that nothing uses
    lines += [f"Valone{index} {net} 0 0" for index, net in enumerate(alone)]
    return "\n".join([*lines, "Vdd vdd 0 0", "Vss vss 0 0", *more, ".end", ""])


def nets(args):
    design, supplies = read_design(args), args.platform.pins
    for name in ("wires", "places", "single"):
        spef = args.work / f"layout/{name}.spef"
        parts = read_spef(spef)
        lines = (args.work / f"layout/{name}.nets").read_text().replace("\\", "").splitlines()
        told = {words[0]: [float(word) for word in words[1:]] for words in map(str.split, lines)}
        count = len(parts)
        print(f"{name}: {count} nets, {sum(len(net.resistors) for net in parts.values())} resistors")
        stride = max(1, count // 200)  # each net is an analysis of its own, so take some of many
        steps = [".param sel=0", f".step param sel 0 {count - 1} {stride}", ".ac lin 1 1k 1k"]
        steps += [f".save i(v{index})" for index in range(0, count, stride)]
        deck = wires_only(design, spef, parts, supplies, steps)
        log, _ = simulate(args, f"nets_{name}_c", deck)
        for line in sorted(set(re.findall(r"^(?:warning|error).*", log, re.M))):
            print(f"  {line}")
        plots = list(read_plots(args.work / f"decks/nets_{name}_c{args.suffix}.raw"))
        worst_c = worst_r = worst_v = (0.0, "")
        chosen = list(enumerate(parts.values()))[::stride]
        for (index, net), plot in zip(chosen, plots, strict=True):
            signals = dict(zip(plot[1], plot[2]))
            current = signals[f"i(v{index})"][0]
            farads = abs(current) / (2e3 * 3.141592653589793)
            ground, coupling, ohms = told[net.name]
            worst_c = max(worst_c, (abs(farads * 1e15 - ground - coupling), net.name))
            worst_r = max(worst_r, (abs(sum(r for *_, r in net.resistors) - ohms), net.name))
        print(f"  capacitance of {len(chosen)} nets against OpenROAD: at most {worst_c[0]:.2e} fF of difference, at {worst_c[1]}")
        print(f"  sum of resistances in the file against OpenROAD: at most {worst_r[0]:.2e} ohm, at {worst_r[1]}")
        _, signals = simulate(
            args, f"nets_{name}_r", wires_only(design, spef, parts, supplies, [".param sel=0", ".op"])
        )
        pins = 0
        for net in parts.values():
            draw = {node: 1e-6 for node, _ in net.pins if ":" in node}
            for node, volts in solve(net, draw).items():
                if node in draw:
                    found = signals[f"v({node.lower()})"][0]
                    worst_v = max(worst_v, (abs(found - volts) / 1e-6, node))
                    pins += 1
        print(f"  resistance to {pins} pins: at most {worst_v[0]:.2e} ohm of difference, at {worst_v[1]}")


# --- Delays -----------------------------------------------------------------

@dataclass(frozen=True)
class Thresholds:
    low: float
    high: float
    derate: float

    @property
    def ramp(self):
        """How long the inputs take from 0 to 100 %."""
        return EDGE * self.derate / (self.high - self.low)


def attribute(text, name, default):
    found = re.search(rf"\b{name}\s*:\s*\"?([-\d.]+)", text)
    return float(found[1]) if found else default


def thresholds(library):
    text = library.read_text()
    return Thresholds(
        attribute(text, "slew_lower_threshold_pct_rise", 20) / 100,
        attribute(text, "slew_upper_threshold_pct_rise", 80) / 100,
        attribute(text, "slew_derate_from_library", 1),
    )


def sources(args, ports, ramp):
    """The clock, the inputs, the loads and the supply."""
    supply, period, rise = args.corner.supply, args.period, args.bench.power_up
    lines = [f"Vdd vdd 0 pwl(0 0 {rise} {supply})" if rise else f"Vdd vdd 0 {supply}", "Vss vss 0 0"]
    for name, changes in waves_of_inputs(args.bench, ports, period).items():
        wave = [(0, 0), (rise, changes[0][1])] if rise else [(0, changes[0][1])]
        for middle, level in changes[1:]:
            wave += [(middle - ramp / 2, wave[-1][1]), (middle + ramp / 2, level)]
        points = " ".join(f"{time:.6g} {level * supply}" for time, level in wave)
        lines.append(f"V{name} {name} 0 pwl({points})")
    clock = f"0 {supply} {FIRST - ramp / 2:.6g} {ramp:.6g} {ramp:.6g} {period / 2 - ramp:.6g} {period:.6g}"
    lines.append(f"Vclk clk 0 pulse({clock})")
    lines += [f"C{port} {port} 0 {LOAD}" for port in ports if port_kind(args.bench, port)[0] == "output"]
    return lines


@dataclass
class Deck:
    text: str
    names: dict  # the signal for each node of the layout


def head(args):
    corner = args.corner
    models = args.platform.models.format(models=args.models.resolve(), section=corner.section)
    lines = [f"* {args.bench.name} with transistors", models, f'.include "{args.cells.resolve()}"']
    return [*lines, f".temp {corner.celsius}"]


def analysis(args, signals):
    end = FIRST + len(args.bench.steps) * args.period
    saved = [f".save {name}" for name in signals]
    start = " uic" if args.bench.power_up else ""  # without voltages, nothing is to be solved for the start
    return [*saved, ".save i(vdd)", f".tran {args.bench.step} {end:.6g}{start}", ".end", ""]


def without_filling(args):
    """The netlist of OpenROAD without the cells between the supplies alone, such as capacitors in the gaps.

    In IHP these have twice as many transistors as the design, and the ideal supply needs none of them.
    """
    path, kept = args.work / "layout/design.cdl", []
    supplies = {pin.upper() for pin in args.platform.pins} | set(SUPPLIES)
    for line in statements(args.work / "layout/6_final.cdl"):
        words = line.split()
        if words[0][0] != "X" or {word.upper() for word in words[1:-1]} - supplies:
            kept.append(line)
    path.write_text("\n".join(["* the design without filling", *kept, ""]))
    return path


def with_file(args, parts, limits, spef, options=(), pins=None):
    """The netlist of OpenROAD, with the parasitics that Ohmic lays on it."""
    design = read_design(args)
    pins = args.bench.all_pins if pins is None else pins
    names = {}
    for net in parts.values():
        for node, _ in net.pins:
            is_anchor = node == anchor(net)
            if not (pins or is_anchor):
                continue
            is_outside = is_anchor and net.name in design.ports
            names[node] = f"v({'' if is_outside else 'xdut.'}{design.spelled.get(net.name, net.name) if is_anchor else node})"
    corner = "" if args.corner.wires == "typ" else f" corner={args.corner.wires}"
    lines = [
        *head(args),
        f'.include "{without_filling(args)}"',
        f'.parasitics "{spef}" instance=xdut{corner}',
        f"Xdut {' '.join(design.ports)} {args.bench.name}",
        *sources(args, design.ports, limits.ramp),
        *options,
        *analysis(args, names.values()),
    ]
    return Deck("\n".join(lines), names)


def flat(args, parts, limits, wires=True, scale=1.0):
    """The same circuit as cells, resistors and capacitors, written by this script."""
    design = read_design(args)
    nodes = {port: port for port in design.ports}

    def node(name):
        return nodes.setdefault(name, f"n{len(nodes)}")

    lines, places, coupled = [], {}, {}
    for net in parts.values():
        for name, _ in net.pins:
            places[name] = node(name if wires and name != anchor(net) else net.name)
        if not wires:
            continue
        nodes[anchor(net)] = node(net.name)
        for a, b, ohms in net.resistors:
            lines.append(f"R{len(lines)} {node(a)} {node(b)} {ohms * scale:.9g}")
        for a, b, farads in net.capacitors:
            key = tuple(sorted((a, b or "")))
            if b is None or key not in coupled:
                coupled[key] = True
                lines.append(f"C{len(lines)} {node(a)} {node(b) if b else 0} {farads * scale:.9g}")
    for index, (name, (kind, pins)) in enumerate(design.cells.items()):
        ends = [places.get(f"{name}:{pin}") or node(net) for pin, net in pins.items()]
        lines.append(f"X{index} {' '.join(ends)} {kind}")
    anchors = {anchor(net) for net in parts.values()}
    names = {name: f"v({place})" for name, place in places.items() if args.bench.all_pins or name in anchors}
    saved = dict.fromkeys(names.values())
    text = [*head(args), *lines, *sources(args, design.ports, limits.ramp), *analysis(args, saved)]
    return Deck("\n".join(text), names)


class Waves:
    """The edges of a simulation at every pin of the layout."""

    def __init__(self, deck, signals, supply, limits):
        self.time = signals["time"]
        self.current = signals["i(vdd)"]
        self.supply, self.limits = supply, limits
        self.levels = {node: signals[name.lower()] for node, name in deck.names.items()}
        self.edges = {node: self.crossings(values, 0.5) for node, values in self.levels.items()}

    def crossings(self, values, share):
        """(time, whether it rises) of each time at which the signal crosses a level."""
        level, found = share * self.supply, []
        for at in range(1, len(values)):
            a, b = values[at - 1], values[at]
            if (a < level) != (b < level):
                time = self.time[at - 1] + (self.time[at] - self.time[at - 1]) * (level - a) / (b - a)
                found.append((time, b > a))
        return found

    def within(self, node, start, end):
        return [edge for edge in self.edges[node] if start < edge[0] < end]

    def slew(self, node, time):
        """The time between the thresholds around an edge."""
        ends = []
        for share in (self.limits.low, self.limits.high):
            times = [t for t, _ in self.crossings_near(node, share, time)]
            ends.append(min(times, key=lambda t: abs(t - time), default=float("nan")))
        return abs(ends[1] - ends[0]) / self.limits.derate

    def crossings_near(self, node, share, time):
        start = bisect.bisect_left(self.time, time - 1.5e-9)
        end = bisect.bisect_right(self.time, time + 1.5e-9)
        part = Waves.__new__(Waves)
        part.time, part.supply = self.time[start:end], self.supply
        return part.crossings(self.levels[node][start:end], share)


def waves(args, name, deck, limits, program="ohmic"):
    log, signals = simulate(args, name, deck.text, program)
    kinds = {}
    for line in re.findall(r"^(?:warning|error).*", log, re.M) if program == "ohmic" else ():
        kinds[line] = kinds.get(line, 0) + 1
    for line, count in kinds.items():
        print(f"  {name}: {count} x {line}")
    return Waves(deck, signals, args.corner.supply, limits)


def compare_edges(what, ours, theirs, start=0.0):
    """Prints how far the edges at all pins are apart from a time on."""
    apart, other = [], 0
    end = min(ours.time[-1], theirs.time[-1]) - 0.1e-9
    for node in ours.edges:
        edges, others = ours.within(node, start, end), theirs.within(node, start, end)
        if [rises for _, rises in edges] != [rises for _, rises in others]:
            other += 1
            continue
        apart += [(abs(a - b) * 1e12, node) for (a, _), (b, _) in zip(edges, others)]
    if not apart:
        print(f"{what}: no edges to compare from {start * 1e9:.1f} to {end * 1e9:.1f} ns, {other} pins with other edges")
        return
    middle, worst = statistics.median(value for value, _ in apart), max(apart)
    print(
        f"{what}: {len(apart)} edges from {start * 1e9:.1f} to {end * 1e9:.1f} ns, median {middle:.3f} ps, at most {worst[0]:.3f} ps at {worst[1]}, "
        f"{other} pins with other edges"
    )


def timing(args, name, library, spef=None, vcd=None):
    """Timing and power from OpenSTA, as the folder with its reports and the text it printed."""
    out = args.work / "timing"
    files = {"timing.tcl": SCRIPTS / "timing.tcl", "cells.lib": library}
    files |= {f"6_final.{kind}": args.work / f"layout/6_final.{kind}" for kind in ("odb", "sdc")}
    variables = {"LIBRARY": "/work/cells.lib", "LAYOUT": "/work", "OUT": "/work/out", "NAME": name}
    variables |= {"SPEF": "/work/wires.spef" if spef else "", "VCD": "/work/waves.vcd" if vcd else ""}
    files |= {"wires.spef": spef} if spef else {}
    files |= {"waves.vcd": vcd} if vcd else {}
    out.mkdir(exist_ok=True)
    text = in_container(files, openroad("timing.tcl", variables), out, out / f"{name}.log")
    for line, count in messages(text).items():
        print(f"  OpenSTA with {name}: {count} x {line}")
    return out


@dataclass
class Point:
    pin: str
    rises: bool
    delay: float
    arrival: float
    slew: float
    load: float


def read_paths(folder, name, kinds=("max_rise", "max_fall")):
    """The paths of OpenSTA from the clock or an input to their ends, by their pins and edges."""
    paths = {}
    for kind in kinds:
        for part in (folder / f"{name}.{kind}.rpt").read_text().split("Startpoint:")[1:]:
            points = points_of(part)
            paths[tuple((point.pin, point.rises) for point in points)] = points
    return paths


def points_of(report):
    """The pins of one path in a report of OpenSTA."""
    line = re.compile(r"^((?:\s+-?[\d.]+){2,4}) ([\^v]) (\S+) \((\S+)\)$")
    points = []
    for text in report.split("data arrival time")[0].splitlines():
        if found := line.match(text):
            numbers = [float(word) for word in found[1].split()]
            load = numbers[0] * 1e-12 if len(numbers) == 4 else 0.0
            slew = numbers[-3] if len(numbers) > 2 else 0.0
            pin = found[3].replace("\\", "").replace("/", ":")
            values = (numbers[-2] * 1e-9, numbers[-1] * 1e-9, slew * 1e-9, load)
            points.append(Point(pin, found[2] == "^", *values))
    return points


def simulated(args, path, design, waves, parts):
    """The arrivals of a path in the first cycle in which it switches alone, or nothing."""
    outputs = {node for net in parts.values() for node, way in net.pins if way == "O" and ":" in node}
    for cycle in range(1, len(args.bench.steps)):
        start = FIRST + cycle * args.period
        window = (start - 0.1e-9, start + args.period - 0.1e-9)
        times = []
        for pin, rises in path:
            edges = waves.within(pin, *window)
            is_clock = pin == "clk" or pin.startswith("clk") or pin.endswith((":CLK", ":CK"))
            edges = [edge for edge in edges if edge[1]] if is_clock else edges
            if len(edges) != 1 or edges[0][1] != rises:
                break
            times.append(edges[0][0])
        else:
            if all(is_alone(pin, path, design, waves, window, outputs) for pin, _ in path):
                return start, times
    return None


def is_alone(pin, path, design, waves, window, outputs):
    """Whether no other input of the cell changes while this one does."""
    cell, colon, own = pin.partition(":")
    if not colon or pin in outputs or own in ("CLK", "CK"):
        return True
    pins = [f"{cell}:{other}" for other in design.cells[cell][1] if other != own]
    others = [other for other in pins if other in waves.edges and other not in outputs]
    is_storage = any(other.endswith((":CLK", ":CK")) for other in others)
    return is_storage or not any(waves.within(other, *window) for other in others)


def delays(args):
    spef, library = args.work / "layout/wires.spef", args.work / "layout/shipped.lib"
    limits, parts = thresholds(library), read_spef(spef)
    laid = waves(args, "laid", with_file(args, parts, limits, spef), limits)
    own = waves(args, "flat", flat(args, parts, limits), limits)
    bare = waves(args, "bare", flat(args, parts, limits, wires=False), limits)
    compare_edges("`.parasitics` against a flat netlist in Ohmic", laid, own)
    if shutil.which(args.ngspice):
        theirs = waves(args, "ngspice", flat(args, parts, limits), limits, "ngspice")
        compare_edges("Ohmic against ngspice, both with the flat netlist", own, theirs)
    kinds = {"shipped": library, "ohmic": args.work / "ohmic.lib"}
    results = {}
    for name, path in kinds.items():
        if path.exists():
            results[name] = read_paths(timing(args, name, path, spef), name)
            results[f"{name} bare"] = read_paths(timing(args, f"{name}_bare", path), f"{name}_bare")
    compare_paths(args, results, laid, bare, parts)


def compare_paths(args, results, laid, bare, parts):
    """The arrival at the end of each path that the counting uses, from the clock or the input."""
    design = read_design(args)
    known = set.intersection(*(set(paths) for paths in results.values()))
    print(f"{len(known)} paths of OpenSTA")
    columns = ["transistors", "without wires", *results]
    print(" | ".join(["end", "stages", *columns]))
    rows, stages = [], {name: [] for name in results}
    for path in sorted(known, key=lambda path: -results["shipped"][path][-1].arrival):
        found, plain = (simulated(args, path, design, which, parts) for which in (laid, bare))
        if not found or not plain:
            continue
        row = [found[1][-1] - found[0], plain[1][-1] - plain[0]]
        for name, paths in results.items():
            points, reference = paths[path], plain if "bare" in name else found
            row.append(points[-1].arrival)
            for at in range(1, len(path)):
                if path[at - 1][0].split(":")[0] == path[at][0].split(":")[0] and ":" in path[at][0]:
                    measured = reference[1][at] - reference[1][at - 1]
                    stages[name].append((points[at].delay, measured, path[at]))
        rows.append(row)
        cells = f"{path[-1][0]} {'rise' if path[-1][1] else 'fall'} | {len(path) // 2}"
        print(" | ".join([cells, *(f"{value * 1e12:.1f}" for value in row)]))
    print(f"{len(rows)} paths switch alone")
    for at, name in enumerate(columns[2:], 2):
        base = 1 if "bare" in name else 0
        shares = sorted(row[at] / row[base] - 1 for row in rows)
        print(
            f"{name}: {100 * shares[0]:+.1f} to {100 * shares[-1]:+.1f} %, median "
            f"{100 * statistics.median(shares):+.1f} % against transistors"
        )
        parts_apart = sorted({(told - own) * 1e12 for told, own, _ in stages[name]})
        print(
            f"  single cells: {parts_apart[0]:+.1f} to {parts_apart[-1]:+.1f} ps, median "
            f"{statistics.median(parts_apart):+.1f} ps"
        )


# --- Registers ----------------------------------------------------------------


def check_registers(args, what, waves, parts):
    """The flip-flops and outputs before each edge of the clock, against the source in Icarus Verilog.

    Returns the time from which the source knows all of them. Registers without a reset hold anything before
    they are loaded, in two simulators not the same.
    """
    design = read_design(args)
    probes = {source: pin for _, source, _, pin in design.flip_flops()}
    outputs = [port for port in design.ports if port_kind(args.bench, port)[0] == "output"]
    probes |= {port: port for port in outputs}
    names = {node: node for node in waves.levels} | {
        pin: anchor(parts[net])
        for cell, (_, pins) in design.cells.items()
        for pin, net in ((f"{cell}:{own}", net) for own, net in pins.items())
        if net in parts and pin not in waves.levels
    }
    sources = [args.work / "layout/source" / Path(name).name for name in args.bench.sources]
    referred = [name if name in outputs else args.bench.source_of(name) for name in probes]
    lines = expected(args.bench, design.ports, args.period, referred, sources, args.work)
    known = wrong = between = 0
    times = [time for time in samples(args.bench, args.period) if time < waves.time[-1]]
    for cycle, (time, bits) in enumerate(zip(times, lines)):
        at = bisect.bisect_left(waves.time, time)
        for (name, pin), bit in zip(probes.items(), bits, strict=True):
            level = waves.levels[names[pin]][at] / waves.supply
            between += 0.1 < level < 0.9
            if bit in "01":
                known += 1
                if (level > 0.5) != (bit == "1"):
                    wrong += 1
                    if wrong <= 10:
                        print(f"  {name} is {level:.3f} of the supply after period {cycle + 1}, and {bit} in the source")
    print(
        f"{what}: {len(probes)} flip-flops and outputs over {len(times)} periods: {known} known values, {wrong} wrong, "
        f"{between} between 10 and 90 % of the supply"
    )
    if wrong:
        args.wrong.append(what)
    for at, bits in enumerate(lines):
        if not re.search("[xz]", bits):
            return FIRST + (at + 1) * args.period
    print("  the source never knows all of them, so edges are compared from the start, where registers can differ")
    return 0.0


def registers(args):
    spef = args.work / "layout/wires.spef"
    limits, parts = thresholds(args.work / "layout/shipped.lib"), read_spef(spef)
    laid = waves(args, "laid", with_file(args, parts, limits, spef), limits)
    start = check_registers(args, "Ohmic", laid, parts)
    if args.bench.all_pins:
        own = waves(args, "flat", flat(args, parts, limits), limits)
        compare_edges("`.parasitics` against a flat netlist in Ohmic", laid, own, start)
    if shutil.which(args.ngspice):
        theirs = waves(args, "ngspice", flat(args, parts, limits), limits, "ngspice")
        check_registers(args, "ngspice", theirs, parts)
        compare_edges("Ohmic with `.parasitics` against ngspice with a flat netlist", laid, theirs, start)


def corners(args):
    """The design in each corner of the transistors, with its wires, in both programs."""
    limits, parts = thresholds(args.work / "layout/shipped.lib"), read_spef(args.work / "layout/wires.spef")
    folder = args.work / "decks"
    folder.mkdir(exist_ok=True)
    factors = {"min": 0.8, "typ": 1, "max": 1.2}
    three = rewritten(folder / "three.spef", args.work / "layout/wires.spef", scaled(*factors.values()))
    for name, corner in args.platform.corners.items():
        own = argparse.Namespace(**vars(args))
        own.corner, own.period = corner, args.period * corner.stretch
        # Slow flip-flops hold their old state if the reset ends as soon after the clock as in the other corners.
        own.bench = replace(args.bench, input_delay=args.bench.input_delay * corner.stretch)
        print(f"{name}: {corner}, clock of {own.period * 1e9:g} ns")
        laid = waves(own, f"laid_{name}", with_file(own, parts, limits, three), limits)
        start = check_registers(own, "Ohmic", laid, parts)
        latest = max((time for _, _, time, _ in endings(own, laid, parts)), default=0.0)
        print(f"  the last edge at a flip-flop comes {latest * 1e12:.1f} ps after that of the clock")
        print(f"  {supply_power(own, laid) * 1e6:.1f} uW")
        text = flat(own, parts, limits, scale=factors[corner.wires])
        theirs = waves(own, f"ngspice_{name}", text, limits, "ngspice")
        check_registers(own, "ngspice", theirs, parts)
        compare_edges("Ohmic with `.parasitics` against ngspice", laid, theirs, start)


# --- The paths that end last ----------------------------------------------------


class Causes:
    """Finds which edges led to an edge, from pin to pin back to the clock or an input."""

    def __init__(self, args, waves, parts):
        self.waves, self.design = waves, read_design(args)
        self.senses = read_senses(args.work / "layout/shipped.lib", {kind for kind, _ in self.design.cells.values()})
        self.drivers, self.outputs = {}, set()
        for net in parts.values():
            driver = next((node for node, way in net.pins if way == "O" and ":" in node), None)
            driver = driver or next(node for node, _ in net.pins if ":" not in node)
            self.outputs.add(driver)
            # Without the voltage at each pin, that of the whole net stands for it.
            shown = {node: node if node in waves.edges else anchor(net) for node, _ in net.pins}
            self.drivers |= {node: (driver, shown[node]) for node in shown}

    def edges(self, pin, start, end):
        return self.waves.within(self.drivers[pin][1], start, end) if pin in self.drivers else []

    def inputs(self, cell):
        return [f"{cell}:{own}" for own in self.design.cells[cell][1] if f"{cell}:{own}" not in self.outputs]

    def could(self, cause, edges, pin, rises):
        """The edges of an input that can lead to this edge of the output, by the Liberty file."""
        cell, _, own = pin.partition(":")
        sense = self.senses.get((self.design.cells[cell][0], own, cause.partition(":")[2]), "non_unate")
        same = {"positive_unate": rises, "negative_unate": not rises}.get(sense)
        return [edge for edge in edges if same is None or edge[1] == same]

    def path(self, pin, time, rises, start):
        """[(pin, rises, time)] from the first pin on, and whether each cell had one input that switched."""
        found, alone = [(pin, rises, time)], True
        for _ in range(500):
            pin, rises, time = found[0]
            if pin not in self.outputs:
                source = self.drivers[pin][0]
                edges = [edge for edge in self.edges(source, start, time + 1e-12) if edge[1] == rises]
                pins = {source: edges}
            elif ":" not in pin:
                return found, alone
            else:
                inputs = self.inputs(pin.split(":")[0])
                clocks = [other for other in inputs if other.endswith((":CLK", ":CK"))]
                pins = {other: self.edges(other, start, time) for other in clocks or inputs}
                pins = {other: self.could(other, edges, pin, rises) for other, edges in pins.items()}
                near = [edge for other in pins for edge in self.edges(other, time - 0.3e-9, time + 0.05e-9)]
                alone = alone and (bool(clocks) or len(near) == 1)
            last = max(((edges[-1], other) for other, edges in pins.items() if edges), default=None)
            if not last:
                return found, False
            found.insert(0, (last[1], last[0][1], last[0][0]))
        return found, False


def read_senses(path, kinds):
    """{(cell, output, input): how an edge of the input moves the output} from a Liberty file."""
    text, senses = re.sub(r"/\*.*?\*/", "", path.read_text(), flags=re.S), {}
    for kind, body in groups(text, "cell"):
        for pin, inside in groups(body, "pin") if kind in kinds else ():
            for _, arc in groups(inside, "timing"):
                key, sense = (kind, pin, value(arc, "related_pin")), value(arc, "timing_sense")
                senses[key] = sense if senses.get(key, sense) == sense else "non_unate"
    return senses


def endings(args, waves, parts):
    """(pin D of a flip-flop, whether it rises, time after the clock, start) of the last edge in each period."""
    for _, _, pin, _ in read_design(args).flip_flops():
        node = pin if pin in waves.edges else None
        if node is None:
            net = next((net for net in parts.values() if any(own == pin for own, _ in net.pins)), None)
            if net is None:
                continue
            node = anchor(net)
        for cycle in range(1, len(args.bench.steps)):
            start = FIRST + cycle * args.period
            if edges := waves.within(node, start, start + args.period - 0.1e-9):
                yield pin, edges[-1][1], edges[-1][0] - start, start


def trace(args, count=40):
    """The paths that end last in the simulation, and what OpenSTA says of the same pins and edges."""
    spef, library = args.work / "layout/wires.spef", args.work / "layout/shipped.lib"
    limits, parts = thresholds(library), read_spef(spef)
    laid = waves(args, "laid", with_file(args, parts, limits, spef), limits)
    causes, paths = Causes(args, laid, parts), {}
    for pin, rises, after, start in sorted(endings(args, laid, parts), key=lambda ending: -ending[2]):
        path, alone = causes.path(pin, start + after, rises, start - 0.1e-9)
        if path[0][0] == "clk":
            key = tuple((own, up) for own, up, _ in path)
            paths.setdefault(key, (after, alone, [time - start for *_, time in path]))
        if len(paths) >= 20 * count:
            break
    chosen = list(paths.items())[:count]
    chosen += [(key, found) for key, found in paths.items() if found[1] and (key, found) not in chosen][:count]
    libraries = {"shipped": library, "ohmic": args.work / "ohmic.lib"}
    told = {name: ask(args, name, path, spef, chosen) for name, path in libraries.items() if path.exists()}
    longest = sta_longest(args, library, spef)
    print(f"the longest path of OpenSTA with the shipped library: {longest * 1e12:.1f} ps, whether it can switch or not")
    print(" | ".join(["end", "stages", "alone", "transistors", *told]))
    shares = {(name, only): [] for name in told for only in (True, False)}
    for index, (key, (after, alone, _)) in enumerate(chosen):
        points = {name: found[index] for name, found in told.items()}
        numbers = [f"{found[-1].arrival * 1e12:.1f}" if found else "no path" for found in points.values()]
        label = f"{key[-1][0]} {'rise' if key[-1][1] else 'fall'} | {len(key) // 2} | {'yes' if alone else 'no'}"
        print(" | ".join([label, f"{after * 1e12:.1f}", *numbers]))
        for name, found in points.items():
            if found:
                shares[name, alone].append(found[-1].arrival / after - 1)
    for (name, alone), values in shares.items():
        if values:
            print(
                f"{name}, {len(values)} paths {'that switch alone' if alone else 'with other inputs near'}: {100 * min(values):+.1f} to "
                f"{100 * max(values):+.1f} %, median {100 * statistics.median(values):+.1f} % against transistors"
            )


def ask(args, name, library, spef, paths):
    """The points of each path in OpenSTA, or nothing where it does not know the path."""
    lines = []
    for index, (path, _) in enumerate(paths):
        words = ["report_checks {*}$options"]
        launch = max(place for place, (pin, _) in enumerate(path) if pin.endswith((":CLK", ":CK")))
        for place, (pin, rises) in enumerate(path[launch:], launch + 1):
            option = "from" if len(words) == 1 else "to" if place == len(path) else "through"
            escaped = re.sub(r"([\[\]])", r"\\\1", pin.replace(":", "/"))
            words.append(f"-{'rise' if rises else 'fall'}_{option} [get_pins {{{escaped}}}]")
        lines += [" ".join(words) + f" > $::env(OUT)/{index}.rpt"]
    out = args.work / f"trace_{name}"
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir()
    (args.work / "queries.tcl").write_text("\n".join([*lines, ""]))
    files = {"paths.tcl": SCRIPTS / "paths.tcl", "queries.tcl": args.work / "queries.tcl", "cells.lib": library}
    files |= {f"6_final.{kind}": args.work / f"layout/6_final.{kind}" for kind in ("odb", "sdc")} | {"wires.spef": spef}
    variables = {"LIBRARY": "/work/cells.lib", "LAYOUT": "/work", "OUT": "/work/out"}
    variables |= {"SPEF": "/work/wires.spef", "QUERIES": "/work/queries.tcl"}
    text = in_container(files, openroad("paths.tcl", variables), out, args.work / f"trace_{name}.log")
    for line, count in messages(text).items():
        print(f"  OpenSTA with {name}: {count} x {line}")
    return [points_of((out / f"{index}.rpt").read_text()) for index in range(len(paths))]


def sta_longest(args, library, spef):
    paths = read_paths(timing(args, "shipped", library, spef), "shipped")
    return max(points[-1].arrival for points in paths.values() if ":" in points[-1].pin)


# --- A library of our own ---------------------------------------------------


def groups(text, name):
    """The groups `name (argument) { ... }` of a Liberty file, at any depth."""
    for found in re.finditer(rf"\b{name}\s*\(([^)]*)\)\s*\{{", text):
        depth, at = 1, found.end()
        while depth:
            brace = re.compile(r"[{}]").search(text, at)
            depth, at = depth + (1 if brace[0] == "{" else -1), brace.end()
        yield found[1].strip('" '), text[found.end() : at - 1]


def value(text, name):
    found = re.search(rf"\b{name}\s*:\s*\"?([^;\"]*)\"?\s*;", text)
    return found[1].strip() if found else None


def points(table, templates, index):
    """The values of an axis, which stand in the table or in its template."""
    name, body = table
    for text in (body, templates.get(name, "")):
        if found := re.search(rf"index_{index}\s*\(\s*\"([^\"]*)\"", text):
            return [float(word) for word in re.split(r"[,\s]+", found[1].strip())]
    return None


def characterisation(args, kinds):
    """The specification for `ohmic characterize`, with what the shipped file says about the cells."""
    platform = args.platform
    text = re.sub(r"/\*.*?\*/", "", (args.work / "layout/shipped.lib").read_text(), flags=re.S)
    text = text.replace("\\\n", " ")
    templates, cells = dict(groups(text, "lu_table_template")), dict(groups(text, "cell"))
    limits = thresholds(args.work / "layout/shipped.lib")
    slopes, checked, lines = None, None, []
    for kind in kinds:
        body = cells[kind]
        loads, most, outputs = None, [], []
        for pin, inside in groups(body, "pin"):
            if value(inside, "direction") != "output":
                for table in groups(inside, "rise_constraint"):
                    checked = checked or points(table, templates, 1)
                continue
            outputs.append(f'{pin}="{value(inside, "function")}"')
            most.append(float(value(inside, "max_capacitance") or 0.3))
            for table in groups(inside, "cell_rise"):
                loads = loads or points(table, templates, 2)
                slopes = slopes or points(table, templates, 1)
        # The outputs of a tie cell have no tables.
        sizes = ",".join(f"{load:.8g}p" for load in loads or [min(most)])
        area = float(value(body, "area"))
        footprint = value(body, "cell_footprint")
        lines.append(f".cell {kind} area={area:g} footprint={footprint} loads={sizes} out {' '.join(outputs)}")
        for name, inside in groups(body, "ff"):
            names = ("clocked_on", "next_state", "clear", "preset")
            told = [f'{name}="{value(inside, name)}"' for name in names if value(inside, name)]
            lines.append(f"+ ff {' '.join(told)}")
    supplies = {pin: args.corner.supply if net == "VDD" else 0 for pin, net in platform.pins.items()}
    wells = [f"{pin}={supplies.pop(pin)}" for pin in ("VPB", "VNB") if pin in supplies]
    head = [
        f".title Cells of {args.bench.name}",
        f".library {platform.name.replace('-', '_')}_ohmic",
        ".netlist cells.cir",
        ".corner typical temper=25",
        f".supply {' '.join(f'{pin}={volts}' for pin, volts in supplies.items())}"
        + (f" wells {' '.join(wells)}" if wells else ""),
        f".thresholds delay=50% slew={limits.low:.0%},{limits.high:.0%} derate={limits.derate:g}",
        f".energy load={platform.energy}",
        f".table slopes={','.join(f'{slope:g}n' for slope in slopes)} "
        f"constraints={','.join(f'{checked[at]:g}n' for at in (0, len(checked) // 2, -1))}",
    ]
    return "\n".join([*head, *lines, ""])


def characterize(args):
    kinds = {kind for kind, _ in read_design(args).cells.values()}
    kinds = sorted(kinds | set(args.platform.spare))
    models = args.platform.models.format(models=args.models.resolve(), section=args.corner.section)
    netlist = f'* cells\n{models}\n.include "{args.cells.resolve()}"\n.end\n'
    (args.work / "cells.cir").write_text(netlist)
    (args.work / "cells.char").write_text(characterisation(args, kinds))
    print(f"{len(kinds)} cells: {' '.join(kinds)}")
    command = [args.ohmic, "characterize", "cells.char", "-j", "4", "-o", "ohmic.lib"]
    done = subprocess.run(command, cwd=args.work, capture_output=True, text=True)
    (args.work / "characterize.log").write_text(done.stdout + done.stderr)
    if done.returncode:
        sys.exit(done.stderr[-3000:])


# --- Power, and the flow with our library -----------------------------------


def busy(args):
    """The cycles over which power is measured, from before the first edge that counts."""
    start = FIRST + args.period - 0.1e-9
    return start, start + (len(args.bench.steps) - 1) * args.period


def write_vcd(args, path, waves, parts):
    """The edges of all nets, pulses that cross half of the supply included, in femtoseconds."""
    start, end = busy(args)
    names = {net.name: f"n{index}" for index, net in enumerate(parts.values())}
    lines = ["$timescale 1fs $end", f"$scope module {args.bench.name} $end"]
    lines += [f"$var wire 1 {code} {name} $end" for name, code in names.items()]
    lines += ["$upscope $end", "$enddefinitions $end", "#0"]
    events = []
    for net in parts.values():
        node, code = anchor(net), names[net.name]
        at = bisect.bisect_left(waves.time, start)
        lines.append(f"{int(waves.levels[node][at] > waves.supply / 2)}{code}")
        events += [(round((time - start) * 1e15), int(rises), code) for time, rises in waves.within(node, start, end)]
    for time, level, code in sorted(events):
        lines += [f"#{time}", f"{level}{code}"]
    path.write_text("\n".join([*lines, f"#{round((end - start) * 1e15)}", ""]))


def supply_power(args, waves):
    """The mean power from the supply over the same cycles."""
    start, end = busy(args)
    charge = 0.0
    for at in range(1, len(waves.time)):
        a, b = waves.time[at - 1], waves.time[at]
        if start <= a and b <= end:
            charge -= (b - a) * (waves.current[at - 1] + waves.current[at]) / 2
    return charge * waves.supply / (end - start)


def read_power(path):
    """The groups of a power report: internal, switching, leakage and total, in watts."""
    rows = re.findall(r"^(\w+)((?:\s+[-+.\de]+){4})\s+[\d.]+%$", path.read_text(), re.M)
    return {name: [float(word) for word in numbers.split()] for name, numbers in rows}


def power(args):
    """Power of OpenSTA for the edges of the simulation, against the supply current in it."""
    spef, shipped = args.work / "layout/wires.spef", args.work / "layout/shipped.lib"
    limits, parts = thresholds(shipped), read_spef(spef)
    laid = waves(args, "laid", with_file(args, parts, limits, spef), limits)
    vcd = args.work / "timing/waves.vcd"
    vcd.parent.mkdir(exist_ok=True)
    write_vcd(args, vcd, laid, parts)
    print(f"transistors: {supply_power(args, laid) * 1e6:.2f} uW")
    for name, library in (("shipped", shipped), ("ohmic", args.work / "ohmic.lib")):
        if not library.exists():
            continue
        folder = timing(args, f"power_{name}", library, spef, vcd)
        print(f"{name}, in uW: internal, switching, leakage, total")
        for group, numbers in read_power(folder / f"power_{name}.power").items():
            if numbers[-1]:
                print(f"  {group}: {', '.join(f'{number * 1e6:.4g}' for number in numbers)}")


def library(args):
    """The flow from synthesis on, with the library of Ohmic in place of the shipped one."""
    # The second clock is so fast that the flow has to exchange cells for larger ones.
    for period in (args.period * 1e9, args.platform.fast):
        told = {}
        for name, path in (("shipped", None), ("ohmic", args.work / "ohmic.lib")):
            out = args.work / f"flow_{name}_{period:g}"
            text = flow(args, out, path, period)
            for line, count in messages(text).items():
                line = re.sub(r"\b(sky130_\w+__|sg13g2_)\w+", "CELL", line)
                told.setdefault(line, {}).setdefault(name, []).append(count)
            summary(f"{name}, {period:g} ns", out)
        for line, counts in told.items():
            before, now = (len(counts.get(name, [])) for name in ("shipped", "ohmic"))
            if now > before:
                print(f"  for {now} cells or lines instead of {before} with the library of Ohmic: {line}")


def summary(name, out):
    report = (out / "reports/6_finish.rpt").read_text()
    cells = re.findall(r"^ (\w+) (\S+)\s*\(\.", (out / "6_final.v").read_text(), re.M)
    slack = re.search(r"worst slack max (\S+)", report)[1]
    shortest = re.search(r"period_min = (\S+)", report)[1]
    watts = read_power(out / "reports/6_finish.rpt")["Total"][-1]
    print(
        f"{name}: {len(cells)} cells of {len({kind for kind, _ in cells})} kinds, slack {slack} ns, "
        f"shortest period {shortest} ns, power {watts * 1e6:.0f} uW"
    )


# --- Corners, coupling and the reduction ------------------------------------


def sections(spef):
    """Each line with its words, the part of the net that it is in, and the net."""
    part = net = ""
    for line in spef.read_text().splitlines():
        words = line.split()
        if words and words[0] in ("*D_NET", "*CONN", "*CAP", "*RES", "*END"):
            part, net = words[0], words[1] if words[0] == "*D_NET" else net
            yield line, [], "", net
        else:
            yield line, words, part, net


def rewritten(path, spef, value):
    """A copy of the file with other words for the values of capacitors and resistors."""
    path.write_text(
        "\n".join(
            value(part, words, net) if words and part in ("*CAP", "*RES") else line
            for line, words, part, net in sections(spef)
        )
        + "\n"
    )
    return path


def scaled(*factors):
    def value(_part, words, _net):
        return " ".join([*words[:-1], ":".join(f"{float(words[-1]) * factor:.9g}" for factor in factors)])

    return value


def to_ground(spef):
    """Puts each capacitor between two nets from the node of its own net, which can be either."""
    owners = {}
    for _, words, part, net in sections(spef):
        if part == "*CONN" and len(words) > 1:
            owners[words[1]] = net
        elif part == "*RES" and len(words) == 4:
            owners.update({words[1]: net, words[2]: net})

    def value(part, words, net):
        if part != "*CAP" or len(words) != 4:
            return " ".join(words)
        own = words[1] if owners.get(words[1], words[1].split(":")[0]) == net else words[2]
        return f"{words[0]} {own} {words[3]}"

    return value


def options(args):
    """What corners, coupling and `rcfreq` change at the edges of all pins."""
    folder, spef = args.work / "decks", args.work / "layout/wires.spef"
    folder.mkdir(exist_ok=True)
    limits, parts = thresholds(args.work / "layout/shipped.lib"), read_spef(spef)

    def run(name, file, lines=(), pins=True):
        settings = argparse.Namespace(**vars(args))
        if name.startswith("corner_"):
            settings.corner = replace(args.corner, wires=name.removeprefix("corner_"))
        deck = with_file(settings, parts, limits, file, lines, pins)
        result = waves(args, name, deck, limits)
        log = (folder / f"{name}{args.suffix}.log").read_text()
        for line in re.findall(r"^note:.*rcfreq.*", log, re.M):
            print(f"  {name}: {line}")
        return result

    laid = run("laid", spef)
    start = check_registers(args, "Ohmic", laid, parts)
    print("OpenRCX writes one value for each part, so three are made of it: 0.8, 1 and 1.2 times as much")
    three = rewritten(folder / "three.spef", spef, scaled(0.8, 1, 1.2))
    for corner, factor in (("min", 0.8), ("typ", 1), ("max", 1.2)):
        plain = rewritten(folder / f"{corner}.spef", spef, scaled(factor))
        ours = run(f"corner_{corner}", three)
        compare_edges(f"corner={corner} against a file with these values", ours, run(f"plain_{corner}", plain), start)
        compare_edges(f"corner={corner} against the file of OpenRCX", ours, laid, start)
    grounded = rewritten(folder / "grounded.spef", spef, to_ground(spef))
    compare_edges("coupling to ground instead of the other net", run("grounded", grounded), laid, start)
    # Nodes that are saved stay, so save only those with the names of nets, and keep each segment.
    single = args.work / "layout/single.spef"
    segments = run("segments", single, pins=False)
    for frequency, error in (("20g", 0.05), ("100g", 0.05), ("20g", 0.5)):
        name = f"rcfreq_{frequency}_{error}"
        reduced = run(name, single, [f".option rcfreq={frequency} rcerror={error}"], pins=False)
        compare_edges(f"rcfreq={frequency} rcerror={error} against all parts", reduced, segments, start)


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("steps", nargs="+", choices=STEPS)
    parser.add_argument("--platform", choices=PLATFORMS, default="sky130hd")
    parser.add_argument("--design", choices=BENCHES, default="counter")
    parser.add_argument("--cycles", type=int, default=0, help="simulate only so many clock periods")
    parser.add_argument("--work", type=Path, required=True, help="folder for all files")
    parser.add_argument("--ohmic", default="target/release/ohmic")
    parser.add_argument("--ngspice", default=os.environ.get("NGSPICE", "ngspice"))
    parser.add_argument("--models", type=Path, help="folder with the model library of the PDK")
    parser.add_argument("--cells", type=Path, help="SPICE netlists of the cells, from the PDK")
    parser.add_argument("--step", help="the largest step of the simulations, instead of that of the design")
    parser.add_argument("--power-up", type=float, help="ns in which the supply rises from zero, for the same start in both programs")
    parser.add_argument("--jobs", type=int, default=1, help="threads of Ohmic for one simulation, 1 to compare times")
    parser.add_argument("--reuse", action="store_true", help="keep simulations whose netlist and layout are the same, also those of another program")
    args = parser.parse_args()
    args.platform = PLATFORMS[args.platform]
    args.bench = BENCHES[args.design].shortened(args.cycles)
    if args.step:
        args.bench = replace(args.bench, step=args.step)
    if args.power_up is not None:
        if not 0 <= args.power_up < FIRST * 1e9:
            parser.error("the supply must have risen before the first edge of the clock at 2 ns")
        args.bench = replace(args.bench, power_up=args.power_up * 1e-9)
    args.done = set()  # simulations of this run, which several steps need
    args.wrong = []  # simulations with registers that are not those of the source
    args.suffix = f"_{args.cycles}" if args.cycles else ""
    args.suffix += f"_{args.step}" if args.step else ""
    args.suffix += f"_up{args.power_up:g}" if args.power_up is not None else ""
    args.corner = args.platform.corners["typical"]
    args.period = args.bench.periods[args.platform.name] * 1e-9
    args.work = (args.work / args.platform.name / args.design).resolve()
    args.work.mkdir(parents=True, exist_ok=True)
    args.ohmic = str(Path(args.ohmic).resolve())
    failed = []
    for step in args.steps:
        print(f"== {step}, {args.design}, {args.platform.name}", flush=True)
        try:
            STEPS[step](args)
        except Unfinished as failure:
            print(failure, flush=True)
            failed.append(step)
    problems = [f"without a result: {', '.join(failed)}"] if failed else []
    problems += [f"wrong registers: {', '.join(args.wrong)}"] if args.wrong else []
    if problems:
        sys.exit("; ".join(problems))


STEPS = {
    "layout": layout,
    "nets": nets,
    "registers": registers,
    "trace": trace,
    "delays": delays,
    "corners": corners,
    "characterize": characterize,
    "options": options,
    "power": power,
    "library": library,
}

if __name__ == "__main__":
    main()
