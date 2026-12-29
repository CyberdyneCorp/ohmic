"""The calculation for the SAR converter in examples/."""

import re
import shutil
import subprocess
import sys
from pathlib import Path

import numpy as np
import pytest

from conftest import ROOT

EXAMPLES = ROOT / "examples"


def analyse(folder: Path, bits: int) -> str:
    """What sar_adc_analysis.py prints for the file in a folder."""
    command = [sys.executable, str(EXAMPLES / "sar_adc_analysis.py"), "sar_adc_results.csv", str(bits)]
    return subprocess.run(command, cwd=folder, check=True, capture_output=True, text=True).stdout


def numbers(text: str) -> list[float]:
    return [float(number) for number in re.findall(r"-?\d+\.\d+", text)]


def test_the_analysis_finds_the_errors_of_a_known_converter(tmp_path: Path) -> None:
    # Four bits. Code 5 is half as wide as it should be, and code 6 takes the rest.
    edges = np.arange(1, 16, dtype=float)
    edges[5] -= 0.5
    ramp = np.searchsorted(edges, np.arange(0, 16, 0.125) + 0.0625)
    # One LSB up and down beside a sine of 6: the squares are 18 to 1, or 12.55 dB.
    angle = 2 * np.pi * np.arange(64) / 64
    sine = 8 + 6 * np.sin(5 * angle) + np.where(np.arange(64) % 2, 1, -1)
    lines = ["phase,sample,vin_v,ideal,dout,error_lsb"]
    lines += [f"RAMP,{at},0,0,{code},0" for at, code in enumerate(ramp)]
    (tmp_path / "sar_adc_results.csv").write_text("\n".join(lines + ["SINE,0,0,0,1,0", "SINE,1,0,0,2,0"]))
    assert numbers(analyse(tmp_path, 4))[:4] == [-0.5, 0.5, -0.5, 0.0]
    # N_SINE=0 leaves the ramp alone.
    (tmp_path / "sar_adc_results.csv").write_text("\n".join(lines))
    text = analyse(tmp_path, 4)
    assert numbers(text) == [-0.5, 0.5, -0.5, 0.0] and "need a sine" in text

    codes = np.rint(sine * 1000).astype(int)
    lines = lines[:1] + [f"SINE,{at},0,0,{code},0" for at, code in enumerate(codes)]
    (tmp_path / "sar_adc_results.csv").write_text("\n".join(lines))
    text = analyse(tmp_path, 4)
    assert "need 8 samples" in text and "N_RAMP=128" in text
    assert numbers(text) == pytest.approx([12.55, (12.55 - 1.76) / 6.02], abs=0.01)


def test_the_example_and_its_analysis(program: str, tmp_path: Path) -> None:
    for name in ["sar_adc_10b.vams", "tb_sar_adc_10b.vams"]:
        shutil.copy(EXAMPLES / name, tmp_path)
    deck = (EXAMPLES / "sar_adc_10b.cir").read_text()
    place = "\nN1 tb_sar_adc_10b\n"
    assert place in deck
    (tmp_path / "deck.cir").write_text(deck.replace(place, "\nN1 tb_sar_adc_10b N_BITS=6 N_RAMP=512\n"))
    subprocess.run([program, "run", "deck.cir"], cwd=tmp_path, check=True, capture_output=True)
    low, high, _, _, _, bits = numbers(analyse(tmp_path, 6))
    assert -0.13 < low <= high < 0.13
    assert bits == pytest.approx(5.97, abs=0.1)
