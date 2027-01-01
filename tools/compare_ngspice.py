#!/usr/bin/env python3
"""Run the example decks in Ohmic and ngspice and compare every shared signal.

ngspice is a development tool only: name it with NGSPICE or have it on PATH.
A deck that ngspice cannot run is reported as a skip, never as a pass.

Transient signals are compared at equal times. Very steep edges therefore show
large errors from a small shift in time. Decks in a folder named `oscillators`
are compared by frequency, swing and mean over the last quarter instead, and
fail when they do not oscillate. Decks whose analyses are all in a script are
compared by what they print.

A deck whose exact solution is known names it for some signals: `* Exact: SIGNAL
PERIOD SWING MEAN`. Ohmic is then compared with that, because the errors of the two
programs add up from period to period and equal times mean nothing. The error of
ngspice is printed beside it, but does not count.

ngspice finds no periodic steady states, unless it was built for it. A deck for
`.pss` or `.hb` therefore names a long transient in a comment, `* Settled: .tran
...`, from which the harmonics follow. What it keeps, from start to stop, has to be
whole periods; for an oscillator, several.
"""

import argparse
import bisect
import cmath
import math
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path


# The settings of ngspice that read a whole deck in another dialect.
BEHAVIORS = {"pspice": "psa", "ltspice": "lta", "hspice": "hsa", "ngspice-hs": "hsa"}


def read_plots(path):
    """Yield (analysis, names, columns) for each plot of a binary raw file."""
    data, at = path.read_bytes(), 0
    while (end := data.find(b"Binary:\n", at)) >= 0:
        lines = data[at:end].decode().splitlines()
        head = dict(line.split(":", 1) for line in lines if ":" in line and line[0] not in "\t ")
        names = [line.split()[1].lower() for line in lines if line[:1] == "\t" and line.split()]
        width = 2 if "complex" in head["Flags"] else 1
        rows, count = int(head["No. Points"]), int(head["No. Variables"])
        names, start = names[-count:], end + len(b"Binary:\n")
        at = start + 8 * width * rows * count
        flat = struct.unpack(f"<{width * rows * count}d", data[start:at])
        if width == 2:
            flat = [complex(*flat[k : k + 2]) for k in range(0, len(flat), 2)]
        yield head["Plotname"].split()[0].lower(), names, [flat[k::count] for k in range(count)]


def read_raw(path):
    """Return {analysis: (names, columns)} for the first plot of each analysis."""
    plots = {}
    for kind, names, columns in read_plots(path):
        plots.setdefault(kind, (names, columns))
    return plots


def canonical(name):
    """`v1#branch` and `i(v1)` are the same signal, as are `out` and `v(out)`."""
    if name.endswith("#branch"):
        return f"i({name.removesuffix('#branch')})"
    return name


def interpolate(xs, ys, x):
    right = min(max(bisect.bisect_left(xs, x), 1), len(xs) - 1)
    x0, x1 = xs[right - 1], xs[right]
    return ys[right] if x1 == x0 else ys[right - 1] + (ys[right] - ys[right - 1]) * (x - x0) / (x1 - x0)


def worst_error(kind, ours, theirs):
    """Largest difference of any shared signal, relative to that signal's range."""
    (our_names, our_columns), (their_names, their_columns) = ours, theirs
    reference = {canonical(n): c for n, c in zip(their_names, their_columns)}
    xs = [abs(x) for x in their_columns[0]]
    compared, worst = 0, (0.0, "")
    for index, name in enumerate(our_names):
        if (index == 0 and kind != "operating") or canonical(name) not in reference:
            continue
        expected, actual = reference[canonical(name)], our_columns[index]
        # Below a nanovolt or a tenth of a picoampere both programs give noise.
        size = max(map(abs, expected), default=0.0)
        floor = 1e-9 if name.startswith("v(") else 1e-13
        if size < floor:
            continue
        compared += 1
        for k, x in enumerate([0.0] if kind == "operating" else our_columns[0]):
            value = expected[0] if len(xs) == 1 else interpolate(xs, expected, abs(x))
            worst = max(worst, (abs(actual[k] - value) / size, name))
    return compared, worst


def oscillation(times, values, start=0.75):
    """Return frequency, swing and mean of a waveform after a share of its time."""
    first = bisect.bisect_left(times, start * times[-1])
    t, y = times[first:], values[first:]
    swing, middle = max(y) - min(y), (max(y) + min(y)) / 2
    after = [k for k in range(1, len(t)) if y[k - 1] < middle <= y[k]]
    rising = [t[k - 1] + (middle - y[k - 1]) * (t[k] - t[k - 1]) / (y[k] - y[k - 1]) for k in after]
    if swing < 1e-3 or len(rising) < 3:
        return None
    # The mean over whole periods.
    begin, end = after[0], after[-1]
    area = sum((y[k] + y[k - 1]) / 2 * (t[k] - t[k - 1]) for k in range(begin + 1, end + 1))
    return (len(rising) - 1) / (rising[-1] - rising[0]), swing, area / (t[end] - t[begin])


def oscillator_error(signal, ours, theirs):
    """Compare one signal; report the error of its frequency and of its swing."""
    found = []
    for names, columns in (ours, theirs):
        found.append(oscillation(columns[0], columns[[canonical(n) for n in names].index(signal)]))
    if None in found:
        return [("no oscillation", 1, math.inf, signal)]
    (f, swing, mean), (f0, swing0, mean0) = found
    return [
        (f"{f0:.4g} Hz", 1, abs(f / f0 - 1), "frequency"),
        ("swing", 1, abs(swing / swing0 - 1), signal),
        ("mean", 1, abs(mean - mean0) / swing0, signal),
    ]


EXACT = "* Exact:"
UNITS = {"n": 1e-9, "u": 1e-6, "m": 1e-3}


def exact_error(line, ours, theirs):
    """Compare one signal of both programs with the exact solution in a comment."""
    signal, period, swing, mean = line.removeprefix(EXACT).split()
    expected = (1 / (float(period[:-1]) * UNITS[period[-1]]), float(swing), float(mean))
    worst = []
    for names, columns in (ours, theirs):
        names = [canonical(name) for name in names]
        # ngspice does not save digital nodes.
        found = signal in names and oscillation(columns[0], columns[names.index(signal)], 0.1)
        if found:
            sizes = (expected[0], expected[1], expected[1])
            worst.append(max(abs(a - b) / size for a, b, size in zip(found, expected, sizes)))
        else:
            worst.append(math.inf)
    beside = f"ngspice {worst[1]:.1e}" if math.isfinite(worst[1]) else "not in ngspice"
    return "exact", 1, worst[0], f"{signal} ({beside})"


NUMBER = re.compile(r"[-+]?\d+(?:\.\d*)?(?:e[-+]?\d+)?", re.I)


def run(command, folder):
    """Run in `folder`, because the BSIM code of ngspice leaves files where it runs."""
    return subprocess.run(command, capture_output=True, text=True, timeout=60, cwd=folder)


def script_error(source, ohmic, ngspice, folder):
    """Look for every line that Ohmic prints in the output of ngspice."""
    printed = []
    for command in ([ohmic, "run", source], [ngspice, "-b", source]):
        done = run(command, folder)
        printed.append([" ".join(line.split()) for line in done.stdout.splitlines() if line.strip()])
    ours, theirs = printed
    if not ours:
        return None, "ohmic printed nothing"
    worst, place = 0.0, "nothing"
    rest = iter(theirs)
    for line in ours:
        same = next((other for other in rest if NUMBER.sub("#", other) == NUMBER.sub("#", line)), None)
        if same is None:
            return [("script", len(ours), math.inf, f"`{line}`")], ""
        for a, b in zip(map(float, NUMBER.findall(line)), map(float, NUMBER.findall(same))):
            error = abs(a - b) / max(abs(b), 1e-300) if a != b else 0.0
            if error > worst:
                worst, place = error, f"`{line}`"
    return [("script", len(ours), worst, place)], ""


def follow_dialect(lines, folder):
    """Set ngspice to the dialect that `.options dialect=` names in the deck."""
    named = (re.match(r"\.opt\w*\s.*\bdialect\s*=\s*([\w-]+)", line.lower()) for line in lines)
    dialect = next((found[1] for found in named if found), None)
    if dialect in BEHAVIORS:
        (Path(folder) / ".spiceinit").write_text(f"set ngbehavior={BEHAVIORS[dialect]}\n")


def amplitude(times, values, frequency):
    """Return the complex amplitude of one harmonic by the trapezoidal rule."""
    turn = [cmath.exp(-2j * math.pi * frequency * t) * y for t, y in zip(times, values)]
    area = sum((turn[k] + turn[k - 1]) / 2 * (times[k] - times[k - 1]) for k in range(1, len(times)))
    return area / (times[-1] - times[0])


def whole_periods(times, values, frequency):
    """Return the points between the first and last rise, and the periods there."""
    middle = (max(values) + min(values)) / 2
    rises = [k for k in range(1, len(times)) if values[k - 1] < middle <= values[k]]
    first, last = rises[0], rises[-1]
    return first, last, round((times[last] - times[first]) * frequency)


def harmonics_error(names, columns, transient, signals, is_oscillator):
    """Compare amplitudes with those of a settled transient of ngspice."""
    their_names, their_columns = transient
    theirs = {canonical(n): c for n, c in zip(their_names, their_columns)}
    frequencies, times = [f.real for f in columns[0]], theirs["time"]
    first, last, scale, worst = 0, len(times) - 1, 1.0, (0.0, "")
    if is_oscillator:
        first, last, periods = whole_periods(times, theirs[signals[0]], frequencies[1])
        scale = periods / (times[last] - times[first]) / frequencies[1]
        worst = (abs(scale - 1), "frequency")
    window = slice(first, last + 1)
    for name in signals:
        ours = columns[[canonical(n) for n in names].index(name)]
        t, y = times[window], theirs[name][window]
        # A window that is not quite whole periods shows less without the mean.
        mean = amplitude(t, y, 0.0)
        moving = [value - mean.real for value in y]
        expected = [mean, *(2 * amplitude(t, moving, f * scale) for f in frequencies[1:])]
        if is_oscillator:  # its phase means nothing
            ours, expected = [list(map(abs, values)) for values in (ours, expected)]
        size = max(map(abs, expected[1:]))
        worst = max(worst, max((abs(a - b) / size, name) for a, b in zip(ours, expected)))
    return len(signals), *worst


def steady_error(source, settled, ohmic, ngspice, folder):
    """Run `.pss` and `.hb` in Ohmic, and the settled transient in ngspice."""
    lines = source.read_text().splitlines()
    requests = (".pss", ".hb", ".step", ".meas", ".print", ".end")
    others = [line for line in lines if not line.lower().startswith(requests)]
    ours, theirs = (Path(folder) / f"{source.stem}.{name}.raw" for name in ("ohmic", "ngspice"))
    deck = Path(folder) / source.name
    deck.write_text("\n".join([*others, ".options reltol=1e-6", settled, ".end"]) + "\n")
    subprocess.run([ohmic, "run", "-q", "-o", ours, source], capture_output=True, timeout=60)
    subprocess.run([ngspice, "-b", "-r", theirs, deck], capture_output=True, timeout=60)
    for program, out in (("ohmic", ours), ("ngspice", theirs)):
        if not out.exists() or out.stat().st_size == 0:
            return None, f"{program} gave no results"
    signals = next(line.split()[2:] for line in lines if line.lower().startswith(".print"))
    is_oscillator = any("osc=" in line for line in lines if line.startswith(".hb"))
    found, transient = read_raw(ours), read_raw(theirs)["transient"]
    results = []
    for kind, label in (("frequency", "pss"), ("harmonic", "hb")):
        if kind in found:
            results.append((label, *harmonics_error(*found[kind], transient, signals, is_oscillator)))
    return results, ""


def run_deck(source, ohmic, ngspice, folder):
    # Without output filters both programs report every signal.
    # The heat of devices and their operating area are unknown to ngspice.
    hidden = (".save", ".print", ".plot", ".losses", ".ratings", ".soa", ".meas losses", ".meas ratings")
    lines = source.read_text().splitlines()
    settled = next((line.split(":", 1)[1].strip() for line in lines if line.startswith("* Settled:")), None)
    if settled:
        return source.name, *steady_error(source, settled, ohmic, ngspice, tempfile.mkdtemp(dir=folder))
    if any(line.lower().startswith(".pnoise") for line in lines):
        return source.name, None, "ngspice has no `.pnoise`"
    if any(line.lower().startswith(".loadpull") for line in lines):
        return source.name, None, "ngspice has no `.loadpull`"
    for name in (".env", ".pac", ".pxf", ".stb"):
        if any(line.lower().startswith(name) for line in lines):
            return source.name, None, f"ngspice has no `{name}`"
    if any(line.lower().split()[:1] in (["pss"], ["hb"]) for line in lines):
        return source.name, None, "the script needs `pss`, which ngspice lacks"
    requests = (".op", ".dc", ".ac", ".tran", ".noise", ".tf", ".sens", ".pz", ".sp", ".disto")
    if any(line.lower().startswith(".hdl") for line in lines):
        return source.name, None, "ngspice cannot read Verilog; tools/compare_verilog.py compares models"
    if any(line.lower().startswith(".parasitics") for line in lines):
        return source.name, None, "ngspice has no `.parasitics`"
    if any(line.lower().startswith("b") and ".ibs" in line.lower() for line in lines):
        return source.name, None, "ngspice does not read IBIS files"
    if ".control" in map(str.lower, lines) and not any(line.lower().startswith(requests) for line in lines):
        return source.name, *script_error(source.resolve(), ohmic, ngspice, folder)
    # Decks in different directories may share a name.
    folder = tempfile.mkdtemp(dir=folder)
    follow_dialect(lines, folder)
    for library in source.parent.glob("*.lib"):
        shutil.copy(library, folder)
    deck = Path(folder) / source.name
    deck.write_text("\n".join(line for line in lines if not line.lower().startswith(hidden)) + "\n")
    outputs = []
    for program in ("ohmic", "ngspice"):
        out = Path(folder) / f"{deck.stem}.{program}.raw"
        command = [ohmic, "run", "-q", "-o", out, deck] if program == "ohmic" else [ngspice, "-b", "-r", out, deck]
        done = run(command, folder)
        if not out.exists() or out.stat().st_size == 0:
            return deck.name, None, f"{program} gave no results: {(done.stderr or done.stdout).strip()[-200:]}"
        outputs.append(read_raw(out))
    ours, theirs = outputs
    exact = [line for line in lines if line.startswith(EXACT)]
    if exact:
        return source.name, [exact_error(line, ours["transient"], theirs["transient"]) for line in exact], ""
    if source.parent.name == "oscillators":
        signal = next(line.split()[1] for line in lines if line.lower().startswith(".save"))
        return source.name, oscillator_error(signal, ours["transient"], theirs["transient"]), ""
    results = []
    for kind in ours:
        if kind in theirs:
            count, (error, name) = worst_error(kind, ours[kind], theirs[kind])
            if count:
                results.append((kind, count, error, name))
    if not results:
        return deck.name, None, "no analysis in common"
    return deck.name, results, ""


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("decks", nargs="*", type=Path)
    parser.add_argument("--ohmic", required=True)
    parser.add_argument("--limit", type=float, default=0.01, help="largest error, as a share of the signal range")
    args = parser.parse_args()
    ngspice = shutil.which(os.environ.get("NGSPICE") or "ngspice")
    if not ngspice:
        print("ngspice was not found; set NGSPICE", file=sys.stderr)
        return 2
    ngspice, ohmic = str(Path(ngspice).resolve()), str(Path(args.ohmic).resolve())
    decks = args.decks or sorted(Path("examples").rglob("*.cir"))
    failed = 0
    with tempfile.TemporaryDirectory() as folder, ThreadPoolExecutor() as pool:
        for name, results, reason in pool.map(lambda d: run_deck(d, ohmic, ngspice, folder), decks):
            if results is None:
                failed += reason.startswith("ohmic")
                print(f"{'FAIL' if reason.startswith('ohmic') else 'skip'}  {name}: {reason}")
                continue
            for kind, count, error, signal in results:
                good = math.isfinite(error) and error <= args.limit
                failed += not good
                print(f"{'ok  ' if good else 'FAIL'}  {name:24} {kind:10} {count:3} signals  worst {error:.1e} at {signal}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
