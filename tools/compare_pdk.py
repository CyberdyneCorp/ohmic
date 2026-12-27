#!/usr/bin/env python3
"""Compare the transistors of an installed open PDK in Ohmic and ngspice.

Name the folder of a PDK, which is not part of this project: `sky130A` of
SkyWater SKY130 or `gf180mcuD` of GlobalFoundries GF180MCU, as open_pdks
installs them, or `ihp-sg13g2` of the IHP Open PDK. Its model library is used as it
is. ngspice is a development tool only: name it with NGSPICE or have it on PATH.

The models of IHP are in Verilog-A. Ohmic reads their source. ngspice needs them
compiled in `libs.tech/ngspice/osdi`, by the script of the PDK for this.

    bins       one transistor of each bin at the typical corner and 27 degrees, or, if
               one card is for all sizes, of a grid of sizes
    fingers    some of these sizes four times as wide, with four fingers
    corners    some of these sizes at every corner, at -40, 27 and 125 degrees
    curves     output curves of one transistor of each type, as a `.dc` sweep
    inverter   transfer curve, and the response to a pulse
    ring       period and swing of a ring oscillator
    load       time to read the library and solve one, and a thousand, transistors

For single transistors nothing but the model differs, because each terminal has
a source. The error of a current or of the noise of the drain current is relative
to its own value, but at least 0.1 pA and 1e-30 A^2/Hz. That of a conductance (g)
or a capacitance (c) is relative to the largest one of the transistor, but at least
0.1 nS and 1e-18 F. `g own` and `c own` are relative to their own values, at least
0.1 pS and 1e-20 F. They are only shown: ngspice does not take the exact
derivatives, which makes the small ones differ.
"""

import argparse
import itertools
import math
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from pathlib import Path

from compare_bsim import PINS, Refused, worst_error
from compare_ngspice import canonical, interpolate, oscillation, read_plots

TIGHT = ".options reltol=1e-6 abstol=1e-16 vntol=1e-10 gmin=1e-20"
# With smaller tolerances ngspice finds no operating point for some compiled models.
LESS_TIGHT = ".options reltol=1e-6 abstol=1e-12 vntol=1e-8 gmin=1e-20"
TEMPERATURES = (-40, 27, 125)
LEAST = {"g": 1e-10, "c": 1e-18}
DIFFUSION = 0.29  # length of source and drain in micrometres
STAGES = 11


@dataclass(frozen=True)
class Pdk:
    name: str
    library: str  # below the folder of the PDK
    include: str  # a file that goes before the library, or nothing
    cards: str  # the file with the bins of a device at the typical corner
    corners: tuple  # the typical one first
    devices: dict  # subcircuit by polarity
    supply: float
    unit: str  # what turns micrometres into the sizes that the library takes
    inverter: tuple  # length, then the widths of both transistors, in micrometres
    sizes: tuple = ()  # lengths and widths, where the models have no bins
    fingers: str = "nf"  # the parameter for the number of fingers
    source: str = ""  # models in Verilog-A
    compiled: str = ""  # the same for ngspice


PDKS = (
    Pdk(
        "SKY130",
        "libs.tech/ngspice/sky130.lib.spice",
        "",
        "libs.ref/sky130_fd_pr/spice/{device}__tt.pm3.spice",
        ("tt", "ss", "ff", "sf", "fs"),
        {"n": "sky130_fd_pr__nfet_01v8", "p": "sky130_fd_pr__pfet_01v8"},
        1.8,
        "",  # the library sets `.option scale=1u`
        (0.15, 0.65, 1.0),
    ),
    Pdk(
        "GF180MCU",
        "libs.tech/ngspice/sm141064.ngspice",
        "libs.tech/ngspice/design.ngspice",
        "libs.tech/ngspice/sm141064.ngspice",
        ("typical", "ss", "ff", "sf", "fs"),
        {"n": "nfet_03v3", "p": "pfet_03v3"},
        3.3,
        "u",
        (0.28, 0.85, 1.7),
    ),
    Pdk(
        "SG13G2",
        "libs.tech/ngspice/models/cornerMOSlv.lib",
        "",
        "",
        ("mos_tt", "mos_ss", "mos_ff", "mos_sf", "mos_fs"),
        {"n": "sg13_lv_nmos", "p": "sg13_lv_pmos"},
        1.2,
        "u",
        (0.13, 0.74, 1.12),
        ((0.13, 0.2, 0.5, 2, 10), (0.15, 0.35, 1, 3, 10)),
        "ng",
        "libs.tech/verilog-a/psp103/psp103.va",
        "libs.tech/ngspice/osdi/psp103.osdi",
    ),
    Pdk(
        "SG13G2, 3.3 V",
        "libs.tech/ngspice/models/cornerMOShv.lib",
        "",
        "",
        ("mos_tt", "mos_ss", "mos_ff", "mos_sf", "mos_fs"),
        {"n": "sg13_hv_nmos", "p": "sg13_hv_pmos"},
        3.3,
        "u",
        (0.45, 1, 2),
        ((0.45, 0.7, 2, 10), (0.3, 1, 3, 10)),
        "ng",
        "libs.tech/verilog-a/psp103/psp103.va",
        "libs.tech/ngspice/osdi/psp103.osdi",
    ),
)


class Bench:
    """A PDK, both programs, and a folder for their files."""

    def __init__(self, pdk, root, programs, folder):
        self.pdk, self.root, self.programs, self.folder = pdk, root, programs, folder

    @property
    def tight(self):
        return LESS_TIGHT if self.pdk.compiled else TIGHT

    def deck(self, program, corner, lines, temperature=27, title="PDK"):
        head = [title]
        if self.pdk.source and program == "ohmic":
            head.append(f'.hdl "{self.root / self.pdk.source}"')
        if self.pdk.include:
            head.append(f'.include "{self.root / self.pdk.include}"')
        head.append(f'.lib "{self.root / self.pdk.library}" {corner}')
        head.append(".option wnflag=1")  # the default of ngspice with `ngbehavior=hsa`
        return "\n".join([*head, *lines, f".temp {temperature}", ".end", ""])

    def run(self, program, deck):
        """Return the plots of a deck as [{signal: values}] and the seconds it took."""
        folder = Path(tempfile.mkdtemp(dir=self.folder))
        source, out = folder / "deck.cir", folder / "out.raw"
        source.write_text(deck)
        # What the PDKs advise for ngspice.
        settings = ["set ngbehavior=hsa", "set skywaterpdk", "set ng_nomodcheck"]
        if self.pdk.compiled:
            # Without `optran` ngspice takes a short transient for an operating point when
            # its iterations fail, and charges that still move spoil the currents.
            settings = [f"osdi '{self.root / self.pdk.compiled}'", "optran 1 1 1 0 0 0"]
        (folder / ".spiceinit").write_text("\n".join([*settings, ""]))
        path = self.programs[program]
        command = [path, "run", "-q", "-o", out, source] if program == "ohmic" else [path, "-b", "-r", out, source]
        start = time.perf_counter()
        done = subprocess.run(command, capture_output=True, text=True, timeout=1800, cwd=folder)
        seconds = time.perf_counter() - start
        plots = list(read_plots(out)) if out.exists() else []
        if not plots:
            text = [line.strip() for line in (done.stderr + done.stdout).splitlines() if "rror" in line]
            raise Refused(f"{program}: {' '.join(text[:3])[:300] or 'no results'}")
        shutil.rmtree(folder)
        return [dict(zip(map(canonical, names), columns)) for _, names, columns in plots], seconds

    def transistor(self, name, polarity, length, width, fingers=1):
        unit = self.pdk.unit
        area = f"{DIFFUSION * width:.6g}{'p' if unit else ''}"
        edge = f"{2 * (DIFFUSION + width):.6g}{unit}"
        size = f"l={length:.6g}{unit} w={width:.6g}{unit} ad={area} as={area} pd={edge} ps={edge}"
        size += f" {self.pdk.fingers}={fingers}" if fingers > 1 else ""
        return f"x{name} {{}} {{}} {{}} {{}} {self.pdk.devices[polarity]} {size}"

    def bins(self, polarity):
        """The middle of each bin in micrometres, as the cards of the typical corner give them."""
        if self.pdk.sizes:
            return sorted(itertools.product(*self.pdk.sizes))
        device = self.pdk.devices[polarity]
        wanted = re.compile(rf"\.model\s+{re.escape(device)}(__model)?\.\d+\s", re.I)
        text = (self.root / self.pdk.cards.format(device=device)).read_text(errors="replace")
        sizes = set()
        for card in re.split(r"(?im)^(?=\s*\.(?:model|ends)\b)", text):
            edges = [re.search(rf"\b{name}\s*=\s*'?([-+.\de]+)", card, re.I) for name in EDGES]
            if wanted.match(card.lstrip()) and None not in edges:
                l0, l1, w0, w1 = (float(edge[1]) * 1e6 for edge in edges)
                sizes.add((round(math.sqrt(l0 * l1), 4), round(math.sqrt(w0 * w1), 4)))
        return sorted(sizes)


EDGES = ("lmin", "lmax", "wmin", "wmax")


def bias_points(polarity, supply):
    """Voltages (d, g, s, b): saturation, triode, weak inversion with back bias, off, and reverse."""
    points = ((1, 1, 0, 0), (0.03, 1, 0, 0), (0.6, 0.35, 0, -0.25), (1, 0, 0, 0), (0, 0.7, 0.5, 0))
    sign = 1 if polarity == "n" else -1
    return [dict(zip(PINS, (sign * supply * share for share in point))) for point in points]


def sources(at, point, excited=None):
    return [f"v{pin}{at} {pin}{at} 0 dc {point[pin]:.12g} ac {int(pin == excited)}" for pin in PINS]


def single_transistors(bench, corner, temperature, polarity, sizes):
    """Return {kind: (error, where)} for the transistors of these sizes at all bias points."""
    cases = [(size, point) for size in sizes for point in bias_points(polarity, bench.pdk.supply)]
    errors = {}
    for measure in (currents, admittances, noises):
        ours, theirs = (measure(bench, name, corner, temperature, polarity, cases) for name in ("ohmic", "ngspice"))
        found = worst_error(ours, theirs)
        if measure is admittances:
            errors |= matrix_error(ours, theirs)
            found = {f"{kind} own": error for kind, error in found.items()}
        errors |= found
    return errors


def matrix_error(ours, theirs, least=LEAST):
    """The largest difference of a conductance and a capacitance, over the largest of the transistor."""
    worst = {}
    for at, (own, reference) in enumerate(zip(ours, theirs)):
        for kind, smallest in least.items():
            names = [name for name in reference if name[0] == kind]
            size = max(smallest, *(abs(reference[name]) for name in names))
            found = max((abs(own[name] - reference[name]) / size, f"{name} row {at + 1}") for name in names)
            worst[kind] = max(worst.get(kind, (0.0, "")), found)
    return worst


def place(bench, at, polarity, size):
    return bench.transistor(at, polarity, *size).format(*(f"{pin}{at}" for pin in PINS))


def currents(bench, program, corner, temperature, polarity, cases):
    lines = [bench.tight, ".op"]
    for at, (size, point) in enumerate(cases):
        lines += [place(bench, at, polarity, size), *sources(at, point)]
    [signals], _ = bench.run(program, bench.deck(program, corner, lines, temperature))
    return [{f"i({pin})": -signals[f"i(v{pin}{at})"][0] for pin in PINS} for at in range(len(cases))]


def admittances(bench, program, corner, temperature, polarity, cases):
    """Conductances and capacitances, as currents into the terminals per volt."""
    frequency = 1 / (2 * math.pi)
    lines = [bench.tight, f".ac lin 1 {frequency:.17g} {frequency:.17g}"]
    copies = [(size, point, pin) for size, point in cases for pin in PINS]
    for at, (size, point, excited) in enumerate(copies):
        lines += [place(bench, at, polarity, size), *sources(at, point, excited)]
    plots, _ = bench.run(program, bench.deck(program, corner, lines, temperature))
    signals = next(plot for plot in plots if "frequency" in plot)
    rows = []
    for at in range(len(cases)):
        row = {}
        for column, excited in enumerate(PINS):
            for pin in PINS:
                value = -signals[f"i(v{pin}{4 * at + column})"][0]
                row[f"g({pin},{excited})"] = value.real
                row[f"c({pin},{excited})"] = value.imag if pin == excited else -value.imag
        rows.append(row)
    return rows


def noises(bench, program, corner, temperature, polarity, cases):
    """Noise density of the drain current at 1 kHz and 1 GHz, in A^2/Hz."""
    lines = [bench.tight]
    for at, (size, point) in enumerate(cases):
        lines += [place(bench, at, polarity, size), *sources(at, point, "g"), f"h{at} out{at} 0 vd{at} 1"]
        lines.append(f".noise v(out{at}) vg{at} lin 2 1k 1g")
    plots, _ = bench.run(program, bench.deck(program, corner, lines, temperature))
    densities = [plot["onoise_spectrum"] for plot in plots if "onoise_spectrum" in plot]
    if program == "ngspice":  # which starts with the last analysis of a deck
        densities.reverse()
    return [{f"n(d) {f}": abs(value) ** 2 for f, value in zip(("1k", "1g"), values)} for values in densities]


def spread(items, count):
    """About `count` of the items, evenly spread, with both ends."""
    if len(items) <= count:
        return items
    return [items[round(k * (len(items) - 1) / (count - 1))] for k in range(count)]


def split(bench, sizes):
    """What one circuit can hold: ngspice does not solve many compiled models together."""
    at_once = 1 if bench.pdk.compiled else 30
    return [sizes[k : k + at_once] for k in range(0, len(sizes), at_once)]


def compare_bins(bench):
    for polarity in bench.pdk.devices:
        sizes = bench.bins(polarity)
        parts = split(bench, sizes)
        kind = "sizes" if bench.pdk.sizes else "bins"
        yield f"{polarity} {len(sizes)} {kind}", [
            lambda part=part: single_transistors(bench, bench.pdk.corners[0], 27, polarity, part) for part in parts
        ]


def compare_fingers(bench):
    for polarity in bench.pdk.devices:
        sizes = [(length, 4 * width, 4) for length, width in spread(bench.bins(polarity), 12)]
        yield f"{polarity} 4 fingers", [
            lambda part=part, polarity=polarity: single_transistors(bench, bench.pdk.corners[0], 27, polarity, part)
            for part in split(bench, sizes)
        ]


def compare_corners(bench):
    for polarity in bench.pdk.devices:
        sizes = spread(bench.bins(polarity), 6)
        for corner in bench.pdk.corners:
            yield f"{polarity} {corner}", [
                lambda corner=corner, celsius=celsius, part=part: single_transistors(
                    bench, corner, celsius, polarity, part
                )
                for celsius in TEMPERATURES
                for part in split(bench, sizes)
            ]


def shared_error(ours, theirs, axis, names):
    """The largest difference of a signal at equal places, over the range of the signal."""
    worst = (0.0, "")
    for name in names:
        size = max(map(abs, theirs[name]))
        for x, value in zip(ours[axis], ours[name]):
            error = abs(value - interpolate(theirs[axis], theirs[name], x)) / size
            worst = max(worst, (error, f"{name} at {x:.3e}"))
    return worst


def both(bench, lines, corner=None):
    corner = corner or bench.pdk.corners[0]
    return [bench.run(program, bench.deck(program, corner, lines)) for program in ("ohmic", "ngspice")]


def curves(bench, polarity):
    """Every point of the output curves, relative to its own current."""
    sign, supply = (1 if polarity == "n" else -1), bench.pdk.supply
    length, *widths = bench.pdk.inverter
    device = bench.transistor(1, polarity, length, widths[polarity == "p"]).format("d", "g", 0, 0)
    sweep = f".dc vd 0 {sign * supply} {sign * supply / 60:.12g} vg 0 {sign * supply} {sign * supply / 6:.12g}"
    found = [plots[0]["i(vd)"] for plots, _ in both(bench, [TIGHT, device, "vd d 0 0", "vg g 0 0", sweep])]
    return worst_error(*([{"i(d)": value} for value in values] for values in found))


def compare_curves(bench):
    for polarity in bench.pdk.devices:
        yield f"{polarity} output curves", [lambda polarity=polarity: curves(bench, polarity)]


def inverter(bench, name, inp, out, load=""):
    """An inverter with a load of its own."""
    length, *widths = bench.pdk.inverter
    lines = []
    for polarity, width, rail in zip("np", widths, ("0", "vdd")):
        device = bench.transistor(f"{polarity}{name}", polarity, length, width)
        lines.append(device.format(out, inp, rail, rail))
    return lines + ([f"c{name} {out} 0 {load}"] if load else [])


def transfer(bench):
    supply = bench.pdk.supply
    lines = inverter(bench, 1, "in", "out")
    lines += [f"vdd vdd 0 {supply}", "vin in 0 0", f".dc vin 0 {supply} {supply / 180:.12g}"]
    ours, theirs = (plots[0] for plots, _ in both(bench, lines))
    axis = next(name for name in ours if "sweep" in name)
    theirs = theirs | {axis: next(values for name, values in theirs.items() if "sweep" in name)}
    return {"v": shared_error(ours, theirs, axis, ["v(out)"]), "i": shared_error(ours, theirs, axis, ["i(vdd)"])}


def response(bench):
    supply = bench.pdk.supply
    lines = inverter(bench, 1, "in", "out", "5f")
    lines += [f"vdd vdd 0 {supply}", f"vin in 0 pulse(0 {supply} 0.2n 50p 50p 0.95n 2n)"]
    lines += [".options reltol=1e-5", ".tran 1p 4n 0 2p"]
    ours, theirs = (plots[-1] for plots, _ in both(bench, lines))
    return {"v": shared_error(ours, theirs, "time", ["v(out)"])}


def compare_inverter(bench):
    yield "inverter transfer curve", [lambda: transfer(bench)]
    yield "inverter pulse response", [lambda: response(bench)]


def ring(bench, corner):
    """Period and swing, relative to those of ngspice."""
    lines = [line for k in range(STAGES) for line in inverter(bench, k, f"n{k}", f"n{(k + 1) % STAGES}", "1f")]
    lines += [f"vdd vdd 0 {bench.pdk.supply}", ".ic v(n0)=0", ".options reltol=1e-4", ".tran 1p 25n 0 5p"]
    found = both(bench, lines, corner)
    waves = [oscillation(plots[-1]["time"], plots[-1]["v(n0)"]) for plots, _ in found]
    if None in waves:
        raise Refused("no oscillation")
    (f, swing, _), (f0, swing0, _) = waves
    times = " and ".join(f"{seconds:.1f} s" for _, seconds in found)
    return {"period": (abs(f0 / f - 1), f"{1e12 / f0:.3f} ps, {times}"), "swing": (abs(swing / swing0 - 1), "n0")}


def compare_ring(bench):
    for corner in bench.pdk.corners:
        yield f"ring oscillator {corner}", [lambda corner=corner: ring(bench, corner)]


def load_time(bench, count):
    length, width, _ = bench.pdk.inverter
    supply = bench.pdk.supply
    lines = [bench.transistor(k, "n", length, width).format("d", "g", 0, 0) for k in range(count)]
    found = both(bench, [*lines, f"vd d 0 {supply}", f"vg g 0 {supply}", ".op"])
    ours, theirs = (plots[0]["i(vd)"][0] for plots, _ in found)
    times = " and ".join(f"{seconds:.2f} s" for _, seconds in found)
    return {"i": (abs(ours / theirs - 1), f"Ohmic and ngspice took {times}")}


def compare_load(bench):
    for count in (1, 1000):
        yield f"library with {count} transistors", [lambda count=count: load_time(bench, count)]


PARTS = {
    "bins": compare_bins,
    "fingers": compare_fingers,
    "corners": compare_corners,
    "curves": compare_curves,
    "inverter": compare_inverter,
    "ring": compare_ring,
    "load": compare_load,
}


def merge(found):
    """The largest error of each kind."""
    worst = {}
    for errors in found:
        for kind, error in errors.items():
            worst[kind] = max(worst.get(kind, (0.0, "")), error)
    return worst


def report(name, errors, limit):
    good = True
    for kind, (error, where) in errors.items():
        is_shown_only = kind.endswith(" own")
        fits = error <= limit
        good &= fits or is_shown_only
        verdict = "    " if is_shown_only else "ok  " if fits else "FAIL"
        print(f"{verdict}  {name:28} {kind:6}  {error:.1e}  {where}", flush=True)
    return good


def find_libraries(root):
    found = [pdk for pdk in PDKS if (root / pdk.library).exists()]
    if found:
        return found
    names = ", ".join(pdk.library for pdk in PDKS)
    sys.exit(f"{root} is not the folder of a known PDK: it has none of {names}")


def compare(bench, parts, jobs, limit):
    """Compare one library. Returns how much failed."""
    failed = 0
    for part in parts:
        # Times mean something only when nothing else runs.
        with ThreadPoolExecutor(1 if part in ("ring", "load") else jobs) as pool:
            for name, tasks in PARTS[part](bench):
                try:
                    found = merge(pool.map(lambda task: task(), tasks))
                    failed += not report(name, found, limit)
                except Refused as reason:
                    failed += 1
                    print(f"FAIL  {name:28} {reason}", flush=True)
    return failed


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("pdk", type=Path, help="the folder of the PDK, such as ~/pdk/sky130A")
    parser.add_argument("--ohmic", required=True)
    parser.add_argument("--only", nargs="+", choices=PARTS, default=list(PARTS), help="what to compare")
    parser.add_argument("--limit", type=float, default=1e-2, help="largest error (%(default)s)")
    parser.add_argument("--jobs", type=int, default=4)
    args = parser.parse_args()
    ngspice = shutil.which(os.environ.get("NGSPICE") or "ngspice")
    if not ngspice:
        print("ngspice was not found; set NGSPICE", file=sys.stderr)
        return 2
    root = args.pdk.resolve()
    programs = {"ohmic": str(Path(args.ohmic).resolve()), "ngspice": str(Path(ngspice).resolve())}
    failed = 0
    with tempfile.TemporaryDirectory() as folder:
        for pdk in find_libraries(root):
            print(pdk.name)
            failed += compare(Bench(pdk, root, programs, folder), args.only, args.jobs, args.limit)
    print(f"{failed} failed")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
