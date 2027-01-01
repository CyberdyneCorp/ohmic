"""Draws a small circuit as a layout, with or without mistakes, and knows which circuit it drew.

Each transistor is a row of fingers. Each of its ends goes up on metal 2 to a track of metal 3, which is one net:

    track of net a  ====o=========o====     metal 3, `o` is a via
    track of net b  =o==|====o====|====
                     |  |    |    |         metal 2
                    [ transistor 1 ] ...

A mistake changes the plan before it is drawn. What is connected then follows from the plan, and not from
the shapes, so the right verdict on the layout is known.
"""

import dataclasses

import gds
import truth

PITCH = 900       # Between the columns of a transistor.
TRACK = 1000      # Between the tracks.
HALF = 250        # Half the width of a wire or pad.


@dataclasses.dataclass
class Process:
    """Layers, sizes of contacts and vias, and names of devices."""

    name: str
    active: tuple
    tap: tuple
    poly: tuple
    nwell: tuple
    nplus: tuple            # or nothing, where all that is not p+ is n+
    pplus: tuple
    stack: list             # (layer of a cut, its size, layer of the wire above it), from the contact to metal 2
    via2: tuple
    metal3: tuple
    text: tuple
    pin: tuple
    poly_mark: tuple        # a mask that contacts of polysilicon need, or nothing
    models: dict            # from a short name to (name of the device, layers that mark it)
    resistor: tuple         # (layers of the body, layers of the whole strip)
    capacitor: tuple = None  # (plate, size of the via on it, via, metal above)
    grid: int = 5


SKY130 = Process(
    "sky130", (65, 20), (65, 44), (66, 20), (64, 20), (93, 44), (94, 20),
    [((66, 44), 170, (67, 20)), ((67, 44), 170, (68, 20)), ((68, 44), 150, (69, 20))],
    ((69, 44), 200), (70, 20), (70, 5), (70, 16), (95, 20),
    {"n": ("sky130_fd_pr__nfet_01v8", []), "p": ("sky130_fd_pr__pfet_01v8", []),
     "nl": ("sky130_fd_pr__nfet_01v8_lvt", [(125, 44)]), "ph": ("sky130_fd_pr__pfet_01v8_hvt", [(78, 44)]),
     "r": ("sky130_fd_pr__res_generic_po", []), "c": ("sky130_fd_pr__cap_mim_m3_1", [])},
    ([(66, 13)], []), ((89, 44), 200, (70, 44), (71, 20)))
GF180 = Process(
    "gf180mcu", (22, 0), (22, 0), (30, 0), (21, 0), (32, 0), (31, 0),
    [((33, 0), 220, (34, 0)), ((35, 0), 260, (36, 0))],
    ((38, 0), 260), (42, 0), (42, 10), (42, 0), None,
    {"n": ("nfet_03v3", []), "p": ("pfet_03v3", []), "nl": ("nfet_06v0", [(55, 0)]), "ph": ("pfet_06v0", [(55, 0)]),
     "r": ("ppolyf_u", [])},
    ([(110, 5), (49, 0)], [(31, 0)]))
SG13G2 = Process(
    "sg13g2", (1, 0), (1, 0), (5, 0), (31, 0), None, (14, 0),
    [((6, 0), 160, (8, 0)), ((19, 0), 190, (10, 0))],
    ((29, 0), 190), (30, 0), (30, 25), (30, 2), None,
    {"n": ("sg13_lv_nmos", []), "p": ("sg13_lv_pmos", []), "nl": ("sg13_hv_nmos", [(44, 0)]),
     "ph": ("sg13_hv_pmos", [(44, 0)]), "r": ("rsil", [])},
    ([(128, 0), (24, 0)], [(111, 0)]))
PROCESSES = {process.name: process for process in (SKY130, GF180, SG13G2)}


@dataclasses.dataclass
class Device:
    """A part of the schematic. Sizes are in nanometres, and `w` is that of one finger."""

    model: str
    nets: list
    w: int
    l: int
    fingers: int = 1

    @property
    def kind(self):
        return self.model if self.model in "rc" else "m"


@dataclasses.dataclass
class Design:
    name: str
    pins: list
    devices: list

    def circuit(self, process):
        """The circuit of the schematic. Nets that no pin names are called by themselves."""
        parts = [truth.Part(d.kind, process.models[d.model][0], tuple(d.nets), d.w * d.fingers, d.l)
                 for d in self.devices]
        return truth.Circuit(parts, {pin: pin for pin in self.pins})


@dataclasses.dataclass
class Terminal:
    """A place where a device meets its column of metal 2."""

    device: int
    role: str               # "sd", "g", "b" or the end of a resistor or capacitor: "1", "2"
    net: str
    x: int = 0
    y: int = 0
    missing: int = None     # The cut of the stack that is left out: 0 is the contact, 2 or 3 the via to metal 3.


@dataclasses.dataclass
class Plan:
    """What will be drawn."""

    process: Process
    design: Design
    terminals: list = dataclasses.field(default_factory=list)
    texts: dict = dataclasses.field(default_factory=dict)     # from a track to the text on it
    cuts: list = dataclasses.field(default_factory=list)      # (track, x)
    shorts: list = dataclasses.field(default_factory=list)    # (track, the one above it, x)
    shapes: list = dataclasses.field(default_factory=list)
    tracks: list = dataclasses.field(default_factory=list)
    width: int = 0

    def __post_init__(self):
        self.tracks = list(dict.fromkeys(net for device in self.design.devices for net in device.nets))
        self.texts = {pin: pin for pin in self.design.pins}
        self._place()

    # Places.

    def _place(self):
        x = 0
        for at, device in enumerate(self.design.devices):
            draw = {"m": self._transistor, "r": self._resistor, "c": self._capacitor}[device.kind]
            x = draw(at, device, x) + 2500
        self.width = x
        self.base = max(shape.box[3] for shape in self.shapes) + 2000

    def _add(self, layer, *box):
        self.shapes.append(gds.rectangle(layer, *box))

    def _transistor(self, at, device, x):
        process, w = self.process, device.w
        step = max(PITCH, 600 + device.l // 2)
        drain, gate, source, bulk = device.nets
        is_n = device.model.startswith("n")
        first = x
        for finger in range(device.fingers + 1):
            net = source if finger % 2 else drain
            self.terminals.append(Terminal(at, "sd", net, x, w // 2))
            if finger < device.fingers:
                self._gate(at, device, gate, x + step)
                x += 2 * step
        self._add(process.active, first - HALF, 0, x + HALF, w)
        implant = (first - 400, -150, x + 400, w + 150)
        own, other = (process.nplus, process.pplus) if is_n else (process.pplus, process.nplus)
        for layer in [own, *process.models[device.model][1]]:
            if layer:
                self._add(layer, *implant)
        x += 1500
        self._add(process.tap, x - 300, 0, x + 300, 600)
        if other:
            self._add(other, x - 450, -150, x + 450, 750)
        self.terminals.append(Terminal(at, "b", bulk, x, 300))
        if not is_n:
            self._add(process.nwell, first - 700, -700, x + 700, max(w, 600) + 1300)
        return x

    def _gate(self, at, device, net, x):
        half, top = device.l // 2, device.w + 700
        self._add(self.process.poly, x - half, -300, x + device.l - half, top + HALF)
        self._poly_pad(x, top)
        self.terminals.append(Terminal(at, "g", net, x, top))

    def _poly_pad(self, x, y):
        self._add(self.process.poly, x - HALF, y - HALF, x + HALF, y + HALF)
        if self.process.poly_mark:
            self._add(self.process.poly_mark, x - HALF, y - HALF, x + HALF, y + HALF)

    def _resistor(self, at, device, x):
        process, half = self.process, device.w // 2
        body, strip = process.resistor
        end = x + 1000 + device.l
        y = half
        self._add(process.poly, x - 300, 0, end + 300, device.w)
        for layer in body:
            self._add(layer, x + 500, *((0, end - 500, device.w) if layer == body[0] else (-200, end - 500, device.w + 200)))
        for layer in strip:
            self._add(layer, x - 500, -200, end + 500, device.w + 200)
        if process.poly_mark:
            for left in (x, end):
                self._add(process.poly_mark, left - 300, -50, left + 300, device.w + 50)
        self.terminals += [Terminal(at, "1", device.nets[0], x, y), Terminal(at, "2", device.nets[1], end, y)]
        # The bulk: a tap of the substrate beside it.
        self._add(process.tap, end + 1200, 0, end + 1800, 600)
        self._add(process.pplus, end + 1050, -150, end + 1950, 750)
        self.terminals.append(Terminal(at, "b", device.nets[2], end + 1500, 300))
        return end + 1500

    def _capacitor(self, at, device, x):
        process, side = self.process, device.w
        plate, size, via, metal = process.capacitor
        top, bottom = x + side // 2, x + side + 1000
        self._add(process.metal3, x - 500, -500, bottom + HALF, device.l + 500)
        self._add(plate, x, 0, x + side, device.l)
        # Metal 4 leaves the plate to the left, and goes down to metal 2 beside it.
        left, y = x - 1500, device.l // 2
        self._add(metal, left - HALF, y - HALF, top + HALF, y + HALF)
        half = size // 2
        self._add(via, top - half, y - half, top + half, y + half)
        self._add(via, left - half, y - half, left + half, y + half)
        cut, size = process.via2
        half = size // 2
        for place in (left, bottom):
            self._add(cut, place - half, y - half, place + half, y + half)
        self._add(process.metal3, left - HALF, y - HALF, left + HALF, y + HALF)
        self.terminals += [Terminal(at, "1", device.nets[0], left, y), Terminal(at, "2", device.nets[1], bottom, y)]
        return bottom

    # What is connected.

    def _node(self, terminal):
        """The net of a terminal: a piece of a track, or nothing but itself."""
        if terminal.missing is not None:
            return ("open", id(terminal))
        return self._piece(terminal.net, terminal.x)

    def _piece(self, track, x):
        return ("track", track, sum(1 for net, at in self.cuts if net == track and at < x))

    def circuit(self):
        """The circuit of this layout."""
        parent = {}

        def find(node):
            while parent.get(node, node) != node:
                node = parent[node]
            return node

        def join(one, two):
            parent[find(one)] = find(two)

        for one, two, x in self.shorts:
            join(self._piece(one, x), self._piece(two, x))
        devices = self.design.devices
        for terminal in self.terminals:
            if terminal.role == "b":
                join(self._node(terminal), self._bulk(terminal.device))
        parts = [part for at in range(len(devices)) for part in self._parts(at, find)]
        pins = {}
        for track, text in self.texts.items():
            if text is not None:
                pins[text] = find(self._piece(track, -400))
        return truth.Circuit(parts, pins)

    def _bulk(self, at):
        return ("well", at) if self.design.devices[at].model.startswith("p") else ("substrate",)

    def _parts(self, at, find):
        device = self.design.devices[at]
        own = [terminal for terminal in self.terminals if terminal.device == at]
        node = {role: [find(self._node(t)) for t in own if t.role == role] for role in ("sd", "g", "1", "2")}
        bulk = find(self._bulk(at))
        model = self.process.models[device.model][0]
        if device.kind == "m":
            return [truth.Part("m", model, (one, gate, two, bulk), device.w, device.l)
                    for one, gate, two in zip(node["sd"], node["g"], node["sd"][1:])]
        ends = (node["1"][0], node["2"][0])
        return [truth.Part(device.kind, model, ends + ((bulk,) if device.kind == "r" else ()), device.w, device.l)]

    # Shapes.

    def library(self):
        """The layout as a file of GDSII with one cell."""
        shapes = list(self.shapes)
        for terminal in self.terminals:
            shapes += self._column(terminal)
        for track in self.tracks:
            shapes += self._track(track)
        for one, _, x in self.shorts:
            y = self._height(one)
            shapes.append(gds.rectangle(self.process.metal3, x - 150, y, x + 150, y + TRACK))
        return gds.Library({self.design.name: shapes})

    def _height(self, track):
        return self.base + self.tracks.index(track) * TRACK

    def _column(self, terminal):
        process, x, y = self.process, terminal.x, terminal.y
        top = self._height(terminal.net)
        shapes = []
        is_wire = self.design.devices[terminal.device].kind != "c"
        for at, (cut, size, wire) in enumerate(process.stack):
            is_last = at == len(process.stack) - 1
            if is_wire:
                if terminal.missing != at:
                    half = size // 2
                    shapes.append(gds.rectangle(cut, x - half, y - half, x + size - half, y + size - half))
                shapes.append(gds.rectangle(wire, x - HALF, y - HALF, x + HALF, (top if is_last else y) + HALF))
            elif is_last:
                shapes.append(gds.rectangle(wire, x - HALF, y - HALF, x + HALF, top + HALF))
        if terminal.missing != len(process.stack):
            cut, size = process.via2
            half = size // 2
            shapes.append(gds.rectangle(cut, x - half, top - half, x + size - half, top + size - half))
        return shapes

    def _track(self, track):
        process, y = self.process, self._height(track)
        edges = [-600, *sorted(x for net, x in self.cuts if net == track), self.width]
        shapes = [gds.rectangle(process.metal3, left + (200 if at else 0), y - HALF, right - 200, y + HALF)
                  for at, (left, right) in enumerate(zip(edges, edges[1:]))]
        if self.texts.get(track) is not None:
            if process.pin != process.metal3:
                shapes.append(gds.rectangle(process.pin, -600, y - HALF, -200, y + HALF))
            shapes.append(gds.label(process.text, -400, y, self.texts[track]))
        return shapes
