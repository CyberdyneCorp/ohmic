#!/usr/bin/env python3
"""Compares the SystemVerilog of Ohmic with Icarus Verilog and Verilator.

    tools/compare_systemverilog.py                 the modules kept with the tests
    tools/compare_systemverilog.py --random 200    as many generated modules
    tools/compare_systemverilog.py --update        writes what Ohmic prints beside the kept modules

Icarus Verilog 12 (`iverilog -g2012`) knows only a part of the language, and Verilator 5 has no `x`
and no `z`. So the second line of each kept module says which of them print the same, and why the
others do not. This script checks that this is still so. Our side is the example `vrun` of the crate
`ohmic-verilog`, which this script builds.
"""

import argparse
import random
import re
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
KEPT = ROOT / "crates/ohmic-verilog/tests/system"
OWN = ROOT / "target/release/examples/vrun"
WIDTHS = [1, 2, 3, 5, 8, 13, 16, 24, 31, 32, 33, 48, 64, 70]


def run(command, folder, limit=300):
    """The status of a program and what it writes. `timeout` also ends what the program started."""
    command = ["timeout", "-k", "2", str(limit), *command]
    done = subprocess.run(command, capture_output=True, cwd=folder)
    if done.returncode in (124, 137):
        return None, "it did not end\n"
    return done.returncode, done.stdout.decode("latin-1")


def icarus(path, folder):
    """What Icarus Verilog prints, or nothing if it does not know the language of the file."""
    compiled = str(Path(folder) / f"{path.stem}.vvp")
    status, _ = run(["iverilog", "-g2012", "-o", compiled, str(path)], folder)
    if status != 0:
        return None
    status, text = run(["vvp", "-n", compiled], folder, 20)
    return re.sub(r".*\$finish called.*\n", "", text) if status == 0 else None


def verilator(path, folder):
    """What Verilator prints, or nothing if it does not know the language of the file."""
    build = str(Path(folder) / path.stem)
    flags = ["-Wno-fatal", "-Wno-lint", "-Wno-style", "--x-initial", "0", "-O0", "-CFLAGS", "-O0"]
    command = ["verilator", "--binary", "--timing", "--assert", *flags, "-Mdir", build, "--top-module", "top"]
    status, _ = run([*command, str(path)], folder)
    if status != 0:
        return None
    status, text = run([f"{build}/Vtop"], folder, 20)
    return re.sub(r"^- .*\n", "", text, flags=re.M) if status == 0 else None


PROGRAMS = {"icarus": icarus, "verilator": verilator}


def own(path):
    """What Ohmic prints, without the numbers of `cover`, which the others keep to themselves."""
    text = run([str(OWN), str(path)], ROOT)[1]
    return re.sub(r".*: the cover .* was true \d+ times?\n", "", text)


def first_difference(ours, theirs):
    """The first line that differs, or nothing."""
    ours, theirs = ours.lower().splitlines(), theirs.lower().splitlines()
    for number, (a, b) in enumerate(zip(ours, theirs), 1):
        if a != b:
            return f"line {number}\n  own    {a}\n  other  {b}"
    return None if len(ours) == len(theirs) else f"{len(ours)} lines instead of {len(theirs)}"


def check_kept(path, folder):
    """Problems with a kept module."""
    text = path.read_text()
    said = re.search(r"^// Same in: (.*?)\.", text, re.M)
    named = {name.strip() for name in said.group(1).split(",")} - {"none"} if said else set()
    ours = own(path)
    for name, program in PROGRAMS.items():
        theirs = program(path, folder)
        difference = "it does not run" if theirs is None else first_difference(ours, theirs)
        if name in named and difference:
            yield f"{path.name}, {name}: {difference}"
        if name not in named and not difference:
            yield f"{path.name}: {name} prints the same, and the module does not say so"


class Generator:
    """Writes modules from a random seed. All values are known, as Verilator has no others."""

    def __init__(self, seed):
        self.random = random.Random(seed)
        self.names = []
        self.fields = {}

    def pick(self, items):
        return self.random.choice(items)

    def plain_type(self):
        """A type of bits, with its text and width."""
        words = {"byte": 8, "shortint": 16, "int": 32, "longint": 64}
        if self.random.random() < 0.3:
            word = self.pick(list(words))
            return word + self.pick(["", " unsigned"]), words[word]
        width = self.pick(WIDTHS)
        sign = self.pick(["", "signed "])
        return f"{self.pick(['logic', 'bit'])} {sign}[{width - 1}:0]", width

    def value(self, width):
        return f"{width}'h{self.random.getrandbits(width):x}"

    def leaf(self):
        name, width = self.pick(self.names)
        kind = self.random.random()
        if kind < 0.6:
            return name
        if kind < 0.75:
            return self.value(self.pick(WIDTHS))
        if kind < 0.85:
            return self.pick(["1", "-3", "17", "'1", "'0"])
        # An index of `p` or `p[0]` counts elements and not bits.
        is_array = name.startswith("p") and name.count("[") < 2
        return name if is_array else f"{name}[{self.random.randrange(width)}]"

    def expression(self, depth):
        if depth <= 0:
            return self.leaf()
        inner = lambda: self.expression(depth - 1)
        kind = self.random.random()
        if kind < 0.35:
            return f"({inner()} {self.pick(['+', '-', '*', '&', '|', '^'])} {inner()})"
        if kind < 0.45:
            return f"({inner()} {self.pick(['==', '!=', '<', '>=', '==='])} {inner()})"
        if kind < 0.55:
            return f"({inner()} {self.pick(['<<', '>>', '>>>'])} {self.random.randrange(40)})"
        if kind < 0.62:
            return f"({inner()} != 0 ? {inner()} : {inner()})"
        if kind < 0.7:
            word = self.pick(["int", "byte", "shortint", "longint", "signed", "unsigned", "7", "20"])
            return f"{word}'({inner()})"
        if kind < 0.76:
            # Verilator takes only constants of the same width here.
            name, width = self.pick(self.names)
            low, high, other = (self.value(width) for _ in range(3))
            return f"({name} inside {{[{low}:{high}], {other}}})"
        if kind < 0.82:
            name, width = self.pick(self.names)
            return f"{self.pick(['$countones', '$onehot', '$onehot0', '$bits'])}({name})"
        if kind < 0.9:
            parts = [self.pick(self.names)[0] for _ in range(2)]
            return f"{{{', '.join(parts)}}}"
        return f"{self.pick(['~', '-', '!', '^', '&', '|'])}({inner()})"

    def structure(self, name):
        members = [(f"m{at}", *self.plain_type()) for at in range(self.random.randrange(2, 5))]
        self.fields[name] = members
        body = " ".join(f"{kind} {member};" for member, kind, _ in members)
        return f"    typedef struct packed {{ {body} }} {name};"

    def values(self):
        """Types, assignments with operators, structures and arrays."""
        lines = ["`timescale 1ns/1ns", "module top;", self.structure("one_t"), self.structure("two_t")]
        targets = []
        for at in range(4):
            kind, width = self.plain_type()
            lines.append(f"    {kind} v{at} = {self.value(width)};")
            targets.append((f"v{at}", width))
        for name in ("one_t", "two_t"):
            total = sum(width for _, _, width in self.fields[name])
            lines.append(f"    {name} s_{name} = {self.value(total)};")
            targets.append((f"s_{name}", total))
            targets += [(f"s_{name}.{member}", width) for member, _, width in self.fields[name]]
        rows, columns, width = self.random.randrange(2, 5), self.random.randrange(2, 4), self.pick([4, 7, 8])
        lines.append(f"    logic [{rows - 1}:0][{columns - 1}:0][{width - 1}:0] p = {self.value(min(rows * columns * width, 60))};")
        targets.append(("p", rows * columns * width))
        targets += [(f"p[{at}]", columns * width) for at in range(rows)]
        targets += [(f"p[{at}][{at % columns}]", width) for at in range(rows)]
        kind, width = self.plain_type()
        lines.append(f"    {kind} u [{rows}];")
        self.names = list(targets)
        given = self.expression(2)
        lines.append(f"    function automatic {self.plain_type()[0]} f({self.plain_type()[0]} a, {self.plain_type()[0]} b = {self.value(5)});")
        lines.append(f"        for (int i = 0; i < 3; i++) begin a += b; if (a[0]) continue; b ^= i; end")
        lines.append("        return a - b;")
        lines.append("    endfunction")
        lines.append(f"    initial begin\n        #1;\n        foreach (u[i]) u[i] = {given};")
        for _ in range(25):
            name, width = self.pick(targets)
            sign = self.pick(["=", "=", "=", "+=", "-=", "^=", "|=", "&=", "*=", "<<=", ">>=", ">>>="])
            value = str(self.random.randrange(20)) if ">" in sign or "<" in sign else self.expression(2)
            kind = self.random.random()
            if kind < 0.1:
                lines.append(f"        {name}{self.pick(['++', '--'])};")
            elif kind < 0.2:
                lines.append(f"        u[{self.random.randrange(rows)}] {sign} {value};")
            elif kind < 0.3:
                lines.append(f"        {name} = f({value}{self.pick(['', ', ' + self.leaf()])});")
            elif kind < 0.38:
                # Verilator puts a shorter stream at the wrong end, against 11.4.14.3.
                fitting = [source for source, size in targets if size == width]
                lines.append(f"        {name} = {{<<{self.pick(['', '4', '8', 'byte'])} {{{self.pick(fitting)}}}}};")
            else:
                lines.append(f"        {name} {sign} {value};")
            lines.append(f'        $display("%h %0d", {name}, {name});')
        lines += [f'        $display("%h", {name});' for name, _ in targets]
        lines.append('        foreach (u[i]) $display("%0d %0d", i, u[i]);')
        return "\n".join(lines + ["    end", "endmodule", ""])

    def machine(self):
        """A state machine with an enumeration, and a structure and an array as ports."""
        count = self.random.randrange(3, 7)
        states = ", ".join(f"S{at}" for at in range(count))
        width = self.pick([4, 8, 12])
        lines = ["`timescale 1ns/1ns", "package p;", f"    typedef enum logic [2:0] {{{states}}} state_t;"]
        lines.append(f"    typedef struct packed {{ logic go; logic [{width - 1}:0] a; logic signed [{width - 1}:0] b; }} in_t;")
        lines += ["endpackage", "module dut import p::*; (input logic clk, rst, input in_t in, output state_t state,"]
        lines.append(f"        output logic [{width - 1}:0] sum [3]);")
        lines.append("    state_t next;")
        self.names = [("in.a", width), ("in.b", width), ("sum[0]", width), ("sum[1]", width), ("in", 2 * width + 1)]
        lines.append("    always_comb begin\n        next = state;\n        unique case (state)")
        for at in range(count):
            text = f"if ({self.expression(1)}) next = S{self.random.randrange(count)};"
            if self.random.random() < 0.5:
                text += f" else if (in.go) next = S{self.random.randrange(count)};"
            lines.append(f"            S{at}: {text}")
        lines.append("            default: next = S0;\n        endcase\n    end")
        lines.append("    always_ff @(posedge clk or posedge rst)")
        lines.append("        if (rst) begin state <= S0; sum <= '{default: '0}; end\n        else begin")
        lines.append("            state <= next;")
        lines.append(f"            sum[0] <= {self.expression(2)};")
        lines.append(f"            if (state inside {{S1, [S2:S{count - 1}]}}) sum[1] <= sum[0] + {self.expression(1)};")
        lines.append(f"            for (int i = 1; i < 3; i++) if (in.a[i]) sum[i] <= sum[i-1] ^ {self.expression(1)};")
        lines += ["        end", "endmodule", "module top;", "    import p::*;"]
        lines.append(f"    logic clk = 0, rst = 0; in_t in = '0; state_t state; logic [{width - 1}:0] sum [3];")
        lines.append(f"    int unsigned seed = {self.random.randrange(1, 1 << 30)};")
        lines.append("    dut d(.*);\n    initial begin\n        #1 rst = 1; #1 rst = 0;")
        lines.append("        repeat (40) begin")
        lines.append("            seed = seed * 1103515245 + 12345; in = seed >> 5;")
        lines.append("            #4 clk = 1; #1 clk = 0;")
        lines.append('            #1 $display("%0d %h %h %h", state, sum[0], sum[1], sum[2]);')
        return "\n".join(lines + ["        end", "    end", "endmodule", ""])

    def number(self):
        """A calculation with the integers of the module with lists. Verilator reads foreign memory for elements
        that are not there, so nothing asks for them."""
        choices = ["a", "b", "q.size()", "(q.size() > 0 ? q[0] : 3)", "(q.size() > 0 ? q[$] : 4)", "s.len()", "m.num()", 'm.exists("k1")', "n.exists(3)", "t.size()",
                   "q.sum()", "q.xor()", "s.atoi()", '(s.compare("k2") < 0)', "d[1]", "d.size()",
                   str(self.random.randrange(-9, 99))]
        first = self.pick(choices)
        return first if self.random.random() < 0.5 else f"({first} {self.pick(['+', '-', '*', '^'])} {self.pick(choices)})"

    def text(self):
        parts = ["s", "t[0]", f'"k{self.random.randrange(4)}"', "s.toupper()", "s.substr(1, 3)", '$sformatf("%0d", a)',
                 '$sformatf("%h-%s", b, s.tolower())']
        first = self.pick(parts)
        return first if self.random.random() < 0.6 else f"{{{first}, {self.pick(parts)}}}"

    def change(self):
        """A statement that changes a list, a map or a text."""
        number, text, key = self.number(), self.text(), f'"k{self.random.randrange(4)}"'
        place = self.random.randrange(4)
        # Verilator sorts numbers with a sign as if they had none.
        signed = "with (item ^ 32'h8000_0000)"
        return self.pick([
            f"q.push_back({number});", f"q.push_back({number});", f"q.push_front({number});",
            f"if (q.size() > {place}) q.insert({place}, {number});", f"if (q.size() > {place}) q.delete({place});",
            "if (q.size() > 0) a = q.pop_front();", "if (q.size() > 0) b = q.pop_back();",
            f"if (q.size() > {place}) q[{place}] = {number};", f"q = {{q, {number}, {number}}};",
            f"if (q.size() > {place}) q = q[{place}:$];", f"q.sort() {signed};", f"q.rsort() {signed};", "q.reverse();",
            f"q = q.find with (item > {number});", "f = q.find_first_index with (item < 5); a = f.size();",
            f"d = new[{place + 2}](d); d[{place}] = {number};", "foreach (d[i]) d[i] += i;", f"a = {number};", f"b = {number};", "a = q.sum() with (item & 7);", "f = q.unique; b = f.size();",
            f"m[{key}] = {number};", f"m[{key}] += {place};", f"m.delete({key});", "foreach (m[i]) a += m[i];",
            f"n[{place}] = {number};", f"n.delete({place});", "foreach (n[i]) b ^= n[i] + i;", f"t.push_back({text});",
            f"s = {text};", f"if (s.len() > 40) s = {key};", "t.sort();", "if (t.size() > 3) t.delete();",
            f"if ({text} < {text}) a++; else b--;", "foreach (q[i]) if (q[i] < 0) q[i] = -q[i];", "if (s.len() > 1) s[1] = \"x\";",
        ])

    def lists(self):
        """Queues, dynamic and associative arrays and strings, all of which are shown after each change."""
        lines = ["`timescale 1ns/1ns", "module top;", "    int q[$], f[$], d[], m[string], n[int unsigned], a = 1, b = 2;"]
        lines.append('    string s = "k0", t[$];')
        lines += ["    task show();", '        $write("%0d %0d %s %0d:", a, b, s, q.size());',
                  '        foreach (q[i]) $write(" %0d", q[i]);', '        $write(" |"); foreach (d[i]) $write(" %0d", d[i]);',
                  '        $write(" |"); foreach (m[i]) $write(" %s=%0d", i, m[i]);',
                  '        $write(" |"); foreach (n[i]) $write(" %0d=%0d", i, n[i]);',
                  '        $write(" |"); foreach (t[i]) $write(" %s", t[i]);', '        $display("");', "    endtask"]
        lines.append("    initial begin\n        d = new[3];")
        for _ in range(60):
            lines.append(f"        {self.change()} show();")
        return "\n".join(lines + ["        $finish;", "    end", "endmodule", ""])

    def tag(self):
        self.tags = getattr(self, "tags", 0) + 1
        return f'$display("%0t p{self.tags}", $time);'

    def pause(self):
        """A delay so long that two things hardly happen at the same time."""
        return self.random.randrange(1, 100000)

    def process(self, depth):
        """The statements of a process that starts others and may stop them."""
        lines = []
        for _ in range(self.random.randrange(1, 5)):
            kind = self.random.random() if depth > 0 else self.random.random() * 0.5
            if kind < 0.3:
                lines.append(f"#{self.pause()} {self.tag()}")
            elif kind < 0.4:
                lines.append(f"work({self.random.randrange(100)}, {self.pause()});")
            elif kind < 0.5:
                lines.append(f"box.put({self.random.randrange(100)});")
            elif kind < 0.62:
                # Verilator lets all copies of a loop have the last value of a variable, so nothing asks for it.
                for _ in range(self.random.randrange(1, 5)):
                    lines.append(f"fork begin #{self.pause()} {self.tag()} #{self.pause()} {self.tag()} end join_none")
            elif kind < 0.7:
                lines.append(f"wait fork; {self.tag()}")
            elif kind < 0.76:
                # Verilator starts the parts of a `join_none` at once, and not when the process waits.
                lines.append(f"#{self.pause()} disable fork; {self.tag()}")
            else:
                parts = [f"begin\n{self.process(depth - 1)}\nend" for _ in range(self.random.randrange(1, 4))]
                lines += ["fork", *parts, f"{self.pick(['join', 'join_any', 'join_none'])} {self.tag()}"]
        return "\n".join(lines)

    def forks(self):
        """Processes that start, wait for and stop each other, and send messages."""
        lines = ["`timescale 1ns/1ns", "module top;", "    mailbox #(int) box = new();", "    task automatic work(int id, int pause);",
                 "        int own = id * 3;", '        #(pause) own += id; $display("%0t work %0d %0d", $time, id, own);', "    endtask",
                 '    initial forever begin int n; box.get(n); $display("%0t got %0d", $time, n); end']
        for _ in range(3):
            lines.append(f"    initial begin\n{self.process(3)}\n    end")
        return "\n".join(lines + ["    initial #3000000 $finish;", "endmodule", ""])


def check_random(path, folder):
    """Says where a generated module gives other results in Verilator."""
    ours, theirs = own(path), verilator(path, folder)
    if theirs is None:
        return [f"{path.name}: Verilator does not run it"]
    if "_forks_" in path.name:
        # The standard leaves the order open in which processes go on at one time.
        ours, theirs = ("\n".join(sorted(text.splitlines())) for text in (ours, theirs))
    difference = first_difference(ours, theirs)
    return [f"{path.name}, verilator: {difference}"] if difference else []


def generated(options, folder):
    target = (options.write or Path(folder)).resolve()
    target.mkdir(parents=True, exist_ok=True)
    for seed in range(options.seed, options.seed + options.random):
        kind = options.kind or ("values" if seed % 2 else "machine")
        path = target / f"random_{kind}_{seed}.sv"
        path.write_text(getattr(Generator(seed), kind)())
        yield path


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--random", type=int, default=0, metavar="N", help="compare N generated modules")
    parser.add_argument("--seed", type=int, default=1, help="where the generated modules begin")
    parser.add_argument("--kind", choices=["values", "machine", "lists", "forks"], help="only modules of this kind")
    parser.add_argument("--write", type=Path, metavar="FOLDER", help="keep the generated modules there")
    parser.add_argument("--update", action="store_true", help="write what Ohmic prints")
    parser.add_argument("--jobs", type=int, default=4, help="how many modules to run at once")
    options = parser.parse_args()
    build = ["cargo", "build", "--release", "-q", "-p", "ohmic-verilog", "--example", "vrun"]
    subprocess.run(build, check=True, cwd=ROOT)
    with tempfile.TemporaryDirectory() as folder:
        check = check_random if options.random else check_kept
        paths = list(generated(options, folder)) if options.random else sorted(KEPT.glob("*.sv"))
        if options.update:
            for path in paths:
                path.with_suffix(".out").write_text(own(path))
        with ThreadPoolExecutor(options.jobs) as pool:
            problems = list(pool.map(lambda path: list(check(path, folder)), paths))
    for problem in (line for lines in problems for line in lines):
        print(problem)
    failures = sum(map(bool, problems))
    print(f"{len(paths) - failures} of {len(paths)} modules are as expected")
    sys.exit(failures > 0)


if __name__ == "__main__":
    main()
