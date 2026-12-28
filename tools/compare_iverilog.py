#!/usr/bin/env python3
"""Compares the digital Verilog of Ohmic with Icarus Verilog.

    tools/compare_iverilog.py                      the modules kept with the tests
    tools/compare_iverilog.py --random 500         as many generated modules
    tools/compare_iverilog.py --update             writes what Icarus prints beside the kept modules
    tools/compare_iverilog.py --time               the time that each program needs

Icarus Verilog has to be installed (`iverilog` and `vvp`). Our side is the example `vrun` of the
crate `ohmic-verilog`, which this script builds.
"""

import argparse
import random
import re
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
KEPT = ROOT / "crates/ohmic-verilog/tests/modules"
DUMPS = ROOT / "crates/ohmic-verilog/tests/dumps"
OWN = ROOT / "target/release/examples/vrun"

JOINT = ["+", "-", "*", "&", "|", "^", "~^"]
COMPARE = ["==", "!=", "===", "!==", "<", "<=", ">", ">="]
SHIFT = ["<<", ">>", "<<<", ">>>"]
UNARY = ["+", "-", "~", "!", "&", "~&", "|", "~|", "^", "~^"]


class Generator:
    """Writes modules from a random seed."""

    def __init__(self, seed):
        self.random = random.Random(seed)
        self.signals = []

    def pick(self, items):
        return self.random.choice(items)

    def width(self):
        return self.pick([1, 2, 3, 4, 7, 8, 9, 16, 31, 32, 33, 63, 64, 65, 100, 130])

    def literal(self, width=None, unknown=0.1):
        width = width or self.width()
        sign = self.pick(["", "s"])
        letters = "01xz" if self.random.random() < unknown else "01"
        return f"{width}'{sign}b" + "".join(self.pick(letters) for _ in range(width))

    def leaf(self):
        kind = self.random.random()
        name, width, _ = self.pick(self.signals)
        if kind < 0.55:
            return name
        if kind < 0.65 and width > 1:
            return f"{name}[{self.random.randrange(width)}]"
        if kind < 0.75 and width > 1:
            low = self.random.randrange(width)
            return f"{name}[{self.random.randrange(low, width)}:{low}]"
        if kind < 0.8 and width > 4:
            index = self.pick(self.signals)[0]
            return f"{name}[{index}{self.pick([' +: ', ' -: '])}{self.random.randrange(1, 5)}]"
        if kind < 0.9:
            return str(self.random.randrange(-3, 40)) if self.random.random() < 0.5 else self.literal()
        return self.literal()

    def expression(self, depth):
        if depth == 0:
            return f"({self.leaf()})"
        inner = lambda: self.expression(depth - 1 - self.random.randrange(2) if depth > 1 else 0)
        kind = self.random.random()
        if kind < 0.05:
            # Icarus Verilog 12 divides wrongly, or without an end, beyond 64 bits.
            names = [name for name, width, _ in self.signals if width <= 64]
            if names:
                return f"{{({self.pick(names)} {self.pick(['/', '%'])} {self.pick(names)})}}"
        if kind < 0.35:
            return f"({inner()} {self.pick(JOINT)} {inner()})"
        if kind < 0.45:
            return f"({inner()} {self.pick(COMPARE)} {inner()})"
        if kind < 0.55:
            return f"({inner()} {self.pick(SHIFT)} {self.pick([str(self.random.randrange(70)), inner()])})"
        if kind < 0.65:
            return f"({self.pick(UNARY)}{inner()})"
        if kind < 0.7:
            return f"({inner()} {self.pick(['&&', '||'])} {inner()})"
        if kind < 0.8:
            return f"(^{inner()} === 1'b1 ? {inner()} : {inner()})"
        if kind < 0.86:
            return f"{{{self.sized()}, {self.sized()}}}"
        if kind < 0.9:
            return f"{{{self.random.randrange(1, 4)}{{{self.sized()}}}}}"
        if kind < 0.96:
            return f"{self.pick(['$signed', '$unsigned'])}({inner()})"
        return f"({inner()} ** {self.random.randrange(5)})"

    def sized(self):
        name = self.pick(self.signals)[0]
        return self.pick([name, self.literal(), f"({name} + {self.pick(self.signals)[0]})"])

    def expressions(self):
        """All operators with many widths and signs."""
        self.signals = [(f"s{i}", self.width(), self.pick(["", "signed "])) for i in range(6)]
        lines = ["`timescale 1ns/1ns", "module top;"]
        for name, width, sign in self.signals:
            lines.append(f"    reg {sign}[{width - 1}:0] {name};")
        outputs = []
        for i in range(8):
            width = self.width()
            sign = self.pick(["", "signed "])
            outputs.append(f"w{i}")
            lines.append(f"    wire {sign}[{width - 1}:0] w{i} = {self.expression(self.random.randrange(1, 5))};")
        lines.append("    initial begin")
        for _ in range(12):
            for name, width, _ in self.signals:
                lines.append(f"        {name} = {self.literal(width, 0.15)};")
            lines.append("        #1;")
            lines += [f'        $display("%b", {name});' for name in outputs]
            lines.append(f'        $display("%d %h %0d", {self.expression(2)}, {self.expression(2)}, {self.expression(2)});')
        return "\n".join(lines + ["    end", "endmodule", ""])

    def statement(self, depth, indent):
        pad = "    " * indent
        name, width, _ = self.pick(self.state)
        if depth == 0 or self.random.random() < 0.3:
            target = name
            if width > 2 and self.random.random() < 0.3:
                low = self.random.randrange(width - 1)
                target = f"{name}[{self.random.randrange(low, width)}:{low}]"
            return f"{pad}{target} <= {self.expression(2)};\n"
        kind = self.random.random()
        inner = lambda: self.statement(depth - 1, indent + 1)
        if kind < 0.4:
            text = f"{pad}if ({self.expression(1)})\n{inner()}"
            return text + (f"{pad}else\n{inner()}" if self.random.random() < 0.6 else "")
        if kind < 0.7:
            return f"{pad}begin\n{inner()}{inner()}{pad}end\n"
        subject = f"{name}[1:0]" if width > 1 else f"{{{name}, in0[0]}}"
        items = "".join(f"{pad}2'd{i}:\n{inner()}" for i in range(self.random.randrange(1, 4)))
        return f"{pad}{self.pick(['case', 'casez', 'casex'])} ({subject})\n{items}{pad}default:\n{inner()}{pad}endcase\n"

    def machine(self):
        """A state machine with several registers in two modules, and random inputs."""
        self.state = [(f"r{i}", self.pick([1, 2, 3, 4, 8, 13, 33]), "") for i in range(4)]
        inputs = [(f"in{i}", self.pick([2, 3, 8, 16]), "") for i in range(3)]
        self.signals = self.state + inputs
        ports = "".join(f", input [{w - 1}:0] {n}" for n, w, _ in inputs)
        ports += "".join(f", output reg [{w - 1}:0] {n}" for n, w, _ in self.state)
        lines = ["`timescale 1ns/1ns", f"module dut(input clk, input rst{ports}, output [31:0] sum);"]
        lines.append("    always @(posedge clk or posedge rst)")
        lines.append("        if (rst) begin")
        lines += [f"            {n} <= {self.random.randrange(1 << min(w, 20))};" for n, w, _ in self.state]
        lines.append("        end else begin")
        lines += [self.statement(3, 3).rstrip("\n") for _ in range(4)]
        lines += ["        end", f"    assign sum = {self.expression(3)};", "endmodule", "module top;"]
        lines.append("    reg clk = 0, rst = 0; wire [31:0] sum;")
        lines += [f"    reg [{w - 1}:0] {n};" for n, w, _ in inputs]
        lines += [f"    wire [{w - 1}:0] {n};" for n, w, _ in self.state]
        names = [n for n, _, _ in inputs + self.state]
        lines.append(f"    dut d(clk, rst, {', '.join(names)}, sum);")
        lines.append("    reg [31:0] seed; integer i;")
        lines.append("    initial begin")
        lines.append(f"        seed = {self.random.randrange(1, 1 << 30)}; {'; '.join(n + ' = 0' for n, _, _ in inputs)};")
        lines.append("        #1 rst = 1; #1 rst = 0;")
        lines.append("        for (i = 0; i < 60; i = i + 1) begin")
        for at, (n, _, _) in enumerate(inputs):
            lines.append(f"            seed = seed * 1103515245 + 12345; {n} = seed >> {8 + at};")
        lines.append("            #4 clk = 1; #1 clk = 0;")
        shown = ", ".join(n for n, _, _ in self.state)
        lines.append(f'            #1 $display("%0d {"%h " * len(self.state)}%h", i, {shown}, sum);')
        return "\n".join(lines + ["        end", "    end", "endmodule", ""])


def run(command, limit=60):
    try:
        done = subprocess.run(command, capture_output=True, timeout=limit)
    except subprocess.TimeoutExpired:
        return None, "it did not end\n"
    return done.returncode, done.stdout.decode("latin-1") + done.stderr.decode("latin-1")


def language(path):
    """The flag for the language of a file: nets with real numbers belong to Verilog-AMS."""
    return "-gverilog-ams" if "wreal" in path.read_text() else "-g2005"


def icarus(path, folder):
    compiled = Path(folder) / "compiled.vvp"
    status, text = run(["iverilog", language(path), "-gspecify", "-o", str(compiled), str(path)])
    if status != 0:
        return None, text
    return run(["vvp", "-n", str(compiled)])


def compare(path, folder):
    """The first line that differs, or nothing."""
    status, reference = icarus(path, folder)
    if status != 0:
        return f"Icarus Verilog fails: {reference.strip()[-300:]}"
    _, own = run([str(OWN), str(path)])
    # Digits of which only some bits exist or are unknown have `x` or `X` without a clear rule.
    ours, theirs = own.lower().splitlines(), reference.lower().splitlines()
    for number, (a, b) in enumerate(zip(ours, theirs), 1):
        if a != b:
            return f"line {number}\n  own    {a}\n  icarus {b}"
    return None if len(ours) == len(theirs) else f"{len(ours)} lines instead of {len(theirs)}"


def update_dumps(folder):
    """Writes the value change dumps of Icarus Verilog, without the date."""
    for path in sorted(DUMPS.glob("*.v")):
        compiled = Path(folder) / "compiled.vvp"
        subprocess.run(["iverilog", language(path), "-gspecify", "-o", str(compiled), str(path)], check=True)
        subprocess.run(["vvp", "-n", str(compiled)], check=True, cwd=folder, capture_output=True)
        text = (Path(folder) / f"{path.stem}.vcd").read_text()
        path.with_suffix(".vcd").write_text(re.sub(r"\$date.*?\$end\n", "", text, flags=re.S))


def measure(folder):
    for path in sorted((KEPT.parent / "speed").glob("*.v")):
        compiled = Path(folder) / "compiled.vvp"
        subprocess.run(["iverilog", language(path), "-gspecify", "-o", str(compiled), str(path)], check=True)
        times = []
        for command in (["vvp", "-n", str(compiled)], [str(OWN), str(path)]):
            best = min(timed(command) for _ in range(3))
            times.append(best)
        print(f"{path.stem:12} icarus {times[0]:6.2f} s   own {times[1]:6.2f} s   {times[1] / times[0]:5.2f} times")


def timed(command):
    start = time.perf_counter()
    subprocess.run(command, check=True, capture_output=True)
    return time.perf_counter() - start


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--random", type=int, default=0, metavar="N", help="compare N generated modules")
    parser.add_argument("--seed", type=int, default=1, help="where the generated modules begin")
    parser.add_argument("--write", type=Path, metavar="FOLDER", help="keep the generated modules there")
    parser.add_argument("--update", action="store_true", help="write the output of Icarus Verilog")
    parser.add_argument("--time", action="store_true", help="measure both programs")
    options = parser.parse_args()
    build = ["cargo", "build", "--release", "-q", "-p", "ohmic-verilog", "--example", "vrun"]
    subprocess.run(build, check=True, cwd=ROOT)
    failures = 0
    with tempfile.TemporaryDirectory() as folder:
        if options.time:
            return measure(folder)
        if options.update:
            update_dumps(folder)
        paths = sorted(KEPT.glob("*.v"))
        if options.random:
            target = options.write or Path(folder)
            paths = []
            for seed in range(options.seed, options.seed + options.random):
                generator = Generator(seed)
                kind = "expressions" if seed % 2 else "machine"
                path = target / f"random_{kind}_{seed}.v"
                path.write_text(getattr(generator, kind)())
                paths.append(path)
        for path in paths:
            if options.update:
                _, text = icarus(path, folder)
                path.with_suffix(".out").write_text(text)
            difference = compare(path, folder)
            if difference:
                failures += 1
                print(f"{path.name}: {difference}")
    print(f"{len(paths) - failures} of {len(paths)} modules agree")
    sys.exit(failures > 0)


if __name__ == "__main__":
    main()
