"""Reads and writes the part of GDSII that the layouts of this comparison need.

A cell is a list of elements. Shapes stay as they are in the file, so that a mistake changes one shape and
nothing else. Coordinates are in units of the file, usually nanometres.
"""

import dataclasses
import struct

HEADER, BGNLIB, LIBNAME, UNITS, ENDLIB, BGNSTR, STRNAME, ENDSTR = range(0x00, 0x08)
BOUNDARY, PATH, SREF, AREF, TEXT, LAYER, DATATYPE, WIDTH, XY, ENDEL, SNAME = range(0x08, 0x13)
TEXTTYPE, STRING, BOX = 0x16, 0x19, 0x2D
KINDS = (BOUNDARY, PATH, SREF, AREF, TEXT, BOX, 0x15)


@dataclasses.dataclass
class Element:
    """One shape, text or reference, as the records of the file: (type, kind of data, bytes)."""

    records: list

    def _find(self, *kinds):
        return next((data for kind, _, data in self.records if kind in kinds), None)

    def _put(self, kind, data):
        self.records = [(k, t, data if k == kind else d) for k, t, d in self.records]

    @property
    def kind(self):
        return self.records[0][0]

    @property
    def layer(self):
        """Layer and datatype, or nothing for a reference."""
        layer = self._find(LAYER)
        if layer is None:
            return None
        return struct.unpack(">h", layer)[0], struct.unpack(">h", self._find(DATATYPE, TEXTTYPE, 0x2E))[0]

    @layer.setter
    def layer(self, value):
        for kind, number in ((LAYER, value[0]), (DATATYPE, value[1]), (TEXTTYPE, value[1])):
            self._put(kind, struct.pack(">h", number))

    @property
    def points(self):
        data = self._find(XY)
        flat = struct.unpack(f">{len(data) // 4}i", data)
        return list(zip(flat[::2], flat[1::2]))

    @points.setter
    def points(self, points):
        flat = [number for point in points for number in point]
        self._put(XY, struct.pack(f">{len(flat)}i", *flat))

    @property
    def text(self):
        data = self._find(STRING)
        return None if data is None else data.rstrip(b"\0").decode("latin-1")

    @text.setter
    def text(self, text):
        self._put(STRING, _even(text))

    @property
    def cell(self):
        """The name of the cell that a reference places."""
        data = self._find(SNAME)
        return None if data is None else data.rstrip(b"\0").decode("latin-1")

    @property
    def box(self):
        """Left, bottom, right, top."""
        xs, ys = zip(*self.points)
        return min(xs), min(ys), max(xs), max(ys)

    def copy(self):
        return Element(list(self.records))


def _even(text):
    data = text.encode("latin-1")
    return data + b"\0" * (len(data) % 2)


def polygon(layer, points):
    flat = [round(number) for point in [*points, points[0]] for number in point]
    return Element([
        (BOUNDARY, 0, b""), (LAYER, 2, struct.pack(">h", layer[0])),
        (DATATYPE, 2, struct.pack(">h", layer[1])), (XY, 3, struct.pack(f">{len(flat)}i", *flat))])


def rectangle(layer, left, bottom, right, top):
    return polygon(layer, [(left, bottom), (left, top), (right, top), (right, bottom)])


def label(layer, x, y, text):
    return Element([
        (TEXT, 0, b""), (LAYER, 2, struct.pack(">h", layer[0])),
        (TEXTTYPE, 2, struct.pack(">h", layer[1])),
        (XY, 3, struct.pack(">2i", round(x), round(y))), (STRING, 6, _even(text))])


def reference(cell, x, y):
    return Element([(SREF, 0, b""), (SNAME, 6, _even(cell)), (XY, 3, struct.pack(">2i", x, y))])


class Library:
    """The cells of a file by name."""

    def __init__(self, cells=None, units=None):
        self.cells = {} if cells is None else cells
        self.units = units or _real(0.001) + _real(1e-9)

    @classmethod
    def read(cls, path):
        data, at, library, elements, records = path.read_bytes(), 0, cls(), None, None
        while at < len(data):
            length, kind, data_kind = struct.unpack_from(">HBB", data, at)
            if length < 4:
                break
            body = data[at + 4:at + length]
            at += length
            if kind == UNITS:
                library.units = body
            elif kind == STRNAME:
                elements = library.cells[body.rstrip(b"\0").decode("latin-1")] = []
            elif kind in KINDS and records is None:
                records = [(kind, data_kind, body)]
            elif kind == ENDEL:
                elements.append(Element(records))
                records = None
            elif records is not None:
                records.append((kind, data_kind, body))
        return library

    def write(self, path):
        date = struct.pack(">12h", *([2027, 1, 1, 0, 0, 0] * 2))
        out = [(HEADER, 2, struct.pack(">h", 600)), (BGNLIB, 2, date), (LIBNAME, 6, b"LVS\0"),
               (UNITS, 5, self.units)]
        for name, elements in self.cells.items():
            out += [(BGNSTR, 2, date), (STRNAME, 6, _even(name))]
            for element in elements:
                out += [*element.records, (ENDEL, 0, b"")]
            out.append((ENDSTR, 0, b""))
        out.append((ENDLIB, 0, b""))
        path.write_bytes(b"".join(
            struct.pack(">HBB", len(body) + 4, kind, data) + body for kind, data, body in out))

    def only(self, top):
        """A library with the cell `top` and those inside it. Its elements can be changed freely."""
        names, todo = [], [top]
        while todo:
            name = todo.pop()
            if name not in names and name in self.cells:
                names.append(name)
                todo += {element.cell for element in self.cells[name] if element.cell}
        return Library({name: [e.copy() for e in self.cells[name]] for name in names}, self.units)


def _real(value):
    """A number in the floating point format of GDSII: base 16, with 64 as the exponent of 1/16."""
    exponent = 64
    while value >= 1:
        value, exponent = value / 16, exponent + 1
    while value < 1 / 16:
        value, exponent = value * 16, exponent - 1
    return bytes([exponent]) + round(value * 2**56).to_bytes(7, "big")
