"""The cells of the libraries of a process kit, as they are and with one mistake.

Nobody knows the right verdict on a real cell but the programs, so here they are compared with each other. A mistake in
a shape may change nothing: a contact less where there are two is no open.
"""

import dataclasses
import re

import gds

# The library of each kit: layout, schematic, and what its models are called in the kit.
LIBRARIES = {
    "sky130": ("sky130_fd_sc_hd/gds/sky130_fd_sc_hd.gds", "sky130_fd_sc_hd/cdl/sky130_fd_sc_hd.cdl", "sky130_fd_pr__", "VNB"),
    "gf180mcu": ("gf180mcu_fd_sc_mcu7t5v0/gds/gf180mcu_fd_sc_mcu7t5v0.gds",
                 "gf180mcu_fd_sc_mcu7t5v0/cdl/gf180mcu_fd_sc_mcu7t5v0.cdl", "", "VPW"),
    "sg13g2": ("sg13g2_stdcell/gds/sg13g2_stdcell.gds", "sg13g2_stdcell/cdl/sg13g2_stdcell.cdl", "", "VSS"),
}
# Layers whose shapes a mistake removes or joins: cuts, wires, polysilicon, diffusion, wells. Then those of texts.
LAYERS = {
    "sky130": ([(66, 44), (67, 44), (67, 20), (68, 20), (66, 20), (65, 20), (65, 44), (64, 20), (93, 44), (94, 20), (78, 44)],
               [(67, 20), (68, 20), (66, 20), (65, 20)]),
    "gf180mcu": ([(33, 0), (34, 0), (30, 0), (22, 0), (21, 0), (31, 0), (32, 0)], [(34, 0), (30, 0), (22, 0)]),
    "sg13g2": ([(6, 0), (8, 0), (5, 0), (1, 0), (31, 0), (14, 0)], [(8, 0), (5, 0), (1, 0)]),
}


@dataclasses.dataclass
class Transistor:
    name: str
    nets: list
    model: str
    w: float    # in micrometres
    l: float


@dataclasses.dataclass
class Cell:
    name: str
    pins: list
    devices: list

    def write(self, path, letter, unit):
        lines = [f"* {self.name}", f".subckt {self.name} {' '.join(self.pins)}"]
        # The deck of SKY130 for KLayout has no model of its own for narrow transistors.
        name = (lambda model: model.replace("__special_", "__")) if letter == "M" else str
        lines += [f"{letter}{d.name} {' '.join(d.nets)} {name(d.model)} w={d.w:.6g}{unit} l={d.l:.6g}{unit}" for d in self.devices]
        path.write_text("\n".join([*lines, ".ends", ""]))
        return path

    def copy(self):
        return Cell(self.name, list(self.pins), [dataclasses.replace(d, nets=list(d.nets)) for d in self.devices])


UNITS = {"": 1, "u": 1e-6, "n": 1e-9, "p": 1e-12, "m": 1e-3}


def _micrometres(text, is_micron):
    number, unit = re.fullmatch(r"([-+.\de]+?)([a-z]?)", text.lower()).groups()
    value = float(number) * UNITS[unit]
    return value if is_micron and not unit else value * 1e6


def schematics(path, prefix, is_micron):
    """The cells that have only transistors, and the names of the others."""
    cells, others, cell = {}, [], None
    for line in re.sub(r"\n\+", " ", path.read_text(errors="replace")).splitlines():
        words = [word for word in line.split() if "=" not in word]
        if re.match(r"(?i)\.subckt", line):
            cell = Cell(words[1], words[2:], [])
        elif re.match(r"(?i)\.ends", line) and cell:
            if cell.devices:
                cells[cell.name] = cell
            elif cell.name not in others:
                others.append(cell.name)
            cell = None
        elif cell and line[:1].upper() == "M":
            sizes = dict(word.lower().split("=", 1) for word in line.split() if "=" in word)
            copies = int(float(sizes.get("m", 1)))
            cell.devices.append(Transistor(words[0][1:], words[1:5], prefix + words[5],
                                           copies * _micrometres(sizes["w"], is_micron), _micrometres(sizes["l"], is_micron)))
        elif cell and line[:1].isalpha():
            others.append(cell.name)
            cell = None
    return cells, others


# Mistakes. Each changes the shapes of the cell or its schematic, and says what it did.

def remove_shape(dice, process, shapes, _):
    known = [shape for shape in shapes if shape.layer in LAYERS[process][0]]
    layer = dice.choice(sorted({shape.layer for shape in known}))
    shape = dice.choice([shape for shape in known if shape.layer == layer])
    shapes[:] = [other for other in shapes if other is not shape]
    return f"no shape of {layer} at {shape.box}"


def bridge(dice, process, shapes, _):
    """A wire from one shape to the next one of its layer."""
    layer = dice.choice(LAYERS[process][1])
    known = [shape for shape in shapes if shape.layer == layer]
    if len(known) < 2:
        return None
    one, two = dice.sample(known, 2)
    (x1, y1), (x2, y2) = dice.choice(one.points), dice.choice(two.points)
    half = 85
    shapes += [gds.rectangle(layer, min(x1, x2) - half, y1 - half, max(x1, x2) + half, y1 + half),
               gds.rectangle(layer, x2 - half, min(y1, y2) - half, x2 + half, max(y1, y2) + half)]
    return f"a bridge of {layer} from {x1, y1} to {x2, y2}"


def shrink_shape(dice, process, shapes, _):
    """One edge of a rectangle moves inside."""
    known = [shape for shape in shapes if shape.layer in LAYERS[process][1] and len(shape.points) == 5]
    if not known:
        return None
    shape = dice.choice(known)
    left, bottom, right, top = shape.box
    box = [left, bottom, right, top]
    side = dice.randrange(4)
    size = (right - left) if side % 2 == 0 else (top - bottom)
    box[side] += round(size * dice.choice([0.2, 0.4, 0.6]) / 10) * 10 * (1 if side < 2 else -1)
    shapes[:] = [other for other in shapes if other is not shape] + [gds.rectangle(shape.layer, *box)]
    return f"{shape.layer} {shape.box} is {tuple(box)}"


def exchange_texts(dice, _, shapes, cell):
    texts = [shape for shape in shapes if shape.text in cell.pins]
    names = sorted({shape.text for shape in texts})
    if len(names) < 2:
        return None
    one, two = dice.sample(names, 2)
    for shape in texts:
        shape.text = {one: two, two: one}.get(shape.text, shape.text)
    return f"texts {one} and {two} exchanged"


def remove_texts(dice, _, shapes, cell):
    names = sorted({shape.text for shape in shapes if shape.text in cell.pins})
    if not names:
        return None
    name = dice.choice(names)
    shapes[:] = [shape for shape in shapes if shape.text != name]
    return f"no text {name}"


def wrong_net(dice, _, __, cell):
    device, pin = dice.choice(cell.devices), dice.randrange(4)
    nets = sorted({net for d in cell.devices for net in d.nets} - {device.nets[pin]})
    old, device.nets[pin] = device.nets[pin], dice.choice(nets)
    return f"schematic: pin {pin} of {device.name} at {device.nets[pin]}, not {old}"


def wrong_size(dice, _, __, cell):
    device = dice.choice(cell.devices)
    name = dice.choice("wl")
    factor = dice.choice([0.5, 0.9, 1.03, 1.1, 2])
    setattr(device, name, getattr(device, name) * factor)
    return f"schematic: {name} of {device.name} times {factor}"


def wrong_gates(dice, _, __, cell):
    pairs = [(a, b) for a in cell.devices for b in cell.devices if a.model == b.model and a.nets[1] != b.nets[1]]
    if not pairs:
        return None
    one, two = dice.choice(pairs)
    one.nets[1], two.nets[1] = two.nets[1], one.nets[1]
    return f"schematic: gates of {one.name} and {two.name} exchanged"


def device_less(dice, _, __, cell):
    if len(cell.devices) < 2:
        return None
    device = cell.devices.pop(dice.randrange(len(cell.devices)))
    return f"schematic: no device {device.name}"


MISTAKES = [remove_shape, bridge, shrink_shape, exchange_texts, remove_texts, wrong_net, wrong_size, wrong_gates, device_less,
            remove_shape, bridge, shrink_shape]
