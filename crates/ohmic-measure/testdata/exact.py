"""Exact window integrals of the waveform in tran.raw, in rational arithmetic.

They are the reference for the measurements that ngspice computes differently.
"""

from fractions import Fraction
from pathlib import Path

values = Path(__file__).with_name("tran.raw").read_text().split("Values:\n")[1].split()
rows = [values[i : i + 5] for i in range(0, len(values), 5)]
x = [Fraction(row[1]) for row in rows]
y = [Fraction(row[3]) for row in rows]


def at(point):
    for x0, x1, y0, y1 in zip(x, x[1:], y, y[1:]):
        if x0 <= point <= x1 and x0 != x1:
            return y0 + (y1 - y0) * (point - x0) / (x1 - x0)
    raise ValueError(point)


for start, stop in [(x[0], x[-1]), (Fraction("15e-6"), Fraction("77e-6"))]:
    inside = [(a, b) for a, b in zip(x, y) if start < a < stop]
    points = [(start, at(start)), *inside, (stop, at(stop))]
    lines = [(b[0] - a[0], a[1], b[1]) for a, b in zip(points, points[1:])]
    area = sum(dx * (a + b) / 2 for dx, a, b in lines)
    square = sum(dx * (a * a + a * b + b * b) / 3 for dx, a, b in lines)
    length = stop - start
    print(float(area), float(area / length), float(square / length) ** 0.5)

# The first fall of the waveform through 1 V after 60 us.
print(
    next(
        float(a[0] + (b[0] - a[0]) * (a[1] - 1) / (a[1] - b[1]))
        for a, b in zip(zip(x, y), zip(x[1:], y[1:]))
        if b[0] > Fraction("60e-6") and a[1] > 1 >= b[1]
    )
)
