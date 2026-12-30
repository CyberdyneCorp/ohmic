"""The circuits of the comparison in `bench_compare.py`.

Every netlist is plain SPICE that Ohmic, ngspice and RustSpice all read: MOS
transistors of level 1 without gate oxide, so that all programs solve the same
equations, and no `.save`, which RustSpice ignores.

`MORE` has transistors of today and digital parts, which RustSpice does not read.
`LARGE` has circuits of the size that a layout gives, and saves few signals.
"""

import random
import re
from collections import namedtuple
from pathlib import Path

# `probe` is the signal whose error is measured. `kind` says how: "wave" by the
# waveform, "period" by the mean period of an oscillator, "values" by relative
# error at each point. `model` is a file in Verilog-A without its ending: Ohmic reads
# its source, and ngspice the compiled one.
Circuit = namedtuple("Circuit", "name probe kind text model", defaults=[""])

DIODE = ".model d d(is=1e-14 rs=5 n=1.05 cjo=0.5p vj=0.7 m=0.4 tt=1n)\n"
BIPOLAR = (
    ".model qn npn(is=1e-15 bf=200 vaf=80 ikf=0.1 cje=8p cjc=4p tf=0.4n tr=50n rb=20 re=0.2 rc=1)\n"
    ".model qp pnp(is=1e-15 bf=150 vaf=60 ikf=0.1 cje=10p cjc=6p tf=0.6n tr=60n rb=20 re=0.2 rc=1)\n"
)
MOS = (
    ".model n nmos(level=1 vto=0.5 kp=200u gamma=0.4 phi=0.7 lambda=0.05 cgso=0.4n cgdo=0.4n cj=1m pb=0.8 mj=0.5)\n"
    ".model p pmos(level=1 vto=-0.5 kp=80u gamma=0.4 phi=0.7 lambda=0.05 cgso=0.4n cgdo=0.4n cj=1m pb=0.8 mj=0.5)\n"
)
INVERTER = (
    ".subckt inv a y vdd\n"
    "mp y a vdd vdd p w=5u l=0.5u ad=5p as=5p\n"
    "mn y a 0 0 n w=2u l=0.5u ad=2p as=2p\n"
    ".ends\n"
)
PULSE = "pulse(0 3.3 1n 0.1n 0.1n 5n 10n)"


def grid(size, node, sideways, down, extra):
    """A square net of components between neighbouring nodes."""
    lines = []
    for x in range(size):
        for y in range(size):
            if x + 1 < size:
                lines.append(sideways % (f"h{x}_{y}", node(x, y), node(x + 1, y)))
            if y + 1 < size:
                lines.append(down % (f"v{x}_{y}", node(x, y), node(x, y + 1)))
            lines += [line % (f"g{x}_{y}", node(x, y)) for line in extra]
    return "\n".join(lines) + "\n"


def name(x, y):
    return f"a{x}_{y}"


def rc_ladder(stages):
    body = "".join(f"r{i} n{i} n{i + 1} 10\nc{i} n{i + 1} 0 10f\n" for i in range(stages))
    return f"RC ladder\nv1 n0 0 {PULSE}\n{body}.tran 20p 20n\n.end\n"


def rlc_line(stages):
    body = "".join(
        f"r{i} n{i} m{i} 0.05\nl{i} m{i} n{i + 1} 2.5n\nc{i} n{i + 1} 0 1p\n" for i in range(stages)
    )
    return (
        f"RLC line\nv1 s 0 pulse(0 1 1n 0.5n 0.5n 8n 20n)\nrs s n0 50\n{body}rl n{stages} 0 50\n"
        ".tran 20p 30n\n.end\n"
    )


def rc_grid(size):
    body = grid(size, name, "r%s %s %s 100", "r%s %s %s 100", ["c%s %s 0 10f"])
    return f"RC grid\nv1 a0_0 0 pulse(0 3 0 1n 1n 5n 10n)\n{body}.tran 50p 20n\n.end\n"


def resistor_grid(size):
    body = grid(size, name, "r%s %s %s 100", "r%s %s %s 130", ["r%s %s 0 100k"])
    return f"Resistor grid\nv1 a0_0 0 3\n{body}.op\n.end\n"


def diode_grid(size):
    body = grid(size, name, "r%s %s %s 100", "r%s %s %s 100", ["c%s %s 0 10f", "d%s %s 0 d"])
    return f"Diode grid\nv1 a0_0 0 pulse(0 3 0 1n 1n 5n 10n)\n{DIODE}{body}.tran 50p 20n\n.end\n"


def inverter_chain(stages):
    body = "".join(f"x{i} n{i} n{i + 1} vdd inv\nc{i} n{i + 1} 0 10f\n" for i in range(stages))
    return (
        f"Inverter chain\nvdd vdd 0 3.3\nvin n0 0 {PULSE}\n{MOS}{INVERTER}{body}.tran 20p 20n\n.end\n"
    )


def ring(stages):
    body = "".join(
        f"x{i} n{i} n{(i + 1) % stages} vdd inv\nc{i} n{i} 0 20f\n" for i in range(stages)
    )
    return (
        f"Ring oscillator\nvdd vdd 0 3.3\nik n0 0 pulse(0 1m 0.1n 10p 10p 0.3n 1)\n"
        f"{MOS}{INVERTER}{body}.tran 10p 40n\n.end\n"
    )


def adder(bits):
    """A ripple-carry adder of static CMOS cells with 28 transistors."""
    n = "n w=2u l=0.5u ad=2p as=2p"
    p = "p w=5u l=0.5u ad=5p as=5p"
    cell = [
        # The inverted carry, then the inverted sum, then two inverters.
        f"m1 p1 a vdd vdd {p}", f"m2 p1 b vdd vdd {p}", f"m3 ncy c p1 vdd {p}",
        f"m4 p2 a vdd vdd {p}", f"m5 ncy b p2 vdd {p}",
        f"m6 n1 a 0 0 {n}", f"m7 n1 b 0 0 {n}", f"m8 ncy c n1 0 {n}",
        f"m9 n2 a 0 0 {n}", f"m10 ncy b n2 0 {n}",
        f"m11 p3 a vdd vdd {p}", f"m12 p3 b vdd vdd {p}", f"m13 p3 c vdd vdd {p}",
        f"m14 nsm ncy p3 vdd {p}", f"m15 p4 a p3 vdd {p}", f"m16 p5 b p4 vdd {p}",
        f"m17 nsm c p5 vdd {p}",
        f"m18 n3 a 0 0 {n}", f"m19 n3 b 0 0 {n}", f"m20 n3 c 0 0 {n}",
        f"m21 nsm ncy n3 0 {n}", f"m22 n4 a n3 0 {n}", f"m23 n5 b n4 0 {n}",
        f"m24 nsm c n5 0 {n}",
        "x1 ncy cy vdd inv", "x2 nsm s vdd inv",
    ]
    body = "".join(f"x{i} a{i} vdd k{i} s{i} k{i + 1} vdd fa\nc{i} s{i} 0 10f\n" for i in range(bits))
    inputs = "".join(
        f"va{i} a{i} 0 pulse(0 3.3 {1 + 0.2 * i}n 0.1n 0.1n {5 + i}n {12 + 2 * i}n)\n"
        for i in range(bits)
    )
    return (
        f"Ripple-carry adder\nvdd vdd 0 3.3\nvk k0 0 pulse(0 3.3 3n 0.1n 0.1n 9n 18n)\n{inputs}{MOS}"
        f"{INVERTER}.subckt fa a b c s cy vdd\n" + "\n".join(cell) + f"\n.ends\n{body}.tran 20p 40n\n.end\n"
    )


AMPLIFIER = f"""vcc vcc 0 15
vee vee 0 -15
r1 in n 10k
r2 n out 100k
q1 x n e qn
q2 y 0 e qn
q3 x x vcc qp
q4 y x vcc qp
q5 e r vee qn
q6 r r vee qn
rr 0 r 100k
q7 z y k qp
rk vcc k 100
q8 z r vee qn 10
cc y z 30p
d1 b1 z d
d2 z b2 d
i1 vcc b1 1m
i2 b2 vee 1m
q9 vcc b1 o1 qn
q10 vee b2 o2 qp
r3 o1 out 22
r4 out o2 22
rl out 0 2k
{DIODE}{BIPOLAR}"""


def amplifier(source, analysis):
    return f"Bipolar amplifier\nvin in 0 {source}\n{AMPLIFIER}{analysis}\n.end\n"


COMMON_EMITTER = f"""One-transistor amplifier
vcc vcc 0 12
vin in 0 sin(0 10m 100k)
cin in b 1u
r1 vcc b 47k
r2 b 0 10k
rc vcc c 2.2k
re e 0 470
ce e 0 100u
cl c out 1u
rl out 0 10k
q1 c b e qn
{BIPOLAR}.tran 20n 1m
.end
"""

RECTIFIER = f"""Bridge rectifier
vin a b sin(0 10 1k)
rg b 0 1meg
d1 a p d
d2 b p d
d3 m a d
d4 m b d
c1 p m 10u
rl p m 1k
rm m 0 1meg
{DIODE}.tran 1u 50m
.end
"""

COLPITTS = f"""Colpitts oscillator
vcc vcc 0 12
l1 vcc c 2u
rp vcc c 4k
q1 c b e qn
r1 vcc b 22k
r2 b 0 10k
cb b 0 10n
re e 0 1.5k
c1 c e 1n
c2 e 0 1n
{BIPOLAR}ik 0 e pulse(0 1m 50n 5n 5n 50n 1)
.tran 4n 200u
.end
"""

LONG_RC = """RC filter driven by a sine
v1 in 0 sin(0 1 1k)
r1 in out 1k
c1 out 0 100n
.tran 1u 200m
.end
"""

LONG_RLC = """RLC filter driven by pulses
v1 in 0 pulse(0 1 0 1u 1u 0.5m 1m)
r1 in a 50
l1 a b 10m
c1 b 0 100n
l2 b out 10m
c2 out 0 100n
rl out 0 300
.tran 1u 100m
.end
"""


def frequency_grid(size):
    body = grid(size, name, "r%s %s %s 100", "r%s %s %s 100", ["c%s %s 0 1p"])
    return f"RC grid over frequency\nv1 a0_0 0 dc 0 ac 1\n{body}.ac dec 50 10k 10g\n.end\n"


CIRCUITS = [
    Circuit("rc_ladder_1000", "v(n200)", "wave", rc_ladder(1000)),
    Circuit("rlc_line_200", "v(n200)", "wave", rlc_line(200)),
    Circuit("rc_grid_40", "v(a5_5)", "wave", rc_grid(40)),
    Circuit("resistor_grid_100", "v(a99_99)", "values", resistor_grid(100)),
    Circuit("diode_grid_30", "v(a3_3)", "wave", diode_grid(30)),
    Circuit("inverter_chain_100", "v(n50)", "wave", inverter_chain(100)),
    Circuit("ring_31", "v(n0)", "period", ring(31)),
    Circuit("adder_8", "v(s7)", "wave", adder(8)),
    Circuit("bipolar_opamp_tran", "v(out)", "wave", amplifier("sin(0 0.5 10k)", ".tran 0.5u 2m")),
    Circuit("common_emitter", "v(c)", "wave", COMMON_EMITTER),
    Circuit("rectifier", "v(p)", "wave", RECTIFIER),
    Circuit("colpitts", "v(c)", "period", COLPITTS),
    Circuit("rc_sine_long", "v(out)", "wave", LONG_RC),
    Circuit("rlc_pulse_long", "v(out)", "wave", LONG_RLC),
    Circuit("bipolar_opamp_dc", "v(out)", "values", amplifier("0", ".dc vin -1 1 0.1m")),
    Circuit("bipolar_opamp_ac", "v(out)", "values", amplifier("0 ac 1", ".ac dec 2000 10 1g")),
    Circuit("rc_grid_ac_20", "v(a9_9)", "values", frequency_grid(20)),
    Circuit("bipolar_opamp_noise", "onoise_spectrum", "values",
            amplifier("0 ac 1", ".noise v(out) vin dec 500 10 1g")),
]


def bsim4_cards():
    """The cards `nch` and `pch`, which stand in an example."""
    text = (Path(__file__).parent.parent / "examples" / "bsim4_inverter.cir").read_text()
    return text[text.index(".model nch") : text.index(".end")]


def modern_chain(stages, supply, transistor, models):
    """A chain of inverters. `transistor` makes a line from name, nodes and kind."""
    body = "".join(
        transistor(f"n{i}", f"n{i + 1} n{i} 0 0", "nch") + transistor(f"p{i}", f"n{i + 1} n{i} vdd vdd", "pch")
        + f"c{i} n{i + 1} 0 1f\n"
        for i in range(stages)
    )
    return (
        f"Inverter chain\nvdd vdd 0 {supply}\nvin n0 0 pulse(0 {supply} 0.1n 20p 20p 0.6n 1.2n)\n"
        f"{models}{body}.tran 5p 3n\n.end\n"
    )


def bsim4_chain(stages):
    widths = {"nch": "0.5u", "pch": "1.25u"}
    line = lambda name, nodes, kind: f"m{name} {nodes} {kind} w={widths[kind]} l=90n\n"
    return modern_chain(stages, 1.2, line, bsim4_cards())


def psp103_chain(stages):
    models = (
        ".model nch psp103va type=1 l=0.13u w=0.5u\n"
        ".model pch psp103va type=-1 l=0.13u w=1u\n"
    )
    return modern_chain(stages, 1.2, lambda name, nodes, kind: f"n{name} {nodes} {kind}\n", models)


LOGIC = (
    ".model adc adc_bridge(in_low=1 in_high=2)\n"
    ".model dac dac_bridge(out_low=0 out_high=3 t_rise=0.5n t_fall=0.5n)\n"
    ".model ff d_dff(clk_delay=1n ic=0 rise_delay=1n fall_delay=1n)\n"
)


def counters(copies, bits):
    """Ripple counters side by side. Nearly all of the work is events. Only the output is saved, as
    ngspice leaves digital nodes out of raw files and Ohmic does not."""
    body = "".join(
        f"af{k}_{i} b{k}_{i} {f'b{k}_{i - 1}' if i else 'clk'} null null q{k}_{i} b{k}_{i} ff\n"
        for k in range(copies) for i in range(bits)
    )
    return (
        f"Ripple counters\nvc c 0 pulse(0 3 5n 0.5n 0.5n 4.5n 10n)\nain [c] [clk] adc\n{LOGIC}{body}"
        f"aout [q0_{bits - 1}] [out] dac\nr1 out 0 1k\n.save v(out)\n.tran 1n 20u\n.end\n"
    )


def counter_with_ladder(bits):
    """A counter drives a ladder of resistors, so that digital and analog parts take turns."""
    flops = "".join(
        f"af{i} b{i} {f'b{i - 1}' if i else 'clk'} null null q{i} b{i} ff\n"
        f"ad{i} [q{i}] [d{i}] dac\nrd{i} d{i} s{i} 20k\n"
        for i in range(bits)
    )
    ladder = "".join(f"rs{i} s{i} s{i + 1} 10k\n" for i in range(bits - 1))
    return (
        f"Counter with a ladder\nvc c 0 pulse(0 3 5n 0.5n 0.5n 4.5n 10n)\nain [c] [clk] adc\n{LOGIC}{flops}{ladder}"
        f"r0 s0 0 20k\ncl s{bits - 1} 0 0.1p\n.tran 1n 10u\n.end\n"
    )


MORE = [
    Circuit("bsim4_chain_40", "v(n20)", "wave", bsim4_chain(40)),
    Circuit("psp103_chain_40", "v(n20)", "wave", psp103_chain(40), "psp103"),
    Circuit("counters_50", "v(out)", "wave", counters(50, 8)),
    Circuit("counter_ladder_8", "v(s7)", "wave", counter_with_ladder(8)),
]


def wired_chains(parts):
    """Chains of ten inverters whose wires are lines of 20 resistors and capacitors, half of them
    with one to the wire beside, as a program that extracts a layout writes them."""
    pick = random.Random(1)
    lines, count, wire = [], 0, 0
    while count < parts:
        source = "in" if wire % 10 == 0 else f"w{wire - 1}_20"
        lines.append(f"x{wire} {source} w{wire}_0 vdd inv")
        for k in range(1, 21):
            here = f"w{wire}_{k}"
            lines.append(f"r{wire}_{k} w{wire}_{k - 1} {here} {pick.uniform(2, 40):.3f}")
            lines.append(f"c{wire}_{k} {here} 0 {pick.uniform(0.02, 0.4):.4f}f")
            count += 2
            if wire and pick.random() < 0.5:
                lines.append(f"cc{wire}_{k} {here} w{wire - 1}_{k} {pick.uniform(0.01, 0.2):.4f}f")
                count += 1
        wire += 1
    body = "\n".join(lines)
    return (
        f"Chains with wires\nvdd vdd 0 3.3\nvin in 0 pulse(0 3.3 0.1n 20p 20p 1n 2n)\n{MOS}{INVERTER}{body}\n"
        ".save v(in) v(w4_20)\n.tran 2p 0.5n\n.end\n"
    )


def supply_mesh(size):
    """The net of a supply on two layers of metal, with pins at its edge and cells that draw pulses."""
    pick = random.Random(2)
    lines = [grid(size, name, "r%s %s %s 0.5", "r%s %s %s 0.8", ["c%s %s 0 50f"])]
    for k in range(0, size, 10):
        lines.append(f"rp{k} vdd {name(0, k)} 0.05\nrq{k} vdd {name(size - 1, k)} 0.05")
    for k in range(size * size // 20):
        node = name(pick.randrange(size), pick.randrange(size))
        start = pick.choice([0.1, 0.2, 0.3])
        lines.append(f"i{k} {node} 0 pulse(0 {pick.uniform(20, 200):.1f}u {start}n 30p 30p 50p 1n)")
    body = "\n".join(lines)
    return f"Net of a supply\nvdd vdd 0 1.2\n{body}\n.save v({name(size // 2, size // 2)})\n.tran 5p 0.6n\n.end\n"


BSIM4_CELLS = (
    ".subckt nand a b y vdd\n"
    "mp1 y a vdd vdd pch w=1u l=90n\nmp2 y b vdd vdd pch w=1u l=90n\n"
    "mn1 y a m 0 nch w=0.8u l=90n\nmn2 m b 0 0 nch w=0.8u l=90n\n.ends\n"
)


def bsim4_cells(rows, length, active):
    """Rows of NAND gates in series. A clock runs through the first `active` rows; the others rest."""
    lines = []
    for row in range(rows):
        first = "clk" if row < active else "low"
        for k in range(length):
            source = f"g{row}_{k - 1}" if k else first
            lines.append(f"x{row}_{k} {source} vdd g{row}_{k} vdd nand\nc{row}_{k} g{row}_{k} 0 1f")
    body = "\n".join(lines)
    return (
        f"Logic cells\nvdd vdd 0 1.2\nvlow low 0 0\nvclk clk 0 pulse(0 1.2 50p 20p 20p 230p 500p)\n"
        f"{bsim4_cards()}{BSIM4_CELLS}{body}\n.save v(g0_9)\n.tran 5p 1n\n.end\n"
    )


def binned_cards(bins):
    """The cards of `bsim4_cards` as those of a foundry are: one for each range of widths, a network
    of resistances in the bulk, a law of noise that wants nodes at source and drain, and transistors
    that leak little."""
    pick = random.Random(3)
    cards = []
    for card in re.split(r"(?=\.model )", bsim4_cards())[1:]:
        for k in range(bins):
            shifted = re.sub(r"vth0=(\S+)", lambda m: f"vth0={float(m[1]) * pick.uniform(1.5, 1.6):.4f}", card)
            shifted = shifted.replace("igcmod=1 igbmod=1", "igcmod=0 igbmod=0").replace("jss=1u", "jss=1n")
            own = f" lmin=80n lmax=100n wmin={0.2 + 0.1 * k:.1f}u wmax={0.3 + 0.1 * k:.1f}u tnoimod=1 rbodymod=1\n"
            cards.append(re.sub(r"(\.model \w+)( .*)", rf"\1.{k}\2", shifted, count=1).rstrip("\n") + "\n+" + own)
    return "".join(cards)


def extracted_cells(rows, length, bins):
    """Rows of NAND gates of many widths, whose wires are chains of small resistors, as in the netlist
    of a placed and routed block. Each row switches once, at a time of its own. In each cell, only
    leakage holds the node between two transistors that are off."""
    pick = random.Random(4)
    lines = []

    def size():
        width = 0.25 + 0.1 * pick.randrange(bins)
        area, edge = f"{0.2 * width:.3f}p", f"{2 * width + 0.4:.2f}u"
        return f"w={width:.2f}u l=90n ad={area} as={area} pd={edge} ps={edge}"

    for row in range(rows):
        lines.append(f"v{row} i{row} 0 pulse(0 1.2 {0.05 + 0.9 * row / rows:.3f}n 20p 20p 2n 5n)")
        for k in range(length):
            here, source = f"{row}_{k}", f"w{row}_{k - 1}_5" if k else f"i{row}"
            lines += [
                f"mp1_{here} y{here} {source} vdd vdd pch {size()}",
                f"mp2_{here} y{here} vdd vdd vdd pch {size()}",
                f"mn1_{here} y{here} {source} m{here} 0 nch {size()}",
                f"mn2_{here} m{here} vdd 0 0 nch {size()}",
                f"mn3_{here} y{here} 0 h{here} 0 nch {size()}",
                f"mn4_{here} h{here} 0 0 0 nch {size()}",
                f"r{here}_0 y{here} w{here}_0 1m",
            ]
            for j in range(5):
                lines.append(f"r{here}_{j + 1} w{here}_{j} w{here}_{j + 1} {pick.uniform(0.5, 30):.3f}")
                lines.append(f"c{here}_{j + 1} w{here}_{j + 1} 0 {pick.uniform(0.05, 0.4):.4f}f")
    body = "\n".join(lines)
    return (
        f"Cells with extracted wires\nvdd vdd 0 1.2\n{binned_cards(bins)}{body}\n"
        ".save v(w0_7_5)\n.tran 5p 1n\n.end\n"
    )


LARGE = [
    Circuit("wired_chains_10k", "v(w4_20)", "wave", wired_chains(10_000)),
    Circuit("wired_chains_100k", "v(w4_20)", "wave", wired_chains(100_000)),
    Circuit("wired_chains_300k", "v(w4_20)", "wave", wired_chains(300_000)),
    Circuit("supply_mesh_60", "v(a30_30)", "wave", supply_mesh(60)),
    Circuit("supply_mesh_200", "v(a100_100)", "wave", supply_mesh(200)),
    Circuit("diode_grid_100", "v(a3_3)", "wave", diode_grid(100).replace(".tran", ".save v(a3_3)\n.tran")),
    Circuit("bsim4_cells_busy", "v(g0_9)", "wave", bsim4_cells(50, 10, 50)),
    Circuit("bsim4_cells_resting", "v(g0_9)", "wave", bsim4_cells(100, 10, 2)),
    Circuit("bsim4_extracted", "v(w0_7_5)", "wave", extracted_cells(20, 8, 16)),
]
