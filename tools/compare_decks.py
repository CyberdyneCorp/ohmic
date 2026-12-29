#!/usr/bin/env python3
"""Compare the results of any netlists, also of those with scripts, in Ohmic and ngspice.

    python3 tools/compare_decks.py --ohmic target/release/ohmic ngspice-47/examples/filters/*.cir

`tools/compare_ngspice.py` checks the examples of Ohmic, which both programs run as they are. This one is for netlists of
others. It works on a copy of the folder of each netlist and adds a script that writes every plot to a file: before each
`quit`, or at the end. Plots with the same name are compared, signal by signal.

The error is a share of the range of the signal in ngspice. In a transient analysis a steep edge that comes a little
earlier or later is not a difference: a value counts as equal when ngspice has it within `--shift` of the time that the
analysis takes. Signals that only one program has are not compared, and neither are plots that only Ohmic has. A plot that
only ngspice has is a difference, and so is an analysis that one program ends early. Random sources and oscillators differ
by their nature.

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
# In a command `$d_hi` would be a variable.
DIGITAL = re.compile(r"^ *([^\s$]\S*) +: d +, +\d+ *$", re.MULTILINE)
TIME_UNITS = {"s": 1.0, "ms": 1e-3, "us": 1e-6, "ns": 1e-9, "ps": 1e-12, "fs": 1e-15}
LEVELS = {"0": 0.0, "1": 1.0, "z": -1.0}
END = re.compile(r"^\s*\.end\s*$", re.IGNORECASE)


def has_script(path, depth=0):
    """Whether the netlist or a file that it includes has a script."""
    if depth > 5 or not path.is_file():
        return False
    text = path.read_text(encoding="latin-1")
    return bool(SCRIPT.search(text)) or any(has_script(path.parent / name, depth + 1) for name in INCLUDE.findall(text))


def with_writes(path, folder, tolerances="", digital=(), runs=False):
    """The text of the netlist with commands that write all plots, and the levels of digital nodes, to `folder`.

    `runs` asks for its own analyses, too, when it has a script, which can leave them to the program."""
    extra = [f".options {tolerances}"] if tolerances else []
    write = [line.replace("TOP", str(folder)) for line in WRITE]
    # A file for few nodes each, as ngspice takes only some in one command.
    write += [f"eprvcd {' '.join(digital[k : k + 50])} > {folder}/{k}.vcd" for k in range(0, len(digital), 50)] or ["edisplay"]
    lines, is_script = [], False
    for line in path.read_text(encoding="latin-1").splitlines():
        word = line.strip().lower()
        if word.startswith((".control", ".endc")):
            if word.startswith(".endc") and not is_script:
                continue
            is_script = word.startswith(".control")
        if is_script and QUIT.match(line):
            lines += write
        if END.match(line):
            break
        # The first keeps ngspice from saving the other digital nodes, and a quantity that an
        # analysis lacks keeps it from writing any.
        if not word.startswith(("esave", ".save @")):
            lines.append(line)
    run = ["run"] if runs or not has_script(path) else []
    closed = [] if not is_script else [".endc"]
    return "\n".join([*lines, *closed, *extra, ".control", *run, *write, ".endc", ".end"]) + "\n"


def read_levels(path):
    """The curves, (times, levels), of the digital nodes in a value change dump by their names."""
    names, curves, now, unit = {}, {}, 0.0, 1e-15
    for line in path.read_text().splitlines():
        words = line.split()
        if line.startswith("$var"):
            names[words[3]] = words[4]
        elif line.startswith("$timescale"):
            unit = float(words[1]) * TIME_UNITS[words[2]]
        elif line.startswith("#"):
            now = float(line[1:]) * unit
        elif len(words) == 1 and line[1:] in names:
            times, levels = curves.setdefault(names[line[1:]], ([], []))
            level = LEVELS.get(line[0], 0.5)
            times += [now, now]
            levels += [levels[-1] if levels else level, level]
    return {name: ([*times, now], [*levels, levels[-1]]) for name, (times, levels) in curves.items()}


def plots_of(command, deck, options, home, digital=(), runs=False):
    """Run a changed copy of the netlist. Return its plots by name, its digital curves and what it printed, or None after the time limit."""
    source = options.top or deck.parent
    with tempfile.TemporaryDirectory(dir=home) as top:
        folder = Path(top) / "deck"
        shutil.copytree(source, folder, symlinks=True)
        copy, out = folder / deck.relative_to(source), Path(top) / "plots"
        out.mkdir()
        tolerances = options.tolerances
        if options.pspice and command[0] == options.ngspice:
            (copy.parent / ".spiceinit").write_text("set ngbehavior=psa\n")
        elif options.pspice:
            tolerances += " dialect=pspice"
        copy.write_text(with_writes(deck, out, tolerances, digital, runs), encoding="latin-1")
        environment = {"HOME": home, "PATH": home}
        try:
            ran = subprocess.run([*command, copy.name], cwd=copy.parent, env=environment, timeout=options.seconds, stdin=subprocess.DEVNULL, capture_output=True, check=False)
        except subprocess.TimeoutExpired:
            return None
        if options.keep:
            name = "-".join([*deck.relative_to(source.parent).parts, Path(command[0]).name])
            shutil.copytree(out, options.keep / name, dirs_exist_ok=True)
        plots = {path.stem: list(read_plots(path)) for path in out.glob("*.raw") if path.stem != "const"}
        levels = {name: curve for path in out.glob("*.vcd") for name, curve in read_levels(path).items()}
        return plots, levels, ran.stdout.decode("latin-1")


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


def errors(ours, theirs, shift):
    """Yield (position, distance) for the points of two curves, (positions, values)."""
    (xs, ys), (us, vs) = ours, theirs
    if len(us) < 2 or len(ys) < 2:
        yield us[-1], abs(ys[-1] - vs[-1])
    elif len(vs) < len(us) or shift == 0.0 and has_same_positions(xs, us):
        yield from ((u, abs(a - b)) for u, a, b in zip(us, ys, vs))
    elif any(b < a for curve in (xs, us) for a, b in zip(curve, curve[1:])):
        # Several sweeps, one after another.
        runs = list(zip(sweeps(xs, ys), sweeps(us, vs), strict=False))
        if len(sweeps(xs, ys)) != len(sweeps(us, vs)):
            yield us[0], math.inf
        for ours, theirs in runs:
            yield from ((x, abs(y - at(*theirs, x))) for x, y in zip(*ours) if x <= theirs[0][-1])
    elif isinstance(vs[0], complex) or isinstance(ys[0], complex) or shift == 0.0:
        yield from ((x, abs(y - at(us, vs, x))) for x, y in zip(xs, ys))
    else:
        width, end = shift * (us[-1] - us[0]), min(xs[-1], us[-1])
        if max(xs[-1], us[-1]) > end + width:
            # One of the programs has stopped early.
            yield end, math.inf
        # Both ways, as one curve can pass over a pulse of the other.
        for one, other in ((ours, theirs), (theirs, ours)):
            between = reach(*other, width)
            for x, y in zip(*one):
                if x > end:
                    break
                low, high = between(x)
                yield x, max(low - y, y - high, 0.0)


def difference(ours, theirs, shift, limit):
    """The largest difference as a share of the range of the second curve, and where the first above the limit is."""
    size = max(map(abs, theirs[1]), default=0.0)
    if size == 0.0 or not ours[1]:
        return max(map(abs, ours[1]), default=0.0), ours[0][0]
    found = [(x, error / size) for x, error in errors(ours, theirs, shift)]
    if not found:
        # The curves have no position in common.
        return math.inf, ours[0][0]
    first = min((x for x, error in found if not error <= limit), default=None)
    return max(error for _, error in found), first


def up_to_scale(columns):
    """The columns without what follows the scale: a vector of a script can be longer, and then ngspice fills the scale with zeros."""
    count = len(columns[0])
    while count > 1 and columns[0][count - 1] == 0:
        count -= 1
    return columns if count + 1 >= len(columns[0]) else [column[:count] for column in columns]


def without_filling(ours, theirs, has_full_scale):
    """Cut what the programs add to the shorter vectors of a file."""
    if len(ours) > 1 < len(theirs) and not any(theirs[1:]) and ours[0] == ours[-1] == max(ours, key=abs):
        # A single number.
        return ours[:1], theirs[:1]
    full = count = len(theirs)
    if len(ours) != count or not ours[-1]:
        return ours, theirs
    while count > 1 and theirs[count - 1] == 0 and ours[count - 1] == ours[count - 2]:
        count -= 1
    # In a plot with a full scale only single numbers are short. Another end of zeros is a result.
    count = count if count == 1 or not has_full_scale else full
    return ours[:count], theirs[:count]


def in_order(names, columns):
    """Poles and zeros from the smallest to the largest. Each program numbers them in its own way."""
    ordered = list(columns)
    for kind in ("pole(", "zero("):
        places = [index for index, name in enumerate(names) if kind in name]
        # Rounding must not decide which one of a conjugate pair comes first.
        found = sorted((columns[place] for place in places), key=lambda column: (float(f"{abs(column[0]):.6g}"), column[0].imag))
        for place, column in zip(places, found):
            ordered[place] = column
    return ordered


def by_names(ours, theirs):
    """Name the plots of `.tf` in both programs by the source, as each program numbers them in its own order."""
    def renamed(plots):
        named = {}
        for name, plot in plots.items():
            source = [re.sub(r"^v\((.*)\)$", r"\1", canonical(one)) for one in plot[-1][1] if "#input_impedance" in one.lower()]
            named[f"tf of {source[0].split('#')[0]}" if name.startswith("tf") and source else name] = plot
        return named if len(named) == len(plots) else plots

    return renamed(ours), renamed(theirs)


def compare_plot(ours, theirs, shift, limit):
    """Yield (signal, error, where the curves part) for each signal of both."""
    (kind, our_names, our_columns), (_, their_names, their_columns) = ours, theirs
    if len(our_columns[0]) != len(their_columns[0]):
        their_columns = up_to_scale(their_columns)
    if any("pole(" in name or "zero(" in name for name in our_names):
        our_columns, their_columns = in_order(our_names, our_columns), in_order(their_names, their_columns)
    others = {canonical(name): column for name, column in zip(their_names, their_columns)}
    is_point = len(their_columns[0]) == 1
    positions = [[abs(x) if isinstance(x, complex) else x for x in columns[0]] for columns in (our_columns, their_columns)]
    has_full_scale = len(without_filling(*positions, False)[0]) == len(positions[0])
    if not has_full_scale or kind == "operating":
        # An operating point has no scale, and a short one says nothing about the other vectors.
        positions = [list(range(len(columns))) for columns in positions]
    width = shift if kind == "transient" and has_full_scale else 0.0
    for index, name in enumerate(our_names):
        # ngspice calls results without a unit of their own voltages.
        theirs = others.pop(canonical(name), None) or others.pop(f"v({canonical(name)})", None)
        if theirs is None or index == 0 and not is_point:
            continue
        ours = our_columns[index]
        # ngspice fills short vectors up with zeros, and Ohmic with their last value.
        ours, theirs = without_filling(ours, theirs, has_full_scale)
        # Below these sizes both programs show what their tolerances leave.
        floor = 1e-15 if kind == "noise" else 1e-6 if not name.startswith("i(") and "#" not in name else 1e-11
        if max(map(abs, theirs), default=0.0) < floor and max(map(abs, ours), default=0.0) < floor:
            continue
        yield name, *difference((positions[0][: len(ours)], ours), (positions[1][: len(theirs)], theirs), width, limit)


def summary(plot, found, limit):
    """The lines to show for the signals of a plot, (name, error, where the curves part), and whether all agree."""
    found = sorted(found, key=lambda item: -item[1])
    bad = [item for item in found if not item[1] <= limit]
    lines = [f"      {plot}: {error:.1e} at {signal}, from {first:.4g}" for signal, error, first in bad[:3]]
    if len(bad) > 3:
        signal, error, first = min(bad, key=lambda item: item[2])
        lines.append(f"      {plot}: {len(bad)} of {len(found)} signals, the first at {first:.4g} is {signal} with {error:.1e}")
    if not bad and found:
        lines.append(f"      {plot}: {len(found)} signals, worst {found[0][1]:.1e} at {found[0][0]}")
    return lines, not bad


def compare_digital(ours, theirs, options):
    """Yield (node, error, where the levels part) for each digital node of both.

    Edges may be as far apart as in a curve, but not by more than a quarter of the usual pulse:
    any clock would fit another one otherwise."""
    end = max((times[-1] for curves in (ours, theirs) for times, _ in curves.values()), default=0.0)

    def to_end(curve):
        """The curve up to the last change of any node: the files of the programs end there, not with the analysis."""
        times, levels = curve
        return [*times, end], [*levels, levels[-1]]

    for name in sorted(set(ours) & set(theirs)):
        times, levels = theirs[name]
        edges = [end for end, old, new in zip(times[1:], levels, levels[1:]) if old != new]
        pulses = sorted(end - start for start, end in zip(edges, edges[1:]) if end > start)
        usual = pulses[len(pulses) // 2] / times[-1] if pulses else 1.0
        yield name, *difference(to_end(ours[name]), to_end(theirs[name]), min(options.shift, usual / 4), options.limit)


def with_levels(command, deck, options, home):
    """What `plots_of` returns, after a second run for the digital nodes that the first one has named."""
    ran, runs = plots_of(command, deck, options, home), False
    if ran and not ran[0] and has_script(deck):
        ran, runs = plots_of(command, deck, options, home, runs=True), True
    digital = DIGITAL.findall(ran[2]) if ran else []
    return plots_of(command, deck, options, home, digital, runs) if digital else ran


def compare(deck, options, home):
    """Return the lines to show for a netlist, and whether it agrees."""
    ran = with_levels([options.ngspice, "-b"], deck, options, home)
    if not ran or not (ran[0] or ran[1]):
        return [f"skip  {deck}: ngspice {'wrote no plots' if ran else 'took too long'}"], None
    theirs, their_levels, _ = ran
    ran = with_levels([options.ohmic, "run", "-q", "--allow-write"], deck, options, home)
    if not ran or not (ran[0] or ran[1]):
        return [f"skip  {deck}: Ohmic {'wrote no plots' if ran else 'took too long'}"], None
    ours, our_levels, _ = ran
    ours, theirs = by_names(ours, theirs)
    lines, is_good, count = [], True, 0
    pairs = [("digital", list(compare_digital(our_levels, their_levels, options)))]
    for name in sorted(set(ours) | set(theirs)):
        if name not in ours or name not in theirs:
            lines.append(f"      {name}: only in {'Ohmic' if name in ours else 'ngspice'}")
            is_good &= name in ours
            continue
        pairs += [(name, list(compare_plot(one, other, options.shift, options.limit))) for one, other in zip(ours[name], theirs[name])]
    for name, found in pairs:
        text, agrees = summary(name, found, options.limit)
        lines += text
        is_good &= agrees
        count += len(found)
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
    parser.add_argument("--pspice", action="store_true", help="read the netlists as those of PSpice, in both programs")
    parser.add_argument("--seconds", type=float, default=60, help="time limit for one netlist and program")
    parser.add_argument("--jobs", type=int, default=4)
    parser.add_argument("--keep", type=Path, help="folder in which the plots of both programs stay as raw files")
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
