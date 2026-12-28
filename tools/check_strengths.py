#!/usr/bin/env python3
"""Checks nets with several drivers and switches against the rules of IEEE 1364-2005, chapter 7.

    tools/check_strengths.py                    1000 random networks
    tools/check_strengths.py --count 50 --seed 7
    tools/check_strengths.py --all              with `wand`, `wor` and resistive switches, Ohmic alone

Three calculations of the same networks are compared: Ohmic (the example `vrun` of `ohmic-verilog`),
Icarus Verilog (`iverilog` and `vvp`), and the rules of the standard as they are written, in this
file. The last one shares nothing with Ohmic: a signal is the set of all levels that it can have, and
two drivers give every result that a level of one and a level of the other can have.

Where Icarus Verilog differs from the rules, the network is made as small as possible, so that the
levels that it joins in another way are left. The script counts these.
"""

import argparse
import itertools
import random
import subprocess
import sys
import tempfile
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OWN = ROOT / "target/release/examples/vrun"

# Table 7-1. Levels of 0 are negative numbers here, those of 1 positive.
STRENGTH = {"highz": 0, "small": 1, "medium": 2, "weak": 3, "large": 4, "pull": 5, "strong": 6, "supply": 7}
SHORT = {0: "Hi", 1: "Sm", 2: "Me", 3: "We", 4: "La", 5: "Pu", 6: "St", 7: "Su"}
OPEN = frozenset([0])

def span(low, high):
    """Everything between two levels: 7.10.2, rule c."""
    return frozenset(range(low, high + 1))


def two(a, b, kind):
    """7.10.1: the stronger level wins, and two equal ones of opposite value are both possible. 7.10.4: on
    wired logic these make a 0 or a 1."""
    if abs(a) != abs(b):
        return (a,) if abs(a) > abs(b) else (b,)
    return {"wand": (min(a, b),), "wor": (max(a, b),)}.get(kind, (a, b))


def join(a, b, kind):
    """7.10.2: whatever the levels of two drivers can give, without gaps."""
    found = [level for x in a for y in b for level in two(x, y, kind)]
    return span(min(found), max(found))


def driven(value, zero, one):
    """The levels of an output with a strength for each value; `x` can be any in between."""
    return {"0": span(-zero, -zero), "1": span(one, one), "z": OPEN, "x": span(-zero, one)}[value]


def passed(levels, state, is_resistive):
    """7.12 and 7.13: what a switch leaves of each strength. If its control is unknown, it lets through
    all or nothing."""
    if state is False:
        return OPEN
    left = [0, 1, 1, 2, 2, 3, 5, 5] if is_resistive else [0, 1, 2, 3, 4, 5, 6, 6]
    ends = [left[abs(end)] * (1 if end > 0 else -1) for end in (min(levels), max(levels))]
    levels = span(*ends)
    return levels if state else span(min(levels | OPEN), max(levels | OPEN))


def text(levels):
    """17.1.1.5: what `%v` writes."""
    low, high = min(levels), max(levels)
    if low == high == 0:
        return "HiZ"
    if low == 0:
        return SHORT[high] + "H"
    if high == 0:
        return SHORT[-low] + "L"
    if low == high:
        return SHORT[abs(low)] + str(int(low > 0))
    if low == -high:
        return SHORT[high] + "X"
    if low > 0:
        return f"{high}{low}1"
    if high < 0:
        return f"{-low}{-high}0"
    return f"{-low}{high}X"


# The same the other way round.
LEVELS = {text(span(low, high)): span(low, high) for low in range(-7, 8) for high in range(low, 8)}


def logic(gate, inputs):
    """Tables 7-2 to 7-4 with `z` as `x`."""
    inputs = ["x" if value == "z" else value for value in inputs]
    if gate in ("and", "or", "nor"):
        wins = "0" if gate == "and" else "1"
        if wins in inputs:
            result = wins
        else:
            result = "x" if "x" in inputs else ("1" if gate == "and" else "0")
    else:
        result = "x" if "x" in inputs else str(inputs.count("1") % 2)
    return invert(result) if gate == "nor" else result


def invert(value):
    return {"0": "1", "1": "0"}.get(value, "x")


class Network:
    """A random network. `parts` has the kind, the output, and what belongs to it."""

    def __init__(self, seed, has_ties, has_all=False):
        pick = random.Random(seed)
        self.count = pick.randrange(2, 6)
        kinds = ["wire"] if has_ties else ["wire", "wire", "wire", "tri0", "tri1", "supply0"]
        # The standard does not say what a `tran` between a `wire` and a `wand` does.
        kinds += ["wand", "wor"] if has_all and not has_ties else []
        self.kinds = [pick.choice(kinds) for _ in range(self.count)]
        # Icarus Verilog does not make strengths less, so resistive switches are not compared with it.
        self.switches = ["", "r"] if has_all else [""]
        self.parts = [part for _ in range(pick.randrange(2, 9)) if (part := self.part(pick, has_ties))]
        letters = ["01"] * 4 + ["01z"] * 4 + ["01xz"] * 8
        self.inputs = ["".join(pick.choice(some) for _ in range(6)) for some in letters]

    def part(self, pick, has_ties):
        out, which = pick.randrange(self.count), pick.random()
        bit = lambda: pick.randrange(6)
        if which < 0.35:
            return "assign", out, self.strengths(pick), bit()
        if which < 0.5:
            return pick.choice(["bufif0", "bufif1", "notif0", "notif1"]), out, self.strengths(pick), bit(), bit()
        if which < 0.6:
            return pick.choice([("pullup", out, None), ("pulldown", out, None), ("pullup", out, "weak1")])
        if which < 0.7:
            return pick.choice(["and", "xor", "nor"]), out, self.strengths(pick), bit(), bit()
        if which < 0.85:
            other = pick.randrange(self.count)
            source = ("net", other) if other < out and pick.random() < 0.5 else ("bit", bit())
            return pick.choice(self.switches) + pick.choice(["nmos", "pmos"]), out, source, bit()
        other = pick.randrange(self.count)
        if has_ties and other != out:
            return pick.choice(self.switches) + pick.choice(["tran", "tranif0", "tranif1"]), out, other, bit()
        return None

    @staticmethod
    def strengths(pick):
        while True:
            zero, one = (pick.choice(["supply", "strong", "pull", "weak", "highz"]) for _ in range(2))
            if zero != "highz" or one != "highz":
                return zero, one

    def source(self):
        lines = ["`timescale 1ns/1ns", "module top;", "    reg [5:0] r;"]
        lines += [f"    {kind} n{i};" for i, kind in enumerate(self.kinds)]
        for part in self.parts:
            kind, out, *rest = part
            if kind == "assign":
                lines.append(f"    assign ({rest[0][0]}0, {rest[0][1]}1) n{out} = r[{rest[1]}];")
            elif kind in ("pullup", "pulldown"):
                lines.append(f"    {kind} {f'({rest[0]}) ' if rest[0] else ''}(n{out});")
            elif "mos" in kind:
                name = f"n{rest[0][1]}" if rest[0][0] == "net" else f"r[{rest[0][1]}]"
                lines.append(f"    {kind} (n{out}, {name}, r[{rest[1]}]);")
            elif kind.endswith("tran"):
                lines.append(f"    {kind} (n{out}, n{rest[0]});")
            elif "tran" in kind:
                lines.append(f"    {kind} (n{out}, n{rest[0]}, r[{rest[1]}]);")
            else:
                lines.append(f"    {kind} ({rest[0][0]}0, {rest[0][1]}1) (n{out}, r[{rest[1]}], r[{rest[2]}]);")
        names = ", ".join(f"n{i}" for i in range(self.count))
        lines.append("    initial begin")
        for value in self.inputs:
            lines.append(f"        r = 6'b{value}; #1 $display(\"{'%v ' * self.count}\", {names});")
        return "\n".join(lines + ["    end", "endmodule", ""])

    def broken(self, written):
        """The first line that breaks the rules: its number, the line, and what the rules give.

        A ring of switches can hold its level, and the standard leaves open in which order events of one
        time come. So a line is right if the rules, applied to the levels in it, give these levels again.
        Without a ring there is only one such line."""
        lines = written.splitlines() + [""] * len(self.inputs)
        for at, (value, line) in enumerate(zip(self.inputs, lines)):
            nets = [LEVELS.get(word, OPEN) for word in line.split()] or [OPEN]
            nets = (nets * self.count)[: self.count]
            rules = [text(levels) for levels in self.levels(value[::-1], nets)]
            if rules != line.split():
                return at, line, " ".join(rules)
        return None

    def levels(self, bits, nets):
        # 4.6: `tri0` is a wire that a pull strength drives, and `supply0` one of supply strength.
        usual = {"wire": OPEN, "wand": OPEN, "wor": OPEN, "tri0": span(-5, -5), "tri1": span(5, 5), "supply0": span(-7, -7)}
        drivers = [[usual[kind]] for kind in self.kinds]
        control = lambda bit, active: None if bits[bit] in "xz" else bits[bit] == active
        ties = []
        for part in self.parts:
            kind, out, *rest = part
            if "tran" in kind:
                state = True if kind.endswith("tran") else control(rest[1], kind[-1])
                ties.append((out, rest[0], state, kind[0] == "r"))
            elif "mos" not in kind:
                drivers[out].append(self.output(kind, rest, bits, control))
        # A switch reads its net with everything that drives it, also through other switches.
        for _ in range(100):
            before, nets = nets, []
            for net in range(self.count):
                total = OPEN
                for one in drivers[net] + self.switched(net, before, bits, control):
                    total = join(total, one, self.kinds[net])
                nets.append(total)
            self.tied(nets, ties)
            if nets == before:
                break
        return nets

    def meeting(self, net, bits):
        """Everything that meets at a net, except through switches in both directions."""
        control = lambda bit, active: None if bits[bit] in "xz" else bits[bit] == active
        held = {"tri0": -5, "tri1": 5, "supply0": -7}.get(self.kinds[net], 0)
        found = [span(held, held)] if held else []
        for kind, out, *rest in self.parts:
            if out == net and "tran" not in kind and "mos" not in kind:
                found.append(self.output(kind, rest, bits, control))
        return found + self.switched(net, self.levels(bits, [OPEN] * self.count), bits, control)

    def switched(self, net, nets, bits, control):
        """What `nmos` and `pmos` bring to a net."""
        found = []
        for kind, out, *rest in self.parts:
            if out == net and "mos" in kind:
                levels = nets[rest[0][1]] if rest[0][0] == "net" else driven(bits[rest[0][1]], 6, 6)
                state = control(rest[1], "1" if "nmos" in kind else "0")
                found.append(passed(levels, state, kind[0] == "r"))
        return found

    def tied(self, nets, ties):
        """What passes a `tran` joins the net behind it, until nothing changes any more. Every round
        begins with what each net has by itself, so that a level which was there for a moment is lost."""
        given, before = nets[:], None
        for _ in range(100):
            if nets == before:
                break
            before = nets[:]
            nets[:] = given
            for a, b, state, is_resistive in ties:
                for to, other in ((a, b), (b, a)):
                    nets[to] = join(nets[to], passed(before[other], state, is_resistive), self.kinds[to])

    @staticmethod
    def output(kind, rest, bits, control):
        if kind in ("pullup", "pulldown"):
            strength = STRENGTH[rest[0][:-1]] if rest[0] else 5
            return span(strength, strength) if kind == "pullup" else span(-5, -5)
        zero, one = (STRENGTH[name] for name in rest[0])
        if kind == "assign":
            value = bits[rest[1]]
        elif kind in ("and", "xor", "nor"):
            value = logic(kind, [bits[rest[1]], bits[rest[2]]])
        else:
            # Table 7-5: with an unknown control the output is its level or `z`: L or H.
            data = bits[rest[1]].replace("z", "x")
            data = invert(data) if kind.startswith("notif") else data
            return passed_buffer(driven(data, zero, one), control(rest[2], kind[-1]))
        return driven(value, zero, one)


def passed_buffer(levels, state):
    if state is False:
        return OPEN
    return levels if state else span(min(levels | OPEN), max(levels | OPEN))


def run(command):
    done = subprocess.run(command, capture_output=True, text=True, timeout=60)
    return done.stdout if done.returncode == 0 else f"fails: {done.stdout}{done.stderr}"


class Programs:
    """Runs both programs in a folder."""

    def __init__(self, folder):
        self.path, self.compiled = Path(folder) / "net.v", Path(folder) / "net.vvp"

    def own(self, network):
        self.path.write_text(network.source())
        return run([str(OWN), str(self.path), "top"])

    def icarus(self, network):
        self.path.write_text(network.source())
        message = run(["iverilog", "-g2005", "-o", str(self.compiled), str(self.path)])
        return message or run(["vvp", "-n", str(self.compiled)])


def smallest(network, programs):
    """The network without everything that a difference from Icarus Verilog does not need."""
    differs = lambda: network.broken(programs.icarus(network))
    for inputs in [[one] for one in network.inputs]:
        network.inputs, kept = inputs, network.inputs
        if differs():
            break
        network.inputs = kept
    at = 0
    while at < len(network.parts):
        part = network.parts.pop(at)
        if not differs():
            network.parts.insert(at, part)
            at += 1
    for net in range(network.count):
        network.kinds[net], kind = "wire", network.kinds[net]
        if not differs():
            network.kinds[net] = kind
    return differs()


def cause(network, found):
    """Which rule the smallest network needs, and the levels that meet there as an example."""
    values = zip(found[1].split(), found[2].split())
    net, icarus, rules = next((at, *pair) for at, pair in enumerate(values) if pair[0] != pair[1])
    bits = network.inputs[found[0]][::-1]
    meeting = [levels for levels in network.meeting(net, bits) if levels != OPEN]
    has_ties = any("tran" in part[0] for part in network.parts)
    single = [min(levels) for levels in meeting if len(levels) == 1]
    if any(-level in single for level in single):
        rule = "7.10.1: two equal levels of 0 and 1 stay both possible, one of them is lost"
    elif has_ties:
        rule = "7.10.2: a range that comes through a `tran` loses its weak end, or keeps what is beaten"
    elif len(meeting) == 1:
        rule = "tables 7-5 to 7-8: an unknown control gives L or H, and not x; a switch keeps a range"
    else:
        rule = "7.10.2, a and b: levels of a range that a stronger one beats stay in it"
    levels = " + ".join(sorted(text(levels) for levels in meeting))
    return rule, f"{levels or 'a net behind it'} is {rules}, not {icarus}"


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--count", type=int, default=1000)
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--all", action="store_true", help="wired logic and resistive switches too, without Icarus")
    options = parser.parse_args()
    build = ["cargo", "build", "--release", "-q", "-p", "ohmic-verilog", "--example", "vrun"]
    subprocess.run(build, check=True, cwd=ROOT)
    wrong, others, causes, examples = 0, 0, Counter(), {}
    with tempfile.TemporaryDirectory() as folder:
        programs = Programs(folder)
        for seed in range(options.seed, options.seed + options.count):
            network = Network(seed, seed % 2 == 1, options.all)
            if found := network.broken(programs.own(network)):
                wrong += 1
                print(f"seed {seed}: line {found[0]} of Ohmic breaks the rules: {found[1]} | {found[2]}")
            if not options.all and network.broken(programs.icarus(network)):
                others += 1
                rule, example = cause(network, smallest(network, programs))
                causes[rule] += 1
                examples.setdefault(rule, example)
    print(f"{options.count} networks: Ohmic breaks the rules in {wrong}", "" if options.all else f"and Icarus Verilog in {others}")
    for name, number in causes.most_common():
        print(f"  {number:4} {name}\n         {examples[name]}")
    sys.exit(wrong > 0)


if __name__ == "__main__":
    main()
