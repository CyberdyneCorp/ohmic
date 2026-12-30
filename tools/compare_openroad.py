#!/usr/bin/env python3
"""Take a counter through OpenROAD and compare its layout, timing and power with Ohmic.

The tools and the cells of the platforms come from the official Docker image of
OpenROAD-flow-scripts. Containers have no network, and files go in and out as a
stream. The models of the transistors are not in the image: name the folders of an
installed PDK with --models and --cells. ngspice is a development tool only: name it
with NGSPICE or have it on PATH.

    layout    synthesis, placement, clock tree, routing, and extraction with OpenRCX
    nets      `.parasitics` with the file of OpenRCX: messages, and the capacitance and
              resistances of each net
    delays    the counter with transistors and wires, against the paths of OpenSTA
    library   `ohmic characterize` for the cells, and OpenROAD with the result

Each step needs the ones before it. Everything is kept in the folder --work.
"""

import argparse
import bisect
import io
import json
import os
import re
import shutil
import statistics
import subprocess
import sys
import tarfile
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field
from pathlib import Path

from compare_ngspice import read_plots

IMAGE = "openroad/orfs:26Q4-928-ge6d1da77a"
FLOW = "/OpenROAD-flow-scripts/flow"
SCRIPTS = Path(__file__).parent / "openroad"
PERIOD, EDGE, INPUT_DELAY = 2e-9, 0.05e-9, 0.4e-9  # as in constraint.sdc
LOAD = 10e-15


@dataclass(frozen=True)
class Platform:
    name: str
    library: str  # the Liberty file, below the folder of the platform
    supply: float
    pins: dict  # what the supply pins of the cells are connected with
    energy: str
    models: str  # statements for the netlist, with {models}
    spare: tuple  # cells that the flow wants beside those of the design
    utilization: int  # percent; the power grid needs a minimum size


PLATFORMS = {
    "sky130hd": Platform(
        "sky130hd",
        "lib/sky130_fd_sc_hd__tt_025C_1v80.lib",
        1.8,
        {"VPWR": "VDD", "VPB": "VDD", "VGND": "VSS", "VNB": "VSS"},
        "both",
        '.lib "{models}/sky130.lib.spice" tt',
        tuple(
            f"sky130_fd_sc_hd__{name}"
            for name in "conb_1 buf_1 buf_2 buf_4 buf_8 clkbuf_1 clkbuf_2 clkbuf_4 clkbuf_8 inv_1 inv_2 "
            "nand2_1 nor2_1 and2_1 or2_1 xor2_1 xnor2_1 mux2_1 o21ai_1 a21oi_1 dfrtp_1 dfrtp_2".split()
        ),
        30,
    ),
    "ihp-sg13g2": Platform(
        "ihp-sg13g2",
        "lib/sg13g2_stdcell_typ_1p20V_25C.lib",
        1.2,
        {"VDD": "VDD", "VSS": "VSS"},
        "rise",
        '.hdl "{models}/../../verilog-a/psp103/psp103.va"\n.lib "{models}/cornerMOSlv.lib" mos_tt',
        tuple(
            f"sg13g2_{name}"
            for name in "tiehi tielo buf_1 buf_2 buf_4 buf_8 inv_1 inv_2 nand2_1 nor2_1 and2_1 or2_1 "
            "xor2_1 xnor2_1 mux2_1 o21ai_1 a21oi_1 dfrbpq_1 dfrbpq_2".split()
        ),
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


def flow(args, out, library=None):
    """From the source to the finished layout."""
    platform = args.platform
    config = out / "config.mk"
    out.mkdir(parents=True, exist_ok=True)
    text = (
        f"export DESIGN_NAME = counter\nexport PLATFORM = {platform.name}\n"
        "export VERILOG_FILES = /work/counter.v\nexport SDC_FILE = /work/constraint.sdc\n"
        f"export CORE_UTILIZATION = {platform.utilization}\n"
    )
    files = {name: SCRIPTS / name for name in ("counter.v", "constraint.sdc")}
    if library:
        files["ohmic.lib"] = library
        text += "export LIB_FILES = /work/ohmic.lib\n"
    config.write_text(text)
    results = f"/work/run/results/{platform.name}/counter/base"
    script = (
        f"cd {FLOW} && make DESIGN_CONFIG=/work/config.mk WORK_HOME=/work/run NUM_CORES=4 finish "
        f"{results}/6_final.cdl; status=$?\n"
        f"cp {results}/6_final.* {results}/1_synth.v /work/out; cp -r /work/run/reports/{platform.name}/counter/base "
        f"/work/out/reports; cp -r /work/run/logs/{platform.name}/counter/base /work/out/logs; [ $status = 0 ]"
    )
    return in_container({**files, "config.mk": config}, script, out, out / "flow.log")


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
        ("grounded", "-coupling_threshold 1000", ""),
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


def read_ports(path):
    ports = {}
    for line in statements(path):
        words = line.split()
        if words[0].lower() == ".subckt":
            ports[words[1]] = [word for word in words[2:] if "=" not in word]
    return ports


def read_design(work, cells):
    """The netlist that OpenROAD writes, whose instances have their pins in the order of the PDK."""
    ports = read_ports(cells)
    design = None
    for line in statements(work / "layout/6_final.cdl"):
        words = line.replace("\\", "").split()
        if words[0].upper() == ".SUBCKT":
            design = Design(words[2:])
        elif words[0][0] == "X" and ports[words[-1]]:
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

    for line in path.read_text().splitlines():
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


def driver(design, net):
    """The node of a net that drives it: a port or the pin of a cell."""
    outputs = [node for node, way in net.pins if (way == "O") == (":" in node)]
    return outputs[0]


# --- Simulations ------------------------------------------------------------


def simulate(args, deck, text, program="ohmic", minutes=30):
    """Runs a deck and gives its messages and the signals of its first analysis."""
    folder = args.work / "decks"
    folder.mkdir(exist_ok=True)
    path, raw = folder / f"{deck}.cir", folder / f"{deck}.raw"
    path.write_text(text)
    raw.unlink(missing_ok=True)
    if program == "ohmic":
        command = [args.ohmic, "run", path.name, "-o", raw.name]
    else:
        command = [args.ngspice, "-b", "-r", raw.name, path.name]
    done = subprocess.run(
        command, cwd=folder, capture_output=True, text=True, errors="replace", timeout=60 * minutes
    )
    (folder / f"{deck}.log").write_text(done.stdout + done.stderr)
    if done.returncode or not raw.exists():
        sys.exit(f"{program} failed on {path}:\n{done.stderr[-3000:]}")
    _, names, columns = next(iter(read_plots(raw)))
    return done.stderr, dict(zip(names, columns))


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("steps", nargs="+", choices=STEPS)
    parser.add_argument("--platform", choices=PLATFORMS, default="sky130hd")
    parser.add_argument("--work", type=Path, required=True, help="folder for all files")
    parser.add_argument("--ohmic", default="target/release/ohmic")
    parser.add_argument("--ngspice", default=os.environ.get("NGSPICE", "ngspice"))
    parser.add_argument("--models", type=Path, help="folder with the model library of the PDK")
    parser.add_argument("--cells", type=Path, help="SPICE netlists of the cells, from the PDK")
    args = parser.parse_args()
    args.platform = PLATFORMS[args.platform]
    args.work = (args.work / args.platform.name).resolve()
    args.work.mkdir(parents=True, exist_ok=True)
    args.ohmic = str(Path(args.ohmic).resolve())
    for step in args.steps:
        print(f"== {step}, {args.platform.name}")
        STEPS[step](args)


STEPS = {"layout": layout}

if __name__ == "__main__":
    main()
