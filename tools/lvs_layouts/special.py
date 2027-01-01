"""Single cases that the random ones do not reach: marks, wells, texts, units, and ways to write a schematic.

They are in SKY130 if they do not say another process. Each has the verdict that is right for the chip, which is a matter of judgement in some: then `note`
says so. A case is an inverter or a pair of them unless it says something else.
"""

import dataclasses
import re

import draw
import gds
import programs
from draw import Design, Device

MATCH, DIFFER = programs.MATCH, programs.DIFFER


@dataclasses.dataclass
class Case:
    name: str
    right: str
    library: gds.Library
    design: Design = None
    schematic: str = None    # instead of `design`, in micrometres without a unit
    note: str = ""
    process: str = "sky130"


def _pair():
    return Design("pair", ["a", "m", "y", "vdd", "vss"], [
        Device("n", ["m", "a", "vss", "vss"], 1000, 150), Device("n", ["y", "m", "vss", "vss"], 1000, 150),
        Device("p", ["m", "a", "vdd", "vdd"], 2000, 150), Device("p", ["y", "m", "vdd", "vdd"], 2000, 150)])


def _plan(design=None):
    return draw.Plan(draw.SKY130, design or _pair())


def _shapes(plan):
    library = plan.library()
    return library, library.cells[plan.design.name]


def _gate(plan, number):
    """The place of the first gate of a device: left, right and top of the diffusion."""
    device = plan.design.devices[number]
    terminal = next(t for t in plan.terminals if t.device == number and t.role == "g")
    return terminal.x, device.w


def _with(name, right, *elements, design=None, note=""):
    plan = _plan(design)
    library, shapes = _shapes(plan)
    shapes += [element for make in elements for element in make(plan)]
    return Case(name, right, library, plan.design, note=note)


def _tower(x, y, layer=(70, 20), top=(74, 20)):
    """Vias from metal 3 at a place up to the metal of the package, RDL."""
    steps = [((70, 44), (71, 20)), ((71, 44), (72, 20)), ((76, 20), top)]
    out = [gds.rectangle(layer, x - 1000, y - 250, x + 1000, y + 250)]
    for cut, wire in steps:
        half = {(70, 44): 100, (71, 44): 400}.get(cut, 900)
        out += [gds.rectangle(cut, x - half, y - half, x + half, y + half),
                gds.rectangle(wire, x - 1000, y - 1000, x + 1000, y + 1000)]
    return out


def _rdl_short(plan):
    one, two = plan._height("a"), plan._height("vdd")
    return [*_tower(-3000, one), gds.rectangle((70, 20), -3000, one - 250, -500, one + 250),
            *_tower(-7000, two + 4000), gds.rectangle((70, 20), -7250, two, -6750, two + 4250),
            gds.rectangle((70, 20), -7250, two - 250, -500, two + 250),
            gds.rectangle((74, 20), -7000, min(one, two) - 1000, -3000, two + 5000)]


def drawn_cases():
    """Mistakes of drawing on masks, wells and marks."""
    def over_gate(layer, number, grow=150):
        def make(plan):
            x, w = _gate(plan, number)
            return [gds.rectangle(layer, x - 75 - grow, -grow, x + 75 + grow, w + grow)]
        return make

    def half_gate(layer, number):
        def make(plan):
            x, w = _gate(plan, number)
            return [gds.rectangle(layer, x - 300, -200, x + 300, w // 2)]
        return make

    def gate_short(plan):
        """Diffusion wider than the gate, so that drain and source meet behind its end."""
        x, _ = _gate(plan, 0)
        return [gds.rectangle((65, 20), x - 600, -900, x + 600, 100), gds.rectangle((93, 44), x - 800, -1100, x + 800, 100)]

    def dummy(plan):
        """A second gate without a contact on the source, and diffusion behind it that goes nowhere."""
        x = plan.terminals[0].x
        return [gds.rectangle((65, 20), x - 1400, 0, x - 200, 1000), gds.rectangle((93, 44), x - 1550, -150, x - 200, 1150),
                gds.rectangle((66, 20), x - 800, -300, x - 650, 1300)]

    def touching_wires(plan):
        """Metal 3 of two nets that share only a corner."""
        one, two = plan._height("a"), plan._height("vss")
        low, high = sorted((one, two))
        return [gds.rectangle((70, 20), -1600, low + 250, -600, high - 250),
                gds.rectangle((70, 20), -1600, low - 250, -600, low + 250)]

    return [
        _with("no mistake", MATCH),
        _with("short over the metal of the package", DIFFER, _rdl_short,
              note="layer 74/20 is a wire of the kit, which the files for the other programs do not read"),
        _with("low threshold mask over an nfet", DIFFER, over_gate((125, 44), 0)),
        _with("low threshold mask over half an nfet", DIFFER, half_gate((125, 44), 0)),
        _with("high threshold mask over a pfet", DIFFER, over_gate((78, 44), 2)),
        _with("thick oxide over an nfet", DIFFER, over_gate((75, 20), 0)),
        _with("gate ends inside the diffusion", DIFFER, gate_short),
        _with("transistor with one end at nothing", DIFFER, dummy, note="it loads the gate net of nothing"),
        _with("wires that share a corner", DIFFER, touching_wires, note="a fault for DRC: no verdict is wrong as long as there is a warning"),
        _with("one n-well for both pfets", MATCH, _common_well,
              note="both bulks are at vdd, so a common well changes nothing"),
    ]


def _common_well(plan):
    """An n-well around both pfets of the pair."""
    places = [terminal.x for terminal in plan.terminals if plan.design.devices[terminal.device].model == "p"]
    return [gds.rectangle((64, 20), min(places) - 700, -700, max(places) + 700, 3300)]


def removed_cases():
    """Something is missing from a right layout."""
    cases = []
    for name, layer, right in (
            ("no n-well", (64, 20), DIFFER), ("no n+ implant", (93, 44), DIFFER), ("no p+ implant", (94, 20), DIFFER),
            ("no nitride cut at the gates", (95, 20), DIFFER), ("no contact at all", (66, 44), DIFFER),
            ("no texts", (70, 5), DIFFER), ("texts without the mark for pins", (70, 16), MATCH)):
        plan = _plan()
        library, shapes = _shapes(plan)
        shapes[:] = [shape for shape in shapes if shape.layer != layer]
        note = {"no nitride cut at the gates": "without it the contact stays open, which DRC finds, too"}.get(name, "")
        cases.append(Case(name, right, library, plan.design, note=note))
    return cases


def well_cases():
    """Wells at the wrong net, and the supplies joined only by a well."""
    split = Design("split", ["a", "b", "y", "z", "vdd1", "vdd2", "vss"], [
        Device("p", ["y", "a", "vdd1", "vdd1"], 2000, 150), Device("p", ["z", "b", "vdd2", "vdd2"], 2000, 150),
        Device("n", ["y", "a", "vss", "vss"], 1000, 150), Device("n", ["z", "b", "vss", "vss"], 1000, 150)])
    joined = _with("one n-well shorts two supplies", DIFFER, lambda plan: [gds.rectangle((64, 20), -700, -700, 9000, 3300)],
                   design=split)
    # The supply of the schematic is one net. In the layout, two pieces meet only in the well.
    cases = [joined]
    for name, rail, right in (("vss whole only through the substrate", "vss", DIFFER), ("vdd whole only through an n-well", "vdd", DIFFER)):
        plan = _plan()
        library, shapes = _shapes(plan)
        # The gap lies between the two transistors that are connected to this supply.
        half = max(t.x for t in plan.terminals if t.device == (0 if rail == "vss" else 2)) + 900
        y = plan._height(rail)
        shapes[:] = [s for s in shapes if not (s.layer == (70, 20) and s.box[1] == y - 250 and s.box[2] > half)]
        shapes += [gds.rectangle((70, 20), -600, y - 250, half - 200, y + 250),
                   gds.rectangle((70, 20), half + 200, y - 250, plan.width, y + 250)]
        if rail == "vdd":
            shapes += _common_well(plan)
        cases.append(Case(name, right, library, plan.design, note="a well has thousands of ohms; only a check for soft connections finds it"))
    return cases


def text_cases():
    """Texts of other spelling, twice, at a wrong layer, or in a cell inside."""
    def relabelled(change, name, right, note=""):
        plan = _plan()
        library, shapes = _shapes(plan)
        shapes[:] = [new for shape in shapes for new in change(plan, shape)]
        return Case(name, right, library, plan.design, note=note)

    def each(change):
        return lambda plan, shape: [shape] if shape.text is None else change(plan, shape)

    def renamed(text):
        def change(_, shape):
            new = shape.copy()
            new.text = text(shape.text)
            return [new]
        return each(change)

    def moved(plan, shape):
        """The text of `a` lies on metal 1, over the wire on metal 3."""
        if shape.text != "a":
            return [shape]
        new = shape.copy()
        new.layer = (68, 5)
        return [new]

    def doubled(plan, shape):
        extra = gds.label((70, 5), 3000, plan._height("vss"), "y") if shape.text == "y" else None
        return [shape, extra] if extra else [shape]

    def onto_supply(plan, shape):
        return [gds.label((70, 5), 3000, plan._height("vss"), "y")] if shape.text == "y" else [shape]

    cases = [
        relabelled(renamed(str.upper), "texts in capitals", MATCH, "SPICE does not tell capitals from small letters"),
        relabelled(each(moved), "text of a pin on another metal", DIFFER),
        relabelled(each(doubled), "text of an output also on vss", MATCH, "the wires are right, and one text too many deserves a warning"),
        relabelled(each(onto_supply), "text of an output only on vss", DIFFER),
        relabelled(renamed(lambda text: text + " "), "texts with a space behind them", MATCH, "the space cannot be seen"),
    ]
    bus = Design("bus", ["a[0]", "a[1]", "y", "vdd", "vss"], [
        Device("n", ["y", "a[0]", "m", "vss"], 1000, 150), Device("n", ["m", "a[1]", "vss", "vss"], 1000, 150),
        Device("p", ["y", "a[0]", "vdd", "vdd"], 2000, 150), Device("p", ["y", "a[1]", "vdd", "vdd"], 2000, 150)])
    for name, text, right in (
            ("bus with other brackets", lambda t: t.replace("[", "<").replace("]", ">"), MATCH),
            ("bus with its two wires exchanged", lambda t: {"a[0]": "a[1]", "a[1]": "a[0]"}.get(t, t), DIFFER)):
        plan = _plan(bus)
        library, shapes = _shapes(plan)
        shapes[:] = [new for shape in shapes for new in renamed(text)(plan, shape)]
        cases.append(Case(name, right, library, bus, note="a convention" if right == MATCH else ""))
    # The same texts, but all in a cell inside the top one.
    plan = _plan()
    library, shapes = _shapes(plan)
    inner = gds.Library({"inside": shapes, "pair": [gds.reference("inside", 0, 0)]})
    cases.append(Case("all texts in a cell inside", DIFFER, inner, plan.design,
                      note="the top cell has no pins: a match must at least say so"))
    return cases


def unit_cases():
    """The same shapes in a file with other units."""
    cases = []
    for name, factor, unit, right in (("grid of half a nanometre", 2, 0.5e-9, MATCH), ("sizes twice as large", 2, 1e-9, DIFFER),
                                      ("unit ten times as large", 1, 1e-8, DIFFER)):
        plan = _plan()
        library, shapes = _shapes(plan)
        for shape in shapes:
            shape.points = [(x * factor, y * factor) for x, y in shape.points]
        library.units = gds._real(unit / 1e-6) + gds._real(unit)
        cases.append(Case(name, right, library, plan.design))
    return cases


PAIR = """* schematic
.subckt pair a m y vdd vss
X0 m a vss vss sky130_fd_pr__nfet_01v8 w=1 l=0.15
X1 m a vdd vdd sky130_fd_pr__pfet_01v8 w=2 l=0.15
X2 y m vss vss sky130_fd_pr__nfet_01v8 w=1 l=0.15
X3 y m vdd vdd sky130_fd_pr__pfet_01v8 w=2 l=0.15
.ends
"""
INVERTER = """.subckt inv i o vdd vss
X0 o i vss vss sky130_fd_pr__nfet_01v8 w=1 l=0.15
X1 o i vdd vdd sky130_fd_pr__pfet_01v8 w=2 l=0.15
.ends
"""


def schematic_cases():
    """A right layout with schematics that are written in many ways, some of them wrong."""
    two = "* schematic\n" + INVERTER + ".subckt pair a m y vdd vss\n{}\n.ends\n"
    edit = lambda old, new, count=1: PAIR.replace(old, new, count)
    texts = [
        ("cells inside", MATCH, two.format("Xa a m vdd vss inv\nXb m y vdd vss inv"), ""),
        ("cells inside, supplies exchanged", DIFFER, two.format("Xa a m vss vdd inv\nXb m y vdd vss inv"), ""),
        ("cells inside, input for output", DIFFER, two.format("Xa a m vdd vss inv\nXb y m vdd vss inv"), ""),
        ("cell inside with m=2", DIFFER, two.format("Xa a m vdd vss inv\nXb m y vdd vss inv m=2"), ""),
        ("transistor with m=2", DIFFER, edit("w=1 l", "w=1 m=2 l"), ""),
        ("half the width with m=2", MATCH, edit("w=1 l", "w=0.5 m=2 l"), ""),
        ("transistor with nf=2", MATCH, edit("w=1 l", "w=1 nf=2 l"), "w is the whole width in this kit"),
        ("transistor with mult=2", MATCH, edit("w=1 l", "w=1 mult=2 l"), "in the models of the kit, mult changes the mismatch and not the current"),
        ("width in micrometres with a unit", DIFFER, edit("w=1 l", "w=1u l"), "the models take numbers without a unit; KLayout gets a schematic with units"),
        ("a device behind .ends", MATCH, PAIR + "X9 a y vss vss sky130_fd_pr__nfet_01v8 w=1 l=0.15\n", "it belongs to no cell"),
        ("a second definition of the cell, wrong", DIFFER, PAIR + PAIR.replace("X0 m a", "X0 a m"), "which one counts is a matter of the program"),
        ("lower pins in another order", MATCH, edit("pair a m y vdd vss", "pair vss vdd y a m"), ""),
        ("a pin more", DIFFER, edit("pair a m y vdd vss", "pair a m y en vdd vss"), ""),
        ("a pin less", DIFFER, edit("pair a m y vdd vss", "pair a y vdd vss"), "the layout names the net between"),
        ("sizes from parameters", MATCH, ".param wn=1\n".join(["* schematic\n", PAIR.replace("* schematic\n", "").replace("w=1 l", "w={wn} l")]), ""),
        ("wrong sizes from parameters", DIFFER, ".param wn=1.2\n".join(["* schematic\n", PAIR.replace("* schematic\n", "").replace("w=1 l", "w={wn} l")]), ""),
        ("a resistor of 0 ohms in a net", DIFFER, edit("X2 y m vss", "R1 m k 0\nX2 y k vss"), "some programs join its nets"),
        ("a capacitor of the wires", DIFFER, edit(".ends", "C1 y vss 1f\n.ends"), "the layout has none, and some programs leave small ones out"),
        ("a device of an unknown kind", DIFFER, edit(".ends", "X9 a y unknown\n.ends"), ""),
        ("no device at all", DIFFER, "* schematic\n.subckt pair a m y vdd vss\n.ends\n", ""),
        ("width left out", DIFFER, edit("w=1 l", "l"), ""),
        ("length left out", DIFFER, edit("l=0.15", ""), ""),
        ("vss as node 0 inside", DIFFER, edit("vss vss", "0 0"), "0 is not vss here"),
    ]
    cases = []
    for name, right, text, note in texts:
        plan = _plan()
        cases.append(Case("schematic: " + name, right, plan.library(), plan.design, text, note))
    return cases


def _one_device(process, name, device, line, right, note):
    """A layout of one device, with a schematic that gives it by this line."""
    design = Design("one", list(dict.fromkeys(device.nets)), [device])
    plan = draw.Plan(draw.PROCESSES[process], design)
    text = f"* schematic\n.subckt one {' '.join(design.pins)}\n{line}\n.ends\n"
    return Case(f"{process}: {name}", right, plan.library(), design, text, note, process)


def parameter_cases():
    """Parameters that change what a device of a kit is, beside its width and length."""
    cases = []
    resistor = lambda: Device("r", ["a", "b", "vss"], 1000, 4000)
    for name, more, right, note in (
            ("resistor", "", MATCH, ""),
            ("resistor with s=3", " s=3", DIFFER, "three strips in series: the model multiplies the length by s"),
            ("resistor with par=3", " par=3", MATCH, "in the model, par changes the mismatch and not the value"),
            ("resistor with m=3", " m=3", DIFFER, "")):
        line = f"X0 a b vss ppolyf_u r_width=1u r_length=4u{more}"
        cases.append(_one_device("gf180mcu", name, resistor(), line, right, note))
    for name, more, right, note in (
            ("resistor", "", MATCH, ""), ("resistor with b=0", " b=0", MATCH, ""),
            ("resistor with b=2", " b=2", DIFFER, "two bends and three strips: the model multiplies the length by b + 1"),
            ("resistor with m=3", " m=3", DIFFER, "")):
        line = f"X0 a b vss rsil w=1u l=4u{more}"
        cases.append(_one_device("sg13g2", name, resistor(), line, right, note))
    transistor = lambda l: Device("n", ["a", "b", "vss", "vss"], 1000, l)
    for process, model, length, parameters in (
            ("gf180mcu", "nfet_03v3", 280, [("nf=2", MATCH, "w is the whole width"), ("par=2", MATCH, "par changes the mismatch and not the current")]),
            ("sg13g2", "sg13_lv_nmos", 130, [("ng=2", MATCH, "w is the whole width"), ("rfmode=1", DIFFER, "a transistor for RF has another model")])):
        for more, right, note in parameters:
            line = f"X0 a b vss vss {model} w=1u l={length / 1000}u {more}"
            cases.append(_one_device(process, f"transistor with {more}", transistor(length), line, right, note))
    return cases


# Layers by process: diffusion, n implant, p implant, n-well, polysilicon, contact, first metal, its texts, and a layer
# that contacts on polysilicon need. The last number is the size of a contact.
EDGE_LAYERS = {
    "sky130": ((65, 20), (93, 44), (94, 20), (64, 20), (66, 20), (66, 44), (67, 20), (67, 5), (95, 20), 170),
    "gf180mcu": ((22, 0), (32, 0), (31, 0), (21, 0), (30, 0), (33, 0), (34, 0), (34, 10), None, 220),
    "sg13g2": ((1, 0), None, (14, 0), (31, 0), (5, 0), (6, 0), (8, 0), (8, 25), None, 160),
}


def _two_transistors(process):
    """An NMOS and a PMOS that share nothing, and a function that draws more: `draw(layer, left, bottom, right, top)`."""
    *layers, size = EDGE_LAYERS[process]
    layers = dict(zip(("active", "n", "p", "well", "poly", "cut", "metal", "text", "over_poly"), layers))
    shapes = []

    def rectangle(layer, *box):
        if layers[layer]:
            shapes.append(gds.rectangle(layers[layer], *box))

    def contact(net, x, y):
        rectangle("cut", x, y, x + size, y + size)
        rectangle("metal", x - 120, y - 120, x + size + 120, y + size + 120)
        shapes.append(gds.label(layers["text"], x + 50, y + 50, net))

    for bottom, implant, gate, left, right in ((0, "n", "a", "vss", "y"), (7000, "p", "b", "z", "w")):
        rectangle("active", 0, bottom, 3000, bottom + 1000)
        rectangle(implant, -200, bottom - 200, 3200, bottom + 1200)
        rectangle("poly", 1300, bottom - 400, 1700, bottom + 2400)
        rectangle("poly", 1100, bottom + 2000, 1900, bottom + 2600)
        rectangle("over_poly", 1100, bottom + 2000, 1900, bottom + 2600)
        contact(gate, 1400, bottom + 2200)
        contact(left, 400, bottom + 400)
        contact(right, 2300, bottom + 400)
    rectangle("well", -4000, 6000, 4500, 10000)
    for bottom, implant, net in ((0, "p", "vss"), (7000, "n", "vdd")):
        rectangle("active", -3000, bottom, -2000, bottom + 1000)
        rectangle(implant, -3200, bottom - 200, -1800, bottom + 1200)
        contact(net, -2600, bottom + 400)
    rectangle("metal", -2600, 400, 600, 560)
    return shapes, rectangle


def _edge_design():
    """The schematic of `_two_transistors`."""
    return Design("one", ["a", "b", "y", "z", "w", "vdd", "vss"], [
        Device("n", ["y", "a", "vss", "vss"], 1000, 400), Device("p", ["w", "b", "z", "vdd"], 1000, 400)])


def edge_cases():
    """Diffusion over the edge of a well is one conductor, though the well makes it a source on one side and a tap on the other."""
    design = _edge_design()
    cases = []
    for process in EDGE_LAYERS:
        plain, _ = _two_transistors(process)
        n_short, draw_n = _two_transistors(process)
        # From the source at vss up to the tap at vdd.
        for layer, grow in (("active", 0), ("n", 200)):
            draw_n(layer, 100 - grow, 900 - grow, 700 + grow, 4600 + grow)
            draw_n(layer, -2800 - grow, 4000 - grow, 700 + grow, 4600 + grow)
            draw_n(layer, -2800 - grow, 4000 - grow, -2200 + grow, 7100 + grow)
        p_short, draw_p = _two_transistors(process)
        for layer, grow in (("active", 0), ("p", 200)):
            draw_p(layer, 2300 - grow, 5000 - grow, 2900 + grow, 7100 + grow)
        for name, shapes, right in (("transistors beside a well", plain, MATCH),
                                    ("n+ from vss into the n-well", n_short, DIFFER),
                                    ("p+ from a drain out of the n-well", p_short, DIFFER)):
            cases.append(Case(f"{process}: {name}", right, gds.Library({"one": shapes}), design, process=process))
    return cases


# What keeps silicide away.
BLOCKS = {"gf180mcu": (49, 0), "sg13g2": (28, 0)}


def butted_cases():
    """A tap in the same diffusion as a drain. Silicide joins them in GF180MCU and SG13G2. SKY130 has none on diffusion."""
    design = _edge_design()
    cases = []
    for process, right in (("sky130", MATCH), ("gf180mcu", DIFFER), ("sg13g2", DIFFER)):
        for name, bottom, implant in (("an NMOS", 0, "p"), ("a PMOS", 7000, "n")):
            shapes, draw_more = _two_transistors(process)
            draw_more("active", 3000, bottom, 4000, bottom + 1000)
            draw_more(implant, 3200, bottom - 200, 4200, bottom + 1200)
            cases.append(Case(f"{process}: tap against the drain of {name}", right, gds.Library({"one": shapes}), design, process=process))
            if process in BLOCKS:
                blocked = [*shapes, gds.rectangle(BLOCKS[process], 2700, bottom - 300, 3500, bottom + 1300)]
                cases.append(Case(f"{process}: tap against the drain of {name}, without silicide", MATCH, gds.Library({"one": blocked}),
                                  design, process=process, note="only a diode is between them, and the drain has a resistance"))
    # The source at vss may touch the tap at vss.
    for process in EDGE_LAYERS:
        shapes, draw_more = _two_transistors(process)
        draw_more("active", -1000, 0, 0, 1000)
        draw_more("p", -1200, -200, -200, 1200)
        draw_more("cut", -600, 400, -600 + EDGE_LAYERS[process][-1], 400 + EDGE_LAYERS[process][-1])
        cases.append(Case(f"{process}: tap against a source at the same net", MATCH, gds.Library({"one": shapes}), design, process=process))
    return cases


def slit_cases():
    """A slit or slot is a hole in the metal. Across a wire it cuts it, and inside a wide one it changes nothing."""
    cases = []
    for process, hole in (("sg13g2", (8, 24)), ("gf180mcu", (34, 3))):
        for name, box, right in (("across the wire of vss", (-1000, 0, -800, 1000), DIFFER), ("inside a plate", (-10000, -7000, -6000, -4000), MATCH)):
            shapes, draw_more = _two_transistors(process)
            draw_more("metal", -12000, -9000, -4000, -2000)
            shapes.append(gds.rectangle(hole, *box))
            cases.append(Case(f"{process}: slit {name}", right, gds.Library({"one": shapes}), _edge_design(), process=process))
    return cases


def strip_cases():
    """Three strips of a resistor in series, which a schematic can write as one."""
    cases = []
    strips = [Device("r", nets, 1000, 4000) for nets in (["a", "m", "vss"], ["k", "m", "vss"], ["k", "b", "vss"])]
    for process, line, count in (("gf180mcu", "ppolyf_u r_width=1u r_length=4u", "s={}"), ("sg13g2", "rsil w=1u l=4u", "b={}")):
        for number, right in ((3, MATCH), (4, DIFFER)):
            plan = draw.Plan(draw.PROCESSES[process], Design("one", ["a", "b", "vss"], list(strips)))
            more = count.format(number if process == "gf180mcu" else number - 1)
            text = f"* schematic\n.subckt one a b vss\nX0 a b vss {line} {more}\n.ends\n"
            cases.append(Case(f"{process}: three strips against {more}", right, plan.library(), plan.design, text, process=process))
    return cases


def as_elements(text):
    """A schematic with transistors as elements, and sizes with units, for KLayout."""
    text = re.sub(r"(?m)^X(\w+)( .* (?:[np]fet_|sg13_))", r"M\1\2", text)
    text = re.sub(r"(?m)^X(\w+)( .* (?:ppolyf_u|rsil) )", r"R\1\2", text).replace("r_width", "w").replace("r_length", "l")
    text = re.sub(r"(?m)^X(\w+)( .*sky130_fd_pr__[np]fet)", r"M\1\2", text)
    return re.sub(r"\b([wl])=([\d.]+)(?=\s|$)", r"\1=\2u", text)


def all_cases():
    return [*drawn_cases(), *removed_cases(), *well_cases(), *text_cases(), *unit_cases(), *schematic_cases(), *parameter_cases(),
            *edge_cases(), *butted_cases(), *slit_cases(),
            *strip_cases()]

