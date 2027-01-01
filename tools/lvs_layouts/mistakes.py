"""Mistakes in layouts and netlists. Each function changes one thing and returns what it did, or nothing if it cannot."""

import dataclasses

from draw import Device


def _pick(random, items):
    items = list(items)
    return random.choice(items) if items else None


def _other(random, design, net):
    """Another net that some device of the circuit is connected to."""
    return random.choice(sorted({n for d in design.devices for n in d.nets} - {net}))


def _transistors(design):
    return [device for device in design.devices if device.kind == "m"]


def _name(design, device):
    return f"{design.devices.index(device)} ({device.model})"


# Mistakes in a circuit, which can be drawn wrong, or be wrong in the schematic.

def gate_to_other_net(random, design):
    device = random.choice(_transistors(design))
    old, device.nets[1] = device.nets[1], _other(random, design, device.nets[1])
    return f"gate of {_name(design, device)} at {device.nets[1]}, not {old}"


def end_to_other_net(random, design):
    device = random.choice(design.devices)
    pin = random.choice([0, 2] if device.kind == "m" else [0, 1])
    old, device.nets[pin] = device.nets[pin], _other(random, design, device.nets[pin])
    return f"end {pin} of {_name(design, device)} at {device.nets[pin]}, not {old}"


def gate_for_drain(random, design):
    device = random.choice(_transistors(design))
    device.nets[:2] = device.nets[1], device.nets[0]
    return f"gate and drain of {_name(design, device)} exchanged"


def drain_for_source(random, design):
    device = random.choice(_transistors(design))
    device.nets[0], device.nets[2] = device.nets[2], device.nets[0]
    return f"drain and source of {_name(design, device)} exchanged, which is no mistake"


def drain_for_bulk(random, design):
    device = _pick(random, (d for d in _transistors(design) if d.model.startswith("p")))
    if device is None:
        return None
    device.nets[0], device.nets[3] = device.nets[3], device.nets[0]
    return f"drain and bulk of {_name(design, device)} exchanged"


def bulk_to_other_net(random, design):
    device = _pick(random, (d for d in _transistors(design) if d.model.startswith("p")))
    if device is None:
        return None
    old, device.nets[3] = device.nets[3], _other(random, design, device.nets[3])
    return f"bulk of {_name(design, device)} at {device.nets[3]}, not {old}"


def gates_of_two(random, design):
    pairs = [(a, b) for a in _transistors(design) for b in _transistors(design)
             if a is not b and a.model == b.model and a.nets[1] != b.nets[1]]
    pair = _pick(random, pairs)
    if pair is None:
        return None
    one, two = pair
    one.nets[1], two.nets[1] = two.nets[1], one.nets[1]
    return f"gates of {_name(design, one)} and {_name(design, two)} exchanged"


def drains_of_two(random, design):
    pairs = [(a, b) for a in _transistors(design) for b in _transistors(design)
             if a is not b and a.model == b.model and a.nets[0] != b.nets[0]]
    pair = _pick(random, pairs)
    if pair is None:
        return None
    one, two = pair
    one.nets[0], two.nets[0] = two.nets[0], one.nets[0]
    return f"drains of {_name(design, one)} and {_name(design, two)} exchanged"


def two_nets_in_half(random, design):
    """Two nets change places in some of the devices, as when a bundle of wires is crossed halfway."""
    nets = sorted({n for d in design.devices for n in d.nets} - {"vss", "vdd", "vddh"})
    if len(nets) < 2:
        return None
    one, two = random.sample(nets, 2)
    at = random.randrange(1, len(design.devices))
    for device in design.devices[:at]:
        device.nets = [{one: two, two: one}.get(net, net) for net in device.nets]
    return f"{one} and {two} exchanged in the first {at} devices"


def width(random, design):
    device = random.choice(design.devices)
    old = device.w
    device.w = max(420, round(old * random.choice([0.5, 0.8, 0.9, 0.95, 0.97, 1.03, 1.05, 1.1, 1.25, 2]) / 10) * 10)
    return None if abs(device.w - old) < 0.02 * old else f"width of {_name(design, device)} {device.w} nm, not {old}"


def length(random, design):
    device = random.choice(design.devices)
    old = device.l
    device.l = round(old * random.choice([1.1, 1.2, 1.5, 2]) / 20) * 20
    return None if abs(device.l - old) < 0.02 * old else f"length of {_name(design, device)} {device.l} nm, not {old}"


def one_finger(random, design):
    device = random.choice(_transistors(design))
    device.fingers = device.fingers + 1 if device.fingers == 1 or random.random() < 0.5 else device.fingers - 1
    return f"{_name(design, device)} has {device.fingers} fingers"


def missing_device(random, design):
    device = random.choice(design.devices)
    name = _name(design, device)
    design.devices = [d for d in design.devices if d is not device]
    return f"no device {name}"


def copied_device(random, design):
    device = random.choice(design.devices)
    design.devices.append(dataclasses.replace(device, nets=list(device.nets)))
    return f"{_name(design, device)} twice"


def additional_device(random, design):
    bulk = "vss"
    nets = [_other(random, design, None) for _ in range(3)]
    design.devices.append(Device("n", [*nets, bulk], 1000, _transistors(design)[0].l))
    return f"an additional transistor at {nets}"


def other_model(random, design):
    device = random.choice(_transistors(design))
    device.model = {"n": "nl", "nl": "n", "p": "ph", "ph": "p"}[device.model]
    return f"{_name(design, device)} is of this model, not the other one"


def series_for_parallel(random, design):
    """A transistor becomes two in series of the same size, with the same gate."""
    device = random.choice(_transistors(design))
    design.devices.append(dataclasses.replace(device, nets=["between", *device.nets[1:]]))
    device.nets[2] = "between"
    return f"{_name(design, device)} is two in series"


CIRCUIT = [gate_to_other_net, end_to_other_net, gate_for_drain, drain_for_source, drain_for_bulk, bulk_to_other_net,
           gates_of_two, drains_of_two, two_nets_in_half, width, length, one_finger, missing_device, copied_device,
           additional_device, other_model, series_for_parallel]


# Mistakes in what is drawn.

def _where(plan, terminal):
    return f"{terminal.role} of {_name(plan.design, plan.design.devices[terminal.device])} at {terminal.net}"


def missing_cut(random, plan):
    terminal = random.choice([t for t in plan.terminals if plan.design.devices[t.device].kind != "c"])
    terminal.missing = random.randrange(len(plan.process.stack) + 1)
    return f"no cut {terminal.missing} at {_where(plan, terminal)}"


def missing_tap(random, plan):
    terminal = random.choice([t for t in plan.terminals if t.role == "b"])
    terminal.missing = 0
    return f"no contact at the {_where(plan, terminal)}"


def finger_to_other_track(random, plan):
    terminal = random.choice([t for t in plan.terminals if t.role in ("sd", "g")])
    old = terminal.net
    terminal.net = _pick(random, (net for net in plan.tracks if net != old))
    return f"via for {old} on the track below it, {_where(plan, terminal)}"


def cut_track(random, plan):
    terminal = random.choice([t for t in plan.terminals if t.x > 0])
    plan.cuts.append((terminal.net, terminal.x - 450))
    return f"{terminal.net} cut at {terminal.x - 450}"


def short(random, plan):
    at = random.randrange(len(plan.tracks) - 1)
    x = random.choice(plan.terminals).x + 450
    plan.shorts.append((plan.tracks[at], plan.tracks[at + 1], x))
    return f"{plan.tracks[at]} shorted to {plan.tracks[at + 1]}"


def swapped_labels(random, plan):
    one, two = random.sample(sorted(plan.texts), 2)
    plan.texts[one], plan.texts[two] = plan.texts[two], plan.texts[one]
    return f"labels {one} and {two} exchanged"


def missing_label(random, plan):
    pin = random.choice(sorted(plan.texts))
    plan.texts[pin] = None
    return f"no label {pin}"


def wrong_label(random, plan):
    pin = random.choice(sorted(plan.texts))
    plan.texts[pin] = pin + "x"
    return f"label {pin}x, not {pin}"


DRAWN = [missing_cut, missing_tap, finger_to_other_track, cut_track, short, swapped_labels, missing_label, wrong_label]

