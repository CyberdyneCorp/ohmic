"""Value change dumps."""

import re
from pathlib import Path

import pytest

import ohmic

MODULE = """`timescale 1ns/1ps
module count(input clk, output reg [1:0] q);
  initial q = 0;
  always @(posedge clk) q <= #1 q + 1;
endmodule
"""
COUNTER = """A counter
.hdl count.v
Vc clk 0 pulse(0 5 5n 1p 1p 5n 10n)
R1 q0 0 1k
N1 clk [q1 q0] count
"""


@pytest.fixture
def table(tmp_path: Path) -> ohmic.Table:
    (tmp_path / "count.v").write_text(MODULE)
    result = ohmic.Circuit(COUNTER, path=tmp_path / "count.cir").tran("1n", "40n")
    return result.tables["tran"]


def test_a_file_has_the_vectors_of_modules(table: ohmic.Table, tmp_path: Path) -> None:
    assert table.buses == {"n1.q": ["v(q1)", "v(q0$dtoa)"]}
    path = tmp_path / "count.vcd"
    table.write_vcd(path)
    lines = path.read_text().splitlines()
    assert "$var wire 2 ! q [1:0] $end" in lines
    values = [line[:-2] for line in lines if line.endswith(" !")]
    assert values == ["b0", "b1", "b10", "b11", "b0"]
    assert "$var real" not in path.read_text()

    table.write_vcd(path, signals=["v(q0)"], buses=["both=clk,q1@2"])
    text = path.read_text()
    assert " q0 $end" in text
    assert " both [1:0] $end" in text


def test_mistakes_write_nothing(table: ohmic.Table, tmp_path: Path, rc: ohmic.Circuit) -> None:
    path = tmp_path / "kept.vcd"
    path.write_text("kept")
    with pytest.raises(ValueError, match="no nodes `x1` to `x0`"):
        table.write_vcd(path, buses=["x[1:0]"])
    with pytest.raises(ValueError, match="waveforms over time"):
        rc.ac("dec", 5, 1, 10).tables["ac"].write_vcd(path)
    assert path.read_text() == "kept"
    with pytest.raises(FileNotFoundError):
        table.write_vcd(tmp_path / "nowhere" / "x.vcd")


NUMBERS = """`timescale 1ns/1ps
module steps(input wreal a, output wreal y);
  real s;
  assign y = s;
  initial begin s = 0.25; #10 s = 1.75; #10 s = a; end
endmodule
"""


def test_real_numbers_on_nets_are_columns_and_real_variables(tmp_path: Path) -> None:
    (tmp_path / "steps.v").write_text(NUMBERS)
    text = "Numbers\n.hdl steps.v\nVa a 0 -0.5\nN1 a y steps\n"
    result = ohmic.Circuit(text, path=tmp_path / "steps.cir").tran("1n", "30n")
    table = result.tables["tran"]
    values = [float(value) for value in table["v(y)"]]
    assert [value for value, last in zip(values, [None, *values]) if value != last] == [0.25, 1.75, -0.5]
    path = tmp_path / "steps.vcd"
    table.write_vcd(path)
    lines = path.read_text().splitlines()
    [code] = [line.split()[3] for line in lines if re.match(r"\$var real 64 \S+ y \$end", line)]
    values_of_y = [line.split()[0] for line in lines if re.fullmatch(rf"r\S+ {re.escape(code)}", line)]
    assert values_of_y == ["r0.25", "r1.75", "r-0.5"]
