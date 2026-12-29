#!/usr/bin/env python3
"""Compare Ohmic and ngspice for transistors with random model cards at random voltages.

    compare_random.py FAMILY --ohmic target/release/ohmic --cards 1000

ngspice is a development tool only: name it with NGSPICE or have it on PATH.
FAMILY names a file in `tools/random`, which says how to make a card. Its lines are

    kind nmos pmos           the types of the model
    letter m                 the letter of the element
    pins d g s e p           the nodes, one pin for each
    fixed level=10           what every card has
    base NAME VALUE          what every card has unless a line below changes it
    vary NAME LOW HIGH       a parameter that a card has with the probability --density
    pick NAME A B C          the same for one of several values
    sized NAME LOW HIGH      as `vary`, now and then with a dependence on the size
    element NAME LOW HIGH    a parameter of the element
    choose NAME A B C        one of several values for the element
    volts PIN LOW HIGH       the voltage at a pin, with the sign of an n-channel device;
                             with `above A B` from the lowest of these pins
    temp LOW HIGH            temperature in degrees Celsius
    drop NAME if A=B         what ngspice has wrong with another parameter
    skip c(g,e) if A=B       a result that ngspice has wrong, without `if` always
    join c(g,e) c(g,p)       results of which ngspice has only the sum right
    charges d qd g qg if A=B C=D
                             names of the charges at some pins that ngspice shows: where a
                             capacitance differs, their differences are taken like those of
                             the currents
    alone                    a simulation for each transistor, for models that ngspice gets
                             wrong when there are several
    ngspice d g s e b t p    the nodes in ngspice where they differ; those that are no pins
                             have a resistor of 1e18 ohm to ground

With `log` after the limits the logarithm is uniform. Each transistor has a source at
every pin. The programs give the current into every pin, the conductance and the
capacitance from every pin to every other one and, with --noise, the noise of the
current at each pin, and with --ramp the currents while all voltages go to other
values within a nanosecond, which shows the charges themselves. Where a conductance
differs, that of ngspice is replaced by the difference of its currents, because some
of its derivatives are wrong: those are counted apart. With `charges` the same holds for
the capacitances. An error is relative to the value, or to a small share (--share)
of the largest one of the same kind at that transistor where the value is smaller:
sums of large values that cancel are not known better than that.
"""

import argparse
import math
import os
import random
import re
import shutil
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from compare_bsim import Refused, simulate

FLOORS = {"i": 3e-11, "g": 1e-10, "r": 1e-9, "c": 1e-20, "n": 1e-32}
# One thread, and no transient analysis in place of an operating point.
START = "set num_threads=1\noptran 1 1 1 0 0 0\n"
FOLDER = Path(__file__).parent / "random"
FREQUENCY = 1e5


class Family:
    """What a file in `tools/random` says."""

    def __init__(self, name):
        self.lines = []
        for line in (FOLDER / f"{name}.txt").read_text().splitlines():
            words = line.split("#")[0].split()
            if words:
                self.lines.append(words)
        self.pins = self.one("pins")
        self.letter = self.one("letter")[0]
        self.alone = bool(self.all("alone"))

    def all(self, word):
        return [words[1:] for words in self.lines if words[0] == word]

    def one(self, word):
        return self.all(word)[0]


def between(low, high, *scale):
    low, high = float(low), float(high)
    if scale == ("log",):
        return math.exp(random.uniform(math.log(low), math.log(high)))
    return random.uniform(low, high)


def number(value):
    return f"{value:.6g}" if isinstance(value, float) else value


class Transistor:
    """One random card, element and bias."""

    def __init__(self, family, density):
        self.family = family
        self.kind = random.choice(family.one("kind"))
        self.card = dict(family.all("base"))
        self.card |= dict(word.split("=") for words in family.all("fixed") for word in words)
        for name, *limits in family.all("vary") + family.all("sized"):
            if random.random() < density:
                self.card[name] = between(*limits)
        for name, *_ in family.all("sized"):
            if random.random() < density / 6 and isinstance(self.card.get(name), float):
                self.card[random.choice("lwp") + name] = self.card[name] * random.uniform(-0.02, 0.02)
        for name, *values in family.all("pick"):
            if random.random() < density:
                self.card[name] = random.choice(values)
        self.element = {name: between(*limits) for name, *limits in family.all("element")}
        for name, *values in family.all("choose"):
            value = random.choice(values)
            if value != "-":
                self.element[name] = value
        self.drop()
        sign = -1 if self.kind.startswith("p") else 1
        self.volts, self.goal = self.random_volts(sign), self.random_volts(sign)

    def random_volts(self, sign):
        volts = {}
        for pin, low, high, *others in self.family.all("volts"):
            volts[pin] = between(low, high) + min((volts[other] for other in others[1:]), default=0)
        return {pin: sign * value for pin, value in volts.items()}

    def has(self, condition):
        name, value = condition.split("=")
        return str(self.element.get(name, self.card.get(name))) == value

    def drop(self):
        for name, _, condition in self.family.all("drop"):
            if self.has(condition):
                self.card.pop(name, None)
                self.element.pop(name, None)

    def skipped(self):
        """The results that are not compared."""
        lines = self.family.all("skip")
        return {name for name, *condition in lines if not condition or self.has(condition[1])}

    def lines(self, at, excited):
        """The transistor as `at`, driven at the pin `excited`. Its nodes are a mark."""
        pins = self.family.pins
        size = " ".join(f"{name}={number(value)}" for name, value in self.element.items())
        yield f"{self.family.letter}{at} {{{at}}} n{at} {size}"
        for pin in pins:
            yield f"v{pin}{at} {pin}{at} 0 dc {self.volts[pin]:.9g} ac {int(pin == excited)}"
        yield f".model n{at} {self.kind}"
        for name, value in self.card.items():
            yield f"+ {name}={number(value)}"


def connected(deck, family, program):
    """The deck with the nodes of the transistors for one of the programs."""
    others = family.all("ngspice")
    nodes = others[0] if others and program == "ngspice" else family.pins

    def connect(mark):
        return " ".join(f"{node}{mark[1]}" for node in nodes)

    marks = set(re.findall(r"\{(\d+)\}", deck))
    free = [f"{node}{at}" for at in marks for node in nodes if node not in family.pins]
    lines = [f"r{node} {node} 0 1e18" for node in free]
    title, rest = re.sub(r"\{(\d+)\}", connect, deck).split("\n", 1)
    return "\n".join([title, *lines, rest])


def end(celsius, gmin):
    options = ".options reltol=1e-7 abstol=1e-16 vntol=1e-10 itl1=200"
    return [f"{options} gmin={gmin}", f".temp {celsius:.6g}", ".end", ""]


def run_ac(transistors, run, last):
    """Currents, conductances and capacitances of each one."""
    family = transistors[0].family
    pins = family.pins
    lines = ["random transistors"]
    for at, transistor in enumerate(transistors):
        for column, pin in enumerate(pins):
            lines += transistor.lines(at * len(pins) + column, pin)
    omega = 2 * math.pi * FREQUENCY
    decks = [lines]
    if family.alone:
        columns = len(transistors) * len(pins)
        decks = [["random transistor", *transistors[at // len(pins)].lines(at, pins[at % len(pins)])] for at in range(columns)]
    bias, small = {}, {}
    for deck in decks:
        bias |= run("\n".join([*deck, ".op", *last]))
        small |= run("\n".join([*deck, f".ac lin 1 {FREQUENCY} {FREQUENCY}", *last]))
    for at in range(len(transistors)):
        first = at * len(pins)
        row = {f"i({pin})": -bias[f"i(v{pin}{first})"][0] for pin in pins}
        for column, excited in enumerate(pins):
            for pin in pins:
                value = -small[f"i(v{pin}{first + column})"][0]
                row[f"g({pin},{excited})"] = value.real
                row[f"c({pin},{excited})"] = value.imag / omega
        yield row


def differences(transistor, run, last):
    """Conductances from the currents of two operating points."""
    step, row, volts = 1e-4, {}, dict(transistor.volts)
    for excited in volts:
        sides = []
        for change in (step, -step):
            transistor.volts = volts | {excited: volts[excited] + change}
            try:
                sides.append(run("\n".join(["difference", *transistor.lines(0, excited), ".op", *last])))
            except Refused:
                return {}
        for pin in volts:
            name = f"i(v{pin}0)"
            row[f"g({pin},{excited})"] = (sides[1][name][0] - sides[0][name][0]) / (2 * step)
        transistor.volts = volts
    return row


def charge_differences(transistor, run, last):
    """Capacitances from the charges of two operating points."""
    names = {}
    for line in transistor.family.all("charges"):
        words, conditions = (line[: line.index("if")], line[line.index("if") + 1 :]) if "if" in line else (line, [])
        if all(map(transistor.has, conditions)):
            names |= dict(zip(words[::2], words[1::2]))
    if not names:
        return {}
    step, row, volts = 1e-4, {}, dict(transistor.volts)
    sign = -1 if transistor.kind.startswith("p") else 1
    saved = ".save " + " ".join(f"@m0[{name}]" for name in names.values())
    for excited in volts:
        sides = []
        for change in (step, -step):
            transistor.volts = volts | {excited: volts[excited] + change}
            try:
                sides.append(run("\n".join(["difference", *transistor.lines(0, excited), saved, ".op", *last])))
            except Refused:
                return {}
            finally:
                transistor.volts = volts
        for pin, name in names.items():
            first, second = (side[f"@m0[{name}]"][0] for side in sides)
            row[f"c({pin},{excited})"] = sign * (first - second) / (2 * step)
    return row


def run_ramp(transistor, run, last):
    """Currents at some times while the voltages change."""
    pins = transistor.family.pins
    lines = ["ramp", *(line for line in transistor.lines(0, pins[0]) if not line.startswith("v"))]
    for pin in pins:
        first, second = transistor.volts[pin], transistor.goal[pin]
        lines.append(f"v{pin}0 {pin}0 0 pwl(0 {first:.9g} 1n {second:.9g} 2n {second:.9g})")
    signals = run("\n".join([*lines, ".options method=gear", ".tran 0.5p 1n 0 0.5p", *last]))
    row, times = {}, signals["time"]
    last_time = times[-1] if times else 0.0
    if last_time < 0.8e-9:
        raise Refused(f"the ramp stops at {last_time:.3g} s")
    for part in (0.2, 0.4, 0.6, 0.8):
        time = part * 1e-9
        right = next(at for at, value in enumerate(times) if value >= time)
        weight = (time - times[right - 1]) / (times[right] - times[right - 1])
        for pin in pins:
            column = signals[f"i(v{pin}0)"]
            row[f"r({pin},{part}n)"] = -(column[right - 1] * (1 - weight) + column[right] * weight)
    return row


def run_noise(transistor, run, last):
    row = {}
    for pin in transistor.family.pins:
        lines = ["random transistor", *transistor.lines(0, transistor.family.pins[0])]
        source = f"v{transistor.family.pins[0]}0"
        lines += [f"h1 out 0 v{pin}0 1", f".noise v(out) {source} lin 1 10 10", *last]
        row[f"n({pin})"] = abs(run("\n".join(lines))["onoise_spectrum"][0]) ** 2
    return row


def joined(row, groups):
    """Replaces the results of each group by their sum."""
    if isinstance(row, str):
        return row
    groups = [group for group in groups if group[0] in row]
    sums = {group[0]: sum(row[name] for name in group) for group in groups}
    return {name: value for name, value in row.items() if name not in sum(groups, [])} | sums


def measure(transistors, run, last, more):
    """The results of each transistor, or the reason why there are none."""
    try:
        rows = list(run_ac(transistors, run, last))
        for transistor, row in zip(transistors, rows):
            for extra in more:
                try:
                    row |= extra(transistor, run, last)
                except Refused as reason:
                    row[extra.__name__] = str(reason)
        return rows
    except Refused as reason:
        if len(transistors) == 1:
            return [str(reason)]
        middle = len(transistors) // 2
        halves = transistors[:middle], transistors[middle:]
        return [row for half in halves for row in measure(half, run, last, more)]


def errors(row, right, share, skipped, rounding=0.0):
    """The largest error of each kind: {kind: (error, name, ours, theirs)}.

    `rounding` is how far off a conductance of `right` can be.
    """
    worst = {}
    largest = {}
    for name, value in right.items():
        largest[name[0]] = max(largest.get(name[0], 0.0), abs(value))
    # What the currents of ngspice lack to a sum of zero is as far as it has converged.
    rest = abs(sum(value for name, value in right.items() if name[0] == "i"))
    for name, value in right.items():
        if name in skipped:
            continue
        kind = name[0]
        allowed = {"i": 2 * rest, "g": rounding}.get(kind, 0.0)
        distance = max(abs(row[name] - value) - allowed, 0.0)
        error = distance / max(abs(value), FLOORS[kind], share * largest[kind])
        error = error if math.isfinite(error) else math.inf
        if error >= worst.get(kind, (0.0,))[0]:
            worst[kind] = error, name, row[name], value
    return worst


def nearer(row, right, own):
    """`right` with those results of `own` that are nearer to `row`."""
    near = {
        name: value
        for name, value in own.items()
        if name not in right or abs(row[name] - value) < abs(row[name] - right[name])
    }
    return right | near


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("family")
    parser.add_argument("--ohmic", required=True)
    parser.add_argument("--cards", type=int, default=1000)
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--density", type=float, default=0.3, help="how many parameters a card has")
    parser.add_argument("--limit", type=float, default=1e-3, help="largest error that is not reported")
    parser.add_argument("--share", type=float, default=1e-6)
    parser.add_argument("--gmin", default="1e-20")
    parser.add_argument("--noise", action="store_true")
    parser.add_argument("--ramp", action="store_true")
    parser.add_argument("--set", default="", help="parameters that every card has, such as `capmod=3`")
    parser.add_argument("--element", default="", help="parameters that every element has")
    parser.add_argument("--line", action="append", default=[], help="one more line for the file of the family")
    parser.add_argument("--show", type=Path, help="a folder for the decks that differ")
    parser.add_argument("--jobs", type=int, default=4)
    args = parser.parse_args()
    ngspice = os.environ.get("NGSPICE") or shutil.which("ngspice")
    if not ngspice:
        sys.exit("ngspice was not found; set NGSPICE")
    random.seed(args.seed)
    family = Family(args.family)
    for line in args.line:
        family.lines.append(line.split())
    transistors = [Transistor(family, args.density) for _ in range(args.cards)]
    for transistor in transistors:
        transistor.card |= dict(word.split("=") for word in args.set.split())
        transistor.element |= dict(word.split("=") for word in args.element.split())
        transistor.drop()
    batches = [transistors[at : at + 10] for at in range(0, args.cards, 10)]
    # All transistors of a deck have one temperature: some models cannot have their own.
    lasts = [end(between(*family.one("temp")), args.gmin) for _ in batches]
    programs = {"ohmic": str(Path(args.ohmic).resolve()), "ngspice": ngspice}
    more = [run for run, wanted in ((run_noise, args.noise), (run_ramp, args.ramp)) if wanted]
    failed = {"ohmic": 0, "ngspice": 0}
    refused, differ, worst, good, wrong, wrong_charges = {"ohmic": 0, "ngspice": 0}, 0, {}, 0, 0, 0
    with tempfile.TemporaryDirectory() as folder, ThreadPoolExecutor(args.jobs) as pool:

        def runner(name):
            return lambda deck: simulate(
                name, programs[name], connected(deck, family, name), folder, 20, START
            )

        def both(batch, last):
            return [
                [joined(row, family.all("join")) for row in measure(batch, runner(name), last, more)]
                for name in programs
            ]

        def report(index, transistor, last, row, right):
            """What is worth a line about one transistor."""
            nonlocal good, differ, wrong, wrong_charges
            missing = [(name, result) for name, result in zip(programs, (row, right)) if isinstance(result, str)]
            if missing:
                for name, _ in missing:
                    refused[name] += 1
                return [f"{name}: {result[-120:]}" for name, result in missing] if len(missing) == 1 else []
            good += 1
            what = []
            for extra in (run.__name__ for run in more):
                reasons = [result.pop(extra, None) for result in (row, right)]
                stops = [name for name, reason in zip(programs, reasons) if reason]
                for name in stops:
                    failed[name] += 1
                if stops == ["ohmic"]:
                    what.append(f"{extra} only without ohmic: {reasons[0][-120:]}")
                if stops:
                    right = {name: value for name, value in right.items() if name in row}
            found = errors(row, right, args.share, transistor.skipped())
            if found["g"][0] > args.limit:
                own = joined(differences(transistor, runner("ngspice"), last), family.all("join"))
                again = nearer(row, right, own)
                repaired = errors(row, again, args.share, transistor.skipped(), rounding=2e-12)
                wrong += repaired["g"][0] <= args.limit
                found["g"] = min(found["g"], repaired["g"])
            if family.all("charges") and found["c"][0] > args.limit:
                own = charge_differences(transistor, runner("ngspice"), last)
                repaired = errors(row, nearer(row, right, own), args.share, transistor.skipped() | (set(right) - set(own)))
                if repaired and repaired["c"][0] <= args.limit:
                    wrong_charges += 1
                    found["c"] = repaired["c"]
            for kind, (error, name, mine, value) in found.items():
                worst[kind] = max(worst.get(kind, (0.0, 0)), (error, index))
                if error > args.limit * (10 if kind == "r" else 1):
                    what.append(f"{name} {mine:.6e} instead of {value:.6e} ({error:.1e})")
            differ += bool(what)
            return what

        for first, (ours, theirs) in enumerate(pool.map(both, batches, lasts)):
            for at, (row, right) in enumerate(zip(ours, theirs)):
                index, transistor = 10 * first + at, batches[first][at]
                what = report(index, transistor, lasts[first], row, right)
                if what:
                    print(f"{index}: " + "; ".join(what))
                    if args.show:
                        args.show.mkdir(exist_ok=True)
                        goal = " ".join(f"{pin}={value:.9g}" for pin, value in transistor.goal.items())
                        deck = [f"shown, then {goal}", *transistor.lines(0, family.pins[0]), ".op", *lasts[first]]
                        for name in programs:
                            text = connected("\n".join(deck), family, name)
                            suffix = "" if name == "ohmic" else ".ng"
                            (args.show / f"{index}{suffix}.cir").write_text(text)
    print(f"{args.cards} cards, {good} compared, {differ} differ by more than {args.limit:g}, refused: {refused}")
    print(f"{wrong} more have conductances in ngspice that differ from its own currents")
    if family.all("charges"):
        print(f"{wrong_charges} more have capacitances in ngspice that differ from its own charges")
    if more:
        print(f"ramps and noises without a result: {failed}")
    for kind, (error, index) in sorted(worst.items()):
        print(f"  {kind}  {error:.1e}  at {index}")
    return 1 if differ else 0


if __name__ == "__main__":
    sys.exit(main())
