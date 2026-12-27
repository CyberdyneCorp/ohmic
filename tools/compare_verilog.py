#!/usr/bin/env python3
"""Compare published models in Verilog-A in Ohmic and ngspice.

Name a folder with the sources, and one with the same models compiled for ngspice,
as `ekv26.osdi` for `ekv26.va`. Neither is part of this project. Models that are
missing are left out. ngspice is a development tool only: name it with NGSPICE or
have it on PATH.

    points     one device at bias points in all regions, for some cards, sizes and
               polarities at -40, 27 and 125 degrees
    inverter   transfer curve of an inverter, and its response to a pulse
    ring       period and swing of a ring oscillator

At the bias points nothing but the model differs, because each terminal has a source.
The error of a current or of a noise density is relative to its own value, but at
least 0.1 pA and 1e-30 A^2/Hz. Currents that differ by less than `abstol` count as
equal: 1e-15 A, or 1e-12 A where ngspice finds no or a false operating point with that. That of a conductance (g) or a capacitance (c) is
relative to the largest one of the device, but at least 0.1 nS and 1e-18 F. `g own`
and `c own` are relative to their own values, at least 0.1 pS and 1e-20 F, and only
shown.

Two cases are left out, because ngspice contradicts itself in them. The noise of VBIC
and PSP103 with `m=3` is not that of three devices in parallel. The capacitances of a
reversed BSIM4 with `rgatemod=3` are not those that its currents have in `.tran`.
"""

import argparse
import itertools
import math
import os
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from pathlib import Path

from compare_bsim import Refused, worst_error
from compare_ngspice import canonical, interpolate, oscillation, read_plots
from compare_pdk import LEAST, matrix_error, merge, report, shared_error

TEMPERATURES = (-40, 27, 125)
STAGES = 11
# Shares of the supply at drain, gate, source and bulk: saturation, triode, weak
# inversion with back bias, off, accumulation, reversed, and a forward bulk diode.
MOS_POINTS = (
    (1, 1, 0, 0),
    (0.03, 1, 0, 0),
    (0.6, 0.35, 0, -0.25),
    (1, 0, 0, 0),
    (0.5, -0.8, 0, 0),
    (0, 0.7, 0.5, 0),
    (0.4, 0.9, 0, 0.3),
)
# Volts at collector, base and emitter: forward, saturation, off, reversed, high current.
BIPOLAR_POINTS = ((1.5, 0.75, 0), (0.1, 0.8, 0), (2, 0, 0), (0, 0.75, 1), (1, 0.95, 0))


@dataclass(frozen=True)
class Published:
    name: str
    file: str  # without the extension
    module: str
    pins: str
    points: tuple
    cards: tuple = ("",)
    sizes: tuple = ("",)
    polarities: tuple = (("", 1),)
    supply: float = 1.0
    define: str = ""  # macros for Ohmic, which the compiled file has already
    abstols: tuple = (1e-15, 1e-12)  # the first with which ngspice finds an operating point counts
    least_conductance: float = 1e-10  # what rounding is measured against, in siemens
    noisy: str = ""  # the pin whose noise is measured, or nothing for a model without


# With a smaller tolerance ngspice takes false operating points of these models for true:
# a gate resistor of BSIM4 has 0.7 mA then, although 23 pA leak through the gate.
LOOSE = (1e-12,)


def mos(name, file, module, supply, sizes, cards=("",), abstols=Published.abstols):
    types = (("type=1", 1), ("type=-1", -1))
    return Published(name, file, module, "dgsb", MOS_POINTS, cards, sizes, types, supply, abstols=abstols, noisy="d")


PSP_SIZES = ("l=0.13u w=0.5u", "l=1u w=10u", "l=10u w=0.3u")
JUNCTIONS = "swjuncap=3 absource=1p lssource=2u lgsource=1u abdrain=1p lsdrain=2u lgdrain=1u"
MODELS = (
    mos("EKV 2.6", "ekv26", "ekv_va", 2, ("l=0.5u w=2u", "l=1u w=10u", "l=10u w=1u")),
    mos(
        "BSIM4",
        "bsim4",
        "bsim4va",
        1.2,
        ("l=60n w=0.3u", "l=0.1u w=1u nf=4", "l=1u w=10u"),
        (
            "",
            "rdsmod=1 rgatemod=1 rsh=10 ngcon=1 xgw=0.1u nrd=1 nrs=1",
            "rgatemod=2 igcmod=1 igbmod=1 capmod=2 toxe=1.8n",
            "mobmod=2 fnoimod=0 tnoimod=1 diomod=0 capmod=1",
            "mobmod=1 capmod=0 diomod=2 permod=0 geomod=1",
        ),
        LOOSE,
    ),
    mos("PSP103", "psp103", "psp103va", 1.2, PSP_SIZES, ("", "swigate=1 swgidl=1 swimpact=1", JUNCTIONS)),
    mos("PSP103 binned", "psp103", "psp103va", 1.2, PSP_SIZES, ("swgeo=2",)),
    mos("PSP103 with charges", "psp103_nqs", "pspnqs103va", 1.2, PSP_SIZES[:2], ("swnqs=5", "swnqs=1", "swnqs=0")),
    mos("PSP103 self-heating", "psp103t", "psp103tva", 1.2, PSP_SIZES[:2], ("rtho=1e6 ctho=1e-13",)),
    Published(
        "JUNCAP200",
        "juncap200",
        "juncap200",
        "ak",
        tuple((volts, 0) for volts in (-8, -1, 0.3, 0.7, 0.9)),
        ("", "swjunexp=1", "ab=1e-10 ls=4e-5 lg=1e-5 idsatrbot=1e-10 ctatbot=1e3 cbbtbot=1e-12"),
        polarities=(("type=1", 1), ("type=-1", -1)),
        noisy="a",
    ),
    Published(
        "R3",
        "r3_cmc",
        "r3_cmc",
        "1c2t",
        ((1, 0, 0, 0), (3, 0, 1, 0), (-2, -3, 0, 0), (0.01, 1, 0, 20)),
        ("", "sw_et=0 rsh=1000 dfinf=0.01 dfw=0.1", "rsh=300 tc1=1e-3 tc2=1e-6 gth0=1e-5 cth0=1e-12 kfn=1e-20 rc=50"),
        ("l=1u w=1u", "l=20u w=2u"),
        (("type=-1", 1), ("type=1", -1)),
        noisy="1",
    ),
    Published(
        "VBIC 1.3",
        "vbic_1p3",
        "vbic13_4t",
        "cbes",
        tuple((*point, 0) for point in BIPOLAR_POINTS),
        (
            "",
            "rcx=20 rci=60 re=2 rbx=10 rbi=100 cje=10f cjc=8f tf=10p tr=1n vef=20 kfn=1e-12",
            "rcx=20 rci=60 vo=2 gamm=1e-11 hrcf=1 rs=30 cjcp=10f isp=1e-18 ikf=5m qtf=0.1 itf=10m xtf=5 vtf=2",
        ),
        polarities=(("type=1", 1), ("type=-1", -1)),
        define="define=__NGSPICE__",
        abstols=LOOSE,
        least_conductance=1e-9,  # some of its series resistors are a milliohm
        noisy="c",
    ),
    Published(
        "MOSVAR",
        "mosvar",
        "mosvar",
        "gib",
        tuple((volts, 0, 0) for volts in (-2, -0.6, 0, 0.6, 2)),
        ("", "swigate=1"),
        ("l=1u w=1u", "l=0.3u w=5u"),
        (("type=-1", 1), ("type=1", -1)),
        noisy="g",
    ),
    Published("cap_cmomi", "cap_cmomi", "cap_cmomi", "pms", ((1, 0, 0),), sizes=("", "l=21u w=9u", "l=5u w=30u m=2")),
    Published("cap_cmomf", "cap_cmomf", "cap_cmomf", "pm", ((1, 0),), sizes=("", "l=21u w=9u", "l=5u w=30u m=2")),
)


@dataclass(frozen=True)
class Case:
    """A device at a temperature, with everything but its voltages."""

    model: Published
    card: str
    size: str
    polarity: tuple
    celsius: float

    @property
    def points(self):
        scale = self.model.supply * self.polarity[1]
        return [dict(zip(self.model.pins, (scale * share for share in point))) for point in self.model.points]

    def __str__(self):
        parts = (self.model.name, self.card, self.size, self.polarity[0], f"{self.celsius} C")
        return ", ".join(part for part in parts if part)


class Bench:
    """Both programs, the models, and a folder for files."""

    def __init__(self, args, programs, folder):
        self.programs, self.folder = programs, folder
        self.sources = {path.stem: path.resolve() for path in args.sources.rglob("*.va")}
        self.compiled = {path.stem: path.resolve() for path in args.compiled.rglob("*.osdi")}

    def has(self, model):
        return model.file in self.sources and model.file in self.compiled

    def run(self, program, model, lines, celsius=27):
        """Return the plots of a deck as [{signal: values}]."""
        folder = Path(tempfile.mkdtemp(dir=self.folder))
        source, out = folder / "deck.cir", folder / "out.raw"
        load = [f'.hdl "{self.sources[model.file]}" {model.define}'] if program == "ohmic" else []
        source.write_text("\n".join(["Published model", *load, *lines, f".temp {celsius}", ".end", ""]))
        # Without `optran` ngspice takes a short transient for an operating point when
        # its iterations fail, and charges that still move spoil the currents.
        settings = [f"osdi '{self.compiled[model.file]}'", "optran 1 1 1 0 0 0", ""]
        (folder / ".spiceinit").write_text("\n".join(settings))
        path = self.programs[program]
        command = [path, "run", "-q", "-o", out, source] if program == "ohmic" else [path, "-b", "-r", out, source]
        try:
            done = subprocess.run(command, capture_output=True, text=True, timeout=300, cwd=folder)
        except subprocess.TimeoutExpired:
            raise Refused(f"{program}: no end after 300 s") from None
        plots = list(read_plots(out)) if out.exists() else []
        if not plots:
            text = [line.strip() for line in (done.stderr + done.stdout).splitlines() if "rror" in line]
            raise Refused(f"{program}: {' '.join(text[:3])[:300] or 'no results'}")
        shutil.rmtree(folder)
        return [dict(zip(map(canonical, names), columns)) for _, names, columns in plots]


def tight(least):
    return f".options reltol=1e-6 abstol={least} vntol=1e-9 gmin=1e-20"


def devices(case, copies):
    """A device for each of `copies`: its voltages, and the pin with a signal."""
    pins = case.model.pins
    # ngspice takes a parameter at an element only if the file declares it so. In some
    # files the size is not, but it can always stand in the model.
    size = " ".join(word for word in case.size.split() if not word.startswith("m="))
    multiplier = " ".join(word for word in case.size.split() if word.startswith("m="))
    lines = [f".model dut {case.model.module} {case.polarity[0]} {size} {case.card}"]
    for at, (point, excited) in enumerate(copies):
        lines.append(f"n{at} {' '.join(f'{pin}{at}' for pin in pins)} dut {multiplier}")
        lines += [f"v{pin}{at} {pin}{at} 0 dc {point[pin]:.12g} ac {int(pin == excited)}" for pin in pins]
    return lines


def solve(bench, program, case, options, analysis, copies):
    """The complex currents into the terminals of each copy, as [{pin: current}].

    Each copy has a circuit of its own in ngspice, which does not always find the operating
    point of many compiled models together.
    """
    together = len(copies) if program == "ohmic" else 1
    found = []
    for first in range(0, len(copies), together):
        some = copies[first : first + together]
        plots = bench.run(program, case.model, [options, analysis, *devices(case, some)], case.celsius)
        signals = plots[-1] if analysis == ".op" else next(plot for plot in plots if "frequency" in plot)
        found += [{pin: -signals[f"i(v{pin}{at})"][0] for pin in case.model.pins} for at in range(len(some))]
    return found


def currents(bench, program, case, options):
    found = solve(bench, program, case, options, ".op", [(point, None) for point in case.points])
    return [{f"i({pin})": value for pin, value in row.items()} for row in found]


def admittances(bench, program, case, options):
    """Conductances and capacitances, as currents into the terminals per volt."""
    frequency, pins = 1 / (2 * math.pi), case.model.pins
    copies = [(point, pin) for point in case.points for pin in pins]
    found = iter(solve(bench, program, case, options, f".ac lin 1 {frequency:.17g} {frequency:.17g}", copies))
    rows = []
    for _ in case.points:
        row = {}
        for excited in pins:
            for pin, value in next(found).items():
                row[f"g({pin},{excited})"] = value.real
                row[f"c({pin},{excited})"] = value.imag if pin == excited else -value.imag
        rows.append(row)
    return rows


def noises(bench, program, case, options):
    """Noise density of the current at one pin at 1 kHz and 1 GHz, in A^2/Hz."""
    pin = case.model.noisy
    rows = []
    for point in case.points:
        lines = [options, *devices(case, [(point, pin)]), f"h1 out 0 v{pin}0 1", f".noise v(out) v{pin}0 lin 2 1k 1g"]
        plots = bench.run(program, case.model, lines, case.celsius)
        values = next(plot["onoise_spectrum"] for plot in plots if "onoise_spectrum" in plot)
        rows.append({f"n({pin}) {f}": abs(value) ** 2 for f, value in zip(("1k", "1g"), values)})
    return rows


def measured(bench, measure, case):
    """The values of both programs, with the smallest tolerance at which ngspice finds them."""
    for least in case.model.abstols:
        try:
            theirs = measure(bench, "ngspice", case, tight(least))
        except Refused:
            if least == case.model.abstols[-1]:
                raise
            continue
        ours = measure(bench, "ohmic", case, tight(least))
        return ours, [ignore_rounding(*rows, least) for rows in zip(ours, theirs)]
    raise AssertionError("one of them returns")


def ignore_rounding(ours, theirs, least):
    """Take currents for equal that differ by less than the tolerance of ngspice."""
    return {
        name: ours[name] if name[0] == "i" and abs(value - ours[name]) < least else value
        for name, value in theirs.items()
    }


def compare_case(bench, case):
    """Return {kind: (error, where)} for a device at all bias points."""
    errors, refused = {}, []
    for measure in (currents, admittances, noises):
        if measure is noises and not case.model.noisy:
            continue
        try:
            ours, theirs = measured(bench, measure, case)
        except Refused as reason:
            refused.append(f"{case}: {measure.__name__}: {reason}")
            continue
        found = worst_error(ours, theirs)
        if measure is admittances:
            errors |= matrix_error(ours, theirs, {"g": case.model.least_conductance, "c": LEAST["c"]})
            found = {f"{kind} own": error for kind, error in found.items()}
        errors |= found
    return {kind: (error, f"{where}, {case}") for kind, (error, where) in errors.items()}, refused


def compare_points(bench, model, pool):
    keys = itertools.product(model.cards, model.sizes, model.polarities, TEMPERATURES)
    cases = [Case(model, *key) for key in keys]
    found = list(pool.map(lambda case: compare_case(bench, case), cases))
    order = {}
    for kind, error in merge(errors for errors, _ in found).items():
        order[kind] = error
    return order, [text for _, refused in found for text in refused], f"{len(cases)} devices"


def inverter(name, inp, out, load):
    lines = [f"n{kind}{name} {out} {inp} {rail} {rail} {kind}mos" for kind, rail in zip("np", ("0", "vdd"))]
    return [*lines, f"c{name} {out} 0 {load}"]


def cards(model):
    widths = zip("np", ("1u", "2u"), model.polarities)
    return [f".model {kind}mos {model.module} {text} l=0.5u w={w} {model.cards[0]}" for kind, w, (text, _) in widths]


def both(bench, model, lines):
    return [bench.run(program, model, [*cards(model), f"vdd vdd 0 {model.supply}", *lines]) for program in ("ohmic", "ngspice")]


def compare_inverter(bench, model, _):
    supply = model.supply
    sweep = [f"vin in 0 0", f".dc vin 0 {supply} {supply / 100:.12g}", ".options reltol=1e-6"]
    ours, theirs = (plots[0] for plots in both(bench, model, [*inverter(1, "in", "out", "10f"), *sweep]))
    axis = next(name for name in ours if "sweep" in name)
    theirs = theirs | {axis: next(values for name, values in theirs.items() if "sweep" in name)}
    pulse = [f"vin in 0 pulse(0 {supply} 0.2n 50p 50p 0.95n 2n)", ".options reltol=1e-5", ".tran 1p 4n 0 0.5p"]
    waves = (plots[-1] for plots in both(bench, model, [*inverter(1, "in", "out", "10f"), *pulse]))
    errors = {"v": shared_error(ours, theirs, axis, ["v(out)"]), "i": shared_error(ours, theirs, axis, ["i(vdd)"])}
    # Before the first edge nothing changes, but in ngspice PSP103 with charges leaves its
    # operating point by a third of a volt in the first step, and comes back.
    late = [{name: values[first_after(plot["time"], 0.19e-9) :] for name, values in plot.items()} for plot in waves]
    return errors | {"pulse": shared_error(*late, "time", ["v(out)"])}, [], ""


def first_after(times, start):
    return next(at for at, time in enumerate(times) if time >= start)


def compare_ring(bench, model, _):
    lines = [line for k in range(STAGES) for line in inverter(k, f"n{k}", f"n{(k + 1) % STAGES}", "1f")]
    lines += [".ic v(n0)=0", ".options reltol=1e-4", ".tran 2p 40n 0 5p"]
    waves = [oscillation(plots[-1]["time"], plots[-1]["v(n0)"]) for plots in both(bench, model, lines)]
    if None in waves:
        raise Refused("no oscillation")
    (f, swing, _), (f0, swing0, _) = waves
    return {"period": (abs(f0 / f - 1), f"{1e12 / f0:.3f} ps"), "swing": (abs(swing / swing0 - 1), "n0")}, [], ""


PARTS = {"points": compare_points, "inverter": compare_inverter, "ring": compare_ring}


def fits(part, model):
    return part == "points" or model.pins == "dgsb"


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("sources", type=Path, help="folder with the models in Verilog-A")
    parser.add_argument("compiled", type=Path, help="folder with the .osdi files")
    parser.add_argument("--ohmic", default="target/release/ohmic")
    parser.add_argument("--only", choices=PARTS, action="append", help="only these parts")
    parser.add_argument("--model", action="append", help="only models with this in their name")
    parser.add_argument("--limit", type=float, default=1e-3, help="largest error (default %(default)s)")
    parser.add_argument("--jobs", type=int, default=4)
    args = parser.parse_args()
    ngspice = os.environ.get("NGSPICE") or shutil.which("ngspice")
    if not ngspice:
        sys.exit("ngspice is not installed: set NGSPICE")
    failed = 0
    with tempfile.TemporaryDirectory() as folder, ThreadPoolExecutor(args.jobs) as pool:
        bench = Bench(args, {"ohmic": str(Path(args.ohmic).resolve()), "ngspice": ngspice}, folder)
        wanted = [name.lower() for name in args.model or [""]]
        models = [model for model in MODELS if any(name in model.name.lower() for name in wanted) and bench.has(model)]
        if not models:
            sys.exit("no model is in both folders")
        for part, model in itertools.product(args.only or PARTS, models):
            if not fits(part, model):
                continue
            try:
                errors, refused, count = PARTS[part](bench, model, pool)
            except Refused as reason:
                errors, refused, count = {}, [str(reason)], ""
            print(f"      {model.name} {part} {count}", flush=True)
            failed += not report(model.name, errors, args.limit)
            for text in refused:
                failed += 1
                print(f"FAIL  {text}", flush=True)
    print(f"{failed} failed")
    sys.exit(bool(failed))


if __name__ == "__main__":
    main()
