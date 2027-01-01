"""The circuits that are drawn. Many look the same from several sides, where a comparison is hardest."""

from draw import Design, Device


def _n(drain, gate, source, w=1000, l=150, fingers=1, bulk="vss", model="n"):
    return Device(model, [drain, gate, source, bulk], w, l, fingers)


def _p(drain, gate, source, w=2000, l=150, fingers=1, bulk="vdd", model="p"):
    return Device(model, [drain, gate, source, bulk], w, l, fingers)


def _inverter(a, y, wn=1000, wp=2000, fingers=1):
    return [_n(y, a, "vss", wn, fingers=fingers), _p(y, a, "vdd", wp, fingers=fingers)]


def _sram(left, right, word, one, other):
    return [*_inverter(one, other, 800, 500), *_inverter(other, one, 800, 500), _n(left, word, one, 600), _n(right, word, other, 600)]


def designs():
    """All circuits, for lengths of 150 nm. `scaled` fits them to a process."""
    resistor = lambda one, two, l: Device("r", [one, two, "vss"], 1000, l)
    return [
        Design("nand3", ["a", "b", "c", "y", "vdd", "vss"], [
            _n("y", "a", "m1", 1500), _n("m1", "b", "m2", 1500), _n("m2", "c", "vss", 1500),
            _p("y", "a", "vdd", 1000), _p("y", "b", "vdd", 1000), _p("y", "c", "vdd", 1000)]),
        Design("latch", ["s", "r", "q", "qb", "vdd", "vss"], [
            _n("q", "r", "vss"), _n("q", "qb", "vss"), _p("m", "r", "vdd"), _p("q", "qb", "m"),
            _n("qb", "s", "vss"), _n("qb", "q", "vss"), _p("k", "s", "vdd"), _p("qb", "q", "k")]),
        Design("sram", ["bl", "blb", "wl", "vdd", "vss"], _sram("bl", "blb", "wl", "q", "qb")),
        Design("sram2x2", ["bl0", "blb0", "bl1", "blb1", "wl0", "wl1", "vdd", "vss"], [
            part for row in "01" for column in "01"
            for part in _sram(f"bl{column}", f"blb{column}", f"wl{row}", f"q{row}{column}", f"b{row}{column}")]),
        Design("ring5", ["out", "vdd", "vss"], [
            part for at in range(5) for part in _inverter(f"r{at}" if at else "out", f"r{at + 1}" if at < 4 else "out")]),
        Design("amplifier", ["inp", "inn", "out", "bias", "vdd", "vss"], [
            _n("tail", "bias", "vss", 2000, 500, 2), _n("bias", "bias", "vss", 2000, 500),
            _n("mid", "inp", "tail", 1500, 300, 4), _n("out", "inn", "tail", 1500, 300, 4),
            _p("mid", "mid", "vdd", 2000, 500, 2), _p("out", "mid", "vdd", 2000, 500, 2)]),
        Design("mirror", ["in", "o1", "o2", "o4", "vcas", "vdd", "vss"], [
            _n("in", "in", "vss", 1000, 400), _n("s1", "in", "vss", 1000, 400), _n("s2", "in", "vss", 1000, 400, 2),
            _n("s4", "in", "vss", 1000, 400, 4), _n("o1", "vcas", "s1", 1000, 200), _n("o2", "vcas", "s2", 1000, 200, 2),
            _n("o4", "vcas", "s4", 1000, 200, 4), _p("vcas", "vcas", "vdd", 800, 400)]),
        Design("comparator", ["ck", "ip", "in", "op", "on", "vdd", "vss"], [
            _n("t", "ck", "vss", 2000), _n("x", "ip", "t", 1500, 200, 2), _n("z", "in", "t", 1500, 200, 2),
            _n("on", "op", "x", 1200), _n("op", "on", "z", 1200), _p("on", "op", "vdd", 1200), _p("op", "on", "vdd", 1200),
            _p("on", "ck", "vdd", 900), _p("op", "ck", "vdd", 900), _p("x", "ck", "vdd", 900), _p("z", "ck", "vdd", 900)]),
        Design("switches", ["a", "b", "s", "sb", "y", "vdd", "vss"], [
            _n("a", "s", "y", 1000), _p("a", "sb", "y", 2000), _n("b", "sb", "y", 1000), _p("b", "s", "y", 2000),
            _n("sb", "s", "vss", 800), _p("sb", "s", "vdd", 1600)]),
        Design("shifter", ["a", "ab", "y", "vddh", "vdd", "vss"], [
            _n("yb", "a", "vss", 2000, 600, model="nl"), _n("y", "ab", "vss", 2000, 600, model="nl"),
            _p("yb", "y", "vddh", 1000, 600, bulk="vddh", model="ph"), _p("y", "yb", "vddh", 1000, 600, bulk="vddh", model="ph"),
            *_inverter("a", "ab")]),
        Design("source", ["out", "g", "vdd", "vss"], [
            _p("out", "g", "s", 2000, 400, 2, bulk="s"), _p("s", "g", "vdd", 2000, 400, 2), _n("out", "out", "vss", 1000, 400)]),
        Design("ladder", ["top", "t1", "t2", "ref", "vdd", "vss"], [
            resistor("top", "t1", 4000), resistor("t1", "t2", 4000), resistor("t2", "ref", 4000), resistor("ref", "vss", 8000),
            _n("top", "t1", "vss", 1000, 400), _p("t2", "top", "vdd", 1000, 400)]),
        Design("bias", ["a", "b", "out", "vdd", "vss"], [
            resistor("a", "m1", 3000), resistor("m1", "b", 5000), resistor("out", "vss", 6000), resistor("out", "vss", 6000),
            _p("a", "b", "vdd", 2000, 400, 2), _p("out", "b", "vdd", 2000, 400, 4)]),
        Design("doubles", ["a", "b", "x", "y", "vdd", "vss"], [
            *_inverter("a", "m"), *_inverter("m", "x"), *_inverter("b", "k"), *_inverter("k", "y")]),
    ]


def capacitors():
    """Circuits with capacitors, for processes that draw them here."""
    return [Design("filter", ["in", "mid", "out", "vss"], [
        Device("r", ["in", "mid", "vss"], 1000, 5000), Device("r", ["mid", "out", "vss"], 1000, 5000),
        Device("c", ["mid", "vss"], 4000, 5000), Device("c", ["out", "vss"], 4000, 8000),
        _n("out", "in", "vss", 1000, 400)])]


SHORTEST = {"sky130": {"p": 150, "n": 150, "nl": 150, "ph": 150}, "gf180mcu": {"p": 280, "n": 280, "nl": 700, "ph": 500},
            "sg13g2": {"p": 130, "n": 130, "nl": 450, "ph": 400}}


def scaled(design, process):
    """The same circuit with the lengths that the process allows."""
    for device in design.devices:
        if device.kind == "m":
            shortest = SHORTEST[process][device.model]
            device.l = shortest if device.l == 150 else max(device.l, shortest)
    return design
