#!/usr/bin/env python3
"""Compares random properties of SystemVerilog with their definition in IEEE 1800-2017, annex F.

No free simulator knows more than a small part of sequences. So this calculates by brute force which
events of random signals a sequence covers, as the annex defines it, and from this the time at which
each attempt of an assertion holds or fails. Ohmic has to say the same.

    cargo build --release -p ohmic-verilog --example vrun
    python3 tools/check_properties.py --count 200
"""

import argparse
import functools
import pathlib
import random
import re
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
EVENTS = 24
# Events behind the known ones at which every condition is true. They say what can still happen.
MORE = 26


def number_range(rng, least, most, is_open):
    low = rng.randint(least, most)
    kind = rng.random()
    if kind < 0.5:
        return low, low
    if is_open and kind < 0.65:
        return low, None
    return low, low + rng.randint(0, 2)


def sequence(rng, depth):
    kinds = ["value"] * 3
    if depth:
        kinds += ["chain"] * 4 + ["repeat"] * 2 + ["goto", "loose", "throughout", "or"]
    kind = rng.choice(kinds)
    if kind == "value":
        return kind, rng.choice("abc"), rng.random() < 0.3
    if kind == "chain":
        parts = [(number_range(rng, 0, 2, True), sequence(rng, depth - 1))]
        if rng.random() < 0.3:
            parts.append((number_range(rng, 0, 2, False), sequence(rng, depth - 1)))
        return kind, None if rng.random() < 0.15 else sequence(rng, depth - 1), tuple(parts)
    if kind == "repeat":
        return kind, sequence(rng, depth - 1), number_range(rng, 0, 2, True)
    if kind in ("goto", "loose"):
        return kind, sequence(rng, 0), number_range(rng, 0, 2, False)
    if kind == "throughout":
        return kind, sequence(rng, 0), sequence(rng, depth - 1)
    return kind, sequence(rng, depth - 1), sequence(rng, depth - 1)


def rule(rng, depth):
    kind = rng.choice(["sequence", "not", "implies", "implies", "next", "next", "and", "if"])
    if kind in ("sequence", "not") or not depth:
        return ("not" if kind == "not" else "sequence"), sequence(rng, 2)
    if kind == "and":
        return kind, rule(rng, depth - 1), rule(rng, depth - 1)
    if kind == "if":
        return kind, sequence(rng, 0), rule(rng, depth - 1), rule(rng, depth - 1)
    return kind, sequence(rng, 1), rule(rng, depth - 1)


def span(limits):
    low, high = limits
    return str(low) if low == high else f"{low}:{'$' if high is None else high}"


def text(node):
    kind = node[0]
    if kind == "value":
        return ("!" if node[2] else "") + node[1]
    if kind == "chain":
        out = "" if node[1] is None else text(node[1])
        for limits, part in node[2]:
            gap = span(limits)
            out += f" ##[{gap}] {text(part)}" if ":" in gap else f" ##{gap} {text(part)}"
        return f"({out.strip()})"
    if kind in ("repeat", "goto", "loose"):
        sign = {"repeat": "*", "goto": "->", "loose": "="}[kind]
        return f"({text(node[1])}[{sign}{span(node[2])}])"
    if kind in ("throughout", "or"):
        return f"({text(node[1])} {kind} {text(node[2])})"
    if kind == "sequence":
        return text(node[1])
    if kind == "not":
        return f"not {text(node[1])}"
    if kind == "and":
        return f"(({text(node[1])}) and ({text(node[2])}))"
    if kind == "if":
        return f"if ({text(node[1])}) ({text(node[2])}) else ({text(node[3])})"
    return f"{text(node[1])} {'|->' if kind == 'implies' else '|=>'} ({text(node[2])})"


class Trace:
    """The signals up to an event, with events behind it at which all is true."""

    def __init__(self, signals, known):
        self.signals, self.known, self.length = signals, known, known + MORE
        self.ends = functools.lru_cache(maxsize=None)(self.all_ends)

    def holds(self, value, at):
        if at >= self.known:
            return True
        return self.signals[value[1]][at] != value[2]

    def concat(self, starts, node):
        return frozenset(end for start in starts for end in self.ends(node, start))

    def copies(self, once, start, limits):
        low, high = limits
        found, now, count = set(), frozenset([start]), 0
        while now and count <= (self.length + low if high is None else high):
            if count >= low:
                if high is None and now <= found:
                    break
                found |= now
            now = frozenset(end for at in now for end in once(at))
            count += 1
        return frozenset(found)

    def all_ends(self, node, start):
        """Behind which events the sequence can end that begins at `start`. The start itself is the
        empty sequence."""
        kind = node[0]
        if kind == "value":
            fits = start < self.length and self.holds(node, start)
            return frozenset([start + 1] if fits else [])
        if kind == "or":
            return self.ends(node[1], start) | self.ends(node[2], start)
        if kind == "throughout":
            every = [start]
            while every[-1] < self.length and self.holds(node[1], every[-1]):
                every.append(every[-1] + 1)
            return self.ends(node[2], start) & frozenset(every)
        if kind == "repeat":
            return self.copies(lambda at: self.ends(node[1], at), start, node[2])
        if kind in ("goto", "loose"):
            off = ("value", node[1][1], not node[1][2])

            def waits(at):
                ends = [at]
                while ends[-1] < self.length and self.holds(off, ends[-1]):
                    ends.append(ends[-1] + 1)
                return ends

            def once(at):
                return [end for wait in waits(at) for end in self.ends(node[1], wait)]

            found = self.copies(once, start, node[2])
            if kind == "loose":
                found = frozenset(end for at in found for end in waits(at))
            return found
        # `##n` in front is `1 ##n`.
        first = frozenset([start + 1]) if node[1] is None else self.ends(node[1], start)
        for (low, high), part in node[2]:
            found = set()
            for gap in range(low, self.length if high is None else high + 1):
                for end in first:
                    if gap:
                        found |= self.ends(part, min(end + gap - 1, self.length))
                    elif end > start:
                        # Both share one event, so neither is empty.
                        found |= {last for last in self.ends(part, end - 1) if last > end - 1}
            first = frozenset(found)
        return first


def state(trace, node, start):
    """True if the property holds, False if it fails, None while that is open."""
    kind, known = node[0], trace.known
    if start >= known:
        return None
    if kind == "and":
        both = [state(trace, part, start) for part in node[1:]]
        return False if False in both else None if None in both else True
    if kind == "if":
        return state(trace, node[2 if trace.holds(node[1], start) else 3], start)
    ends = trace.ends(node[1], start)
    if kind in ("sequence", "not"):
        found = any(end <= known for end in ends)
        result = True if found else None if ends else False
        return result if kind == "sequence" or result is None else not result
    results = [None if end > known else state(trace, node[2], end - (kind == "implies")) for end in ends]
    return False if False in results else None if None in results else True


def can_be_empty(node):
    if node[0] in ("sequence", "not"):
        return 0 in Trace({}, 0).ends(node[1], 0)
    if node[0] in ("implies", "next"):
        return 0 in Trace({}, 0).ends(node[1], 0) or can_be_empty(node[2])
    return any(can_be_empty(part) for part in node[1:] if part[0] not in ("value",))


def expected(signals, node):
    lines = []
    open_ones = {}
    for known in range(1, EVENTS + 1):
        trace = Trace(signals, known)
        open_ones[known - 1] = True
        for start in list(open_ones):
            result = state(trace, node, start)
            if result is not None:
                del open_ones[start]
                lines.append(f"{known - 1} {int(result)}")
    return sorted(lines)


def module(signals, rules):
    words = [sum(bit << at for at, bit in enumerate(signals[name])) for name in "abc"]
    lines = ["module top;", "    logic clk = 0;", "    int n = 0;"]
    for name, word in zip("abc", words):
        lines.append(f"    logic [{EVENTS - 1}:0] all_{name} = {EVENTS}'h{word:x};")
        lines.append(f"    wire {name} = all_{name}[n];")
    for at, node in enumerate(rules):
        lines.append(f"    p{at}: assert property (@(posedge clk) {text(node)})")
        lines.append(f'        $display("{at} %0d 1", $sampled(n)); else $display("{at} %0d 0", $sampled(n));')
    lines += [f"    initial repeat ({EVENTS}) begin #1 clk = 1; #1 clk = 0; n++; end", "endmodule"]
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--count", type=int, default=100, help="how many modules")
    parser.add_argument("--rules", type=int, default=6, help="how many assertions in each")
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--ohmic", default=str(ROOT / "target/release/examples/vrun"))
    options = parser.parse_args()
    wrong = results = failures = 0
    with tempfile.TemporaryDirectory() as folder:
        for seed in range(options.seed, options.seed + options.count):
            rng = random.Random(seed)
            signals = {name: [rng.random() < 0.6 for _ in range(EVENTS)] for name in "abc"}
            rules = []
            while len(rules) < options.rules:
                node = rule(rng, 2)
                if not can_be_empty(node):
                    rules.append(node)
            path = pathlib.Path(folder) / "top.sv"
            path.write_text(module(signals, rules))
            run = subprocess.run([options.ohmic, str(path)], capture_output=True, text=True, timeout=60)
            for at, node in enumerate(rules):
                ours = sorted(re.findall(rf"^{at} (\d+ [01])$", run.stdout, re.M))
                right = expected(signals, node)
                results += len(right)
                failures += sum(line.endswith("0") for line in right)
                if ours != right:
                    wrong += 1
                    print(f"seed {seed}: {text(node)}\n  ours  {ours}\n  right {right}\n  {run.stderr[:400]}")
    total = options.count * options.rules
    print(f"{total - wrong} of {total} properties are right, with {results} results, {failures} of them failures")
    return wrong > 0


if __name__ == "__main__":
    sys.exit(main())
