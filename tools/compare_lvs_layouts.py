#!/usr/bin/env python3
"""Compare `ohmic lvs` on drawn layouts with Netgen after Magic, with KLayout, and with the right answer.

Small circuits are drawn in SKY130, GF180MCU and IHP SG13G2, most of them with one mistake in the layout or in the
schematic. What a layout is connected to follows from the plan it was drawn by, so the right verdict is known without
any of the programs. Netgen, Magic and KLayout run with the files of the process kits.

    tools/compare_lvs_layouts.py --ohmic target/release/ohmic --work DIR --sky130 .../sky130A --gf180mcu .../gf180mcuD \\
        --sg13g2 .../ihp-sg13g2 --magic magic --netgen netgen --klayout klayout --cases 600

Prints every case in which a program is wrong, and a table. The exit code is 1 if Ohmic accepts a wrong layout,
refuses a right one, or stops without an answer. Magic 8.3.411 and KLayout 0.29 are the oldest versions that the kits allow.
"""

import argparse
import collections
import concurrent.futures
import copy
import dataclasses
import functools
import json
import pathlib
import random
import shutil
import sys

sys.path.insert(0, str(pathlib.Path(__file__).parent / "lvs_layouts"))
import cells
import circuits
import draw
import gds
import mistakes
import programs
import special
import truth


def arguments():
    parser = argparse.ArgumentParser(description=__doc__.partition("\n")[0])
    parser.add_argument("--ohmic", default="target/release/ohmic")
    for name in ("magic", "netgen", "klayout"):
        parser.add_argument(f"--{name}", default=shutil.which(name))
    for name in ("sky130", "gf180mcu", "sg13g2"):
        parser.add_argument(f"--{name}", type=pathlib.Path, help="folder of the kit that holds libs.tech")
    parser.add_argument("--work", type=pathlib.Path, required=True, help="folder for the files of the cases")
    parser.add_argument("--what", choices=MAKERS, default="drawn", help="drawn circuits, special cases, or cells of the kits")
    parser.add_argument("--mistakes", action="store_true", help="put a mistake into each cell of `--what cells`")
    parser.add_argument("--cases", type=int, default=300)
    parser.add_argument("--first", type=int, default=0, help="number of the first case")
    parser.add_argument("--jobs", type=int, default=3)
    parser.add_argument("--only-ohmic", action="store_true", help="compare with the right answer alone")
    options = parser.parse_args()
    if not (options.sky130 or options.gf180mcu or options.sg13g2):
        parser.error("give the folder of at least one kit: --sky130, --gf180mcu or --sg13g2")
    if not options.only_ohmic and not (options.magic and options.netgen and options.klayout):
        parser.error("give --magic, --netgen and --klayout, or --only-ohmic")
    return options


def make(number, names):
    """Case `number`: what was done, the plan of the layout, and the schematic. Depends on nothing but the number."""
    dice = random.Random(number)
    process = draw.PROCESSES[names[number % len(names)]]
    known = circuits.designs() + (circuits.capacitors() if process.capacitor else [])
    clean = number < len(known) * len(names)
    design = known[number // len(names)] if clean else dice.choice(known)
    circuits.scaled(design, process.name)
    if clean:
        return "none", "no mistake", draw.Plan(process, design), design
    kinds = mistakes.CIRCUIT + mistakes.DRAWN
    kind = kinds[number // len(names) % len(kinds)]
    while True:
        layout, schematic = copy.deepcopy(design), copy.deepcopy(design)
        if kind in mistakes.DRAWN:
            plan = draw.Plan(process, layout)
            return kind.__name__, kind(dice, plan), plan, schematic
        in_schematic = dice.random() < 0.3
        text = kind(dice, schematic if in_schematic else layout)
        if text:
            return kind.__name__, ("schematic: " if in_schematic else "") + text, draw.Plan(process, layout), schematic
        design = circuits.scaled(dice.choice(known), process.name)


@dataclasses.dataclass
class Case:
    """A layout and a schematic that the programs compare."""

    process: str
    library: gds.Library
    top: str
    write: object            # (path, whether devices are subcircuits) -> writes the schematic
    about: dict              # what was done, and the right verdict if it is known
    substrate: str = "vss"


def drawn_case(number, options, kits):
    kind, text, plan, schematic = make(number, list(kits))
    kit, process = kits[plan.process.name], plan.process
    is_same = truth.same(plan.circuit(), schematic.circuit(process))
    write = lambda path, style: programs.write_schematic(path, schematic, process, kit, style)
    return Case(process.name, plan.library(), plan.design.name, write, {
        "kind": kind, "text": text, "right": programs.MATCH if is_same else programs.DIFFER})


def special_case(number, options, kits):
    known = special.all_cases()
    if number >= len(known):
        return None
    case = known[number]

    def write(path, style):
        if case.schematic is None:
            return programs.write_schematic(path, case.design, draw.PROCESSES[case.process], kits[case.process], style)
        path.write_text(case.schematic if style == "x" else special.as_elements(case.schematic))
        return path

    return Case(case.process, case.library, case.design.name, write,
                {"kind": case.name, "text": case.note, "right": case.right})


@functools.cache
def library_of(process, kit):
    """Layout and schematics of the cells of a kit."""
    layout, netlist, prefix, substrate = cells.LIBRARIES[process]
    folder = kit.root / "libs.ref"
    known, _ = cells.schematics(folder / netlist, prefix, kit.is_micron)
    return gds.Library.read(folder / layout), known, substrate


def cell_case(number, options, kits):
    """Without `--mistakes` each cell in turn, and with it a cell with a mistake."""
    everything = [(process, name) for process, kit in kits.items() for name in sorted(library_of(process, kit)[1])]
    dice = random.Random(number)
    if number >= len(everything) and not options.mistakes:
        return None
    process, name = dice.choice(everything) if options.mistakes else everything[number]
    kit = kits[process]
    layout, known, substrate = library_of(process, kit)
    library, cell = layout.only(name), known[name].copy()
    text, kind = "no mistake", "none"
    if options.mistakes:
        text = None
        while text is None:
            mistake = dice.choice(cells.MISTAKES)
            text, kind = mistake(dice, process, library.cells[name], cell), mistake.__name__
    unit = lambda style: "" if kit.is_micron and style == "x" else "u"
    write = lambda path, style: cell.write(path, style.upper(), unit(style))
    return Case(process, library, name, write, {"kind": kind, "text": text}, substrate)


MAKERS = {"drawn": drawn_case, "special": special_case, "cells": cell_case}


def check(number, options, kits, runner):
    case = MAKERS[options.what](number, options, kits)
    if case is None:
        return None
    kit = kits[case.process]
    folder = options.work / f"case{number:05}"
    shutil.rmtree(folder, ignore_errors=True)
    folder.mkdir(parents=True)
    layout = folder / "layout.gds"
    case.library.write(layout)
    devices = case.write(folder / "schematic.spice", "x")
    result = {"case": number, "process": case.process, "circuit": case.top, **case.about}
    result["ohmic"] = runner.check_ohmic(folder, case.process, layout, devices, case.top)
    result["ohmic_warns"] = "warning" in (folder / "ohmic.log").read_text(errors="replace")
    if not options.only_ohmic:
        elements = case.write(folder / "elements.spice", "m")
        result["netgen"] = runner.check_netgen(folder, kit, layout, devices, case.top)
        result["klayout"] = runner.check_klayout(folder, kit, layout, elements, case.top, case.substrate)
        # Where nobody knows better, the two other programs decide if they agree.
        if "right" not in result and result["netgen"] == result["klayout"]:
            result["right"] = result["netgen"]
    result.setdefault("right", "unknown")
    return result


def judge(result, program):
    """Whether a program is right, accepts a wrong layout, refuses a right one, or gives no answer."""
    if result["right"] not in (programs.MATCH, programs.DIFFER):
        return "unknown"
    if result[program] == programs.FAILED or (result[program] == programs.REFUSED and result["right"] == programs.MATCH):
        return "no answer"
    if result[program] == programs.REFUSED:
        return "right"
    if result[program] == result["right"]:
        return "right"
    return "wrong pass" if result[program] == programs.MATCH else "wrong fail"


def summary(results, names):
    rows = collections.defaultdict(collections.Counter)
    for result in results:
        for name in names:
            rows[result["kind"]][name, judge(result, name)] += 1
        rows[result["kind"]]["cases"] += 1
        rows[result["kind"]]["same"] += result["right"] == programs.MATCH
    print(f"\n{'mistake':24}{'cases':>6}{'same':>6}  " + "".join(f"{name + ' passes/fails/none':>30}" for name in names))
    for kind, row in rows.items():
        cells = ["/".join(str(row[name, what]) for what in ("wrong pass", "wrong fail", "no answer")) for name in names]
        print(f"{kind:24}{row['cases']:>6}{row['same']:>6}  " + "".join(f"{cell:>30}" for cell in cells))


def main():
    options = arguments()
    options.work = options.work.resolve()
    kits = programs.kits(options.sky130, options.gf180mcu, options.sg13g2)
    home = options.work / "home"
    home.mkdir(parents=True, exist_ok=True)
    runner = programs.Programs(str(pathlib.Path(options.ohmic).resolve()), options.magic, options.netgen, options.klayout,
                               home, programs.environment_libraries())
    names = ["ohmic"] + ([] if options.only_ohmic else ["netgen", "klayout"])
    results = []
    with concurrent.futures.ThreadPoolExecutor(options.jobs) as pool:
        numbers = range(options.first, options.first + options.cases)
        for result in pool.map(lambda number: check(number, options, kits, runner), numbers):
            if result is None:
                continue
            results.append(result)
            verdicts = {name: judge(result, name) for name in names}
            if set(verdicts.values()) != {"right"}:
                print(json.dumps(result | {"judged": verdicts}), flush=True)
            else:
                shutil.rmtree(options.work / f"case{result['case']:05}")
    (options.work / f"results-{options.what}-{options.first}.json").write_text(json.dumps(results, indent=1))
    summary(results, names)
    return any(judge(result, "ohmic") not in ("right", "unknown") for result in results)


if __name__ == "__main__":
    sys.exit(main())
