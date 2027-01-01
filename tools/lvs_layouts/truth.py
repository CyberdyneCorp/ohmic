"""The right verdict on two small circuits, found without any of the programs that are compared.

A circuit is a list of parts and the names of its pins. Parts in parallel and in series become one, as all
programs do it. Then every way to lay one circuit onto the other is tried, guided by what each net is
connected to. This is slow and simple, for circuits of up to a hundred parts.
"""

import collections
import dataclasses

NEAR = 0.005  # Sizes that differ by less are the same. The cases have no mistakes between this and 2 %.


@dataclasses.dataclass(frozen=True)
class Part:
    """`kind` is "m" (drain, gate, source, bulk), "r" (two ends, bulk) or "c" (top, bottom)."""

    kind: str
    model: str
    nets: tuple
    w: float
    l: float


@dataclasses.dataclass
class Circuit:
    parts: list
    pins: dict  # from the name of a pin to its net


def _ends(part):
    """The nets that can change places, in a fixed order, and the others."""
    if part.kind == "m":
        return tuple(sorted((part.nets[0], part.nets[2]))), (part.nets[1], part.nets[3])
    if part.kind == "r":
        return tuple(sorted(part.nets[:2])), part.nets[2:]
    return (), part.nets


def _parallel(parts):
    groups = collections.OrderedDict()
    for part in parts:
        ends, others = _ends(part)
        key = (part.kind, part.model, ends, others, round(part.l, 9))
        groups.setdefault(key, []).append(part)
    return [dataclasses.replace(group[0], w=sum(part.w for part in group)) for group in groups.values()]


def _series(parts, pins):
    """Joins two resistors of the same width that meet at a net with nothing else, or returns nothing."""
    at = collections.defaultdict(list)
    for part in parts:
        for pin, net in enumerate(part.nets):
            at[net].append((part, pin))
    for net, places in at.items():
        if net in pins.values() or len(places) != 2:
            continue
        (one, pin), (two, other) = places
        if one is two or one.kind != "r" or two.kind != "r" or 2 in (pin, other):
            continue
        if (one.model, one.nets[2], one.w) != (two.model, two.nets[2], two.w):
            continue
        joined = dataclasses.replace(one, nets=(one.nets[1 - pin], two.nets[1 - other], one.nets[2]), l=one.l + two.l)
        return [part for part in parts if part is not one and part is not two] + [joined]
    return None


def reduced(circuit):
    parts = _parallel(circuit.parts)
    while (joined := _series(parts, circuit.pins)) is not None:
        parts = _parallel(joined)
    return Circuit(parts, circuit.pins)


def _size(value):
    return f"{value:.9g}"


def _common_sizes(circuits):
    """Gives sizes that are nearly the same in both circuits the same value."""
    known = sorted({size for circuit in circuits for part in circuit.parts for size in (part.w, part.l)})
    near = {}
    for size in known:
        near[size] = near[before] if near and size <= before * (1 + NEAR) else size
        before = size
    return [Circuit([dataclasses.replace(p, w=near[p.w], l=near[p.l]) for p in c.parts], c.pins) for c in circuits]


def _colours(circuit, given):
    """Colours of the nets, by what they are connected to, until nothing changes."""
    nets = {net for part in circuit.parts for net in part.nets} | set(circuit.pins.values())
    names = collections.defaultdict(list)
    for name, net in circuit.pins.items():
        names[net].append(name)
    colour = {net: repr((sorted(names[net]), given.get(net))) for net in nets}
    for _ in range(len(nets) + 1):
        seen = collections.defaultdict(list)
        for part in circuit.parts:
            ends, others = _ends(part)
            ring = sorted(colour[net] for net in ends)
            whole = (part.kind, part.model, _size(part.w), _size(part.l), ring, [colour[net] for net in others])
            for net in ends:
                seen[net].append(repr(("end", whole)))
            for place, net in enumerate(others):
                seen[net].append(repr((place, whole)))
        new = {net: str(hash((colour[net], tuple(sorted(seen[net]))))) for net in nets}
        if len(set(new.values())) == len(set(colour.values())):
            return new
        colour = new
    return colour


def _is_same(one, two, partner):
    """Whether the partners of all nets lay one circuit exactly onto the other."""
    def parts(circuit, name):
        out = collections.Counter()
        for part in circuit.parts:
            ends, others = _ends(part)
            out[part.kind, part.model, _size(part.w), _size(part.l), tuple(sorted(map(name, ends))),
                tuple(map(name, others))] += 1
        return out
    return parts(one, partner.get) == parts(two, lambda net: net) and {
        name: partner[net] for name, net in one.pins.items()} == two.pins


def _search(one, two, given):
    colours = [_colours(circuit, marks) for circuit, marks in zip((one, two), given)]
    groups = [collections.defaultdict(list) for _ in colours]
    for group, colour in zip(groups, colours):
        for net, value in colour.items():
            group[value].append(net)
    if {c: len(n) for c, n in groups[0].items()} != {c: len(n) for c, n in groups[1].items()}:
        return False
    open_groups = [colour for colour, nets in groups[0].items() if len(nets) > 1]
    if not open_groups:
        return _is_same(one, two, {nets[0]: groups[1][colour][0] for colour, nets in groups[0].items()})
    colour = min(open_groups, key=lambda colour: len(groups[0][colour]))
    net, mark = groups[0][colour][0], len(given[0])
    return any(_search(one, two, ({**given[0], net: mark}, {**given[1], other: mark})) for other in groups[1][colour])


def same(layout, schematic):
    """Whether both circuits are the same, with the same names of pins."""
    one, two = _common_sizes([reduced(layout), reduced(schematic)])
    return len(one.parts) == len(two.parts) and set(one.pins) == set(two.pins) and _search(one, two, ({}, {}))
