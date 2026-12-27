"""The example netlists give the numbers of the command line program."""

import csv
import json
import subprocess
import warnings
from collections import defaultdict
from pathlib import Path

import numpy as np
import pytest

import ohmic
from conftest import ROOT

EXAMPLES = sorted((ROOT / "examples").rglob("*.cir"))
Numbers = np.ndarray[tuple[int, int], np.dtype[np.float64]]
Block = tuple[list[str], Numbers]


def tables(path: Path, points: int) -> dict[int, list[Block]]:
    """The tables that the program wrote, by the number of the point from zero."""
    found: dict[int, list[Block]] = defaultdict(list)
    for text in path.read_text().split("\n\n"):
        header, *rows = csv.reader(text.splitlines())
        numbers = np.array([[float(cell) for cell in row] for row in rows]).reshape(-1, len(header))
        if points == 1:
            found[0].append((header, numbers))
            continue
        for point in np.unique(numbers[:, 0]):
            found[int(point) - 1].append((header, numbers[numbers[:, 0] == point]))
    return found


def is_same(table: ohmic.Table, header: list[str], numbers: Numbers, lead: int) -> bool:
    """Whether a table has these numbers in all columns after the first `lead`."""
    for name, expected in zip(header[lead:], numbers.T[lead:], strict=True):
        if name in table:
            values = table[name]
        elif name[:3] in ("re(", "im(") and name[3:-1] in table:
            values = getattr(table[name[3:-1]], "real" if name.startswith("re") else "imag")
        else:
            return False
        if not np.array_equal(np.atleast_1d(values), expected, equal_nan=True):
            return False
    return True


@pytest.mark.parametrize("path", EXAMPLES, ids=lambda path: path.stem)
def test_an_example(path: Path, program: str, tmp_path: Path) -> None:
    data = tmp_path / "data.csv"
    command = [program, "run", str(path), "--no-script", "--json", "--quiet", "-o", str(data)]
    ran = subprocess.run(command, capture_output=True, text=True, check=False)
    with warnings.catch_warnings():
        warnings.simplefilter("ignore", ohmic.OhmicWarning)
        circuit = ohmic.Circuit.open(path)
        if "asks for no analysis" in ran.stderr:
            with pytest.raises(ValueError, match="asks for no analysis"):
                circuit.sweep()
            return
        assert ran.returncode == 0, ran.stderr
        results = circuit.sweep()
    points = json.loads(ran.stdout)["points"]
    written = tables(data, len(points))
    assert len(points) == len(results)
    assert set(written) <= set(range(len(results)))
    for index, (point, result) in enumerate(zip(points, results, strict=True)):
        own = [table for analysis in result for table in analysis.tables.values()]
        assert len(written[index]) == len(own)
        # In a sweep, the number of the point and its values come first.
        lead = 1 + len(point["parameters"]) if len(points) > 1 else 0
        for header, numbers in written[index]:
            assert any(is_same(table, header, numbers, lead) for table in own), header
        for theirs, ours in zip(point["analyses"], result, strict=True):
            measured = {one["name"]: one["value"] for one in theirs["measurements"]}
            assert measured == {
                name: None if np.isnan(value) else value
                for name, value in ours.measurements.items()
            }
