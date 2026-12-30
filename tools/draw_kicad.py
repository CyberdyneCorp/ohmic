#!/usr/bin/env python3
"""Draw the schematics that test how Ohmic reads those of KiCad.

    python3 tools/draw_kicad.py crates/ohmic-kicad/tests/boards

The drawings are text files that KiCad opens. They have every kind of model that its symbol editor offers and every way to
connect things. `tools/compare_kicad.py` compares what KiCad and Ohmic make of them. The same script always writes the same
files.
"""

import sys
import uuid
from pathlib import Path

SPACE = uuid.UUID("6ba7b811-9dad-11d1-80b4-00c04fd430c8")


def quoted(text):
    return '"' + str(text).replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n") + '"'


def yes(flag):
    return "yes" if flag else "no"


class Sheet:
    """One file. `name` gives its identifiers, so that the same drawing gives the same text."""

    def __init__(self, name, version=20250114, project=None):
        self.name, self.version, self.project = name, version, project or name
        self.library, self.items, self.count, self.head = {}, [], 0, []
        self.uuid = self.identifier("root")
        # KiCad 7 had this only as a field.
        self.not_excluded = "(exclude_from_sim no) " if version >= 20231120 else ""

    def identifier(self, what=None):
        self.count += 1
        return str(uuid.uuid5(SPACE, f"{self.name}/{what or self.count}"))

    def add(self, text):
        self.items.append(text)

    def define(self, name, pins, power=False, units=None, extra=""):
        """A symbol. `pins`: (number, name, x, y, angle[, type[, hidden]]) in the coordinates of the library, y upwards."""
        def pin(p):
            number, label, x, y, angle, *more = p
            kind = more[0] if more else "passive"
            hide = " (hide yes)" if len(more) > 1 and more[1] else ""
            return (f'(pin {kind} line (at {x} {y} {angle}) (length 2.54){hide}\n (name {quoted(label)} (effects (font (size 1.27 1.27))))\n'
                    f' (number {quoted(number)} (effects (font (size 1.27 1.27)))))')
        short = name.split(":")[-1]
        flag = "(power)" if power else ""
        body = "".join(f'(symbol "{short}_{unit}_1" {" ".join(map(pin, group))})\n' for unit, group in (units or {1: pins}).items())
        self.library[name] = (f'(symbol {quoted(name)} {flag} (in_bom yes) (on_board yes)\n'
                              f'(property "Reference" "U" (at 0 0 0) (effects (font (size 1.27 1.27))))\n'
                              f'(property "Value" {quoted(short)} (at 0 0 0) (effects (font (size 1.27 1.27))))\n{extra}\n{body})')

    def symbol(self, library, reference, value, x, y, angle=0, mirror=None, unit=1, fields=None, paths=None, flags=""):
        turned = f" (mirror {mirror})" if mirror else ""
        texts = "".join(f'(property {quoted(k)} {quoted(v)} (at {x} {y} 0) (effects (font (size 1.27 1.27)) (hide yes)))\n' for k, v in
                        {"Reference": reference, "Value": value, "Footprint": "", "Datasheet": "", **(fields or {})}.items())
        paths = paths or {f"/{self.uuid}": reference}
        places = "".join(f'(path "{path}" (reference {quoted(ref)}) (unit {unit}))' for path, ref in paths.items())
        self.add(f'(symbol (lib_id {quoted(library)}) (at {x} {y} {angle}){turned} (unit {unit}) {flags or self.not_excluded + "(in_bom yes) (on_board yes) (dnp no)"}\n'
                 f'(uuid "{self.identifier()}")\n{texts}(instances (project {quoted(self.project)} {places})))')

    def wire(self, *points, kind="wire"):
        for (x0, y0), (x1, y1) in zip(points, points[1:]):
            self.add(f'({kind} (pts (xy {x0} {y0}) (xy {x1} {y1})) (stroke (width 0) (type default)) (uuid "{self.identifier()}"))')

    def bus(self, *points):
        self.wire(*points, kind="bus")

    def entry(self, x, y, dx, dy):
        self.add(f'(bus_entry (at {x} {y}) (size {dx} {dy}) (stroke (width 0) (type default)) (uuid "{self.identifier()}"))')

    def label(self, text, x, y, kind="label"):
        shape = "" if kind == "label" else " (shape input)"
        self.add(f'({kind} {quoted(text)}{shape} (at {x} {y} 0) (effects (font (size 1.27 1.27)) (justify left)) (uuid "{self.identifier()}"))')

    def junction(self, x, y):
        self.add(f'(junction (at {x} {y}) (diameter 0) (color 0 0 0 0) (uuid "{self.identifier()}"))')

    def no_connect(self, x, y):
        self.add(f'(no_connect (at {x} {y}) (uuid "{self.identifier()}"))')

    def text(self, text, x=20, y=20):
        self.add(f'(text {quoted(text)} {self.not_excluded}(at {x} {y} 0) (effects (font (size 1.27 1.27))) (uuid "{self.identifier()}"))')

    def sheet(self, name, file, x, y, pins, path=None, flags="(exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)", identifier=None, height=25.4):
        """`pins`: (name, x, y). Returns the identifier, which paths of the symbols inside need."""
        own = identifier or self.identifier()
        pins = "".join(f'(pin {quoted(n)} input (at {px} {py} 180) (uuid "{self.identifier()}") (effects (font (size 1.27 1.27))))\n' for n, px, py in pins)
        self.add(f'(sheet (at {x} {y}) (size 25.4 {height}) {flags} (stroke (width 0) (type solid)) (fill (color 0 0 0 0)) (uuid "{own}")\n'
                 f'(property "Sheetname" {quoted(name)} (at {x} {y} 0) (effects (font (size 1.27 1.27))))\n'
                 f'(property "Sheetfile" {quoted(file)} (at {x} {y} 0) (effects (font (size 1.27 1.27))))\n{pins}'
                 f'(instances (project {quoted(self.project)} (path "{path or "/" + self.uuid}" (page "2")))))')
        return own

    def write(self, path, is_root=True):
        library = "\n".join(self.library.values())
        end = '(sheet_instances (path "/" (page "1")))' if is_root else ""
        items = "\n".join(self.items)
        generator = '(generator "ohmic_drawings") (generator_version "9.0")' if self.version >= 20231120 else "(generator ohmic_drawings)"
        head = "\n".join(self.head)
        path.write_text(f'(kicad_sch (version {self.version}) {generator}\n(uuid "{self.uuid}")\n(paper "A3")\n{head}\n(lib_symbols\n{library}\n)\n{items}\n{end}\n)\n')


class Boxes:
    """Places symbols as boxes with a label at every pin, in rows."""

    def __init__(self, sheet):
        self.sheet, self.x, self.y, self.grounds = sheet, 30.48, 30.48, 0

    def connect(self, net, y):
        if net != "0":
            self.sheet.label(net, self.x, y)
            return
        self.grounds += 1
        self.sheet.define("power:GND", [(1, "GND", 0, 0, 90, "power_in")], power=True)
        self.sheet.symbol("power:GND", f"#PWR{self.grounds}", "GND", self.x, y)

    def place(self, reference, value, nets, fields=None, names=None, library=None, **more):
        count = len(nets)
        library = library or f"test:box{count}" + ("" if names is None else "_" + "_".join(names))
        if library not in self.sheet.library:
            self.sheet.define(library, [(k + 1, names[k] if names else f"P{k + 1}", 0, -2.54 * k, 0) for k in range(count)])
        self.sheet.symbol(library, reference, value, self.x, self.y, fields=fields, **more)
        for k, net in enumerate(nets):
            self.connect(net, round(self.y + 2.54 * k, 4))
        self.y = round(self.y + 2.54 * (count + 2), 4)
        if self.y > 250:
            self.x, self.y = self.x + 25.4, 30.48


GRID = 2.54
TRANSISTORS = {
    "bjt": [("NPN", kind) for kind in ("GUMMELPOON", "VBIC", "HICUML2")] + [("PNP", kind) for kind in ("GUMMELPOON", "VBIC")],
    "jfet": [(device, kind) for device in ("NJFET", "PJFET") for kind in ("SHICHMANHODGES", "PARKERSKELLERN")],
    "mes": [("NMES", kind) for kind in ("STATZ", "YTTERDAL", "HFET2")] + [("PMES", "STATZ")],
    # ngspice 47 cannot finish a transient of this one, so it has a sheet of its own.
    "hfet": [("NMES", "HFET1")],
    "mos": [("NMOS", kind) for kind in ("MOS1", "MOS2", "MOS3", "BSIM1", "BSIM2", "MOS6", "BSIM3", "MOS9", "B4SOI", "BSIM4", "B3SOIFD", "B3SOIDD", "B3SOIPD", "HISIM2", "HISIMHV2", "VDMOS")]
    + [("PMOS", kind) for kind in ("MOS1", "BSIM3", "BSIM4", "HISIM2", "VDMOS")],
}
# What these models cannot do without. Ohmic has no HISIMHV1, whose terms differ from those of version 2.
MORE = {"BSIM1": "tox=0.03 vfb=-0.8 phi=0.7 k1=0.5 vdd=5 muz=600 mus=650", "BSIM2": "tox=0.03 vfb=-0.8 phi=0.7 k1=0.5 vdd=5 mu0=600"}
SOURCES = [
    ("SIN", "dc=1 ampl=2 f=1Meg td=100n theta=100k phase=30 ac=1 ph=20"),
    ("PULSE", "y1=0 y2=1 td=100n tr=10n tf=20n tw=200n per=500n"),
    ("EXP", "y1=0 y2=1 td1=100n tau1=50n td2=500n tau2=100n"),
    ("AM", "vo=1 vmo=0.5 vma=1 fm=1Meg fc=10Meg td=50n"),
    ("SFFM", "vo=0 va=1 fm=5Meg mdi=2 fc=1Meg"),
    ("PWL", 'pwl="0 0 100n 1 200n 1 300n -1"'),
    ("DC", "dc=2.5 ac=1"),
]


def grid(count):
    return round(count * GRID, 2)


def sim(device, kind="", params="", pins=""):
    """The fields of a simulation model."""
    fields = {"Sim.Device": device, "Sim.Type": kind, "Sim.Params": params, "Sim.Pins": pins}
    return {name: value for name, value in fields.items() if value}


def numbered(names):
    return " ".join(f"{number}={name}" for number, name in enumerate(names, 1))


def transistors(folder):
    """Every transistor as an amplifier with a load, one sheet for each family."""
    for family, kinds in TRANSISTORS.items():
        # The formats of KiCad 7, 8 and 9.
        sheet = Sheet(family, {"bjt": 20230121, "jfet": 20231120}.get(family, 20250114))
        boxes = Boxes(sheet)
        for name, value in (("vdd", "3"), ("vss", "-3")):
            boxes.place(f"V{name}", value, [name, "0"])
        boxes.place("V1", "in", ["in", "0"], sim("V", "PULSE", "y1=0.2 y2=1 td=10n tr=50n tf=50n tw=200n per=500n"))
        boxes.place("V2", "in", ["ip", "0"], sim("V", "PULSE", "y1=-0.2 y2=-1 td=10n tr=50n tf=50n tw=200n per=500n"))
        # Beside these loads, the leakage of a gate is too small for a comparison.
        boxes.place("R1", "1k", ["in", "0"])
        boxes.place("R2", "1k", ["ip", "0"])
        for index, (device, kind) in enumerate(kinds, 1):
            is_positive = device[0] == "N"
            # The gate of a MESFET is a diode, so its signal turns it off.
            out, gate, rail, drive = f"out{index}", f"g{index}", "vdd" if is_positive else "vss", "in" if is_positive != (family == "mes") else "ip"
            boxes.place(f"RD{index}", "10k", [rail, out])
            boxes.place(f"RG{index}", "10k" if family in ("bjt", "mes") else "100", [drive, gate])
            sign = "" if is_positive else "-"
            if family == "bjt":
                params = "is=1e-15 bf=80" if kind == "GUMMELPOON" else ""
                # Only HICUM needs a pin for its substrate. The other one shows its temperature.
                more = ["0", "heat"] if kind == "HICUML2" else []
                # KiCad 9 has no names for these two pins, only an order.
                pins = "" if more else "1=C 2=B 3=E"
                boxes.place(f"Q{index}", kind, [out, gate, "0", *more], sim(device, kind, params, pins))
            elif family in ("jfet", "mes", "hfet"):
                # HFETs and JFETs conduct at 0 V.
                params = "" if kind.startswith("HFET") else f"vto={'-2' if family == 'jfet' or is_positive else '2'}"
                boxes.place(f"{'J' if family == 'jfet' else 'Z'}{index}", kind, [out, gate, "0"], sim(device, kind, params, "1=D 2=G 3=S"))
            elif kind == "VDMOS":
                boxes.place(f"M{index}", kind, [gate, out, "0"], sim(device, kind, f"vto={sign}0.5 kp=0.1", "1=G 2=D 3=S"))
            else:
                boxes.place(f"M{index}", kind, [out, gate, "0", "0"], sim(device, kind, ("w=10u l=5u " + MORE.get(kind, "")).strip(), "1=D 2=G 3=S 4=B"))
        sweep = ".dc V1 0 1 0.02" if family == "hfet" else ".tran 1n 600n"
        sheet.text(f".options reltol=1e-5\n.op\n{sweep}")
        save(sheet, folder)


def parts(folder):
    """Passive parts, diodes, switches, lines and sources."""
    sheet = Sheet("parts")
    boxes = Boxes(sheet)
    boxes.place("V1", "1", ["in", "0"], sim("V", "PULSE", "y1=0 y2=2 td=10n tr=20n tf=20n tw=200n per=500n ac=1"))
    # Values as people write them, with a model that KiCad infers from the letter.
    boxes.place("R1", "4.7k", ["in", "a"])
    boxes.place("C1", "100pF", ["a", "0"])
    boxes.place("L1", "10uH", ["in", "b"])
    boxes.place("R2", "0.1k", ["b", "0"])
    boxes.place("C2", "x", ["in", "c"], sim("C", params="c=1n"))
    boxes.place("R3", "50 Ohm", ["c", "0"], sim("R", params="r=50 tc1=1m"))
    boxes.place("R4", "x", ["c", "d"], sim("R", "=", 'r="1k+100*v(/in)"'))
    boxes.place("C3", "x", ["d", "0"], sim("C", "=", 'c="10p"'))
    boxes.place("D1", "x", ["in", "e"], sim("D", params="is=1f n=1.1 rs=1 cjo=2p", pins="1=A 2=K"))
    boxes.place("D2", "x", ["0", "e"], sim("D", params="is=1f bv=5", pins="1=K 2=A"))
    boxes.place("R5", "1k", ["e", "0"])
    boxes.place("RV1", "10k", ["in", "f", "0"], sim("R", "POT", "r=10k pos=0.3", "1=r1 2=wiper 3=r0"))
    boxes.place("L2", "1u", ["in", "h"], sim("L", params="l=1u"))
    boxes.place("L3", "2u", ["k", "0"], sim("L", params="l=2u"))
    boxes.place("K1", "x", ["h", "k"], sim("K", params="k=0.8 l1=L2 l2=L3"))
    boxes.place("R6", "100", ["h", "0"])
    boxes.place("R7", "100", ["k", "0"])
    pins = numbered(("ctrl+", "ctrl-", "no+", "no-"))
    boxes.place("S1", "x", ["in", "0", "m", "0"], sim("SW", "V", "thr=1 his=0.1 ron=10 roff=1Meg", pins))
    boxes.place("R8", "1k", ["in", "m"])
    boxes.place("R9", "1k", ["in", "n"])
    boxes.place("S2", "x", ["n", "0", "p", "0"], sim("SW", "I", "thr=1m his=0.1m ron=10 roff=1Meg", pins))
    boxes.place("R10", "1k", ["in", "p"])
    boxes.place("T1", "x", ["in", "0", "q", "0"], sim("TLINE", "", "z0=50 td=20n", numbered(("1+", "1-", "2+", "2-"))))
    boxes.place("R11", "75", ["q", "0"])
    boxes.place("O1", "x", ["in", "0", "r", "0"], sim("TLINE", "RLGC", "len=2 r=1 l=250n g=0 c=100p", numbered(("1+", "1-", "2+", "2-"))))
    boxes.place("R12", "75", ["r", "0"])
    # A line of a netlist as it is.
    boxes.place("E1", "x", ["s", "0", "in", "0"], {"Sim.Device": "SPICE", "Sim.Params": 'type="E" model="2"'})
    boxes.place("R13", "1k", ["s", "0"])
    for index, (kind, params) in enumerate(SOURCES, 1):
        boxes.place(f"V1{index}", "x", [f"v{index}", "0"], sim("V", kind, params))
        boxes.place(f"R2{index}", "1k", [f"v{index}", "0"])
        boxes.place(f"I1{index}", "x", ["0", f"i{index}"], sim("I", kind, params.replace("ampl=2", "ampl=2m")))
        boxes.place(f"R3{index}", "1k", [f"i{index}", "0"])
    boxes.place("V18", "x", ["v8", "0"], sim("V", "=", 'v="v(/in)*2+1"'))
    boxes.place("R28", "1k", ["v8", "0"])
    boxes.place("V19", "3.3V", ["v9", "0"])
    boxes.place("R29", "1k", ["v9", "0"])
    # Left out in both programs.
    boxes.place("R98", "1", ["in", "0"], {"Sim.Enable": "0"})
    boxes.place("R99", "1", ["in", "0"], flags="(exclude_from_sim yes) (in_bom yes) (on_board yes) (dnp no)")
    # Sources that others control, and numbers where only the drawing says that `1M` is a million.
    boxes.place("E2", "x", ["w1", "0", "in", "0"], sim("E", params="gain=2"))
    boxes.place("G2", "x", ["in", "0", "w2", "0"], sim("G", params="gain=1m", pins="1=3 2=4 3=1 4=2"))
    boxes.place("F2", "x", ["w3", "0"], sim("F", params="gain=3 control=V19"))
    boxes.place("H2", "x", ["w4", "0"], sim("H", params="gain=50 control=V19"))
    boxes.place("R41", "x", ["w1", "0"], {"Sim.Device": "SPICE", "Sim.Params": 'type="R" model="1M"'})
    boxes.place("R42", "1,000k", ["w2", "0"], {"Spice_Primitive": "R", "Spice_Netlist_Enabled": "Y"})
    boxes.place("R43", "10,000", ["w3", "0"])
    boxes.place("R44", "1k", ["w4", "0"])
    # The third pin has no node in the model.
    boxes.place("R45", "x", ["w5", "w6", "0"], {"Sim.Device": "SPICE", "Sim.Params": 'type="R" model="1k"', "Sim.Pins": "1=1 3=2"})
    boxes.place("V20", "x", ["w5", "w6"], sim("V", "PWL", 'pwl="0 0 100n 1 1M 1"'))
    boxes.place("R46", "1k", ["w6", "0"])
    sheet.text(".options reltol=1e-5\n.op\n.ac dec 5 1k 100Meg\n.tran 0.1n 600n 0 0.1n")
    sheet.text("The text above has statements, this one is a note.", 20, 10)
    save(sheet, folder)


MODELS = """* Models for models.kicad_sch.
.model small NPN(is=1e-15 bf=100)
.model fast D(is=1e-14 cjo=1p)
.model weak NMOS(vto=0.7 kp=100u)
.model close SW(vt=1 vh=0.1 ron=10 roff=1Meg)
.subckt amp inp inn out params: gain=10
E1 out 0 inp inn {gain}
R1 inp inn 1Meg
.ends
"""


def models(folder):
    """Symbols with models from a file, in the order of the pins that the drawing chooses."""
    sheet = Sheet("models")
    boxes = Boxes(sheet)
    (folder / "models.lib").write_text(MODELS)

    def named(name, pins, device="", params=""):
        fields = {"Sim.Library": "models.lib", "Sim.Name": name, "Sim.Pins": pins, "Sim.Device": device, "Sim.Params": params}
        return {key: value for key, value in fields.items() if value}

    boxes.place("V1", "2", ["in", "0"], sim("V", "PULSE", "y1=0 y2=2 td=10n tr=20n tf=20n tw=200n per=500n"))
    boxes.place("R1", "10k", ["in", "b"])
    boxes.place("Q1", "small", ["0", "b", "c"], named("small", "1=E 2=B 3=C", "NPN"))
    boxes.place("R2", "1k", ["in", "c"])
    boxes.place("D1", "fast", ["k", "in"], named("fast", "1=K 2=A", "D"))
    boxes.place("R3", "1k", ["k", "0"])
    boxes.place("M1", "weak", ["in", "d", "0", "0"], named("weak", "1=G 2=D 3=S 4=B", "NMOS", "w=20u l=1u"))
    boxes.place("R4", "10k", ["in", "d"])
    boxes.place("U1", "amp", ["out", "in", "k"], named("amp", "1=out 2=inp 3=inn", "SUBCKT"))
    boxes.place("U2", "amp", ["out2", "k", "in"], named("amp", "1=out 2=inp 3=inn", "SUBCKT", "gain=3"))
    boxes.place("R5", "1k", ["out", "0"])
    boxes.place("R6", "1k", ["out2", "0"])
    sheet.text(".op\n.tran 1n 600n")
    save(sheet, folder)


def two_pins(sheet):
    sheet.define("t:R", [(1, "~", 0, GRID, 270), (2, "~", 0, -GRID, 90)])
    sheet.define("power:GND", [(1, "GND", 0, 0, 90, "power_in")], power=True)
    sheet.define("power:VCC", [(1, "VCC", 0, 0, 90, "power_in")], power=True)


def resistor(sheet, reference, x, y, first=None, second=None, value="1k", **more):
    """A resistor whose pins are at (x, y) and two steps below. A label with `@` is hierarchical, with `!` global."""
    kinds = {"@": "hierarchical_label", "!": "global_label"}
    sheet.symbol("t:R", reference, value, grid(x), grid(y + 1), **more)
    for label, at in ((first, y), (second, y + 2)):
        if label:
            sheet.label(label.lstrip("@!"), grid(x), grid(at), kinds.get(label[0], "label"))


def sheets(folder):
    """A sheet that is used twice, with another one inside, buses between them, and power symbols."""
    root, inner, deep = Sheet("sheets"), Sheet("sheets_inner", project="sheets"), Sheet("sheets_deep", project="sheets")
    for sheet in (root, inner, deep):
        two_pins(sheet)
    pins = [("IN", 22), ("OUT", 24), ("NC", 26), ("D[0..2]", 28), ("USB{DP DM}", 30)]
    first = root.sheet("first", "sheets_inner.kicad_sch", grid(20), grid(20), [(name, grid(20), grid(y)) for name, y in pins], height=30.48)
    second = root.sheet("second one", "sheets_inner.kicad_sch", grid(40), grid(20), [(name, grid(40), grid(y)) for name, y in pins], height=30.48)
    resistor(root, "R1", 20, 22, "vin")
    resistor(root, "R2", 40, 22)
    root.label("mid", grid(20), grid(24))
    root.label("mid", grid(40), grid(22))
    resistor(root, "R3", 5, 5, "!everywhere", "vin")
    resistor(root, "R4", 10, 5, "VCC", "/first/loc")
    root.symbol("power:VCC", "#PWR1", "VCC", grid(15), grid(5))
    resistor(root, "R5", 15, 5, None, "~{RESET}")
    root.symbol("power:GND", "#PWR2", "GND", grid(18), grid(5))
    resistor(root, "R6", 18, 5, None, "mid")
    resistor(root, "V1", 60, 5, "VCC", "mid", value="5")
    resistor(root, "V2", 65, 5, "vin", "!GND", value="3.3V")
    # Buses: a row with other numbers outside, and a group.
    for x, name in ((20, "one"), (40, "two")):
        # KiCad ends a bus where an entry begins.
        root.bus((grid(x - 6), grid(28)), (grid(x - 4), grid(28)), (grid(x), grid(28)))
        root.label(f"{name}[4..6]", grid(x - 6), grid(28))
        root.bus((grid(x - 6), grid(30)), (grid(x), grid(30)))
        root.label(f"{name}{{DP DM}}", grid(x - 6), grid(30))
        for k, member in enumerate((f"{name}4", f"{name}6", f"{name}.DP", f"{name}.DM")):
            resistor(root, f"R{x + k}", x + 3 * k, 40, member, "vin")
    root.entry(grid(16), grid(28), GRID, GRID)
    root.wire((grid(17), grid(29)), (grid(17), grid(34)))
    root.label("one5", grid(17), grid(29))
    resistor(root, "R7", 17, 34, None, "vin")
    # Wires that cross, with and without a junction, and one that ends on another.
    for y, is_joined in ((50, False), (56, True)):
        root.wire((grid(10), grid(y)), (grid(13), grid(y)), (grid(16), grid(y)))
        root.wire((grid(13), grid(y - 2)), (grid(13), grid(y)) if is_joined else (grid(13), grid(y + 2)))
        if is_joined:
            root.junction(grid(13), grid(y))
        resistor(root, f"R{y}", 10, y, None, "vin")
        resistor(root, f"R{y + 1}", 13, y - 4, "vin")
        resistor(root, f"R{y + 2}", 16, y, None, "vin")
    # Marks for signs in names, and a pin that stays open.
    resistor(root, "R8", 25, 5, "a{slash}b c", "vin")
    root.no_connect(grid(25), grid(5))
    # A wire that goes on behind the pin of a sheet.
    root.wire((grid(18), grid(26)), (grid(23), grid(26)))
    resistor(root, "R9", 23, 26, None, "vin")
    root.text(".param r=1\n.options reltol=1e-4", 30, 200)
    root.text("Just a note", 30, 205)
    root.text(".op", 30, 210)
    paths = lambda number: {f"/{root.uuid}/{first}": f"R{number}", f"/{root.uuid}/{second}": f"R{number + 100}"}
    resistor(inner, "R110", 10, 10, "@IN", "loc", paths=paths(110))
    resistor(inner, "R111", 14, 10, "loc", "@OUT", paths=paths(111))
    resistor(inner, "R112", 18, 10, "!everywhere", "@NC", paths=paths(112))
    inner.symbol("power:GND", "#PWR3", "GND", grid(22), grid(10), paths={path: f"#PWR{ref[1:]}" for path, ref in paths(103).items()})
    resistor(inner, "R113", 22, 10, None, "VCC", paths=paths(113))
    for y, name in ((20, "D[0..2]"), (22, "USB{DP DM}")):
        inner.bus((grid(10), grid(y)), (grid(20), grid(y)))
        inner.label(name, grid(10), grid(y), "hierarchical_label")
    for k, member in enumerate(("D0", "D1", "D2", "USB.DP", "USB.DM")):
        resistor(inner, f"R{120 + k}", 10 + 3 * k, 30, member, "loc", paths=paths(120 + k))
    below = inner.sheet("deep", "sheets_deep.kicad_sch", grid(40), grid(10), [("X", grid(40), grid(12)), ("Y", grid(40), grid(14))], path=f"/{root.uuid}/{first}")
    inner.label("loc", grid(40), grid(12))
    inner.label("low", grid(40), grid(14))
    deeper = lambda number: {f"/{root.uuid}/{above}/{below}": f"R{number + more}" for above, more in ((first, 0), (second, 100))}
    resistor(deep, "R130", 10, 10, "@X", "@Y", paths=deeper(130))
    resistor(deep, "R131", 14, 10, "@Y", "inside", paths=deeper(131))
    for sheet in (inner, deep):
        save(sheet, folder, is_root=False)
    save(root, folder)


def symbols(folder):
    """Symbols that are turned and mirrored, and those with units that share a pin."""
    sheet = Sheet("symbols")
    two_pins(sheet)
    sheet.define("t:odd", [(1, "A", GRID, 2 * GRID, 0), (2, "B", -GRID, 0, 0)])
    for index, (angle, mirror) in enumerate(((angle, mirror) for angle in (0, 90, 180, 270) for mirror in (None, "x", "y")), 1):
        x, y = grid(8 * index), grid(20)
        sheet.symbol("t:odd", f"R{index}", "1k", x, y, angle=angle, mirror=mirror)
        for across in (-2, -1, 0, 1, 2):
            for down in (-2, -1, 0, 1, 2):
                if sorted((abs(across), abs(down))) in ([0, 1], [1, 2]):
                    sheet.label(f"x{across}y{down}_{index}".replace("-", "m"), round(x + across * GRID, 2), round(y + down * GRID, 2))
    shared = (5, "VDD", 0, 2 * GRID, 0)
    pair = {0: [shared], 1: [(1, "A", 0, 0, 0), (2, "Y", 0, -GRID, 0)], 2: [(3, "A", 0, 0, 0), (4, "Y", 0, -GRID, 0)]}
    sheet.define("t:pair", [], units=pair)
    fields = {"Sim.Device": "SPICE", "Sim.Params": 'type="X" model="two"'}
    for reference, library, x in (("U1", "t:pair", 10), ("U2", "t:pair", 40)):
        for unit in (1, 2):
            at = grid(x + 10 * unit), grid(40)
            sheet.symbol(library, reference, "two", *at, unit=unit, fields=fields)
            for name, down in (("supply", -2), (f"in{unit}", 0), (f"{reference}out{unit}", 1)):
                sheet.label(name, at[0], round(at[1] + down * GRID, 2))
    sheet.text(".subckt two a1 y1 a2 y2 vdd\nR1 a1 y1 1k\nR2 a2 y2 1k\nR3 vdd 0 1k\n.ends")
    sheet.text(".op", 20, 40)
    resistor(sheet, "V1", 20, 60, "in1", "!GND", value="5")
    for index in range(1, 13):
        # A way to ground for one end of each turned symbol.
        ends = {1: "x1ym2", 2: "x1y2", 3: "xm1ym2", 4: "xm2ym1", 5: "xm2y1", 6: "x2ym1", 7: "xm1y2", 8: "xm1ym2", 9: "x1y2", 10: "x2y1", 11: "x2ym1", 12: "xm2y1"}
        resistor(sheet, f"R{60 + index}", 5 * index, 80, f"{ends[index]}_{index}", "!GND")
    resistor(sheet, "R50", 10, 60, "supply", "!GND")
    resistor(sheet, "R52", 25, 60, "in2", "!GND")
    resistor(sheet, "R51", 15, 60, "in1", "!GND", flags="(exclude_from_sim no) (in_bom yes) (on_board yes) (dnp yes)")
    save(sheet, folder)


def pairs(folder):
    """Pairs of pins of an IBIS file, as the symbols of KiCad for them are: a driver, a line and a receiver."""
    boxes = Boxes(Sheet("pairs"))
    chip = {"Sim.Library": "pairs.ibs", "Sim.Name": "Pairs", "Sim.Device": "IBIS", "Sim.Ibis.Diff": "1"}
    sends = {"Sim.Ibis.Pin": "1", "Sim.Ibis.Model": "OUT", "Sim.Type": "RECTDRIVER", "Sim.Params": "ton=5n toff=5n td=1n n=2"}
    hears = {"Sim.Ibis.Pin": "3", "Sim.Ibis.Model": "IN", "Sim.Type": "DEVICE"}
    rests = {"Sim.Ibis.Pin": "1", "Sim.Ibis.Model": "OUT", "Sim.Type": "DCDRIVER", "Sim.Params": "dc=high vcc=MIN rpin=MIN lpin=MIN cpin=MIN"}
    names = ["REF", "+", "-"]
    boxes.place("U1", "IBIS_DRIVER_DIFF", ["0", "p", "n"], {**chip, **sends, "Sim.Pins": "1=GND 2=+ 3=-"}, names)
    for reference, ends in (("T1", ["p", "0", "a", "0"]), ("T2", ["n", "0", "b", "0"])):
        fields = {"Sim.Device": "TLINE", "Sim.Params": "z0=50 td=1n", "Sim.Pins": "1=1+ 2=1- 3=2+ 4=2-"}
        boxes.place(reference, "line", ends, fields)
    boxes.place("R1", "100", ["a", "b"])
    boxes.place("U2", "IBIS_DEVICE_DIFF", ["0", "a", "b"], {**chip, **hears, "Sim.Pins": "1=1 2=2 3=3"}, names)
    # Its pins are numbered the other way round.
    boxes.place("U3", "IBIS_DRIVER_DIFF", ["0", "low", "high"], {**chip, **rests, "Sim.Pins": "1=GND 2=- 3=+"}, names)
    boxes.place("R2", "100", ["low", "high"])
    boxes.sheet.text(".tran 20p 25n")
    save(boxes.sheet, folder)


def save(sheet, folder, is_root=True):
    sheet.write(folder / f"{sheet.name}.kicad_sch", is_root)
    if is_root:
        (folder / f"{sheet.name}.kicad_pro").write_text("{}\n")


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    folder = Path(sys.argv[1])
    folder.mkdir(parents=True, exist_ok=True)
    for draw in (transistors, parts, models, sheets, symbols, pairs):
        draw(folder)


if __name__ == "__main__":
    main()
