"""The picture of the lesson about Python: gains over frequency, as an SVG file that follows the colours of the page."""

import math

import numpy as np

import ohmic

WIDTH, HEIGHT, LEFT, TOP = 480, 260, 44, 12
LOWEST, HIGHEST, DECADES = 0.0, 50.0, 7
DASHES = ["6 3", "", "2 3"]


def x_of(frequency: float) -> float:
    return LEFT + WIDTH * (math.log10(frequency) - 1) / DECADES


def y_of(decibels: float) -> float:
    return TOP + HEIGHT * (HIGHEST - decibels) / (HIGHEST - LOWEST)


def grid() -> list[str]:
    lines = []
    for decade in range(DECADES + 1):
        x = LEFT + WIDTH * decade / DECADES
        name = ["10 Hz", "100", "1 kHz", "10", "100", "1 MHz", "10", "100"][decade]
        lines.append(f'<path d="M{x:.1f} {TOP}v{HEIGHT}" opacity="0.25"/>')
        lines.append(f'<text x="{x:.1f}" y="{TOP + HEIGHT + 16}" text-anchor="middle">{name}</text>')
    for level in range(int(LOWEST), int(HIGHEST) + 1, 10):
        y = y_of(level)
        lines.append(f'<path d="M{LEFT} {y:.1f}h{WIDTH}" opacity="0.25"/>')
        lines.append(f'<text x="{LEFT - 6}" y="{y + 4:.1f}" text-anchor="end">{level} dB</text>')
    return lines


def curve(result: ohmic.Result, dash: str) -> list[str]:
    ac = result["ac"]
    assert ac.scale is not None
    levels = np.clip(ac["vdb(c)"], LOWEST, HIGHEST)
    points = [f"{x_of(f):.0f} {y_of(level):.0f}" for f, level in zip(ac.scale, levels, strict=True)]
    middle = len(points) // 2
    label = f"{result.values['re']:.0f} Ω"
    y = y_of(levels[middle]) - 6
    return [
        f'<path d="M{"L".join(points)}" stroke-width="2" stroke-dasharray="{dash}"/>',
        f'<text x="{x_of(ac.scale[middle]):.0f}" y="{y:.0f}" text-anchor="middle">{label}</text>',
    ]


def picture(results: list[ohmic.Result]) -> str:
    curves = [line for result, dash in zip(results, DASHES, strict=True) for line in curve(result, dash)]
    size = f'viewBox="0 0 {WIDTH + LEFT + 24} {HEIGHT + TOP + 24}" width="{WIDTH + LEFT + 24}"'
    start = f'<svg xmlns="http://www.w3.org/2000/svg" {size} color="#64798a" font-family="sans-serif" font-size="11">'
    body = '<g fill="none" stroke="currentColor">'
    # Text has no outline, so it leaves the group's stroke.
    lines = [line.replace("<text", '<text fill="currentColor" stroke="none"') for line in [*grid(), *curves]]
    return "\n".join([start, body, *lines, "</g>", "</svg>", ""])
