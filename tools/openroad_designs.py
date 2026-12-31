"""The designs of `compare_openroad.py`: their sources, what their inputs do, and what their registers hold.

A design is either in the folder `openroad` beside this file or among the examples in the image of
OpenROAD-flow-scripts. Icarus Verilog runs the source with the same inputs as the simulation of the transistors.
"""

import re
import subprocess
from dataclasses import dataclass, field, replace

FIRST = 2e-9  # the first rising edge
SETTLED = 0.1e-9  # how long before the next edge the registers are read
SUPPLIES = ("VDD", "VSS")


@dataclass(frozen=True)
class Bench:
    name: str  # of the module, too
    sources: tuple  # in `openroad`, or in the image below `designs/src`
    periods: dict  # the clock in ns for each platform
    start: dict  # the inputs at first
    steps: tuple  # what the inputs do after each rising edge, from the first edge on
    utilization: int = 0  # percent, instead of that of the platform
    input_delay: float = 0.4e-9  # when the inputs change after each rising edge
    step: str = "5p"  # the largest step of the simulations
    # How long the supply takes from zero. With thousands of cells, the operating point at the full supply takes longer
    # than all that follows.
    power_up: float = 0.0
    all_pins: bool = True  # save the voltage at every pin, or only one for each net
    # Registers for which Yosys has a flip-flop for each state instead of the number, with these states.
    states: dict = field(default_factory=dict)

    @property
    def in_image(self):
        return "/" in self.sources[0]

    def source_of(self, name):
        """What a flip-flop holds, in the words of the source."""
        whole, _, bit = name.partition("[")
        return f"(dut.{whole} == {self.states[whole][int(bit[:-1])]})" if whole in self.states else f"dut.{name}"

    def shortened(self, cycles):
        return replace(self, steps=self.steps[:cycles]) if cycles else self


def instruction(kind, rd=0, rs1=0, rs2=0, value=0):
    """An instruction of RV32I as a number."""
    codes = {"add": (0, 0), "sub": (0, 32), "sll": (1, 0), "slt": (2, 0), "xor": (4, 0), "srl": (5, 0), "or": (6, 0)}
    if kind in codes:
        middle, top = codes[kind]
        return top << 25 | rs2 << 20 | rs1 << 15 | middle << 12 | rd << 7 | 0x33
    if kind == "addi":
        return (value & 0xFFF) << 20 | rs1 << 15 | rd << 7 | 0x13
    if kind == "lui":
        return value << 12 | rd << 7 | 0x37
    if kind == "lw":
        return (value & 0xFFF) << 20 | rs1 << 15 | 2 << 12 | rd << 7 | 0x03
    if kind == "sw":
        return (value >> 5 & 0x7F) << 25 | rs2 << 20 | rs1 << 15 | 2 << 12 | (value & 0x1F) << 7 | 0x23
    raise ValueError(kind)


PROGRAM = (
    instruction("addi", rd=1, value=-1),  # x1 = FFFFFFFF
    instruction("lui", rd=2, value=0x12345),  # x2 = 12345000
    instruction("addi", rd=3, value=1),  # x3 = 1
    instruction("add", rd=4, rs1=1, rs2=3),  # carries through all bits: x4 = 0
    instruction("lw", rd=5, rs1=2, value=0x678),
    instruction("xor", rd=6, rs1=5, rs2=1),
    instruction("sub", rd=7, rs1=4, rs2=3),  # borrows through all bits
    instruction("sll", rd=8, rs1=6, rs2=3),
    instruction("slt", rd=9, rs1=7, rs2=3),
    instruction("sw", rs1=2, rs2=8, value=0x7C),
)
NOTHING = instruction("addi")

BENCHES = {
    "counter": Bench(
        "counter",
        ("counter.v",),
        {"sky130hd": 2.0, "ihp-sg13g2": 2.0},
        {"rst_n": 0, "load": 0, "en": 1, "data": 0},
        # The counter goes 0, FE, FF, 0, 1, 2, 7F, 80, 81, 81.
        (
            {"rst_n": 1, "load": 1, "data": 0xFE},
            {"load": 0},
            {},
            {},
            {},
            {"load": 1, "data": 0x7F},
            {"load": 0},
            {},
            {"en": 0},
            {},
        ),
    ),
    "gcd": Bench(
        "gcd",
        ("gcd/gcd.v",),
        {"sky130hd": 3.0, "ihp-sg13g2": 3.0},
        {"reset": 1, "req_val": 0, "resp_rdy": 0, "req_msg": 0},
        # The largest number that divides 45 and 12 is 3. It takes eight steps, then the next two come.
        (
            {"reset": 0, "req_val": 1, "req_msg": 45 << 16 | 12},
            {},
            {"req_val": 0, "req_msg": 0xFFFF << 16 | 0x5555, "resp_rdy": 1},
            *({},) * 9,
            {"req_val": 1},
            {"req_val": 0},
            {},
            {},
            {},
            {},
        ),
        states={"ctrl.state.out": (0, 2, 1)},
    ),
    "mac": Bench(
        "mac",
        ("mac.v",),
        {"sky130hd": 6.0, "ihp-sg13g2": 6.0},
        {"rst_n": 0, "clear": 0, "valid": 0, "a": 0, "b": 0},
        (
            {"rst_n": 1, "valid": 1, "a": 0xFFFF, "b": 0xFFFF},
            {"a": 0x8001, "b": 0x7FFF},
            {"a": 0x1234, "b": 0xABCD},
            {"a": 0xFFFF, "b": 0x0001},
            {"valid": 0, "a": 0x5555, "b": 0x3333},
            {"clear": 1},
            {"clear": 0},
            {},
        ),
        utilization=40,
        step="10p",
        power_up=1e-9,
    ),
    "riscv": Bench(
        "riscv",
        tuple(
            f"riscv32i/{name}.v"
            for name in "adder alu aludec controller datapath flopenr flopr magcompare2b magcompare2c magcompare32 maindec "
            "mux2 mux3 mux4 mux5 mux8 regfile riscv shifter signext".split()
        ),
        {"sky130hd": 8.0, "ihp-sg13g2": 8.0},
        {"reset": 1, "instr": NOTHING, "readdata": 0x0F1E2D3C},
        ({"reset": 0, "instr": PROGRAM[0]}, *({"instr": code} for code in PROGRAM[1:]), {"instr": NOTHING}),
        utilization=40,
        step="10p",
        power_up=1e-9,
        all_pins=False,
    ),
}


def port_kind(bench, port):
    """What a port is for the test bench, with the name and the number of its bit."""
    found = re.fullmatch(r"(.*?)(?:\[(\d+)\])?", port)
    name, bit = found[1], int(found[2] or 0)
    if name in SUPPLIES:
        return "supply", name, bit
    if name == "clk":
        return "clock", name, bit
    return "input" if name in bench.start else "output", name, bit


def waves_of_inputs(bench, ports, period):
    """[(time, level)] for each input: its level at first and the middle of each change."""
    waves = {}
    for port in ports:
        kind, name, bit = port_kind(bench, port)
        if kind != "input":
            continue
        wave = waves[port] = [(0.0, bench.start[name] >> bit & 1)]
        for cycle, changes in enumerate(bench.steps):
            level = changes.get(name, 0) >> bit & 1
            if name in changes and level != wave[-1][1]:
                wave.append((FIRST + cycle * period + bench.input_delay, level))
    return waves


def samples(bench, period):
    """The times at which the registers are read, before each rising edge from the second on."""
    return [FIRST + (cycle + 1) * period - SETTLED for cycle in range(len(bench.steps))]


def register(cell):
    """The register in the source that a flip-flop comes from: Yosys keeps its name in that of the cell."""
    found = re.fullmatch(r"(.+?)\$_\w+_", cell)
    return found[1] if found else None


def test_bench(bench, ports, period, probes):
    """Verilog that applies the inputs and writes the bits of the probes, a line for each clock period."""
    widths = {}
    for port in ports:
        kind, name, bit = port_kind(bench, port)
        if kind != "supply":
            widths[name] = (max(widths.get(name, (0, ""))[0], bit + 1), kind)
    lines = ["`timescale 1ps/1ps", "module bench;"]
    for name, (width, kind) in widths.items():
        lines.append(f"{'wire' if kind == 'output' else 'reg'} [{width - 1}:0] {name};")
    lines.append(f"{bench.name} dut({', '.join(f'.{name}({name})' for name in widths)});")
    half = round(period * 0.5e12)
    lines += ["initial begin", f"clk = 0; #{round(FIRST * 1e12)};", f"forever begin clk = 1; #{half} clk = 0; #{half}; end"]
    lines += ["end", "initial begin", "#1;", *(f"{name} = {level};" for name, level in bench.start.items())]
    lines.append(f"#{round((FIRST + bench.input_delay) * 1e12) - 1};")
    wait, rest = round((period - SETTLED - bench.input_delay) * 1e12), round((SETTLED + bench.input_delay) * 1e12)
    for changes in bench.steps:
        lines += [f"{name} = {level};" for name, level in changes.items()]
        lines += [f"#{wait};", *(f'$write("%b", {probe});' for probe in probes), f"$display; #{rest};"]
    return "\n".join([*lines, "$finish;", "end", "endmodule", ""])


def expected(bench, ports, period, probes, sources, folder):
    """The bits of the probes in Icarus Verilog, a string for each clock period."""
    text, program = folder / "bench.v", folder / "bench.vvp"
    text.write_text(test_bench(bench, ports, period, probes))
    command = ["iverilog", "-g2012", "-s", "bench", "-o", program, text, *sources]
    subprocess.run(command, check=True, capture_output=True, text=True)
    done = subprocess.run(["vvp", "-n", program], check=True, capture_output=True, text=True)
    return [line for line in done.stdout.splitlines() if re.fullmatch("[01xz]+", line)]
