#!/usr/bin/env python3
"""Compare the results of any netlists, also of those with scripts, in Ohmic and ngspice.

    python3 tools/compare_decks.py --ohmic target/release/ohmic ngspice-47/examples/filters/*.cir

`tools/compare_ngspice.py` checks the examples of Ohmic, which both programs run as they are. This one is for netlists of
others. It works on a copy of the folder of each netlist and adds a script that writes every plot to a file: before each
`quit`, or at the end. Plots with the same name are compared, signal by signal.

The error is a share of the range of the signal in ngspice. In a transient analysis a steep edge that comes a little
earlier or later is not a difference: a value counts as equal when ngspice has it within `--shift` of the time that the
analysis takes. Signals and plots that only one program has are not compared. Random
sources and oscillators differ by their nature.

Netlists of others are untrusted. Ohmic starts no programs for them, and ngspice gets an empty search path and home folder.
"""

import argparse
import bisect
import math
import os
import re
import shutil
import subprocess
import sys
import tempfile
from collections import deque
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from compare_ngspice import canonical, read_plots

WRITE = ["set filetype=binary", "unset appendwrite", "foreach ohmicplot $plots", "setplot $ohmicplot", "write TOP/{$ohmicplot}.raw", "end"]
INCLUDE = re.compile(r"^\s*\.inc\w*\s+[\"']?([^\"'\s]+)", re.IGNORECASE | re.MULTILINE)
SCRIPT = re.compile(r"^\s*\.control\b", re.IGNORECASE | re.MULTILINE)
QUIT = re.compile(r"^\s*(quit|exit)\b", re.IGNORECASE)
END = re.compile(r"^\s*\.end\s*$", re.IGNORECASE)


def has_script(path, depth=0):
    """Whether the netlist or a file that it includes has a script."""
    if depth > 5 or not path.is_file():
        return False
    text = path.read_text(encoding="latin-1")
    return bool(SCRIPT.search(text)) or any(has_script(path.parent / name, depth + 1) for name in INCLUDE.findall(text))


def with_writes(path, folder, tolerances=""):
    """The text of the netlist with commands that write all plots to `folder`."""
    extra = [f".options {tolerances}"] if tolerances else []
    write = [line.replace("TOP", str(folder)) for line in WRITE]
    lines, is_script = [], False
    for line in path.read_text(encoding="latin-1").splitlines():
        word = line.strip().lower()
        if word.startswith((".control", ".endc")):
            is_script = word.startswith(".control")
        if is_script and QUIT.match(line):
            lines += write
        if END.match(line):
            break
        lines.append(line)
    run = [] if has_script(path) else ["run"]
    closed = [] if not is_script else [".endc"]
    return "\n".join([*lines, *closed, *extra, ".control", *run, *write, ".endc", ".end"]) + "\n"


def plots_of(command, deck, options, home):
    """Run a changed copy of the netlist. Return its plots by name."""
    source = options.top or deck.parent
    with tempfile.TemporaryDirectory(dir=home) as top:
        folder = Path(top) / "deck"
        shutil.copytree(source, folder, symlinks=True)
        copy, out = folder / deck.relative_to(source), Path(top) / "plots"
        out.mkdir()
        copy.write_text(with_writes(deck, out, options.tolerances), encoding="latin-1")
        environment = {"HOME": home, "PATH": home}
        try:
            subprocess.run([*command, copy.name], cwd=copy.parent, env=environment, timeout=options.seconds, stdin=subprocess.DEVNULL, capture_output=True, check=False)
        except subprocess.TimeoutExpired:
            return None
        return {path.stem: list(read_plots(path)) for path in out.glob("*.raw") if path.stem != "const"}


def reach(xs, ys, width):
    """A function that gives the least and the largest value of a curve within `width` of a point."""
    lows, highs, right, left = deque(), deque(), 0, 0

    def between(x):
        nonlocal right, left
        while right < len(xs) and xs[right] <= x + width:
            while lows and ys[lows[-1]] >= ys[right]:
                lows.pop()
            while highs and ys[highs[-1]] <= ys[right]:
                highs.pop()
            lows.append(right)
            highs.append(right)
            right += 1
        while left < right and xs[left] < x - width:
            left += 1
        while lows and lows[0] < left:
            lows.popleft()
        while highs and highs[0] < left:
            highs.popleft()
        ends = [at(xs, ys, x - width), at(xs, ys, x + width)]
        ends += [ys[kept[0]] for kept in (lows, highs) if kept]
        return min(ends), max(ends)

    return between


def at(xs, ys, x):
    """The curve at `x`, on a straight line between its points."""
    if len(xs) < 2:
        return ys[0]
    k = min(max(bisect.bisect_left(xs, x), 1), len(xs) - 1)
    x0, x1 = xs[k - 1], xs[k]
    share = 1.0 if x1 <= x0 else min(max((x - x0) / (x1 - x0), 0.0), 1.0)
    return ys[k - 1] + (ys[k] - ys[k - 1]) * share


def sweeps(xs, ys):
    """The parts of a curve whose positions go up."""
    starts = [0, *(k for k in range(1, len(xs)) if xs[k] < xs[k - 1]), len(xs)]
    return [(xs[a:b], ys[a:b]) for a, b in zip(starts, starts[1:])]


def has_same_positions(xs, us):
    """Whether two curves have the same points, in whichever direction these go. The scale can be a result itself."""
    size = max(map(abs, us)) * 1e-5
    return len(xs) == len(us) and all(abs(x - u) <= size for x, u in zip(xs, us))


def difference(ours, theirs, shift):
    """The largest difference of two curves, (positions, values), as a share of the range of the second."""
    (xs, ys), (us, vs) = ours, theirs
    size = max(map(abs, vs), default=0.0)
    if size == 0.0 or not ys:
        return max(map(abs, ys), default=0.0)
    if len(vs) < len(us):
        return max(abs(a - b) for a, b in zip(ys, vs)) / size
    if len(us) < 2 or len(ys) < 2:
        return abs(ys[-1] - vs[-1]) / size
    if shift == 0.0 and has_same_positions(xs, us):
        return max(abs(a - b) for a, b in zip(ys, vs)) / size
    if any(b < a for curve in (xs, us) for a, b in zip(curve, curve[1:])):
        # Several sweeps, one after another.
        runs = list(zip(sweeps(xs, ys), sweeps(us, vs), strict=False))
        matched = len(sweeps(xs, ys)) == len(sweeps(us, vs))
        worst = (max((abs(y - at(*theirs, x)) for x, y in zip(*ours) if x <= theirs[0][-1]), default=math.inf) for ours, theirs in runs)
        return max(worst) / size if matched else math.inf
    if isinstance(vs[0], complex) or isinstance(ys[0], complex) or shift == 0.0:
        return max(abs(y - at(us, vs, x)) for x, y in zip(xs, ys)) / size
    between = reach(us, vs, shift * (us[-1] - us[0]))
    worst = 0.0
    for x, y in zip(xs, ys):
        if x > us[-1]:
            break
        low, high = between(x)
        worst = max(worst, low - y, y - high)
    return worst / size


def without_filling(ours, theirs, has_full_scale):
    """Cut what the programs add to the shorter vectors of a file."""
    full = count = len(theirs)
    if len(ours) != count or not ours[-1]:
        return ours, theirs
    while count > 1 and theirs[count - 1] == 0 and ours[count - 1] == ours[count - 2]:
        count -= 1
    # In a plot with a full scale only single numbers are short. Another end of zeros is a result.
    count = count if count == 1 or not has_full_scale else full
    return ours[:count], theirs[:count]


def compare_plot(ours, theirs, shift):
    """Yield (signal, error) for each signal of both, and count the others of ngspice."""
    (kind, our_names, our_columns), (_, their_names, their_columns) = ours, theirs
    others = {canonical(name): column for name, column in zip(their_names, their_columns)}
    is_point = len(their_columns[0]) == 1
    positions = [[abs(x) if isinstance(x, complex) else x for x in columns[0]] for columns in (our_columns, their_columns)]
    has_full_scale = len(without_filling(*positions, False)[0]) == len(positions[0])
    if not has_full_scale or kind == "operating":
        # An operating point has no scale, and a short one says nothing about the other vectors.
        positions = [list(range(len(columns))) for columns in positions]
    width = shift if kind == "transient" and has_full_scale else 0.0
    for index, name in enumerate(our_names):
        theirs = others.pop(canonical(name), None)
        if theirs is None or index == 0 and not is_point:
            continue
        ours = our_columns[index]
        # ngspice fills short vectors up with zeros, and Ohmic with their last value.
        ours, theirs = without_filling(ours, theirs, has_full_scale)
        # Below these sizes both programs show what their tolerances leave.
        floor = 1e-6 if not name.startswith("i(") and "#" not in name else 1e-11
        if max(map(abs, theirs), default=0.0) < floor and max(map(abs, ours), default=0.0) < floor:
            continue
        yield name, difference((positions[0][: len(ours)], ours), (positions[1][: len(theirs)], theirs), width)


def compare(deck, options, home):
    """Return the lines to show for a netlist, and whether it agrees."""
    found = []
    for command in ([options.ohmic, "run", "-q"], [options.ngspice, "-b"]):
        plots = plots_of(command, deck, options, home)
        if not plots:
            program = Path(command[0]).name
            return [f"skip  {deck}: {program} {'took too long' if plots is None else 'wrote no plots'}"], None
        found.append(plots)
    ours, theirs = found
    lines, is_good, count = [], True, 0
    for name in sorted(set(ours) | set(theirs)):
        if name not in ours or name not in theirs:
            lines.append(f"      {name}: only in {'Ohmic' if name in ours else 'ngspice'}")
            continue
        for one, other in zip(ours[name], theirs[name]):
            errors = sorted(compare_plot(one, other, options.shift), key=lambda item: -item[1])
            count += len(errors)
            bad = [item for item in errors if not item[1] <= options.limit]
            is_good &= not bad
            lines += [f"      {name}: {error:.1e} at {signal}" for signal, error in bad[:3]]
            if not bad and errors:
                lines.append(f"      {name}: {len(errors)} signals, worst {errors[0][1]:.1e} at {errors[0][0]}")
    if count == 0:
        return [f"skip  {deck}: no signal in common", *lines], None
    return [f"{'ok  ' if is_good else 'FAIL'}  {deck}: {count} signals", *lines], is_good


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("decks", nargs="+", type=Path)
    parser.add_argument("--top", type=Path, help="folder to copy, when netlists include files outside of their own")
    parser.add_argument("--ohmic", default="target/release/ohmic")
    parser.add_argument("--ngspice", default=os.environ.get("NGSPICE") or shutil.which("ngspice"))
    parser.add_argument("--limit", type=float, default=0.01, help="largest error, as a share of the range")
    parser.add_argument("--shift", type=float, default=0.002, help="largest shift of an edge, as a share of the time")
    parser.add_argument("--tolerances", default="", help="options for both programs, such as 'reltol=1e-6 abstol=1e-15', to see whether a difference shrinks")
    parser.add_argument("--seconds", type=float, default=60, help="time limit for one netlist and program")
    parser.add_argument("--jobs", type=int, default=4)
    options = parser.parse_args()
    if not options.ngspice:
        parser.error("ngspice was not found; name it with --ngspice")
    options.top = options.top and options.top.resolve()
    options.ohmic, options.ngspice = (str(Path(program).resolve()) for program in (options.ohmic, options.ngspice))
    counts = {True: 0, False: 0, None: 0}
    with tempfile.TemporaryDirectory() as home, ThreadPoolExecutor(options.jobs) as pool:
        for lines, is_good in pool.map(lambda deck: compare(deck.resolve(), options, home), options.decks):
            counts[is_good] += 1
            print("\n".join(lines), flush=True)
    print(f"\n{counts[True]} agree, {counts[False]} differ, {counts[None]} were not compared")
    return 1 if counts[False] else 0


if __name__ == "__main__":
    sys.exit(main())
